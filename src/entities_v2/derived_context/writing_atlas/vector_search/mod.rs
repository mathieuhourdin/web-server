//! A bounded, owner-only search pilot over existing finalized trace vectors.

mod provider;
mod search;
#[cfg(test)]
mod tests;

use std::time::Instant;

use axum::{extract::Extension, http::header, response::IntoResponse, Json};
use chrono::{DateTime, Utc};
use diesel::{connection::SimpleConnection, PgConnection};
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::{
    db::DbPool,
    entities_v2::{
        error::{ErrorType, PpdcError},
        platform_infra::mailer::trace_url,
        session::Session,
    },
};

use search::{SearchFilters, SearchHit};

const DEFAULT_LIMIT: i64 = 10;
const MAX_LIMIT: i64 = 20;
const MAX_QUERY_CHARS: usize = 400;
const MAX_JOURNALS: usize = 32;
static LOOKUPS: Semaphore = Semaphore::const_new(2);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VectorSearchRequest {
    query: String,
    journal_ids: Option<Vec<Uuid>>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    limit: Option<i64>,
}

impl VectorSearchRequest {
    fn validate(self, user_id: Uuid) -> Result<(String, SearchFilters), PpdcError> {
        let query = self.query.trim();
        if query.is_empty() || query.chars().count() > MAX_QUERY_CHARS || query.contains('\0') {
            return Err(bad_request(
                "query must contain 1–400 characters and no NUL",
            ));
        }
        let limit = self.limit.unwrap_or(DEFAULT_LIMIT);
        if !(1..=MAX_LIMIT).contains(&limit) {
            return Err(bad_request("limit must be between 1 and 20"));
        }
        if self
            .journal_ids
            .as_ref()
            .is_some_and(|ids| ids.len() > MAX_JOURNALS)
        {
            return Err(bad_request("journal_ids may contain at most 32 IDs"));
        }
        if matches!((self.from, self.to), (Some(from), Some(to)) if from >= to) {
            return Err(bad_request("from must be earlier than to"));
        }
        Ok((
            query.to_owned(),
            SearchFilters {
                user_id,
                journal_ids: self.journal_ids,
                from: self.from.map(|value| value.naive_utc()),
                to: self.to.map(|value| value.naive_utc()),
                limit,
            },
        ))
    }
}

fn bad_request(message: &str) -> PpdcError {
    PpdcError::new(400, ErrorType::ApiError, message.into())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum SearchMode {
    Vector,
    Keyword,
}

#[derive(Serialize)]
struct SearchItem {
    trace_id: Uuid,
    journal_id: Uuid,
    title: String,
    finalized_at: DateTime<Utc>,
    excerpt: String,
    url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    similarity: Option<f64>,
}

impl From<SearchHit> for SearchItem {
    fn from(hit: SearchHit) -> Self {
        Self {
            trace_id: hit.trace_id,
            journal_id: hit.journal_id,
            title: hit.title,
            finalized_at: hit.finalized_at.and_utc(),
            excerpt: hit.excerpt,
            url: trace_url(hit.trace_id),
            similarity: hit.similarity,
        }
    }
}

#[derive(Serialize)]
pub(crate) struct SearchResponse {
    mode: SearchMode,
    items: Vec<SearchItem>,
}

pub(crate) async fn post(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Json(request): Json<VectorSearchRequest>,
) -> Result<impl IntoResponse, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    // Keep the app-session test route private independently of MCP OAuth.
    let pilot = std::env::var("TRACE_VECTOR_SEARCH_PILOT_USER_ID")
        .ok()
        .and_then(|value| Uuid::parse_str(value.trim()).ok());
    if pilot != Some(user_id) {
        return Err(PpdcError::new(404, ErrorType::ApiError, "Not found".into()));
    }
    let result = search_for_owner(&pool, user_id, request).await?;
    Ok(([(header::CACHE_CONTROL, "private, no-store")], Json(result)))
}

/// Caller supplies the authenticated owner, never a user ID from tool input.
pub(crate) async fn search_for_owner(
    pool: &DbPool,
    user_id: Uuid,
    request: VectorSearchRequest,
) -> Result<SearchResponse, PpdcError> {
    let (query, filters) = request.validate(user_id)?;
    let _permit = LOOKUPS
        .try_acquire()
        .map_err(|_| PpdcError::new(503, ErrorType::ApiError, "Trace search is busy".into()))?;

    let start = Instant::now();
    let (filters, access) = db_read(pool, move |conn| {
        let access = search::check_access(conn, &filters)?;
        Ok((filters, access))
    })
    .await?;
    if !access.allows_search {
        return Err(PpdcError::new(
            403,
            ErrorType::ApiError,
            "Writing Atlas is unavailable for this account".into(),
        ));
    }
    let eligibility_ms = start.elapsed().as_millis() as u64;
    let embed_start = Instant::now();
    // Release the database connection while waiting for the local encoder.
    let (vector, embedding) = if access.has_vectors {
        match provider::embed(&query).await {
            Ok(Some(vector)) => (Some(vector), "ready"),
            Ok(None) => (None, "not_configured"),
            Err(_) => (None, "unavailable"),
        }
    } else {
        (None, "no_searchable_vectors")
    };
    let embedding_ms = embed_start.elapsed().as_millis() as u64;
    let lookup_start = Instant::now();
    let (mode, hits) = db_read(pool, move |conn| match vector {
        Some(vector) => Ok((
            SearchMode::Vector,
            search::vector_search(conn, &vector, &filters)?,
        )),
        None => Ok((
            SearchMode::Keyword,
            search::keyword_search(conn, &query, &filters)?,
        )),
    })
    .await?;
    tracing::info!(
        target: "writing_atlas",
        ?mode, embedding, eligibility_ms, embedding_ms,
        lookup_ms = lookup_start.elapsed().as_millis() as u64,
        result_count = hits.len(),
        "trace_vector_search_completed"
    );
    Ok(SearchResponse {
        mode,
        items: hits.into_iter().map(SearchItem::from).collect(),
    })
}

async fn db_read<T, F>(pool: &DbPool, work: F) -> Result<T, PpdcError>
where
    T: Send + 'static,
    F: FnOnce(&mut PgConnection) -> Result<T, PpdcError> + Send + 'static,
{
    let pool = pool.clone();
    tokio::task::spawn_blocking(move || {
        let mut conn = pool.get_timeout(std::time::Duration::from_secs(1))?;
        conn.build_transaction().read_only().run(|conn| {
            conn.batch_execute("SET LOCAL statement_timeout = '1s'")?;
            work(conn)
        })
    })
    .await
    .map_err(|_| PpdcError::new(500, ErrorType::InternalError, "Trace search failed".into()))?
}
