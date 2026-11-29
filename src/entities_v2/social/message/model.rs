use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::entities_v2::user::UserPublicResponse;

use super::attachment::{MessageAttachment, MessageAttachmentType};
pub use super::enums::{MessageProcessingState, MessageType};
use super::reaction::MessageReactionSummary;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MentorFeedbackScope {
    User,
    Hlp,
    Trace,
    Landmark,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MentorFeedbackMode {
    Reflection,
    Guidance,
    Playful,
    Resource,
    Technical,
    Recognition,
    Support,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MentorFeedbackTone {
    Warm,
    Light,
    Serious,
    Playful,
    Direct,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct MentorFeedbackMetadata {
    pub scope: MentorFeedbackScope,
    pub feedback_mode: MentorFeedbackMode,
    pub tone: MentorFeedbackTone,
    pub subject: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct MessageMetadata {
    pub mentor_feedback: Option<MentorFeedbackMetadata>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft_trace: Option<super::draft_context::DraftMentorSource>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MentorSuggestedActionKind {
    MentorQuestion,
    TarotReading,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct MentorSuggestedAction {
    pub kind: MentorSuggestedActionKind,
    pub label: String,
    pub content: Option<String>,
}

impl MessageMetadata {
    pub fn mentor_feedback(metadata: MentorFeedbackMetadata) -> Self {
        Self {
            mentor_feedback: Some(metadata),
            draft_trace: None,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Message {
    pub id: Uuid,
    pub sender_user_id: Uuid,
    pub recipient_user_id: Option<Uuid>,
    pub conversation_id: Uuid,
    pub position: i64,
    pub landscape_analysis_id: Option<Uuid>,
    pub journal_id: Option<Uuid>,
    pub trace_id: Option<Uuid>,
    pub post_id: Option<Uuid>,
    pub reply_to_message_id: Option<Uuid>,
    pub message_type: MessageType,
    pub processing_state: MessageProcessingState,
    pub title: String,
    pub content: String,
    pub attachment_type: Option<MessageAttachmentType>,
    pub attachment: Option<MessageAttachment>,
    pub suggested_actions: Vec<MentorSuggestedAction>,
    pub metadata: Option<MessageMetadata>,
    #[serde(default)]
    pub reactions: Vec<MessageReactionSummary>,
    #[serde(default)]
    pub images: Vec<crate::entities_v2::social::conversation::images::MessageImage>,
    pub seen_at: Option<NaiveDateTime>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

impl Message {
    pub fn notification_text(&self) -> String {
        if self.content.trim().is_empty() && !self.images.is_empty() {
            if self.images.len() == 1 {
                "📷 Photo".into()
            } else {
                format!("📷 {} photos", self.images.len())
            }
        } else {
            self.content.clone()
        }
    }

    pub fn direct_recipient(&self) -> Result<Uuid, crate::entities_v2::error::PpdcError> {
        self.recipient_user_id.ok_or_else(|| {
            crate::entities_v2::error::PpdcError::new(
                400,
                crate::entities_v2::error::ErrorType::ApiError,
                "This operation requires a direct message".into(),
            )
        })
    }
}

/// One row of the chat screen: the conversation partner, the most recent message
/// exchanged with them, and how many of their messages the viewer hasn't seen.
/// Derived on the fly from `messages` — there is no persisted conversation entity.
#[derive(Serialize)]
pub struct ConversationSummary {
    pub partner: UserPublicResponse,
    pub last_message: Message,
    pub unread_count: i64,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct NewMessageDto {
    pub recipient_user_id: Uuid,
    pub landscape_analysis_id: Option<Uuid>,
    pub trace_id: Option<Uuid>,
    pub post_id: Option<Uuid>,
    pub reply_to_message_id: Option<Uuid>,
    pub message_type: Option<MessageType>,
    pub title: Option<String>,
    pub content: String,
    #[serde(default)]
    pub image_attachment_ids: Vec<Uuid>,
    pub attachment_type: Option<MessageAttachmentType>,
    pub attachment: Option<MessageAttachment>,
    pub writing_thread_id: Option<Uuid>,
    #[serde(alias = "expected_version")]
    pub expected_version_integer: Option<i32>,
}

#[derive(Debug, Clone)]
pub struct NewMessage {
    pub sender_user_id: Uuid,
    pub recipient_user_id: Uuid,
    pub landscape_analysis_id: Option<Uuid>,
    pub journal_id: Option<Uuid>,
    pub trace_id: Option<Uuid>,
    pub post_id: Option<Uuid>,
    pub reply_to_message_id: Option<Uuid>,
    pub message_type: MessageType,
    pub processing_state: MessageProcessingState,
    pub title: String,
    pub content: String,
    pub attachment_type: Option<MessageAttachmentType>,
    pub attachment: Option<MessageAttachment>,
    pub suggested_actions: Vec<MentorSuggestedAction>,
    pub metadata: Option<MessageMetadata>,
}

impl NewMessage {
    pub fn new(payload: NewMessageDto, sender_user_id: Uuid) -> Self {
        Self {
            sender_user_id,
            recipient_user_id: payload.recipient_user_id,
            landscape_analysis_id: payload.landscape_analysis_id,
            journal_id: None,
            trace_id: payload.trace_id,
            post_id: payload.post_id,
            reply_to_message_id: payload.reply_to_message_id,
            message_type: payload.message_type.unwrap_or(MessageType::General),
            processing_state: MessageProcessingState::Processed,
            title: payload.title.unwrap_or_default(),
            content: payload.content,
            attachment_type: payload.attachment_type,
            attachment: payload.attachment,
            suggested_actions: Vec::new(),
            metadata: None,
        }
    }
}
