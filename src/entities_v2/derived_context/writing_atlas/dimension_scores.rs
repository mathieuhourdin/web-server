//! `GET /traces/:id/dimensions`: how a trace or draft reads on each active
//! writing dimension. Scores are dot products between the trace's stored
//! vector and each dimension's axis, computed on read; no model call.

use axum::{
    extract::{Extension, Path},
    http::header,
    response::IntoResponse,
    Json,
};
use chrono::{DateTime, Utc};
use diesel::{
    prelude::*,
    sql_types::{Array, Bool, Double, Float4, Nullable, Text, Timestamptz, Uuid as SqlUuid},
};
use serde::Serialize;
use uuid::Uuid;

use crate::{
    db::DbPool,
    entities_v2::{
        error::{ErrorType, PpdcError},
        session::Session,
    },
};

use super::{
    model::{DIMENSIONS, MODEL_REVISION},
    related::{draft_embedding, DraftEmbedding},
};

const METHOD: &str = "contrastive-direction/v1";

#[derive(QueryableByName)]
struct Context {
    #[diesel(sql_type = Bool)]
    allows_ai: bool,
    /// The finalized trace's vector, or the draft's latest private projection.
    #[diesel(sql_type = Nullable<Array<Float4>>)]
    vector: Option<Vec<f32>>,
    #[diesel(sql_type = Nullable<Text>)]
    draft_status: Option<String>,
    #[diesel(sql_type = Nullable<Timestamptz>)]
    draft_embedded_at: Option<DateTime<Utc>>,
    #[diesel(sql_type = Bool)]
    draft_stale: bool,
}

#[derive(QueryableByName)]
struct AxisRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    label: String,
    #[diesel(sql_type = Text)]
    family: String,
    #[diesel(sql_type = Text)]
    kind: String,
    #[diesel(sql_type = Array<Float4>)]
    axis: Vec<f32>,
    #[diesel(sql_type = Double)]
    neutral_ref: f64,
    #[diesel(sql_type = Double)]
    clear_ref: f64,
    #[diesel(sql_type = Text)]
    pairs_hash: String,
}

#[derive(Debug, Serialize)]
struct DimensionScore {
    id: String,
    label: String,
    family: String,
    kind: String,
    /// Cosine with the axis. Comparable across traces on one dimension only.
    raw: f64,
    /// 0 ≈ reads like the neutral reference sentences (pole B for a bipolar
    /// dimension), 1 ≈ like the clear ones (pole A). Can leave 0..1.
    reference_scaled: f64,
    /// Changes whenever the dimension's sentences or the model change.
    axis_version: String,
}

#[derive(Debug, Serialize)]
struct DimensionsResponse {
    method: &'static str,
    dimensions: Vec<DimensionScore>,
    #[serde(skip_serializing_if = "Option::is_none")]
    draft_embedding: Option<DraftEmbedding>,
}

pub async fn get(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(trace_id): Path<Uuid>,
) -> Result<impl IntoResponse, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let response = tokio::task::spawn_blocking(move || {
        let mut conn = pool.get()?;
        read(&mut conn, user_id, trace_id)
    })
    .await
    .map_err(|_| {
        PpdcError::new(
            500,
            ErrorType::InternalError,
            "Writing dimensions lookup failed".into(),
        )
    })??;
    Ok((
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(response),
    ))
}

fn read(
    conn: &mut PgConnection,
    user_id: Uuid,
    trace_id: Uuid,
) -> Result<DimensionsResponse, PpdcError> {
    conn.build_transaction().repeatable_read().read_only().run(|conn| {
        // Eligibility is rechecked here, not only through the cleanup triggers.
        let context = diesel::sql_query(
            "SELECT (u.ai_features_enabled AND u.ai_features_enabled_by_admin
                     AND u.principal_type = 'HUMAN' AND u.is_platform_user) AS allows_ai,
                    CASE WHEN t.status = 'DRAFT' THEN
                        CASE WHEN d.eligible AND s.model_revision = $3 THEN s.embedding END
                    ELSE (SELECT e.embedding FROM trace_embeddings e
                          JOIN writing_atlas_eligible_traces w ON w.id = e.trace_id AND w.user_id = e.user_id
                          WHERE e.trace_id = t.id AND e.model_revision = $3)
                    END AS vector,
                    CASE WHEN t.status <> 'DRAFT' THEN NULL
                         WHEN d.eligible AND s.embedding IS NOT NULL AND s.model_revision = $3 THEN 'ready'
                         WHEN d.eligible AND s.id IS NOT NULL THEN 'pending'
                         ELSE 'ineligible' END AS draft_status,
                    CASE WHEN d.eligible THEN s.embedded_at END AS draft_embedded_at,
                    coalesce(d.eligible AND s.embedding IS NOT NULL
                        AND (s.requested_hash IS DISTINCT FROM s.embedded_hash
                             OR s.model_revision IS DISTINCT FROM $3), false) AS draft_stale
             FROM traces t
             JOIN users u ON u.id = t.user_id
             LEFT JOIN atlas_embedding_sources s ON s.draft_trace_id = t.id AND s.user_id = t.user_id
             CROSS JOIN LATERAL (
                 SELECT t.status = 'DRAFT'
                     AND EXISTS (SELECT 1 FROM atlas_draft_embedding_input(t.id)) AS eligible
             ) d
             WHERE t.id = $2 AND t.user_id = $1",
        )
        .bind::<SqlUuid, _>(user_id)
        .bind::<SqlUuid, _>(trace_id)
        .bind::<Text, _>(MODEL_REVISION)
        .get_result::<Context>(conn)
        .optional()?
        .ok_or_else(|| PpdcError::new(404, ErrorType::ApiError, "Trace not found".into()))?;
        if !context.allows_ai {
            return Err(PpdcError::new(
                403,
                ErrorType::ApiError,
                "AI features are disabled for this account".into(),
            ));
        }
        let draft = draft_embedding(
            context.draft_status.as_deref(),
            context.draft_embedded_at,
            context.draft_stale,
        );
        let Some(vector) = context.vector.and_then(normalized) else {
            return Ok(DimensionsResponse {
                method: METHOD,
                dimensions: Vec::new(),
                draft_embedding: draft,
            });
        };
        // Only axes built from the dimension's current sentences are served.
        let axes = diesel::sql_query(
            "SELECT d.id, d.label, d.family, d.kind, a.axis, a.neutral_ref, a.clear_ref, a.pairs_hash
             FROM atlas_dimensions d
             JOIN atlas_dimension_axes a ON a.dimension_id = d.id AND a.model_revision = $1
             WHERE d.status = 'active' AND a.clear_ref > a.neutral_ref
               AND a.pairs_hash = atlas_dimension_pairs_hash(d.id)
             ORDER BY d.position, d.id",
        )
        .bind::<Text, _>(MODEL_REVISION)
        .load::<AxisRow>(conn)?;
        let dimensions = axes
            .into_iter()
            .filter(|row| row.axis.len() == DIMENSIONS)
            .map(|row| {
                let raw: f64 = vector.iter().zip(&row.axis).map(|(v, a)| v * f64::from(*a)).sum();
                DimensionScore {
                    reference_scaled: round((raw - row.neutral_ref) / (row.clear_ref - row.neutral_ref), 3),
                    raw: round(raw, 4),
                    axis_version: row.pairs_hash[..12].to_owned(),
                    id: row.id,
                    label: row.label,
                    family: row.family,
                    kind: row.kind,
                }
            })
            .collect();
        Ok(DimensionsResponse {
            method: METHOD,
            dimensions,
            draft_embedding: draft,
        })
    })
}

fn normalized(v: Vec<f32>) -> Option<Vec<f64>> {
    let norm = v.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
    (v.len() == DIMENSIONS && norm.is_finite() && norm > 1e-9)
        .then(|| v.into_iter().map(|x| f64::from(x) / norm).collect())
}

fn round(x: f64, digits: i32) -> f64 {
    let scale = 10f64.powi(digits);
    (x * scale).round() / scale
}

#[cfg(test)]
#[path = "dimension_scores_tests.rs"]
mod tests;
