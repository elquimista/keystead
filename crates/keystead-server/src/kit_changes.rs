//! Changing a Recovery Kit (0.40.0 and later). Someone asks for new keys from a device
//! they still have (`POST /v1/key-change`); it waits as a recovery does, and the owner
//! approves it the same way, after checking the new fingerprint with them. The owner,
//! whom nobody can vouch for, hands their keys over to new ones instead
//! (`POST /v1/owner/key-change`), signed by both; it waits `AppState::owner_change_wait`,
//! during which any of the owner's devices can cancel it and only the one that started it
//! makes changes as the owner, then that device finishes it. If it hasn't a week later, the
//! change lapses, as a member's does without an approval: an owner who lost that device,
//! and has no other to cancel it on, would be locked out for good otherwise. Apps follow
//! the owner's hand-overs from `GET /v1/owner/keys`. From the start of either, until it's
//! done or has ended, the old kit adds no device.

use std::collections::HashMap;
use std::sync::atomic::Ordering;

use axum::Json;
use axum::extract::State;
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use keystead_core::api::{
    EscrowedKey, FinishOwnerChangeRequest, KeyChangeRequest, KeyChangeWaiting, OwnerChangeFinished,
    OwnerChangeState, OwnerChangeWaiting, OwnerKeyChangeRequest,
};
use keystead_core::directory::{
    OwnerHandover, OwnerKeys, OwnerStep, SignedBefore, signature_digest,
};
use keystead_core::encoding::Bytes;
use keystead_core::ids::{DeviceId, UserId};
use keystead_core::keys::WrappedKey;
use rand::RngCore;
use rand::rngs::OsRng;
use serde::Serialize;
use serde_json::value::RawValue;
use sqlx::{AssertSqlSafe, SqliteConnection};

use crate::accounts::{Auth, hash, require_owner, signed_digests};
use crate::error::ApiError;
use crate::{AppState, NOW, raw_json, unix_now, user_entry};

/// The team owner's account.
const OWNER: UserId = UserId(1);

/// How long a change of someone's kit waits for the owner's approval, as a recovery does.
const KEY_CHANGE_LIFETIME_SECONDS: i64 = 7 * 24 * 60 * 60;

/// How long after its wait the owner's change can still be finished; then it lapses.
const OWNER_CHANGE_GRACE_SECONDS: i64 = 7 * 24 * 60 * 60;

/// The oldest Keystead that follows the owner's hand-overs. The owner's change waits for
/// every device on the team to be at least this, or it would stop trusting the team.
const FOLLOWS_OWNER_CHANGES: (u64, u64, u64) = (0, 40, 0);

#[derive(Serialize)]
struct OwnerChainOut {
    steps: Vec<Box<RawValue>>,
}

/// `POST /v1/key-change`: asks for new keys for the caller's account, which the owner
/// approves after checking their fingerprint (`POST /v1/users/{id}/recovery/approval`).
/// From now on the account's Recovery Kit adds no device. The device that asked finishes
/// the change once approved; any of the account's devices can cancel it
/// (`DELETE /v1/users/{id}/recovery`).
pub(crate) async fn start_key_change(
    State(state): State<AppState>,
    auth: Auth,
    Json(request): Json<KeyChangeRequest>,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.writer.begin().await?;
    if auth.user_id == OWNER {
        return Err(ApiError::BadRequest(
            "nobody can approve new keys for the owner; the owner hands theirs over instead \
             (POST /v1/owner/key-change)"
                .into(),
        ));
    }
    let entry = user_entry(&mut tx, auth.user_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if entry.removed {
        return Err(ApiError::Forbidden("you were removed from the team".into()));
    }
    if entry.approval.is_none() {
        return Err(ApiError::BadRequest(
            "the owner hasn't approved you yet; change your kit once they have".into(),
        ));
    }
    let change = request.change;
    if change.user_id != auth.user_id || change.revision != entry.revision + 1 {
        return Err(ApiError::Conflict(
            "your keys changed meanwhile; sync and try again".into(),
        ));
    }
    change.verify(&entry.keys).map_err(|_| {
        ApiError::BadRequest("the change isn't signed by your keys now and the new ones".into())
    })?;
    let waiting: bool = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT EXISTS (SELECT 1 FROM recoveries
                        WHERE user_id = ? AND NOT approved AND expires_at > {NOW})"
    )))
    .bind(auth.user_id.0)
    .fetch_one(&mut *tx)
    .await?;
    if waiting {
        return Err(ApiError::Conflict(
            "a change of your Recovery Kit, or a recovery, is already waiting for the owner; \
             cancel it first"
                .into(),
        ));
    }
    let (device_key, device_name): (String, String) =
        sqlx::query_as("SELECT public_key, name FROM devices WHERE id = ? AND user_id = ?")
            .bind(auth.device_id.to_string())
            .bind(auth.user_id.0)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(ApiError::Unauthorized)?;
    // No line goes with it; a token nobody has keeps the table's rule of one each.
    let mut token = [0u8; 32];
    OsRng.fill_bytes(&mut token);
    sqlx::query(AssertSqlSafe(format!(
        "INSERT INTO recoveries
             (user_id, token_hash, expires_at, approved, encryption_key, signing_key,
              device_id, device_key, device_name, kit_change, started_at)
         VALUES (?, ?, {NOW} + ?, 0, ?, ?, ?, ?, ?, 1, {NOW})
         ON CONFLICT (user_id) DO UPDATE SET token_hash = excluded.token_hash,
             expires_at = excluded.expires_at, approved = 0,
             encryption_key = excluded.encryption_key, signing_key = excluded.signing_key,
             device_id = excluded.device_id, device_key = excluded.device_key,
             device_name = excluded.device_name, kit_change = 1,
             started_at = excluded.started_at"
    )))
    .bind(auth.user_id.0)
    .bind(&hash(&token)[..])
    .bind(KEY_CHANGE_LIFETIME_SECONDS)
    .bind(&change.keys.encryption.0[..])
    .bind(&change.keys.signing.0[..])
    .bind(auth.device_id.to_string())
    .bind(device_key)
    .bind(device_name)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    state.kit_change_started(
        auth.user_id,
        auth.device_id,
        unix_now() + KEY_CHANGE_LIFETIME_SECONDS,
    );
    state.caches.invalidate_directory();
    Ok(StatusCode::NO_CONTENT)
}

/// A change of `user`'s kit waiting for the owner, for a sync's last page.
pub(crate) async fn key_change_waiting(
    conn: &mut SqliteConnection,
    user: UserId,
) -> Result<Option<KeyChangeWaiting>, ApiError> {
    type Row = (String, Option<String>, i64, i64, Vec<u8>, Vec<u8>, u32);
    let row: Option<Row> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT r.device_id, r.device_name, COALESCE(r.started_at, 0), r.expires_at,
                r.encryption_key, r.signing_key, u.revision + 1
         FROM recoveries r JOIN users u ON u.id = r.user_id
         WHERE r.user_id = ? AND r.kit_change AND NOT r.approved AND r.expires_at > {NOW}
           AND r.device_id IS NOT NULL AND r.encryption_key IS NOT NULL
           AND r.signing_key IS NOT NULL"
    )))
    .bind(user.0)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((device_id, device_name, started_at, expires_at, encryption, signing, revision)) = row
    else {
        return Ok(None);
    };
    Ok(Some(KeyChangeWaiting {
        device_id: parse_device(&device_id)?,
        device_name: device_name.unwrap_or_default(),
        started_at,
        expires_at,
        revision,
        keys: keystead_core::keys::AccountPublicKeys {
            encryption: crate::stored_key(encryption)?,
            signing: crate::stored_key(signing)?,
        },
    }))
}

/// Whether `user`'s Recovery Kit is being replaced, as a change of theirs waits, or, for the
/// owner, the owner's: when that lapses, in Unix seconds. It adds no device until then, and
/// the account adds none from another.
pub(crate) async fn kit_being_replaced(
    conn: &mut SqliteConnection,
    user: UserId,
) -> Result<Option<i64>, ApiError> {
    let member: Option<i64> = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT expires_at FROM recoveries
         WHERE user_id = ? AND kit_change AND NOT approved AND expires_at > {NOW}"
    )))
    .bind(user.0)
    .fetch_optional(&mut *conn)
    .await?;
    if member.is_some() || user != OWNER {
        return Ok(member);
    }
    owner_changing(conn).await
}

/// Whether a change of the owner's keys waits: when it lapses, in Unix seconds. One that has
/// doesn't wait, though its row stays until the next.
pub(crate) async fn owner_changing(conn: &mut SqliteConnection) -> Result<Option<i64>, ApiError> {
    Ok(sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT finishes_at + {OWNER_CHANGE_GRACE_SECONDS} FROM owner_changes
         WHERE finishes_at + {OWNER_CHANGE_GRACE_SECONDS} > {NOW}"
    )))
    .fetch_optional(&mut *conn)
    .await?)
}

/// What the server says when the old kit tries to add a device before the change that
/// replaces it lapses.
pub(crate) fn kit_replaced(lapses_at: i64) -> ApiError {
    ApiError::Forbidden(format!(
        "this Recovery Kit is being replaced by a new one, so it adds no device. If you \
         didn't start that, cancel it on one of your devices. If you have none left, this kit \
         works again {}, if the change isn't done by then",
        from_now(lapses_at)
    ))
}

/// How far off a time is, for a message.
fn from_now(at: i64) -> String {
    const HOUR: i64 = 60 * 60;
    match at - unix_now() {
        ..=HOUR => "within the hour".to_owned(),
        left if left <= 48 * HOUR => format!("in about {} hours", (left + HOUR - 1) / HOUR),
        left => format!("in about {} days", (left + 24 * HOUR - 1) / (24 * HOUR)),
    }
}

/// Why the Recovery Kit with `keys`, which no account has now, brings none back: it was
/// replaced, it's the new one of a change that isn't done, its account was removed, or this
/// server never had it. Only whoever has the kit or the account's directory entry knows
/// these keys, so it says nothing to a stranger.
pub(crate) async fn kit_not_in_use(
    conn: &mut SqliteConnection,
    keys: &keystead_core::keys::AccountPublicKeys,
) -> Result<ApiError, ApiError> {
    let encryption = &keys.encryption.0[..];
    let signing = &keys.signing.0[..];
    let removed: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users
                        WHERE encryption_key = ?1 AND signing_key = ?2 AND removed_at IS NOT NULL)
             OR EXISTS (SELECT 1 FROM retired_keys k JOIN users u ON u.id = k.user_id
                        WHERE k.encryption_key = ?1 AND k.signing_key = ?2
                          AND u.removed_at IS NOT NULL)",
    )
    .bind(encryption)
    .bind(signing)
    .fetch_one(&mut *conn)
    .await?;
    if removed {
        return Ok(ApiError::Forbidden(
            "the account this Recovery Kit is for was removed from the team".into(),
        ));
    }
    if let Some(waiting) = owner_change(&mut *conn).await?
        && waiting.handover.to == *keys
    {
        let when = match waiting.finishes_at - unix_now() {
            ..=0 => "it does".to_owned(),
            1..=3600 => "it does within the hour,".to_owned(),
            left => format!("it does in about {} hours,", (left + 3599) / 3600),
        };
        return Ok(ApiError::Forbidden(format!(
            "this new Recovery Kit hasn't taken effect yet: {when} once Keystead syncs on the \
             device you changed it on. If that device is gone, your kit from before works \
             again {}",
            from_now(waiting.lapses_at())
        )));
    }
    let member: bool = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT EXISTS (SELECT 1 FROM recoveries
                        WHERE encryption_key = ? AND signing_key = ? AND kit_change
                          AND NOT approved AND expires_at > {NOW})"
    )))
    .bind(encryption)
    .bind(signing)
    .fetch_one(&mut *conn)
    .await?;
    if member {
        return Ok(ApiError::Forbidden(
            "this new Recovery Kit hasn't taken effect yet: your team's owner approves it \
             first, once you've read them its fingerprint"
                .into(),
        ));
    }
    let replaced: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM retired_keys WHERE encryption_key = ? AND signing_key = ?)",
    )
    .bind(encryption)
    .bind(signing)
    .fetch_one(&mut *conn)
    .await?;
    Ok(ApiError::Forbidden(if replaced {
        "this Recovery Kit was replaced by a newer one and opens nothing any more. Use the \
         words of your newest kit"
            .into()
    } else {
        "no account on this server uses this Recovery Kit. It may be for another server, or \
         from a change of your kit that ended without being done: then your kit from before \
         still works"
            .into()
    }))
}

/// A device that started a change of its account's kit is gone (removed, or signed out):
/// the change lapses with it. Returns `(member_cancelled, owner_cancelled)`.
pub(crate) async fn forget_changes_from(
    conn: &mut SqliteConnection,
    device: DeviceId,
) -> Result<(bool, bool), ApiError> {
    let member =
        sqlx::query("DELETE FROM recoveries WHERE kit_change AND NOT approved AND device_id = ?")
            .bind(device.to_string())
            .execute(&mut *conn)
            .await?
            .rows_affected();
    let owner = sqlx::query("DELETE FROM owner_changes WHERE device_id = ?")
        .bind(device.to_string())
        .execute(&mut *conn)
        .await?
        .rows_affected();
    Ok((member > 0, owner > 0))
}

/// The owner's change as the server keeps it while it waits.
struct Waiting {
    handover: OwnerHandover,
    device_id: String,
    device_name: String,
    started_at: i64,
    finishes_at: i64,
}

impl Waiting {
    fn lapses_at(&self) -> i64 {
        self.finishes_at + OWNER_CHANGE_GRACE_SECONDS
    }
}

async fn owner_change(conn: &mut SqliteConnection) -> Result<Option<Waiting>, ApiError> {
    let row: Option<(String, String, Option<String>, i64, i64)> =
        sqlx::query_as(AssertSqlSafe(format!(
            "SELECT c.handover, c.device_id, d.name, c.started_at, c.finishes_at
             FROM owner_changes c LEFT JOIN devices d ON d.id = c.device_id
             WHERE c.finishes_at + {OWNER_CHANGE_GRACE_SECONDS} > {NOW}"
        )))
        .fetch_optional(&mut *conn)
        .await?;
    row.map(
        |(handover, device_id, device_name, started_at, finishes_at)| {
            Ok(Waiting {
                handover: serde_json::from_str(&handover)?,
                device_id,
                device_name: device_name.unwrap_or_default(),
                started_at,
                finishes_at,
            })
        },
    )
    .transpose()
}

/// The owner's change while it waits, for the owner's sync's last page.
pub(crate) async fn owner_change_waiting(
    conn: &mut SqliteConnection,
) -> Result<Option<OwnerChangeWaiting>, ApiError> {
    let Some(waiting) = owner_change(conn).await? else {
        return Ok(None);
    };
    Ok(Some(OwnerChangeWaiting {
        lapses_at: Some(waiting.lapses_at()),
        device_id: parse_device(&waiting.device_id)?,
        device_name: waiting.device_name,
        started_at: waiting.started_at,
        finishes_at: waiting.finishes_at,
        handover: waiting.handover,
    }))
}

/// `POST /v1/owner/key-change` (owner): starts handing the owner's keys over to new ones.
/// Every device on the team must be on an app that follows the owner's keys, or the
/// change would leave it unable to trust anyone: the server says which aren't.
pub(crate) async fn start_owner_change(
    State(state): State<AppState>,
    auth: Auth,
    Json(request): Json<OwnerKeyChangeRequest>,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.writer.begin().await?;
    let owner = require_owner(&mut tx, auth.user_id).await?;
    let handover = request.handover;
    if handover.revision != owner.revision + 1 || handover.from != owner.keys {
        return Err(ApiError::Conflict(
            "your keys changed meanwhile; sync and try again".into(),
        ));
    }
    handover.verify().map_err(|_| {
        ApiError::BadRequest("the hand-over isn't signed by your keys now and the new ones".into())
    })?;
    if owner_change(&mut tx).await?.is_some() {
        return Err(ApiError::Conflict(
            "a change of your Recovery Kit is already waiting; cancel it first".into(),
        ));
    }
    let behind = devices_behind(&mut tx).await?;
    if !behind.is_empty() {
        return Err(behind_error(&behind));
    }
    // One that lapsed.
    sqlx::query("DELETE FROM owner_changes")
        .execute(&mut *tx)
        .await?;
    sqlx::query(AssertSqlSafe(format!(
        "INSERT INTO owner_changes (id, handover, device_id, started_at, finishes_at)
         VALUES (1, ?, ?, {NOW}, {NOW} + ?)"
    )))
    .bind(serde_json::to_string(&handover)?)
    .bind(auth.device_id.to_string())
    .bind(state.owner_change_wait)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    state.kit_change_started(
        OWNER,
        auth.device_id,
        unix_now() + state.owner_change_wait + OWNER_CHANGE_GRACE_SECONDS,
    );
    auth.wake_only(OWNER);
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /v1/owner/key-change` (any of the owner's devices): stops the owner's change
/// before it's done.
pub(crate) async fn cancel_owner_change(
    State(state): State<AppState>,
    auth: Auth,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.writer.begin().await?;
    require_owner(&mut tx, auth.user_id).await?;
    let removed = sqlx::query("DELETE FROM owner_changes")
        .execute(&mut *tx)
        .await?
        .rows_affected();
    tx.commit().await?;
    state.kit_change_over(OWNER);
    if removed == 0 {
        return Err(ApiError::NotFound);
    }
    auth.wake_only(OWNER);
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /v1/owner/key-change` (owner): the change while it waits, with what finishing it
/// needs.
pub(crate) async fn owner_change_state(
    State(state): State<AppState>,
    auth: Auth,
) -> Result<Json<OwnerChangeState>, ApiError> {
    let mut conn = state.readers.acquire().await?;
    require_owner(&mut conn, auth.user_id).await?;
    let Some(waiting) = owner_change_waiting(&mut conn).await? else {
        return Err(ApiError::NotFound);
    };
    let signed = owner_signed_digests(&mut conn).await?;
    let escrows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, escrow FROM users WHERE escrow_on AND escrow IS NOT NULL AND id != 1",
    )
    .fetch_all(&mut *conn)
    .await?;
    let escrows = escrows
        .into_iter()
        .map(|(user, escrow)| {
            Ok(EscrowedKey {
                user_id: UserId(user),
                wrapped_key: serde_json::from_str::<WrappedKey>(&escrow)?,
            })
        })
        .collect::<Result<_, ApiError>>()?;
    Ok(Json(OwnerChangeState {
        waiting: Some(waiting),
        signed,
        escrows,
    }))
}

/// Digests of everything the server holds that the owner's keys signed: as any account's
/// (logins, group, folder and share entries), and what only the owner signs, the
/// directory's approvals, removals and lists of what earlier keys signed.
async fn owner_signed_digests(conn: &mut SqliteConnection) -> Result<Vec<Bytes>, ApiError> {
    let mut digests = signed_digests(conn, OWNER).await?;
    let approvals: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT approval FROM users WHERE approval IS NOT NULL
         UNION ALL SELECT removal FROM users WHERE removal IS NOT NULL
         UNION ALL SELECT approval FROM retired_keys",
    )
    .fetch_all(&mut *conn)
    .await?;
    digests.extend(
        approvals
            .iter()
            .map(|signature| signature_digest(signature)),
    );
    let lists: Vec<String> = sqlx::query_scalar(
        "SELECT signed_before FROM retired_keys WHERE signed_before IS NOT NULL
         UNION ALL SELECT removal_signed FROM users WHERE removal_signed IS NOT NULL",
    )
    .fetch_all(&mut *conn)
    .await?;
    for list in lists {
        let list: SignedBefore = serde_json::from_str(&list)?;
        digests.push(signature_digest(list.approval.as_slice()));
    }
    // The hand-overs the owner's keys signed, as old keys and as new: an app following them
    // takes an earlier step only if the keys after it listed its signatures.
    let steps: Vec<String> = sqlx::query_scalar("SELECT step FROM owner_steps")
        .fetch_all(&mut *conn)
        .await?;
    for step in steps {
        let step: OwnerStep = serde_json::from_str(&step)?;
        digests.push(signature_digest(step.handover.by_old.as_slice()));
        digests.push(signature_digest(step.handover.by_new.as_slice()));
        digests.push(signature_digest(step.signed_before.approval.as_slice()));
    }
    // And the change waiting, which the old keys signed at its start.
    if let Some(waiting) = owner_change(conn).await? {
        digests.push(signature_digest(waiting.handover.by_old.as_slice()));
    }
    Ok(digests)
}

/// The team's devices that can't follow a change of the owner's keys: on Keystead before
/// 0.40.0, or not signed in since the server was.
async fn devices_behind(conn: &mut SqliteConnection) -> Result<Vec<String>, ApiError> {
    let devices: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT u.name, d.name, d.app_version FROM devices d JOIN users u ON u.id = d.user_id
         WHERE u.removed_at IS NULL ORDER BY u.id, d.rowid",
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(devices
        .into_iter()
        .filter(|(_, _, version)| {
            version
                .as_deref()
                .and_then(parse_version)
                .is_none_or(|version| version < FOLLOWS_OWNER_CHANGES)
        })
        .map(|(user, device, version)| match version {
            Some(version) => format!("{user}'s \u{201c}{device}\u{201d} ({version})"),
            None => format!(
                "{user}'s \u{201c}{device}\u{201d} (not opened since the server was updated)"
            ),
        })
        .collect())
}

fn behind_error(behind: &[String]) -> ApiError {
    ApiError::Conflict(format!(
        "every device on the team must be on Keystead 0.40.0 or later to follow a change of \
         the owner's keys. Update and open Keystead on these, or remove them: {}",
        behind.join(", ")
    ))
}

/// `POST /v1/owner/key-change/finish` (the device that started it, after the wait): the
/// owner's new keys take over. The old ones are retired with the list of what they had
/// signed; the hand-over is kept for apps to follow; members' escrowed keys are the new
/// ones' to open; invites nobody used stop working; the owner's other devices are signed
/// out; and what the old keys could open waits for copies for the new ones, as after a
/// recovery.
pub(crate) async fn finish_owner_change(
    State(state): State<AppState>,
    auth: Auth,
    Json(request): Json<FinishOwnerChangeRequest>,
) -> Result<Json<OwnerChangeFinished>, ApiError> {
    let mut tx = state.writer.begin().await?;
    let owner = require_owner(&mut tx, auth.user_id).await?;
    let waiting = owner_change(&mut tx).await?.ok_or(ApiError::NotFound)?;
    if waiting.device_id != auth.device_id.to_string() {
        return Err(ApiError::Forbidden(
            "only the device that started the change can finish it".into(),
        ));
    }
    let now: i64 = sqlx::query_scalar(AssertSqlSafe(format!("SELECT {NOW}")))
        .fetch_one(&mut *tx)
        .await?;
    if now < waiting.finishes_at {
        return Err(ApiError::Conflict(
            "the change is still waiting; it can be finished once the wait is over".into(),
        ));
    }
    let handover = waiting.handover;
    if handover.revision != owner.revision + 1 || handover.from != owner.keys {
        return Err(ApiError::Conflict(
            "the owner's keys changed meanwhile; cancel this change".into(),
        ));
    }
    let new_keys = OwnerKeys::only(&handover.to);
    let mut approved = owner.clone();
    approved.keys = handover.to.clone();
    approved.revision = handover.revision;
    approved.approval = Some(request.approval.clone());
    approved.retired.clear();
    approved
        .verify(new_keys)
        .map_err(|_| ApiError::BadRequest("the new keys' entry doesn't verify".into()))?;
    let list = &request.signed_before;
    if list.user_id != OWNER || list.revision != owner.revision || list.removal {
        return Err(ApiError::BadRequest(
            "the list of what the old keys signed is for other keys".into(),
        ));
    }
    list.verify(new_keys).map_err(|_| {
        ApiError::BadRequest("the list of what the old keys signed doesn't verify".into())
    })?;
    // Everything the server holds that the old keys signed: after the wait, only this
    // device could have signed more, and it lists that too, or tries again.
    if owner_signed_digests(&mut tx)
        .await?
        .iter()
        .any(|digest| !list.contains(digest))
    {
        return Err(ApiError::Conflict(
            "the old keys signed something since this list was made; sync and try again".into(),
        ));
    }
    // Every member's personal key in escrow, wrapped for the new keys: one left out would
    // open for nobody.
    let escrowed: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM users WHERE escrow_on AND escrow IS NOT NULL AND id != 1 ORDER BY id",
    )
    .fetch_all(&mut *tx)
    .await?;
    let mut given: Vec<i64> = request
        .escrows
        .iter()
        .map(|escrowed| escrowed.user_id.0)
        .collect();
    given.sort_unstable();
    given.dedup();
    if given != escrowed {
        return Err(ApiError::Conflict(
            "escrow changed since; sync and try again".into(),
        ));
    }
    // A device that came meanwhile on an app that can't follow the new keys.
    let behind = devices_behind(&mut tx).await?;
    if !behind.is_empty() {
        return Err(behind_error(&behind));
    }
    let old_approval = owner
        .approval
        .clone()
        .ok_or_else(|| ApiError::Internal("the owner has no approval".into()))?;

    for escrowed in &request.escrows {
        sqlx::query("UPDATE users SET escrow = ? WHERE id = ? AND escrow_on AND id != 1")
            .bind(serde_json::to_string(&escrowed.wrapped_key)?)
            .bind(escrowed.user_id.0)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query(
        "INSERT INTO retired_keys
             (user_id, revision, name, encryption_key, signing_key, approval, signed_before)
         VALUES (1, ?, ?, ?, ?, ?, ?)",
    )
    .bind(owner.revision)
    .bind(&owner.name)
    .bind(&owner.keys.encryption.0[..])
    .bind(&owner.keys.signing.0[..])
    .bind(old_approval.as_slice())
    .bind(serde_json::to_string(list)?)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE users SET encryption_key = ?, signing_key = ?, approval = ?, revision = ?,
             recovered_key = NULL, kit_changed_device = ?
         WHERE id = 1",
    )
    .bind(&handover.to.encryption.0[..])
    .bind(&handover.to.signing.0[..])
    .bind(request.approval.as_slice())
    .bind(handover.revision)
    .bind(auth.device_id.to_string())
    .execute(&mut *tx)
    .await?;
    let step = OwnerStep {
        handover: handover.clone(),
        signed_before: list.clone(),
    };
    sqlx::query("INSERT INTO owner_steps (revision, step) VALUES (?, ?)")
        .bind(handover.revision)
        .bind(serde_json::to_string(&step)?)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM devices WHERE user_id = 1 AND id != ?")
        .bind(auth.device_id.to_string())
        .execute(&mut *tx)
        .await?;
    let revoked_invites: Vec<String> = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT name FROM invites WHERE used = 0 AND (expires_at IS NULL OR expires_at > {NOW})
         ORDER BY id"
    )))
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM invites WHERE used = 0")
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM owner_changes")
        .execute(&mut *tx)
        .await?;
    crate::vault::recovered(&mut tx, OWNER).await?;
    tx.commit().await?;
    state.kit_change_over(OWNER);
    state.caches.invalidate_directory();
    state.caches.invalidate_groups();
    // The owner's other devices are gone; this one signs in again with the new keys'
    // account, as after a recovery.
    state
        .sessions
        .write()
        .expect("session lock poisoned")
        .remove_user_except_device(OWNER, auth.device_id);
    Ok(Json(OwnerChangeFinished { revoked_invites }))
}

/// `GET /v1/owner/keys`, without signing in: every change of the owner's keys, oldest
/// first.
pub(crate) async fn owner_chain(State(state): State<AppState>) -> Result<Response, ApiError> {
    let steps: Vec<String> = sqlx::query_scalar("SELECT step FROM owner_steps ORDER BY revision")
        .fetch_all(&state.readers)
        .await?;
    let steps = steps
        .into_iter()
        .map(raw_json)
        .collect::<Result<Vec<_>, _>>()?;
    let body = serde_json::to_vec(&OwnerChainOut { steps })?;
    Ok((
        StatusCode::OK,
        [(CONTENT_TYPE, HeaderValue::from_static("application/json"))],
        body,
    )
        .into_response())
}

/// The device that started a change of an account's kit, while it waits, and until when
/// (Unix seconds): the only one that makes changes for the account until it's done.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Changing {
    device: DeviceId,
    until: i64,
}

impl AppState {
    pub(crate) fn kit_change_started(&self, user: UserId, device: DeviceId, until: i64) {
        let mut changing = self.changing_kits.lock().expect("kit change lock poisoned");
        changing.insert(user, Changing { device, until });
        self.changing_kits_count
            .store(changing.len(), Ordering::Release);
    }

    /// A change of `user`'s kit was approved, finished or cancelled, or replaced by a
    /// recovery the owner started.
    pub(crate) fn kit_change_over(&self, user: UserId) {
        let mut changing = self.changing_kits.lock().expect("kit change lock poisoned");
        changing.remove(&user);
        self.changing_kits_count
            .store(changing.len(), Ordering::Release);
    }

    /// A device is gone: any change it started lapsed with it.
    pub(crate) fn kit_change_device_gone(&self, device: DeviceId) {
        let mut changing = self.changing_kits.lock().expect("kit change lock poisoned");
        changing.retain(|_, changing| changing.device != device);
        self.changing_kits_count
            .store(changing.len(), Ordering::Release);
    }
}

/// While a change of an account's kit waits, only the device that started it makes changes
/// for the account: the list of what the old keys signed, made when it's approved or
/// finished, then holds nothing another device signed meanwhile, so a device someone added
/// with the old kit can't slip anything in. The others still read, cancel the change, sign
/// out and manage devices.
pub(crate) fn check_writes(
    state: &AppState,
    user: UserId,
    device: DeviceId,
    method: &Method,
    path: &str,
) -> Result<(), ApiError> {
    if matches!(*method, Method::GET | Method::HEAD)
        || state.changing_kits_count.load(Ordering::Acquire) == 0
    {
        return Ok(());
    }
    let changing = state
        .changing_kits
        .lock()
        .expect("kit change lock poisoned")
        .get(&user)
        .copied();
    let Some(changing) = changing.filter(|changing| changing.until > unix_now()) else {
        return Ok(());
    };
    let own_recovery = format!("/v1/users/{user}/recovery");
    let allowed = changing.device == device
        || (*method == Method::DELETE && (path == "/v1/owner/key-change" || path == own_recovery))
        || (*method == Method::POST && matches!(path, "/v1/sign-out" | "/v1/sign-in/renew"))
        || (matches!(*method, Method::DELETE | Method::PUT) && path.starts_with("/v1/devices/"));
    if allowed {
        Ok(())
    } else {
        Err(ApiError::Conflict(
            "your Recovery Kit is being changed from another of your devices; until that's \
             done, only that device makes changes for your account. Cancel the change to \
             make changes here"
                .into(),
        ))
    }
}

/// The changes of kits waiting when the server starts, with the devices that started them.
pub(crate) async fn load_changing(
    conn: &mut SqliteConnection,
) -> Result<HashMap<UserId, Changing>, sqlx::Error> {
    let mut changing = HashMap::new();
    let members: Vec<(i64, String, i64)> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT user_id, device_id, expires_at FROM recoveries
         WHERE kit_change AND NOT approved AND device_id IS NOT NULL AND expires_at > {NOW}"
    )))
    .fetch_all(&mut *conn)
    .await?;
    for (user, device, until) in members {
        if let Ok(device) = device.parse() {
            changing.insert(UserId(user), Changing { device, until });
        }
    }
    let owner: Option<(String, i64)> =
        sqlx::query_as("SELECT device_id, finishes_at FROM owner_changes")
            .fetch_optional(&mut *conn)
            .await?;
    if let Some((device, finishes_at)) = owner
        && let Ok(device) = device.parse()
    {
        let until = finishes_at + OWNER_CHANGE_GRACE_SECONDS;
        changing.insert(OWNER, Changing { device, until });
    }
    Ok(changing)
}

/// Whether `device` changed its account's keys at their current revision: it may give the
/// account's folders and groups to the new keys itself, as it still holds the old ones.
pub(crate) async fn changed_keys_here(
    conn: &mut SqliteConnection,
    user: UserId,
    device: DeviceId,
) -> Result<bool, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users WHERE id = ? AND kit_changed_device = ?)",
    )
    .bind(user.0)
    .bind(device.to_string())
    .fetch_one(&mut *conn)
    .await?)
}

/// Keystead's version as a device sent it (`0.40.0`), for comparing.
fn parse_version(version: &str) -> Option<(u64, u64, u64)> {
    let mut parts = version.trim().split(['.', '-', '+']);
    Some((
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ))
}

fn parse_device(device: &str) -> Result<DeviceId, ApiError> {
    device
        .parse()
        .map_err(|_| ApiError::Internal("stored device id doesn't parse".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_as_numbers() {
        assert_eq!(parse_version("0.40.0"), Some((0, 40, 0)));
        assert_eq!(parse_version("0.40.1-dev"), Some((0, 40, 1)));
        assert!(parse_version("0.9.0").unwrap() < FOLLOWS_OWNER_CHANGES);
        assert!(parse_version("0.100.0").unwrap() > FOLLOWS_OWNER_CHANGES);
        assert_eq!(parse_version("nonsense"), None);
    }
}
