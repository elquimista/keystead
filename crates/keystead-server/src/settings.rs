//! Each person's personal settings, kept for all their devices (0.24.0 and later). They're
//! sealed with the person's personal key: the server keeps them as they come, and can't
//! read them.

use axum::Json;
use axum::extract::State;
use axum::http::header::{CONTENT_TYPE, ETAG, IF_NONE_MATCH};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use keystead_core::api::PutSettingsRequest;
use keystead_core::ids::UserId;
use keystead_core::items::Sealed;
use keystead_core::settings::MAX_SEALED_SETTINGS;
use serde::Serialize;
use serde_json::value::RawValue;
use sqlx::SqliteConnection;

use crate::accounts::Auth;
use crate::error::ApiError;
use crate::{AppState, names_tag, raw_json};

#[derive(Serialize)]
struct PersonalSettingsOut {
    version: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    sealed: Option<Box<RawValue>>,
}

fn version_etag(version: u64) -> (String, HeaderValue) {
    let weak = format!("W/\"v{version}\"");
    let header = HeaderValue::from_str(&weak).expect("version tag fits in a header");
    (weak, header)
}

/// Lightweight tag of `user`'s personal settings for `/v1/sync/wait`: `version` strictly
/// increases on every `PUT /v1/settings`, so reading only the integer avoids fetching and
/// hashing up to 256 KB of ciphertext on every wait check.
pub(crate) async fn settings_tag(
    conn: &mut SqliteConnection,
    user: UserId,
) -> Result<String, ApiError> {
    let version: Option<i64> =
        sqlx::query_scalar("SELECT version FROM personal_settings WHERE user_id = ?")
            .bind(user.0)
            .fetch_optional(conn)
            .await?;
    Ok(format!("v{}", version.unwrap_or(0)))
}

/// `GET /v1/settings`: the caller's settings, version 0 with nothing sealed until they save
/// some. Answers `304 Not Modified` without reading `sealed` when `If-None-Match` matches
/// the current version tag.
pub(crate) async fn settings(
    State(state): State<AppState>,
    auth: Auth,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let had = headers.get(IF_NONE_MATCH).and_then(|v| v.to_str().ok());
    if let Some(had) = had {
        let mut conn = state.readers.acquire().await?;
        let version: Option<i64> =
            sqlx::query_scalar("SELECT version FROM personal_settings WHERE user_id = ?")
                .bind(auth.user_id.0)
                .fetch_optional(&mut *conn)
                .await?;
        let current = version.unwrap_or(0) as u64;
        let (weak, etag) = version_etag(current);
        if names_tag(had, &weak) {
            return Ok((StatusCode::NOT_MODIFIED, [(ETAG, etag)]).into_response());
        }
    }

    let row: Option<(i64, String)> =
        sqlx::query_as("SELECT version, sealed FROM personal_settings WHERE user_id = ?")
            .bind(auth.user_id.0)
            .fetch_optional(&state.readers)
            .await?;
    let (version, sealed) = match row {
        Some((version, sealed)) => (version as u64, Some(raw_json(sealed)?)),
        None => (0, None),
    };
    let (_, etag) = version_etag(version);
    let body = serde_json::to_vec(&PersonalSettingsOut { version, sealed })?;
    Ok((
        StatusCode::OK,
        [
            (CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (ETAG, etag),
        ],
        body,
    )
        .into_response())
}

/// `PUT /v1/settings`: saves the caller's settings over the version they last had, and only
/// that one, as the next version. Another device having saved first is a 409; the caller
/// gets the new version, makes its change again on top, and saves that.
pub(crate) async fn put_settings(
    State(state): State<AppState>,
    auth: Auth,
    Json(request): Json<PutSettingsRequest>,
) -> Result<StatusCode, ApiError> {
    let size = request.sealed.ciphertext.as_slice().len();
    if size > MAX_SEALED_SETTINGS || request.sealed.nonce.as_slice().len() != 24 {
        return Err(ApiError::BadRequest(
            "settings must be sealed with a 24-byte nonce and under 256 KB".into(),
        ));
    }
    if request.version != request.base_version + 1 {
        return Err(ApiError::BadRequest(
            "settings are saved as the version after the one they were based on".into(),
        ));
    }
    let sealed = serde_json::to_string::<Sealed>(&request.sealed)?;
    let mut tx = state.writer.begin().await?;
    let current: Option<i64> =
        sqlx::query_scalar("SELECT version FROM personal_settings WHERE user_id = ?")
            .bind(auth.user_id.0)
            .fetch_optional(&mut *tx)
            .await?;
    if current.unwrap_or(0) as u64 != request.base_version {
        return Err(ApiError::Conflict(
            "another device saved these settings first; get them and try again".into(),
        ));
    }
    sqlx::query(
        "INSERT INTO personal_settings (user_id, version, sealed) VALUES (?1, ?2, ?3)
         ON CONFLICT (user_id) DO UPDATE SET version = excluded.version, sealed = excluded.sealed",
    )
    .bind(auth.user_id.0)
    .bind(request.version as i64)
    .bind(sealed)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    auth.wake_only(auth.user_id);
    Ok(StatusCode::NO_CONTENT)
}
