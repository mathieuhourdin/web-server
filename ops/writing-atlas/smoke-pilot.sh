#!/usr/bin/env bash
set -euo pipefail
here="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
mode="${1:-embed}"
case "$mode" in
    embed) model="$here/models/bge-m3-5617a9f" ;;
    describe) model="$here/models/qwen3-0.6b-c1899de" ;;
    *) printf 'Usage: smoke-pilot.sh [embed|describe]\n' >&2; exit 2 ;;
esac
test -d "$model"
container_name="hupo-atlas-smoke-$mode-$$"
cpus="${WRITING_ATLAS_CPUS:-0.5}"
memory="${WRITING_ATLAS_MEMORY_LIMIT:-4g}"
timeout --kill-after=15s 240s docker run --rm -i --init --name "$container_name" \
    --network none --read-only --tmpfs /tmp:size=64m --cap-drop ALL \
    --security-opt no-new-privileges:true --pids-limit 128 \
    --cpus "$cpus" --memory "$memory" --memory-swap "$memory" \
    --env HOME=/tmp --env HF_HUB_OFFLINE=1 --env HF_HUB_DISABLE_TELEMETRY=1 \
    --env OMP_NUM_THREADS=1 --env OPENBLAS_NUM_THREADS=1 --env TOKENIZERS_PARALLELISM=false \
    --env PYTHONDONTWRITEBYTECODE=1 \
    --mount "type=bind,source=$model,target=/models/test,readonly" \
    --entrypoint /opt/atlas/bin/python hupo-writing-atlas:local - "$mode" <<'PY'
import contextlib
import io
import json
from pathlib import Path
import resource
import sys
import time

sys.path.insert(0, "/opt/writing-atlas")
import worker

mode = sys.argv[1]
title = "Semis au jardin"
body = "Les semis de tomates ont germé. J'arrose le matin et j'abrite les jeunes pousses du vent."
row = {"title": title, "content": body} if mode == "embed" else {"title": title, "excerpt": body}
input_buffer = io.StringIO(json.dumps({"op": mode, "rows": [row]}) + "\n")
result_buffer = io.StringIO()
start = time.monotonic()
sys.stdin = input_buffer
with contextlib.redirect_stdout(result_buffer):
    worker.main(Path("/models/test"))
result = json.loads(result_buffer.getvalue())
if mode == "embed":
    assert len(result) == 1 and len(result[0]) == 1024
else:
    assert set(result or {}) == {"title", "summary"}
peak = Path("/sys/fs/cgroup/memory.peak")
if not peak.exists():
    peak = Path("/sys/fs/cgroup/memory/memory.max_usage_in_bytes")
print(json.dumps({
    "mode": mode, "ok": True, "seconds": round(time.monotonic() - start, 1),
    "peak_rss_mib": round(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1024),
    "cgroup_peak_mib": round(int(peak.read_text()) / 1024**2) if peak.is_file() else None,
}))
PY
