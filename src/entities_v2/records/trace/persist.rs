use chrono::Utc;
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Bool, Nullable, Text, Timestamp, Timestamptz, Uuid as SqlUuid};

use crate::db::DbPool;
use crate::entities_v2::error::{ErrorType, PpdcError};
use crate::entities_v2::journal::{Journal, JournalStatus, JournalType};
use crate::entities_v2::post::{
    enforce_publication_invariant_for_source, Post, PostInteractionType, PostSourceRef, PostStatus,
    PostType,
};
use crate::entities_v2::post_grant::{PostGrant, PostGrantAccessLevel, PostGrantStatus};
use crate::entities_v2::relationship::Relationship;
use crate::entities_v2::trace_mention::{TraceMention, TraceMentionInput};
use crate::entities_v2::trace_search::TraceSearchDocument;
use crate::entities_v2::user_block::UserBlock;
use crate::schema::{post_grants, posts, trace_attachments};

use super::model::{NewTrace, Trace, TraceComplementAudienceMode, TraceStatus, TraceType};

#[derive(QueryableByName)]
struct IdRow {
    #[diesel(sql_type = SqlUuid)]
    id: uuid::Uuid,
}

#[derive(QueryableByName)]
struct AffectedRows {
    #[diesel(sql_type = BigInt)]
    count: i64,
}

#[derive(QueryableByName)]
struct VersionIntegerRow {
    #[diesel(sql_type = diesel::sql_types::Int4)]
    version_integer: i32,
}

#[derive(QueryableByName)]
struct ParentTraceRow {
    #[diesel(sql_type = SqlUuid)]
    user_id: uuid::Uuid,
    #[diesel(sql_type = Text)]
    trace_type: String,
    #[diesel(sql_type = Text)]
    status: String,
    #[diesel(sql_type = Bool)]
    is_encrypted: bool,
}

#[derive(Clone, Copy)]
struct TraceComplementIds {
    trace_id: uuid::Uuid,
    post_id: uuid::Uuid,
}

#[derive(Debug, Clone)]
pub struct TraceComplementCreation {
    pub trace: Trace,
    pub post: Post,
    pub grants: Vec<PostGrant>,
}

pub(super) fn recalculate_journal_last_trace_at(
    conn: &mut diesel::PgConnection,
    journal_id: uuid::Uuid,
) -> Result<(), diesel::result::Error> {
    diesel::sql_query(
        "UPDATE journals
         SET last_trace_at = (
             SELECT MAX(COALESCE(finalized_at,start_writing_at))
             FROM traces
             WHERE journal_id = $1
               AND (
                    status <> 'DRAFT'
                    OR trace_type <> 'USER_TRACE'
                    OR is_blank = FALSE
               )
         ),
         updated_at = NOW()
         WHERE id = $1",
    )
    .bind::<SqlUuid, _>(journal_id)
    .execute(conn)?;
    Ok(())
}

fn trace_has_attachments(
    conn: &mut diesel::PgConnection,
    trace_id: uuid::Uuid,
) -> Result<bool, diesel::result::Error> {
    let exists = diesel::select(diesel::dsl::exists(
        trace_attachments::table.filter(trace_attachments::trace_id.eq(trace_id)),
    ))
    .get_result::<bool>(conn)?;
    Ok(exists)
}

fn compute_is_blank_with_conn(
    conn: &mut diesel::PgConnection,
    trace: &Trace,
) -> Result<bool, diesel::result::Error> {
    let has_attachments = trace_has_attachments(conn, trace.id)?;
    Ok(trace.title.trim().is_empty()
        && trace.content.trim().is_empty()
        && trace.content_image_asset_id.is_none()
        && !has_attachments)
}

impl Trace {
    pub fn create_complement(
        parent_trace_id: uuid::Uuid,
        owner_user_id: uuid::Uuid,
        title: String,
        subtitle: String,
        content: String,
        audience_mode: TraceComplementAudienceMode,
        grantee_user_ids: &[uuid::Uuid],
        pool: &DbPool,
    ) -> Result<TraceComplementCreation, PpdcError> {
        use std::collections::HashSet;

        if content.trim().is_empty() {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "A complement must have content".to_string(),
            ));
        }
        if audience_mode == TraceComplementAudienceMode::Parent && !grantee_user_ids.is_empty() {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "A parent-audience complement cannot have its own grants".to_string(),
            ));
        }

        // Read the parent before taking the write transaction so that a mentioned user is
        // subject to the same current block and readability rules as any other interaction.
        // The active-mention check is repeated while the parent is locked below, since a mention
        // can be removed between this check and creation.
        let parent_for_authorization = Trace::find_full_trace(parent_trace_id, pool)?;
        let caller_owns_parent = parent_for_authorization.user_id == owner_user_id;
        if !caller_owns_parent {
            if parent_for_authorization.trace_type != TraceType::UserTrace {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "Complements can only be attached to user traces".to_string(),
                ));
            }
            if parent_for_authorization.status != TraceStatus::Finalized {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "Complements can only be attached to finalized user traces".to_string(),
                ));
            }
            if audience_mode != TraceComplementAudienceMode::Parent {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "A complement written by a mentioned user must inherit the parent audience"
                        .to_string(),
                ));
            }
            if !grantee_user_ids.is_empty() {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "A complement written by a mentioned user cannot have its own grants"
                        .to_string(),
                ));
            }
            UserBlock::ensure_can_interact(parent_for_authorization.user_id, owner_user_id, pool)?;
            if !parent_for_authorization.user_can_read(owner_user_id, pool)? {
                return Err(PpdcError::unauthorized());
            }
        }

        let mut unique_grantee_ids = HashSet::new();
        if caller_owns_parent {
            for grantee_user_id in grantee_user_ids {
                if !unique_grantee_ids.insert(*grantee_user_id) {
                    return Err(PpdcError::new(
                        400,
                        ErrorType::ApiError,
                        "grantee_user_ids cannot contain duplicates".to_string(),
                    ));
                }
                if *grantee_user_id == owner_user_id {
                    return Err(PpdcError::new(
                        400,
                        ErrorType::ApiError,
                        "Cannot grant a post to yourself".to_string(),
                    ));
                }
                UserBlock::ensure_can_interact(owner_user_id, *grantee_user_id, pool)?;
                if !Relationship::is_follow_accepted(*grantee_user_id, owner_user_id, pool)? {
                    return Err(PpdcError::new(
                        403,
                        ErrorType::ApiError,
                        "Direct post grants are restricted to accepted followers".to_string(),
                    ));
                }
            }
        }

        let mut conn = pool.get()?;
        let ids = conn.transaction::<TraceComplementIds, PpdcError, _>(|conn| {
            let parent = diesel::sql_query(
                "SELECT user_id, trace_type, status, is_encrypted
                 FROM traces
                 WHERE id = $1
                 FOR SHARE",
            )
            .bind::<SqlUuid, _>(parent_trace_id)
            .get_result::<ParentTraceRow>(conn)
            .optional()?
            .ok_or_else(|| {
                PpdcError::new(
                    404,
                    ErrorType::ApiError,
                    "Parent trace not found".to_string(),
                )
            })?;
            if TraceType::from_db(&parent.trace_type) != TraceType::UserTrace {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "Complements can only be attached to user traces".to_string(),
                ));
            }
            if TraceStatus::from_db(&parent.status) != TraceStatus::Finalized {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "Complements can only be attached to finalized user traces".to_string(),
                ));
            }
            if parent.user_id != owner_user_id {
                if parent.is_encrypted {
                    return Err(PpdcError::unauthorized());
                }
                if audience_mode != TraceComplementAudienceMode::Parent {
                    return Err(PpdcError::new(
                        400,
                        ErrorType::ApiError,
                        "A complement written by a mentioned user must inherit the parent audience"
                            .to_string(),
                    ));
                }
                if !grantee_user_ids.is_empty() {
                    return Err(PpdcError::new(
                        400,
                        ErrorType::ApiError,
                        "A complement written by a mentioned user cannot have its own grants"
                            .to_string(),
                    ));
                }
                // Lock the active mention too. Removing a mention must serialize with this
                // creation: if removal wins, no complement is created; if creation wins, the
                // already-created complement remains as an authored record.
                let active_mention = diesel::sql_query(
                    "SELECT trace_id AS id
                     FROM trace_mentions
                     WHERE trace_id = $1
                       AND mentioned_user_id = $2
                       AND removed_at IS NULL
                     FOR SHARE",
                )
                .bind::<SqlUuid, _>(parent_trace_id)
                .bind::<SqlUuid, _>(owner_user_id)
                .get_result::<IdRow>(conn)
                .optional()?;
                if active_mention.is_none() {
                    return Err(PpdcError::unauthorized());
                }
            }

            let now = Utc::now().naive_utc();
            let trace_id = uuid::Uuid::new_v4();
            let language_code = super::language::detect_language(&title, &content);
            diesel::sql_query(
                "INSERT INTO traces (
                    id, user_id, journal_id, parent_trace_id, complement_audience_mode,
                    title, subtitle, content, interaction_date,
                    trace_type, status, is_encrypted, encryption_metadata,
                    start_writing_at, finalized_at, content_image_asset_id,
                    timeout_at, timeout_start_at, sharing_sensitivity,
                    derived_from_trace_id, is_blank, version_integer,
                    created_at, updated_at, language_code
                 ) VALUES (
                    $1, $2, NULL, $3, $4,
                    $5, $6, $7, $8,
                    'TRACE_COMPLEMENT', 'FINALIZED', FALSE, NULL,
                    $8, $8, NULL,
                    NULL, NULL, 'NORMAL',
                    NULL, FALSE, 0,
                    $8, $8, $9
                 )",
            )
            .bind::<SqlUuid, _>(trace_id)
            .bind::<SqlUuid, _>(owner_user_id)
            .bind::<SqlUuid, _>(parent_trace_id)
            .bind::<Text, _>(audience_mode.to_db())
            .bind::<Text, _>(&title)
            .bind::<Text, _>(&subtitle)
            .bind::<Text, _>(&content)
            .bind::<Timestamp, _>(now)
            .bind::<Nullable<Text>, _>(&language_code)
            .execute(conn)?;

            let post_id = uuid::Uuid::new_v4();
            diesel::insert_into(posts::table)
                .values((
                    posts::id.eq(post_id),
                    posts::source_trace_id.eq(Some(trace_id)),
                    posts::source_document_id.eq::<Option<uuid::Uuid>>(None),
                    posts::source_album_id.eq::<Option<uuid::Uuid>>(None),
                    posts::title.eq(""),
                    posts::subtitle.eq(""),
                    posts::content.eq(""),
                    posts::interaction_type.eq(PostInteractionType::Output.to_db()),
                    posts::post_type.eq(PostType::Idea.to_db()),
                    posts::user_id.eq(owner_user_id),
                    posts::publishing_date.eq(if parent.user_id == owner_user_id {
                        Some(now)
                    } else {
                        None
                    }),
                    posts::status.eq(if parent.user_id == owner_user_id {
                        PostStatus::Published
                    } else {
                        PostStatus::Draft
                    }
                    .to_db()),
                ))
                .execute(conn)?;

            let grants = unique_grantee_ids
                .iter()
                .map(|grantee_user_id| {
                    (
                        post_grants::id.eq(uuid::Uuid::new_v4()),
                        post_grants::post_id.eq(post_id),
                        post_grants::owner_user_id.eq(owner_user_id),
                        post_grants::grantee_user_id.eq(Some(*grantee_user_id)),
                        post_grants::grantee_scope.eq::<Option<String>>(None),
                        post_grants::access_level.eq(PostGrantAccessLevel::Read.to_db()),
                        post_grants::status.eq(PostGrantStatus::Active.to_db()),
                    )
                })
                .collect::<Vec<_>>();
            if !grants.is_empty() {
                diesel::insert_into(post_grants::table)
                    .values(&grants)
                    .execute(conn)?;
            }
            Ok(TraceComplementIds { trace_id, post_id })
        })?;

        let trace = Trace::find_full_trace(ids.trace_id, pool)?;
        let post = Post::find_full(ids.post_id, pool)?;
        let (grants, _) = PostGrant::find_for_post_paginated(post.id, 0, i64::MAX / 4, pool)?;
        Ok(TraceComplementCreation {
            trace,
            post,
            grants,
        })
    }

    pub fn update(self, pool: &DbPool) -> Result<Trace, PpdcError> {
        self.update_internal(None, None, pool)
    }

    pub fn update_with_expected_version(
        self,
        expected_version_integer: i32,
        pool: &DbPool,
    ) -> Result<Trace, PpdcError> {
        self.update_internal(Some(expected_version_integer), None, pool)
    }

    pub fn update_with_mentions_and_expected_version(
        self,
        expected_version_integer: i32,
        mentioned_user_ids: &[uuid::Uuid],
        pool: &DbPool,
    ) -> Result<Trace, PpdcError> {
        let validated = TraceMention::validate_targets(self.user_id, mentioned_user_ids, pool)?;
        self.update_internal(Some(expected_version_integer), Some(&validated), pool)
    }

    pub fn update_with_mention_inputs_and_expected_version(
        self,
        expected_version_integer: i32,
        mentions: &[TraceMentionInput],
        pool: &DbPool,
    ) -> Result<Trace, PpdcError> {
        let validated = TraceMention::validate_inputs(self.user_id, mentions, pool)?;
        self.update_internal_with_mention_inputs(
            Some(expected_version_integer),
            Some(&validated),
            pool,
        )
    }

    fn update_internal(
        self,
        expected_version_integer: Option<i32>,
        mentioned_user_ids: Option<&[uuid::Uuid]>,
        pool: &DbPool,
    ) -> Result<Trace, PpdcError> {
        self.update_internal_impl(
            expected_version_integer,
            mentioned_user_ids,
            None,
            None,
            pool,
        )
    }

    fn update_internal_with_mention_inputs(
        self,
        expected_version_integer: Option<i32>,
        mentions: Option<&[TraceMentionInput]>,
        pool: &DbPool,
    ) -> Result<Trace, PpdcError> {
        self.update_internal_impl(expected_version_integer, None, mentions, None, pool)
    }

    /// The device comes from the authenticated session, never from an edit DTO.
    pub fn update_from_device(
        self,
        expected_version_integer: Option<i32>,
        mentioned_user_ids: Option<&[uuid::Uuid]>,
        mentions: Option<&[TraceMentionInput]>,
        device_id: Option<uuid::Uuid>,
        pool: &DbPool,
    ) -> Result<Trace, PpdcError> {
        let ids = mentioned_user_ids
            .map(|ids| TraceMention::validate_targets(self.user_id, ids, pool))
            .transpose()?;
        let mentions = mentions
            .map(|mentions| TraceMention::validate_inputs(self.user_id, mentions, pool))
            .transpose()?;
        self.update_internal_impl(
            expected_version_integer,
            ids.as_deref(),
            mentions.as_deref(),
            device_id,
            pool,
        )
    }

    fn update_internal_impl(
        mut self,
        expected_version_integer: Option<i32>,
        mentioned_user_ids: Option<&[uuid::Uuid]>,
        mentions: Option<&[TraceMentionInput]>,
        device_id: Option<uuid::Uuid>,
        pool: &DbPool,
    ) -> Result<Trace, PpdcError> {
        if self.is_encrypted && self.encryption_metadata.is_none() {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "encryption_metadata is required when is_encrypted is true".to_string(),
            ));
        }
        if self.timeout_at.is_none() {
            // Clearing a deadline also clears its backend-managed start marker.
            // Keep this invariant for PATCH, PUT, journal drafts and finalization.
            self.timeout_start_at = None;
        } else if self.timeout_start_at.is_none() {
            self.timeout_start_at = Some(Utc::now());
        }
        let mut conn = pool.get()?;

        let updated = conn.transaction::<Option<Vec<uuid::Uuid>>, PpdcError, _>(|conn| {
            // Same conversation-before-message/trace lock order as chat writes.
            crate::entities_v2::social::conversation::trace_sources::lock_sources(
                self.source_message_ids.as_deref(),
                conn,
            )?;
            // Check ownership again inside the write transaction. A revoked or
            // reassigned device is an unknown origin, not another user's device.
            let device_id = if let Some(id) = device_id {
                crate::schema::devices::table
                    .filter(crate::schema::devices::id.eq(id))
                    .filter(crate::schema::devices::user_id.eq(self.user_id))
                    .filter(crate::schema::devices::revoked_at.is_null())
                    .select(crate::schema::devices::id)
                    .for_share()
                    .first::<uuid::Uuid>(conn)
                    .optional()?
            } else {
                None
            };
            let previous_is_blank = self.is_blank;
            self.is_blank = compute_is_blank_with_conn(conn, &self)?;
            if previous_is_blank && !self.is_blank {
                self.start_writing_at =
                    Some(self.finalized_at.unwrap_or_else(|| Utc::now().naive_utc()));
            }
            let language_code = super::language::for_update(&self, conn)?;
            crate::entities_v2::platform_infra::writing_template::validate_trace_template(
                Some(self.id),
                self.writing_template_id,
                self.trace_type.to_db(),
                conn,
            )?;
            let previous_reshare_ids = if self.trace_type == TraceType::UserTrace
                && self.status == TraceStatus::Finalized
                && !self.is_encrypted
            {
                let (kind, status, encrypted) =
                    TraceMention::lock_trace_for_reshare(self.id, conn)?;
                if kind != "USER_TRACE" || status != "FINALIZED" || encrypted {
                    Some(Vec::new())
                } else if mentions.is_some() {
                    Some(TraceMention::active_reshare_ids_with_conn(self.id, conn)?)
                } else {
                    None
                }
            } else {
                None
            };
            let rows_affected = if let Some(expected_version_integer) = expected_version_integer {
                diesel::sql_query(
                    "WITH updated AS (
                        UPDATE traces
                        SET title = $2,
                            subtitle = $3,
                            content = $4,
                            derived_from_trace_id = $5,
                            is_encrypted = $6,
                            encryption_metadata = CAST($7 AS jsonb),
                            content_image_asset_id = $8,
                            sharing_sensitivity = $9,
                            timeout_start_at = $10,
                            timeout_at = $11,
                            interaction_date = $12,
                            trace_type = $13,
                            status = $14,
                            journal_id = $15,
                            is_blank = $16,
                            start_writing_at = $17,
                            finalized_at = $18,
                            version_integer = version_integer + 1,
                            last_edit_device_id = $20,
                            continues_trace_id = $21,
                            language_code = $22,
                            writing_template_id = $23,
                            updated_at = NOW()
                        WHERE id = $1
                          AND version_integer = $19
                        RETURNING 1
                    )
                    SELECT COUNT(*)::bigint AS count FROM updated",
                )
                .bind::<SqlUuid, _>(self.id)
                .bind::<Text, _>(&self.title)
                .bind::<Text, _>(&self.subtitle)
                .bind::<Text, _>(&self.content)
                .bind::<Nullable<SqlUuid>, _>(self.derived_from_trace_id)
                .bind::<Bool, _>(self.is_encrypted)
                .bind::<Nullable<Text>, _>(
                    self.encryption_metadata
                        .as_ref()
                        .map(|value| value.to_string()),
                )
                .bind::<Nullable<SqlUuid>, _>(self.content_image_asset_id)
                .bind::<Text, _>(self.sharing_sensitivity.to_db())
                .bind::<Nullable<Timestamptz>, _>(self.timeout_start_at)
                .bind::<Nullable<Timestamptz>, _>(self.timeout_at)
                .bind::<Timestamp, _>(self.interaction_date)
                .bind::<Text, _>(self.trace_type.to_db())
                .bind::<Text, _>(self.status.to_db())
                .bind::<Nullable<SqlUuid>, _>(self.journal_id)
                .bind::<Bool, _>(self.is_blank)
                .bind::<Nullable<Timestamp>, _>(self.start_writing_at)
                .bind::<Nullable<Timestamp>, _>(self.finalized_at)
                .bind::<diesel::sql_types::Int4, _>(expected_version_integer)
                .bind::<Nullable<SqlUuid>, _>(device_id)
                .bind::<Nullable<SqlUuid>, _>(self.continues_trace_id)
                .bind::<Nullable<Text>, _>(&language_code)
                .bind::<Nullable<SqlUuid>, _>(self.writing_template_id)
                .get_result::<AffectedRows>(conn)?
                .count
            } else {
                diesel::sql_query(
                    "WITH updated AS (
                        UPDATE traces
                        SET title = $2,
                            subtitle = $3,
                            content = $4,
                            derived_from_trace_id = $5,
                            is_encrypted = $6,
                            encryption_metadata = CAST($7 AS jsonb),
                            content_image_asset_id = $8,
                            sharing_sensitivity = $9,
                            timeout_start_at = $10,
                            timeout_at = $11,
                            interaction_date = $12,
                            trace_type = $13,
                            status = $14,
                            journal_id = $15,
                            is_blank = $16,
                            start_writing_at = $17,
                            finalized_at = $18,
                            version_integer = version_integer + 1,
                            last_edit_device_id = $19,
                            continues_trace_id = $20,
                            language_code = $21,
                            writing_template_id = $22,
                            updated_at = NOW()
                        WHERE id = $1
                        RETURNING 1
                    )
                    SELECT COUNT(*)::bigint AS count FROM updated",
                )
                .bind::<SqlUuid, _>(self.id)
                .bind::<Text, _>(&self.title)
                .bind::<Text, _>(&self.subtitle)
                .bind::<Text, _>(&self.content)
                .bind::<Nullable<SqlUuid>, _>(self.derived_from_trace_id)
                .bind::<Bool, _>(self.is_encrypted)
                .bind::<Nullable<Text>, _>(
                    self.encryption_metadata
                        .as_ref()
                        .map(|value| value.to_string()),
                )
                .bind::<Nullable<SqlUuid>, _>(self.content_image_asset_id)
                .bind::<Text, _>(self.sharing_sensitivity.to_db())
                .bind::<Nullable<Timestamptz>, _>(self.timeout_start_at)
                .bind::<Nullable<Timestamptz>, _>(self.timeout_at)
                .bind::<Timestamp, _>(self.interaction_date)
                .bind::<Text, _>(self.trace_type.to_db())
                .bind::<Text, _>(self.status.to_db())
                .bind::<Nullable<SqlUuid>, _>(self.journal_id)
                .bind::<Bool, _>(self.is_blank)
                .bind::<Nullable<Timestamp>, _>(self.start_writing_at)
                .bind::<Nullable<Timestamp>, _>(self.finalized_at)
                .bind::<Nullable<SqlUuid>, _>(device_id)
                .bind::<Nullable<SqlUuid>, _>(self.continues_trace_id)
                .bind::<Nullable<Text>, _>(&language_code)
                .bind::<Nullable<SqlUuid>, _>(self.writing_template_id)
                .get_result::<AffectedRows>(conn)?
                .count
            };

            if rows_affected == 0 {
                return Ok(None);
            }
            crate::entities_v2::social::conversation::trace_sources::replace(
                self.id,
                self.user_id,
                self.source_message_ids.as_deref(),
                conn,
            )?;

            if let Some(mentioned_user_ids) = mentioned_user_ids {
                TraceMention::replace_active_with_conn(self.id, mentioned_user_ids, conn)?;
            }
            if let Some(mentions) = mentions {
                TraceMention::replace_active_inputs_with_conn(self.id, mentions, conn)?;
            }

            enforce_publication_invariant_for_source(
                PostSourceRef::Trace(self.id),
                self.status.permits_published_post(),
                conn,
            )?;

            if let Some(journal_id) = self.journal_id {
                recalculate_journal_last_trace_at(conn, journal_id)?;
            }
            let recipients = match previous_reshare_ids {
                Some(previous) => {
                    TraceMention::record_new_reshare_recipients(self.id, &previous, conn)?
                }
                None => Vec::new(),
            };
            Ok(Some(recipients))
        })?;
        drop(conn);

        let Some(reshare_recipients) = updated else {
            let current_version_integer = {
                let mut conn = pool.get()?;
                diesel::sql_query(
                    "SELECT version_integer
                     FROM traces
                     WHERE id = $1",
                )
                .bind::<SqlUuid, _>(self.id)
                .get_result::<VersionIntegerRow>(&mut conn)?
                .version_integer
            };

            return Err(PpdcError::new(
                409,
                ErrorType::ApiError,
                "Trace was updated by another request".to_string(),
            )
            .with_details(serde_json::json!({
                "code": "trace_version_conflict",
                "expected_version_integer": expected_version_integer,
                "current_version_integer": current_version_integer,
            })));
        };
        crate::entities_v2::notification::spawn_trace_reshare_granted(
            self.id,
            reshare_recipients,
            pool.clone(),
        );

        if self.status != TraceStatus::Draft {
            TraceSearchDocument::refresh_for_trace(self.id, pool)?;
        }

        let mut trace = Trace::find_full_trace(self.id, pool)?;
        crate::entities_v2::social::conversation::trace_sources::hydrate_owner(
            self.user_id,
            std::iter::once(&mut trace),
            pool,
        )?;
        Ok(trace)
    }

    pub fn set_status(mut self, status: TraceStatus, pool: &DbPool) -> Result<Trace, PpdcError> {
        self.status = status;
        match status {
            TraceStatus::Draft => {
                self.finalized_at = None;
            }
            TraceStatus::Finalized => {
                self.timeout_at = None;
                if self.finalized_at.is_none() {
                    self.finalized_at = Some(Utc::now().naive_utc());
                }
            }
            TraceStatus::Archived => {
                self.timeout_at = None;
            }
        }
        self.update(pool)
    }
}

impl NewTrace {
    pub fn create(mut self, pool: &DbPool) -> Result<Trace, PpdcError> {
        if self.is_encrypted && self.encryption_metadata.is_none() {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "encryption_metadata is required when is_encrypted is true".to_string(),
            ));
        }
        if self.timeout_at.is_some() && self.timeout_start_at.is_none() {
            self.timeout_start_at = Some(Utc::now());
        }
        self.is_blank = self.title.trim().is_empty()
            && self.content.trim().is_empty()
            && self.content_image_asset_id.is_none();
        self.start_writing_at = (!self.is_blank).then(|| Utc::now().naive_utc());
        let mut conn = pool.get()?;

        let inserted = conn.transaction::<IdRow, PpdcError, _>(|conn| {
            crate::entities_v2::platform_infra::writing_template::validate_trace_template(
                None,
                self.writing_template_id,
                self.trace_type.to_db(),
                conn,
            )?;
            let inserted = diesel::sql_query(
                "INSERT INTO traces (
                    id,
                    user_id,
                    journal_id,
                    derived_from_trace_id,
                    title,
                    subtitle,
                    content,
                    is_encrypted,
                    encryption_metadata,
                    content_image_asset_id,
                    sharing_sensitivity,
                    timeout_start_at,
                    timeout_at,
                    interaction_date,
                    trace_type,
                    version_integer,
                    status,
                    is_blank,
                    start_writing_at,
                    finalized_at,
                    writing_template_id
                 ) VALUES (
                    uuid_generate_v4(),
                    $1,
                    $2,
                    $3,
                    $4,
                    $5,
                    $6,
                    $7,
                    CAST($8 AS jsonb),
                    $9,
                    $10,
                    $11,
                    $12,
                    $13,
                    $14,
                    0,
                    'DRAFT',
                    $15,
                    $16,
                    NULL,
                    $17
                 )
                 RETURNING id",
            )
            .bind::<SqlUuid, _>(self.user_id)
            .bind::<SqlUuid, _>(self.journal_id)
            .bind::<Nullable<SqlUuid>, _>(self.derived_from_trace_id)
            .bind::<Text, _>(&self.title)
            .bind::<Text, _>(&self.subtitle)
            .bind::<Text, _>(&self.content)
            .bind::<Bool, _>(self.is_encrypted)
            .bind::<Nullable<Text>, _>(
                self.encryption_metadata
                    .as_ref()
                    .map(|value| value.to_string()),
            )
            .bind::<Nullable<SqlUuid>, _>(self.content_image_asset_id)
            .bind::<Text, _>(self.sharing_sensitivity.to_db())
            .bind::<Nullable<Timestamptz>, _>(self.timeout_start_at)
            .bind::<Nullable<Timestamptz>, _>(self.timeout_at)
            .bind::<Timestamp, _>(self.interaction_date)
            .bind::<Text, _>(self.trace_type.to_db())
            .bind::<Bool, _>(self.is_blank)
            .bind::<Nullable<Timestamp>, _>(self.start_writing_at)
            .bind::<Nullable<SqlUuid>, _>(self.writing_template_id)
            .get_result::<IdRow>(conn)?;

            crate::entities_v2::social::conversation::trace_sources::replace(
                inserted.id,
                self.user_id,
                Some(&self.source_message_ids),
                conn,
            )?;
            recalculate_journal_last_trace_at(conn, self.journal_id)?;

            Ok(inserted)
        })?;

        let mut trace = Trace::find_full_trace(inserted.id, pool)?;
        crate::entities_v2::social::conversation::trace_sources::hydrate_owner(
            self.user_id,
            std::iter::once(&mut trace),
            pool,
        )?;
        Ok(trace)
    }

    pub fn create_finalized(self, pool: &DbPool) -> Result<Trace, PpdcError> {
        self.create_finalized_with_date(None, false, pool)
    }

    /// File imports preserve their parsed date but do not create unsolicited
    /// historical mentor recaps. Normal API writes cannot set these flags.
    pub fn create_imported(
        self,
        date: chrono::NaiveDateTime,
        pool: &DbPool,
    ) -> Result<Trace, PpdcError> {
        self.create_finalized_with_date(Some(date), true, pool)
    }

    fn create_finalized_with_date(
        mut self,
        date: Option<chrono::NaiveDateTime>,
        historical: bool,
        pool: &DbPool,
    ) -> Result<Trace, PpdcError> {
        if self.is_encrypted && self.encryption_metadata.is_none() {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "encryption_metadata is required when is_encrypted is true".to_string(),
            ));
        }
        self.timeout_start_at = None;
        self.timeout_at = None;
        self.is_blank = false;
        let finalized_at = date.unwrap_or_else(|| Utc::now().naive_utc());
        self.start_writing_at = Some(finalized_at);
        // Store language together with the content so the finalization snapshot
        // sees the complete final record, including on direct inserts/imports.
        let language_code = if self.is_encrypted {
            None
        } else {
            super::language::detect_language(&self.title, &self.content)
        };
        let mut conn = pool.get()?;

        let inserted = conn.transaction::<IdRow, PpdcError, _>(|conn| {
            crate::entities_v2::platform_infra::writing_template::validate_trace_template(
                None,
                self.writing_template_id,
                self.trace_type.to_db(),
                conn,
            )?;
            let inserted = diesel::sql_query(
                "INSERT INTO traces (
                    id,
                    user_id,
                    journal_id,
                    derived_from_trace_id,
                    title,
                    subtitle,
                    content,
                    is_encrypted,
                    encryption_metadata,
                    content_image_asset_id,
                    sharing_sensitivity,
                    timeout_start_at,
                    timeout_at,
                    interaction_date,
                    trace_type,
                    version_integer,
                    status,
                    is_blank,
                    start_writing_at,
                    finalized_at,
                    is_historical_import,
                    language_code,
                    writing_template_id
                 ) VALUES (
                    uuid_generate_v4(),
                    $1,
                    $2,
                    $3,
                    $4,
                    $5,
                    $6,
                    $7,
                    CAST($8 AS jsonb),
                    $9,
                    $10,
                    $11,
                    $12,
                    $13,
                    $14,
                    0,
                    'FINALIZED',
                    FALSE,
                    $15,
                    $16,
                    $17,
                    $18,
                    $19
                 )
                 RETURNING id",
            )
            .bind::<SqlUuid, _>(self.user_id)
            .bind::<SqlUuid, _>(self.journal_id)
            .bind::<Nullable<SqlUuid>, _>(self.derived_from_trace_id)
            .bind::<Text, _>(&self.title)
            .bind::<Text, _>(&self.subtitle)
            .bind::<Text, _>(&self.content)
            .bind::<Bool, _>(self.is_encrypted)
            .bind::<Nullable<Text>, _>(
                self.encryption_metadata
                    .as_ref()
                    .map(|value| value.to_string()),
            )
            .bind::<Nullable<SqlUuid>, _>(self.content_image_asset_id)
            .bind::<Text, _>(self.sharing_sensitivity.to_db())
            .bind::<Nullable<Timestamptz>, _>(self.timeout_start_at)
            .bind::<Nullable<Timestamptz>, _>(self.timeout_at)
            .bind::<Timestamp, _>(self.interaction_date)
            .bind::<Text, _>(self.trace_type.to_db())
            .bind::<Nullable<Timestamp>, _>(self.start_writing_at)
            .bind::<Timestamp, _>(finalized_at)
            .bind::<Bool, _>(historical)
            .bind::<Nullable<Text>, _>(&language_code)
            .bind::<Nullable<SqlUuid>, _>(self.writing_template_id)
            .get_result::<IdRow>(conn)?;

            crate::entities_v2::social::conversation::trace_sources::replace(
                inserted.id,
                self.user_id,
                Some(&self.source_message_ids),
                conn,
            )?;
            recalculate_journal_last_trace_at(conn, self.journal_id)?;

            Ok(inserted)
        })?;

        let mut trace = Trace::find_full_trace(inserted.id, pool)?;
        crate::entities_v2::social::conversation::trace_sources::hydrate_owner(
            self.user_id,
            std::iter::once(&mut trace),
            pool,
        )?;
        TraceSearchDocument::refresh_for_trace(trace.id, pool)?;
        Ok(trace)
    }
}

impl Trace {
    pub fn create_blank_draft_for_journal(
        journal: &Journal,
        pool: &DbPool,
    ) -> Result<Trace, PpdcError> {
        if journal.status != JournalStatus::Active
            || journal.journal_type != JournalType::UserJournal
        {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "Blank drafts are only created for active user journals".to_string(),
            ));
        }
        let mut trace = NewTrace::new(
            String::new(),
            String::new(),
            String::new(),
            Utc::now().naive_utc(),
            journal.user_id,
            journal.id,
        );
        trace.is_blank = true;
        trace.create(pool)
    }
}
