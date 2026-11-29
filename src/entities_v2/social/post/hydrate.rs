use chrono::NaiveDateTime;
use diesel::dsl::not;
use diesel::prelude::*;
use uuid::Uuid;

use crate::db::DbPool;
use crate::entities_v2::error::{ErrorType, PpdcError};
use crate::entities_v2::post_grant::PostGrant;
use crate::entities_v2::source_projection::{
    apply_source_projection_to_post, collect_post_source_refs, load_source_projection_map,
};
use crate::schema::{journals, posts, traces, user_post_states};

use super::model::{FeedPostResponse, Post, PostInteractionType, PostStatus, PostType};

type PostTuple = (
    Uuid,
    Uuid,
    Option<Uuid>,
    Option<Uuid>,
    Option<Uuid>,
    String,
    String,
    Option<NaiveDateTime>,
    String,
    NaiveDateTime,
    NaiveDateTime,
    String,
    Vec<Uuid>,
);

type DigestVisiblePostTuple = (
    Uuid,
    Uuid,
    Option<Uuid>,
    Option<Uuid>,
    Option<Uuid>,
    String,
    String,
    Option<NaiveDateTime>,
    String,
    NaiveDateTime,
    NaiveDateTime,
    String,
    Vec<Uuid>,
    Uuid,
);

type FeedPostTuple = (
    Uuid,
    Uuid,
    Option<Uuid>,
    Option<Uuid>,
    Option<Uuid>,
    String,
    String,
    Option<NaiveDateTime>,
    String,
    NaiveDateTime,
    NaiveDateTime,
    String,
    Vec<Uuid>,
    Option<Uuid>,
    Option<String>,
);

#[derive(Debug, Clone)]
pub struct DigestVisiblePost {
    pub post: Post,
    pub journal_id: Uuid,
    pub content: String,
}

fn tuple_to_post(row: PostTuple) -> Post {
    let (
        id,
        user_id,
        source_trace_id,
        source_document_id,
        source_album_id,
        interaction_type_raw,
        post_type_raw,
        publishing_date,
        status_raw,
        created_at,
        updated_at,
        notification_mode_raw,
        notification_user_ids,
    ) = row;

    Post {
        id,
        resource_id: id,
        last_distribution_event_id: None,
        last_distribution_at: None,
        language_code: None,
        source_trace_id,
        source_document_id,
        source_album_id,
        interaction_type: PostInteractionType::from_db(&interaction_type_raw),
        post_type: PostType::from_db(&post_type_raw),
        user_id,
        publishing_date,
        status: PostStatus::from_db(&status_raw),
        created_at,
        updated_at,
        notification_mode: super::notifications::PostNotificationMode::from_db(
            &notification_mode_raw,
        ),
        notification_user_ids,
    }
}

fn select_post_columns() -> (
    posts::id,
    posts::user_id,
    posts::source_trace_id,
    posts::source_document_id,
    posts::source_album_id,
    posts::interaction_type,
    posts::post_type,
    posts::publishing_date,
    posts::status,
    posts::created_at,
    posts::updated_at,
    posts::notification_mode,
    posts::notification_user_ids,
) {
    (
        posts::id,
        posts::user_id,
        posts::source_trace_id,
        posts::source_document_id,
        posts::source_album_id,
        posts::interaction_type,
        posts::post_type,
        posts::publishing_date,
        posts::status,
        posts::created_at,
        posts::updated_at,
        posts::notification_mode,
        posts::notification_user_ids,
    )
}

fn tuple_to_digest_visible_post(row: DigestVisiblePostTuple) -> DigestVisiblePost {
    let (
        id,
        user_id,
        source_trace_id,
        source_document_id,
        source_album_id,
        interaction_type_raw,
        post_type_raw,
        publishing_date,
        status_raw,
        created_at,
        updated_at,
        notification_mode_raw,
        notification_user_ids,
        journal_id,
    ) = row;

    DigestVisiblePost {
        post: Post {
            id,
            resource_id: id,
            last_distribution_event_id: None,
            last_distribution_at: None,
            language_code: None,
            source_trace_id,
            source_document_id,
            source_album_id,
            interaction_type: PostInteractionType::from_db(&interaction_type_raw),
            post_type: PostType::from_db(&post_type_raw),
            user_id,
            publishing_date,
            status: PostStatus::from_db(&status_raw),
            created_at,
            updated_at,
            notification_mode: super::notifications::PostNotificationMode::from_db(
                &notification_mode_raw,
            ),
            notification_user_ids,
        },
        journal_id,
        content: String::new(),
    }
}

fn tuple_to_feed_post_response(row: FeedPostTuple) -> FeedPostResponse {
    let (
        id,
        user_id,
        source_trace_id,
        source_document_id,
        source_album_id,
        interaction_type_raw,
        post_type_raw,
        publishing_date,
        status_raw,
        created_at,
        updated_at,
        notification_mode_raw,
        notification_user_ids,
        journal_id,
        journal_title,
    ) = row;

    FeedPostResponse {
        post: Post {
            id,
            resource_id: id,
            last_distribution_event_id: None,
            last_distribution_at: None,
            language_code: None,
            source_trace_id,
            source_document_id,
            source_album_id,
            interaction_type: PostInteractionType::from_db(&interaction_type_raw),
            post_type: PostType::from_db(&post_type_raw),
            user_id,
            publishing_date,
            status: PostStatus::from_db(&status_raw),
            created_at,
            updated_at,
            notification_mode: super::notifications::PostNotificationMode::from_db(
                &notification_mode_raw,
            ),
            notification_user_ids,
        },
        journal_id,
        journal_title,
    }
}

fn hydrate_source_projection_for_posts(
    posts: Vec<Post>,
    pool: &DbPool,
) -> Result<Vec<Post>, PpdcError> {
    if posts.is_empty() {
        return Ok(posts);
    }

    let mut conn = pool.get()?;
    let source_refs = collect_post_source_refs(&posts);
    let projections = load_source_projection_map(&source_refs, &mut conn)?;
    let distribution_meta = super::distribution_event::metadata(
        &posts.iter().map(|p| p.id).collect::<Vec<_>>(),
        &mut conn,
    )?;

    Ok(posts
        .into_iter()
        .map(|mut post| {
            apply_source_projection_to_post(&mut post, &projections);
            if let Some(meta) = distribution_meta.get(&post.id) {
                meta.apply(&mut post);
            }
            post
        })
        .collect())
}

fn hydrate_source_projection_for_post(post: Post, pool: &DbPool) -> Result<Post, PpdcError> {
    let mut posts = hydrate_source_projection_for_posts(vec![post], pool)?;
    Ok(posts.remove(0))
}

fn hydrate_source_projection_for_feed_posts(
    items: Vec<FeedPostResponse>,
    pool: &DbPool,
) -> Result<Vec<FeedPostResponse>, PpdcError> {
    if items.is_empty() {
        return Ok(items);
    }

    let mut conn = pool.get()?;
    let posts = items
        .iter()
        .map(|item| item.post.clone())
        .collect::<Vec<_>>();
    let source_refs = collect_post_source_refs(&posts);
    let projections = load_source_projection_map(&source_refs, &mut conn)?;
    let distribution_meta = super::distribution_event::metadata(
        &posts.iter().map(|p| p.id).collect::<Vec<_>>(),
        &mut conn,
    )?;

    Ok(items
        .into_iter()
        .map(|mut item| {
            apply_source_projection_to_post(&mut item.post, &projections);
            if let Some(meta) = distribution_meta.get(&item.post.id) {
                meta.apply(&mut item.post);
            }
            item
        })
        .collect())
}

fn hydrate_source_projection_for_digest_visible_posts(
    items: Vec<DigestVisiblePost>,
    pool: &DbPool,
) -> Result<Vec<DigestVisiblePost>, PpdcError> {
    if items.is_empty() {
        return Ok(items);
    }

    let mut conn = pool.get()?;
    let posts = items
        .iter()
        .map(|item| item.post.clone())
        .collect::<Vec<_>>();
    let source_refs = collect_post_source_refs(&posts);
    let projections = load_source_projection_map(&source_refs, &mut conn)?;
    let distribution_meta = super::distribution_event::metadata(
        &posts.iter().map(|p| p.id).collect::<Vec<_>>(),
        &mut conn,
    )?;

    Ok(items
        .into_iter()
        .map(|mut item| {
            if let Some(source_ref) = item.post.source_ref() {
                if let Some(projection) = projections.get(&source_ref) {
                    item.content = projection.content.clone();
                }
            }
            apply_source_projection_to_post(&mut item.post, &projections);
            if let Some(meta) = distribution_meta.get(&item.post.id) {
                meta.apply(&mut item.post);
            }
            item
        })
        .collect())
}

impl Post {
    pub fn find_feed_paginated(
        viewer_user_id: Uuid,
        offset: i64,
        limit: i64,
        pool: &DbPool,
    ) -> Result<(Vec<FeedPostResponse>, i64), PpdcError> {
        let mut conn = pool.get()?;
        let visible_post_ids = PostGrant::find_shared_post_ids_for_user(viewer_user_id, pool)?;

        let mut query = posts::table
            .filter(posts::publication_channel_id.is_null())
            .left_join(traces::table.on(posts::source_trace_id.eq(traces::id.nullable())))
            .left_join(journals::table.on(traces::journal_id.eq(journals::id.nullable())))
            .filter(posts::status.eq(PostStatus::Published.to_db()))
            .filter(posts::user_id.ne(viewer_user_id))
            .filter(diesel::dsl::sql::<diesel::sql_types::Bool>(
                "traces.trace_type IS DISTINCT FROM 'TRACE_COMPLEMENT'",
            ))
            .into_boxed();

        if visible_post_ids.is_empty() {
            return Ok((vec![], 0));
        }
        query = query.filter(posts::id.eq_any(visible_post_ids));

        let rows = query
            .select((
                posts::id,
                posts::user_id,
                posts::source_trace_id,
                posts::source_document_id,
                posts::source_album_id,
                posts::interaction_type,
                posts::post_type,
                posts::publishing_date,
                posts::status,
                posts::created_at,
                posts::updated_at,
                posts::notification_mode,
                posts::notification_user_ids,
                traces::journal_id.nullable(),
                journals::title.nullable(),
            ))
            .order(posts::last_distribution_at.desc().nulls_last())
            .then_order_by(posts::created_at.desc())
            .load::<FeedPostTuple>(&mut conn)?;

        let posts = rows
            .into_iter()
            .map(tuple_to_feed_post_response)
            .collect::<Vec<_>>();
        let posts = hydrate_source_projection_for_feed_posts(posts, pool)?;

        let total = posts.len() as i64;
        let items = posts
            .into_iter()
            .skip(offset as usize)
            .take(limit as usize)
            .collect::<Vec<_>>();

        Ok((items, total))
    }

    pub fn find(id: Uuid, pool: &DbPool) -> Result<Post, PpdcError> {
        let mut conn = pool.get()?;
        let row = posts::table
            .filter(posts::publication_channel_id.is_null())
            .filter(posts::id.eq(id))
            .select(select_post_columns())
            .first::<PostTuple>(&mut conn)
            .optional()?;
        let post = row.map(tuple_to_post).ok_or_else(|| {
            PpdcError::new(404, ErrorType::ApiError, "Post not found".to_string())
        })?;
        hydrate_source_projection_for_post(post, pool)
    }

    pub fn find_full(id: Uuid, pool: &DbPool) -> Result<Post, PpdcError> {
        Post::find(id, pool)
    }

    pub fn find_for_journal_paginated(
        viewer_user_id: Uuid,
        journal_id: Uuid,
        offset: i64,
        limit: i64,
        pool: &DbPool,
    ) -> Result<(Vec<Post>, i64), PpdcError> {
        let mut conn = pool.get()?;
        let visible_post_ids = PostGrant::find_shared_post_ids_for_user(viewer_user_id, pool)?;

        let mut count_query = posts::table
            .filter(posts::publication_channel_id.is_null())
            .inner_join(traces::table.on(posts::source_trace_id.eq(traces::id.nullable())))
            .filter(traces::journal_id.eq(journal_id))
            .filter(posts::status.eq(PostStatus::Published.to_db()))
            .into_boxed();

        if visible_post_ids.is_empty() {
            count_query = count_query.filter(posts::user_id.eq(viewer_user_id));
        } else {
            count_query = count_query.filter(
                posts::user_id
                    .eq(viewer_user_id)
                    .or(posts::id.eq_any(visible_post_ids.clone())),
            );
        }

        let total = count_query.count().get_result::<i64>(&mut conn)?;

        let mut query = posts::table
            .filter(posts::publication_channel_id.is_null())
            .inner_join(traces::table.on(posts::source_trace_id.eq(traces::id.nullable())))
            .filter(traces::journal_id.eq(journal_id))
            .filter(posts::status.eq(PostStatus::Published.to_db()))
            .into_boxed();

        if visible_post_ids.is_empty() {
            query = query.filter(posts::user_id.eq(viewer_user_id));
        } else {
            query = query.filter(
                posts::user_id
                    .eq(viewer_user_id)
                    .or(posts::id.eq_any(visible_post_ids)),
            );
        }

        let rows = query
            .select(select_post_columns())
            .order(posts::last_distribution_at.desc().nulls_last())
            .then_order_by(posts::created_at.desc())
            .offset(offset)
            .limit(limit)
            .load::<PostTuple>(&mut conn)?;

        let posts = rows.into_iter().map(tuple_to_post).collect::<Vec<_>>();
        let posts = hydrate_source_projection_for_posts(posts, pool)?;
        Ok((posts, total))
    }

    pub fn find_public_default_for_journal_paginated(
        journal_id: Uuid,
        offset: i64,
        limit: i64,
        pool: &DbPool,
    ) -> Result<(Vec<Post>, i64), PpdcError> {
        let mut conn = pool.get()?;

        let total = posts::table
            .filter(posts::publication_channel_id.is_null())
            .inner_join(traces::table.on(posts::source_trace_id.eq(traces::id.nullable())))
            .filter(posts::user_id.eq(traces::user_id))
            .filter(traces::journal_id.eq(journal_id))
            .filter(posts::status.eq(PostStatus::Published.to_db()))
            .filter(traces::is_encrypted.eq(false))
            .filter(traces::trace_type.eq(crate::entities_v2::trace::TraceType::UserTrace.to_db()))
            .filter(traces::sharing_sensitivity.eq("NORMAL"))
            .filter(traces::status.eq(crate::entities_v2::trace::TraceStatus::Finalized.to_db()))
            .count()
            .get_result::<i64>(&mut conn)?;

        let rows = posts::table
            .filter(posts::publication_channel_id.is_null())
            .inner_join(traces::table.on(posts::source_trace_id.eq(traces::id.nullable())))
            .filter(posts::user_id.eq(traces::user_id))
            .filter(traces::journal_id.eq(journal_id))
            .filter(posts::status.eq(PostStatus::Published.to_db()))
            .filter(traces::is_encrypted.eq(false))
            .filter(traces::trace_type.eq(crate::entities_v2::trace::TraceType::UserTrace.to_db()))
            .filter(traces::sharing_sensitivity.eq("NORMAL"))
            .filter(traces::status.eq(crate::entities_v2::trace::TraceStatus::Finalized.to_db()))
            .select(select_post_columns())
            .order(posts::last_distribution_at.desc().nulls_last())
            .then_order_by(posts::created_at.desc())
            .offset(offset)
            .limit(limit)
            .load::<PostTuple>(&mut conn)?;

        let posts = rows.into_iter().map(tuple_to_post).collect::<Vec<_>>();
        let posts = hydrate_source_projection_for_posts(posts, pool)?;
        Ok((posts, total))
    }

    pub fn public_default_post_uses_image_asset_in_journal(
        journal_id: Uuid,
        asset_id: Uuid,
        pool: &DbPool,
    ) -> Result<bool, PpdcError> {
        let mut conn = pool.get()?;

        let matching_post_id = posts::table
            .filter(posts::publication_channel_id.is_null())
            .inner_join(traces::table.on(posts::source_trace_id.eq(traces::id.nullable())))
            .filter(posts::user_id.eq(traces::user_id))
            .filter(traces::journal_id.eq(journal_id))
            .filter(posts::status.eq(PostStatus::Published.to_db()))
            .filter(traces::is_encrypted.eq(false))
            .filter(traces::trace_type.eq(crate::entities_v2::trace::TraceType::UserTrace.to_db()))
            .filter(traces::sharing_sensitivity.eq("NORMAL"))
            .filter(traces::status.eq(crate::entities_v2::trace::TraceStatus::Finalized.to_db()))
            .filter(traces::content_image_asset_id.eq(Some(asset_id)))
            .select(posts::id)
            .first::<Uuid>(&mut conn)
            .optional()?;

        Ok(matching_post_id.is_some())
    }

    pub fn find_visible_shared_published_for_user_in_period(
        viewer_user_id: Uuid,
        period_start: NaiveDateTime,
        period_end: NaiveDateTime,
        pool: &DbPool,
    ) -> Result<Vec<DigestVisiblePost>, PpdcError> {
        let visible_post_ids = PostGrant::find_shared_post_ids_for_user(viewer_user_id, pool)?;
        let mut conn = pool.get()?;

        let rows = posts::table
            .filter(posts::publication_channel_id.is_null())
            .inner_join(traces::table.on(posts::source_trace_id.eq(traces::id.nullable())))
            .inner_join(journals::table.on(traces::journal_id.eq(journals::id.nullable())))
            .filter(posts::status.eq(PostStatus::Published.to_db()))
            .filter(posts::id.eq_any(visible_post_ids))
            .filter(posts::publishing_date.is_not_null())
            .filter(posts::last_distribution_at.ge(Some(period_start)))
            .filter(posts::last_distribution_at.lt(Some(period_end)))
            .filter(posts::user_id.ne(viewer_user_id))
            .filter(journals::is_encrypted.eq(false))
            .select((
                posts::id,
                posts::user_id,
                posts::source_trace_id,
                posts::source_document_id,
                posts::source_album_id,
                posts::interaction_type,
                posts::post_type,
                posts::publishing_date,
                posts::status,
                posts::created_at,
                posts::updated_at,
                posts::notification_mode,
                posts::notification_user_ids,
                journals::id,
            ))
            .order(posts::last_distribution_at.desc().nulls_last())
            .then_order_by(posts::created_at.desc())
            .load::<DigestVisiblePostTuple>(&mut conn)?;

        drop(conn);
        let visible_posts = rows.into_iter().map(tuple_to_digest_visible_post).collect();

        hydrate_source_projection_for_digest_visible_posts(visible_posts, pool)
    }

    pub fn find_author_post_for_trace(
        trace_id: Uuid,
        pool: &DbPool,
    ) -> Result<Option<Post>, PpdcError> {
        // Author-originated events are anchored to the author's own publication.
        let author_id = traces::table
            .find(trace_id)
            .select(traces::user_id)
            .first::<Uuid>(&mut pool.get()?)?;
        Self::find_for_trace_and_publisher(trace_id, author_id, pool)
    }

    pub fn find_for_trace_and_publisher(
        trace_id: Uuid,
        publisher_id: Uuid,
        pool: &DbPool,
    ) -> Result<Option<Post>, PpdcError> {
        let mut conn = pool.get()?;
        let row = posts::table
            .filter(posts::publication_channel_id.is_null())
            .filter(posts::source_trace_id.eq(Some(trace_id)))
            .filter(posts::user_id.eq(publisher_id))
            .select(select_post_columns())
            .first::<PostTuple>(&mut conn)
            .optional()?;

        match row.map(tuple_to_post) {
            Some(post) => Ok(Some(hydrate_source_projection_for_post(post, pool)?)),
            None => Ok(None),
        }
    }

    /// Canonical read context: readable author publication first, then newest
    /// readable secondary publication. Never use this helper for mutations.
    pub fn find_readable_for_trace(
        trace_id: Uuid,
        viewer_id: Uuid,
        pool: &DbPool,
    ) -> Result<Option<Post>, PpdcError> {
        let mut conn = pool.get()?;
        let row = posts::table
            .filter(posts::publication_channel_id.is_null())
            .inner_join(traces::table.on(posts::source_trace_id.eq(traces::id.nullable())))
            .filter(posts::source_trace_id.eq(Some(trace_id)))
            .filter(posts::status.eq(PostStatus::Published.to_db()))
            .filter(diesel::dsl::sql::<diesel::sql_types::Bool>(&format!(
                "trace_publication_readable(posts.id, '{}')",
                viewer_id
            )))
            .order(
                diesel::dsl::sql::<diesel::sql_types::Bool>("posts.user_id = traces.user_id")
                    .desc(),
            )
            .then_order_by(
                diesel::dsl::sql::<diesel::sql_types::Timestamp>(
                    "COALESCE(posts.publishing_date, posts.created_at)",
                )
                .desc(),
            )
            .then_order_by(posts::created_at.desc())
            .then_order_by(posts::id.desc())
            .select(select_post_columns())
            .first::<PostTuple>(&mut conn)
            .optional()?;
        drop(conn);
        row.map(|row| hydrate_source_projection_for_post(tuple_to_post(row), pool))
            .transpose()
    }

    pub fn find_for_document(document_id: Uuid, pool: &DbPool) -> Result<Option<Post>, PpdcError> {
        let mut conn = pool.get()?;
        let row = posts::table
            .filter(posts::publication_channel_id.is_null())
            .filter(posts::source_document_id.eq(Some(document_id)))
            .select(select_post_columns())
            .first::<PostTuple>(&mut conn)
            .optional()?;

        match row.map(tuple_to_post) {
            Some(post) => Ok(Some(hydrate_source_projection_for_post(post, pool)?)),
            None => Ok(None),
        }
    }

    pub fn find_for_album(album_id: Uuid, pool: &DbPool) -> Result<Option<Post>, PpdcError> {
        let mut conn = pool.get()?;
        let row = posts::table
            .filter(posts::publication_channel_id.is_null())
            .filter(posts::source_album_id.eq(Some(album_id)))
            .select(select_post_columns())
            .first::<PostTuple>(&mut conn)
            .optional()?;

        match row.map(tuple_to_post) {
            Some(post) => Ok(Some(hydrate_source_projection_for_post(post, pool)?)),
            None => Ok(None),
        }
    }

    pub fn find_for_user(
        viewer_user_id: Uuid,
        user_id: Uuid,
        offset: i64,
        limit: i64,
        pool: &DbPool,
    ) -> Result<Vec<Post>, PpdcError> {
        let (items, _) = Self::find_for_user_filtered_paginated(
            viewer_user_id,
            user_id,
            vec![],
            vec![],
            offset,
            limit,
            pool,
        )?;
        Ok(items)
    }

    pub fn find_for_user_filtered(
        viewer_user_id: Uuid,
        user_id: Uuid,
        interaction_types: Vec<PostInteractionType>,
        post_types: Vec<PostType>,
        offset: i64,
        limit: i64,
        pool: &DbPool,
    ) -> Result<Vec<Post>, PpdcError> {
        let (items, _) = Self::find_for_user_filtered_paginated(
            viewer_user_id,
            user_id,
            interaction_types,
            post_types,
            offset,
            limit,
            pool,
        )?;
        Ok(items)
    }

    pub fn find_for_user_filtered_paginated(
        viewer_user_id: Uuid,
        user_id: Uuid,
        interaction_types: Vec<PostInteractionType>,
        post_types: Vec<PostType>,
        offset: i64,
        limit: i64,
        pool: &DbPool,
    ) -> Result<(Vec<Post>, i64), PpdcError> {
        let mut conn = pool.get()?;
        let visible_post_ids = if viewer_user_id == user_id {
            vec![]
        } else {
            PostGrant::find_shared_post_ids_for_user(viewer_user_id, pool)?
        };
        let mut count_query = posts::table
            .filter(posts::publication_channel_id.is_null())
            .left_join(traces::table.on(posts::source_trace_id.eq(traces::id.nullable())))
            .filter(posts::user_id.eq(user_id))
            .filter(diesel::dsl::sql::<diesel::sql_types::Bool>(
                "traces.trace_type IS DISTINCT FROM 'TRACE_COMPLEMENT'",
            ))
            .into_boxed();
        let interaction_type_values = interaction_types
            .iter()
            .map(|value| value.to_db())
            .collect::<Vec<_>>();
        let post_type_values = post_types
            .iter()
            .map(|value| value.to_db())
            .collect::<Vec<_>>();

        if !interaction_type_values.is_empty() {
            count_query =
                count_query.filter(posts::interaction_type.eq_any(interaction_type_values.clone()));
        }
        if !post_type_values.is_empty() {
            count_query = count_query.filter(posts::post_type.eq_any(post_type_values.clone()));
        }
        count_query = count_query.filter(posts::status.eq(PostStatus::Published.to_db()));
        if viewer_user_id != user_id {
            if visible_post_ids.is_empty() {
                return Ok((vec![], 0));
            }
            count_query = count_query.filter(posts::id.eq_any(visible_post_ids.clone()));
        }

        let total = count_query.count().get_result::<i64>(&mut conn)?;

        let mut query = posts::table
            .filter(posts::publication_channel_id.is_null())
            .left_join(traces::table.on(posts::source_trace_id.eq(traces::id.nullable())))
            .filter(posts::user_id.eq(user_id))
            .filter(diesel::dsl::sql::<diesel::sql_types::Bool>(
                "traces.trace_type IS DISTINCT FROM 'TRACE_COMPLEMENT'",
            ))
            .into_boxed();

        if !interaction_type_values.is_empty() {
            query = query.filter(posts::interaction_type.eq_any(interaction_type_values));
        }
        if !post_type_values.is_empty() {
            query = query.filter(posts::post_type.eq_any(post_type_values));
        }
        query = query.filter(posts::status.eq(PostStatus::Published.to_db()));
        if viewer_user_id != user_id {
            query = query.filter(posts::id.eq_any(visible_post_ids));
        }

        let rows = query
            .select(select_post_columns())
            .order(posts::last_distribution_at.desc().nulls_last())
            .then_order_by(posts::created_at.desc())
            .offset(offset)
            .limit(limit)
            .load::<PostTuple>(&mut conn)?;
        let posts = rows.into_iter().map(tuple_to_post).collect::<Vec<_>>();
        let posts = hydrate_source_projection_for_posts(posts, pool)?;
        Ok((posts, total))
    }

    pub fn find_filtered(
        viewer_user_id: Uuid,
        interaction_types: Vec<PostInteractionType>,
        post_types: Vec<PostType>,
        legacy_resource_type: Option<String>,
        _is_external: Option<bool>,
        user_id: Option<Uuid>,
        journal_id: Option<Uuid>,
        status: Option<PostStatus>,
        seen: Option<bool>,
        limit: i64,
        pool: &DbPool,
    ) -> Result<Vec<Post>, PpdcError> {
        let (items, _) = Self::find_filtered_paginated(
            viewer_user_id,
            interaction_types,
            post_types,
            legacy_resource_type,
            _is_external,
            user_id,
            journal_id,
            status,
            seen,
            0,
            limit,
            pool,
        )?;
        Ok(items)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn find_filtered_paginated(
        viewer_user_id: Uuid,
        interaction_types: Vec<PostInteractionType>,
        post_types: Vec<PostType>,
        legacy_resource_type: Option<String>,
        _is_external: Option<bool>,
        user_id: Option<Uuid>,
        journal_id: Option<Uuid>,
        status: Option<PostStatus>,
        seen: Option<bool>,
        offset: i64,
        limit: i64,
        pool: &DbPool,
    ) -> Result<(Vec<Post>, i64), PpdcError> {
        let mapped_post_type = legacy_resource_type.as_deref().and_then(|value| {
            if value == "all" {
                None
            } else {
                Some(PostType::from_code(value))
            }
        });

        let mut conn = pool.get()?;
        let visible_post_ids = PostGrant::find_shared_post_ids_for_user(viewer_user_id, pool)?;
        let seen_post_ids = if seen.is_some() {
            user_post_states::table
                .filter(user_post_states::user_id.eq(viewer_user_id))
                .select(user_post_states::post_id)
                .load::<Uuid>(&mut conn)?
        } else {
            vec![]
        };

        let mut count_query = posts::table
            .filter(posts::publication_channel_id.is_null())
            .left_join(traces::table.on(posts::source_trace_id.eq(traces::id.nullable())))
            .filter(diesel::dsl::sql::<diesel::sql_types::Bool>(
                "traces.trace_type IS DISTINCT FROM 'TRACE_COMPLEMENT'",
            ))
            .into_boxed();
        let effective_post_types = if post_types.is_empty() {
            mapped_post_type.into_iter().collect::<Vec<_>>()
        } else {
            post_types
        };
        let interaction_type_values = interaction_types
            .iter()
            .map(|value| value.to_db())
            .collect::<Vec<_>>();
        let post_type_values = effective_post_types
            .iter()
            .map(|value| value.to_db())
            .collect::<Vec<_>>();
        if !interaction_type_values.is_empty() {
            count_query =
                count_query.filter(posts::interaction_type.eq_any(interaction_type_values.clone()));
        }
        if !post_type_values.is_empty() {
            count_query = count_query.filter(posts::post_type.eq_any(post_type_values.clone()));
        }
        if let Some(user_id) = user_id {
            count_query = count_query.filter(posts::user_id.eq(user_id));
        }
        if let Some(journal_id) = journal_id {
            count_query = count_query.filter(traces::journal_id.eq(journal_id));
        }
        if let Some(status) = status {
            count_query = count_query.filter(posts::status.eq(status.to_db()));
        }
        if let Some(seen) = seen {
            if seen {
                if seen_post_ids.is_empty() {
                    count_query = count_query.filter(posts::user_id.eq(viewer_user_id));
                } else {
                    count_query = count_query.filter(
                        posts::user_id
                            .eq(viewer_user_id)
                            .or(posts::id.eq_any(seen_post_ids.clone())),
                    );
                }
            } else {
                count_query = count_query.filter(posts::user_id.ne(viewer_user_id));
                if !seen_post_ids.is_empty() {
                    count_query = count_query.filter(not(posts::id.eq_any(seen_post_ids.clone())));
                }
            }
        }
        if visible_post_ids.is_empty() {
            count_query = count_query.filter(posts::user_id.eq(viewer_user_id));
        } else {
            count_query = count_query.filter(
                posts::user_id
                    .eq(viewer_user_id)
                    .or(posts::id.eq_any(visible_post_ids.clone())),
            );
        }

        let total = count_query.count().get_result::<i64>(&mut conn)?;

        let mut query = posts::table
            .filter(posts::publication_channel_id.is_null())
            .left_join(traces::table.on(posts::source_trace_id.eq(traces::id.nullable())))
            .filter(diesel::dsl::sql::<diesel::sql_types::Bool>(
                "traces.trace_type IS DISTINCT FROM 'TRACE_COMPLEMENT'",
            ))
            .into_boxed();
        if !interaction_type_values.is_empty() {
            query = query.filter(posts::interaction_type.eq_any(interaction_type_values));
        }
        if !effective_post_types.is_empty() {
            query = query.filter(posts::post_type.eq_any(post_type_values));
        }
        if let Some(user_id) = user_id {
            query = query.filter(posts::user_id.eq(user_id));
        }
        if let Some(journal_id) = journal_id {
            query = query.filter(traces::journal_id.eq(journal_id));
        }
        if let Some(status) = status {
            query = query.filter(posts::status.eq(status.to_db()));
        }
        if let Some(seen) = seen {
            if seen {
                if seen_post_ids.is_empty() {
                    query = query.filter(posts::user_id.eq(viewer_user_id));
                } else {
                    query = query.filter(
                        posts::user_id
                            .eq(viewer_user_id)
                            .or(posts::id.eq_any(seen_post_ids)),
                    );
                }
            } else {
                query = query.filter(posts::user_id.ne(viewer_user_id));
                if !seen_post_ids.is_empty() {
                    query = query.filter(not(posts::id.eq_any(seen_post_ids)));
                }
            }
        }
        if visible_post_ids.is_empty() {
            query = query.filter(posts::user_id.eq(viewer_user_id));
        } else {
            query = query.filter(
                posts::user_id
                    .eq(viewer_user_id)
                    .or(posts::id.eq_any(visible_post_ids)),
            );
        }

        let rows = query
            .select(select_post_columns())
            .order(posts::last_distribution_at.desc().nulls_last())
            .then_order_by(posts::created_at.desc())
            .offset(offset)
            .limit(limit)
            .load::<PostTuple>(&mut conn)?;

        let posts = rows.into_iter().map(tuple_to_post).collect::<Vec<_>>();
        let posts = hydrate_source_projection_for_posts(posts, pool)?;
        Ok((posts, total))
    }

    pub fn find_drafts_for_user_paginated(
        user_id: Uuid,
        offset: i64,
        limit: i64,
        pool: &DbPool,
    ) -> Result<(Vec<Post>, i64), PpdcError> {
        let mut conn = pool.get()?;

        let total = posts::table
            .filter(posts::publication_channel_id.is_null())
            .filter(posts::user_id.eq(user_id))
            .filter(posts::status.eq(PostStatus::Draft.to_db()))
            .count()
            .get_result::<i64>(&mut conn)?;

        let rows = posts::table
            .filter(posts::publication_channel_id.is_null())
            .filter(posts::user_id.eq(user_id))
            .filter(posts::status.eq(PostStatus::Draft.to_db()))
            .select(select_post_columns())
            .order(posts::updated_at.desc())
            .then_order_by(posts::created_at.desc())
            .offset(offset)
            .limit(limit)
            .load::<PostTuple>(&mut conn)?;

        let posts = rows.into_iter().map(tuple_to_post).collect::<Vec<_>>();
        let posts = hydrate_source_projection_for_posts(posts, pool)?;
        Ok((posts, total))
    }
}
