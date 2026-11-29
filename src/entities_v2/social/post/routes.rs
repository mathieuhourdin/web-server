use axum::{
    debug_handler,
    extract::{Extension, Json, Path, Query, RawQuery},
};
use std::collections::HashSet;
use uuid::Uuid;

use crate::db::DbPool;
use crate::entities_v2::{
    album::Album,
    document::{Document, DocumentStatus},
    error::{ErrorType, PpdcError},
    journal::Journal,
    notification,
    platform_infra::mailer::{self, NewOutboundEmail, OutboundEmail, OutboundEmailProvider},
    post_grant::PostGrant,
    session::Session,
    source_projection::SourceProjection,
    trace::{Trace, TraceType},
    trace_attachment::TraceAttachment,
    trace_mention::TraceMention,
    user::{User, UserPrincipalType},
    user_block::UserBlock,
    user_post_state::{PostSeenByUser, UserPostState},
};
use crate::environment;
use crate::pagination::{PaginatedResponse, PaginationParams};
use chrono::Utc;
use serde::Deserialize;

use super::model::{
    FeedPostResponse, NewPost, NewPostDto, Post, PostInteractionType, PostStatus, PostType,
};
use super::persist::ensure_source_permits_published_post;

#[derive(Deserialize)]
pub struct PostFiltersQuery {
    pub is_external: Option<bool>,
    pub resource_type: Option<String>, // Legacy fallback mapped to post_type
    pub user_id: Option<Uuid>,
    pub journal_id: Option<Uuid>,
    pub status: Option<PostStatus>,
    pub seen: Option<bool>,
    pub limit: Option<i64>,
}

#[derive(Deserialize)]
pub struct UserPostsQuery {
    #[serde(flatten)]
    pub pagination: PaginationParams,
}

#[derive(Deserialize)]
pub struct FeedPostsQuery {
    #[serde(flatten)]
    pub pagination: PaginationParams,
}

#[derive(Deserialize)]
pub struct JournalPostsQuery {
    #[serde(flatten)]
    pub pagination: PaginationParams,
}

#[derive(Deserialize)]
pub struct DraftPostsQuery {
    #[serde(flatten)]
    pub pagination: PaginationParams,
}

#[derive(Deserialize)]
pub struct PutTracePostDto {
    #[serde(flatten)]
    pub notifications: super::notifications::NotificationOptions,
    #[serde(
        rename = "audience_role",
        default,
        deserialize_with = "super::model::reject_removed_audience_role"
    )]
    pub removed_audience_role: (),
    pub post_type: Option<PostType>,
    pub interaction_type: Option<PostInteractionType>,
    pub publishing_date: Option<Option<chrono::NaiveDateTime>>,
    pub status: Option<PostStatus>,
}

#[derive(Deserialize)]
pub struct PutSourceRecordPostDto {
    #[serde(flatten)]
    pub notifications: super::notifications::NotificationOptions,
    #[serde(
        rename = "audience_role",
        default,
        deserialize_with = "super::model::reject_removed_audience_role"
    )]
    pub removed_audience_role: (),
    pub publishing_date: Option<Option<chrono::NaiveDateTime>>,
    pub status: Option<PostStatus>,
    pub post_type: Option<PostType>,
    pub interaction_type: Option<PostInteractionType>,
}

#[derive(Deserialize)]
pub struct UpdatePostDto {
    #[serde(flatten)]
    pub notifications: super::notifications::NotificationOptions,
    #[serde(
        rename = "audience_role",
        default,
        deserialize_with = "super::model::reject_removed_audience_role"
    )]
    pub removed_audience_role: (),
    pub source_trace_id: Option<Option<Uuid>>,
    pub source_document_id: Option<Option<Uuid>>,
    pub source_album_id: Option<Option<Uuid>>,
    pub post_type: Option<PostType>,
    pub interaction_type: Option<PostInteractionType>,
    pub publishing_date: Option<Option<chrono::NaiveDateTime>>,
    pub status: Option<PostStatus>,
}

pub(crate) fn enqueue_post_published_notification_emails(
    post: &Post,
    excluded_recipient_ids: &[Uuid],
    pool: &DbPool,
) -> Result<Vec<Uuid>, PpdcError> {
    if post.status != PostStatus::Published
        || post.notification_mode == super::notifications::PostNotificationMode::None
    {
        return Ok(vec![]);
    }
    const POST_PUBLISHED_EMAIL_REASON: &str = "POST_PUBLISHED";
    const POST_PUBLISHED_INSTANT_EMAIL_MAX_PER_24H: i64 = 2;

    let Some(trace_id) = post.source_trace_id else {
        return Ok(vec![]);
    };

    let trace = Trace::find_full_trace(trace_id, pool)?;
    let Some(journal_id) = trace.journal_id else {
        return Ok(vec![]);
    };

    let journal = Journal::find_full(journal_id, pool)?;
    if journal.is_encrypted {
        return Ok(vec![]);
    }

    let owner = User::find(&post.user_id, pool)?;
    let recipient_ids = super::distribution_event::eligible_recipients(post, pool)?;
    let recipients = User::find_many(&recipient_ids, pool)?;
    let journal_url = mailer::trace_url(trace.id);
    let owner_display_name = owner.display_name();
    let scheduled_at = Some(Utc::now().naive_utc());
    let mut email_ids = Vec::new();

    for recipient in recipients.into_iter().filter(|recipient| {
        recipient.id != owner.id
            && !excluded_recipient_ids.contains(&recipient.id)
            && recipient.principal_type == UserPrincipalType::Human
            && !recipient.email.trim().is_empty()
            && recipient.allows_instant_shared_journal_activity_email()
    }) {
        let recent_sent_count = OutboundEmail::count_recent_sent_for_recipient_and_reason(
            recipient.id,
            POST_PUBLISHED_EMAIL_REASON,
            24,
            pool,
        )?;
        if recent_sent_count >= POST_PUBLISHED_INSTANT_EMAIL_MAX_PER_24H {
            continue;
        }

        let template = mailer::shared_trace_finalized_email(
            &recipient.display_name(),
            &owner_display_name,
            &journal.title,
            &journal_url,
            trace.effective_datetime(),
            &trace.content,
        );
        let email = NewOutboundEmail::new(
            Some(recipient.id),
            POST_PUBLISHED_EMAIL_REASON.to_string(),
            Some("POST_DISTRIBUTION_EVENT".to_string()),
            post.last_distribution_event_id,
            recipient.email.clone(),
            environment::get_resend_from_email(),
            template.subject,
            template.text_body,
            template.html_body,
            OutboundEmailProvider::Resend,
            scheduled_at,
        )
        .create(pool)?;
        super::distribution_event::record_email(post, recipient.id, email.id, pool)?;
        email_ids.push(email.id);
    }

    Ok(email_ids)
}

pub(crate) fn dispatch_post_published_notification_emails(
    post: &Post,
    excluded_recipient_ids: &[Uuid],
    pool: &DbPool,
) {
    match enqueue_post_published_notification_emails(post, excluded_recipient_ids, pool) {
        Ok(email_ids) if !email_ids.is_empty() => {
            let pool_for_task = pool.clone();
            tokio::spawn(async move {
                let _ = mailer::process_pending_emails(email_ids, &pool_for_task).await;
            });
        }
        Ok(_) => {}
        Err(err) => {
            tracing::warn!(
                target: "mailer",
                "post_publish_email_enqueue_failed post_id={} message={}",
                post.id,
                err.message
            );
        }
    }
}

pub(crate) fn dispatch_post_published_notifications(post: &Post, pool: &DbPool) {
    let Some(id) = post.last_distribution_event_id else {
        return;
    };
    let result = super::distribution_event::find(id, pool)
        .and_then(|event| super::distribution_event::dispatch(&event, pool));
    if let Err(err) = result {
        tracing::warn!(target:"notification",post_id=%post.id,error=%err.message,"distribution_event_dispatch_failed");
    }
}

pub(crate) fn dispatch_claimed_distribution_notifications(post: &Post, pool: &DbPool) {
    let trace = post
        .source_trace_id
        .and_then(|id| Trace::find_full_trace(id, pool).ok());
    let mut reshare_author = None;
    if let Some(trace) = trace
        .as_ref()
        .filter(|trace| trace.trace_type == TraceType::UserTrace && trace.user_id != post.user_id)
    {
        match super::distribution_event::is_first_dispatch_for_post(post, pool) {
            Ok(true) => {
                reshare_author = Some(trace.user_id);
                notification::spawn_trace_reshared_push(
                    post.id,
                    trace.id,
                    post.user_id,
                    trace.user_id,
                    pool.clone(),
                );
            }
            Ok(false) => {}
            Err(err) => tracing::warn!(
                target: "notification", post_id = %post.id, error = %err.message,
                "trace_reshare_first_event_lookup_failed"
            ),
        }
    }
    // The publisher's selection controls the reshare audience, not the author's alert.
    if post.notification_mode == super::notifications::PostNotificationMode::None {
        return;
    }
    // Mentions belong to authored content, not each subsequent publication.
    let mentioned_user_ids = post
        .source_trace_id
        .filter(|_| {
            trace
                .as_ref()
                .is_some_and(|trace| trace.user_id == post.user_id)
        })
        .and_then(|trace_id| TraceMention::find_active_user_ids_for_trace(trace_id, pool).ok())
        .unwrap_or_default();
    let mut audience_exclusions = mentioned_user_ids.clone();
    audience_exclusions.extend(reshare_author);
    notification::spawn_post_published_push_notification(
        post.clone(),
        audience_exclusions,
        pool.clone(),
    );
    if trace
        .as_ref()
        .is_some_and(|trace| trace.user_id == post.user_id)
    {
        dispatch_trace_mention_notifications(post, &mentioned_user_ids, pool);
    }
}

fn enqueue_trace_mention_notification_emails(
    post: &Post,
    recipient_ids: &[Uuid],
    pool: &DbPool,
) -> Result<Vec<Uuid>, PpdcError> {
    const TRACE_MENTION_EMAIL_REASON: &str = "TRACE_MENTION";

    let Some(trace_id) = post.source_trace_id else {
        return Ok(vec![]);
    };
    let trace = Trace::find_full_trace(trace_id, pool)?;
    let Some(journal_id) = trace.journal_id else {
        return Ok(vec![]);
    };
    let journal = Journal::find_full(journal_id, pool)?;
    if journal.is_encrypted {
        return Ok(vec![]);
    }

    let owner = User::find(&post.user_id, pool)?;
    let recipients = User::find_many(recipient_ids, pool)?;
    let journal_url = mailer::trace_url(trace.id);
    let owner_display_name = owner.display_name();
    let scheduled_at = Some(Utc::now().naive_utc());
    let mut email_ids = Vec::new();

    for recipient in recipients.into_iter().filter(|recipient| {
        recipient.id != owner.id
            && recipient.principal_type == UserPrincipalType::Human
            && !recipient.email.trim().is_empty()
            && recipient.allows_instant_shared_journal_activity_email()
    }) {
        let template = mailer::trace_mention_email(
            &recipient.display_name(),
            &owner_display_name,
            &journal.title,
            &journal_url,
            trace.effective_datetime(),
            &trace.content,
        );
        let email = NewOutboundEmail::new(
            Some(recipient.id),
            TRACE_MENTION_EMAIL_REASON.to_string(),
            Some("POST".to_string()),
            Some(post.id),
            recipient.email,
            environment::get_resend_from_email(),
            template.subject,
            template.text_body,
            template.html_body,
            OutboundEmailProvider::Resend,
            scheduled_at,
        )
        .create(pool)?;
        email_ids.push(email.id);
    }
    Ok(email_ids)
}

pub(crate) fn dispatch_trace_mention_notifications(
    post: &Post,
    candidate_recipient_ids: &[Uuid],
    pool: &DbPool,
) {
    let Some(trace_id) = post.source_trace_id else {
        return;
    };
    if post.status != PostStatus::Published
        || candidate_recipient_ids.is_empty()
        || post.notification_mode == super::notifications::PostNotificationMode::None
    {
        return;
    }

    let unnotified = match TraceMention::find_unnotified_active_user_ids_for_trace(trace_id, pool) {
        Ok(ids) => ids.into_iter().collect::<HashSet<_>>(),
        Err(err) => {
            tracing::warn!(
                target: "notification",
                post_id = %post.id,
                trace_id = %trace_id,
                error = %err.message,
                "trace_mention_unnotified_lookup_failed"
            );
            return;
        }
    };
    let readable = match PostGrant::find_active_recipient_user_ids_for_post(post, pool) {
        Ok(ids) => ids.into_iter().collect::<HashSet<_>>(),
        Err(err) => {
            tracing::warn!(
                target: "notification",
                post_id = %post.id,
                trace_id = %trace_id,
                error = %err.message,
                "trace_mention_recipient_lookup_failed"
            );
            return;
        }
    };
    let active_mentions = match TraceMention::find_active_user_ids_for_trace(trace_id, pool) {
        Ok(ids) => ids.into_iter().collect::<HashSet<_>>(),
        Err(err) => {
            tracing::warn!(
                target: "notification",
                post_id = %post.id,
                trace_id = %trace_id,
                error = %err.message,
                "trace_mention_lookup_failed"
            );
            return;
        }
    };
    let blocked = match UserBlock::blocked_user_ids_in_either_direction(post.user_id, pool) {
        Ok(ids) => ids,
        Err(err) => {
            tracing::warn!(
                target: "notification",
                post_id = %post.id,
                trace_id = %trace_id,
                error = %err.message,
                "trace_mention_block_lookup_failed"
            );
            return;
        }
    };
    let recipient_ids = candidate_recipient_ids
        .iter()
        .copied()
        .filter(|user_id| {
            post.notification_allows(*user_id)
                && unnotified.contains(user_id)
                && !blocked.contains(user_id)
                && (readable.contains(user_id) || active_mentions.contains(user_id))
        })
        .collect::<Vec<_>>();
    if recipient_ids.is_empty() {
        return;
    }

    notification::spawn_trace_mention_push_notification(
        post.clone(),
        recipient_ids.clone(),
        pool.clone(),
    );
    match enqueue_trace_mention_notification_emails(post, &recipient_ids, pool) {
        Ok(email_ids) if !email_ids.is_empty() => {
            let pool_for_task = pool.clone();
            tokio::spawn(async move {
                let _ = mailer::process_pending_emails(email_ids, &pool_for_task).await;
            });
        }
        Ok(_) => {}
        Err(err) => tracing::warn!(
            target: "mailer",
            post_id = %post.id,
            trace_id = %trace_id,
            error = %err.message,
            "trace_mention_email_enqueue_failed"
        ),
    }
    if let Err(err) = TraceMention::mark_notified(trace_id, &recipient_ids, pool) {
        tracing::warn!(
            target: "notification",
            post_id = %post.id,
            trace_id = %trace_id,
            error = %err.message,
            "trace_mention_mark_notified_failed"
        );
    }
}

fn apply_source_backed_projection(post: &mut Post, projection: &SourceProjection) {
    if matches!(post.post_type, PostType::Idea) {
        post.post_type = projection.default_post_type;
    }
}

#[debug_handler]
pub async fn get_posts_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    RawQuery(raw_query): RawQuery,
    Query(filters): Query<PostFiltersQuery>,
) -> Result<Json<PaginatedResponse<Post>>, PpdcError> {
    let viewer_user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let pagination = PaginationParams::from_parts(Some(0), filters.limit).validate()?;
    let interaction_type =
        crate::pagination::parse_repeated_query_param(raw_query.as_deref(), "interaction_type")?;
    let post_type =
        crate::pagination::parse_repeated_query_param(raw_query.as_deref(), "post_type")?;
    let (posts, total) = Post::find_filtered_paginated(
        viewer_user_id,
        interaction_type,
        post_type,
        filters.resource_type,
        filters.is_external,
        filters.user_id,
        filters.journal_id,
        filters.status.or(Some(PostStatus::Published)),
        filters.seen,
        pagination.offset,
        pagination.limit,
        &pool,
    )?;
    Ok(Json(PaginatedResponse::new(posts, pagination, total)))
}

#[debug_handler]
pub async fn get_post_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
) -> Result<Json<Post>, PpdcError> {
    let viewer_user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let post = Post::find_full(id, &pool)?;
    if post.user_id != viewer_user_id && post.status != PostStatus::Published {
        return Err(PpdcError::new(
            404,
            ErrorType::ApiError,
            "Post not found".to_string(),
        ));
    }
    if !PostGrant::user_can_read_post(&post, viewer_user_id, &pool)? {
        return Err(PpdcError::new(
            404,
            ErrorType::ApiError,
            "Post not found".to_string(),
        ));
    }
    Ok(Json(post))
}

#[debug_handler]
pub async fn get_post_attachments_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<crate::entities_v2::trace_attachment::TraceAttachmentReadableView>>, PpdcError>
{
    let viewer_user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let post = Post::find_full(id, &pool)?;
    let attachments = TraceAttachment::find_visible_for_post(&post, viewer_user_id, &pool)?;
    Ok(Json(attachments))
}

#[debug_handler]
pub async fn get_post_seen_by_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<PostSeenByUser>>, PpdcError> {
    let owner_user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let seen_by = UserPostState::find_seen_by_for_post(owner_user_id, id, &pool)?;
    Ok(Json(seen_by))
}

#[debug_handler]
pub async fn get_feed_posts_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Query(params): Query<FeedPostsQuery>,
) -> Result<Json<PaginatedResponse<FeedPostResponse>>, PpdcError> {
    let viewer_user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let pagination = params.pagination.validate()?;
    let (posts, total) =
        Post::find_feed_paginated(viewer_user_id, pagination.offset, pagination.limit, &pool)?;
    Ok(Json(PaginatedResponse::new(posts, pagination, total)))
}

#[debug_handler]
pub async fn get_user_posts_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(user_id): Path<Uuid>,
    RawQuery(raw_query): RawQuery,
    Query(params): Query<UserPostsQuery>,
) -> Result<Json<PaginatedResponse<Post>>, PpdcError> {
    let viewer_user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let pagination = params.pagination.validate()?;
    let interaction_type =
        crate::pagination::parse_repeated_query_param(raw_query.as_deref(), "interaction_type")?;
    let post_type =
        crate::pagination::parse_repeated_query_param(raw_query.as_deref(), "post_type")?;
    let (posts, total) = Post::find_for_user_filtered_paginated(
        viewer_user_id,
        user_id,
        interaction_type,
        post_type,
        pagination.offset,
        pagination.limit,
        &pool,
    )?;
    Ok(Json(PaginatedResponse::new(posts, pagination, total)))
}

#[debug_handler]
pub async fn get_journal_posts_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(journal_id): Path<Uuid>,
    Query(params): Query<JournalPostsQuery>,
) -> Result<Json<PaginatedResponse<Post>>, PpdcError> {
    let viewer_user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let journal = Journal::find_full(journal_id, &pool)?;
    if !journal.user_can_read(viewer_user_id, &pool)? {
        return Err(PpdcError::unauthorized());
    }
    let pagination = params.pagination.validate()?;
    let (posts, total) = Post::find_for_journal_paginated(
        viewer_user_id,
        journal_id,
        pagination.offset,
        pagination.limit,
        &pool,
    )?;
    Ok(Json(PaginatedResponse::new(posts, pagination, total)))
}

#[debug_handler]
pub async fn get_trace_post_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(trace_id): Path<Uuid>,
) -> Result<Json<Option<Post>>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let trace = Trace::find_full_trace(trace_id, &pool)?;
    let post = Post::find_for_trace_and_publisher(trace_id, user_id, &pool)?;
    if post.is_none() && !trace.user_can_publish(user_id, &pool)? {
        return Err(PpdcError::unauthorized());
    }
    Ok(Json(post))
}

#[debug_handler]
pub async fn get_document_post_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(document_id): Path<Uuid>,
) -> Result<Json<Option<Post>>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let document = Document::find_full(document_id, &pool)?;
    if document.owner_user_id != user_id {
        return Err(PpdcError::unauthorized());
    }

    Ok(Json(Post::find_for_document(document_id, &pool)?))
}

#[debug_handler]
pub async fn get_album_post_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(album_id): Path<Uuid>,
) -> Result<Json<Option<Post>>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let album = Album::find(album_id, &pool)?;
    if album.owner_user_id != user_id {
        return Err(PpdcError::unauthorized());
    }

    Ok(Json(Post::find_for_album(album_id, &pool)?))
}

#[debug_handler]
pub async fn get_post_drafts_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Query(params): Query<DraftPostsQuery>,
) -> Result<Json<PaginatedResponse<Post>>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let pagination = params.pagination.validate()?;
    let (posts, total) =
        Post::find_drafts_for_user_paginated(user_id, pagination.offset, pagination.limit, &pool)?;
    Ok(Json(PaginatedResponse::new(posts, pagination, total)))
}

#[debug_handler]
pub async fn put_trace_post_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(trace_id): Path<Uuid>,
    Json(payload): Json<PutTracePostDto>,
) -> Result<Json<Post>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let trace = Trace::find_full_trace(trace_id, &pool)?;
    let existing_post = Post::find_for_trace_and_publisher(trace_id, user_id, &pool)?;
    let requested_status = payload
        .status
        .or_else(|| existing_post.as_ref().map(|post| post.status))
        .unwrap_or(PostStatus::Draft);
    // Revoked publishers may still archive their own publication.
    if !(requested_status == PostStatus::Archived && existing_post.is_some())
        && !trace.user_can_publish(user_id, &pool)?
    {
        return Err(PpdcError::unauthorized());
    }

    let mut post = if let Some(existing_post) = existing_post {
        existing_post
    } else {
        let post = NewPost {
            source_trace_id: Some(trace_id),
            source_document_id: None,
            source_album_id: None,
            post_type: PostType::Idea,
            interaction_type: PostInteractionType::Output,
            user_id,
            publishing_date: None,
            status: PostStatus::Draft,
        }
        .create(&pool)?;
        post
    };

    let previous_status = post.status;
    post.source_trace_id = Some(trace_id);
    post.source_document_id = None;
    post.source_album_id = None;

    if let Some(publishing_date) = payload.publishing_date {
        post.publishing_date = publishing_date;
    }
    if let Some(interaction_type) = payload.interaction_type {
        post.interaction_type = interaction_type;
    }
    if let Some(post_type) = payload.post_type {
        post.post_type = post_type;
    }
    if let Some(status) = payload.status {
        post.status = status;
    }
    if post.status == PostStatus::Published {
        ensure_source_permits_published_post(trace.status.permits_published_post())?;
        if !trace.user_can_publish(user_id, &pool)? {
            return Err(PpdcError::unauthorized());
        }
    }
    if previous_status != PostStatus::Published
        && post.status == PostStatus::Published
        && post.publishing_date.is_none()
    {
        post.publishing_date = Some(Utc::now().naive_utc());
    }

    post.apply_notification_options(payload.notifications, &pool)?;
    let post = post.update(&pool)?;
    if previous_status != PostStatus::Published && post.status == PostStatus::Published {
        dispatch_post_published_notifications(&post, &pool);
    }
    Ok(Json(post))
}

#[debug_handler]
pub async fn delete_trace_post_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(trace_id): Path<Uuid>,
) -> Result<Json<Post>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let post = Post::find_for_trace_and_publisher(trace_id, user_id, &pool)?.ok_or_else(|| {
        PpdcError::new(
            404,
            ErrorType::ApiError,
            "Trace has no post for this publisher".to_string(),
        )
    })?;
    let deleted_post = post.delete_draft_trace_post(&pool)?;
    Ok(Json(deleted_post))
}

#[debug_handler]
pub async fn post_post_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Json(payload): Json<NewPostDto>,
) -> Result<Json<Post>, PpdcError> {
    if payload.source_trace_id.is_some()
        || payload.source_document_id.is_some()
        || payload.source_album_id.is_some()
    {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "POST /posts only supports custom posts without trace, document or album linkage"
                .to_string(),
        ));
    }
    let options = payload.notifications.clone();
    // A new custom post has no grants yet. Prepare it first, then add grants and publish.
    if options.notification_mode == Some(super::notifications::PostNotificationMode::Selected)
        || options
            .notification_user_ids
            .as_ref()
            .is_some_and(|ids| !ids.is_empty())
    {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Create a draft post and its grants before selecting notification recipients"
                .to_string(),
        ));
    }
    let mut new_post = NewPost::new(payload, session.user_id.unwrap());
    let requested_status = new_post.status;
    new_post.status = PostStatus::Draft;
    let mut post = new_post.create(&pool)?;
    post.apply_notification_options(options, &pool)?;
    post.status = requested_status;
    let post = post.update(&pool)?;
    if post.status == PostStatus::Published {
        dispatch_post_published_notifications(&post, &pool);
    }
    Ok(Json(post))
}

#[debug_handler]
pub async fn put_post_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
    Json(payload): Json<UpdatePostDto>,
) -> Result<Json<Post>, PpdcError> {
    let mut post = Post::find_full(id, &pool)?;
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    if post.user_id != user_id {
        return Err(PpdcError::unauthorized());
    }
    if payload.source_trace_id.is_some()
        || payload.source_document_id.is_some()
        || payload.source_album_id.is_some()
    {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Use dedicated source routes to manage trace, document or album linkage".to_string(),
        ));
    }
    if post.source_trace_id.is_some()
        || post.source_document_id.is_some()
        || post.source_album_id.is_some()
    {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Use dedicated source routes to update trace-backed, document-backed or album-backed posts"
                .to_string(),
        ));
    }
    let previous_status = post.status;
    if let Some(publishing_date) = payload.publishing_date {
        post.publishing_date = publishing_date;
    }
    if let Some(interaction_type) = payload.interaction_type {
        post.interaction_type = interaction_type;
    }
    if let Some(post_type) = payload.post_type {
        post.post_type = post_type;
    }
    if let Some(status) = payload.status {
        post.status = status;
    }
    if previous_status != PostStatus::Published
        && post.status == PostStatus::Published
        && post.publishing_date.is_none()
    {
        post.publishing_date = Some(Utc::now().naive_utc());
    }
    post.apply_notification_options(payload.notifications, &pool)?;
    let post = post.update(&pool)?;

    if previous_status != PostStatus::Published && post.status == PostStatus::Published {
        dispatch_post_published_notifications(&post, &pool);
    }

    Ok(Json(post))
}

#[debug_handler]
pub async fn put_document_post_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(document_id): Path<Uuid>,
    Json(payload): Json<PutSourceRecordPostDto>,
) -> Result<Json<Post>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let document = Document::find_full(document_id, &pool)?;
    if document.owner_user_id != user_id {
        return Err(PpdcError::unauthorized());
    }
    if document.status == DocumentStatus::Archived {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Archived documents cannot be published".to_string(),
        ));
    }

    let mut post = if let Some(existing_post) = Post::find_for_document(document_id, &pool)? {
        existing_post
    } else {
        let projection = SourceProjection::from_document(&document);
        NewPost {
            source_trace_id: None,
            source_document_id: Some(document_id),
            source_album_id: None,
            post_type: projection.default_post_type,
            interaction_type: PostInteractionType::Output,
            user_id,
            publishing_date: None,
            status: PostStatus::Draft,
        }
        .create(&pool)?
    };
    if post.user_id != user_id {
        return Err(PpdcError::unauthorized());
    }

    let previous_status = post.status;
    post.source_trace_id = None;
    post.source_document_id = Some(document_id);
    post.source_album_id = None;
    let projection = SourceProjection::from_document(&document);
    apply_source_backed_projection(&mut post, &projection);

    if let Some(publishing_date) = payload.publishing_date {
        post.publishing_date = publishing_date;
    }
    if let Some(interaction_type) = payload.interaction_type {
        post.interaction_type = interaction_type;
    }
    if let Some(post_type) = payload.post_type {
        post.post_type = post_type;
    }
    if let Some(status) = payload.status {
        post.status = status;
    }
    if previous_status != PostStatus::Published
        && post.status == PostStatus::Published
        && post.publishing_date.is_none()
    {
        post.publishing_date = Some(Utc::now().naive_utc());
    }

    post.apply_notification_options(payload.notifications, &pool)?;
    let post = post.update(&pool)?;
    if previous_status != PostStatus::Published && post.status == PostStatus::Published {
        dispatch_post_published_notifications(&post, &pool);
    }
    Ok(Json(post))
}

#[debug_handler]
pub async fn put_album_post_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(album_id): Path<Uuid>,
    Json(payload): Json<PutSourceRecordPostDto>,
) -> Result<Json<Post>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let album = Album::find(album_id, &pool)?;
    if album.owner_user_id != user_id {
        return Err(PpdcError::unauthorized());
    }

    let mut post = if let Some(existing_post) = Post::find_for_album(album_id, &pool)? {
        existing_post
    } else {
        let projection = SourceProjection::from_album(&album);
        NewPost {
            source_trace_id: None,
            source_document_id: None,
            source_album_id: Some(album_id),
            post_type: projection.default_post_type,
            interaction_type: PostInteractionType::Output,
            user_id,
            publishing_date: None,
            status: PostStatus::Draft,
        }
        .create(&pool)?
    };
    if post.user_id != user_id {
        return Err(PpdcError::unauthorized());
    }

    let previous_status = post.status;
    post.source_trace_id = None;
    post.source_document_id = None;
    post.source_album_id = Some(album_id);
    let projection = SourceProjection::from_album(&album);
    apply_source_backed_projection(&mut post, &projection);

    if let Some(publishing_date) = payload.publishing_date {
        post.publishing_date = publishing_date;
    }
    if let Some(interaction_type) = payload.interaction_type {
        post.interaction_type = interaction_type;
    }
    if let Some(post_type) = payload.post_type {
        post.post_type = post_type;
    }
    if let Some(status) = payload.status {
        post.status = status;
    }
    if post.status == PostStatus::Published {
        ensure_source_permits_published_post(album.completion_status.permits_published_post())?;
    }
    if previous_status != PostStatus::Published
        && post.status == PostStatus::Published
        && post.publishing_date.is_none()
    {
        post.publishing_date = Some(Utc::now().naive_utc());
    }

    post.apply_notification_options(payload.notifications, &pool)?;
    let post = post.update(&pool)?;
    if previous_status != PostStatus::Published && post.status == PostStatus::Published {
        dispatch_post_published_notifications(&post, &pool);
    }
    Ok(Json(post))
}
