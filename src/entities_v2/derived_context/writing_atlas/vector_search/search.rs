use chrono::NaiveDateTime;
use diesel::{
    prelude::*,
    sql_types::{Array, Bool, Float4, Nullable, Text, Timestamp, Uuid as SqlUuid},
};
use uuid::Uuid;

use super::super::model::MODEL_REVISION;

pub(super) struct SearchFilters {
    pub user_id: Uuid,
    pub journal_ids: Option<Vec<Uuid>>,
    pub from: Option<NaiveDateTime>,
    pub to: Option<NaiveDateTime>,
    pub limit: i64,
}

pub(super) struct SearchAccess {
    pub allows_search: bool,
    pub has_vectors: bool,
}

#[derive(QueryableByName)]
pub(super) struct SearchHit {
    #[diesel(sql_type = SqlUuid)]
    pub trace_id: Uuid,
    #[diesel(sql_type = SqlUuid)]
    pub journal_id: Uuid,
    #[diesel(sql_type = Text)]
    pub title: String,
    #[diesel(sql_type = Timestamp)]
    pub finalized_at: NaiveDateTime,
    #[diesel(sql_type = Text)]
    pub excerpt: String,
    #[diesel(sql_type = Nullable<diesel::sql_types::Float8>)]
    pub similarity: Option<f64>,
}

#[derive(QueryableByName)]
struct AccessRow {
    #[diesel(sql_type = Bool)]
    eligible: bool,
    #[diesel(sql_type = Bool)]
    has_vectors: bool,
}

const SCOPE: &str = "t.user_id=$1 AND j.user_id=$1
 AND ($2::uuid[] IS NULL OR x.journal_id=ANY($2))
 AND ($3::timestamp IS NULL OR t.finalized_at >= $3)
 AND ($4::timestamp IS NULL OR t.finalized_at < $4)
 AND atlas_local_user_eligible($1)";

pub(super) fn check_access(
    conn: &mut PgConnection,
    filters: &SearchFilters,
) -> QueryResult<SearchAccess> {
    let access = diesel::sql_query(
        "SELECT atlas_local_user_eligible($1) AS eligible,
                (to_regtype('vector') IS NOT NULL AND EXISTS (
                    SELECT 1 FROM pg_extension WHERE extname='vector'
                )) AS has_vectors",
    )
    .bind::<SqlUuid, _>(filters.user_id)
    .get_result::<AccessRow>(conn)?;
    if !access.eligible || !access.has_vectors {
        return Ok(SearchAccess {
            allows_search: access.eligible,
            has_vectors: false,
        });
    }
    let has_vectors = diesel::sql_query(format!(
        "SELECT EXISTS (SELECT 1 FROM writing_atlas_eligible_traces t
         JOIN traces x ON x.id=t.id JOIN journals j ON j.id=x.journal_id
         JOIN trace_embeddings e ON e.trace_id=t.id AND e.user_id=t.user_id
         WHERE {SCOPE} AND e.model_revision=$5) AS has_vectors"
    ))
    .bind::<SqlUuid, _>(filters.user_id)
    .bind::<Nullable<Array<SqlUuid>>, _>(filters.journal_ids.as_deref())
    .bind::<Nullable<Timestamp>, _>(filters.from)
    .bind::<Nullable<Timestamp>, _>(filters.to)
    .bind::<Text, _>(MODEL_REVISION)
    .get_result::<VectorFlag>(conn)?;
    Ok(SearchAccess {
        allows_search: true,
        has_vectors: has_vectors.has_vectors,
    })
}

#[derive(QueryableByName)]
struct VectorFlag {
    #[diesel(sql_type = Bool)]
    has_vectors: bool,
}

pub(super) fn vector_search(
    conn: &mut PgConnection,
    query: &[f32],
    filters: &SearchFilters,
) -> QueryResult<Vec<SearchHit>> {
    let mut hits = diesel::sql_query(format!(
        "SELECT t.id AS trace_id, x.journal_id, coalesce(t.title,'') AS title,
                t.finalized_at, left(t.content,280) AS excerpt,
                (1.0-(e.embedding::vector <=> $5::real[]::vector))::float8 AS similarity
         FROM writing_atlas_eligible_traces t JOIN traces x ON x.id=t.id
         JOIN journals j ON j.id=x.journal_id
         JOIN trace_embeddings e ON e.trace_id=t.id AND e.user_id=t.user_id
         WHERE {SCOPE} AND e.model_revision=$6
         ORDER BY e.embedding::vector <=> $5::real[]::vector, t.finalized_at DESC, t.id
         LIMIT $7"
    ))
    .bind::<SqlUuid, _>(filters.user_id)
    .bind::<Nullable<Array<SqlUuid>>, _>(filters.journal_ids.as_deref())
    .bind::<Nullable<Timestamp>, _>(filters.from)
    .bind::<Nullable<Timestamp>, _>(filters.to)
    .bind::<Array<Float4>, _>(query)
    .bind::<Text, _>(MODEL_REVISION)
    .bind::<diesel::sql_types::BigInt, _>(filters.limit)
    .load::<SearchHit>(conn)?;
    // Ignore any legacy zero vectors (cosine distance is undefined for them).
    hits.retain(|hit| hit.similarity.is_some_and(f64::is_finite));
    Ok(hits)
}

pub(super) fn keyword_search(
    conn: &mut PgConnection,
    query: &str,
    filters: &SearchFilters,
) -> QueryResult<Vec<SearchHit>> {
    diesel::sql_query(format!(
        "WITH q AS (SELECT websearch_to_tsquery('simple',unaccent($5)) AS query)
         SELECT t.id AS trace_id, x.journal_id, coalesce(t.title,'') AS title,
                t.finalized_at, left(t.content,280) AS excerpt, NULL::float8 AS similarity
         FROM writing_atlas_eligible_traces t JOIN traces x ON x.id=t.id
         JOIN journals j ON j.id=x.journal_id CROSS JOIN q
         WHERE {SCOPE} AND (to_tsvector('simple',unaccent(coalesce(t.title,'') || ' ' || t.content)) @@ q.query)
         ORDER BY ts_rank(to_tsvector('simple',unaccent(coalesce(t.title,'') || ' ' || t.content)),q.query) DESC,
                  t.finalized_at DESC, t.id
         LIMIT $6"
    ))
    .bind::<SqlUuid, _>(filters.user_id)
    .bind::<Nullable<Array<SqlUuid>>, _>(filters.journal_ids.as_deref())
    .bind::<Nullable<Timestamp>, _>(filters.from)
    .bind::<Nullable<Timestamp>, _>(filters.to)
    .bind::<Text, _>(query)
    .bind::<diesel::sql_types::BigInt, _>(filters.limit)
    .load(conn)
}
