#!/usr/bin/env python3
"""Chunking experiment for writing dimensions on the 50 blind-review entries.

Compares ways of cutting an entry (sentences, small/medium/large windows,
sliding windows, semantic cuts, LLM cuts) and ways of turning chunk scores into
an entry score (mean, max, top quarter, soft max, share above a threshold,
whole+max), against the whole-entry vector. Two questions:

1. intensity: partial Spearman with the 0–3 blind ratings, given length;
2. "any chunk": does the entry show the quality somewhere (rating >= 2)?
   measured as ROC AUC.

Differences are bootstrapped over entries. Chunk vectors are embedded locally
and cached in the gitignored output directory; nothing leaves the machine.
"""

import argparse
import json
import os
import re
from pathlib import Path

import numpy as np
from scipy.stats import rankdata
from sklearn.metrics import roc_auc_score
from sklearn.preprocessing import normalize

from atlas import MODEL_DIR, MODEL_REVISION, OUTPUT, embed, load_model
from dimension_candidates import axis_of
from dimension_paragraphs import axes as round1_axes, partial, passages
from dimension_round2 import TARGETS, vectors_for
from dimension_round2_seeds import REUSED, ROUND2
from writing_modes import cached_dataset, unit

ROUND2_KEPT = ("relational", "past", "future", "narrative", "tension", "curiosity",
               "gratitude_casual", "fatigue", "rumination")
SENTENCE_END = re.compile(r"(?<=[.!?…])\s+(?=[A-ZÀ-ÖØ-Ý«\"(\-–*•])")


# ---- cutting ------------------------------------------------------------------

def sentences(body, tiny=40):
    pieces = []
    for line in body.splitlines():
        line = line.strip()
        if line:
            pieces += [s.strip() for s in SENTENCE_END.split(line) if s.strip()]
    merged = []
    for s in pieces:  # glue fragments ("Objectifs :", list bullets) to the next piece
        if merged and len(merged[-1]) < tiny:
            merged[-1] = f"{merged[-1]} {s}"
        else:
            merged.append(s)
    return merged or [body.strip()]


def pack(units, low, high):
    """Greedy packing of sentences into chunks of about low..high characters."""
    out, current = [], ""
    for u in units:
        if current and len(current) + len(u) > high:
            out.append(current)
            current = ""
        current = f"{current} {u}".strip()
        if len(current) >= low:
            out.append(current)
            current = ""
    if current:
        if out and len(current) < low / 2:
            out[-1] = f"{out[-1]} {current}"
        else:
            out.append(current)
    return out


def sliding(body):
    units = pack(sentences(body), 150, 300)
    return units if len(units) < 2 else [f"{a} {b}" for a, b in zip(units, units[1:])]


def semantic(body, vec, min_chars=150, max_chars=1500):
    """Cut where the two sentences before a boundary stop resembling the two after."""
    sents = sentences(body)
    if len(sents) < 3:
        return [" ".join(sents)]
    v = np.stack([vec[s] for s in sents])
    sims = []
    for i in range(1, len(sents)):
        before, after = unit(v[max(0, i - 2):i].mean(0)), unit(v[i:i + 2].mean(0))
        sims.append(float(before @ after))
    sims = np.array(sims)
    threshold = sims.mean() - 0.5 * sims.std()
    out, current = [], sents[0]
    for i, s in enumerate(sents[1:]):
        cut = (sims[i] < threshold and len(current) >= min_chars) or len(current) + len(s) > max_chars
        if cut:
            out.append(current)
            current = s
        else:
            current = f"{current} {s}"
    if out and len(current) < min_chars / 2:
        out[-1] = f"{out[-1]} {current}"
    else:
        out.append(current)
    return out


def llm(body, anchors):
    text = body.strip()
    norm = text.replace("’", "'")
    cuts = []
    for a in anchors:
        a = a.replace("’", "'")
        assert norm.count(a) == 1, f"anchor not unique or missing: {a!r}"
        i = norm.index(a)
        # back to the start of the sentence or line holding the anchor
        start = max(norm.rfind("\n", 0, i), *(norm.rfind(p, 0, i) + 1 for p in (". ", "! ", "? ", "… ")))
        cuts.append(start + 1 if start >= 0 else 0)
    bounds = [0, *sorted(set(cuts)), len(text)]
    return [c for c in (text[a:b].strip() for a, b in zip(bounds, bounds[1:])) if c]


# ---- aggregating --------------------------------------------------------------

def aggregate(scores, lengths, ref):
    """ref: (global chunk std, global 75th percentile) for this chunker and axis."""
    std, high = ref
    tau = 0.5 * std
    return {
        "mean": scores.mean(),
        "max": scores.max(),
        "top25": np.sort(scores)[-max(1, len(scores) // 4):].mean(),
        "softmax": tau * np.log(np.mean(np.exp((scores - scores.max()) / tau))) + scores.max(),
        "share": float(lengths[scores > high].sum() / lengths.sum()),
    }


def bootstrap(fn, n, rng, reps):
    return np.array([fn(rng.integers(0, n, n)) for _ in range(reps)])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    parser.add_argument("--device", default="auto", choices=("auto", "cpu", "mps", "cuda"))
    parser.add_argument("--bootstrap", type=int, default=300)
    args = parser.parse_args()
    os.umask(0o077)
    out = OUTPUT / "writing-modes"
    rng = np.random.default_rng(0)

    traces, vectors, _, _ = cached_dataset(args.dataset)
    index = {t.id: i for i, t in enumerate(traces)}
    review = json.loads((out / "blind-review.json").read_text(encoding="utf-8"))
    entries = [traces[index[c["trace_id"]]] for c in review]
    bodies = [t.body for t in entries]
    whole = vectors[[index[c["trace_id"]] for c in review]]
    length = np.log([len(b) for b in bodies])
    anchors = json.loads((out / "llm-segments.json").read_text(encoding="utf-8"))["anchors"]

    # Labels from both blind rounds; 21 qualities.
    labels = {}
    for name in ("llm-labels.json", "llm-labels-2.json"):
        r = json.loads((out / name).read_text(encoding="utf-8"))
        for j, k in enumerate(r["keys"]):
            labels[k] = np.array([r["labels"][str(c["case"])][j] for c in review])

    # Axes: round 1 (as in dimension_paragraphs) and round 2.
    axes = {k: a for k, a in round1_axes().items() if "(" not in k}
    seeds = REUSED | ROUND2
    svec = vectors_for([s for d in seeds.values() for p in d["build"] + d["validation"] for s in p],
                       out / "round2-vectors.npz", args.device)
    for name in ROUND2_KEPT:
        axes[TARGETS[name][0]] = axis_of(seeds[name]["build"], svec)
    assert set(axes) <= set(labels), set(axes) - set(labels)

    # Chunks. Sentence vectors are needed first for semantic cuts.
    sents = [sentences(b) for b in bodies]
    cache = out / "chunk-vectors.npz"
    known = {}
    for path in (out / "paragraph-vectors.npz", cache):
        if path.exists():
            with np.load(path, allow_pickle=False) as c:
                if c["model_revision"].item() == MODEL_REVISION:
                    known.update(zip(c["texts"].tolist(), c["vectors"], strict=True))
    model = None

    def ensure(texts):
        nonlocal model
        missing = [t for t in dict.fromkeys(texts) if t not in known]
        if not missing:
            return
        if model is None:
            model, device = load_model(MODEL_DIR, args.device, min(4, os.cpu_count() or 1))
            print(f"Embedding on {device}; review entries only", flush=True)
        print(f"  {len(missing)} new chunks", flush=True)
        known.update(zip(missing, normalize(embed(model, missing, 16).astype(np.float64)), strict=True))
        np.savez_compressed(cache, model_revision=MODEL_REVISION, texts=np.asarray(list(known)),
                            vectors=np.stack(list(known.values())))

    ensure([s for ss in sents for s in ss])
    chunkers = {
        "sentence": sents,
        "small 150-300": [pack(s, 150, 300) for s in sents],
        "current 300-1200": [passages(b) for b in bodies],
        "split 300-1200": [pack(s, 300, 1200) for s in sents],
        "large 800-2000": [pack(s, 800, 2000) for s in sents],
        "sliding 2x150-300": [sliding(b) for b in bodies],
        "semantic": [semantic(b, known) for b in bodies],
        "llm": [llm(b, anchors[str(c["case"])]) for b, c in zip(bodies, review)],
    }
    qwen = out / "qwen-segments.json"
    if qwen.exists():
        starts = json.loads(qwen.read_text(encoding="utf-8"))["starts"]
        chunkers["qwen 0.6B"] = [
            [" ".join(ss[a:b]) for a, b in zip([0, *starts[str(c["case"])]], [*starts[str(c["case"])], len(ss)])]
            for ss, c in zip(sents, review)]
    ensure([c for cs in chunkers.values() for chunks in cs for c in chunks])

    print("\nchunker               chunks  per entry (median/max)  chars (median)")
    for name, cs in chunkers.items():
        n = [len(c) for c in cs]
        print(f"{name:22}{sum(n):7}  {np.median(n):10.0f} /{max(n):3}         {int(np.median([len(x) for c in cs for x in c])):6}")

    # Scores: per quality, per (chunker, aggregation), one value per entry.
    keys = list(axes)
    scores = {k: {"whole": whole @ axes[k]} for k in keys}
    for cname, cs in chunkers.items():
        for k in keys:
            per = [np.array([known[x] @ axes[k] for x in chunks]) for chunks in cs]
            flat = np.concatenate(per)
            ref = (flat.std() or 1e-6, np.percentile(flat, 75))
            aggs = [aggregate(p, np.array([len(x) for x in chunks], float), ref) for p, chunks in zip(per, cs)]
            for a in aggs[0]:
                scores[k][f"{cname} | {a}"] = np.array([g[a] for g in aggs])
            mx = scores[k][f"{cname} | max"]
            scores[k][f"{cname} | whole+max"] = rankdata(scores[k]["whole"]) + rankdata(mx)
    combos = list(scores[keys[0]])

    def rho(k, combo, idx=slice(None)):
        return partial(labels[k][idx], scores[k][combo][idx], length[idx])

    def auc(k, combo, idx=slice(None)):
        y = labels[k][idx] >= 2
        if y.sum() < 4 or (~y).sum() < 4:
            return np.nan
        return roc_auc_score(y, scores[k][combo][idx])

    present = [k for k in keys if 4 <= (labels[k] >= 2).sum() <= 46]
    table = {}
    for combo in combos:
        d_rho = np.array([rho(k, combo) - rho(k, "whole") for k in keys])
        d_auc = np.array([auc(k, combo) - auc(k, "whole") for k in present])
        table[combo] = dict(d_rho=float(np.mean(d_rho)), d_auc=float(np.nanmean(d_auc)),
                            better=int((d_rho > 0.1).sum()), worse=int((d_rho < -0.1).sum()))
    best = sorted(combos[1:], key=lambda c: -table[c]["d_rho"])[:8]
    best_auc = sorted(combos[1:], key=lambda c: -table[c]["d_auc"])[:5]
    for combo in dict.fromkeys(best + best_auc):
        boot = bootstrap(lambda i: np.mean([rho(k, combo, i) - rho(k, "whole", i) for k in keys]),
                         len(review), rng, args.bootstrap)
        table[combo]["ci_rho"] = [float(x) for x in np.percentile(boot, [5, 95])]

    print(f"\nmean over {len(keys)} qualities, change versus the whole-entry vector "
          f"(AUC over the {len(present)} qualities with enough present/absent entries)")
    print(f"{'chunker | aggregation':34}{'Δρ':>7}{'90% CI':>16}{'ΔAUC':>8}{'>+.1':>6}{'<-.1':>6}")
    for combo in sorted(combos[1:], key=lambda c: -table[c]["d_rho"]):
        t = table[combo]
        ci = f"[{t['ci_rho'][0]:+.2f},{t['ci_rho'][1]:+.2f}]" if "ci_rho" in t else ""
        print(f"{combo:34}{t['d_rho']:+7.2f}{ci:>16}{t['d_auc']:+8.2f}{t['better']:6}{t['worse']:6}")

    print("\nper quality: whole, a few fixed choices, and the best combination (optimistic)")
    fixed = ["sentence | max", "split 300-1200 | max", "llm | max", "llm | top25", "llm | mean", "semantic | max"]
    print(f"{'quality':16}{'whole':>7}" + "".join(f"{f.replace(' | ', ':')[:14]:>15}" for f in fixed)
          + f"{'AUC whole/llm max':>19}   best")
    per_quality = {}
    for k in keys:
        r = {c: rho(k, c) for c in combos}
        b = max(combos, key=r.get)
        per_quality[k] = dict(whole=round(r["whole"], 2), best=b, best_rho=round(r[b], 2),
                              **{f: round(r[f], 2) for f in fixed})
        aw, al = auc(k, "whole"), auc(k, "llm | max")
        print(f"{k:16}{r['whole']:7.2f}" + "".join(f"{r[f]:15.2f}" for f in fixed)
              + f"{aw:10.2f}/{al:.2f}" + f"   {b} {r[b]:.2f}")
    (out / "chunking-results.json").write_text(
        json.dumps({"combos": table, "qualities": per_quality}, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
