//! Writing dimensions over time (child of `dimension_scores`).
//!
//! - `GET /me/writing_atlas/dimensions/timeline`: a heatmap, dimensions ×
//!   calendar buckets. Each cell is the mean percentile of the traces written
//!   in that bucket, so 50 is "usual for you" on every row.
//! - `GET /me/writing_atlas/dimensions/:id/summary`: one dimension in more
//!   depth: its series over time, the spread of its scores, and the recent
//!   period against the earlier one.
//!
//! Every finalized trace with a current embedding is scored on read (one
//! pgvector query); a trace's percentile is the share of the author's other
//! traces scoring strictly lower on that dimension, as in
//! `GET /traces/:id/dimensions`. Traces are placed by `finalized_at` in the
//! author's timezone, like the Atlas activity heatmap.

use std::collections::HashMap;

use axum::{
    extract::{Extension, Path, Query},
    response::IntoResponse,
};
use chrono::{Days, NaiveDate, NaiveDateTime, Utc};
use chrono_tz::Tz;
use diesel::sql_types::{Array, Double, Text, Timestamp, Uuid as SqlUuid};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::super::activity::Bucket;
use super::*;

const DEFAULT_TIMELINE_DAYS: u64 = 365;
const DEFAULT_RECENT_DAYS: u64 = 30;
const MAX_RECENT_DAYS: u64 = 365;
const MAX_IDS: usize = 64;
const HISTOGRAM_BINS: usize = 10;

/// Every eligible finalized trace of the author, scored on the given axes.
const SCORES_SQL: &str = "
    SELECT w.id AS trace_id, w.finalized_at, a.dimension_id,
           -(l2_normalize(e.embedding::vector) <#> a.axis::vector) AS raw
    FROM trace_embeddings e
    JOIN writing_atlas_eligible_traces w ON w.id = e.trace_id AND w.user_id = e.user_id
    JOIN atlas_dimension_axes a ON a.model_revision = $2 AND a.dimension_id = ANY($3)
    WHERE e.user_id = $1 AND e.model_revision = $2";

#[derive(QueryableByName)]
struct ScoreRow {
    #[diesel(sql_type = SqlUuid)]
    trace_id: Uuid,
    #[diesel(sql_type = Timestamp)]
    finalized_at: NaiveDateTime,
    #[diesel(sql_type = Text)]
    dimension_id: String,
    #[diesel(sql_type = Double)]
    raw: f64,
}

#[derive(QueryableByName)]
struct TimezoneRow {
    #[diesel(sql_type = Text)]
    timezone: String,
}

#[derive(Debug, Deserialize)]
pub struct TimelineQuery {
    bucket: Option<Bucket>,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    timezone: Option<String>,
    display: Option<String>,
    /// Comma-separated dimension ids; all served dimensions when absent.
    ids: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SummaryQuery {
    bucket: Option<Bucket>,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    timezone: Option<String>,
    recent_days: Option<u64>,
}

#[derive(Debug, Serialize, PartialEq)]
struct Cell {
    /// Mean percentile of the bucket's traces (0–100). Null when the author
    /// has too few traces for percentiles.
    percentile: Option<f64>,
    /// The bucket's highest-scoring trace on this dimension.
    peak_trace_id: Uuid,
}

#[derive(Debug, Serialize)]
struct TimelineRow {
    #[serde(flatten)]
    meta: DimensionMeta,
    /// One per bucket; null when nothing was written in it.
    cells: Vec<Option<Cell>>,
}

#[derive(Debug, Serialize)]
pub(super) struct Timeline {
    method: &'static str,
    from: NaiveDate,
    to: NaiveDate,
    timezone: &'static str,
    bucket: Bucket,
    /// First day of each bucket.
    buckets: Vec<NaiveDate>,
    /// Traces written in each bucket (the same for every dimension).
    counts: Vec<u32>,
    /// All of the author's traces with a current embedding, in or out of range.
    traces_scored: usize,
    dimensions: Vec<TimelineRow>,
}

#[derive(Debug, Serialize, PartialEq)]
struct SeriesCell {
    n: u32,
    percentile: Option<f64>,
    reference_scaled: f64,
}

#[derive(Debug, Serialize, PartialEq)]
struct Distribution {
    /// Quantiles of `reference_scaled` over all the author's traces.
    min: f64,
    p10: f64,
    p25: f64,
    median: f64,
    p75: f64,
    p90: f64,
    max: f64,
    /// `HISTOGRAM_BINS + 1` equal-width edges from min to max.
    histogram_edges: Vec<f64>,
    histogram_counts: Vec<u32>,
}

#[derive(Debug, Serialize, PartialEq)]
struct Period {
    n: u32,
    percentile: Option<f64>,
    reference_scaled: Option<f64>,
}

#[derive(Debug, Serialize, PartialEq)]
struct Recent {
    days: u64,
    since: NaiveDate,
    /// Traces of the last `days` days.
    recent: Period,
    /// Everything before.
    earlier: Period,
}

#[derive(Debug, Serialize)]
pub(super) struct Summary {
    method: &'static str,
    dimension: DimensionMeta,
    description: String,
    timezone: &'static str,
    bucket: Bucket,
    from: NaiveDate,
    to: NaiveDate,
    buckets: Vec<NaiveDate>,
    series: Vec<Option<SeriesCell>>,
    traces_scored: usize,
    distribution: Option<Distribution>,
    recent: Recent,
}

/// One trace on one dimension, with its local day and percentile.
struct Scored {
    trace_id: Uuid,
    day: NaiveDate,
    raw: f64,
    percentile: Option<f64>,
}

pub async fn timeline(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Query(query): Query<TimelineQuery>,
) -> Result<impl IntoResponse, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let display = display_filter(query.display.clone())?;
    let response = blocking(pool, "Writing dimension timeline", move |conn| {
        read_timeline(conn, user_id, query, display.as_deref())
    })
    .await?;
    Ok(private(response))
}

pub async fn summary(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(dimension_id): Path<String>,
    Query(query): Query<SummaryQuery>,
) -> Result<impl IntoResponse, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let response = blocking(pool, "Writing dimension summary", move |conn| {
        read_summary(conn, user_id, &dimension_id, query)
    })
    .await?;
    Ok(private(response))
}

fn bad_request(message: impl Into<String>) -> PpdcError {
    PpdcError::new(400, ErrorType::ApiError, message.into())
}

fn require_vectors(conn: &mut PgConnection) -> Result<(), PpdcError> {
    if vector_search_enabled(conn)? {
        Ok(())
    } else {
        Err(PpdcError::new(
            503,
            ErrorType::ApiError,
            "Dimension timelines are unavailable on this server".into(),
        )
        .with_details(json!({"code": "dimension_timelines_unavailable"})))
    }
}

pub(super) fn timezone(
    conn: &mut PgConnection,
    user_id: Uuid,
    asked: Option<&str>,
) -> Result<Tz, PpdcError> {
    if let Some(value) = asked {
        return value
            .parse::<Tz>()
            .map_err(|_| bad_request("Invalid IANA timezone"));
    }
    let stored = diesel::sql_query("SELECT timezone FROM users WHERE id = $1")
        .bind::<SqlUuid, _>(user_id)
        .get_result::<TimezoneRow>(conn)
        .optional()?;
    Ok(stored
        .and_then(|row| row.timezone.parse::<Tz>().ok())
        .unwrap_or(chrono_tz::UTC))
}

/// Scores every trace on each axis and groups them by dimension, with percentiles.
fn scored(
    conn: &mut PgConnection,
    user_id: Uuid,
    axes: &[AxisRow],
    tz: Tz,
) -> Result<(HashMap<String, Vec<Scored>>, usize), PpdcError> {
    let ids: Vec<String> = axes.iter().map(|a| a.id.clone()).collect();
    let rows = diesel::sql_query(SCORES_SQL)
        .bind::<SqlUuid, _>(user_id)
        .bind::<Text, _>(MODEL_REVISION)
        .bind::<Array<Text>, _>(&ids)
        .load::<ScoreRow>(conn)?;
    let mut by_dimension: HashMap<String, Vec<Scored>> = HashMap::new();
    for row in rows {
        by_dimension
            .entry(row.dimension_id)
            .or_default()
            .push(Scored {
                trace_id: row.trace_id,
                day: row.finalized_at.and_utc().with_timezone(&tz).date_naive(),
                raw: row.raw,
                percentile: None,
            });
    }
    let traces = by_dimension.values().map(Vec::len).max().unwrap_or(0);
    for scores in by_dimension.values_mut() {
        set_percentiles(scores);
    }
    Ok((by_dimension, traces))
}

/// Share of the other traces scoring strictly lower, 0–100, when there are
/// at least `MIN_PEERS` other traces.
fn set_percentiles(scores: &mut [Scored]) {
    let peers = scores.len().saturating_sub(1);
    if (peers as i64) < MIN_PEERS {
        return;
    }
    let mut sorted: Vec<f64> = scores.iter().map(|s| s.raw).collect();
    sorted.sort_by(f64::total_cmp);
    for s in scores.iter_mut() {
        let below = sorted.partition_point(|x| *x < s.raw);
        s.percentile = Some(100.0 * below as f64 / peers as f64);
    }
}

fn mean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, n) = values.fold((0.0, 0u32), |(s, n), v| (s + v, n + 1));
    (n > 0).then(|| sum / f64::from(n))
}

/// Index of the bucket a day falls in, if it is in range.
fn bucket_index(
    bucket: Bucket,
    buckets: &[NaiveDate],
    from: NaiveDate,
    to: NaiveDate,
    day: NaiveDate,
) -> Option<usize> {
    if !(from..=to).contains(&day) {
        return None;
    }
    buckets.binary_search(&bucket.start(day)?).ok()
}

fn range(
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    tz: Tz,
    default_from: impl FnOnce(NaiveDate) -> Option<NaiveDate>,
) -> Result<(NaiveDate, NaiveDate), PpdcError> {
    let to = to.unwrap_or_else(|| Utc::now().with_timezone(&tz).date_naive());
    let from = match from {
        Some(from) => from,
        None => default_from(to).ok_or_else(|| bad_request("Date range is out of bounds"))?,
    };
    Ok((from, to))
}

pub(super) fn read_timeline(
    conn: &mut PgConnection,
    user_id: Uuid,
    query: TimelineQuery,
    display: Option<&str>,
) -> Result<Timeline, PpdcError> {
    require_atlas(conn, user_id)?;
    let tz = timezone(conn, user_id, query.timezone.as_deref())?;
    let bucket = query.bucket.unwrap_or(Bucket::Week);
    let (from, to) = range(query.from, query.to, tz, |to| {
        to.checked_sub_days(Days::new(DEFAULT_TIMELINE_DAYS - 1))
    })?;
    let buckets = bucket.dates(from, to)?;
    let axes = select_axes(served_axes(conn, display, None)?, query.ids.as_deref())?;
    require_vectors(conn)?;
    let (mut by_dimension, traces_scored) = scored(conn, user_id, &axes, tz)?;
    let mut counts = vec![0u32; buckets.len()];
    if let Some(any) = by_dimension.values().next() {
        for s in any {
            if let Some(i) = bucket_index(bucket, &buckets, from, to, s.day) {
                counts[i] += 1;
            }
        }
    }
    let dimensions = axes
        .iter()
        .map(|axis| TimelineRow {
            meta: axis.meta(),
            cells: heat_cells(
                by_dimension.remove(&axis.id).unwrap_or_default(),
                bucket,
                &buckets,
                from,
                to,
            ),
        })
        .collect();
    Ok(Timeline {
        method: METHOD,
        from,
        to,
        timezone: tz.name(),
        bucket,
        buckets,
        counts,
        traces_scored,
        dimensions,
    })
}

/// Keeps the requested axes in the requested order, or all of them.
fn select_axes(axes: Vec<AxisRow>, ids: Option<&str>) -> Result<Vec<AxisRow>, PpdcError> {
    let Some(ids) = ids.filter(|s| !s.trim().is_empty()) else {
        return Ok(axes);
    };
    let mut by_id: HashMap<String, AxisRow> = axes.into_iter().map(|a| (a.id.clone(), a)).collect();
    let mut selected = Vec::new();
    for id in ids.split(',').map(str::trim) {
        if selected.len() == MAX_IDS {
            return Err(bad_request(format!("At most {MAX_IDS} dimension ids")));
        }
        let axis = by_id
            .remove(id)
            .ok_or_else(|| bad_request(format!("Unknown or repeated dimension id: {id}")))?;
        selected.push(axis);
    }
    Ok(selected)
}

fn heat_cells(
    scores: Vec<Scored>,
    bucket: Bucket,
    buckets: &[NaiveDate],
    from: NaiveDate,
    to: NaiveDate,
) -> Vec<Option<Cell>> {
    let mut groups: Vec<Vec<&Scored>> = vec![Vec::new(); buckets.len()];
    for s in &scores {
        if let Some(i) = bucket_index(bucket, buckets, from, to, s.day) {
            groups[i].push(s);
        }
    }
    groups
        .into_iter()
        .map(|group| {
            let peak = group
                .iter()
                .max_by(|a, b| a.raw.total_cmp(&b.raw).then(b.trace_id.cmp(&a.trace_id)))?;
            Some(Cell {
                percentile: mean(group.iter().filter_map(|s| s.percentile)).map(|p| round(p, 1)),
                peak_trace_id: peak.trace_id,
            })
        })
        .collect()
}

pub(super) fn read_summary(
    conn: &mut PgConnection,
    user_id: Uuid,
    dimension_id: &str,
    query: SummaryQuery,
) -> Result<Summary, PpdcError> {
    require_atlas(conn, user_id)?;
    let recent_days = query.recent_days.unwrap_or(DEFAULT_RECENT_DAYS);
    if !(1..=MAX_RECENT_DAYS).contains(&recent_days) {
        return Err(bad_request(format!(
            "recent_days must be between 1 and {MAX_RECENT_DAYS}"
        )));
    }
    let tz = timezone(conn, user_id, query.timezone.as_deref())?;
    let axis = served_axes(conn, None, Some(dimension_id))?
        .into_iter()
        .next()
        .ok_or_else(|| PpdcError::new(404, ErrorType::ApiError, "Dimension not found".into()))?;
    require_vectors(conn)?;
    let (mut by_dimension, traces_scored) = scored(conn, user_id, std::slice::from_ref(&axis), tz)?;
    let scores = by_dimension.remove(&axis.id).unwrap_or_default();
    let first = scores.iter().map(|s| s.day).min();
    let bucket = query.bucket.unwrap_or(Bucket::Month);
    let (from, to) = range(query.from, query.to, tz, |to| {
        Some(first.unwrap_or(to).min(to))
    })?;
    let buckets = bucket.dates(from, to)?;
    let today = Utc::now().with_timezone(&tz).date_naive();
    let since = today
        .checked_sub_days(Days::new(recent_days - 1))
        .ok_or_else(|| bad_request("recent_days is out of bounds"))?;
    Ok(Summary {
        method: METHOD,
        series: series(&scores, &axis, bucket, &buckets, from, to),
        distribution: distribution(scores.iter().map(|s| axis.scaled(s.raw)).collect()),
        recent: Recent {
            days: recent_days,
            since,
            recent: period(scores.iter().filter(|s| s.day >= since), &axis),
            earlier: period(scores.iter().filter(|s| s.day < since), &axis),
        },
        dimension: axis.meta(),
        description: axis.description,
        timezone: tz.name(),
        bucket,
        from,
        to,
        buckets,
        traces_scored,
    })
}

fn series(
    scores: &[Scored],
    axis: &AxisRow,
    bucket: Bucket,
    buckets: &[NaiveDate],
    from: NaiveDate,
    to: NaiveDate,
) -> Vec<Option<SeriesCell>> {
    let mut groups: Vec<Vec<&Scored>> = vec![Vec::new(); buckets.len()];
    for s in scores {
        if let Some(i) = bucket_index(bucket, buckets, from, to, s.day) {
            groups[i].push(s);
        }
    }
    groups
        .into_iter()
        .map(|group| {
            let p = period(group.into_iter(), axis);
            (p.n > 0).then(|| SeriesCell {
                n: p.n,
                percentile: p.percentile,
                reference_scaled: p.reference_scaled.unwrap_or_default(),
            })
        })
        .collect()
}

fn period<'a>(scores: impl Iterator<Item = &'a Scored>, axis: &AxisRow) -> Period {
    let scores: Vec<&Scored> = scores.collect();
    Period {
        n: scores.len() as u32,
        percentile: mean(scores.iter().filter_map(|s| s.percentile)).map(|p| round(p, 1)),
        reference_scaled: mean(scores.iter().map(|s| axis.scaled(s.raw))).map(|v| round(v, 3)),
    }
}

fn distribution(mut values: Vec<f64>) -> Option<Distribution> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let q = |p: f64| {
        let pos = p * (values.len() - 1) as f64;
        let (lo, hi) = (pos.floor() as usize, pos.ceil() as usize);
        round(
            values[lo] + (values[hi] - values[lo]) * (pos - lo as f64),
            3,
        )
    };
    let (min, max) = (values[0], values[values.len() - 1]);
    let width = (max - min) / HISTOGRAM_BINS as f64;
    let mut counts = vec![0u32; HISTOGRAM_BINS];
    for v in &values {
        let i = if width > 0.0 {
            ((v - min) / width) as usize
        } else {
            0
        };
        counts[i.min(HISTOGRAM_BINS - 1)] += 1;
    }
    Some(Distribution {
        min: round(min, 3),
        p10: q(0.10),
        p25: q(0.25),
        median: q(0.5),
        p75: q(0.75),
        p90: q(0.90),
        max: round(max, 3),
        histogram_edges: (0..=HISTOGRAM_BINS)
            .map(|i| round(min + width * i as f64, 3))
            .collect(),
        histogram_counts: counts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn s(n: u128, day: &str, raw: f64) -> Scored {
        Scored {
            trace_id: Uuid::from_u128(n),
            day: d(day),
            raw,
            percentile: None,
        }
    }

    #[test]
    fn percentiles_count_strictly_lower_peers_and_need_enough_traces() {
        let mut few: Vec<Scored> = (0..10).map(|i| s(i, "2026-01-01", i as f64)).collect();
        set_percentiles(&mut few);
        assert!(few.iter().all(|x| x.percentile.is_none()));

        let mut scores: Vec<Scored> = (0..11).map(|i| s(i, "2026-01-01", i as f64)).collect();
        scores.push(s(99, "2026-01-01", 5.0)); // tie with trace 5
        set_percentiles(&mut scores);
        assert_eq!(scores[0].percentile, Some(0.0));
        assert_eq!(scores[10].percentile, Some(100.0 * 11.0 / 11.0));
        assert_eq!(scores[5].percentile, scores[11].percentile);
        assert_eq!(scores[5].percentile, Some(100.0 * 5.0 / 11.0));
    }

    #[test]
    fn heat_cells_average_percentiles_and_pick_the_peak_per_bucket() {
        let mut a = s(1, "2026-11-02", 0.2);
        a.percentile = Some(20.0);
        let mut b = s(2, "2026-11-08", 0.6);
        b.percentile = Some(60.0);
        let mut c = s(3, "2026-11-20", 0.4);
        c.percentile = Some(40.0);
        let outside = s(4, "2026-12-01", 0.9);
        let buckets = Bucket::Week
            .dates(d("2026-11-02"), d("2026-11-22"))
            .unwrap();
        let cells = heat_cells(
            vec![a, b, c, outside],
            Bucket::Week,
            &buckets,
            d("2026-11-02"),
            d("2026-11-22"),
        );
        assert_eq!(
            cells,
            vec![
                Some(Cell {
                    percentile: Some(40.0),
                    peak_trace_id: Uuid::from_u128(2)
                }),
                None,
                Some(Cell {
                    percentile: Some(40.0),
                    peak_trace_id: Uuid::from_u128(3)
                }),
            ]
        );
    }

    #[test]
    fn distribution_quantiles_and_histogram_cover_every_value() {
        let dist = distribution((0..=10).map(|i| i as f64 / 10.0).collect()).unwrap();
        assert_eq!((dist.min, dist.median, dist.max), (0.0, 0.5, 1.0));
        assert_eq!(dist.p25, 0.25);
        assert_eq!(dist.histogram_edges.len(), HISTOGRAM_BINS + 1);
        assert_eq!(dist.histogram_counts.iter().sum::<u32>(), 11);
        assert_eq!(dist.histogram_counts[HISTOGRAM_BINS - 1], 2);
        assert!(distribution(Vec::new()).is_none());
        let flat = distribution(vec![0.3, 0.3]).unwrap();
        assert_eq!(flat.histogram_counts[0], 2);
    }
}
