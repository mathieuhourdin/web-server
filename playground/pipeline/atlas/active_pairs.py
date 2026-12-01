#!/usr/bin/env python3
"""Evaluate pair sets for the active writing dimensions.

  dev      50 blind-rated entries (llm-labels*.json); used while designing pairs
  holdout  40 other blind-rated entries (holdout-labels.json); checked once at the end

Prints, per dimension and pair set: validity (rank correlation with the ratings,
raw and controlling for entry length), stability (agreement of two disjoint
4-pair axes, projected to the set's size), validation wins, and the other dev
ratings the axis follows most (confounds). Numbers only, no entry text.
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
ACTIVE = ("emotional_load", "contentment", "insight", "doubt", "accomplishment", "future", "past", "narrative")
DEV_KEY = {"emotional_load": "distress"}
ORTHOGONAL = {"accomplishment": "emotional_load"}


def unit(v):
    return v / np.linalg.norm(v)


def rho(a, b):
    return float(spearmanr(a, b).statistic)


def load_labels(review, files):
    labels = {}
    for name in files:
        rated = json.loads((OUT / name).read_text(encoding="utf-8"))
        for j, key in enumerate(rated["keys"]):
            labels[key] = np.array([rated["labels"][str(c["case"])][j] for c in review])
    return labels


def prod_sets(path):
    sets = {}
    for r in json.loads(Path(path).read_text(encoding="utf-8")):
        if r["d"] in ACTIVE:
            d = unit(np.array(r["c"])) - unit(np.array(r["n"]))
            sets.setdefault(r["d"], {"build": [], "validation": []})[r["purpose"]].append(d)
    return {k: {p: np.array(v) for p, v in s.items()} for k, s in sets.items()}


def text_sets(module, device):
    seeds = __import__(module).PAIRS
    texts = [s for d in seeds.values() for p in d.values() for pair in p for s in pair]
    vec = vectors_for(texts, OUT / "active-pairs-vectors.npz", device)
    return {d: {p: np.array([vec[c] - vec[n] for c, n in pairs]) for p, pairs in s.items()}
            for d, s in seeds.items()}


def axis(sets, name):
    a = unit(sets[name]["build"].mean(axis=0))
    ref = ORTHOGONAL.get(name)
    if ref and ref in sets:
        r = unit(sets[ref]["build"].mean(axis=0))
        a = unit(a - (a @ r) * r)
    return a


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    parser.add_argument("prod_pairs", type=Path)
    parser.add_argument("--sets", nargs="*", default=[], help="seed modules with PAIRS")
    parser.add_argument("--holdout", action="store_true")
    parser.add_argument("--keep-prod", nargs="*", default=[], help="dimensions kept on served pairs")
    parser.add_argument("--device", default="auto")
    args = parser.parse_args()
    rng = np.random.default_rng(0)
    traces, X, _, _ = cached_dataset(args.dataset)
    index = {t.id: i for i, t in enumerate(traces)}
    dev = json.loads((OUT / "blind-review.json").read_text(encoding="utf-8"))
    dev_rows = [index[c["trace_id"]] for c in dev]
    dev_labels = load_labels(dev, ("llm-labels.json", "llm-labels-2.json", "llm-labels-3.json"))
    hold = json.loads((OUT / "holdout-review.json").read_text(encoding="utf-8"))
    hold_rows = [index[c["trace_id"]] for c in hold]
    hold_labels = load_labels(hold, ("holdout-labels.json",)) if args.holdout else {}
    log_len = np.log([len(t.body) for t in traces])

    sets = {"prod": prod_sets(args.prod_pairs)}
    for module in args.sets:
        sets[module] = text_sets(module, args.device)
        # The new pairs plus the served build pairs, validated on the new validation pairs.
        sets[f"{module}+prod"] = {d: {"build": np.concatenate([s["build"], sets["prod"][d]["build"]]),
                                      "validation": s["validation"]} for d, s in sets[module].items()}
        if args.keep_prod:
            # Chosen mix: the merged set, except dimensions kept on their served pairs.
            sets["final"] = {d: (sets["prod"][d] if d in args.keep_prod else s)
                             for d, s in sets[f"{module}+prod"].items()}
            extra = __import__(module).SERVED_STYLE_EXTRA
            vec = vectors_for([t for p in extra.values() for pair in p for t in pair],
                              OUT / "active-pairs-vectors.npz", args.device)
            sets["final+extra"] = {d: ({"build": np.concatenate([sets["prod"][d]["build"],
                                                                 [vec[c] - vec[n] for c, n in extra[d]]]),
                                        "validation": sets["prod"][d]["validation"]} if d in extra else s)
                                   for d, s in sets["final"].items()}
            # What the round-4 migration serves: extra pairs for accomplishment only.
            sets["served round 4"] = {**sets["final"], "accomplishment": sets["final+extra"]["accomplishment"]}
    summary = {}
    for name in ACTIVE:
        y = dev_labels[DEV_KEY.get(name, name)]
        print(f"\n== {name}")
        for set_name, s in sets.items():
            if name not in s:
                continue
            a = axis(s, name)
            B = s[name]["build"]
            score = X[dev_rows] @ a
            k = min(4, len(B) // 2)
            halves = [rng.permutation(len(B)) for _ in range(60)]
            agree = np.mean([rho(X @ unit(B[p[:k]].mean(0)), X @ unit(B[p[k:2 * k]].mean(0))) for p in halves])
            m = len(B) / k
            projected = m * agree / (1 + (m - 1) * agree)
            V = s[name]["validation"]
            wins = int((V @ a > 0).sum())
            conf = sorted(((rho(dev_labels[k2], score), k2) for k2 in dev_labels
                           if k2 != DEV_KEY.get(name, name) and dev_labels[k2].std() > 0),
                          key=lambda t: -abs(t[0]))[:3]
            row = {"dev": rho(y, score), "dev_len": partial(y, score, log_len[dev_rows]),
                   "stability": projected, "pairs": len(B)}
            line = (f"  {set_name:22} pairs {len(B):2}  dev {row['dev']:+.2f} (len {row['dev_len']:+.2f})"
                    f"  stability {projected:.2f}  valid {wins}/{len(V)}")
            if args.holdout:
                h = X[hold_rows] @ a
                row["holdout"] = rho(hold_labels[name], h)
                row["holdout_len"] = partial(hold_labels[name], h, log_len[hold_rows])
                line += f"  holdout {row['holdout']:+.2f} (len {row['holdout_len']:+.2f})"
            line += "  follows " + ", ".join(f"{k2} {r:+.2f}" for r, k2 in conf)
            print(line)
            summary.setdefault(set_name, {})[name] = row
    print("\n== means")
    for set_name, rows in summary.items():
        keys = ["dev", "dev_len", "stability"] + (["holdout", "holdout_len"] if args.holdout else [])
        print(f"  {set_name:22} " + "  ".join(f"{k} {np.mean([r[k] for r in rows.values()]):+.2f}" for k in keys))
    (OUT / "active-pairs-results.json").write_text(json.dumps(summary, indent=1) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
