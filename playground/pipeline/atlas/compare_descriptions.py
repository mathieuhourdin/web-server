"""Compare hosted and local descriptions on exactly one private atlas group."""

import argparse
import json
import os
from pathlib import Path
import subprocess
from time import monotonic

from atlas import OUTPUT, load_traces
import describe


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    parser.add_argument("--group", type=int, default=0)
    parser.add_argument("--binary", type=Path, required=True)
    args = parser.parse_args()
    if args.group < 0:
        parser.error("--group must be nonnegative")
    result = json.loads((OUTPUT / "full" / "results.json").read_text(encoding="utf-8"))
    groups = result["variants"][0]["groups"]
    if args.group >= len(groups):
        parser.error("--group is outside the saved result")
    group = groups[args.group]
    ids = {representative["id"] for representative in group["representatives"]}
    traces = [trace for trace in load_traces(args.dataset) if trace.id in ids]
    if not 1 <= len(traces) == len(ids) <= 4:
        raise SystemExit("The saved representative IDs do not match this export")
    inputs = []
    for trace in traces:  # Already chronological.
        excerpt = trace.body if len(trace.body) <= 1400 else trace.body[:900] + "\n[…]\n" + trace.body[-480:]
        inputs.append({"title": trace.title[:256], "excerpt": excerpt})
    os.umask(0o077)
    start = monotonic()
    proc = subprocess.run(
        [str(args.binary.resolve()), "--compare"], input=json.dumps(inputs), text=True,
        capture_output=True, timeout=50, check=False,
    )
    if proc.returncode != 0:
        raise SystemExit("The OpenAI comparison request failed; no source or response was logged")
    hosted = json.loads(proc.stdout)
    hosted["seconds"] = round(monotonic() - start, 2)
    prompt = Path(__file__).resolve().parents[3] / "src/entities_v2/derived_context/writing_atlas/description_system.md"
    describe.SYSTEM = prompt.read_text(encoding="utf-8")
    start = monotonic()
    local = describe.Describer(OUTPUT / "qwen3-0.6b-c1899de").describe(inputs)
    report = {
        "group_index": args.group, "group_size": group["size"], "representative_count": len(inputs),
        "openai": hosted,
        "qwen": {"model": "Qwen3-0.6B", "description": local, "seconds": round(monotonic() - start, 2)},
    }
    path = OUTPUT / "description-comparison.json"
    path.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"Compared one group with {len(inputs)} excerpts; OpenAI valid={hosted['description'] is not None}, "
          f"Qwen valid={local is not None}. Private report: {path}")


if __name__ == "__main__":
    main()
