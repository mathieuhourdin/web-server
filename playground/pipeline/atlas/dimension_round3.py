#!/usr/bin/env python3
"""Round 3: check the exploratory dimensions against blind ratings, with chunks,
and measure how each chunk aggregation depends on entry length.

1. On the 50 blind-review entries: partial Spearman (given length) and "any
   chunk" AUC (rating >= 2) for the whole-entry vector and a few chunk
   aggregations, for every round-3 dimension (llm-labels-3.json).
2. On the whole corpus: Spearman between each aggregation and entry length,
   per dimension, for sentence-packed 300-1200 chunks. A score that rises with
   length would skew rankings and percentiles toward long entries.

Local only; chunk vectors are cached in the gitignored output directory.
"""

import argparse
import json
import os
from pathlib import Path

import numpy as np
from scipy.stats import spearmanr
from sklearn.metrics import roc_auc_score
from sklearn.preprocessing import normalize

from atlas import MODEL_DIR, MODEL_REVISION, OUTPUT, embed, load_model
from dimension_candidates import axis_of
from dimension_chunking import aggregate, llm, pack, sentences
from dimension_paragraphs import axes as round1_axes, partial
from dimension_round2 import TARGETS, vectors_for
from dimension_round2_seeds import REUSED, ROUND2
from dimension_round3_seeds import ROUND3
from writing_modes import cached_dataset

AGGS = ("mean", "max", "top25", "softmax")


def load_cache(paths):
    known = {}
    for path in paths:
        if path.exists():
            with np.load(path, allow_pickle=False) as c:
                if c["model_revision"].item() == MODEL_REVISION:
                    known.update(zip(c["texts"].tolist(), c["vectors"], strict=True))
    return known


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    parser.add_argument("--device", default="auto", choices=("auto", "cpu", "mps", "cuda"))
    args = parser.parse_args()
    os.umask(0o077)
    out = OUTPUT / "writing-modes"
    traces, vectors, _, _ = cached_dataset(args.dataset)
    index = {t.id: i for i, t in enumerate(traces)}

    # Axes for every served dimension we can name.
    r3vec = vectors_for([s for d in ROUND3.values() for p in d["build"] + d["validation"] for s in p],
                        out / "round3-vectors.npz", args.device)
    axes = {name: axis_of(d["build"], r3vec) for name, d in ROUND3.items()}
    wins = {name: f"{sum(float((r3vec[a] - r3vec[b]) @ axes[name]) > 0 for a, b in d['validation'])}"
                  f"/{len(d['validation'])}" for name, d in ROUND3.items()}
    old = {k: a for k, a in round1_axes().items() if "(" not in k}
    seeds = REUSED | ROUND2
    svec = vectors_for([s for d in seeds.values() for p in d["build"] + d["validation"] for s in p],
                       out / "round2-vectors.npz", args.device)
    for name in ("past", "future", "narrative", "tension", "relational", "curiosity"):
        old[TARGETS[name][0]] = axis_of(seeds[name]["build"], svec)
    every = {**{f"r1/2 {k}": v for k, v in old.items()}, **axes}

    # ---- 1. blind check on the review entries ----------------------------------
    review = json.loads((out / "blind-review.json").read_text(encoding="utf-8"))
    ratings = json.loads((out / "llm-labels-3.json").read_text(encoding="utf-8"))
    labels = {k: np.array([ratings["labels"][str(c["case"])][j] for c in review])
              for j, k in enumerate(ratings["keys"])}
    bodies = [traces[index[c["trace_id"]]].body for c in review]
    whole = vectors[[index[c["trace_id"]] for c in review]]
    length = np.log([len(b) for b in bodies])
    anchors = json.loads((out / "llm-segments.json").read_text(encoding="utf-8"))["anchors"]
    known = load_cache([out / "paragraph-vectors.npz", out / "chunk-vectors.npz"])
    chunkers = {
        "split": [pack(sentences(b), 300, 1200) for b in bodies],
        "sentence": [sentences(b) for b in bodies],
        "llm": [llm(b, anchors[str(c["case"])]) for b, c in zip(bodies, review)],
    }
    missing = {x for cs in chunkers.values() for chunks in cs for x in chunks} - set(known)
    assert not missing, f"{len(missing)} chunks missing; run dimension_chunking.py first"

    combos = [("split", "top25"), ("split", "max"), ("split", "softmax"), ("sentence", "softmax"), ("llm", "top25")]
    print(f"{'dimension':16}{'valid':>6}{'n≥2':>5}{'whole':>7}" + "".join(f"{c + ':' + a:>15}" for c, a in combos)
          + f"{'AUC whole':>11}{'AUC split:top25':>17}")
    results = {}
    for name, axis in axes.items():
        y = labels[name]
        row = {"validation": wins[name], "present": int((y >= 2).sum()),
               "whole": partial(y, whole @ axis, length)}
        series = {"whole": whole @ axis}
        for cname, agg in combos:
            per = [np.array([known[x] @ axis for x in chunks]) for chunks in chunkers[cname]]
            flat = np.concatenate(per)
            ref = (flat.std() or 1e-6, np.percentile(flat, 75))
            s = np.array([aggregate(p, np.array([len(x) for x in ch], float), ref)[agg]
                          for p, ch in zip(per, chunkers[cname])])
            series[f"{cname}:{agg}"] = s
            row[f"{cname}:{agg}"] = partial(y, s, length)
        present = y >= 2
        ok = 3 <= present.sum() <= 47
        row["auc_whole"] = roc_auc_score(present, series["whole"]) if ok else None
        row["auc_split_top25"] = roc_auc_score(present, series["split:top25"]) if ok else None
        results[name] = row
        fmt = lambda v: f"{v:.2f}" if v is not None else "  –"
        print(f"{name:16}{row['validation']:>6}{row['present']:5}{row['whole']:7.2f}"
              + "".join(f"{row[f'{c}:{a}']:15.2f}" for c, a in combos)
              + f"{fmt(row['auc_whole']):>11}{fmt(row['auc_split_top25']):>17}")
    for col in ["whole"] + [f"{c}:{a}" for c, a in combos]:
        vals = [r[col] for r in results.values()]
        print(f"  mean {col:18} {np.mean(vals):.2f}   ≥0.3: {sum(v >= 0.3 for v in vals)}/{len(vals)}")

    # ---- 2. length dependence on the whole corpus --------------------------------
    path = out / "corpus-chunk-vectors.npz"
    corpus_chunks = [pack(sentences(t.body), 300, 1200) for t in traces]
    cache = load_cache([path, out / "chunk-vectors.npz"])
    todo = [x for x in dict.fromkeys(c for cs in corpus_chunks for c in cs) if x not in cache]
    if todo:
        model, device = load_model(MODEL_DIR, args.device, min(4, os.cpu_count() or 1))
        print(f"\nEmbedding {len(todo)} corpus chunks on {device} (local only)", flush=True)
        cache.update(zip(todo, normalize(embed(model, todo, 16).astype(np.float64)), strict=True))
        np.savez_compressed(path, model_revision=MODEL_REVISION, texts=np.asarray(list(cache)),
                            vectors=np.stack(list(cache.values())))
    lengths = np.log([len(t.body) for t in traces])
    nchunks = np.array([len(c) for c in corpus_chunks])
    print(f"\ncorpus: {len(traces)} traces, {nchunks.sum()} chunks, median {np.median(nchunks):.0f}, "
          f"max {nchunks.max()}; Spearman of each score with log length, over {len(every)} dimensions")
    dependence = {a: [] for a in ("whole", *AGGS, "top25 adj.", "max adj.")}
    for name, axis in every.items():
        per = [np.array([cache[x] @ axis for x in cs]) for cs in corpus_chunks]
        flat = np.concatenate(per)
        ref = (flat.std() or 1e-6, np.percentile(flat, 75))
        agg = {a: np.array([aggregate(p, np.ones(len(p)), ref)[a] for p in per]) for a in AGGS}
        agg["whole"] = vectors @ axis
        # Adjustment: remove what the number of chunks alone predicts.
        logn = np.log(nchunks)
        for a in ("top25", "max"):
            fit = np.polyfit(logn, agg[a], 1)
            agg[f"{a} adj."] = agg[a] - np.polyval(fit, logn)
        for a, s in agg.items():
            dependence[a].append(float(spearmanr(s, lengths).statistic))
    print(f"{'aggregation':14}{'median ρ':>10}{'median |ρ|':>12}{'max |ρ|':>9}{'|ρ|>0.3':>9}")
    for a, rs in dependence.items():
        rs = np.array(rs)
        print(f"{a:14}{np.median(rs):10.2f}{np.median(abs(rs)):12.2f}{abs(rs).max():9.2f}"
              f"{int((abs(rs) > 0.3).sum()):6}/{len(rs)}")
    (out / "round3-results.json").write_text(json.dumps(
        {"blind": results, "length_dependence": {a: dict(zip(every, rs)) for a, rs in dependence.items()}},
        indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
