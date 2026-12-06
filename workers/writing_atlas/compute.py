"""Local model and clustering primitives shared by the job and playground."""

from collections import Counter
import random
import re

import numpy as np
from sklearn.cluster import HDBSCAN, KMeans
from sklearn.decomposition import PCA
from sklearn.metrics import silhouette_score
from sklearn.preprocessing import normalize

MODEL_REVISION = "5617a9f61b028005a4858fdac845db406aefb181"
CHUNK_TOKENS = 480

STOP_WORDS = set("""
alors assez après aussi autre aux avec avoir avait avons beaucoup bien cette ces chez comme comment
dans depuis des donc dont elle elles encore entre est fait fois ici ils je les leur leurs lui mais
maintenant même mes moi moins mon notre nous par parce pas pendant petit peu plus pour pourquoi
puis quand quel quelle que qui quoi sans ses sont sous suis sur tout toute tous très trop une vos
votre vous était étaient être cela ceci ceux celle vers avant the this that of and or were was is
are with for from into have has had since these those been not but would could should can will
you your our their they them then there here when what who more very just about some only all how
""".split())


def load_model(model_dir, device, threads):
    import torch
    from sentence_transformers import SentenceTransformer

    if device == "auto":
        device = "mps" if torch.backends.mps.is_available() else (
            "cuda" if torch.cuda.is_available() else "cpu"
        )
    if device == "cpu":
        torch.set_num_threads(threads)
    model = SentenceTransformer(
        str(model_dir), device=device, local_files_only=True, trust_remote_code=False,
        model_kwargs={"use_safetensors": False, "weights_only": True},
    )
    model.max_seq_length = 512
    return model, device


def chunk_spans(tokenizer, text):
    """(start, end, token count) of each chunk of `text`: CHUNK_TOKENS tokens,
    cut at a paragraph break when one is near the end."""
    offsets = tokenizer(text, add_special_tokens=False, truncation=False,
                        return_offsets_mapping=True, verbose=False)["offset_mapping"]
    if not offsets:
        yield 0, len(text), 1
    start = 0
    while start < len(offsets):
        end = min(start + CHUNK_TOKENS, len(offsets))
        if end < len(offsets):
            for split in range(end, max(start, end - 80), -1):
                if "\n\n" in text[offsets[split - 1][1]:offsets[split][0]]:
                    end = split
                    break
        left = 0 if start == 0 else offsets[start][0]
        right = len(text) if end == len(offsets) else offsets[end][0]
        yield left, right, end - start
        start = end


def chunks(tokenizer, text):
    for left, right, tokens in chunk_spans(tokenizer, text):
        yield text[left:right], tokens


def sampled(count, max_chunks):
    """Indices of the chunks that make the trace vector: all, or max_chunks spread
    over the beginning, middle and end of very long traces."""
    if max_chunks is None or count <= max_chunks:
        return list(range(count))
    return np.linspace(0, count - 1, max_chunks, dtype=int).tolist()


def weighted_mean(vectors, weights):
    vector = np.average(vectors, axis=0, weights=weights)
    norm = np.linalg.norm(vector)
    if not np.isfinite(norm) or norm == 0:
        raise ValueError("Invalid embedding")
    return (vector / norm).astype(np.float32)


def embed(model, texts, batch_size, max_chunks=None):
    parts = [list(chunks(model.tokenizer, text)) for text in texts]
    # Keep coverage of the beginning, middle and end of very long traces.
    parts = [[group[i] for i in sampled(len(group), max_chunks)] for group in parts]
    vectors = model.encode(
        [text for group in parts for text, _ in group],
        batch_size=batch_size, normalize_embeddings=True, show_progress_bar=False,
    )
    cursor = 0
    result = []
    for group in parts:
        end = cursor + len(group)
        result.append(weighted_mean(vectors[cursor:end], [n for _, n in group]))
        cursor = end
    return np.stack(result)


def model_input(title, body):
    """The text embedded for a trace, and the position of `body` inside it."""
    raw = f"{title}\n\n{body}"
    lead = len(raw) - len(raw.lstrip())
    return raw.strip(), len(title) + 2 - lead


def embed_passages(model, rows, batch_size, max_chunks=8):
    """Every chunk of each trace, with its vector and its character range in the
    content, plus the trace vector exactly as `embed` computes it.

    `content` is the trace's embedding body (atlas_embedding_body, which shortens
    very long traces); `full_content`, when present, is the longer text whose
    passages are kept. The trace vector always comes from `content`.
    """
    jobs = []
    for row in rows:
        full = row.get("full_content")
        text, offset = model_input(row["title"], full if full is not None else row["content"])
        spans = list(chunk_spans(model.tokenizer, text))
        length = len(full if full is not None else row["content"])
        passages = []
        for left, right, tokens in spans:
            start = min(length, max(0, left - offset))
            passages.append((text[left:right], tokens, start, min(length, max(start, right - offset))))
        jobs.append((row, full, passages))
    texts = [p[0] for _, _, passages in jobs for p in passages]
    vectors = model.encode(texts, batch_size=batch_size, normalize_embeddings=True,
                           show_progress_bar=False) if texts else np.zeros((0, 1024))
    shortened = [f"{row['title']}\n\n{row['content']}".strip() for row, full, _ in jobs if full is not None]
    short_vectors = iter(embed(model, shortened, batch_size, max_chunks) if shortened else [])
    result, cursor = [], 0
    for row, full, passages in jobs:
        own = vectors[cursor:cursor + len(passages)]
        cursor += len(passages)
        if full is None:
            keep = sampled(len(passages), max_chunks)
            vector = weighted_mean(own[keep], [passages[i][1] for i in keep])
        else:
            vector = next(short_vectors)
        result.append({
            "vector": vector.tolist(),
            "passages": [{"start": start, "end": end, "tokens": tokens, "vector": v.astype(np.float32).tolist()}
                         for (_, tokens, start, end), v in zip(passages, own, strict=True)],
        })
    return result


def cosine_similarity(vectors):
    vectors = vectors.astype(np.float64, copy=False)
    return np.clip(vectors @ vectors.T, -1, 1)


def reduce_vectors(vectors):
    dimensions = min(32, len(vectors) - 1, vectors.shape[1])
    return normalize(PCA(n_components=dimensions, svd_solver="full").fit_transform(
        vectors.astype(np.float64)
    ))


def group_display_order(centroids):
    """Arrange similar fine groups together without changing their indices."""
    if len(centroids) < 3:
        return list(range(len(centroids)))

    from scipy.cluster.hierarchy import leaves_list, linkage
    from scipy.spatial.distance import squareform

    distances = 1 - cosine_similarity(normalize(centroids))
    np.fill_diagonal(distances, 0)
    hierarchy = linkage(squareform(distances, checks=False), method="average", optimal_ordering=True)
    order = leaves_list(hierarchy).tolist()
    # Reversing a list preserves every adjacency; choose a deterministic orientation.
    return order if order[0] < order[-1] else order[::-1]


def fit_clusters(similarity, method, min_size, min_samples):
    distances = 1 - similarity
    np.fill_diagonal(distances, 0)
    return HDBSCAN(min_cluster_size=min_size, min_samples=min_samples,
                   cluster_selection_method=method, metric="precomputed",
                   copy=True).fit(distances)


def members_and_rankings(labels, similarity):
    counts = Counter(int(label) for label in labels if label >= 0)
    for label in sorted(counts, key=lambda label: (-counts[label], label)):
        members = np.flatnonzero(labels == label)
        pair_similarity = similarity[np.ix_(members, members)]
        # Average similarity to the other traces, not to the trace itself.
        scores = np.clip((pair_similarity.sum(axis=1) - pair_similarity.diagonal())
                         / max(1, len(members) - 1), -1, 1)
        order = np.argsort(-scores, kind="stable")
        ranking = [(members[i], float(scores[i])) for i in order]
        yield label, members, ranking, pair_similarity


def residual_groups(labels, similarity):
    """Find cohesive communities without changing an existing fine group."""
    remaining = np.flatnonzero(labels < 0)
    core = [np.flatnonzero(labels == label) for label in np.unique(labels) if label >= 0]
    residual = np.full(len(labels), -1, dtype=int)
    if not core or len(remaining) < 5:
        return residual

    import igraph as ig

    def cohesion(members):
        pair = similarity[np.ix_(members, members)]
        return (pair.sum() - np.trace(pair)) / (len(members) * (len(members) - 1))

    # Calibrate conservatively against this Atlas's existing groups.
    cutoff = np.quantile([cohesion(members) for members in core], .25)
    remaining_sim = similarity[np.ix_(remaining, remaining)]
    off_diagonal = remaining_sim.copy()
    np.fill_diagonal(off_diagonal, -np.inf)
    neighbors = np.argsort(-off_diagonal, axis=1, kind="stable")[:, :12]
    adjacent = np.zeros(remaining_sim.shape, dtype=bool)
    adjacent[np.arange(len(remaining))[:, None], neighbors] = True
    source, target = np.nonzero(np.triu(adjacent & adjacent.T, k=1))
    if not len(source):
        return residual
    graph = ig.Graph(n=len(remaining), edges=list(zip(source.tolist(), target.tolist())))
    ig.set_random_number_generator(random.Random(42))
    partition = graph.community_leiden(
        objective_function="CPM", resolution=.075,
        weights=remaining_sim[source, target].clip(min=0).tolist(), n_iterations=-1,
    )
    for index, community in enumerate(partition):
        if len(community) < 5:
            continue
        members = remaining[community]
        score = cohesion(members)
        if score < cutoff:
            continue
        closest_core = max(similarity[np.ix_(members, group)].mean() for group in core)
        # Don't add a separate group if it is nearly as close to an existing one.
        if score - closest_core >= .015:
            residual[members] = index
    return residual


def keyword_counts(texts):
    counts = Counter()
    for text in texts:
        words = set(re.findall(r"[^\W\d_]{3,64}\b", text.casefold()))
        counts.update(words - STOP_WORDS)
    return counts


def distinctive_terms(group_words, corpus_words, corpus_size):
    return sorted((word for word, n in group_words.items() if n >= 2), key=lambda word: (
        -group_words[word] * np.log((corpus_size + 1) / (corpus_words[word] + 1)), word,
    ))[:6]


def domain_memberships(reduced, similarity):
    """Find macro centers first, then assign only sufficiently close traces."""
    count = len(reduced)
    if count < 30:
        return []
    distances = 1 - similarity
    np.fill_diagonal(distances, 0)
    max_domains = min(6, max(2, count // 20))
    candidates = []
    for k in range(min(4, max_domains), max_domains + 1):
        fit = KMeans(n_clusters=k, n_init=8, random_state=42).fit(reduced)
        sizes = np.bincount(fit.labels_, minlength=k)
        if int(sizes.min()) < max(8, count * .045):
            continue
        separation = silhouette_score(distances, fit.labels_, metric="precomputed")
        if separation >= .06:
            candidates.append((separation, normalize(fit.cluster_centers_)))
    if not candidates:
        return []
    best = max(score for score, _ in candidates)
    # Prefer a simpler layout if the extra split barely improves separation.
    centers = next(centers for score, centers in candidates if score >= best - .008)
    scores = reduced @ centers.T
    order = np.argsort(-scores, axis=1, kind="stable")
    primary, secondary = order[:, 0], order[:, 1]
    best_score = scores[np.arange(count), primary]
    second_score = scores[np.arange(count), secondary]
    with_secondary = (second_score >= .32) & ((best_score - second_score) <= .075)
    domains = []
    for label in range(len(centers)):
        core = (primary == label) & (best_score >= .25)
        if int(core.sum()) < max(8, count * .045):
            continue
        members = np.flatnonzero(core | ((secondary == label) & with_secondary))
        domains.append((members, scores[:, label]))
    return sorted(domains, key=lambda domain: (-len(domain[0]), int(domain[0][0])))


def domain_representatives(members, scores, similarity, grouped):
    ranking = sorted(members, key=lambda i: (-scores[i], i))
    # Choose from the stronger matches, balancing affinity with varied evidence.
    pool = ranking[:max(4, (len(ranking) + 1) // 2)]
    selected = [pool.pop(0)]
    while pool and len(selected) < 4:
        outside = [i for i in pool if i not in grouped]
        candidates = outside if outside and all(i in grouped for i in selected) else pool
        best = max(candidates, key=lambda i: scores[i] - .45 * max(similarity[i, j] for j in selected))
        selected.append(best)
        pool.remove(best)
    return selected
