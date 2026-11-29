#!/usr/bin/env bash
set +x
set -euo pipefail
target="${1:?Usage: run-hosted-descriptions.sh USER_UUID|--pending-domains}"
[[ "$target" == "--pending-domains" || "$target" =~ ^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$ ]]
base="${WRITING_ATLAS_BASE_COMPOSE:-/home/mathieu/docker-compose.yml}"
project="${WRITING_ATLAS_COMPOSE_PROJECT:-mathieu}"
network="${WRITING_ATLAS_NETWORK:-${project}_default}"
compose=(docker compose -p "$project" -f "$base")
api="$("${compose[@]}" ps -q web-server)"
test -n "$api"
image="$(docker inspect --format '{{.Image}}' "$api")"

# Pass secrets by environment name. They are not printed, kept in a second
# config file, or placed in the Docker CLI's arguments.
DATABASE_URL="$(docker exec "$api" printenv DATABASE_URL)"
OPENAI_API_KEY="$(docker exec "$api" printenv OPENAI_API_KEY)"
test -n "$DATABASE_URL"
test -n "$OPENAI_API_KEY"
export DATABASE_URL OPENAI_API_KEY
provider_env=()
if provider_base="$(docker exec "$api" printenv OPENAI_API_BASE_URL)" && [[ -n "$provider_base" ]]; then
    export OPENAI_API_BASE_URL="$provider_base"
    provider_env+=(--env OPENAI_API_BASE_URL)
fi
export WRITING_ATLAS_BUDGET_SECONDS="${WRITING_ATLAS_BUDGET_SECONDS:-600}"

exec docker run --rm --init --network "$network" \
    --cpus 0.5 --memory 512m --memory-swap 512m --pids-limit 64 \
    --read-only --tmpfs /tmp:size=16m --cap-drop ALL \
    --security-opt no-new-privileges:true --user 10001:10001 \
    --env HOME=/tmp --env PGCONNECT_TIMEOUT=5 --env ENV=production \
    --env DATABASE_URL --env OPENAI_API_KEY --env WRITING_ATLAS_BUDGET_SECONDS "${provider_env[@]}" \
    --entrypoint /app/target/release/describe_writing_atlas "$image" "$target"
