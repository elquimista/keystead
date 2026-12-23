//! Waiting for changes (0.31.0 and later): `GET /v1/sync/wait` answers as soon as a sync
//! would bring the caller something new, or after a while if nothing does, so apps sync
//! when something changes instead of every few minutes.
//!
//! Sync-relevant writes wake either the specific users whose view/feed may have changed
//! (`WakeScope`) or all waiting tasks (`note_writes`). Non-sync housekeeping routes
//! (`PUT /v1/devices/seen`, device transfers, polling POSTs, invite management) never wake
//! waiting tasks.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Json;
use axum::extract::{Query, Request, State};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::Response;
use keystead_core::api::WaitAnswer;
use keystead_core::ids::{DeviceId, UserId};
use rand::Rng;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::accounts::Auth;
use crate::error::ApiError;
use crate::settings::settings_tag;
use crate::vault::{exposures_for_user, feed_moved, is_approved, last_page_tag};
use crate::{AppState, content_tag, unix_now};

/// How long a request waits unless it asks for less, and at most: under the 60 seconds
/// nginx and many proxies give a server to answer, with time to check once more at the end.
const DEFAULT_WAIT_MIN_MS: u64 = 45_000;
const DEFAULT_WAIT_MAX_MS: u64 = 52_000;
const MAX_WAIT: u64 = 55;
/// After a write, how long the requests waiting let the writes that come with it land
/// (an import in batches, a folder deleted login by login) before checking, so a burst
/// is one answer, jittered to spread wakeups across readers.
const SETTLE_MIN_MS: u64 = 200;
const SETTLE_MAX_MS: u64 = 400;
/// Requests one device may have waiting at once. An app waits with one; another may be
/// left over from just before it locked and unlocked again.
const WAITS_PER_DEVICE: usize = 4;

/// Optional per-request narrowing of which `UserId`s a write affects. Extracted via
/// [`Auth`] so handlers can call `auth.wake_only(...)` or `auth.wake_users(...)` without
/// changing return signatures, and ignored automatically if the request fails.
#[derive(Clone, Default)]
pub(crate) struct WakeScope(Arc<Mutex<Option<Vec<UserId>>>>);

impl WakeScope {
    pub(crate) fn set(&self, users: impl IntoIterator<Item = UserId>) {
        *self.0.lock().expect("wake scope lock poisoned") = Some(users.into_iter().collect());
    }

    fn take(&self) -> Option<Vec<UserId>> {
        self.0.lock().expect("wake scope lock poisoned").take()
    }
}

/// What the requests waiting share: word of team-wide writes and per-user writes.
pub(crate) struct Changes {
    global: watch::Sender<Writes>,
    users: Mutex<HashMap<UserId, watch::Sender<u64>>>,
    waiting: Mutex<HashMap<DeviceId, usize>>,
}

#[derive(Clone, Copy, Default)]
struct Writes {
    count: u64,
    /// The server is stopping: whoever is waiting is answered at once.
    stopping: bool,
}

/// Tags of the lists everyone approved gets the same.
struct TeamTags {
    directory: String,
    earliest_recovery_expiry: Option<i64>,
    groups_approved: String,
    groups_empty: String,
    avatars: String,
}

impl Changes {
    pub(crate) fn new() -> Self {
        Self {
            global: watch::channel(Writes::default()).0,
            users: Mutex::default(),
            waiting: Mutex::default(),
        }
    }

    /// Answers every request waiting, and any that comes later, at once, so the server can
    /// stop without waiting for them.
    pub(crate) fn stop(&self) {
        self.global.send_modify(|writes| writes.stopping = true);
    }

    pub(crate) fn wrote_all(&self) {
        self.global
            .send_modify(|writes| writes.count = writes.count.wrapping_add(1));
    }

    pub(crate) fn wrote_users(&self, affected: &[UserId]) {
        if affected.is_empty() {
            return;
        }
        let users = self.users.lock().expect("user wake lock poisoned");
        for user in affected {
            if let Some(tx) = users.get(user) {
                tx.send_modify(|count| *count = count.wrapping_add(1));
            }
        }
    }

    fn subscribe_user(&self, user: UserId) -> watch::Receiver<u64> {
        let mut users = self.users.lock().expect("user wake lock poisoned");
        users
            .entry(user)
            .or_insert_with(|| watch::channel(0).0)
            .subscribe()
    }

    fn cleanup_user(&self, user: UserId) {
        let mut users = self.users.lock().expect("user wake lock poisoned");
        if users
            .get(&user)
            .is_some_and(|sender| sender.receiver_count() == 0)
        {
            users.remove(&user);
        }
    }

    fn take_slot(self: &Arc<Self>, device: DeviceId, user: UserId) -> Result<Slot, ApiError> {
        let mut waiting = self.waiting.lock().expect("waiting lock poisoned");
        let count = waiting.entry(device).or_default();
        if *count >= WAITS_PER_DEVICE {
            return Err(ApiError::TooMany(format!(
                "a device can wait for changes {WAITS_PER_DEVICE} times at once"
            )));
        }
        *count += 1;
        Ok(Slot {
            changes: self.clone(),
            device,
            user,
        })
    }

    async fn team_tags(&self, state: &AppState) -> Result<TeamTags, ApiError> {
        let directory = state.caches.directory(state).await?;
        let avatars = state.caches.avatars(state).await?;
        let groups_approved = state.caches.groups_approved(state).await?;
        let groups_empty = state.caches.groups_empty();
        Ok(TeamTags {
            directory: directory.json.raw_tag,
            earliest_recovery_expiry: directory.earliest_expiry,
            groups_approved: groups_approved.raw_tag,
            groups_empty: groups_empty.raw_tag,
            avatars: avatars.raw_tag,
        })
    }
}

/// A request's place among those its device has waiting, given back when it ends.
struct Slot {
    changes: Arc<Changes>,
    device: DeviceId,
    user: UserId,
}

impl Drop for Slot {
    fn drop(&mut self) {
        {
            let mut waiting = self.changes.waiting.lock().expect("waiting lock poisoned");
            if let Some(count) = waiting.get_mut(&self.device) {
                *count -= 1;
                if *count == 0 {
                    waiting.remove(&self.device);
                }
            }
        }
        self.changes.cleanup_user(self.user);
    }
}

fn is_non_sync_write(path: &str) -> bool {
    path.starts_with("/v1/sign-in")
        || path == "/v1/sign-out"
        || path == "/v1/devices/seen"
        || path == "/v1/devices/watch"
        || path == "/v1/devices/key"
        || path.starts_with("/v1/device-transfers")
        || path == "/v1/recover/challenge"
        || path == "/v1/recovery/state"
        || path == "/v1/invites"
        || (path.starts_with("/v1/invites/") && path != "/v1/invites/accept")
}

/// Wakes waiting requests after sync-relevant writes succeed, scoping to specific users
/// when the handler recorded a [`WakeScope`].
pub(crate) async fn note_writes(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    let is_write = !matches!(*request.method(), Method::GET | Method::HEAD);
    if !is_write {
        return next.run(request).await;
    }
    let path = request.uri().path().to_owned();
    let notifies = !is_non_sync_write(&path);
    let scope = WakeScope::default();
    if notifies {
        request.extensions_mut().insert(scope.clone());
    }
    let response = next.run(request).await;
    if response.status().is_success() {
        // Defensive invalidation safety net alongside in-handler invalidations.
        if path == "/v1/avatar" {
            state.caches.invalidate_avatars();
        } else if path.starts_with("/v1/groups") {
            state.caches.invalidate_groups();
        } else if path == "/v1/setup"
            || path == "/v1/invites/accept"
            || path.starts_with("/v1/users/")
            || path == "/v1/key-change"
            || path.starts_with("/v1/owner/key-change")
            || path == "/v1/escrow"
            || path == "/v1/recovery/claim"
        {
            state.caches.invalidate_directory();
        }
        if notifies {
            match scope.take() {
                Some(users) => state.changes.wrote_users(&users),
                None => state.changes.wrote_all(),
            }
        }
    }
    response
}

#[derive(Deserialize)]
pub(crate) struct WaitParams {
    /// Where the caller's change feed stands: their last sync's cursor.
    cursor: i64,
    /// The `view` of the last answer whose changes the caller has since synced. Without
    /// one, the answer comes at once, as a change.
    view: Option<String>,
    /// How long to wait, in seconds.
    seconds: Option<u64>,
}

/// `GET /v1/sync/wait?cursor=N&view=V&seconds=S`: answers as soon as a sync would bring the
/// caller something new: an entry in their change feed past `cursor`, or anything else a
/// sync fetches for them differing from `view`. Otherwise answers after `seconds` that
/// nothing did.
pub(crate) async fn wait(
    State(state): State<AppState>,
    auth: Auth,
    Query(params): Query<WaitParams>,
) -> Result<Json<WaitAnswer>, ApiError> {
    let _slot = state.changes.take_slot(auth.device_id, auth.user_id)?;
    // Subscribe before the first check so any concurrent write is observed.
    let mut global_rx = state.changes.global.subscribe();
    let mut user_rx = state.changes.subscribe_user(auth.user_id);
    let wait_duration = match params.seconds {
        Some(seconds) => Duration::from_secs(seconds.clamp(1, MAX_WAIT)),
        None => Duration::from_millis(
            rand::thread_rng().gen_range(DEFAULT_WAIT_MIN_MS..=DEFAULT_WAIT_MAX_MS),
        ),
    };
    let until = Instant::now() + wait_duration;
    loop {
        let seen_global = *global_rx.borrow_and_update();
        let _seen_user = *user_rx.borrow_and_update();
        let (now, earliest_expiry) = view_and_expiry(&state, &auth).await?;
        let changed = if params.view.as_deref() != Some(now.as_str()) {
            true
        } else {
            let mut conn = state.readers.acquire().await?;
            feed_moved(&mut conn, auth.user_id, params.cursor).await?
        };
        if changed || seen_global.stopping || Instant::now() >= until {
            return Ok(Json(WaitAnswer { changed, view: now }));
        }
        let woke = tokio::select! {
            res = global_rx.changed() => match res {
                Ok(()) => true,
                Err(_) => return Ok(Json(WaitAnswer { changed: false, view: now })),
            },
            res = user_rx.changed() => match res {
                Ok(()) => true,
                Err(_) => return Ok(Json(WaitAnswer { changed: false, view: now })),
            },
            () = tokio::time::sleep_until(until) => false,
        };
        if woke {
            if global_rx.borrow().stopping {
                return Ok(Json(WaitAnswer {
                    changed: false,
                    view: now,
                }));
            }
            let settle =
                Duration::from_millis(rand::thread_rng().gen_range(SETTLE_MIN_MS..=SETTLE_MAX_MS));
            tokio::select! {
                () = tokio::time::sleep(settle) => {}
                _ = global_rx.wait_for(|w| w.stopping) => {
                    return Ok(Json(WaitAnswer {
                        changed: false,
                        view: now,
                    }));
                }
            }
        } else {
            // Timed out with no wake signal: only a pending recovery running out can alter
            // `view()` by wall-clock time alone. Skip the duplicate re-evaluation when
            // none expired.
            let recovery_expired = earliest_expiry.is_some_and(|exp| unix_now() >= exp);
            if !recovery_expired
                && !global_rx.has_changed().unwrap_or(false)
                && !user_rx.has_changed().unwrap_or(false)
            {
                return Ok(Json(WaitAnswer {
                    changed: false,
                    view: now,
                }));
            }
        }
    }
}

/// A tag of everything a sync fetches for this user besides their change feed: the
/// directory, groups, passwords to change, their settings, everyone's pictures, and what
/// the feed's last page tells them — evaluated over a single reader connection.
async fn view_and_expiry(state: &AppState, auth: &Auth) -> Result<(String, Option<i64>), ApiError> {
    let team = state.changes.team_tags(state).await?;
    let mut conn = state.readers.acquire().await?;
    let exposures = tag(&exposures_for_user(&mut conn, auth.user_id).await?)?;
    let settings = settings_tag(&mut conn, auth.user_id).await?;
    let groups_tag = if is_approved(&mut conn, auth.user_id).await? {
        team.groups_approved
    } else {
        team.groups_empty
    };
    let page = last_page_tag(&mut conn, auth.user_id, auth.device_id).await?;
    drop(conn);
    let all = [
        team.directory,
        groups_tag,
        exposures,
        settings,
        team.avatars,
        page,
    ];
    Ok((
        content_tag(all.join(" ").as_bytes()),
        team.earliest_recovery_expiry,
    ))
}

fn tag(value: &impl Serialize) -> Result<String, ApiError> {
    Ok(content_tag(&serde_json::to_vec(value)?))
}
