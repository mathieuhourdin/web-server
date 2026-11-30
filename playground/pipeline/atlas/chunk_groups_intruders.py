#!/usr/bin/env python3
"""Blind intruder test for the passage-grouping methods (chunk_groups.py).

For each method, sample groups; show five excerpts from members plus one
from a member of another group of the same method, shuffled. A rater who
finds the intruder easily is looking at a coherent group. Items from all
methods are mixed and the method is hidden.

  make:   writes intruder-items.md (to rate) and intruder-key.json (answers)
  score:  reads intruder-answers.json {"item": excerpt_number} and reports
          the hit rate per method.

Every excerpt is the member's passage closest to its group centroid (the
passage a client would highlight). Files stay in the gitignored output dir.
"""

import argparse
import json
import os
from pathlib import Path

import numpy as np
from sklearn.preprocessing import normalize

from atlas import OUTPUT
from chunk_groups import SIZES, chunk_data
from writing_modes import cached_dataset

OUT = OUTPUT / "writing-modes"
EXCERPT = 260


def excerpt(text):
    text = " ".join(text.split())
    return text if len(text) <= EXCERPT else text[:EXCERPT].rsplit(" ", 1)[0] + " …"


def make(args):
    traces, _, _, _ = cached_dataset(args.dataset)
    index = {t.id: i for i, t in enumerate(traces)}
    samples = json.loads((OUT / "chunk-groups-samples.json").read_text(encoding="utf-8"))
    chunks = {size: chunk_data(traces, *SIZES[size], "auto") for size in {m.split("/")[0] for m in args.methods}}
    rng = np.random.default_rng(args.seed)
    items = []
    for method in args.methods:
        chunk = chunks[method.split("/")[0]]
        groups = [g for g in samples[method]["groups"] if len(g["trace_ids"]) >= 6]
        members = [[index[t] for t in g["trace_ids"]] for g in groups]
        # Centroid of the passages each group draws on: its members' passages.
        centroids = []
        for m in members:
            idx = np.flatnonzero(np.isin(chunk["owner"], m))
            centroids.append(normalize(chunk["vectors"][idx].mean(axis=0, keepdims=True))[0])

        def best_passage(trace, g, chunk=chunk, centroids=centroids):
            idx = np.flatnonzero(chunk["owner"] == trace)
            return chunk["texts"][idx[np.argmax(chunk["vectors"][idx] @ centroids[g])]]

        for g in rng.choice(len(groups), min(args.groups, len(groups)), replace=False):
            inside = rng.choice(members[g], 5, replace=False)
            other = rng.choice([h for h in range(len(groups)) if h != g])
            # The intruder must not also belong to this group (multi-membership).
            candidates = [t for t in members[other] if t not in members[g]]
            intruder = rng.choice(candidates)
            texts = [excerpt(best_passage(t, g)) for t in inside] + [excerpt(best_passage(intruder, other))]
            order = rng.permutation(6)
            items.append({"method": method, "group": int(g), "texts": [texts[i] for i in order],
                          "intruder": int(np.flatnonzero(order == 5)[0]) + 1})
    order = rng.permutation(len(items))
    items = [items[i] for i in order]
    lines = ["# Intruder test", "",
             "Each item shows six excerpts. Five come from one group, one from another group.",
             "Answer with the number of the excerpt that does not belong.", ""]
    for n, item in enumerate(items, 1):
        lines += [f"## Item {n}", ""] + [f"{k}. {t}" for k, t in enumerate(item["texts"], 1)] + [""]
    (OUT / "intruder-items.md").write_text("\n".join(lines), encoding="utf-8")
    (OUT / "intruder-key.json").write_text(json.dumps(
        [{"item": n, "method": it["method"], "group": it["group"], "intruder": it["intruder"]}
         for n, it in enumerate(items, 1)], indent=1) + "\n", encoding="utf-8")
    print(f"{len(items)} items written to {OUT / 'intruder-items.md'}")


def additions(args):
    """Light method: does a passage added to a group fit it better than a passage of
    another group? Context = three original members; A/B = the addition and a decoy."""
    traces, _, _, _ = cached_dataset(args.dataset)
    index = {t.id: i for i, t in enumerate(traces)}
    samples = json.loads((OUT / "chunk-groups-samples.json").read_text(encoding="utf-8"))
    chunk = chunk_data(traces, *SIZES["300-1200"], "auto")
    base = [[index[t] for t in g["trace_ids"]] for g in samples["300-1200/baseline"]["groups"]]
    light = [[index[t] for t in g["trace_ids"]] for g in samples["300-1200/light"]["groups"]]
    centroids = [normalize(chunk["vectors"][np.isin(chunk["owner"], m)].mean(axis=0, keepdims=True))[0]
                 for m in base]

    def best_passage(trace, g):
        idx = np.flatnonzero(chunk["owner"] == trace)
        return chunk["texts"][idx[np.argmax(chunk["vectors"][idx] @ centroids[g])]]

    added = [(t, g) for g in range(len(base)) for t in light[g] if t not in base[g]]
    secondary = {t for t, _ in added if any(t in m for m in base)}
    rng = np.random.default_rng(args.seed)
    picks = rng.choice(len(added), min(args.items, len(added)), replace=False)
    items, lines = [], ["# Additions test", "",
                        "Three excerpts show a group. Which of A or B belongs to the same group?", ""]
    for n, p in enumerate(picks, 1):
        t, g = added[p]
        other = rng.choice([h for h in range(len(base)) if h != g])
        decoy = rng.choice([x for x in base[other] if x not in light[g]])
        context = rng.choice(base[g], 3, replace=False)
        pair = [excerpt(best_passage(t, g)), excerpt(best_passage(decoy, other))]
        flip = bool(rng.integers(2))
        if flip:
            pair.reverse()
        items.append({"item": n, "answer": "B" if flip else "A", "kind": "secondary" if t in secondary else "first"})
        lines += [f"## Item {n}", ""] + [f"- {excerpt(best_passage(c, g))}" for c in context] + [
            "", f"A. {pair[0]}", "", f"B. {pair[1]}", ""]
    (OUT / "additions-items.md").write_text("\n".join(lines), encoding="utf-8")
    (OUT / "additions-key.json").write_text(json.dumps(items, indent=1) + "\n", encoding="utf-8")
    print(f"{len(added)} added memberships ({len(secondary)} secondary); {len(items)} items written")


def score(_args):
    key = json.loads((OUT / "intruder-key.json").read_text(encoding="utf-8"))
    answers = json.loads((OUT / "intruder-answers.json").read_text(encoding="utf-8"))
    by_method = {}
    for k in key:
        hit = answers.get(str(k["item"])) == k["intruder"]
        by_method.setdefault(k["method"], []).append(hit)
    for method, hits in by_method.items():
        print(f"{method:9} {sum(hits)}/{len(hits)} intruders found ({100 * np.mean(hits):.0f}%)")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    m = sub.add_parser("make")
    m.add_argument("dataset", type=Path)
    m.add_argument("--methods", nargs="+",
                   default=["300-1200/baseline", "300-1200/light", "800-2000/full-masked"])
    m.add_argument("--groups", type=int, default=8)
    m.add_argument("--seed", type=int, default=7)
    sub.add_parser("score")
    a = sub.add_parser("additions")
    a.add_argument("dataset", type=Path)
    a.add_argument("--items", type=int, default=16)
    a.add_argument("--seed", type=int, default=11)
    args = parser.parse_args()
    os.umask(0o077)
    {"make": make, "score": score, "additions": additions}[args.command](args)


if __name__ == "__main__":
    main()
