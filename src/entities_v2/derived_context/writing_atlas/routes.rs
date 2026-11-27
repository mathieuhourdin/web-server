use axum::{extract::Extension, http::header, response::IntoResponse, Json};
use serde::Deserialize;

use crate::{
    db::DbPool,
    entities_v2::{
        error::{ErrorType, PpdcError},
        session::Session,
    },
};

use super::persist;

#[derive(Deserialize)]
pub struct SetAtlasEnabled {
    pub enabled: bool,
}

pub async fn get(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
) -> Result<impl IntoResponse, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let response = tokio::task::spawn_blocking(move || {
        let mut conn = pool.get()?;
        persist::read(&mut conn, user_id)
    })
    .await
    .map_err(|_| unavailable())??;
    Ok((
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(response),
    ))
}

pub async fn put(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Json(payload): Json<SetAtlasEnabled>,
) -> Result<impl IntoResponse, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let response = tokio::task::spawn_blocking(move || {
        let mut conn = pool.get()?;
        persist::set_enabled(&mut conn, user_id, payload.enabled)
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
