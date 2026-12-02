use axum::{
    extract::{Extension, Path, Query},
    http::header,
    response::IntoResponse,
    Json,
};
use chrono::{DateTime, NaiveDateTime, Utc};
use diesel::{
    prelude::*,
    sql_types::{
        Array, BigInt, Bool, Double, Float4, Jsonb, Nullable, Text, Timestamp, Timestamptz,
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

use super::model::{AtlasSnapshot, MAX_CLUSTER_TRACES, MODEL_REVISION};

const DEFAULT_LIMIT: i64 = 5;
const MAX_LIMIT: i64 = 10;
// Initial cutoff: lower quartile of nearest in-group matches in the local audit.
const MIN_SIMILARITY: f64 = 0.71;

#[derive(Deserialize)]
pub struct RelatedQuery {
    limit: Option<i64>,
}

#[derive(QueryableByName)]
pub(super) struct SourceContext {
    #[diesel(sql_type = Bool)]
    allows_atlas: bool,
    #[diesel(sql_type = Bool)]
    eligible_embedding: bool,
    #[diesel(sql_type = Nullable<Jsonb>)]
    pub(super) snapshot: Option<serde_json::Value>,
    #[diesel(sql_type = Nullable<Timestamptz>)]
    pub(super) generated_at: Option<DateTime<Utc>>,
    #[diesel(sql_type = Nullable<Jsonb>)]
    pub(super) centroids: Option<serde_json::Value>,
    #[diesel(sql_type = Nullable<Array<Float4>>)]
    pub(super) query_vector: Option<Vec<f32>>,
    /// NULL for a non-draft source.
    #[diesel(sql_type = Nullable<Text>)]
    draft_status: Option<String>,
    #[diesel(sql_type = Nullable<Timestamptz>)]
    draft_embedded_at: Option<DateTime<Utc>>,
    #[diesel(sql_type = Bool)]
    draft_stale: bool,
}

impl SourceContext {
    pub(super) fn draft(&self) -> Option<DraftEmbedding> {
        draft_embedding(
            self.draft_status.as_deref(),
            self.draft_embedded_at,
            self.draft_stale,
        )
    }
}

/// How the private draft projection used as the query relates to the draft.
#[derive(Debug, Serialize, PartialEq)]
pub(super) struct DraftEmbedding {
    /// `ready`: a vector exists; `pending`: queued, none yet; `ineligible`:
    /// too short, encrypted or otherwise not embedded.
    pub(super) status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) embedded_at: Option<DateTime<Utc>>,
    /// The draft changed since `embedded_at`; a refresh is queued.
    pub(super) stale: bool,
}

/// Shared with `dimension_scores`: maps the SQL draft state to the response.
pub(super) fn draft_embedding(
    status: Option<&str>,
    embedded_at: Option<DateTime<Utc>>,
    stale: bool,
) -> Option<DraftEmbedding> {
    status.map(|status| DraftEmbedding {
        status: match status {
            "ready" => "ready",
            "pending" => "pending",
            _ => "ineligible",
        },
        embedded_at,
        stale,
    })
}

#[derive(QueryableByName)]
struct VectorCapability {
    #[diesel(sql_type = Bool)]
    enabled: bool,
}

#[derive(QueryableByName)]
struct NeighborRow {
    #[diesel(sql_type = SqlUuid)]
    trace_id: Uuid,
    #[diesel(sql_type = Nullable<Text>)]
    title: Option<String>,
    #[diesel(sql_type = Timestamp)]
    finalized_at: NaiveDateTime,
    #[diesel(sql_type = Double)]
    similarity: f64,
}

#[derive(Debug, Serialize)]
struct RelatedTrace {
    trace_id: Uuid,
    title: Option<String>,
    finalized_at: DateTime<Utc>,
    similarity: f64,
}

#[derive(Serialize)]
struct RelatedResponse {
    items: Vec<RelatedTrace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    draft_embedding: Option<DraftEmbedding>,
}

// The caller has verified ownership and embedding eligibility in the
// same transaction. The candidate IDs come only from that user's Atlas. A draft
// queries with its private projection; it is never itself a candidate.
const NEIGHBORS_SQL: &str = "
    WITH source AS MATERIALIZED (
        SELECT trace_id, user_id, model_revision, embedding::vector AS query_vector
        FROM trace_embeddings
        WHERE user_id = $1 AND trace_id = $2 AND model_revision = $3
        UNION ALL
        SELECT draft_trace_id, user_id, model_revision, embedding::vector
        FROM atlas_embedding_sources
        WHERE user_id = $1 AND draft_trace_id = $2 AND model_revision = $3 AND embedding IS NOT NULL
        LIMIT 1
    ), nearest AS MATERIALIZED (
        SELECT e.trace_id, t.title, t.finalized_at, e.embedding::vector <=> source.query_vector AS distance
        FROM trace_embeddings e
        JOIN source ON e.user_id = source.user_id AND e.model_revision = source.model_revision
        JOIN writing_atlas_eligible_traces t ON t.id = e.trace_id AND t.user_id = e.user_id
        WHERE e.trace_id = ANY($4) AND e.trace_id <> source.trace_id
        ORDER BY distance, e.trace_id
        LIMIT $5
    )
    SELECT n.trace_id, n.title, n.finalized_at, 1.0 - n.distance AS similarity
    FROM nearest n
    WHERE n.distance <= $6
    ORDER BY n.distance, n.trace_id";

pub async fn get(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(trace_id): Path<Uuid>,
    Query(query): Query<RelatedQuery>,
) -> Result<impl IntoResponse, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let limit = query.limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            format!("limit must be between 1 and {MAX_LIMIT}"),
        ));
    }
    let (items, draft_embedding) = tokio::task::spawn_blocking(move || {
        let mut conn = pool.get()?;
        read(&mut conn, user_id, trace_id, limit)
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
        Json(RelatedResponse {
            items,
            draft_embedding,
        }),
    ))
}

fn read(
    conn: &mut PgConnection,
    user_id: Uuid,
    trace_id: Uuid,
    limit: i64,
) -> Result<(Vec<RelatedTrace>, Option<DraftEmbedding>), PpdcError> {
    conn.build_transaction()
        .repeatable_read()
        .read_only()
        .run(|conn| {
            let context = read_source(conn, user_id, trace_id, None)?;
            let draft = context.draft();
            let Some(snapshot) = context.snapshot.filter(|_| context.eligible_embedding) else {
                return Ok((Vec::new(), draft));
            };
            let snapshot: AtlasSnapshot = serde_json::from_value(snapshot)?;
            let mut candidates = snapshot
                .groups
                .iter()
                .flat_map(|g| g.trace_ids.iter().copied())
                .chain(snapshot.ungrouped_trace_ids.iter().copied())
                .collect::<Vec<_>>();
            candidates.sort_unstable();
            candidates.dedup();
            // Older snapshots may have the ungrouped count but not their IDs yet.
            if snapshot.model_revision != MODEL_REVISION
                || candidates.len() != snapshot.included_trace_count
                || candidates.len() > MAX_CLUSTER_TRACES as usize
            {
                return Ok((Vec::new(), draft));
            }
            candidates.retain(|id| *id != trace_id);
            if candidates.is_empty() {
                return Ok((Vec::new(), draft));
            }

            let capability = diesel::sql_query(
                "SELECT EXISTS (SELECT 1 FROM pg_extension WHERE extname = 'vector')
                    AND to_regtype('vector') IS NOT NULL AS enabled",
            )
            .get_result::<VectorCapability>(conn)?;
            if !capability.enabled {
                return Err(PpdcError::new(
                    503,
                    ErrorType::ApiError,
                    "Related traces are unavailable on this server".into(),
                )
                .with_details(json!({"code":"related_traces_unavailable"})));
            }

            let items = diesel::sql_query(NEIGHBORS_SQL)
                .bind::<SqlUuid, _>(user_id)
                .bind::<SqlUuid, _>(trace_id)
                .bind::<Text, _>(MODEL_REVISION)
                .bind::<Array<SqlUuid>, _>(candidates)
                .bind::<BigInt, _>(limit)
                .bind::<Double, _>(1.0 - MIN_SIMILARITY)
                .load::<NeighborRow>(conn)?
                .into_iter()
                .map(|row| RelatedTrace {
                    trace_id: row.trace_id,
                    title: row.title,
                    finalized_at: row.finalized_at.and_utc(),
                    similarity: row.similarity,
                })
                .collect();
            Ok((items, draft))
        })
}

// Call inside a consistent read transaction. Drafts recheck eligibility, not
// just the existence of a private projection. Affinities additionally request
// their source vector and the centroids for the selected kind.
pub(super) fn read_source(
    conn: &mut PgConnection,
    user_id: Uuid,
    trace_id: Uuid,
    centroid_kind: Option<&str>,
) -> Result<SourceContext, PpdcError> {
    let context = diesel::sql_query(
        "SELECT atlas_local_user_eligible(t.user_id) AS allows_atlas,
                e.trace_id IS NOT NULL OR d.ready AS eligible_embedding,
                a.generated_at, a.snapshot - 'umap' - 'umap_attempted' - 'centroids' AS snapshot,
                a.snapshot->'centroids'->$4 AS centroids,
                CASE WHEN $4 IS NOT NULL THEN CASE
                    WHEN d.ready THEN s.embedding ELSE e.embedding END END AS query_vector,
                CASE WHEN t.status <> 'DRAFT' THEN NULL
                     WHEN d.ready THEN 'ready'
                     WHEN d.eligible AND s.id IS NOT NULL THEN 'pending'
                     ELSE 'ineligible' END AS draft_status,
                CASE WHEN d.eligible THEN s.embedded_at END AS draft_embedded_at,
                coalesce(d.eligible AND s.embedding IS NOT NULL
                    AND (s.requested_hash IS DISTINCT FROM s.embedded_hash
                         OR s.model_revision IS DISTINCT FROM $3), false) AS draft_stale
         FROM traces t
         LEFT JOIN writing_atlases a ON a.user_id = t.user_id
         LEFT JOIN trace_embeddings e ON e.trace_id = t.id AND e.user_id = t.user_id
             AND e.model_revision = $3 AND EXISTS (
                 SELECT 1 FROM writing_atlas_eligible_traces eligible
                 WHERE eligible.id = t.id AND eligible.user_id = t.user_id
             )
         LEFT JOIN atlas_embedding_sources s ON s.draft_trace_id = t.id AND s.user_id = t.user_id
         CROSS JOIN LATERAL (
             SELECT enabled.eligible, coalesce(enabled.eligible AND s.embedding IS NOT NULL
                 AND s.model_revision = $3, false) AS ready
             FROM (SELECT t.status = 'DRAFT' AND EXISTS (
                 SELECT 1 FROM atlas_draft_embedding_input(t.id)) AS eligible) enabled
         ) d
         WHERE t.id = $2 AND t.user_id = $1",
    )
    .bind::<SqlUuid, _>(user_id)
    .bind::<SqlUuid, _>(trace_id)
    .bind::<Text, _>(MODEL_REVISION)
    .bind::<Nullable<Text>, _>(centroid_kind)
    .get_result::<SourceContext>(conn)
    .optional()?
    .ok_or_else(|| PpdcError::new(404, ErrorType::ApiError, "Trace not found".into()))?;
    if !context.allows_atlas {
        return Err(PpdcError::new(
            403,
            ErrorType::ApiError,
            "Writing Atlas is unavailable for this account".into(),
        ));
    }
    Ok(context)
}

#[cfg(test)]
mod tests {
    use super::*;
    use diesel::connection::SimpleConnection;

    #[test]
    #[ignore = "requires a disposable migrated database with pgvector; set ATLAS_RELATED_TEST_DATABASE_URL"]
    fn related_traces_are_snapshot_scoped_and_owner_only() {
        use super::super::affinities::{self, Kind};

        let url = std::env::var("ATLAS_RELATED_TEST_DATABASE_URL").unwrap();
        let mut conn = PgConnection::establish(&url).unwrap();
        // Keep fixtures in this session only.
        conn.batch_execute("
            CREATE TEMP TABLE users (id uuid, ai_features_enabled bool,
                ai_features_enabled_by_admin bool, principal_type text, is_platform_user bool);
            CREATE TEMP TABLE traces (id uuid, user_id uuid, title text, finalized_at timestamp, eligible bool,
                status text DEFAULT 'FINALIZED', trace_type text DEFAULT 'USER_TRACE',
                version_integer integer DEFAULT 1, content text DEFAULT '', journal_id uuid,
                is_encrypted bool DEFAULT false, encryption_metadata jsonb, is_blank bool DEFAULT false);
            CREATE TEMP TABLE atlas_embedding_sources (id uuid, user_id uuid, draft_trace_id uuid,
                model_revision text, embedding real[], embedded_at timestamptz,
                requested_hash text, embedded_hash text);
            CREATE TEMP VIEW writing_atlas_eligible_traces AS SELECT * FROM traces WHERE eligible;
            CREATE TEMP TABLE writing_atlases (user_id uuid, snapshot jsonb, generated_at timestamptz);
            CREATE TEMP TABLE trace_embeddings (trace_id uuid, user_id uuid, model_revision text, embedding real[]);
            INSERT INTO users VALUES (lpad('9',32,'0')::uuid,true,true,'HUMAN',true),
                (lpad('a',32,'0')::uuid,true,true,'HUMAN',true);
            INSERT INTO traces SELECT lpad(to_hex(i),32,'0')::uuid,
                lpad(CASE WHEN i=5 THEN 'a' ELSE '9' END,32,'0')::uuid,
                'Synthetic trace ' || i, '2026-01-01'::timestamp, i<>4
                FROM generate_series(1,8) i;
        ").unwrap();
        diesel::sql_query(
            "
            INSERT INTO trace_embeddings SELECT id, user_id,
                CASE WHEN id=lpad('6',32,'0')::uuid THEN 'old' ELSE $1 END,
                (CASE id
                    WHEN lpad('2',32,'0')::uuid THEN ARRAY[1,0.3]::real[]
                    WHEN lpad('3',32,'0')::uuid THEN ARRAY[1,0.5]::real[]
                    WHEN lpad('7',32,'0')::uuid THEN ARRAY[0,1]::real[]
                    ELSE ARRAY[1,0]::real[]
                 END) || array_fill(0::real,ARRAY[1022])
            FROM traces
        ",
        )
        .bind::<Text, _>(MODEL_REVISION)
        .execute(&mut conn)
        .unwrap();
        let ids = (1..=7).map(Uuid::from_u128).collect::<Vec<_>>();
        diesel::sql_query(
            "INSERT INTO writing_atlases(user_id,snapshot,generated_at) VALUES ($1,$2,now())",
        )
        .bind::<SqlUuid, _>(Uuid::from_u128(9))
        .bind::<Jsonb, _>(json!({
            "model_revision": MODEL_REVISION, "total_trace_count": 8,
            "included_trace_count": 7, "ungrouped_trace_count": 5,
                "groups": [{"id":"g_01","terms":[],"trace_ids":ids[..2],"representative_trace_ids":[]}],
                "domains": [{"id":"d_01","terms":[],"trace_ids":ids[..2],"representative_trace_ids":[]}],
            "ungrouped_trace_ids":ids[2..],
        }))
        .execute(&mut conn)
        .unwrap();
        let owner = Uuid::from_u128(9);
        let source = Uuid::from_u128(1);
        let (items, draft) = read(&mut conn, owner, source, 5).unwrap();
        assert_eq!(draft, None, "finalized sources carry no draft state");
        assert_eq!(
            items.iter().map(|item| item.trace_id).collect::<Vec<_>>(),
            vec![Uuid::from_u128(2), Uuid::from_u128(3)]
        );
        assert!(items[0].similarity > items[1].similarity);
        assert_eq!(
            read(&mut conn, owner, source, 1).unwrap().0[0].trace_id,
            Uuid::from_u128(2)
        );
        let affinity = |conn: &mut PgConnection, kind| {
            serde_json::to_value(affinities::read(conn, owner, source, kind, 5).unwrap()).unwrap()
        };
        let fallback = affinity(&mut conn, Kind::Group);
        assert_eq!(fallback["items"][0]["id"], "g_01");
        assert_eq!(fallback["items"][0]["is_member"], true);
        assert_eq!(affinity(&mut conn, Kind::Domain)["items"][0]["id"], "d_01");
        let mut center = vec![0.0f32; 1024];
        (center[0], center[1]) = (1.0, 0.15);
        diesel::sql_query("UPDATE writing_atlases SET snapshot = snapshot || $1")
            .bind::<Jsonb, _>(json!({"centroids":{"groups":{"g_01":center}}}))
            .execute(&mut conn)
            .unwrap();
        assert_eq!(affinity(&mut conn, Kind::Group), fallback);
        assert_eq!(
            read(&mut conn, Uuid::from_u128(10), source, 5)
                .unwrap_err()
                .status_code,
            404
        );
        conn.batch_execute("UPDATE users SET ai_features_enabled=false")
            .unwrap();
        assert_eq!(read(&mut conn, owner, source, 5).unwrap().0.len(), 2);
        assert_eq!(affinity(&mut conn, Kind::Group), fallback);
        conn.batch_execute("UPDATE users SET ai_features_enabled_by_admin=false")
            .unwrap();
        assert_eq!(
            read(&mut conn, owner, source, 5).unwrap_err().status_code,
            403
        );
    }

    /// Real tables and triggers: a draft queries with its private projection.
    #[test]
    #[ignore = "requires a disposable migrated database with pgvector; set ATLAS_RELATED_TEST_DATABASE_URL"]
    fn drafts_query_with_their_private_projection() {
        use diesel_migrations::{embed_migrations, EmbeddedMigrations, MigrationHarness};
        const MIGRATIONS: EmbeddedMigrations = embed_migrations!();
        let url = std::env::var("ATLAS_RELATED_TEST_DATABASE_URL").unwrap();
        let mut conn = PgConnection::establish(&url).unwrap();
        conn.run_pending_migrations(MIGRATIONS).unwrap();
        conn.batch_execute("CREATE EXTENSION IF NOT EXISTS vector")
            .unwrap();
        let (owner, journal, draft) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let finalized: Vec<_> = (0..3).map(|_| Uuid::new_v4()).collect();
        conn.batch_execute(&format!(
            "INSERT INTO users(id,email,first_name,last_name,handle,password,updated_at,ai_features_enabled)
             VALUES('{owner}','{owner}@test.invalid','A','T','@{owner}','unused',NOW(),true);
             INSERT INTO journals(id,user_id,title,subtitle,content,journal_type,status)
             VALUES('{journal}','{owner}','J','','','USER_JOURNAL','ACTIVE');"
        ))
        .unwrap();
        for (n, id) in finalized.iter().enumerate() {
            conn.batch_execute(&format!(
                "INSERT INTO traces(id,user_id,journal_id,title,subtitle,content,interaction_date,trace_type,
                     status,finalized_at,is_blank,updated_at)
                 VALUES('{id}','{owner}','{journal}','Finalized {n}','','Body {n}',NOW(),'USER_TRACE',
                     'FINALIZED',NOW(),false,NOW())"
            ))
            .unwrap();
        }
        let vector = |x: f32, y: f32| {
            let mut v = vec![0.0f32; 1024];
            (v[0], v[1]) = (x, y);
            v
        };
        diesel::sql_query(
            "INSERT INTO writing_atlases(user_id,enrollment_id,snapshot,generated_at)
             VALUES($1,gen_random_uuid(),$2,now())
             ON CONFLICT (user_id) DO UPDATE SET snapshot = EXCLUDED.snapshot, generated_at=EXCLUDED.generated_at",
        )
        .bind::<SqlUuid, _>(owner)
        .bind::<Jsonb, _>(json!({
            "model_revision": MODEL_REVISION, "total_trace_count": 3,
            "included_trace_count": 3, "ungrouped_trace_count": 1,
            "groups": [{"id":"g_01","terms":[],"trace_ids":finalized[..2],"representative_trace_ids":[]}],
            "ungrouped_trace_ids": finalized[2..],
        }))
        .execute(&mut conn)
        .unwrap();
        for (id, v) in finalized
            .iter()
            .zip([vector(1.0, 0.1), vector(1.0, 0.4), vector(0.0, 1.0)])
        {
            diesel::sql_query(
                "INSERT INTO trace_embeddings(trace_id,user_id,source_version,model_revision,embedding)
                 VALUES($1,$2,1,$3,$4)",
            )
            .bind::<SqlUuid, _>(id)
            .bind::<SqlUuid, _>(owner)
            .bind::<Text, _>(MODEL_REVISION)
            .bind::<Array<diesel::sql_types::Float4>, _>(v)
            .execute(&mut conn)
            .unwrap();
        }
        let long: String = "draft ".repeat(120);
        conn.batch_execute(&format!(
            "INSERT INTO traces(id,user_id,journal_id,title,subtitle,content,interaction_date,trace_type,
                 status,is_blank,updated_at)
             VALUES('{draft}','{owner}','{journal}','Draft','','{long}',NOW(),'USER_TRACE','DRAFT',false,NOW())"
        ))
        .unwrap();
        let status = |conn: &mut PgConnection| read(conn, owner, draft, 5).unwrap();

        let (items, state) = status(&mut conn);
        assert!(items.is_empty());
        assert_eq!(state.unwrap().status, "pending");
        let affinity = |conn: &mut PgConnection| {
            use super::super::affinities::{self, Kind};
            serde_json::to_value(affinities::read(conn, owner, draft, Kind::Group, 5).unwrap())
                .unwrap()
        };
        assert_eq!(affinity(&mut conn)["draft_embedding"]["status"], "pending");

        diesel::sql_query(
            "UPDATE atlas_embedding_sources SET embedding=$2, embedded_hash=requested_hash,
                 model_revision=$3, embedded_at=NOW(), due_at=NULL WHERE draft_trace_id=$1",
        )
        .bind::<SqlUuid, _>(draft)
        .bind::<Array<diesel::sql_types::Float4>, _>(vector(1.0, 0.0))
        .bind::<Text, _>(MODEL_REVISION)
        .execute(&mut conn)
        .unwrap();
        let (items, state) = status(&mut conn);
        assert_eq!(
            items.iter().map(|i| i.trace_id).collect::<Vec<_>>(),
            finalized[..2],
            "nearest first, dissimilar trace cut off, draft never a candidate"
        );
        let state = state.unwrap();
        assert_eq!((state.status, state.stale), ("ready", false));
        assert!(state.embedded_at.is_some());
        let draft_affinity = affinity(&mut conn);
        assert_eq!(draft_affinity["draft_embedding"]["status"], "ready");
        assert_eq!(draft_affinity["items"][0]["id"], "g_01");
        assert_eq!(draft_affinity["items"][0]["is_member"], false);

        // Keeps answering from the last vector while a refresh is pending.
        conn.batch_execute(&format!(
            "UPDATE traces SET content = content || ' more' WHERE id='{draft}'"
        ))
        .unwrap();
        let (items, state) = status(&mut conn);
        assert_eq!(items.len(), 2);
        assert!(state.unwrap().stale);

        // Revoking AI leaves the published local Atlas and finalized vectors,
        // but drops draft vectors and invalidates in-flight descriptions.
        use super::super::{model::AtlasDescription, persist};
        let job = persist::pending_descriptions(&mut conn, Some(owner), 1)
            .unwrap()
            .pop()
            .unwrap();
        let description = AtlasDescription {
            title: "Synthetic AI title".into(),
            summary: "Synthetic AI summary".into(),
        };
        assert!(persist::save_description(&mut conn, &job, Some(&description)).unwrap());
        conn.batch_execute(&format!(
            "UPDATE users SET ai_features_enabled=false WHERE id='{owner}'"
        ))
        .unwrap();
        let (items, state) = status(&mut conn);
        assert!(items.is_empty());
        let state = state.unwrap();
        assert_eq!((state.status, state.embedded_at), ("ineligible", None));
        let atlas = persist::read(&mut conn, owner).unwrap().atlas.unwrap();
        assert_eq!(atlas.groups[0].id.as_deref(), Some("g_01"));
        assert!(atlas.groups[0].title.is_none() && atlas.groups[0].summary.is_none());
        assert_eq!(read(&mut conn, owner, finalized[0], 5).unwrap().0.len(), 1);
        assert!(persist::pending_descriptions(&mut conn, Some(owner), 1)
            .unwrap()
            .is_empty());
        assert!(!persist::save_description(&mut conn, &job, Some(&description)).unwrap());
    }
}
