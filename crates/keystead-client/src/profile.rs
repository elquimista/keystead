//! The profile: everything a device keeps about its account except secrets. That's the
//! server, the pinned owner keys, the feed cursor, and the encrypted copy of folders,
//! items, groups and the directory. Stored as `profile.json`, the same on every platform.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{Context, Result, bail};
use keystead_core::api::{DeviceInfo, Exposure, GroupInfo, KeyLink, Role, Roles, ViaGroup};
use keystead_core::avatars::Avatar;
use keystead_core::directory::{DirectoryEntry, EarlierOwnerKeys, OwnerKeys, SignedBefore};
use keystead_core::encoding::{Bytes, Key32};
use keystead_core::folders::{FolderEntry, verify_folder_entries};
use keystead_core::groups::{GroupEntry, GroupKeyring, verify_entries_with};
use keystead_core::handover::Handover;
use keystead_core::ids::{DeviceId, FolderId, GroupId, ItemId, UserId};
use keystead_core::items::{EncryptedItem, FolderInfo, Sealed};
use keystead_core::keys::{
    AccountKeys, AccountPublicKeys, CheckedSignatures, FolderKey, WrappedKey,
};
use keystead_core::shares::{ItemEntry, verify_item_entries};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

thread_local! {
    /// Set only while `Profile::save` streams `profile.json`, after `avatars.json` has been
    /// written beside it, so in-memory `serde_json::to_string(&profile)` continues to
    /// round-trip `avatars` unchanged.
    static OMIT_PROFILE_AVATARS: Cell<bool> = const { Cell::new(false) };
}

struct OmitAvatarsGuard;

impl OmitAvatarsGuard {
    fn enter() -> Self {
        OMIT_PROFILE_AVATARS.with(|flag| flag.set(true));
        Self
    }
}

impl Drop for OmitAvatarsGuard {
    fn drop(&mut self) {
        OMIT_PROFILE_AVATARS.with(|flag| flag.set(false));
    }
}

fn skip_profile_avatars(avatars: &[Avatar]) -> bool {
    avatars.is_empty() || OMIT_PROFILE_AVATARS.with(Cell::get)
}

pub(crate) fn label_path(path: &Path) -> PathBuf {
    if path.file_name().is_some_and(|name| name == "profile.json") {
        path.with_file_name("label.json")
    } else {
        let mut os = path.as_os_str().to_os_string();
        os.push(".label.json");
        PathBuf::from(os)
    }
}

pub(crate) fn avatars_path(path: &Path) -> PathBuf {
    if path.file_name().is_some_and(|name| name == "profile.json") {
        path.with_file_name("avatars.json")
    } else {
        let mut os = path.as_os_str().to_os_string();
        os.push(".avatars.json");
        PathBuf::from(os)
    }
}

#[derive(Serialize)]
struct StoredLabel<'a> {
    name: &'a str,
    server: &'a str,
    user_id: UserId,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    kit_devices_known: &'a BTreeSet<DeviceId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    watch_token: &'a Option<Bytes>,
    #[serde(skip_serializing_if = "Bytes::is_empty")]
    avatar: &'a Bytes,
}

#[derive(Deserialize)]
struct StoredLabelOwned {
    name: String,
    server: String,
    #[serde(default)]
    kit_devices_known: BTreeSet<DeviceId>,
    #[serde(default)]
    watch_token: Option<Bytes>,
    #[serde(default)]
    avatar: Bytes,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct IndexStamp {
    epoch: u64,
    dir_ptr: usize,
    dir_len: usize,
    owner_revision: u32,
    earlier_owners_len: usize,
    key_revisions_len: usize,
    removals_len: usize,
    signed_before_len: usize,
    team_groups_ptr: usize,
    team_groups_len: usize,
    former_groups_ptr: usize,
    former_groups_len: usize,
    folders_len: usize,
    outside_folders_len: usize,
}

struct VerifiedGroup {
    team_index: Option<usize>,
    latest_index: usize,
    current_members: HashSet<UserId>,
    ever_members: HashSet<UserId>,
}

struct ProfileIndex {
    stamp: IndexStamp,
    directory_by_id: HashMap<UserId, usize>,
    trusted_users: HashMap<UserId, usize>,
    retired_by_user: HashMap<UserId, Vec<usize>>,
    signed_before_by_key: HashMap<(UserId, u32), usize>,
    groups: OnceLock<HashMap<GroupId, VerifiedGroup>>,
    folder_roles_ever: Mutex<HashMap<(FolderId, UserId), Option<Role>>>,
}

/// See [`Profile::watch_label`].
pub struct WatchLabel {
    pub server: String,
    pub known: BTreeSet<DeviceId>,
    /// None until an unlocked sync gave the device one.
    pub token: Option<Bytes>,
}

/// [`Profile::item_role`] for many items, with the role lists as maps
/// ([`Profile::role_lookup`]).
pub struct RoleLookup<'a> {
    profile: &'a Profile,
    folders: HashMap<FolderId, Role>,
    items: HashMap<ItemId, Role>,
}

impl RoleLookup<'_> {
    pub fn item_role(&self, item: &EncryptedItem) -> Role {
        self.profile.role_from(
            item,
            |folder_id| {
                self.folders
                    .get(&folder_id)
                    .copied()
                    .unwrap_or_else(Role::before_roles)
            },
            |item_id| self.items.get(&item_id).copied(),
        )
    }
}

/// The owner is always the server's first user.
pub const OWNER: UserId = UserId(1);

/// The most earlier personal keys a device keeps after recoveries: a server could send any
/// key wrapped for this account, and a few are plenty.
pub const MAX_RECOVERED_KEYS: usize = 8;

#[derive(Serialize, Deserialize)]
pub struct FolderRecord {
    pub info: Sealed,
    /// The folder's current key, wrapped for this account, or for a group it's in.
    pub wrapped_key: WrappedKey,
    /// Which key that is: 0 at first, one more each time someone loses access.
    #[serde(default)]
    pub generation: u32,
    /// Each older key, sealed with the one after it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chain: Vec<KeyLink>,
    /// Set when `wrapped_key` is wrapped for a group's key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_group: Option<ViaGroup>,
    /// Who is in the folder, as its members signed it, oldest entry first and checked.
    /// Empty for a folder nobody has signed for yet (made before 0.15.0).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<FolderEntry>,
}

impl FolderRecord {
    /// The folder's key of an earlier `generation`, opened through the chain from the
    /// current one.
    pub fn key_at(
        &self,
        keys: &AccountKeys,
        groups: &GroupKeyring,
        folder_id: FolderId,
        generation: u32,
    ) -> Result<FolderKey> {
        let mut key = self.open_key(keys, groups, folder_id)?;
        let mut by_gen: Option<HashMap<u32, &Sealed>> = None;
        let mut at = self.generation;
        while at > generation {
            let direct = at
                .checked_sub(1)
                .and_then(|idx| self.chain.get(idx as usize))
                .filter(|link| link.generation == at)
                .map(|link| &link.previous);
            let sealed = match direct {
                Some(previous) => previous,
                None => by_gen
                    .get_or_insert_with(|| {
                        self.chain
                            .iter()
                            .map(|link| (link.generation, &link.previous))
                            .collect()
                    })
                    .get(&at)
                    .copied()
                    .context("the folder's key chain is missing a link")?,
            };
            key = key.open_previous(sealed, folder_id, at)?;
            at -= 1;
        }
        if at != generation {
            bail!("the folder hasn't had that key yet");
        }
        Ok(key)
    }

    /// The folder's current key, through this account or the group it came through.
    pub fn open_key(
        &self,
        keys: &AccountKeys,
        groups: &GroupKeyring,
        folder_id: FolderId,
    ) -> Result<FolderKey> {
        match self.via_group {
            None => Ok(keys.unwrap_folder_key(&self.wrapped_key, folder_id)?),
            Some(via) => {
                let group_keys = groups
                    .get(via.group_id, via.generation)
                    .context("this folder came through a group whose keys aren't here")?;
                Ok(group_keys.unwrap_folder_key(&self.wrapped_key, folder_id)?)
            }
        }
    }
}

/// A group this account is in: its signed entries, and its secret wrapped for this account
/// with the chain to older ones.
#[derive(Clone, Serialize, Deserialize)]
pub struct GroupRecord {
    pub entries: Vec<GroupEntry>,
    pub generation: u32,
    pub wrapped_secret: WrappedKey,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chain: Vec<KeyLink>,
}

/// Whose account a profile is, its server and its picture (empty for none), for the lock
/// screen (see [`Profile::account_label`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountLabel {
    pub name: String,
    pub server: String,
    pub avatar: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
pub struct Profile {
    pub server: String,
    pub name: String,
    pub user_id: UserId,
    pub device_id: DeviceId,
    /// The owner's keys, pinned when this device enrolled, and moved on only along the
    /// owner's hand-overs (0.40.0 and later). Directory entries are trusted only if the
    /// owner signed them.
    pub owner: AccountPublicKeys,
    /// The revision of `owner`: one more each time the owner changed their Recovery Kit.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub owner_revision: u32,
    /// The owner's keys before each change of their Recovery Kit, with the list of what
    /// they had signed: they count for that alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier_owners: Vec<EarlierOwnerKeys>,
    /// The team's owner changed their Recovery Kit, as this device followed it: said once,
    /// until the person dismisses it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_change_notice: Option<OwnerChangeNotice>,
    /// A change of this account's Recovery Kit while it waits, on whichever of its devices
    /// it was started, as the last sync said: so this one can tell when it ended without
    /// being done, and says it waits before the next sync does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kit_change_waiting: Option<WaitingKitChange>,
    /// Such a change ended without being done: said until the person dismisses it, or
    /// another change waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kit_change_ended: Option<KitChangeEnded>,
    /// This device asked for such a change, and the server's answer never came: the next
    /// sync says whether it waits, and if it doesn't, that it never started.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kit_change_unanswered: bool,
    /// While a change of this account's Recovery Kit started here waits, and until the
    /// server takes them: the account's folder keys and group secrets, wrapped for the new
    /// keys, for this device to give them to the new keys itself once the change is done,
    /// whatever a sync takes away meanwhile. Only the new keys open them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kit_restores: Vec<KitRestore>,
    /// This account's picture, from when a change of its Recovery Kit moved it to new keys
    /// until this device has signed it again with them: signed with the old ones, it counts
    /// for nobody once the directory lists the new.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kit_avatar: Option<Bytes>,
    pub cursor: i64,
    pub folders: BTreeMap<FolderId, FolderRecord>,
    pub items: BTreeMap<ItemId, EncryptedItem>,
    pub directory: Vec<DirectoryEntry>,
    /// This account's roles, from the last sync. Absent from servers before roles, where
    /// everyone could do everything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roles: Option<Roles>,
    /// The groups this account is in, with their keys.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub groups: BTreeMap<GroupId, GroupRecord>,
    /// Every group on the team, to share with, from the last sync. Empty before 0.4.0.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub team_groups: Vec<GroupInfo>,
    /// Passwords to change: people who lost access to items this account can change, from
    /// the last sync. Empty before 0.5.0.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exposures: Vec<Exposure>,
    /// The account's other devices added with its Recovery Kit since this one was added,
    /// as the last sync listed them (0.38.0 and later). Not secret: the server knows them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kit_devices: Vec<DeviceInfo>,
    /// Those of them the person said they added themselves, so this device stops saying so.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub kit_devices_known: BTreeSet<DeviceId>,
    /// This device's check token (0.39.0 and later servers): with it alone, while locked,
    /// it asks which of the account's devices were added with the Recovery Kit, and nothing
    /// else, so it isn't a secret: it shows only what `kit_devices` above already keeps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watch_token: Option<Bytes>,
    /// The highest key revision seen for each person, approved by the owner. Keys from an
    /// earlier revision are never trusted again, so a server can't swap them back in.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub key_revisions: BTreeMap<UserId, u32>,
    /// People whose removal from the team the owner signed, as this device has seen,
    /// kept whatever the server says later. Their keys count only for what the owner's list
    /// of what they had signed names (see `signed_by`).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub removals: BTreeSet<UserId>,
    /// After recovering with the owner's help: this account's earlier personal keys,
    /// wrapped for its current keys, to open its own items sealed with them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recovered_personal_keys: Vec<WrappedKey>,
    /// For each set of someone's retired keys, the owner's list of what they had signed by
    /// the recovery, checked against the owner when fetched. Retired keys verify only that.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signed_before: Vec<SignedBefore>,
    /// For each folder this device has had, the fingerprint of its first key
    /// ([`FolderKey::pin`]), which every later key's chain leads back to. Kept after
    /// leaving, so a folder can't change, or come back, with a key that isn't one of its
    /// own: anyone can wrap a key for an account, the server included.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub folder_pins: BTreeMap<FolderId, Key32>,
    /// The server keeps folders' and groups' signed members (0.15.0 and later). Once seen
    /// it stays: a server can't go back to having its own word taken for who they are.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub membership: bool,
    /// The server keeps folders' signed roles too (0.17.0 and later). Once seen it stays.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub signed_roles: bool,
    /// The server keeps the signed roles of logins shared directly too (0.32.0 and
    /// later). Once seen it stays.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub item_roles: bool,
    /// SHA-256 of the copy of what this device has seen that it last kept on the server
    /// (see `Vault::keep_seen_copy`), so an unchanged one isn't sent again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_copy: Option<Bytes>,
    /// Whom each login is shared with directly and their roles, as its managers signed it,
    /// oldest entry first: the longest this device has seen, whatever the server sends
    /// later, and checked when used (see `author_could_save`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub item_entries: BTreeMap<ItemId, Vec<ItemEntry>>,
    /// Who is in each folder this account isn't in but has logins of, shared with it
    /// directly: the folder's signed entries, oldest first, the longest this device has seen
    /// (from 0.34.0 servers). They say who may change those logins there, as a folder's own
    /// record does for its members. The first a device is shown is taken at the server's
    /// word, as it can't check the key fingerprint they name; from then on only entries
    /// that go on from those count.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub outside_folders: BTreeMap<FolderId, Vec<FolderEntry>>,
    /// The signed entries of groups since deleted, from the last sync: folder entries
    /// their members signed are still checked against them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub former_groups: Vec<Vec<GroupEntry>>,
    /// How far this device had seen logins, folders and groups it no longer holds.
    #[serde(default, skip_serializing_if = "Seen::is_empty")]
    pub seen: Seen,
    /// The number of the agreement to escrow this account withdrew last, from this device
    /// (0 for one from before numbers). An agreement at or below it doesn't count here, so
    /// the server can't turn escrow back on by showing the old one again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escrow_off_at: Option<u64>,
    /// This account's personal settings, such as the Password Health findings it ignores
    /// (see `keystead_core::settings`). Sealed, like everything else here.
    #[serde(default, skip_serializing_if = "SettingsRecord::is_empty")]
    pub settings: SettingsRecord,
    /// Everyone's picture as the server last gave them (0.28.0 and later), each checked
    /// against its owner's directory entry; one taken away is kept, empty, for its version.
    /// Not secret, as names aren't, so the lock screen shows this account's before
    /// unlocking.
    #[serde(default, skip_serializing_if = "skip_profile_avatars")]
    pub avatars: Vec<Avatar>,
    /// Signatures on directory, folder, group and login entries already found good while
    /// this profile is open, as each sync checks them all again. Never saved.
    #[serde(skip)]
    pub checked: CheckedSignatures,
    #[serde(skip)]
    cache_epoch: AtomicU64,
    #[serde(skip)]
    index: Mutex<Option<Arc<ProfileIndex>>>,
    #[serde(skip)]
    saved_avatars_tag: Mutex<Option<[u8; 32]>>,
    #[serde(skip)]
    saved_label_tag: Mutex<Option<[u8; 32]>>,
}

/// This account's personal settings as this device has them: the server's latest version
/// it has seen, and its own changes on top that the server doesn't have yet, from while it
/// couldn't be reached or doesn't keep settings (before 0.24.0). Each is sealed with the
/// account's personal key for the version it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SettingsRecord {
    /// The server's latest version this device has seen; 0 before any was saved.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub version: u64,
    /// That version as the server keeps it; none for version 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sealed: Option<Sealed>,
    /// The settings with this device's changes, sealed as the next version, which is how
    /// they're saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsaved: Option<Sealed>,
}

impl SettingsRecord {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

fn is_zero(value: &u64) -> bool {
    *value == 0
}

fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

/// A folder key or group secret of this account, wrapped for the new keys of a change of
/// its Recovery Kit, at its generation then.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum KitRestore {
    Folder {
        folder_id: FolderId,
        generation: u32,
        wrapped_key: WrappedKey,
    },
    Group {
        group_id: GroupId,
        generation: u32,
        wrapped_secret: WrappedKey,
    },
}

impl KitRestore {
    /// Which folder or group, and which of its keys.
    pub fn place(&self) -> (Option<FolderId>, Option<GroupId>, u32) {
        match self {
            Self::Folder {
                folder_id,
                generation,
                ..
            } => (Some(*folder_id), None, *generation),
            Self::Group {
                group_id,
                generation,
                ..
            } => (None, Some(*group_id), *generation),
        }
    }
}

/// That the team's owner changed their Recovery Kit (0.40.0 and later): their keys' new
/// revision, when this device followed the change, and their new fingerprint. Kits and
/// lines made before still work, but name the old fingerprint.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerChangeNotice {
    pub revision: u32,
    /// Unix seconds.
    pub at: i64,
    pub fingerprint: String,
}

/// A change of this account's Recovery Kit while it waits (0.40.0 and later). Nothing in it
/// is secret: the server says it all.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingKitChange {
    /// The device it was started on, which finishes it.
    pub device_id: DeviceId,
    pub device_name: String,
    /// Unix seconds.
    pub started_at: i64,
    /// For a member's change, when it lapses unless the owner approves it; for the owner's,
    /// when it takes effect. Unix seconds.
    pub until: i64,
    /// When it lapses if it isn't done, in Unix seconds. `None` for the owner's on a server
    /// before 0.56.0, where it waits until it's cancelled.
    #[serde(default)]
    pub lapses_at: Option<i64>,
    /// The new keys' fingerprint.
    pub fingerprint: String,
    /// The owner's own change, which waits until `until` instead of for an approval.
    pub owner: bool,
}

/// A change of this account's Recovery Kit that ended without being done: the new kit from
/// it opens nothing, and the one from before still works.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KitChangeEnded {
    /// The device it was started on; empty if it has no name.
    pub device_name: String,
    /// It was started on this device.
    pub here: bool,
    /// It was the owner's own.
    #[serde(default)]
    pub owner: bool,
    pub why: KitChangeEnd,
}

/// Why a change of a Recovery Kit ended without being done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum KitChangeEnd {
    /// On one of the account's devices, or, a member's, by the owner.
    Cancelled,
    /// The device it was started on, the only one that could finish it, was signed out or
    /// removed.
    DeviceGone,
    /// The owner didn't approve a member's in time, or the device the owner's was started
    /// on didn't finish it in time.
    Lapsed,
    /// It never started: the server's answer to asking for it didn't come, and it turned
    /// out not to have it. Only the device that asked says so.
    NotStarted,
}

/// The newest this device has seen of what it no longer holds: a login it lost, a folder
/// it left, a group it was taken out of. Every copy the server hands it is signed, but an
/// older copy is signed too. What a device holds says how far it has seen; this keeps
/// that after it's dropped, so the server can't hand back an older copy as the current
/// one if it comes back. Each is dropped again once the device holds something at least
/// that new.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    /// Each login's version.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub items: BTreeMap<ItemId, u64>,
    /// Each folder's key generation and the revision of its latest signed entry.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub folders: BTreeMap<FolderId, (u32, u32)>,
    /// The revision of each group's latest entry.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub groups: BTreeMap<GroupId, u32>,
    /// The revision of the latest entry of whom each login is shared with, from another
    /// device of this account (see `Profile::take_handover`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub item_entries: BTreeMap<ItemId, u32>,
    /// Of each folder seen from outside (`Profile::outside_folders`), the latest entry
    /// another device of this account had, by revision and the SHA-256 of its signature:
    /// only entries that reach it count here, until this device has them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub outside_folders: BTreeMap<FolderId, (u32, Bytes)>,
}

impl Seen {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
            && self.folders.is_empty()
            && self.groups.is_empty()
            && self.item_entries.is_empty()
            && self.outside_folders.is_empty()
    }
}

impl FolderRecord {
    /// How far this record goes: its key generation and its latest entry's revision.
    pub fn reach(&self) -> (u32, u32) {
        let revision = self.entries.last().map_or(0, |entry| entry.revision);
        (self.generation, revision)
    }
}

/// The revision of a group's latest entry, in a list of them; 0 for none.
pub fn group_revision(entries: &[GroupEntry]) -> u32 {
    entries.last().map_or(0, |entry| entry.revision)
}

impl Profile {
    pub fn new(
        server: &str,
        name: &str,
        user_id: UserId,
        device_id: DeviceId,
        owner: AccountPublicKeys,
    ) -> Self {
        Self {
            server: server.trim_end_matches('/').to_owned(),
            name: name.to_owned(),
            user_id,
            device_id,
            owner,
            owner_revision: 0,
            earlier_owners: Vec::new(),
            owner_change_notice: None,
            kit_change_waiting: None,
            kit_change_ended: None,
            kit_change_unanswered: false,
            kit_restores: Vec::new(),
            kit_avatar: None,
            cursor: 0,
            folders: BTreeMap::new(),
            items: BTreeMap::new(),
            directory: Vec::new(),
            roles: None,
            groups: BTreeMap::new(),
            team_groups: Vec::new(),
            exposures: Vec::new(),
            kit_devices: Vec::new(),
            kit_devices_known: BTreeSet::new(),
            watch_token: None,
            key_revisions: BTreeMap::new(),
            removals: BTreeSet::new(),
            recovered_personal_keys: Vec::new(),
            signed_before: Vec::new(),
            folder_pins: BTreeMap::new(),
            membership: false,
            signed_roles: false,
            item_roles: false,
            seen_copy: None,
            item_entries: BTreeMap::new(),
            outside_folders: BTreeMap::new(),
            former_groups: Vec::new(),
            seen: Seen::default(),
            escrow_off_at: None,
            settings: SettingsRecord::default(),
            avatars: Vec::new(),
            checked: CheckedSignatures::default(),
            cache_epoch: AtomicU64::new(0),
            index: Mutex::new(None),
            saved_avatars_tag: Mutex::new(None),
            saved_label_tag: Mutex::new(None),
        }
    }

    pub(crate) fn invalidate_cache(&self) {
        self.cache_epoch.fetch_add(1, Ordering::Relaxed);
    }

    fn current_stamp(&self) -> IndexStamp {
        IndexStamp {
            epoch: self.cache_epoch.load(Ordering::Relaxed),
            dir_ptr: self.directory.as_ptr() as usize,
            dir_len: self.directory.len(),
            owner_revision: self.owner_revision,
            earlier_owners_len: self.earlier_owners.len(),
            key_revisions_len: self.key_revisions.len(),
            removals_len: self.removals.len(),
            signed_before_len: self.signed_before.len(),
            team_groups_ptr: self.team_groups.as_ptr() as usize,
            team_groups_len: self.team_groups.len(),
            former_groups_ptr: self.former_groups.as_ptr() as usize,
            former_groups_len: self.former_groups.len(),
            folders_len: self.folders.len(),
            outside_folders_len: self.outside_folders.len(),
        }
    }

    fn cached_index(&self) -> Arc<ProfileIndex> {
        let stamp = self.current_stamp();
        let mut guard = self
            .index
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(existing) = guard.as_ref()
            && existing.stamp == stamp
        {
            return Arc::clone(existing);
        }
        let owner = self.owner_keys();
        let mut directory_by_id = HashMap::with_capacity(self.directory.len());
        let mut trusted_users = HashMap::with_capacity(self.directory.len());
        let mut retired_by_user = HashMap::new();
        for (idx, entry) in self.directory.iter().enumerate() {
            directory_by_id.entry(entry.user_id).or_insert(idx);
            if trusted_users.contains_key(&entry.user_id) {
                continue;
            }
            let pinned = self.key_revisions.get(&entry.user_id).copied().unwrap_or(0);
            if entry.revision >= pinned && entry.verify_checked(owner, &self.checked).is_ok() {
                trusted_users.insert(entry.user_id, idx);
                if !entry.retired.is_empty() {
                    let valid: Vec<usize> = entry
                        .retired
                        .iter()
                        .enumerate()
                        .filter(|(_, retired)| {
                            retired.revision < entry.revision
                                && entry
                                    .retired_keys_checked(owner, &self.checked)
                                    .iter()
                                    .any(|ok| std::ptr::eq(*ok, *retired))
                        })
                        .map(|(r_idx, _)| r_idx)
                        .collect();
                    if !valid.is_empty() {
                        retired_by_user.insert(entry.user_id, valid);
                    }
                }
            }
        }
        let mut signed_before_by_key = HashMap::with_capacity(self.signed_before.len());
        for (idx, list) in self.signed_before.iter().enumerate() {
            signed_before_by_key
                .entry((list.user_id, list.revision))
                .or_insert(idx);
        }
        let built = Arc::new(ProfileIndex {
            stamp,
            directory_by_id,
            trusted_users,
            retired_by_user,
            signed_before_by_key,
            groups: OnceLock::new(),
            folder_roles_ever: Mutex::new(HashMap::new()),
        });
        *guard = Some(Arc::clone(&built));
        built
    }

    fn verified_groups<'a>(&self, index: &'a ProfileIndex) -> &'a HashMap<GroupId, VerifiedGroup> {
        index.groups.get_or_init(|| {
            let mut map = HashMap::with_capacity(self.team_groups.len() + self.former_groups.len());
            let mut seen_ids =
                HashSet::with_capacity(self.team_groups.len() + self.former_groups.len());
            for (team_idx, info) in self.team_groups.iter().enumerate() {
                let Some(first) = info.entries.first() else {
                    continue;
                };
                seen_ids.insert(first.group_id);
                if let Ok(latest) = self.verify_group_with_index(&info.entries, index) {
                    let current_members = latest
                        .members
                        .as_ref()
                        .map_or_else(HashSet::new, |m| m.iter().copied().collect());
                    let ever_members = info
                        .entries
                        .iter()
                        .filter_map(|e| e.members.as_ref())
                        .flatten()
                        .copied()
                        .collect();
                    map.insert(
                        latest.group_id,
                        VerifiedGroup {
                            team_index: Some(team_idx),
                            latest_index: info.entries.len() - 1,
                            current_members,
                            ever_members,
                        },
                    );
                }
            }
            for entries in &self.former_groups {
                let Some(first) = entries.first() else {
                    continue;
                };
                if !seen_ids.insert(first.group_id) {
                    continue;
                }
                if let Ok(latest) = self.verify_group_with_index(entries, index) {
                    let current_members = latest
                        .members
                        .as_ref()
                        .map_or_else(HashSet::new, |m| m.iter().copied().collect());
                    let ever_members = entries
                        .iter()
                        .filter_map(|e| e.members.as_ref())
                        .flatten()
                        .copied()
                        .collect();
                    map.insert(
                        latest.group_id,
                        VerifiedGroup {
                            team_index: None,
                            latest_index: entries.len() - 1,
                            current_members,
                            ever_members,
                        },
                    );
                }
            }
            map
        })
    }

    fn avatars_tag(&self) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update((self.avatars.len() as u64).to_be_bytes());
        for avatar in &self.avatars {
            hasher.update(avatar.user_id.to_be_bytes());
            hasher.update(avatar.version.to_be_bytes());
            hasher.update(avatar.revision.to_be_bytes());
            hasher.update((avatar.signature.as_slice().len() as u32).to_be_bytes());
            hasher.update(avatar.signature.as_slice());
        }
        hasher.finalize().into()
    }

    fn label_tag(&self) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update((self.name.len() as u32).to_be_bytes());
        hasher.update(self.name.as_bytes());
        hasher.update((self.server.len() as u32).to_be_bytes());
        hasher.update(self.server.as_bytes());
        hasher.update(self.user_id.to_be_bytes());
        hasher.update((self.kit_devices_known.len() as u32).to_be_bytes());
        for device_id in &self.kit_devices_known {
            hasher.update(device_id.as_bytes());
        }
        match &self.watch_token {
            Some(token) => {
                hasher.update([1]);
                hasher.update(token.as_slice());
            }
            None => hasher.update([0]),
        }
        if let Some(own) = self.avatars.iter().find(|a| a.user_id == self.user_id) {
            hasher.update([1]);
            hasher.update(own.version.to_be_bytes());
            hasher.update(own.signature.as_slice());
        } else {
            hasher.update([0]);
        }
        hasher.finalize().into()
    }

    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            bail!("no Keystead profile at {}", path.display());
        }
        let text = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let mut profile: Self =
            serde_json::from_slice(&text).with_context(|| format!("reading {}", path.display()))?;
        let avatars_file = avatars_path(path);
        if avatars_file.exists()
            && let Ok(bytes) = fs::read(&avatars_file)
            && let Ok(avatars) = serde_json::from_slice::<Vec<Avatar>>(&bytes)
        {
            profile.avatars = avatars;
            let tag = profile.avatars_tag();
            *profile
                .saved_avatars_tag
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(tag);
        }
        Ok(profile)
    }

    /// Whose account the profile at `path` is, its server and its picture, read without
    /// unlocking: none of them is secret (a Mac's login window shows its user too), and the
    /// lock screen shows them. Reads the tiny sibling `label.json` when present so cold
    /// launches and locked checks don't read a multi-megabyte `profile.json`.
    pub fn account_label(path: &Path) -> Result<AccountLabel> {
        #[derive(Deserialize)]
        struct Label {
            name: String,
            server: String,
            user_id: UserId,
            #[serde(default)]
            avatars: Vec<Avatar>,
        }
        let label_file = label_path(path);
        if path.exists()
            && label_file.exists()
            && let Ok(bytes) = fs::read(&label_file)
            && let Ok(stored) = serde_json::from_slice::<StoredLabelOwned>(&bytes)
        {
            return Ok(AccountLabel {
                name: stored.name,
                server: stored.server,
                avatar: stored.avatar.0,
            });
        }
        let text = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let mut label: Label =
            serde_json::from_slice(&text).with_context(|| format!("reading {}", path.display()))?;
        if label.avatars.is_empty() {
            let avatars_file = avatars_path(path);
            if let Ok(bytes) = fs::read(&avatars_file)
                && let Ok(avatars) = serde_json::from_slice::<Vec<Avatar>>(&bytes)
            {
                label.avatars = avatars;
            }
        }
        let avatar = label
            .avatars
            .into_iter()
            .find(|avatar| avatar.user_id == label.user_id)
            .map(|avatar| avatar.png.0)
            .unwrap_or_default();
        Ok(AccountLabel {
            name: label.name,
            server: label.server,
            avatar,
        })
    }

    /// What a locked device needs to ask which of its account's devices were added with the
    /// Recovery Kit (see `vault::kit_devices_while_locked`): its server, its check token, and
    /// the devices the person said were theirs. None is secret; reads `label.json` first.
    pub fn watch_label(path: &Path) -> Result<WatchLabel> {
        #[derive(Deserialize)]
        struct Label {
            server: String,
            #[serde(default)]
            kit_devices_known: BTreeSet<DeviceId>,
            #[serde(default)]
            watch_token: Option<Bytes>,
        }
        let label_file = label_path(path);
        if path.exists()
            && label_file.exists()
            && let Ok(bytes) = fs::read(&label_file)
            && let Ok(stored) = serde_json::from_slice::<StoredLabelOwned>(&bytes)
        {
            return Ok(WatchLabel {
                server: stored.server,
                known: stored.kit_devices_known,
                token: stored.watch_token,
            });
        }
        let text = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let label: Label =
            serde_json::from_slice(&text).with_context(|| format!("reading {}", path.display()))?;
        Ok(WatchLabel {
            server: label.server,
            known: label.kit_devices_known,
            token: label.watch_token,
        })
    }

    /// Writes the profile atomically, readable only by the current user, streaming compact
    /// JSON directly through a `BufWriter` and keeping non-secret `label.json` and
    /// `avatars.json` beside it so locked checks stay instant and login saves don't rewrite
    /// team avatars.
    pub fn save(&self, path: &Path) -> Result<()> {
        let avatars_file = avatars_path(path);
        let avatars_tag = self.avatars_tag();
        let avatars_needs_write = {
            let saved = self
                .saved_avatars_tag
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *saved != Some(avatars_tag) || (!self.avatars.is_empty() && !avatars_file.exists())
        };
        if avatars_needs_write {
            if self.avatars.is_empty() {
                match fs::remove_file(&avatars_file) {
                    Ok(()) => {}
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    Err(err) => {
                        return Err(err)
                            .with_context(|| format!("removing {}", avatars_file.display()));
                    }
                }
            } else {
                write_json_private(&avatars_file, &self.avatars)?;
            }
            *self
                .saved_avatars_tag
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(avatars_tag);
        }

        let label_file = label_path(path);
        let label_tag = self.label_tag();
        let label_needs_write = {
            let saved = self
                .saved_label_tag
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *saved != Some(label_tag) || !label_file.exists()
        };
        if label_needs_write {
            let empty = Bytes::default();
            let own_avatar = self
                .avatars
                .iter()
                .find(|avatar| avatar.user_id == self.user_id && !avatar.png.is_empty())
                .map_or(&empty, |avatar| &avatar.png);
            let stored = StoredLabel {
                name: &self.name,
                server: &self.server,
                user_id: self.user_id,
                kit_devices_known: &self.kit_devices_known,
                watch_token: &self.watch_token,
                avatar: own_avatar,
            };
            write_json_private(&label_file, &stored)?;
            *self
                .saved_label_tag
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(label_tag);
        }

        let _omit = OmitAvatarsGuard::enter();
        write_json_private(path, self)
    }

    /// The folder's current key.
    pub fn folder_key(
        &self,
        keys: &AccountKeys,
        groups: &GroupKeyring,
        folder_id: FolderId,
    ) -> Result<FolderKey> {
        let record = self
            .folders
            .get(&folder_id)
            .context("you don't have access to that folder")?;
        record.open_key(keys, groups, folder_id)
    }

    /// Every key the folder has had, newest first, opened through its chain. Items keep
    /// whichever key they were saved with.
    pub fn folder_keys(
        &self,
        keys: &AccountKeys,
        groups: &GroupKeyring,
        folder_id: FolderId,
    ) -> Result<Vec<FolderKey>> {
        let record = self
            .folders
            .get(&folder_id)
            .context("you don't have access to that folder")?;
        let mut all = Vec::with_capacity(record.generation as usize + 1);
        all.push(record.open_key(keys, groups, folder_id)?);
        let mut by_gen: Option<HashMap<u32, &Sealed>> = None;
        let mut generation = record.generation;
        while generation > 0 {
            let direct = generation
                .checked_sub(1)
                .and_then(|idx| record.chain.get(idx as usize))
                .filter(|link| link.generation == generation)
                .map(|link| &link.previous);
            let sealed = match direct {
                Some(previous) => previous,
                None => by_gen
                    .get_or_insert_with(|| {
                        record
                            .chain
                            .iter()
                            .map(|link| (link.generation, &link.previous))
                            .collect()
                    })
                    .get(&generation)
                    .copied()
                    .context("the folder's key chain is missing a link")?,
            };
            let newer = all.last().expect("starts with the current key");
            all.push(newer.open_previous(sealed, folder_id, generation)?);
            generation -= 1;
        }
        Ok(all)
    }

    /// This account's role in a folder it's in.
    pub fn folder_role(&self, folder_id: FolderId) -> Role {
        self.roles
            .as_ref()
            .and_then(|roles| {
                roles
                    .folders
                    .iter()
                    .find(|role| role.folder_id == folder_id)
            })
            .map_or_else(Role::before_roles, |role| role.role)
    }

    /// What this account may do with an item: the higher of its folder role and its direct
    /// role; an item's owner always manages it.
    pub fn item_role(&self, item: &EncryptedItem) -> Role {
        self.role_from(
            item,
            |folder_id| self.folder_role(folder_id),
            |item_id| {
                self.roles.as_ref().and_then(|roles| {
                    roles
                        .items
                        .iter()
                        .find(|role| role.item_id == item_id)
                        .map(|role| role.role)
                })
            },
        )
    }

    /// `item_role` for going through many items: the role lists as maps, built once.
    pub fn role_lookup(&self) -> RoleLookup<'_> {
        let mut folders = HashMap::new();
        let mut items = HashMap::new();
        if let Some(roles) = &self.roles {
            for role in &roles.folders {
                folders.entry(role.folder_id).or_insert(role.role);
            }
            for role in &roles.items {
                items.entry(role.item_id).or_insert(role.role);
            }
        }
        RoleLookup {
            profile: self,
            folders,
            items,
        }
    }

    /// An item's role, from its folder's role and its own, however they're looked up.
    fn role_from(
        &self,
        item: &EncryptedItem,
        folder_role: impl Fn(FolderId) -> Role,
        direct_role: impl Fn(ItemId) -> Option<Role>,
    ) -> Role {
        if self.roles.is_none() || item.owner == Some(self.user_id) {
            return Role::Manage;
        }
        let in_folder = item
            .folder_id
            .filter(|folder_id| self.folders.contains_key(folder_id))
            .map(folder_role);
        in_folder.max(direct_role(item.id)).unwrap_or(Role::View)
    }

    pub fn folder_name(
        &self,
        keys: &AccountKeys,
        groups: &GroupKeyring,
        folder_id: FolderId,
    ) -> Result<String> {
        let record = self
            .folders
            .get(&folder_id)
            .context("you don't have access to that folder")?;
        let key = self.folder_key(keys, groups, folder_id)?;
        Ok(FolderInfo::open(&record.info, folder_id, &key)?.name)
    }

    pub fn find_folder(
        &self,
        keys: &AccountKeys,
        groups: &GroupKeyring,
        name: &str,
    ) -> Result<FolderId> {
        let mut matches = Vec::new();
        for &folder_id in self.folders.keys() {
            if self.folder_name(keys, groups, folder_id)? == name {
                matches.push(folder_id);
            }
        }
        match matches.as_slice() {
            [folder_id] => Ok(*folder_id),
            [] => bail!("no folder named {name:?}"),
            _ => bail!("several folders are named {name:?}"),
        }
    }

    /// Takes in what the device that added this one had seen (see
    /// `keystead_core::handover`), before this device's first sync, so it turns away what
    /// that device would. Where both have something, the newer stays.
    pub fn take_handover(&mut self, handover: Handover, keys: &AccountKeys) {
        for (item_id, version) in handover.items {
            let seen = self.seen.items.entry(item_id).or_insert(0);
            *seen = (*seen).max(version);
        }
        for (folder_id, (generation, revision)) in handover.folders {
            let seen = self.seen.folders.entry(folder_id).or_insert((0, 0));
            *seen = (seen.0.max(generation), seen.1.max(revision));
        }
        for (group_id, revision) in handover.groups {
            let seen = self.seen.groups.entry(group_id).or_insert(0);
            *seen = (*seen).max(revision);
        }
        for (item_id, revision) in handover.item_entries {
            let seen = self.seen.item_entries.entry(item_id).or_insert(0);
            *seen = (*seen).max(revision);
        }
        for (folder_id, (revision, digest)) in handover.outside_folders {
            let reached = self
                .outside_folders
                .get(&folder_id)
                .is_some_and(|held| held.len() >= revision as usize);
            let seen = self.seen.outside_folders.get(&folder_id);
            if !reached && seen.is_none_or(|&(held, _)| held < revision) {
                self.seen
                    .outside_folders
                    .insert(folder_id, (revision, digest));
            }
        }
        for (user, revision) in handover.key_revisions {
            let pinned = self.key_revisions.entry(user).or_insert(0);
            *pinned = (*pinned).max(revision);
        }
        self.removals.extend(handover.removals);
        for (folder_id, pin) in handover.folder_pins {
            self.folder_pins.entry(folder_id).or_insert(pin);
        }
        self.membership |= handover.membership >= 1;
        self.signed_roles |= handover.membership >= 2;
        self.item_roles |= handover.membership >= 3;
        self.escrow_off_at = self.escrow_off_at.max(handover.escrow_off_at);
        for wrapped in handover.recovered_personal_keys {
            if self.recovered_personal_keys.len() < MAX_RECOVERED_KEYS
                && !self.recovered_personal_keys.contains(&wrapped)
                && keys.unwrap_personal_key(&wrapped, self.user_id).is_ok()
            {
                self.recovered_personal_keys.push(wrapped);
            }
        }
        self.invalidate_cache();
    }

    /// Takes the owner's keys a new device checked, and the earlier ones they handed over
    /// from, with the lists of what those had signed.
    pub(crate) fn trust_owner(&mut self, trusted: crate::vault::TrustedOwner) {
        for earlier in &trusted.earlier {
            if self.signed_before(OWNER, earlier.revision).is_none() {
                self.signed_before.push(earlier.signed.clone());
            }
        }
        self.owner = trusted.keys;
        self.owner_revision = trusted.revision;
        self.earlier_owners = trusted.earlier;
        self.invalidate_cache();
    }

    /// The owner's keys as this device trusts them: the pinned ones, and earlier ones for
    /// what they had signed.
    pub fn owner_keys(&self) -> OwnerKeys<'_> {
        OwnerKeys {
            current: &self.owner,
            earlier: &self.earlier_owners,
        }
    }

    /// Whether the owner removed this user from the team: as the server says, or as the
    /// owner signed, which a server can't take back.
    pub fn is_removed(&self, user: UserId) -> bool {
        if self.removals.contains(&user) {
            return true;
        }
        let index = self.cached_index();
        index
            .directory_by_id
            .get(&user)
            .is_some_and(|&idx| self.directory[idx].removed)
    }

    /// Takes the directory from the server, and remembers the highest key revision the
    /// owner approved for each person.
    pub fn set_directory(&mut self, entries: Vec<DirectoryEntry>) {
        for entry in &entries {
            if entry.removal_verifies_checked(self.owner_keys(), &self.checked) {
                self.removals.insert(entry.user_id);
            }
            if entry
                .verify_checked(self.owner_keys(), &self.checked)
                .is_ok()
            {
                let pinned = self.key_revisions.entry(entry.user_id).or_insert(0);
                *pinned = (*pinned).max(entry.revision);
            }
        }
        self.directory = entries;
        self.invalidate_cache();
    }

    /// A user's entry, if the pinned owner approved it and it isn't from before keys
    /// they've had since.
    pub fn trusted_entry(&self, user: UserId) -> Option<&DirectoryEntry> {
        let index = self.cached_index();
        index
            .trusted_users
            .get(&user)
            .map(|&idx| &self.directory[idx])
    }

    /// A user's keys, if the pinned owner approved their directory entry and they're still
    /// on the team: the keys to share with them.
    pub fn trusted_keys(&self, user: UserId) -> Option<AccountPublicKeys> {
        if self.is_removed(user) {
            return None;
        }
        self.trusted_entry(user).map(|entry| entry.keys.clone())
    }

    /// Whether an item version's signature checks out against its author's approved keys.
    pub fn signed_by_author(&self, item: &EncryptedItem) -> bool {
        self.signed_by(item.author, &item.signature_digest(), |keys| {
            item.verify_checked(keys, &self.checked).is_ok()
        })
    }

    /// Whether a version of a login could be its author's to save: by the signed roles of
    /// its folder, if this device has the folder and they name the author, and otherwise by
    /// the login's own signed entries, if it has them. A version that moves the login is
    /// checked where this device last had it too, as moving takes changing it there. The
    /// server's word that they may counts for neither.
    ///
    /// Anyone passes where this device can't tell: in a folder it has no signed entries of
    /// (one from before signed members, or one it isn't in on a server before 0.34.0), and
    /// for a login nobody has signed for yet. So does
    /// anyone in a folder entry from before roles were signed, when everyone could do
    /// everything.
    pub fn author_could_save(&self, item: &EncryptedItem) -> bool {
        self.author_could_save_with(item, |place| self.folder_says(item.author, place))
    }

    /// [`author_could_save`](Self::author_could_save), with what a folder says worked out
    /// by `folder_says`, as for a cache of it.
    pub fn author_could_save_with(
        &self,
        item: &EncryptedItem,
        mut folder_says: impl FnMut(&EncryptedItem) -> Option<bool>,
    ) -> bool {
        let held = self
            .items
            .get(&item.id)
            .filter(|held| (held.folder_id, held.owner) != (item.folder_id, item.owner));
        [Some(item), held].into_iter().flatten().all(|place| {
            folder_says(place)
                .unwrap_or_else(|| self.could_save_directly(item.author, item.id, place))
        })
    }

    /// The highest role `folder_id`'s signed entries ever gave `user`, cached in
    /// `ProfileIndex` across items and idle syncs.
    fn most_folder_role_ever(&self, folder_id: FolderId, user: UserId) -> Option<Option<Role>> {
        let entries = self.folder_entries(folder_id)?;
        let index = self.cached_index();
        if let Some(&cached) = index
            .folder_roles_ever
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&(folder_id, user))
        {
            return Some(cached);
        }
        let groups = self.verified_groups(&index);
        let latest = entries.len();
        let most = entries
            .iter()
            .enumerate()
            .filter_map(|(pos, entry)| {
                let is_latest = pos + 1 == latest;
                entry.role_of(user, |group, who| {
                    groups.get(&group).is_some_and(|verified| {
                        if is_latest {
                            verified.current_members.contains(&who)
                        } else {
                            verified.ever_members.contains(&who)
                        }
                    })
                })
            })
            .max();
        index
            .folder_roles_ever
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert((folder_id, user), most);
        Some(most)
    }

    /// What a login's place says of whether `author` could save it there: yes for its
    /// owner, outside folders; by its folder's signed entries if they name the author, as
    /// the most they ever were there; none if it's for the login's own entries to say. Yes
    /// where this device can't tell.
    pub fn folder_says(&self, author: UserId, place: &EncryptedItem) -> Option<bool> {
        let Some(folder_id) = place.folder_id else {
            return (place.owner == Some(author)).then_some(true);
        };
        match self.most_folder_role_ever(folder_id, author) {
            None => Some(true),
            Some(most) => most.map(|most| most != Role::View),
        }
    }

    /// Whether `author` could save a login by its own signed entries: if they ever made
    /// them an editor or a manager, and the entries trace back to whoever manages the
    /// login in `place`. Yes for a login without entries here, and where this device can't
    /// tell who manages it.
    fn could_save_directly(&self, author: UserId, item_id: ItemId, place: &EncryptedItem) -> bool {
        let Some(entries) = self
            .item_entries
            .get(&item_id)
            .filter(|entries| !entries.is_empty())
        else {
            return true;
        };
        match self.item_entries_check(entries, place) {
            None => true,
            Some(false) => false,
            Some(true) => {
                let latest = entries.len();
                let most = entries
                    .iter()
                    .enumerate()
                    .filter_map(|(index, entry)| {
                        entry.role_of(author, |group, user| {
                            self.in_group(group, user, index + 1 == latest)
                        })
                    })
                    .max();
                most >= Some(Role::Edit)
            }
        }
    }

    /// Whether a login's entries check out (see `keystead_core::shares`), traced back to
    /// whoever manages it in `place`: its owner, or someone its folder's signed entries
    /// ever made a manager. None if this device can't tell: a folder it has no entries of.
    pub fn item_entries_check(&self, entries: &[ItemEntry], place: &EncryptedItem) -> Option<bool> {
        if let Some(folder_id) = place.folder_id
            && self.folder_entries(folder_id).is_none()
        {
            return None;
        }
        let verified = verify_item_entries(
            entries,
            |entry| {
                self.signed_by(entry.signer, &entry.signature_digest(), |keys| {
                    entry.verify_checked(keys, &self.checked).is_ok()
                })
            },
            |user| self.manages_at(place, user) == Some(true),
            |group, user, latest| self.in_group(group, user, latest),
        );
        Some(verified.is_ok())
    }

    /// Whether `user` manages a login in `place` apart from its own entries: as its owner,
    /// outside folders, or as someone its folder's signed entries ever made a manager. None
    /// if this device can't tell: a folder it has no entries of (see `folder_entries`).
    pub fn manages_at(&self, place: &EncryptedItem, user: UserId) -> Option<bool> {
        let Some(folder_id) = place.folder_id else {
            return Some(place.owner == Some(user));
        };
        self.most_folder_role_ever(folder_id, user)
            .map(|most| most == Some(Role::Manage))
    }

    /// A folder's signed entries, as this device has them: its own record's, if it's in the
    /// folder, or else those it keeps for logins of it shared directly (`outside_folders`).
    /// None for one nobody has signed for yet, or that it knows nothing of.
    pub fn folder_entries(&self, folder_id: FolderId) -> Option<&[FolderEntry]> {
        match self.folders.get(&folder_id) {
            Some(record) => Some(record.entries.as_slice()),
            None => self.outside_folders.get(&folder_id).map(Vec::as_slice),
        }
        .filter(|entries| !entries.is_empty())
    }

    /// Whether this device's folder has signed roles: then its logins open with the
    /// folder's key and no other copy (see `Vault::item_key`).
    pub fn folder_has_roles(&self, folder_id: FolderId) -> bool {
        self.folders
            .get(&folder_id)
            .and_then(|record| record.entries.last())
            .is_some_and(|latest| latest.roles.is_some())
    }

    /// Whether `user` signed what `digest` names, `verify` checking the signature against a
    /// set of keys: their current keys, or keys since retired after a recovery, but those
    /// only for what's on the owner's list of what they had signed by then.
    fn signed_by(
        &self,
        user: UserId,
        digest: &Bytes,
        verify: impl Fn(&AccountPublicKeys) -> bool,
    ) -> bool {
        let index = self.cached_index();
        self.signed_by_with_index(&index, user, digest, verify)
    }

    fn signed_by_with_index(
        &self,
        index: &ProfileIndex,
        user: UserId,
        digest: &Bytes,
        verify: impl Fn(&AccountPublicKeys) -> bool,
    ) -> bool {
        let Some(&entry_idx) = index.trusted_users.get(&user) else {
            return false;
        };
        let entry = &self.directory[entry_idx];
        let list_at = |rev: u32| {
            index
                .signed_before_by_key
                .get(&(user, rev))
                .map(|&idx| &self.signed_before[idx])
        };
        // Someone the owner removed: only what they had signed by then, as the owner
        // listed it. Nothing until this device has the list.
        let counts = !self.removals.contains(&user)
            || list_at(entry.revision).is_some_and(|list| list.removal && list.contains(digest));
        (counts && verify(&entry.keys))
            || index.retired_by_user.get(&user).is_some_and(|indices| {
                indices.iter().any(|&r_idx| {
                    let retired = &entry.retired[r_idx];
                    list_at(retired.revision).is_some_and(|list| list.contains(digest))
                        && verify(&retired.keys)
                })
            })
    }

    /// The owner's list of what `user`'s keys at `revision` had signed, if fetched.
    pub fn signed_before(&self, user: UserId, revision: u32) -> Option<&SignedBefore> {
        let index = self.cached_index();
        index
            .signed_before_by_key
            .get(&(user, revision))
            .map(|&idx| &self.signed_before[idx])
    }

    /// Keeps the owner's list of what someone's retired keys had signed, if the owner
    /// signed it.
    pub fn add_signed_before(&mut self, list: SignedBefore) -> Result<()> {
        list.verify_checked(self.owner_keys(), &self.checked)
            .context("the list of what someone's earlier keys signed isn't the owner's")?;
        if self.signed_before(list.user_id, list.revision).is_none() {
            self.signed_before.push(list);
            self.invalidate_cache();
        }
        Ok(())
    }

    /// Retired keys of approved people, and keys of people the owner removed, whose list of
    /// what they had signed isn't here yet.
    pub fn missing_signed_before(&self) -> Vec<(UserId, u32)> {
        let index = self.cached_index();
        let mut missing = Vec::new();
        for (idx, entry) in self.directory.iter().enumerate() {
            if index.trusted_users.get(&entry.user_id) != Some(&idx) {
                continue;
            }
            if let Some(retired_indices) = index.retired_by_user.get(&entry.user_id) {
                for &r_idx in retired_indices {
                    let retired = &entry.retired[r_idx];
                    if !index
                        .signed_before_by_key
                        .contains_key(&(entry.user_id, retired.revision))
                    {
                        missing.push((entry.user_id, retired.revision));
                    }
                }
            }
            // And of their keys now, if the owner signed their removal.
            if self.removals.contains(&entry.user_id)
                && !index
                    .signed_before_by_key
                    .contains_key(&(entry.user_id, entry.revision))
            {
                missing.push((entry.user_id, entry.revision));
            }
        }
        missing
    }

    pub fn user_name(&self, user: UserId) -> String {
        let index = self.cached_index();
        index.directory_by_id.get(&user).map_or_else(
            || format!("user {user}"),
            |&idx| self.directory[idx].name.clone(),
        )
    }

    /// Checks a group's entries against the owner and the approved directory, and returns
    /// the latest.
    pub fn verify_group<'a>(&self, entries: &'a [GroupEntry]) -> Result<&'a GroupEntry> {
        let index = self.cached_index();
        self.verify_group_with_index(entries, &index)
    }

    fn verify_group_with_index<'a>(
        &self,
        entries: &'a [GroupEntry],
        index: &ProfileIndex,
    ) -> Result<&'a GroupEntry> {
        Ok(verify_entries_with(entries, OWNER, |entry| {
            self.signed_by_with_index(index, entry.signer, &entry.signature_digest(), |keys| {
                entry.verify_checked(keys, &self.checked).is_ok()
            })
        })?)
    }

    /// Whether `user` is in a group by the group's own signed entries: in its latest one
    /// if `current`, else in any of them, for a folder entry signed when the group's
    /// members may have been others. A group since deleted counts by the entries it had.
    pub fn in_group(&self, group_id: GroupId, user: UserId, current: bool) -> bool {
        let index = self.cached_index();
        self.verified_groups(&index)
            .get(&group_id)
            .is_some_and(|verified| {
                if current {
                    verified.current_members.contains(&user)
                } else {
                    verified.ever_members.contains(&user)
                }
            })
    }

    /// Checks a folder's signed entries, oldest first, and returns the latest: each is
    /// signed by an approved person who was in the folder, or in a group it was shared
    /// with, by the entry before. `known` is how many of them this device has checked
    /// before; a newer last one counts only if its signer is in the folder or one of its
    /// groups now.
    pub fn verify_folder<'a>(
        &self,
        entries: &'a [FolderEntry],
        known: usize,
    ) -> Result<&'a FolderEntry> {
        Ok(verify_folder_entries(
            entries,
            |entry| {
                self.signed_by(entry.signer, &entry.signature_digest(), |keys| {
                    entry.verify_checked(keys, &self.checked).is_ok()
                })
            },
            |group, user, latest| {
                self.in_group(group, user, latest && known > 0 && entries.len() > known)
            },
        )?)
    }

    /// A group on the team, checked, with its latest entry.
    pub fn team_group(&self, group_id: GroupId) -> Result<(&GroupInfo, &GroupEntry)> {
        let index = self.cached_index();
        if let Some(verified) = self.verified_groups(&index).get(&group_id)
            && let Some(team_idx) = verified.team_index
        {
            let info = &self.team_groups[team_idx];
            return Ok((info, &info.entries[verified.latest_index]));
        }
        let info = self
            .team_groups
            .iter()
            .find(|info| info.entries.first().is_some_and(|e| e.group_id == group_id))
            .context("no such group")?;
        Ok((info, self.verify_group(&info.entries)?))
    }

    /// Whether a group is still on the team, as of the last sync; a deleted one isn't.
    pub fn group_exists(&self, group_id: GroupId) -> bool {
        self.team_groups
            .iter()
            .any(|info| info.entries.first().is_some_and(|e| e.group_id == group_id))
    }

    /// A group's name, if it checks out.
    pub fn group_name(&self, group_id: GroupId) -> String {
        self.team_group(group_id)
            .map(|(_, entry)| entry.name.clone())
            .or_else(|_| {
                let record = self.groups.get(&group_id).context("unknown")?;
                Ok::<_, anyhow::Error>(self.verify_group(&record.entries)?.name.clone())
            })
            .unwrap_or_else(|_| "a group".to_owned())
    }

    pub fn find_group(&self, name: &str) -> Result<GroupId> {
        let matches: Vec<GroupId> = self
            .team_groups
            .iter()
            .filter_map(|info| self.verify_group(&info.entries).ok())
            .filter(|entry| entry.name == name)
            .map(|entry| entry.group_id)
            .collect();
        match matches.as_slice() {
            [group_id] => Ok(*group_id),
            [] => bail!("no group named {name:?}"),
            _ => bail!("several groups are named {name:?}"),
        }
    }

    /// The keys of every group this account is in whose entries check out and whose
    /// secret opens, each generation of each.
    pub fn group_keyring(&self, keys: &AccountKeys) -> GroupKeyring {
        let mut keyring = GroupKeyring::default();
        for (&group_id, record) in &self.groups {
            // A group that doesn't check out is left out; whatever it shares stays shut.
            let _ = self.add_group_keys(&mut keyring, keys, group_id, record);
        }
        keyring
    }

    pub fn add_group_keys(
        &self,
        keyring: &mut GroupKeyring,
        keys: &AccountKeys,
        group_id: GroupId,
        record: &GroupRecord,
    ) -> Result<()> {
        let latest = self.verify_group(&record.entries)?;
        if latest.group_id != group_id || latest.generation != record.generation {
            bail!("the group's keys don't match its entries");
        }
        let secret =
            keys.unwrap_group_secret(&record.wrapped_secret, group_id, record.generation)?;
        keyring.add(latest, secret, &record.chain)?;
        Ok(())
    }
}

/// Writes a file atomically, readable only by the current user, creating its folder
/// (readable only by the current user) if needed.
pub fn write_private(path: &Path, contents: &[u8]) -> Result<()> {
    write_private_with(path, |file| {
        file.write_all(contents)?;
        Ok(())
    })
}

/// Streams `value` as compact JSON directly into an atomically renamed private (`0600`) file.
pub fn write_json_private<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<()> {
    write_private_with(path, |file| {
        let mut writer = BufWriter::with_capacity(256 * 1024, file);
        serde_json::to_writer(&mut writer, value)?;
        writer.flush()?;
        Ok(())
    })
}

fn write_private_with(path: &Path, write: impl FnOnce(&mut fs::File) -> Result<()>) -> Result<()> {
    let folder = path.parent().context("a profile path needs a folder")?;
    fs::create_dir_all(folder).with_context(|| format!("creating {}", folder.display()))?;
    restrict(folder, 0o700)?;
    let temporary = path.with_extension("tmp");
    let mut file = create_private_file(&temporary)?;
    restrict(&temporary, 0o600)?;
    write(&mut file)?;
    file.sync_all()?;
    fs::rename(&temporary, path)?;
    Ok(())
}

#[cfg(unix)]
fn create_private_file(path: &Path) -> Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("creating {}", path.display()))
}

#[cfg(not(unix))]
fn create_private_file(path: &Path) -> Result<fs::File> {
    fs::File::create(path).with_context(|| format!("creating {}", path.display()))
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .with_context(|| format!("setting permissions on {}", path.display()))
}

#[cfg(not(unix))]
fn restrict(_path: &Path, _mode: u32) -> Result<()> {
    Ok(())
}
