"""Extract local, body-supported fine-group labels without model calls."""

from collections import Counter
import math
import re

from sklearn.feature_extraction.text import ENGLISH_STOP_WORDS, strip_accents_unicode

from compute import STOP_WORDS

CONNECTORS = set("à au aux avec d de des du en for in l la le les of par pour sur to un une".split())
STOP = frozenset(strip_accents_unicode(word) for word in (
    STOP_WORDS | ENGLISH_STOP_WORDS | CONNECTORS | set("""
    avoir vais aller faire part partie temps chose choses enfin ensuite vraiment souvent
    pourtant finalement plutôt presque nouveau nouvelle moyen bonne mauvais jour jours journée
    matin soir hier demain mois année mardi mercredi jeudi vendredi samedi dimanche lundi
    janvier février mars avril mai juin juillet août septembre octobre novembre décembre
    savoir voit voir penser pense trouve mettre mieux moment petite grand grande gros grosse
    beaucoup certaines certains déjà juste plusieurs plupart dit dire prendre donner donne
    veux voudrais souhaite suppose ainsi premier première toujours jamais rien truc trucs
    types niveau besoin besoins problème idée gens suite sens envie manière rapport
    """.split())
))
CONNECTORS = frozenset(strip_accents_unicode(word) for word in CONNECTORS)
TOKEN = re.compile(r"[^\W\d_]+(?:['’\-][^\W\d_]+)*")
BREAK = re.compile(r"[\n.!?,:;/…—–()[\]“”\"]+")
ADDRESS = re.compile(r"https?://\S+|www\.\S+|[\w.+-]+@[\w.-]+\.\w+", re.IGNORECASE)
CLITIC = re.compile(r"^(?:[ldmnstj]|qu)['’]", re.IGNORECASE)
MAX_LABEL = 80


def sentences(text):
    for part in BREAK.split(ADDRESS.sub(" ", text)):
        words = TOKEN.findall(part)
        if words:
            yield words


def word_key(surface):
    return strip_accents_unicode(CLITIC.sub("", surface)).casefold()


def terms(text, vocabulary, wanted=None):
    """One occurrence per trace; retain a spelling from that trace for display."""
    found = {}
    for words in sentences(text):
        keys = [word_key(word) for word in words]
        # Merge a simple plural only when we saw its singular form in this Atlas.
        keys = [key[:-1] if len(key) >= 5 and key.endswith("s") and key[:-1] in vocabulary
                else key for key in keys]
        useful = [len(key) >= 3 and key not in STOP for key in keys]
        for start, use in enumerate(useful):
            if not use:
                continue
            for end in range(start, min(start + 3, len(words))):
                if not useful[end] or any(not useful[mid] and keys[mid] not in CONNECTORS
                                          for mid in range(start + 1, end)):
                    continue
                key = tuple(keys[start:end + 1])
                if key in found or (wanted is not None and key not in wanted):
                    continue
                label = " ".join([CLITIC.sub("", words[start]), *words[start + 1:end + 1]])
                if len(label) <= MAX_LABEL:
                    found[key] = label
    return found


def group_candidates(members, titles, bodies, vocabulary):
    body_counts, title_counts = Counter(), Counter()
    spellings = {}
    for index in members:
        seen = terms(bodies[index], vocabulary)
        body_counts.update(seen.keys())
        for key, spelling in seen.items():
            spellings.setdefault(key, spelling)
    size = len(members)
    # A narrow phrase needs more evidence than a single word in large groups.
    eligible = {key for key, count in body_counts.items() if count >= (
        (3 if size >= 18 else 2) if len(key) == 1 else max(2, math.ceil(.30 * size))
    )}
    for index in members:
        title_counts.update(terms(titles[index], vocabulary, eligible).keys())
    return {key: (body_counts[key], title_counts[key], spellings[key]) for key in eligible}


def choose_label(members, bodies, vocabulary, candidates, population):
    size = len(members)
    ranked = []
    for key, (support, in_titles, label) in candidates.items():
        lift = ((support + .75) / (size + 1.5)) / (
            (population[key] - support + .75) / (len(bodies) - size + 1.5)
        )
        if lift < 1.65:
            continue
        score = (support / size) ** .95 * math.log1p(min(lift, 35))
        score *= (1 + .22 * (len(key) - 1)) * (1 + min(.30, .65 * in_titles / support))
        ranked.append((score, support, key, label))
    ranked.sort(key=lambda item: (-item[0], -item[1], item[2]))
    if not ranked:
        return None

    score, _, key, label = ranked[0]
    if len(key) == 1:
        # Prefer a phrase actually used together when it covers a substantial
        # part of the group and scores nearly as well as the best single word.
        for weight, support, phrase, spelling in ranked[1:]:
            if weight < .82 * score:
                break
            if len(phrase) > 1 and support >= max(3, math.ceil(.40 * size)):
                return spelling[0].upper() + spelling[1:]
        # Two words can read better than a generic singleton, but only if the
        # pair is supported by the same bodies and adds distinct wording.
        partners = [(other, spelling) for weight, _, other, spelling in ranked[1:8]
                    if len(other) == 1 and weight >= .65 * score
                    and not key[0].startswith(other[0]) and not other[0].startswith(key[0])
                    and len(label) + 3 + len(spelling) <= MAX_LABEL]
        if partners:
            wanted = {key, *(other for other, _ in partners)}
            together = Counter()
            for index in members:
                seen = terms(bodies[index], vocabulary, wanted)
                if key in seen:
                    together.update(other for other, _ in partners if other in seen)
            for other, spelling in partners:
                if together[other] >= max(2, math.ceil(.25 * size)):
                    label = f"{label} · {spelling}"
                    break
    return label[0].upper() + label[1:]


def fallback_titles(rows, groups):
    if not groups:
        return []
    bodies = [row.get("body_excerpt") or "" for row in rows]
    if not any(bodies):
        return [None] * len(groups)
    titles = [row["title"] for row in rows]
    vocabulary = {word_key(word) for text in (*titles, *bodies)
                  for sentence in sentences(text) for word in sentence}
    candidates = [group_candidates(group, titles, bodies, vocabulary) for group in groups]
    # Only keep corpus frequencies for terms with evidence in a fine group.
    wanted = set().union(*candidates)
    population = Counter(key for body in bodies for key in terms(body, vocabulary, wanted)) if wanted else Counter()
    return [choose_label(group, bodies, vocabulary, choices, population)
            for group, choices in zip(groups, candidates, strict=True)]
