#!/usr/bin/env python3
"""Can passage (chunk) embeddings improve the Atlas fine groups?

Three ways to group, compared on the same export:

- baseline: the production grouping on whole-entry vectors (HDBSCAN leaf on
  PCA-reduced vectors, then the residual Leiden pass), one group per trace at most.
- light: the baseline groups, plus each passage assigned to its closest group
  centroid when it is as close as a typical passage of that group. A trace
  gains a secondary group (or a first one when ungrouped) through the share
  of its text assigned there.
- full: the same clustering run on passages; a trace belongs to every group
  holding at least `--share` of its text. Groups need several distinct traces
  and must not be mostly one trace.

Reports (1) how mixed entries are, (2) coverage, multi-membership, dominance
and stability per method and chunk size. Writes chunk-groups-results.json and
chunk-groups-samples.json (private) to the gitignored output directory.
Runs locally; passages are embedded with the local model and cached.
"""

import argparse
import json
import os
import sys
from collections import Counter
from pathlib import Path

import numpy as np
from sklearn.preprocessing import normalize

from atlas import MODEL_DIR, MODEL_REVISION, OUTPUT, embed, load_model
from dimension_chunking import pack, sentences
from dimension_round3 import load_cache
from writing_modes import cached_dataset

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "workers" / "writing_atlas"))
from compute import (cosine_similarity, distinctive_terms, fit_clusters, keyword_counts,  # noqa: E402
                     members_and_rankings, reduce_vectors, residual_groups)

SIZES = {"300-1200": (300, 1200), "800-2000": (800, 2000)}
# How an entry is written rather than what it is about.
FORM_AXES = ("planning", "future", "past", "narrative", "list_notes", "audience", "dialogue", "decision")


def form_basis(device):
    """Orthonormal basis of the writing-form dimension axes (cached seed vectors)."""
    from dimension_candidates import axis_of
    from dimension_paragraphs import axes as round1_axes
    from dimension_round2 import vectors_for
    from dimension_round2_seeds import REUSED, ROUND2
    from dimension_round3_seeds import ROUND3
    out = OUTPUT / "writing-modes"
    found = {k: v for k, v in round1_axes().items() if k in FORM_AXES}
    seeds = REUSED | ROUND2
    svec = vectors_for([x for d in seeds.values() for p in d["build"] + d["validation"] for x in p],
                       out / "round2-vectors.npz", device)
    r3vec = vectors_for([x for d in ROUND3.values() for p in d["build"] + d["validation"] for x in p],
                        out / "round3-vectors.npz", device)
    for name in FORM_AXES:
        if name in seeds:
            found[name] = axis_of(seeds[name]["build"], svec)
        elif name in ROUND3:
            found[name] = axis_of(ROUND3[name]["build"], r3vec)
    assert set(found) == set(FORM_AXES), set(FORM_AXES) - set(found)
    q, _ = np.linalg.qr(np.stack([found[n] for n in FORM_AXES]).astype(np.float64).T)
    return q.T


def without_form(vectors, basis):
    return normalize(vectors - (vectors @ basis.T) @ basis)


# ---- grouping methods --------------------------------------------------------------
# Each returns a membership matrix: traces x groups, the share of the trace's text in
# the group (baseline: 1 for members), and a support mask over chunks x groups.

def production_groups(vectors):
    similarity = cosine_similarity(vectors)
    reduced = cosine_similarity(reduce_vectors(vectors))
    fit = fit_clusters(reduced, "leaf", 5, 3)
    residual = residual_groups(fit.labels_, similarity)
    return [members for labels in (fit.labels_, residual)
            for _, members, _, _ in members_and_rankings(labels, similarity)]


def baseline(trace_vectors, chunk, _args):
    groups = production_groups(trace_vectors)
    share = np.zeros((len(trace_vectors), len(groups)))
    for g, members in enumerate(groups):
        share[members, g] = 1.0
    return share, groups


def light(trace_vectors, chunk, args):
    _, groups = baseline(trace_vectors, chunk, args)
    n = len(trace_vectors)
    share = np.zeros((n, len(groups)))
    if not groups:
        return share, groups
    centroids = normalize(np.stack([trace_vectors[m].mean(axis=0) for m in groups]))
    sims = chunk["vectors"] @ centroids.T
    # A passage joins a group when it is at least as close as a typical passage
    # of that group's members (quantile --light-quantile of their similarities).
    owner = chunk["owner"]
    cutoff = np.array([np.quantile(sims[np.isin(owner, m), g], args.light_quantile)
                       for g, m in enumerate(groups)])
    best = sims.argmax(axis=1)
    assigned = sims[np.arange(len(best)), best] >= cutoff[best]
    weights = chunk["lengths"] / np.bincount(owner, weights=chunk["lengths"], minlength=n)[owner]
    for c in np.flatnonzero(assigned):
        share[owner[c], best[c]] += weights[c]
    member = np.zeros_like(share, dtype=bool)
    for g, members in enumerate(groups):
        member[members, g] = True
    has_group = member.any(axis=1)
    result = np.where(member, 1.0, 0.0)
    # Secondary memberships for grouped traces, a first one for ungrouped traces.
    result[(share >= args.share) & ~member & has_group[:, None]] = 1.0
    first = (share >= args.first_share) & ~has_group[:, None]
    result[first] = 1.0
    return result * np.maximum(share, member), groups


def masked_groups(vectors, owner):
    """Production grouping where two passages of the same entry count as no closer
    than two unrelated passages, so a group must draw on several entries."""
    same = owner[:, None] == owner[None, :]
    similarity = cosine_similarity(vectors)
    reduced = cosine_similarity(reduce_vectors(vectors))
    for matrix in (similarity, reduced):
        matrix[same] = np.median(matrix[~same][::97])
        np.fill_diagonal(matrix, 1.0)
    fit = fit_clusters(reduced, "leaf", 5, 3)
    residual = residual_groups(fit.labels_, similarity)
    return [members for labels in (fit.labels_, residual)
            for _, members, _, _ in members_and_rankings(labels, similarity)]


def knn_groups(vectors, owner, k=12, resolution=.075):
    """Leiden on a mutual k-nearest-neighbour graph where a passage's neighbours
    must come from other entries."""
    import random

    import igraph as ig
    similarity = cosine_similarity(vectors)
    similarity[owner[:, None] == owner[None, :]] = -np.inf
    neighbors = np.argsort(-similarity, axis=1, kind="stable")[:, :k]
    adjacent = np.zeros(similarity.shape, dtype=bool)
    adjacent[np.arange(len(vectors))[:, None], neighbors] = True
    source, target = np.nonzero(np.triu(adjacent & adjacent.T, k=1))
    graph = ig.Graph(n=len(vectors), edges=list(zip(source.tolist(), target.tolist())))
    ig.set_random_number_generator(random.Random(42))
    partition = graph.community_leiden(objective_function="CPM", resolution=resolution,
                                       weights=similarity[source, target].clip(min=0).tolist(),
                                       n_iterations=-1)
    return [np.array(c) for c in partition if len(c) >= 5]


def full_knn(trace_vectors, chunk, args):
    return full(trace_vectors, chunk, args, grouping="knn")


def knn_topic(trace_vectors, chunk, args):
    """Same as full_knn, on passage vectors with the writing-form directions removed."""
    topic = dict(chunk, vectors=without_form(chunk["vectors"], args.form_basis))
    return full(trace_vectors, topic, args, grouping="knn")


def segment(chunk, threshold):
    """Merge each entry's passages that read alike (average linkage at `threshold`
    cosine) into segments: one point per subject of the entry."""
    from scipy.cluster.hierarchy import fcluster, linkage
    vectors, owner, lengths = chunk["vectors"], chunk["owner"], chunk["lengths"]
    seg_vectors, seg_owner, seg_lengths = [], [], []
    for t in np.unique(owner):
        idx = np.flatnonzero(owner == t)
        if len(idx) == 1:
            labels = np.array([1])
        else:
            distances = 1 - vectors[idx] @ vectors[idx].T
            condensed = distances[np.triu_indices(len(idx), 1)].clip(min=0)
            labels = fcluster(linkage(condensed, "average"), 1 - threshold, criterion="distance")
        for label in np.unique(labels):
            part = idx[labels == label]
            v = np.average(vectors[part], axis=0, weights=lengths[part])
            seg_vectors.append(v / np.linalg.norm(v))
            seg_owner.append(t)
            seg_lengths.append(lengths[part].sum())
    return {"vectors": np.stack(seg_vectors), "owner": np.array(seg_owner),
            "lengths": np.array(seg_lengths)}


def segments(threshold):
    def method(trace_vectors, chunk, args):
        merged = segment(chunk, threshold)
        method.points = len(merged["owner"])
        return full(trace_vectors, merged, args)
    return method


def full_masked(trace_vectors, chunk, args):
    return full(trace_vectors, chunk, args, masked=True)


def full(trace_vectors, chunk, args, masked=False, grouping=None):
    vectors, owner, lengths = chunk["vectors"], chunk["owner"], chunk["lengths"]
    if grouping == "knn":
        groups = knn_groups(vectors, owner)
    else:
        groups = masked_groups(vectors, owner) if masked else production_groups(vectors)
    n = len(trace_vectors)
    totals = np.bincount(owner, weights=lengths, minlength=n)
    kept, dissolved = [], 0
    for members in groups:
        traces = Counter()
        for c in members:
            traces[owner[c]] += lengths[c]
        top = max(traces.values()) / sum(traces.values())
        if len(traces) < args.min_traces or top > args.max_dominance:
            dissolved += 1
            continue
        kept.append(members)
    share = np.zeros((n, len(kept)))
    for g, members in enumerate(kept):
        for c in members:
            share[owner[c], g] += lengths[c] / totals[owner[c]]
    full.dissolved = dissolved  # read right after the call
    return np.where(share >= args.share, share, 0.0), [np.flatnonzero(share[:, g] >= args.share)
                                                     for g in range(len(kept))]


# ---- metrics -------------------------------------------------------------------------

def describe(share, chunk, n_traces):
    member = share > 0
    k = member.sum(axis=1)
    sizes = member.sum(axis=0)
    owner, lengths = chunk["owner"], chunk["lengths"]
    trace_len = np.bincount(owner, weights=lengths, minlength=n_traces)
    # Dominance: the largest single trace's part of a group's text (by share x length).
    dominance = []
    for g in range(share.shape[1]):
        weight = share[:, g] * trace_len
        if weight.sum():
            dominance.append(weight.max() / weight.sum())
    return {
        "groups": int(share.shape[1]),
        "grouped_pct": round(100 * float((k > 0).mean()), 1),
        "multi_pct": round(100 * float((k > 1).mean()), 1),
        "max_groups_per_trace": int(k.max()) if len(k) else 0,
        "size_median": float(np.median(sizes)) if len(sizes) else 0,
        "size_max": int(sizes.max()) if len(sizes) else 0,
        "dominance_median": round(float(np.median(dominance)), 2) if dominance else None,
        "dominance_over_40pct": int(sum(d > .4 for d in dominance)),
    }


def stability(method, trace_vectors, chunk, args, reference, rng, reps):
    """Mean best-match Jaccard of each reference group (size-weighted) on 90% subsamples."""
    ref_sets = [set(np.flatnonzero(reference[:, g] > 0)) for g in range(reference.shape[1])]
    scores = []
    for _ in range(reps):
        keep = np.sort(rng.choice(len(trace_vectors), int(.9 * len(trace_vectors)), replace=False))
        remap = {t: i for i, t in enumerate(keep)}
        mask = np.isin(chunk["owner"], keep)
        sub_chunk = {"vectors": chunk["vectors"][mask], "lengths": chunk["lengths"][mask],
                     "owner": np.array([remap[o] for o in chunk["owner"][mask]])}
        share, _ = method(trace_vectors[keep], sub_chunk, args)
        sub_sets = [{keep[i] for i in np.flatnonzero(share[:, g] > 0)} for g in range(share.shape[1])]
        total, weight = 0.0, 0
        for ref in ref_sets:
            ref_kept = ref & set(keep)
            if not ref_kept:
                continue
            best = max((len(ref_kept & s) / len(ref_kept | s) for s in sub_sets), default=0.0)
            total += best * len(ref_kept)
            weight += len(ref_kept)
        scores.append(total / weight if weight else 0.0)
    return round(float(np.mean(scores)), 3)


# ---- data ----------------------------------------------------------------------------

def chunk_data(traces, low, high, device):
    per_trace = [pack(sentences(t.body), low, high) or [t.body] for t in traces]
    out = OUTPUT / "writing-modes"
    path = out / "corpus-chunk-vectors.npz"
    cache = load_cache([path, out / "chunk-vectors.npz"])
    todo = [x for x in dict.fromkeys(c for cs in per_trace for c in cs) if x not in cache]
    if todo:
        model, device = load_model(MODEL_DIR, device, min(4, os.cpu_count() or 1))
        print(f"Embedding {len(todo)} passages on {device} (local only)", flush=True)
        cache.update(zip(todo, normalize(embed(model, todo, 16).astype(np.float64)), strict=True))
        np.savez_compressed(path, model_revision=MODEL_REVISION, texts=np.asarray(list(cache)),
                            vectors=np.stack(list(cache.values())))
    texts = [c for cs in per_trace for c in cs]
    return {
        "texts": texts,
        "vectors": normalize(np.stack([cache[c] for c in texts]).astype(np.float64)),
        "owner": np.array([i for i, cs in enumerate(per_trace) for _ in cs]),
        "lengths": np.array([len(c) for c in texts], dtype=float),
    }


def mixedness(trace_vectors, chunk, groups, rng):
    """How far apart the passages of one entry are, against passages of other entries."""
    owner, vectors = chunk["owner"], chunk["vectors"]
    same = [float(vectors[a] @ vectors[a + 1]) for a in range(len(owner) - 1) if owner[a] == owner[a + 1]]
    pairs = rng.integers(0, len(owner), size=(20000, 2))
    pairs = pairs[owner[pairs[:, 0]] != owner[pairs[:, 1]]]
    other = (vectors[pairs[:, 0]] * vectors[pairs[:, 1]]).sum(axis=1)
    group_of = np.full(len(trace_vectors), -1)
    for g, members in enumerate(groups):
        group_of[members] = g
    same_group = [p for p in pairs if group_of[owner[p[0]]] >= 0
                  and group_of[owner[p[0]]] == group_of[owner[p[1]]]]
    sg = (vectors[[p[0] for p in same_group]] * vectors[[p[1] for p in same_group]]).sum(axis=1)
    q = lambda xs: [round(float(v), 3) for v in np.quantile(xs, [.1, .25, .5, .75, .9])]
    # Per entry: lowest similarity between two of its passages.
    lowest = []
    for t in range(len(trace_vectors)):
        idx = np.flatnonzero(owner == t)
        if len(idx) >= 2:
            s = vectors[idx] @ vectors[idx].T
            lowest.append(float(s[np.triu_indices(len(idx), 1)].min()))
    lowest = np.array(lowest)
    other_median = float(np.median(other))
    n_passages = np.array([np.sum(owner == t) for t in range(len(trace_vectors)) if np.sum(owner == t) >= 2])
    by_count = {}
    for label, lo, hi in (("2", 2, 2), ("3-4", 3, 4), ("5-8", 5, 8), ("9+", 9, 10**6)):
        sel = (n_passages >= lo) & (n_passages <= hi)
        if sel.any():
            by_count[label] = [int(sel.sum()), round(100 * float((lowest[sel] <= other_median).mean()), 1)]
    return {
        "spread_by_passage_count": by_count,
        "consecutive_passages_same_entry": q(same),
        "passages_of_different_entries": q(other),
        "passages_of_different_entries_same_group": q(sg),
        "entries_with_2plus_passages": int(len(lowest)),
        # An entry is "spread" when two of its passages are no closer than passages
        # of two unrelated entries are on median.
        "spread_entries": int((lowest <= other_median).sum()),
        "spread_pct_of_multi": round(100 * float((lowest <= other_median).mean()), 1),
        "spread_pct_of_all": round(100 * float((lowest <= other_median).sum()) / len(trace_vectors), 1),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    parser.add_argument("--device", default="auto", choices=("auto", "cpu", "mps", "cuda"))
    parser.add_argument("--share", type=float, default=.25)
    parser.add_argument("--first-share", type=float, default=.4)
    parser.add_argument("--light-quantile", type=float, default=.5)
    parser.add_argument("--min-traces", type=int, default=4)
    parser.add_argument("--max-dominance", type=float, default=.5)
    parser.add_argument("--reps", type=int, default=6)
    args = parser.parse_args()
    os.umask(0o077)
    rng = np.random.default_rng(42)
    args.form_basis = form_basis(args.device)
    traces, vectors, _, _ = cached_dataset(args.dataset)
    vectors = normalize(vectors.astype(np.float64))
    corpus_words = keyword_counts(t.title for t in traces)

    results, samples = {"traces": len(traces)}, {}
    for size, (low, high) in SIZES.items():
        chunk = chunk_data(traces, low, high, args.device)
        counts = np.bincount(chunk["owner"], minlength=len(traces))
        print(f"\n== passages {size}: {len(chunk['texts'])} passages, median {np.median(counts):.0f} "
              f"per entry, max {counts.max()}")
        base_share, base_groups = baseline(vectors, chunk, args)
        mixed = mixedness(vectors, chunk, base_groups, rng)
        print("  passage similarity quantiles (10/25/50/75/90%)")
        for key in ("consecutive_passages_same_entry", "passages_of_different_entries_same_group",
                    "passages_of_different_entries"):
            print(f"    {key:42} {mixed[key]}")
        print(f"  entries whose two passages are as far apart as unrelated entries: "
              f"{mixed['spread_entries']} ({mixed['spread_pct_of_multi']}% of multi-passage entries, "
              f"{mixed['spread_pct_of_all']}% of all)")
        print(f"  by passages per entry [entries, % spread]: {mixed['spread_by_passage_count']}")
        rows = {}
        seg50, seg55, seg60 = segments(.50), segments(.55), segments(.60)
        for name, method in (("baseline", baseline), ("light", light), ("full", full),
                             ("full-masked", full_masked), ("full-knn", full_knn), ("knn-topic", knn_topic),
                             ("seg-0.50", seg50), ("seg-0.55", seg55), ("seg-0.60", seg60)):
            share, groups = method(vectors, chunk, args)
            row = describe(share, chunk, len(traces))
            if name.startswith(("full", "seg")):
                row["dissolved"] = full.dissolved
            if name.startswith("seg"):
                row["points"] = method.points
            row["stability"] = stability(method, vectors, chunk, args, share, rng, args.reps)
            rows[name] = row
            samples[f"{size}/{name}"] = {
                "groups": [{"terms": distinctive_terms(keyword_counts(traces[i].title for i in
                                                                     np.flatnonzero(share[:, g] > 0)),
                                                       corpus_words, len(traces)),
                            "trace_ids": [traces[i].id for i in np.flatnonzero(share[:, g] > 0)],
                            "shares": [round(float(share[i, g]), 2) for i in np.flatnonzero(share[:, g] > 0)]}
                           for g in range(share.shape[1])],
            }
        if size == "300-1200":
            # Which group each passage lands in under the light method, for reading.
            centroids = normalize(np.stack([vectors[m].mean(axis=0) for m in base_groups]))
            samples["passage_groups"] = {
                "trace_ids": [traces[o].id for o in chunk["owner"]],
                "group": (chunk["vectors"] @ centroids.T).argmax(axis=1).tolist(),
                "similarity": [round(float(x), 3) for x in (chunk["vectors"] @ centroids.T).max(axis=1)],
                "start": [traces[o].body.find(c[:60]) for o, c in zip(chunk["owner"], chunk["texts"])],
            }
        print(f"  {'method':12}{'groups':>7}{'grouped%':>10}{'multi%':>8}{'max k':>7}{'size med':>9}"
              f"{'max':>5}{'dom.med':>8}{'dom>40%':>8}{'stab.':>7}{'dissolved':>10}{'points':>8}")
        for name, r in rows.items():
            print(f"  {name:12}{r['groups']:7}{r['grouped_pct']:10}{r['multi_pct']:8}{r['max_groups_per_trace']:7}"
                  f"{r['size_median']:9.0f}{r['size_max']:5}{r['dominance_median'] or 0:8}"
                  f"{r['dominance_over_40pct']:8}{r['stability']:7}{r.get('dissolved', ''):>10}{r.get('points', ''):>8}")
        results[size] = {"mixedness": mixed, "methods": rows}
    out = OUTPUT / "writing-modes"
    (out / "chunk-groups-results.json").write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
    (out / "chunk-groups-samples.json").write_text(json.dumps(samples) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
