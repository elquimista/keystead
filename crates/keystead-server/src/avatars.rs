//! People's pictures (0.28.0 and later). A picture isn't secret, as a name isn't: the server
//! keeps each as it comes and anyone in the team may fetch them. Each is signed by its
//! owner, and apps check that against the directory, so the server can't make one up.

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use keystead_core::api::PutAvatarRequest;
use serde::Serialize;
use serde_json::value::RawValue;

use crate::accounts::Auth;
use crate::error::ApiError;
use crate::{AppState, raw_json};

#[derive(Serialize)]
struct AvatarsOut {
    avatars: Vec<Box<RawValue>>,
}

/// `GET /v1/avatars`: everyone's picture, as each last set it, oldest account first.
pub(crate) async fn avatars(
    State(state): State<AppState>,
    _auth: Auth,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    Ok(state.caches.avatars(&state).await?.into_response(&headers))
}

/// Builds the serialized JSON bytes of `GET /v1/avatars` by splicing the stored `Avatar`
/// JSON directly without base64-decoding or re-encoding PNG bytes.
pub(crate) async fn build_avatars_bytes(state: &AppState) -> Result<Vec<u8>, ApiError> {
    let rows: Vec<(String,)> = sqlx::query_as("SELECT body FROM avatars ORDER BY user_id")
        .fetch_all(&state.readers)
        .await?;
    let avatars = rows
        .into_iter()
        .map(|(body,)| raw_json(body))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(serde_json::to_vec(&AvatarsOut { avatars })?)
}

/// `PUT /v1/avatar`: sets the caller's picture over the version they last had, and only
/// that one, as the next version; an empty one takes it away. Another device having set it
/// first is a 409, as for settings.
pub(crate) async fn put_avatar(
    State(state): State<AppState>,
    auth: Auth,
    Json(request): Json<PutAvatarRequest>,
) -> Result<StatusCode, ApiError> {
    let avatar = request.avatar;
    if avatar.user_id != auth.user_id {
        return Err(ApiError::Forbidden(
            "people can only set their own picture".into(),
        ));
    }
    if avatar.check().is_err() {
        return Err(ApiError::BadRequest(
            "a picture is a PNG of at most 64 KB".into(),
        ));
    }
    if avatar.version != request.base_version + 1 {
        return Err(ApiError::BadRequest(
            "a picture is set as the version after the one it was based on".into(),
        ));
    }
    let body = serde_json::to_string(&avatar)?;
    let mut tx = state.writer.begin().await?;
    let current: Option<i64> = sqlx::query_scalar("SELECT version FROM avatars WHERE user_id = ?")
        .bind(auth.user_id.0)
        .fetch_optional(&mut *tx)
        .await?;
    if current.unwrap_or(0) as u64 != request.base_version {
        return Err(ApiError::Conflict(
            "another device set this picture first; get it and try again".into(),
        ));
    }
    sqlx::query(
        "INSERT INTO avatars (user_id, version, body) VALUES (?1, ?2, ?3)
         ON CONFLICT (user_id) DO UPDATE SET version = excluded.version, body = excluded.body",
    )
    .bind(auth.user_id.0)
    .bind(avatar.version as i64)
    .bind(body)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    state.caches.invalidate_avatars();
    Ok(StatusCode::NO_CONTENT)
}
