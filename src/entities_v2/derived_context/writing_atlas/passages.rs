//! Text index: every chunk ("passage") of a finalized trace, embedded with the
//! trace vector by the `embed_passages` worker operation.
//!
//! The trace vector keeps its recipe (token-weighted mean of at most 8 chunks),
//! so saving passages never changes an existing Atlas. Traces embedded before
//! passages existed are backfilled at low priority: their stored vector is kept
//! and only compared with the recomputed one, to detect drift.

use anyhow::{ensure, Result};
use diesel::prelude::*;
use diesel::sql_types::{Array, BigInt, Float4, Integer, Text, Uuid as SqlUuid};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    model::{DIMENSIONS, MODEL_REVISION},
    persist::{Job, TraceInput},
};

/// Longest text whose passages are kept (characters): the whole text of nearly
/// every trace. Longer traces keep the passages of this prefix (their vector
/// still follows atlas_embedding_body). Bounded so that one trace, passages
/// and vector together (about 19 chunks), embeds well within the call timeout
/// on the worker's 0.5 vCPU.
pub(super) const MAX_PASSAGE_SOURCE_CHARS: i32 = 20_000;
/// Characters sent in one `embed_passages` call (at least one trace).
const BATCH_CHARS: usize = 24_000;
const MAX_PASSAGES_PER_TRACE: usize = 128;

#[derive(Serialize)]
pub(super) struct PassageRow<'a> {
    pub title: &'a str,
    pub content: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub full_content: Option<&'a str>,
}

impl<'a> From<&'a TraceInput> for PassageRow<'a> {
    fn from(trace: &'a TraceInput) -> Self {
        Self {
            title: &trace.title,
            content: &trace.content,
            full_content: trace.full_content.as_deref(),
        }
    }
}

#[derive(Deserialize)]
pub(super) struct EmbeddedTrace {
    pub vector: Vec<f32>,
    pub passages: Vec<EmbeddedPassage>,
}

#[derive(Deserialize)]
pub(super) struct EmbeddedPassage {
    pub start: i32,
    pub end: i32,
    pub tokens: i32,
    pub vector: Vec<f32>,
}

fn is_vector(v: &[f32]) -> bool {
    v.len() == DIMENSIONS && v.iter().all(|x| x.is_finite())
}

impl TraceInput {
    /// Characters of the text whose passages are computed.
    pub(super) fn source_chars(&self) -> i64 {
        self.full_content
            .as_deref()
            .unwrap_or(&self.content)
            .chars()
            .count() as i64
    }
}

/// Shape and ranges of a worker result, given the length of each text sent.
pub(super) fn ensure_embedded(results: &[EmbeddedTrace], lengths: &[i64]) -> Result<()> {
    ensure!(
        results.len() == lengths.len(),
        "unexpected writing atlas passage count"
    );
    for (result, &length) in results.iter().zip(lengths) {
        ensure!(
            is_vector(&result.vector)
                && (1..=MAX_PASSAGES_PER_TRACE).contains(&result.passages.len())
                && result.passages.iter().all(|p| {
                    is_vector(&p.vector)
                        && p.tokens > 0
                        && 0 <= p.start
                        && p.start <= p.end
                        && i64::from(p.end) <= length
                })
                && result
                    .passages
                    .windows(2)
                    .all(|pair| pair[0].start <= pair[1].start),
            "unexpected writing atlas passage shape"
        );
    }
    Ok(())
}

/// How many of the first items fit one call (always at least one).
pub(super) fn budget_count<T>(items: &[T], trace: impl Fn(&T) -> &TraceInput) -> usize {
    let mut total = 0;
    items
        .iter()
        .position(|item| {
            let t = trace(item);
            total += t.full_content.as_deref().unwrap_or(&t.content).len();
            total > BATCH_CHARS
        })
        .unwrap_or(items.len())
        .max(1)
        .min(items.len())
}

pub(super) fn within_budget(mut traces: Vec<TraceInput>) -> Vec<TraceInput> {
    traces.truncate(budget_count(&traces, |t| t));
    traces
}

/// Saves one trace's passages next to its current vector. Inside the caller's
/// transaction, after the vector; a missing or outdated vector saves nothing.
pub(super) fn insert(
    conn: &mut PgConnection,
    trace_id: Uuid,
    passages: Vec<EmbeddedPassage>,
) -> QueryResult<usize> {
    let mut saved = 0;
    for (ordinal, p) in passages.into_iter().enumerate() {
        saved += diesel::sql_query(
            "INSERT INTO trace_passages (trace_id, ordinal, user_id, char_start, char_end, token_count, embedding)
             SELECT e.trace_id, $2, e.user_id, $3, $4, $5, $6 FROM trace_embeddings e
             WHERE e.trace_id = $1 AND e.model_revision = $7
             ON CONFLICT (trace_id, ordinal) DO NOTHING",
        )
        .bind::<SqlUuid, _>(trace_id)
        .bind::<diesel::sql_types::SmallInt, _>(ordinal as i16)
        .bind::<Integer, _>(p.start)
        .bind::<Integer, _>(p.end)
        .bind::<Integer, _>(p.tokens)
        .bind::<Array<Float4>, _>(p.vector)
        .bind::<Text, _>(MODEL_REVISION)
        .execute(conn)?;
    }
    Ok(saved)
}

/// Next user with current trace vectors but no passages, after every missing
/// vector: shares the embedding rotation and back-off columns.
pub(super) fn next_backfill_job(conn: &mut PgConnection) -> QueryResult<Option<Job>> {
    diesel::sql_query(
        "WITH next AS (
            SELECT a.user_id FROM writing_atlases a
            WHERE atlas_local_user_eligible(a.user_id)
                AND (a.embedding_retry_after IS NULL OR a.embedding_retry_after <= statement_timestamp())
                AND EXISTS (
                    SELECT 1 FROM trace_embeddings e JOIN writing_atlas_eligible_traces t ON t.id = e.trace_id
                    WHERE e.user_id = a.user_id AND e.model_revision = $1
                      AND NOT EXISTS (SELECT 1 FROM trace_passages p WHERE p.trace_id = e.trace_id)
                )
            ORDER BY a.last_embedding_scan_at ASC NULLS FIRST, a.user_id
            LIMIT 1 FOR UPDATE OF a SKIP LOCKED
         )
         UPDATE writing_atlases a SET last_embedding_scan_at = statement_timestamp()
         FROM next WHERE a.user_id = next.user_id
         RETURNING a.user_id, a.enrollment_id, a.revision",
    )
    .bind::<Text, _>(MODEL_REVISION)
    .get_result(conn)
    .optional()
}

#[derive(QueryableByName)]
pub(super) struct BackfillInput {
    #[diesel(embed)]
    pub trace: TraceInput,
    #[diesel(sql_type = Array<Float4>)]
    pub embedding: Vec<f32>,
}

/// Same text as the finalized path (`persist::missing`) for traces whose
/// current vector lacks passages, with the stored vector for the drift check.
pub(super) fn backfill_inputs(
    conn: &mut PgConnection,
    job: &Job,
    limit: i64,
) -> QueryResult<Vec<BackfillInput>> {
    diesel::sql_query(
        "SELECT t.id, t.version_integer, left(coalesce(t.title, ''), 512) AS title,
            atlas_embedding_body(t.content) AS content,
            CASE WHEN char_length(t.content) > 20000 THEN left(t.content, $5) END AS full_content,
            e.embedding
         FROM writing_atlas_eligible_traces t JOIN writing_atlases a ON a.user_id = t.user_id
         JOIN trace_embeddings e ON e.trace_id = t.id
         WHERE t.user_id = $1 AND a.enrollment_id = $2 AND e.model_revision = $3
           AND NOT EXISTS (SELECT 1 FROM trace_passages p WHERE p.trace_id = t.id)
         ORDER BY t.finalized_at DESC, t.id DESC LIMIT $4",
    )
    .bind::<SqlUuid, _>(job.user_id)
    .bind::<SqlUuid, _>(job.enrollment_id)
    .bind::<Text, _>(MODEL_REVISION)
    .bind::<BigInt, _>(limit)
    .bind::<Integer, _>(MAX_PASSAGE_SOURCE_CHARS)
    .load(conn)
}

pub(super) struct BackfillOutcome {
    pub traces: usize,
    /// Traces whose recomputed vector differs from the stored one (cosine < 0.9999).
    pub drifted: usize,
}

pub(super) fn cosine(a: &[f32], b: &[f32]) -> f64 {
    let dot: f64 = a
        .iter()
        .zip(b)
        .map(|(x, y)| f64::from(*x) * f64::from(*y))
        .sum();
    let na: f64 = a.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
    let nb: f64 = b.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
    dot / (na * nb)
}

/// Saves backfilled passages. The stored trace vector is never replaced here.
pub(super) fn save_backfill(
    conn: &mut PgConnection,
    job: &Job,
    inputs: &[BackfillInput],
    results: Vec<EmbeddedTrace>,
) -> QueryResult<BackfillOutcome> {
    conn.transaction(|conn| {
        let ids: Vec<_> = inputs.iter().map(|input| input.trace.id).collect();
        // Serialize with edits, deletions and journal encryption, as for vectors.
        diesel::sql_query("SELECT id FROM traces WHERE id = ANY($1) ORDER BY id FOR SHARE")
            .bind::<Array<SqlUuid>, _>(&ids)
            .execute(conn)?;
        let enrolled = diesel::sql_query(
            "SELECT 1 FROM writing_atlases WHERE user_id = $1 AND enrollment_id = $2 FOR SHARE",
        )
        .bind::<SqlUuid, _>(job.user_id)
        .bind::<SqlUuid, _>(job.enrollment_id)
        .execute(conn)?;
        let mut outcome = BackfillOutcome {
            traces: 0,
            drifted: 0,
        };
        if enrolled == 0 {
            return Ok(outcome);
        }
        for (input, result) in inputs.iter().zip(results) {
            let still_eligible = diesel::sql_query(
                "SELECT 1 FROM writing_atlas_eligible_traces t JOIN trace_embeddings e ON e.trace_id = t.id
                 WHERE t.id = $1 AND t.user_id = $2 AND e.model_revision = $3",
            )
            .bind::<SqlUuid, _>(input.trace.id)
            .bind::<SqlUuid, _>(job.user_id)
            .bind::<Text, _>(MODEL_REVISION)
            .execute(conn)?;
            if still_eligible == 0 {
                continue;
            }
            if cosine(&input.embedding, &result.vector) < 0.9999 {
                outcome.drifted += 1;
            }
            if insert(conn, input.trace.id, result.passages)? > 0 {
                outcome.traces += 1;
            }
        }
        Ok(outcome)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trace(chars: usize, full: Option<usize>) -> TraceInput {
        TraceInput {
            id: Uuid::new_v4(),
            version_integer: 1,
            title: String::new(),
            content: "a".repeat(chars),
            full_content: full.map(|n| "b".repeat(n)),
        }
    }

    fn passage(start: i32, end: i32) -> EmbeddedPassage {
        EmbeddedPassage {
            start,
            end,
            tokens: 3,
            vector: vec![0.1; DIMENSIONS],
        }
    }

    #[test]
    fn a_batch_stops_at_the_character_budget_but_keeps_one_trace() {
        let traces = vec![trace(30_000, None), trace(30_000, None), trace(10, None)];
        assert_eq!(within_budget(traces).len(), 1);
        assert_eq!(within_budget(vec![trace(10, Some(70_000))]).len(), 1);
        let small = (0..8).map(|_| trace(1_000, None)).collect();
        assert_eq!(within_budget(small).len(), 8);
    }

    #[test]
    fn passages_must_stay_inside_the_text_that_was_sent() {
        let traces = [trace(100, None), trace(100, Some(500))];
        let ok = |p: Vec<EmbeddedPassage>| EmbeddedTrace {
            vector: vec![0.1; DIMENSIONS],
            passages: p,
        };
        let lengths: Vec<_> = traces.iter().map(TraceInput::source_chars).collect();
        assert_eq!(lengths, [100, 500]);
        assert!(ensure_embedded(
            &[
                ok(vec![passage(0, 60), passage(60, 100)]),
                ok(vec![passage(0, 500)])
            ],
            &lengths
        )
        .is_ok());
        assert!(ensure_embedded(
            &[ok(vec![passage(0, 101)]), ok(vec![passage(0, 1)])],
            &lengths
        )
        .is_err());
        assert!(ensure_embedded(
            &[ok(vec![passage(50, 40)]), ok(vec![passage(0, 1)])],
            &lengths
        )
        .is_err());
        assert!(ensure_embedded(&[ok(vec![]), ok(vec![passage(0, 1)])], &lengths).is_err());
        assert!(ensure_embedded(&[ok(vec![passage(0, 1)])], &lengths).is_err());
    }
}
