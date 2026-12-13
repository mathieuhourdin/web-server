# Hupo MCP — private pilot

Hupo exposes a read-only MCP endpoint at `POST /mcp` using stateless
Streamable HTTP. It is disabled by default. It maps one authorized OAuth
subject to one Hupo user and grants access to that user's own unencrypted
journals, their finalized traces, and the draft each journal is currently
being written in. Older drafts, encrypted traces, and content written by other
users are not exposed, even if the Hupo account can normally read them.
This is a separate consent from Hupo's AI settings: the connected client can
receive the contents of traces that its tools read.

| Area | Tools |
| --- | --- |
| Journals and traces | `list_journals`, `search_traces`, `get_trace`, `get_related_traces` |
| Drafts in progress | `list_drafts`, `get_draft` |
| Writing threads | `list_threads`, `get_thread`, `get_related_thread_traces` |
| Writing Atlas | `list_themes`, `get_theme`, `list_episodes`, `get_episode` |

Tool argument schemas are discoverable via MCP `tools/list`. Lists are bounded;
`get_trace` returns long text in chunks. Search returns previews, with optional
journal and date filters. When the local embedding model is unavailable, search
reports the lexical fallback rather than pretending to have run a vector search.

Drafts stay out of `search_traces` and the Atlas tools: they have no vectors and
change with every save. `list_drafts` returns the owner's non-empty current
drafts, most recently saved first; its optional `query` keeps drafts containing
all its words, or the query as a substring, ignoring case and accents.
`get_draft` reads one as last saved, in chunks like `get_trace`.

## Connect an authorization server

Hupo is the OAuth resource server. It does not issue OAuth codes or tokens, and
existing Hupo session tokens do not authenticate to `/mcp`. Use an authorization
server that supports authorization code + PKCE S256, OAuth discovery, resource
audiences, and [RFC 7662 introspection](https://www.rfc-editor.org/rfc/rfc7662.html).
Register the connector with the issuer using the exact redirect URI supplied by
the client, or use its exact Client ID Metadata Document URL if using CIMD.
Configure the resulting OAuth client ID on Hupo. Have the issuer honor
`resource` in both the authorization and token requests and put that value in
the access token's audience. Use the same canonical resource URL for the
issuer and the connector, e.g. `https://api.hupo.fr/mcp`. Configure the
`hupo:read` consent scope and allow only the pilot identity to authorize it.

Set these variables in the API container:

| Variable | Value |
| --- | --- |
| `HUPO_MCP_URL` | Exact URL of the MCP resource, ending in `/mcp` |
| `HUPO_MCP_OWNER_ID` | UUID of the Hupo pilot user |
| `HUPO_MCP_OAUTH_ISSUER` | Exact issuer identifier from its discovery metadata |
| `HUPO_MCP_OAUTH_CLIENT_ID` | OAuth client ID of the connector, not the introspection client |
| `HUPO_MCP_OAUTH_SUBJECT` | Pilot user's stable `sub` for this issuer/client |
| `HUPO_MCP_OAUTH_INTROSPECTION_URL` | Issuer's token introspection endpoint |
| `HUPO_MCP_INTROSPECTION_CLIENT_ID`, `HUPO_MCP_INTROSPECTION_SECRET` | Confidential credentials for Hupo to introspect tokens; supply the secret outside Git |
| `HUPO_MCP_ALLOWED_ORIGIN` | Optional extra browser origin for testing; normally unset |

Before enabling, confirm the issuer's introspection client can inspect the
connector's access tokens. The response must report `active`, exact `iss`,
`sub`, and `client_id`, an `aud` containing the MCP URL, `scope` containing
`hupo:read`, future `exp`, and `token_type` of `Bearer`. Verify that revocation
changes `active`; Hupo does not cache positive introspection results. Use
short-lived connector tokens. Removing `HUPO_MCP_URL` and restarting the API
disables the endpoint. Protected-resource metadata lives at
`/.well-known/oauth-protected-resource/mcp`.

Test first with a synthetic account. For local loopback testing, use the
direct API port (3001 by default in dev Compose) and include it in
`HUPO_MCP_URL`. Configure the connector following the
[OpenAI authentication guide](https://developers.openai.com/plugins/build/auth)
and the [MCP authorization specification](https://modelcontextprotocol.io/specification/latest/basic/authorization).
Connecting a real ChatGPT client requires actually registering it with the
chosen issuer and completing a browser consent flow.

## Hupo-hosted Keycloak

`ops/mcp` contains a separate Keycloak/Postgres Compose project. The issuer
database is not Hupo's database. One private realm is imported on its first
boot: one pilot login (`hupo-pilot`), one confidential connector with an exact
callback URI and mandatory S256, and one service client that can only verify
tokens meant for this MCP resource. The verifier's client ID is the full MCP
URL so it matches the access token audience. Public registration is disabled.

Run `python3 ops/mcp/smoke.py` from a checkout with Docker and Cargo to use a
disposable Docker project and synthetic credentials. This exercises the real
login, consent, and code exchange against a loopback issuer, then Hupo's HTTP
verification of an active and revoked token. No production account is used.

Production uses `ops/mcp/compose.yml` with `ops/mcp/production.compose.yml` on
the existing API/Nginx network. Configure issuer secrets privately via a
Compose env file and set `HUPO_OAUTH_ORIGIN=https://api.hupo.fr`; the issuer
identifier is `https://api.hupo.fr/hupo-oauth/realms/hupo-mcp`. Use fixed
connector ID `hupo-chatgpt`, an exact redirect URI from ChatGPT, a randomly
generated UUID for `HUPO_OAUTH_PILOT_SUBJECT`, and independent secrets for
the connector, pilot password, introspection, and issuer database. The pilot
subject is *not* the Hupo owner ID. Restarting with a changed import file or
environment does not reconfigure a realm that already exists: the realm has no
admin account, so change the same values in the issuer's database, then
restart the issuer (it caches the realm).

Access tokens last 5 minutes. The connector renews them with a refresh token
that is single-use (rotated; reusing an old one is refused) and expires after
30 days without use, or 180 days after login. A shorter session makes the
connector ask the user to sign in again whenever they come back.
`provision-production.sh` generates the pilot files on the VM once; keep
`connector.env` out of Git and share only those connector credentials with the
pilot user, not `issuer.env` or `api.env`.

Once the issuer is up, `ops/mcp/install-nginx.sh` adds its login/consent,
public metadata and token routes to the existing HTTPS API virtual host with
a syntax check, health probe and rollback. Keycloak administration,
introspection and PostgreSQL are not exposed through that virtual host. On
the API, configure `HUPO_MCP_INTROSPECTION_CLIENT_ID` as `HUPO_MCP_URL` and
`HUPO_MCP_OAUTH_INTROSPECTION_URL` as:

```text
http://hupo-mcp-issuer:8080/hupo-oauth/realms/hupo-mcp/protocol/openid-connect/token/introspect
```

The API accepts this private HTTP endpoint only for the self-hosted realm on
the same HTTPS origin. It still validates the public HTTPS issuer and MCP
audience on every request.
`activate-api.sh` can activate a candidate API image already staged in the
registry, preserving the existing Compose file and running image for rollback.

## Run the private BGE-M3 query encoder

The encoder uses the Atlas worker image and the **same pinned model files** as
the Atlas index. Hugging Face may be where the weights originally came from;
neither queries nor journal text are sent there. No TEI server or hosted
inference provider is required. The encoder has no DB credentials or public
port and listens on a dedicated internal Docker network shared with the API.

For local or staging Compose, ensure the worker image has been rebuilt with
this code, then mount the local checkout of the pinned BGE-M3 weights:

```sh
docker build -f ops/writing-atlas/Dockerfile -t hupo-writing-atlas:local .
WRITING_ATLAS_MODEL_PATH=/absolute/path/to/bge-m3 \
  docker compose -f docker-compose.yml -f ops/writing-atlas/query-worker.compose.yml \
  up -d writing-atlas-queries web-server
```

The base API deployment does not attach this network. If enabling the pilot in
production, keep the overlay (or equivalent network/endpoint config) in the
regular deployment so an API replacement does not lose it. The encoder holds a
separate copy of the loaded model in memory. Measure warm query latency and peak
memory while the batch Atlas worker is also running before colocating them on the
production VM. The API embedding deadline is 800 ms; it can still return lexical
results if warm CPU inference exceeds it. Vector search and related-trace
recommendations require the `vector` extension in PostgreSQL and existing
compatible embeddings for the pilot account.
