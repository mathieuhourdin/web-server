use axum::{
    extract::{Extension, Query},
    http::header,
    response::IntoResponse,
    Json,
};

use crate::{
    db::DbPool,
    entities_v2::{
        error::{ErrorType, PpdcError},
        session::Session,
    },
};

use super::{activity as analytics, persist, projection as layout};
pub use analytics::ActivityQuery;
pub use layout::ProjectionQuery;

pub async fn get(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
) -> Result<impl IntoResponse, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let response = tokio::task::spawn_blocking(move || {
        let mut conn = pool.get()?;
        persist::get_or_initialize(&mut conn, user_id)
    })
    .await
    .map_err(|_| unavailable())??;
    Ok((
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(response),
    ))
}

pub async fn projection(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Query(query): Query<ProjectionQuery>,
) -> Result<impl IntoResponse, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let response = tokio::task::spawn_blocking(move || {
        let mut conn = pool.get()?;
        layout::read(&mut conn, user_id, query)
    })
    .await
    .map_err(|_| unavailable())??;
    Ok((
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(response),
    ))
}

pub async fn activity(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Query(query): Query<ActivityQuery>,
) -> Result<impl IntoResponse, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let response = tokio::task::spawn_blocking(move || {
        let mut conn = pool.get()?;
        analytics::read(&mut conn, user_id, query)
    })
    .await
    .map_err(|_| unavailable())??;
    Ok((
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(response),
    ))
}

fn unavailable() -> PpdcError {
    PpdcError::new(
        500,
        ErrorType::InternalError,
        "Writing atlas lookup failed".into(),
    )
}
