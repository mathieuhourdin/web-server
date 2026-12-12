#!/usr/bin/env bash
set -euo pipefail
tag="${1:?Usage: deploy-api-pilot.sh atlas-commit}"
[[ "$tag" =~ ^atlas-[0-9a-f]{7,40}$ ]]
path="${WRITING_ATLAS_BASE_COMPOSE:-/home/mathieu/docker-compose.yml}"
project="${WRITING_ATLAS_COMPOSE_PROJECT:-mathieu}"
repo=eu.gcr.io/ppdc-infra/ppdc-backend-api
compose=(docker compose -p "$project" -f "$path")
api="$("${compose[@]}" ps -q web-server)"
db="$("${compose[@]}" ps -q db)"
test -n "$api"
test -n "$db"
old="$(docker inspect --format '{{.Image}}' "$api")"
rollback="$repo:rollback-pre-$tag"

docker pull "$repo:$tag"
new="$(docker image inspect --format '{{.Id}}' "$repo:$tag")"

wait_api() {
    local i
    for ((i=0;i<40;i++)); do
        if curl -fsS --max-time 2 http://localhost:3000/healthz >/dev/null 2>&1; then
            return 0
        fi
        sleep 1
    done
    return 1
}

reload_nginx() {
    "${compose[@]}" exec -T nginx nginx -t
    "${compose[@]}" exec -T nginx nginx -s reload
}

if [[ "$old" != "$new" ]]; then
    if docker image inspect "$rollback" >/dev/null 2>&1; then
        test "$(docker image inspect --format '{{.Id}}' "$rollback")" = "$old"
    else
        docker image tag "$old" "$rollback"
    fi
    docker image tag "$new" "$repo:latest"
    if ! "${compose[@]}" up -d --no-deps --pull never web-server || ! wait_api; then
        printf 'New API failed to become healthy; restoring %s\n' "$rollback" >&2
        docker image tag "$rollback" "$repo:latest"
        "${compose[@]}" up -d --no-deps --pull never web-server
        wait_api
        reload_nginx
        exit 1
    fi
fi

test "$("${compose[@]}" ps -q db)" = "$db"
reload_nginx
curl -fsS --max-time 10 http://localhost:3000/healthz
printf '\n'
curl -fsS --max-time 10 'http://localhost:3000/api/docs?topic=writing_atlas' >/dev/null
printf 'Atlas API %s healthy; Postgres container unchanged.\n' "$tag"

# Keep only the running image and its rollback. Never fail a healthy deploy.
docker images --no-trunc --format '{{.Repository}}:{{.Tag}} {{.ID}}' "$repo" \
    | awk -v keep1="$new" -v keep2="$old" '$2 != keep1 && $2 != keep2 && $1 !~ /:<none>$/ {print $1}' \
    | xargs -r docker rmi >/dev/null 2>&1 || true
