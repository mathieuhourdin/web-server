#!/usr/bin/env bash
set -euo pipefail
here="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
base="${WRITING_ATLAS_BASE_COMPOSE:-/home/mathieu/docker-compose.yml}"
project="${WRITING_ATLAS_COMPOSE_PROJECT:-mathieu}"
mode="${1:-group}"

files=(-f "$base" -f "$here/compose.yml")
service=writing-atlas
args=()
case "$mode" in
    # Legacy one-shot: embeds missing finalized traces, then groups. Refuses to
    # run while the persistent embedding worker is up.
    group) ;;
    # Grouping and UMAP only; use this once the embedding worker is enabled.
    group-only) args=(--group-only) ;;
    enrich) files+=(-f "$here/enrichment.compose.yml") ;;
    embeddings-up|embeddings-down|embeddings-logs)
        files+=(-f "$here/embedding-worker.compose.yml")
        service=writing-atlas-embeddings ;;
    *) printf 'Usage: run-pilot.sh [group|group-only|enrich|embeddings-up|embeddings-down|embeddings-logs]\n' >&2; exit 2 ;;
esac
compose=(docker compose -p "$project" "${files[@]}")
case "$mode" in
    embeddings-down) exec "${compose[@]}" --profile atlas-embeddings stop "$service" ;;
    embeddings-logs) exec "${compose[@]}" --profile atlas-embeddings logs --tail 200 "$service" ;;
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
if [ "$mode" = embeddings-up ]; then
    # The restart policy keeps it alive; the connection string lives only in the
    # container's environment, as for the one-shot jobs.
    exec "${compose[@]}" --profile atlas-embeddings up -d --no-deps --force-recreate "$service"
fi
exec "${compose[@]}" run --rm --no-deps -T "$service" ${args[@]+"${args[@]}"}
