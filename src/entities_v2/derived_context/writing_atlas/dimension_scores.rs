//! Writing dimensions, read side.
//!
//! - `GET /traces/:id/dimensions`: how a trace or draft reads on each served
//!   dimension, with its percentile among the author's finalized traces.
//! - `GET /me/writing_atlas/dimensions`: the served dimensions and their tags.
//! - `GET /me/writing_atlas/dimensions/:id`: one dimension with its example
//!   sentence pairs, to explain what it measures.
//! - `GET /me/writing_atlas/dimensions/:id/traces`: the author's traces that
//!   score highest (or lowest) on one dimension.
//!
//! Scores are dot products between stored unit vectors and each dimension's
//! axis, computed on read; no model call. A dimension is served when its
//! status is `active` (blind-checked, tier "validated") or `exploratory`
//! (tier "exploratory") and its axis matches its current sentences.

use axum::{
    extract::{Extension, Path, Query},
    http::header,
    response::IntoResponse,
    Json,
};
use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use diesel::{
    prelude::*,
    sql_types::{
        Array, BigInt, Bool, Double, Float4, Nullable, Text, Timestamp, Timestamptz,
        Uuid as SqlUuid,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::json;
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
/// Percentiles need enough of the author's other traces to mean something.
const MIN_PEERS: i64 = 10;
const DEFAULT_TOP: i64 = 5;
const MAX_TOP: i64 = 50;

/// Served axes: current sentences, oriented the right way.
const SERVED_AXES_SQL: &str = "
    SELECT d.id, d.label, d.family, d.tags, d.kind, d.low_label, d.high_label,
           d.status, d.display, d.description,
           a.axis, a.neutral_ref, a.clear_ref, a.pairs_hash
    FROM atlas_dimensions d
    JOIN atlas_dimension_axes a ON a.dimension_id = d.id AND a.model_revision = $1
    WHERE d.status IN ('active', 'exploratory') AND a.clear_ref > a.neutral_ref
      AND a.pairs_hash = atlas_dimension_pairs_hash(d.id)
      AND ($2::text IS NULL OR d.display = $2)
      AND ($3::text IS NULL OR d.id = $3)
    ORDER BY d.position, d.id";

/// Share of the author's other finalized traces scoring below each given raw score.
const PERCENTILES_SQL: &str = "
    WITH peers AS MATERIALIZED (
        SELECT l2_normalize(e.embedding::vector) AS v
        FROM trace_embeddings e
        JOIN writing_atlas_eligible_traces w ON w.id = e.trace_id AND w.user_id = e.user_id
        WHERE e.user_id = $1 AND e.model_revision = $2 AND e.trace_id <> $3
    ), scores AS (
        SELECT * FROM unnest($4::text[], $5::float8[]) AS s(id, raw)
    )
    SELECT s.id, count(*) AS peers,
           count(*) FILTER (WHERE -(p.v <#> a.axis::vector) < s.raw) AS below
    FROM scores s
    JOIN atlas_dimension_axes a ON a.dimension_id = s.id AND a.model_revision = $2
    CROSS JOIN peers p
    GROUP BY s.id";

/// Ranks the author's traces on one axis, optionally within [$6, $7) (UTC).
/// `below` counts all the author's traces scoring strictly lower, in or out of
/// the range, so the percentile matches `GET /traces/:id/dimensions`.
const TOP_SQL: &str = "
    WITH axis AS MATERIALIZED (
        SELECT a.axis::vector AS v FROM atlas_dimension_axes a
        WHERE a.dimension_id = $3 AND a.model_revision = $2
    ), scored AS (
        SELECT e.trace_id, w.title, w.finalized_at,
               -(l2_normalize(e.embedding::vector) <#> axis.v) AS raw
        FROM trace_embeddings e
        JOIN writing_atlas_eligible_traces w ON w.id = e.trace_id AND w.user_id = e.user_id
        CROSS JOIN axis
        WHERE e.user_id = $1 AND e.model_revision = $2
    ), ranked AS (
        SELECT *, count(*) OVER () AS total, rank() OVER (ORDER BY raw) - 1 AS below
        FROM scored
    )
    SELECT trace_id, title, finalized_at, raw, total, below, count(*) OVER () AS in_range
    FROM ranked
    WHERE ($6::timestamp IS NULL OR finalized_at >= $6)
      AND ($7::timestamp IS NULL OR finalized_at < $7)
    ORDER BY CASE WHEN $5 THEN raw ELSE -raw END DESC, trace_id
    LIMIT $4";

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
    #[diesel(sql_type = Array<Text>)]
    tags: Vec<String>,
    #[diesel(sql_type = Text)]
    kind: String,
    #[diesel(sql_type = Nullable<Text>)]
    low_label: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    high_label: Option<String>,
    #[diesel(sql_type = Text)]
    status: String,
    #[diesel(sql_type = Text)]
    display: String,
    #[diesel(sql_type = Text)]
    description: String,
    #[diesel(sql_type = Array<Float4>)]
    axis: Vec<f32>,
    #[diesel(sql_type = Double)]
    neutral_ref: f64,
    #[diesel(sql_type = Double)]
    clear_ref: f64,
    #[diesel(sql_type = Text)]
    pairs_hash: String,
}

impl AxisRow {
    fn scaled(&self, raw: f64) -> f64 {
        round(
            (raw - self.neutral_ref) / (self.clear_ref - self.neutral_ref),
            3,
        )
    }

    fn meta(&self) -> DimensionMeta {
        DimensionMeta {
            id: self.id.clone(),
            label: self.label.clone(),
            family: self.family.clone(),
            tags: self.tags.clone(),
            kind: self.kind.clone(),
            low_label: self.low_label.clone(),
            high_label: self.high_label.clone(),
            tier: tier(&self.status),
            display: self.display.clone(),
            axis_version: self.pairs_hash[..12].to_owned(),
        }
    }
}

#[derive(QueryableByName)]
struct PercentileRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = BigInt)]
    peers: i64,
    #[diesel(sql_type = BigInt)]
    below: i64,
}

#[derive(QueryableByName)]
struct TopRow {
    #[diesel(sql_type = SqlUuid)]
    trace_id: Uuid,
    #[diesel(sql_type = Nullable<Text>)]
    title: Option<String>,
    #[diesel(sql_type = Timestamp)]
    finalized_at: NaiveDateTime,
    #[diesel(sql_type = Double)]
    raw: f64,
    #[diesel(sql_type = BigInt)]
    total: i64,
    #[diesel(sql_type = BigInt)]
    below: i64,
    #[diesel(sql_type = BigInt)]
    in_range: i64,
}

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = BigInt)]
    value: i64,
}

#[derive(QueryableByName)]
struct Flag {
    #[diesel(sql_type = Bool)]
    value: bool,
}

#[derive(Debug, Serialize)]
struct DimensionMeta {
    id: String,
    label: String,
    /// Primary tag.
    family: String,
    /// Secondary tags.
    tags: Vec<String>,
    kind: String,
    /// Bipolar only (null otherwise): the side scoring 0, drawn on the left.
    low_label: Option<String>,
    /// Bipolar only (null otherwise): the side scoring 1, drawn on the right.
    high_label: Option<String>,
    /// "validated" (checked against blind ratings) or "exploratory".
    tier: &'static str,
    /// "preview" (compact views) or "detail".
    display: String,
    /// Changes whenever the dimension's sentences or the model change.
    axis_version: String,
}

#[derive(Debug, Serialize)]
struct DimensionScore {
    #[serde(flatten)]
    meta: DimensionMeta,
    /// Cosine with the axis. Comparable across traces on one dimension only.
    raw: f64,
    /// 0 ≈ reads like the neutral reference sentences (pole B for a bipolar
    /// dimension), 1 ≈ like the clear ones (pole A). Can leave 0..1.
    reference_scaled: f64,
    /// 0–100: share of the author's other finalized traces scoring lower.
    /// Null below 10 such traces or when vector search is unavailable.
    percentile: Option<u8>,
}

#[derive(Debug, Serialize)]
struct DimensionsResponse {
    method: &'static str,
    dimensions: Vec<DimensionScore>,
    #[serde(skip_serializing_if = "Option::is_none")]
    draft_embedding: Option<DraftEmbedding>,
}

/// One minimal pair. Unipolar: `clear_text` shows the quality, `neutral_text`
/// is the same situation without it. Bipolar: `clear_text` is pole A (score
/// 1), `neutral_text` pole B (score 0). `build` pairs define the axis,
/// `validation` pairs test it and set the 0–1 scale.
#[derive(Debug, Serialize, QueryableByName)]
struct ExamplePair {
    #[diesel(sql_type = Text)]
    purpose: String,
    #[diesel(sql_type = Text)]
    clear_text: String,
    #[diesel(sql_type = Text)]
    neutral_text: String,
}

#[derive(Debug, Serialize)]
struct DimensionDetail {
    #[serde(flatten)]
    meta: DimensionMeta,
    description: String,
    examples: Vec<ExamplePair>,
}

#[derive(Debug, Serialize)]
struct ListedDimension {
    #[serde(flatten)]
    meta: DimensionMeta,
    description: String,
}

#[derive(Debug, Serialize)]
struct TopTrace {
    trace_id: Uuid,
    title: Option<String>,
    finalized_at: DateTime<Utc>,
    raw: f64,
    reference_scaled: f64,
    /// Among all the author's other traces, as in `GET /traces/:id/dimensions`.
    percentile: Option<u8>,
}

#[derive(Debug, Serialize)]
struct TopResponse {
    method: &'static str,
    dimension: DimensionMeta,
    order: &'static str,
    /// How many of the author's traces were ranked.
    traces_scored: i64,
    /// How many of them fall in `from`..=`to` (all of them without a range).
    traces_in_range: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    to: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timezone: Option<&'static str>,
    items: Vec<TopTrace>,
}

#[derive(Debug, Deserialize)]
pub struct DisplayQuery {
    display: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct TopQuery {
    order: Option<String>,
    limit: Option<i64>,
    /// Local calendar days (inclusive), in `timezone` or the user's.
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    timezone: Option<String>,
}

/// A local, inclusive day range as a half-open UTC range.
struct Period {
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    timezone: chrono_tz::Tz,
}

impl Period {
    fn utc_bounds(&self) -> Result<(Option<NaiveDateTime>, Option<NaiveDateTime>), PpdcError> {
        let start = |day: NaiveDate| -> Result<NaiveDateTime, PpdcError> {
            use chrono::TimeZone;
            self.timezone
                .from_local_datetime(&day.and_time(chrono::NaiveTime::MIN))
                .earliest()
                .map(|t| t.naive_utc())
                .ok_or_else(|| bad_request("Date range is out of bounds"))
        };
        let end = match self.to {
            Some(to) => Some(start(
                to.succ_opt().ok_or_else(|| bad_request("Date range is out of bounds"))?,
            )?),
            None => None,
        };
        Ok((self.from.map(start).transpose()?, end))
    }
}

fn bad_request(message: &str) -> PpdcError {
    PpdcError::new(400, ErrorType::ApiError, message.into())
}

fn tier(status: &str) -> &'static str {
    if status == "active" {
        "validated"
    } else {
        "exploratory"
    }
}

fn display_filter(display: Option<String>) -> Result<Option<String>, PpdcError> {
    match display.as_deref() {
        None | Some("preview") | Some("detail") => Ok(display),
        Some(_) => Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "display must be preview or detail".into(),
        )),
    }
}

async fn blocking<T: Send + 'static>(
    pool: DbPool,
    what: &'static str,
    f: impl FnOnce(&mut PgConnection) -> Result<T, PpdcError> + Send + 'static,
) -> Result<T, PpdcError> {
    tokio::task::spawn_blocking(move || {
        let mut conn = pool.get()?;
        conn.build_transaction()
            .repeatable_read()
            .read_only()
            .run(f)
    })
    .await
    .map_err(|_| PpdcError::new(500, ErrorType::InternalError, format!("{what} failed")))?
}

fn private<T: Serialize>(body: T) -> impl IntoResponse {
    ([(header::CACHE_CONTROL, "private, no-store")], Json(body))
}

pub async fn get(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(trace_id): Path<Uuid>,
    Query(query): Query<DisplayQuery>,
) -> Result<impl IntoResponse, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let display = display_filter(query.display)?;
    let response = blocking(pool, "Writing dimensions lookup", move |conn| {
        read(conn, user_id, trace_id, display.as_deref())
    })
    .await?;
    Ok(private(response))
}

pub async fn list(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Query(query): Query<DisplayQuery>,
) -> Result<impl IntoResponse, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let display = display_filter(query.display)?;
    let dimensions = blocking(pool, "Writing dimensions listing", move |conn| {
        require_ai(conn, user_id)?;
        Ok(served_axes(conn, display.as_deref(), None)?
            .into_iter()
            .map(|row| ListedDimension {
                meta: row.meta(),
                description: row.description,
            })
            .collect::<Vec<_>>())
    })
    .await?;
    Ok(private(
        json!({ "method": METHOD, "dimensions": dimensions }),
    ))
}

pub async fn detail(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(dimension_id): Path<String>,
) -> Result<impl IntoResponse, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let response = blocking(pool, "Writing dimension lookup", move |conn| {
        dimension_detail(conn, user_id, &dimension_id)
    })
    .await?;
    Ok(private(response))
}

fn dimension_detail(
    conn: &mut PgConnection,
    user_id: Uuid,
    dimension_id: &str,
) -> Result<DimensionDetail, PpdcError> {
    require_ai(conn, user_id)?;
    let axis = served_axes(conn, None, Some(dimension_id))?
        .into_iter()
        .next()
        .ok_or_else(|| PpdcError::new(404, ErrorType::ApiError, "Dimension not found".into()))?;
    let examples = diesel::sql_query(
        "SELECT purpose, clear_text, neutral_text FROM atlas_dimension_pairs
         WHERE dimension_id = $1 ORDER BY purpose, position",
    )
    .bind::<Text, _>(dimension_id)
    .load::<ExamplePair>(conn)?;
    Ok(DimensionDetail {
        meta: axis.meta(),
        description: axis.description,
        examples,
    })
}

pub async fn top(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(dimension_id): Path<String>,
    Query(query): Query<TopQuery>,
) -> Result<impl IntoResponse, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let limit = query.limit.unwrap_or(DEFAULT_TOP);
    if !(1..=MAX_TOP).contains(&limit) {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            format!("limit must be between 1 and {MAX_TOP}"),
        ));
    }
    let high = match query.order.as_deref() {
        None | Some("high") => true,
        Some("low") => false,
        Some(_) => {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "order must be high or low".into(),
            ))
        }
    };
    if let (Some(from), Some(to)) = (query.from, query.to) {
        if from > to {
            return Err(bad_request("`from` must be <= `to`"));
        }
    }
    let response = blocking(pool, "Writing dimension ranking", move |conn| {
        let period = match (query.from, query.to) {
            (None, None) => None,
            (from, to) => Some(Period {
                from,
                to,
                timezone: timeline::timezone(conn, user_id, query.timezone.as_deref())?,
            }),
        };
        top_traces(conn, user_id, &dimension_id, high, limit, period.as_ref())
    })
    .await?;
    Ok(private(response))
}

fn require_ai(conn: &mut PgConnection, user_id: Uuid) -> Result<(), PpdcError> {
    let allowed = diesel::sql_query(
        "SELECT (ai_features_enabled AND ai_features_enabled_by_admin
                 AND principal_type = 'HUMAN' AND is_platform_user) AS value
         FROM users WHERE id = $1",
    )
    .bind::<SqlUuid, _>(user_id)
    .get_result::<Flag>(conn)
    .optional()?
    .is_some_and(|f| f.value);
    if allowed {
        Ok(())
    } else {
        Err(ai_disabled())
    }
}

fn ai_disabled() -> PpdcError {
    PpdcError::new(
        403,
        ErrorType::ApiError,
        "AI features are disabled for this account".into(),
    )
}

fn vector_search_enabled(conn: &mut PgConnection) -> Result<bool, PpdcError> {
    Ok(diesel::sql_query(
        "SELECT EXISTS (SELECT 1 FROM pg_extension WHERE extname = 'vector')
                AND to_regtype('vector') IS NOT NULL AS value",
    )
    .get_result::<Flag>(conn)?
    .value)
}

fn served_axes(
    conn: &mut PgConnection,
    display: Option<&str>,
    id: Option<&str>,
) -> Result<Vec<AxisRow>, PpdcError> {
    Ok(diesel::sql_query(SERVED_AXES_SQL)
        .bind::<Text, _>(MODEL_REVISION)
        .bind::<Nullable<Text>, _>(display)
        .bind::<Nullable<Text>, _>(id)
        .load::<AxisRow>(conn)?
        .into_iter()
        .filter(|row| row.axis.len() == DIMENSIONS)
        .collect())
}

fn read(
    conn: &mut PgConnection,
    user_id: Uuid,
    trace_id: Uuid,
    display: Option<&str>,
) -> Result<DimensionsResponse, PpdcError> {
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
        return Err(ai_disabled());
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
    let axes = served_axes(conn, display, None)?;
    let raws: Vec<f64> = axes
        .iter()
        .map(|row| {
            vector
                .iter()
                .zip(&row.axis)
                .map(|(v, a)| v * f64::from(*a))
                .sum()
        })
        .collect();
    let percentiles = percentiles(conn, user_id, trace_id, &axes, &raws)?;
    let dimensions = axes
        .into_iter()
        .zip(raws)
        .map(|(row, raw)| DimensionScore {
            percentile: percentiles
                .iter()
                .find(|p| p.id == row.id && p.peers >= MIN_PEERS)
                .map(|p| (100.0 * p.below as f64 / p.peers as f64).round() as u8),
            reference_scaled: row.scaled(raw),
            raw: round(raw, 4),
            meta: row.meta(),
        })
        .collect();
    Ok(DimensionsResponse {
        method: METHOD,
        dimensions,
        draft_embedding: draft,
    })
}

fn percentiles(
    conn: &mut PgConnection,
    user_id: Uuid,
    trace_id: Uuid,
    axes: &[AxisRow],
    raws: &[f64],
) -> Result<Vec<PercentileRow>, PpdcError> {
    if axes.is_empty() || !vector_search_enabled(conn)? {
        return Ok(Vec::new());
    }
    Ok(diesel::sql_query(PERCENTILES_SQL)
        .bind::<SqlUuid, _>(user_id)
        .bind::<Text, _>(MODEL_REVISION)
        .bind::<SqlUuid, _>(trace_id)
        .bind::<Array<Text>, _>(axes.iter().map(|a| a.id.clone()).collect::<Vec<_>>())
        .bind::<Array<Double>, _>(raws.to_vec())
        .load(conn)?)
}

fn top_traces(
    conn: &mut PgConnection,
    user_id: Uuid,
    dimension_id: &str,
    high: bool,
    limit: i64,
    period: Option<&Period>,
) -> Result<TopResponse, PpdcError> {
    require_ai(conn, user_id)?;
    let axis = served_axes(conn, None, Some(dimension_id))?
        .into_iter()
        .next()
        .ok_or_else(|| PpdcError::new(404, ErrorType::ApiError, "Dimension not found".into()))?;
    if !vector_search_enabled(conn)? {
        return Err(PpdcError::new(
            503,
            ErrorType::ApiError,
            "Dimension rankings are unavailable on this server".into(),
        )
        .with_details(json!({"code": "dimension_rankings_unavailable"})));
    }
    let (start, end) = match period {
        Some(p) => p.utc_bounds()?,
        None => (None, None),
    };
    let rows = diesel::sql_query(TOP_SQL)
        .bind::<SqlUuid, _>(user_id)
        .bind::<Text, _>(MODEL_REVISION)
        .bind::<Text, _>(dimension_id)
        .bind::<BigInt, _>(limit)
        .bind::<Bool, _>(high)
        .bind::<Nullable<Timestamp>, _>(start)
        .bind::<Nullable<Timestamp>, _>(end)
        .load::<TopRow>(conn)?;
    let traces_scored = if rows.is_empty() {
        // The range may be empty while the author has traces.
        diesel::sql_query(
            "SELECT count(*) AS value FROM trace_embeddings e
             JOIN writing_atlas_eligible_traces w ON w.id = e.trace_id AND w.user_id = e.user_id
             WHERE e.user_id = $1 AND e.model_revision = $2",
        )
        .bind::<SqlUuid, _>(user_id)
        .bind::<Text, _>(MODEL_REVISION)
        .get_result::<Count>(conn)?
        .value
    } else {
        rows[0].total
    };
    Ok(TopResponse {
        method: METHOD,
        order: if high { "high" } else { "low" },
        traces_scored,
        traces_in_range: rows.first().map_or(0, |r| r.in_range),
        from: period.and_then(|p| p.from),
        to: period.and_then(|p| p.to),
        timezone: period.map(|p| p.timezone.name()),
        items: rows
            .into_iter()
            .map(|r| TopTrace {
                trace_id: r.trace_id,
                title: r.title,
                finalized_at: r.finalized_at.and_utc(),
                reference_scaled: axis.scaled(r.raw),
                raw: round(r.raw, 4),
                percentile: (r.total - 1 >= MIN_PEERS)
                    .then(|| (100.0 * r.below as f64 / (r.total - 1) as f64).round() as u8),
            })
            .collect(),
        dimension: axis.meta(),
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

#[path = "dimension_timeline.rs"]
pub mod timeline;
