//! Post distribution events are distinct from durable publications and access grants.
use super::{
    notifications::{NotificationOptions, PostNotificationMode},
    Post,
};
use crate::{
    db::DbPool,
    entities_v2::{
        error::{ErrorType, PpdcError},
        session::Session,
    },
    pagination::{PaginatedResponse, PaginationParams},
};
use axum::{
    body::Bytes,
    extract::{Extension, Path, Query},
    Json,
};
use chrono::NaiveDateTime;
use diesel::{
    prelude::*,
    sql_types::{Array, BigInt, Bool, Integer, Nullable, Text, Timestamp, Uuid as SqlUuid},
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

fn error(code: u32, text: &str) -> PpdcError {
    PpdcError::new(code, ErrorType::ApiError, text.into())
}
#[derive(Clone, Serialize, QueryableByName)]
pub struct PostDistributionEvent {
    #[diesel(sql_type=SqlUuid)]
    pub id: Uuid,
    #[diesel(sql_type=SqlUuid)]
    pub post_id: Uuid,
    #[diesel(sql_type=Timestamp)]
    pub distributed_at: NaiveDateTime,
    #[diesel(sql_type=Nullable<SqlUuid>)]
    pub trace_version_id: Option<Uuid>,
    #[diesel(sql_type=Text)]
    pub notification_mode: String,
    #[diesel(sql_type=Array<SqlUuid>)]
    pub notification_user_ids: Vec<Uuid>,
    #[diesel(sql_type=SqlUuid)]
    pub idempotency_key: Uuid,
    #[diesel(sql_type=Nullable<Timestamp>)]
    pub dispatch_started_at: Option<NaiveDateTime>,
    #[diesel(sql_type=Timestamp)]
    pub created_at: NaiveDateTime,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostDistributionEventInput {
    pub idempotency_key: Uuid,
    pub trace_version_id: Option<Uuid>,
    #[serde(flatten)]
    pub notifications: NotificationOptions,
}
#[derive(Serialize, QueryableByName)]
pub struct Recipient {
    #[diesel(sql_type=SqlUuid)]
    pub user_id: Uuid,
    #[diesel(sql_type=Text)]
    pub push_status: String,
    #[diesel(sql_type=Nullable<Timestamp>)]
    pub push_sent_at: Option<NaiveDateTime>,
    #[diesel(sql_type=Nullable<SqlUuid>)]
    pub email_id: Option<Uuid>,
    #[diesel(sql_type=Nullable<Text>)]
    pub email_status: Option<String>,
    #[diesel(sql_type=Nullable<Timestamp>)]
    pub email_sent_at: Option<NaiveDateTime>,
}
#[derive(Serialize, QueryableByName)]
pub struct TraceVersion {
    #[diesel(sql_type=SqlUuid)]
    pub id: Uuid,
    #[diesel(sql_type=SqlUuid)]
    pub trace_id: Uuid,
    #[diesel(sql_type=Integer)]
    pub source_version: i32,
    #[diesel(sql_type=Nullable<Text>)]
    pub description: Option<String>,
    #[diesel(sql_type=Text)]
    pub title: String,
    #[diesel(sql_type=Text)]
    pub subtitle: String,
    #[diesel(sql_type=Text)]
    pub content: String,
    #[diesel(sql_type=Nullable<SqlUuid>)]
    pub content_image_asset_id: Option<Uuid>,
    #[diesel(sql_type=Nullable<Text>)]
    pub language_code: Option<String>,
    #[diesel(sql_type=Nullable<Timestamp>)]
    pub finalized_at: Option<NaiveDateTime>,
    #[diesel(sql_type=Timestamp)]
    pub created_at: NaiveDateTime,
}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchiveTraceInput {
    pub description: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchTraceVersionInput {
    #[serde(default, deserialize_with = "crate::serde_helpers::double_option")]
    pub description: Option<Option<String>>,
}

fn normalize_version_description(description: Option<String>) -> Result<Option<String>, PpdcError> {
    match description {
        Some(value) => {
            let value = value.trim();
            if value.chars().count() > 2_000 {
                return Err(error(
                    400,
                    "Version description must not exceed 2000 characters",
                ));
            }
            Ok((!value.is_empty()).then(|| value.to_owned()))
        }
        None => Ok(None),
    }
}
#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type=BigInt)]
    count: i64,
}
#[derive(QueryableByName)]
struct Id {
    #[diesel(sql_type=SqlUuid)]
    id: Uuid,
}
#[derive(QueryableByName)]
struct Destination {
    #[diesel(sql_type=Bool)]
    channel: bool,
}
#[derive(QueryableByName)]
struct Flag {
    #[diesel(sql_type = Bool)]
    value: bool,
}

pub(super) fn is_first_dispatch_for_post(post: &Post, pool: &DbPool) -> Result<bool, PpdcError> {
    let Some(event_id) = post.last_distribution_event_id else {
        return Ok(false);
    };
    // The display date can be backdated or future-dated. Compare server creation order.
    Ok(diesel::sql_query(
        "SELECT COALESCE($2 = (SELECT id FROM post_distribution_events
         WHERE post_id = $1 ORDER BY created_at, id LIMIT 1), false) AS value",
    )
    .bind::<SqlUuid, _>(post.id)
    .bind::<SqlUuid, _>(event_id)
    .get_result::<Flag>(&mut pool.get()?)?
    .value)
}

pub(crate) fn can_notify_trace_reshare_author(
    post_id: Uuid,
    trace_id: Uuid,
    actor_id: Uuid,
    author_id: Uuid,
    pool: &DbPool,
) -> Result<bool, PpdcError> {
    // The author doesn't need a grant on the reshare. They do need the post to
    // still be an authorized, unblocked reshare of their finalized trace.
    Ok(diesel::sql_query(
        "SELECT EXISTS (
            SELECT 1 FROM posts p JOIN traces t ON t.id = p.source_trace_id
            WHERE p.id = $1 AND t.id = $2 AND p.user_id = $3 AND t.user_id = $4
              AND p.user_id <> t.user_id AND t.trace_type = 'USER_TRACE'
              AND trace_publication_eligible(p.id, t.user_id)
              AND automation_same_sandbox(p.user_id, t.user_id)
        ) AS value",
    )
    .bind::<SqlUuid, _>(post_id)
    .bind::<SqlUuid, _>(trace_id)
    .bind::<SqlUuid, _>(actor_id)
    .bind::<SqlUuid, _>(author_id)
    .get_result::<Flag>(&mut pool.get()?)?
    .value)
}

pub fn find(id: Uuid, pool: &DbPool) -> Result<PostDistributionEvent, PpdcError> {
    Ok(
        diesel::sql_query("SELECT * FROM post_distribution_events WHERE id=$1")
            .bind::<SqlUuid, _>(id)
            .get_result(&mut pool.get()?)?,
    )
}
fn require_owner(post: Uuid, owner: Uuid, pool: &DbPool) -> Result<(), PpdcError> {
    diesel::sql_query("SELECT id FROM posts WHERE id=$1 AND user_id=$2")
        .bind::<SqlUuid, _>(post)
        .bind::<SqlUuid, _>(owner)
        .get_result::<Id>(&mut pool.get()?)?;
    Ok(())
}
pub fn create(
    post: Uuid,
    owner: Uuid,
    input: PostDistributionEventInput,
    pool: &DbPool,
) -> Result<(PostDistributionEvent, bool), PpdcError> {
    pool.get()?.transaction::<_,PpdcError,_>(|conn|{
        let destination=diesel::sql_query("SELECT publication_channel_id IS NOT NULL AS channel FROM posts WHERE id=$1 AND user_id=$2 FOR UPDATE")
            .bind::<SqlUuid,_>(post).bind::<SqlUuid,_>(owner).get_result::<Destination>(conn)?;
        let mode=input.notifications.notification_mode.unwrap_or(if destination.channel{PostNotificationMode::None}else{PostNotificationMode::All});
        let mut ids=input.notifications.notification_user_ids.clone().unwrap_or_default();ids.sort_unstable();ids.dedup();
        if (mode==PostNotificationMode::Selected && (ids.is_empty() || ids.len()>500))
            || (mode!=PostNotificationMode::Selected && !ids.is_empty()) || (destination.channel && mode!=PostNotificationMode::None){
            return Err(error(400,"Invalid event notification selection; blog/channel publications must use none"));
        }
        let existing=diesel::sql_query("SELECT * FROM post_distribution_events WHERE post_id=$1 AND idempotency_key=$2")
            .bind::<SqlUuid,_>(post).bind::<SqlUuid,_>(input.idempotency_key).get_result::<PostDistributionEvent>(conn).optional()?;
        if let Some(existing)=existing {
            if existing.trace_version_id!=input.trace_version_id || existing.notification_mode!=mode.to_db() || existing.notification_user_ids!=ids {
                return Err(error(409,"This idempotency key already identifies a different event request"));
            }
            return Ok((existing,false));
        }
        let row=diesel::sql_query("INSERT INTO post_distribution_events(post_id,idempotency_key,trace_version_id,notification_mode,notification_user_ids)
            VALUES($1,$2,$3,$4,$5) RETURNING *")
            .bind::<SqlUuid,_>(post).bind::<SqlUuid,_>(input.idempotency_key).bind::<Nullable<SqlUuid>,_>(input.trace_version_id)
            .bind::<Text,_>(mode.to_db()).bind::<Array<SqlUuid>,_>(&ids).get_result(conn)?;
        Ok((row,true))
    })
}

/// Once-only dispatch claim, independent for each event (never keyed by post).
pub fn claim(id: Uuid, pool: &DbPool) -> Result<bool, PpdcError> {
    Ok(diesel::sql_query(
        "UPDATE post_distribution_events e SET dispatch_started_at=NOW() FROM posts p
        WHERE e.id=$1 AND e.dispatch_started_at IS NULL AND p.id=e.post_id AND p.status='PUBLISHED'
            AND p.publication_channel_id IS NULL",
    )
    .bind::<SqlUuid, _>(id)
    .execute(&mut pool.get()?)?
        == 1)
}
pub fn eligible_recipients(post: &Post, pool: &DbPool) -> Result<Vec<Uuid>, PpdcError> {
    let Some(event) = post.last_distribution_event_id else {
        return Ok(vec![]);
    };
    Ok(diesel::sql_query("SELECT r.user_id AS id FROM post_distribution_recipients r JOIN post_distribution_events e ON e.id=r.distribution_event_id
        WHERE r.distribution_event_id=$1 AND e.post_id=$2 AND trace_publication_readable(e.post_id,r.user_id)")
        .bind::<SqlUuid,_>(event).bind::<SqlUuid,_>(post.id).load::<Id>(&mut pool.get()?)?.into_iter().map(|r|r.id).collect())
}
pub fn targeted_posts(
    user: Uuid,
    posts: &[Uuid],
    pool: &DbPool,
) -> Result<std::collections::HashSet<Uuid>, PpdcError> {
    Ok(diesel::sql_query("SELECT p.id FROM posts p JOIN post_distribution_recipients r ON r.distribution_event_id=p.last_distribution_event_id
        WHERE p.publication_channel_id IS NULL AND p.id=ANY($1) AND r.user_id=$2")
        .bind::<Array<SqlUuid>,_>(posts).bind::<SqlUuid,_>(user).load::<Id>(&mut pool.get()?)?.into_iter().map(|r|r.id).collect())
}
pub fn claim_push(event: Uuid, user: Uuid, pool: &DbPool) -> Result<bool, PpdcError> {
    Ok(diesel::sql_query(
        "UPDATE post_distribution_recipients r SET push_status='SENDING' FROM post_distribution_events e
        WHERE r.distribution_event_id=$1 AND r.user_id=$2 AND r.push_status='NOT_ATTEMPTED'
        AND e.id=r.distribution_event_id AND trace_publication_readable(e.post_id,r.user_id)",
    )
    .bind::<SqlUuid, _>(event)
    .bind::<SqlUuid, _>(user)
    .execute(&mut pool.get()?)?
        == 1)
}
pub fn finish_push(event: Uuid, user: Uuid, sent: bool, pool: &DbPool) -> Result<(), PpdcError> {
    diesel::sql_query("UPDATE post_distribution_recipients SET push_status=$3,push_sent_at=CASE WHEN $4 THEN NOW() ELSE NULL END
        WHERE distribution_event_id=$1 AND user_id=$2 AND push_status='SENDING'")
        .bind::<SqlUuid,_>(event).bind::<SqlUuid,_>(user).bind::<Text,_>(if sent{"SENT"}else{"FAILED"}).bind::<Bool,_>(sent).execute(&mut pool.get()?)?;
    Ok(())
}
pub fn record_email(post: &Post, user: Uuid, email: Uuid, pool: &DbPool) -> Result<(), PpdcError> {
    diesel::sql_query("UPDATE post_distribution_recipients SET email_id=$3 WHERE distribution_event_id=$1 AND user_id=$2 AND email_id IS NULL")
        .bind::<Nullable<SqlUuid>,_>(post.last_distribution_event_id).bind::<SqlUuid,_>(user).bind::<SqlUuid,_>(email).execute(&mut pool.get()?)?;
    Ok(())
}
pub fn dispatch(event: &PostDistributionEvent, pool: &DbPool) -> Result<(), PpdcError> {
    if !claim(event.id, pool)? {
        return Ok(());
    }
    let mut post = Post::find_full(event.post_id, pool)?;
    post.last_distribution_event_id = Some(event.id);
    post.last_distribution_at = Some(event.distributed_at);
    post.notification_mode = PostNotificationMode::from_db(&event.notification_mode);
    post.notification_user_ids = event.notification_user_ids.clone();
    super::routes::dispatch_claimed_distribution_notifications(&post, pool);
    Ok(())
}

pub async fn post_distribution_event(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(post): Path<Uuid>,
    Json(input): Json<PostDistributionEventInput>,
) -> Result<Json<PostDistributionEvent>, PpdcError> {
    let owner = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let (event, created) = create(post, owner, input, &pool)?;
    if created {
        dispatch(&event, &pool)?;
    }
    Ok(Json(event))
}
pub async fn get_distribution_events(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(post): Path<Uuid>,
    Query(page): Query<PaginationParams>,
) -> Result<Json<PaginatedResponse<PostDistributionEvent>>, PpdcError> {
    require_owner(
        post,
        session.user_id.ok_or_else(PpdcError::unauthorized)?,
        &pool,
    )?;
    let page = page.validate()?;
    let mut conn = pool.get()?;
    let total = diesel::sql_query("SELECT COUNT(*) FROM post_distribution_events WHERE post_id=$1")
        .bind::<SqlUuid, _>(post)
        .get_result::<Count>(&mut conn)?
        .count;
    let items=diesel::sql_query("SELECT * FROM post_distribution_events WHERE post_id=$1 ORDER BY distributed_at DESC,id DESC LIMIT $2 OFFSET $3")
        .bind::<SqlUuid,_>(post).bind::<BigInt,_>(page.limit).bind::<BigInt,_>(page.offset).load(&mut conn)?;
    Ok(Json(PaginatedResponse::new(items, page, total)))
}
pub async fn get_recipients(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path((post, event)): Path<(Uuid, Uuid)>,
    Query(page): Query<PaginationParams>,
) -> Result<Json<PaginatedResponse<Recipient>>, PpdcError> {
    require_owner(
        post,
        session.user_id.ok_or_else(PpdcError::unauthorized)?,
        &pool,
    )?;
    if find(event, &pool)?.post_id != post {
        return Err(error(404, "PostDistributionEvent not found"));
    }
    let page = page.validate()?;
    let mut conn = pool.get()?;
    let total = diesel::sql_query(
        "SELECT COUNT(*) FROM post_distribution_recipients WHERE distribution_event_id=$1",
    )
    .bind::<SqlUuid, _>(event)
    .get_result::<Count>(&mut conn)?
    .count;
    let items=diesel::sql_query("SELECT r.user_id,r.push_status,r.push_sent_at,r.email_id,o.status AS email_status,o.sent_at AS email_sent_at
        FROM post_distribution_recipients r LEFT JOIN outbound_emails o ON o.id=r.email_id
        WHERE r.distribution_event_id=$1 ORDER BY r.user_id LIMIT $2 OFFSET $3")
        .bind::<SqlUuid,_>(event).bind::<BigInt,_>(page.limit).bind::<BigInt,_>(page.offset).load(&mut conn)?;
    Ok(Json(PaginatedResponse::new(items, page, total)))
}
fn require_trace_owner(trace: Uuid, owner: Uuid, pool: &DbPool) -> Result<(), PpdcError> {
    diesel::sql_query("SELECT id FROM traces WHERE id=$1 AND user_id=$2")
        .bind::<SqlUuid, _>(trace)
        .bind::<SqlUuid, _>(owner)
        .get_result::<Id>(&mut pool.get()?)?;
    Ok(())
}
pub async fn archive_trace(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(trace): Path<Uuid>,
    body: Bytes,
) -> Result<Json<TraceVersion>, PpdcError> {
    let owner = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    require_trace_owner(trace, owner, &pool)?;
    // Keep the existing empty-body contract, but never silently ignore invalid JSON.
    let input: ArchiveTraceInput = if body.is_empty() {
        ArchiveTraceInput::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|_| error(400, "Invalid trace version request body"))?
    };
    let description = normalize_version_description(input.description)?;
    let row=diesel::sql_query("INSERT INTO trace_versions(trace_id,source_version,title,subtitle,content,content_image_asset_id,language_code,finalized_at,description)
        SELECT id,version_integer,title,subtitle,content,content_image_asset_id,language_code,finalized_at,$3 FROM traces
        WHERE id=$1 AND user_id=$2 AND status='FINALIZED' AND NOT is_encrypted RETURNING *")
        .bind::<SqlUuid,_>(trace).bind::<SqlUuid,_>(owner).bind::<Nullable<Text>,_>(description).get_result(&mut pool.get()?)?;
    Ok(Json(row))
}

pub async fn patch_trace_version(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path((trace, version)): Path<(Uuid, Uuid)>,
    Json(input): Json<PatchTraceVersionInput>,
) -> Result<Json<TraceVersion>, PpdcError> {
    let owner = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    require_trace_owner(trace, owner, &pool)?;
    let description = normalize_version_description(
        input
            .description
            .ok_or_else(|| error(400, "description is required"))?,
    )?;
    // Check ownership in the mutation as well; a version ID alone is never authority.
    let row = diesel::sql_query(
        "UPDATE trace_versions v SET description=$4 FROM traces t
         WHERE v.trace_id=$1 AND v.id=$2 AND t.id=v.trace_id AND t.user_id=$3 RETURNING v.*",
    )
    .bind::<SqlUuid, _>(trace)
    .bind::<SqlUuid, _>(version)
    .bind::<SqlUuid, _>(owner)
    .bind::<Nullable<Text>, _>(description)
    .get_result(&mut pool.get()?)?;
    Ok(Json(row))
}
pub async fn get_trace_versions(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(trace): Path<Uuid>,
    Query(page): Query<PaginationParams>,
) -> Result<Json<PaginatedResponse<TraceVersion>>, PpdcError> {
    require_trace_owner(
        trace,
        session.user_id.ok_or_else(PpdcError::unauthorized)?,
        &pool,
    )?;
    let page = page.validate()?;
    let mut conn = pool.get()?;
    let total = diesel::sql_query("SELECT COUNT(*) FROM trace_versions WHERE trace_id=$1")
        .bind::<SqlUuid, _>(trace)
        .get_result::<Count>(&mut conn)?
        .count;
    let items=diesel::sql_query("SELECT * FROM trace_versions WHERE trace_id=$1 ORDER BY created_at DESC,id DESC LIMIT $2 OFFSET $3")
        .bind::<SqlUuid,_>(trace).bind::<BigInt,_>(page.limit).bind::<BigInt,_>(page.offset).load(&mut conn)?;
    Ok(Json(PaginatedResponse::new(items, page, total)))
}
pub async fn get_trace_version(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path((trace, version)): Path<(Uuid, Uuid)>,
) -> Result<Json<TraceVersion>, PpdcError> {
    require_trace_owner(
        trace,
        session.user_id.ok_or_else(PpdcError::unauthorized)?,
        &pool,
    )?;
    Ok(Json(
        diesel::sql_query("SELECT * FROM trace_versions WHERE trace_id=$1 AND id=$2")
            .bind::<SqlUuid, _>(trace)
            .bind::<SqlUuid, _>(version)
            .get_result(&mut pool.get()?)?,
    ))
}

#[derive(QueryableByName)]
pub struct PostDistributionMeta {
    #[diesel(sql_type=SqlUuid)]
    pub id: Uuid,
    #[diesel(sql_type=Nullable<SqlUuid>)]
    pub last_distribution_event_id: Option<Uuid>,
    #[diesel(sql_type=Nullable<Timestamp>)]
    pub last_distribution_at: Option<NaiveDateTime>,
    #[diesel(sql_type=Text)]
    pub notification_mode: String,
    #[diesel(sql_type=Array<SqlUuid>)]
    pub notification_user_ids: Vec<Uuid>,
}
impl PostDistributionMeta {
    pub fn apply(&self, post: &mut Post) {
        post.last_distribution_event_id = self.last_distribution_event_id;
        post.last_distribution_at = self.last_distribution_at;
        if post.status == super::PostStatus::Published {
            post.notification_mode = PostNotificationMode::from_db(&self.notification_mode);
            post.notification_user_ids = self.notification_user_ids.clone();
        }
    }
}
pub fn metadata(
    ids: &[Uuid],
    conn: &mut PgConnection,
) -> Result<std::collections::HashMap<Uuid, PostDistributionMeta>, PpdcError> {
    Ok(diesel::sql_query(
        "SELECT p.id,p.last_distribution_event_id,p.last_distribution_at,COALESCE(e.notification_mode,p.notification_mode) AS notification_mode,
        COALESCE(e.notification_user_ids,p.notification_user_ids) AS notification_user_ids
        FROM posts p LEFT JOIN post_distribution_events e ON e.id=p.last_distribution_event_id WHERE p.id=ANY($1)",
    )
    .bind::<Array<SqlUuid>, _>(ids)
    .load::<PostDistributionMeta>(conn)?
    .into_iter()
    .map(|r| (r.id, r))
    .collect())
}

#[cfg(test)]
mod tests;
