"""Exercise Keycloak's browser flow and Hupo's real OAuth verifier on loopback."""

import base64
import hashlib
import json
import os
import secrets
import socket
import subprocess
import time
import uuid
from html.parser import HTMLParser
from http.cookiejar import CookieJar, DefaultCookiePolicy
from pathlib import Path
from urllib.error import HTTPError, URLError
from urllib.parse import parse_qs, urlencode, urljoin, urlsplit
from urllib.request import HTTPCookieProcessor, HTTPRedirectHandler, ProxyHandler, Request, build_opener


ROOT = Path(__file__).resolve().parents[2]
REALM_PATH = "/hupo-oauth/realms/hupo-mcp"


class Forms(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.forms = {}
        self.current = None

    def handle_starttag(self, name, attributes):
        attrs = dict(attributes)
        if name == "form" and attrs.get("action"):
            self.current = (attrs["action"], {})
            form_id = attrs.get("id") or urlsplit(attrs["action"]).path.rsplit("/", 1)[-1]
            self.forms[form_id] = self.current
        if self.current and name == "input" and attrs.get("name") and attrs.get("type") == "hidden":
            self.current[1][attrs["name"]] = attrs.get("value", "")

    def handle_endtag(self, name):
        if name == "form":
            self.current = None


class StopRedirects(HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


def browser():
    # Production is HTTPS. The disposable issuer is reachable only over
    # loopback here; keep its session cookie during the local login simulation.
    cookies = CookieJar(policy=DefaultCookiePolicy(secure_protocols=("https", "http")))
    return build_opener(ProxyHandler({}), StopRedirects(), HTTPCookieProcessor(cookies))


def request(agent, url, fields=None, credentials=None):
    headers = {}
    if credentials:
        # RFC 6749 Basic form-encodes the credentials before joining with ':'.
        encoded = base64.b64encode(":".join(urlencode({"v": x})[2:] for x in credentials).encode()).decode()
        headers["Authorization"] = f"Basic {encoded}"
    data = None if fields is None else urlencode(fields).encode()
    try:
        response = agent.open(Request(url, data=data, headers=headers), timeout=5)
    except HTTPError as error:
        response = error
    with response:
        return response.status, response.headers.get("Location"), response.read(500_000)


def checked_form(body, form_id, origin):
    forms = Forms()
    forms.feed(body.decode())
    if form_id not in forms.forms:
        raise AssertionError(f"Expected Keycloak form {form_id}")
    action, inputs = forms.forms[form_id]
    destination = urljoin(origin, action)
    assert urlsplit(destination).netloc == urlsplit(origin).netloc
    return destination, inputs


def authorization_code(metadata, env, reject_wrong_verifier=False, check_replay=False):
    agent = browser()
    client = env["HUPO_OAUTH_CONNECTOR_ID"]
    redirect = env["HUPO_OAUTH_REDIRECT"]
    resource = env["HUPO_MCP_URL"]
    verifier = secrets.token_urlsafe(48)
    challenge = base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).decode().rstrip("=")
    state = secrets.token_urlsafe(16)
    args = {
        "client_id": client, "redirect_uri": redirect, "response_type": "code", "scope": "hupo:read",
        "resource": resource, "code_challenge": challenge, "code_challenge_method": "S256", "state": state,
        "prompt": "consent",
    }
    status, _, body = request(agent, metadata["authorization_endpoint"] + "?" + urlencode(args))
    assert status == 200, f"authorization page: {status}"
    action, fields = checked_form(body, "kc-form-login", env["HUPO_OAUTH_ORIGIN"])
    status, target, body = request(agent, action, {**fields, "username": "hupo-pilot", "password": env["HUPO_OAUTH_PILOT_PASSWORD"]})
    if status in (302, 303) and target.startswith(env["HUPO_OAUTH_ORIGIN"] + "/"):
        status, target, body = request(agent, target)
    if status != 200:
        hints = [message for message in ("Cookie not found", "Invalid code", "Invalid parameter", "HTTPS required", "Unexpected error") if message.lower().encode() in body.lower()]
        raise AssertionError(f"consent page: {status} {hints}")
    forms = Forms()
    forms.feed(body.decode())
    assert b"Read your unencrypted Hupo writing, including drafts in progress" in body, f"No consent scope; forms: {list(forms.forms)}"
    action, fields = checked_form(body, "consent", env["HUPO_OAUTH_ORIGIN"])
    status, target, _ = request(agent, action, {**fields, "accept": "Yes"})
    assert status in (302, 303) and target.startswith(redirect + "?"), f"OAuth callback: {status}"
    result = parse_qs(urlsplit(target).query)
    assert result.get("state") == [state]
    assert result.get("iss") == [metadata["issuer"]]
    assert "code" in result, f"No authorization code; callback error: {result.get('error')}"
    params = {
        "grant_type": "authorization_code", "code": result["code"][0], "redirect_uri": redirect,
        "code_verifier": secrets.token_urlsafe(48) if reject_wrong_verifier else verifier, "resource": resource,
    }
    credentials = (client, env["HUPO_OAUTH_CONNECTOR_SECRET"])
    status, _, body = request(agent, metadata["token_endpoint"], params, credentials)
    if reject_wrong_verifier:
        assert status == 400 and json.loads(body)["error"] == "invalid_grant"
        return None
    assert status == 200, f"Token exchange failed: {status} {json.loads(body).get('error')}"
    access = json.loads(body)["access_token"]
    if check_replay:
        status, _, body = request(agent, metadata["token_endpoint"], params, credentials)
        assert status == 400 and json.loads(body)["error"] == "invalid_grant", "Authorization code was reusable"
    return access


def free_loopback_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def smoke():
    project = "hupomcp-smoke-" + uuid.uuid4().hex[:12]
    issuer_port = free_loopback_port()
    mcp_port = free_loopback_port()
    assert mcp_port != issuer_port
    env = {
        **os.environ,
        "HUPO_OAUTH_ORIGIN": f"http://127.0.0.1:{issuer_port}",
        "HUPO_OAUTH_LOCAL_PORT": str(issuer_port),
        "HUPO_OAUTH_DB_PASSWORD": secrets.token_hex(32),
        "HUPO_OAUTH_CONNECTOR_ID": "hupo-smoke-client",
        "HUPO_OAUTH_CONNECTOR_SECRET": secrets.token_hex(32),
        "HUPO_OAUTH_PILOT_SUBJECT": str(uuid.uuid4()),
        "HUPO_OAUTH_PILOT_PASSWORD": secrets.token_urlsafe(32),
        "HUPO_OAUTH_REDIRECT": "http://127.0.0.1:19094/return",
        "HUPO_MCP_URL": f"http://127.0.0.1:{mcp_port}/mcp",
        "HUPO_MCP_INTROSPECTION_SECRET": secrets.token_hex(32),
    }
    compose = ["docker", "compose", "-p", project, "-f", "ops/mcp/compose.yml", "-f", "ops/mcp/local.compose.yml"]
    subprocess.run(["cargo", "test", "--lib", "--locked", "--no-run"], cwd=ROOT, check=True)
    try:
        subprocess.run(compose + ["up", "-d"], cwd=ROOT, env=env, check=True)
        issuer = env["HUPO_OAUTH_ORIGIN"] + REALM_PATH
        for _ in range(90):
            try:
                status, _, body = request(browser(), issuer + "/.well-known/openid-configuration")
                if status == 200:
                    metadata = json.loads(body)
                    break
            except (URLError, OSError):
                pass
            time.sleep(2)
        else:
            raise RuntimeError(f"Keycloak not ready (see Docker logs for project {project})")
        assert metadata["issuer"] == issuer, f"Unexpected discovery issuer: {metadata['issuer']} (want {issuer})"
        assert "S256" in metadata["code_challenge_methods_supported"]
        assert metadata["authorization_response_iss_parameter_supported"] is True
        print("Keycloak discovery verified", flush=True)
        authorization_code(metadata, env, reject_wrong_verifier=True)
        authorization_code(metadata, env, check_replay=True)
        revoked = authorization_code(metadata, env)
        status, _, _ = request(browser(), metadata["revocation_endpoint"], {"token": revoked, "token_type_hint": "access_token"},
                               (env["HUPO_OAUTH_CONNECTOR_ID"], env["HUPO_OAUTH_CONNECTOR_SECRET"]))
        assert status == 200
        active = authorization_code(metadata, env)
        verifier = (env["HUPO_MCP_URL"], env["HUPO_MCP_INTROSPECTION_SECRET"])
        status, _, body = request(browser(), metadata["introspection_endpoint"], {"token": active, "token_type_hint": "access_token"}, verifier)
        assert status == 200, f"introspection HTTP status: {status}"
        claims = json.loads(body)
        expected = {
            "active": claims.get("active") is True,
            "iss": claims.get("iss") == issuer,
            "sub": claims.get("sub") == env["HUPO_OAUTH_PILOT_SUBJECT"],
            "aud": env["HUPO_MCP_URL"] in (claims.get("aud") if isinstance(claims.get("aud"), list) else [claims.get("aud")]),
            "client_id": claims.get("client_id") == env["HUPO_OAUTH_CONNECTOR_ID"],
            "scope": "hupo:read" in claims.get("scope", "").split(),
            "exp": (claims.get("exp") or 0) > time.time(),
            "token_type": claims.get("token_type", "").lower() == "bearer",
            "typ": claims.get("typ") in (None, "Bearer", "at+jwt", "application/at+jwt"),
        }
        assert all(expected.values()), f"Issuer claims failed: {[key for key, ok in expected.items() if not ok]}; returned claim names: {sorted(claims)}"
        env.update({
            "HUPO_MCP_OAUTH_ISSUER": issuer,
            "HUPO_MCP_OAUTH_INTROSPECTION_URL": metadata["introspection_endpoint"],
            "HUPO_MCP_INTROSPECTION_CLIENT_ID": env["HUPO_MCP_URL"],
            "HUPO_MCP_OAUTH_CLIENT_ID": env["HUPO_OAUTH_CONNECTOR_ID"],
            "HUPO_MCP_OAUTH_SUBJECT": env["HUPO_OAUTH_PILOT_SUBJECT"],
            "HUPO_MCP_OWNER_ID": str(uuid.uuid4()),
            "HUPO_MCP_SMOKE_TOKEN": active,
            "HUPO_MCP_SMOKE_REVOKED_TOKEN": revoked,
        })
        subprocess.run(["cargo", "test", "--lib", "--locked", "keycloak_oauth_token_can_initialize_mcp", "--", "--ignored"],
                       env=env, cwd=ROOT, check=True)
    finally:
        subprocess.run(compose + ["down", "--volumes"], cwd=ROOT, env=env, check=True)


if __name__ == "__main__":
    smoke()
