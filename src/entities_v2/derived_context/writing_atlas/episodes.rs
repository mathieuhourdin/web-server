//! Episodes: stretches of writing about one subject, found among passages that
//! are close in meaning and in time (workers/writing_atlas/episodes.py).
//!
//! Computed after the Atlas by the grouping run, from saved passages only.
//! Sealing keeps the past stable: two passages more than 3T days apart can
//! never link, so once the newest passage is 3T days past an episode's last
//! one, nothing new can join it. Such episodes are sealed (kept with their id
//! and description) and their passages are not clustered again; each run
//! recomputes only the open window. A change in the sealed past (a removed
//! trace, a backdated or re-embedded one, new settings) recomputes everything,
//! reusing ids and descriptions of episodes that come back the same.

use std::collections::{HashMap, HashSet};

use anyhow::{ensure, Result};
use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use diesel::prelude::*;
use diesel::sql_types::{
    Array, BigInt, Bool, Date, Double, Float4, Integer, Jsonb, Nullable, Text, Timestamp,
    Timestamptz, Uuid as SqlUuid,
};
use serde::{Deserialize, Serialize};
use tokio::time::{timeout_at, Instant};
use uuid::Uuid;

use super::{
    model::{DIMENSIONS, MODEL_REVISION},
    processor::{worker, ComputeWorker, Options},
};
use crate::entities_v2::error::{ErrorType, PpdcError};

/// Changing the method or its settings recomputes every user's episodes.
pub(super) const PARAMS_VERSION: &str = "kernel-leiden/v1";
const NEIGHBOURS: i32 = 10;
const RESOLUTION: f64 = 0.05;
/// Below this many traces, clients show entries with previews instead.
const MIN_TRACES: i64 = 24;
/// Passages clustered in one call; a longer open window continues next run.
const MAX_PASSAGES: i64 = 6_000;
const USERS_PER_RUN: i64 = 50;
/// Writing-form directions removed before clustering, so that episodes follow
/// subjects rather than ways of writing.
const FORM_AXES: [&str; 8] = [
    "planning",
    "future",
    "past",
    "narrative",
    "list_notes",
    "audience",
    "dialogue",
    "decision",
];
const EXCERPT_CHARS: i32 = 700;
const PREVIEW_CHARS: i32 = 280;

/// Time window and minimum size from the writing rate (traces per week over
/// the last year). Calibrated on a journal of ~15 traces a week thinned to a
/// half and a quarter, and on a synthetic one of one a week
/// (playground/pipeline/atlas/sparse.py): 28 days unless writing is sparse.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub(super) struct Scale {
    pub time_scale_days: i32,
    pub min_entries: i32,
}

pub(super) fn scale(traces_per_week: f64) -> Scale {
    Scale {
        time_scale_days: if traces_per_week >= 5.0 { 28 } else { 42 },
        min_entries: (traces_per_week / 15.0 * 8.0).round().clamp(3.0, 8.0) as i32,
    }
}

/// Which new episodes are sealed, and the day before which everything is settled.
/// `spans` are (first, last) days of each new episode; `last_day` the newest input day.
pub(super) fn seal(
    spans: &[(i32, i32)],
    last_day: i32,
    time_scale_days: i32,
    previous: Option<i32>,
) -> (Vec<bool>, i32) {
    let limit = last_day - 3 * time_scale_days;
    let sealed: Vec<bool> = spans.iter().map(|&(_, last)| last < limit).collect();
    let open_first = spans
        .iter()
        .zip(&sealed)
        .filter(|(_, &s)| !s)
        .map(|(&(first, _), _)| first)
        .min();
    let before = open_first.map_or(limit, |first| first.min(limit));
    (sealed, previous.map_or(before, |p| before.max(p)))
}

/// The day a trace was written: `finalized_day`, or an earlier explicit date
/// (at most 150 days before) in its title or opening lines. Backfilled and
/// copied-in entries are often finalized long after they were written.
pub(super) fn written_day(head: &str, finalized_day: i32) -> i32 {
    use std::sync::OnceLock;
    const MONTHS: [&[&str]; 12] = [
        &["janvier", "january"],
        &["février", "fevrier", "february"],
        &["mars", "march"],
        &["avril", "april"],
        &["mai", "may"],
        &["juin", "june"],
        &["juillet", "july"],
        &["août", "aout", "august"],
        &["septembre", "september"],
        &["octobre", "october"],
        &["novembre", "november"],
        &["décembre", "decembre", "december"],
    ];
    static PATTERNS: OnceLock<[regex::Regex; 3]> = OnceLock::new();
    let [day_month, month_day, iso] = PATTERNS.get_or_init(|| {
        let names = MONTHS
            .iter()
            .flat_map(|m| m.iter())
            .copied()
            .collect::<Vec<_>>()
            .join("|");
        [
            regex::Regex::new(&format!(
                r"(?i)\b(\d{{1,2}})(?:er|st|nd|rd|th)?\s+({names})\s+(20\d\d)\b"
            ))
            .unwrap(),
            regex::Regex::new(&format!(
                r"(?i)\b({names})\s+(\d{{1,2}})(?:st|nd|rd|th)?,?\s+(20\d\d)\b"
            ))
            .unwrap(),
            regex::Regex::new(r"\b(20\d\d)-(\d\d)-(\d\d)\b").unwrap(),
        ]
    });
    let month = |name: &str| {
        let name = name.to_lowercase();
        MONTHS
            .iter()
            .position(|m| m.contains(&name.as_str()))
            .map(|i| i as u32 + 1)
    };
    let mut found = Vec::new();
    for c in day_month.captures_iter(head) {
        found.push((c[3].parse().ok(), month(&c[2]), c[1].parse().ok()));
    }
    for c in month_day.captures_iter(head) {
        found.push((c[3].parse().ok(), month(&c[1]), c[2].parse().ok()));
    }
    for c in iso.captures_iter(head) {
        found.push((c[1].parse().ok(), c[2].parse().ok(), c[3].parse().ok()));
    }
    found
        .into_iter()
        .filter_map(|(y, m, d)| NaiveDate::from_ymd_opt(y?, m?, d?))
        .map(date_to_day)
        .filter(|&day| day < finalized_day && finalized_day - day <= 150)
        .min()
        .unwrap_or(finalized_day)
}

fn day_to_date(day: i32) -> NaiveDate {
    NaiveDate::from_ymd_opt(1970, 1, 1).unwrap() + chrono::Duration::days(i64::from(day))
}

fn date_to_day(date: NaiveDate) -> i32 {
    (date - NaiveDate::from_ymd_opt(1970, 1, 1).unwrap()).num_days() as i32
}

// ---- computation --------------------------------------------------------------------

#[derive(QueryableByName)]
struct Job {
    #[diesel(sql_type = SqlUuid)]
    user_id: Uuid,
    #[diesel(sql_type = SqlUuid)]
    enrollment_id: Uuid,
    #[diesel(sql_type = BigInt)]
    revision: i64,
    #[diesel(sql_type = Nullable<Text>)]
    params_version: Option<String>,
    #[diesel(sql_type = Nullable<Integer>)]
    time_scale_days: Option<i32>,
    #[diesel(sql_type = Nullable<Date>)]
    sealed_before: Option<NaiveDate>,
    #[diesel(sql_type = Nullable<Text>)]
    sealed_fingerprint: Option<String>,
}

/// Users whose passages changed since their episodes were computed, once
/// every eligible trace has a current vector with passages.
fn due(conn: &mut PgConnection, limit: i64) -> QueryResult<Vec<Job>> {
    diesel::sql_query(
        "SELECT s.user_id, a.enrollment_id, s.revision, s.params_version, s.time_scale_days,
                s.sealed_before, s.sealed_fingerprint
         FROM atlas_episode_state s JOIN writing_atlases a ON a.user_id = s.user_id
         WHERE atlas_local_user_eligible(s.user_id)
           AND (s.computed_revision IS DISTINCT FROM s.revision OR s.params_version IS DISTINCT FROM $1)
           AND NOT EXISTS (
               SELECT 1 FROM writing_atlas_eligible_traces t
               WHERE t.user_id = s.user_id AND NOT EXISTS (
                   SELECT 1 FROM trace_embeddings e JOIN trace_passages p ON p.trace_id = e.trace_id
                   WHERE e.trace_id = t.id AND e.model_revision = $2
               )
           )
         ORDER BY s.computed_at ASC NULLS FIRST, s.user_id
         LIMIT $3",
    )
    .bind::<Text, _>(PARAMS_VERSION)
    .bind::<Text, _>(MODEL_REVISION)
    .bind::<BigInt, _>(limit)
    .load(conn)
}

#[derive(QueryableByName)]
struct Rate {
    #[diesel(sql_type = BigInt)]
    traces: i64,
    #[diesel(sql_type = Double)]
    per_week: f64,
}

fn writing_rate(conn: &mut PgConnection, user_id: Uuid) -> QueryResult<Rate> {
    diesel::sql_query(
        "WITH d AS (SELECT finalized_at FROM writing_atlas_eligible_traces WHERE user_id = $1),
              b AS (SELECT max(finalized_at) AS last, min(finalized_at) AS first, count(*) AS n FROM d)
         SELECT b.n AS traces, coalesce((
             SELECT count(*) FROM d WHERE d.finalized_at > b.last - interval '365 days'
         )::float8 * 7 / greatest(1, least(365, extract(epoch FROM b.last - b.first) / 86400))::float8, 0)
             AS per_week
         FROM b",
    )
    .bind::<SqlUuid, _>(user_id)
    .get_result(conn)
}

#[derive(QueryableByName)]
struct Fingerprint {
    #[diesel(sql_type = Text)]
    value: String,
}

/// Identity of the settled past: every trace (and its vector version) written before `day`.
fn fingerprint(conn: &mut PgConnection, user_id: Uuid, day: NaiveDate) -> QueryResult<String> {
    diesel::sql_query(
        "SELECT coalesce(md5(string_agg(e.trace_id::text || ':' || e.source_version || ':' || e.model_revision,
                                        ',' ORDER BY e.trace_id)), '') AS value
         FROM trace_embeddings e JOIN writing_atlas_eligible_traces t ON t.id = e.trace_id
         WHERE t.user_id = $1 AND t.finalized_at::date < $2",
    )
    .bind::<SqlUuid, _>(user_id)
    .bind::<Date, _>(day)
    .get_result::<Fingerprint>(conn)
    .map(|row| row.value)
}

#[derive(QueryableByName, Serialize)]
struct PassageInput {
    #[diesel(sql_type = SqlUuid)]
    trace_id: Uuid,
    #[diesel(sql_type = Integer)]
    #[serde(skip)]
    ordinal: i32,
    #[diesel(sql_type = Integer)]
    day: i32,
    #[diesel(sql_type = Text)]
    title: String,
    #[diesel(sql_type = Text)]
    text: String,
    #[diesel(sql_type = Array<Float4>)]
    embedding: Vec<f32>,
    /// Title and opening of the trace, for an explicit written date.
    #[diesel(sql_type = Text)]
    #[serde(skip)]
    head: String,
}

/// Passages of the open window in date order, without members of sealed episodes.
fn open_passages(
    conn: &mut PgConnection,
    user_id: Uuid,
    from: Option<NaiveDate>,
) -> QueryResult<Vec<PassageInput>> {
    diesel::sql_query(
        "SELECT p.trace_id, p.ordinal::int4 AS ordinal,
                (t.finalized_at::date - DATE '1970-01-01')::int4 AS day,
                left(coalesce(t.title, ''), 256) AS title,
                substring(t.content from p.char_start + 1 for least(600, p.char_end - p.char_start)) AS text,
                p.embedding, left(coalesce(t.title, ''), 256) || ' ' || left(t.content, 200) AS head
         FROM trace_passages p
         JOIN writing_atlas_eligible_traces t ON t.id = p.trace_id
         JOIN trace_embeddings e ON e.trace_id = p.trace_id AND e.model_revision = $2
         WHERE p.user_id = $1 AND ($3::date IS NULL OR t.finalized_at::date >= $3)
           AND NOT EXISTS (
               SELECT 1 FROM atlas_episodes s
               WHERE s.user_id = $1 AND s.sealed AND $3::date IS NOT NULL
                 AND s.trace_ids @> ARRAY[p.trace_id]
                 AND s.members @> jsonb_build_array(jsonb_build_object('trace_id', p.trace_id, 'ordinal', p.ordinal))
           )
         ORDER BY day, p.trace_id, p.ordinal
         LIMIT $4",
    )
    .bind::<SqlUuid, _>(user_id)
    .bind::<Text, _>(MODEL_REVISION)
    .bind::<Nullable<Date>, _>(from)
    .bind::<BigInt, _>(MAX_PASSAGES)
    .load(conn)
}

#[derive(QueryableByName)]
struct SealedEpisode {
    #[diesel(sql_type = SqlUuid)]
    id: Uuid,
    #[diesel(sql_type = Array<Float4>)]
    centroid: Vec<f32>,
}

fn sealed_episodes(conn: &mut PgConnection, user_id: Uuid) -> QueryResult<Vec<SealedEpisode>> {
    diesel::sql_query(
        "SELECT id, centroid FROM atlas_episodes WHERE user_id = $1 AND sealed
         ORDER BY display_rank, id",
    )
    .bind::<SqlUuid, _>(user_id)
    .load(conn)
}

#[derive(QueryableByName)]
struct Axis {
    #[diesel(sql_type = Array<Float4>)]
    axis: Vec<f32>,
}

fn form_axes(conn: &mut PgConnection) -> QueryResult<Vec<Vec<f32>>> {
    diesel::sql_query(
        "SELECT axis FROM atlas_dimension_axes WHERE model_revision = $1 AND dimension_id = ANY($2)
         ORDER BY dimension_id",
    )
    .bind::<Text, _>(MODEL_REVISION)
    .bind::<Array<Text>, _>(FORM_AXES.map(String::from).to_vec())
    .load::<Axis>(conn)
    .map(|rows| rows.into_iter().map(|row| row.axis).collect())
}

#[derive(Serialize)]
struct Params<'a> {
    time_scale_days: i32,
    neighbours: i32,
    resolution: f64,
    min_entries: i32,
    form_axes: &'a [Vec<f32>],
    sealed_centroids: Vec<&'a [f32]>,
}

#[derive(Deserialize)]
struct Found {
    members: Vec<usize>,
    centrality: Vec<f32>,
    representatives: Vec<usize>,
    terms: Vec<String>,
    fallback_title: Option<String>,
    centroid: Vec<f32>,
}

#[derive(Deserialize)]
struct Output {
    episodes: Vec<Found>,
    display_order: Vec<usize>,
}

fn validate(output: &Output, rows: &[PassageInput], sealed: usize, min_entries: i32) -> Result<()> {
    let mut used = HashSet::new();
    for found in &output.episodes {
        let traces: HashSet<_> = found
            .members
            .iter()
            .filter_map(|&i| rows.get(i))
            .map(|r| r.trace_id)
            .collect();
        let members: HashSet<_> = found.members.iter().copied().collect();
        let representative_traces: HashSet<_> = found
            .representatives
            .iter()
            .filter_map(|&i| rows.get(i))
            .map(|r| r.trace_id)
            .collect();
        ensure!(
            !found.members.is_empty()
                && found
                    .members
                    .iter()
                    .all(|&i| i < rows.len() && used.insert(i))
                && traces.len() >= min_entries.max(3) as usize
                && found.centrality.len() == found.members.len()
                && found
                    .centrality
                    .iter()
                    .all(|c| c.is_finite() && (-1.0..=1.0).contains(c))
                && (1..=4).contains(&found.representatives.len())
                && found.representatives.iter().all(|i| members.contains(i))
                && representative_traces.len() == found.representatives.len()
                && found.centroid.len() == DIMENSIONS
                && found.centroid.iter().all(|x| x.is_finite())
                && found.terms.len() <= 6
                && found.terms.iter().all(|t| t.chars().count() <= 64)
                && found.fallback_title.as_ref().is_none_or(|label| {
                    (1..=100).contains(&label.trim().chars().count())
                        && label.chars().all(|c| !c.is_control())
                }),
            "invalid writing atlas episode"
        );
    }
    let mut order: Vec<_> = output.display_order.clone();
    order.sort_unstable();
    ensure!(
        order.iter().copied().eq(0..sealed + output.episodes.len()),
        "invalid writing atlas episode display order"
    );
    Ok(())
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Hash)]
struct PassageRef {
    trace_id: Uuid,
    ordinal: i32,
}

#[derive(Serialize)]
struct Member {
    trace_id: Uuid,
    ordinal: i32,
    day: NaiveDate,
    centrality: f32,
}

struct NewEpisode {
    started_on: NaiveDate,
    ended_on: NaiveDate,
    sealed: bool,
    trace_ids: Vec<Uuid>,
    members: Vec<Member>,
    representatives: Vec<PassageRef>,
    terms: Vec<String>,
    fallback_title: Option<String>,
    centroid: Vec<f32>,
}

/// Computes every due user's episodes; returns how many users were saved.
pub(super) async fn run_pending(
    conn: &mut PgConnection,
    opts: &Options,
    compute: &mut Option<ComputeWorker>,
    deadline: Instant,
) -> Result<usize> {
    let mut saved = 0;
    for job in due(conn, USERS_PER_RUN)? {
        if Instant::now() >= deadline {
            break;
        }
        match run_one(conn, opts, compute, deadline, &job).await {
            Ok(true) => saved += 1,
            Ok(false) => {}
            Err(error) => {
                // One user's failure never blocks the others; it is retried next run.
                eprintln!("writing atlas episodes: user failed: {error:#}");
                compute.take();
            }
        }
    }
    Ok(saved)
}

async fn run_one(
    conn: &mut PgConnection,
    opts: &Options,
    compute: &mut Option<ComputeWorker>,
    deadline: Instant,
    job: &Job,
) -> Result<bool> {
    let rate = writing_rate(conn, job.user_id)?;
    if rate.traces < MIN_TRACES {
        return save_too_few(conn, job).map_err(Into::into);
    }
    let scale = scale(rate.per_week);
    let mut previous = job.sealed_before;
    let settings_changed = job.params_version.as_deref() != Some(PARAMS_VERSION)
        || job.time_scale_days != Some(scale.time_scale_days);
    if settings_changed {
        previous = None;
    } else if let Some(day) = previous {
        if job.sealed_fingerprint.as_deref() != Some(&fingerprint(conn, job.user_id, day)?) {
            previous = None;
        }
    }
    let full = previous.is_none();
    let mut rows = open_passages(conn, job.user_id, previous)?;
    for row in &mut rows {
        row.day = written_day(&row.head, row.day);
    }
    rows.sort_by_key(|a| (a.day, a.trace_id, a.ordinal));
    let sealed = if full {
        Vec::new()
    } else {
        sealed_episodes(conn, job.user_id)?
    };
    let output = if rows.is_empty() {
        Output {
            episodes: Vec::new(),
            display_order: (0..sealed.len()).collect(),
        }
    } else {
        let axes = form_axes(conn)?;
        let params = Params {
            time_scale_days: scale.time_scale_days,
            neighbours: NEIGHBOURS,
            resolution: RESOLUTION,
            min_entries: scale.min_entries,
            form_axes: &axes,
            sealed_centroids: sealed.iter().map(|e| e.centroid.as_slice()).collect(),
        };
        let Ok(result) = timeout_at(
            deadline,
            worker(compute, opts)?.call_with("episodes", &rows, Some(&params)),
        )
        .await
        else {
            return Ok(false);
        };
        result?
    };
    validate(&output, &rows, sealed.len(), scale.min_entries)?;
    let last_day = rows.last().map(|r| r.day);
    let spans: Vec<_> = output
        .episodes
        .iter()
        .map(|f| {
            let days = f.members.iter().map(|&i| rows[i].day);
            (days.clone().min().unwrap(), days.max().unwrap())
        })
        .collect();
    let (sealed_flags, before) = match last_day {
        Some(last) => {
            let (flags, before) = seal(
                &spans,
                last,
                scale.time_scale_days,
                previous.map(date_to_day),
            );
            (flags, Some(day_to_date(before)))
        }
        None => (Vec::new(), previous),
    };
    let episodes = output
        .episodes
        .into_iter()
        .zip(spans)
        .zip(sealed_flags)
        .map(|((found, (first, last)), sealed)| {
            let mut trace_ids = Vec::new();
            for &i in &found.members {
                if !trace_ids.contains(&rows[i].trace_id) {
                    trace_ids.push(rows[i].trace_id);
                }
            }
            NewEpisode {
                started_on: day_to_date(first),
                ended_on: day_to_date(last),
                sealed,
                trace_ids,
                members: found
                    .members
                    .iter()
                    .zip(&found.centrality)
                    .map(|(&i, &c)| Member {
                        trace_id: rows[i].trace_id,
                        ordinal: rows[i].ordinal,
                        day: day_to_date(rows[i].day),
                        centrality: c,
                    })
                    .collect(),
                representatives: found
                    .representatives
                    .iter()
                    .map(|&i| PassageRef {
                        trace_id: rows[i].trace_id,
                        ordinal: rows[i].ordinal,
                    })
                    .collect(),
                terms: found.terms,
                fallback_title: found.fallback_title.map(|t| t.trim().to_owned()),
                centroid: found.centroid,
            }
        })
        .collect();
    save(
        conn,
        job,
        full,
        &sealed.iter().map(|e| e.id).collect::<Vec<_>>(),
        episodes,
        &output.display_order,
        scale,
        before,
    )
}

#[derive(QueryableByName)]
struct Revision {
    #[diesel(sql_type = BigInt)]
    revision: i64,
}

/// Locks the state; false when the passages changed since the job was read
/// (a trace was removed or added meanwhile): the result is dropped and redone.
fn lock_current(conn: &mut PgConnection, job: &Job) -> QueryResult<bool> {
    Ok(diesel::sql_query(
        "SELECT s.revision FROM atlas_episode_state s JOIN writing_atlases a ON a.user_id = s.user_id
         WHERE s.user_id = $1 AND a.enrollment_id = $2 FOR UPDATE OF s",
    )
    .bind::<SqlUuid, _>(job.user_id)
    .bind::<SqlUuid, _>(job.enrollment_id)
    .get_result::<Revision>(conn)
    .optional()?
    .is_some_and(|row| row.revision == job.revision))
}

fn save_too_few(conn: &mut PgConnection, job: &Job) -> QueryResult<bool> {
    conn.transaction(|conn| {
        if !lock_current(conn, job)? {
            return Ok(false);
        }
        diesel::sql_query("DELETE FROM atlas_episodes WHERE user_id = $1")
            .bind::<SqlUuid, _>(job.user_id)
            .execute(conn)?;
        diesel::sql_query(
            "UPDATE atlas_episode_state SET status = 'TOO_FEW_TRACES', computed_revision = revision,
                params_version = $2, time_scale_days = NULL, sealed_before = NULL,
                sealed_fingerprint = NULL, computed_at = now()
             WHERE user_id = $1",
        )
        .bind::<SqlUuid, _>(job.user_id)
        .bind::<Text, _>(PARAMS_VERSION)
        .execute(conn)?;
        Ok(true)
    })
}

#[derive(QueryableByName)]
struct Replaced {
    #[diesel(sql_type = SqlUuid)]
    id: Uuid,
    #[diesel(sql_type = Array<SqlUuid>)]
    trace_ids: Vec<Uuid>,
    #[diesel(sql_type = Jsonb)]
    representatives: serde_json::Value,
    #[diesel(sql_type = Nullable<Text>)]
    title: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    summary: Option<String>,
    #[diesel(sql_type = Nullable<Timestamptz>)]
    description_retry_after: Option<DateTime<Utc>>,
}

fn jaccard(a: &[Uuid], b: &[Uuid]) -> f64 {
    let a: HashSet<_> = a.iter().collect();
    let b: HashSet<_> = b.iter().collect();
    a.intersection(&b).count() as f64 / a.union(&b).count().max(1) as f64
}

/// For each new episode, the replaced one it continues (same traces for the
/// most part), matched one to one, best overlaps first.
fn continuations(new: &[Vec<Uuid>], old: &[Vec<Uuid>]) -> Vec<Option<usize>> {
    let mut pairs = Vec::new();
    for (i, n) in new.iter().enumerate() {
        for (j, o) in old.iter().enumerate() {
            let score = jaccard(n, o);
            if score >= 0.6 {
                pairs.push((score, i, j));
            }
        }
    }
    pairs.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut out = vec![None; new.len()];
    let mut taken = HashSet::new();
    for (_, i, j) in pairs {
        if out[i].is_none() && taken.insert(j) {
            out[i] = Some(j);
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn save(
    conn: &mut PgConnection,
    job: &Job,
    full: bool,
    kept: &[Uuid],
    episodes: Vec<NewEpisode>,
    display_order: &[usize],
    scale: Scale,
    sealed_before: Option<NaiveDate>,
) -> anyhow::Result<bool> {
    conn.transaction(|conn| {
        if !lock_current(conn, job)? {
            return Ok(false);
        }
        let replaced: Vec<Replaced> = diesel::sql_query(
            "DELETE FROM atlas_episodes WHERE user_id = $1 AND ($2 OR NOT sealed)
             RETURNING id, trace_ids, representatives, title, summary, description_retry_after",
        )
        .bind::<SqlUuid, _>(job.user_id)
        .bind::<Bool, _>(full)
        .load(conn)?;
        let matches = continuations(
            &episodes.iter().map(|e| e.trace_ids.clone()).collect::<Vec<_>>(),
            &replaced.iter().map(|r| r.trace_ids.clone()).collect::<Vec<_>>(),
        );
        let rank: HashMap<usize, i32> = display_order
            .iter()
            .enumerate()
            .map(|(position, &index)| (index, position as i32))
            .collect();
        for (position, id) in kept.iter().enumerate() {
            diesel::sql_query("UPDATE atlas_episodes SET display_rank = $2 WHERE id = $1")
                .bind::<SqlUuid, _>(id)
                .bind::<Integer, _>(rank[&position])
                .execute(conn)?;
        }
        for (index, (episode, matched)) in episodes.into_iter().zip(matches).enumerate() {
            let representatives = serde_json::to_value(&episode.representatives)?;
            let previous = matched.map(|j| &replaced[j]);
            // Keep a description only while it was written from the same passages.
            let same_evidence = previous.is_some_and(|p| p.representatives == representatives);
            let described = previous.filter(|_| same_evidence);
            diesel::sql_query(
                "INSERT INTO atlas_episodes (id, user_id, params_version, started_on, ended_on, sealed,
                     trace_ids, members, representatives, terms, fallback_title, title, summary,
                     description_retry_after, centroid, display_rank)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)",
            )
            .bind::<SqlUuid, _>(previous.map_or_else(Uuid::new_v4, |p| p.id))
            .bind::<SqlUuid, _>(job.user_id)
            .bind::<Text, _>(PARAMS_VERSION)
            .bind::<Date, _>(episode.started_on)
            .bind::<Date, _>(episode.ended_on)
            .bind::<Bool, _>(episode.sealed)
            .bind::<Array<SqlUuid>, _>(&episode.trace_ids)
            .bind::<Jsonb, _>(serde_json::to_value(&episode.members)?)
            .bind::<Jsonb, _>(representatives)
            .bind::<Array<Text>, _>(&episode.terms)
            .bind::<Nullable<Text>, _>(&episode.fallback_title)
            .bind::<Nullable<Text>, _>(described.and_then(|p| p.title.clone()))
            .bind::<Nullable<Text>, _>(described.and_then(|p| p.summary.clone()))
            .bind::<Nullable<Timestamptz>, _>(described.and_then(|p| p.description_retry_after))
            .bind::<Array<Float4>, _>(&episode.centroid)
            .bind::<Integer, _>(rank[&(kept.len() + index)])
            .execute(conn)?;
        }
        let fingerprint = sealed_before
            .map(|day| fingerprint(conn, job.user_id, day))
            .transpose()?;
        diesel::sql_query(
            "UPDATE atlas_episode_state SET status = 'READY', computed_revision = $2, params_version = $3,
                time_scale_days = $4, sealed_before = $5, sealed_fingerprint = $6, computed_at = now()
             WHERE user_id = $1",
        )
        .bind::<SqlUuid, _>(job.user_id)
        .bind::<BigInt, _>(job.revision)
        .bind::<Text, _>(PARAMS_VERSION)
        .bind::<Integer, _>(scale.time_scale_days)
        .bind::<Nullable<Date>, _>(sealed_before)
        .bind::<Nullable<Text>, _>(fingerprint)
        .execute(conn)?;
        Ok(true)
    })
}

// ---- reads ------------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EpisodesStatus {
    /// Passages are still being computed, or episodes not yet clustered.
    Pending,
    Ready,
    /// Too little writing for episodes: `entries` lists the traces with previews.
    TooFewTraces,
}

#[derive(Serialize)]
pub struct PassageExcerpt {
    pub trace_id: Uuid,
    pub ordinal: i32,
    pub excerpt: String,
}

#[derive(Serialize)]
pub struct EpisodeSummary {
    pub id: Uuid,
    pub started_on: NaiveDate,
    pub ended_on: NaiveDate,
    pub sealed: bool,
    pub title: Option<String>,
    pub summary: Option<String>,
    pub fallback_title: Option<String>,
    pub terms: Vec<String>,
    pub trace_count: usize,
    pub passage_count: usize,
    pub preview: Option<PassageExcerpt>,
}

#[derive(Serialize)]
pub struct EntryPreview {
    pub trace_id: Uuid,
    pub title: Option<String>,
    pub finalized_at: NaiveDateTime,
    pub preview: String,
}

#[derive(Serialize)]
pub struct EpisodesResponse {
    pub status: EpisodesStatus,
    pub computed_at: Option<DateTime<Utc>>,
    pub time_scale_days: Option<i32>,
    pub episodes: Vec<EpisodeSummary>,
    pub entries: Vec<EntryPreview>,
}

#[derive(Serialize)]
pub struct EpisodePassage {
    pub ordinal: i32,
    pub centrality: f32,
    pub representative: bool,
    pub excerpt: String,
}

#[derive(Serialize)]
pub struct EpisodeTrace {
    pub trace_id: Uuid,
    pub title: Option<String>,
    pub finalized_at: NaiveDateTime,
    pub passages: Vec<EpisodePassage>,
}

#[derive(Serialize)]
pub struct EpisodeDetail {
    #[serde(flatten)]
    pub episode: EpisodeSummary,
    pub traces: Vec<EpisodeTrace>,
}

#[derive(QueryableByName)]
struct StateRow {
    #[diesel(sql_type = Nullable<Text>)]
    status: Option<String>,
    #[diesel(sql_type = Nullable<Timestamptz>)]
    computed_at: Option<DateTime<Utc>>,
    #[diesel(sql_type = Nullable<Integer>)]
    time_scale_days: Option<i32>,
    #[diesel(sql_type = Nullable<Text>)]
    params_version: Option<String>,
}

#[derive(QueryableByName)]
struct EpisodeRow {
    #[diesel(sql_type = SqlUuid)]
    id: Uuid,
    #[diesel(sql_type = Date)]
    started_on: NaiveDate,
    #[diesel(sql_type = Date)]
    ended_on: NaiveDate,
    #[diesel(sql_type = Bool)]
    sealed: bool,
    #[diesel(sql_type = Nullable<Text>)]
    title: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    summary: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    fallback_title: Option<String>,
    #[diesel(sql_type = Array<Text>)]
    terms: Vec<String>,
    #[diesel(sql_type = Integer)]
    trace_count: i32,
    #[diesel(sql_type = Integer)]
    passage_count: i32,
    #[diesel(sql_type = Jsonb)]
    members: serde_json::Value,
    #[diesel(sql_type = Nullable<SqlUuid>)]
    preview_trace_id: Option<Uuid>,
    #[diesel(sql_type = Nullable<Integer>)]
    preview_ordinal: Option<i32>,
    #[diesel(sql_type = Nullable<Text>)]
    preview: Option<String>,
    #[diesel(sql_type = Jsonb)]
    representatives: serde_json::Value,
}

impl EpisodeRow {
    fn summary(&self) -> EpisodeSummary {
        EpisodeSummary {
            id: self.id,
            started_on: self.started_on,
            ended_on: self.ended_on,
            sealed: self.sealed,
            title: self.title.clone(),
            summary: self.summary.clone(),
            fallback_title: self.fallback_title.clone(),
            terms: self.terms.clone(),
            trace_count: self.trace_count as usize,
            passage_count: self.passage_count as usize,
            preview: match (self.preview_trace_id, self.preview_ordinal, &self.preview) {
                (Some(trace_id), Some(ordinal), Some(excerpt)) => Some(PassageExcerpt {
                    trace_id,
                    ordinal,
                    excerpt: excerpt.trim().to_owned(),
                }),
                _ => None,
            },
        }
    }
}

fn unavailable() -> PpdcError {
    PpdcError::new(404, ErrorType::ApiError, "Writing atlas unavailable".into())
}

fn state(conn: &mut PgConnection, user_id: Uuid) -> Result<Option<StateRow>, PpdcError> {
    // The outer row exists exactly when the caller has an eligible Atlas.
    #[derive(QueryableByName)]
    struct Outer {
        #[diesel(embed)]
        state: StateRow,
    }
    let row = diesel::sql_query(
        "SELECT s.status, s.computed_at, s.time_scale_days, s.params_version
         FROM writing_atlases a LEFT JOIN atlas_episode_state s ON s.user_id = a.user_id
         WHERE a.user_id = $1 AND atlas_local_user_eligible(a.user_id)",
    )
    .bind::<SqlUuid, _>(user_id)
    .get_result::<Outer>(conn)
    .optional()?;
    Ok(row.map(|r| r.state))
}

const EPISODE_COLUMNS: &str = "e.id, e.started_on, e.ended_on, e.sealed, e.title, e.summary,
    e.fallback_title, e.terms, cardinality(e.trace_ids) AS trace_count,
    jsonb_array_length(e.members) AS passage_count, e.members, e.representatives,
    r.trace_id AS preview_trace_id, r.ordinal AS preview_ordinal,
    substring(t.content from p.char_start + 1 for least($3, p.char_end - p.char_start)) AS preview";

const EPISODE_JOINS: &str = "LEFT JOIN LATERAL (
        SELECT (x->>'trace_id')::uuid AS trace_id, (x->>'ordinal')::int4 AS ordinal
        FROM jsonb_array_elements(e.representatives) WITH ORDINALITY AS r(x, n) ORDER BY n LIMIT 1
    ) r ON true
    LEFT JOIN trace_passages p ON p.trace_id = r.trace_id AND p.ordinal = r.ordinal
    LEFT JOIN writing_atlas_eligible_traces t ON t.id = p.trace_id";

pub fn list(conn: &mut PgConnection, user_id: Uuid) -> Result<EpisodesResponse, PpdcError> {
    let state = state(conn, user_id)?.ok_or_else(unavailable)?;
    let status = match state.status.as_deref() {
        _ if state.params_version.as_deref() != Some(PARAMS_VERSION) => EpisodesStatus::Pending,
        Some("READY") => EpisodesStatus::Ready,
        Some("TOO_FEW_TRACES") => EpisodesStatus::TooFewTraces,
        _ => EpisodesStatus::Pending,
    };
    let episodes = if matches!(status, EpisodesStatus::Ready) {
        diesel::sql_query(format!(
            "SELECT {EPISODE_COLUMNS} FROM atlas_episodes e {EPISODE_JOINS}
             WHERE e.user_id = $1 AND e.params_version = $2 ORDER BY e.display_rank, e.id"
        ))
        .bind::<SqlUuid, _>(user_id)
        .bind::<Text, _>(PARAMS_VERSION)
        .bind::<Integer, _>(PREVIEW_CHARS)
        .load::<EpisodeRow>(conn)?
        .iter()
        .map(EpisodeRow::summary)
        .collect()
    } else {
        Vec::new()
    };
    let entries = if matches!(status, EpisodesStatus::TooFewTraces) {
        entry_previews(conn, user_id)?
    } else {
        Vec::new()
    };
    Ok(EpisodesResponse {
        status,
        computed_at: state.computed_at,
        time_scale_days: state.time_scale_days,
        episodes,
        entries,
    })
}

#[derive(QueryableByName)]
struct EntryRow {
    #[diesel(sql_type = SqlUuid)]
    id: Uuid,
    #[diesel(sql_type = Nullable<Text>)]
    title: Option<String>,
    #[diesel(sql_type = Timestamp)]
    finalized_at: NaiveDateTime,
    #[diesel(sql_type = Text)]
    preview: String,
}

fn entry_previews(conn: &mut PgConnection, user_id: Uuid) -> QueryResult<Vec<EntryPreview>> {
    Ok(diesel::sql_query(
        "SELECT id, NULLIF(btrim(title), '') AS title, finalized_at, left(btrim(content), $2) AS preview
         FROM writing_atlas_eligible_traces WHERE user_id = $1
         ORDER BY finalized_at, id LIMIT $3",
    )
    .bind::<SqlUuid, _>(user_id)
    .bind::<Integer, _>(PREVIEW_CHARS)
    .bind::<BigInt, _>(MIN_TRACES)
    .load::<EntryRow>(conn)?
    .into_iter()
    .map(|row| EntryPreview {
        trace_id: row.id,
        title: row.title,
        finalized_at: row.finalized_at,
        preview: row.preview,
    })
    .collect())
}

#[derive(QueryableByName)]
struct MemberRow {
    #[diesel(sql_type = SqlUuid)]
    trace_id: Uuid,
    #[diesel(sql_type = Integer)]
    ordinal: i32,
    #[diesel(sql_type = Nullable<Text>)]
    title: Option<String>,
    #[diesel(sql_type = Timestamp)]
    finalized_at: NaiveDateTime,
    #[diesel(sql_type = Text)]
    excerpt: String,
}

pub fn detail(
    conn: &mut PgConnection,
    user_id: Uuid,
    id: Uuid,
) -> Result<EpisodeDetail, PpdcError> {
    state(conn, user_id)?.ok_or_else(unavailable)?;
    let row = diesel::sql_query(format!(
        "SELECT {EPISODE_COLUMNS} FROM atlas_episodes e {EPISODE_JOINS}
         WHERE e.user_id = $1 AND e.params_version = $2 AND e.id = $4"
    ))
    .bind::<SqlUuid, _>(user_id)
    .bind::<Text, _>(PARAMS_VERSION)
    .bind::<Integer, _>(PREVIEW_CHARS)
    .bind::<SqlUuid, _>(id)
    .get_result::<EpisodeRow>(conn)
    .optional()?
    .ok_or_else(|| PpdcError::new(404, ErrorType::ApiError, "Episode not found".into()))?;
    #[derive(Deserialize)]
    struct StoredMember {
        trace_id: Uuid,
        ordinal: i32,
        centrality: f32,
    }
    let members: Vec<StoredMember> = serde_json::from_value(row.members.clone())?;
    let representatives: HashSet<PassageRef> =
        serde_json::from_value::<Vec<PassageRef>>(row.representatives.clone())?
            .into_iter()
            .collect();
    let centrality: HashMap<(Uuid, i32), f32> = members
        .iter()
        .map(|m| ((m.trace_id, m.ordinal), m.centrality))
        .collect();
    let texts = diesel::sql_query(
        "SELECT p.trace_id, p.ordinal::int4 AS ordinal, NULLIF(btrim(t.title), '') AS title, t.finalized_at,
                substring(t.content from p.char_start + 1 for least($4, p.char_end - p.char_start)) AS excerpt
         FROM unnest($2::uuid[], $3::int4[]) AS m(trace_id, ordinal)
         JOIN trace_passages p ON p.trace_id = m.trace_id AND p.ordinal = m.ordinal
         JOIN writing_atlas_eligible_traces t ON t.id = p.trace_id
         WHERE t.user_id = $1
         ORDER BY t.finalized_at, t.id, p.ordinal",
    )
    .bind::<SqlUuid, _>(user_id)
    .bind::<Array<SqlUuid>, _>(members.iter().map(|m| m.trace_id).collect::<Vec<_>>())
    .bind::<Array<Integer>, _>(members.iter().map(|m| m.ordinal).collect::<Vec<_>>())
    .bind::<Integer, _>(EXCERPT_CHARS)
    .load::<MemberRow>(conn)?;
    let mut traces: Vec<EpisodeTrace> = Vec::new();
    for text in texts {
        let passage = EpisodePassage {
            ordinal: text.ordinal,
            centrality: centrality[&(text.trace_id, text.ordinal)],
            representative: representatives.contains(&PassageRef {
                trace_id: text.trace_id,
                ordinal: text.ordinal,
            }),
            excerpt: text.excerpt.trim().to_owned(),
        };
        if traces
            .last()
            .is_none_or(|last| last.trace_id != text.trace_id)
        {
            traces.push(EpisodeTrace {
                trace_id: text.trace_id,
                title: text.title,
                finalized_at: text.finalized_at,
                passages: Vec::new(),
            });
        }
        // A chunk can hold only the title (cut at the blank line after it): no excerpt.
        if !passage.excerpt.is_empty() {
            traces.last_mut().unwrap().passages.push(passage);
        }
    }
    Ok(EpisodeDetail {
        episode: row.summary(),
        traces,
    })
}

// ---- descriptions -----------------------------------------------------------------------

#[derive(QueryableByName)]
pub(super) struct PendingDescription {
    #[diesel(sql_type = SqlUuid)]
    pub user_id: Uuid,
    #[diesel(sql_type = SqlUuid)]
    pub id: Uuid,
    #[diesel(sql_type = Date)]
    pub started_on: NaiveDate,
    #[diesel(sql_type = Date)]
    pub ended_on: NaiveDate,
    #[diesel(sql_type = Array<Text>)]
    pub terms: Vec<String>,
    #[diesel(sql_type = Jsonb)]
    pub representatives: serde_json::Value,
}

const AI_CONSENT: &str = "u.ai_features_enabled AND u.ai_features_enabled_by_admin
    AND u.principal_type = 'HUMAN' AND u.is_platform_user";

/// Episodes without a generated description, for accounts with AI agreement.
pub(super) fn pending_descriptions(
    conn: &mut PgConnection,
    user_id: Option<Uuid>,
    limit: i64,
) -> QueryResult<Vec<PendingDescription>> {
    diesel::sql_query(format!(
        "SELECT e.user_id, e.id, e.started_on, e.ended_on, e.terms, e.representatives
         FROM atlas_episodes e JOIN users u ON u.id = e.user_id
         WHERE e.title IS NULL AND {AI_CONSENT} AND e.params_version = $3
           AND ($1::uuid IS NULL OR e.user_id = $1)
           AND coalesce(e.description_retry_after, '-infinity') <= now()
         ORDER BY e.user_id, e.sealed DESC, e.started_on, e.id
         LIMIT $2"
    ))
    .bind::<Nullable<SqlUuid>, _>(user_id)
    .bind::<BigInt, _>(limit)
    .bind::<Text, _>(PARAMS_VERSION)
    .load(conn)
}

#[derive(QueryableByName, Serialize)]
pub(super) struct DescriptionExcerpt {
    #[diesel(sql_type = Text)]
    pub title: String,
    #[diesel(sql_type = Text)]
    pub excerpt: String,
}

/// Representative passages, re-read just before egress: owner-scoped, eligible
/// traces only, and only while the account still has AI agreement.
pub(super) fn description_excerpts(
    conn: &mut PgConnection,
    user_id: Uuid,
    refs: &serde_json::Value,
) -> Result<Vec<DescriptionExcerpt>> {
    let refs: Vec<PassageRef> = serde_json::from_value(refs.clone())?;
    Ok(diesel::sql_query(format!(
        "SELECT left(coalesce(t.title, ''), 256) AS title,
                substring(t.content from p.char_start + 1 for least($4, p.char_end - p.char_start)) AS excerpt
         FROM unnest($2::uuid[], $3::int4[]) WITH ORDINALITY AS r(trace_id, ordinal, n)
         JOIN trace_passages p ON p.trace_id = r.trace_id AND p.ordinal = r.ordinal
         JOIN writing_atlas_eligible_traces t ON t.id = p.trace_id
         JOIN users u ON u.id = t.user_id
         WHERE t.user_id = $1 AND {AI_CONSENT}
         ORDER BY t.finalized_at, r.n"
    ))
    .bind::<SqlUuid, _>(user_id)
    .bind::<Array<SqlUuid>, _>(refs.iter().map(|r| r.trace_id).collect::<Vec<_>>())
    .bind::<Array<Integer>, _>(refs.iter().map(|r| r.ordinal).collect::<Vec<_>>())
    .bind::<Integer, _>(EXCERPT_CHARS)
    .load(conn)?)
}

/// Saves a description only for the evidence it was written from, and only
/// while the account still has AI agreement.
pub(super) fn save_description(
    conn: &mut PgConnection,
    job: &PendingDescription,
    title: &str,
    summary: &str,
) -> QueryResult<bool> {
    diesel::sql_query(format!(
        "UPDATE atlas_episodes e SET title = $3, summary = $4, description_retry_after = NULL
         FROM users u WHERE u.id = e.user_id AND e.id = $1 AND e.user_id = $2
           AND e.representatives = $5 AND e.title IS NULL AND {AI_CONSENT}"
    ))
    .bind::<SqlUuid, _>(job.id)
    .bind::<SqlUuid, _>(job.user_id)
    .bind::<Text, _>(title)
    .bind::<Text, _>(summary)
    .bind::<Jsonb, _>(&job.representatives)
    .execute(conn)
    .map(|n| n > 0)
}

pub(super) fn defer_descriptions(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<usize> {
    diesel::sql_query(
        "UPDATE atlas_episodes SET description_retry_after = now() + interval '24 hours'
         WHERE id = ANY($1) AND title IS NULL",
    )
    .bind::<Array<SqlUuid>, _>(ids)
    .execute(conn)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_writing_gets_a_longer_window_and_smaller_episodes() {
        assert_eq!(
            scale(15.0),
            Scale {
                time_scale_days: 28,
                min_entries: 8
            }
        );
        assert_eq!(
            scale(30.0),
            Scale {
                time_scale_days: 28,
                min_entries: 8
            }
        );
        assert_eq!(
            scale(7.5),
            Scale {
                time_scale_days: 28,
                min_entries: 4
            }
        );
        assert_eq!(
            scale(3.75),
            Scale {
                time_scale_days: 42,
                min_entries: 3
            }
        );
        assert_eq!(
            scale(1.0),
            Scale {
                time_scale_days: 42,
                min_entries: 3
            }
        );
    }

    #[test]
    fn only_episodes_out_of_reach_of_new_writing_are_sealed() {
        // T = 28: a passage after day 200 cannot link before day 200 - 84 = 116.
        let (sealed, before) = seal(&[(10, 60), (100, 115), (90, 150)], 200, 28, None);
        assert_eq!(sealed, [true, true, false]);
        // An open episode starting at 90 keeps its passages in the open window.
        assert_eq!(before, 90);
        let (sealed, before) = seal(&[(10, 60)], 200, 28, None);
        assert_eq!((sealed, before), (vec![true], 116));
        // The settled boundary never moves back.
        assert_eq!(seal(&[], 150, 28, Some(100)).1, 100);
    }

    #[test]
    fn continued_episodes_keep_their_identity_one_to_one() {
        let t: Vec<_> = (0..6).map(|_| Uuid::new_v4()).collect();
        let new = vec![t[0..4].to_vec(), t[0..3].to_vec(), t[4..6].to_vec()];
        let old = vec![t[0..3].to_vec(), vec![t[5]]];
        // The second new episode matches the first old one exactly and wins it.
        assert_eq!(continuations(&new, &old), [None, Some(0), None]);
    }

    #[test]
    fn an_explicit_earlier_date_at_the_top_is_the_written_day() {
        let finalized = date_to_day(NaiveDate::from_ymd_opt(2026, 3, 20).unwrap());
        let day = |y, m, d| date_to_day(NaiveDate::from_ymd_opt(y, m, d).unwrap());
        assert_eq!(
            written_day("Mardi 3 mars 2026 Il pleut", finalized),
            day(2026, 3, 3)
        );
        assert_eq!(
            written_day("Notes 1er Février 2026", finalized),
            day(2026, 2, 1)
        );
        assert_eq!(
            written_day("Notes, March 5th, 2026", finalized),
            day(2026, 3, 5)
        );
        assert_eq!(
            written_day("Recap 2026-03-10 and 2026-03-12", finalized),
            day(2026, 3, 10)
        );
        // Later, the same day, too old or invalid: keep the finalized day.
        assert_eq!(written_day("Plan for 2026-04-02", finalized), finalized);
        assert_eq!(written_day("20 mars 2026", finalized), finalized);
        assert_eq!(written_day("1 janvier 2025", finalized), finalized);
        assert_eq!(written_day("31 février 2026", finalized), finalized);
        assert_eq!(written_day("Rien", finalized), finalized);
    }

    #[test]
    fn days_round_trip() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 6).unwrap();
        assert_eq!(day_to_date(date_to_day(d)), d);
    }
}

#[cfg(test)]
#[path = "episodes_tests.rs"]
mod db_tests;
