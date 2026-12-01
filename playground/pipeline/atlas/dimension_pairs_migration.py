#!/usr/bin/env python3
"""Write a migration that serves chosen candidate pairs (dimension_pairs_eval.py).

  add      keep the served pairs and append the candidates after them ("merged")
  replace  serve the candidates only ("new"); the down migration restores the
           served pairs from the export

Refuses any sentence matching the private blocklist (one pattern per line in
the gitignored output dir; patterns with a capital are case-sensitive), so names and details from the
journal never reach the repository or the database. After deploy, the API
applies the migration and the embedding worker embeds the new pairs and
rebuilds the axes.
"""

import argparse
import json
import re
import sys
from pathlib import Path

from atlas import OUTPUT

BLOCKLIST = OUTPUT / "writing-modes" / "privacy-blocklist.txt"
MIGRATIONS = Path(__file__).resolve().parents[3] / "migrations"


def blocked(texts):
    patterns = [l.strip() for l in BLOCKLIST.read_text(encoding="utf-8").splitlines()
                if l.strip() and not l.startswith("#")]
    # A pattern with a capital (a name) matches case-sensitively, so "Rose" the
    # person is caught but not "rose" the flower; lowercase patterns match any case.
    rx = [re.compile(r"(?<!\w)" + re.escape(pat) + r"(?!\w)", 0 if pat != pat.lower() else re.IGNORECASE)
          for pat in patterns]
    return sorted({m.group(0) for t in texts for r in rx for m in [r.search(t)] if m})


def q(text):
    return "'" + text.replace("'", "''") + "'"


def values(rows):
    return ",\n".join(f"    ({q(d)}, '{p}', {k}, {q(c)}, {q(n)})" for d, p, k, c, n in rows)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("served_pairs", type=Path, help="JSON export of the served pairs, with texts")
    parser.add_argument("--sets", nargs="+", required=True, help="seed modules with PAIRS")
    parser.add_argument("--add", nargs="*", default=[])
    parser.add_argument("--replace", nargs="*", default=[])
    parser.add_argument("--name", required=True, help="migration directory, e.g. 2026-12-01-200000_atlas_dimension_pairs_round5")
    parser.add_argument("--comment", required=True)
    args = parser.parse_args()
    pairs = {}
    for module in args.sets:
        pairs.update(__import__(module).PAIRS)
    dims = args.add + args.replace
    texts = [s for d in dims for p in pairs[d].values() for pair in p for s in pair]
    if hit := blocked(texts):
        sys.exit(f"refused: candidate sentences match the private blocklist ({len(hit)} patterns)")
    if any(len(t) > 1000 for t in texts):
        sys.exit("refused: a sentence is longer than 1000 characters")
    served = json.loads(args.served_pairs.read_text(encoding="utf-8"))
    top = {}
    for r in served:
        top[(r["d"], r["purpose"])] = max(top.get((r["d"], r["purpose"]), 0), r["pos"])
    inserted, removed = [], []
    for d in dims:
        for purpose in ("build", "validation"):
            start = top.get((d, purpose), 0) if d in args.add else 0
            inserted += [(d, purpose, start + i, c, n) for i, (c, n) in enumerate(pairs[d][purpose], 1)]
    for r in served:
        if r["d"] in args.replace:
            removed.append((r["d"], r["purpose"], r["pos"], r["clear_text"], r["neutral_text"]))
    columns = "INSERT INTO atlas_dimension_pairs (dimension_id, purpose, position, clear_text, neutral_text) VALUES\n"
    up = "".join(f"-- {line}\n" for line in args.comment.splitlines()) + "\n"
    if args.replace:
        up += ("DELETE FROM atlas_dimension_pairs WHERE dimension_id IN ("
               + ", ".join(map(q, args.replace)) + ");\n\n")
    up += columns + values(inserted) + ";\n"
    down = ("DELETE FROM atlas_dimension_pairs p USING (VALUES\n"
            + ",\n".join(f"    ({q(d)}, '{p}', {k})" for d, p, k, _, _ in inserted)
            + "\n) AS n(dimension_id, purpose, position)\n"
              "WHERE p.dimension_id = n.dimension_id AND p.purpose = n.purpose AND p.position = n.position;\n")
    if removed:
        down += "\n" + columns + values(sorted(removed)) + ";\n"
    out = MIGRATIONS / args.name
    out.mkdir(exist_ok=False)
    (out / "up.sql").write_text(up, encoding="utf-8")
    (out / "down.sql").write_text(down, encoding="utf-8")
    print(f"{out}: {len(inserted)} pairs inserted, {len(removed)} served pairs replaced")


if __name__ == "__main__":
    main()
