"""Episodes: passages close in meaning and in time.

A passage links to its k best other-entry passages by cosine similarity times a
Gaussian time kernel exp(-dt²/2T²), never further than 3T days apart. Only
mutual links are kept, weighted by plain cosine, and Leiden (CPM, fixed seed)
finds the communities. Communities spanning fewer than `min_entries` traces are
dropped: most writing belongs to no episode. Copies of a trace (saved twice)
count as one entry. The writing-form directions
(planning, past, lists, dialogue...) are projected out of the vectors first, so
that episodes follow subjects rather than ways of writing.

Calibrated in playground/pipeline/atlas/episodes.py, passage_sizes.py and
sparse.py against a blind reference: T = 28 days on production chunks, 42 for
sparse writing.
"""

import random

import numpy as np
from sklearn.preprocessing import normalize

import compute
from group_labels import fallback_titles

MAX_PASSAGES = 6000
BLOCK = 256


def without_form(vectors, axes):
    if not axes:
        return normalize(vectors)
    q, _ = np.linalg.qr(np.asarray(axes, dtype=np.float64).T)
    basis = q.T
    return normalize(vectors - (vectors @ basis.T) @ basis)


def merge_copies(vectors, day, owner, threshold=0.98):
    """Traces saved twice (a near-identical passage within a day) count as one
    entry: a copy must not become its own nearest neighbour."""
    root = list(range(int(owner.max()) + 1))

    def find(x):
        while root[x] != x:
            root[x] = root[root[x]]
            x = root[x]
        return x

    lo = np.searchsorted(day, day - 1, "left")
    hi = np.searchsorted(day, day + 1, "right")
    for s in range(0, len(vectors), BLOCK):
        e = min(len(vectors), s + BLOCK)
        a, b = int(lo[s]), int(hi[e - 1])
        close = (vectors[s:e] @ vectors[a:b].T >= threshold) & (np.abs(day[s:e, None] - day[None, a:b]) <= 1)
        for r, c in zip(*np.nonzero(close)):
            x, y = find(int(owner[s + r])), find(int(owner[a + c]))
            if x != y:
                root[max(x, y)] = min(x, y)
    return np.asarray([find(int(o)) for o in owner])


def mutual_neighbours(vectors, day, owner, T, k):
    """Mutual kNN edges under the time kernel. Rows must be sorted by day; only
    passages within 3T days are compared, so memory grows with the window."""
    n = len(vectors)
    reach = 3 * T
    lo = np.searchsorted(day, day - reach, "left")
    hi = np.searchsorted(day, day + reach, "right")
    chosen = set()
    for s in range(0, n, BLOCK):
        e = min(n, s + BLOCK)
        a, b = int(lo[s]), int(hi[e - 1])
        sim = vectors[s:e] @ vectors[a:b].T
        dt = np.abs(day[s:e, None] - day[None, a:b])
        score = sim * np.exp(-0.5 * (dt / T) ** 2)
        score[dt > reach] = -np.inf
        score[owner[s:e, None] == owner[None, a:b]] = -np.inf
        best = np.argsort(-score, axis=1, kind="stable")[:, :k]
        for r, row in enumerate(best):
            i = s + r
            for c in row:
                if np.isfinite(score[r, c]):
                    chosen.add((i, a + int(c)))
    edges = sorted((i, j) for i, j in chosen if i < j and (j, i) in chosen)
    weights = [max(0.0, float(vectors[i] @ vectors[j])) for i, j in edges]
    return edges, weights


def communities(n, edges, weights, resolution):
    import igraph as ig
    graph = ig.Graph(n=n, edges=edges)
    ig.set_random_number_generator(random.Random(42))
    part = graph.community_leiden(objective_function="CPM", resolution=resolution,
                                  weights=weights, n_iterations=-1)
    return [np.array(c) for c in part]


def episodes(rows, params):
    """rows: passages sorted by day, each {trace_id, day, title, text, embedding}.
    params: time_scale_days, neighbours, resolution, min_entries, form_axes,
    sealed_centroids (centroids of episodes kept from earlier runs, for the
    display order only)."""
    T = float(params["time_scale_days"])
    vectors = without_form(np.asarray([r["embedding"] for r in rows], dtype=np.float64),
                           params.get("form_axes") or [])
    day = np.asarray([r["day"] for r in rows], dtype=np.float64)
    if np.any(np.diff(day) < 0):
        raise ValueError("Passages must be sorted by day")
    ids = {}
    owner = merge_copies(vectors, day, np.asarray([ids.setdefault(r["trace_id"], len(ids)) for r in rows]))
    edges, weights = mutual_neighbours(vectors, day, owner, T, int(params["neighbours"]))
    found = [g for g in communities(len(rows), edges, weights, float(params["resolution"]))
             if len(set(owner[g].tolist())) >= int(params["min_entries"])]
    found.sort(key=lambda g: (day[g].min(), day[g].max(), int(g.min())))
    corpus = compute.keyword_counts(r["text"] for r in rows)
    labels = fallback_titles([{"title": r["title"], "body_excerpt": r["text"]} for r in rows], found)
    out = []
    for members, label in zip(found, labels, strict=True):
        members = members[np.argsort(day[members], kind="stable")]
        centroid = vectors[members].mean(axis=0)
        centrality = np.clip(vectors[members] @ (centroid / np.linalg.norm(centroid)), -1, 1)
        representatives, seen = [], set()
        for i in members[np.argsort(-centrality, kind="stable")]:
            if owner[i] not in seen:
                seen.add(owner[i])
                representatives.append(int(i))
            if len(representatives) == 4:
                break
        words = compute.keyword_counts(rows[i]["text"] for i in members)
        out.append({
            "members": members.tolist(),
            "centrality": [round(float(c), 4) for c in centrality],
            "representatives": representatives,
            "terms": compute.distinctive_terms(words, corpus, len(rows)),
            "fallback_title": label,
            "centroid": centroid.astype(np.float32).tolist(),
        })
    sealed = [np.asarray(c, dtype=np.float64) for c in params.get("sealed_centroids") or []]
    every = sealed + [np.asarray(e["centroid"], dtype=np.float64) for e in out]
    if every:
        C = np.stack(every)
        order = compute.group_display_order(C - C.mean(axis=0)) if len(every) > 2 else list(range(len(every)))
    else:
        order = []
    return {"episodes": out, "display_order": order}
