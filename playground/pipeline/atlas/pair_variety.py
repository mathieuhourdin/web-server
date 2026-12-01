#!/usr/bin/env python3
"""How pair style and pair count shape a dimension axis (pair_variety_seeds.py).

For six dimensions (two emotions, two topics, two writing forms), four pools of
8 synthetic pairs in different styles (short, long, list, implicit), plus the
served pairs from prod ("orig", exported to JSON with their vectors). For each
pool and for mixed pools of n pairs:

  agreement   rank agreement on all entries between two axes built from
              disjoint pair sets (how much the axis depends on the sentences)
  validity    rank correlation with blind 0-3 ratings of 50 entries
              (llm-labels*.json), raw and controlling for entry length
  transfer    share of the other styles' pairs the axis orders correctly
  consensus   rank agreement with the axis of every other pair
  bias        rank correlation of entry scores with entry length and with
              the served lists ↔ prose axis

Embeds only the synthetic sentences. Writes numbers only (no entry text) to
the gitignored output dir.
"""

import argparse
import json
from pathlib import Path

import numpy as np
from scipy.stats import spearmanr

from atlas import OUTPUT
from dimension_paragraphs import partial
from dimension_round2 import vectors_for
from pair_variety_seeds import PAIRS, STYLES
from writing_modes import cached_dataset

OUT = OUTPUT / "writing-modes"
LABEL_FILES = ("llm-labels.json", "llm-labels-2.json", "llm-labels-3.json")
KIND = {"enthusiasm": "emotion", "tension": "emotion", "work": "topic",
        "friends_social": "topic", "planning": "form", "narrative": "form"}


def unit(v):
    return v / np.linalg.norm(v)


def axis(diffs):
    return unit(np.mean(diffs, axis=0))


def rho(a, b):
    return float(spearmanr(a, b).statistic)


def stratified(pools, n, rng):
    """n pairs spread as evenly as possible over the style pools."""
    per = [n // len(pools) + (i < n % len(pools)) for i in range(len(pools))]
    order = rng.permutation(len(pools))
    return np.concatenate([pools[s][rng.choice(len(pools[s]), per[i], replace=False)]
                           for i, s in zip(range(len(pools)), order) if per[i]])


def split_halves(pools, k, rng, reps):
    """Two disjoint k-pair sets drawn evenly over the given pools."""
    for _ in range(reps):
        shuffled = [p[rng.permutation(len(p))] for p in pools]
        per = [k // len(pools) + (i < k % len(pools)) for i in range(len(pools))]
        order = rng.permutation(len(pools))
        a = np.concatenate([shuffled[s][:per[i]] for i, s in enumerate(order) if per[i]])
        b = np.concatenate([shuffled[s][per[i]:2 * per[i]] for i, s in enumerate(order) if per[i]])
        yield a, b


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    parser.add_argument("prod_pairs", type=Path, help="JSON export of atlas_dimension_pairs with vectors")
    parser.add_argument("--device", default="auto", choices=("auto", "cpu", "mps", "cuda"))
    parser.add_argument("--reps", type=int, default=60)
    args = parser.parse_args()
    rng = np.random.default_rng(0)

    traces, X, _, _ = cached_dataset(args.dataset)
    index = {t.id: i for i, t in enumerate(traces)}
    texts = [s for d in PAIRS.values() for pool in d.values() for pair in pool for s in pair]
    vec = vectors_for(texts, OUT / "variety-vectors.npz", args.device)
    new = {d: {s: np.array([vec[c] - vec[n] for c, n in PAIRS[d][s]]) for s in STYLES} for d in PAIRS}

    prod = json.loads(args.prod_pairs.read_text(encoding="utf-8"))
    def prod_diffs(name, purposes=("build", "validation")):
        return np.array([unit(np.array(r["c"])) - unit(np.array(r["n"])) for r in prod
                         if r["d"] == name and r["purpose"] in purposes])
    orig = {d: prod_diffs(d) for d in PAIRS}
    lists_axis = axis(prod_diffs("list_notes", ("build",)))

    review = json.loads((OUT / "blind-review.json").read_text(encoding="utf-8"))
    rows = [index[c["trace_id"]] for c in review]
    labels = {}
    for name in LABEL_FILES:
        rated = json.loads((OUT / name).read_text(encoding="utf-8"))
        for j, key in enumerate(rated["keys"]):
            labels[key] = np.array([rated["labels"][str(c["case"])][j] for c in review])
    length_all = np.log([len(t.body) for t in traces])
    length = length_all[rows]
    lists = X @ lists_axis

    def validity(a, name):
        s = X[rows] @ a
        return rho(labels[name], s), partial(labels[name], s, length)

    results = {}
    for d in PAIRS:
        y = labels[d]
        print(f"\n== {d} ({KIND[d]}; {int((y >= 2).sum())}/50 rated 2-3)")
        pools = {**new[d], "orig": orig[d]}
        everything = np.concatenate(list(pools.values()))
        res = {"pools": {}, "curve": {}}
        print(f"  {'pool':9}{'pairs':>6}{'pairCos':>8}{'|diff|':>7}{'agree 4v4':>10}{'→8v8':>6}"
              f"{'valid':>7}{'valid|len':>10}{'transfer':>9}{'consensus':>10}{'~length':>8}{'~lists':>7}")
        for s, P in pools.items():
            U = np.array([unit(x) for x in P])
            cos = (U @ U.T).sum() - len(P)
            k = min(4, len(P) // 2)
            agree = np.mean([rho(X @ axis(a), X @ axis(b)) for a, b in split_halves([P], k, rng, args.reps)])
            a = axis(P)
            others = np.concatenate([q for t, q in new[d].items() if t != s])
            rest = np.concatenate([q for t, q in pools.items() if t != s])
            row = {
                "pairs": len(P), "pair_cos": cos / (len(P) * (len(P) - 1)),
                "diff_norm": float(np.linalg.norm(P, axis=1).mean()),
                "agree_half": agree, "agree_half_k": k,
                # Spearman-Brown: two halves of k → two sets of 8
                "agree_8": (8 / k) * agree / (1 + (8 / k - 1) * agree),
                "validity": validity(a, d),
                "transfer": float(np.mean(others @ a > 0)),
                "consensus": rho(X @ a, X @ axis(rest)),
                "length": rho(X @ a, length_all), "lists": rho(X @ a, lists),
            }
            res["pools"][s] = row
            print(f"  {s:9}{len(P):6}{row['pair_cos']:8.2f}{row['diff_norm']:7.2f}{agree:10.2f}"
                  f"{row['agree_8']:6.2f}{row['validity'][0]:7.2f}{row['validity'][1]:10.2f}"
                  f"{row['transfer']:9.0%}{row['consensus']:10.2f}{row['length']:8.2f}{row['lists']:7.2f}")

        # Pair count: mixed draws spread over the four new styles; vs one style.
        mixed = list(new[d].values())
        full = axis(everything)
        print(f"  {'n':>4}{'agree nvn':>11}{'valid mixed':>13}{'valid 1-style':>15}{'~all pairs':>12}")
        for n in (1, 2, 4, 8, 16):
            ag = np.mean([rho(X @ axis(a), X @ axis(b)) for a, b in split_halves(mixed, n, rng, args.reps)])
            draws = [stratified(mixed, n, rng) for _ in range(args.reps)]
            v = [validity(axis(P), d)[0] for P in draws]
            single = [validity(axis(new[d][s][rng.choice(8, n, replace=False)]), d)[0]
                      for s in STYLES for _ in range(args.reps // 4)] if n <= 8 else []
            full_r = np.mean([rho(X @ axis(P), X @ full) for P in draws])
            res["curve"][n] = {"agree": ag, "validity": float(np.mean(v)), "validity_sd": float(np.std(v)),
                               "validity_single_style": float(np.mean(single)) if single else None,
                               "vs_all": full_r}
            print(f"  {n:4}{ag:11.2f}{np.mean(v):9.2f}±{np.std(v):.2f}"
                  f"{(f'{np.mean(single):15.2f}' if single else ' ' * 15)}{full_r:12.2f}")
        res["all_validity"] = validity(full, d)
        print(f"  all {len(everything)} pairs: validity {res['all_validity'][0]:.2f} "
              f"(length-controlled {res['all_validity'][1]:.2f})")
        results[d] = res

    print("\n== averages over the six dimensions")
    for s in (*STYLES, "orig"):
        p = [results[d]["pools"][s] for d in PAIRS]
        print(f"  {s:9} agree→8 {np.mean([x['agree_8'] for x in p]):.2f}  validity {np.mean([x['validity'][0] for x in p]):.2f}"
              f"  transfer {np.mean([x['transfer'] for x in p]):.0%}  consensus {np.mean([x['consensus'] for x in p]):.2f}"
              f"  ~length {np.mean([x['length'] for x in p]):+.2f}  ~lists {np.mean([x['lists'] for x in p]):+.2f}")
    for n in (1, 2, 4, 8, 16):
        c = [results[d]["curve"][n] for d in PAIRS]
        single = [x["validity_single_style"] for x in c if x["validity_single_style"] is not None]
        print(f"  n={n:2} agree {np.mean([x['agree'] for x in c]):.2f}  validity mixed {np.mean([x['validity'] for x in c]):.2f}"
              + (f"  one style {np.mean(single):.2f}" if single else ""))
    print(f"  all pairs: validity {np.mean([results[d]['all_validity'][0] for d in PAIRS]):.2f}")
    (OUT / "pair-variety-results.json").write_text(json.dumps(results, indent=1, default=float) + "\n",
                                                   encoding="utf-8")


if __name__ == "__main__":
    main()
