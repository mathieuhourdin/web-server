use chrono::{DateTime, NaiveDateTime, Utc};
use diesel::dsl::{not, sql};
use diesel::prelude::*;
use diesel::sql_types::{Bool, Int4, Nullable, Text, Timestamp, Timestamptz, Uuid as SqlUuid};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::db::DbPool;
use crate::entities_v2::error::PpdcError;
use crate::entities_v2::post::PostStatus;
use crate::entities_v2::post_grant::PostGrant;
use crate::entities_v2::records::trace_source_asset::TraceSourceAssetReadableView;
use crate::entities_v2::trace_mention::{TraceMention, TraceMentionInput, TraceMentionUser};
use crate::entities_v2::user_block::UserBlock;
use crate::entities_v2::user_post_state::PostSeenByPreview;
use crate::schema::{posts, traces};

pub use super::enums::{
    TraceComplementAudienceMode, TraceSharingSensitivity, TraceStatus, TraceType,
};

#[cfg(test)]
mod timeout_update_tests {
    use super::*;

    fn assert_timeout(payload: serde_json::Value, expected: Option<Option<DateTime<Utc>>>) {
        let patch: PatchTraceDto = serde_json::from_value(payload.clone()).unwrap();
        let update: UpdateTraceDto = serde_json::from_value(payload).unwrap();
        assert_eq!(patch.timeout_at, expected);
        assert_eq!(update.timeout_at, expected);
    }

    #[test]
    fn omitted_timeout_is_unchanged() {
        assert_timeout(serde_json::json!({"content": "updated"}), None);
    }

    #[test]
    fn continuation_update_distinguishes_absent_null_and_id() {
        let id = Uuid::new_v4();
        for (payload, expected) in [
            (serde_json::json!({}), None),
            (serde_json::json!({"continues_trace_id": null}), Some(None)),
            (
                serde_json::json!({"continues_trace_id": id}),
                Some(Some(id)),
            ),
        ] {
            let patch: PatchTraceDto = serde_json::from_value(payload.clone()).unwrap();
            let update: UpdateTraceDto = serde_json::from_value(payload).unwrap();
            assert_eq!(patch.continues_trace_id, expected);
            assert_eq!(update.continues_trace_id, expected);
        }
    }

    #[test]
    fn null_timeout_explicitly_clears_deadline() {
        assert_timeout(serde_json::json!({"timeout_at": null}), Some(None));
    }

    #[test]
    fn timestamp_sets_deadline() {
        let timestamp = "2026-10-06T18:30:00Z";
        let expected = timestamp.parse::<DateTime<Utc>>().unwrap();
        assert_timeout(
            serde_json::json!({"timeout_at": timestamp}),
            Some(Some(expected)),
        );
    }

    #[test]
    fn invalid_timeout_is_rejected_not_cleared() {
        let payload = serde_json::json!({"timeout_at": "not-a-date"});
        assert!(serde_json::from_value::<PatchTraceDto>(payload.clone()).is_err());
        assert!(serde_json::from_value::<UpdateTraceDto>(payload).is_err());
    }
}

#[derive(Deserialize)]
pub struct NewTraceDto {
    #[serde(default)]
    pub source_message_ids: Vec<Uuid>,
    #[serde(default)]
    pub writing_template_id: Option<Uuid>,
    #[serde(default)]
    pub content: String,
    pub journal_id: Uuid,
    #[serde(default)]
    pub derived_from_trace_id: Option<Uuid>,
    #[serde(default, skip_deserializing)]
    pub interaction_date: Option<NaiveDateTime>,
    #[serde(default, alias = "is_ecrypted")]
    pub is_encrypted: Option<bool>,
    #[serde(default)]
    pub encryption_metadata: Option<Value>,
    #[serde(default)]
    #[serde(alias = "image_asset_id")]
    pub content_image_asset_id: Option<Uuid>,
    #[serde(default)]
    pub sharing_sensitivity: Option<TraceSharingSensitivity>,
    #[serde(default)]
    pub timeout_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub mentioned_user_ids: Vec<Uuid>,
    #[serde(default)]
    pub mentions: Option<Vec<TraceMentionInput>>,
}

#[derive(Deserialize)]
pub struct UpdateTraceDto {
    pub source_message_ids: Option<Vec<Uuid>>,
    #[serde(default, deserialize_with = "crate::serde_helpers::double_option")]
    pub writing_template_id: Option<Option<Uuid>>,
    pub title: Option<String>,
    pub content: Option<String>,
    pub derived_from_trace_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "crate::serde_helpers::double_option")]
    pub continues_trace_id: Option<Option<Uuid>>,
    #[serde(default, skip_deserializing)]
    pub interaction_date: Option<NaiveDateTime>,
    pub status: Option<TraceStatus>,
    #[serde(alias = "image_asset_id")]
    pub content_image_asset_id: Option<Option<Uuid>>,
    pub sharing_sensitivity: Option<TraceSharingSensitivity>,
    #[serde(default, deserialize_with = "crate::serde_helpers::double_option")]
    pub timeout_at: Option<Option<DateTime<Utc>>>,
    pub publish_default_post: Option<bool>,
    #[serde(alias = "expected_version")]
    pub expected_version_integer: Option<i32>,
    pub mentioned_user_ids: Option<Vec<Uuid>>,
    pub mentions: Option<Vec<TraceMentionInput>>,
}

#[derive(Deserialize)]
pub struct PatchTraceDto {
    pub source_message_ids: Option<Vec<Uuid>>,
    #[serde(default, deserialize_with = "crate::serde_helpers::double_option")]
    pub writing_template_id: Option<Option<Uuid>>,
    pub title: Option<String>,
    pub content: Option<String>,
    pub derived_from_trace_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "crate::serde_helpers::double_option")]
    pub continues_trace_id: Option<Option<Uuid>>,
    #[serde(default, skip_deserializing)]
    pub interaction_date: Option<NaiveDateTime>,
    #[serde(alias = "image_asset_id")]
    pub content_image_asset_id: Option<Option<Uuid>>,
    pub sharing_sensitivity: Option<TraceSharingSensitivity>,
    #[serde(default, deserialize_with = "crate::serde_helpers::double_option")]
    pub timeout_at: Option<Option<DateTime<Utc>>>,
    #[serde(alias = "expected_version")]
    pub expected_version_integer: Option<i32>,
    pub mentioned_user_ids: Option<Vec<Uuid>>,
    pub mentions: Option<Vec<TraceMentionInput>>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Trace {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_message_ids: Option<Vec<Uuid>>,
    pub id: Uuid,
    pub derived_from_trace_id: Option<Uuid>,
    #[serde(default)]
    pub continues_trace_id: Option<Uuid>,
    #[serde(default)]
    pub continues_from: Option<super::continuation::TraceContinuationPreview>,
    #[serde(default)]
    pub translation_message: Option<crate::entities_v2::message::Message>,
    #[serde(default)]
    pub language_code: Option<String>,
    #[serde(default)]
    pub writing_template_id: Option<Uuid>,
    #[serde(flatten, default)]
    pub plume: super::plume::PlumeSummary,
    pub parent_trace_id: Option<Uuid>,
    pub complement_audience_mode: Option<TraceComplementAudienceMode>,
    pub title: String,
    pub subtitle: String,
    /// Deprecated read-only alias; chronology uses completion or writing-start.
    pub interaction_date: NaiveDateTime,
    pub content: String,
    pub is_encrypted: bool,
    pub encryption_metadata: Option<Value>,
    pub content_image_asset_id: Option<Uuid>,
    pub sharing_sensitivity: TraceSharingSensitivity,
    pub timeout_start_at: Option<DateTime<Utc>>,
    pub timeout_at: Option<DateTime<Utc>>,
    pub journal_id: Option<Uuid>,
    pub user_id: Uuid,
    pub trace_type: TraceType,
    pub status: TraceStatus,
    pub version_integer: i32,
    pub is_blank: bool,
    pub start_writing_at: Option<NaiveDateTime>,
    pub finalized_at: Option<NaiveDateTime>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
    #[serde(default)]
    pub mentions: Vec<TraceMentionUser>,
    #[serde(default)]
    pub source_assets: Vec<TraceSourceAssetReadableView>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct TraceContentImage {
    pub id: Uuid,
    pub width: Option<i32>,
    pub height: Option<i32>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct TraceListItem {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_message_ids: Option<Vec<Uuid>>,
    pub id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_trace_id: Option<Uuid>,
    pub post_id: Option<Uuid>,
    pub version_integer: Option<i32>,
    pub journal_id: Uuid,
    pub title: String,
    pub subtitle: Option<String>,
    pub content: String,
    pub derived_from_trace_id: Option<Uuid>,
    #[serde(default)]
    pub continues_trace_id: Option<Uuid>,
    #[serde(default)]
    pub continues_from: Option<super::continuation::TraceContinuationPreview>,
    #[serde(default)]
    pub translation_message: Option<crate::entities_v2::message::Message>,
    #[serde(default)]
    pub language_code: Option<String>,
    #[serde(default)]
    pub writing_template_id: Option<Uuid>,
    #[serde(flatten, default)]
    pub plume: super::plume::PlumeSummary,
    pub parent_trace_id: Option<Uuid>,
    pub is_encrypted: Option<bool>,
    pub encryption_metadata: Option<Value>,
    pub content_image_asset_id: Option<Uuid>,
    pub content_image: Option<TraceContentImage>,
    pub sharing_sensitivity: Option<TraceSharingSensitivity>,
    pub timeout_start_at: Option<DateTime<Utc>>,
    pub timeout_at: Option<DateTime<Utc>>,
    pub user_id: Option<Uuid>,
    pub trace_type: Option<TraceType>,
    pub status: Option<TraceStatus>,
    pub start_writing_at: Option<NaiveDateTime>,
    pub finalized_at: Option<NaiveDateTime>,
    pub seen: bool,
    pub last_seen_at: Option<NaiveDateTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_by_preview: Option<PostSeenByPreview>,
    pub interaction_date: NaiveDateTime,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
    pub mentions: Vec<TraceMentionUser>,
    #[serde(default)]
    pub source_assets: Vec<TraceSourceAssetReadableView>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct TraceReadableView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_message_ids: Option<Vec<Uuid>>,
    pub id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_trace_id: Option<Uuid>,
    pub journal_id: Option<Uuid>,
    pub version_integer: Option<i32>,
    pub title: String,
    pub subtitle: Option<String>,
    pub content: String,
    pub derived_from_trace_id: Option<Uuid>,
    #[serde(default)]
    pub continues_trace_id: Option<Uuid>,
    #[serde(default)]
    pub continues_from: Option<super::continuation::TraceContinuationPreview>,
    #[serde(default)]
    pub translation_message: Option<crate::entities_v2::message::Message>,
    #[serde(default)]
    pub language_code: Option<String>,
    #[serde(default)]
    pub writing_template_id: Option<Uuid>,
    #[serde(flatten, default)]
    pub plume: super::plume::PlumeSummary,
    pub parent_trace_id: Option<Uuid>,
    pub complement_audience_mode: Option<TraceComplementAudienceMode>,
    pub is_encrypted: Option<bool>,
    pub encryption_metadata: Option<Value>,
    pub content_image_asset_id: Option<Uuid>,
    pub sharing_sensitivity: Option<TraceSharingSensitivity>,
    pub timeout_start_at: Option<DateTime<Utc>>,
    pub timeout_at: Option<DateTime<Utc>>,
    pub user_id: Option<Uuid>,
    pub trace_type: Option<TraceType>,
    pub status: Option<TraceStatus>,
    pub start_writing_at: Option<NaiveDateTime>,
    pub finalized_at: Option<NaiveDateTime>,
    pub seen: bool,
    pub last_seen_at: Option<NaiveDateTime>,
    pub interaction_date: NaiveDateTime,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
    pub mentions: Vec<TraceMentionUser>,
    #[serde(default)]
    pub source_assets: Vec<TraceSourceAssetReadableView>,
}

/// Only the single-trace reader response carries an audience badge.
#[derive(Serialize)]
pub struct TraceDetailView {
    #[serde(flatten)]
    pub trace: TraceReadableView,
    pub sharing_reach: Option<super::sharing_reach::SharingReach>,
}

#[derive(QueryableByName, Debug)]
pub(crate) struct TraceRow {
    #[diesel(sql_type = SqlUuid)]
    pub id: Uuid,
    #[diesel(sql_type = Nullable<SqlUuid>)]
    pub derived_from_trace_id: Option<Uuid>,
    #[diesel(sql_type = Nullable<SqlUuid>)]
    pub continues_trace_id: Option<Uuid>,
    #[diesel(sql_type = Nullable<SqlUuid>)]
    pub parent_trace_id: Option<Uuid>,
    #[diesel(sql_type = Text)]
    pub title: String,
    #[diesel(sql_type = Text)]
    pub subtitle: String,
    #[diesel(sql_type = Timestamp)]
    pub interaction_date: NaiveDateTime,
    #[diesel(sql_type = Text)]
    pub content: String,
    #[diesel(sql_type = Bool)]
    pub is_encrypted: bool,
    #[diesel(sql_type = Nullable<Text>)]
    pub encryption_metadata: Option<String>,
    #[diesel(sql_type = Nullable<SqlUuid>)]
    pub content_image_asset_id: Option<Uuid>,
    #[diesel(sql_type = Text)]
    pub sharing_sensitivity: String,
    #[diesel(sql_type = Nullable<Timestamptz>)]
    pub timeout_start_at: Option<DateTime<Utc>>,
    #[diesel(sql_type = Nullable<Timestamptz>)]
    pub timeout_at: Option<DateTime<Utc>>,
    #[diesel(sql_type = Nullable<SqlUuid>)]
    pub journal_id: Option<Uuid>,
    #[diesel(sql_type = SqlUuid)]
    pub user_id: Uuid,
    #[diesel(sql_type = Text)]
    pub trace_type: String,
    #[diesel(sql_type = Text)]
    pub status: String,
    #[diesel(sql_type = Int4)]
    pub version_integer: i32,
    #[diesel(sql_type = Bool)]
    pub is_blank: bool,
    #[diesel(sql_type = Nullable<Timestamp>)]
    pub start_writing_at: Option<NaiveDateTime>,
    #[diesel(sql_type = Nullable<Timestamp>)]
    pub finalized_at: Option<NaiveDateTime>,
    #[diesel(sql_type = Timestamp)]
    pub created_at: NaiveDateTime,
    #[diesel(sql_type = Timestamp)]
    pub updated_at: NaiveDateTime,
    #[diesel(sql_type = Nullable<Text>)]
    pub language_code: Option<String>,
    #[diesel(sql_type = Nullable<SqlUuid>)]
    pub writing_template_id: Option<Uuid>,
}

impl From<TraceRow> for Trace {
    fn from(row: TraceRow) -> Self {
        Trace {
            source_message_ids: None,
            id: row.id,
            derived_from_trace_id: row.derived_from_trace_id,
            continues_trace_id: row.continues_trace_id,
            continues_from: None,
            translation_message: None,
            parent_trace_id: row.parent_trace_id,
            // TraceRow is only used by collection queries that explicitly exclude
            // complements; complement hydration goes through `hydrate.rs`.
            complement_audience_mode: None,
            title: row.title,
            subtitle: row.subtitle,
            interaction_date: row.interaction_date,
            content: row.content,
            is_encrypted: row.is_encrypted,
            encryption_metadata: row
                .encryption_metadata
                .and_then(|json| serde_json::from_str::<Value>(&json).ok()),
            content_image_asset_id: row.content_image_asset_id,
            sharing_sensitivity: TraceSharingSensitivity::from_db(&row.sharing_sensitivity),
            timeout_start_at: row.timeout_start_at,
            timeout_at: row.timeout_at,
            journal_id: row.journal_id,
            user_id: row.user_id,
            trace_type: TraceType::from_db(&row.trace_type),
            status: TraceStatus::from_db(&row.status),
            version_integer: row.version_integer,
            is_blank: row.is_blank,
            start_writing_at: row.start_writing_at,
            finalized_at: row.finalized_at,
            created_at: row.created_at,
            updated_at: row.updated_at,
            language_code: row.language_code,
            writing_template_id: row.writing_template_id,
            plume: Default::default(),
            mentions: vec![],
            source_assets: vec![],
        }
    }
}

impl Trace {
    pub fn user_can_publish(&self, publisher_id: Uuid, pool: &DbPool) -> Result<bool, PpdcError> {
        if self.trace_type == TraceType::TraceComplement {
            let parent_id = self.parent_trace_id.ok_or_else(PpdcError::unauthorized)?;
            let parent = Trace::find_full_trace(parent_id, pool)?;
            return Ok(parent.user_id == publisher_id
                && parent.status == TraceStatus::Finalized
                && !parent.is_encrypted
                && !UserBlock::exists_in_either_direction(self.user_id, publisher_id, pool)?);
        }
        if self.user_id == publisher_id {
            return Ok(true);
        }
        if self.trace_type != TraceType::UserTrace
            || self.status != TraceStatus::Finalized
            || self.is_encrypted
            || UserBlock::exists_in_either_direction(self.user_id, publisher_id, pool)?
        {
            return Ok(false);
        }
        Ok(diesel::select(diesel::dsl::exists(
            crate::schema::trace_mentions::table
                .filter(crate::schema::trace_mentions::trace_id.eq(self.id))
                .filter(crate::schema::trace_mentions::mentioned_user_id.eq(publisher_id))
                .filter(crate::schema::trace_mentions::removed_at.is_null())
                .filter(crate::schema::trace_mentions::allows_reshare.eq(true)),
        ))
        .get_result::<bool>(&mut pool.get()?)?)
    }

    pub fn user_can_read(&self, viewer_user_id: Uuid, pool: &DbPool) -> Result<bool, PpdcError> {
        if self.user_id == viewer_user_id {
            return Ok(true);
        }
        if self.status != TraceStatus::Finalized || self.is_encrypted {
            return Ok(false);
        }
        if UserBlock::exists_in_either_direction(self.user_id, viewer_user_id, pool)? {
            return Ok(false);
        }
        if self.trace_type == TraceType::TraceComplement {
            let parent_id = self.parent_trace_id.ok_or_else(PpdcError::unauthorized)?;
            let parent = Trace::find_full_trace(parent_id, pool)?;
            if parent.status != TraceStatus::Finalized
                || parent.is_encrypted
                || UserBlock::exists_in_either_direction(parent.user_id, viewer_user_id, pool)?
            {
                return Ok(false);
            }
            // The parent owner can review an unpublished contribution.
            if parent.user_id == viewer_user_id {
                return Ok(true);
            }
        } else if TraceMention::active_mention_exists(self.id, viewer_user_id, pool)? {
            return Ok(true);
        }
        Ok(
            crate::entities_v2::post::Post::find_readable_for_trace(self.id, viewer_user_id, pool)?
                .is_some(),
        )
    }

    pub fn effective_datetime(&self) -> NaiveDateTime {
        self.finalized_at
            .or(self.start_writing_at)
            .unwrap_or(self.created_at)
    }

    pub fn find_visible_complements_for_parent_paginated(
        parent_trace_id: Uuid,
        viewer_user_id: Uuid,
        parent_is_owned_by_viewer: bool,
        offset: i64,
        limit: i64,
        pool: &DbPool,
    ) -> Result<(Vec<Trace>, i64), PpdcError> {
        let _ = parent_is_owned_by_viewer;
        let predicate = format!(
            "(traces.user_id = '{viewer_user_id}' OR EXISTS (
                SELECT 1 FROM traces parent WHERE parent.id = traces.parent_trace_id
                  AND parent.user_id = '{viewer_user_id}'
            ) OR EXISTS (
                SELECT 1 FROM posts p WHERE p.publication_channel_id IS NULL AND p.source_trace_id = traces.id
                  AND trace_publication_readable(p.id, '{viewer_user_id}')
            ))"
        );
        let mut conn = pool.get()?;
        let total = traces::table
            .filter(traces::parent_trace_id.eq(Some(parent_trace_id)))
            .filter(traces::trace_type.eq(TraceType::TraceComplement.to_db()))
            .filter(traces::status.eq(TraceStatus::Finalized.to_db()))
            .filter(sql::<Bool>(&predicate))
            .filter(sql::<Bool>(&format!(
                "NOT EXISTS (SELECT 1 FROM user_blocks b WHERE
                (b.blocker_user_id = traces.user_id AND b.blocked_user_id = '{viewer_user_id}') OR
                (b.blocked_user_id = traces.user_id AND b.blocker_user_id = '{viewer_user_id}'))"
            )))
            .count()
            .get_result::<i64>(&mut conn)?;
        let ids = traces::table
            .filter(traces::parent_trace_id.eq(Some(parent_trace_id)))
            .filter(traces::trace_type.eq(TraceType::TraceComplement.to_db()))
            .filter(traces::status.eq(TraceStatus::Finalized.to_db()))
            .filter(sql::<Bool>(&predicate))
            .filter(sql::<Bool>(&format!(
                "NOT EXISTS (SELECT 1 FROM user_blocks b WHERE
                (b.blocker_user_id = traces.user_id AND b.blocked_user_id = '{viewer_user_id}') OR
                (b.blocked_user_id = traces.user_id AND b.blocker_user_id = '{viewer_user_id}'))"
            )))
            .select(traces::id)
            .order(traces::created_at.asc())
            .then_order_by(traces::id.asc())
            .offset(offset)
            .limit(limit)
            .load::<Uuid>(&mut conn)?;
        drop(conn);

        let traces_by_id = Trace::find_full_traces_by_ids(&ids, pool)?
            .into_iter()
            .map(|trace| (trace.id, trace))
            .collect::<std::collections::HashMap<_, _>>();
        let items = ids
            .into_iter()
            .filter_map(|id| traces_by_id.get(&id).cloned())
            .collect();
        Ok((items, total))
    }

    pub fn find_draft_for_journal(
        journal_id: Uuid,
        pool: &DbPool,
    ) -> Result<Option<Trace>, PpdcError> {
        let mut conn = pool.get()?;

        let row = diesel::sql_query(
            "SELECT t.id, t.derived_from_trace_id, t.continues_trace_id, t.parent_trace_id, t.title, t.subtitle, t.interaction_date, t.content, t.is_encrypted, t.encryption_metadata::text AS encryption_metadata, t.content_image_asset_id, t.sharing_sensitivity, t.timeout_start_at, t.timeout_at, t.journal_id, t.user_id, t.trace_type, t.status, t.version_integer, t.is_blank, t.start_writing_at, t.finalized_at, t.created_at, t.updated_at, t.language_code, t.writing_template_id
             FROM journals j
             JOIN traces t
               ON t.id = j.current_draft_id
             WHERE j.id = $1
               AND t.journal_id = $1
               AND t.trace_type = 'USER_TRACE'
               AND t.status = 'DRAFT'",
        )
        .bind::<SqlUuid, _>(journal_id)
        .get_result::<TraceRow>(&mut conn)
        .optional()?;

        Ok(row.map(Trace::from))
    }

    fn find_first_user_trace_for_user(
        user_id: Uuid,
        pool: &DbPool,
    ) -> Result<Option<Trace>, PpdcError> {
        let mut conn = pool.get()?;

        let row = diesel::sql_query(
            "SELECT id, derived_from_trace_id, continues_trace_id, parent_trace_id, title, subtitle, interaction_date, content, is_encrypted, encryption_metadata::text AS encryption_metadata, content_image_asset_id, sharing_sensitivity, timeout_start_at, timeout_at, journal_id, user_id, trace_type, status, version_integer, is_blank, start_writing_at, finalized_at, created_at, updated_at, language_code, writing_template_id
             FROM traces
             WHERE user_id = $1
               AND trace_type = 'USER_TRACE'
             ORDER BY COALESCE(finalized_at,start_writing_at,created_at) ASC NULLS LAST, created_at ASC
             LIMIT 1",
        )
        .bind::<SqlUuid, _>(user_id)
        .get_result::<TraceRow>(&mut conn)
        .optional()?;

        Ok(row.map(Trace::from))
    }

    pub fn get_most_recent_for_user(
        user_id: Uuid,
        pool: &DbPool,
    ) -> Result<Option<Trace>, PpdcError> {
        let mut conn = pool.get()?;

        let row = diesel::sql_query(
            "SELECT id, derived_from_trace_id, continues_trace_id, parent_trace_id, title, subtitle, interaction_date, content, is_encrypted, encryption_metadata::text AS encryption_metadata, content_image_asset_id, sharing_sensitivity, timeout_start_at, timeout_at, journal_id, user_id, trace_type, status, version_integer, is_blank, start_writing_at, finalized_at, created_at, updated_at, language_code, writing_template_id
             FROM traces
             WHERE user_id = $1
               AND trace_type <> 'TRACE_COMPLEMENT'
             ORDER BY COALESCE(finalized_at,start_writing_at,created_at) DESC NULLS LAST, created_at DESC
             LIMIT 1",
        )
        .bind::<SqlUuid, _>(user_id)
        .get_result::<TraceRow>(&mut conn)
        .optional()?;

        Ok(row.map(Trace::from))
    }

    pub fn get_between(
        user_id: Uuid,
        start_trace_id: Uuid,
        end_trace_id: Uuid,
        pool: &DbPool,
    ) -> Result<Vec<Trace>, PpdcError> {
        let start_trace = Trace::find_full_trace(start_trace_id, pool)?;
        let end_trace = Trace::find_full_trace(end_trace_id, pool)?;

        let from = start_trace.effective_datetime();
        let to = end_trace.effective_datetime();

        let mut conn = pool.get()?;

        let rows = diesel::sql_query(
            "SELECT id, derived_from_trace_id, continues_trace_id, parent_trace_id, title, subtitle, interaction_date, content, is_encrypted, encryption_metadata::text AS encryption_metadata, content_image_asset_id, sharing_sensitivity, timeout_start_at, timeout_at, journal_id, user_id, trace_type, status, version_integer, is_blank, start_writing_at, finalized_at, created_at, updated_at, language_code, writing_template_id
             FROM traces
             WHERE user_id = $1
               AND trace_type <> 'TRACE_COMPLEMENT'
               AND COALESCE(finalized_at,start_writing_at,created_at) BETWEEN $2 AND $3
             ORDER BY COALESCE(finalized_at,start_writing_at,created_at) ASC, created_at ASC",
        )
        .bind::<SqlUuid, _>(user_id)
        .bind::<Timestamp, _>(from)
        .bind::<Timestamp, _>(to)
        .load::<TraceRow>(&mut conn)?;

        Ok(rows.into_iter().map(Trace::from).collect())
    }

    pub fn get_before(
        user_id: Uuid,
        trace_id: Uuid,
        pool: &DbPool,
    ) -> Result<Vec<Trace>, PpdcError> {
        let trace = Trace::find_full_trace(trace_id, pool)?;
        let until = trace.effective_datetime();

        let mut conn = pool.get()?;

        let rows = diesel::sql_query(
            "SELECT id, derived_from_trace_id, continues_trace_id, parent_trace_id, title, subtitle, interaction_date, content, is_encrypted, encryption_metadata::text AS encryption_metadata, content_image_asset_id, sharing_sensitivity, timeout_start_at, timeout_at, journal_id, user_id, trace_type, status, version_integer, is_blank, start_writing_at, finalized_at, created_at, updated_at, language_code, writing_template_id
             FROM traces
             WHERE user_id = $1
               AND trace_type <> 'TRACE_COMPLEMENT'
               AND (COALESCE(finalized_at,start_writing_at,created_at),created_at,id) <= ($2,$3,$4)
             ORDER BY COALESCE(finalized_at,start_writing_at,created_at) ASC, created_at ASC,id ASC",
        )
        .bind::<SqlUuid, _>(user_id)
        .bind::<Timestamp, _>(until)
        .bind::<Timestamp, _>(trace.created_at)
        .bind::<diesel::sql_types::Uuid, _>(trace.id)
        .load::<TraceRow>(&mut conn)?;

        Ok(rows.into_iter().map(Trace::from).collect())
    }

    pub fn get_first(user_id: Uuid, pool: &DbPool) -> Result<Option<Trace>, PpdcError> {
        let mut conn = pool.get()?;

        let latest_hlp = diesel::sql_query(
            "SELECT id, derived_from_trace_id, continues_trace_id, parent_trace_id, title, subtitle, interaction_date, content, is_encrypted, encryption_metadata::text AS encryption_metadata, content_image_asset_id, sharing_sensitivity, timeout_start_at, timeout_at, journal_id, user_id, trace_type, status, version_integer, is_blank, start_writing_at, finalized_at, created_at, updated_at, language_code, writing_template_id
             FROM traces
             WHERE user_id = $1
               AND trace_type = 'HIGH_LEVEL_PROJECTS_DEFINITION'
             ORDER BY COALESCE(finalized_at,start_writing_at,created_at) DESC NULLS LAST, created_at DESC
             LIMIT 1",
        )
        .bind::<SqlUuid, _>(user_id)
        .get_result::<TraceRow>(&mut conn)
        .optional()?;

        if let Some(row) = latest_hlp {
            return Ok(Some(row.into()));
        }

        let latest_bio = diesel::sql_query(
            "SELECT id, derived_from_trace_id, continues_trace_id, parent_trace_id, title, subtitle, interaction_date, content, is_encrypted, encryption_metadata::text AS encryption_metadata, content_image_asset_id, sharing_sensitivity, timeout_start_at, timeout_at, journal_id, user_id, trace_type, status, version_integer, is_blank, start_writing_at, finalized_at, created_at, updated_at, language_code, writing_template_id
             FROM traces
             WHERE user_id = $1
               AND trace_type = 'BIO_TRACE'
             ORDER BY COALESCE(finalized_at,start_writing_at,created_at) DESC NULLS LAST, created_at DESC
             LIMIT 1",
        )
        .bind::<SqlUuid, _>(user_id)
        .get_result::<TraceRow>(&mut conn)
        .optional()?;

        if let Some(row) = latest_bio {
            return Ok(Some(row.into()));
        }

        Trace::find_first_user_trace_for_user(user_id, pool)
    }

    pub fn get_next(
        user_id: Uuid,
        trace_id: Uuid,
        pool: &DbPool,
    ) -> Result<Option<Trace>, PpdcError> {
        let trace = Trace::find_full_trace(trace_id, pool)?;

        if trace.trace_type == TraceType::HighLevelProjectsDefinition {
            let mut conn = pool.get()?;

            let latest_bio = diesel::sql_query(
                "SELECT id, derived_from_trace_id, continues_trace_id, parent_trace_id, title, subtitle, interaction_date, content, is_encrypted, encryption_metadata::text AS encryption_metadata, content_image_asset_id, sharing_sensitivity, timeout_start_at, timeout_at, journal_id, user_id, trace_type, status, is_blank, start_writing_at, finalized_at, created_at, updated_at, language_code, writing_template_id
                 FROM traces
                 WHERE user_id = $1
                   AND trace_type = 'BIO_TRACE'
                 ORDER BY COALESCE(finalized_at,start_writing_at,created_at) DESC NULLS LAST, created_at DESC
                 LIMIT 1",
            )
            .bind::<SqlUuid, _>(user_id)
            .get_result::<TraceRow>(&mut conn)
            .optional()?;

            if let Some(row) = latest_bio {
                return Ok(Some(row.into()));
            }

            return Trace::find_first_user_trace_for_user(user_id, pool);
        }

        if trace.trace_type == TraceType::BioTrace {
            return Trace::find_first_user_trace_for_user(user_id, pool);
        }

        let reference_ts = trace.effective_datetime();
        let mut conn = pool.get()?;

        let next = diesel::sql_query(
            "SELECT id, derived_from_trace_id, continues_trace_id, parent_trace_id, title, subtitle, interaction_date, content, is_encrypted, encryption_metadata::text AS encryption_metadata, content_image_asset_id, sharing_sensitivity, timeout_start_at, timeout_at, journal_id, user_id, trace_type, status, version_integer, is_blank, start_writing_at, finalized_at, created_at, updated_at, language_code, writing_template_id
             FROM traces
             WHERE user_id = $1
               AND trace_type = 'USER_TRACE'
               AND (COALESCE(finalized_at,start_writing_at,created_at),created_at,id) > ($2,$3,$4)
             ORDER BY COALESCE(finalized_at,start_writing_at,created_at) ASC, created_at ASC,id ASC
             LIMIT 1",
        )
        .bind::<SqlUuid, _>(user_id)
        .bind::<Timestamp, _>(reference_ts)
        .bind::<Timestamp, _>(trace.created_at)
        .bind::<diesel::sql_types::Uuid, _>(trace.id)
        .get_result::<TraceRow>(&mut conn)
        .optional()?;

        Ok(next.map(Trace::from))
    }

    pub fn get_all_for_user(user_id: Uuid, pool: &DbPool) -> Result<Vec<Trace>, PpdcError> {
        let (items, _) = Self::get_all_for_user_paginated(user_id, 0, i64::MAX / 4, pool)?;
        Ok(items)
    }

    pub fn get_all_for_user_paginated(
        user_id: Uuid,
        offset: i64,
        limit: i64,
        pool: &DbPool,
    ) -> Result<(Vec<Trace>, i64), PpdcError> {
        let mut conn = pool.get()?;

        let total = diesel::sql_query(
            "SELECT COUNT(*)::bigint AS count
             FROM traces
             WHERE user_id = $1
               AND trace_type <> 'TRACE_COMPLEMENT'",
        )
        .bind::<SqlUuid, _>(user_id)
        .get_result::<CountRow>(&mut conn)?
        .count;

        let rows = diesel::sql_query(
            "SELECT id, derived_from_trace_id, continues_trace_id, parent_trace_id, title, subtitle, interaction_date, content, is_encrypted, encryption_metadata::text AS encryption_metadata, content_image_asset_id, sharing_sensitivity, timeout_start_at, timeout_at, journal_id, user_id, trace_type, status, version_integer, is_blank, start_writing_at, finalized_at, created_at, updated_at, language_code, writing_template_id
             FROM traces
             WHERE user_id = $1
               AND trace_type <> 'TRACE_COMPLEMENT'
             ORDER BY COALESCE(finalized_at,start_writing_at,created_at) DESC NULLS LAST, created_at DESC
             OFFSET $2
             LIMIT $3",
        )
        .bind::<SqlUuid, _>(user_id)
        .bind::<diesel::sql_types::BigInt, _>(offset)
        .bind::<diesel::sql_types::BigInt, _>(limit)
        .load::<TraceRow>(&mut conn)?;

        Ok((rows.into_iter().map(Trace::from).collect(), total))
    }

    pub fn get_all_for_journal(journal_id: Uuid, pool: &DbPool) -> Result<Vec<Trace>, PpdcError> {
        let (items, _) = Self::get_for_journal_paginated(
            journal_id,
            Uuid::nil(),
            0,
            i64::MAX / 4,
            None,
            TraceStatus::Finalized,
            None,
            pool,
        )?;
        Ok(items)
    }

    pub fn get_for_journal_paginated(
        journal_id: Uuid,
        viewer_user_id: Uuid,
        offset: i64,
        limit: i64,
        sharing_sensitivity: Option<TraceSharingSensitivity>,
        status: TraceStatus,
        seen: Option<bool>,
        pool: &DbPool,
    ) -> Result<(Vec<Trace>, i64), PpdcError> {
        type TraceTuple = (
            Uuid,
            Option<Uuid>,
            Option<Uuid>,
            Option<Uuid>,
            String,
            String,
            NaiveDateTime,
            String,
            bool,
            Option<String>,
            Option<Uuid>,
            String,
            Option<DateTime<Utc>>,
            Option<DateTime<Utc>>,
            Option<Uuid>,
            Uuid,
            String,
            String,
            i32,
            bool,
            Option<NaiveDateTime>,
            Option<NaiveDateTime>,
            NaiveDateTime,
            NaiveDateTime,
            Option<String>,
            Option<Uuid>,
        );

        let mut conn = pool.get()?;
        let seen_trace_ids = if seen.is_some() {
            crate::entities_v2::user_post_state::UserPostState::find_seen_trace_ids_for_user(
                viewer_user_id,
                pool,
            )?
        } else {
            vec![]
        };

        let mut count_query = traces::table
            .filter(traces::journal_id.eq(journal_id))
            .filter(traces::trace_type.eq(TraceType::UserTrace.to_db()))
            .filter(traces::status.eq(status.to_db()))
            .into_boxed();
        if let Some(sharing_sensitivity_filter) = sharing_sensitivity {
            count_query = count_query
                .filter(traces::sharing_sensitivity.eq(sharing_sensitivity_filter.to_db()));
        }
        if let Some(seen) = seen {
            if seen {
                if seen_trace_ids.is_empty() {
                    return Ok((vec![], 0));
                }
                count_query = count_query.filter(traces::id.eq_any(seen_trace_ids.clone()));
            } else if !seen_trace_ids.is_empty() {
                count_query = count_query.filter(not(traces::id.eq_any(seen_trace_ids.clone())));
            }
        }
        let total = count_query.count().get_result::<i64>(&mut conn)?;

        let mut query = traces::table
            .filter(traces::journal_id.eq(journal_id))
            .filter(traces::trace_type.eq(TraceType::UserTrace.to_db()))
            .filter(traces::status.eq(status.to_db()))
            .into_boxed();
        if let Some(sharing_sensitivity_filter) = sharing_sensitivity {
            query =
                query.filter(traces::sharing_sensitivity.eq(sharing_sensitivity_filter.to_db()));
        }
        if let Some(seen) = seen {
            if seen {
                query = query.filter(traces::id.eq_any(seen_trace_ids));
            } else if !seen_trace_ids.is_empty() {
                query = query.filter(not(traces::id.eq_any(seen_trace_ids)));
            }
        }

        let rows = query
            .select((
                traces::id,
                traces::derived_from_trace_id,
                traces::continues_trace_id,
                traces::parent_trace_id,
                traces::title,
                traces::subtitle,
                traces::interaction_date,
                traces::content,
                traces::is_encrypted,
                sql::<Nullable<Text>>("encryption_metadata::text"),
                traces::content_image_asset_id,
                traces::sharing_sensitivity,
                sql::<Nullable<Timestamptz>>("timeout_start_at"),
                sql::<Nullable<Timestamptz>>("timeout_at"),
                traces::journal_id.nullable(),
                traces::user_id,
                traces::trace_type,
                traces::status,
                traces::version_integer,
                traces::is_blank,
                traces::start_writing_at,
                traces::finalized_at,
                traces::created_at,
                traces::updated_at,
                traces::language_code,
                traces::writing_template_id,
            ))
            .order(traces::finalized_at.desc().nulls_last())
            .then_order_by(traces::created_at.desc())
            .offset(offset)
            .limit(limit)
            .load::<TraceTuple>(&mut conn)?;

        Ok((
            rows.into_iter()
                .map(
                    |(
                        id,
                        derived_from_trace_id,
                        continues_trace_id,
                        parent_trace_id,
                        title,
                        subtitle,
                        interaction_date,
                        content,
                        is_encrypted,
                        encryption_metadata,
                        content_image_asset_id,
                        sharing_sensitivity_raw,
                        timeout_start_at,
                        timeout_at,
                        journal_id,
                        user_id,
                        trace_type_raw,
                        status_raw,
                        version_integer,
                        is_blank,
                        start_writing_at,
                        finalized_at,
                        created_at,
                        updated_at,
                        language_code,
                        writing_template_id,
                    )| Trace {
                        source_message_ids: None,
                        id,
                        derived_from_trace_id,
                        continues_trace_id,
                        continues_from: None,
                        translation_message: None,
                        parent_trace_id,
                        complement_audience_mode: None,
                        title,
                        subtitle,
                        interaction_date,
                        content,
                        is_encrypted,
                        encryption_metadata: encryption_metadata
                            .and_then(|json| serde_json::from_str::<Value>(&json).ok()),
                        content_image_asset_id,
                        sharing_sensitivity: TraceSharingSensitivity::from_db(
                            &sharing_sensitivity_raw,
                        ),
                        timeout_start_at,
                        timeout_at,
                        journal_id,
                        user_id,
                        trace_type: TraceType::from_db(&trace_type_raw),
                        status: TraceStatus::from_db(&status_raw),
                        version_integer,
                        is_blank,
                        start_writing_at,
                        finalized_at,
                        created_at,
                        updated_at,
                        language_code,
                        writing_template_id,
                        plume: Default::default(),
                        mentions: vec![],
                        source_assets: vec![],
                    },
                )
                .collect(),
            total,
        ))
    }

    pub fn find_rank_for_journal(
        journal_id: Uuid,
        viewer_user_id: Uuid,
        target_trace_id: Uuid,
        sharing_sensitivity: Option<TraceSharingSensitivity>,
        status: TraceStatus,
        seen: Option<bool>,
        pool: &DbPool,
    ) -> Result<Option<i64>, PpdcError> {
        let mut conn = pool.get()?;
        let seen_trace_ids = if seen.is_some() {
            crate::entities_v2::user_post_state::UserPostState::find_seen_trace_ids_for_user(
                viewer_user_id,
                pool,
            )?
        } else {
            vec![]
        };

        let mut query = traces::table
            .filter(traces::journal_id.eq(journal_id))
            .filter(traces::trace_type.eq(TraceType::UserTrace.to_db()))
            .filter(traces::status.eq(status.to_db()))
            .into_boxed();
        if let Some(sharing_sensitivity_filter) = sharing_sensitivity {
            query =
                query.filter(traces::sharing_sensitivity.eq(sharing_sensitivity_filter.to_db()));
        }
        if let Some(seen) = seen {
            if seen {
                if seen_trace_ids.is_empty() {
                    return Ok(None);
                }
                query = query.filter(traces::id.eq_any(seen_trace_ids));
            } else if !seen_trace_ids.is_empty() {
                query = query.filter(not(traces::id.eq_any(seen_trace_ids)));
            }
        }

        let ordered_ids = query
            .select(traces::id)
            .order(traces::finalized_at.desc().nulls_last())
            .then_order_by(traces::created_at.desc())
            .load::<Uuid>(&mut conn)?;

        Ok(ordered_ids
            .into_iter()
            .position(|trace_id| trace_id == target_trace_id)
            .map(|index| index as i64 + 1))
    }

    pub fn find_list_items_for_owner_paginated(
        owner_user_id: Uuid,
        offset: i64,
        limit: i64,
        status: TraceStatus,
        journal_id: Option<Uuid>,
        sharing_sensitivity: Option<TraceSharingSensitivity>,
        has_post: Option<bool>,
        seen: Option<bool>,
        pool: &DbPool,
    ) -> Result<(Vec<TraceListItem>, i64), PpdcError> {
        type TraceListItemTuple = (
            Uuid,
            Option<Uuid>,
            Option<Uuid>,
            Option<Uuid>,
            Option<Uuid>,
            String,
            String,
            NaiveDateTime,
            String,
            bool,
            Option<String>,
            Option<Uuid>,
            String,
            Option<DateTime<Utc>>,
            Option<DateTime<Utc>>,
            Uuid,
            String,
            String,
            i32,
            Option<NaiveDateTime>,
            Option<NaiveDateTime>,
            NaiveDateTime,
            NaiveDateTime,
            Option<String>,
            Option<Uuid>,
        );

        let mut conn = pool.get()?;
        let seen_trace_ids = if seen.is_some() {
            crate::entities_v2::user_post_state::UserPostState::find_seen_trace_ids_for_user(
                owner_user_id,
                pool,
            )?
        } else {
            vec![]
        };

        let mut count_query = traces::table
            .left_join(
                posts::table.on(posts::publication_channel_id.is_null().and(
                    posts::source_trace_id
                        .eq(traces::id.nullable())
                        .and(posts::user_id.eq(traces::user_id)),
                )),
            )
            .filter(traces::user_id.eq(owner_user_id))
            .filter(traces::trace_type.eq(TraceType::UserTrace.to_db()))
            .filter(traces::status.eq(status.to_db()))
            .into_boxed();
        if let Some(journal_id) = journal_id {
            count_query = count_query.filter(traces::journal_id.eq(journal_id));
        }
        if let Some(sharing_sensitivity) = sharing_sensitivity {
            count_query =
                count_query.filter(traces::sharing_sensitivity.eq(sharing_sensitivity.to_db()));
        }
        if let Some(has_post) = has_post {
            count_query = if has_post {
                count_query.filter(posts::id.is_not_null())
            } else {
                count_query.filter(posts::id.is_null())
            };
        }
        if let Some(seen) = seen {
            if seen {
                if seen_trace_ids.is_empty() {
                    return Ok((vec![], 0));
                }
                count_query = count_query.filter(traces::id.eq_any(seen_trace_ids.clone()));
            } else if !seen_trace_ids.is_empty() {
                count_query = count_query.filter(not(traces::id.eq_any(seen_trace_ids.clone())));
            }
        }
        let total = count_query.count().get_result::<i64>(&mut conn)?;

        let mut query = traces::table
            .left_join(
                posts::table.on(posts::publication_channel_id.is_null().and(
                    posts::source_trace_id
                        .eq(traces::id.nullable())
                        .and(posts::user_id.eq(traces::user_id)),
                )),
            )
            .filter(traces::user_id.eq(owner_user_id))
            .filter(traces::trace_type.eq(TraceType::UserTrace.to_db()))
            .filter(traces::status.eq(status.to_db()))
            .into_boxed();
        if let Some(journal_id) = journal_id {
            query = query.filter(traces::journal_id.eq(journal_id));
        }
        if let Some(sharing_sensitivity) = sharing_sensitivity {
            query = query.filter(traces::sharing_sensitivity.eq(sharing_sensitivity.to_db()));
        }
        if let Some(has_post) = has_post {
            query = if has_post {
                query.filter(posts::id.is_not_null())
            } else {
                query.filter(posts::id.is_null())
            };
        }
        if let Some(seen) = seen {
            if seen {
                query = query.filter(traces::id.eq_any(seen_trace_ids));
            } else if !seen_trace_ids.is_empty() {
                query = query.filter(not(traces::id.eq_any(seen_trace_ids)));
            }
        }

        let rows = query
            .select((
                traces::id,
                posts::id.nullable(),
                traces::derived_from_trace_id,
                traces::continues_trace_id,
                traces::parent_trace_id,
                traces::title,
                traces::subtitle,
                traces::interaction_date,
                traces::content,
                traces::is_encrypted,
                sql::<Nullable<Text>>("encryption_metadata::text"),
                traces::content_image_asset_id,
                traces::sharing_sensitivity,
                sql::<Nullable<Timestamptz>>("timeout_start_at"),
                sql::<Nullable<Timestamptz>>("timeout_at"),
                traces::journal_id.assume_not_null(),
                traces::trace_type,
                traces::status,
                traces::version_integer,
                traces::start_writing_at,
                traces::finalized_at,
                traces::created_at,
                traces::updated_at,
                traces::language_code,
                traces::writing_template_id,
            ))
            .order(traces::finalized_at.desc().nulls_last())
            .then_order_by(traces::created_at.desc())
            .then_order_by(traces::created_at.desc())
            .offset(offset)
            .limit(limit)
            .load::<TraceListItemTuple>(&mut conn)?;

        let items = rows
            .into_iter()
            .map(
                |(
                    id,
                    post_id,
                    derived_from_trace_id,
                    continues_trace_id,
                    parent_trace_id,
                    title,
                    subtitle,
                    interaction_date,
                    content,
                    is_encrypted,
                    encryption_metadata,
                    content_image_asset_id,
                    sharing_sensitivity_raw,
                    timeout_start_at,
                    timeout_at,
                    journal_id,
                    trace_type_raw,
                    status_raw,
                    version_integer,
                    start_writing_at,
                    finalized_at,
                    created_at,
                    updated_at,
                    language_code,
                    writing_template_id,
                )| TraceListItem {
                    source_message_ids: None,
                    id,
                    source_trace_id: None,
                    post_id,
                    version_integer: Some(version_integer),
                    journal_id,
                    title,
                    subtitle: Some(subtitle),
                    content,
                    derived_from_trace_id,
                    continues_trace_id,
                    continues_from: None,
                    translation_message: None,
                    parent_trace_id,
                    is_encrypted: Some(is_encrypted),
                    encryption_metadata: encryption_metadata
                        .and_then(|json| serde_json::from_str::<Value>(&json).ok()),
                    content_image_asset_id,
                    content_image: None,
                    sharing_sensitivity: Some(TraceSharingSensitivity::from_db(
                        &sharing_sensitivity_raw,
                    )),
                    timeout_start_at,
                    timeout_at,
                    mentions: vec![],
                    source_assets: vec![],
                    user_id: Some(owner_user_id),
                    trace_type: Some(TraceType::from_db(&trace_type_raw)),
                    status: Some(TraceStatus::from_db(&status_raw)),
                    start_writing_at,
                    finalized_at,
                    seen: false,
                    last_seen_at: None,
                    seen_by_preview: None,
                    interaction_date,
                    created_at,
                    updated_at,
                    language_code,
                    writing_template_id,
                    plume: Default::default(),
                },
            )
            .collect();

        Ok((items, total))
    }

    pub fn get_shared_for_journal_paginated(
        viewer_user_id: Uuid,
        journal_id: Uuid,
        offset: i64,
        limit: i64,
        seen: Option<bool>,
        pool: &DbPool,
    ) -> Result<(Vec<TraceListItem>, i64), PpdcError> {
        let visible_post_ids = PostGrant::find_shared_post_ids_for_user(viewer_user_id, pool)?;
        if visible_post_ids.is_empty() {
            return Ok((vec![], 0));
        }

        let mut conn = pool.get()?;
        let seen_trace_ids = if seen.is_some() {
            crate::entities_v2::user_post_state::UserPostState::find_seen_trace_ids_for_user(
                viewer_user_id,
                pool,
            )?
        } else {
            vec![]
        };

        let mut count_query = traces::table
            .inner_join(
                posts::table.on(posts::publication_channel_id
                    .is_null()
                    .and(posts::source_trace_id.eq(traces::id.nullable()))),
            )
            .filter(traces::journal_id.eq(journal_id))
            .filter(traces::status.eq(TraceStatus::Finalized.to_db()))
            .filter(posts::status.eq(PostStatus::Published.to_db()))
            .filter(posts::id.eq_any(visible_post_ids.clone()))
            .into_boxed();
        if let Some(seen) = seen {
            if seen {
                if seen_trace_ids.is_empty() {
                    return Ok((vec![], 0));
                }
                count_query = count_query.filter(traces::id.eq_any(seen_trace_ids.clone()));
            } else if !seen_trace_ids.is_empty() {
                count_query = count_query.filter(not(traces::id.eq_any(seen_trace_ids.clone())));
            }
        }
        let total = count_query.count().get_result::<i64>(&mut conn)?;

        let mut query = traces::table
            .inner_join(
                posts::table.on(posts::publication_channel_id
                    .is_null()
                    .and(posts::source_trace_id.eq(traces::id.nullable()))),
            )
            .filter(traces::journal_id.eq(journal_id))
            .filter(traces::status.eq(TraceStatus::Finalized.to_db()))
            .filter(posts::status.eq(PostStatus::Published.to_db()))
            .filter(posts::id.eq_any(visible_post_ids))
            .into_boxed();
        if let Some(seen) = seen {
            if seen {
                query = query.filter(traces::id.eq_any(seen_trace_ids));
            } else if !seen_trace_ids.is_empty() {
                query = query.filter(not(traces::id.eq_any(seen_trace_ids)));
            }
        }

        let rows = query
            .select((
                traces::id,
                posts::id,
                traces::journal_id.assume_not_null(),
                traces::user_id,
                traces::title,
                traces::content,
                traces::content_image_asset_id,
                traces::finalized_at,
                traces::interaction_date,
                traces::created_at,
                traces::updated_at,
                traces::language_code,
                traces::writing_template_id,
            ))
            .order(traces::finalized_at.desc().nulls_last())
            .then_order_by(traces::created_at.desc())
            .offset(offset)
            .limit(limit)
            .load::<(
                Uuid,
                Uuid,
                Uuid,
                Uuid,
                String,
                String,
                Option<Uuid>,
                Option<NaiveDateTime>,
                NaiveDateTime,
                NaiveDateTime,
                NaiveDateTime,
                Option<String>,
                Option<Uuid>,
            )>(&mut conn)?;

        let trace_items = rows
            .into_iter()
            .map(
                |(
                    id,
                    post_id,
                    journal_id,
                    user_id,
                    title,
                    content,
                    content_image_asset_id,
                    finalized_at,
                    interaction_date,
                    created_at,
                    updated_at,
                    language_code,
                    writing_template_id,
                )| TraceListItem {
                    source_message_ids: None,
                    id,
                    source_trace_id: None,
                    post_id: Some(post_id),
                    version_integer: None,
                    journal_id,
                    title,
                    subtitle: None,
                    content,
                    derived_from_trace_id: None,
                    continues_trace_id: None,
                    continues_from: None,
                    translation_message: None,
                    parent_trace_id: None,
                    is_encrypted: None,
                    encryption_metadata: None,
                    content_image_asset_id,
                    content_image: None,
                    sharing_sensitivity: None,
                    timeout_start_at: None,
                    timeout_at: None,
                    mentions: vec![],
                    source_assets: vec![],
                    user_id: Some(user_id),
                    trace_type: None,
                    status: None,
                    start_writing_at: None,
                    finalized_at,
                    seen: false,
                    last_seen_at: None,
                    seen_by_preview: None,
                    interaction_date,
                    created_at,
                    updated_at,
                    language_code,
                    writing_template_id,
                    plume: Default::default(),
                },
            )
            .collect::<Vec<_>>();

        Ok((trace_items, total))
    }

    pub fn find_shared_rank_for_journal(
        viewer_user_id: Uuid,
        journal_id: Uuid,
        target_trace_id: Uuid,
        seen: Option<bool>,
        pool: &DbPool,
    ) -> Result<Option<i64>, PpdcError> {
        let visible_post_ids = PostGrant::find_shared_post_ids_for_user(viewer_user_id, pool)?;
        if visible_post_ids.is_empty() {
            return Ok(None);
        }

        let mut conn = pool.get()?;
        let seen_trace_ids = if seen.is_some() {
            crate::entities_v2::user_post_state::UserPostState::find_seen_trace_ids_for_user(
                viewer_user_id,
                pool,
            )?
        } else {
            vec![]
        };

        let mut query = traces::table
            .inner_join(
                posts::table.on(posts::publication_channel_id
                    .is_null()
                    .and(posts::source_trace_id.eq(traces::id.nullable()))),
            )
            .filter(traces::journal_id.eq(journal_id))
            .filter(traces::status.eq(TraceStatus::Finalized.to_db()))
            .filter(posts::status.eq(PostStatus::Published.to_db()))
            .filter(posts::id.eq_any(visible_post_ids))
            .into_boxed();
        if let Some(seen) = seen {
            if seen {
                if seen_trace_ids.is_empty() {
                    return Ok(None);
                }
                query = query.filter(traces::id.eq_any(seen_trace_ids));
            } else if !seen_trace_ids.is_empty() {
                query = query.filter(not(traces::id.eq_any(seen_trace_ids)));
            }
        }

        let ordered_ids = query
            .select(traces::id)
            .order(traces::finalized_at.desc().nulls_last())
            .then_order_by(traces::created_at.desc())
            .load::<Uuid>(&mut conn)?;

        Ok(ordered_ids
            .into_iter()
            .position(|trace_id| trace_id == target_trace_id)
            .map(|index| index as i64 + 1))
    }

    pub fn get_non_empty_drafts_for_user_paginated(
        user_id: Uuid,
        offset: i64,
        limit: i64,
        pool: &DbPool,
    ) -> Result<(Vec<Trace>, i64), PpdcError> {
        let mut conn = pool.get()?;

        let total = diesel::sql_query(
            "SELECT COUNT(*)::bigint AS count
             FROM traces
             WHERE user_id = $1
               AND trace_type = 'USER_TRACE'
               AND status = 'DRAFT'
               AND is_blank = FALSE",
        )
        .bind::<SqlUuid, _>(user_id)
        .get_result::<CountRow>(&mut conn)?
        .count;

        let rows = diesel::sql_query(
            "SELECT id, derived_from_trace_id, continues_trace_id, parent_trace_id, title, subtitle, interaction_date, content, is_encrypted, encryption_metadata::text AS encryption_metadata, content_image_asset_id, sharing_sensitivity, timeout_start_at, timeout_at, journal_id, user_id, trace_type, status, version_integer, is_blank, start_writing_at, finalized_at, created_at, updated_at, language_code, writing_template_id
             FROM traces
             WHERE user_id = $1
               AND trace_type = 'USER_TRACE'
               AND status = 'DRAFT'
               AND is_blank = FALSE
             ORDER BY updated_at DESC, created_at DESC
             OFFSET $2
             LIMIT $3",
        )
        .bind::<SqlUuid, _>(user_id)
        .bind::<diesel::sql_types::BigInt, _>(offset)
        .bind::<diesel::sql_types::BigInt, _>(limit)
        .load::<TraceRow>(&mut conn)?;

        Ok((rows.into_iter().map(Trace::from).collect(), total))
    }

    pub fn get_expired_drafts_for_user(
        user_id: Uuid,
        pool: &DbPool,
    ) -> Result<Vec<Trace>, PpdcError> {
        let mut conn = pool.get()?;

        let rows = diesel::sql_query(
            "SELECT id, derived_from_trace_id, continues_trace_id, parent_trace_id, title, subtitle, interaction_date, content, is_encrypted, encryption_metadata::text AS encryption_metadata, content_image_asset_id, sharing_sensitivity, timeout_start_at, timeout_at, journal_id, user_id, trace_type, status, is_blank, start_writing_at, finalized_at, created_at, updated_at, language_code, writing_template_id
             FROM traces
             WHERE user_id = $1
               AND trace_type = 'USER_TRACE'
               AND status = 'DRAFT'
               AND timeout_at IS NOT NULL
               AND timeout_at <= NOW()
             ORDER BY timeout_at ASC, created_at ASC",
        )
        .bind::<SqlUuid, _>(user_id)
        .load::<TraceRow>(&mut conn)?;

        Ok(rows.into_iter().map(Trace::from).collect())
    }
}

#[derive(QueryableByName)]
struct CountRow {
    #[diesel(sql_type = diesel::sql_types::BigInt)]
    count: i64,
}

#[derive(Debug, Clone)]
pub struct NewTrace {
    pub source_message_ids: Vec<Uuid>,
    pub writing_template_id: Option<Uuid>,
    pub title: String,
    pub subtitle: String,
    pub content: String,
    pub derived_from_trace_id: Option<Uuid>,
    pub is_encrypted: bool,
    pub encryption_metadata: Option<Value>,
    pub content_image_asset_id: Option<Uuid>,
    pub sharing_sensitivity: TraceSharingSensitivity,
    pub timeout_start_at: Option<DateTime<Utc>>,
    pub timeout_at: Option<DateTime<Utc>>,
    pub interaction_date: NaiveDateTime,
    pub user_id: Uuid,
    pub trace_type: TraceType,
    pub journal_id: Uuid,
    pub is_blank: bool,
    pub start_writing_at: Option<NaiveDateTime>,
}

impl NewTrace {
    pub fn new(
        title: String,
        subtitle: String,
        content: String,
        writing_started_at: NaiveDateTime,
        user_id: Uuid,
        journal_id: Uuid,
    ) -> NewTrace {
        NewTrace {
            source_message_ids: vec![],
            writing_template_id: None,
            title,
            subtitle,
            content,
            derived_from_trace_id: None,
            is_encrypted: false,
            encryption_metadata: None,
            content_image_asset_id: None,
            sharing_sensitivity: TraceSharingSensitivity::Normal,
            timeout_start_at: None,
            timeout_at: None,
            interaction_date: writing_started_at,
            user_id,
            trace_type: TraceType::UserTrace,
            journal_id,
            is_blank: true,
            start_writing_at: Some(writing_started_at),
        }
    }
}
