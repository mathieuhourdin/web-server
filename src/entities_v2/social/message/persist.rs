use diesel::prelude::*;
use diesel::sql_query;
use diesel::sql_types::{BigInt, Nullable, Text, Timestamp, Uuid as SqlUuid};
use uuid::Uuid;

use crate::db::DbPool;
use crate::entities_v2::error::{ErrorType, PpdcError};

use super::attachment::MessageAttachment;
use super::model::{MentorSuggestedAction, Message, MessageMetadata, NewMessage};

#[derive(QueryableByName)]
struct IdRow {
    #[diesel(sql_type = SqlUuid)]
    id: Uuid,
}

#[derive(QueryableByName)]
struct AffectedRows {
    #[diesel(sql_type = BigInt)]
    count: i64,
}

fn serialize_attachment(
    attachment_type: Option<super::attachment::MessageAttachmentType>,
    attachment: Option<&MessageAttachment>,
) -> Result<(Option<String>, Option<String>), PpdcError> {
    match (attachment_type, attachment) {
        (None, None) => Ok((None, None)),
        (Some(_), None) | (None, Some(_)) => Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            "attachment_type and attachment must both be provided or both be null".to_string(),
        )),
        (Some(kind), Some(value)) => {
            if value.attachment_type() != kind {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "attachment does not match attachment_type".to_string(),
                ));
            }
            let attachment_json = value.to_json_string().map_err(|err| {
                PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    format!("Invalid attachment payload: {}", err),
                )
            })?;
            Ok((Some(kind.to_db().to_string()), Some(attachment_json)))
        }
    }
}

fn serialize_metadata(metadata: Option<&MessageMetadata>) -> Result<Option<String>, PpdcError> {
    metadata
        .map(|value| {
            serde_json::to_string(value).map_err(|err| {
                PpdcError::new(
                    500,
                    ErrorType::InternalError,
                    format!("Failed to serialize message metadata: {}", err),
                )
            })
        })
        .transpose()
}

fn serialize_suggested_actions(
    suggested_actions: &[MentorSuggestedAction],
) -> Result<String, PpdcError> {
    serde_json::to_string(suggested_actions).map_err(|err| {
        PpdcError::new(
            500,
            ErrorType::InternalError,
            format!("Failed to serialize message suggested actions: {}", err),
        )
    })
}

impl Message {
    pub fn update(self, pool: &DbPool) -> Result<Message, PpdcError> {
        let mut conn = pool.get()?;
        let (attachment_type_db, attachment_json) =
            serialize_attachment(self.attachment_type, self.attachment.as_ref())?;
        let metadata_json = serialize_metadata(self.metadata.as_ref())?;
        let suggested_actions_json = serialize_suggested_actions(&self.suggested_actions)?;

        sql_query(
            r#"
            UPDATE messages
            SET recipient_user_id = $1,
                landscape_analysis_id = $2,
                journal_id = $3,
                trace_id = $4,
                post_id = $5,
                reply_to_message_id = $6,
                message_type = $7,
                processing_state = $8,
                title = $9,
                content = $10,
                attachment_type = $11,
                attachment = CAST($12 AS jsonb),
                metadata = CAST($13 AS jsonb),
                suggested_actions = CAST($14 AS jsonb),
                seen_at = $15,
                updated_at = NOW()
            WHERE id = $16
            "#,
        )
        .bind::<Nullable<SqlUuid>, _>(self.recipient_user_id)
        .bind::<Nullable<SqlUuid>, _>(self.landscape_analysis_id)
        .bind::<Nullable<SqlUuid>, _>(self.journal_id)
        .bind::<Nullable<SqlUuid>, _>(self.trace_id)
        .bind::<Nullable<SqlUuid>, _>(self.post_id)
        .bind::<Nullable<SqlUuid>, _>(self.reply_to_message_id)
        .bind::<Text, _>(self.message_type.to_db())
        .bind::<Text, _>(self.processing_state.to_db())
        .bind::<Text, _>(self.title)
        .bind::<Text, _>(self.content)
        .bind::<Nullable<Text>, _>(attachment_type_db)
        .bind::<Nullable<Text>, _>(attachment_json)
        .bind::<Nullable<Text>, _>(metadata_json)
        .bind::<Text, _>(suggested_actions_json)
        .bind::<Nullable<Timestamp>, _>(self.seen_at)
        .bind::<SqlUuid, _>(self.id)
        .execute(&mut conn)?;
        Message::find(self.id, pool)
    }

    pub fn mark_seen(self, viewer_user_id: Uuid, pool: &DbPool) -> Result<Message, PpdcError> {
        if self.recipient_user_id != Some(viewer_user_id) {
            return Err(PpdcError::unauthorized());
        }

        let mut conn = pool.get()?;
        sql_query(
            r#"
            UPDATE messages
            SET seen_at = NOW(),
                updated_at = NOW()
            WHERE id = $1
            "#,
        )
        .bind::<SqlUuid, _>(self.id)
        .execute(&mut conn)?;
        Message::find(self.id, pool)
    }

    pub fn mark_seen_until_from_sender(
        &self,
        viewer_user_id: Uuid,
        pool: &DbPool,
    ) -> Result<(Message, i64), PpdcError> {
        if self.recipient_user_id != Some(viewer_user_id) {
            return Err(PpdcError::unauthorized());
        }

        let mut conn = pool.get()?;
        let marked_seen_count = sql_query(
            r#"
            WITH updated AS (
                UPDATE messages
                SET seen_at = NOW(),
                    updated_at = NOW()
                WHERE recipient_user_id = $1
                  AND sender_user_id = $2
                  AND processing_state = 'PROCESSED'
                  AND seen_at IS NULL
                  AND created_at <= $3
                RETURNING 1
            )
            SELECT COUNT(*)::bigint AS count FROM updated
            "#,
        )
        .bind::<SqlUuid, _>(viewer_user_id)
        .bind::<SqlUuid, _>(self.sender_user_id)
        .bind::<Timestamp, _>(self.created_at)
        .get_result::<AffectedRows>(&mut conn)?
        .count;

        Ok((Message::find(self.id, pool)?, marked_seen_count))
    }

    pub fn mark_seen_until_in_trace_conversation(
        &self,
        viewer_user_id: Uuid,
        trace_id: Uuid,
        pool: &DbPool,
    ) -> Result<(Message, i64), PpdcError> {
        if self.recipient_user_id != Some(viewer_user_id) {
            return Err(PpdcError::unauthorized());
        }
        if self.trace_id != Some(trace_id) {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "Message does not belong to the requested trace conversation".to_string(),
            ));
        }

        let mut conn = pool.get()?;
        let marked_seen_count = sql_query(
            r#"
            WITH updated AS (
                UPDATE messages
                SET seen_at = NOW(),
                    updated_at = NOW()
	                WHERE recipient_user_id = $1
	                  AND sender_user_id = $2
	                  AND trace_id = $3
	                  AND processing_state = 'PROCESSED'
	                  AND seen_at IS NULL
	                  AND created_at <= $4
                RETURNING 1
            )
            SELECT COUNT(*)::bigint AS count FROM updated
            "#,
        )
        .bind::<SqlUuid, _>(viewer_user_id)
        .bind::<SqlUuid, _>(self.sender_user_id)
        .bind::<SqlUuid, _>(trace_id)
        .bind::<Timestamp, _>(self.created_at)
        .get_result::<AffectedRows>(&mut conn)?
        .count;

        Ok((Message::find(self.id, pool)?, marked_seen_count))
    }

    pub fn mark_seen_until_in_post_conversation(
        &self,
        viewer_user_id: Uuid,
        post_id: Uuid,
        pool: &DbPool,
    ) -> Result<(Message, i64), PpdcError> {
        if self.recipient_user_id != Some(viewer_user_id) {
            return Err(PpdcError::unauthorized());
        }
        if self.post_id != Some(post_id) {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "Message does not belong to the requested post conversation".to_string(),
            ));
        }

        let mut conn = pool.get()?;
        let marked_seen_count = sql_query(
            r#"
            WITH updated AS (
                UPDATE messages
                SET seen_at = NOW(),
                    updated_at = NOW()
                WHERE recipient_user_id = $1
                  AND sender_user_id = $2
                  AND post_id = $3
                  AND processing_state = 'PROCESSED'
                  AND seen_at IS NULL
                  AND created_at <= $4
                RETURNING 1
            )
            SELECT COUNT(*)::bigint AS count FROM updated
            "#,
        )
        .bind::<SqlUuid, _>(viewer_user_id)
        .bind::<SqlUuid, _>(self.sender_user_id)
        .bind::<SqlUuid, _>(post_id)
        .bind::<Timestamp, _>(self.created_at)
        .get_result::<AffectedRows>(&mut conn)?
        .count;

        Ok((Message::find(self.id, pool)?, marked_seen_count))
    }
}

impl NewMessage {
    pub fn create_with_images(
        self,
        image_ids: &[Uuid],
        pool: &DbPool,
    ) -> Result<Message, PpdcError> {
        let mut conn = pool.get()?;
        let id = conn.transaction::<_, PpdcError, _>(|conn| {
            let id = self.insert(conn)?;
            crate::entities_v2::social::conversation::images::bind(id, image_ids, conn)?;
            Ok(id)
        })?;
        drop(conn);
        Message::find(id, pool)
    }

    pub fn create(self, pool: &DbPool) -> Result<Message, PpdcError> {
        self.create_with_draft_context(None, pool)
    }

    pub fn create_with_draft_context(
        self,
        context: Option<&super::draft_context::PreparedDraftContext>,
        pool: &DbPool,
    ) -> Result<Message, PpdcError> {
        let mut conn = pool.get()?;
        let id = if let Some(context) = context {
            conn.transaction::<_, PpdcError, _>(|conn| {
                let id = self.insert(conn)?;
                super::draft_context::save(id, context, conn)?;
                Ok(id)
            })?
        } else {
            self.insert(&mut conn)?
        };
        drop(conn);
        Message::find(id, pool)
    }

    fn insert(self, conn: &mut diesel::PgConnection) -> Result<Uuid, PpdcError> {
        let (attachment_type_db, attachment_json) =
            serialize_attachment(self.attachment_type, self.attachment.as_ref())?;
        let metadata_json = serialize_metadata(self.metadata.as_ref())?;
        let suggested_actions_json = serialize_suggested_actions(&self.suggested_actions)?;

        let id = sql_query(
            r#"
            INSERT INTO messages (
                sender_user_id,
                recipient_user_id,
                landscape_analysis_id,
                journal_id,
                trace_id,
                post_id,
                reply_to_message_id,
                message_type,
                processing_state,
                title,
                content,
                attachment_type,
                attachment,
                metadata,
                suggested_actions,
                seen_at
            )
            VALUES (
                $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, CAST($13 AS jsonb), CAST($14 AS jsonb), CAST($15 AS jsonb), NULL
            )
            RETURNING id
            "#,
        )
        .bind::<SqlUuid, _>(self.sender_user_id)
        .bind::<SqlUuid, _>(self.recipient_user_id)
        .bind::<Nullable<SqlUuid>, _>(self.landscape_analysis_id)
        .bind::<Nullable<SqlUuid>, _>(self.journal_id)
        .bind::<Nullable<SqlUuid>, _>(self.trace_id)
        .bind::<Nullable<SqlUuid>, _>(self.post_id)
        .bind::<Nullable<SqlUuid>, _>(self.reply_to_message_id)
        .bind::<Text, _>(self.message_type.to_db())
        .bind::<Text, _>(self.processing_state.to_db())
        .bind::<Text, _>(self.title)
        .bind::<Text, _>(self.content)
        .bind::<Nullable<Text>, _>(attachment_type_db)
        .bind::<Nullable<Text>, _>(attachment_json)
        .bind::<Nullable<Text>, _>(metadata_json)
        .bind::<Text, _>(suggested_actions_json)
        .get_result::<IdRow>(conn)?
        .id;
        Ok(id)
    }
}
