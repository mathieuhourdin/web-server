#!/usr/bin/env bash
# Roll out a staged MCP image and attach the private env file to future API
# deploys. Never recreate the main PostgreSQL container.
set -euo pipefail
umask 077

tag=${1:?Usage: activate-api.sh mcp-YYYYMMDDhhmmss}
[[ "$tag" =~ ^mcp-[0-9]{14}$ ]]
base=/home/mathieu/docker-compose.yml
pilot=/home/mathieu/hupo-mcp/api.env
repo=eu.gcr.io/ppdc-infra/ppdc-backend-api
compose=(docker compose -p mathieu -f "$base")
[[ -r "$pilot" && "$(stat -c '%a' "$pilot")" == 600 ]]
api=$("${compose[@]}" ps -q web-server)
db=$("${compose[@]}" ps -q db)
[[ -n "$api" && -n "$db" ]]
running=$(docker inspect --format '{{.Image}}' "$api")
previous_tag=$(docker image inspect --format '{{.Id}}' "$repo:latest")
docker pull "$repo:$tag"
backup=$(mktemp /home/mathieu/docker-compose.before-mcp.XXXXXX)
candidate=$(mktemp /tmp/hupo-mcp-compose.XXXXXX)
cp -p "$base" "$backup"

resolve=(--resolve api.hupo.fr:443:127.0.0.1)
wait_api() {
    local i
    for ((i=0;i<30;i++)); do
        if curl -fsS --max-time 2 http://127.0.0.1:3000/healthz >/dev/null 2>&1; then
            return 0
        fi
        sleep 1
    done
    return 1
}
reload_proxy() {
    "${compose[@]}" exec -T nginx nginx -t
    "${compose[@]}" exec -T nginx nginx -s reload
}
recover() {
    status=$?
    if (( status != 0 )); then
        printf 'MCP activation failed; restoring the previous API.\n' >&2
        cp "$backup" "$base"
        docker image tag "$running" "$repo:latest"
        "${compose[@]}" up -d --no-deps --pull never web-server
        wait_api
        reload_proxy
        if [[ "$previous_tag" != "$running" ]]; then
            docker image tag "$previous_tag" "$repo:latest"
        fi
    fi
    exit "$status"
}

# Only install into the known web-server stanza; do not replace existing
# environment configuration or print the Compose file with secrets expanded.
if ! grep -Fq "$pilot" "$base"; then
    awk -v pilot="$pilot" '
        /^  [a-zA-Z0-9_-]+:/ { in_api=($0 ~ /^  web-server:[[:space:]]*$/) }
        { print }
        in_api && /^  web-server:[[:space:]]*$/ {
            count++
            print "    env_file:"
            print "      - " pilot
        }
        in_api && /^    env_file:/ { collision++ }
        END { if (count != 1 || collision) exit 1 }
    ' "$base" > "$candidate"
else
    cp "$base" "$candidate"
fi
trap recover EXIT
cp "$candidate" "$base"
"${compose[@]}" config -q
docker image tag "$repo:$tag" "$repo:latest"
"${compose[@]}" up -d --no-deps --pull never web-server
wait_api
reload_proxy
[[ "$("${compose[@]}" ps -q db)" == "$db" ]]
curl -fsS --retry 4 --retry-delay 1 --max-time 5 "${resolve[@]}" https://api.hupo.fr/healthz >/dev/null
for attempt in 1 2 3 4 5; do
    status=$(curl -sS --max-time 3 -o /dev/null -w '%{http_code}' "${resolve[@]}" https://api.hupo.fr/mcp) || status=000
    [[ "$status" == 401 ]] && break
    sleep 1
done
[[ "$status" == 401 ]]
printf 'MCP now requires OAuth; main API healthy and PostgreSQL unchanged. Compose backup: %s\n' "$backup"
