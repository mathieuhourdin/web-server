#!/usr/bin/env python3
"""Private JSON-lines subprocess. Receives no DB credentials and serves no HTTP."""

import json
import os
from pathlib import Path
import sys
from contextlib import redirect_stdout

os.environ["HF_HUB_OFFLINE"] = "1"
os.environ["HF_HUB_DISABLE_TELEMETRY"] = "1"

import compute
import episodes
from group_labels import fallback_titles
import numpy as np


def cluster(rows):
    vectors = np.asarray([row["embedding"] for row in rows], dtype=np.float64)
    similarity = compute.cosine_similarity(vectors)
    reduced = compute.reduce_vectors(vectors)
    reduced_similarity = compute.cosine_similarity(reduced)
    fit = compute.fit_clusters(reduced_similarity, "leaf", 5, 3)
    corpus_words = compute.keyword_counts(row["title"] for row in rows)
    groups = []
    centroids = []
    fine_memberships = []
    residual = compute.residual_groups(fit.labels_, similarity)
    # Keep the original groups and their order, then append recovered groups.
    for labels in (fit.labels_, residual):
        for _, members, ranking, _ in compute.members_and_rankings(labels, similarity):
            terms = compute.keyword_counts(rows[i]["title"] for i in members)
            groups.append({
                "terms": compute.distinctive_terms(terms, corpus_words, len(rows)),
                "trace_ids": [rows[i]["id"] for i in members],
                "representative_trace_ids": [rows[i]["id"] for i, _ in ranking[:4]],
                "ranked_traces": [{"trace_id": rows[i]["id"], "centrality": score}
                                  for i, score in ranking],
            })
            centroids.append(vectors[members].mean(axis=0))
            fine_memberships.append(members)
    for group, label in zip(groups, fallback_titles(rows, fine_memberships), strict=True):
        group["fallback_title"] = label
    domains = []
    grouped = set(np.flatnonzero((fit.labels_ >= 0) | (residual >= 0)))
    for members, scores in compute.domain_memberships(reduced, reduced_similarity):
        terms = compute.keyword_counts(rows[i]["title"] for i in members)
        representatives = compute.domain_representatives(members, scores, similarity, grouped)
        domains.append({
            "id": f"d_{len(domains) + 1:02}",
            "terms": compute.distinctive_terms(terms, corpus_words, len(rows)),
            "trace_ids": [rows[i]["id"] for i in members],
            "representative_trace_ids": [rows[i]["id"] for i in representatives],
        })
    return {
        "groups": groups,
        "domains": domains,
        "group_display_order": compute.group_display_order(centroids),
    }


def umap_layout(rows):
    import umap
    vectors = np.asarray([row["embedding"] for row in rows], dtype=np.float32)
    if len(rows) < 3:
        return None
    coords = umap.UMAP(n_components=2, n_neighbors=min(15, len(rows) - 1),
                       init="random" if len(rows) <= 4 else "spectral",
                       metric="cosine", random_state=42, n_jobs=1).fit_transform(vectors)
    if coords.shape != (len(rows), 2) or not np.isfinite(coords).all():
        return None
    return [{"trace_id": row["id"], "x": float(point[0]), "y": float(point[1])}
            for row, point in zip(rows, coords)]


def main(model_dir):
    model = None
    describer = None
    for line in sys.stdin:
        request = json.loads(line)
        rows = request["rows"]
        # Reserve stdout for protocol frames even if a model library prints logs.
        with redirect_stdout(sys.stderr):
            if request["op"] == "embed" and 1 <= len(rows) <= 8:
                if model is None:
                    model, _ = compute.load_model(model_dir, device="cpu", threads=1)
                texts = [f"{row['title']}\n\n{row['content']}".strip() for row in rows]
                result = compute.embed(model, texts, batch_size=4, max_chunks=8).tolist()
            elif request["op"] == "embed_passages" and 1 <= len(rows) <= 8:
                if model is None:
                    model, _ = compute.load_model(model_dir, device="cpu", threads=1)
                result = compute.embed_passages(model, rows, batch_size=4, max_chunks=8)
            elif request["op"] == "episodes" and 1 <= len(rows) <= episodes.MAX_PASSAGES:
                result = episodes.episodes(rows, request["params"])
            elif request["op"] == "cluster" and 5 <= len(rows) <= 2000:
                result = cluster(rows)
            elif request["op"] == "umap" and 3 <= len(rows) <= 2000:
                try:
                    result = umap_layout(rows)
                except Exception as exc:
                    print(f"writing atlas UMAP unavailable: {type(exc).__name__}", file=sys.stderr)
                    result = None
            elif request["op"] == "describe" and 1 <= len(rows) <= 4:
                if describer is None:
                    from describe import Describer
                    describer = Describer(model_dir)
                result = describer.describe(rows)
            else:
                raise ValueError("Invalid operation or batch size")
        print(json.dumps(result, allow_nan=False), flush=True)


if __name__ == "__main__":
    try:
        main(Path(sys.argv[1]))
    except Exception as exc:
        # Keep trace content and worker inputs out of the logs.
        print(f"writing atlas compute failed: {type(exc).__name__}", file=sys.stderr)
        sys.exit(1)
