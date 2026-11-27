#!/usr/bin/env bash
set -euo pipefail
here="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
base="${WRITING_ATLAS_BASE_COMPOSE:-/home/mathieu/docker-compose.yml}"
project="${WRITING_ATLAS_COMPOSE_PROJECT:-mathieu}"
mode="${1:-group}"

files=(-f "$base" -f "$here/compose.yml")
case "$mode" in
    group) ;;
    enrich) files+=(-f "$here/enrichment.compose.yml") ;;
    *) printf 'Usage: run-pilot.sh [group|enrich]\n' >&2; exit 2 ;;
esac

# Only the connection string is inherited from the already deployed API. Keep it
# off disk, off stdout and out of the command line. Python never inherits it.
WRITING_ATLAS_DATABASE_URL="$(docker compose -p "$project" -f "$base" exec -T web-server printenv DATABASE_URL)"
test -n "$WRITING_ATLAS_DATABASE_URL"
export WRITING_ATLAS_DATABASE_URL
export WRITING_ATLAS_MODEL_PATH="$here/models/bge-m3-5617a9f"
export WRITING_ATLAS_ENRICHMENT_MODEL_PATH="$here/models/qwen3-0.6b-c1899de"
export WRITING_ATLAS_CPUS="${WRITING_ATLAS_CPUS:-0.5}"
export WRITING_ATLAS_BUDGET_SECONDS="${WRITING_ATLAS_BUDGET_SECONDS:-180}"
export WRITING_ATLAS_MEMORY_LIMIT="${WRITING_ATLAS_MEMORY_LIMIT:-4g}"
exec docker compose -p "$project" "${files[@]}" run --rm --no-deps -T writing-atlas
