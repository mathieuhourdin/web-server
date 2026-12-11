use std::{env, sync::Arc, time::Duration};

use axum::{
    extract::{Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use chrono::Utc;
use reqwest::{redirect::Policy, Client, Url};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::Semaphore;
use uuid::Uuid;

pub(super) const SCOPE: &str = "hupo:read";
pub(super) const METADATA_PATH: &str = "/.well-known/oauth-protected-resource/mcp";
const SELF_HOSTED_REALM_PATH: &str = "/hupo-oauth/realms/hupo-mcp";
const PRIVATE_INTROSPECTION: &str = "http://hupo-mcp-issuer:8080/hupo-oauth/realms/hupo-mcp/protocol/openid-connect/token/introspect";
const MAX_INTROSPECTION_BODY: usize = 32 * 1024;
static INTROSPECTIONS: Semaphore = Semaphore::const_new(4);

#[derive(Clone, Copy)]
pub(super) struct McpOwner(pub Uuid);

pub(super) struct Config {
    owner: Uuid,
    resource: Url,
    metadata_url: Url,
    issuer: String,
    introspection_url: Url,
    introspection_client_id: String,
    introspection_secret: String,
    authorized_client_id: String,
    authorized_subject: String,
    allowed_origin: Option<String>,
    http: Client,
}

fn setting(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.trim().is_empty())
}

fn endpoint(raw: &str) -> Option<Url> {
    let url = Url::parse(raw).ok()?;
    let loopback = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    (url.host().is_some()
        && (url.scheme() == "https" || (url.scheme() == "http" && loopback))
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none())
    .then_some(url)
}

impl Config {
    pub(super) fn allowed_host(&self) -> String {
        let host = self
            .resource
            .host_str()
            .expect("checked while loading config");
        match self.resource.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_owned(),
        }
    }

    pub(super) fn from_env() -> Option<Self> {
        let resource = endpoint(&setting("HUPO_MCP_URL")?)?;
        if resource.path() != "/mcp" {
            return None;
        }
        let metadata_url = resource.join(METADATA_PATH).ok()?;
        let issuer = setting("HUPO_MCP_OAUTH_ISSUER")?;
        endpoint(&issuer)?;
        let introspection = setting("HUPO_MCP_OAUTH_INTROSPECTION_URL")?;
        // The self-hosted issuer shares the API/proxy's Docker network. Its
        // introspection endpoint is deliberately not exposed by the proxy.
        let introspection_url = if introspection == PRIVATE_INTROSPECTION
            && resource.scheme() == "https"
            && resource.join(SELF_HOSTED_REALM_PATH).ok()?.as_str() == issuer
        {
            Url::parse(PRIVATE_INTROSPECTION).ok()?
        } else {
            endpoint(&introspection)?
        };
        Some(Self {
            owner: setting("HUPO_MCP_OWNER_ID")?.parse().ok()?,
            resource,
            metadata_url,
            issuer,
            introspection_url,
            introspection_client_id: setting("HUPO_MCP_INTROSPECTION_CLIENT_ID")?,
            introspection_secret: setting("HUPO_MCP_INTROSPECTION_SECRET")?,
            authorized_client_id: setting("HUPO_MCP_OAUTH_CLIENT_ID")?,
            authorized_subject: setting("HUPO_MCP_OAUTH_SUBJECT")?,
            allowed_origin: setting("HUPO_MCP_ALLOWED_ORIGIN"),
            http: Client::builder()
                .connect_timeout(Duration::from_millis(500))
                .timeout(Duration::from_secs(2))
                .redirect(Policy::none())
                .no_proxy()
                .build()
                .ok()?,
        })
    }

    fn allows_origin(&self, headers: &HeaderMap) -> bool {
        let mut origins = headers.get_all(header::ORIGIN).iter();
        let Some(origin) = origins.next() else {
            return true;
        };
        if origins.next().is_some() {
            return false;
        }
        origin.to_str().is_ok_and(|origin| {
            origin == self.resource.origin().ascii_serialization()
                || origin == "https://chatgpt.com"
                || self.allowed_origin.as_deref() == Some(origin)
        })
    }

    fn challenge(&self, status: StatusCode, error: Option<&str>) -> Response {
        let mut challenge = format!(
            "Bearer resource_metadata=\"{}\", scope=\"{SCOPE}\"",
            self.metadata_url
        );
        if let Some(error) = error {
            challenge.push_str(&format!(", error=\"{error}\""));
        }
        let mut response = status.into_response();
        response.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            HeaderValue::from_str(&challenge).expect("configured resource is a valid URL"),
        );
        no_store(&mut response);
        response
    }

    async fn introspect(&self, token: &str) -> Result<Introspection, ()> {
        // OAuth client credentials are form-encoded before HTTP Basic. The
        // resource client ID can itself be a URL containing a colon.
        fn basic_component(value: &str) -> String {
            url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
        }
        let mut response = self
            .http
            .post(self.introspection_url.clone())
            .basic_auth(
                basic_component(&self.introspection_client_id),
                Some(basic_component(&self.introspection_secret)),
            )
            .form(&[("token", token), ("token_type_hint", "access_token")])
            .send()
            .await
            .map_err(|_| ())?
            .error_for_status()
            .map_err(|_| ())?;
        if !response.status().is_success()
            || response
                .content_length()
                .is_some_and(|n| n > MAX_INTROSPECTION_BODY as u64)
        {
            return Err(());
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| ())? {
            if body.len() + chunk.len() > MAX_INTROSPECTION_BODY {
                return Err(());
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&body).map_err(|_| ())
    }

    fn active_for_pilot(&self, token: &Introspection, now: i64) -> bool {
        token.active
            && token.exp.is_some_and(|exp| exp > now)
            && token.nbf.is_none_or(|nbf| nbf <= now)
            && token.iss.as_deref() == Some(self.issuer.as_str())
            && token.sub.as_deref() == Some(self.authorized_subject.as_str())
            && token.client_id.as_deref() == Some(self.authorized_client_id.as_str())
            && token
                .aud
                .as_ref()
                .is_some_and(|aud| aud.contains(self.resource.as_str()))
            && token
                .token_type
                .as_deref()
                .is_some_and(|value| value.eq_ignore_ascii_case("bearer"))
            && token
                .typ
                .as_deref()
                .is_none_or(|value| matches!(value, "Bearer" | "at+jwt" | "application/at+jwt"))
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    Single(String),
    Multiple(Vec<String>),
}

impl Audience {
    fn contains(&self, resource: &str) -> bool {
        match self {
            Self::Single(audience) => audience == resource,
            Self::Multiple(audiences) => audiences.iter().any(|audience| audience == resource),
        }
    }
}

#[derive(Deserialize)]
struct Introspection {
    active: bool,
    iss: Option<String>,
    sub: Option<String>,
    client_id: Option<String>,
    aud: Option<Audience>,
    scope: Option<String>,
    exp: Option<i64>,
    nbf: Option<i64>,
    token_type: Option<String>,
    typ: Option<String>,
}

fn no_store(response: &mut Response) {
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
}

pub(super) async fn metadata(State(config): State<Arc<Config>>) -> impl IntoResponse {
    Json(json!({
        "resource": config.resource.as_str(),
        "resource_name": "Hupo",
        "authorization_servers": [&config.issuer],
        "scopes_supported": [SCOPE],
        "bearer_methods_supported": ["header"],
    }))
}

pub(super) async fn authenticate(
    State(config): State<Arc<Config>>,
    mut request: Request,
    next: Next,
) -> Response {
    if !config.allows_origin(request.headers()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut auth_headers = request.headers().get_all(header::AUTHORIZATION).iter();
    let Some(value) = auth_headers.next() else {
        return config.challenge(StatusCode::UNAUTHORIZED, None);
    };
    let parsed = value.to_str().ok().and_then(|value| value.split_once(' '));
    let Some((scheme, token)) = parsed else {
        return config.challenge(StatusCode::UNAUTHORIZED, Some("invalid_token"));
    };
    if auth_headers.next().is_some()
        || !scheme.eq_ignore_ascii_case("bearer")
        || token.is_empty()
        || token.len() > 8192
        || token.bytes().any(|b| {
            !(b.is_ascii_alphanumeric()
                || matches!(b, b'-' | b'.' | b'_' | b'~' | b'+' | b'/' | b'='))
        })
    {
        return config.challenge(StatusCode::UNAUTHORIZED, Some("invalid_token"));
    }
    let Ok(permit) = INTROSPECTIONS.try_acquire() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    // Ask the issuer every time; no positive result can outlive revocation.
    let token = config.introspect(token).await;
    drop(permit);
    let Ok(token) = token else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    if !config.active_for_pilot(&token, Utc::now().timestamp()) {
        return config.challenge(StatusCode::UNAUTHORIZED, Some("invalid_token"));
    }
    if !token
        .scope
        .as_deref()
        .is_some_and(|scopes| scopes.split_ascii_whitespace().any(|s| s == SCOPE))
    {
        return config.challenge(StatusCode::FORBIDDEN, Some("insufficient_scope"));
    }
    request.extensions_mut().insert(McpOwner(config.owner));
    request.headers_mut().remove(header::AUTHORIZATION);
    request.headers_mut().remove(header::COOKIE);
    let mut response = next.run(request).await;
    no_store(&mut response);
    response
}
