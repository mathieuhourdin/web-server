#!/usr/bin/env python3
"""Build a private writing atlas from an existing Hupo JSON export."""

import argparse
from collections import Counter
from dataclasses import dataclass
from hashlib import sha256
from html import escape
import json
import os
from pathlib import Path
import sys
import time

os.environ["HF_HUB_OFFLINE"] = "1"
os.environ["HF_HUB_DISABLE_TELEMETRY"] = "1"

import numpy as np
sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "workers" / "writing_atlas"))
from compute import (CHUNK_TOKENS, MODEL_REVISION, cosine_similarity, distinctive_terms,
                     embed, fit_clusters, keyword_counts, load_model,
                     members_and_rankings, reduce_vectors)


OUTPUT = Path(__file__).resolve().parents[1] / "generated" / "atlas"
MODEL_DIR = OUTPUT / f"bge-m3-{MODEL_REVISION[:7]}"


@dataclass(frozen=True)
class Trace:
    id: str
    date: str
    journal: str
    title: str
    body: str

    @property
    def text(self):
        return f"{self.title}\n\n{self.body}".strip()

    @property
    def cache_key(self):
        # Change the input recipe version when preprocessing changes.
        return sha256(f"{MODEL_REVISION}:v1:{CHUNK_TOKENS}:{self.text}".encode()).hexdigest()

    def preview(self):
        return {"id": self.id, "date": self.date, "journal": self.journal, "title": self.title}


def load_traces(dataset):
    with dataset.open(encoding="utf-8") as file:
        export = json.load(file)
    excluded = {j["id"] for j in export.get("journals", []) if j.get("is_encrypted")}
    traces = []
    ids = set()
    for entry in export["traces"]:
        row = entry["trace"]
        body = row.get("content")
        if (
            row.get("status") != "finalized"
            or row.get("is_encrypted")
            or row.get("encryption_metadata") is not None
            or row.get("journal_id") in excluded
            or row.get("is_blank")
            or not row.get("finalized_at")
            or not isinstance(body, str)
            or not body.strip()
            or row["id"] in ids
        ):
            continue
        ids.add(row["id"])
        traces.append(Trace(
            row["id"], row["finalized_at"][:10], entry.get("journal_title") or "",
            row.get("title") or "", body,
        ))
    return sorted(traces, key=lambda t: (t.date, t.id))


def embeddings(traces, device, batch_size):
    cache_path = OUTPUT / "embeddings.npz"
    cache = {}
    if cache_path.exists():
        with np.load(cache_path, allow_pickle=False) as stored:
            cache = dict(zip(stored["keys"], stored["vectors"], strict=True))
    keys = [trace.cache_key for trace in traces]
    pending = {key: trace for key, trace in zip(keys, traces, strict=True) if key not in cache}
    print(f"{len(keys)} traces; {len(pending)} uncached inputs", flush=True)
    if pending:
        if not (MODEL_DIR / "pytorch_model.bin").is_file():
            raise SystemExit("Local model missing: see the atlas model download in the playground README.")
        model, device = load_model(MODEL_DIR, device, min(6, os.cpu_count() or 1))
        print(f"Loading BGE-M3 locally on {device}", flush=True)
        started = time.monotonic()
        batch_traces = batch_size * 2
        items = list(pending.items())
        for start in range(0, len(items), batch_traces):
            batch = items[start:start + batch_traces]
            vectors = embed(model, [trace.text for _, trace in batch], batch_size)
            cache.update((key, vector) for (key, _), vector in zip(batch, vectors, strict=True))
            with cache_path.with_suffix(".tmp").open("wb") as file:
                np.savez(file, keys=np.asarray(list(cache)), vectors=np.stack(list(cache.values())))
            cache_path.with_suffix(".tmp").replace(cache_path)
            print(f"Embedded {start + len(batch)}/{len(items)} "
                  f"({time.monotonic() - started:.1f}s, {device})", flush=True)
    return np.stack([cache[key] for key in keys])


def analyze(traces, vectors):
    similarity = cosine_similarity(vectors)
    reduced = reduce_vectors(vectors)
    dimensions = reduced.shape[1]
    settings = [
        (cosine_similarity(reduced), f"PCA {dimensions}D", "leaf", 5, 3),
        (cosine_similarity(reduced), f"PCA {dimensions}D", "eom", 8, 5),
        (similarity, "Full vectors", "eom", 8, 5),
        (similarity, "Full vectors", "eom", 5, 3),
    ]
    corpus_words = keyword_counts(trace.text for trace in traces)
    variants = []
    for clustering_similarity, space, method, min_size, min_samples in settings:
        if len(traces) < max(min_size, min_samples):
            continue
        fit = fit_clusters(clustering_similarity, method, min_size, min_samples)
        labels = fit.labels_
        groups = []
        for label, members, ranking, neighbors in members_and_rankings(labels, similarity):
            size = len(members)
            member_traces = [traces[i] for i in members]
            group_words = keyword_counts(trace.text for trace in member_traces)
            terms = distinctive_terms(group_words, corpus_words, len(traces))
            groups.append({
                "label": label, "size": size, "terms": terms,
                "mean_pair_similarity": round(float(neighbors[np.triu_indices(size, k=1)].mean()), 4),
                "first_date": member_traces[0].date, "last_date": member_traces[-1].date,
                "by_month": dict(Counter(t.date[:7] for t in member_traces)),
                "representatives": [traces[i].preview() for i, _ in ranking[:4]],
                "ranked_traces": [{"trace_id": traces[i].id, "centrality": score}
                                  for i, score in ranking],
                "members": [{"id": traces[i].id, "strength": round(float(fit.probabilities_[i]), 3)}
                            for i in members],
            })
        variants.append({
            "space": space, "selection": method,
            "min_cluster_size": min_size, "min_samples": min_samples,
            "unclustered": [traces[i].id for i in np.flatnonzero(labels == -1)],
            "groups": groups,
        })

    sample = np.linspace(0, len(traces) - 1, min(6, len(traces)), dtype=int)
    diagnostics = []
    for i in sample:
        nearby = [j for j in np.argsort(-similarity[i], kind="stable") if i != j][:4]
        diagnostics.append({
            "trace": traces[i].preview(),
            "neighbors": [traces[j].preview() | {"similarity": round(float(similarity[i, j]), 4)}
                          for j in nearby],
        })
    return {
        "trace_count": len(traces), "model": "BAAI/bge-m3", "model_revision": MODEL_REVISION,
        "mean_corpus_pair_similarity": round(float(similarity[np.triu_indices(len(traces), k=1)].mean()), 4),
        "traces": [trace.preview() for trace in traces],
        "variants": variants, "nearest_neighbors": diagnostics,
    }


def render(result):
    def trace_line(trace):
        return escape(f"{trace['date']} · {trace['title'] or '(untitled)'}"
                      + (f" · {trace['journal']}" if trace["journal"] else ""))

    html = [
        '<!doctype html><html lang="en"><meta charset="utf-8">',
        '<meta name="viewport" content="width=device-width, initial-scale=1">',
        '<meta http-equiv="Content-Security-Policy" content="default-src \'none\'; style-src \'unsafe-inline\'">',
        '<title>Private writing atlas</title><style>body{font:16px/1.55 system-ui;max-width:58rem;'
        'margin:2rem auto;padding:0 1rem;color:#252522;background:#faf7ee}details{margin:.7rem 0;'
        'padding:.5rem 1rem;background:#fff;border:1px solid #e0dbcf;border-radius:.5rem}'
        'summary{cursor:pointer}small{color:#55534d}</style><body>',
        f"<h1>Private writing atlas</h1><p>{result['trace_count']} traces · BGE-M3 + HDBSCAN. "
        "Keywords are clues, not generated theme names. Ungrouped traces are normal.</p>",
    ]
    trace_by_id = {trace["id"]: trace for trace in result["traces"]}
    for idx, variant in enumerate(result["variants"]):
        groups = variant["groups"]
        html.append(f"<details{' open' if idx == 0 else ''}><summary>"
                    f"{escape(variant['space'])}, {escape(variant['selection'])} · "
                    f"Min. group {variant['min_cluster_size']}, min. samples {variant['min_samples']}: "
                    f"{len(groups)} groups, {len(variant['unclustered'])} ungrouped</summary>")
        for group in groups:
            label = escape(" · ".join(group["terms"])) or f"Group {group['label'] + 1}"
            months = " · ".join(f"{month}: {n}" for month, n in group["by_month"].items())
            html.append(f"<details><summary><strong>{label}</strong> — {group['size']} traces, "
                        f"{escape(group['first_date'])} to {escape(group['last_date'])}</summary>"
                        f"<p><small>{escape(months)}</small></p><ul>")
            html.extend(f"<li>{trace_line(trace)}</li>" for trace in group["representatives"])
            html.append("</ul><details><summary>All traces in date order</summary><ul>")
            html.extend(f"<li>{trace_line(trace_by_id[member['id']])}</li>"
                        for member in group["members"])
            html.append("</ul></details></details>")
        html.append("</details>")
    html.append("<h2>Nearest neighbors</h2><p>Six traces spaced across the export by date.</p>")
    for probe in result["nearest_neighbors"]:
        html.append(f"<details><summary>{trace_line(probe['trace'])}</summary><ul>")
        html.extend(f"<li>{trace_line(trace)} <small>({trace['similarity']:.3f})</small></li>"
                    for trace in probe["neighbors"])
        html.append("</ul></details>")
    html.append("</body></html>")
    return "\n".join(html)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    parser.add_argument("--device", default="auto", choices=("auto", "mps", "cuda", "cpu"))
    parser.add_argument("--batch-size", type=int, default=8)
    parser.add_argument("--limit", type=int, help="Spot-check this many evenly spaced traces")
    args = parser.parse_args()
    if args.batch_size < 1 or (args.limit is not None and args.limit < 2):
        parser.error("batch size must be positive and limit must be at least 2")
    os.umask(0o077)
    OUTPUT.mkdir(parents=True, exist_ok=True)
    traces = load_traces(args.dataset)
    if args.limit is not None and len(traces) > args.limit:
        traces = [traces[i] for i in np.linspace(0, len(traces) - 1, args.limit, dtype=int)]
    if len(traces) < 2:
        parser.error("the export must contain at least two eligible traces")
    result = analyze(traces, embeddings(traces, args.device, args.batch_size))
    report_dir = OUTPUT / ("sample" if args.limit is not None else "full")
    report_dir.mkdir(exist_ok=True)
    (report_dir / "results.json").write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n",
                                             encoding="utf-8")
    path = report_dir / "report.html"
    path.write_text(render(result), encoding="utf-8")
    for variant in result["variants"]:
        print(f"{variant['space']} / {variant['selection']} / "
              f"min_size={variant['min_cluster_size']}, min_samples={variant['min_samples']}: "
              f"{len(variant['groups'])} groups, {len(variant['unclustered'])} ungrouped")
    print(f"Private report: {path.relative_to(OUTPUT.parent)}")


if __name__ == "__main__":
    main()
