//! Exact set-to-trace retrieval over the caller's saved Atlas, without pgvector.

use std::collections::HashSet;

use axum::{extract::Extension, http::header, response::IntoResponse, Json};
use chrono::{DateTime, NaiveDateTime, Utc};
use diesel::{
    prelude::*,
    sql_types::{Array, Bool, Float4, Jsonb, Nullable, Text, Timestamp, Uuid as SqlUuid},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::Semaphore;
use uuid::Uuid;

use super::{
    model::{AtlasSnapshot, DIMENSIONS, MODEL_REVISION},
    persist,
};
use crate::{
    db::DbPool,
    entities_v2::{
        error::{ErrorType, PpdcError},
        session::Session,
    },
};

const MAX_SOURCES: usize = 24;
const DEFAULT_LIMIT: usize = 10;
const MAX_LIMIT: usize = 20;
const MIN_SIMILARITY: f32 = 0.71;
const MAX_SUPPORT: usize = 3;
// Each lookup can pull up to 2,000 saved vectors and score against 24 sources.
static LOOKUPS: Semaphore = Semaphore::const_new(2);

#[derive(Deserialize)]
pub(crate) struct RelatedLimit {
    pub limit: Option<usize>,
}

#[derive(Deserialize)]
pub(crate) struct RelatedTraceQuery {
    trace_ids: Vec<Uuid>,
    limit: Option<usize>,
}

pub(crate) struct Sources {
    pub anchors: Vec<Uuid>,
    pub excluded: HashSet<Uuid>,
}

#[derive(QueryableByName)]
struct Context {
    #[diesel(sql_type = Bool)]
    allows_ai: bool,
    #[diesel(sql_type = Nullable<Jsonb>)]
    snapshot: Option<serde_json::Value>,
}

#[derive(QueryableByName)]
struct Id {
    #[diesel(sql_type = SqlUuid)]
    id: Uuid,
}

#[derive(QueryableByName)]
struct VectorTrace {
    #[diesel(sql_type = SqlUuid)]
    trace_id: Uuid,
    #[diesel(sql_type = Nullable<Text>)]
    title: Option<String>,
    #[diesel(sql_type = Timestamp)]
    finalized_at: NaiveDateTime,
    #[diesel(sql_type = Array<Float4>)]
    embedding: Vec<f32>,
}

#[derive(Serialize)]
struct SupportingTrace {
    trace_id: Uuid,
    similarity: f32,
}

#[derive(Serialize)]
struct RelatedTrace {
    trace_id: Uuid,
    title: Option<String>,
    finalized_at: DateTime<Utc>,
    similarity: f32,
    match_count: usize,
    supporting_traces: Vec<SupportingTrace>,
}

#[derive(Serialize)]
struct RelatedResponse {
    source_trace_count: usize,
    compared_source_count: usize,
    items: Vec<RelatedTrace>,
}

#[derive(Default)]
struct Input {
    source_count: usize,
    anchors: Vec<VectorTrace>,
    candidates: Vec<VectorTrace>,
}

fn error(code: u32, message: &str) -> PpdcError {
    PpdcError::new(code, ErrorType::ApiError, message.into())
}

pub(crate) async fn post(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Json(query): Json<RelatedTraceQuery>,
) -> Result<impl IntoResponse, PpdcError> {
    let owner = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let ids = query.trace_ids;
    if !(1..=MAX_SOURCES).contains(&ids.len()) {
        return Err(error(400, "Supply between 1 and 24 trace IDs"));
    }
    let excluded: HashSet<_> = ids.iter().copied().collect();
    if excluded.len() != ids.len() {
        return Err(error(400, "Trace IDs must be distinct"));
    }
    respond(pool, owner, query.limit, move |conn| {
        let owned = diesel::sql_query("SELECT id FROM traces WHERE user_id=$1 AND id=ANY($2)")
            .bind::<SqlUuid, _>(owner)
            .bind::<Array<SqlUuid>, _>(&ids)
            .load::<Id>(conn)?;
        if owned.len() != ids.len() {
            return Err(error(404, "Trace not found"));
        }
        Ok(Sources {
            anchors: ids,
            excluded,
        })
    })
    .await
}

pub(crate) async fn respond(
    pool: DbPool,
    owner: Uuid,
    limit: Option<usize>,
    resolve_sources: impl FnOnce(&mut PgConnection) -> Result<Sources, PpdcError> + Send + 'static,
) -> Result<impl IntoResponse, PpdcError> {
    let limit = limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(error(400, "`limit` must be between 1 and 20"));
    }
    let permit = LOOKUPS.try_acquire().map_err(|_| {
        error(503, "Related traces are busy; retry shortly")
            .with_details(json!({"code":"related_traces_busy"}))
    })?;
    let response = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let mut conn = pool.get()?;
        let input = conn
            .build_transaction()
            .repeatable_read()
            .read_only()
            .run(|conn| {
                let sources = resolve_sources(conn)?;
                load(conn, owner, sources)
            })?;
        // Do not hold a database connection during the numerical work.
        drop(conn);
        Ok::<_, PpdcError>(rank(input, limit))
    })
    .await
    .map_err(|_| {
        PpdcError::new(
            500,
            ErrorType::InternalError,
            "Related traces lookup failed".into(),
        )
    })??;
    Ok((
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(response),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vector(id: u128, x: f32, y: f32) -> VectorTrace {
        let mut embedding = vec![0.0; DIMENSIONS];
        embedding[0] = x;
        embedding[1] = y;
        VectorTrace {
            trace_id: Uuid::from_u128(id),
            title: None,
            finalized_at: Utc::now().naive_utc(),
            embedding,
        }
    }

    #[test]
    fn strongest_match_wins_unless_other_substantial_matches_support_a_close_candidate() {
        let input = Input {
            source_count: 3,
            anchors: vec![vector(1, 1.0, 0.0), vector(2, 0.6, 0.8)],
            candidates: vec![
                vector(10, 0.99, -0.141),
                vector(11, 0.90, 0.436),
                vector(12, 0.92, -0.392),
                vector(13, 0.70, -0.714),
            ],
        };
        let result = rank(input, 10);
        assert_eq!(
            (result.source_trace_count, result.compared_source_count),
            (3, 2)
        );
        assert_eq!(
            result
                .items
                .iter()
                .map(|row| row.trace_id.as_u128())
                .collect::<Vec<_>>(),
            [10, 11, 12]
        );
        assert_eq!(result.items[1].match_count, 2);
        assert_eq!(
            result.items[1].supporting_traces[0].trace_id,
            Uuid::from_u128(1)
        );
    }

    #[test]
    fn long_threads_are_sampled_across_the_whole_sequence() {
        let ids = (0..81).map(Uuid::from_u128).collect::<Vec<_>>();
        let selected = sample_sources(&ids);
        assert_eq!(selected.len(), MAX_SOURCES);
        assert_eq!(selected.iter().collect::<HashSet<_>>().len(), MAX_SOURCES);
        assert_eq!(selected.first(), ids.first());
        assert_eq!(selected.last(), ids.last());
    }
}

fn sample_sources(eligible: &[Uuid]) -> Vec<Uuid> {
    if eligible.len() <= MAX_SOURCES {
        return eligible.to_vec();
    }
    (0..MAX_SOURCES)
        .map(|i| eligible[i * (eligible.len() - 1) / (MAX_SOURCES - 1)])
        .collect()
}

fn load(conn: &mut PgConnection, owner: Uuid, sources: Sources) -> Result<Input, PpdcError> {
    let mut input = Input {
        source_count: sources.anchors.len(),
        ..Input::default()
    };
    let context = diesel::sql_query(
        "SELECT (u.ai_features_enabled AND u.ai_features_enabled_by_admin
                 AND u.principal_type='HUMAN' AND u.is_platform_user) AS allows_ai,
                a.snapshot - 'umap' - 'centroids' AS snapshot
         FROM users u LEFT JOIN writing_atlases a ON a.user_id=u.id WHERE u.id=$1",
    )
    .bind::<SqlUuid, _>(owner)
    .get_result::<Context>(conn)
    .optional()?
    .ok_or_else(PpdcError::unauthorized)?;
    if !context.allows_ai {
        return Err(error(403, "AI features are disabled for this account"));
    }
    let Some(value) = context.snapshot else {
        return Ok(input);
    };
    let snapshot: AtlasSnapshot = serde_json::from_value(value)?;
    if snapshot.model_revision != MODEL_REVISION || sources.anchors.is_empty() {
        return Ok(input);
    }
    let mut candidates = persist::included_trace_ids(&snapshot)?;
    // Exclude all source memberships before sampling, including those without embeddings.
    candidates.retain(|id| !sources.excluded.contains(id));

    let available: HashSet<_> = diesel::sql_query(
        "SELECT t.id FROM writing_atlas_eligible_traces t JOIN trace_embeddings e
           ON e.trace_id=t.id AND e.user_id=t.user_id
         WHERE t.user_id=$1 AND e.model_revision=$2 AND t.id=ANY($3)",
    )
    .bind::<SqlUuid, _>(owner)
    .bind::<Text, _>(MODEL_REVISION)
    .bind::<Array<SqlUuid>, _>(&sources.anchors)
    .load::<Id>(conn)?
    .into_iter()
    .map(|row| row.id)
    .collect();
    let eligible: Vec<_> = sources
        .anchors
        .into_iter()
        .filter(|id| available.contains(id))
        .collect();
    let anchors = sample_sources(&eligible);
    if anchors.is_empty() {
        return Ok(input);
    }
    candidates.extend(&anchors);

    let rows = diesel::sql_query(
        "SELECT e.trace_id, t.title, t.finalized_at, e.embedding
         FROM writing_atlas_eligible_traces t JOIN trace_embeddings e
           ON e.trace_id=t.id AND e.user_id=t.user_id
         WHERE t.user_id=$1 AND e.model_revision=$2 AND e.trace_id=ANY($3)",
    )
    .bind::<SqlUuid, _>(owner)
    .bind::<Text, _>(MODEL_REVISION)
    .bind::<Array<SqlUuid>, _>(&candidates)
    .load::<VectorTrace>(conn)?;
    let anchors: HashSet<_> = anchors.into_iter().collect();
    (input.anchors, input.candidates) = rows
        .into_iter()
        .partition(|row| anchors.contains(&row.trace_id));
    Ok(input)
}

fn normalize(trace: &mut VectorTrace) -> bool {
    if trace.embedding.len() != DIMENSIONS {
        return false;
    }
    let norm = trace.embedding.iter().map(|&v| v * v).sum::<f32>().sqrt();
    if !norm.is_finite() || norm <= f32::EPSILON {
        return false;
    }
    for value in &mut trace.embedding {
        *value /= norm;
    }
    true
}

fn rank(mut input: Input, limit: usize) -> RelatedResponse {
    input.anchors.retain_mut(normalize);
    let mut ranked = Vec::new();
    if !input.anchors.is_empty() {
        for mut candidate in input.candidates {
            if !normalize(&mut candidate) {
                continue;
            }
            let mut hits = Vec::<SupportingTrace>::new();
            for source in &input.anchors {
                let similarity = source
                    .embedding
                    .iter()
                    .zip(&candidate.embedding)
                    .map(|(a, b)| a * b)
                    .sum::<f32>()
                    .clamp(-1.0, 1.0);
                if similarity >= MIN_SIMILARITY {
                    hits.push(SupportingTrace {
                        trace_id: source.trace_id,
                        similarity,
                    });
                }
            }
            if hits.is_empty() {
                continue;
            }
            hits.sort_unstable_by(|a, b| {
                b.similarity
                    .total_cmp(&a.similarity)
                    .then_with(|| a.trace_id.cmp(&b.trace_id))
            });
            let best = hits[0].similarity;
            let match_count = hits.len();
            hits.truncate(MAX_SUPPORT);
            // A small, capped bonus on the strength above the floor, not just the count.
            let score = best
                + hits
                    .iter()
                    .skip(1)
                    .zip([0.20, 0.10])
                    .map(|(hit, weight)| (hit.similarity - MIN_SIMILARITY) * weight)
                    .sum::<f32>();
            ranked.push((
                score,
                RelatedTrace {
                    trace_id: candidate.trace_id,
                    title: candidate.title,
                    finalized_at: candidate.finalized_at.and_utc(),
                    similarity: best,
                    match_count,
                    supporting_traces: hits,
                },
            ));
        }
    }
    ranked.sort_unstable_by(|(left, a), (right, b)| {
        right
            .total_cmp(left)
            .then_with(|| b.similarity.total_cmp(&a.similarity))
            .then_with(|| a.trace_id.cmp(&b.trace_id))
    });
    RelatedResponse {
        source_trace_count: input.source_count,
        compared_source_count: input.anchors.len(),
        items: ranked
            .into_iter()
            .take(limit)
            .map(|(_, item)| item)
            .collect(),
    }
}
