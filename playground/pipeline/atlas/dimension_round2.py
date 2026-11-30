#!/usr/bin/env python3
"""Round 2: test new candidate dimensions against blind ratings.

Embeds only the synthetic seed sentences (traces and passages come from the
existing caches), then for each candidate reports held-out validation wins,
leave-one-out stability, and partial Spearman correlation with the blind
round-2 ratings given length, for the whole-entry vector and for the
top-quarter passages, with and without the emotional load removed. Also
reports overlap with the five active dimensions.
"""

import argparse
import json
import os
from pathlib import Path

import numpy as np
from scipy.stats import spearmanr
from sklearn.preprocessing import normalize

from atlas import MODEL_DIR, MODEL_REVISION, OUTPUT, embed, load_model
from dimension_candidates import axis_of
from dimension_paragraphs import axes as round1_axes, partial, passages
from dimension_round2_seeds import REUSED, ROUND2
from writing_modes import cached_dataset, unit

# candidate -> (rated key, sign); bipolar axes are checked against their pole A.
TARGETS = {
    "relational": ("relational", 1), "others_minds": ("relational", 1),
    "past": ("past", 1), "future": ("future", 1), "time_orientation": ("past", 1),
    "narrative": ("narrative", 1), "tension": ("tension", 1), "curiosity": ("curiosity", 1),
    "gratitude": ("gratitude", 1), "gratitude_casual": ("gratitude", 1),
    "fatigue": ("fatigue", 1), "rumination": ("rumination", 1),
}
ACTIVE = ("distress", "contentment", "insight", "doubt", "accomplishment")


def vectors_for(texts, path, device):
    known = {}
    if path.exists():
        with np.load(path, allow_pickle=False) as cached:
            if cached["model_revision"].item() == MODEL_REVISION:
                known = dict(zip(cached["texts"].tolist(), cached["vectors"], strict=True))
    missing = [t for t in dict.fromkeys(texts) if t not in known]
    if missing:
        model, active = load_model(MODEL_DIR, device, min(4, os.cpu_count() or 1))
        print(f"Embedding {len(missing)} synthetic sentences on {active}; 0 traces", flush=True)
        known.update(zip(missing, normalize(embed(model, missing, 16).astype(np.float64)), strict=True))
        np.savez_compressed(path, model_revision=MODEL_REVISION, texts=np.asarray(list(known)),
                            vectors=np.stack(list(known.values())))
    return known


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    parser.add_argument("--device", default="auto", choices=("auto", "cpu", "mps", "cuda"))
    args = parser.parse_args()
    os.umask(0o077)
    out = OUTPUT / "writing-modes"
    candidates = REUSED | ROUND2
    vec = vectors_for([s for d in candidates.values() for p in d["build"] + d["validation"] for s in p],
                      out / "round2-vectors.npz", args.device)

    traces, vectors, _, _ = cached_dataset(args.dataset)
    index = {t.id: i for i, t in enumerate(traces)}
    review = json.loads((out / "blind-review.json").read_text(encoding="utf-8"))
    ratings = json.loads((out / "llm-labels-2.json").read_text(encoding="utf-8"))
    labels = {k: np.array([ratings["labels"][str(c["case"])][j] for c in review])
              for j, k in enumerate(ratings["keys"])}
    entries = [traces[index[c["trace_id"]]] for c in review]
    whole = vectors[[index[c["trace_id"]] for c in review]]
    length = np.log([len(t.body) for t in entries])
    chunks = [passages(t.body) for t in entries]
    with np.load(out / "paragraph-vectors.npz", allow_pickle=False) as cached:
        para = dict(zip(cached["texts"].tolist(), cached["vectors"], strict=True))

    old = round1_axes()
    load = old["distress"]
    orth = lambda a: unit(a - (a @ load) * load)

    def scores(axis):
        per = [np.array([para[c] @ axis for c in cs]) for cs in chunks]
        top = np.array([np.sort(p)[-max(1, len(p) // 4):].mean() for p in per])
        return whole @ axis, top

    print(f"{'candidate':18}{'valid':>7}{'loo':>6}{'whole':>7}{'top25':>7}{'w/o load':>9}{'top w/o':>8}"
          f"{'ρ len':>7}   closest active axis (cosine)")
    report = {}
    for name, d in candidates.items():
        key, sign = TARGETS[name]
        axis = axis_of(d["build"], vec)
        wins = sum(float((vec[a] - vec[b]) @ axis) > 0 for a, b in d["validation"])
        raw = vectors @ axis
        loo = min(float(spearmanr(raw, vectors @ axis_of(d["build"][:i] + d["build"][i + 1:], vec)).statistic)
                  for i in range(len(d["build"])))
        w, t = scores(axis)
        wo, to = scores(orth(axis))
        closest = max((round(float(axis @ old[a]), 2), a) for a in ACTIVE)
        r = dict(rated=key, validation=f"{wins}/{len(d['validation'])}", loo=round(loo, 2),
                 whole=round(sign * partial(labels[key], w, length), 2),
                 top25=round(sign * partial(labels[key], t, length), 2),
                 whole_no_load=round(sign * partial(labels[key], wo, length), 2),
                 top25_no_load=round(sign * partial(labels[key], to, length), 2),
                 length_rho=round(float(spearmanr(raw, np.log1p([len(x.body) for x in traces])).statistic), 2),
                 closest_active=closest,
                 # how much the axis already overlaps the emotional load
                 load_cosine=round(float(axis @ load), 2))
        report[name] = r
        print(f"{name:18}{r['validation']:>7}{r['loo']:6.2f}{r['whole']:7.2f}{r['top25']:7.2f}"
              f"{r['whole_no_load']:9.2f}{r['top25_no_load']:8.2f}{r['length_rho']:7.2f}   {closest}")

    # Redundancy among the new axes on the full corpus.
    names = list(candidates)
    raws = {n: vectors @ axis_of(candidates[n]["build"], vec) for n in names}
    pairs = sorted(((round(float(spearmanr(raws[a], raws[b]).statistic), 2), a, b)
                    for i, a in enumerate(names) for b in names[i + 1:]), reverse=True)
    print("\nmost correlated candidate pairs on all traces:", pairs[:6])
    (out / "round2-results.json").write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n",
                                             encoding="utf-8")


if __name__ == "__main__":
    main()
