//! Deliberately small, side-effect-free projections for the private MCP pilot.

use chrono::{DateTime, Utc};
use diesel::{
    prelude::*,
    sql_types::{BigInt, Bool, Integer, Jsonb, Nullable, Text, Timestamptz, Uuid as SqlUuid},
};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::entities_v2::platform_infra::mailer::trace_url;

// Use the Atlas eligibility view for the shared finalized/plaintext rule; a
// pilot grant is narrower than a normal Hupo session (own journals only).
const SCOPE: &str = "
    SELECT t.id, a.journal_id, t.title, t.content, t.finalized_at
    FROM writing_atlas_eligible_traces t
    JOIN traces a ON a.id=t.id JOIN journals j ON j.id=a.journal_id
    WHERE t.user_id=$1 AND j.user_id=$1";

#[derive(QueryableByName)]
struct Document {
    #[diesel(sql_type = Jsonb)]
    value: Value,
}

#[derive(QueryableByName)]
struct Flag {
    #[diesel(sql_type = Bool)]
    allowed: bool,
}

pub(super) fn allowed(conn: &mut PgConnection, owner: Uuid) -> QueryResult<bool> {
    Ok(
        diesel::sql_query("SELECT atlas_local_user_eligible($1) AS allowed")
            .bind::<SqlUuid, _>(owner)
            .get_result::<Flag>(conn)?
            .allowed,
    )
}

pub(super) struct Page {
    pub offset: i64,
    pub limit: i64,
}

impl Page {
    fn response(&self, mut items: Vec<Document>) -> Value {
        let next_offset = (items.len() as i64 > self.limit).then_some(self.offset + self.limit);
        items.truncate(self.limit as usize);
        json!({"items":items.into_iter().map(|row| row.value).collect::<Vec<_>>(), "next_offset": next_offset})
    }
}

fn links(items: &mut [Document]) {
    for row in items {
        if let Some(id) = row.value["trace_id"]
            .as_str()
            .and_then(|id| id.parse().ok())
        {
            row.value["url"] = json!(trace_url(id));
        }
    }
}

pub(super) fn journals(conn: &mut PgConnection, owner: Uuid, page: Page) -> QueryResult<Value> {
    let rows = diesel::sql_query(
        "SELECT jsonb_build_object('journal_id', id, 'title', left(title,512), 'status', status) AS value
         FROM journals WHERE user_id=$1 AND NOT is_encrypted ORDER BY title,id LIMIT $2 OFFSET $3",
    )
    .bind::<SqlUuid, _>(owner)
    .bind::<BigInt, _>(page.limit + 1)
    .bind::<BigInt, _>(page.offset)
    .load(conn)?;
    Ok(page.response(rows))
}

pub(super) fn trace(
    conn: &mut PgConnection,
    owner: Uuid,
    id: Uuid,
    offset: i32,
) -> QueryResult<Option<Value>> {
    const CHARS: i32 = 12_000;
    let row = diesel::sql_query(format!(
        "WITH eligible AS ({SCOPE})
         SELECT jsonb_build_object('trace_id',id,'journal_id',journal_id,
             'title',left(title,512),'finalized_at',finalized_at AT TIME ZONE 'UTC',
             'text',substr(content,$3+1,$4),
             'next_offset',CASE WHEN char_length(content)>$3+$4 THEN $3+$4 END) AS value
         FROM eligible WHERE id=$2"
    ))
    .bind::<SqlUuid, _>(owner)
    .bind::<SqlUuid, _>(id)
    .bind::<Integer, _>(offset)
    .bind::<Integer, _>(CHARS)
    .get_result::<Document>(conn)
    .optional()?;
    Ok(row.map(|mut row| {
        links(std::slice::from_mut(&mut row));
        row.value
    }))
}

// A draft is its journal's current draft: what the owner is writing now. It is
// outside the Atlas (no vectors) and changes with every save.
const DRAFTS: &str = "
    SELECT t.id, t.journal_id, j.title AS journal_title, t.title, t.content,
           t.updated_at, t.start_writing_at
    FROM traces t JOIN journals j ON j.id=t.journal_id AND j.current_draft_id=t.id
    WHERE t.user_id=$1 AND j.user_id=$1 AND t.status='DRAFT'
      AND NOT t.is_encrypted AND t.encryption_metadata IS NULL AND NOT j.is_encrypted
      AND NOT t.is_blank AND NULLIF(btrim(t.content),'') IS NOT NULL";

const DRAFT_FIELDS: &str = "'trace_id',d.id,'journal_id',d.journal_id,
    'journal_title',left(d.journal_title,512),'title',left(d.title,512),'status','draft',
    'started_at',d.start_writing_at AT TIME ZONE 'UTC','updated_at',d.updated_at AT TIME ZONE 'UTC',
    'char_count',char_length(d.content)";

/// Drafts are few (one per journal), so a word filter is enough: all words of
/// the query, or the query as a substring, accents and case ignored.
pub(super) fn drafts(
    conn: &mut PgConnection,
    owner: Uuid,
    query: Option<&str>,
    page: Page,
) -> QueryResult<Value> {
    let mut rows = diesel::sql_query(format!(
        "WITH draft AS ({DRAFTS}),
         q AS (SELECT lower(unaccent($2)) AS text, CASE WHEN $2 IS NOT NULL THEN websearch_to_tsquery('simple',unaccent($2)) END AS query),
         d AS (SELECT draft.*, lower(unaccent(draft.title||' '||draft.content)) AS plain FROM draft)
         SELECT jsonb_build_object({DRAFT_FIELDS},'excerpt',left(d.content,280)) AS value
         FROM d CROSS JOIN q
         WHERE q.text IS NULL OR to_tsvector('simple',d.plain) @@ q.query OR strpos(d.plain,q.text)>0
         ORDER BY ts_rank(to_tsvector('simple',d.plain),q.query) DESC, d.updated_at DESC, d.id
         LIMIT $3 OFFSET $4"
    ))
    .bind::<SqlUuid, _>(owner)
    .bind::<Nullable<Text>, _>(query)
    .bind::<BigInt, _>(page.limit + 1)
    .bind::<BigInt, _>(page.offset)
    .load::<Document>(conn)?;
    links(&mut rows);
    Ok(page.response(rows))
}

pub(super) fn draft(
    conn: &mut PgConnection,
    owner: Uuid,
    id: Uuid,
    offset: i32,
) -> QueryResult<Option<Value>> {
    const CHARS: i32 = 12_000;
    let row = diesel::sql_query(format!(
        "WITH d AS ({DRAFTS})
         SELECT jsonb_build_object({DRAFT_FIELDS},'text',substr(d.content,$3+1,$4),
             'next_offset',CASE WHEN char_length(d.content)>$3+$4 THEN $3+$4 END) AS value
         FROM d WHERE d.id=$2"
    ))
    .bind::<SqlUuid, _>(owner)
    .bind::<SqlUuid, _>(id)
    .bind::<Integer, _>(offset)
    .bind::<Integer, _>(CHARS)
    .get_result::<Document>(conn)
    .optional()?;
    Ok(row.map(|mut row| {
        links(std::slice::from_mut(&mut row));
        row.value
    }))
}

pub(super) fn related(
    conn: &mut PgConnection,
    owner: Uuid,
    id: Uuid,
    is_thread: bool,
    page: Page,
) -> QueryResult<Value> {
    let mut rows = diesel::sql_query(format!(
        "WITH eligible AS ({SCOPE}), source_ids AS (
             SELECT id FROM eligible WHERE NOT $3 AND id=$2
             UNION ALL
             SELECT m.trace_id FROM writing_thread_traces m
             JOIN writing_threads w ON w.id=m.thread_id AND w.user_id=$1
             JOIN eligible t ON t.id=m.trace_id WHERE $3 AND m.thread_id=$2 AND m.is_counted
         ), source_vectors AS MATERIALIZED (
             SELECT e.embedding::vector v FROM trace_embeddings e JOIN source_ids s ON s.id=e.trace_id
             JOIN eligible t ON t.id=e.trace_id WHERE e.user_id=$1 AND e.model_revision=$4
             ORDER BY t.finalized_at DESC,t.id LIMIT 8
         ), matches AS (
             SELECT e.trace_id, min(e.embedding::vector <=> s.v) distance
             FROM trace_embeddings e JOIN eligible t ON t.id=e.trace_id
             CROSS JOIN source_vectors s WHERE e.user_id=$1 AND e.model_revision=$4
               AND NOT EXISTS (SELECT 1 FROM source_ids x WHERE x.id=e.trace_id)
             GROUP BY e.trace_id
         )
         SELECT jsonb_build_object('trace_id',t.id,'journal_id',t.journal_id,'title',left(t.title,512),
             'finalized_at',t.finalized_at AT TIME ZONE 'UTC','excerpt',left(t.content,280),
             'similarity',1-m.distance) AS value
         FROM matches m JOIN eligible t ON t.id=m.trace_id
         WHERE m.distance<=0.29 ORDER BY m.distance,t.finalized_at DESC,t.id LIMIT $5 OFFSET $6"
    ))
    .bind::<SqlUuid, _>(owner)
    .bind::<SqlUuid, _>(id)
    .bind::<Bool, _>(is_thread)
    .bind::<Text, _>(crate::entities_v2::derived_context::writing_atlas::EMBEDDING_MODEL_REVISION)
    .bind::<BigInt, _>(page.limit + 1)
    .bind::<BigInt, _>(page.offset)
    .load::<Document>(conn)?;
    links(&mut rows);
    Ok(page.response(rows))
}

pub(super) fn threads(conn: &mut PgConnection, owner: Uuid, page: Page) -> QueryResult<Value> {
    let rows = diesel::sql_query(format!(
        "WITH eligible AS ({SCOPE})
         SELECT jsonb_build_object('thread_id',w.id,'latest_trace_id',t.id,
             'latest_trace_title',left(t.title,512),
             'title',CASE WHEN w.compiled_revision=w.input_revision THEN left(w.title,512) END,
             'updated_at',w.updated_at AT TIME ZONE 'UTC') AS value
         FROM writing_threads w JOIN eligible t ON t.id=w.latest_trace_id
         WHERE w.user_id=$1 AND NOT EXISTS (
             SELECT 1 FROM writing_thread_traces m WHERE m.thread_id=w.id AND m.is_counted
               AND NOT EXISTS (SELECT 1 FROM eligible e WHERE e.id=m.trace_id)
         ) ORDER BY w.updated_at DESC,w.id LIMIT $2 OFFSET $3"
    ))
    .bind::<SqlUuid, _>(owner)
    .bind::<BigInt, _>(page.limit + 1)
    .bind::<BigInt, _>(page.offset)
    .load(conn)?;
    Ok(page.response(rows))
}

pub(super) fn thread(
    conn: &mut PgConnection,
    owner: Uuid,
    id: Uuid,
    page: Page,
) -> QueryResult<Option<Value>> {
    let data = diesel::sql_query(format!(
        "WITH eligible AS ({SCOPE})
         SELECT jsonb_build_object('thread_id',w.id,
             'title',CASE WHEN w.compiled_revision=w.input_revision THEN left(w.title,512) END,
             'ongoing_question',CASE WHEN w.compiled_revision=w.input_revision THEN left(w.ongoing_question,1200) END,
             'summary',CASE WHEN w.compiled_revision=w.input_revision THEN left(w.journey_summary,2000) END) AS value
         FROM writing_threads w JOIN eligible t ON t.id=w.latest_trace_id
         WHERE w.user_id=$1 AND w.id=$2 AND NOT EXISTS (
             SELECT 1 FROM writing_thread_traces m WHERE m.thread_id=w.id AND m.is_counted
               AND NOT EXISTS (SELECT 1 FROM eligible e WHERE e.id=m.trace_id)
         )"
    ))
    .bind::<SqlUuid, _>(owner)
    .bind::<SqlUuid, _>(id)
    .get_result::<Document>(conn)
    .optional()?;
    let Some(data) = data else { return Ok(None) };
    let mut rows = diesel::sql_query(format!(
        "WITH eligible AS ({SCOPE})
         SELECT jsonb_build_object('trace_id',t.id,'journal_id',t.journal_id,'title',left(t.title,512),
           'finalized_at',t.finalized_at AT TIME ZONE 'UTC') AS value
         FROM writing_thread_traces m JOIN eligible t ON t.id=m.trace_id
         WHERE m.thread_id=$2 AND m.is_counted ORDER BY m.position LIMIT $3 OFFSET $4"
    ))
    .bind::<SqlUuid, _>(owner)
    .bind::<SqlUuid, _>(id)
    .bind::<BigInt, _>(page.limit + 1)
    .bind::<BigInt, _>(page.offset)
    .load(conn)?;
    links(&mut rows);
    Ok(Some(
        json!({"thread":data.value,"traces":page.response(rows)}),
    ))
}

// The snapshot includes corpus-derived labels and nested data (including
// private vectors). Return only selected descriptive fields. Withhold the
// snapshot if any of its sources is no longer in the Atlas, and each group or
// domain whose labels were derived from a trace outside this scope (such as
// a complement written on someone else's trace).
const ATLAS: &str = "
    SELECT a.snapshot, a.generated_at FROM writing_atlases a
    WHERE a.user_id=$1 AND a.snapshot IS NOT NULL AND a.generated_at IS NOT NULL
      AND NOT EXISTS (
        SELECT 1 FROM (
            SELECT jsonb_array_elements_text(g->'trace_ids') FROM jsonb_array_elements(a.snapshot->'groups') g
            UNION SELECT jsonb_array_elements_text(d->'trace_ids') FROM jsonb_array_elements(a.snapshot->'domains') d
            UNION SELECT jsonb_array_elements_text(a.snapshot->'ungrouped_trace_ids')
        ) member(id)
        WHERE NOT EXISTS (
            SELECT 1 FROM writing_atlas_eligible_traces w WHERE w.id=member.id::uuid AND w.user_id=$1)
      )";

const THEME_IN_SCOPE: &str = "NOT EXISTS (
    SELECT 1 FROM jsonb_array_elements_text(g->'trace_ids') member(id)
    WHERE NOT EXISTS (SELECT 1 FROM eligible e WHERE e.id=member.id::uuid))";

const THEME_FIELDS: &str = "jsonb_build_object('id',g->>'id','generated_at',a.generated_at,
    'title',coalesce(g->>'title',g->>'fallback_title'),'summary',g->>'summary',
    'terms',g->'terms','trace_count',jsonb_array_length(g->'trace_ids'))";

pub(super) fn themes(
    conn: &mut PgConnection,
    owner: Uuid,
    kind: &str,
    page: Page,
) -> QueryResult<Value> {
    let rows = diesel::sql_query(format!(
        "WITH eligible AS ({SCOPE}), atlas AS ({ATLAS})
         SELECT {THEME_FIELDS} AS value FROM atlas a
         CROSS JOIN LATERAL jsonb_array_elements(a.snapshot->$2) WITH ORDINALITY AS g(g,position)
         WHERE {THEME_IN_SCOPE}
         ORDER BY position LIMIT $3 OFFSET $4"
    ))
    .bind::<SqlUuid, _>(owner)
    .bind::<Text, _>(kind)
    .bind::<BigInt, _>(page.limit + 1)
    .bind::<BigInt, _>(page.offset)
    .load(conn)?;
    Ok(page.response(rows))
}

pub(super) fn theme(
    conn: &mut PgConnection,
    owner: Uuid,
    kind: &str,
    id: &str,
    snapshot: DateTime<Utc>,
    page: Page,
) -> QueryResult<Option<Value>> {
    let base = format!(
        "WITH eligible AS ({SCOPE}), atlas AS ({ATLAS}),
         theme AS (SELECT g, a.generated_at FROM atlas a
         CROSS JOIN LATERAL jsonb_array_elements(a.snapshot->$2) AS g
         WHERE g->>'id'=$3 AND a.generated_at=$4 AND {THEME_IN_SCOPE})"
    );
    let data = diesel::sql_query(format!(
        "{base} SELECT {THEME_FIELDS} AS value FROM theme a"
    ))
    .bind::<SqlUuid, _>(owner)
    .bind::<Text, _>(kind)
    .bind::<Text, _>(id)
    .bind::<Timestamptz, _>(snapshot)
    .get_result::<Document>(conn)
    .optional()?;
    let Some(data) = data else { return Ok(None) };
    let mut rows = diesel::sql_query(format!(
        "{base} SELECT jsonb_build_object('trace_id',t.id,'journal_id',t.journal_id,'title',left(t.title,512),
             'finalized_at',t.finalized_at AT TIME ZONE 'UTC') AS value
         FROM theme a CROSS JOIN LATERAL jsonb_array_elements_text(g->'trace_ids') WITH ORDINALITY AS m(id,position)
         JOIN eligible t ON t.id=m.id::uuid ORDER BY m.position LIMIT $5 OFFSET $6"
    ))
    .bind::<SqlUuid, _>(owner)
    .bind::<Text, _>(kind)
    .bind::<Text, _>(id)
    .bind::<Timestamptz, _>(snapshot)
    .bind::<BigInt, _>(page.limit + 1)
    .bind::<BigInt, _>(page.offset)
    .load(conn)?;
    links(&mut rows);
    Ok(Some(
        json!({"theme":data.value,"traces":page.response(rows)}),
    ))
}

const EPISODE_SCOPE: &str = "p.user_id=$1 AND NOT EXISTS (
    SELECT 1 FROM unnest(p.trace_ids) member(id)
    WHERE NOT EXISTS (SELECT 1 FROM eligible e WHERE e.id=member.id)
)";
const EPISODE_FIELDS: &str = "jsonb_build_object('episode_id',p.id,
    'title',coalesce(p.title,p.fallback_title),'summary',p.summary,'terms',p.terms,
    'started_on',p.started_on,'ended_on',p.ended_on,'trace_count',cardinality(p.trace_ids))";

pub(super) fn episodes(conn: &mut PgConnection, owner: Uuid, page: Page) -> QueryResult<Value> {
    let rows = diesel::sql_query(format!(
        "WITH eligible AS ({SCOPE})
         SELECT {EPISODE_FIELDS} AS value FROM atlas_episodes p WHERE {EPISODE_SCOPE}
         ORDER BY p.display_rank,p.id LIMIT $2 OFFSET $3"
    ))
    .bind::<SqlUuid, _>(owner)
    .bind::<BigInt, _>(page.limit + 1)
    .bind::<BigInt, _>(page.offset)
    .load(conn)?;
    Ok(page.response(rows))
}

pub(super) fn episode(
    conn: &mut PgConnection,
    owner: Uuid,
    id: Uuid,
    page: Page,
) -> QueryResult<Option<Value>> {
    let base = format!(
        "WITH eligible AS ({SCOPE}), episode AS (
         SELECT p.* FROM atlas_episodes p WHERE {EPISODE_SCOPE} AND p.id=$2)"
    );
    let data = diesel::sql_query(format!(
        "{base} SELECT {EPISODE_FIELDS} AS value FROM episode p"
    ))
    .bind::<SqlUuid, _>(owner)
    .bind::<SqlUuid, _>(id)
    .get_result::<Document>(conn)
    .optional()?;
    let Some(data) = data else { return Ok(None) };
    let mut rows = diesel::sql_query(format!(
        "{base} SELECT jsonb_build_object('trace_id',t.id,'journal_id',t.journal_id,'title',left(t.title,512),
             'finalized_at',t.finalized_at AT TIME ZONE 'UTC') AS value
         FROM episode p JOIN eligible t ON t.id=ANY(p.trace_ids)
         ORDER BY t.finalized_at,t.id LIMIT $3 OFFSET $4"
    ))
    .bind::<SqlUuid, _>(owner)
    .bind::<SqlUuid, _>(id)
    .bind::<BigInt, _>(page.limit + 1)
    .bind::<BigInt, _>(page.offset)
    .load(conn)?;
    links(&mut rows);
    Ok(Some(
        json!({"episode":data.value,"traces":page.response(rows)}),
    ))
}
