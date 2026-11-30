#!/usr/bin/env python3
"""Paragraph-level dimension scores on the blind-review set.

Long entries mix modes; pooling them into one vector dilutes local qualities
(a sensory passage inside a travel narrative). This embeds each passage of the
50 blind-review entries (local only, cached), scores passages on each axis,
aggregates per entry (whole-entry vector, mean, max, top-quarter mean) and
compares with the blind LLM ratings, controlling for length.
"""

import argparse
import json
import os
from pathlib import Path

import numpy as np
from scipy.stats import pearsonr, rankdata
from sklearn.preprocessing import normalize

from atlas import MODEL_DIR, MODEL_REVISION, OUTPUT, embed, load_model, load_traces
from dimension_candidate_seeds import CANDIDATES
from dimension_candidates import axis_of
from writing_modes import cached_dataset, directions, unit
from writing_modes_seeds import DIMENSIONS


def passages(body, low=300, high=1200):
    """Merge lines into passages of roughly low..high characters."""
    out, current = [], ""
    for line in (l.strip() for l in body.splitlines()):
        if not line:
            continue
        if current and len(current) + len(line) > high:
            out.append(current)
            current = ""
        current = f"{current} {line}".strip()
        if len(current) >= low:
            out.append(current)
            current = ""
    if current:
        if out and len(current) < low / 2:
            out[-1] = f"{out[-1]} {current}"
        else:
            out.append(current)
    return out or [body.strip()]


def partial(a, b, c):
    a, b, c = (rankdata(x) for x in (a, b, c))
    residual = lambda y: y - np.polyval(np.polyfit(c, y, 1), c)
    return float(pearsonr(residual(a), residual(b)).statistic)


def axes():
    def load(path):
        with np.load(path, allow_pickle=False) as cached:
            return dict(zip(cached["texts"].tolist(), cached["vectors"], strict=True))
    out = OUTPUT / "writing-modes"
    ev, cv = load(out / "synthetic-vectors.npz"), load(out / "candidate-vectors.npz")
    load_axis = axis_of([p for n in ("sadness", "anxiety", "anger") for p in DIMENSIONS[n]["anchors"]], ev)
    orth = lambda a: unit(a - (a @ load_axis) * load_axis)
    base = {n: directions(d, ev)["direction"] for n, d in DIMENSIONS.items()}
    cand = {n: axis_of(d["build"], cv) for n, d in CANDIDATES.items()}
    # rated key -> axis
    return {
        "insight": cand["insight"], "introspection": base["introspection"],
        "accomplishment": orth(cand["commitment"]), "planning": base["planning"],
        "contentment": base["joy"], "calm": cand["calm"], "calm (no load)": orth(cand["calm"]),
        "self_criticism": cand["self_criticism"], "self_compassion": orth(cand["self_view"]),
        "sensory": cand["sensory"], "sensory (no load)": orth(cand["sensory"]),
        "bodily": orth(cand["bodily"]), "doubt": cand["doubt"], "distress": load_axis,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    parser.add_argument("--device", default="auto", choices=("auto", "cpu", "mps", "cuda"))
    args = parser.parse_args()
    os.umask(0o077)
    out = OUTPUT / "writing-modes"
    traces, vectors, _, _ = cached_dataset(args.dataset)
    index = {t.id: i for i, t in enumerate(traces)}
    review = json.loads((out / "blind-review.json").read_text(encoding="utf-8"))
    ratings = json.loads((out / "llm-labels.json").read_text(encoding="utf-8"))
    entries = [traces[index[c["trace_id"]]] for c in review]
    chunks = [passages(t.body) for t in entries]

    cache = out / "paragraph-vectors.npz"
    texts = [c for cs in chunks for c in cs]
    known = {}
    if cache.exists():
        with np.load(cache, allow_pickle=False) as cached:
            if cached["model_revision"].item() == MODEL_REVISION:
                known = dict(zip(cached["texts"].tolist(), cached["vectors"], strict=True))
    missing = [t for t in dict.fromkeys(texts) if t not in known]
    if missing:
        model, device = load_model(MODEL_DIR, args.device, min(4, os.cpu_count() or 1))
        print(f"Embedding {len(missing)} passages of {len(entries)} entries on {device}", flush=True)
        known.update(zip(missing, normalize(embed(model, missing, 16).astype(np.float64)), strict=True))
        np.savez_compressed(cache, model_revision=MODEL_REVISION, texts=np.asarray(list(known)),
                            vectors=np.stack(list(known.values())))

    whole = vectors[[index[c["trace_id"]] for c in review]]
    length = np.log([len(t.body) for t in entries])
    labels = {k: np.array([ratings["labels"][str(c["case"])][j] for c in review])
              for j, k in enumerate(ratings["keys"])}
    print(f"{len(texts)} passages, median {int(np.median([len(c) for c in chunks]))} per entry\n")
    print(f"{'rated':18}{'whole':>8}{'mean':>8}{'max':>8}{'top25%':>8}   (partial ρ given length)")
    results = {}
    for name, axis in axes().items():
        key = name.split(" ")[0]
        per = [np.array([known[c] @ axis for c in cs]) for cs in chunks]
        agg = {
            "whole": whole @ axis,
            "mean": np.array([p.mean() for p in per]),
            "max": np.array([p.max() for p in per]),
            "top25%": np.array([np.sort(p)[-max(1, len(p) // 4):].mean() for p in per]),
        }
        results[name] = {k: round(partial(labels[key], v, length), 2) for k, v in agg.items()}
        print(f"{name:18}" + "".join(f"{results[name][k]:8.2f}" for k in agg))
    (out / "paragraph-results.json").write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
