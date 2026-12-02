//! Each person's personal settings, kept for all their devices (0.24.0 and later). They're
//! sealed with the person's personal key: the server keeps them as they come, and can't
//! read them.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use keystead_core::api::{PersonalSettings, PutSettingsRequest};
use keystead_core::items::Sealed;
use keystead_core::settings::MAX_SEALED_SETTINGS;

use crate::AppState;
use crate::accounts::Auth;
use crate::error::ApiError;

/// `GET /v1/settings`: the caller's settings, version 0 with nothing sealed until they save
/// some.
pub(crate) async fn settings(
    State(state): State<AppState>,
    auth: Auth,
) -> Result<Json<PersonalSettings>, ApiError> {
    let row: Option<(i64, String)> =
        sqlx::query_as("SELECT version, sealed FROM personal_settings WHERE user_id = ?")
            .bind(auth.user_id.0)
            .fetch_optional(&state.readers)
            .await?;
    Ok(Json(match row {
        Some((version, sealed)) => PersonalSettings {
            version: version as u64,
            sealed: Some(serde_json::from_str(&sealed)?),
        },
        None => PersonalSettings::default(),
    }))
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
    .bind(serde_json::to_string::<Sealed>(&request.sealed)?)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
