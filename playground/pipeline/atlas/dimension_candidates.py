#!/usr/bin/env python3
"""Evaluate candidate writing dimensions on the frozen Atlas cache.

Embeds only the synthetic seed sentences (never the traces), then reports
held-out validation, anchor stability, redundancy with the existing
dimensions, length bias, and group / journal / time contrasts. Output stays in
the gitignored generated directory.
"""

import argparse
from collections import defaultdict
from datetime import date
import json
import os
from pathlib import Path

import numpy as np
from scipy.stats import spearmanr
from sklearn.preprocessing import normalize

from atlas import MODEL_DIR, MODEL_REVISION, OUTPUT, embed, load_model
from dimension_candidate_seeds import CANDIDATES
from writing_modes import cached_dataset, directions, unit
from writing_modes_seeds import DIMENSIONS


def candidate_vectors(output, device, batch_size):
    texts = list(dict.fromkeys(s for d in CANDIDATES.values()
                               for pair in d["build"] + d["validation"] for s in pair))
    path = output / "candidate-vectors.npz"
    known = {}
    if path.exists():
        with np.load(path, allow_pickle=False) as cached:
            if cached["model_revision"].item() == MODEL_REVISION:
                known = dict(zip(cached["texts"].tolist(), cached["vectors"], strict=True))
    missing = [t for t in texts if t not in known]
    if missing:
        model, active = load_model(MODEL_DIR, device, min(4, os.cpu_count() or 1))
        print(f"Embedding {len(missing)} synthetic sentences on {active}; 0 traces", flush=True)
        known.update(zip(missing, normalize(embed(model, missing, batch_size).astype(np.float64)), strict=True))
        np.savez_compressed(path, model_revision=MODEL_REVISION, texts=np.asarray(list(known)),
                            vectors=np.stack(list(known.values())))
    return known


def axis_of(pairs, vec):
    return unit(np.mean([vec[a] - vec[b] for a, b in pairs], axis=0))


def evaluate(dimension, vec, traces_vectors):
    axis = axis_of(dimension["build"], vec)
    margins = [float((vec[a] - vec[b]) @ axis) for a, b in dimension["validation"]]
    clear_ref = float(np.mean([vec[a] @ axis for a, _ in dimension["validation"]]))
    neutral_ref = float(np.mean([vec[b] @ axis for _, b in dimension["validation"]]))
    raw = traces_vectors @ axis
    stability = min(
        float(spearmanr(raw, traces_vectors @ axis_of(dimension["build"][:i] + dimension["build"][i + 1:], vec)).statistic)
        for i in range(len(dimension["build"]))
    )
    return axis, raw, dict(
        validation_wins=sum(m > 0 for m in margins), validation_pairs=len(margins),
        min_margin=round(min(margins), 4), neutral_ref=round(neutral_ref, 4), clear_ref=round(clear_ref, 4),
        anchor_stability=round(stability, 3),
    )


def effect(values, mask):
    """Standardized mean difference of a subset against the rest."""
    inside, outside = values[mask], values[~mask]
    spread = values.std() or 1.0
    return float((inside.mean() - outside.mean()) / spread)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    parser.add_argument("--device", default="auto", choices=("auto", "cpu", "mps", "cuda"))
    parser.add_argument("--batch-size", type=int, default=16)
    parser.add_argument("--show-top", type=int, default=3, help="top traces printed per candidate")
    args = parser.parse_args()
    os.umask(0o077)
    output = OUTPUT / "writing-modes"
    output.mkdir(parents=True, exist_ok=True, mode=0o700)

    traces, vectors, group_ids, groups = cached_dataset(args.dataset)
    vec = candidate_vectors(output, args.device, args.batch_size)
    with np.load(output / "synthetic-vectors.npz", allow_pickle=False) as cached:
        existing_vec = dict(zip(cached["texts"].tolist(), cached["vectors"], strict=True))

    raws, axes = {}, {}
    for name, dimension in DIMENSIONS.items():
        axes[name] = directions(dimension, existing_vec)["direction"]
        raws[name] = vectors @ axes[name]
    report = {}
    for name, dimension in CANDIDATES.items():
        axis, raw, summary = evaluate(dimension, vec, vectors)
        axes[name], raws[name] = axis, raw
        report[name] = dict(label=dimension["label"], family=dimension["family"], kind=dimension["kind"], **summary)

    lengths = np.log1p([len(t.body) for t in traces])
    ordinal = np.array([date.fromisoformat(t.date).toordinal() for t in traces])
    months = np.array([t.date[:7] for t in traces])
    journals = np.array([t.journal for t in traces])
    group_of = np.array([group_ids.get(t.id, -1) for t in traces])
    group_names = {g["id"]: g["name"] for g in groups} | {-1: "(ungrouped)"}
    existing = list(DIMENSIONS)

    for name, r in report.items():
        raw = raws[name]
        s = (raw - r["neutral_ref"]) / (r["clear_ref"] - r["neutral_ref"])
        r["scaled_p5_p50_p95"] = [round(float(x), 2) for x in np.percentile(s, [5, 50, 95])]
        r["length_rho"] = round(float(spearmanr(raw, lengths).statistic), 2)
        r["trend_rho"] = round(float(spearmanr(raw, ordinal).statistic), 2)
        corr = sorted(((round(float(spearmanr(raw, raws[o]).statistic), 2), o)
                       for o in list(raws) if o != name), reverse=True)
        r["most_correlated"] = corr[:3]
        r["most_anticorrelated"] = corr[-2:]
        r["axis_cosine_to_existing"] = max((round(float(axes[name] @ axes[o]), 2), o) for o in existing)
        by_group = [(round(effect(raw, group_of == g), 2), group_names[g], int((group_of == g).sum()))
                    for g in sorted(set(group_of)) if (group_of == g).sum() >= 10]
        by_group.sort(reverse=True)
        r["groups_high"], r["groups_low"] = by_group[:2], by_group[-1:]
        by_journal = sorted(((round(effect(raw, journals == j), 2), j, int((journals == j).sum()))
                             for j in sorted(set(journals)) if (journals == j).sum() >= 15), reverse=True)
        r["journal_high"], r["journal_low"] = by_journal[:1], by_journal[-1:]
        monthly = defaultdict(list)
        for m, v in zip(months, s):
            monthly[m].append(v)
        r["monthly_median_scaled"] = {m: round(float(np.median(v)), 2) for m, v in sorted(monthly.items())}
        order = np.argsort(raw)[::-1][:args.show_top]
        r["top"] = [dict(date=traces[i].date, title=traces[i].title,
                         excerpt=" ".join(traces[i].body.split())[:170]) for i in order]

    (output / "candidates.json").write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    for name, r in report.items():
        print(f"\n## {name} ({r['kind']}) — {r['label']}")
        print(f"  validation {r['validation_wins']}/{r['validation_pairs']} (min margin {r['min_margin']}), "
              f"stability {r['anchor_stability']}, scaled p5/p50/p95 {r['scaled_p5_p50_p95']}")
        print(f"  length rho {r['length_rho']}, trend rho {r['trend_rho']}, "
              f"closest existing axis {r['axis_cosine_to_existing']}")
        print(f"  most correlated {r['most_correlated']}  anti {r['most_anticorrelated']}")
        print(f"  groups high {r['groups_high']}  low {r['groups_low']}")
        print(f"  journal high {r['journal_high']} low {r['journal_low']}")
        print(f"  monthly {r['monthly_median_scaled']}")
        for t in r["top"]:
            print(f"   · {t['date']} {t['title'][:60]!r}: {t['excerpt']}")


if __name__ == "__main__":
    main()
