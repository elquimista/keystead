//! Waiting for changes (0.31.0 and later): `GET /v1/sync/wait` answers as soon as a sync
//! would bring the caller something new, or after a while if nothing does, so apps sync
//! when something changes instead of every few minutes.
//!
//! Every write that works wakes the requests waiting (`note_writes`). Each then checks
//! whether anything its caller sees has changed: their change feed past the cursor they
//! sent, or a tag of everything else a sync fetches for them (`view`). A change somewhere
//! they can't see doesn't answer them, so waiting tells nobody when others are busy.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Json;
use axum::extract::{Query, Request, State};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::Response;
use keystead_core::api::{Groups, WaitAnswer};
use keystead_core::ids::DeviceId;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::accounts::{Auth, directory};
use crate::avatars::avatars;
use crate::error::ApiError;
use crate::groups::team_groups;
use crate::settings::settings;
use crate::vault::{exposures, feed_moved, is_approved, last_page_tag};
use crate::{AppState, content_tag};

/// How long a request waits unless it asks for less, and at most: under the 60 seconds
/// nginx and many proxies give a server to answer, with time to check once more at the end.
const DEFAULT_WAIT: u64 = 50;
const MAX_WAIT: u64 = 55;
/// After a write, how long the requests waiting let the writes that come with it land
/// (an import in batches, a folder deleted login by login) before checking, so a burst
/// is one answer.
const SETTLE: Duration = Duration::from_millis(250);
/// Requests one device may have waiting at once. An app waits with one; another may be
/// left over from just before it locked and unlocked again.
const WAITS_PER_DEVICE: usize = 4;
/// How long the team's lists, the same for everyone, are tagged once for all the requests
/// waiting, while nothing is written. Some change with time alone (a recovery running out).
const TEAM_TAGS_KEPT: Duration = Duration::from_secs(30);

/// What the requests waiting share: word of each write, and the team's lists' tags.
pub(crate) struct Changes {
    writes: watch::Sender<Writes>,
    waiting: Mutex<HashMap<DeviceId, usize>>,
    team: Mutex<Option<TeamTags>>,
}

#[derive(Clone, Copy, Default)]
struct Writes {
    count: u64,
    /// The server is stopping: whoever is waiting is answered at once.
    stopping: bool,
}

/// Tags of the lists everyone approved gets the same, after `writes` writes.
#[derive(Clone)]
struct TeamTags {
    writes: u64,
    at: Instant,
    directory: String,
    groups: String,
    avatars: String,
}

impl Changes {
    pub(crate) fn new() -> Self {
        Self {
            writes: watch::channel(Writes::default()).0,
            waiting: Mutex::default(),
            team: Mutex::default(),
        }
    }

    /// Answers every request waiting, and any that comes later, at once, so the server can
    /// stop without waiting for them.
    pub(crate) fn stop(&self) {
        self.writes.send_modify(|writes| writes.stopping = true);
    }

    fn wrote(&self) {
        self.writes
            .send_modify(|writes| writes.count = writes.count.wrapping_add(1));
    }

    fn take_slot(self: &Arc<Self>, device: DeviceId) -> Result<Slot, ApiError> {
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
        })
    }

    async fn team_tags(
        &self,
        state: &AppState,
        auth: Auth,
        writes: u64,
    ) -> Result<TeamTags, ApiError> {
        let kept = self.team.lock().expect("team tags lock poisoned").clone();
        if let Some(tags) =
            kept.filter(|tags| tags.writes == writes && tags.at.elapsed() < TEAM_TAGS_KEPT)
        {
            return Ok(tags);
        }
        // One connection at a time: a request holding one while it asks for another could
        // wait for ever with others doing the same.
        let directory = tag(&directory(State(state.clone()), auth).await?.0)?;
        let avatars = tag(&avatars(State(state.clone()), auth).await?.0)?;
        let groups = tag(&team_groups(&mut *state.readers.acquire().await?).await?)?;
        let tags = TeamTags {
            writes,
            at: Instant::now(),
            directory,
            groups,
            avatars,
        };
        *self.team.lock().expect("team tags lock poisoned") = Some(tags.clone());
        Ok(tags)
    }
}

/// A request's place among those its device has waiting, given back when it ends.
struct Slot {
    changes: Arc<Changes>,
    device: DeviceId,
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut waiting = self.changes.waiting.lock().expect("waiting lock poisoned");
        if let Some(count) = waiting.get_mut(&self.device) {
            *count -= 1;
            if *count == 0 {
                waiting.remove(&self.device);
            }
        }
    }
}

/// Wakes the requests waiting after each write that worked: any request but a GET answered
/// with success. Signing in and out change nothing a sync brings, so they don't. Some
/// other writes don't either; the requests check, and go on waiting.
pub(crate) async fn note_writes(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    let writes = !matches!(*request.method(), Method::GET | Method::HEAD)
        && !path.starts_with("/v1/sign-in")
        && path != "/v1/sign-out";
    let response = next.run(request).await;
    if writes && response.status().is_success() {
        state.changes.wrote();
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
    let _slot = state.changes.take_slot(auth.device_id)?;
    // Before the first check, so a write during it is seen.
    let mut writes = state.changes.writes.subscribe();
    let seconds = params.seconds.unwrap_or(DEFAULT_WAIT).clamp(1, MAX_WAIT);
    let until = Instant::now() + Duration::from_secs(seconds);
    loop {
        let seen = *writes.borrow_and_update();
        let now = view(&state, auth, seen.count).await?;
        let mut conn = state.readers.acquire().await?;
        let changed = params.view.as_deref() != Some(now.as_str())
            || feed_moved(&mut conn, auth.user_id, params.cursor).await?;
        drop(conn);
        if changed || seen.stopping || Instant::now() >= until {
            return Ok(Json(WaitAnswer { changed, view: now }));
        }
        match tokio::time::timeout_at(until, writes.changed()).await {
            Ok(Ok(())) => tokio::time::sleep(SETTLE).await,
            // The server is going away.
            Ok(Err(_)) => return Ok(Json(WaitAnswer { changed, view: now })),
            // Time's up: checked once more, for what changes with time alone.
            Err(_) => {}
        }
    }
}

/// A tag of everything a sync fetches for this user besides their change feed: the
/// directory, groups, passwords to change, their settings, everyone's pictures, and what
/// the feed's last page tells them.
async fn view(state: &AppState, auth: Auth, writes: u64) -> Result<String, ApiError> {
    let team = state.changes.team_tags(state, auth, writes).await?;
    let exposures = tag(&exposures(State(state.clone()), auth).await?.0)?;
    let settings = tag(&settings(State(state.clone()), auth).await?.0)?;
    let mut conn = state.readers.acquire().await?;
    // What `GET /v1/groups` gives someone not approved.
    let groups_tag = if is_approved(&mut conn, auth.user_id).await? {
        team.groups
    } else {
        tag(&Groups {
            groups: Vec::new(),
            former: Vec::new(),
        })?
    };
    let page = last_page_tag(&mut conn, auth.user_id, auth.device_id).await?;
    let all = [
        team.directory,
        groups_tag,
        exposures,
        settings,
        team.avatars,
        page,
    ];
    Ok(content_tag(all.join(" ").as_bytes()))
}

fn tag(value: &impl Serialize) -> Result<String, ApiError> {
    Ok(content_tag(&serde_json::to_vec(value)?))
}
