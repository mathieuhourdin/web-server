use chrono::NaiveDateTime;
use diesel::dsl::sql;
use diesel::prelude::*;
use diesel::sql_types::{Array, BigInt, Bool, Nullable, Text, Timestamp, Uuid as SqlUuid};
use std::collections::HashMap;
use uuid::Uuid;

use crate::db::DbPool;
use crate::entities_v2::error::{ErrorType, PpdcError};
use crate::entities_v2::user::{User, UserPublicResponse};
use crate::entities_v2::user_block::UserBlock;
use crate::schema::{messages, users};

use super::attachment::{MessageAttachment, MessageAttachmentType};
use super::model::{
    ConversationSummary, MentorSuggestedAction, Message, MessageMetadata, MessageProcessingState,
    MessageType,
};
use super::reaction::MessageReaction;

type MessageTuple = (
    Uuid,
    Uuid,
    Option<Uuid>,
    Option<Uuid>,
    Option<Uuid>,
    Option<Uuid>,
    Option<Uuid>,
    Option<Uuid>,
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    String,
    Option<NaiveDateTime>,
    NaiveDateTime,
    NaiveDateTime,
    Uuid,
    i64,
);

#[derive(QueryableByName)]
struct ConversationHeadRow {
    #[diesel(sql_type = SqlUuid)]
    partner_id: Uuid,
    #[diesel(sql_type = SqlUuid)]
    last_message_id: Uuid,
    #[diesel(sql_type = Timestamp)]
    #[allow(dead_code)]
    last_created_at: NaiveDateTime,
}

#[derive(QueryableByName)]
struct CountRow {
    #[diesel(sql_type = BigInt)]
    count: i64,
}

#[derive(QueryableByName)]
struct UnreadRow {
    #[diesel(sql_type = SqlUuid)]
    partner_id: Uuid,
    #[diesel(sql_type = BigInt)]
    unread: i64,
}

fn tuple_to_message(row: MessageTuple) -> Message {
    let (
        id,
        sender_user_id,
        recipient_user_id,
        landscape_analysis_id,
        journal_id,
        trace_id,
        post_id,
        reply_to_message_id,
        message_type_raw,
        processing_state_raw,
        title,
        content,
        attachment_type_raw,
        attachment_json,
        metadata_json,
        suggested_actions_json,
        seen_at,
        created_at,
        updated_at,
        conversation_id,
        position,
    ) = row;

    let attachment_type = attachment_type_raw
        .as_deref()
        .and_then(MessageAttachmentType::from_db);
    let attachment = match (attachment_type, attachment_json) {
        (Some(kind), Some(json)) => MessageAttachment::from_json_string(kind, &json),
        _ => None,
    };
    let metadata = metadata_json
        .as_deref()
        .and_then(|json| serde_json::from_str::<MessageMetadata>(json).ok());
    let suggested_actions =
        serde_json::from_str::<Vec<MentorSuggestedAction>>(&suggested_actions_json)
            .unwrap_or_default();

    Message {
        id,
        sender_user_id,
        recipient_user_id,
        landscape_analysis_id,
        journal_id,
        trace_id,
        post_id,
        reply_to_message_id,
        message_type: MessageType::from_db(&message_type_raw),
        processing_state: MessageProcessingState::from_db(&processing_state_raw),
        title,
        content,
        attachment_type,
        attachment,
        suggested_actions,
        metadata,
        reactions: Vec::new(),
        images: Vec::new(),
        seen_at,
        created_at,
        updated_at,
        conversation_id,
        position,
    }
}

impl Message {
    pub(crate) fn find_many_with_conn(
        ids: &[Uuid],
        conn: &mut diesel::PgConnection,
    ) -> Result<Vec<Message>, PpdcError> {
        let rows = messages::table
            .filter(messages::id.eq_any(ids))
            .select((
                messages::id,
                messages::sender_user_id,
                messages::recipient_user_id,
                messages::landscape_analysis_id,
                messages::journal_id,
                messages::trace_id,
                messages::post_id,
                messages::reply_to_message_id,
                messages::message_type,
                messages::processing_state,
                messages::title,
                messages::content,
                messages::attachment_type,
                sql::<Nullable<Text>>("attachment::text"),
                sql::<Nullable<Text>>("metadata::text"),
                sql::<Text>("suggested_actions::text"),
                messages::seen_at,
                messages::created_at,
                messages::updated_at,
                messages::conversation_id,
                messages::position,
            ))
            .load::<MessageTuple>(conn)?;
        Ok(rows.into_iter().map(tuple_to_message).collect())
    }
    /// Latest completed translation reply belonging to this reader, not the author
    /// or another grantee. One selection/load query for the entire page, followed
    /// by the existing batched reaction hydration (no per-trace message queries).
    pub(crate) fn find_translation_replies_by_trace_ids(
        reader: Uuid,
        trace_ids: &[Uuid],
        pool: &DbPool,
    ) -> Result<HashMap<Uuid, Message>, PpdcError> {
        if trace_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let mut conn = pool.get()?;
        let rows = messages::table
            .filter(sql::<Bool>("messages.id IN (
                SELECT DISTINCT ON (reply.trace_id) reply.id FROM messages reply
                JOIN messages request ON request.id=reply.reply_to_message_id
                WHERE reply.recipient_user_id=")
                .bind::<SqlUuid,_>(reader)
                .sql(" AND reply.trace_id=ANY(").bind::<Array<SqlUuid>,_>(trace_ids)
                .sql(") AND reply.message_type='MENTOR_REPLY' AND reply.processing_state='PROCESSED'
                AND btrim(reply.content)<>''
                AND request.message_type='SHARED_TRACE_TRANSLATION_REQUEST'
                AND request.sender_user_id=reply.recipient_user_id
                AND request.recipient_user_id=reply.sender_user_id
                AND request.trace_id=reply.trace_id
                AND NOT EXISTS(SELECT 1 FROM user_blocks b
                    WHERE (b.blocker_user_id=reply.sender_user_id AND b.blocked_user_id=reply.recipient_user_id)
                    OR (b.blocked_user_id=reply.sender_user_id AND b.blocker_user_id=reply.recipient_user_id))
                ORDER BY reply.trace_id,reply.created_at DESC,reply.id DESC
            )"))
            .select((
                messages::id,messages::sender_user_id,messages::recipient_user_id,
                messages::landscape_analysis_id,messages::journal_id,messages::trace_id,
                messages::post_id,messages::reply_to_message_id,messages::message_type,
                messages::processing_state,messages::title,messages::content,messages::attachment_type,
                sql::<Nullable<Text>>("attachment::text"),sql::<Nullable<Text>>("metadata::text"),
                sql::<Text>("suggested_actions::text"),messages::seen_at,messages::created_at,messages::updated_at,
                messages::conversation_id,messages::position,
            ))
            .load::<MessageTuple>(&mut conn)?;
        let messages = rows.into_iter().map(tuple_to_message).collect();
        Ok(
            MessageReaction::hydrate_messages_with_conn(reader, messages, &mut conn)?
                .into_iter()
                .filter_map(|message| message.trace_id.map(|id| (id, message)))
                .collect(),
        )
    }

    pub fn count_recent_unread_received_messages(
        user_id: Uuid,
        created_since: NaiveDateTime,
        pool: &DbPool,
    ) -> Result<i64, PpdcError> {
        let mut conn = pool.get()?;

        let count = diesel::sql_query(
            "SELECT COUNT(*)::bigint AS count FROM messages
            WHERE created_at>=$2 AND conversation_message_unread(id,$1)",
        )
        .bind::<SqlUuid, _>(user_id)
        .bind::<Timestamp, _>(created_since)
        .get_result::<CountRow>(&mut conn)?
        .count;

        Ok(count)
    }

    pub fn find(id: Uuid, pool: &DbPool) -> Result<Message, PpdcError> {
        let mut conn = pool.get()?;
        let row = messages::table
            .filter(messages::id.eq(id))
            .select((
                messages::id,
                messages::sender_user_id,
                messages::recipient_user_id,
                messages::landscape_analysis_id,
                messages::journal_id,
                messages::trace_id,
                messages::post_id,
                messages::reply_to_message_id,
                messages::message_type,
                messages::processing_state,
                messages::title,
                messages::content,
                messages::attachment_type,
                sql::<Nullable<Text>>("attachment::text"),
                sql::<Nullable<Text>>("metadata::text"),
                sql::<Text>("suggested_actions::text"),
                messages::seen_at,
                messages::created_at,
                messages::updated_at,
                messages::conversation_id,
                messages::position,
            ))
            .first::<MessageTuple>(&mut conn)
            .optional()?;
        let mut message = row.map(tuple_to_message).ok_or_else(|| {
            PpdcError::new(404, ErrorType::ApiError, "Message not found".to_string())
        })?;
        crate::entities_v2::social::conversation::images::hydrate(
            std::slice::from_mut(&mut message),
            &mut conn,
        )?;
        Ok(message)
    }

    /// Builds the chat-screen conversation list for `viewer_user_id`: one entry per
    /// other participant, carrying the most recent message and the viewer's unread
    /// count, ordered most-recent-first. Conversations are derived from `messages`
    /// (no persisted entity). All conversational message types and context-linked
    /// messages are included; only fully processed messages count, so in-flight AI
    /// replies don't surface until ready.
    pub fn find_conversations_for_user(
        viewer_user_id: Uuid,
        offset: i64,
        limit: i64,
        pool: &DbPool,
    ) -> Result<(Vec<ConversationSummary>, i64), PpdcError> {
        let mut conn = pool.get()?;

        // Latest message per partner, then ordered by recency for the page.
        let head_rows = diesel::sql_query(
            "SELECT partner_id, last_message_id, last_created_at FROM (
                 SELECT DISTINCT ON (partner_id)
                     (CASE WHEN sender_user_id = $1 THEN recipient_user_id ELSE sender_user_id END)
                         AS partner_id,
                     id AS last_message_id,
                     created_at AS last_created_at
                 FROM messages
                 WHERE recipient_user_id IS NOT NULL AND (sender_user_id = $1 OR recipient_user_id = $1)
                   AND conversation_message_readable(id,$1)
                   AND processing_state = 'PROCESSED'
                   AND NOT EXISTS (
                     SELECT 1 FROM user_blocks ub
                     WHERE (ub.blocker_user_id = $1 AND ub.blocked_user_id =
                               CASE WHEN sender_user_id = $1 THEN recipient_user_id ELSE sender_user_id END)
                        OR (ub.blocker_user_id =
                               CASE WHEN sender_user_id = $1 THEN recipient_user_id ELSE sender_user_id END
                            AND ub.blocked_user_id = $1)
                   )
                 ORDER BY partner_id, created_at DESC, id DESC
             ) latest
             ORDER BY last_created_at DESC
             LIMIT $2 OFFSET $3",
        )
        .bind::<SqlUuid, _>(viewer_user_id)
        .bind::<BigInt, _>(limit)
        .bind::<BigInt, _>(offset)
        .load::<ConversationHeadRow>(&mut conn)?;

        let total = diesel::sql_query(
            "SELECT COUNT(DISTINCT
                 (CASE WHEN sender_user_id = $1 THEN recipient_user_id ELSE sender_user_id END))
                 AS count
             FROM messages
             WHERE recipient_user_id IS NOT NULL AND (sender_user_id = $1 OR recipient_user_id = $1)
                   AND conversation_message_readable(id,$1)
               AND processing_state = 'PROCESSED'
               AND NOT EXISTS (
                 SELECT 1 FROM user_blocks ub
                 WHERE (ub.blocker_user_id = $1 AND ub.blocked_user_id =
                           CASE WHEN sender_user_id = $1 THEN recipient_user_id ELSE sender_user_id END)
                    OR (ub.blocker_user_id =
                           CASE WHEN sender_user_id = $1 THEN recipient_user_id ELSE sender_user_id END
                        AND ub.blocked_user_id = $1)
               )",
        )
        .bind::<SqlUuid, _>(viewer_user_id)
        .get_result::<CountRow>(&mut conn)?
        .count;

        if head_rows.is_empty() {
            return Ok((vec![], total));
        }

        let unread_map: HashMap<Uuid, i64> = diesel::sql_query(
            "SELECT sender_user_id AS partner_id, COUNT(*) AS unread
             FROM messages
             WHERE recipient_user_id = $1
               AND seen_at IS NULL
               AND processing_state = 'PROCESSED'
             GROUP BY sender_user_id",
        )
        .bind::<SqlUuid, _>(viewer_user_id)
        .load::<UnreadRow>(&mut conn)?
        .into_iter()
        .map(|row| (row.partner_id, row.unread))
        .collect();

        let last_message_ids: Vec<Uuid> = head_rows.iter().map(|row| row.last_message_id).collect();
        let loaded_messages = messages::table
            .filter(messages::id.eq_any(&last_message_ids))
            .select((
                messages::id,
                messages::sender_user_id,
                messages::recipient_user_id,
                messages::landscape_analysis_id,
                messages::journal_id,
                messages::trace_id,
                messages::post_id,
                messages::reply_to_message_id,
                messages::message_type,
                messages::processing_state,
                messages::title,
                messages::content,
                messages::attachment_type,
                sql::<Nullable<Text>>("attachment::text"),
                sql::<Nullable<Text>>("metadata::text"),
                sql::<Text>("suggested_actions::text"),
                messages::seen_at,
                messages::created_at,
                messages::updated_at,
                messages::conversation_id,
                messages::position,
            ))
            .load::<MessageTuple>(&mut conn)?
            .into_iter()
            .map(tuple_to_message)
            .collect::<Vec<_>>();
        let mut message_map: HashMap<Uuid, Message> = MessageReaction::hydrate_messages_with_conn(
            viewer_user_id,
            loaded_messages,
            &mut conn,
        )?
        .into_iter()
        .map(|message| (message.id, message))
        .collect();

        let partner_ids: Vec<Uuid> = head_rows.iter().map(|row| row.partner_id).collect();
        let mut partner_map: HashMap<Uuid, UserPublicResponse> = users::table
            .filter(users::id.eq_any(&partner_ids))
            .select(User::as_select())
            .load::<User>(&mut conn)?
            .iter()
            .map(|user| {
                (
                    user.id,
                    user.public_response_with_profile_picture_display_url(pool),
                )
            })
            .collect();

        // Preserve the recency order from head_rows; take ownership out of the maps
        // (each id appears once, since DISTINCT ON yields unique partners).
        let conversations = head_rows
            .into_iter()
            .filter_map(|row| {
                let partner = partner_map.remove(&row.partner_id)?;
                let last_message = message_map.remove(&row.last_message_id)?;
                Some(ConversationSummary {
                    partner,
                    last_message,
                    unread_count: unread_map.get(&row.partner_id).copied().unwrap_or(0),
                })
            })
            .collect::<Vec<_>>();

        Ok((conversations, total))
    }

    pub fn find_trace_context_conversations_for_user(
        viewer_user_id: Uuid,
        trace_id: Uuid,
        post_id: Option<Uuid>,
        pool: &DbPool,
    ) -> Result<Vec<ConversationSummary>, PpdcError> {
        let mut conn = pool.get()?;

        let head_rows = diesel::sql_query(
            "SELECT partner_id, last_message_id, last_created_at FROM (
                 SELECT DISTINCT ON (partner_id)
                     (CASE WHEN sender_user_id = $1 THEN recipient_user_id ELSE sender_user_id END)
                         AS partner_id,
                     id AS last_message_id,
                     created_at AS last_created_at
                 FROM messages
                 WHERE recipient_user_id IS NOT NULL AND (sender_user_id = $1 OR recipient_user_id = $1)
                   AND conversation_message_readable(id,$1)
                   AND processing_state = 'PROCESSED'
                   AND (trace_id = $2 OR ($3 IS NOT NULL AND post_id = $3))
                   AND NOT EXISTS (
                     SELECT 1 FROM user_blocks ub
                     WHERE (ub.blocker_user_id = $1 AND ub.blocked_user_id =
                               CASE WHEN sender_user_id = $1 THEN recipient_user_id ELSE sender_user_id END)
                        OR (ub.blocker_user_id =
                               CASE WHEN sender_user_id = $1 THEN recipient_user_id ELSE sender_user_id END
                            AND ub.blocked_user_id = $1)
                   )
                 ORDER BY partner_id, created_at DESC, id DESC
             ) latest
             ORDER BY last_created_at DESC",
        )
        .bind::<SqlUuid, _>(viewer_user_id)
        .bind::<SqlUuid, _>(trace_id)
        .bind::<Nullable<SqlUuid>, _>(post_id)
        .load::<ConversationHeadRow>(&mut conn)?;
        if head_rows.is_empty() {
            return Ok(vec![]);
        }

        let unread_map: HashMap<Uuid, i64> = diesel::sql_query(
            "SELECT sender_user_id AS partner_id, COUNT(*) AS unread
             FROM messages
             WHERE recipient_user_id = $1
               AND seen_at IS NULL
               AND processing_state = 'PROCESSED'
               AND (trace_id = $2 OR ($3 IS NOT NULL AND post_id = $3))
             GROUP BY sender_user_id",
        )
        .bind::<SqlUuid, _>(viewer_user_id)
        .bind::<SqlUuid, _>(trace_id)
        .bind::<Nullable<SqlUuid>, _>(post_id)
        .load::<UnreadRow>(&mut conn)?
        .into_iter()
        .map(|row| (row.partner_id, row.unread))
        .collect();

        Self::hydrate_conversation_summaries(viewer_user_id, head_rows, unread_map, &mut conn, pool)
    }

    fn hydrate_conversation_summaries(
        viewer_user_id: Uuid,
        head_rows: Vec<ConversationHeadRow>,
        unread_map: HashMap<Uuid, i64>,
        conn: &mut PgConnection,
        pool: &DbPool,
    ) -> Result<Vec<ConversationSummary>, PpdcError> {
        let last_message_ids: Vec<Uuid> = head_rows.iter().map(|row| row.last_message_id).collect();
        let loaded_messages = messages::table
            .filter(messages::id.eq_any(&last_message_ids))
            .select((
                messages::id,
                messages::sender_user_id,
                messages::recipient_user_id,
                messages::landscape_analysis_id,
                messages::journal_id,
                messages::trace_id,
                messages::post_id,
                messages::reply_to_message_id,
                messages::message_type,
                messages::processing_state,
                messages::title,
                messages::content,
                messages::attachment_type,
                sql::<Nullable<Text>>("attachment::text"),
                sql::<Nullable<Text>>("metadata::text"),
                sql::<Text>("suggested_actions::text"),
                messages::seen_at,
                messages::created_at,
                messages::updated_at,
                messages::conversation_id,
                messages::position,
            ))
            .load::<MessageTuple>(conn)?
            .into_iter()
            .map(tuple_to_message)
            .collect::<Vec<_>>();
        let mut message_map: HashMap<Uuid, Message> =
            MessageReaction::hydrate_messages_with_conn(viewer_user_id, loaded_messages, conn)?
                .into_iter()
                .map(|message| (message.id, message))
                .collect();

        let partner_ids: Vec<Uuid> = head_rows.iter().map(|row| row.partner_id).collect();
        let mut partner_map: HashMap<Uuid, UserPublicResponse> = users::table
            .filter(users::id.eq_any(&partner_ids))
            .select(User::as_select())
            .load::<User>(conn)?
            .iter()
            .map(|user| {
                (
                    user.id,
                    user.public_response_with_profile_picture_display_url(pool),
                )
            })
            .collect();

        Ok(head_rows
            .into_iter()
            .filter_map(|row| {
                let partner = partner_map.remove(&row.partner_id)?;
                let last_message = message_map.remove(&row.last_message_id)?;
                Some(ConversationSummary {
                    partner,
                    last_message,
                    unread_count: unread_map.get(&row.partner_id).copied().unwrap_or(0),
                })
            })
            .collect())
    }

    /// All messages exchanged between `viewer_user_id` and `partner_id`, newest
    /// first (matching the other message endpoints; the client reverses for display).
    /// Same inclusion rules as the conversation list: every message type and
    /// context-linked message, processed only.
    pub fn find_thread_with_partner_paginated(
        viewer_user_id: Uuid,
        partner_id: Uuid,
        offset: i64,
        limit: i64,
        pool: &DbPool,
    ) -> Result<(Vec<Message>, i64), PpdcError> {
        let mut conn = pool.get()?;

        let total = messages::table
            .filter(
                messages::sender_user_id
                    .eq(viewer_user_id)
                    .and(messages::recipient_user_id.eq(partner_id))
                    .or(messages::sender_user_id
                        .eq(partner_id)
                        .and(messages::recipient_user_id.eq(viewer_user_id))),
            )
            .filter(messages::processing_state.eq(MessageProcessingState::Processed.to_db()))
            .count()
            .get_result::<i64>(&mut conn)?;

        let rows = messages::table
            .filter(
                messages::sender_user_id
                    .eq(viewer_user_id)
                    .and(messages::recipient_user_id.eq(partner_id))
                    .or(messages::sender_user_id
                        .eq(partner_id)
                        .and(messages::recipient_user_id.eq(viewer_user_id))),
            )
            .filter(messages::processing_state.eq(MessageProcessingState::Processed.to_db()))
            .select((
                messages::id,
                messages::sender_user_id,
                messages::recipient_user_id,
                messages::landscape_analysis_id,
                messages::journal_id,
                messages::trace_id,
                messages::post_id,
                messages::reply_to_message_id,
                messages::message_type,
                messages::processing_state,
                messages::title,
                messages::content,
                messages::attachment_type,
                sql::<Nullable<Text>>("attachment::text"),
                sql::<Nullable<Text>>("metadata::text"),
                sql::<Text>("suggested_actions::text"),
                messages::seen_at,
                messages::created_at,
                messages::updated_at,
                messages::conversation_id,
                messages::position,
            ))
            .order(messages::created_at.desc())
            .offset(offset)
            .limit(limit.max(1))
            .load::<MessageTuple>(&mut conn)?;
        let messages = rows.into_iter().map(tuple_to_message).collect();
        Ok((
            MessageReaction::hydrate_messages_with_conn(viewer_user_id, messages, &mut conn)?,
            total,
        ))
    }

    pub fn find_for_participant(
        user_id: Uuid,
        landscape_analysis_id: Option<Uuid>,
        limit: i64,
        pool: &DbPool,
    ) -> Result<Vec<Message>, PpdcError> {
        let (items, _) =
            Self::find_for_participant_paginated(user_id, landscape_analysis_id, 0, limit, pool)?;
        Ok(items)
    }

    pub fn find_for_participant_paginated(
        user_id: Uuid,
        landscape_analysis_id: Option<Uuid>,
        offset: i64,
        limit: i64,
        pool: &DbPool,
    ) -> Result<(Vec<Message>, i64), PpdcError> {
        Self::find_for_participant_filtered_paginated(
            user_id,
            landscape_analysis_id,
            false,
            false,
            offset,
            limit,
            pool,
        )
    }

    pub fn find_for_participant_filtered_paginated(
        user_id: Uuid,
        landscape_analysis_id: Option<Uuid>,
        received_only: bool,
        unread_only: bool,
        offset: i64,
        limit: i64,
        pool: &DbPool,
    ) -> Result<(Vec<Message>, i64), PpdcError> {
        let mut conn = pool.get()?;
        let blocked_user_ids = UserBlock::blocked_user_ids_in_either_direction(user_id, pool)?;
        let mut count_query = messages::table
            .filter(messages::recipient_user_id.is_not_null())
            .filter(sql::<Bool>(&format!(
                "conversation_message_readable(messages.id,'{user_id}')"
            )))
            .into_boxed();

        if !blocked_user_ids.is_empty() {
            count_query = count_query
                .filter(messages::sender_user_id.ne_all(blocked_user_ids.clone()))
                .filter(messages::recipient_user_id.ne_all(blocked_user_ids.clone()));
        }

        if received_only || unread_only {
            count_query = count_query.filter(messages::recipient_user_id.eq(user_id));
        } else {
            count_query = count_query.filter(
                messages::sender_user_id
                    .eq(user_id)
                    .or(messages::recipient_user_id.eq(user_id)),
            );
        }

        if unread_only {
            count_query = count_query.filter(messages::seen_at.is_null());
        }

        if let Some(landscape_analysis_id) = landscape_analysis_id {
            count_query =
                count_query.filter(messages::landscape_analysis_id.eq(Some(landscape_analysis_id)));
        }

        let total = count_query.count().get_result::<i64>(&mut conn)?;

        let mut query = messages::table
            .filter(messages::recipient_user_id.is_not_null())
            .filter(sql::<Bool>(&format!(
                "conversation_message_readable(messages.id,'{user_id}')"
            )))
            .into_boxed();

        if !blocked_user_ids.is_empty() {
            query = query
                .filter(messages::sender_user_id.ne_all(blocked_user_ids.clone()))
                .filter(messages::recipient_user_id.ne_all(blocked_user_ids));
        }

        if received_only || unread_only {
            query = query.filter(messages::recipient_user_id.eq(user_id));
        } else {
            query = query.filter(
                messages::sender_user_id
                    .eq(user_id)
                    .or(messages::recipient_user_id.eq(user_id)),
            );
        }

        if unread_only {
            query = query.filter(messages::seen_at.is_null());
        }

        if let Some(landscape_analysis_id) = landscape_analysis_id {
            query = query.filter(messages::landscape_analysis_id.eq(Some(landscape_analysis_id)));
        }

        let rows = query
            .select((
                messages::id,
                messages::sender_user_id,
                messages::recipient_user_id,
                messages::landscape_analysis_id,
                messages::journal_id,
                messages::trace_id,
                messages::post_id,
                messages::reply_to_message_id,
                messages::message_type,
                messages::processing_state,
                messages::title,
                messages::content,
                messages::attachment_type,
                sql::<Nullable<Text>>("attachment::text"),
                sql::<Nullable<Text>>("metadata::text"),
                sql::<Text>("suggested_actions::text"),
                messages::seen_at,
                messages::created_at,
                messages::updated_at,
                messages::conversation_id,
                messages::position,
            ))
            .order(messages::created_at.desc())
            .offset(offset)
            .limit(limit.max(1))
            .load::<MessageTuple>(&mut conn)?;
        let messages = rows.into_iter().map(tuple_to_message).collect();
        Ok((
            MessageReaction::hydrate_messages_with_conn(user_id, messages, &mut conn)?,
            total,
        ))
    }

    pub fn find_for_trace_conversation(
        user_id: Uuid,
        trace_id: Uuid,
        limit: i64,
        pool: &DbPool,
    ) -> Result<Vec<Message>, PpdcError> {
        let (items, _) =
            Self::find_for_trace_conversation_paginated(user_id, trace_id, 0, limit, pool)?;
        Ok(items)
    }

    pub fn find_for_journal_conversation(
        user_id: Uuid,
        journal_id: Uuid,
        limit: i64,
        pool: &DbPool,
    ) -> Result<Vec<Message>, PpdcError> {
        let (items, _) =
            Self::find_for_journal_conversation_paginated(user_id, journal_id, 0, limit, pool)?;
        Ok(items)
    }

    pub fn find_for_journal_conversation_paginated(
        user_id: Uuid,
        journal_id: Uuid,
        offset: i64,
        limit: i64,
        pool: &DbPool,
    ) -> Result<(Vec<Message>, i64), PpdcError> {
        let mut conn = pool.get()?;
        let blocked_user_ids = UserBlock::blocked_user_ids_in_either_direction(user_id, pool)?;
        let total = messages::table
            .filter(messages::journal_id.eq(Some(journal_id)))
            .filter(sql::<Bool>(&format!(
                "conversation_message_readable(messages.id,'{user_id}')"
            )))
            .filter(
                messages::sender_user_id
                    .eq(user_id)
                    .or(messages::recipient_user_id.eq(user_id)),
            )
            .filter(messages::sender_user_id.ne_all(blocked_user_ids.clone()))
            .filter(messages::recipient_user_id.ne_all(blocked_user_ids.clone()))
            .count()
            .get_result::<i64>(&mut conn)?;

        let rows = messages::table
            .filter(messages::journal_id.eq(Some(journal_id)))
            .filter(sql::<Bool>(&format!(
                "conversation_message_readable(messages.id,'{user_id}')"
            )))
            .filter(
                messages::sender_user_id
                    .eq(user_id)
                    .or(messages::recipient_user_id.eq(user_id)),
            )
            .filter(messages::sender_user_id.ne_all(blocked_user_ids.clone()))
            .filter(messages::recipient_user_id.ne_all(blocked_user_ids))
            .select((
                messages::id,
                messages::sender_user_id,
                messages::recipient_user_id,
                messages::landscape_analysis_id,
                messages::journal_id,
                messages::trace_id,
                messages::post_id,
                messages::reply_to_message_id,
                messages::message_type,
                messages::processing_state,
                messages::title,
                messages::content,
                messages::attachment_type,
                sql::<Nullable<Text>>("attachment::text"),
                sql::<Nullable<Text>>("metadata::text"),
                sql::<Text>("suggested_actions::text"),
                messages::seen_at,
                messages::created_at,
                messages::updated_at,
                messages::conversation_id,
                messages::position,
            ))
            .order(messages::created_at.desc())
            .offset(offset)
            .limit(limit.max(1))
            .load::<MessageTuple>(&mut conn)?;
        let messages = rows.into_iter().map(tuple_to_message).collect();
        Ok((
            MessageReaction::hydrate_messages_with_conn(user_id, messages, &mut conn)?,
            total,
        ))
    }

    pub fn find_for_trace_conversation_paginated(
        user_id: Uuid,
        trace_id: Uuid,
        offset: i64,
        limit: i64,
        pool: &DbPool,
    ) -> Result<(Vec<Message>, i64), PpdcError> {
        let mut conn = pool.get()?;
        let blocked_user_ids = UserBlock::blocked_user_ids_in_either_direction(user_id, pool)?;
        let total = messages::table
            .filter(messages::trace_id.eq(Some(trace_id)))
            .filter(sql::<Bool>(&format!(
                "conversation_message_readable(messages.id,'{user_id}')"
            )))
            .filter(
                messages::sender_user_id
                    .eq(user_id)
                    .or(messages::recipient_user_id.eq(user_id)),
            )
            .filter(messages::sender_user_id.ne_all(blocked_user_ids.clone()))
            .filter(messages::recipient_user_id.ne_all(blocked_user_ids.clone()))
            .count()
            .get_result::<i64>(&mut conn)?;

        let rows = messages::table
            .filter(messages::trace_id.eq(Some(trace_id)))
            .filter(sql::<Bool>(&format!(
                "conversation_message_readable(messages.id,'{user_id}')"
            )))
            .filter(
                messages::sender_user_id
                    .eq(user_id)
                    .or(messages::recipient_user_id.eq(user_id)),
            )
            .filter(messages::sender_user_id.ne_all(blocked_user_ids.clone()))
            .filter(messages::recipient_user_id.ne_all(blocked_user_ids))
            .select((
                messages::id,
                messages::sender_user_id,
                messages::recipient_user_id,
                messages::landscape_analysis_id,
                messages::journal_id,
                messages::trace_id,
                messages::post_id,
                messages::reply_to_message_id,
                messages::message_type,
                messages::processing_state,
                messages::title,
                messages::content,
                messages::attachment_type,
                sql::<Nullable<Text>>("attachment::text"),
                sql::<Nullable<Text>>("metadata::text"),
                sql::<Text>("suggested_actions::text"),
                messages::seen_at,
                messages::created_at,
                messages::updated_at,
                messages::conversation_id,
                messages::position,
            ))
            .order(messages::created_at.desc())
            .offset(offset)
            .limit(limit.max(1))
            .load::<MessageTuple>(&mut conn)?;
        let messages = rows.into_iter().map(tuple_to_message).collect();
        Ok((
            MessageReaction::hydrate_messages_with_conn(user_id, messages, &mut conn)?,
            total,
        ))
    }

    pub fn find_for_trace_context_conversation_paginated(
        user_id: Uuid,
        trace_id: Uuid,
        post_id: Option<Uuid>,
        conversation_user_id: Option<Uuid>,
        offset: i64,
        limit: i64,
        pool: &DbPool,
    ) -> Result<(Vec<Message>, i64), PpdcError> {
        let mut conn = pool.get()?;
        let blocked_user_ids = UserBlock::blocked_user_ids_in_either_direction(user_id, pool)?;

        let mut count_query = messages::table
            .filter(messages::recipient_user_id.is_not_null())
            .filter(sql::<Bool>(&format!(
                "conversation_message_readable(messages.id,'{user_id}')"
            )))
            .into_boxed();
        count_query = match post_id {
            Some(post_id) => count_query.filter(
                messages::trace_id
                    .eq(Some(trace_id))
                    .or(messages::post_id.eq(Some(post_id))),
            ),
            None => count_query.filter(messages::trace_id.eq(Some(trace_id))),
        };
        count_query = count_query.filter(
            messages::sender_user_id
                .eq(user_id)
                .or(messages::recipient_user_id.eq(user_id)),
        );
        if !blocked_user_ids.is_empty() {
            count_query = count_query
                .filter(messages::sender_user_id.ne_all(blocked_user_ids.clone()))
                .filter(messages::recipient_user_id.ne_all(blocked_user_ids.clone()));
        }
        if let Some(conversation_user_id) = conversation_user_id {
            count_query = count_query.filter(
                messages::sender_user_id
                    .eq(conversation_user_id)
                    .or(messages::recipient_user_id.eq(conversation_user_id)),
            );
        }
        let total = count_query.count().get_result::<i64>(&mut conn)?;

        let mut query = messages::table
            .filter(messages::recipient_user_id.is_not_null())
            .filter(sql::<Bool>(&format!(
                "conversation_message_readable(messages.id,'{user_id}')"
            )))
            .into_boxed();
        query = match post_id {
            Some(post_id) => query.filter(
                messages::trace_id
                    .eq(Some(trace_id))
                    .or(messages::post_id.eq(Some(post_id))),
            ),
            None => query.filter(messages::trace_id.eq(Some(trace_id))),
        };
        query = query.filter(
            messages::sender_user_id
                .eq(user_id)
                .or(messages::recipient_user_id.eq(user_id)),
        );
        if !blocked_user_ids.is_empty() {
            query = query
                .filter(messages::sender_user_id.ne_all(blocked_user_ids.clone()))
                .filter(messages::recipient_user_id.ne_all(blocked_user_ids));
        }
        if let Some(conversation_user_id) = conversation_user_id {
            query = query.filter(
                messages::sender_user_id
                    .eq(conversation_user_id)
                    .or(messages::recipient_user_id.eq(conversation_user_id)),
            );
        }

        let rows = query
            .select((
                messages::id,
                messages::sender_user_id,
                messages::recipient_user_id,
                messages::landscape_analysis_id,
                messages::journal_id,
                messages::trace_id,
                messages::post_id,
                messages::reply_to_message_id,
                messages::message_type,
                messages::processing_state,
                messages::title,
                messages::content,
                messages::attachment_type,
                sql::<Nullable<Text>>("attachment::text"),
                sql::<Nullable<Text>>("metadata::text"),
                sql::<Text>("suggested_actions::text"),
                messages::seen_at,
                messages::created_at,
                messages::updated_at,
                messages::conversation_id,
                messages::position,
            ))
            .order(messages::created_at.desc())
            .offset(offset)
            .limit(limit.max(1))
            .load::<MessageTuple>(&mut conn)?;
        let messages = rows.into_iter().map(tuple_to_message).collect();
        Ok((
            MessageReaction::hydrate_messages_with_conn(user_id, messages, &mut conn)?,
            total,
        ))
    }

    pub fn find_for_post_conversation_paginated(
        user_id: Uuid,
        post_id: Uuid,
        offset: i64,
        limit: i64,
        pool: &DbPool,
    ) -> Result<(Vec<Message>, i64), PpdcError> {
        let mut conn = pool.get()?;
        let blocked_user_ids = UserBlock::blocked_user_ids_in_either_direction(user_id, pool)?;
        let total = messages::table
            .filter(messages::post_id.eq(Some(post_id)))
            .filter(sql::<Bool>(&format!(
                "conversation_message_readable(messages.id,'{user_id}')"
            )))
            .filter(
                messages::sender_user_id
                    .eq(user_id)
                    .or(messages::recipient_user_id.eq(user_id)),
            )
            .filter(messages::sender_user_id.ne_all(blocked_user_ids.clone()))
            .filter(messages::recipient_user_id.ne_all(blocked_user_ids.clone()))
            .count()
            .get_result::<i64>(&mut conn)?;

        let rows = messages::table
            .filter(messages::post_id.eq(Some(post_id)))
            .filter(sql::<Bool>(&format!(
                "conversation_message_readable(messages.id,'{user_id}')"
            )))
            .filter(
                messages::sender_user_id
                    .eq(user_id)
                    .or(messages::recipient_user_id.eq(user_id)),
            )
            .filter(messages::sender_user_id.ne_all(blocked_user_ids.clone()))
            .filter(messages::recipient_user_id.ne_all(blocked_user_ids))
            .select((
                messages::id,
                messages::sender_user_id,
                messages::recipient_user_id,
                messages::landscape_analysis_id,
                messages::journal_id,
                messages::trace_id,
                messages::post_id,
                messages::reply_to_message_id,
                messages::message_type,
                messages::processing_state,
                messages::title,
                messages::content,
                messages::attachment_type,
                sql::<Nullable<Text>>("attachment::text"),
                sql::<Nullable<Text>>("metadata::text"),
                sql::<Text>("suggested_actions::text"),
                messages::seen_at,
                messages::created_at,
                messages::updated_at,
                messages::conversation_id,
                messages::position,
            ))
            .order(messages::created_at.desc())
            .offset(offset)
            .limit(limit.max(1))
            .load::<MessageTuple>(&mut conn)?;
        let messages = rows.into_iter().map(tuple_to_message).collect();
        Ok((
            MessageReaction::hydrate_messages_with_conn(user_id, messages, &mut conn)?,
            total,
        ))
    }

    pub fn find_latest_feedback_for_analysis(
        analysis_id: Uuid,
        user_id: Uuid,
        pool: &DbPool,
    ) -> Result<Option<Message>, PpdcError> {
        let mut conn = pool.get()?;
        let row = messages::table
            .filter(messages::landscape_analysis_id.eq(Some(analysis_id)))
            .filter(messages::recipient_user_id.eq(user_id))
            .filter(messages::sender_user_id.ne(user_id))
            .filter(messages::message_type.eq(MessageType::MentorFeedback.to_db()))
            .filter(messages::content.ne(""))
            .select((
                messages::id,
                messages::sender_user_id,
                messages::recipient_user_id,
                messages::landscape_analysis_id,
                messages::journal_id,
                messages::trace_id,
                messages::post_id,
                messages::reply_to_message_id,
                messages::message_type,
                messages::processing_state,
                messages::title,
                messages::content,
                messages::attachment_type,
                sql::<Nullable<Text>>("attachment::text"),
                sql::<Nullable<Text>>("metadata::text"),
                sql::<Text>("suggested_actions::text"),
                messages::seen_at,
                messages::created_at,
                messages::updated_at,
                messages::conversation_id,
                messages::position,
            ))
            .order(messages::created_at.desc())
            .first::<MessageTuple>(&mut conn)
            .optional()?;
        let Some(message) = row.map(tuple_to_message) else {
            return Ok(None);
        };
        Ok(MessageReaction::hydrate_messages_with_conn(user_id, vec![message], &mut conn)?.pop())
    }

    pub fn find_recent_mentor_feedbacks_for_user(
        user_id: Uuid,
        limit: i64,
        pool: &DbPool,
    ) -> Result<Vec<Message>, PpdcError> {
        let mut conn = pool.get()?;
        let rows = messages::table
            .filter(messages::recipient_user_id.eq(user_id))
            .filter(messages::sender_user_id.ne(user_id))
            .filter(messages::message_type.eq(MessageType::MentorFeedback.to_db()))
            .filter(messages::content.ne(""))
            .select((
                messages::id,
                messages::sender_user_id,
                messages::recipient_user_id,
                messages::landscape_analysis_id,
                messages::journal_id,
                messages::trace_id,
                messages::post_id,
                messages::reply_to_message_id,
                messages::message_type,
                messages::processing_state,
                messages::title,
                messages::content,
                messages::attachment_type,
                sql::<Nullable<Text>>("attachment::text"),
                sql::<Nullable<Text>>("metadata::text"),
                sql::<Text>("suggested_actions::text"),
                messages::seen_at,
                messages::created_at,
                messages::updated_at,
                messages::conversation_id,
                messages::position,
            ))
            .order(messages::created_at.desc())
            .limit(limit.max(1))
            .load::<MessageTuple>(&mut conn)?;
        let messages = rows.into_iter().map(tuple_to_message).collect();
        MessageReaction::hydrate_messages_with_conn(user_id, messages, &mut conn)
    }
}
