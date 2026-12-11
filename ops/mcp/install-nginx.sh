#!/bin/sh
# Run only on the Hupo VM once the issuer has been staged and is ready.
set -eu

config=/home/mathieu/nginx.conf
container=mathieu-nginx-1
snippet=$(dirname "$0")/nginx-api.locations.conf
test -r "$snippet"
test "$(grep -Ec '^[[:space:]]*server_name api\.hupo\.fr;[[:space:]]*$' "$config")" = 1
if grep -Fq '# Hupo private issuer locations' "$config"; then
    echo 'Issuer routes already installed; no Nginx change.'
    exit 0
fi

docker exec "$container" nginx -t
backup=$(mktemp /home/mathieu/nginx.conf.before-mcp.XXXXXX)
staged=$(mktemp /tmp/hupo-mcp-nginx.XXXXXX)
cp -p "$config" "$backup"
awk -v snippet="$snippet" '
    {print}
    /^[[:space:]]*server_name api\.hupo\.fr;[[:space:]]*$/ {
        print "    # Hupo private issuer locations"
        while ((getline line < snippet) > 0) print "    " line
        close(snippet)
    }
' "$config" > "$staged"

restore() {
    status=$?
    if [ "$status" != 0 ]; then
        cp "$backup" "$config"
        docker exec "$container" nginx -t && docker exec "$container" nginx -s reload
        echo "Restored Nginx configuration from $backup" >&2
    fi
    exit "$status"
}
trap restore EXIT
# Keep the inode because Nginx has the existing file bind-mounted.
cp "$staged" "$config"
docker exec "$container" nginx -t
docker exec "$container" nginx -s reload
# A connection made just after `reload` can still hit an old worker and get
# 404. Retry that too, without relying on curl's transient-status list.
ready=false
for attempt in 1 2 3 4 5; do
    if curl -fsS --max-time 3 --resolve api.hupo.fr:443:127.0.0.1 \
        https://api.hupo.fr/hupo-oauth/realms/hupo-mcp/.well-known/openid-configuration >/dev/null; then
        ready=true
        break
    fi
    sleep 1
done
test "$ready" = true
echo "Issuer routes installed without restarting Nginx. Previous configuration: $backup"
