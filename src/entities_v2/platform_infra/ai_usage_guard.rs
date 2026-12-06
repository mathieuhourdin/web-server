use diesel::prelude::*;
use diesel::sql_query;
use diesel::sql_types::{BigInt, Text, Uuid as SqlUuid};
use serde::Serialize;
use uuid::Uuid;

use crate::db::DbPool;
use crate::entities_v2::{
    error::{ErrorType, PpdcError},
    usage_event::{create_internal_usage_event, UsageEventType},
    user::User,
};

pub(crate) const ATLAS_DESCRIPTION_CALL_NAME: &str = "Writing Atlas / Group Description";
pub(crate) const ATLAS_DOMAIN_DESCRIPTION_CALL_NAME: &str = "Writing Atlas / Domain Descriptions";
pub(crate) const ATLAS_EPISODE_DESCRIPTION_CALL_NAME: &str = "Writing Atlas / Episode Descriptions";

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AiUsageKind {
    MentorQuestion,
    TarotReading,
    Transcription,
    LandscapeAnalysis,
    WalCompilation,
    WritingThreadCompilation,
    WritingAtlasDescription,
}

impl AiUsageKind {
    pub fn as_api_value(self) -> &'static str {
        match self {
            AiUsageKind::MentorQuestion => "mentor_question",
            AiUsageKind::TarotReading => "tarot_reading",
            AiUsageKind::Transcription => "transcription",
            AiUsageKind::LandscapeAnalysis => "landscape_analysis",
            AiUsageKind::WalCompilation => "wal_compilation",
            AiUsageKind::WritingThreadCompilation => "writing_thread_compilation",
            AiUsageKind::WritingAtlasDescription => "writing_atlas_description",
        }
    }

    pub fn daily_limit(self) -> i64 {
        match self {
            AiUsageKind::MentorQuestion => 20,
            AiUsageKind::TarotReading => 10,
            AiUsageKind::Transcription => 20,
            AiUsageKind::LandscapeAnalysis => 30,
            AiUsageKind::WalCompilation => 20,
            AiUsageKind::WritingThreadCompilation => 20,
            AiUsageKind::WritingAtlasDescription => 40,
        }
    }
}

#[derive(QueryableByName)]
struct CountRow {
    #[diesel(sql_type = BigInt)]
    value: i64,
}

pub fn ensure_ai_usage_allowed(
    user: &User,
    session_id: Option<Uuid>,
    kind: AiUsageKind,
    pool: &DbPool,
) -> Result<(), PpdcError> {
    if !user.allows_ai_features() {
        return Err(PpdcError::new(
            403,
            ErrorType::ApiError,
            "AI features are disabled for this account".to_string(),
        )
        .with_details(serde_json::json!({
            "ai_features_enabled": user.ai_features_enabled,
            "ai_features_enabled_by_admin": user.ai_features_enabled_by_admin
        })));
    }

    let current_count = count_recent_ai_usage(user.id, kind, pool)?;
    let limit = kind.daily_limit();
    if current_count >= limit {
        return Err(PpdcError::new(
            429,
            ErrorType::ApiError,
            format!("Daily AI limit reached for {}", kind.as_api_value()),
        )
        .with_details(serde_json::json!({
            "request_kind": kind.as_api_value(),
            "limit": limit,
            "current_count": current_count,
            "window": "24h"
        })));
    }

    super::automation::reserve_ai(user.id, session_id, kind.as_api_value(), pool)?;
    let event_type = match kind {
        AiUsageKind::Transcription => Some(UsageEventType::AiTranscriptionRequested),
        AiUsageKind::WalCompilation => Some(UsageEventType::AiWalCompilationRequested),
        AiUsageKind::WritingThreadCompilation => {
            Some(UsageEventType::AiWritingThreadCompilationRequested)
        }
        _ => None,
    };
    if let Some(event_type) = event_type {
        create_internal_usage_event(user.id, session_id, event_type, None, None, pool)?;
    }

    Ok(())
}

fn count_recent_ai_usage(
    user_id: Uuid,
    kind: AiUsageKind,
    pool: &DbPool,
) -> Result<i64, PpdcError> {
    let mut conn = pool.get()?;

    if matches!(kind, AiUsageKind::WritingAtlasDescription) {
        let count = sql_query(
            "SELECT count(*)::bigint AS value FROM llm_calls WHERE user_id = $1
             AND display_name IN ($2, $3, $4) AND created_at >= NOW() - INTERVAL '24 hours'",
        )
        .bind::<SqlUuid, _>(user_id)
        .bind::<Text, _>(ATLAS_DESCRIPTION_CALL_NAME)
        .bind::<Text, _>(ATLAS_DOMAIN_DESCRIPTION_CALL_NAME)
        .bind::<Text, _>(ATLAS_EPISODE_DESCRIPTION_CALL_NAME)
        .get_result::<CountRow>(&mut conn)?;
        return Ok(count.value);
    }

    let sql = match kind {
        AiUsageKind::MentorQuestion => {
            r#"
            SELECT COUNT(*)::bigint AS value
            FROM messages m
            INNER JOIN users recipient ON recipient.id = m.recipient_user_id
            WHERE m.sender_user_id = $1
              AND m.message_type IN (
                  'QUESTION',
                  'SHARED_TRACE_EXPLANATION_REQUEST',
                  'SHARED_TRACE_TRANSLATION_REQUEST',
                  'JOURNAL_FEEDBACK_REQUEST'
              )
              AND m.created_at >= NOW() - INTERVAL '24 hours'
              AND (
                  recipient.principal_type = 'SERVICE'
                  OR EXISTS (
                      SELECT 1
                      FROM user_roles ur
                      WHERE ur.user_id = recipient.id
                        AND ur.role = 'MENTOR'
                  )
              )
            "#
        }
        AiUsageKind::TarotReading => {
            r#"
            SELECT COUNT(*)::bigint AS value
            FROM messages m
            WHERE m.sender_user_id = $1
              AND m.message_type = 'TAROT_READING_REQUEST'
              AND m.created_at >= NOW() - INTERVAL '24 hours'
            "#
        }
        AiUsageKind::Transcription => {
            r#"
            SELECT COUNT(*)::bigint AS value
            FROM usage_events ue
            WHERE ue.user_id = $1
              AND ue.event_type = 'AI_TRANSCRIPTION_REQUESTED'
              AND ue.occurred_at >= NOW() - INTERVAL '24 hours'
            "#
        }
        AiUsageKind::LandscapeAnalysis => {
            r#"
            SELECT COUNT(*)::bigint AS value
            FROM landscape_analyses la
            WHERE la.user_id = $1
              AND la.landscape_analysis_type IN ('TRACE_INCREMENTAL', 'HLP', 'BIO')
              AND la.created_at >= NOW() - INTERVAL '24 hours'
            "#
        }
        AiUsageKind::WritingThreadCompilation => {
            "SELECT COUNT(*)::bigint AS value FROM usage_events WHERE user_id=$1
                AND event_type='AI_WRITING_THREAD_COMPILATION_REQUESTED' AND occurred_at>=NOW()-INTERVAL '24 hours'"
        }
        AiUsageKind::WritingAtlasDescription => unreachable!("counted above"),
        AiUsageKind::WalCompilation => {
            r#"
            SELECT COUNT(*)::bigint AS value
            FROM usage_events ue
            WHERE ue.user_id = $1
              AND ue.event_type = 'AI_WAL_COMPILATION_REQUESTED'
              AND ue.occurred_at >= NOW() - INTERVAL '24 hours'
            "#
        }
    };

    let count = sql_query(sql)
        .bind::<SqlUuid, _>(user_id)
        .get_result::<CountRow>(&mut conn)?
        .value;

    Ok(count)
}
