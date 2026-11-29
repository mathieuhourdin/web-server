use axum::{
    debug_handler,
    extract::{Extension, Json, Multipart, Path, Query},
};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

use crate::db::DbPool;
use crate::entities_v2::records::trace_source_asset::{
    TraceSourceAsset, TraceSourceAssetReadableView,
};
use crate::entities_v2::trace_mention::{TraceMention, TraceMentionInput};
use crate::entities_v2::{
    document::{Document, DocumentContentSource, DocumentRole, NewDocumentDto},
    error::{ErrorType, PpdcError},
    journal::{Journal, JournalStatus, JournalType},
    landscape_analysis::LandscapeAnalysis,
    lens::Lens,
    message::{
        routes::{is_service_mentor, resolve_reply_context, MessageContextIds},
        ConversationSummary, Message, MessageAttachment, MessageAttachmentType,
        MessageProcessingState, MessageType, NewMessage,
    },
    notification,
    platform_infra::{
        ai_usage_guard::{ensure_ai_usage_allowed, AiUsageKind},
        asset::{
            upload_asset_for_user, upload_image_asset_for_user_from_multipart, Asset,
            AssetUploadResponse,
        },
        usage_event::{create_usage_event, UsageEventType},
    },
    post::{Post, PostStatus},
    session::Session,
    trace_attachment::{
        NewTraceAttachment, TraceAttachment, TraceAttachmentReadableView,
        TraceAttachmentWithDocument,
    },
    user::{ensure_user_has_any_lens, User},
    user_post_state::{PostSeenByPreview, PostSeenByUser, UserPostState, SEEN_BY_PREVIEW_LIMIT},
};
use crate::pagination::{PaginatedResponse, PaginationParams, ValidatedPagination};
use crate::work_analyzer;

use super::{
    enums::{TraceComplementAudienceMode, TraceSharingSensitivity, TraceStatus, TraceType},
    llm_qualify,
    model::{
        NewTrace, PatchTraceDto, Trace, TraceContentImage, TraceDetailView, TraceListItem,
        TraceReadableView, UpdateTraceDto,
    },
};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
pub struct TraceMessagesQuery {
    #[serde(flatten)]
    pub pagination: PaginationParams,
    #[serde(alias = "partner_user_id")]
    pub conversation_user_id: Option<Uuid>,
}

#[derive(Deserialize)]
pub struct JournalTracesQuery {
    #[serde(flatten)]
    pub pagination: PaginationParams,
    pub sharing_sensitivity: Option<TraceSharingSensitivity>,
    pub status: Option<TraceStatus>,
    pub seen: Option<bool>,
    pub until_trace_id: Option<Uuid>,
    #[serde(default)]
    pub include_seen_by_preview: bool,
}

#[derive(Deserialize)]
pub struct MeTracesQuery {
    #[serde(flatten)]
    pub pagination: PaginationParams,
    pub status: Option<TraceStatus>,
    pub journal_id: Option<Uuid>,
    pub sharing_sensitivity: Option<TraceSharingSensitivity>,
    pub has_post: Option<bool>,
    pub seen: Option<bool>,
}

const JOURNAL_TRACE_POSITION_BATCH_SIZE: i64 = 20;

fn attach_content_images_to_trace_list_items(
    mut items: Vec<TraceListItem>,
    pool: &DbPool,
) -> Result<Vec<TraceListItem>, PpdcError> {
    let asset_ids = items
        .iter()
        .filter_map(|item| item.content_image_asset_id)
        .collect::<HashSet<_>>();
    let image_by_id =
        Asset::find_image_dimensions_by_ids(&asset_ids.into_iter().collect::<Vec<_>>(), pool)?
            .into_iter()
            .map(|image| {
                (
                    image.id,
                    TraceContentImage {
                        id: image.id,
                        width: image.width,
                        height: image.height,
                    },
                )
            })
            .collect::<HashMap<_, _>>();

    for item in &mut items {
        item.content_image = item
            .content_image_asset_id
            .and_then(|asset_id| image_by_id.get(&asset_id).cloned());
    }
    Ok(items)
}

fn attach_metadata_to_traces(
    mut traces: Vec<Trace>,
    viewer: Uuid,
    pool: &DbPool,
) -> Result<Vec<Trace>, PpdcError> {
    let trace_ids = traces.iter().map(|trace| trace.id).collect::<Vec<_>>();
    let mut mentions_by_trace_id = TraceMention::find_active_users_by_trace_ids(&trace_ids, pool)?;
    let mut source_assets_by_trace_id =
        TraceSourceAsset::find_readable_by_trace_ids(&trace_ids, pool)?;
    for trace in &mut traces {
        trace.mentions = mentions_by_trace_id.remove(&trace.id).unwrap_or_default();
        trace.source_assets = source_assets_by_trace_id
            .remove(&trace.id)
            .unwrap_or_default();
    }
    super::continuation::hydrate_continuations(viewer, traces.iter_mut(), pool)?;
    super::translation::hydrate_translations(viewer, traces.iter_mut(), pool)?;
    super::plume::hydrate(viewer, traces.iter_mut(), pool)?;
    crate::entities_v2::social::conversation::trace_sources::hydrate_owner(
        viewer,
        traces.iter_mut(),
        pool,
    )?;
    Ok(traces)
}

fn attach_metadata_to_trace_list_items(
    mut items: Vec<TraceListItem>,
    pool: &DbPool,
) -> Result<Vec<TraceListItem>, PpdcError> {
    let trace_ids = items
        .iter()
        .map(|item| item.source_trace_id.unwrap_or(item.id))
        .collect::<Vec<_>>();
    let mut mentions_by_trace_id = TraceMention::find_active_users_by_trace_ids(&trace_ids, pool)?;
    let source_assets_by_trace_id = TraceSourceAsset::find_readable_by_trace_ids(&trace_ids, pool)?;
    for item in &mut items {
        let source_trace_id = item.source_trace_id.unwrap_or(item.id);
        item.mentions = mentions_by_trace_id
            .remove(&source_trace_id)
            .unwrap_or_default();
        item.source_assets = source_assets_by_trace_id
            .get(&source_trace_id)
            .cloned()
            .unwrap_or_default();
    }
    Ok(items)
}

fn pagination_until_rank(rank: i64) -> ValidatedPagination {
    let limit = ((rank + JOURNAL_TRACE_POSITION_BATCH_SIZE - 1)
        / JOURNAL_TRACE_POSITION_BATCH_SIZE)
        * JOURNAL_TRACE_POSITION_BATCH_SIZE;
    ValidatedPagination { offset: 0, limit }
}

#[derive(Deserialize)]
pub struct NewTraceMessageDto {
    pub recipient_user_id: Option<Uuid>,
    pub reply_to_message_id: Option<Uuid>,
    pub title: Option<String>,
    pub content: String,
    pub message_type: Option<MessageType>,
    pub attachment_type: Option<MessageAttachmentType>,
    pub attachment: Option<MessageAttachment>,
    pub writing_thread_id: Option<Uuid>,
    #[serde(alias = "expected_version")]
    pub expected_version_integer: Option<i32>,
}

#[derive(Serialize)]
pub struct TraceMessageCreationResponse {
    pub question_message: Message,
    pub pending_reply_message: Option<Message>,
}

#[derive(Serialize)]
pub struct TraceAssetUploadResponse {
    pub trace: Trace,
    pub asset: crate::entities_v2::asset::Asset,
    pub signed_url: String,
    pub expires_at: chrono::NaiveDateTime,
}

#[derive(Serialize)]
pub struct TraceAttachmentUploadResponse {
    pub attachment: TraceAttachmentWithDocument,
    pub signed_url: String,
    pub expires_at: chrono::NaiveDateTime,
}

#[derive(Serialize)]
pub struct TraceSourceAssetUploadResponse {
    pub source_asset: TraceSourceAssetReadableView,
    pub asset: crate::entities_v2::asset::Asset,
    pub signed_url: String,
    pub expires_at: chrono::NaiveDateTime,
}

#[derive(Deserialize)]
pub struct ReorderTraceSourceAssetsDto {
    pub source_asset_ids: Vec<Uuid>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(untagged)]
pub enum CreateTraceDocumentAttachmentDto {
    ExistingDocument {
        document_id: Uuid,
        #[serde(default)]
        attachment_name: Option<String>,
    },
    NewDocument {
        #[serde(default)]
        attachment_name: Option<String>,
        document: NewDocumentDto,
    },
}

#[derive(Serialize)]
pub struct TraceSeenStateResponse {
    pub trace_id: Uuid,
    pub post_id: Uuid,
    pub first_seen_at: chrono::NaiveDateTime,
    pub last_seen_at: chrono::NaiveDateTime,
}

#[derive(Deserialize)]
pub struct CreateTraceComplementDto {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    pub content: String,
    #[serde(default)]
    pub audience_mode: TraceComplementAudienceMode,
    #[serde(default)]
    pub grantee_user_ids: Vec<Uuid>,
}

#[derive(Serialize)]
pub struct TraceComplementCreationResponse {
    pub trace: Trace,
    pub post: Post,
    pub grants: Vec<crate::entities_v2::post_grant::PostGrant>,
}

#[debug_handler]
pub async fn post_trace_complement_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(parent_trace_id): Path<Uuid>,
    Json(payload): Json<CreateTraceComplementDto>,
) -> Result<Json<TraceComplementCreationResponse>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let creation = Trace::create_complement(
        parent_trace_id,
        user_id,
        payload.title,
        payload.subtitle,
        payload.content,
        payload.audience_mode,
        &payload.grantee_user_ids,
        &pool,
    )?;
    notification::spawn_trace_complement_created_push_notification(
        parent_trace_id,
        creation.trace.id,
        pool.clone(),
    );
    Ok(Json(TraceComplementCreationResponse {
        trace: creation.trace,
        post: creation.post,
        grants: creation.grants,
    }))
}

#[debug_handler]
pub async fn get_trace_complements_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(parent_trace_id): Path<Uuid>,
    Query(params): Query<PaginationParams>,
) -> Result<Json<PaginatedResponse<Trace>>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let parent = Trace::find_full_trace(parent_trace_id, &pool)?;
    if parent.trace_type != TraceType::UserTrace {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Complements can only be listed for user traces".to_string(),
        ));
    }
    if !parent.user_can_read(user_id, &pool)? {
        return Err(PpdcError::unauthorized());
    }
    let pagination = params.validate()?;
    let (mut traces, total) = Trace::find_visible_complements_for_parent_paginated(
        parent_trace_id,
        user_id,
        parent.user_id == user_id,
        pagination.offset,
        pagination.limit,
        &pool,
    )?;
    super::translation::hydrate_translations(user_id, traces.iter_mut(), &pool)?;
    super::plume::hydrate(user_id, traces.iter_mut(), &pool)?;
    Ok(Json(PaginatedResponse::new(traces, pagination, total)))
}

#[derive(Deserialize)]
pub struct CreateJournalDraftDto {
    pub source_message_ids: Option<Vec<Uuid>>,
    #[serde(default)]
    pub writing_template_id: Option<Uuid>,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub derived_from_trace_id: Option<Uuid>,
    #[serde(default, skip_deserializing)]
    pub interaction_date: Option<chrono::NaiveDateTime>,
    #[serde(default, alias = "is_ecrypted")]
    pub is_encrypted: Option<bool>,
    #[serde(default)]
    pub encryption_metadata: Option<serde_json::Value>,
    #[serde(default)]
    #[serde(alias = "image_asset_id")]
    pub content_image_asset_id: Option<Uuid>,
    #[serde(default)]
    pub sharing_sensitivity: Option<super::enums::TraceSharingSensitivity>,
    #[serde(default)]
    pub timeout_at: Option<DateTime<Utc>>,
    pub mentioned_user_ids: Option<Vec<Uuid>>,
    pub mentions: Option<Vec<TraceMentionInput>>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct CreateFinalizedTraceDocumentAttachmentDto {
    pub document_id: Uuid,
    #[serde(default)]
    pub attachment_name: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct CreateFinalizedJournalTraceDto {
    #[serde(default)]
    pub source_message_ids: Vec<Uuid>,
    #[serde(default)]
    pub writing_template_id: Option<Uuid>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub derived_from_trace_id: Option<Uuid>,
    #[serde(default, skip_deserializing)]
    pub interaction_date: Option<chrono::NaiveDateTime>,
    #[serde(default, alias = "is_ecrypted")]
    pub is_encrypted: Option<bool>,
    #[serde(default)]
    pub encryption_metadata: Option<serde_json::Value>,
    #[serde(default)]
    #[serde(alias = "image_asset_id")]
    pub content_image_asset_id: Option<Uuid>,
    #[serde(default)]
    pub sharing_sensitivity: Option<super::enums::TraceSharingSensitivity>,
    #[serde(default)]
    pub publish_default_post: Option<bool>,
    #[serde(default)]
    pub document_attachments: Vec<CreateFinalizedTraceDocumentAttachmentDto>,
    #[serde(default)]
    pub mentioned_user_ids: Option<Vec<Uuid>>,
    pub mentions: Option<Vec<TraceMentionInput>>,
}

#[derive(Debug, Clone)]
enum MentionUpdate {
    Legacy(Vec<Uuid>),
    Rich(Vec<TraceMentionInput>),
}

impl MentionUpdate {
    fn user_ids(&self) -> Vec<Uuid> {
        match self {
            Self::Legacy(ids) => ids.clone(),
            Self::Rich(mentions) => mentions.iter().map(|mention| mention.user_id).collect(),
        }
    }
}

fn resolve_mention_update(
    mentioned_user_ids: Option<Vec<Uuid>>,
    mentions: Option<Vec<TraceMentionInput>>,
) -> Result<Option<MentionUpdate>, PpdcError> {
    match (mentioned_user_ids, mentions) {
        (Some(ids), Some(_)) if !ids.is_empty() => Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Provide either mentioned_user_ids or mentions, not both".to_string(),
        )),
        (_, Some(mentions)) => Ok(Some(MentionUpdate::Rich(mentions))),
        (Some(ids), None) => Ok(Some(MentionUpdate::Legacy(ids))),
        (None, None) => Ok(None),
    }
}

fn update_trace_with_mentions(
    trace: Trace,
    expected_version_integer: i32,
    mention_update: &MentionUpdate,
    device_id: Option<Uuid>,
    pool: &DbPool,
) -> Result<Trace, PpdcError> {
    match mention_update {
        MentionUpdate::Legacy(ids) => trace.update_from_device(
            Some(expected_version_integer),
            Some(ids),
            None,
            device_id,
            pool,
        ),
        MentionUpdate::Rich(mentions) => trace.update_from_device(
            Some(expected_version_integer),
            None,
            Some(mentions),
            device_id,
            pool,
        ),
    }
}

#[derive(Serialize)]
pub struct CreateFinalizedJournalTraceResponse {
    pub trace: Trace,
    pub attachments: Vec<TraceAttachmentWithDocument>,
    pub post: Option<Post>,
}

#[derive(Deserialize)]
pub struct ExtendTraceTimeoutDto {
    pub minutes: i64,
    #[serde(alias = "expected_version")]
    pub expected_version_integer: Option<i32>,
}

#[derive(Deserialize)]
pub struct TraceExpectedVersionQuery {
    #[serde(alias = "expected_version")]
    #[serde(alias = "version_integer")]
    pub expected_version_integer: i32,
}

fn spawn_autoplay_lens_runs_for_trace(
    user_id: Uuid,
    trace_id: Uuid,
    pool: &DbPool,
) -> Result<(), PpdcError> {
    // Finalization is valid without AI: do not create/advance lenses or enqueue work.
    if !User::find(&user_id, pool)?.allows_ai_features() {
        return Ok(());
    }
    ensure_user_has_any_lens(user_id, pool)?;
    let user_lenses = Lens::get_user_lenses(user_id, pool)?;
    for lens in user_lenses.into_iter().filter(|lens| lens.autoplay) {
        let lens = if lens.target_trace_id != Some(trace_id) {
            let lens = lens.set_target_trace(Some(trace_id), pool)?;
            let _ = lens.clone().plan_pending_analyses_for_target(pool)?;
            Lens::find_full_lens(lens.id, pool)?
        } else {
            lens
        };
        tokio::spawn(async move { work_analyzer::run_lens(lens.id).await });
    }
    Ok(())
}

fn enqueue_autoplay_lens_runs_for_trace(user_id: Uuid, trace_id: Uuid, pool: DbPool) {
    tokio::spawn(async move {
        if let Err(err) = spawn_autoplay_lens_runs_for_trace(user_id, trace_id, &pool) {
            tracing::warn!(
                target: "analysis",
                "autoplay_lens_enqueue_failed trace_id={} user_id={} message={}",
                trace_id,
                user_id,
                err.message
            );
        }
    });
}

const MAX_TRACE_TIMEOUT_HOURS: i64 = 8;

fn is_trace_timeout_expired(trace: &Trace) -> bool {
    trace.status == super::enums::TraceStatus::Draft
        && trace
            .timeout_at
            .map(|timeout_at| timeout_at <= Utc::now())
            .unwrap_or(false)
}

fn validate_timeout_at(timeout_at: DateTime<Utc>) -> Result<(), PpdcError> {
    let now = Utc::now();
    if timeout_at <= now {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "timeout_at must be in the future".to_string(),
        ));
    }

    if timeout_at > now + ChronoDuration::hours(MAX_TRACE_TIMEOUT_HOURS) {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            format!(
                "timeout_at cannot be more than {} hours in the future",
                MAX_TRACE_TIMEOUT_HOURS
            ),
        ));
    }

    Ok(())
}

fn validate_timeout_extension_minutes(minutes: i64) -> Result<(), PpdcError> {
    if minutes <= 0 {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Timeout extension minutes must be greater than 0".to_string(),
        ));
    }
    Ok(())
}

pub(crate) fn enqueue_trace_finalized_side_effects(trace: &Trace, pool: &DbPool) {
    if !trace.is_encrypted {
        enqueue_autoplay_lens_runs_for_trace(trace.user_id, trace.id, pool.clone());
    }
}

#[allow(dead_code)]
fn enqueue_trace_qualification(trace: &Trace, pool: DbPool) {
    let trace_id = trace.id;
    let trace_content = trace.content.clone();
    tokio::spawn(async move {
        match llm_qualify::qualify_trace(trace_content.as_str()).await {
            Ok(qualified) => match Trace::find_full_trace(trace_id, &pool) {
                Ok(mut trace) => {
                    trace.title = qualified.title;
                    trace.subtitle = qualified.subtitle;
                    if let Err(err) = trace.update(&pool) {
                        tracing::warn!(
                            target: "trace",
                            "trace_qualification_update_failed trace_id={} message={}",
                            trace_id,
                            err.message
                        );
                    }
                }
                Err(err) => {
                    tracing::warn!(
                        target: "trace",
                        "trace_qualification_load_failed trace_id={} message={}",
                        trace_id,
                        err.message
                    );
                }
            },
            Err(err) => {
                tracing::warn!(
                    target: "trace",
                    "trace_qualification_failed trace_id={} message={}",
                    trace_id,
                    err.message
                );
            }
        }
    });
}

async fn finalize_trace_transition(
    mut trace: Trace,
    pool: &DbPool,
    session_id: Option<Uuid>,
    auto_finalized: bool,
    expected_version_integer: Option<i32>,
    mention_update: Option<&MentionUpdate>,
) -> Result<Trace, PpdcError> {
    let timeout_at_before = trace.timeout_at;

    trace.status = super::enums::TraceStatus::Finalized;
    trace.finalized_at = Some(Utc::now().naive_utc());
    trace.timeout_at = None;

    let trace = if let Some(expected_version_integer) = expected_version_integer {
        let device_id = if !auto_finalized {
            session_id
                .map(|id| Session::find(&id, pool))
                .transpose()?
                .and_then(|s| s.device_id)
        } else {
            None
        };
        match mention_update {
            Some(mentions) => update_trace_with_mentions(
                trace,
                expected_version_integer,
                mentions,
                device_id,
                pool,
            )?,
            None => trace.update_from_device(
                Some(expected_version_integer),
                None,
                None,
                device_id,
                pool,
            )?,
        }
    } else {
        trace.update(pool)?
    };

    if let Some(journal_id) = trace.journal_id {
        let mut journal = Journal::find_full(journal_id, pool)?;
        if journal.status == JournalStatus::Active
            && journal.journal_type == JournalType::UserJournal
            && journal.current_draft_id == Some(trace.id)
        {
            let next_draft = Trace::create_blank_draft_for_journal(&journal, pool)?;
            journal.current_draft_id = Some(next_draft.id);
            let _ = journal.update(pool)?;
        }
    }

    enqueue_trace_finalized_side_effects(&trace, pool);

    if auto_finalized {
        let _ = create_usage_event(
            trace.user_id,
            session_id,
            UsageEventType::TraceTimeoutAutoFinalized,
            Some(trace.id),
            Some(serde_json::json!({
                "timeout_at": timeout_at_before,
            })),
            pool,
        );
    }

    Ok(trace)
}

async fn finalize_expired_trace_if_needed(
    trace: Trace,
    pool: &DbPool,
    session_id: Option<Uuid>,
) -> Result<Trace, PpdcError> {
    if is_trace_timeout_expired(&trace) {
        finalize_trace_transition(trace, pool, session_id, true, None, None).await
    } else {
        Ok(trace)
    }
}

pub(crate) async fn finalize_expired_drafts_for_user(
    user_id: Uuid,
    pool: &DbPool,
    session_id: Option<Uuid>,
) -> Result<(), PpdcError> {
    let expired_drafts = Trace::get_expired_drafts_for_user(user_id, pool)?;
    for trace in expired_drafts {
        let _ = finalize_trace_transition(trace, pool, session_id, true, None, None).await?;
    }
    Ok(())
}

fn find_published_trace_post(
    trace_id: Uuid,
    viewer_id: Uuid,
    pool: &DbPool,
) -> Result<Option<Post>, PpdcError> {
    let Some(post) = Post::find_readable_for_trace(trace_id, viewer_id, pool)? else {
        return Ok(None);
    };
    if post.status != PostStatus::Published {
        return Ok(None);
    }
    Ok(Some(post))
}

fn resolve_readable_source_trace(
    trace: Trace,
    user_id: Uuid,
    pool: &DbPool,
) -> Result<Trace, PpdcError> {
    let source = trace;

    if source.user_id != user_id && !source.user_can_read(user_id, pool)? {
        return Err(PpdcError::unauthorized());
    }
    Ok(source)
}

fn attach_seen_state_to_trace_list_items(
    user_id: Uuid,
    mut items: Vec<TraceListItem>,
    pool: &DbPool,
) -> Result<Vec<TraceListItem>, PpdcError> {
    crate::entities_v2::social::conversation::trace_sources::hydrate_owner(
        user_id,
        items.iter_mut(),
        pool,
    )?;
    super::continuation::hydrate_continuations(user_id, items.iter_mut(), pool)?;
    super::translation::hydrate_translations(user_id, items.iter_mut(), pool)?;
    super::plume::hydrate(user_id, items.iter_mut(), pool)?;
    let trace_ids = items.iter().map(|item| item.id).collect::<Vec<_>>();
    let last_seen_at_by_trace_id =
        UserPostState::find_last_seen_at_by_user_and_trace_ids(user_id, &trace_ids, pool)?;

    Ok(items
        .into_iter()
        .map(|mut item| {
            let seen_trace_id = item.id;
            item.last_seen_at = last_seen_at_by_trace_id.get(&seen_trace_id).copied();
            item.seen = item.last_seen_at.is_some();
            item
        })
        .collect())
}

fn attach_seen_by_preview_to_trace_list_items(
    owner_user_id: Uuid,
    items: Vec<TraceListItem>,
    pool: &DbPool,
) -> Result<Vec<TraceListItem>, PpdcError> {
    let trace_ids = items.iter().map(|item| item.id).collect::<Vec<_>>();
    let previews = UserPostState::find_seen_by_preview_by_trace_ids(
        owner_user_id,
        &trace_ids,
        SEEN_BY_PREVIEW_LIMIT,
        pool,
    )?;

    Ok(items
        .into_iter()
        .map(|mut item| {
            let seen_trace_id = item.id;
            item.seen_by_preview = Some(
                previews
                    .get(&seen_trace_id)
                    .cloned()
                    .unwrap_or_else(PostSeenByPreview::default),
            );
            item
        })
        .collect())
}

fn attach_seen_state_to_trace_readable_views(
    user_id: Uuid,
    mut items: Vec<TraceReadableView>,
    pool: &DbPool,
) -> Result<Vec<TraceReadableView>, PpdcError> {
    crate::entities_v2::social::conversation::trace_sources::hydrate_owner(
        user_id,
        items.iter_mut(),
        pool,
    )?;
    super::continuation::hydrate_continuations(user_id, items.iter_mut(), pool)?;
    super::translation::hydrate_translations(user_id, items.iter_mut(), pool)?;
    super::plume::hydrate(user_id, items.iter_mut(), pool)?;
    let trace_ids = items.iter().map(|item| item.id).collect::<Vec<_>>();
    let last_seen_at_by_trace_id =
        UserPostState::find_last_seen_at_by_user_and_trace_ids(user_id, &trace_ids, pool)?;

    Ok(items
        .into_iter()
        .map(|mut item| {
            let seen_trace_id = item.id;
            item.last_seen_at = last_seen_at_by_trace_id.get(&seen_trace_id).copied();
            item.seen = item.last_seen_at.is_some();
            item
        })
        .collect())
}

fn trace_to_readable_view(trace: Trace, include_owner_fields: bool) -> TraceReadableView {
    TraceReadableView {
        source_message_ids: if include_owner_fields {
            trace.source_message_ids
        } else {
            None
        },
        id: trace.id,
        source_trace_id: None,
        journal_id: trace.journal_id,
        version_integer: if include_owner_fields {
            Some(trace.version_integer)
        } else {
            None
        },
        title: trace.title,
        subtitle: Some(trace.subtitle),
        content: trace.content,
        derived_from_trace_id: if include_owner_fields {
            trace.derived_from_trace_id
        } else {
            None
        },
        parent_trace_id: trace.parent_trace_id,
        continues_trace_id: if include_owner_fields {
            trace.continues_trace_id
        } else {
            None
        },
        continues_from: None,
        translation_message: None,
        language_code: trace.language_code,
        writing_template_id: trace.writing_template_id,
        plume: Default::default(),
        complement_audience_mode: trace.complement_audience_mode,
        is_encrypted: if include_owner_fields {
            Some(trace.is_encrypted)
        } else {
            None
        },
        encryption_metadata: if include_owner_fields {
            trace.encryption_metadata
        } else {
            None
        },
        content_image_asset_id: trace.content_image_asset_id,
        sharing_sensitivity: if include_owner_fields {
            Some(trace.sharing_sensitivity)
        } else {
            None
        },
        timeout_start_at: if include_owner_fields {
            trace.timeout_start_at
        } else {
            None
        },
        timeout_at: if include_owner_fields {
            trace.timeout_at
        } else {
            None
        },
        user_id: if include_owner_fields {
            Some(trace.user_id)
        } else {
            None
        },
        trace_type: if include_owner_fields {
            Some(trace.trace_type)
        } else {
            None
        },
        status: if include_owner_fields {
            Some(trace.status)
        } else {
            None
        },
        start_writing_at: if include_owner_fields {
            trace.start_writing_at
        } else {
            None
        },
        finalized_at: trace.finalized_at,
        seen: false,
        last_seen_at: None,
        interaction_date: trace.interaction_date,
        created_at: trace.created_at,
        updated_at: trace.updated_at,
        mentions: trace.mentions,
        source_assets: trace.source_assets,
    }
}

fn dispatch_new_mentions_for_published_trace(
    trace_id: Uuid,
    current_mentioned_user_ids: &[Uuid],
    pool: &DbPool,
) {
    if current_mentioned_user_ids.is_empty() {
        return;
    }
    match Post::find_author_post_for_trace(trace_id, pool) {
        Ok(Some(post)) if post.status == PostStatus::Published => {
            crate::entities_v2::post::routes::dispatch_trace_mention_notifications(
                &post,
                current_mentioned_user_ids,
                pool,
            );
        }
        Ok(_) => {}
        Err(err) => tracing::warn!(
            target: "notification",
            trace_id = %trace_id,
            error = %err.message,
            "trace_mention_post_lookup_failed"
        ),
    }
}

fn require_expected_version_integer(
    expected_version_integer: Option<i32>,
) -> Result<i32, PpdcError> {
    expected_version_integer.ok_or_else(|| {
        PpdcError::new(
            400,
            ErrorType::ApiError,
            "expected_version_integer is required".to_string(),
        )
    })
}

async fn parse_trace_attachment_multipart(
    mut multipart: Multipart,
) -> Result<(Option<String>, Option<String>, Vec<u8>, Option<String>), PpdcError> {
    let mut file_name: Option<String> = None;
    let mut content_type: Option<String> = None;
    let mut file_bytes: Option<Vec<u8>> = None;
    let mut attachment_name: Option<String> = None;

    while let Some(field) = multipart.next_field().await.map_err(|err| {
        PpdcError::new(
            400,
            ErrorType::ApiError,
            format!("Multipart error: {}", err),
        )
    })? {
        let field_name = field.name().map(|value| value.to_string());
        if field.file_name().is_some() {
            file_name = field.file_name().map(|value| value.to_string());
            content_type = field.content_type().map(|value| value.to_string());
            file_bytes = Some(
                field
                    .bytes()
                    .await
                    .map_err(|err| {
                        PpdcError::new(
                            400,
                            ErrorType::ApiError,
                            format!("Failed to read multipart field: {}", err),
                        )
                    })?
                    .to_vec(),
            );
            continue;
        }

        if field_name.as_deref() == Some("attachment_name") {
            attachment_name = Some(field.text().await.map_err(|err| {
                PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    format!("Failed to read attachment_name: {}", err),
                )
            })?);
        }
    }

    let file_bytes = file_bytes.ok_or_else(|| {
        PpdcError::new(
            400,
            ErrorType::ApiError,
            "No file provided in multipart payload".to_string(),
        )
    })?;

    Ok((file_name, content_type, file_bytes, attachment_name))
}

async fn create_or_get_journal_draft(
    journal: Journal,
    user_id: Uuid,
    session_id: Option<Uuid>,
    payload: CreateJournalDraftDto,
    pool: &DbPool,
) -> Result<Trace, PpdcError> {
    if journal.user_id != user_id {
        return Err(PpdcError::unauthorized());
    }
    if journal.status != JournalStatus::Active || journal.journal_type != JournalType::UserJournal {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Current persisted drafts are only available for active user journals".to_string(),
        ));
    }

    ensure_user_has_any_lens(user_id, pool)?;

    if let Some(existing_draft) = Trace::find_draft_for_journal(journal.id, &pool)? {
        let existing_draft =
            finalize_expired_trace_if_needed(existing_draft, pool, session_id).await?;
        if existing_draft.status == super::enums::TraceStatus::Draft {
            return apply_create_draft_payload(existing_draft, payload, user_id, session_id, pool);
        }
    }

    let draft = if let Some(draft) = Trace::find_draft_for_journal(journal.id, pool)? {
        draft
    } else {
        let draft = Trace::create_blank_draft_for_journal(&journal, pool)?;
        let mut journal = journal;
        journal.current_draft_id = Some(draft.id);
        let _ = journal.update(pool)?;
        draft
    };

    apply_create_draft_payload(draft, payload, user_id, session_id, pool)
}

fn apply_create_draft_payload(
    mut trace: Trace,
    payload: CreateJournalDraftDto,
    user_id: Uuid,
    session_id: Option<Uuid>,
    pool: &DbPool,
) -> Result<Trace, PpdcError> {
    let CreateJournalDraftDto {
        source_message_ids,
        writing_template_id,
        content,
        derived_from_trace_id,
        interaction_date: _,
        is_encrypted,
        encryption_metadata,
        content_image_asset_id,
        sharing_sensitivity,
        timeout_at,
        mentioned_user_ids,
        mentions,
    } = payload;
    let mention_update = resolve_mention_update(mentioned_user_ids, mentions)?;
    let mut changed = false;
    if let Some(ids) = source_message_ids {
        trace.source_message_ids = Some(ids);
        changed = true;
    }

    if let Some(template_id) = writing_template_id {
        trace.writing_template_id = Some(template_id);
        changed = true;
    }

    if !content.is_empty() {
        trace.content = content;
        changed = true;
    }
    if derived_from_trace_id.is_some() {
        trace.derived_from_trace_id = derived_from_trace_id;
        changed = true;
    }
    if let Some(is_encrypted) = is_encrypted {
        trace.is_encrypted = is_encrypted;
        changed = true;
    }
    if encryption_metadata.is_some() {
        trace.encryption_metadata = encryption_metadata;
        changed = true;
    }
    if content_image_asset_id.is_some() {
        trace.content_image_asset_id = content_image_asset_id;
        changed = true;
    }
    if let Some(sharing_sensitivity) = sharing_sensitivity {
        trace.sharing_sensitivity = sharing_sensitivity;
        changed = true;
    }
    if timeout_at.is_some() {
        trace.timeout_at = timeout_at;
        changed = true;
    }
    if trace.is_encrypted && trace.encryption_metadata.is_none() {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "encryption_metadata is required when is_encrypted is true".to_string(),
        ));
    }
    if !trace.is_encrypted && trace.encryption_metadata.is_some() {
        trace.encryption_metadata = None;
        changed = true;
    }
    if let Some(timeout_at) = trace.timeout_at {
        validate_timeout_at(timeout_at)?;
    }
    if !changed && mention_update.is_none() {
        return Ok(trace);
    }
    let device_id = session_id
        .map(|id| Session::find(&id, pool))
        .transpose()?
        .and_then(|s| s.device_id);
    let trace = if let Some(mention_update) = mention_update.as_ref() {
        let expected_version_integer = trace.version_integer;
        update_trace_with_mentions(
            trace,
            expected_version_integer,
            mention_update,
            device_id,
            pool,
        )?
    } else {
        trace.update_from_device(None, None, None, device_id, pool)?
    };
    if let Some(timeout_at) = trace.timeout_at {
        let _ = create_usage_event(
            user_id,
            session_id,
            UsageEventType::TraceTimeoutSet,
            Some(trace.id),
            Some(serde_json::json!({
                "timeout_at": timeout_at,
            })),
            pool,
        );
    }
    Ok(trace)
}

fn get_current_journal_draft(
    journal: &Journal,
    user_id: Uuid,
    pool: &DbPool,
) -> Result<Trace, PpdcError> {
    if journal.user_id != user_id {
        return Err(PpdcError::unauthorized());
    }
    if journal.status != JournalStatus::Active || journal.journal_type != JournalType::UserJournal {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Current persisted drafts are only available for active user journals".to_string(),
        ));
    }

    let draft_id = journal.current_draft_id.ok_or_else(|| {
        PpdcError::new(
            409,
            ErrorType::ApiError,
            "Journal current draft invariant is broken: current_draft_id is missing".to_string(),
        )
    })?;
    let trace = Trace::find_full_trace(draft_id, pool)?;
    if trace.user_id != user_id
        || trace.journal_id != Some(journal.id)
        || trace.status != TraceStatus::Draft
    {
        return Err(PpdcError::new(
            409,
            ErrorType::ApiError,
            "Journal current draft invariant is broken: current_draft_id does not point to a valid draft trace".to_string(),
        ));
    }

    Ok(trace)
}

#[debug_handler]
pub async fn post_journal_draft_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(journal_id): Path<Uuid>,
    Json(payload): Json<CreateJournalDraftDto>,
) -> Result<Json<Trace>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let journal = Journal::find_full(journal_id, &pool)?;
    let mut trace =
        create_or_get_journal_draft(journal, user_id, Some(session.id), payload, &pool).await?;
    crate::entities_v2::social::conversation::trace_sources::hydrate_owner(
        user_id,
        std::iter::once(&mut trace),
        &pool,
    )?;
    Ok(Json(trace))
}

#[debug_handler]
pub async fn post_finalized_journal_trace_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(journal_id): Path<Uuid>,
    Json(payload): Json<CreateFinalizedJournalTraceDto>,
) -> Result<Json<CreateFinalizedJournalTraceResponse>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let journal = Journal::find_full(journal_id, &pool)?;
    if journal.user_id != user_id {
        return Err(PpdcError::unauthorized());
    }
    if journal.status != JournalStatus::Active || journal.journal_type != JournalType::UserJournal {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Finalized traces can only be created directly in active user journals".to_string(),
        ));
    }
    if payload.publish_default_post.unwrap_or(false) {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "publish_default_post is no longer supported; manage the trace post through /traces/{id}/post".to_string(),
        ));
    }

    let mut seen_document_ids = HashSet::new();
    let mut attachment_documents = Vec::with_capacity(payload.document_attachments.len());
    for attachment in &payload.document_attachments {
        if !seen_document_ids.insert(attachment.document_id) {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "document_attachments cannot contain duplicate document_id values".to_string(),
            ));
        }
        let document = Document::find_full(attachment.document_id, &pool)?;
        if document.owner_user_id != user_id {
            return Err(PpdcError::unauthorized());
        }
        attachment_documents.push((attachment.clone(), document));
    }

    let has_meaningful_content = !payload.title.trim().is_empty()
        || !payload.content.trim().is_empty()
        || payload.content_image_asset_id.is_some()
        || !attachment_documents.is_empty();
    if !has_meaningful_content {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Cannot create an empty finalized trace".to_string(),
        ));
    }
    if payload.is_encrypted.unwrap_or(false) && payload.encryption_metadata.is_none() {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "encryption_metadata is required when is_encrypted is true".to_string(),
        ));
    }

    let mut new_trace = NewTrace::new(
        payload.title,
        payload.subtitle,
        payload.content,
        Utc::now().naive_utc(),
        user_id,
        journal_id,
    );
    new_trace.derived_from_trace_id = payload.derived_from_trace_id;
    new_trace.writing_template_id = payload.writing_template_id;
    new_trace.source_message_ids = payload.source_message_ids;
    new_trace.is_encrypted = payload.is_encrypted.unwrap_or(false);
    new_trace.encryption_metadata = if new_trace.is_encrypted {
        payload.encryption_metadata
    } else {
        None
    };
    new_trace.content_image_asset_id = payload.content_image_asset_id;
    new_trace.sharing_sensitivity = payload
        .sharing_sensitivity
        .unwrap_or(TraceSharingSensitivity::Normal);
    new_trace.start_writing_at = Some(Utc::now().naive_utc());

    let mention_update =
        resolve_mention_update(payload.mentioned_user_ids, payload.mentions.clone())?;
    let mention_update = match mention_update {
        Some(MentionUpdate::Legacy(ids)) => Some(MentionUpdate::Legacy(
            TraceMention::validate_targets(user_id, &ids, &pool)?,
        )),
        Some(MentionUpdate::Rich(mentions)) => Some(MentionUpdate::Rich(
            TraceMention::validate_inputs(user_id, &mentions, &pool)?,
        )),
        None => None,
    };
    let trace = new_trace.create_finalized(&pool)?;
    if let Some(mention_update) = mention_update {
        match mention_update {
            MentionUpdate::Legacy(ids) => {
                TraceMention::replace_active(trace.id, &ids, &pool)?;
            }
            MentionUpdate::Rich(mentions) => {
                TraceMention::replace_active_inputs(trace.id, &mentions, &pool)?;
            }
        }
    }
    let mut created_attachments = Vec::with_capacity(attachment_documents.len());
    for (attachment, document) in attachment_documents {
        let attachment_name = attachment
            .attachment_name
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| {
                let title = document.title.trim();
                if title.is_empty() {
                    "Attachment".to_string()
                } else {
                    title.to_string()
                }
            });

        NewTraceAttachment {
            trace_id: trace.id,
            document_id: document.id,
            attachment_name,
        }
        .create(&pool)?;
    }

    if !created_attachments.is_empty() || !seen_document_ids.is_empty() {
        created_attachments = TraceAttachment::find_with_documents_for_trace(trace.id, &pool)?;
    }

    let mut trace = Trace::find_full_trace(trace.id, &pool)?;
    crate::entities_v2::social::conversation::trace_sources::hydrate_owner(
        user_id,
        std::iter::once(&mut trace),
        &pool,
    )?;

    Ok(Json(CreateFinalizedJournalTraceResponse {
        trace,
        attachments: created_attachments,
        post: None,
    }))
}

#[debug_handler]
pub async fn get_journal_draft_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(journal_id): Path<Uuid>,
) -> Result<Json<Trace>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let journal = Journal::find_full(journal_id, &pool)?;
    let mut draft = get_current_journal_draft(&journal, user_id, &pool)?;
    crate::entities_v2::social::conversation::trace_sources::hydrate_owner(
        user_id,
        std::iter::once(&mut draft),
        &pool,
    )?;
    super::continuation::hydrate_continuations(user_id, std::iter::once(&mut draft), &pool)?;
    super::translation::hydrate_translations(user_id, std::iter::once(&mut draft), &pool)?;
    super::plume::hydrate(user_id, std::iter::once(&mut draft), &pool)?;
    Ok(Json(draft))
}

#[debug_handler]
pub async fn patch_journal_draft_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(journal_id): Path<Uuid>,
    Json(payload): Json<PatchTraceDto>,
) -> Result<Json<Trace>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let expected_version_integer =
        require_expected_version_integer(payload.expected_version_integer)?;
    let mention_update =
        resolve_mention_update(payload.mentioned_user_ids.clone(), payload.mentions.clone())?;
    let journal = Journal::find_full(journal_id, &pool)?;
    let mut trace = get_current_journal_draft(&journal, user_id, &pool)?;
    trace.source_message_ids = payload.source_message_ids;

    if let Some(template_id) = payload.writing_template_id {
        trace.writing_template_id = template_id;
    }

    if let Some(title) = payload.title {
        trace.title = title;
    }
    if let Some(content) = payload.content {
        trace.content = content;
    }
    if let Some(source) = payload.continues_trace_id {
        if source != trace.continues_trace_id
            && trace.status != super::enums::TraceStatus::Draft
            && !(trace.status == super::enums::TraceStatus::Finalized
                && trace.continues_trace_id.is_none()
                && source.is_some())
        {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "Existing finalized continuation links cannot be changed".to_string(),
            ));
        }
        trace.continues_trace_id = source;
    }
    if let Some(derived_from_trace_id) = payload.derived_from_trace_id {
        trace.derived_from_trace_id = derived_from_trace_id;
    }
    if let Some(content_image_asset_id) = payload.content_image_asset_id {
        trace.content_image_asset_id = content_image_asset_id;
    }
    if let Some(sharing_sensitivity) = payload.sharing_sensitivity {
        trace.sharing_sensitivity = sharing_sensitivity;
    }
    if let Some(timeout_at) = payload.timeout_at {
        trace.timeout_at = timeout_at;
    }
    if let Some(timeout_at) = trace.timeout_at {
        validate_timeout_at(timeout_at)?;
    }

    let trace = if let Some(mention_update) = mention_update.as_ref() {
        update_trace_with_mentions(
            trace,
            expected_version_integer,
            mention_update,
            session.device_id,
            &pool,
        )?
    } else {
        trace.update_from_device(
            Some(expected_version_integer),
            None,
            None,
            session.device_id,
            &pool,
        )?
    };
    if let Some(Some(timeout_at)) = payload.timeout_at {
        let _ = create_usage_event(
            user_id,
            Some(session.id),
            UsageEventType::TraceTimeoutSet,
            Some(trace.id),
            Some(serde_json::json!({
                "timeout_at": timeout_at,
            })),
            &pool,
        );
    }

    Ok(Json(trace))
}

#[debug_handler]
pub async fn put_trace_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
    Json(payload): Json<UpdateTraceDto>,
) -> Result<Json<Trace>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let expected_version_integer =
        require_expected_version_integer(payload.expected_version_integer)?;
    let mention_update =
        resolve_mention_update(payload.mentioned_user_ids.clone(), payload.mentions.clone())?;
    let mut trace = Trace::find_full_trace(id, &pool)?;
    if trace.user_id != user_id {
        return Err(PpdcError::unauthorized());
    }
    if trace.trace_type == TraceType::TraceComplement {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Complements cannot be updated through the generic trace API".to_string(),
        ));
    }
    trace = finalize_expired_trace_if_needed(trace, &pool, Some(session.id)).await?;
    trace.source_message_ids = payload.source_message_ids;

    if let Some(template_id) = payload.writing_template_id {
        trace.writing_template_id = template_id;
    }

    if let Some(source) = payload.continues_trace_id {
        if source != trace.continues_trace_id
            && trace.status != super::enums::TraceStatus::Draft
            && !(trace.status == super::enums::TraceStatus::Finalized
                && trace.continues_trace_id.is_none()
                && source.is_some())
        {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "Existing finalized continuation links cannot be changed".to_string(),
            ));
        }
        trace.continues_trace_id = source;
    }

    let title_changed = payload
        .title
        .as_ref()
        .map(|title| title != &trace.title)
        .unwrap_or(false);
    let content_changed = payload
        .content
        .as_ref()
        .map(|content| content != &trace.content)
        .unwrap_or(false);
    let image_asset_changed = payload
        .content_image_asset_id
        .map(|content_image_asset_id| content_image_asset_id != trace.content_image_asset_id)
        .unwrap_or(false);
    let sharing_sensitivity_changed = payload
        .sharing_sensitivity
        .map(|sharing_sensitivity| sharing_sensitivity != trace.sharing_sensitivity)
        .unwrap_or(false);
    let timeout_changed = payload
        .timeout_at
        .map(|timeout_at| timeout_at != trace.timeout_at)
        .unwrap_or(false);
    let mentions_changed = mention_update.is_some();
    if payload.publish_default_post.unwrap_or(false) {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "publish_default_post is no longer supported; manage the trace post through /traces/{id}/post".to_string(),
        ));
    }

    match trace.status {
        super::enums::TraceStatus::Draft => {
            if let Some(title) = payload.title {
                trace.title = title;
            }
            if let Some(content) = payload.content {
                trace.content = content;
            }
            if let Some(derived_from_trace_id) = payload.derived_from_trace_id {
                trace.derived_from_trace_id = derived_from_trace_id;
            }
            if let Some(content_image_asset_id) = payload.content_image_asset_id {
                trace.content_image_asset_id = content_image_asset_id;
            }
            if let Some(sharing_sensitivity) = payload.sharing_sensitivity {
                trace.sharing_sensitivity = sharing_sensitivity;
            }
            if let Some(timeout_at) = payload.timeout_at {
                trace.timeout_at = timeout_at;
            }
            if let Some(timeout_at) = trace.timeout_at {
                validate_timeout_at(timeout_at)?;
            }

            if let Some(status) = payload.status {
                match status {
                    super::enums::TraceStatus::Draft => {}
                    super::enums::TraceStatus::Finalized => {
                        if trace.content.trim().is_empty()
                            && trace.content_image_asset_id.is_none()
                            && trace.is_blank
                        {
                            return Err(PpdcError::new(
                                400,
                                ErrorType::ApiError,
                                "Cannot finalize an empty trace".to_string(),
                            ));
                        }
                        let trace = finalize_trace_transition(
                            trace,
                            &pool,
                            Some(session.id),
                            false,
                            Some(expected_version_integer),
                            mention_update.as_ref(),
                        )
                        .await?;
                        return Ok(Json(trace));
                    }
                    super::enums::TraceStatus::Archived => {
                        trace.status = super::enums::TraceStatus::Archived;
                        trace.timeout_at = None;
                    }
                }
            }
        }
        super::enums::TraceStatus::Finalized => {
            if content_changed || title_changed || sharing_sensitivity_changed || timeout_changed {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "Cannot update title, content, interaction_date, sharing_sensitivity or timeout_at once trace is finalized".to_string(),
                ));
            }

            if let Some(content_image_asset_id) = payload.content_image_asset_id {
                trace.content_image_asset_id = content_image_asset_id;
            }

            match payload.status {
                Some(super::enums::TraceStatus::Archived) => {
                    trace.status = super::enums::TraceStatus::Archived;
                    trace.timeout_at = None;
                }
                Some(super::enums::TraceStatus::Draft) => {
                    return Err(PpdcError::new(
                        400,
                        ErrorType::ApiError,
                        "Cannot move a finalized trace back to draft".to_string(),
                    ));
                }
                Some(super::enums::TraceStatus::Finalized) | None => {}
            }
        }
        super::enums::TraceStatus::Archived => {
            if content_changed
                || title_changed
                || image_asset_changed
                || sharing_sensitivity_changed
                || timeout_changed
                || mentions_changed
            {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "Cannot update an archived trace".to_string(),
                ));
            }

            match payload.status {
                Some(super::enums::TraceStatus::Archived) => {
                    trace.timeout_at = None;
                }
                None => {}
                Some(super::enums::TraceStatus::Draft) => {
                    return Err(PpdcError::new(
                        400,
                        ErrorType::ApiError,
                        "Cannot move an archived trace back to draft".to_string(),
                    ));
                }
                Some(super::enums::TraceStatus::Finalized) => {
                    trace.status = super::enums::TraceStatus::Finalized;
                    trace.timeout_at = None;
                }
            }
        }
    }

    let trace = if let Some(mention_update) = mention_update.as_ref() {
        update_trace_with_mentions(
            trace,
            expected_version_integer,
            mention_update,
            session.device_id,
            &pool,
        )?
    } else {
        trace.update_from_device(
            Some(expected_version_integer),
            None,
            None,
            session.device_id,
            &pool,
        )?
    };
    if let Some(mention_update) = mention_update.as_ref() {
        let mentioned_user_ids = mention_update.user_ids();
        dispatch_new_mentions_for_published_trace(trace.id, &mentioned_user_ids, &pool);
    }
    if timeout_changed {
        if let Some(Some(timeout_at)) = payload.timeout_at {
            let _ = create_usage_event(
                user_id,
                Some(session.id),
                UsageEventType::TraceTimeoutSet,
                Some(trace.id),
                Some(serde_json::json!({
                    "timeout_at": timeout_at,
                })),
                &pool,
            );
        }
    }

    Ok(Json(trace))
}

#[debug_handler]
pub async fn patch_trace_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
    Json(payload): Json<PatchTraceDto>,
) -> Result<Json<Trace>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let expected_version_integer =
        require_expected_version_integer(payload.expected_version_integer)?;
    let mention_update =
        resolve_mention_update(payload.mentioned_user_ids.clone(), payload.mentions.clone())?;
    let mut trace = Trace::find_full_trace(id, &pool)?;
    if trace.user_id != user_id {
        return Err(PpdcError::unauthorized());
    }
    if trace.trace_type == TraceType::TraceComplement {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Complements cannot be updated through the generic trace API".to_string(),
        ));
    }
    trace = finalize_expired_trace_if_needed(trace, &pool, Some(session.id)).await?;
    trace.source_message_ids = payload.source_message_ids;
    if let Some(template_id) = payload.writing_template_id {
        trace.writing_template_id = template_id;
    }
    if trace.status == super::enums::TraceStatus::Archived {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Archived traces cannot be patched".to_string(),
        ));
    }

    if let Some(title) = payload.title {
        trace.title = title;
    }
    if let Some(content) = payload.content {
        trace.content = content;
    }
    if let Some(source) = payload.continues_trace_id {
        if source != trace.continues_trace_id
            && trace.status != super::enums::TraceStatus::Draft
            && !(trace.status == super::enums::TraceStatus::Finalized
                && trace.continues_trace_id.is_none()
                && source.is_some())
        {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "Existing finalized continuation links cannot be changed".to_string(),
            ));
        }
        trace.continues_trace_id = source;
    }
    if let Some(derived_from_trace_id) = payload.derived_from_trace_id {
        trace.derived_from_trace_id = derived_from_trace_id;
    }
    if let Some(content_image_asset_id) = payload.content_image_asset_id {
        trace.content_image_asset_id = content_image_asset_id;
    }
    if let Some(sharing_sensitivity) = payload.sharing_sensitivity {
        trace.sharing_sensitivity = sharing_sensitivity;
    }
    if let Some(timeout_at) = payload.timeout_at {
        trace.timeout_at = timeout_at;
    }
    if let Some(timeout_at) = trace.timeout_at {
        validate_timeout_at(timeout_at)?;
    }

    let trace = if let Some(mention_update) = mention_update.as_ref() {
        update_trace_with_mentions(
            trace,
            expected_version_integer,
            mention_update,
            session.device_id,
            &pool,
        )?
    } else {
        trace.update_from_device(
            Some(expected_version_integer),
            None,
            None,
            session.device_id,
            &pool,
        )?
    };
    if let Some(mention_update) = mention_update.as_ref() {
        let mentioned_user_ids = mention_update.user_ids();
        dispatch_new_mentions_for_published_trace(trace.id, &mentioned_user_ids, &pool);
    }
    if let Some(Some(timeout_at)) = payload.timeout_at {
        let _ = create_usage_event(
            user_id,
            Some(session.id),
            UsageEventType::TraceTimeoutSet,
            Some(trace.id),
            Some(serde_json::json!({
                "timeout_at": timeout_at,
            })),
            &pool,
        );
    }
    Ok(Json(trace))
}

#[debug_handler]
pub async fn post_trace_asset_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
    Query(query): Query<TraceExpectedVersionQuery>,
    multipart: Multipart,
) -> Result<Json<TraceAssetUploadResponse>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let mut trace = Trace::find_full_trace(id, &pool)?;
    if trace.user_id != user_id {
        return Err(PpdcError::unauthorized());
    }
    trace = finalize_expired_trace_if_needed(trace, &pool, Some(session.id)).await?;
    if trace.status == super::enums::TraceStatus::Archived {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Archived traces cannot receive uploaded assets".to_string(),
        ));
    }

    let AssetUploadResponse {
        asset,
        signed_url,
        expires_at,
        ..
    } = upload_image_asset_for_user_from_multipart(user_id, &pool, multipart).await?;

    trace.content_image_asset_id = Some(asset.id);
    let trace = trace.update_from_device(
        Some(query.expected_version_integer),
        None,
        None,
        session.device_id,
        &pool,
    )?;

    Ok(Json(TraceAssetUploadResponse {
        trace,
        asset,
        signed_url,
        expires_at,
    }))
}

#[debug_handler]
pub async fn get_trace_source_assets_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<TraceSourceAssetReadableView>>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let trace = Trace::find_full_trace(id, &pool)?;
    let source = resolve_readable_source_trace(trace, user_id, &pool)?;
    Ok(Json(source.source_assets))
}

#[debug_handler]
pub async fn post_trace_source_asset_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
    multipart: Multipart,
) -> Result<Json<TraceSourceAssetUploadResponse>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let mut trace = Trace::find_full_trace(id, &pool)?;
    if trace.user_id != user_id {
        return Err(PpdcError::unauthorized());
    }
    trace = finalize_expired_trace_if_needed(trace, &pool, Some(session.id)).await?;
    if trace.status != super::enums::TraceStatus::Draft {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Only draft traces can receive source assets".to_string(),
        ));
    }

    let AssetUploadResponse {
        asset,
        signed_url,
        expires_at,
        ..
    } = upload_image_asset_for_user_from_multipart(user_id, &pool, multipart).await?;
    let source_asset = TraceSourceAsset::create(id, asset.id, &pool)?;
    let source_asset = TraceSourceAsset::find_readable_for_trace(id, &pool)?
        .into_iter()
        .find(|candidate| candidate.id == source_asset.id)
        .ok_or_else(|| {
            PpdcError::new(
                500,
                ErrorType::InternalError,
                "Failed to hydrate trace source asset".to_string(),
            )
        })?;

    Ok(Json(TraceSourceAssetUploadResponse {
        source_asset,
        asset,
        signed_url,
        expires_at,
    }))
}

#[debug_handler]
pub async fn put_trace_source_assets_order_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
    Json(payload): Json<ReorderTraceSourceAssetsDto>,
) -> Result<Json<Vec<TraceSourceAssetReadableView>>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let trace = Trace::find_full_trace(id, &pool)?;
    if trace.user_id != user_id {
        return Err(PpdcError::unauthorized());
    }
    if trace.status == super::enums::TraceStatus::Archived {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Archived traces cannot reorder source assets".to_string(),
        ));
    }
    Ok(Json(TraceSourceAsset::replace_order(
        id,
        payload.source_asset_ids,
        &pool,
    )?))
}

#[debug_handler]
pub async fn delete_trace_source_asset_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path((trace_id, source_asset_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<TraceSourceAsset>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let trace = Trace::find_full_trace(trace_id, &pool)?;
    if trace.user_id != user_id {
        return Err(PpdcError::unauthorized());
    }
    if trace.status == super::enums::TraceStatus::Archived {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Archived traces cannot remove source assets".to_string(),
        ));
    }
    let source_asset = TraceSourceAsset::find(source_asset_id, &pool)?;
    if source_asset.trace_id != trace_id {
        return Err(PpdcError::new(
            404,
            ErrorType::ApiError,
            "Trace source asset not found".to_string(),
        ));
    }
    TraceSourceAsset::delete(source_asset_id, &pool)?;
    Ok(Json(source_asset))
}

#[debug_handler]
pub async fn get_trace_attachments_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<TraceAttachmentReadableView>>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let trace = Trace::find_full_trace(id, &pool)?;
    let source = resolve_readable_source_trace(trace, user_id, &pool)?;

    let attachments = TraceAttachment::find_readable_for_trace(source.id, &pool)?;
    Ok(Json(attachments))
}

#[debug_handler]
pub async fn post_trace_document_attachment_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
    Json(payload): Json<CreateTraceDocumentAttachmentDto>,
) -> Result<Json<TraceAttachmentWithDocument>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let mut trace = Trace::find_full_trace(id, &pool)?;
    if trace.user_id != user_id {
        return Err(PpdcError::unauthorized());
    }
    trace = finalize_expired_trace_if_needed(trace, &pool, Some(session.id)).await?;
    if trace.status != super::enums::TraceStatus::Draft {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Only draft traces can receive document attachments".to_string(),
        ));
    }

    let (document, attachment_name) = match payload {
        CreateTraceDocumentAttachmentDto::ExistingDocument {
            document_id,
            attachment_name,
        } => {
            let document = Document::find_full(document_id, &pool)?;
            if document.owner_user_id != user_id {
                return Err(PpdcError::unauthorized());
            }
            let attachment_name = attachment_name
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| document.title.trim().to_string());
            (document, attachment_name)
        }
        CreateTraceDocumentAttachmentDto::NewDocument {
            attachment_name,
            document,
        } => {
            let document = Document::create(document, user_id, &pool)?;
            let attachment_name = attachment_name
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| document.title.trim().to_string());
            (document, attachment_name)
        }
    };

    let attachment_name = if attachment_name.is_empty() {
        "Attachment".to_string()
    } else {
        attachment_name
    };

    let trace_id = trace.id;
    let attachment = NewTraceAttachment {
        trace_id: trace.id,
        document_id: document.id,
        attachment_name,
    }
    .create(&pool)?;
    let _ = trace.update(&pool)?;

    let attachment = TraceAttachment::find_with_documents_for_trace(trace_id, &pool)?
        .into_iter()
        .find(|candidate| candidate.id == attachment.id)
        .ok_or_else(|| {
            PpdcError::new(
                500,
                ErrorType::InternalError,
                "Failed to hydrate trace document attachment".to_string(),
            )
        })?;

    Ok(Json(attachment))
}

#[debug_handler]
pub async fn put_trace_seen_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
) -> Result<Json<TraceSeenStateResponse>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let trace = Trace::find_full_trace(id, &pool)?;
    if !trace.user_can_read(user_id, &pool)? {
        return Err(PpdcError::unauthorized());
    }
    let post = find_published_trace_post(trace.id, user_id, &pool)?.ok_or_else(|| {
        PpdcError::new(
            400,
            ErrorType::ApiError,
            "Trace has no readable publication".to_string(),
        )
    })?;
    let state = UserPostState::create_or_mark_seen(user_id, post.id, &pool)?;
    let _ = create_usage_event(
        user_id,
        Some(session.id),
        UsageEventType::PostOpened,
        Some(post.id),
        None,
        &pool,
    );

    Ok(Json(TraceSeenStateResponse {
        trace_id: id,
        post_id: post.id,
        first_seen_at: state.first_seen_at,
        last_seen_at: state.last_seen_at,
    }))
}

#[debug_handler]
pub async fn get_trace_seen_by_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<PostSeenByUser>>, PpdcError> {
    let owner_user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let trace = Trace::find_full_trace(id, &pool)?;
    let post = Post::find_for_trace_and_publisher(id, owner_user_id, &pool)?
        .filter(|post| post.status == PostStatus::Published);
    let Some(post) = post else {
        // Do not expose even an empty private-trace result to unrelated callers.
        if trace.user_id != owner_user_id {
            return Err(PpdcError::unauthorized());
        }
        return Ok(Json(Vec::new()));
    };
    let seen_by = UserPostState::find_seen_by_for_post(owner_user_id, post.id, &pool)?;
    Ok(Json(seen_by))
}

#[debug_handler]
pub async fn post_trace_attachment_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
    multipart: Multipart,
) -> Result<Json<TraceAttachmentUploadResponse>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let mut trace = Trace::find_full_trace(id, &pool)?;
    if trace.user_id != user_id {
        return Err(PpdcError::unauthorized());
    }
    trace = finalize_expired_trace_if_needed(trace, &pool, Some(session.id)).await?;
    if trace.status != super::enums::TraceStatus::Draft {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Only draft traces can receive attachment uploads".to_string(),
        ));
    }

    let (file_name, content_type, file_bytes, attachment_name) =
        parse_trace_attachment_multipart(multipart).await?;
    let AssetUploadResponse {
        asset,
        signed_url,
        expires_at,
        ..
    } = upload_asset_for_user(user_id, &pool, file_name.clone(), content_type, file_bytes).await?;
    let attachment_name = attachment_name
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| {
            file_name
                .unwrap_or_else(|| asset.original_filename.clone())
                .trim()
                .to_string()
        });
    let document = Document::create(
        NewDocumentDto {
            status: None,
            document_role: DocumentRole::Reference,
            document_type: None,
            content_source: DocumentContentSource::InternalAsset,
            title: Some(attachment_name.clone()),
            subtitle: None,
            description: None,
            author_name: None,
            content: None,
            content_format: None,
            asset_id: Some(asset.id),
            external_content_url: None,
            cover_image_asset_id: None,
            cover_image_external_url: None,
        },
        user_id,
        &pool,
    )?;

    let trace_id = trace.id;
    let attachment = NewTraceAttachment {
        trace_id: trace.id,
        document_id: document.id,
        attachment_name,
    }
    .create(&pool)?;
    let _ = trace.update(&pool)?;
    let attachment = TraceAttachment::find_with_documents_for_trace(trace_id, &pool)?
        .into_iter()
        .find(|candidate| candidate.id == attachment.id)
        .ok_or_else(|| {
            PpdcError::new(
                500,
                ErrorType::InternalError,
                "Failed to hydrate uploaded trace attachment".to_string(),
            )
        })?;

    Ok(Json(TraceAttachmentUploadResponse {
        attachment,
        signed_url,
        expires_at,
    }))
}

#[debug_handler]
pub async fn delete_trace_attachment_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path((trace_id, attachment_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<TraceAttachment>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let mut trace = Trace::find_full_trace(trace_id, &pool)?;
    if trace.user_id != user_id {
        return Err(PpdcError::unauthorized());
    }
    trace = finalize_expired_trace_if_needed(trace, &pool, Some(session.id)).await?;
    if trace.status != super::enums::TraceStatus::Draft {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Only draft traces can remove attachments".to_string(),
        ));
    }

    let attachment = TraceAttachment::find(attachment_id, &pool)?;
    if attachment.trace_id != trace_id {
        return Err(PpdcError::new(
            404,
            ErrorType::ApiError,
            "Trace attachment not found".to_string(),
        ));
    }
    TraceAttachment::delete(attachment_id, &pool)?;
    let _ = trace.update(&pool)?;
    Ok(Json(attachment))
}

#[debug_handler]
pub async fn post_trace_extend_timeout_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
    Json(payload): Json<ExtendTraceTimeoutDto>,
) -> Result<Json<Trace>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    validate_timeout_extension_minutes(payload.minutes)?;
    let expected_version_integer =
        require_expected_version_integer(payload.expected_version_integer)?;

    let mut trace = Trace::find_full_trace(id, &pool)?;
    if trace.user_id != user_id {
        return Err(PpdcError::unauthorized());
    }
    trace = finalize_expired_trace_if_needed(trace, &pool, Some(session.id)).await?;
    if trace.status != super::enums::TraceStatus::Draft {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Only draft traces can extend timeout".to_string(),
        ));
    }

    let previous_timeout_at = trace.timeout_at.ok_or_else(|| {
        PpdcError::new(
            400,
            ErrorType::ApiError,
            "Trace has no timeout to extend".to_string(),
        )
    })?;
    let new_timeout_at = previous_timeout_at + ChronoDuration::minutes(payload.minutes);
    validate_timeout_at(new_timeout_at)?;

    trace.timeout_at = Some(new_timeout_at);
    let trace = trace.update_from_device(
        Some(expected_version_integer),
        None,
        None,
        session.device_id,
        &pool,
    )?;

    let _ = create_usage_event(
        user_id,
        Some(session.id),
        UsageEventType::TraceTimeoutExtended,
        Some(trace.id),
        Some(serde_json::json!({
            "previous_timeout_at": previous_timeout_at,
            "new_timeout_at": new_timeout_at,
            "minutes": payload.minutes,
        })),
        &pool,
    );

    Ok(Json(trace))
}

#[debug_handler]
pub async fn get_all_traces_for_user_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(user_id): Path<Uuid>,
    Query(params): Query<PaginationParams>,
) -> Result<Json<PaginatedResponse<Trace>>, PpdcError> {
    let session_user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    if session_user_id != user_id {
        return Err(PpdcError::unauthorized());
    }
    finalize_expired_drafts_for_user(user_id, &pool, Some(session.id)).await?;
    let pagination = params.validate()?;
    let (traces, total) =
        Trace::get_all_for_user_paginated(user_id, pagination.offset, pagination.limit, &pool)?;
    let traces = attach_metadata_to_traces(traces, user_id, &pool)?;
    Ok(Json(PaginatedResponse::new(traces, pagination, total)))
}

#[debug_handler]
pub async fn get_me_traces_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Query(params): Query<MeTracesQuery>,
) -> Result<Json<PaginatedResponse<TraceListItem>>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    finalize_expired_drafts_for_user(user_id, &pool, Some(session.id)).await?;
    let pagination = params.pagination.validate()?;
    let status = params.status.unwrap_or(TraceStatus::Finalized);
    let (items, total) = Trace::find_list_items_for_owner_paginated(
        user_id,
        pagination.offset,
        pagination.limit,
        status,
        params.journal_id,
        params.sharing_sensitivity,
        params.has_post,
        params.seen,
        &pool,
    )?;
    let items = attach_metadata_to_trace_list_items(items, &pool)?;
    let items = attach_seen_state_to_trace_list_items(user_id, items, &pool)?;
    Ok(Json(PaginatedResponse::new(items, pagination, total)))
}

#[debug_handler]
pub async fn get_trace_drafts_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Query(params): Query<PaginationParams>,
) -> Result<Json<PaginatedResponse<Trace>>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    finalize_expired_drafts_for_user(user_id, &pool, Some(session.id)).await?;
    let pagination = params.validate()?;
    let (drafts, total) = Trace::get_non_empty_drafts_for_user_paginated(
        user_id,
        pagination.offset,
        pagination.limit,
        &pool,
    )?;
    let drafts = attach_metadata_to_traces(drafts, user_id, &pool)?;
    Ok(Json(PaginatedResponse::new(drafts, pagination, total)))
}

#[debug_handler]
pub async fn get_trace_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
) -> Result<Json<TraceDetailView>, PpdcError> {
    let session_user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let trace = Trace::find_full_trace(id, &pool)?;
    let is_owner = trace.user_id == session_user_id;
    if !is_owner && !trace.user_can_read(session_user_id, &pool)? {
        return Err(PpdcError::unauthorized());
    }
    let trace = finalize_expired_trace_if_needed(trace, &pool, Some(session.id)).await?;
    let sharing_reach = super::sharing_reach::for_reader(&trace, session_user_id, &pool)?;
    let view = trace_to_readable_view(trace, is_owner);
    let mut items = attach_seen_state_to_trace_readable_views(session_user_id, vec![view], &pool)?;
    Ok(Json(TraceDetailView {
        trace: items.remove(0),
        sharing_reach,
    }))
}

#[debug_handler]
pub async fn get_trace_analysis_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(trace_id): Path<Uuid>,
) -> Result<Json<Option<LandscapeAnalysis>>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let trace = Trace::find_full_trace(trace_id, &pool)?;
    if trace.user_id != user_id {
        return Err(PpdcError::unauthorized());
    }
    let user = User::find(&user_id, &pool)?;
    let current_lens_id = user.current_lens_id.ok_or_else(|| {
        PpdcError::new(
            400,
            ErrorType::ApiError,
            "current_lens_id is not set for user".to_string(),
        )
    })?;

    let lens = Lens::find_full_lens(current_lens_id, &pool)?;
    if lens.user_id != Some(user_id) {
        return Err(PpdcError::unauthorized());
    }
    let analysis_scope_ids = lens
        .get_analysis_scope_ids(&pool)?
        .into_iter()
        .collect::<HashSet<_>>();

    let mut analyses = LandscapeAnalysis::find_by_trace(trace_id, &pool)?
        .into_iter()
        .filter(|analysis| analysis_scope_ids.contains(&analysis.id))
        .collect::<Vec<_>>();
    analyses
        .sort_by_key(|analysis| Reverse(analysis.interaction_date.unwrap_or(analysis.created_at)));

    Ok(Json(analyses.into_iter().next()))
}

#[debug_handler]
pub async fn get_trace_messages_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(trace_id): Path<Uuid>,
    Query(params): Query<TraceMessagesQuery>,
) -> Result<Json<PaginatedResponse<Message>>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let trace =
        resolve_readable_source_trace(Trace::find_full_trace(trace_id, &pool)?, user_id, &pool)?;
    let source_trace_id = trace.id;
    let shared_post = find_published_trace_post(source_trace_id, user_id, &pool)?;

    let pagination = params.pagination.validate()?;
    let (messages, total) = Message::find_for_trace_context_conversation_paginated(
        user_id,
        source_trace_id,
        shared_post.as_ref().map(|post| post.id),
        params.conversation_user_id,
        pagination.offset,
        pagination.limit,
        &pool,
    )?;
    Ok(Json(PaginatedResponse::new(messages, pagination, total)))
}

#[debug_handler]
pub async fn get_trace_conversations_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(trace_id): Path<Uuid>,
) -> Result<Json<Vec<ConversationSummary>>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let trace =
        resolve_readable_source_trace(Trace::find_full_trace(trace_id, &pool)?, user_id, &pool)?;
    let source_trace_id = trace.id;
    let shared_post = find_published_trace_post(source_trace_id, user_id, &pool)?;

    let conversations = Message::find_trace_context_conversations_for_user(
        user_id,
        source_trace_id,
        shared_post.as_ref().map(|post| post.id),
        &pool,
    )?;
    Ok(Json(conversations))
}

#[debug_handler]
pub async fn post_trace_message_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(trace_id): Path<Uuid>,
    Json(payload): Json<NewTraceMessageDto>,
) -> Result<Json<TraceMessageCreationResponse>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let sender_user = User::find(&user_id, &pool)?;
    let trace =
        resolve_readable_source_trace(Trace::find_full_trace(trace_id, &pool)?, user_id, &pool)?;
    let trace_id = trace.id;
    let sender_is_owner = trace.user_id == user_id;
    let shared_post = find_published_trace_post(trace_id, user_id, &pool)?;
    let recipient = payload
        .recipient_user_id
        .map(|recipient_user_id| User::find(&recipient_user_id, &pool))
        .transpose()?;
    let recipient_is_service_mentor = match recipient.as_ref() {
        Some(recipient) => is_service_mentor(recipient, &pool)?,
        None => false,
    };
    if let Some(recipient) = recipient.as_ref() {
        crate::entities_v2::message::routes::ensure_can_send_message(user_id, recipient.id, &pool)?;
    }
    let message_type = match payload.message_type {
        Some(MessageType::General) if recipient_is_service_mentor => MessageType::Question,
        Some(message_type) => message_type,
        None if recipient_is_service_mentor => MessageType::Question,
        None => MessageType::General,
    };

    if message_type == MessageType::JournalFeedbackRequest {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "journal_feedback_request must be created through /journals/:id/messages".to_string(),
        ));
    }

    let draft_context = crate::entities_v2::message::draft_context::prepare(
        user_id,
        Some(trace_id),
        payload
            .recipient_user_id
            .filter(|_| recipient_is_service_mentor && message_type == MessageType::Question),
        payload.expected_version_integer,
        payload.writing_thread_id,
        &payload.content,
        &pool,
    )?;
    if matches!(
        message_type,
        MessageType::Question | MessageType::TarotReadingRequest
    ) {
        let ai_usage_kind = if message_type == MessageType::TarotReadingRequest {
            AiUsageKind::TarotReading
        } else {
            AiUsageKind::MentorQuestion
        };
        ensure_ai_usage_allowed(&sender_user, Some(session.id), ai_usage_kind, &pool)?;
        if !sender_is_owner {
            return Err(PpdcError::new(
                401,
                ErrorType::ApiError,
                "Only the trace owner can send mentor requests for this trace".to_string(),
            ));
        }

        let mentor = recipient.ok_or_else(|| {
            PpdcError::new(
                400,
                ErrorType::ApiError,
                "recipient_user_id is required for mentor requests".to_string(),
            )
        })?;
        if !is_service_mentor(&mentor, &pool)? {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "recipient_user_id must belong to a service mentor for mentor requests".to_string(),
            ));
        }

        if message_type == MessageType::TarotReadingRequest {
            let has_tarot_attachment = matches!(
                (payload.attachment_type, payload.attachment.as_ref()),
                (
                    Some(MessageAttachmentType::TarotReading),
                    Some(MessageAttachment::TarotReading(_))
                )
            );
            if !has_tarot_attachment {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "tarot_reading_request requires attachment_type=tarot_reading and a tarot attachment payload".to_string(),
                ));
            }
        }

        let reply_context = resolve_reply_context(
            payload.reply_to_message_id,
            user_id,
            mentor.id,
            MessageContextIds {
                landscape_analysis_id: None,
                journal_id: None,
                trace_id: Some(trace_id),
                post_id: None,
            },
            &pool,
        )?;

        let question_message = NewMessage {
            sender_user_id: user_id,
            recipient_user_id: mentor.id,
            landscape_analysis_id: reply_context.landscape_analysis_id,
            journal_id: reply_context.journal_id,
            trace_id: reply_context.trace_id,
            post_id: reply_context.post_id,
            reply_to_message_id: payload.reply_to_message_id,
            message_type,
            processing_state: MessageProcessingState::Processed,
            title: payload.title.unwrap_or_default(),
            content: payload.content,
            attachment_type: payload.attachment_type,
            attachment: payload.attachment,
            suggested_actions: Vec::new(),
            metadata: draft_context.as_ref().map(|context| context.metadata()),
        }
        .create_with_draft_context(draft_context.as_ref(), &pool)?;

        let pending_reply_message = NewMessage {
            sender_user_id: mentor.id,
            recipient_user_id: user_id,
            landscape_analysis_id: question_message.landscape_analysis_id,
            journal_id: question_message.journal_id,
            trace_id: question_message.trace_id,
            post_id: question_message.post_id,
            reply_to_message_id: Some(question_message.id),
            message_type: MessageType::MentorReply,
            processing_state: MessageProcessingState::Pending,
            title: String::new(),
            content: String::new(),
            attachment_type: None,
            attachment: None,
            suggested_actions: Vec::new(),
            metadata: question_message.metadata.clone(),
        }
        .create(&pool)?;

        let pool_for_task = pool.clone();
        let pending_reply_id = pending_reply_message.id;
        tokio::spawn(async move {
            let _ = work_analyzer::run_message(pending_reply_id, &pool_for_task).await;
        });

        return Ok(Json(TraceMessageCreationResponse {
            question_message,
            pending_reply_message: Some(pending_reply_message),
        }));
    }

    let recipient_user_id = if sender_is_owner {
        let recipient_user_id = payload.recipient_user_id.ok_or_else(|| {
            PpdcError::new(
                400,
                ErrorType::ApiError,
                "recipient_user_id is required when the trace owner sends a user message"
                    .to_string(),
            )
        })?;
        if recipient_user_id == user_id {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "Cannot send a trace message to yourself".to_string(),
            ));
        }
        if !trace.user_can_read(recipient_user_id, &pool)? {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "Recipient must currently have access to the shared trace".to_string(),
            ));
        }
        recipient_user_id
    } else {
        if let Some(recipient_user_id) = payload.recipient_user_id {
            if recipient_user_id != trace.user_id {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "Non-owners can only send trace messages to the trace owner".to_string(),
                ));
            }
        }
        trace.user_id
    };

    crate::entities_v2::message::routes::ensure_can_send_message(
        user_id,
        recipient_user_id,
        &pool,
    )?;

    let reply_context = resolve_reply_context(
        payload.reply_to_message_id,
        user_id,
        recipient_user_id,
        MessageContextIds {
            landscape_analysis_id: None,
            journal_id: None,
            trace_id: Some(trace_id),
            post_id: if payload.reply_to_message_id.is_some() {
                None
            } else {
                shared_post.as_ref().map(|post| post.id)
            },
        },
        &pool,
    )?;

    let message = NewMessage {
        sender_user_id: user_id,
        recipient_user_id,
        landscape_analysis_id: reply_context.landscape_analysis_id,
        journal_id: reply_context.journal_id,
        trace_id: reply_context.trace_id,
        post_id: reply_context.post_id,
        reply_to_message_id: payload.reply_to_message_id,
        message_type,
        processing_state: MessageProcessingState::Processed,
        title: payload.title.unwrap_or_default(),
        content: payload.content,
        attachment_type: payload.attachment_type,
        attachment: payload.attachment,
        suggested_actions: Vec::new(),
        metadata: None,
    }
    .create(&pool)?;
    notification::spawn_message_received_notification(message.clone(), pool.clone());

    Ok(Json(TraceMessageCreationResponse {
        question_message: message,
        pending_reply_message: None,
    }))
}

#[debug_handler]
pub async fn get_traces_for_journal_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
    Query(params): Query<JournalTracesQuery>,
) -> Result<Json<PaginatedResponse<TraceListItem>>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let journal = Journal::find_full(id, &pool)?;
    let pagination = params.pagination.validate()?;
    let requested_status = params.status.unwrap_or(TraceStatus::Finalized);

    if requested_status == TraceStatus::Draft {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "GET /journals/:id/traces only supports status=finalized or status=archived"
                .to_string(),
        ));
    }

    if journal.user_id == user_id {
        let pagination = if let Some(until_trace_id) = params.until_trace_id {
            let rank = Trace::find_rank_for_journal(
                id,
                user_id,
                until_trace_id,
                params.sharing_sensitivity,
                requested_status,
                params.seen,
                &pool,
            )?
            .ok_or_else(|| {
                PpdcError::new(
                    404,
                    ErrorType::ApiError,
                    "until_trace_id was not found in this journal trace list".to_string(),
                )
            })?;
            pagination_until_rank(rank)
        } else {
            pagination
        };
        let (items, total) = Trace::find_list_items_for_owner_paginated(
            user_id,
            pagination.offset,
            pagination.limit,
            requested_status,
            Some(id),
            params.sharing_sensitivity,
            None,
            params.seen,
            &pool,
        )?;
        let items = attach_content_images_to_trace_list_items(items, &pool)?;
        let items = attach_metadata_to_trace_list_items(items, &pool)?;
        let items = attach_seen_state_to_trace_list_items(user_id, items, &pool)?;
        let items = if params.include_seen_by_preview {
            attach_seen_by_preview_to_trace_list_items(user_id, items, &pool)?
        } else {
            items
        };
        return Ok(Json(PaginatedResponse::new(items, pagination, total)));
    }

    if requested_status == TraceStatus::Archived {
        return Err(PpdcError::unauthorized());
    }

    // Access must be checked independently from the filtered trace result. An authorized reader
    // can legitimately have zero matching rows, notably with `seen=false` after reading every
    // shared trace in the journal.
    if !journal.user_can_read(user_id, &pool)? {
        return Err(PpdcError::unauthorized());
    }

    let pagination = if let Some(until_trace_id) = params.until_trace_id {
        let rank =
            Trace::find_shared_rank_for_journal(user_id, id, until_trace_id, params.seen, &pool)?
                .ok_or_else(|| {
                PpdcError::new(
                    404,
                    ErrorType::ApiError,
                    "until_trace_id was not found in this journal trace list".to_string(),
                )
            })?;
        pagination_until_rank(rank)
    } else {
        pagination
    };

    let (traces, total) = Trace::get_shared_for_journal_paginated(
        user_id,
        id,
        pagination.offset,
        pagination.limit,
        params.seen,
        &pool,
    )?;
    let traces = attach_content_images_to_trace_list_items(traces, &pool)?;
    let traces = attach_metadata_to_trace_list_items(traces, &pool)?;
    let traces = attach_seen_state_to_trace_list_items(user_id, traces, &pool)?;
    Ok(Json(PaginatedResponse::new(traces, pagination, total)))
}
