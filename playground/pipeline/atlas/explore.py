#!/usr/bin/env python3
"""Build a private, offline projection map from a saved Atlas run."""

import argparse
import json
import os
from pathlib import Path

import numpy as np

from atlas import OUTPUT, load_traces


def excerpt(text, limit=260):
    text = " ".join(text.split())
    if len(text) <= limit:
        return text
    cut = text.rfind(" ", 0, limit + 1)
    return text[:cut if cut >= limit // 2 else limit].rstrip() + "…"


def prepare(dataset, results, variant_index):
    saved = json.loads(results.read_text(encoding="utf-8"))
    if not 0 <= variant_index < len(saved["variants"]):
        raise ValueError("No such saved clustering variant")
    variant = saved["variants"][variant_index]
    variant_groups = variant["groups"]
    if len(variant_groups) < 3:
        raise ValueError("Choose a saved variant with at least three groups")
    export = {trace.id: trace for trace in load_traces(dataset)}
    # Load the existing cache directly. This tool cannot load a model or re-embed.
    with np.load(OUTPUT / "embeddings.npz", allow_pickle=False) as stored:
        vectors = dict(zip(stored["keys"], stored["vectors"], strict=True))
    try:
        traces = [export[row["id"]] for row in saved["traces"]]
        matrix = np.asarray([vectors[trace.cache_key] for trace in traces], dtype=np.float64)
        positions = {trace.id: i for i, trace in enumerate(traces)}
        members = [[positions[row["id"]] for row in group["members"]] for group in variant_groups]
    except KeyError:
        raise ValueError("The saved groups and embeddings must match this export") from None
    if not np.isfinite(matrix).all() or any(not indices for indices in members):
        raise ValueError("The saved Atlas has invalid vectors or an empty group")

    # Keep the original affine geometry without copying 1,024 numbers per trace
    # into the HTML. Dot products and norms suffice for every three-center plane.
    centers = np.stack([matrix[indices].mean(axis=0) for indices in members])
    gram = centers @ centers.T
    dots = matrix @ centers.T
    norms = np.einsum("ij,ij->i", matrix, matrix)
    membership = {}
    groups = []
    for i, (group, indices) in enumerate(zip(variant_groups, members, strict=True)):
        membership.update((index, i) for index in indices)
        groups.append({
            "label": " · ".join(group["terms"]) or f"Group {group['label'] + 1}",
            "first": group["first_date"],
            "last": group["last_date"],
            "size": len(indices),
        })
    return {
        "groups": groups,
        "gram": gram.tolist(),
        "traces": [{
            "title": trace.title,
            "date": trace.date,
            "journal": trace.journal,
            "excerpt": excerpt(trace.body),
            "group": membership.get(i),
            "dots": dots[i].tolist(),
            "norm": float(norms[i]),
        } for i, trace in enumerate(traces)],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    parser.add_argument("--results", type=Path, default=OUTPUT / "full" / "results.json")
    parser.add_argument("--variant", type=int, default=0, help="Zero-based saved variant index")
    args = parser.parse_args()
    try:
        data = prepare(args.dataset, args.results, args.variant)
    except (OSError, ValueError) as error:
        parser.exit(1, f"Could not build the explorer: {error}\n")
    # JSON lives in an inert script element. Escape HTML delimiters even there.
    payload = json.dumps(data, ensure_ascii=False, allow_nan=False).replace("<", "\\u003c")
    template = Path(__file__).with_name("explorer.html").read_text(encoding="utf-8")
    geometry = Path(__file__).with_name("plane.js").read_text(encoding="utf-8")
    os.umask(0o077)
    directory = OUTPUT / "explorer"
    directory.mkdir(mode=0o700, exist_ok=True)
    output = directory / "index.html"
    page = template.replace("__ATLAS_PLANE__", geometry, 1).replace("__ATLAS_DATA__", payload, 1)
    output.write_text(page, encoding="utf-8")
    print(f"Private projection map: {output} ({len(data['groups'])} groups, {len(data['traces'])} traces)")


if __name__ == "__main__":
    main()
