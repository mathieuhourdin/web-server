use std::collections::{HashMap, HashSet};

use chrono::NaiveDateTime;
use diesel::pg::PgConnection;
use diesel::prelude::*;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::DbPool;
use crate::entities_v2::{
    asset::Asset,
    error::{ErrorType, PpdcError},
    relationship::{Relationship, RelationshipStatus},
    user::{User, UserPrincipalType},
    user_block::UserBlock,
};
use crate::schema::{trace_mentions, traces};

const MAX_MENTIONS_PER_TRACE: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceMentionUser {
    pub user_id: Uuid,
    pub handle: String,
    pub display_name: String,
    pub profile_picture_display_url: Option<String>,
    pub allows_reshare: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct TraceMentionInput {
    pub user_id: Uuid,
    #[serde(default)]
    pub allows_reshare: bool,
}

#[derive(Debug, Clone, Queryable, Selectable)]
#[diesel(table_name = trace_mentions)]
pub struct TraceMention {
    pub trace_id: Uuid,
    pub mentioned_user_id: Uuid,
    pub allows_reshare: bool,
    pub notified_at: Option<NaiveDateTime>,
    pub removed_at: Option<NaiveDateTime>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

impl TraceMention {
    pub fn validate_inputs(
        owner_user_id: Uuid,
        mentions: &[TraceMentionInput],
        pool: &DbPool,
    ) -> Result<Vec<TraceMentionInput>, PpdcError> {
        let user_ids = mentions
            .iter()
            .map(|mention| mention.user_id)
            .collect::<Vec<_>>();
        let validated_ids = Self::validate_targets(owner_user_id, &user_ids, pool)?;
        let allows_reshare_by_user_id = mentions
            .iter()
            .map(|mention| (mention.user_id, mention.allows_reshare))
            .collect::<HashMap<_, _>>();
        Ok(validated_ids
            .into_iter()
            .map(|user_id| TraceMentionInput {
                user_id,
                allows_reshare: allows_reshare_by_user_id
                    .get(&user_id)
                    .copied()
                    .unwrap_or(false),
            })
            .collect())
    }

    pub fn validate_targets(
        owner_user_id: Uuid,
        mentioned_user_ids: &[Uuid],
        pool: &DbPool,
    ) -> Result<Vec<Uuid>, PpdcError> {
        let unique_ids = mentioned_user_ids.iter().copied().collect::<HashSet<_>>();
        if unique_ids.len() != mentioned_user_ids.len() {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                "mentioned_user_ids cannot contain duplicates".to_string(),
            ));
        }
        if unique_ids.len() > MAX_MENTIONS_PER_TRACE {
            return Err(PpdcError::new(
                400,
                ErrorType::ApiError,
                format!("A trace can mention at most {MAX_MENTIONS_PER_TRACE} users"),
            ));
        }

        let mut validated = Vec::with_capacity(unique_ids.len());
        for mentioned_user_id in mentioned_user_ids {
            if *mentioned_user_id == owner_user_id {
                return Err(PpdcError::new(
                    400,
                    ErrorType::ApiError,
                    "A user cannot mention themselves".to_string(),
                ));
            }

            let mentioned_user = User::find(mentioned_user_id, pool)?;
            if mentioned_user.principal_type != UserPrincipalType::Human
                || UserBlock::exists_in_either_direction(owner_user_id, *mentioned_user_id, pool)?
            {
                return Err(invalid_mention_target(*mentioned_user_id));
            }

            let relationship =
                Relationship::find_follow_summary_between(owner_user_id, *mentioned_user_id, pool)?;
            let accepted = relationship.viewer_to_user == Some(RelationshipStatus::Accepted)
                || relationship.user_to_viewer == Some(RelationshipStatus::Accepted);
            if !accepted {
                return Err(invalid_mention_target(*mentioned_user_id));
            }
            validated.push(*mentioned_user_id);
        }

        Ok(validated)
    }

    pub(crate) fn replace_active_with_conn(
        trace_id: Uuid,
        mentioned_user_ids: &[Uuid],
        conn: &mut PgConnection,
    ) -> Result<(), diesel::result::Error> {
        diesel::update(
            trace_mentions::table
                .filter(trace_mentions::trace_id.eq(trace_id))
                .filter(trace_mentions::removed_at.is_null())
                .filter(trace_mentions::mentioned_user_id.ne_all(mentioned_user_ids)),
        )
        .set((
            trace_mentions::removed_at.eq(diesel::dsl::now.nullable()),
            trace_mentions::updated_at.eq(diesel::dsl::now),
        ))
        .execute(conn)?;

        for mentioned_user_id in mentioned_user_ids {
            diesel::insert_into(trace_mentions::table)
                .values((
                    trace_mentions::trace_id.eq(trace_id),
                    trace_mentions::mentioned_user_id.eq(*mentioned_user_id),
                ))
                .on_conflict((trace_mentions::trace_id, trace_mentions::mentioned_user_id))
                .do_update()
                .set((
                    // Legacy ID-only payloads preserve reshare permission for an active mention.
                    // A restored mention starts without reshare permission.
                    trace_mentions::allows_reshare.eq(diesel::dsl::sql::<
                        diesel::sql_types::Bool,
                    >(
                        "CASE WHEN trace_mentions.removed_at IS NULL THEN trace_mentions.allows_reshare ELSE FALSE END",
                    )),
                    trace_mentions::notified_at.eq(diesel::dsl::sql::<
                        diesel::sql_types::Nullable<diesel::sql_types::Timestamp>,
                    >(
                        "CASE WHEN trace_mentions.removed_at IS NULL THEN trace_mentions.notified_at ELSE NULL END",
                    )),
                    trace_mentions::removed_at.eq::<Option<NaiveDateTime>>(None),
                    trace_mentions::updated_at.eq(diesel::dsl::now),
                ))
                .execute(conn)?;
        }
        Ok(())
    }

    pub(crate) fn replace_active_inputs_with_conn(
        trace_id: Uuid,
        mentions: &[TraceMentionInput],
        conn: &mut PgConnection,
    ) -> Result<(), diesel::result::Error> {
        let mentioned_user_ids = mentions
            .iter()
            .map(|mention| mention.user_id)
            .collect::<Vec<_>>();
        diesel::update(
            trace_mentions::table
                .filter(trace_mentions::trace_id.eq(trace_id))
                .filter(trace_mentions::removed_at.is_null())
                .filter(trace_mentions::mentioned_user_id.ne_all(&mentioned_user_ids)),
        )
        .set((
            trace_mentions::removed_at.eq(diesel::dsl::now.nullable()),
            trace_mentions::updated_at.eq(diesel::dsl::now),
        ))
        .execute(conn)?;

        for mention in mentions {
            diesel::insert_into(trace_mentions::table)
                .values((
                    trace_mentions::trace_id.eq(trace_id),
                    trace_mentions::mentioned_user_id.eq(mention.user_id),
                    trace_mentions::allows_reshare.eq(mention.allows_reshare),
                ))
                .on_conflict((trace_mentions::trace_id, trace_mentions::mentioned_user_id))
                .do_update()
                .set((
                    trace_mentions::allows_reshare.eq(mention.allows_reshare),
                    trace_mentions::removed_at.eq::<Option<NaiveDateTime>>(None),
                    trace_mentions::notified_at.eq(diesel::dsl::sql::<
                        diesel::sql_types::Nullable<diesel::sql_types::Timestamp>,
                    >(
                        "CASE WHEN trace_mentions.removed_at IS NULL THEN trace_mentions.notified_at ELSE NULL END",
                    )),
                    trace_mentions::updated_at.eq(diesel::dsl::now),
                ))
                .execute(conn)?;
        }
        Ok(())
    }

    pub fn replace_active(
        trace_id: Uuid,
        mentioned_user_ids: &[Uuid],
        pool: &DbPool,
    ) -> Result<(), PpdcError> {
        let mut conn = pool.get()?;
        conn.transaction::<(), diesel::result::Error, _>(|conn| {
            Self::replace_active_with_conn(trace_id, mentioned_user_ids, conn)
        })?;
        Ok(())
    }

    pub fn replace_active_inputs(
        trace_id: Uuid,
        mentions: &[TraceMentionInput],
        pool: &DbPool,
    ) -> Result<(), PpdcError> {
        let mut conn = pool.get()?;
        let recipients = conn.transaction::<_, diesel::result::Error, _>(|conn| {
            // This is also used when creating a finalized trace with mentions.
            let (kind, status, encrypted) = Self::lock_trace_for_reshare(trace_id, conn)?;
            let eligible = kind == "USER_TRACE" && status == "FINALIZED" && !encrypted;
            let previous = if eligible {
                Self::active_reshare_ids_with_conn(trace_id, conn)?
            } else {
                Vec::new()
            };
            Self::replace_active_inputs_with_conn(trace_id, mentions, conn)?;
            if eligible {
                Self::record_new_reshare_recipients(trace_id, &previous, conn)
            } else {
                Ok(Vec::new())
            }
        })?;
        drop(conn);
        crate::entities_v2::notification::spawn_trace_reshare_granted(
            trace_id,
            recipients,
            pool.clone(),
        );
        Ok(())
    }

    /// Serialize the baseline read with versioned trace edits (including
    /// automatic finalization), so only one committed edit sees a new grant.
    pub(crate) fn lock_trace_for_reshare(
        trace_id: Uuid,
        conn: &mut PgConnection,
    ) -> QueryResult<(String, String, bool)> {
        traces::table
            .find(trace_id)
            .select((traces::trace_type, traces::status, traces::is_encrypted))
            .for_update()
            .first(conn)
    }

    pub(crate) fn active_reshare_ids_with_conn(
        trace_id: Uuid,
        conn: &mut PgConnection,
    ) -> QueryResult<Vec<Uuid>> {
        trace_mentions::table
            .filter(trace_mentions::trace_id.eq(trace_id))
            .filter(trace_mentions::removed_at.is_null())
            .filter(trace_mentions::allows_reshare.eq(true))
            .select(trace_mentions::mentioned_user_id)
            .load(conn)
    }

    pub(crate) fn record_new_reshare_recipients(
        trace_id: Uuid,
        previous_ids: &[Uuid],
        conn: &mut PgConnection,
    ) -> QueryResult<Vec<Uuid>> {
        let recipients = Self::active_reshare_ids_with_conn(trace_id, conn)?
            .into_iter()
            .filter(|id| !previous_ids.contains(id))
            .collect::<Vec<_>>();
        // The grant notice also tells a newly mentioned reader about the
        // trace; don't send them a second generic mention notice.
        Self::mark_notified_with_conn(trace_id, &recipients, conn)?;
        Ok(recipients)
    }

    pub fn active_mention_exists(
        trace_id: Uuid,
        mentioned_user_id: Uuid,
        pool: &DbPool,
    ) -> Result<bool, PpdcError> {
        let mut conn = pool.get()?;
        Ok(diesel::select(diesel::dsl::exists(
            trace_mentions::table
                .filter(trace_mentions::trace_id.eq(trace_id))
                .filter(trace_mentions::mentioned_user_id.eq(mentioned_user_id))
                .filter(trace_mentions::removed_at.is_null()),
        ))
        .get_result::<bool>(&mut conn)?)
    }

    pub fn active_reshare_exists(
        trace_id: Uuid,
        mentioned_user_id: Uuid,
        pool: &DbPool,
    ) -> Result<bool, PpdcError> {
        let mut conn = pool.get()?;
        Ok(diesel::select(diesel::dsl::exists(
            trace_mentions::table
                .filter(trace_mentions::trace_id.eq(trace_id))
                .filter(trace_mentions::mentioned_user_id.eq(mentioned_user_id))
                .filter(trace_mentions::removed_at.is_null())
                .filter(trace_mentions::allows_reshare.eq(true)),
        ))
        .get_result::<bool>(&mut conn)?)
    }

    pub fn find_active_inputs_for_trace(
        trace_id: Uuid,
        pool: &DbPool,
    ) -> Result<Vec<TraceMentionInput>, PpdcError> {
        let mut conn = pool.get()?;
        Ok(trace_mentions::table
            .filter(trace_mentions::trace_id.eq(trace_id))
            .filter(trace_mentions::removed_at.is_null())
            .select((
                trace_mentions::mentioned_user_id,
                trace_mentions::allows_reshare,
            ))
            .load::<(Uuid, bool)>(&mut conn)?
            .into_iter()
            .map(|(user_id, allows_reshare)| TraceMentionInput {
                user_id,
                allows_reshare,
            })
            .collect())
    }

    pub fn find_active_user_ids_for_trace(
        trace_id: Uuid,
        pool: &DbPool,
    ) -> Result<Vec<Uuid>, PpdcError> {
        let mut conn = pool.get()?;
        Ok(trace_mentions::table
            .filter(trace_mentions::trace_id.eq(trace_id))
            .filter(trace_mentions::removed_at.is_null())
            .select(trace_mentions::mentioned_user_id)
            .load::<Uuid>(&mut conn)?)
    }

    pub fn find_unnotified_active_user_ids_for_trace(
        trace_id: Uuid,
        pool: &DbPool,
    ) -> Result<Vec<Uuid>, PpdcError> {
        let mut conn = pool.get()?;
        Ok(trace_mentions::table
            .filter(trace_mentions::trace_id.eq(trace_id))
            .filter(trace_mentions::removed_at.is_null())
            .filter(trace_mentions::notified_at.is_null())
            .select(trace_mentions::mentioned_user_id)
            .load::<Uuid>(&mut conn)?)
    }

    pub fn find_active_trace_ids_for_user(
        mentioned_user_id: Uuid,
        trace_ids: &[Uuid],
        pool: &DbPool,
    ) -> Result<HashSet<Uuid>, PpdcError> {
        if trace_ids.is_empty() {
            return Ok(HashSet::new());
        }
        let mut conn = pool.get()?;
        Ok(trace_mentions::table
            .filter(trace_mentions::trace_id.eq_any(trace_ids))
            .filter(trace_mentions::mentioned_user_id.eq(mentioned_user_id))
            .filter(trace_mentions::removed_at.is_null())
            .select(trace_mentions::trace_id)
            .load::<Uuid>(&mut conn)?
            .into_iter()
            .collect())
    }

    pub fn find_active_users_for_trace(
        trace_id: Uuid,
        pool: &DbPool,
    ) -> Result<Vec<TraceMentionUser>, PpdcError> {
        let mentions = Self::find_active_inputs_for_trace(trace_id, pool)?;
        let ids = mentions
            .iter()
            .map(|mention| mention.user_id)
            .collect::<Vec<_>>();
        let allows_reshare_by_user_id = mentions
            .iter()
            .map(|mention| (mention.user_id, mention.allows_reshare))
            .collect::<HashMap<_, _>>();
        let mut users = User::find_many(&ids, pool)?;
        users.sort_by_key(|user| {
            ids.iter()
                .position(|mentioned_user_id| mentioned_user_id == &user.id)
                .unwrap_or(usize::MAX)
        });
        Ok(users
            .into_iter()
            .map(|user| TraceMentionUser {
                user_id: user.id,
                handle: user.handle.clone(),
                display_name: user.display_name(),
                profile_picture_display_url: user.profile_picture_display_url(pool),
                allows_reshare: allows_reshare_by_user_id
                    .get(&user.id)
                    .copied()
                    .unwrap_or(false),
            })
            .collect())
    }

    pub fn find_active_users_by_trace_ids(
        trace_ids: &[Uuid],
        pool: &DbPool,
    ) -> Result<HashMap<Uuid, Vec<TraceMentionUser>>, PpdcError> {
        if trace_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let mut conn = pool.get()?;
        let rows = trace_mentions::table
            .filter(trace_mentions::trace_id.eq_any(trace_ids))
            .filter(trace_mentions::removed_at.is_null())
            .select((
                trace_mentions::trace_id,
                trace_mentions::mentioned_user_id,
                trace_mentions::allows_reshare,
                trace_mentions::created_at,
            ))
            .order((trace_mentions::trace_id, trace_mentions::created_at))
            .load::<(Uuid, Uuid, bool, NaiveDateTime)>(&mut conn)?;
        drop(conn);

        let user_ids = rows
            .iter()
            .map(|(_, user_id, _, _)| *user_id)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let summaries_by_user_id = User::find_many(&user_ids, pool)?
            .into_iter()
            .map(|user| (user.id, user))
            .collect::<HashMap<_, _>>();

        let profile_asset_ids = summaries_by_user_id
            .values()
            .filter_map(|user| user.profile_picture_asset_id)
            .collect::<Vec<_>>();
        let profile_urls = Asset::find_public_urls_by_ids(&profile_asset_ids, pool)?;

        let mut mentions_by_trace_id = HashMap::<Uuid, Vec<TraceMentionUser>>::new();
        for (trace_id, user_id, allows_reshare, _) in rows {
            if let Some(user) = summaries_by_user_id.get(&user_id) {
                mentions_by_trace_id
                    .entry(trace_id)
                    .or_default()
                    .push(TraceMentionUser {
                        user_id,
                        handle: user.handle.clone(),
                        display_name: user.display_name(),
                        profile_picture_display_url: user
                            .profile_picture_asset_id
                            .and_then(|id| profile_urls.get(&id).cloned())
                            .or_else(|| user.profile_picture_url.clone()),
                        allows_reshare,
                    });
            }
        }
        Ok(mentions_by_trace_id)
    }

    pub fn mark_notified(
        trace_id: Uuid,
        mentioned_user_ids: &[Uuid],
        pool: &DbPool,
    ) -> Result<(), PpdcError> {
        if mentioned_user_ids.is_empty() {
            return Ok(());
        }
        let mut conn = pool.get()?;
        Ok(Self::mark_notified_with_conn(
            trace_id,
            mentioned_user_ids,
            &mut conn,
        )?)
    }

    fn mark_notified_with_conn(
        trace_id: Uuid,
        mentioned_user_ids: &[Uuid],
        conn: &mut PgConnection,
    ) -> QueryResult<()> {
        if mentioned_user_ids.is_empty() {
            return Ok(());
        }
        diesel::update(
            trace_mentions::table
                .filter(trace_mentions::trace_id.eq(trace_id))
                .filter(trace_mentions::mentioned_user_id.eq_any(mentioned_user_ids))
                .filter(trace_mentions::removed_at.is_null())
                .filter(trace_mentions::notified_at.is_null()),
        )
        .set((
            trace_mentions::notified_at.eq(diesel::dsl::now.nullable()),
            trace_mentions::updated_at.eq(diesel::dsl::now),
        ))
        .execute(conn)?;
        Ok(())
    }
}

fn invalid_mention_target(user_id: Uuid) -> PpdcError {
    PpdcError::new(
        422,
        ErrorType::ApiError,
        "Mentioned user is not eligible".to_string(),
    )
    .with_details(serde_json::json!({
        "code": "invalid_trace_mention_target",
        "user_id": user_id,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entities_v2::trace::{Trace, TraceStatus};
    use diesel::{connection::SimpleConnection, r2d2::ConnectionManager};
    use diesel_migrations::{embed_migrations, EmbeddedMigrations, MigrationHarness};

    #[test]
    #[ignore = "requires a disposable PostgreSQL reshare_notification_test database"]
    fn reshare_grant_is_claimed_only_when_effective() {
        let url = std::env::var("RESHARE_NOTIFICATION_TEST_DATABASE_URL").unwrap();
        assert_eq!(
            url::Url::parse(&url).unwrap().path(),
            "/reshare_notification_test"
        );
        let pool = DbPool::builder()
            .max_size(4)
            .build(ConnectionManager::new(url))
            .unwrap();
        const MIGRATIONS: EmbeddedMigrations = embed_migrations!();
        pool.get()
            .unwrap()
            .run_pending_migrations(MIGRATIONS)
            .unwrap();
        let (author, reader, journal, trace) = (
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
        );
        pool.get().unwrap().batch_execute(&format!(r#"
            INSERT INTO users(id,email,first_name,last_name,handle,password,is_platform_user)
            SELECT id,id||'@test.invalid','Synthetic','Reader',id::text,'unused',TRUE
            FROM unnest(ARRAY['{author}'::uuid,'{reader}'::uuid]) ids(id);
            INSERT INTO relationships(requester_user_id,target_user_id,relationship_type,status,accepted_at)
            VALUES('{reader}','{author}','FOLLOW','ACCEPTED',NOW());
            INSERT INTO journals(id,user_id,title,subtitle,content,journal_type,status)
            VALUES('{journal}','{author}','Synthetic','','','USER_JOURNAL','ACTIVE');
            INSERT INTO traces(id,user_id,journal_id,title,subtitle,content,trace_type,status)
            VALUES('{trace}','{author}','{journal}','Synthetic','','Synthetic','USER_TRACE','DRAFT');
        "#)).unwrap();
        let permission = |allows_reshare| {
            [TraceMentionInput {
                user_id: reader,
                allows_reshare,
            }]
        };
        let edit = |trace: Trace, allows_reshare| {
            let version = trace.version_integer;
            trace.update_with_mention_inputs_and_expected_version(
                version,
                &permission(allows_reshare),
                &pool,
            )
        };
        let unnotified =
            || TraceMention::find_unnotified_active_user_ids_for_trace(trace, &pool).unwrap();
        let draft = edit(Trace::find_full_trace(trace, &pool).unwrap(), true).unwrap();
        assert!(!draft.user_can_publish(reader, &pool).unwrap());
        assert_eq!(unnotified(), vec![reader]);

        let finalized = draft.set_status(TraceStatus::Finalized, &pool).unwrap();
        assert!(finalized.user_can_publish(reader, &pool).unwrap());
        assert!(
            unnotified().is_empty(),
            "the permission notice replaces the mention notice"
        );
        assert!(TraceMention::record_new_reshare_recipients(
            trace,
            &[reader],
            &mut pool.get().unwrap()
        )
        .unwrap()
        .is_empty());

        let revoked = edit(finalized.clone(), false).unwrap();
        assert!(!revoked.user_can_publish(reader, &pool).unwrap());
        assert_eq!(edit(finalized, true).err().unwrap().status_code, 409);
        assert!(edit(revoked, true)
            .unwrap()
            .user_can_publish(reader, &pool)
            .unwrap());
    }
}
