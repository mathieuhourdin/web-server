#!/usr/bin/env python3
"""Evaluate candidate sentence pairs for any writing dimensions.

Inputs: a JSON export of the served pairs (atlas_dimension_pairs with texts and
vectors, see ops/writing-atlas/README.md) and one or more seed modules exposing
PAIRS = {dimension: {"build": [(clear, neutral)], "validation": [...]}}.

For each dimension it compares three pair sets: the served pairs ("prod"), the
candidates alone ("new") and both together ("merged"), on:
  dev       rank correlation with blind 0-3 ratings of 50 entries
            (llm-labels*.json), raw and controlling for entry length
  holdout   the same on 40 other entries (holdout-labels*.json), meant to be
            read once, after the choice is made on dev
  stability agreement of two disjoint 4-pair axes, projected to the set size
  follows   the other dev ratings the axis tracks most (confounds)

Choice rule, applied on dev only: the set with the best dev correlation, unless
it is less stable than the served one; the holdout then confirms or vetoes
(a drop of more than 0.10 against prod keeps prod). Numbers only, no entry text.
"""

import argparse
import json
from pathlib import Path

import numpy as np
from scipy.stats import spearmanr

from atlas import OUTPUT
from dimension_paragraphs import partial
from dimension_round2 import vectors_for
from writing_modes import cached_dataset

OUT = OUTPUT / "writing-modes"
DEV_FILES = ("llm-labels.json", "llm-labels-2.json", "llm-labels-3.json")
HOLDOUT_FILES = ("holdout-labels.json", "holdout-labels-5.json")
DEV_KEY = {"emotional_load": "distress"}  # rated under its rubric name


def unit(v):
    return v / np.linalg.norm(v)


def rho(a, b):
    return float(spearmanr(a, b).statistic)


def load_labels(review, files):
    labels = {}
    for name in files:
        path = OUT / name
        if not path.exists():
            continue
        rated = json.loads(path.read_text(encoding="utf-8"))
        for j, key in enumerate(rated["keys"]):
            labels[key] = np.array([rated["labels"][str(c["case"])][j] for c in review])
    return labels


def served(path):
    sets, orth = {}, {}
    for r in json.loads(Path(path).read_text(encoding="utf-8")):
        d = unit(np.array(r["c"])) - unit(np.array(r["n"]))
        sets.setdefault(r["d"], {"build": [], "validation": []})[r["purpose"]].append(d)
        orth[r["d"]] = r["orth"]
    return {k: {p: np.array(v) for p, v in s.items()} for k, s in sets.items()}, orth


def candidates(modules, device):
    pairs = {}
    for module in modules:
        pairs.update(__import__(module).PAIRS)
    texts = [s for d in pairs.values() for p in d.values() for pair in p for s in pair]
    vec = vectors_for(texts, OUT / "dimension-pairs-vectors.npz", device)
    return {d: {p: np.array([vec[c] - vec[n] for c, n in v]) for p, v in s.items()} for d, s in pairs.items()}


def axis(build, reference=None):
    a = unit(build.mean(axis=0))
    if reference is not None:
        r = unit(reference.mean(axis=0))
        a = unit(a - (a @ r) * r)
    return a


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    parser.add_argument("served_pairs", type=Path)
    parser.add_argument("--sets", nargs="+", required=True, help="seed modules with PAIRS")
    parser.add_argument("--dims", nargs="*", help="default: every dimension in the seed modules")
    parser.add_argument("--holdout", action="store_true", help="also report the holdout (read once)")
    parser.add_argument("--device", default="auto")
    args = parser.parse_args()
    rng = np.random.default_rng(0)
    traces, X, _, _ = cached_dataset(args.dataset)
    index = {t.id: i for i, t in enumerate(traces)}
    log_len = np.log([len(t.body) for t in traces])
    dev = json.loads((OUT / "blind-review.json").read_text(encoding="utf-8"))
    dev_rows = [index[c["trace_id"]] for c in dev]
    dev_labels = load_labels(dev, DEV_FILES)
    hold = json.loads((OUT / "holdout-review.json").read_text(encoding="utf-8"))
    hold_rows = [index[c["trace_id"]] for c in hold]
    hold_labels = load_labels(hold, HOLDOUT_FILES) if args.holdout else {}

    prod, orth = served(args.served_pairs)
    new = candidates(args.sets, args.device)
    dims = args.dims or list(new)
    results = {}
    for name in dims:
        key = DEV_KEY.get(name, name)
        if key not in dev_labels:
            print(f"\n== {name}: no dev ratings, skipped")
            continue
        ref = orth.get(name)
        options = {"prod": prod[name]["build"], "new": new[name]["build"],
                   "merged": np.concatenate([new[name]["build"], prod[name]["build"]])}
        print(f"\n== {name} ({int((dev_labels[key] >= 2).sum())}/50 dev rated 2-3"
              + (f"; orthogonal to {ref}" if ref else "") + ")")
        rows = {}
        for option, B in options.items():
            reference = prod[ref]["build"] if ref else None
            a = axis(B, reference)
            score = X[dev_rows] @ a
            k = min(4, len(B) // 2)
            agree = np.mean([rho(X @ unit(B[p[:k]].mean(0)), X @ unit(B[p[k:2 * k]].mean(0)))
                             for p in (rng.permutation(len(B)) for _ in range(60))])
            m = len(B) / k
            row = {"pairs": len(B), "dev": rho(dev_labels[key], score),
                   "dev_len": partial(dev_labels[key], score, log_len[dev_rows]),
                   "stability": m * agree / (1 + (m - 1) * agree)}
            follows = sorted(((rho(dev_labels[o], score), o) for o in dev_labels
                              if o != key and dev_labels[o].std() > 0), key=lambda t: -abs(t[0]))[:3]
            line = (f"  {option:7} pairs {len(B):2}  dev {row['dev']:+.2f} (len {row['dev_len']:+.2f})"
                    f"  stability {row['stability']:.2f}")
            if name in hold_labels:
                h = X[hold_rows] @ a
                row["holdout"] = rho(hold_labels[name], h)
                line += f"  holdout {row['holdout']:+.2f}"
            print(line + "  follows " + ", ".join(f"{o} {r:+.2f}" for r, o in follows))
            rows[option] = row
        stable = [o for o in rows if rows[o]["stability"] >= rows["prod"]["stability"] - 1e-9]
        choice = max(stable, key=lambda o: rows[o]["dev"])
        if "holdout" in rows["prod"] and rows[choice]["holdout"] < rows["prod"]["holdout"] - 0.10:
            choice = "prod"
        print(f"  -> {choice}")
        results[name] = {"options": rows, "choice": choice}
    print("\n== choices")
    for name, r in results.items():
        c, p = r["options"][r["choice"]], r["options"]["prod"]
        print(f"  {name:16} {r['choice']:7} dev {p['dev']:+.2f} -> {c['dev']:+.2f}"
              + (f"  holdout {p['holdout']:+.2f} -> {c['holdout']:+.2f}" if "holdout" in c else "")
              + f"  stability {p['stability']:.2f} -> {c['stability']:.2f}")
    (OUT / "dimension-pairs-results.json").write_text(json.dumps(results, indent=1) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
