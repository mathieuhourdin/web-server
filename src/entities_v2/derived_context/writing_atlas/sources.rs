//! State transitions of `atlas_embedding_sources` (drafts and thread summaries).
//!
//! DB triggers own the request side: they upsert the desired input on every
//! committed save or accepted summary and delete the row on invalidation. This
//! module owns the worker side: claim, load, save, fail. Every function takes an
//! explicit `now` so the scheduling rules are testable without sleeping.

use chrono::{DateTime, Utc};
use diesel::prelude::*;
use diesel::sql_types::{
    Array, Bool, Float4, Integer, Nullable, Text, Timestamptz, Uuid as SqlUuid,
};
use serde::Serialize;
use uuid::Uuid;

use super::model::MODEL_REVISION;

/// Bounded number of failed attempts on one input before it waits for a new one.
pub(super) const MAX_ATTEMPTS: i32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Draft,
    Thread,
}

#[derive(QueryableByName, Debug)]
pub(super) struct Claim {
    #[diesel(sql_type = SqlUuid)]
    pub id: Uuid,
    #[diesel(sql_type = SqlUuid)]
    pub claim_id: Uuid,
    #[diesel(sql_type = Bool)]
    is_draft: bool,
    /// When the work became due; NULL for lease recovery and model refreshes.
    #[diesel(sql_type = Nullable<Timestamptz>)]
    pub due_at: Option<DateTime<Utc>>,
    /// The previous claim expired without completing.
    #[diesel(sql_type = Bool)]
    pub recovered: bool,
}

impl Claim {
    pub fn kind(&self) -> Kind {
        if self.is_draft {
            Kind::Draft
        } else {
            Kind::Thread
        }
    }
}

/// The exact input read when the attempt started.
#[derive(QueryableByName, Debug)]
pub(super) struct Input {
    #[diesel(sql_type = SqlUuid)]
    pub id: Uuid,
    #[diesel(sql_type = diesel::sql_types::BigInt)]
    pub revision: i64,
    #[diesel(sql_type = Text)]
    pub title: String,
    #[diesel(sql_type = Text)]
    pub body: String,
    #[diesel(sql_type = Text)]
    pub input_hash: String,
    /// The saved vector already represents this input with the current model.
    #[diesel(sql_type = Bool)]
    pub current: bool,
}

/// Wire shape of the existing Python `embed` operation.
#[derive(Serialize)]
pub(super) struct EmbedRow<'a> {
    pub title: &'a str,
    pub content: &'a str,
}

/// Claims due work, first-time drafts first, then due drafts and thread
/// summaries, then expired leases and model refreshes. Clearing `due_at` here
/// means a save during inference re-arms the row at the cooldown boundary.
pub(super) fn claim(
    conn: &mut PgConnection,
    now: DateTime<Utc>,
    limit: i64,
    lease_seconds: i32,
) -> QueryResult<Vec<Claim>> {
    diesel::sql_query(
        "WITH picked AS (
            SELECT s.id, s.due_at, s.claim_id IS NOT NULL AS recovered
            FROM atlas_embedding_sources s
            WHERE atlas_ai_user_eligible(s.user_id) AND (
                (s.claim_id IS NULL AND s.due_at <= $1
                    AND (s.retry_after IS NULL OR s.retry_after <= $1))
                OR (s.claim_id IS NOT NULL AND s.lease_until < $1)
                OR (s.claim_id IS NULL AND s.due_at IS NULL AND s.embedding IS NOT NULL
                    AND s.model_revision <> $3 AND s.attempt_count < $5
                    AND (s.retry_after IS NULL OR s.retry_after <= $1))
            )
            ORDER BY
                CASE WHEN s.claim_id IS NULL AND s.due_at IS NOT NULL THEN
                        CASE WHEN s.draft_trace_id IS NOT NULL AND s.embedding IS NULL THEN 0 ELSE 1 END
                     WHEN s.claim_id IS NOT NULL THEN 2 ELSE 3 END,
                coalesce(s.due_at, s.lease_until, s.embedded_at), s.id
            LIMIT $2
            FOR UPDATE OF s SKIP LOCKED
         )
         UPDATE atlas_embedding_sources s
         SET claim_id = gen_random_uuid(), lease_until = $1 + make_interval(secs => $4),
             last_started_at = $1, due_at = NULL
         FROM picked WHERE s.id = picked.id
         RETURNING s.id, s.claim_id, s.draft_trace_id IS NOT NULL AS is_draft,
             picked.due_at, picked.recovered",
    )
    .bind::<Timestamptz, _>(now)
    .bind::<diesel::sql_types::BigInt, _>(limit)
    .bind::<Text, _>(MODEL_REVISION)
    .bind::<Integer, _>(lease_seconds)
    .bind::<Integer, _>(MAX_ATTEMPTS)
    .load(conn)
}

/// Reads the current canonical input of claimed rows. A row missing from the
/// result is no longer eligible (its row is normally already deleted).
pub(super) fn load(conn: &mut PgConnection, claims: &[Claim]) -> QueryResult<Vec<Input>> {
    let ids: Vec<_> = claims.iter().map(|c| c.id).collect();
    let tokens: Vec<_> = claims.iter().map(|c| c.claim_id).collect();
    diesel::sql_query(
        "SELECT s.id, i.revision, i.title, i.body, i.input_hash,
            coalesce(s.embedded_hash = i.input_hash AND s.model_revision = $3, false) AS current
         FROM unnest($1::uuid[], $2::uuid[]) AS c(id, claim_id)
         JOIN atlas_embedding_sources s ON s.id = c.id AND s.claim_id = c.claim_id
         CROSS JOIN LATERAL (
             SELECT * FROM atlas_draft_embedding_input(s.draft_trace_id) WHERE s.draft_trace_id IS NOT NULL
             UNION ALL
             SELECT * FROM atlas_thread_embedding_input(s.writing_thread_id) WHERE s.writing_thread_id IS NOT NULL
         ) i
         WHERE i.user_id = s.user_id",
    )
    .bind::<Array<SqlUuid>, _>(ids)
    .bind::<Array<SqlUuid>, _>(tokens)
    .bind::<Text, _>(MODEL_REVISION)
    .load(conn)
}

/// Ends a claim without a result (ineligible, or the input is already current).
/// Any request a save made meanwhile stays due.
pub(super) fn release(conn: &mut PgConnection, claim: &Claim) -> QueryResult<bool> {
    diesel::sql_query(
        "UPDATE atlas_embedding_sources SET claim_id = NULL, lease_until = NULL
         WHERE id = $1 AND claim_id = $2",
    )
    .bind::<SqlUuid, _>(claim.id)
    .bind::<SqlUuid, _>(claim.claim_id)
    .execute(conn)
    .map(|n| n > 0)
}

/// Saves the vector of the exact input that was read. Only the rightful claim
/// on a still-existing, still-eligible row can write; nothing is ever inserted,
/// so a result from before an invalidation cannot recreate the row. If the
/// source changed during inference, the newer request stays pending (re-armed at
/// the cooldown boundary if no save has armed it already).
pub(super) fn save(
    conn: &mut PgConnection,
    claim: &Claim,
    input: &Input,
    embedding: Vec<f32>,
    now: DateTime<Utc>,
) -> QueryResult<bool> {
    diesel::sql_query(
        "UPDATE atlas_embedding_sources s
         SET embedding = $3, embedded_hash = $4, embedded_revision = $5, model_revision = $6,
             embedded_at = $7, claim_id = NULL, lease_until = NULL, attempt_count = 0, retry_after = NULL,
             due_at = CASE
                 WHEN s.requested_hash = $4 THEN NULL
                 WHEN s.due_at IS NOT NULL THEN s.due_at
                 WHEN s.draft_trace_id IS NOT NULL
                     THEN greatest($7, s.last_started_at + atlas_draft_embedding_cooldown())
                 ELSE $7
             END
         WHERE s.id = $1 AND s.claim_id = $2 AND atlas_ai_user_eligible(s.user_id)
             AND EXISTS (
                 SELECT 1 FROM atlas_draft_embedding_input(s.draft_trace_id) i
                 WHERE s.draft_trace_id IS NOT NULL AND i.user_id = s.user_id
                 UNION ALL
                 SELECT 1 FROM atlas_thread_embedding_input(s.writing_thread_id) i
                 WHERE s.writing_thread_id IS NOT NULL AND i.user_id = s.user_id
             )",
    )
    .bind::<SqlUuid, _>(claim.id)
    .bind::<SqlUuid, _>(claim.claim_id)
    .bind::<Array<Float4>, _>(embedding)
    .bind::<Text, _>(&input.input_hash)
    .bind::<diesel::sql_types::BigInt, _>(input.revision)
    .bind::<Text, _>(MODEL_REVISION)
    .bind::<Timestamptz, _>(now)
    .execute(conn)
    .map(|n| n > 0)
}

/// Records a failed attempt. The previous vector is kept. A newer pending input
/// stays due; otherwise the same input is retried with backoff (and, for drafts,
/// never sooner than the cooldown) until MAX_ATTEMPTS, then waits for a new input.
pub(super) fn fail(
    conn: &mut PgConnection,
    claim: &Claim,
    now: DateTime<Utc>,
) -> QueryResult<bool> {
    diesel::sql_query(
        "UPDATE atlas_embedding_sources s
         SET claim_id = NULL, lease_until = NULL,
             -- A save during the attempt already reset the counters for its new input.
             attempt_count = CASE WHEN s.due_at IS NOT NULL THEN s.attempt_count
                 ELSE s.attempt_count + 1 END,
             retry_after = CASE WHEN s.due_at IS NOT NULL THEN s.retry_after ELSE greatest(
                 $3 + make_interval(secs => least(3600, 60 * power(2, s.attempt_count))),
                 CASE WHEN s.draft_trace_id IS NOT NULL
                     THEN s.last_started_at + atlas_draft_embedding_cooldown() END
             ) END,
             due_at = CASE
                 WHEN s.due_at IS NOT NULL THEN s.due_at
                 WHEN s.embedding IS NOT NULL AND s.embedded_hash = s.requested_hash THEN NULL
                 WHEN s.attempt_count + 1 < $4 THEN $3
                 ELSE NULL
             END
         WHERE s.id = $1 AND s.claim_id = $2",
    )
    .bind::<SqlUuid, _>(claim.id)
    .bind::<SqlUuid, _>(claim.claim_id)
    .bind::<Timestamptz, _>(now)
    .bind::<Integer, _>(MAX_ATTEMPTS)
    .execute(conn)
    .map(|n| n > 0)
}
