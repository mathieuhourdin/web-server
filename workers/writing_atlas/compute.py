"""Local model and clustering primitives shared by the job and playground."""

from collections import Counter
import re

import numpy as np
from sklearn.cluster import HDBSCAN
from sklearn.decomposition import PCA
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


def chunks(tokenizer, text):
    offsets = tokenizer(text, add_special_tokens=False, truncation=False,
                        return_offsets_mapping=True, verbose=False)["offset_mapping"]
    if not offsets:
        yield text, 1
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
        yield text[left:right], end - start
        start = end


def embed(model, texts, batch_size, max_chunks=None):
    parts = [list(chunks(model.tokenizer, text)) for text in texts]
    if max_chunks is not None:
        # Keep coverage of the beginning, middle and end of very long traces.
        parts = [group if len(group) <= max_chunks else [
            group[i] for i in np.linspace(0, len(group) - 1, max_chunks, dtype=int)
        ] for group in parts]
    vectors = model.encode(
        [text for group in parts for text, _ in group],
        batch_size=batch_size, normalize_embeddings=True, show_progress_bar=False,
    )
    cursor = 0
    result = []
    for group in parts:
        end = cursor + len(group)
        vector = np.average(vectors[cursor:end], axis=0, weights=[n for _, n in group])
        norm = np.linalg.norm(vector)
        if not np.isfinite(norm) or norm == 0:
            raise ValueError("Invalid embedding")
        result.append((vector / norm).astype(np.float32))
        cursor = end
    return np.stack(result)


def cosine_similarity(vectors):
    vectors = vectors.astype(np.float64, copy=False)
    return np.clip(vectors @ vectors.T, -1, 1)


def reduce_vectors(vectors):
    dimensions = min(32, len(vectors) - 1, vectors.shape[1])
    return normalize(PCA(n_components=dimensions, svd_solver="full").fit_transform(
        vectors.astype(np.float64)
    ))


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
