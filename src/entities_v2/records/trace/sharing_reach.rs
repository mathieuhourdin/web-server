//! Reader-facing audience size, computed at read time. Never an access check
//! or a source of exact audience counts for the API.
use crate::{db::DbPool, entities_v2::error::PpdcError};
use diesel::{
    prelude::*,
    sql_types::{BigInt, Uuid as SqlUuid},
};
use serde::Serialize;
use uuid::Uuid;

use super::{Trace, TraceStatus, TraceType};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SharingReach {
    SmallCircle,
    Limited,
}

const MIN_FOLLOWERS: i64 = 20;
const MAX_SMALL_CIRCLE: i64 = 5;

fn classify(followers: i64, readers: i64) -> Option<SharingReach> {
    if followers < MIN_FOLLOWERS || readers == 0 || readers > followers / 3 {
        None
    } else if readers <= MAX_SMALL_CIRCLE {
        Some(SharingReach::SmallCircle)
    } else {
        Some(SharingReach::Limited)
    }
}

#[derive(QueryableByName)]
struct Counts {
    #[diesel(sql_type = BigInt)]
    followers: i64,
    #[diesel(sql_type = BigInt)]
    readers: i64,
}

// Use one statement so grants, mentions, followers and public access are
// evaluated against the same snapshot. Only the author's own social
// publication is classified; a second live publication makes it ambiguous.
const REACH_SQL: &str = r#"
WITH candidate AS MATERIALIZED (
    SELECT t.id AS trace_id, t.user_id AS author_id, p.id AS post_id
    FROM traces t
    JOIN posts p ON p.source_trace_id = t.id AND p.user_id = t.user_id
    WHERE t.id = $1 AND t.trace_type = 'USER_TRACE'
      AND t.status = 'FINALIZED' AND NOT t.is_encrypted AND t.user_id <> $2
      AND p.status = 'PUBLISHED' AND p.publication_channel_id IS NULL
      AND NOT EXISTS (
          SELECT 1 FROM posts other
          LEFT JOIN publication_channels c ON c.id = other.publication_channel_id
          WHERE other.source_trace_id = t.id AND other.id <> p.id
            AND other.status = 'PUBLISHED'
            AND (other.publication_channel_id IS NULL OR c.enabled)
      )
      AND NOT EXISTS (
          SELECT 1 FROM post_grants g
          WHERE g.post_id = p.id AND g.status = 'ACTIVE' AND g.grantee_scope IS NOT NULL
      )
      AND NOT EXISTS (
          SELECT 1 FROM journal_share_links l
          JOIN journals j ON j.id = l.journal_id
          WHERE l.journal_id = t.journal_id AND l.revoked_at IS NULL
            AND l.expires_at > (now() AT TIME ZONE 'UTC')
            AND j.status <> 'ARCHIVED' AND NOT j.is_encrypted
            AND (l.scoped_post_id = p.id
                 OR (l.scoped_post_id IS NULL AND t.sharing_sensitivity = 'NORMAL'))
      )
), population AS MATERIALIZED (
    SELECT c.*, (
        SELECT count(*) FROM relationships r
        WHERE r.target_user_id = c.author_id
          AND r.relationship_type = 'FOLLOW' AND r.status = 'ACCEPTED'
    ) AS followers
    FROM candidate c
)
SELECT p.followers, audience.readers
FROM (SELECT * FROM population WHERE followers >= $3) p
CROSS JOIN LATERAL (
    SELECT count(*) AS readers
    FROM (
        SELECT g.grantee_user_id AS reader_id
        FROM post_grants g
        WHERE g.post_id = p.post_id AND g.status = 'ACTIVE'
          AND g.grantee_user_id <> p.author_id
          AND trace_publication_readable(p.post_id, g.grantee_user_id)
        UNION
        -- Like Trace::user_can_read, active mentions grant direct access unless
        -- either party has blocked the other. UNION counts overlaps once.
        SELECT m.mentioned_user_id
        FROM trace_mentions m
        WHERE m.trace_id = p.trace_id AND m.removed_at IS NULL
          AND m.mentioned_user_id <> p.author_id
          AND NOT EXISTS (
              SELECT 1 FROM user_blocks b
              WHERE (b.blocker_user_id = p.author_id AND b.blocked_user_id = m.mentioned_user_id)
                 OR (b.blocked_user_id = p.author_id AND b.blocker_user_id = m.mentioned_user_id)
          )
    ) readers
    HAVING bool_or(reader_id = $2)
) audience
"#;

/// Called only after the trace detail route authorizes the current reader.
pub(super) fn for_reader(
    trace: &Trace,
    viewer: Uuid,
    pool: &DbPool,
) -> Result<Option<SharingReach>, PpdcError> {
    if trace.user_id == viewer
        || trace.trace_type != TraceType::UserTrace
        || trace.status != TraceStatus::Finalized
        || trace.is_encrypted
    {
        return Ok(None);
    }

    let counts = diesel::sql_query(REACH_SQL)
        .bind::<SqlUuid, _>(trace.id)
        .bind::<SqlUuid, _>(viewer)
        .bind::<BigInt, _>(MIN_FOLLOWERS)
        .get_result::<Counts>(&mut pool.get()?)
        .optional()?;
    Ok(counts.and_then(|c| classify(c.followers, c.readers)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_at_the_thresholds() {
        use SharingReach::*;
        assert_eq!(classify(19, 1), None);
        assert_eq!(classify(20, 0), None);
        assert_eq!(classify(20, 5), Some(SmallCircle));
        assert_eq!(classify(20, 6), Some(Limited));
        assert_eq!(classify(20, 7), None);
        assert_eq!(classify(30, 10), Some(Limited));
        assert_eq!(classify(30, 27), None);
        assert_eq!(serde_json::json!(SmallCircle), "small_circle");
        assert_eq!(serde_json::json!(Limited), "limited");
    }

    #[tokio::test]
    #[ignore = "requires a disposable SHARING_REACH_TEST_DATABASE_URL database"]
    async fn trace_detail_sharing_reach_follows_live_access() {
        use crate::entities_v2::session::Session;
        use axum::extract::{Extension, Path};
        use diesel::{connection::SimpleConnection, r2d2::ConnectionManager};
        use diesel_migrations::{embed_migrations, EmbeddedMigrations, MigrationHarness};
        use serde_json::json;

        let url = std::env::var("SHARING_REACH_TEST_DATABASE_URL").unwrap();
        assert_eq!(url::Url::parse(&url).unwrap().path(), "/sharing_reach_test");
        let pool = DbPool::builder()
            .max_size(4)
            .build(ConnectionManager::new(url))
            .unwrap();
        const MIGRATIONS: EmbeddedMigrations = embed_migrations!();
        pool.get()
            .unwrap()
            .run_pending_migrations(MIGRATIONS)
            .unwrap();
        let (author, journal, trace, post) = (
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
        );
        let sql = |query: &str| pool.get().unwrap().batch_execute(query).unwrap();
        // Derive deterministic fixture IDs for 30 accepted followers and one
        // non-follower. One of the followers is both granted and mentioned.
        sql(&format!(
            r#"
            INSERT INTO users(id,email,first_name,last_name,handle,password,is_platform_user)
            SELECT id,id||'@test.invalid','Synthetic','Reader',id::text,'unused',TRUE
            FROM (SELECT md5('{author}'||n)::uuid AS id FROM generate_series(1,31) n
                  UNION ALL SELECT '{author}'::uuid) ids;
            INSERT INTO relationships(requester_user_id,target_user_id,relationship_type,status,accepted_at)
            SELECT md5('{author}'||n)::uuid,'{author}','FOLLOW','ACCEPTED',NOW() FROM generate_series(1,30) n;
            INSERT INTO journals(id,user_id,title,subtitle,content,journal_type,status)
            VALUES('{journal}','{author}','Synthetic','','','USER_JOURNAL','ACTIVE');
            INSERT INTO traces(id,user_id,journal_id,title,subtitle,content,trace_type,status,finalized_at)
            VALUES('{trace}','{author}','{journal}','Synthetic','','Synthetic','USER_TRACE','FINALIZED',NOW());
            INSERT INTO posts(id,user_id,source_trace_id,title,subtitle,content,interaction_type,post_type,status,notification_mode)
            VALUES('{post}','{author}','{trace}','','','','OUTPUT','IDEA','PUBLISHED','NONE');
            INSERT INTO post_grants(id,post_id,owner_user_id,grantee_user_id,access_level,status)
            SELECT gen_random_uuid(),'{post}','{author}',md5('{author}'||n)::uuid,'READ','ACTIVE' FROM generate_series(1,5) n;
            INSERT INTO trace_mentions(trace_id,mentioned_user_id,allows_reshare)
            VALUES('{trace}',md5('{author}'||1)::uuid,FALSE);
        "#
        ));
        let reader = diesel::select(diesel::dsl::sql::<SqlUuid>(&format!(
            "md5('{author}'||1)::uuid"
        )))
        .get_result::<Uuid>(&mut pool.get().unwrap())
        .unwrap();
        let read = |user| {
            let mut session = Session::anonymous();
            session.user_id = Some(user);
            super::super::routes::get_trace_route(
                Extension(pool.clone()),
                Extension(session),
                Path(trace),
            )
        };
        let detail = read(reader).await.unwrap().0;
        let response = serde_json::to_value(detail).unwrap();
        assert_eq!(response["id"], json!(trace));
        assert_eq!(response["sharing_reach"], json!("small_circle"));
        assert_eq!(read(author).await.unwrap().0.sharing_reach, None);
        sql(&format!(
            "INSERT INTO trace_mentions(trace_id,mentioned_user_id,allows_reshare)
             VALUES('{trace}',md5('{author}'||31)::uuid,FALSE);"
        ));
        assert_eq!(
            read(reader).await.unwrap().0.sharing_reach,
            Some(SharingReach::Limited)
        );
        sql(&format!(
            "INSERT INTO user_blocks(blocker_user_id,blocked_user_id)
             VALUES('{author}',md5('{author}'||31)::uuid);"
        ));
        assert_eq!(
            read(reader).await.unwrap().0.sharing_reach,
            Some(SharingReach::SmallCircle)
        );
        sql(&format!(
            "INSERT INTO journal_share_links(journal_id,owner_user_id,scoped_post_id,token_hash,expires_at)
             VALUES('{journal}','{author}','{post}','synthetic-{trace}',NOW()+interval '1 hour');"
        ));
        assert!(
            serde_json::to_value(read(reader).await.unwrap().0).unwrap()["sharing_reach"].is_null()
        );
        sql(&format!(
            "UPDATE journal_share_links SET revoked_at=NOW() WHERE journal_id='{journal}';
             INSERT INTO post_grants(id,post_id,owner_user_id,grantee_scope,access_level,status)
             VALUES(gen_random_uuid(),'{post}','{author}','ALL_PLATFORM_USERS','READ','ACTIVE');"
        ));
        assert_eq!(read(reader).await.unwrap().0.sharing_reach, None);
    }
}
