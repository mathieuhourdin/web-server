#!/usr/bin/env python3
"""Compare local BGE-M3 directions on a frozen, cached Atlas export."""

import argparse
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import random

import numpy as np
from scipy.stats import spearmanr
from sklearn.preprocessing import normalize

from atlas import MODEL_DIR, MODEL_REVISION, OUTPUT, embed, load_model, load_traces
from writing_modes_seeds import DIMENSIONS, MIXED_CASES

METHODS = {"word": "Single word", "prototype": "Positive prototypes", "direction": "Contrastive direction"}


def cached_dataset(dataset):
    atlas = json.loads((OUTPUT / "full" / "results.json").read_text(encoding="utf-8"))
    if atlas["model_revision"] != MODEL_REVISION:
        raise SystemExit("The frozen Atlas was built with a different embedding model revision.")
    by_id = {trace.id: trace for trace in load_traces(dataset)}
    try:
        traces = [by_id[trace["id"]] for trace in atlas["traces"]]
        with np.load(OUTPUT / "embeddings.npz", allow_pickle=False) as cached:
            by_hash = dict(zip(cached["keys"], cached["vectors"], strict=True))
        vectors = normalize(np.stack([by_hash[trace.cache_key] for trace in traces]).astype(np.float64))
    except KeyError as exc:
        raise SystemExit("The export and frozen embedding cache no longer match; no traces were re-embedded.") from exc
    variant = atlas["variants"][0]
    group_ids = {member["id"]: i for i, group in enumerate(variant["groups"]) for member in group["members"]}
    groups = [{"id": i, "name": " · ".join(group["terms"][:3]) or f"Group {i + 1}"}
              for i, group in enumerate(variant["groups"])]
    return traces, vectors, group_ids, groups


def synthetic_vectors(output, device, batch_size):
    texts = list(dict.fromkeys(text for dimension in DIMENSIONS.values() for text in [
        dimension["word"], *(s for key in ("anchors", "validation", "stress") for pair in dimension[key] for s in pair),
    ]))
    texts += [text for _, _, a, b in MIXED_CASES for text in (a, b, f"{a} {b}") if text not in texts]
    cache_path = output / "synthetic-vectors.npz"
    known = {}
    if cache_path.exists():
        with np.load(cache_path, allow_pickle=False) as cached:
            if cached["model_revision"].item() == MODEL_REVISION:
                known = dict(zip(cached["texts"].tolist(), cached["vectors"], strict=True))
    missing = [text for text in texts if text not in known]
    if not missing:
        return {text: known[text] for text in texts}, "cache"
    model, active_device = load_model(MODEL_DIR, device, min(4, os.cpu_count() or 1))
    print(f"Embedding {len(missing)} synthetic inputs on {active_device}; 0 trace embeddings requested", flush=True)
    known.update(zip(missing, normalize(embed(model, missing, batch_size).astype(np.float64)), strict=True))
    vectors = np.stack([known[text] for text in texts])
    np.savez_compressed(cache_path, model_revision=MODEL_REVISION, texts=np.asarray(texts), vectors=vectors)
    return dict(zip(texts, vectors, strict=True)), active_device


def unit(vector):
    norm = np.linalg.norm(vector)
    if norm <= 1e-10:
        raise ValueError("Degenerate dimension axis")
    return vector / norm


def directions(dimension, synthetic):
    pos = np.mean([synthetic[p] for p, _ in dimension["anchors"]], axis=0)
    neg = np.mean([synthetic[n] for _, n in dimension["anchors"]], axis=0)
    return {
        "word": synthetic[dimension["word"]],
        "prototype": unit(pos),
        # The average of matched positive-minus-negative pairs, in original space.
        "direction": unit(pos - neg),
    }


def validation_rows(pairs, axes, synthetic):
    return [{"positive": p, "comparison": n, "margins": {
        method: round(float((synthetic[p] - synthetic[n]) @ axis), 6)
        for method, axis in axes.items()
    }} for p, n in pairs]


def validation_summary(rows):
    return {method: {"wins": sum(row["margins"][method] > 0 for row in rows), "pairs": len(rows),
                     "ties": sum(row["margins"][method] == 0 for row in rows)} for method in METHODS}


def mixed_validation(synthetic):
    rows = []
    for left, right, a, b in MIXED_CASES:
        both = synthetic[f"{a} {b}"]
        left_scores = directions(DIMENSIONS[left], synthetic)
        right_scores = directions(DIMENSIONS[right], synthetic)
        rows.append({"left": DIMENSIONS[left]["label"], "right": DIMENSIONS[right]["label"],
                     "left_only": a, "right_only": b,
                     "margins": {method: [round(float((both - synthetic[b]) @ left_scores[method]), 6),
                                           round(float((both - synthetic[a]) @ right_scores[method]), 6)]
                                 for method in METHODS}})
    return {"cases": rows, "both_above_controls": {
        method: sum(all(margin > 0 for margin in row["margins"][method]) for row in rows)
        for method in METHODS}}


def rank_agreement(values):
    summary = []
    for i, left in enumerate(METHODS):
        for right in list(METHODS)[i + 1:]:
            a, b = values[left], values[right]
            summary.append({"left": left, "right": right,
                            "spearman": round(float(spearmanr(a, b).statistic), 3),
                            "top_10_overlap": len(set(np.argsort(a)[-10:]) & set(np.argsort(b)[-10:]))})
    return summary


def anchor_stability(dimension, scores, vectors, synthetic):
    """Sensitivity to the hand-picked anchors, not a confidence interval."""
    methods = ("prototype", "direction")
    values = {method: [] for method in methods}
    anchors = dimension["anchors"]
    for i in range(len(anchors)):
        alternative = directions(dimension | {"anchors": anchors[:i] + anchors[i + 1:]}, synthetic)
        for method in methods:
            values[method].append(float(spearmanr(scores[method], vectors @ alternative[method]).statistic))
    return {method: round(min(correlations), 3) for method, correlations in values.items()}


def preview(trace, length=500):
    excerpt = trace.body[:length].strip()
    return excerpt + ("…" if len(trace.body) > length else "")


def json_to(path, data):
    path.write_text(json.dumps(data, ensure_ascii=False, allow_nan=False, indent=2) + "\n", encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    parser.add_argument("--device", default="auto", choices=("auto", "cpu", "mps", "cuda"))
    parser.add_argument("--batch-size", type=int, default=16)
    args = parser.parse_args()
    if args.batch_size < 1:
        parser.error("--batch-size must be positive")
    os.umask(0o077)
    output = OUTPUT / "writing-modes"
    output.mkdir(parents=True, exist_ok=True, mode=0o700)

    traces, vectors, group_ids, groups = cached_dataset(args.dataset)
    synthetic, device = synthetic_vectors(output, args.device, args.batch_size)
    report = dict(generated_at=datetime.now(timezone.utc).isoformat(), cached_traces=len(traces),
                  device=device, model="BAAI/bge-m3", model_revision=MODEL_REVISION,
                  methods=METHODS, groups=groups, dimensions={}, traces=[
        {"title": t.title, "date": t.date, "journal": t.journal, "group": group_ids.get(t.id), "excerpt": preview(t)}
        for t in traces
    ])
    aggregate = {"ordinary": [], "emotion_stress": [], "other_stress": []}
    for name, dimension in DIMENSIONS.items():
        axes = directions(dimension, synthetic)
        scores = {method: vectors @ axis for method, axis in axes.items()}
        normal = validation_rows(dimension["validation"], axes, synthetic)
        stress = validation_rows(dimension["stress"], axes, synthetic)
        aggregate["ordinary"].extend(normal)
        aggregate["emotion_stress" if dimension["family"] == "Emotion" else "other_stress"].extend(stress)
        report["dimensions"][name] = dict(
            label=dimension["label"], family=dimension["family"], word=dimension["word"],
            scores={method: values.round(6).tolist() for method, values in scores.items()},
            rank_agreement=rank_agreement(scores), anchor_stability=anchor_stability(dimension, scores, vectors, synthetic),
            validation=normal, stress=stress,
            validation_summary=validation_summary(normal), stress_summary=validation_summary(stress),
        )
    report["validation"] = {name: validation_summary(rows) for name, rows in aggregate.items()}
    report["mixed_validation"] = mixed_validation(synthetic)

    json_to(output / "results.json", report)
    # The private local browser report is self-contained and never renders trace strings as HTML.
    template = Path(__file__).with_name("writing_modes_report.html").read_text(encoding="utf-8")
    payload = json.dumps(report, ensure_ascii=False, allow_nan=False, separators=(",", ":")).replace("<", "\\u003c")
    (output / "report.html").write_text(template.replace("__ATLAS_DATA__", payload, 1), encoding="utf-8")

    # A prospective human review set, sampled by date, entirely independent of scores.
    rng = random.Random(42)
    sample = sorted(i for block in np.array_split(np.arange(len(traces)), 10)
                    for i in rng.sample(block.tolist(), min(5, len(block))))
    json_to(output / "blind-review.json", [{"case": k + 1, "trace_id": traces[i].id,
        "date": traces[i].date, "title": traces[i].title, "journal": traces[i].journal,
        "excerpt": preview(traces[i], 1_200), "annotations": {}}
        for k, i in enumerate(sample)])
    print(json.dumps({"traces": len(traces), "dimensions": len(DIMENSIONS),
                      "validation": report["validation"],
                      "mixed": report["mixed_validation"]["both_above_controls"],
                      "report": str(output / "report.html")}, indent=2))


if __name__ == "__main__":
    main()
