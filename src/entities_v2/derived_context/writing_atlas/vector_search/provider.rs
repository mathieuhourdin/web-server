use std::{env, net::IpAddr, sync::OnceLock, time::Duration};

use reqwest::{redirect::Policy, Client, Url};
use serde::Deserialize;

use super::super::model::DIMENSIONS;

const URL_ENV: &str = "TRACE_VECTOR_EMBEDDING_URL";
const TOKEN_ENV: &str = "TRACE_VECTOR_EMBEDDING_TOKEN";
const REQUEST_DEADLINE: Duration = Duration::from_millis(800);
const CONNECT_TIMEOUT: Duration = Duration::from_millis(200);
const MAX_RESPONSE_BYTES: usize = 64 * 1024;

#[derive(Debug)]
pub(super) enum EmbeddingError {
    Configuration,
    Request,
    HttpStatus,
    ResponseTooLarge,
    InvalidResponse,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum TeiResponse {
    Single(Vec<f32>),
    Batch(Vec<Vec<f32>>),
}

fn client() -> Result<&'static Client, EmbeddingError> {
    static CLIENT: OnceLock<Result<Client, ()>> = OnceLock::new();
    match CLIENT.get_or_init(|| {
        Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_DEADLINE)
            .pool_idle_timeout(Duration::from_secs(90))
            .redirect(Policy::none())
            .no_proxy()
            .build()
            .map_err(|_| ())
    }) {
        Ok(client) => Ok(client),
        Err(()) => Err(EmbeddingError::Configuration),
    }
}

fn loopback(host: Option<&str>) -> bool {
    match host {
        Some("localhost") => true,
        Some(host) => host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<IpAddr>()
            .map(|ip| ip.is_loopback())
            .unwrap_or(false),
        None => false,
    }
}

fn parse_vector(bytes: &[u8]) -> Result<Vec<f32>, EmbeddingError> {
    let response: TeiResponse =
        serde_json::from_slice(bytes).map_err(|_| EmbeddingError::InvalidResponse)?;
    let vector = match response {
        TeiResponse::Single(vector) => vector,
        TeiResponse::Batch(mut vectors) if vectors.len() == 1 => vectors.remove(0),
        TeiResponse::Batch(_) => return Err(EmbeddingError::InvalidResponse),
    };
    let norm_squared: f64 = vector
        .iter()
        .map(|value| (*value as f64) * (*value as f64))
        .sum();
    if vector.len() != DIMENSIONS
        || vector.iter().any(|value| !value.is_finite())
        || !norm_squared.is_finite()
        || norm_squared <= 0.0
    {
        return Err(EmbeddingError::InvalidResponse);
    }
    Ok(vector)
}

pub(super) async fn embed(query: &str) -> Result<Option<Vec<f32>>, EmbeddingError> {
    let endpoint = match env::var(URL_ENV) {
        Ok(value) if !value.trim().is_empty() => value,
        _ => return Ok(None),
    };
    let url = Url::parse(endpoint.trim()).map_err(|_| EmbeddingError::Configuration)?;
    let internal = url.host_str() == Some("writing-atlas-queries")
        && url.scheme() == "http"
        && url.port() == Some(8080);
    if !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/embed"
        || url.query().is_some()
        || url.fragment().is_some()
        || !(internal || (matches!(url.scheme(), "http" | "https") && loopback(url.host_str())))
    {
        return Err(EmbeddingError::Configuration);
    }
    let token = env::var(TOKEN_ENV).ok().filter(|value| !value.is_empty());

    let mut request = client()?
        .post(url)
        .json(&serde_json::json!({"inputs": [query], "normalize": true}));
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }

    let mut response = request.send().await.map_err(|_| EmbeddingError::Request)?;
    if !response.status().is_success() {
        return Err(EmbeddingError::HttpStatus);
    }
    if response
        .content_length()
        .is_some_and(|length| length as usize > MAX_RESPONSE_BYTES)
    {
        return Err(EmbeddingError::ResponseTooLarge);
    }

    let mut body = Vec::with_capacity(response.content_length().unwrap_or(0) as usize);
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| EmbeddingError::Request)?
    {
        if body.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err(EmbeddingError::ResponseTooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    parse_vector(&body).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_vector_shapes_and_values() {
        assert!(parse_vector(b"[]").is_err());
        assert!(parse_vector(b"[[1.0],[2.0]]").is_err());
        let zeros = vec![0.0f32; DIMENSIONS];
        assert!(parse_vector(serde_json::to_string(&zeros).unwrap().as_bytes()).is_err());
        let valid = vec![1.0f32; DIMENSIONS];
        assert_eq!(
            parse_vector(serde_json::to_string(&valid).unwrap().as_bytes())
                .unwrap()
                .len(),
            DIMENSIONS
        );
    }
}
