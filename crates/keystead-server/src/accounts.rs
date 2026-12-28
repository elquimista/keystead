//! Setup, sign-in, invites, owner approval, the directory, recovery and devices.

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Extension, FromRequestParts, Path, Query, State};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use keystead_core::api::{
    AcceptInviteRequest, AddedWith, ApprovalRequest, ApproveRecoveryRequest, Challenge,
    ChallengeRequest, ClaimRecoveryRequest, DeviceInfo, DeviceList, DeviceNameRequest, Directory,
    Enrolled, EscrowRequest, Invite, InviteRequest, Invites, KeyStorage, KitDevices,
    ManagerlessFolder, PendingInvite, RecoverRequest, RecoveryChallenge, RecoveryChallengeRequest,
    RecoveryClaimed, RecoveryInProgress, RecoveryStarted, RecoveryState, RecoveryTokenRequest,
    Removal, RemoveUserRequest, ReplaceDeviceKeyRequest, Role, Session, SetupRequest,
    SignInRequest, SignedRemoval, SoftwareDevices, SoftwareDevicesRequest, VERSION_HEADER,
    WATCH_HEADER, WatchTokenRequest, clean_device_name,
};
use keystead_core::directory::{
    DirectoryEntry, OwnerKeys, SignedBefore, verify_escrow_consent, verify_removal,
};
use keystead_core::encoding::Bytes;
use keystead_core::folders::FolderEntry;
use keystead_core::groups::GroupEntry;
use keystead_core::handover::SeenCopy;
use keystead_core::ids::{DeviceId, FolderId, UserId};
use keystead_core::invites::{NONCE_LEN, PROOF_LEN};
use keystead_core::items::EncryptedItem;
use keystead_core::keys::{
    AccountPublicKeys, DevicePublicKey, device_key_message, recovery_message, sign_in_message,
};
use keystead_core::shares::ItemEntry;
use rand::RngCore;
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};
use sqlx::AssertSqlSafe;
use sqlx::SqliteConnection;
use subtle::ConstantTimeEq;

use crate::changes::WakeScope;
use crate::groups::{is_owner, leave_group_without_reconcile, parse_group};
use crate::vault::{
    add_role_entry, folder_entries, folder_members, leave_item_without_reconcile,
    leave_without_reconcile, parse_folder, reconcile, recovered, signed_roles,
};
use crate::{
    ApiError, AppState, USER_COLUMNS, UserRow, all_retired, entry_from_row, raw_json, stored_key,
    user_entry,
};

const SESSION_LIFETIME: Duration = Duration::from_secs(15 * 60);
/// How long after signing in with its key a device can keep renewing its session, so a
/// copied session token can't be kept alive for good.
const RENEWAL_LIMIT: Duration = Duration::from_secs(24 * 60 * 60);
const CHALLENGE_LIFETIME: Duration = Duration::from_secs(60);
/// How many sessions one device has at a time. An app has two while it renews, and each
/// command-line command signs in for its own; one more ends the oldest. With this the
/// server keeps a few per device, however often one signs in or renews.
const SESSIONS_PER_DEVICE: usize = 8;
/// How many sign-in challenges wait for one device, and recovery challenges for one
/// account, at a time; one more drops the oldest.
const CHALLENGES_EACH: usize = 4;
/// How long an invite works: long enough for a new colleague to get to it, short enough
/// that a line left in an old message isn't a way in for good.
const INVITE_LASTS: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// `invites.used` for an invite the owner took back; 1 is one someone joined with.
const TAKEN_BACK: i64 = 2;
const MAX_NAME_LENGTH: usize = 100;
/// The most devices one account has (0.18.0 and later): each Mac and each place the
/// command line is set up counts, and a lost one until it's removed. It bounds what one
/// account can make the server keep, sessions included.
pub(crate) const MAX_DEVICES: i64 = 10;
/// How long a line for recovering with the owner's help works.
const RECOVERY_LIFETIME_SECONDS: i64 = 7 * 24 * 60 * 60;
const NOW: &str = "CAST(strftime('%s', 'now') AS INTEGER)";

pub(crate) struct SessionInfo {
    pub(crate) user_id: UserId,
    pub(crate) device_id: DeviceId,
    expires: Instant,
    /// When renewing stops working: `RENEWAL_LIMIT` after the device signed in with its
    /// key, carried over to each renewed session.
    renewable_until: Instant,
}

/// Indexed in-memory session table supporting `O(1)` read-locked token lookup and `O(1)`
/// amortized eviction by expiry, device, or user without full-map scans.
#[derive(Default)]
pub(crate) struct SessionStore {
    by_token: HashMap<[u8; 32], SessionInfo>,
    by_device: HashMap<DeviceId, VecDeque<[u8; 32]>>,
    by_user: HashMap<UserId, HashSet<[u8; 32]>>,
    expiry_order: VecDeque<([u8; 32], Instant)>,
}

impl SessionStore {
    fn get(&self, token_hash: &[u8; 32], now: Instant) -> Option<&SessionInfo> {
        self.by_token
            .get(token_hash)
            .filter(|session| session.expires > now)
    }

    #[cfg(test)]
    fn get_mut(&mut self, token_hash: &[u8; 32]) -> Option<&mut SessionInfo> {
        self.by_token.get_mut(token_hash)
    }

    fn drain_expired(&mut self, now: Instant) {
        while let Some(&(tok, queued_exp)) = self.expiry_order.front() {
            if queued_exp > now {
                break;
            }
            self.expiry_order.pop_front();
            if self
                .by_token
                .get(&tok)
                .is_some_and(|session| session.expires <= now)
            {
                self.remove_token(&tok);
            }
        }
    }

    fn insert(&mut self, token_hash: [u8; 32], info: SessionInfo) {
        let now = Instant::now();
        self.drain_expired(now);

        let device_id = info.device_id;
        let user_id = info.user_id;
        let expires = info.expires;

        // Prune stale or over-limit tokens for this device.
        let mut to_evict = Vec::new();
        {
            let queue = self.by_device.entry(device_id).or_default();
            queue.retain(|tok| self.by_token.get(tok).is_some_and(|s| s.expires > now));
            while queue.len() >= SESSIONS_PER_DEVICE {
                if let Some(oldest) = queue.pop_front() {
                    to_evict.push(oldest);
                }
            }
            queue.push_back(token_hash);
        }
        for tok in to_evict {
            if let Some(old) = self.by_token.remove(&tok) {
                self.unlink_user(old.user_id, &tok);
            }
        }

        self.by_token.insert(token_hash, info);
        self.by_user.entry(user_id).or_default().insert(token_hash);
        self.expiry_order.push_back((token_hash, expires));
    }

    pub(crate) fn remove_token(&mut self, token_hash: &[u8; 32]) {
        if let Some(old) = self.by_token.remove(token_hash) {
            self.unlink_user(old.user_id, token_hash);
            self.unlink_device(old.device_id, token_hash);
        }
    }

    pub(crate) fn remove_device(&mut self, device_id: DeviceId) {
        if let Some(tokens) = self.by_device.remove(&device_id) {
            for tok in tokens {
                if let Some(old) = self.by_token.remove(&tok) {
                    self.unlink_user(old.user_id, &tok);
                }
            }
        }
    }

    pub(crate) fn remove_devices(&mut self, devices: &[DeviceId]) {
        for &device in devices {
            self.remove_device(device);
        }
    }

    pub(crate) fn remove_user(&mut self, user_id: UserId) {
        if let Some(tokens) = self.by_user.remove(&user_id) {
            for tok in tokens {
                if let Some(old) = self.by_token.remove(&tok) {
                    self.unlink_device(old.device_id, &tok);
                }
            }
        }
    }

    pub(crate) fn remove_user_except_device(&mut self, user_id: UserId, keep_device: DeviceId) {
        let Some(tokens) = self.by_user.get(&user_id).cloned() else {
            return;
        };
        for tok in tokens {
            if self
                .by_token
                .get(&tok)
                .is_some_and(|s| s.device_id != keep_device)
            {
                self.remove_token(&tok);
            }
        }
    }

    fn unlink_user(&mut self, user_id: UserId, token_hash: &[u8; 32]) {
        if let Some(set) = self.by_user.get_mut(&user_id) {
            set.remove(token_hash);
            if set.is_empty() {
                self.by_user.remove(&user_id);
            }
        }
    }

    fn unlink_device(&mut self, device_id: DeviceId, token_hash: &[u8; 32]) {
        if let Some(queue) = self.by_device.get_mut(&device_id) {
            queue.retain(|tok| tok != token_hash);
            if queue.is_empty() {
                self.by_device.remove(&device_id);
            }
        }
    }
}

/// Fixed-size `[u8; 32]` challenge store with `O(1)` amortized expiry and per-owner cap.
pub(crate) struct ChallengeStore<Owner> {
    by_challenge: HashMap<[u8; 32], (Owner, Instant)>,
    by_owner: HashMap<Owner, VecDeque<[u8; 32]>>,
    expiry_order: VecDeque<([u8; 32], Instant)>,
}

impl<Owner> Default for ChallengeStore<Owner> {
    fn default() -> Self {
        Self {
            by_challenge: HashMap::new(),
            by_owner: HashMap::new(),
            expiry_order: VecDeque::new(),
        }
    }
}

impl<Owner: Copy + Eq + Hash> ChallengeStore<Owner> {
    fn drain_expired(&mut self, now: Instant) {
        while let Some(&(chal, queued_exp)) = self.expiry_order.front() {
            if queued_exp > now {
                break;
            }
            self.expiry_order.pop_front();
            if self
                .by_challenge
                .get(&chal)
                .is_some_and(|&(_, exp)| exp <= now)
            {
                self.remove_key(&chal);
            }
        }
    }

    fn insert(&mut self, challenge: [u8; 32], owner: Owner, expires: Instant) {
        let now = Instant::now();
        self.drain_expired(now);

        let mut to_evict = Vec::new();
        {
            let queue = self.by_owner.entry(owner).or_default();
            queue.retain(|c| self.by_challenge.get(c).is_some_and(|&(_, exp)| exp > now));
            while queue.len() >= CHALLENGES_EACH {
                if let Some(oldest) = queue.pop_front() {
                    to_evict.push(oldest);
                }
            }
            queue.push_back(challenge);
        }
        for c in to_evict {
            self.by_challenge.remove(&c);
        }

        self.by_challenge.insert(challenge, (owner, expires));
        self.expiry_order.push_back((challenge, expires));
    }

    fn take(&mut self, slice: &[u8]) -> Option<(Owner, Instant)> {
        let key: [u8; 32] = slice.try_into().ok()?;
        let (owner, expires) = self.by_challenge.remove(&key)?;
        self.unlink_owner(owner, &key);
        Some((owner, expires))
    }

    fn remove_owner(&mut self, owner: Owner) {
        if let Some(challenges) = self.by_owner.remove(&owner) {
            for chal in challenges {
                self.by_challenge.remove(&chal);
            }
        }
    }

    fn remove_key(&mut self, key: &[u8; 32]) {
        if let Some((owner, _)) = self.by_challenge.remove(key) {
            self.unlink_owner(owner, key);
        }
    }

    fn unlink_owner(&mut self, owner: Owner, key: &[u8; 32]) {
        if let Some(queue) = self.by_owner.get_mut(&owner) {
            queue.retain(|c| c != key);
            if queue.is_empty() {
                self.by_owner.remove(&owner);
            }
        }
    }
}

#[derive(Serialize)]
struct SeenCopiesOut {
    copies: Vec<DeviceSeenCopyOut>,
}

#[derive(Serialize)]
struct DeviceSeenCopyOut {
    device_id: DeviceId,
    copy: Box<RawValue>,
}

/// The signed-in user and device behind a request, from its bearer token.
#[derive(Clone)]
pub(crate) struct Auth {
    pub user_id: UserId,
    pub device_id: DeviceId,
    pub renewable_until: Instant,
    wake_scope: Option<WakeScope>,
}

impl Auth {
    /// Narrows the `/v1/sync/wait` wakeup of this write request to a single `UserId`.
    pub(crate) fn wake_only(&self, user: UserId) {
        if let Some(scope) = &self.wake_scope {
            scope.set([user]);
        }
    }

    /// Narrows the `/v1/sync/wait` wakeup of this write request to the given `UserId`s.
    pub(crate) fn wake_users(&self, users: impl IntoIterator<Item = UserId>) {
        if let Some(scope) = &self.wake_scope {
            scope.set(users);
        }
    }
}

impl FromRequestParts<AppState> for Auth {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let token = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or(ApiError::Unauthorized)?;
        let bytes = URL_SAFE_NO_PAD
            .decode(token)
            .map_err(|_| ApiError::Unauthorized)?;
        let wake_scope = parts.extensions.get::<WakeScope>().cloned();
        let now = Instant::now();
        let auth = {
            let sessions = state.sessions.read().expect("session lock poisoned");
            match sessions.get(&hash(&bytes), now) {
                Some(session) => Self {
                    user_id: session.user_id,
                    device_id: session.device_id,
                    renewable_until: session.renewable_until,
                    wake_scope,
                },
                None => return Err(ApiError::Unauthorized),
            }
        };
        crate::kit_changes::check_writes(
            state,
            auth.user_id,
            auth.device_id,
            &parts.method,
            parts.uri.path(),
        )?;
        Ok(auth)
    }
}

/// `POST /v1/setup`: whoever runs the server claims it and becomes user 1, the team owner.
pub(crate) async fn setup(
    State(state): State<AppState>,
    Json(request): Json<SetupRequest>,
) -> Result<Json<Enrolled>, ApiError> {
    check_name(&request.name)?;
    let owner = UserId(1);
    let mut entry = DirectoryEntry::new(owner, &request.name, request.keys.clone());
    entry.approval = Some(request.approval.clone());
    entry
        .verify(OwnerKeys::only(&request.keys))
        .map_err(|_| ApiError::BadRequest("the owner's self-approval does not verify".into()))?;

    // Checked without the writer first (see `AppState::writer`), then again with it.
    check_setup_code(&mut *state.readers.acquire().await?, &request.setup_code).await?;
    let mut tx = state.writer.begin().await?;
    check_setup_code(&mut tx, &request.setup_code).await?;
    sqlx::query(
        "INSERT INTO users (id, name, encryption_key, signing_key, approval, is_owner)
         VALUES (?, ?, ?, ?, ?, 1)",
    )
    .bind(owner.0)
    .bind(&request.name)
    .bind(&request.keys.encryption.0[..])
    .bind(&request.keys.signing.0[..])
    .bind(request.approval.as_slice())
    .execute(&mut *tx)
    .await?;
    add_device(
        &mut tx,
        request.device_id,
        owner,
        &request.device_key,
        &request.device_name,
        AddedWith::Setup,
        request.key_storage,
    )
    .await?;
    sqlx::query("DELETE FROM settings WHERE name IN ('setup_code', 'setup_code_expires')")
        .execute(&mut *tx)
        .await?;
    // An owner whose own PC has no security chip has decided that the team takes such.
    if request.key_storage == Some(KeyStorage::Password) {
        take_software_devices(&mut tx, true).await?;
    }
    tx.commit().await?;
    state.caches.invalidate_directory();
    Ok(Json(Enrolled { user_id: owner }))
}

/// Whether `given` is this server's setup code and still works. The comparison takes the
/// same time wherever the two differ, so how long an answer takes says nothing about the
/// code.
async fn check_setup_code(conn: &mut SqliteConnection, given: &str) -> Result<(), ApiError> {
    let code: Option<(String, bool)> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT value, COALESCE((SELECT CAST(value AS INTEGER) > {NOW} FROM settings
                                 WHERE name = 'setup_code_expires'), 0)
         FROM settings WHERE name = 'setup_code'"
    )))
    .fetch_optional(conn)
    .await?;
    let Some((code, works)) = code else {
        return Err(ApiError::Conflict("this server is already set up".into()));
    };
    if !bool::from(code.as_bytes().ct_eq(given.as_bytes())) {
        return Err(ApiError::Forbidden("wrong setup code".into()));
    }
    if !works {
        return Err(ApiError::Forbidden(
            "this setup code has run out: it works for a day. Restart the server and use \
             the new code it prints"
                .into(),
        ));
    }
    Ok(())
}

/// `POST /v1/sign-in/challenge`.
pub(crate) async fn challenge(
    State(state): State<AppState>,
    Json(request): Json<ChallengeRequest>,
) -> Result<Json<Challenge>, ApiError> {
    if device_key(&state, request.device_id).await?.is_none() {
        return Err(ApiError::Unauthorized);
    }
    let mut challenge = [0u8; 32];
    OsRng.fill_bytes(&mut challenge);
    state
        .challenges
        .lock()
        .expect("challenge lock poisoned")
        .insert(
            challenge,
            request.device_id,
            Instant::now() + CHALLENGE_LIFETIME,
        );
    Ok(Json(Challenge {
        challenge: Bytes(challenge.to_vec()),
    }))
}

/// `POST /v1/sign-in`: checks the device's signature over a fresh challenge. Each
/// challenge works once.
pub(crate) async fn sign_in(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<SignInRequest>,
) -> Result<Json<Session>, ApiError> {
    let pending = state
        .challenges
        .lock()
        .expect("challenge lock poisoned")
        .take(request.challenge.as_slice());
    match pending {
        Some((device_id, expires))
            if device_id == request.device_id && expires > Instant::now() => {}
        _ => return Err(ApiError::Unauthorized),
    }
    let (user_id, key, stored_version) = device_key_and_version(&state, request.device_id)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    key.verify(
        &sign_in_message(request.device_id, request.challenge.as_slice()),
        request.signature.as_slice(),
    )
    .map_err(|_| ApiError::Unauthorized)?;
    // Which Keystead the device runs (0.40.0 and later send it), for the owner's change of
    // their keys to wait for every device to follow it. Acquires `state.writer` only when
    // the stored version actually differs, avoiding writer serialization on mass sign-in.
    if let Some(version) = headers
        .get(VERSION_HEADER)
        .and_then(|value| value.to_str().ok())
        .filter(|version| version.len() <= 32)
        && stored_version.as_deref() != Some(version)
    {
        sqlx::query("UPDATE devices SET app_version = ?1 WHERE id = ?2 AND app_version IS NOT ?1")
            .bind(version)
            .bind(request.device_id.to_string())
            .execute(&state.writer)
            .await?;
    }
    let renewable_until = Instant::now() + RENEWAL_LIMIT;
    Ok(Json(
        start_session(&state, user_id, request.device_id, renewable_until).await?,
    ))
}

/// `POST /v1/sign-in/renew`: a fresh session for the device making the request, without
/// its key. A Mac's key needs Touch ID or the Mac's password for every use, so renewing
/// this way lets it ask only when it unlocks. The current session still ends when it
/// would have; signing out or removing the device ends both. Sessions renew for up to
/// `RENEWAL_LIMIT` after the device signed in with its key; then it signs in again.
pub(crate) async fn renew(
    State(state): State<AppState>,
    auth: Auth,
    _body: axum::body::Bytes,
) -> Result<Json<Session>, ApiError> {
    if Instant::now() >= auth.renewable_until {
        return Err(ApiError::Forbidden(
            "this session can't be renewed any more; sign in again".into(),
        ));
    }
    Ok(Json(
        start_session(&state, auth.user_id, auth.device_id, auth.renewable_until).await?,
    ))
}

async fn start_session(
    state: &AppState,
    user_id: UserId,
    device_id: DeviceId,
    renewable_until: Instant,
) -> Result<Session, ApiError> {
    let mut token = [0u8; 32];
    OsRng.fill_bytes(&mut token);
    let token_hash = hash(&token);
    {
        let mut sessions = state.sessions.write().expect("session lock poisoned");
        sessions.insert(
            token_hash,
            SessionInfo {
                user_id,
                device_id,
                expires: Instant::now() + SESSION_LIFETIME,
                renewable_until,
            },
        );
    }
    // A device removed meanwhile (removing someone, or approving their recovery) has its
    // sessions cleared after its row is gone; a session made after that clearing ends here.
    if device_key(state, device_id).await?.is_none() {
        state
            .sessions
            .write()
            .expect("session lock poisoned")
            .remove_token(&token_hash);
        return Err(ApiError::Unauthorized);
    }
    Ok(Session {
        token: URL_SAFE_NO_PAD.encode(token),
        user_id,
        expires_in_seconds: SESSION_LIFETIME.as_secs(),
    })
}

/// `POST /v1/invites` (owner only).
pub(crate) async fn create_invite(
    State(state): State<AppState>,
    auth: Auth,
    Json(request): Json<InviteRequest>,
) -> Result<Json<Invite>, ApiError> {
    check_name(&request.name)?;
    if let Some(nonce) = &request.nonce
        && nonce.as_slice().len() != NONCE_LEN
    {
        return Err(ApiError::BadRequest(format!(
            "an invite's nonce is {NONCE_LEN} bytes"
        )));
    }
    let mut tx = state.writer.begin().await?;
    require_owner(&mut tx, auth.user_id).await?;
    let mut token = [0u8; 32];
    OsRng.fill_bytes(&mut token);
    // Rows stay, used or not, so an id is never given to another invite: a list of them
    // on the owner's screen can't end up taking back someone else's.
    let expires_at: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
        "INSERT INTO invites (token_hash, name, id, created_at, expires_at, nonce)
         VALUES (?, ?, (SELECT COALESCE(MAX(id), 0) + 1 FROM invites), {NOW}, {NOW} + ?, ?)
         RETURNING expires_at"
    )))
    .bind(&hash(&token)[..])
    .bind(&request.name)
    .bind(INVITE_LASTS.as_secs() as i64)
    .bind(request.nonce.as_ref().map(Bytes::as_slice))
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(Invite {
        token: URL_SAFE_NO_PAD.encode(token),
        expires_at: Some(expires_at),
    }))
}

/// `GET /v1/invites` (owner only): the invites not used yet that still work, oldest first.
pub(crate) async fn invites(
    State(state): State<AppState>,
    auth: Auth,
) -> Result<Json<Invites>, ApiError> {
    let mut conn = state.readers.acquire().await?;
    require_owner(&mut conn, auth.user_id).await?;
    let rows: Vec<(i64, String, i64, i64)> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT id, name, created_at, expires_at FROM invites
         WHERE used = 0 AND expires_at > {NOW} ORDER BY id"
    )))
    .fetch_all(&mut *conn)
    .await?;
    Ok(Json(Invites {
        invites: rows
            .into_iter()
            .map(|(id, name, created_at, expires_at)| PendingInvite {
                id,
                name,
                created_at,
                expires_at,
            })
            .collect(),
    }))
}

/// `DELETE /v1/invites/{id}` (owner only): takes back an invite nobody has used. Its line
/// stops working at once. One already used is a person by now: removing them is
/// `DELETE /v1/users/{id}`.
pub(crate) async fn revoke_invite(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.writer.begin().await?;
    require_owner(&mut tx, auth.user_id).await?;
    let gone = sqlx::query(AssertSqlSafe(format!(
        "UPDATE invites SET used = {TAKEN_BACK} WHERE id = ? AND used = 0"
    )))
    .bind(id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    tx.commit().await?;
    if gone == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /v1/invites/accept`: registers the invitee's keys and first device. The new
/// user can sign in right away but stays unapproved until the owner checks them, or the
/// owner's app checks the proof they sent, made with the key on their invite line.
pub(crate) async fn accept_invite(
    State(state): State<AppState>,
    Json(request): Json<AcceptInviteRequest>,
) -> Result<Json<Enrolled>, ApiError> {
    let token = URL_SAFE_NO_PAD
        .decode(&request.token)
        .map_err(|_| ApiError::Forbidden("invalid invite".into()))?;
    if request
        .proof
        .as_ref()
        .is_some_and(|proof| proof.as_slice().len() != PROOF_LEN)
    {
        return Err(ApiError::BadRequest(format!(
            "an invite's proof is {PROOF_LEN} bytes"
        )));
    }
    let waiting = format!(
        "SELECT name, nonce FROM invites
         WHERE token_hash = ? AND used = 0 AND expires_at > {NOW}"
    );
    let gone = || {
        ApiError::Forbidden(
            "this invite doesn't work: it was used, revoked, or is more than seven days \
             old. Ask the owner for a new one"
                .into(),
        )
    };
    // Looked up without the writer first (see `AppState::writer`), then again with it.
    sqlx::query_as::<_, (String, Option<Vec<u8>>)>(AssertSqlSafe(waiting.as_str()))
        .bind(&hash(&token)[..])
        .fetch_optional(&state.readers)
        .await?
        .ok_or_else(gone)?;
    let mut tx = state.writer.begin().await?;
    let (name, nonce): (String, Option<Vec<u8>>) = sqlx::query_as(AssertSqlSafe(waiting.as_str()))
        .bind(&hash(&token)[..])
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(gone)?;
    check_key_storage(&mut tx, request.key_storage).await?;
    sqlx::query("UPDATE invites SET used = 1 WHERE token_hash = ?")
        .bind(&hash(&token)[..])
        .execute(&mut *tx)
        .await?;
    // Both or neither: a proof means nothing without the nonce the owner's app needs to
    // check it.
    let (nonce, proof) = nonce.zip(request.proof.map(|proof| proof.0)).unzip();
    let user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (name, encryption_key, signing_key, invite_nonce, invite_proof)
         VALUES (?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(&name)
    .bind(&request.keys.encryption.0[..])
    .bind(&request.keys.signing.0[..])
    .bind(nonce)
    .bind(proof)
    .fetch_one(&mut *tx)
    .await?;
    add_device(
        &mut tx,
        request.device_id,
        UserId(user_id),
        &request.device_key,
        &request.device_name,
        AddedWith::Invite,
        request.key_storage,
    )
    .await?;
    tx.commit().await?;
    state.caches.invalidate_directory();
    Ok(Json(Enrolled {
        user_id: UserId(user_id),
    }))
}

/// `POST /v1/users/{user_id}/approval` (owner only): stores the owner's signature over
/// the user's directory entry after checking it.
pub(crate) async fn approve(
    State(state): State<AppState>,
    auth: Auth,
    Path(user_id): Path<i64>,
    Json(request): Json<ApprovalRequest>,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.writer.begin().await?;
    let owner = require_owner(&mut tx, auth.user_id).await?;
    let mut entry = user_entry(&mut tx, UserId(user_id))
        .await?
        .ok_or(ApiError::NotFound)?;
    // Keys after a recovery are approved with the recovery, at their revision.
    if entry.revision != 0 {
        return Err(ApiError::Conflict(
            "their keys were replaced in a recovery, and were approved with it".into(),
        ));
    }
    entry.approval = Some(request.approval.clone());
    entry
        .verify(OwnerKeys::only(&owner.keys))
        .map_err(|_| ApiError::BadRequest("approval does not verify".into()))?;
    sqlx::query("UPDATE users SET approval = ? WHERE id = ?")
        .bind(request.approval.as_slice())
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    state.caches.invalidate_directory();
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /v1/recover/challenge`: a challenge for a new device to sign with the account
/// key of the account it wants to recover, plus the owner's entry for it to check first.
/// Each challenge works once. Keys no account has are refused saying why, as far as the
/// server knows.
pub(crate) async fn recovery_challenge(
    State(state): State<AppState>,
    Json(request): Json<RecoveryChallengeRequest>,
) -> Result<Json<RecoveryChallenge>, ApiError> {
    let user_id: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM users
             WHERE encryption_key = ? AND signing_key = ? AND removed_at IS NULL",
    )
    .bind(&request.keys.encryption.0[..])
    .bind(&request.keys.signing.0[..])
    .fetch_optional(&state.readers)
    .await?;
    let mut conn = state.readers.acquire().await?;
    let Some(user_id) = user_id else {
        return Err(crate::kit_changes::kit_not_in_use(&mut conn, &request.keys).await?);
    };
    if let Some(lapses) = crate::kit_changes::kit_being_replaced(&mut conn, UserId(user_id)).await?
    {
        return Err(crate::kit_changes::kit_replaced(lapses));
    }
    let owner = user_entry(&mut conn, UserId(1))
        .await?
        .ok_or_else(|| ApiError::Internal("the server has no owner".into()))?;
    let mut challenge = [0u8; 32];
    OsRng.fill_bytes(&mut challenge);
    state
        .recoveries
        .lock()
        .expect("recovery lock poisoned")
        .insert(
            challenge,
            UserId(user_id),
            Instant::now() + CHALLENGE_LIFETIME,
        );
    Ok(Json(RecoveryChallenge {
        challenge: Bytes(challenge.to_vec()),
        owner,
    }))
}

/// `POST /v1/recover`: registers a new device for an account whose key signed the
/// challenge, the device id and the device's key. Only the account secret, from a
/// recovery kit, makes that signature.
pub(crate) async fn recover(
    State(state): State<AppState>,
    wake: Option<Extension<WakeScope>>,
    Json(request): Json<RecoverRequest>,
) -> Result<Json<Enrolled>, ApiError> {
    let pending = state
        .recoveries
        .lock()
        .expect("recovery lock poisoned")
        .take(request.challenge.as_slice());
    let user = match pending {
        Some((user_id, expires)) if expires > Instant::now() => user_id,
        _ => return Err(ApiError::Unauthorized),
    };
    let message = recovery_message(
        request.challenge.as_slice(),
        request.device_id,
        &request.device_key,
    );
    // The signature is checked without the writer (see `AppState::writer`): anyone who
    // knows an account's public keys can get a challenge for it.
    let entry = {
        let mut conn = state.readers.acquire().await?;
        user_entry(&mut conn, user).await?
    }
    .ok_or(ApiError::Unauthorized)?;
    entry
        .keys
        .verify(&message, request.signature.as_slice())
        .map_err(|_| ApiError::Unauthorized)?;
    let mut tx = state.writer.begin().await?;
    // Removed, or given new keys in a recovery, since the challenge was given out: a
    // challenge isn't a way back in.
    match user_entry(&mut tx, user).await? {
        Some(now) if !now.removed && now.keys == entry.keys => {}
        _ => return Err(ApiError::Unauthorized),
    }
    if let Some(lapses) = crate::kit_changes::kit_being_replaced(&mut tx, user).await? {
        return Err(crate::kit_changes::kit_replaced(lapses));
    }
    // The owner always: with every other device lost, nobody could allow it for them.
    if user != UserId(1) {
        check_key_storage(&mut tx, request.key_storage).await?;
    }
    let removed = make_room_for_device(&mut tx, user).await?;
    // From another device only with the token of a transfer of this account whose secret
    // was claimed just now, once; otherwise the secret came from the kit, as far as anyone
    // can tell, and the account's other devices say so.
    let added_with = match request.transfer.as_deref() {
        Some(token) => {
            sqlx::query(AssertSqlSafe(format!(
                "DELETE FROM transfer_claims WHERE claimed_at < {NOW} - {TRANSFER_CLAIM_SECONDS}"
            )))
            .execute(&mut *tx)
            .await?;
            let claimed = match crate::transfers::token_hash(token) {
                Ok(hash) => {
                    sqlx::query("DELETE FROM transfer_claims WHERE token_hash = ? AND user_id = ?")
                        .bind(&hash[..])
                        .bind(user.0)
                        .execute(&mut *tx)
                        .await?
                        .rows_affected()
                        > 0
                }
                Err(_) => false,
            };
            if claimed {
                AddedWith::Device
            } else {
                AddedWith::Kit
            }
        }
        None => AddedWith::Kit,
    };
    add_device(
        &mut tx,
        request.device_id,
        user,
        &request.device_key,
        &request.device_name,
        added_with,
        request.key_storage,
    )
    .await?;
    tx.commit().await?;
    if !removed.is_empty() {
        state
            .sessions
            .write()
            .expect("session lock poisoned")
            .remove_devices(&removed);
    }
    if let Some(Extension(scope)) = wake {
        scope.set([user]);
    }
    Ok(Json(Enrolled { user_id: user }))
}

/// How many devices an account has.
pub(crate) async fn device_count(
    conn: &mut SqliteConnection,
    user: UserId,
) -> Result<i64, ApiError> {
    Ok(
        sqlx::query_scalar("SELECT COUNT(*) FROM devices WHERE user_id = ?")
            .bind(user.0)
            .fetch_one(conn)
            .await?,
    )
}

/// For a device about to be added with the account secret, which is how a Recovery Kit
/// brings an account back: at the limit, removes the account's oldest devices to make
/// room, and returns them. Someone who has lost every device can't remove old ones first,
/// so the limit mustn't lock them out. Adding a device from another one stops at the limit
/// earlier, when it starts (see `transfers::start`), saying to remove one.
async fn make_room_for_device(
    conn: &mut SqliteConnection,
    user: UserId,
) -> Result<Vec<DeviceId>, ApiError> {
    let over = device_count(conn, user).await? - MAX_DEVICES + 1;
    if over <= 0 {
        return Ok(Vec::new());
    }
    let oldest: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM devices WHERE user_id = ? ORDER BY COALESCE(added_at, 0), rowid LIMIT ?",
    )
    .bind(user.0)
    .bind(over)
    .fetch_all(&mut *conn)
    .await?;
    let mut removed = Vec::with_capacity(oldest.len());
    for id in oldest {
        sqlx::query("DELETE FROM devices WHERE id = ?")
            .bind(&id)
            .execute(&mut *conn)
            .await?;
        removed.extend(id.parse::<DeviceId>().ok());
    }
    Ok(removed)
}

/// `GET /v1/devices`: the signed-in user's devices, oldest first.
pub(crate) async fn devices(
    State(state): State<AppState>,
    auth: Auth,
) -> Result<Json<DeviceList>, ApiError> {
    let rows: Vec<DeviceRow> = sqlx::query_as(
        "SELECT id, name, added_at, added_with, key_storage FROM devices WHERE user_id = ?
         ORDER BY COALESCE(added_at, 0), rowid",
    )
    .bind(auth.user_id.0)
    .fetch_all(&state.readers)
    .await?;
    let devices = rows
        .into_iter()
        .map(|row| device_info(row, auth.device_id))
        .collect::<Result<_, ApiError>>()?;
    Ok(Json(DeviceList { devices }))
}

/// A device as `devices` stores it: id, name, when and how it was added, and how it keeps
/// its keys.
pub(crate) type DeviceRow = (String, String, Option<i64>, Option<String>, Option<String>);

pub(crate) fn device_info(
    (id, name, added_at, added_with, key_storage): DeviceRow,
    current: DeviceId,
) -> Result<DeviceInfo, ApiError> {
    let device_id: DeviceId = id
        .parse()
        .map_err(|_| ApiError::Internal("stored device id isn't a UUID".into()))?;
    Ok(DeviceInfo {
        current: device_id == current,
        device_id,
        name,
        added_at,
        added_with: added_with.as_deref().map(added_with_from),
        key_storage: key_storage.as_deref().map(key_storage_from),
    })
}

/// How many devices' copies of what they've seen an account keeps: its newest, the most
/// devices it can have.
const SEEN_COPIES_KEPT: i64 = MAX_DEVICES;

/// `PUT /v1/devices/seen`: the calling device's copy of what it has seen, in place of the
/// one it kept before (see `keystead_core::handover::SeenCopy`). The server can't open it.
/// An account keeps its devices' newest copies, also of devices since removed: a lost
/// device's is what a device set up from the Recovery Kit needs.
pub(crate) async fn put_seen_copy(
    State(state): State<AppState>,
    auth: Auth,
    Json(copy): Json<SeenCopy>,
) -> Result<StatusCode, ApiError> {
    let serialized = serde_json::to_string(&copy)?;
    let mut tx = state.writer.begin().await?;
    sqlx::query(
        "INSERT INTO seen_copies (user_id, device_id, body, saved_at)
         VALUES (?, ?, ?, CAST(strftime('%s', 'now') AS INTEGER))
         ON CONFLICT (user_id, device_id)
         DO UPDATE SET body = excluded.body, saved_at = excluded.saved_at",
    )
    .bind(auth.user_id.0)
    .bind(auth.device_id.to_string())
    .bind(serialized)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "DELETE FROM seen_copies WHERE user_id = ?1 AND device_id NOT IN (
             SELECT device_id FROM seen_copies WHERE user_id = ?1
             ORDER BY saved_at DESC LIMIT ?2)",
    )
    .bind(auth.user_id.0)
    .bind(SEEN_COPIES_KEPT)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /v1/devices/seen`: the copies the signed-in account's devices kept.
pub(crate) async fn seen_copies(
    State(state): State<AppState>,
    auth: Auth,
) -> Result<Response, ApiError> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT device_id, body FROM seen_copies WHERE user_id = ? ORDER BY saved_at DESC",
    )
    .bind(auth.user_id.0)
    .fetch_all(&state.readers)
    .await?;
    let copies = rows
        .into_iter()
        .map(|(device_id, body)| {
            Ok(DeviceSeenCopyOut {
                device_id: device_id
                    .parse()
                    .map_err(|_| ApiError::Internal("stored device id isn't a UUID".into()))?,
                copy: raw_json(body)?,
            })
        })
        .collect::<Result<_, ApiError>>()?;
    let body = serde_json::to_vec(&SeenCopiesOut { copies })?;
    Ok((
        StatusCode::OK,
        [(CONTENT_TYPE, HeaderValue::from_static("application/json"))],
        body,
    )
        .into_response())
}

/// `POST /v1/sign-out`: the device making the request removes itself. Its sessions end and
/// its key can't sign in again; the account and its other devices carry on.
///
/// Any body is read and ignored before answering. A reply sent while body bytes are still
/// arriving makes the connection close with unread data, which resets it, and the client
/// can lose the reply.
pub(crate) async fn sign_out(
    State(state): State<AppState>,
    auth: Auth,
    _body: axum::body::Bytes,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.writer.begin().await?;
    sqlx::query("DELETE FROM devices WHERE id = ? AND user_id = ?")
        .bind(auth.device_id.to_string())
        .bind(auth.user_id.0)
        .execute(&mut *tx)
        .await?;
    let (member_cancelled, owner_cancelled) =
        crate::kit_changes::forget_changes_from(&mut tx, auth.device_id).await?;
    tx.commit().await?;
    state.kit_change_device_gone(auth.device_id);
    if member_cancelled {
        state.caches.invalidate_directory();
        state.changes.wrote_all();
    } else if owner_cancelled {
        state.changes.wrote_users(&[auth.user_id]);
    }
    state
        .sessions
        .write()
        .expect("session lock poisoned")
        .remove_device(auth.device_id);
    Ok(StatusCode::NO_CONTENT)
}

/// `PUT /v1/devices/key` (0.22.0 and later): the device signed in gets a new sign-in key,
/// as when the Mac app puts it behind the same password as the account. The account signs
/// the new key, so a session token, which anyone holding it could use, can't swap in a key
/// of its own and keep signing in. Sessions already open go on.
pub(crate) async fn replace_device_key(
    State(state): State<AppState>,
    auth: Auth,
    Json(request): Json<ReplaceDeviceKeyRequest>,
) -> Result<StatusCode, ApiError> {
    request
        .device_key
        .check()
        .map_err(|_| ApiError::BadRequest("that isn't a valid device key".into()))?;
    let message = device_key_message(auth.user_id, auth.device_id, &request.device_key);
    let entry = {
        let mut conn = state.readers.acquire().await?;
        user_entry(&mut conn, auth.user_id).await?
    }
    .filter(|entry| !entry.removed)
    .ok_or(ApiError::Unauthorized)?;
    entry
        .keys
        .verify(&message, request.signature.as_slice())
        .map_err(|_| {
            ApiError::Forbidden("the account's signature doesn't cover this key".into())
        })?;
    let serialized = serde_json::to_string(&request.device_key)?;
    let mut tx = state.writer.begin().await?;
    // Given new keys in a recovery since: the signature is from keys it no longer has.
    match user_entry(&mut tx, auth.user_id).await? {
        Some(now) if !now.removed && now.keys == entry.keys => {}
        _ => return Err(ApiError::Unauthorized),
    }
    let replaced = sqlx::query("UPDATE devices SET public_key = ? WHERE id = ? AND user_id = ?")
        .bind(serialized)
        .bind(auth.device_id.to_string())
        .bind(auth.user_id.0)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if replaced == 0 {
        return Err(ApiError::NotFound);
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /v1/devices/{device_id}`: removes one of the user's other devices and ends its
/// sessions, for a lost or retired device.
pub(crate) async fn remove_device(
    State(state): State<AppState>,
    auth: Auth,
    Path(device_id): Path<DeviceId>,
) -> Result<StatusCode, ApiError> {
    if device_id == auth.device_id {
        return Err(ApiError::Conflict(
            "this is the device you're using; remove it from another one".into(),
        ));
    }
    let mut tx = state.writer.begin().await?;
    let removed = sqlx::query("DELETE FROM devices WHERE id = ? AND user_id = ?")
        .bind(device_id.to_string())
        .bind(auth.user_id.0)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if removed == 0 {
        return Err(ApiError::NotFound);
    }
    // A change of the account's kit started on that device lapses with it.
    let (member_cancelled, _) = crate::kit_changes::forget_changes_from(&mut tx, device_id).await?;
    tx.commit().await?;
    state.kit_change_device_gone(device_id);
    if member_cancelled {
        state.caches.invalidate_directory();
    } else {
        auth.wake_only(auth.user_id);
    }
    state
        .sessions
        .write()
        .expect("session lock poisoned")
        .remove_device(device_id);
    Ok(StatusCode::NO_CONTENT)
}

/// `PUT /v1/devices/{device_id}/name` (0.46.0 and later): renames one of the signed-in
/// user's devices, this one or another; any of them can already remove the others. The
/// name only tells devices apart, so nothing goes by it, and it's kept as
/// `clean_device_name` makes it so it can't disguise one device as another.
pub(crate) async fn rename_device(
    State(state): State<AppState>,
    auth: Auth,
    Path(device_id): Path<DeviceId>,
    Json(request): Json<DeviceNameRequest>,
) -> Result<StatusCode, ApiError> {
    let name = clean_device_name(&request.name);
    if name.is_empty() {
        return Err(ApiError::BadRequest("a device needs a name".into()));
    }
    check_device_name_length(&name)?;
    let renamed = sqlx::query("UPDATE devices SET name = ? WHERE id = ? AND user_id = ?")
        .bind(&name)
        .bind(device_id.to_string())
        .bind(auth.user_id.0)
        .execute(&state.writer)
        .await?
        .rows_affected();
    if renamed == 0 {
        return Err(ApiError::NotFound);
    }
    auth.wake_only(auth.user_id);
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /v1/directory`: everyone, approved or not. Clients trust only approved entries.
pub(crate) async fn directory(
    State(state): State<AppState>,
    _auth: Auth,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    Ok(state
        .caches
        .directory(&state)
        .await?
        .json
        .into_response(&headers))
}

/// Builds the serialized JSON bytes of `GET /v1/directory` and the earliest pending
/// unapproved recovery expiry timestamp from one consistent reader snapshot.
pub(crate) async fn build_directory_bytes(
    state: &AppState,
) -> Result<(Vec<u8>, Option<i64>), ApiError> {
    let mut tx = state.readers.begin().await?;
    let rows: Vec<UserRow> = sqlx::query_as(AssertSqlSafe(format!("{USER_COLUMNS} ORDER BY id")))
        .fetch_all(&mut *tx)
        .await?;
    let mut retired = all_retired(&mut tx).await?;
    let earliest_expiry: Option<i64> = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT MIN(expires_at) FROM recoveries WHERE NOT approved AND expires_at > {NOW}"
    )))
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;

    let entries = rows
        .into_iter()
        .map(|row| {
            let user_retired = retired.remove(&row.0).unwrap_or_default();
            entry_from_row(row, user_retired)
        })
        .collect::<Result<_, _>>()?;
    Ok((serde_json::to_vec(&Directory { entries })?, earliest_expiry))
}

/// `DELETE /v1/users/{user_id}` (owner only): removes someone from the team. Their devices
/// stop working at once, they leave every group and folder and lose every login shared
/// with them, and each group and folder they were in is marked for a new key. Their
/// directory entry stays, marked removed, so what they signed before still verifies.
pub(crate) async fn remove_user(
    state: State<AppState>,
    auth: Auth,
    path: Path<i64>,
) -> Result<StatusCode, ApiError> {
    remove_user_with(state, auth, path, Json(RemoveUserRequest::default())).await
}

/// `GET /v1/users/{user_id}/removal` (owner only): the folders with signed roles that
/// removing this person would leave without a manager, for the owner's app to sign
/// someone else in as one.
pub(crate) async fn removal(
    State(state): State<AppState>,
    auth: Auth,
    Path(user_id): Path<i64>,
) -> Result<Json<Removal>, ApiError> {
    let mut conn = state.readers.acquire().await?;
    require_owner(&mut conn, auth.user_id).await?;
    let managed: Vec<String> = sqlx::query_scalar(
        "SELECT folder_id FROM members WHERE user_id = ? AND role = 'manage' AND NOT pending",
    )
    .bind(user_id)
    .fetch_all(&mut *conn)
    .await?;
    let mut folders = Vec::new();
    for folder_id in managed {
        let Some(promote) = next_manager(&mut conn, &folder_id, UserId(user_id)).await? else {
            continue;
        };
        let folder_id = parse_folder(&folder_id)?;
        let entries = folder_entries(&mut conn, folder_id).await?;
        if entries.last().is_some_and(|latest| latest.roles.is_some()) {
            folders.push(ManagerlessFolder {
                folder_id,
                entries,
                promote,
            });
        }
    }
    Ok(Json(Removal {
        folders,
        signed: signed_digests(&mut conn, UserId(user_id)).await?,
    }))
}

/// Who would manage a folder if `leaving` were gone and nobody else could: whoever has
/// been in it longest and can open it. None if someone else or a group manages it, or
/// nobody else is in it.
async fn next_manager(
    conn: &mut SqliteConnection,
    folder_id: &str,
    leaving: UserId,
) -> Result<Option<UserId>, ApiError> {
    let next: Option<i64> = sqlx::query_scalar(
        "SELECT user_id FROM members
         WHERE folder_id = ?1 AND NOT pending AND user_id != ?2
           AND NOT EXISTS (SELECT 1 FROM members WHERE folder_id = ?1 AND role = 'manage'
                             AND NOT pending AND user_id != ?2)
           AND NOT EXISTS (SELECT 1 FROM folder_groups
                           WHERE folder_id = ?1 AND role = 'manage')
         ORDER BY joined_seq LIMIT 1",
    )
    .bind(folder_id)
    .bind(leaving.0)
    .fetch_optional(conn)
    .await?;
    Ok(next.map(UserId))
}

/// `POST /v1/users/{user_id}/removal` (owner only): removes someone like
/// `DELETE /v1/users/{user_id}`, with the owner's signature under the new manager of each
/// folder whose roles are signed and that they alone managed.
pub(crate) async fn remove_user_with(
    State(state): State<AppState>,
    auth: Auth,
    Path(user_id): Path<i64>,
    Json(request): Json<RemoveUserRequest>,
) -> Result<StatusCode, ApiError> {
    let user = UserId(user_id);
    let mut tx = state.writer.begin().await?;
    let owner = require_owner(&mut tx, auth.user_id).await?;
    if user == auth.user_id {
        return Err(ApiError::BadRequest("the owner can't be removed".into()));
    }
    let entry = match user_entry(&mut tx, user).await? {
        Some(entry) if !entry.removed => entry,
        // Already removed. Whatever device is still there goes too, so removing again is
        // the way to evict one that got in around the removal (possible up to 0.14.2).
        Some(_) => {
            sqlx::query("DELETE FROM devices WHERE user_id = ?")
                .bind(user.0)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            forget_sessions(&state, user);
            return Err(ApiError::NotFound);
        }
        None => return Err(ApiError::NotFound),
    };
    let (removal, signed_before) = match (&request.removal, &request.signed_before) {
        (Some(removal), Some(list)) => {
            check_removal(&owner, &entry, removal, list)?;
            (Some(removal.0.clone()), Some(serde_json::to_string(list)?))
        }
        (None, None) => (None, None),
        _ => return Err(both_or_neither()),
    };
    sqlx::query(
        "UPDATE users SET removed_at = CAST(strftime('%s', 'now') AS INTEGER), removal = ?,
                          removal_signed = ?
         WHERE id = ?",
    )
    .bind(removal)
    .bind(signed_before)
    .bind(user.0)
    .execute(&mut *tx)
    .await?;
    for table in [
        "devices",
        "recoveries",
        "personal_settings",
        "avatars",
        "seen_copies",
        "device_transfers",
        "transfer_claims",
    ] {
        sqlx::query(AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE user_id = ?"
        )))
        .bind(user.0)
        .execute(&mut *tx)
        .await?;
    }

    let groups: Vec<String> =
        sqlx::query_scalar("SELECT group_id FROM group_members WHERE user_id = ?")
            .bind(user.0)
            .fetch_all(&mut *tx)
            .await?;
    let had_groups = !groups.is_empty();
    for group_id in groups {
        leave_group_without_reconcile(&mut tx, user, parse_group(&group_id)?).await?;
    }

    let folders: Vec<String> =
        sqlx::query_scalar("SELECT folder_id FROM members WHERE user_id = ?")
            .bind(user.0)
            .fetch_all(&mut *tx)
            .await?;
    for folder_id in folders {
        let folder = parse_folder(&folder_id)?;
        leave_without_reconcile(&mut tx, user, folder).await?;
        // A folder left without a manager who can open it gets one. Where roles are
        // signed, the owner signed for who: the server's own choice wouldn't count.
        if signed_roles(&mut tx, folder).await?
            && next_manager(&mut tx, &folder_id, user).await?.is_some()
        {
            let entry = request
                .promotions
                .iter()
                .find(|entry| entry.folder_id == folder)
                .ok_or_else(|| {
                    ApiError::Conflict(
                        "they're the only manager of a folder whose roles are signed, and \
                         nobody else was signed in as one. Update Keystead and try again"
                            .into(),
                    )
                })?;
            promote(&mut tx, folder, auth.user_id, entry).await?;
            continue;
        }
        // Otherwise: whoever has been in it longest and can open it. A group that manages
        // it is a manager.
        sqlx::query(
            "UPDATE members SET role = 'manage'
             WHERE folder_id = ?1 AND NOT pending
               AND NOT EXISTS (SELECT 1 FROM members
                               WHERE folder_id = ?1 AND role = 'manage' AND NOT pending)
               AND NOT EXISTS (SELECT 1 FROM folder_groups
                               WHERE folder_id = ?1 AND role = 'manage')
               AND joined_seq = (SELECT MIN(joined_seq) FROM members
                                 WHERE folder_id = ?1 AND NOT pending)",
        )
        .bind(&folder_id)
        .execute(&mut *tx)
        .await?;
    }
    let items: Vec<String> =
        sqlx::query_scalar("SELECT item_id FROM item_access WHERE user_id = ?")
            .bind(user.0)
            .fetch_all(&mut *tx)
            .await?;
    for item_id in items {
        leave_item_without_reconcile(&mut tx, user, &item_id).await?;
        // A login outside folders that has lost its owner is managed by everyone it was
        // shared with, unless a group it's shared with manages it.
        sqlx::query(
            "UPDATE item_access SET role = 'manage'
             WHERE item_id = ?1
               AND NOT EXISTS (SELECT 1 FROM item_access WHERE item_id = ?1 AND role = 'manage')
               AND NOT EXISTS (SELECT 1 FROM item_groups WHERE item_id = ?1 AND role = 'manage')
               AND (SELECT folder_id FROM items WHERE id = ?1) IS NULL",
        )
        .bind(&item_id)
        .execute(&mut *tx)
        .await?;
    }
    // Reconcile once across all dropped groups, folders, and direct items (`O(I)` instead
    // of `O(I²)`).
    reconcile(&mut tx, user).await?;
    tx.commit().await?;
    state.caches.invalidate_directory();
    state.caches.invalidate_avatars();
    if had_groups {
        state.caches.invalidate_groups();
    }
    forget_sessions(&state, user);
    Ok(StatusCode::NO_CONTENT)
}

/// `PUT /v1/users/{user_id}/removal` (owner only): the owner's signature on the removal of
/// someone removed before removals were signed (0.32.0 and later).
pub(crate) async fn sign_removal(
    State(state): State<AppState>,
    auth: Auth,
    Path(user_id): Path<i64>,
    Json(request): Json<SignedRemoval>,
) -> Result<StatusCode, ApiError> {
    let user = UserId(user_id);
    let mut tx = state.writer.begin().await?;
    let owner = require_owner(&mut tx, auth.user_id).await?;
    let entry = match user_entry(&mut tx, user).await? {
        Some(entry) if entry.removed => entry,
        Some(_) => {
            return Err(ApiError::Conflict(
                "they're on the team: remove them instead".into(),
            ));
        }
        None => return Err(ApiError::NotFound),
    };
    check_removal(&owner, &entry, &request.removal, &request.signed_before)?;
    sqlx::query("UPDATE users SET removal = ?, removal_signed = ? WHERE id = ?")
        .bind(request.removal.0)
        .bind(serde_json::to_string(&request.signed_before)?)
        .bind(user.0)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    state.caches.invalidate_directory();
    Ok(StatusCode::NO_CONTENT)
}

/// Refuses a removal the owner didn't sign, or one of the owner, or one whose list of what
/// they had signed isn't the owner's, for their keys now, made at a removal.
fn check_removal(
    owner: &DirectoryEntry,
    removed: &DirectoryEntry,
    removal: &Bytes,
    list: &SignedBefore,
) -> Result<(), ApiError> {
    let user = removed.user_id;
    if user == owner.user_id
        || verify_removal(OwnerKeys::only(&owner.keys), user, removal).is_err()
        || !list.removal
        || list.user_id != user
        || list.revision != removed.revision
        || list.verify(OwnerKeys::only(&owner.keys)).is_err()
    {
        return Err(ApiError::BadRequest(
            "the removal, or the list of what they had signed, isn't signed by the team's \
             owner for them"
                .into(),
        ));
    }
    Ok(())
}

fn both_or_neither() -> ApiError {
    ApiError::BadRequest(
        "a removal is signed with the list of what they had signed: both or neither".into(),
    )
}

/// Makes the people an entry of the owner's names as managers the managers of a folder
/// that has none left, and stores the entry. It changes roles only, and only upwards.
async fn promote(
    conn: &mut SqliteConnection,
    folder_id: FolderId,
    owner: UserId,
    entry: &FolderEntry,
) -> Result<(), ApiError> {
    let listed = folder_members(conn, folder_id).await?;
    let mut promoted = 0;
    for member in &listed {
        match entry.member_role(member.user_id) {
            Some(role) if role == member.role => {}
            Some(Role::Manage) => {
                sqlx::query(
                    "UPDATE members SET role = 'manage'
                     WHERE folder_id = ? AND user_id = ? AND NOT pending",
                )
                .bind(folder_id.to_string())
                .bind(member.user_id.0)
                .execute(&mut *conn)
                .await?;
                promoted += 1;
            }
            _ => {
                return Err(ApiError::Conflict(
                    "the folder's roles changed; sync and try again".into(),
                ));
            }
        }
    }
    if promoted == 0 {
        return Err(ApiError::BadRequest(
            "the entry makes nobody in the folder a manager".into(),
        ));
    }
    add_role_entry(conn, folder_id, owner, Some(entry)).await
}

/// Ends a removed person's sessions, and the recovery challenges given out for their
/// account, so neither outlives the removal.
fn forget_sessions(state: &AppState, user: UserId) {
    state.kit_change_over(user);
    state
        .sessions
        .write()
        .expect("session lock poisoned")
        .remove_user(user);
    state
        .recoveries
        .lock()
        .expect("recovery lock poisoned")
        .remove_owner(user);
}

// MARK: - Recovering with the owner's help

#[derive(Deserialize)]
pub(crate) struct StartRecoveryParams {
    /// Sign out the person's devices now (0.13.0 and later).
    #[serde(default)]
    sign_out_devices: bool,
}

/// `POST /v1/users/{user_id}/recovery?sign_out_devices=true` (owner): starts helping
/// someone who lost every device and their recovery kit. Returns a one-time token to send
/// them; an earlier one stops working. With `sign_out_devices`, their devices stop working
/// at once, so a lost one that still works can't cancel the recovery or change escrow; if
/// they still have one after all, their recovery kit gets them back in.
pub(crate) async fn start_recovery(
    State(state): State<AppState>,
    auth: Auth,
    Path(user_id): Path<i64>,
    Query(params): Query<StartRecoveryParams>,
) -> Result<Json<RecoveryStarted>, ApiError> {
    let user = UserId(user_id);
    let mut tx = state.writer.begin().await?;
    require_owner(&mut tx, auth.user_id).await?;
    if user == auth.user_id {
        return Err(ApiError::BadRequest(
            "nobody can approve new keys for the owner; the owner's recovery kit is the way back"
                .into(),
        ));
    }
    let entry = user_entry(&mut tx, user).await?.ok_or(ApiError::NotFound)?;
    if entry.removed {
        return Err(ApiError::BadRequest(
            "they were removed from the team".into(),
        ));
    }
    if entry.approval.is_none() {
        return Err(ApiError::BadRequest(
            "they aren't approved yet: approve them, or invite them again".into(),
        ));
    }
    let mut token = [0u8; 32];
    OsRng.fill_bytes(&mut token);
    sqlx::query(AssertSqlSafe(format!(
        "INSERT INTO recoveries (user_id, token_hash, expires_at) VALUES (?, ?, {NOW} + ?)
         ON CONFLICT (user_id) DO UPDATE SET token_hash = excluded.token_hash,
             expires_at = excluded.expires_at, approved = 0, encryption_key = NULL,
             signing_key = NULL, device_id = NULL, device_key = NULL, device_name = NULL,
             key_storage = NULL, kit_change = 0, started_at = NULL"
    )))
    .bind(user.0)
    .bind(&hash(&token)[..])
    .bind(RECOVERY_LIFETIME_SECONDS)
    .execute(&mut *tx)
    .await?;
    if params.sign_out_devices {
        sqlx::query("DELETE FROM devices WHERE user_id = ?")
            .bind(user.0)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    // It takes the place of a change of their kit that was waiting.
    state.kit_change_over(user);
    state.caches.invalidate_directory();
    if params.sign_out_devices {
        state
            .sessions
            .write()
            .expect("session lock poisoned")
            .remove_user(user);
    }
    Ok(Json(RecoveryStarted {
        token: URL_SAFE_NO_PAD.encode(token),
    }))
}

/// `GET /v1/users/{user_id}/recovery` (owner): the recovery waiting for approval: the new
/// keys once claimed, and the person's personal key in escrow, if they turned it on.
pub(crate) async fn recovery_in_progress(
    State(state): State<AppState>,
    auth: Auth,
    Path(user_id): Path<i64>,
) -> Result<Json<RecoveryInProgress>, ApiError> {
    let mut conn = state.readers.acquire().await?;
    require_owner(&mut conn, auth.user_id).await?;
    // The new keys, if claimed, and the escrowed personal key, if any.
    type Waiting = (Option<Vec<u8>>, Option<Vec<u8>>, Option<String>, bool);
    let row: Option<Waiting> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT r.encryption_key, r.signing_key, u.escrow, r.kit_change
             FROM recoveries r JOIN users u ON u.id = r.user_id
             WHERE r.user_id = ? AND NOT r.approved AND r.expires_at > {NOW}"
    )))
    .bind(user_id)
    .fetch_optional(&mut *conn)
    .await?;
    let (encryption, signing, escrow, kit_change) = row.ok_or(ApiError::NotFound)?;
    let keys = match (encryption, signing) {
        (Some(encryption), Some(signing)) => Some(AccountPublicKeys {
            encryption: stored_key(encryption)?,
            signing: stored_key(signing)?,
        }),
        _ => None,
    };
    Ok(Json(RecoveryInProgress {
        keys,
        escrow: escrow.as_deref().map(serde_json::from_str).transpose()?,
        signed: signed_digests(&mut conn, UserId(user_id)).await?,
        kit_change,
    }))
}

/// Digests of everything `user` signed that the server holds: every login version, current
/// or in history, deleted or not, and every group, folder and share entry. Uses the indexed
/// `author_id` / `signer_id` and `sig_digest` columns without scanning or parsing `body`.
pub(crate) async fn signed_digests(
    conn: &mut SqliteConnection,
    user: UserId,
) -> Result<Vec<Bytes>, ApiError> {
    type DigestRow = (Option<Vec<u8>>, Option<String>);
    let folders: Vec<DigestRow> = sqlx::query_as(
        "SELECT sig_digest, CASE WHEN sig_digest IS NULL THEN body END
         FROM folder_entries WHERE signer_id = ?",
    )
    .bind(user.0)
    .fetch_all(&mut *conn)
    .await?;
    let shares: Vec<DigestRow> = sqlx::query_as(
        "SELECT sig_digest, CASE WHEN sig_digest IS NULL THEN body END
         FROM item_entries WHERE signer_id = ?",
    )
    .bind(user.0)
    .fetch_all(&mut *conn)
    .await?;
    let items: Vec<DigestRow> = sqlx::query_as(
        "SELECT sig_digest, CASE WHEN sig_digest IS NULL THEN body END
         FROM items WHERE author_id = ?1
         UNION ALL
         SELECT sig_digest, CASE WHEN sig_digest IS NULL THEN body END
         FROM item_history WHERE author_id = ?1",
    )
    .bind(user.0)
    .fetch_all(&mut *conn)
    .await?;
    let groups: Vec<DigestRow> = sqlx::query_as(
        "SELECT sig_digest, CASE WHEN sig_digest IS NULL THEN body END
         FROM group_entries WHERE signer_id = ?1
         UNION ALL
         SELECT sig_digest, CASE WHEN sig_digest IS NULL THEN body END
         FROM former_group_entries WHERE signer_id = ?1",
    )
    .bind(user.0)
    .fetch_all(&mut *conn)
    .await?;

    let mut digests = Vec::with_capacity(folders.len() + shares.len() + items.len() + groups.len());
    for (digest, body) in folders {
        match digest {
            Some(digest) => digests.push(Bytes(digest)),
            None => {
                if let Some(body) = body {
                    digests.push(serde_json::from_str::<FolderEntry>(&body)?.signature_digest());
                }
            }
        }
    }
    for (digest, body) in shares {
        match digest {
            Some(digest) => digests.push(Bytes(digest)),
            None => {
                if let Some(body) = body {
                    digests.push(serde_json::from_str::<ItemEntry>(&body)?.signature_digest());
                }
            }
        }
    }
    for (digest, body) in items {
        match digest {
            Some(digest) => digests.push(Bytes(digest)),
            None => {
                if let Some(body) = body {
                    digests.push(serde_json::from_str::<EncryptedItem>(&body)?.signature_digest());
                }
            }
        }
    }
    for (digest, body) in groups {
        match digest {
            Some(digest) => digests.push(Bytes(digest)),
            None => {
                if let Some(body) = body {
                    digests.push(serde_json::from_str::<GroupEntry>(&body)?.signature_digest());
                }
            }
        }
    }
    Ok(digests)
}

/// `GET /v1/users/{user_id}/retired/{revision}`: the owner's list of what someone's keys
/// at that revision had signed when they were replaced, or (0.32.0 and later) when the
/// owner removed them from the team, for anyone signed in.
pub(crate) async fn signed_before(
    State(state): State<AppState>,
    _auth: Auth,
    Path((user_id, revision)): Path<(i64, u32)>,
) -> Result<Response, ApiError> {
    let list: Option<Option<String>> = sqlx::query_scalar(
        "SELECT signed_before FROM retired_keys WHERE user_id = ? AND revision = ?",
    )
    .bind(user_id)
    .bind(revision)
    .fetch_optional(&state.readers)
    .await?;
    let list = match list.flatten() {
        Some(list) => list,
        // Their keys now, if the owner removed them with a list (0.32.0 and later).
        None => sqlx::query_scalar(
            "SELECT removal_signed FROM users
             WHERE id = ? AND revision = ? AND removed_at IS NOT NULL",
        )
        .bind(user_id)
        .bind(revision)
        .fetch_optional(&state.readers)
        .await?
        .flatten()
        .ok_or(ApiError::NotFound)?,
    };
    let _ = raw_json(list.clone())?;
    Ok((
        StatusCode::OK,
        [(CONTENT_TYPE, HeaderValue::from_static("application/json"))],
        list,
    )
        .into_response())
}

/// `DELETE /v1/users/{user_id}/recovery`: the owner, or the person on a device they still
/// have, stops a recovery that isn't approved yet.
pub(crate) async fn cancel_recovery(
    State(state): State<AppState>,
    auth: Auth,
    Path(user_id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.writer.begin().await?;
    if auth.user_id.0 != user_id {
        require_owner(&mut tx, auth.user_id).await?;
    }
    let removed = sqlx::query("DELETE FROM recoveries WHERE user_id = ? AND NOT approved")
        .bind(user_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if removed == 0 {
        return Err(ApiError::NotFound);
    }
    tx.commit().await?;
    state.kit_change_over(UserId(user_id));
    state.caches.invalidate_directory();
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /v1/recovery/claim`: the new device sends the account's new keys and its own
/// device key with the token. Nothing changes until the owner approves them; the same
/// device may send them again, but no other.
pub(crate) async fn claim_recovery(
    State(state): State<AppState>,
    wake: Option<Extension<WakeScope>>,
    Json(request): Json<ClaimRecoveryRequest>,
) -> Result<Json<RecoveryClaimed>, ApiError> {
    let token = URL_SAFE_NO_PAD
        .decode(request.token.trim())
        .map_err(|_| ApiError::Forbidden("that isn't a recovery line".into()))?;
    let device_name = clean_device_name(&request.device_name);
    check_device_name_length(&device_name)?;
    type Waiting = (i64, Option<String>, Option<Vec<u8>>);
    let waiting = format!(
        "SELECT user_id, device_id, encryption_key FROM recoveries
         WHERE token_hash = ? AND NOT approved AND expires_at > {NOW}"
    );
    let gone = || {
        ApiError::Forbidden(
            "this recovery line was cancelled, has expired or was already approved; ask the \
             owner for a new one"
                .into(),
        )
    };
    // Looked up without the writer first (see `AppState::writer`), then again with it.
    sqlx::query_as::<_, Waiting>(AssertSqlSafe(waiting.as_str()))
        .bind(&hash(&token)[..])
        .fetch_optional(&state.readers)
        .await?
        .ok_or_else(gone)?;
    let mut tx = state.writer.begin().await?;
    let (user_id, device_id, encryption): Waiting = sqlx::query_as(AssertSqlSafe(waiting.as_str()))
        .bind(&hash(&token)[..])
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(gone)?;
    check_key_storage(&mut tx, request.key_storage).await?;
    match device_id {
        Some(device_id) => {
            if device_id != request.device_id.to_string()
                || encryption.as_deref() != Some(&request.keys.encryption.0[..])
            {
                return Err(ApiError::Conflict(
                    "this recovery line was already used on another device; ask the owner to \
                     start again"
                        .into(),
                ));
            }
        }
        None => {
            let taken: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM devices WHERE id = ?)")
                    .bind(request.device_id.to_string())
                    .fetch_one(&mut *tx)
                    .await?;
            if taken {
                return Err(ApiError::Conflict("device id already registered".into()));
            }
            sqlx::query(
                "UPDATE recoveries SET encryption_key = ?, signing_key = ?, device_id = ?,
                     device_key = ?, device_name = ?, key_storage = ?
                 WHERE user_id = ?",
            )
            .bind(&request.keys.encryption.0[..])
            .bind(&request.keys.signing.0[..])
            .bind(request.device_id.to_string())
            .bind(serde_json::to_string(&request.device_key)?)
            .bind(&device_name)
            .bind(request.key_storage.and_then(key_storage_name))
            .bind(user_id)
            .execute(&mut *tx)
            .await?;
        }
    }
    let name: String = sqlx::query_scalar("SELECT name FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    state.caches.invalidate_directory();
    if let Some(Extension(scope)) = wake {
        scope.set([UserId(1), UserId(user_id)]);
    }
    Ok(Json(RecoveryClaimed {
        user_id: UserId(user_id),
        name,
    }))
}

/// `POST /v1/recovery/state`: whether the owner has approved the new keys; then the new
/// device can sign in. A cancelled or expired recovery answers 404.
pub(crate) async fn recovery_state(
    State(state): State<AppState>,
    Json(request): Json<RecoveryTokenRequest>,
) -> Result<Json<RecoveryState>, ApiError> {
    let token = URL_SAFE_NO_PAD
        .decode(request.token.trim())
        .map_err(|_| ApiError::NotFound)?;
    let approved: bool = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT approved FROM recoveries WHERE token_hash = ? AND expires_at > {NOW}"
    )))
    .bind(&hash(&token)[..])
    .fetch_optional(&state.readers)
    .await?
    .ok_or(ApiError::NotFound)?;
    Ok(Json(RecoveryState { approved }))
}

/// `POST /v1/users/{user_id}/recovery/approval` (owner): after checking the new keys'
/// fingerprint with the person, the owner approves them at the next revision. The current
/// keys are retired, kept so what they signed still verifies; the old devices stop working
/// and the new one is registered; everything the old keys could open waits for a copy for
/// the new ones, and gets new keys itself.
pub(crate) async fn approve_recovery(
    State(state): State<AppState>,
    auth: Auth,
    Path(user_id): Path<i64>,
    Json(request): Json<ApproveRecoveryRequest>,
) -> Result<StatusCode, ApiError> {
    let user = UserId(user_id);
    let mut tx = state.writer.begin().await?;
    let owner = require_owner(&mut tx, auth.user_id).await?;
    let entry = user_entry(&mut tx, user).await?.ok_or(ApiError::NotFound)?;
    type Claim = (
        Option<Vec<u8>>,
        Option<Vec<u8>>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        bool,
    );
    let claim: Option<Claim> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT encryption_key, signing_key, device_id, device_key, device_name, key_storage,
                kit_change
         FROM recoveries WHERE user_id = ? AND NOT approved AND expires_at > {NOW}"
    )))
    .bind(user.0)
    .fetch_optional(&mut *tx)
    .await?;
    let (
        Some(encryption),
        Some(signing),
        Some(device_id),
        Some(device_key),
        device_name,
        key_storage,
        kit_change,
    ) = claim.ok_or(ApiError::NotFound)?
    else {
        return Err(ApiError::Conflict(
            "they haven't used the recovery line on their new device yet".into(),
        ));
    };
    if request.revision != entry.revision + 1 {
        return Err(ApiError::Conflict(format!(
            "their keys are at revision {}; sync and try again",
            entry.revision
        )));
    }
    let old_approval = entry
        .approval
        .clone()
        .ok_or_else(|| ApiError::BadRequest("they were never approved".into()))?;
    let mut approved = entry.clone();
    approved.keys = AccountPublicKeys {
        encryption: stored_key(encryption)?,
        signing: stored_key(signing)?,
    };
    approved.revision = request.revision;
    approved.approval = Some(request.approval.clone());
    approved
        .verify(OwnerKeys::only(&owner.keys))
        .map_err(|_| ApiError::BadRequest("approval does not verify".into()))?;
    // What the old keys had signed, as the owner signed it; they verify nothing else.
    let signed = &request.signed_before;
    if signed.user_id != user || signed.revision != entry.revision {
        return Err(ApiError::BadRequest(
            "the list of what their keys signed is for other keys".into(),
        ));
    }
    signed.verify(OwnerKeys::only(&owner.keys)).map_err(|_| {
        ApiError::BadRequest("the list of what their keys signed doesn't verify".into())
    })?;
    // Everything the server holds that they signed, even since the owner's app asked: a
    // device of theirs, such as the one changing their kit, may have saved meanwhile.
    if signed_digests(&mut tx, user)
        .await?
        .iter()
        .any(|digest| !signed.contains(digest))
    {
        return Err(ApiError::Conflict(
            "they signed something since this list was made; try again".into(),
        ));
    }

    sqlx::query(
        "INSERT INTO retired_keys
             (user_id, revision, name, encryption_key, signing_key, approval, signed_before,
              escrow_consent, escrow_sequence)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(user.0)
    .bind(entry.revision)
    .bind(&entry.name)
    .bind(&entry.keys.encryption.0[..])
    .bind(&entry.keys.signing.0[..])
    .bind(old_approval.as_slice())
    .bind(serde_json::to_string(signed)?)
    // Their agreement to escrow goes with the keys that made it.
    .bind(entry.escrow_consent.as_ref().map(Bytes::as_slice))
    .bind(entry.escrow_sequence as i64)
    .execute(&mut *tx)
    .await?;
    // The escrowed personal key stays until the new device puts its own in escrow, so if
    // it never gets that far, another recovery still brings everything back.
    // After a change of their kit, the device that asked still holds the old keys, and
    // gives the account's folders and groups to the new ones itself.
    sqlx::query(
        "UPDATE users SET encryption_key = ?, signing_key = ?, approval = ?, revision = ?,
             escrow_consent = NULL, recovered_key = ?, kit_changed_device = ?
         WHERE id = ?",
    )
    .bind(&approved.keys.encryption.0[..])
    .bind(&approved.keys.signing.0[..])
    .bind(request.approval.as_slice())
    .bind(request.revision)
    .bind(
        request
            .personal_key
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?,
    )
    .bind(kit_change.then_some(device_id.as_str()))
    .bind(user.0)
    .execute(&mut *tx)
    .await?;
    let device_id: DeviceId = device_id
        .parse()
        .map_err(|_| ApiError::Internal("stored device id doesn't parse".into()))?;
    if kit_change {
        // Their own change: the device that asked stays, as it was added; their others,
        // which hold only the old secret, stop working.
        sqlx::query("DELETE FROM devices WHERE user_id = ? AND id != ?")
            .bind(user.0)
            .bind(device_id.to_string())
            .execute(&mut *tx)
            .await?;
    } else {
        sqlx::query("DELETE FROM devices WHERE user_id = ?")
            .bind(user.0)
            .execute(&mut *tx)
            .await?;
        add_device(
            &mut tx,
            device_id,
            user,
            &serde_json::from_str(&device_key)?,
            device_name.as_deref().unwrap_or_default(),
            AddedWith::Help,
            key_storage.as_deref().map(key_storage_from),
        )
        .await?;
    }
    sqlx::query("UPDATE recoveries SET approved = 1 WHERE user_id = ?")
        .bind(user.0)
        .execute(&mut *tx)
        .await?;
    // Folders in escrow open with the earlier personal key; without it they can't.
    if request.personal_key.is_none() {
        sqlx::query("DELETE FROM folder_escrow WHERE user_id = ?")
            .bind(user.0)
            .execute(&mut *tx)
            .await?;
    }
    recovered(&mut tx, user).await?;
    tx.commit().await?;
    state.kit_change_over(user);
    state.caches.invalidate_directory();
    state.caches.invalidate_groups();
    state
        .sessions
        .write()
        .expect("session lock poisoned")
        .remove_user(user);
    Ok(StatusCode::NO_CONTENT)
}

/// `PUT /v1/escrow`: this account's personal key, wrapped for the owner, so the owner can
/// bring its own logins back after a recovery, with the account's signed agreement. Not
/// for the owner's own account, and not while a recovery for it is waiting.
pub(crate) async fn put_escrow(
    State(state): State<AppState>,
    auth: Auth,
    Json(request): Json<EscrowRequest>,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.writer.begin().await?;
    if is_owner(&mut tx, auth.user_id).await? {
        return Err(ApiError::BadRequest(
            "the owner's own logins can't be in escrow; the owner's recovery kit is the way back"
                .into(),
        ));
    }
    refuse_while_recovering(&mut tx, auth.user_id).await?;
    // Escrow is wrapped for the owner's keys; while the owner hands theirs over, it would be
    // for keys about to go. The duty stays, and the next sync after the change does it.
    if crate::kit_changes::owner_changing(&mut tx).await?.is_some() {
        return Err(ApiError::Conflict(
            "the team's owner is changing their Recovery Kit; escrow waits until that's done"
                .into(),
        ));
    }
    let me = user_entry(&mut tx, auth.user_id)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    let at = (me.revision, request.sequence);
    verify_escrow_consent(&me.keys, me.user_id, at, &request.consent)
        .map_err(|_| ApiError::BadRequest("the agreement to escrow doesn't verify".into()))?;
    // Each agreement goes past the last one this account made, so one that was withdrawn
    // can't be sent again to turn escrow back on, as with a copied session token. One that
    // signs no number, from an app before 0.18.0, only until the account has numbered one.
    if request.sequence <= me.escrow_sequence && (request.sequence > 0 || me.escrow_sequence > 0) {
        return Err(ApiError::Conflict(if request.sequence == 0 {
            "this account turns escrow on with a newer Keystead; update this app".into()
        } else {
            format!(
                "this agreement to escrow is older than the last one, number {}; sync and try \
                 again",
                me.escrow_sequence
            )
        }));
    }
    sqlx::query(
        "UPDATE users SET escrow = ?, escrow_on = 1, escrow_consent = ?, escrow_revision = ?,
             escrow_sequence = ?
         WHERE id = ?",
    )
    .bind(serde_json::to_string(&request.wrapped_key)?)
    .bind(request.consent.as_slice())
    .bind(me.revision)
    .bind(request.sequence as i64)
    .bind(auth.user_id.0)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    state.caches.invalidate_directory();
    Ok(StatusCode::NO_CONTENT)
}

/// Escrow can't change while a recovery is waiting for approval: whoever has a lost device
/// could otherwise take away, or swap, what the owner is about to bring back.
pub(crate) async fn refuse_while_recovering(
    conn: &mut SqliteConnection,
    user: UserId,
) -> Result<(), ApiError> {
    let recovering: bool = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT EXISTS (SELECT 1 FROM recoveries
                        WHERE user_id = ? AND NOT approved AND expires_at > {NOW})"
    )))
    .bind(user.0)
    .fetch_one(conn)
    .await?;
    if recovering {
        return Err(ApiError::Conflict(
            "escrow can't change while a recovery of this account is waiting; cancel it first"
                .into(),
        ));
    }
    Ok(())
}

/// `DELETE /v1/escrow`: turns escrow off and forgets the escrowed key, and the folder
/// keys sealed with it. The number of the last agreement stays, for the next to go past.
pub(crate) async fn delete_escrow(
    State(state): State<AppState>,
    auth: Auth,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.writer.begin().await?;
    refuse_while_recovering(&mut tx, auth.user_id).await?;
    sqlx::query(
        "UPDATE users SET escrow = NULL, escrow_on = 0, escrow_consent = NULL WHERE id = ?",
    )
    .bind(auth.user_id.0)
    .execute(&mut *tx)
    .await?;
    // And the agreements kept with their earlier keys, or their next device after a
    // recovery would take those as still standing.
    sqlx::query("UPDATE retired_keys SET escrow_consent = NULL WHERE user_id = ?")
        .bind(auth.user_id.0)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM folder_escrow WHERE user_id = ?")
        .bind(auth.user_id.0)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    state.caches.invalidate_directory();
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn require_owner(
    conn: &mut SqliteConnection,
    user: UserId,
) -> Result<DirectoryEntry, ApiError> {
    let is_owner: bool = sqlx::query_scalar("SELECT is_owner FROM users WHERE id = ?")
        .bind(user.0)
        .fetch_optional(&mut *conn)
        .await?
        .unwrap_or(false);
    if !is_owner {
        return Err(ApiError::Forbidden("only the owner can do this".into()));
    }
    user_entry(conn, user).await?.ok_or(ApiError::NotFound)
}

/// How `devices` stores how a device keeps its keys; nothing for a way this server doesn't
/// know.
fn key_storage_name(key_storage: KeyStorage) -> Option<&'static str> {
    match key_storage {
        KeyStorage::Hardware => Some("hardware"),
        KeyStorage::Password => Some("password"),
        KeyStorage::Other => None,
    }
}

fn key_storage_from(name: &str) -> KeyStorage {
    match name {
        "hardware" => KeyStorage::Hardware,
        "password" => KeyStorage::Password,
        _ => KeyStorage::Other,
    }
}

/// Whether the team takes devices that keep their keys protected by a password alone. No,
/// until its owner says so.
pub(crate) async fn takes_software_devices(conn: &mut SqliteConnection) -> Result<bool, ApiError> {
    Ok(
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM settings WHERE name = 'software_devices')",
        )
        .fetch_one(conn)
        .await?,
    )
}

async fn take_software_devices(conn: &mut SqliteConnection, allowed: bool) -> Result<(), ApiError> {
    sqlx::query(if allowed {
        "INSERT OR IGNORE INTO settings (name, value) VALUES ('software_devices', '1')"
    } else {
        "DELETE FROM settings WHERE name = 'software_devices'"
    })
    .execute(conn)
    .await?;
    Ok(())
}

/// Refuses a device that says a password alone protects its keys, unless the team takes such.
async fn check_key_storage(
    conn: &mut SqliteConnection,
    key_storage: Option<KeyStorage>,
) -> Result<(), ApiError> {
    if key_storage == Some(KeyStorage::Password) && !takes_software_devices(conn).await? {
        return Err(ApiError::Forbidden(
            "this team doesn't take computers without a security chip (TPM). Its owner can \
             allow them"
                .into(),
        ));
    }
    Ok(())
}

/// `GET /v1/software-devices`: whether the team takes such devices, and who has one. Owner
/// only.
pub(crate) async fn software_devices(
    State(state): State<AppState>,
    auth: Auth,
) -> Result<Json<SoftwareDevices>, ApiError> {
    let mut conn = state.readers.acquire().await?;
    require_owner(&mut conn, auth.user_id).await?;
    let people: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT user_id FROM devices WHERE key_storage = 'password' ORDER BY user_id",
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(Json(SoftwareDevices {
        allowed: takes_software_devices(&mut conn).await?,
        people: people.into_iter().map(UserId).collect(),
    }))
}

/// `PUT /v1/software-devices`: takes such devices from now on, or no longer. Owner only.
pub(crate) async fn put_software_devices(
    State(state): State<AppState>,
    auth: Auth,
    Json(request): Json<SoftwareDevicesRequest>,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.writer.begin().await?;
    require_owner(&mut tx, auth.user_id).await?;
    take_software_devices(&mut tx, request.allowed).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn add_device(
    conn: &mut SqliteConnection,
    device_id: DeviceId,
    user: UserId,
    key: &DevicePublicKey,
    name: &str,
    added_with: AddedWith,
    key_storage: Option<KeyStorage>,
) -> Result<(), ApiError> {
    let name = clean_device_name(name);
    check_device_name_length(&name)?;
    let taken: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM devices WHERE id = ?)")
        .bind(device_id.to_string())
        .fetch_one(&mut *conn)
        .await?;
    if taken {
        return Err(ApiError::Conflict("device id already registered".into()));
    }
    sqlx::query(
        "INSERT INTO devices (id, user_id, public_key, name, added_at, added_with, key_storage)
         VALUES (?, ?, ?, ?, CAST(strftime('%s', 'now') AS INTEGER), ?, ?)",
    )
    .bind(device_id.to_string())
    .bind(user.0)
    .bind(serde_json::to_string(key)?)
    .bind(&name)
    .bind(added_with_name(added_with))
    .bind(key_storage.and_then(key_storage_name))
    .execute(conn)
    .await?;
    Ok(())
}

/// How `devices.added_with` stores each way a device was added.
fn added_with_name(added_with: AddedWith) -> &'static str {
    match added_with {
        AddedWith::Setup => "setup",
        AddedWith::Invite => "invite",
        AddedWith::Kit => "kit",
        AddedWith::Device => "device",
        AddedWith::Help => "help",
        AddedWith::Other => "other",
    }
}

fn added_with_from(name: &str) -> AddedWith {
    match name {
        "setup" => AddedWith::Setup,
        "invite" => AddedWith::Invite,
        "kit" => AddedWith::Kit,
        "device" => AddedWith::Device,
        "help" => AddedWith::Help,
        _ => AddedWith::Other,
    }
}

/// The account's devices added with the Recovery Kit after `device` was added (in the
/// order they were stored, for two in the same second): ones before it were there when it
/// came, and aren't news to it.
pub(crate) async fn kit_devices(
    conn: &mut SqliteConnection,
    user: UserId,
    device: DeviceId,
) -> Result<Vec<DeviceInfo>, ApiError> {
    let rows: Vec<DeviceRow> = sqlx::query_as(
        "SELECT id, name, added_at, added_with, key_storage FROM devices
         WHERE user_id = ?1 AND added_with = 'kit'
           AND (COALESCE(added_at, 0), rowid) >
               (SELECT COALESCE(added_at, 0), rowid FROM devices WHERE id = ?2)
         ORDER BY COALESCE(added_at, 0), rowid",
    )
    .bind(user.0)
    .bind(device.to_string())
    .fetch_all(&mut *conn)
    .await?;
    rows.into_iter()
        .map(|row| device_info(row, device))
        .collect()
}

/// `PUT /v1/devices/watch`: the signed-in device's check token (see `WatchTokenRequest`),
/// in place of any it had.
pub(crate) async fn put_watch_token(
    State(state): State<AppState>,
    auth: Auth,
    Json(request): Json<WatchTokenRequest>,
) -> Result<StatusCode, ApiError> {
    if request.token.as_slice().len() != 32 {
        return Err(ApiError::BadRequest("a check token is 32 bytes".into()));
    }
    let hash: [u8; 32] = Sha256::digest(request.token.as_slice()).into();
    sqlx::query("UPDATE devices SET watch_hash = ? WHERE id = ?")
        .bind(&hash[..])
        .bind(auth.device_id.to_string())
        .execute(&state.writer)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /v1/devices/kit`, with a device's check token in the `Keystead-Watch` header: the
/// account's devices added with the Recovery Kit since that device was added. Nothing
/// else: no session, and 401 for a token no device has, as after it's removed.
pub(crate) async fn kit_devices_watched(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
) -> Result<Json<KitDevices>, ApiError> {
    let token = headers
        .get(WATCH_HEADER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| URL_SAFE_NO_PAD.decode(value.trim()).ok())
        .filter(|token| token.len() == 32)
        .ok_or(ApiError::Unauthorized)?;
    let hash: [u8; 32] = Sha256::digest(&token).into();
    let mut conn = state.readers.acquire().await?;
    let found: Option<(String, i64)> =
        sqlx::query_as("SELECT id, user_id FROM devices WHERE watch_hash = ?")
            .bind(&hash[..])
            .fetch_optional(&mut *conn)
            .await?;
    let (device, user) = found.ok_or(ApiError::Unauthorized)?;
    let device: DeviceId = device
        .parse()
        .map_err(|_| ApiError::Internal("stored device id isn't a UUID".into()))?;
    let devices = kit_devices(&mut conn, UserId(user), device).await?;
    Ok(Json(KitDevices { devices }))
}

/// How long after a transfer's secret is claimed the device it went to can name it as it
/// registers, so it counts as added from another device rather than with the kit.
pub(crate) const TRANSFER_CLAIM_SECONDS: i64 = 10 * 60;

async fn device_key(
    state: &AppState,
    device_id: DeviceId,
) -> Result<Option<(UserId, DevicePublicKey)>, ApiError> {
    Ok(device_key_and_version(state, device_id)
        .await?
        .map(|(user, key, _)| (user, key)))
}

async fn device_key_and_version(
    state: &AppState,
    device_id: DeviceId,
) -> Result<Option<(UserId, DevicePublicKey, Option<String>)>, ApiError> {
    let row: Option<(i64, String, Option<String>)> =
        sqlx::query_as("SELECT user_id, public_key, app_version FROM devices WHERE id = ?")
            .bind(device_id.to_string())
            .fetch_optional(&state.readers)
            .await?;
    row.map(|(user, key, version)| Ok((UserId(user), serde_json::from_str(&key)?, version)))
        .transpose()
}

pub(crate) fn check_name(name: &str) -> Result<(), ApiError> {
    if name.trim().is_empty() || name.chars().count() > MAX_NAME_LENGTH {
        return Err(ApiError::BadRequest(format!(
            "name must be 1 to {MAX_NAME_LENGTH} characters"
        )));
    }
    Ok(())
}

/// A device's name, already through `clean_device_name`, may be empty: it's optional.
fn check_device_name_length(name: &str) -> Result<(), ApiError> {
    if name.chars().count() > MAX_NAME_LENGTH {
        return Err(ApiError::BadRequest(format!(
            "device name must be at most {MAX_NAME_LENGTH} characters"
        )));
    }
    Ok(())
}

pub(crate) fn hash(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::body::Body;
    use axum::http::Request;
    use keystead_core::keys::SoftwareDeviceKey;
    use tower::ServiceExt;

    use super::*;

    async fn renew(app: &Router, token: &str) -> (StatusCode, Option<Session>) {
        let request = Request::post("/v1/sign-in/renew")
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, serde_json::from_slice(&body).ok())
    }

    fn session<'a>(sessions: &'a mut SessionStore, token: &str) -> &'a mut SessionInfo {
        let bytes = URL_SAFE_NO_PAD.decode(token).unwrap();
        sessions.get_mut(&hash(&bytes)).unwrap()
    }

    /// Each renewed session keeps the limit set when the device signed in with its key,
    /// so renewing stops then, however often it happened; the session itself still works.
    #[tokio::test]
    async fn sessions_renew_only_until_the_limit_set_at_sign_in() {
        let path = std::env::temp_dir().join(format!(
            "keystead-renewal-limit-{}.sqlite",
            std::process::id()
        ));
        let state = AppState::open(&path).await.unwrap();
        let device_id = DeviceId::random();
        let key = serde_json::to_string(&SoftwareDeviceKey::generate().public()).unwrap();
        sqlx::query(
            "INSERT INTO users (id, name, encryption_key, signing_key) VALUES (1, 'Alice', x'', x'')",
        )
        .execute(&state.writer)
        .await
        .unwrap();
        sqlx::query("INSERT INTO devices (id, user_id, public_key) VALUES (?, 1, ?)")
            .bind(device_id.to_string())
            .bind(key)
            .execute(&state.writer)
            .await
            .unwrap();
        let app = crate::router(state.clone());

        let limit = Instant::now() + RENEWAL_LIMIT;
        let signed_in = start_session(&state, UserId(1), device_id, limit)
            .await
            .unwrap();
        let (status, renewed) = renew(&app, &signed_in.token).await;
        assert_eq!(status, StatusCode::OK);
        let renewed = renewed.unwrap();
        let (status, again) = renew(&app, &renewed.token).await;
        assert_eq!(status, StatusCode::OK);
        let again = again.unwrap();
        {
            let mut sessions = state.sessions.write().unwrap();
            assert_eq!(session(&mut sessions, &again.token).renewable_until, limit);
            // As if a day had passed since signing in.
            session(&mut sessions, &again.token).renewable_until = Instant::now();
        }
        let (status, _) = renew(&app, &again.token).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let request = Request::get("/v1/devices")
            .header(AUTHORIZATION, format!("Bearer {}", again.token))
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }
}
