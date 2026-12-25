//! Keystead server: stores and relays encrypted data for one team.
//!
//! It never holds a key that can open what it stores. It checks who may do what, keeps
//! the change feed in order and relays ciphertexts; clients do all encryption and verify
//! everything the server sends. The API is specified in `docs/format.md`.

mod accounts;
mod avatars;
mod changes;
mod error;
mod groups;
mod kit_changes;
mod settings;
mod transfers;
mod vault;

use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use axum::body::{Body, Bytes as BodyBytes};
use axum::extract::{DefaultBodyLimit, Request};
use axum::handler::Handler;
use axum::http::header::{CONTENT_TYPE, ETAG, IF_NONE_MATCH};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use keystead_core::api::Health;
use keystead_core::directory::{DirectoryEntry, InviteProof, RetiredKeys};
use keystead_core::encoding::Key32;
use keystead_core::ids::UserId;
use keystead_core::keys::AccountPublicKeys;
use rand::Rng;
use sha2::{Digest, Sha256};
use sqlx::AssertSqlSafe;
use sqlx::sqlite::{
    SqliteConnectOptions, SqliteConnection, SqliteJournalMode, SqlitePool, SqlitePoolOptions,
    SqliteSynchronous,
};

pub use error::ApiError;

const SCHEMA: &str = include_str!("schema.sql");

/// Request body limit for bulk item batches, recovery/removal signed-before lists, and
/// device handover / seen-copy uploads (16 MiB).
const BULK_BODY_LIMIT: usize = 16 * 1024 * 1024;
const DEFAULT_READERS: u32 = 24;

/// Changes to the schema since `schema.sql` (version 0.1.0), in order. A database records
/// how many it has run in SQLite's `user_version`, so each runs once, on new and existing
/// servers alike. Only ever append.
const MIGRATIONS: &[&str] = &[
    // 1 (0.2.0): device names, and when each device was added.
    "ALTER TABLE devices ADD COLUMN name TEXT NOT NULL DEFAULT '';
     ALTER TABLE devices ADD COLUMN added_at INTEGER;",
    // 2 (0.2.0): items outside folders (SQLite can't drop NOT NULL, so the table is
    // rebuilt), and who can open an item without being in its folder.
    "CREATE TABLE items_new (
         id TEXT PRIMARY KEY,
         folder_id TEXT REFERENCES folders (id),
         version INTEGER NOT NULL,
         seq INTEGER NOT NULL,
         body TEXT NOT NULL
     );
     INSERT INTO items_new (id, folder_id, version, seq, body)
         SELECT id, folder_id, version, seq, body FROM items;
     DROP TABLE items;
     ALTER TABLE items_new RENAME TO items;
     CREATE INDEX items_folder_seq ON items (folder_id, seq);
     CREATE TABLE item_access (
         user_id INTEGER NOT NULL REFERENCES users (id),
         item_id TEXT NOT NULL REFERENCES items (id),
         PRIMARY KEY (user_id, item_id)
     ) WITHOUT ROWID;",
    // 3 (0.3.0): roles; removing people from folders, logins and the team; folder keys
    // that change after someone loses access, chained so older items still open. Everyone
    // who already had access could do everything, so they become managers.
    "ALTER TABLE members ADD COLUMN role TEXT NOT NULL DEFAULT 'manage';
     ALTER TABLE item_access ADD COLUMN role TEXT NOT NULL DEFAULT 'manage';
     ALTER TABLE folders ADD COLUMN generation INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE folders ADD COLUMN needs_rekey INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE users ADD COLUMN removed_at INTEGER;
     CREATE TABLE folder_keys (
         folder_id TEXT NOT NULL REFERENCES folders (id),
         generation INTEGER NOT NULL,
         previous TEXT NOT NULL,
         PRIMARY KEY (folder_id, generation)
     ) WITHOUT ROWID;
     CREATE TABLE rekey_log (
         seq INTEGER PRIMARY KEY,
         user_id INTEGER NOT NULL,
         folder_id TEXT NOT NULL
     );
     CREATE INDEX rekey_log_user ON rekey_log (user_id, seq);
     CREATE TABLE item_leave_log (
         seq INTEGER PRIMARY KEY,
         user_id INTEGER NOT NULL,
         item_id TEXT NOT NULL
     );
     CREATE INDEX item_leave_log_user ON item_leave_log (user_id, seq);",
    // 4 (0.4.0): groups, sharing folders and items with them, and who can open what
    // whichever way, kept up to date from the rest (`vault::reconcile`). Before groups,
    // that was exactly the folder members and the people items were shared with.
    "CREATE TABLE team_groups (
         id TEXT PRIMARY KEY,
         generation INTEGER NOT NULL,
         needs_rekey INTEGER NOT NULL DEFAULT 0
     );
     CREATE TABLE group_entries (
         group_id TEXT NOT NULL REFERENCES team_groups (id),
         revision INTEGER NOT NULL,
         body TEXT NOT NULL,
         PRIMARY KEY (group_id, revision)
     ) WITHOUT ROWID;
     CREATE TABLE group_members (
         user_id INTEGER NOT NULL REFERENCES users (id),
         group_id TEXT NOT NULL REFERENCES team_groups (id),
         wrapped_secret TEXT NOT NULL,
         PRIMARY KEY (user_id, group_id)
     ) WITHOUT ROWID;
     CREATE INDEX group_members_group ON group_members (group_id);
     CREATE TABLE group_keys (
         group_id TEXT NOT NULL REFERENCES team_groups (id),
         generation INTEGER NOT NULL,
         previous TEXT NOT NULL,
         PRIMARY KEY (group_id, generation)
     ) WITHOUT ROWID;
     CREATE TABLE group_log (
         seq INTEGER PRIMARY KEY,
         user_id INTEGER NOT NULL,
         group_id TEXT NOT NULL,
         joined INTEGER NOT NULL
     );
     CREATE INDEX group_log_user ON group_log (user_id, seq);
     CREATE TABLE folder_groups (
         folder_id TEXT NOT NULL REFERENCES folders (id),
         group_id TEXT NOT NULL REFERENCES team_groups (id),
         role TEXT NOT NULL,
         group_generation INTEGER NOT NULL,
         wrapped_key TEXT NOT NULL,
         PRIMARY KEY (folder_id, group_id)
     ) WITHOUT ROWID;
     CREATE INDEX folder_groups_group ON folder_groups (group_id);
     CREATE TABLE item_groups (
         item_id TEXT NOT NULL REFERENCES items (id),
         group_id TEXT NOT NULL REFERENCES team_groups (id),
         role TEXT NOT NULL,
         PRIMARY KEY (item_id, group_id)
     ) WITHOUT ROWID;
     CREATE INDEX item_groups_group ON item_groups (group_id);
     CREATE TABLE access (
         user_id INTEGER NOT NULL,
         folder_id TEXT NOT NULL,
         joined_seq INTEGER NOT NULL,
         PRIMARY KEY (user_id, folder_id)
     ) WITHOUT ROWID;
     CREATE INDEX access_folder ON access (folder_id);
     INSERT INTO access (user_id, folder_id, joined_seq)
         SELECT user_id, folder_id, joined_seq FROM members;
     CREATE TABLE item_reach (
         user_id INTEGER NOT NULL,
         item_id TEXT NOT NULL,
         PRIMARY KEY (user_id, item_id)
     ) WITHOUT ROWID;
     INSERT INTO item_reach (user_id, item_id) SELECT user_id, item_id FROM item_access;
     CREATE TABLE item_join_log (
         seq INTEGER PRIMARY KEY,
         user_id INTEGER NOT NULL,
         item_id TEXT NOT NULL
     );
     CREATE INDEX item_join_log_user ON item_join_log (user_id, seq);",
    // 5 (0.5.0): passwords to change. Whoever loses access to an item may still know its
    // password, until a version with a new one is saved (`vault::reconcile`, `put_item`).
    // Nothing was recorded before, so it starts empty.
    "CREATE TABLE exposures (
         item_id TEXT NOT NULL,
         user_id INTEGER NOT NULL,
         since INTEGER NOT NULL,
         PRIMARY KEY (item_id, user_id)
     ) WITHOUT ROWID;",
    // 6 (0.7.0): item history. Each item's earlier versions (`vault::HISTORY_KEPT` of them)
    // and when each version was saved. Versions saved before have no time.
    "ALTER TABLE items ADD COLUMN saved_at INTEGER;
     CREATE TABLE item_history (
         item_id TEXT NOT NULL,
         version INTEGER NOT NULL,
         saved_at INTEGER,
         body TEXT NOT NULL,
         PRIMARY KEY (item_id, version)
     ) WITHOUT ROWID;",
    // 7 (0.8.0): adding a device from one the account already has (`transfers`).
    "CREATE TABLE device_transfers (
         id TEXT PRIMARY KEY,
         token_hash BLOB NOT NULL UNIQUE,
         user_id INTEGER NOT NULL REFERENCES users (id),
         expires_at INTEGER NOT NULL,
         device_name TEXT,
         transfer_key TEXT,
         wrapped_secret TEXT
     );",
    // 8 (0.12.0): moving items between folders. Members of the folder an item left are
    // told it moved, so their devices drop the copy that still says it's theirs.
    "ALTER TABLE item_leave_log ADD COLUMN moved INTEGER NOT NULL DEFAULT 0;",
    // 9 (0.13.0): recovering with the owner's help. Retired keys keep old signatures
    // checkable; copies wrapped for someone's old keys wait, pending, for new ones.
    "ALTER TABLE users ADD COLUMN revision INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE users ADD COLUMN escrow_on INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE users ADD COLUMN escrow TEXT;
     ALTER TABLE users ADD COLUMN recovered_key TEXT;
     CREATE TABLE retired_keys (
         user_id INTEGER NOT NULL REFERENCES users (id),
         revision INTEGER NOT NULL,
         name TEXT NOT NULL,
         encryption_key BLOB NOT NULL,
         signing_key BLOB NOT NULL,
         approval BLOB NOT NULL,
         PRIMARY KEY (user_id, revision)
     ) WITHOUT ROWID;
     CREATE TABLE recoveries (
         user_id INTEGER PRIMARY KEY REFERENCES users (id),
         token_hash BLOB NOT NULL UNIQUE,
         expires_at INTEGER NOT NULL,
         approved INTEGER NOT NULL DEFAULT 0,
         encryption_key BLOB,
         signing_key BLOB,
         device_id TEXT,
         device_key TEXT,
         device_name TEXT
     );
     ALTER TABLE members ADD COLUMN pending INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE group_members ADD COLUMN pending INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE item_access ADD COLUMN pending INTEGER NOT NULL DEFAULT 0;",
    // 10 (0.13.0): escrow of folders only one person can open: their key sealed with that
    // person's personal key. A copy goes when its member leaves the folder.
    "CREATE TABLE folder_escrow (
         user_id INTEGER NOT NULL,
         folder_id TEXT NOT NULL,
         generation INTEGER NOT NULL,
         sealed TEXT NOT NULL,
         PRIMARY KEY (user_id, folder_id),
         FOREIGN KEY (user_id, folder_id) REFERENCES members (user_id, folder_id)
             ON DELETE CASCADE
     ) WITHOUT ROWID;
     CREATE INDEX folder_escrow_folder ON folder_escrow (folder_id);",
    // 11 (0.13.0): what retired keys had signed when they were replaced, the owner's
    // signed list (`SignedBefore`, as JSON). They verify nothing else.
    "ALTER TABLE retired_keys ADD COLUMN signed_before TEXT;",
    // 12 (0.13.0): escrow needs the person's own signed agreement, and an escrowed personal
    // key stays until the account puts one in escrow for its current keys, so a recovery
    // the new device never finished can be done again without losing anything.
    "ALTER TABLE users ADD COLUMN escrow_consent BLOB;
     ALTER TABLE users ADD COLUMN escrow_revision INTEGER NOT NULL DEFAULT 0;",
    // 13 (0.13.0): when each item's password was last set, for password health. Items saved
    // before get the time they were last saved, which is no earlier.
    "ALTER TABLE items ADD COLUMN password_saved_at INTEGER;
     UPDATE items SET password_saved_at = saved_at;",
    // 14 (0.15.0): each folder's members, signed by its members, one entry per change.
    // Clients wrap a folder's key only for who its latest entry names. And the entries of
    // groups since deleted, which folder entries their members signed are checked against.
    // And with someone's retired keys, their agreement to escrow if it stood then: their
    // next device agrees again only on that, not on the server's say.
    "CREATE TABLE folder_entries (
         folder_id TEXT NOT NULL REFERENCES folders (id),
         revision INTEGER NOT NULL,
         body TEXT NOT NULL,
         PRIMARY KEY (folder_id, revision)
     ) WITHOUT ROWID;
     CREATE TABLE former_group_entries (
         group_id TEXT NOT NULL,
         revision INTEGER NOT NULL,
         body TEXT NOT NULL,
         PRIMARY KEY (group_id, revision)
     ) WITHOUT ROWID;
     ALTER TABLE retired_keys ADD COLUMN escrow_consent BLOB;",
    // 15 (0.16.0): invites stop working after seven days, and the owner can list the ones
    // not used yet and take one back. Ones from before get seven days from now.
    "ALTER TABLE invites ADD COLUMN id INTEGER;
     ALTER TABLE invites ADD COLUMN created_at INTEGER;
     ALTER TABLE invites ADD COLUMN expires_at INTEGER;
     UPDATE invites SET id = rowid;
     UPDATE invites SET created_at = CAST(strftime('%s', 'now') AS INTEGER),
         expires_at = CAST(strftime('%s', 'now') AS INTEGER) + 604800
     WHERE used = 0;
     CREATE UNIQUE INDEX invites_id ON invites (id);",
    // 16 (0.18.0): agreements to escrow sign a number that only goes up, kept with the
    // account (also once escrow is off) and with its retired keys.
    "ALTER TABLE users ADD COLUMN escrow_sequence INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE retired_keys ADD COLUMN escrow_sequence INTEGER NOT NULL DEFAULT 0;",
    // 17 (0.18.0): an invite's nonce, from the owner's app, and with whoever joined with
    // it, the nonce and their proof made with the invite's key, so the owner's app can
    // approve them on its own.
    "ALTER TABLE invites ADD COLUMN nonce BLOB;
     ALTER TABLE users ADD COLUMN invite_nonce BLOB;
     ALTER TABLE users ADD COLUMN invite_proof BLOB;",
    // 18 (0.19.0): indexes for what saves, syncs and Recently Deleted look up. Deleted
    // items by when they were deleted, and only those: a query uses it only if it says
    // `COALESCE(json_extract(body, '$.deleted'), 0)` exactly so. A login's direct access
    // and a folder's members, which their primary keys don't lead with. And the copies
    // people who recovered are waiting for, which every sync looks for.
    "CREATE INDEX items_deleted ON items (saved_at)
         WHERE COALESCE(json_extract(body, '$.deleted'), 0);
     CREATE INDEX item_access_item ON item_access (item_id);
     CREATE INDEX members_folder ON members (folder_id);
     CREATE INDEX members_pending ON members (folder_id) WHERE pending;
     CREATE INDEX item_access_pending ON item_access (item_id) WHERE pending;",
    // 19 (0.19.0): who reaches an item directly, by item, for the check after each save
    // (`vault::reconcile_item`).
    "CREATE INDEX item_reach_item ON item_reach (item_id);",
    // 20 (0.24.0): each person's personal settings, sealed with their personal key, for all
    // their devices: the server can't read them.
    "CREATE TABLE personal_settings (
         user_id INTEGER PRIMARY KEY REFERENCES users (id),
         version INTEGER NOT NULL,
         sealed TEXT NOT NULL
     );",
    // 21 (0.28.0): each person's picture, as they last set it and signed it: not secret,
    // as their name isn't.
    "CREATE TABLE avatars (
         user_id INTEGER PRIMARY KEY REFERENCES users (id),
         version INTEGER NOT NULL,
         body TEXT NOT NULL
     );",
    // 22 (0.32.0): the owner's signature on someone's removal from the team, and the
    // owner's list of what they had signed by then.
    "ALTER TABLE users ADD COLUMN removal BLOB;
     ALTER TABLE users ADD COLUMN removal_signed TEXT;",
    // 23 (0.32.0): what a device has seen, sealed for the new device it adds, passed on
    // with the account secret.
    "ALTER TABLE device_transfers ADD COLUMN handover TEXT;",
    // 24 (0.32.0): whom each login is shared with directly and their roles, signed by its
    // managers (see `keystead_core::shares`).
    "CREATE TABLE item_entries (
         item_id TEXT NOT NULL,
         revision INTEGER NOT NULL,
         body TEXT NOT NULL,
         PRIMARY KEY (item_id, revision)
     ) WITHOUT ROWID;",
    // 25 (0.33.0): each device's copy of what it has seen, sealed so only its account can
    // open it, for a device set up from the Recovery Kit to start from.
    "CREATE TABLE seen_copies (
         user_id INTEGER NOT NULL,
         device_id TEXT NOT NULL,
         body TEXT NOT NULL,
         saved_at INTEGER NOT NULL,
         PRIMARY KEY (user_id, device_id)
     ) WITHOUT ROWID;",
    // 26 (0.38.0): how each device was added, so the account's other devices hear about
    // one added with the Recovery Kit; and, for a few minutes after a transfer's secret is
    // claimed, the transfer, which the device it added names as it registers.
    "ALTER TABLE devices ADD COLUMN added_with TEXT;
     CREATE TABLE transfer_claims (
         token_hash BLOB PRIMARY KEY,
         user_id INTEGER NOT NULL,
         claimed_at INTEGER NOT NULL
     ) WITHOUT ROWID;",
    // 27 (0.39.0): each device's check token, as its SHA-256, which asks only which of the
    // account's devices were added with the Recovery Kit, while the device is locked.
    "ALTER TABLE devices ADD COLUMN watch_hash BLOB;
     CREATE UNIQUE INDEX devices_watch ON devices (watch_hash) WHERE watch_hash IS NOT NULL;",
    // 28 (0.40.0): changing a Recovery Kit. A member's change waits as a recovery, marked,
    // with when it started; the device that changed an account's keys, which may give the
    // account's folders and groups to the new ones itself; the owner's change while it
    // waits, and each one done, for apps to follow; and each device's app version, from
    // its last sign-in, so the owner's change waits for every device to follow it.
    "ALTER TABLE recoveries ADD COLUMN kit_change INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE recoveries ADD COLUMN started_at INTEGER;
     ALTER TABLE users ADD COLUMN kit_changed_device TEXT;
     ALTER TABLE devices ADD COLUMN app_version TEXT;
     CREATE TABLE owner_changes (
         id INTEGER PRIMARY KEY CHECK (id = 1),
         handover TEXT NOT NULL,
         device_id TEXT NOT NULL,
         started_at INTEGER NOT NULL,
         finishes_at INTEGER NOT NULL
     );
     CREATE TABLE owner_steps (
         revision INTEGER PRIMARY KEY,
         step TEXT NOT NULL
     );",
    // 29 (0.54.0): indexed metadata columns and covering indexes so sync, long-poll wait,
    // password ages, exposures, recovery/removal signature digests, and hourly tombstone
    // purges never scan or parse ciphertext JSON blobs.
    "ALTER TABLE items ADD COLUMN deleted INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE items ADD COLUMN owner_id INTEGER;
     ALTER TABLE items ADD COLUMN author_id INTEGER;
     ALTER TABLE items ADD COLUMN sig_digest BLOB;
     ALTER TABLE items ADD COLUMN history_purged INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE item_history ADD COLUMN author_id INTEGER;
     ALTER TABLE item_history ADD COLUMN sig_digest BLOB;
     ALTER TABLE folder_entries ADD COLUMN signer_id INTEGER;
     ALTER TABLE folder_entries ADD COLUMN sig_digest BLOB;
     ALTER TABLE item_entries ADD COLUMN signer_id INTEGER;
     ALTER TABLE item_entries ADD COLUMN sig_digest BLOB;
     ALTER TABLE group_entries ADD COLUMN signer_id INTEGER;
     ALTER TABLE group_entries ADD COLUMN sig_digest BLOB;
     ALTER TABLE former_group_entries ADD COLUMN signer_id INTEGER;
     ALTER TABLE former_group_entries ADD COLUMN sig_digest BLOB;
     UPDATE items SET
         deleted = CASE WHEN COALESCE(json_extract(body, '$.deleted'), 0) THEN 1 ELSE 0 END,
         owner_id = json_extract(body, '$.owner'),
         author_id = json_extract(body, '$.author'),
         history_purged = CASE
             WHEN COALESCE(json_extract(body, '$.deleted'), 0)
                  AND NOT EXISTS (SELECT 1 FROM item_history h WHERE h.item_id = items.id)
                  AND NOT EXISTS (SELECT 1 FROM exposures e WHERE e.item_id = items.id)
             THEN 1 ELSE 0 END;
     UPDATE item_history SET author_id = json_extract(body, '$.author');
     UPDATE folder_entries SET signer_id = json_extract(body, '$.signer');
     UPDATE item_entries SET signer_id = json_extract(body, '$.signer');
     UPDATE group_entries SET signer_id = json_extract(body, '$.signer');
     UPDATE former_group_entries SET signer_id = json_extract(body, '$.signer');
     DROP INDEX IF EXISTS items_deleted;
     CREATE INDEX devices_user ON devices (user_id, COALESCE(added_at, 0));
     CREATE INDEX items_folder_id ON items (folder_id, id);
     CREATE INDEX items_folder_ages ON items (folder_id, id, password_saved_at) WHERE NOT deleted;
     CREATE INDEX items_live_ages ON items (id, password_saved_at) WHERE NOT deleted;
     CREATE INDEX items_meta ON items (id, seq, folder_id);
     CREATE INDEX items_deleted_at ON items (saved_at) WHERE deleted;
     CREATE INDEX items_to_purge ON items (saved_at) WHERE deleted AND NOT history_purged;
     CREATE INDEX items_author ON items (author_id);
     CREATE INDEX items_owner ON items (owner_id) WHERE owner_id IS NOT NULL;
     CREATE INDEX item_history_author ON item_history (author_id);
     CREATE INDEX folder_entries_signer ON folder_entries (signer_id);
     CREATE INDEX item_entries_signer ON item_entries (signer_id);
     CREATE INDEX group_entries_signer ON group_entries (signer_id);
     CREATE INDEX former_group_entries_signer ON former_group_entries (signer_id);
     CREATE INDEX exposures_user ON exposures (user_id, item_id);
     CREATE INDEX device_transfers_user ON device_transfers (user_id, expires_at);
     CREATE INDEX device_transfers_expires ON device_transfers (expires_at);
     CREATE INDEX transfer_claims_claimed ON transfer_claims (claimed_at);
     CREATE INDEX recoveries_kit_device ON recoveries (device_id) WHERE kit_change AND NOT approved;
     CREATE INDEX users_keys_active ON users (encryption_key, signing_key) WHERE removed_at IS NULL;
     CREATE INDEX invites_open ON invites (id) WHERE used = 0;
     CREATE TRIGGER items_body_changed
     AFTER UPDATE OF body ON items
     WHEN NEW.body != OLD.body AND NEW.sig_digest IS OLD.sig_digest
     BEGIN
         UPDATE items SET
             deleted = CASE WHEN COALESCE(json_extract(NEW.body, '$.deleted'), 0) THEN 1 ELSE 0 END,
             owner_id = json_extract(NEW.body, '$.owner'),
             author_id = json_extract(NEW.body, '$.author'),
             sig_digest = NULL
         WHERE id = NEW.id;
     END;
     CREATE TRIGGER item_history_body_changed
     AFTER UPDATE OF body ON item_history
     WHEN NEW.body != OLD.body AND NEW.sig_digest IS OLD.sig_digest
     BEGIN
         UPDATE item_history SET
             author_id = json_extract(NEW.body, '$.author'),
             sig_digest = NULL
         WHERE item_id = NEW.item_id AND version = NEW.version;
     END;
     CREATE TRIGGER folder_entries_body_changed
     AFTER UPDATE OF body ON folder_entries
     WHEN NEW.body != OLD.body AND NEW.sig_digest IS OLD.sig_digest
     BEGIN
         UPDATE folder_entries SET
             signer_id = json_extract(NEW.body, '$.signer'),
             sig_digest = NULL
         WHERE folder_id = NEW.folder_id AND revision = NEW.revision;
     END;
     CREATE TRIGGER item_entries_body_changed
     AFTER UPDATE OF body ON item_entries
     WHEN NEW.body != OLD.body AND NEW.sig_digest IS OLD.sig_digest
     BEGIN
         UPDATE item_entries SET
             signer_id = json_extract(NEW.body, '$.signer'),
             sig_digest = NULL
         WHERE item_id = NEW.item_id AND revision = NEW.revision;
     END;
     CREATE TRIGGER group_entries_body_changed
     AFTER UPDATE OF body ON group_entries
     WHEN NEW.body != OLD.body AND NEW.sig_digest IS OLD.sig_digest
     BEGIN
         UPDATE group_entries SET
             signer_id = json_extract(NEW.body, '$.signer'),
             sig_digest = NULL
         WHERE group_id = NEW.group_id AND revision = NEW.revision;
     END;
     CREATE TRIGGER former_group_entries_body_changed
     AFTER UPDATE OF body ON former_group_entries
     WHEN NEW.body != OLD.body AND NEW.sig_digest IS OLD.sig_digest
     BEGIN
         UPDATE former_group_entries SET
             signer_id = json_extract(NEW.body, '$.signer'),
             sig_digest = NULL
         WHERE group_id = NEW.group_id AND revision = NEW.revision;
     END;",
    // 30 (0.55.0): how each device keeps its keys, as its app says, so the owner knows of
    // those protected by a password alone; also for one waiting on a recovery.
    "ALTER TABLE devices ADD COLUMN key_storage TEXT;
     ALTER TABLE recoveries ADD COLUMN key_storage TEXT;",
];

/// Pre-serialized JSON payload with its weak ETag (`W/"<raw_tag>"`) and bare `raw_tag`.
#[derive(Clone)]
pub(crate) struct CachedJson {
    pub generation: u64,
    pub raw_tag: String,
    pub weak_tag: String,
    pub etag: HeaderValue,
    pub bytes: BodyBytes,
}

impl CachedJson {
    pub(crate) fn from_bytes(generation: u64, bytes: Vec<u8>) -> Self {
        let raw_tag = content_tag(&bytes);
        let weak_tag = format!("W/\"{raw_tag}\"");
        let etag = HeaderValue::from_str(&weak_tag).expect("base64url fits in a header");
        Self {
            generation,
            raw_tag,
            weak_tag,
            etag,
            bytes: BodyBytes::from(bytes),
        }
    }

    pub(crate) fn into_response(self, headers: &HeaderMap) -> Response {
        let had = headers.get(IF_NONE_MATCH).and_then(|v| v.to_str().ok());
        if had.is_some_and(|had| names_tag(had, &self.weak_tag)) {
            return (StatusCode::NOT_MODIFIED, [(ETAG, self.etag)]).into_response();
        }
        (
            StatusCode::OK,
            [
                (CONTENT_TYPE, HeaderValue::from_static("application/json")),
                (ETAG, self.etag),
            ],
            self.bytes,
        )
            .into_response()
    }
}

#[derive(Clone)]
pub(crate) struct CachedDirectory {
    pub json: CachedJson,
    /// Unix timestamp of the earliest unapproved recovery/kit-change expiry (`None` when
    /// none is pending), so time-based expiry automatically invalidates the cached view.
    pub earliest_expiry: Option<i64>,
}

impl CachedDirectory {
    fn is_fresh(&self, generation: u64, now_unix: i64) -> bool {
        self.json.generation == generation && self.earliest_expiry.is_none_or(|exp| now_unix < exp)
    }
}

/// Shared singleflight response caches for team-wide read endpoints (`/v1/directory`,
/// `/v1/groups`, `/v1/avatars`) and `/v1/sync/wait` `team_tags`.
pub(crate) struct ResponseCaches {
    directory_gen: AtomicU64,
    directory: RwLock<Option<CachedDirectory>>,
    directory_flight: tokio::sync::Mutex<()>,

    groups_gen: AtomicU64,
    groups_approved: RwLock<Option<CachedJson>>,
    groups_empty: CachedJson,
    groups_flight: tokio::sync::Mutex<()>,

    avatars_gen: AtomicU64,
    avatars: RwLock<Option<CachedJson>>,
    avatars_flight: tokio::sync::Mutex<()>,
}

impl ResponseCaches {
    fn new() -> Self {
        let empty_groups = CachedJson::from_bytes(0, br#"{"groups":[]}"#.to_vec());
        Self {
            directory_gen: AtomicU64::new(1),
            directory: RwLock::new(None),
            directory_flight: tokio::sync::Mutex::new(()),
            groups_gen: AtomicU64::new(1),
            groups_approved: RwLock::new(None),
            groups_empty: empty_groups,
            groups_flight: tokio::sync::Mutex::new(()),
            avatars_gen: AtomicU64::new(1),
            avatars: RwLock::new(None),
            avatars_flight: tokio::sync::Mutex::new(()),
        }
    }

    pub(crate) fn invalidate_directory(&self) {
        self.directory_gen.fetch_add(1, Ordering::AcqRel);
    }

    pub(crate) fn invalidate_groups(&self) {
        self.groups_gen.fetch_add(1, Ordering::AcqRel);
    }

    pub(crate) fn invalidate_avatars(&self) {
        self.avatars_gen.fetch_add(1, Ordering::AcqRel);
    }

    pub(crate) async fn directory(&self, state: &AppState) -> Result<CachedDirectory, ApiError> {
        let now = unix_now();
        let epoch = self.directory_gen.load(Ordering::Acquire);
        if let Some(cached) = self
            .directory
            .read()
            .expect("directory cache poisoned")
            .as_ref()
            .filter(|c| c.is_fresh(epoch, now))
            .cloned()
        {
            return Ok(cached);
        }
        let _guard = self.directory_flight.lock().await;
        let now = unix_now();
        let epoch = self.directory_gen.load(Ordering::Acquire);
        if let Some(cached) = self
            .directory
            .read()
            .expect("directory cache poisoned")
            .as_ref()
            .filter(|c| c.is_fresh(epoch, now))
            .cloned()
        {
            return Ok(cached);
        }
        let (bytes, earliest_expiry) = accounts::build_directory_bytes(state).await?;
        let built = CachedDirectory {
            json: CachedJson::from_bytes(epoch, bytes),
            earliest_expiry,
        };
        let mut slot = self.directory.write().expect("directory cache poisoned");
        if self.directory_gen.load(Ordering::Acquire) == epoch {
            *slot = Some(built.clone());
        }
        Ok(built)
    }

    pub(crate) async fn groups_approved(&self, state: &AppState) -> Result<CachedJson, ApiError> {
        let epoch = self.groups_gen.load(Ordering::Acquire);
        if let Some(cached) = self
            .groups_approved
            .read()
            .expect("groups cache poisoned")
            .as_ref()
            .filter(|c| c.generation == epoch)
            .cloned()
        {
            return Ok(cached);
        }
        let _guard = self.groups_flight.lock().await;
        let epoch = self.groups_gen.load(Ordering::Acquire);
        if let Some(cached) = self
            .groups_approved
            .read()
            .expect("groups cache poisoned")
            .as_ref()
            .filter(|c| c.generation == epoch)
            .cloned()
        {
            return Ok(cached);
        }
        let bytes = groups::build_team_groups_bytes(state).await?;
        let built = CachedJson::from_bytes(epoch, bytes);
        let mut slot = self.groups_approved.write().expect("groups cache poisoned");
        if self.groups_gen.load(Ordering::Acquire) == epoch {
            *slot = Some(built.clone());
        }
        Ok(built)
    }

    pub(crate) fn groups_empty(&self) -> CachedJson {
        self.groups_empty.clone()
    }

    pub(crate) async fn avatars(&self, state: &AppState) -> Result<CachedJson, ApiError> {
        let epoch = self.avatars_gen.load(Ordering::Acquire);
        if let Some(cached) = self
            .avatars
            .read()
            .expect("avatars cache poisoned")
            .as_ref()
            .filter(|c| c.generation == epoch)
            .cloned()
        {
            return Ok(cached);
        }
        let _guard = self.avatars_flight.lock().await;
        let epoch = self.avatars_gen.load(Ordering::Acquire);
        if let Some(cached) = self
            .avatars
            .read()
            .expect("avatars cache poisoned")
            .as_ref()
            .filter(|c| c.generation == epoch)
            .cloned()
        {
            return Ok(cached);
        }
        let bytes = avatars::build_avatars_bytes(state).await?;
        let built = CachedJson::from_bytes(epoch, bytes);
        let mut slot = self.avatars.write().expect("avatars cache poisoned");
        if self.avatars_gen.load(Ordering::Acquire) == epoch {
            *slot = Some(built.clone());
        }
        Ok(built)
    }
}

/// Shared by every request. Writes go through one connection so change numbers commit in
/// order (see `prototypes/change-feed`); reads use a pool.
#[derive(Clone)]
pub struct AppState {
    /// The one connection that writes. A route anyone can call without signing in (with
    /// an invite, a recovery line, a new device's line, the setup code) checks what it
    /// was given on a reader before asking for this one, so a flood of tokens that don't
    /// work never queues ahead of people's saves.
    writer: SqlitePool,
    readers: SqlitePool,
    sessions: Arc<RwLock<accounts::SessionStore>>,
    challenges: Arc<Mutex<accounts::ChallengeStore<keystead_core::ids::DeviceId>>>,
    recoveries: Arc<Mutex<accounts::ChallengeStore<UserId>>>,
    /// Word of writes for the requests waiting for changes (`GET /v1/sync/wait`).
    changes: Arc<changes::Changes>,
    /// Pre-serialized singleflight response caches for `/v1/directory`, `/v1/groups`, and
    /// `/v1/avatars`.
    pub(crate) caches: Arc<ResponseCaches>,
    /// For each account whose Recovery Kit is being changed, the device that started it:
    /// the only one that makes changes for the account until it's done (see
    /// `kit_changes::check_writes`).
    changing_kits: Arc<Mutex<HashMap<UserId, kit_changes::Changing>>>,
    changing_kits_count: Arc<AtomicUsize>,
    /// How long the owner's change waits, in seconds: 72 hours unless set otherwise.
    owner_change_wait: i64,
}

impl AppState {
    /// Opens (or creates) the database. On a new server this also creates the one-time
    /// setup code that whoever runs it uses to claim it.
    pub async fn open(path: &Path) -> Result<Self, sqlx::Error> {
        let sync_mode = match std::env::var("KEYSTEAD_SQLITE_SYNC") {
            Ok(val) if val.trim().eq_ignore_ascii_case("normal") => SqliteSynchronous::Normal,
            _ => SqliteSynchronous::Full,
        };
        let max_readers = std::env::var("KEYSTEAD_READERS")
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
            .filter(|&n| (2..=128).contains(&n))
            .unwrap_or(DEFAULT_READERS);

        let writer_options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(sync_mode)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5))
            // Reads straight from the operating system's cache of the file, shared by every
            // connection, rather than copying each page in: this is address space, not
            // memory set aside. A bigger cache of SQLite's own (8 MB a connection, from
            // 2 MB), and sorting in memory.
            .pragma("mmap_size", "1073741824")
            .pragma("cache_size", "-8192")
            .pragma("temp_store", "memory");
        let writer = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(writer_options)
            .await?;
        sqlx::raw_sql(SCHEMA).execute(&writer).await?;
        migrate(&writer).await?;
        backfill_signature_digests(&writer).await?;
        // What SQLite knows about the tables, for its query plans: gathered now for any
        // that need it, which takes a moment at most, then kept up by `tidy`.
        sqlx::query("PRAGMA optimize = 0x10002")
            .execute(&writer)
            .await?;
        let reader_options = SqliteConnectOptions::new()
            .filename(path)
            .read_only(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(sync_mode)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5))
            .pragma("mmap_size", "1073741824")
            .pragma("cache_size", "-8192")
            .pragma("temp_store", "memory");
        // Two readers stay open through quiet hours, with what they have cached.
        let readers = SqlitePoolOptions::new()
            .max_connections(max_readers)
            .min_connections(2)
            .connect_with(reader_options)
            .await?;

        let users: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
            .fetch_one(&writer)
            .await?;
        if users == 0 {
            // A code that ran out is replaced, here at start. One from before codes ran
            // out (0.16.0) gets its day from now.
            let mut tx = writer.begin().await?;
            sqlx::query(AssertSqlSafe(format!(
                "DELETE FROM settings WHERE name IN ('setup_code', 'setup_code_expires')
                   AND EXISTS (SELECT 1 FROM settings WHERE name = 'setup_code_expires'
                               AND CAST(value AS INTEGER) <= {NOW})"
            )))
            .execute(&mut *tx)
            .await?;
            sqlx::query("INSERT OR IGNORE INTO settings (name, value) VALUES ('setup_code', ?)")
                .bind(new_setup_code())
                .execute(&mut *tx)
                .await?;
            sqlx::query(AssertSqlSafe(format!(
                "INSERT OR IGNORE INTO settings (name, value)
                 VALUES ('setup_code_expires', {NOW} + {SETUP_CODE_LASTS})"
            )))
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
        }

        let changing_kits = kit_changes::load_changing(&mut *writer.acquire().await?).await?;
        let changing_count = changing_kits.len();
        Ok(Self {
            writer,
            readers,
            sessions: Arc::default(),
            challenges: Arc::default(),
            recoveries: Arc::default(),
            changes: Arc::new(changes::Changes::new()),
            caches: Arc::new(ResponseCaches::new()),
            changing_kits: Arc::new(Mutex::new(changing_kits)),
            changing_kits_count: Arc::new(AtomicUsize::new(changing_count)),
            owner_change_wait: OWNER_CHANGE_WAIT,
        })
    }

    /// Sets how long the owner's change of their Recovery Kit waits, in seconds, instead
    /// of 72 hours: for tests, and checks on a throwaway server.
    pub fn with_owner_change_wait(mut self, seconds: i64) -> Self {
        self.owner_change_wait = seconds.max(0);
        self
    }

    /// Answers the requests waiting for changes at once, and any that come later, so the
    /// server can stop without waiting up to a minute for them. Call it on the way out.
    pub fn stop_waiting(&self) {
        self.changes.stop();
    }

    /// The setup code, until someone has used it or it has run out.
    pub async fn pending_setup_code(&self) -> Result<Option<String>, sqlx::Error> {
        sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT value FROM settings WHERE name = 'setup_code'
               AND EXISTS (SELECT 1 FROM settings WHERE name = 'setup_code_expires'
                           AND CAST(value AS INTEGER) > {NOW})"
        )))
        .fetch_optional(&self.readers)
        .await
    }

    /// Until when the setup code works, like "2026-11-27 14:05 UTC".
    pub async fn setup_code_works_until(&self) -> Result<Option<String>, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT strftime('%Y-%m-%d %H:%M UTC', CAST(value AS INTEGER), 'unixepoch')
             FROM settings WHERE name = 'setup_code_expires'",
        )
        .fetch_optional(&self.readers)
        .await
    }

    /// Housekeeping, which the server does every hour: forgets the history of logins
    /// deleted more than 30 days ago, keeps what SQLite knows about the tables up to date,
    /// and checkpoints the WAL without blocking readers. Saves and requests don't wait on it.
    pub async fn tidy(&self) -> Result<(), sqlx::Error> {
        let mut tx = self.writer.begin().await?;
        vault::purge_deleted(&mut tx).await?;
        tx.commit().await?;
        sqlx::query("PRAGMA optimize").execute(&self.writer).await?;
        sqlx::query("PRAGMA wal_checkpoint(PASSIVE)")
            .execute(&self.writer)
            .await?;
        Ok(())
    }

    /// Writes a consistent online snapshot of `source` to `destination` via SQLite's
    /// `VACUUM INTO`, without stopping the running server or dropping active sessions.
    pub async fn backup_database(source: &Path, destination: &Path) -> Result<(), sqlx::Error> {
        if destination.exists() {
            let _ = std::fs::remove_file(destination);
        }
        let options = SqliteConnectOptions::new()
            .filename(source)
            .read_only(true)
            .busy_timeout(Duration::from_secs(30));
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await?;
        let dest = destination.to_string_lossy().replace('\'', "''");
        let sql = format!("VACUUM INTO '{dest}'");
        let result = sqlx::query(AssertSqlSafe(sql)).execute(&pool).await;
        pool.close().await;
        result?;
        Ok(())
    }

    /// Clears cached team read responses and notifies waiting sync clients after an
    /// out-of-band SQLite modification (such as a test mutating the database directly).
    pub fn invalidate_caches(&self) {
        self.caches.invalidate_directory();
        self.caches.invalidate_groups();
        self.caches.invalidate_avatars();
        self.changes.wrote_all();
    }
}

/// A short tag of some content: the first 16 bytes of its SHA-256, base64url. Equal
/// content, equal tag.
pub(crate) fn content_tag(content: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(&Sha256::digest(content)[..16])
}

pub(crate) fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64)
}

pub(crate) fn raw_json(body: String) -> Result<Box<serde_json::value::RawValue>, ApiError> {
    Ok(serde_json::value::RawValue::from_string(body)?)
}

/// For per-user lists apps fetch (`GET /v1/exposures`, `GET /v1/password-ages`):
/// a tag of the answer (`ETag`), and `304 Not Modified` with no body for a client that
/// sends the tag of what it has (`If-None-Match`), so an idle sync doesn't download them
/// again (0.19.0 and later). Weak tags, as proxies that compress answers (nginx,
/// Cloudflare) drop strong ones.
async fn tagged(request: Request, next: Next) -> Response {
    let had = request
        .headers()
        .get(IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let response = next.run(request).await;
    if response.status() != StatusCode::OK {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let content = match axum::body::to_bytes(body, usize::MAX).await {
        Ok(content) => content,
        Err(error) => {
            return ApiError::Internal(format!("tagging an answer: {error}")).into_response();
        }
    };
    let tag = format!("W/\"{}\"", content_tag(&content));
    let header = HeaderValue::from_str(&tag).expect("base64url fits in a header");
    if had.as_deref().is_some_and(|had| names_tag(had, &tag)) {
        return (StatusCode::NOT_MODIFIED, [(ETAG, header)]).into_response();
    }
    parts.headers.insert(ETAG, header);
    Response::from_parts(parts, Body::from(content))
}

/// Whether an `If-None-Match` names this tag, compared weakly (RFC 9110, 13.1.2).
pub(crate) fn names_tag(had: &str, tag: &str) -> bool {
    fn opaque(tag: &str) -> &str {
        tag.trim().trim_start_matches("W/")
    }
    let target = opaque(tag);
    had.split(',')
        .any(|one| one.trim() == "*" || opaque(one) == target)
}

pub fn router(state: AppState) -> Router {
    let bulk = DefaultBodyLimit::max(BULK_BODY_LIMIT);
    Router::new()
        .route("/v1/health", get(health))
        .route("/v1/setup", post(accounts::setup))
        .route("/v1/sign-in/challenge", post(accounts::challenge))
        .route("/v1/sign-in", post(accounts::sign_in))
        .route("/v1/sign-in/renew", post(accounts::renew))
        .route(
            "/v1/invites",
            post(accounts::create_invite).get(accounts::invites),
        )
        .route("/v1/invites/{id}", delete(accounts::revoke_invite))
        .route("/v1/invites/accept", post(accounts::accept_invite))
        .route("/v1/recover/challenge", post(accounts::recovery_challenge))
        .route("/v1/recover", post(accounts::recover))
        .route("/v1/devices", get(accounts::devices))
        .route(
            "/v1/software-devices",
            get(accounts::software_devices).put(accounts::put_software_devices),
        )
        .route("/v1/devices/key", put(accounts::replace_device_key))
        .route("/v1/devices/watch", put(accounts::put_watch_token))
        .route("/v1/devices/kit", get(accounts::kit_devices_watched))
        .route(
            "/v1/devices/seen",
            get(accounts::seen_copies).put(accounts::put_seen_copy.layer(bulk)),
        )
        .route("/v1/devices/{device_id}", delete(accounts::remove_device))
        .route("/v1/devices/{device_id}/name", put(accounts::rename_device))
        .route("/v1/sign-out", post(accounts::sign_out))
        .route("/v1/users/{user_id}/approval", post(accounts::approve))
        .route("/v1/users/{user_id}", delete(accounts::remove_user))
        .route(
            "/v1/users/{user_id}/removal",
            get(accounts::removal)
                .post(accounts::remove_user_with.layer(bulk))
                .put(accounts::sign_removal.layer(bulk)),
        )
        .route(
            "/v1/users/{user_id}/recovery",
            post(accounts::start_recovery)
                .get(accounts::recovery_in_progress)
                .delete(accounts::cancel_recovery),
        )
        .route(
            "/v1/users/{user_id}/recovery/approval",
            post(accounts::approve_recovery.layer(bulk)),
        )
        .route(
            "/v1/users/{user_id}/retired/{revision}",
            get(accounts::signed_before),
        )
        .route("/v1/key-change", post(kit_changes::start_key_change))
        .route(
            "/v1/owner/key-change",
            post(kit_changes::start_owner_change)
                .get(kit_changes::owner_change_state)
                .delete(kit_changes::cancel_owner_change),
        )
        .route(
            "/v1/owner/key-change/finish",
            post(kit_changes::finish_owner_change.layer(bulk)),
        )
        .route("/v1/owner/keys", get(kit_changes::owner_chain))
        .route("/v1/recovery/claim", post(accounts::claim_recovery))
        .route("/v1/recovery/state", post(accounts::recovery_state))
        .route(
            "/v1/escrow",
            put(accounts::put_escrow).delete(accounts::delete_escrow),
        )
        .route(
            "/v1/settings",
            get(settings::settings).put(settings::put_settings),
        )
        .route("/v1/avatars", get(avatars::avatars))
        .route("/v1/avatar", put(avatars::put_avatar))
        .route("/v1/directory", get(accounts::directory))
        .route("/v1/device-transfers", post(transfers::start))
        .route("/v1/device-transfers/join", post(transfers::join))
        .route("/v1/device-transfers/claim", post(transfers::claim))
        .route(
            "/v1/device-transfers/{id}",
            get(transfers::state).delete(transfers::cancel),
        )
        .route(
            "/v1/device-transfers/{id}/secret",
            put(transfers::send_secret.layer(bulk)),
        )
        .route("/v1/folders", post(vault::create_folder))
        .route("/v1/folders/{folder_id}", delete(vault::delete_folder))
        .route(
            "/v1/folders/{folder_id}/members",
            post(vault::add_member).get(vault::members),
        )
        .route(
            "/v1/folders/{folder_id}/members/{user_id}",
            put(vault::set_member_role).delete(vault::remove_member),
        )
        .route(
            "/v1/folders/{folder_id}/members/{user_id}/key",
            put(vault::restore_folder_key),
        )
        .route("/v1/folders/{folder_id}/rekey", post(vault::rekey))
        .route(
            "/v1/folders/{folder_id}/entries",
            put(vault::put_first_folder_entry),
        )
        .route(
            "/v1/folders/{folder_id}/escrow",
            put(vault::put_folder_escrow),
        )
        .route(
            "/v1/folders/{folder_id}/groups",
            post(vault::add_folder_group),
        )
        .route(
            "/v1/folders/{folder_id}/groups/{group_id}",
            put(vault::set_folder_group_role).delete(vault::remove_folder_group),
        )
        .route("/v1/groups", post(groups::create_group).get(groups::groups))
        .route(
            "/v1/groups/{group_id}",
            put(groups::update_group).delete(groups::delete_group),
        )
        .route(
            "/v1/groups/{group_id}/members",
            post(groups::add_group_member),
        )
        .route(
            "/v1/groups/{group_id}/members/{user_id}",
            delete(groups::remove_group_member),
        )
        .route("/v1/groups/{group_id}/rekey", post(groups::rekey_group))
        .route(
            "/v1/groups/{group_id}/members/{user_id}/secret",
            put(groups::restore_group_secret),
        )
        .route("/v1/items", post(vault::put_items.layer(bulk)))
        .route("/v1/items/{item_id}", put(vault::put_item))
        .route("/v1/items/{item_id}/people", get(vault::item_people))
        .route("/v1/items/{item_id}/history", get(vault::item_history))
        .route("/v1/items/{item_id}/entries", put(vault::put_item_entry))
        .route(
            "/v1/items/{item_id}/people/{user_id}",
            put(vault::set_item_role),
        )
        .route(
            "/v1/items/{item_id}/groups/{group_id}",
            put(vault::set_item_group_role),
        )
        .route(
            "/v1/items/{item_id}/exposures/{user_id}",
            delete(vault::dismiss_exposure),
        )
        .route(
            "/v1/exposures",
            get(vault::exposures.layer(middleware::from_fn(tagged))),
        )
        .route(
            "/v1/password-ages",
            get(vault::password_ages.layer(middleware::from_fn(tagged))),
        )
        .route("/v1/deleted", get(vault::deleted_items))
        .route("/v1/deleted/purge", post(vault::purge_items))
        .route("/v1/deleted/{item_id}", delete(vault::purge_item))
        .route("/v1/sync", get(vault::sync))
        .route("/v1/sync/wait", get(changes::wait))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            changes::note_writes,
        ))
        .with_state(state)
}

async fn health(
    axum::extract::State(state): axum::extract::State<AppState>,
) -> Result<Json<Health>, ApiError> {
    let mut conn = state.readers.acquire().await?;
    Ok(Json(Health {
        status: "ok".into(),
        version: keystead_core::VERSION.into(),
        item_format: keystead_core::items::ITEM_FORMAT,
        membership: 3,
        escrow: 2,
        invite_keys: true,
        settings: true,
        avatars: true,
        key_changes: true,
        device_names: true,
        software_devices: Some(accounts::takes_software_devices(&mut conn).await?),
    }))
}

/// How long the owner's change of their Recovery Kit waits before it takes effect: long
/// enough to notice one the owner didn't start over a weekend, and cancel it.
const OWNER_CHANGE_WAIT: i64 = 72 * 60 * 60;

/// How long a setup code works. A server is claimed right after it's first started, so a
/// code still lying in an old log, or a server left unclaimed, isn't a way to own it for
/// good. Restarting an unclaimed server whose code ran out makes a new one.
const SETUP_CODE_LASTS: i64 = 24 * 60 * 60;
const NOW: &str = "CAST(strftime('%s', 'now') AS INTEGER)";

/// Twelve characters in three groups, from an alphabet without look-alikes (about 60 bits).
fn new_setup_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut rng = rand::thread_rng();
    (0..3)
        .map(|_| {
            (0..4)
                .map(|_| ALPHABET[rng.gen_range(0..ALPHABET.len())] as char)
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("-")
}

/// Runs the migrations this database hasn't had yet, each in its own transaction.
async fn migrate(writer: &SqlitePool) -> Result<(), sqlx::Error> {
    let applied: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(writer)
        .await?;
    let applied = usize::try_from(applied).unwrap_or(0);
    for (index, migration) in MIGRATIONS.iter().enumerate().skip(applied) {
        let mut tx = writer.begin().await?;
        sqlx::raw_sql(*migration).execute(&mut *tx).await?;
        let version = format!("PRAGMA user_version = {}", index + 1);
        sqlx::raw_sql(AssertSqlSafe(version))
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
    }
    Ok(())
}

fn decode_sig_digest(sig_b64: &str) -> Option<[u8; 32]> {
    let bytes = URL_SAFE_NO_PAD.decode(sig_b64.trim()).ok()?;
    Some(Sha256::digest(&bytes).into())
}

/// Populates `sig_digest` for any existing rows upgraded from pre-0.54.0 databases where
/// SQLite's built-in functions couldn't compute SHA-256 directly. Runs once on upgrade;
/// fresh or already-backfilled databases exit after a single fast `EXISTS` check.
async fn backfill_signature_digests(writer: &SqlitePool) -> Result<(), sqlx::Error> {
    let any_missing: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM items WHERE sig_digest IS NULL)
             OR EXISTS (SELECT 1 FROM item_history WHERE sig_digest IS NULL)
             OR EXISTS (SELECT 1 FROM folder_entries WHERE sig_digest IS NULL)
             OR EXISTS (SELECT 1 FROM item_entries WHERE sig_digest IS NULL)
             OR EXISTS (SELECT 1 FROM group_entries WHERE sig_digest IS NULL)
             OR EXISTS (SELECT 1 FROM former_group_entries WHERE sig_digest IS NULL)",
    )
    .fetch_one(writer)
    .await?;
    if !any_missing {
        return Ok(());
    }

    let mut tx = writer.begin().await?;
    let items: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT id, json_extract(body, '$.signature') FROM items WHERE sig_digest IS NULL",
    )
    .fetch_all(&mut *tx)
    .await?;
    for (id, sig) in items {
        if let Some(digest) = sig.as_deref().and_then(decode_sig_digest) {
            sqlx::query("UPDATE items SET sig_digest = ? WHERE id = ?")
                .bind(&digest[..])
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
    }

    for (table, key_col) in [
        ("item_history", "item_id"),
        ("folder_entries", "folder_id"),
        ("item_entries", "item_id"),
        ("group_entries", "group_id"),
        ("former_group_entries", "group_id"),
    ] {
        let num_col = if table == "item_history" {
            "version"
        } else {
            "revision"
        };
        let select = format!(
            "SELECT {key_col}, {num_col}, json_extract(body, '$.signature')
             FROM {table} WHERE sig_digest IS NULL"
        );
        let update =
            format!("UPDATE {table} SET sig_digest = ? WHERE {key_col} = ? AND {num_col} = ?");
        let rows: Vec<(String, i64, Option<String>)> = sqlx::query_as(AssertSqlSafe(select))
            .fetch_all(&mut *tx)
            .await?;
        for (id, num, sig) in rows {
            if let Some(digest) = sig.as_deref().and_then(decode_sig_digest) {
                sqlx::query(AssertSqlSafe(update.as_str()))
                    .bind(&digest[..])
                    .bind(id)
                    .bind(num)
                    .execute(&mut *tx)
                    .await?;
            }
        }
    }
    tx.commit().await?;
    Ok(())
}

/// The next change number: one more than the last, and never behind the clock, in
/// milliseconds since 1970 (0.17.0 and later). A server restored from a backup then goes
/// on from now, past every number a device saw before the restore, instead of handing out
/// the same numbers again for other changes, which devices would skip.
async fn next_seq(conn: &mut SqliteConnection) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "UPDATE feed_counter
         SET last_seq = MAX(last_seq + 1,
                            CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER))
         WHERE id = 1 RETURNING last_seq",
    )
    .fetch_one(conn)
    .await
}

/// Allocates `count` consecutive change numbers in one statement, identical to calling
/// [`next_seq`] `count` times in sequence.
pub(crate) async fn next_seqs(
    conn: &mut SqliteConnection,
    count: usize,
) -> Result<RangeInclusive<i64>, sqlx::Error> {
    let count = i64::try_from(count.max(1)).unwrap_or(1);
    let end: i64 = sqlx::query_scalar(
        "UPDATE feed_counter
         SET last_seq = MAX(last_seq + ?1,
                            CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER) + ?1 - 1)
         WHERE id = 1 RETURNING last_seq",
    )
    .bind(count)
    .fetch_one(conn)
    .await?;
    Ok((end - count + 1)..=end)
}

type UserRow = (
    i64,
    String,
    Vec<u8>,
    Vec<u8>,
    Option<Vec<u8>>,
    bool,
    u32,
    bool,
    Option<Vec<u8>>,
    i64,
    i64,
    Option<Vec<u8>>,
    Option<Vec<u8>>,
    Option<Vec<u8>>,
);

const USER_COLUMNS: &str = "SELECT id, name, encryption_key, signing_key, approval, \
                            removed_at IS NOT NULL, revision, escrow_on, escrow_consent, \
                            escrow_sequence, \
                            COALESCE((SELECT 1 + r.kit_change FROM recoveries r \
                                      WHERE r.user_id = users.id AND NOT r.approved \
                                      AND r.expires_at > CAST(strftime('%s', 'now') AS INTEGER)), \
                                     0), \
                            CASE WHEN approval IS NULL AND removed_at IS NULL \
                                 THEN invite_nonce END, \
                            CASE WHEN approval IS NULL AND removed_at IS NULL \
                                 THEN invite_proof END, \
                            CASE WHEN removed_at IS NOT NULL THEN removal END \
                            FROM users";

type RetiredRow = (
    i64,
    u32,
    String,
    Vec<u8>,
    Vec<u8>,
    Vec<u8>,
    Option<Vec<u8>>,
    i64,
);

async fn user_entry(
    conn: &mut SqliteConnection,
    user: UserId,
) -> Result<Option<DirectoryEntry>, ApiError> {
    let row: Option<UserRow> =
        sqlx::query_as(AssertSqlSafe(format!("{USER_COLUMNS} WHERE id = ?")))
            .bind(user.0)
            .fetch_optional(&mut *conn)
            .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let retired: Vec<RetiredRow> = sqlx::query_as(
        "SELECT user_id, revision, name, encryption_key, signing_key, approval, escrow_consent,
                escrow_sequence
         FROM retired_keys WHERE user_id = ? ORDER BY revision",
    )
    .bind(user.0)
    .fetch_all(conn)
    .await?;
    entry_from_row(row, retired).map(Some)
}

/// Everyone's retired keys, by user.
async fn all_retired(
    conn: &mut SqliteConnection,
) -> Result<HashMap<i64, Vec<RetiredRow>>, ApiError> {
    let rows: Vec<RetiredRow> = sqlx::query_as(
        "SELECT user_id, revision, name, encryption_key, signing_key, approval, escrow_consent,
                escrow_sequence
         FROM retired_keys ORDER BY user_id, revision",
    )
    .fetch_all(conn)
    .await?;
    let mut by_user: HashMap<i64, Vec<RetiredRow>> = HashMap::new();
    for row in rows {
        by_user.entry(row.0).or_default().push(row);
    }
    Ok(by_user)
}

fn stored_key(bytes: Vec<u8>) -> Result<Key32, ApiError> {
    let bytes: [u8; 32] = bytes
        .try_into()
        .map_err(|_| ApiError::Internal("stored key has the wrong length".into()))?;
    Ok(Key32(bytes))
}

fn entry_from_row(
    (
        id,
        name,
        encryption,
        signing,
        approval,
        removed,
        revision,
        escrow,
        escrow_consent,
        escrow_sequence,
        waiting,
        invite_nonce,
        invite_proof,
        removal,
    ): UserRow,
    retired: Vec<RetiredRow>,
) -> Result<DirectoryEntry, ApiError> {
    Ok(DirectoryEntry {
        user_id: UserId(id),
        name,
        keys: AccountPublicKeys {
            encryption: stored_key(encryption)?,
            signing: stored_key(signing)?,
        },
        approval: approval.map(Into::into),
        removed,
        removal: removal.map(Into::into),
        revision,
        retired: retired
            .into_iter()
            .map(
                |(_, revision, name, encryption, signing, approval, consent, sequence)| {
                    Ok(RetiredKeys {
                        revision,
                        name,
                        keys: AccountPublicKeys {
                            encryption: stored_key(encryption)?,
                            signing: stored_key(signing)?,
                        },
                        approval: approval.into(),
                        escrow_consent: consent.map(Into::into),
                        escrow_sequence: sequence as u64,
                    })
                },
            )
            .collect::<Result<_, ApiError>>()?,
        escrow,
        escrow_consent: escrow_consent.map(Into::into),
        escrow_sequence: escrow_sequence as u64,
        recovering: waiting > 0,
        kit_change: waiting == 2,
        invite: invite_nonce
            .zip(invite_proof)
            .map(|(nonce, proof)| InviteProof {
                nonce: nonce.into(),
                proof: proof.into(),
            }),
    })
}
