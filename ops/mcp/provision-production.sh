#!/usr/bin/env bash
# Bootstrap secrets for the private pilot once. Does not publish routes or
# attach API configuration. Run in the installed ops directory on the Hupo VM.
set -euo pipefail
umask 077

owner=${1:?Usage: provision-production.sh HUPO_OWNER_UUID CHATGPT_REDIRECT_URI}
callback=${2:?Supply the exact ChatGPT redirect URI}
[[ "$owner" =~ ^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$ ]]
[[ "$callback" =~ ^https://chatgpt\.com/(connector_platform_oauth_redirect|connector/oauth/[a-zA-Z0-9_-]+)$ ]]

cd -- "$(dirname -- "$0")"
for path in issuer.env api.env connector.env; do
    if [[ -e "$path" || -L "$path" ]]; then
        printf 'Refusing to overwrite %s; existing issuer state is unchanged.\n' "$path" >&2
        exit 1
    fi
done

resource=https://api.hupo.fr/mcp
issuer=https://api.hupo.fr/hupo-oauth/realms/hupo-mcp
network=mathieu_default
proxy_cidr=$(docker network inspect "$network" --format '{{range .IPAM.Config}}{{println .Subnet}}{{end}}')
[[ "$proxy_cidr" =~ ^[0-9.]+/[0-9]+$ ]]
subject=$(uuidgen | tr '[:upper:]' '[:lower:]')
connector_secret=$(openssl rand -hex 32)
introspection_secret=$(openssl rand -hex 32)
login_password=$(openssl rand -hex 24)
database_password=$(openssl rand -hex 32)

set -o noclobber
printf '%s\n' \
    "HUPO_OAUTH_ORIGIN=https://api.hupo.fr" "HUPO_MCP_URL=$resource" \
    "HUPO_OAUTH_EDGE_NETWORK=$network" "HUPO_OAUTH_PROXY_CIDR=$proxy_cidr" \
    "HUPO_OAUTH_DB_PASSWORD=$database_password" "HUPO_OAUTH_CONNECTOR_ID=hupo-chatgpt" \
    "HUPO_OAUTH_CONNECTOR_SECRET=$connector_secret" "HUPO_OAUTH_REDIRECT=$callback" \
    "HUPO_OAUTH_PILOT_SUBJECT=$subject" "HUPO_OAUTH_PILOT_PASSWORD=$login_password" \
    "HUPO_MCP_INTROSPECTION_SECRET=$introspection_secret" > issuer.env
printf '%s\n' \
    "HUPO_MCP_URL=$resource" "HUPO_MCP_OWNER_ID=$owner" "HUPO_MCP_OAUTH_ISSUER=$issuer" \
    "HUPO_MCP_OAUTH_INTROSPECTION_URL=http://hupo-mcp-issuer:8080/hupo-oauth/realms/hupo-mcp/protocol/openid-connect/token/introspect" \
    "HUPO_MCP_INTROSPECTION_CLIENT_ID=$resource" "HUPO_MCP_INTROSPECTION_SECRET=$introspection_secret" \
    "HUPO_MCP_OAUTH_CLIENT_ID=hupo-chatgpt" "HUPO_MCP_OAUTH_SUBJECT=$subject" > api.env
printf '%s\n' \
    "MCP_URL=$resource" "CLIENT_ID=hupo-chatgpt" "CLIENT_SECRET=$connector_secret" \
    "LOGIN_USERNAME=hupo-pilot" "LOGIN_PASSWORD=$login_password" "REDIRECT_URI=$callback" > connector.env
printf 'Created three private pilot configuration files (0600); no credentials printed.\n'
