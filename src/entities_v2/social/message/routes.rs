use axum::{
    debug_handler,
    extract::{Extension, Json, Path, Query},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::DbPool;
use crate::entities_v2::{
    error::{ErrorType, PpdcError},
    landscape_analysis::LandscapeAnalysis,
    notification,
    platform_infra::ai_usage_guard::{ensure_ai_usage_allowed, AiUsageKind},
    post::{Post, PostStatus},
    post_grant::PostGrant,
    relationship::{Relationship, RelationshipStatus},
    session::Session,
    trace::Trace,
    user::{User, UserPrincipalType, UserRole},
    user_block::UserBlock,
};
use crate::pagination::{PaginatedResponse, PaginationParams};
use crate::work_analyzer;

use super::attachment::{MessageAttachment, MessageAttachmentType};
use super::model::{
    ConversationSummary, Message, MessageProcessingState, MessageType, NewMessage, NewMessageDto,
};
use super::reaction::MessageReaction;

#[derive(Deserialize)]
pub struct MessageFiltersQuery {
    pub landscape_analysis_id: Option<Uuid>,
    pub received_only: Option<bool>,
    pub unread_only: Option<bool>,
    #[serde(flatten)]
    pub pagination: PaginationParams,
}

#[derive(Deserialize)]
pub struct AnalysisMessagesQuery {
    pub received_only: Option<bool>,
    pub unread_only: Option<bool>,
    #[serde(flatten)]
    pub pagination: PaginationParams,
}

#[derive(Deserialize)]
pub struct ConversationsQuery {
    #[serde(flatten)]
    pub pagination: PaginationParams,
}

#[derive(Deserialize)]
pub struct PostMessagesQuery {
    #[serde(flatten)]
    pub pagination: PaginationParams,
}

#[derive(Deserialize)]
pub struct NewPostMessageDto {
    pub recipient_user_id: Option<Uuid>,
    pub reply_to_message_id: Option<Uuid>,
    pub title: Option<String>,
    pub content: String,
    pub attachment_type: Option<MessageAttachmentType>,
    pub attachment: Option<MessageAttachment>,
}

#[derive(Deserialize)]
pub struct UpdateMessageDto {
    pub recipient_user_id: Uuid,
    pub landscape_analysis_id: Option<Uuid>,
    pub trace_id: Option<Uuid>,
    pub post_id: Option<Uuid>,
    pub message_type: Option<MessageType>,
    pub title: Option<String>,
    pub content: String,
    pub attachment_type: Option<MessageAttachmentType>,
    pub attachment: Option<MessageAttachment>,
}

#[derive(Deserialize, Default)]
pub struct MarkMessageSeenDto {
    pub trace_id: Option<Uuid>,
    pub post_id: Option<Uuid>,
}

#[derive(Deserialize)]
pub struct PutMessageReactionDto {
    pub emoji: String,
}

#[derive(Serialize)]
pub struct MessageCreationResponse {
    pub question_message: Message,
    pub pending_reply_message: Option<Message>,
}

#[derive(Serialize)]
pub struct MessageSeenResponse {
    pub message: Message,
    pub marked_seen_count: i64,
}

fn ensure_message_visible_to_user(
    message: &Message,
    user_id: Uuid,
    pool: &DbPool,
) -> Result<(), PpdcError> {
    crate::entities_v2::social::conversation::service::ensure_message_readable(
        message.id, user_id, pool,
    )
}

fn hydrate_message_reactions(
    message: Message,
    viewer_user_id: Uuid,
    pool: &DbPool,
) -> Result<Message, PpdcError> {
    MessageReaction::hydrate_messages(viewer_user_id, vec![message], pool)?
        .pop()
        .ok_or_else(|| {
            PpdcError::new(
                500,
                ErrorType::InternalError,
                "Failed to hydrate message reactions".to_string(),
            )
        })
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct MessageContextIds {
    pub landscape_analysis_id: Option<Uuid>,
    pub journal_id: Option<Uuid>,
    pub trace_id: Option<Uuid>,
    pub post_id: Option<Uuid>,
}

fn ensure_reply_context_matches(
    field_name: &str,
    requested: Option<Uuid>,
    inherited: Option<Uuid>,
) -> Result<(), PpdcError> {
    if requested.is_some() && requested != inherited {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            format!(
                "{} must match the message identified by reply_to_message_id",
                field_name
            ),
        ));
    }
    Ok(())
}

fn is_same_conversation(
    message_sender_user_id: Uuid,
    message_recipient_user_id: Uuid,
    sender_user_id: Uuid,
    recipient_user_id: Uuid,
) -> bool {
    (message_sender_user_id == sender_user_id && message_recipient_user_id == recipient_user_id)
        || (message_sender_user_id == recipient_user_id
            && message_recipient_user_id == sender_user_id)
}

pub(crate) fn resolve_reply_context(
    reply_to_message_id: Option<Uuid>,
    sender_user_id: Uuid,
    recipient_user_id: Uuid,
    requested: MessageContextIds,
    pool: &DbPool,
) -> Result<MessageContextIds, PpdcError> {
    let Some(reply_to_message_id) = reply_to_message_id else {
        return Ok(requested);
    };

    let reply_target = Message::find(reply_to_message_id, pool)?;
    if reply_target.sender_user_id != sender_user_id
        && reply_target.recipient_user_id != Some(sender_user_id)
    {
        return Err(PpdcError::unauthorized());
    }
    if !is_same_conversation(
        reply_target.sender_user_id,
        reply_target.direct_recipient()?,
        sender_user_id,
        recipient_user_id,
    ) {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "reply_to_message_id must identify a message in the same conversation".to_string(),
        ));
    }
    if reply_target.processing_state != MessageProcessingState::Processed {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Only processed messages can be replied to".to_string(),
        ));
    }

    let trace_journal_id = match reply_target.trace_id {
        Some(trace_id) => Trace::find_full_trace(trace_id, pool)?.journal_id,
        None => None,
    };
    let inherited = MessageContextIds {
        landscape_analysis_id: reply_target.landscape_analysis_id,
        journal_id: reply_target.journal_id.or(trace_journal_id),
        trace_id: reply_target.trace_id,
        post_id: reply_target.post_id,
    };

    ensure_reply_context_matches(
        "landscape_analysis_id",
        requested.landscape_analysis_id,
        inherited.landscape_analysis_id,
    )?;
    ensure_reply_context_matches("journal_id", requested.journal_id, inherited.journal_id)?;
    ensure_reply_context_matches("trace_id", requested.trace_id, inherited.trace_id)?;
    ensure_reply_context_matches("post_id", requested.post_id, inherited.post_id)?;

    Ok(inherited)
}

pub(crate) fn is_service_mentor(recipient: &User, pool: &DbPool) -> Result<bool, PpdcError> {
    if recipient.principal_type == UserPrincipalType::Service {
        return Ok(true);
    }

    Ok(recipient.has_role(UserRole::Mentor, pool)?)
}

/// User-initiated sends only; system-generated mentor replies do not use this gate.
/// A follow accepted in either direction is enough, but blocks always take precedence.
pub(crate) fn ensure_can_send_message(
    sender: Uuid,
    recipient: Uuid,
    pool: &DbPool,
) -> Result<(), PpdcError> {
    UserBlock::ensure_can_interact(sender, recipient, pool)?;
    if is_service_mentor(&User::find(&recipient, pool)?, pool)? {
        return Ok(());
    }
    let relationship = Relationship::find_follow_summary_between(sender, recipient, pool)?;
    if relationship.viewer_to_user == Some(RelationshipStatus::Accepted)
        || relationship.user_to_viewer == Some(RelationshipStatus::Accepted)
    {
        return Ok(());
    }
    Err(PpdcError::new(
        403,
        ErrorType::ApiError,
        "Sending messages requires an accepted follow relationship in either direction".to_string(),
    ))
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

fn is_shared_trace_mentor_request(message_type: MessageType) -> bool {
    matches!(
        message_type,
        MessageType::SharedTraceExplanationRequest | MessageType::SharedTraceTranslationRequest
    )
}

fn is_mentor_request(message_type: MessageType) -> bool {
    matches!(
        message_type,
        MessageType::Question
            | MessageType::TarotReadingRequest
            | MessageType::SharedTraceExplanationRequest
            | MessageType::SharedTraceTranslationRequest
    )
}

#[debug_handler]
pub async fn get_conversations_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Query(params): Query<ConversationsQuery>,
) -> Result<Json<PaginatedResponse<ConversationSummary>>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let pagination = params.pagination.validate()?;
    let (conversations, total) =
        Message::find_conversations_for_user(user_id, pagination.offset, pagination.limit, &pool)?;
    Ok(Json(PaginatedResponse::new(
        conversations,
        pagination,
        total,
    )))
}

#[debug_handler]
pub async fn get_conversation_thread_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(partner_id): Path<Uuid>,
    Query(params): Query<ConversationsQuery>,
) -> Result<Json<PaginatedResponse<Message>>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    UserBlock::ensure_can_interact(user_id, partner_id, &pool)?;
    let pagination = params.pagination.validate()?;
    let (messages, total) = Message::find_thread_with_partner_paginated(
        user_id,
        partner_id,
        pagination.offset,
        pagination.limit,
        &pool,
    )?;
    Ok(Json(PaginatedResponse::new(messages, pagination, total)))
}

#[debug_handler]
pub async fn get_messages_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Query(filters): Query<MessageFiltersQuery>,
) -> Result<Json<PaginatedResponse<Message>>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let pagination = filters.pagination.validate()?;
    let (messages, total) = Message::find_for_participant_filtered_paginated(
        user_id,
        filters.landscape_analysis_id,
        filters.received_only.unwrap_or(false),
        filters.unread_only.unwrap_or(false),
        pagination.offset,
        pagination.limit,
        &pool,
    )?;
    Ok(Json(PaginatedResponse::new(messages, pagination, total)))
}

#[debug_handler]
pub async fn get_analysis_messages_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(analysis_id): Path<Uuid>,
    Query(params): Query<AnalysisMessagesQuery>,
) -> Result<Json<PaginatedResponse<Message>>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let analysis = LandscapeAnalysis::find_full_analysis(analysis_id, &pool)?;
    if analysis.user_id != user_id {
        return Err(PpdcError::unauthorized());
    }

    let pagination = params.pagination.validate()?;
    let (messages, total) = Message::find_for_participant_filtered_paginated(
        user_id,
        Some(analysis_id),
        params.received_only.unwrap_or(false),
        params.unread_only.unwrap_or(false),
        pagination.offset,
        pagination.limit,
        &pool,
    )?;
    Ok(Json(PaginatedResponse::new(messages, pagination, total)))
}

#[debug_handler]
pub async fn get_analysis_feedback_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(analysis_id): Path<Uuid>,
) -> Result<Json<Option<Message>>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let analysis = LandscapeAnalysis::find_full_analysis(analysis_id, &pool)?;
    if analysis.user_id != user_id {
        return Err(PpdcError::unauthorized());
    }

    let feedback = Message::find_latest_feedback_for_analysis(analysis_id, user_id, &pool)?;
    Ok(Json(feedback))
}

#[debug_handler]
pub async fn get_post_messages_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(post_id): Path<Uuid>,
    Query(params): Query<PostMessagesQuery>,
) -> Result<Json<PaginatedResponse<Message>>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let post = Post::find_full(post_id, &pool)?;
    if !PostGrant::user_can_read_post(&post, user_id, &pool)? {
        return Err(PpdcError::unauthorized());
    }

    let pagination = params.pagination.validate()?;
    let (messages, total) = Message::find_for_post_conversation_paginated(
        user_id,
        post_id,
        pagination.offset,
        pagination.limit,
        &pool,
    )?;
    Ok(Json(PaginatedResponse::new(messages, pagination, total)))
}

#[debug_handler]
pub async fn get_message_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
) -> Result<Json<Message>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let message = Message::find(id, &pool)?;
    ensure_message_visible_to_user(&message, user_id, &pool)?;
    Ok(Json(hydrate_message_reactions(message, user_id, &pool)?))
}

#[debug_handler]
pub async fn patch_message_seen_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
) -> Result<Json<Message>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let message = Message::find(id, &pool)?;
    ensure_message_visible_to_user(&message, user_id, &pool)?;
    let message = hydrate_message_reactions(message.mark_seen(user_id, &pool)?, user_id, &pool)?;
    Ok(Json(message))
}

#[debug_handler]
pub async fn put_message_seen_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
    payload: Option<Json<MarkMessageSeenDto>>,
) -> Result<Json<MessageSeenResponse>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let message = Message::find(id, &pool)?;
    ensure_message_visible_to_user(&message, user_id, &pool)?;
    let payload = payload.map(|Json(payload)| payload).unwrap_or_default();

    if payload.trace_id.is_some() && payload.post_id.is_some() {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "trace_id and post_id cannot both be provided".to_string(),
        ));
    }

    let (message, marked_seen_count) = match (payload.trace_id, payload.post_id) {
        (Some(trace_id), None) => {
            message.mark_seen_until_in_trace_conversation(user_id, trace_id, &pool)?
        }
        (None, Some(post_id)) => {
            message.mark_seen_until_in_post_conversation(user_id, post_id, &pool)?
        }
        (None, None) => message.mark_seen_until_from_sender(user_id, &pool)?,
        (Some(_), Some(_)) => unreachable!(),
    };

    Ok(Json(MessageSeenResponse {
        message: hydrate_message_reactions(message, user_id, &pool)?,
        marked_seen_count,
    }))
}

#[debug_handler]
pub async fn put_message_reaction_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(message_id): Path<Uuid>,
    Json(payload): Json<PutMessageReactionDto>,
) -> Result<Json<MessageReaction>, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let message = Message::find(message_id, &pool)?;
    ensure_message_visible_to_user(&message, user_id, &pool)?;
    if message.processing_state != MessageProcessingState::Processed {
        return Err(PpdcError::new(
            409,
            ErrorType::ApiError,
            "Only processed messages can receive reactions".to_string(),
        ));
    }
    let (reaction, changed) = MessageReaction::upsert(message.id, user_id, &payload.emoji, &pool)?;
    if changed {
        notification::spawn_message_reaction_notification(message, reaction.clone(), pool.clone());
    }
    Ok(Json(reaction))
}

#[debug_handler]
pub async fn delete_message_reaction_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(message_id): Path<Uuid>,
) -> Result<StatusCode, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let message = Message::find(message_id, &pool)?;
    ensure_message_visible_to_user(&message, user_id, &pool)?;
    MessageReaction::delete_for_user(message.id, user_id, &pool)?;
    Ok(StatusCode::NO_CONTENT)
}

#[debug_handler]
pub async fn post_message_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Json(payload): Json<NewMessageDto>,
) -> Result<Json<MessageCreationResponse>, PpdcError> {
    let sender_user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let sender_user = User::find(&sender_user_id, &pool)?;
    let recipient = User::find(&payload.recipient_user_id, &pool)?;
    ensure_can_send_message(sender_user_id, recipient.id, &pool)?;
    let recipient_is_service_mentor = is_service_mentor(&recipient, &pool)?;
    let message_type = match payload.message_type {
        Some(MessageType::General) if recipient_is_service_mentor => MessageType::Question,
        Some(message_type) => message_type,
        None if recipient_is_service_mentor => MessageType::Question,
        None => MessageType::General,
    };
    crate::entities_v2::social::conversation::images::validate_ids(&payload.image_attachment_ids)?;
    if !payload.image_attachment_ids.is_empty()
        && (recipient_is_service_mentor
            || message_type != MessageType::General
            || payload.attachment.is_some())
    {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Images are only supported on ordinary human messages".into(),
        ));
    }
    if !payload.image_attachment_ids.is_empty() && payload.content.chars().count() > 50_000 {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Message content must not exceed 50000 characters".into(),
        ));
    }

    if message_type == MessageType::JournalFeedbackRequest {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "journal_feedback_request must be created through /journals/:id/messages".to_string(),
        ));
    }

    if payload.post_id.is_some() && payload.trace_id.is_some() {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "post_id and trace_id cannot both be provided".to_string(),
        ));
    }

    let reply_context = resolve_reply_context(
        payload.reply_to_message_id,
        sender_user_id,
        payload.recipient_user_id,
        MessageContextIds {
            landscape_analysis_id: payload.landscape_analysis_id,
            journal_id: None,
            trace_id: payload.trace_id,
            post_id: payload.post_id,
        },
        &pool,
    )?;

    if is_shared_trace_mentor_request(message_type)
        && (reply_context.trace_id.is_none()
            || payload.post_id.is_some()
            || payload.landscape_analysis_id.is_some())
    {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Shared-trace mentor requests require trace_id and do not accept post_id or landscape_analysis_id"
                .to_string(),
        ));
    }

    if let Some(analysis_id) = payload.landscape_analysis_id {
        let analysis = LandscapeAnalysis::find_full_analysis(analysis_id, &pool)?;
        if analysis.user_id != payload.recipient_user_id {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "Recipient must own the linked analysis".to_string(),
            ));
        }
    }

    let normalized_landscape_analysis_id = reply_context.landscape_analysis_id;
    let normalized_journal_id = reply_context.journal_id;
    let mut normalized_trace_id = reply_context.trace_id;
    let mut normalized_post_id = reply_context.post_id;

    if let Some(trace_id) = normalized_trace_id {
        let trace = Trace::find_full_trace(trace_id, &pool)?;
        let sender_is_owner = trace.user_id == sender_user_id;
        if is_shared_trace_mentor_request(message_type) {
            if sender_is_owner {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "Use a regular mentor question for one of your own traces".to_string(),
                ));
            }
            if !trace.user_can_read(sender_user_id, &pool)? {
                return Err(PpdcError::new(
                    403,
                    ErrorType::ApiError,
                    "You no longer have access to this shared trace".to_string(),
                ));
            }
            normalized_post_id =
                find_published_trace_post(trace_id, sender_user_id, &pool)?.map(|post| post.id);
        } else if recipient_is_service_mentor
            || matches!(
                message_type,
                MessageType::Question | MessageType::TarotReadingRequest
            )
        {
            if !sender_is_owner {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "Linked trace must belong to the sender for mentor requests".to_string(),
                ));
            }
        } else if sender_is_owner {
            if !trace.user_can_read(payload.recipient_user_id, &pool)? {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "Recipient must currently have access to the shared trace".to_string(),
                ));
            }
            if normalized_post_id.is_none() {
                normalized_post_id =
                    find_published_trace_post(trace_id, sender_user_id, &pool)?.map(|post| post.id);
            }
        } else if trace.user_id == payload.recipient_user_id {
            if !trace.user_can_read(sender_user_id, &pool)? {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "Sender must currently have access to the shared trace".to_string(),
                ));
            }
            if normalized_post_id.is_none() {
                normalized_post_id =
                    find_published_trace_post(trace_id, sender_user_id, &pool)?.map(|post| post.id);
            }
        } else {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "Linked trace must involve the owner and a current shared-trace reader".to_string(),
            ));
        }
    }

    if let Some(post_id) = normalized_post_id {
        let post = Post::find_full(post_id, &pool)?;
        if payload.post_id.is_some() || normalized_trace_id.is_none() {
            if !PostGrant::user_can_read_post(&post, sender_user_id, &pool)?
                || !PostGrant::user_can_read_post(&post, payload.recipient_user_id, &pool)?
            {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "Sender and recipient must currently have access to the linked post"
                        .to_string(),
                ));
            }
        }
        if normalized_trace_id.is_none() {
            normalized_trace_id = post.source_trace_id;
        }
    }
    let draft_context = crate::entities_v2::message::draft_context::prepare(
        sender_user_id,
        normalized_trace_id,
        (recipient_is_service_mentor && message_type == MessageType::Question)
            .then_some(recipient.id),
        payload.expected_version_integer,
        payload.writing_thread_id,
        &payload.content,
        &pool,
    )?;
    if is_mentor_request(message_type) {
        let ai_usage_kind = if message_type == MessageType::TarotReadingRequest {
            AiUsageKind::TarotReading
        } else {
            AiUsageKind::MentorQuestion
        };
        ensure_ai_usage_allowed(&sender_user, Some(session.id), ai_usage_kind, &pool)?;
        if !recipient_is_service_mentor {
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

        if message_type == MessageType::SharedTraceExplanationRequest
            && (payload.attachment_type.is_some() || payload.attachment.is_some())
        {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "shared_trace_explanation_request does not accept an attachment".to_string(),
            ));
        }

        if message_type == MessageType::SharedTraceTranslationRequest {
            let valid_translation_attachment = matches!(
                (payload.attachment_type, payload.attachment.as_ref()),
                (
                    Some(MessageAttachmentType::SharedTraceTranslation),
                    Some(MessageAttachment::SharedTraceTranslation(attachment))
                ) if !attachment.target_locale.trim().is_empty() && attachment.target_locale.len() <= 64
            );
            if !valid_translation_attachment {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "shared_trace_translation_request requires attachment_type=shared_trace_translation with a target_locale of at most 64 characters".to_string(),
                ));
            }
        }

        let question_message = NewMessage {
            sender_user_id,
            recipient_user_id: payload.recipient_user_id,
            landscape_analysis_id: normalized_landscape_analysis_id,
            journal_id: normalized_journal_id,
            trace_id: normalized_trace_id,
            post_id: normalized_post_id,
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
            sender_user_id: question_message.direct_recipient()?,
            recipient_user_id: sender_user_id,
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
        tokio::spawn(async move {
            let _ = work_analyzer::run_message(pending_reply_message.id, &pool_for_task).await;
        });

        return Ok(Json(MessageCreationResponse {
            question_message,
            pending_reply_message: Some(pending_reply_message),
        }));
    }

    let message = NewMessage {
        sender_user_id,
        recipient_user_id: payload.recipient_user_id,
        landscape_analysis_id: normalized_landscape_analysis_id,
        journal_id: normalized_journal_id,
        trace_id: normalized_trace_id,
        post_id: normalized_post_id,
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
    .create_with_images(&payload.image_attachment_ids, &pool)?;
    notification::spawn_message_received_notification(message.clone(), pool.clone());
    Ok(Json(MessageCreationResponse {
        question_message: message,
        pending_reply_message: None,
    }))
}

#[debug_handler]
pub async fn post_post_message_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(post_id): Path<Uuid>,
    Json(payload): Json<NewPostMessageDto>,
) -> Result<Json<MessageCreationResponse>, PpdcError> {
    let sender_user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let post = Post::find_full(post_id, &pool)?;
    if !PostGrant::user_can_read_post(&post, sender_user_id, &pool)? {
        return Err(PpdcError::unauthorized());
    }

    let recipient_user_id = if sender_user_id == post.user_id {
        let recipient_user_id = payload.recipient_user_id.ok_or_else(|| {
            PpdcError::new(
                400,
                ErrorType::ApiError,
                "recipient_user_id is required when the post owner sends a message".to_string(),
            )
        })?;
        if recipient_user_id == sender_user_id {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "Cannot send a post message to yourself".to_string(),
            ));
        }
        if !PostGrant::user_can_read_post(&post, recipient_user_id, &pool)? {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "Recipient must currently have access to the post".to_string(),
            ));
        }
        recipient_user_id
    } else {
        post.user_id
    };
    ensure_can_send_message(sender_user_id, recipient_user_id, &pool)?;

    let reply_context = resolve_reply_context(
        payload.reply_to_message_id,
        sender_user_id,
        recipient_user_id,
        MessageContextIds {
            landscape_analysis_id: None,
            journal_id: None,
            trace_id: post.source_trace_id,
            post_id: Some(post_id),
        },
        &pool,
    )?;

    let message = NewMessage {
        sender_user_id,
        recipient_user_id,
        landscape_analysis_id: reply_context.landscape_analysis_id,
        journal_id: reply_context.journal_id,
        trace_id: reply_context.trace_id,
        post_id: reply_context.post_id,
        reply_to_message_id: payload.reply_to_message_id,
        message_type: MessageType::General,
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

    Ok(Json(MessageCreationResponse {
        question_message: message,
        pending_reply_message: None,
    }))
}

#[debug_handler]
pub async fn put_message_route(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
    Json(payload): Json<UpdateMessageDto>,
) -> Result<Json<Message>, PpdcError> {
    let sender_user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let mut message = Message::find(id, &pool)?;
    if message.sender_user_id != sender_user_id {
        return Err(PpdcError::unauthorized());
    }
    ensure_message_visible_to_user(&message, sender_user_id, &pool)?;
    if message.recipient_user_id != Some(payload.recipient_user_id) {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "Message participants cannot be changed".into(),
        ));
    }
    let recipient = User::find(&payload.recipient_user_id, &pool)?;
    ensure_can_send_message(sender_user_id, recipient.id, &pool)?;
    let recipient_is_service_mentor = is_service_mentor(&recipient, &pool)?;

    if payload.post_id.is_some() && payload.trace_id.is_some() {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "post_id and trace_id cannot both be provided".to_string(),
        ));
    }

    if let Some(analysis_id) = payload.landscape_analysis_id {
        let analysis = LandscapeAnalysis::find_full_analysis(analysis_id, &pool)?;
        if analysis.user_id != payload.recipient_user_id {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "Recipient must own the linked analysis".to_string(),
            ));
        }
    }

    let mut normalized_trace_id = payload.trace_id;
    let mut normalized_post_id = payload.post_id;

    if let Some(trace_id) = normalized_trace_id {
        let trace = Trace::find_full_trace(trace_id, &pool)?;
        let sender_is_owner = trace.user_id == sender_user_id;
        let effective_message_type = payload.message_type.unwrap_or(message.message_type);
        if effective_message_type == MessageType::JournalFeedbackRequest {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "journal_feedback_request must be created through /journals/:id/messages"
                    .to_string(),
            ));
        }
        if is_shared_trace_mentor_request(effective_message_type) {
            if sender_is_owner {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "Use a regular mentor question for one of your own traces".to_string(),
                ));
            }
            if !trace.user_can_read(sender_user_id, &pool)? {
                return Err(PpdcError::new(
                    403,
                    ErrorType::ApiError,
                    "You no longer have access to this shared trace".to_string(),
                ));
            }
            normalized_post_id =
                find_published_trace_post(trace_id, sender_user_id, &pool)?.map(|post| post.id);
        } else if recipient_is_service_mentor
            || matches!(
                effective_message_type,
                MessageType::Question | MessageType::TarotReadingRequest
            )
        {
            if !sender_is_owner {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "Linked trace must belong to the sender for mentor requests".to_string(),
                ));
            }
        } else if sender_is_owner {
            if !trace.user_can_read(payload.recipient_user_id, &pool)? {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "Recipient must currently have access to the shared trace".to_string(),
                ));
            }
            if normalized_post_id.is_none() {
                normalized_post_id =
                    find_published_trace_post(trace_id, sender_user_id, &pool)?.map(|post| post.id);
            }
        } else if trace.user_id == payload.recipient_user_id {
            if !trace.user_can_read(sender_user_id, &pool)? {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "Sender must currently have access to the shared trace".to_string(),
                ));
            }
            if normalized_post_id.is_none() {
                normalized_post_id =
                    find_published_trace_post(trace_id, sender_user_id, &pool)?.map(|post| post.id);
            }
        } else {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "Linked trace must involve the owner and a current shared-trace reader".to_string(),
            ));
        }
    }

    if let Some(post_id) = payload.post_id {
        let post = Post::find_full(post_id, &pool)?;
        if !PostGrant::user_can_read_post(&post, sender_user_id, &pool)?
            || !PostGrant::user_can_read_post(&post, payload.recipient_user_id, &pool)?
        {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "Sender and recipient must currently have access to the linked post".to_string(),
            ));
        }
        if normalized_trace_id.is_none() {
            normalized_trace_id = post.source_trace_id;
        }
    }

    message.recipient_user_id = Some(payload.recipient_user_id);
    message.landscape_analysis_id = payload.landscape_analysis_id;
    message.trace_id = normalized_trace_id;
    message.post_id = normalized_post_id;
    message.message_type = payload.message_type.unwrap_or(message.message_type);
    message.title = payload.title.unwrap_or_default();
    message.content = payload.content;
    message.attachment_type = payload.attachment_type;
    message.attachment = payload.attachment;
    let message = hydrate_message_reactions(message.update(&pool)?, sender_user_id, &pool)?;
    Ok(Json(message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_message_payload_accepts_reply_to_message_id() {
        let recipient_user_id = Uuid::new_v4();
        let reply_to_message_id = Uuid::new_v4();
        let payload: NewMessageDto = serde_json::from_value(serde_json::json!({
            "recipient_user_id": recipient_user_id,
            "reply_to_message_id": reply_to_message_id,
            "content": "A reply"
        }))
        .unwrap();

        assert_eq!(payload.reply_to_message_id, Some(reply_to_message_id));
    }

    #[test]
    fn reply_accepts_both_conversation_directions() {
        let first_user_id = Uuid::new_v4();
        let second_user_id = Uuid::new_v4();

        assert!(is_same_conversation(
            first_user_id,
            second_user_id,
            first_user_id,
            second_user_id,
        ));
        assert!(is_same_conversation(
            first_user_id,
            second_user_id,
            second_user_id,
            first_user_id,
        ));
    }

    #[test]
    fn reply_rejects_a_different_conversation() {
        assert!(!is_same_conversation(
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
        ));
    }

    #[test]
    fn reply_context_rejects_an_explicit_conflict() {
        assert!(ensure_reply_context_matches("trace_id", None, Some(Uuid::new_v4())).is_ok());

        let trace_id = Uuid::new_v4();
        assert!(ensure_reply_context_matches("trace_id", Some(trace_id), Some(trace_id)).is_ok());
        assert!(
            ensure_reply_context_matches("trace_id", Some(trace_id), Some(Uuid::new_v4()),)
                .is_err()
        );
    }
}
