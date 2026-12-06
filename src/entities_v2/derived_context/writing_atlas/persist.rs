use std::collections::HashSet;

use chrono::{DateTime, Utc};
use diesel::prelude::*;
use diesel::sql_types::{
    Array, BigInt, Bool, Float4, Integer, Jsonb, Nullable, Text, Timestamptz, Uuid as SqlUuid,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    affinities::Centroids,
    model::{
        AtlasDescription, AtlasDomain, AtlasResponse, AtlasSnapshot, FINE_GROUPING_REVISION,
        FINE_GROUP_LABEL_REVISION, MAX_CLUSTER_TRACES, MODEL_REVISION,
    },
    passages,
};
use crate::entities_v2::error::{ErrorType, PpdcError};

#[derive(QueryableByName)]
struct IdRow {
    #[diesel(sql_type = SqlUuid)]
    id: Uuid,
}

#[derive(QueryableByName)]
struct SnapshotRow {
    #[diesel(sql_type = Nullable<Timestamptz>)]
    generated_at: Option<DateTime<Utc>>,
    #[diesel(sql_type = Nullable<Jsonb>)]
    snapshot: Option<serde_json::Value>,
}

#[derive(QueryableByName)]
struct ScopedSnapshotRow {
    #[diesel(embed)]
    snapshot_row: SnapshotRow,
    #[diesel(sql_type = Text)]
    timezone: String,
}

pub(super) fn snapshot_for_read(
    conn: &mut PgConnection,
    user_id: Uuid,
    expected: DateTime<Utc>,
    include_umap: bool,
) -> Result<(AtlasSnapshot, String), PpdcError> {
    let row = diesel::sql_query(
        "SELECT a.generated_at, u.timezone,
                CASE WHEN $2 THEN a.snapshot - 'centroids'
                     ELSE a.snapshot - 'umap' - 'centroids' END AS snapshot
         FROM writing_atlases a JOIN users u ON u.id = a.user_id
         WHERE a.user_id = $1 AND atlas_local_user_eligible(a.user_id)",
    )
    .bind::<SqlUuid, _>(user_id)
    .bind::<Bool, _>(include_umap)
    .get_result::<ScopedSnapshotRow>(conn)
    .optional()?
    .ok_or_else(|| PpdcError::new(404, ErrorType::ApiError, "Writing atlas unavailable".into()))?;
    row.into_current(expected)
}

impl ScopedSnapshotRow {
    fn into_current(self, expected: DateTime<Utc>) -> Result<(AtlasSnapshot, String), PpdcError> {
        let (Some(generated_at), Some(value)) =
            (self.snapshot_row.generated_at, self.snapshot_row.snapshot)
        else {
            return Err(snapshot_conflict(
                "atlas_pending",
                "Writing atlas is pending",
            ));
        };
        if generated_at != expected {
            return Err(PpdcError::new(
                409,
                ErrorType::ApiError,
                "Writing atlas snapshot changed".into(),
            )
            .with_details(
                serde_json::json!({"code":"snapshot_changed", "generated_at":generated_at}),
            ));
        }
        Ok((serde_json::from_value(value)?, self.timezone))
    }
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;

    #[test]
    fn a_stale_snapshot_reports_the_current_generation() {
        let current: DateTime<Utc> = "2026-11-29T18:52:22.347265Z".parse().unwrap();
        let previous = current - chrono::Duration::minutes(1);
        let row = ScopedSnapshotRow {
            snapshot_row: SnapshotRow {
                generated_at: Some(current),
                snapshot: Some(serde_json::json!({})),
            },
            timezone: "UTC".into(),
        };
        let error = row.into_current(previous).err().unwrap();
        assert_eq!(error.status_code, 409);
        assert_eq!(
            error.details,
            Some(serde_json::json!({"code":"snapshot_changed", "generated_at":current}))
        );
    }
}

pub(super) fn snapshot_conflict(code: &str, message: &str) -> PpdcError {
    PpdcError::new(409, ErrorType::ApiError, message.into())
        .with_details(serde_json::json!({"code":code}))
}

pub(super) fn included_trace_ids(snapshot: &AtlasSnapshot) -> Result<Vec<Uuid>, PpdcError> {
    let ids: HashSet<_> = snapshot
        .groups
        .iter()
        .flat_map(|group| group.trace_ids.iter().copied())
        .chain(snapshot.ungrouped_trace_ids.iter().copied())
        .collect();
    if ids.len() != snapshot.included_trace_count || ids.len() > MAX_CLUSTER_TRACES as usize {
        return Err(snapshot_conflict(
            "snapshot_refresh_pending",
            "Writing atlas must refresh before showing all traces",
        ));
    }
    Ok(ids.into_iter().collect())
}

#[derive(QueryableByName)]
pub(super) struct Job {
    #[diesel(sql_type = SqlUuid)]
    pub user_id: Uuid,
    #[diesel(sql_type = SqlUuid)]
    pub enrollment_id: Uuid,
    #[diesel(sql_type = BigInt)]
    pub revision: i64,
}

#[derive(QueryableByName, Serialize)]
pub(super) struct TraceInput {
    #[diesel(sql_type = SqlUuid)]
    pub id: Uuid,
    #[diesel(sql_type = Integer)]
    #[serde(skip)]
    pub version_integer: i32,
    #[diesel(sql_type = Text)]
    pub title: String,
    #[diesel(sql_type = Text)]
    pub content: String,
    /// The whole text (up to passages::MAX_PASSAGE_SOURCE_CHARS) when
    /// atlas_embedding_body shortened `content`: passages cover it all.
    #[diesel(sql_type = Nullable<Text>)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub full_content: Option<String>,
}

#[derive(QueryableByName, Serialize)]
pub(super) struct ClusterInput {
    #[diesel(sql_type = SqlUuid)]
    pub id: Uuid,
    #[diesel(sql_type = Text)]
    title: String,
    #[diesel(sql_type = Nullable<Text>)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_excerpt: Option<String>,
    #[diesel(sql_type = Array<Float4>)]
    pub(super) embedding: Vec<f32>,
    #[diesel(sql_type = BigInt)]
    #[serde(skip)]
    pub total: i64,
}

pub(super) fn read(conn: &mut PgConnection, user_id: Uuid) -> Result<AtlasResponse, PpdcError> {
    let row = diesel::sql_query(
        "SELECT a.generated_at,
                a.snapshot - 'umap' - 'ungrouped_trace_ids' - 'umap_attempted' - 'centroids' AS snapshot
         FROM writing_atlases a
         WHERE a.user_id = $1 AND atlas_local_user_eligible(a.user_id)",
    )
    .bind::<SqlUuid, _>(user_id)
    .get_result::<SnapshotRow>(conn)
    .optional()?;
    match row {
        Some(row) => Ok(AtlasResponse {
            enabled: true,
            generated_at: row.generated_at,
            atlas: row.snapshot.map(serde_json::from_value).transpose()?,
        }),
        None => Ok(AtlasResponse {
            enabled: false,
            generated_at: None,
            atlas: None,
        }),
    }
}

pub(super) fn get_or_initialize(
    conn: &mut PgConnection,
    user_id: Uuid,
) -> Result<AtlasResponse, PpdcError> {
    let existing = read(conn, user_id)?;
    if existing.enabled {
        return Ok(existing);
    }
    conn.transaction(|conn| {
        // Serialize initialization with the trigger deleting Atlas state when local eligibility changes.
        let user = diesel::sql_query(
            "SELECT id FROM users WHERE id = $1 AND ai_features_enabled_by_admin AND principal_type = 'HUMAN'
             AND is_platform_user FOR SHARE",
        )
        .bind::<SqlUuid, _>(user_id)
        .get_result::<IdRow>(conn)
        .optional()?;
        let Some(user) = user else {
            return Ok(existing);
        };
        diesel::sql_query(
            "INSERT INTO writing_atlases (user_id, enrollment_id) VALUES ($1, $2)
             ON CONFLICT (user_id) DO NOTHING",
        )
        .bind::<SqlUuid, _>(user.id)
        .bind::<SqlUuid, _>(Uuid::new_v4())
        .execute(conn)?;
        read(conn, user_id)
    })
}

pub(super) fn try_claim_run(conn: &mut PgConnection) -> QueryResult<bool> {
    #[derive(QueryableByName)]
    struct LockRow {
        #[diesel(sql_type = Bool)]
        acquired: bool,
    }
    // Session-scoped; the dedicated connection lives exactly as long as the job.
    diesel::sql_query("SELECT pg_try_advisory_lock(2138600462, 919) AS acquired")
        .get_result::<LockRow>(conn)
        .map(|row| row.acquired)
}

/// Held by whichever process may load BGE-M3: the persistent embedding worker
/// for its lifetime, or a legacy one-shot run that still embeds. Grouping-only
/// runs take just the run lock above, so they coexist with the worker.
pub(super) fn try_claim_embedding_owner(conn: &mut PgConnection) -> QueryResult<bool> {
    #[derive(QueryableByName)]
    struct LockRow {
        #[diesel(sql_type = Bool)]
        acquired: bool,
    }
    diesel::sql_query("SELECT pg_try_advisory_lock(2138600462, 920) AS acquired")
        .get_result::<LockRow>(conn)
        .map(|row| row.acquired)
}

/// With `complete_embeddings_only`, skip users whose finalized vectors are still
/// missing: the persistent embedding worker owns them and marks the Atlas dirty
/// when it is done, so grouping never publishes a partial snapshot.
pub(super) fn next_job(
    conn: &mut PgConnection,
    complete_embeddings_only: bool,
) -> QueryResult<Option<Job>> {
    diesel::sql_query(
        "WITH next AS (
            SELECT a.user_id
            FROM writing_atlases a
            WHERE atlas_local_user_eligible(a.user_id)
                AND (NOT $4 OR NOT EXISTS (
                    SELECT 1 FROM writing_atlas_eligible_traces t
                    WHERE t.user_id = a.user_id AND NOT EXISTS (
                        SELECT 1 FROM trace_embeddings e WHERE e.trace_id = t.id AND e.model_revision = $1
                    )
                ))
                AND (a.dirty OR (a.snapshot IS NOT NULL AND NOT (a.snapshot @> '{\"umap_attempted\": true}'::jsonb)) OR EXISTS (
                    SELECT 1 FROM jsonb_array_elements(a.snapshot->'groups') AS g
                    WHERE jsonb_typeof(g.value->'ranked_traces') IS DISTINCT FROM 'array'
                ) OR (a.snapshot IS NOT NULL AND (
                    NOT (a.snapshot ? 'domains') OR NOT (a.snapshot ? 'group_display_order')
                    OR a.snapshot->>'fine_grouping_revision' IS DISTINCT FROM $2
                    OR a.snapshot->>'fine_group_label_revision' IS DISTINCT FROM $3
                )) OR EXISTS (
                    SELECT 1 FROM writing_atlas_eligible_traces t
                    WHERE t.user_id = a.user_id AND NOT EXISTS (
                        SELECT 1 FROM trace_embeddings e WHERE e.trace_id = t.id AND e.model_revision = $1
                    )
                ))
            ORDER BY a.last_processed_at ASC NULLS FIRST, a.user_id
            LIMIT 1
         )
         UPDATE writing_atlases a SET last_processed_at = statement_timestamp()
         FROM next WHERE a.user_id = next.user_id
         RETURNING a.user_id, a.enrollment_id, a.revision",
    )
    .bind::<Text, _>(MODEL_REVISION)
    .bind::<Text, _>(FINE_GROUPING_REVISION)
    .bind::<Text, _>(FINE_GROUP_LABEL_REVISION)
    .bind::<Bool, _>(complete_embeddings_only)
    .get_result(conn)
    .optional()
}

/// Next user with finalized traces lacking a current vector, for the persistent
/// embedding worker. Rotates on its own column so it never disturbs the grouping
/// order, and backs off a user whose inputs failed.
pub(super) fn next_embedding_job(conn: &mut PgConnection) -> QueryResult<Option<Job>> {
    diesel::sql_query(
        "WITH next AS (
            SELECT a.user_id FROM writing_atlases a
            WHERE atlas_local_user_eligible(a.user_id)
                AND (a.embedding_retry_after IS NULL OR a.embedding_retry_after <= statement_timestamp())
                AND EXISTS (
                    SELECT 1 FROM writing_atlas_eligible_traces t
                    WHERE t.user_id = a.user_id AND NOT EXISTS (
                        SELECT 1 FROM trace_embeddings e WHERE e.trace_id = t.id AND e.model_revision = $1
                    )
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

pub(super) fn defer_embedding_job(
    conn: &mut PgConnection,
    job: &Job,
    delay_seconds: i32,
) -> QueryResult<()> {
    diesel::sql_query(
        "UPDATE writing_atlases SET embedding_retry_after = statement_timestamp() + make_interval(secs => $3)
         WHERE user_id = $1 AND enrollment_id = $2",
    )
    .bind::<SqlUuid, _>(job.user_id)
    .bind::<SqlUuid, _>(job.enrollment_id)
    .bind::<Integer, _>(delay_seconds)
    .execute(conn)
    .map(drop)
}

pub(super) fn save_umap_attempt(
    conn: &mut PgConnection,
    job: &Job,
    generated_at: DateTime<Utc>,
    points: Option<&[super::model::UmapPoint]>,
) -> anyhow::Result<()> {
    let update = serde_json::json!({"umap":points,"umap_attempted":true});
    diesel::sql_query(
        "UPDATE writing_atlases SET snapshot = snapshot || $5
         WHERE user_id = $1 AND enrollment_id = $2 AND revision = $3
           AND generated_at = $4 AND snapshot IS NOT NULL",
    )
    .bind::<SqlUuid, _>(job.user_id)
    .bind::<SqlUuid, _>(job.enrollment_id)
    .bind::<BigInt, _>(job.revision)
    .bind::<Timestamptz, _>(generated_at)
    .bind::<Jsonb, _>(update)
    .execute(conn)?;
    Ok(())
}

pub(super) fn missing(
    conn: &mut PgConnection,
    job: &Job,
    limit: i64,
) -> QueryResult<Vec<TraceInput>> {
    diesel::sql_query(
        "SELECT t.id, t.version_integer, left(coalesce(t.title, ''), 512) AS title,
            atlas_embedding_body(t.content) AS content,
            CASE WHEN char_length(t.content) > 20000 THEN left(t.content, $5) END AS full_content
         FROM writing_atlas_eligible_traces t JOIN writing_atlases a ON a.user_id = t.user_id
         WHERE t.user_id = $1 AND a.enrollment_id = $2 AND NOT EXISTS (
             SELECT 1 FROM trace_embeddings e WHERE e.trace_id = t.id AND e.model_revision = $3
         )
         ORDER BY t.finalized_at DESC, t.id DESC LIMIT $4",
    )
    .bind::<SqlUuid, _>(job.user_id)
    .bind::<SqlUuid, _>(job.enrollment_id)
    .bind::<Text, _>(MODEL_REVISION)
    .bind::<BigInt, _>(limit)
    .bind::<Integer, _>(passages::MAX_PASSAGE_SOURCE_CHARS)
    .load(conn)
}

pub(super) fn save_embeddings(
    conn: &mut PgConnection,
    job: &Job,
    traces: &[TraceInput],
    embeddings: Vec<passages::EmbeddedTrace>,
) -> QueryResult<usize> {
    conn.transaction(|conn| {
        // Serialize revalidation with edits, deletes, and journal encryption.
        let ids: Vec<_> = traces.iter().map(|trace| trace.id).collect();
        diesel::sql_query("SELECT id FROM traces WHERE id = ANY($1) ORDER BY id FOR SHARE")
            .bind::<Array<SqlUuid>, _>(&ids)
            .load::<IdRow>(conn)?;
        diesel::sql_query(
            "SELECT j.id FROM journals j WHERE j.id IN (
                 SELECT journal_id FROM traces WHERE id = ANY($1)
             ) ORDER BY j.id FOR SHARE",
        )
        .bind::<Array<SqlUuid>, _>(&ids)
        .load::<IdRow>(conn)?;

        let still_enrolled = diesel::sql_query(
            "SELECT user_id AS id FROM writing_atlases WHERE user_id = $1
             AND enrollment_id = $2 FOR UPDATE",
        )
        .bind::<SqlUuid, _>(job.user_id)
        .bind::<SqlUuid, _>(job.enrollment_id)
        .get_result::<IdRow>(conn)
        .optional()?
        .is_some();
        if !still_enrolled {
            return Ok(0);
        }

        let mut saved = 0;
        for (trace, embedded) in traces.iter().zip(embeddings) {
            let passages::EmbeddedTrace {
                vector: embedding,
                passages,
            } = embedded;
            saved += diesel::sql_query(
                "INSERT INTO trace_embeddings (trace_id, user_id, source_version, model_revision, embedding)
                 SELECT t.id, t.user_id, $4, $5, $6
                 FROM writing_atlas_eligible_traces t JOIN writing_atlases a ON a.user_id = t.user_id
                 WHERE t.id = $1 AND t.user_id = $2 AND a.enrollment_id = $3
                 ON CONFLICT (trace_id) DO UPDATE SET source_version = EXCLUDED.source_version,
                    model_revision = EXCLUDED.model_revision, embedding = EXCLUDED.embedding, embedded_at = now()
                 WHERE trace_embeddings.model_revision <> EXCLUDED.model_revision",
            )
            .bind::<SqlUuid, _>(trace.id).bind::<SqlUuid, _>(job.user_id)
            .bind::<SqlUuid, _>(job.enrollment_id).bind::<Integer, _>(trace.version_integer)
            .bind::<Text, _>(MODEL_REVISION).bind::<Array<Float4>, _>(embedding)
            .execute(conn)?;
            // Only next to a current vector, which the statement above may have just replaced.
            passages::insert(conn, trace.id, passages)?;
        }
        if saved > 0 {
            diesel::sql_query(
                "UPDATE writing_atlases SET dirty = true, embedding_retry_after = NULL
                 WHERE user_id = $1 AND enrollment_id = $2",
            )
            .bind::<SqlUuid, _>(job.user_id).bind::<SqlUuid, _>(job.enrollment_id)
            .execute(conn)?;
        }
        Ok(saved)
    })
}

pub(super) fn cluster_inputs(conn: &mut PgConnection, job: &Job) -> QueryResult<Vec<ClusterInput>> {
    // Sample across the whole date range, not just the most recent traces.
    // Fetch vectors and bounded lexical excerpts only for the selected IDs.
    diesel::sql_query(
        "WITH candidates AS (
            SELECT t.id, t.finalized_at,
                row_number() OVER (ORDER BY t.finalized_at, t.id) - 1 AS position,
                count(*) OVER () AS total
            FROM writing_atlas_eligible_traces t JOIN trace_embeddings e ON e.trace_id = t.id
            JOIN writing_atlases a ON a.user_id = t.user_id
            WHERE t.user_id = $1 AND a.enrollment_id = $2 AND a.revision = $3 AND e.model_revision = $4
         ), selected AS (
            SELECT DISTINCT ON (position * $5 / total) id, finalized_at, total
            FROM candidates ORDER BY position * $5 / total, position
         )
         SELECT s.id, left(coalesce(t.title, ''), 256) AS title,
            CASE WHEN char_length(t.content) <= 6000 THEN t.content ELSE
                left(t.content, 2000) || chr(10)
                || substring(t.content from char_length(t.content) / 2 - 999 for 2000)
                || chr(10) || right(t.content, 2000)
            END AS body_excerpt,
            e.embedding, s.total
         FROM selected s JOIN traces t ON t.id = s.id JOIN trace_embeddings e ON e.trace_id = s.id
         ORDER BY s.finalized_at, s.id",
    )
    .bind::<SqlUuid, _>(job.user_id).bind::<SqlUuid, _>(job.enrollment_id)
    .bind::<BigInt, _>(job.revision).bind::<Text, _>(MODEL_REVISION)
    .bind::<BigInt, _>(MAX_CLUSTER_TRACES)
    .load(conn)
}

pub(super) fn publish_snapshot(
    conn: &mut PgConnection,
    job: &Job,
    mut snapshot: AtlasSnapshot,
    centroids: &Centroids,
) -> anyhow::Result<Option<DateTime<Utc>>> {
    #[derive(QueryableByName)]
    struct PublishedAt {
        #[diesel(sql_type = Timestamptz)]
        generated_at: DateTime<Utc>,
    }
    conn.transaction(|conn| {
        let previous = diesel::sql_query(
            "SELECT generated_at, snapshot - 'centroids' AS snapshot FROM writing_atlases
             WHERE user_id = $1 AND enrollment_id = $2 AND revision = $3 FOR UPDATE",
        )
        .bind::<SqlUuid, _>(job.user_id)
        .bind::<SqlUuid, _>(job.enrollment_id)
        .bind::<BigInt, _>(job.revision)
        .get_result::<SnapshotRow>(conn)
        .optional()?;
        let Some(previous) = previous else {
            return Ok(None);
        };
        if let Some(previous) = previous.snapshot {
            snapshot.reuse_descriptions(serde_json::from_value(previous)?);
        }
        let mut stored = snapshot.stored_value()?;
        stored["centroids"] = serde_json::to_value(centroids)?;
        diesel::sql_query(
            "UPDATE writing_atlases
         SET snapshot = $4, generated_at = now(), dirty = false
         WHERE user_id = $1 AND enrollment_id = $2 AND revision = $3
         RETURNING generated_at",
        )
        .bind::<SqlUuid, _>(job.user_id)
        .bind::<SqlUuid, _>(job.enrollment_id)
        .bind::<BigInt, _>(job.revision)
        .bind::<Jsonb, _>(stored)
        .get_result::<PublishedAt>(conn)
        .optional()
        .map(|row| row.map(|row| row.generated_at))
        .map_err(Into::into)
    })
}

#[derive(QueryableByName)]
pub(super) struct DescriptionJob {
    #[diesel(sql_type = SqlUuid)]
    user_id: Uuid,
    #[diesel(sql_type = SqlUuid)]
    enrollment_id: Uuid,
    #[diesel(sql_type = BigInt)]
    revision: i64,
    #[diesel(sql_type = Timestamptz)]
    generated_at: DateTime<Utc>,
    #[diesel(sql_type = BigInt)]
    group_index: i64,
    #[diesel(sql_type = Array<SqlUuid>)]
    pub representative_trace_ids: Vec<Uuid>,
}

#[derive(Clone, QueryableByName, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DescriptionInput {
    #[diesel(sql_type = Text)]
    pub title: String,
    #[diesel(sql_type = Text)]
    pub excerpt: String,
}

pub(super) fn pending_descriptions(
    conn: &mut PgConnection,
    user_id: Option<Uuid>,
    limit: i64,
) -> QueryResult<Vec<DescriptionJob>> {
    diesel::sql_query(
        "SELECT a.user_id, a.enrollment_id, a.revision, a.generated_at,
            g.ordinality - 1 AS group_index, ARRAY(
                SELECT value::uuid FROM jsonb_array_elements_text(g.value->'representative_trace_ids')
            ) AS representative_trace_ids
         FROM writing_atlases a JOIN users u ON u.id = a.user_id
         CROSS JOIN LATERAL jsonb_array_elements(a.snapshot->'groups') WITH ORDINALITY AS g
         WHERE a.generated_at IS NOT NULL AND u.ai_features_enabled AND u.ai_features_enabled_by_admin
            AND u.principal_type = 'HUMAN' AND u.is_platform_user
            AND ($1 IS NULL OR a.user_id = $1)
            AND (g.value->>'title' IS NULL OR g.value->>'summary' IS NULL)
            AND coalesce((g.value->>'description_retry_after')::timestamptz, '-infinity') <= now()
         ORDER BY g.ordinality, a.generated_at, a.user_id LIMIT $2",
    )
    .bind::<Nullable<SqlUuid>, _>(user_id)
    .bind::<BigInt, _>(limit)
    .load(conn)
}

pub(super) fn description_inputs(
    conn: &mut PgConnection,
    job: &DescriptionJob,
) -> QueryResult<Vec<DescriptionInput>> {
    Ok(description_sources(
        conn,
        &job.scope(),
        job.generated_at,
        &job.representative_trace_ids,
    )?
    .into_iter()
    .map(|row| row.input)
    .collect())
}

impl DescriptionJob {
    fn scope(&self) -> Job {
        Job {
            user_id: self.user_id,
            enrollment_id: self.enrollment_id,
            revision: self.revision,
        }
    }
}

#[derive(QueryableByName)]
pub(super) struct DescriptionSource {
    #[diesel(sql_type = SqlUuid)]
    pub id: Uuid,
    #[diesel(embed)]
    pub input: DescriptionInput,
}

pub(super) fn description_sources(
    conn: &mut PgConnection,
    scope: &Job,
    generated_at: DateTime<Utc>,
    trace_ids: &[Uuid],
) -> QueryResult<Vec<DescriptionSource>> {
    diesel::sql_query(
        "SELECT t.id, left(coalesce(t.title, ''), 256) AS title,
            CASE WHEN char_length(t.content) > 1400 THEN
                left(t.content, 900) || chr(10) || '[…]' || chr(10) || right(t.content, 480)
            ELSE t.content END AS excerpt
         FROM writing_atlas_eligible_traces t JOIN writing_atlases a ON a.user_id = t.user_id
         JOIN users u ON u.id = a.user_id
         WHERE a.user_id = $1 AND a.enrollment_id = $2 AND a.revision = $3
           AND a.generated_at = $4 AND t.id = ANY($5)
           AND u.ai_features_enabled AND u.ai_features_enabled_by_admin
           AND u.principal_type = 'HUMAN' AND u.is_platform_user
         ORDER BY t.finalized_at, t.id",
    )
    .bind::<SqlUuid, _>(scope.user_id)
    .bind::<SqlUuid, _>(scope.enrollment_id)
    .bind::<BigInt, _>(scope.revision)
    .bind::<Timestamptz, _>(generated_at)
    .bind::<Array<SqlUuid>, _>(trace_ids)
    .load(conn)
}

pub(super) fn save_description(
    conn: &mut PgConnection,
    job: &DescriptionJob,
    description: Option<&AtlasDescription>,
) -> anyhow::Result<bool> {
    // Don't restore old text after an archive, opt-out or replacement snapshot.
    let update = match description {
        Some(description) => serde_json::to_value(description)?,
        None => {
            serde_json::json!({"description_retry_after": Utc::now() + chrono::Duration::days(7)})
        }
    };
    let updated = diesel::sql_query(
        "UPDATE writing_atlases
         SET snapshot = jsonb_set(snapshot, $5, (snapshot #> $5) || $6, false)
         WHERE user_id = $1 AND enrollment_id = $2 AND revision = $3 AND generated_at = $4
           AND (snapshot #> $5) IS NOT NULL",
    )
    .bind::<SqlUuid, _>(job.user_id)
    .bind::<SqlUuid, _>(job.enrollment_id)
    .bind::<BigInt, _>(job.revision)
    .bind::<Timestamptz, _>(job.generated_at)
    .bind::<Array<Text>, _>(vec!["groups".to_owned(), job.group_index.to_string()])
    .bind::<Jsonb, _>(update)
    .execute(conn)?;
    Ok(updated != 0)
}

#[derive(QueryableByName)]
pub(super) struct DomainDescriptionJob {
    #[diesel(embed)]
    pub scope: Job,
    #[diesel(sql_type = Timestamptz)]
    pub generated_at: DateTime<Utc>,
    #[diesel(sql_type = Jsonb)]
    pub domains: serde_json::Value,
    #[diesel(sql_type = Jsonb)]
    pub group_titles: serde_json::Value,
}

pub(super) fn pending_domain_descriptions(
    conn: &mut PgConnection,
    user_id: Option<Uuid>,
    limit: i64,
) -> QueryResult<Vec<DomainDescriptionJob>> {
    diesel::sql_query(
        "SELECT a.user_id, a.enrollment_id, a.revision, a.generated_at,
            a.snapshot->'domains' AS domains, coalesce((
                SELECT jsonb_object_agg(g->>'id', g->>'title')
                FROM jsonb_array_elements(a.snapshot->'groups') AS g
                WHERE g->>'id' IS NOT NULL AND g->>'title' IS NOT NULL
            ), '{}'::jsonb) AS group_titles
         FROM writing_atlases a JOIN users u ON u.id = a.user_id
         WHERE a.generated_at IS NOT NULL AND u.ai_features_enabled AND u.ai_features_enabled_by_admin
           AND u.principal_type = 'HUMAN' AND u.is_platform_user
           AND ($1 IS NULL OR a.user_id = $1)
           AND coalesce((a.snapshot->>'domain_description_retry_after')::timestamptz, '-infinity') <= now()
           AND EXISTS (SELECT 1 FROM jsonb_array_elements(a.snapshot->'domains') AS d
                       WHERE d->>'title' IS NULL OR d->>'summary' IS NULL)
         ORDER BY a.generated_at, a.user_id LIMIT $2",
    )
    .bind::<Nullable<SqlUuid>, _>(user_id)
    .bind::<BigInt, _>(limit)
    .load(conn)
}

pub(super) fn save_domain_descriptions(
    conn: &mut PgConnection,
    scope: &Job,
    generated_at: DateTime<Utc>,
    domains: Option<&[AtlasDomain]>,
) -> anyhow::Result<bool> {
    let update = match domains {
        Some(domains) => serde_json::json!({"domains": domains}),
        None => {
            serde_json::json!({"domain_description_retry_after": Utc::now() + chrono::Duration::hours(24)})
        }
    };
    // Match the source snapshot; a stale response must not restore derived text after removal.
    let updated = diesel::sql_query(
        "UPDATE writing_atlases SET snapshot = snapshot || $5
         WHERE user_id = $1 AND enrollment_id = $2 AND revision = $3 AND generated_at = $4
           AND snapshot ? 'domains'",
    )
    .bind::<SqlUuid, _>(scope.user_id)
    .bind::<SqlUuid, _>(scope.enrollment_id)
    .bind::<BigInt, _>(scope.revision)
    .bind::<Timestamptz, _>(generated_at)
    .bind::<Jsonb, _>(update)
    .execute(conn)?;
    Ok(updated != 0)
}
