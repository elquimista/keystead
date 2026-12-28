//! Changing this account's Recovery Kit (0.40.0 and later): new words, so new keys, from a
//! device the person already has. The platform makes the new secret and keeps it, as it
//! keeps the account's, until the change is done; the vault holds the keys from it while
//! unlocked ([`Vault::start_kit_change`], [`Vault::resume_kit_change`]).
//!
//! A member's change waits for the owner, who approves the new keys after checking their
//! fingerprint with the person, as after a recovery. The owner's waits a set time (72
//! hours), during which any of the owner's devices can cancel it; if the device that started
//! it hasn't finished it a week later, it lapses. Then a sync on the
//! device that started it moves this account to the new keys: it gives its folders and
//! groups to them itself, while it still holds the old ones, seals its own logins and
//! settings with the new personal key, and says so ([`SyncSummary::kit_changed`]), for the
//! platform to keep the new secret instead of the old. The account's other devices are
//! signed out; it adds them again from this one.

use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use keystead_core::api::{
    EscrowedKey, FinishOwnerChangeRequest, KeyChangeRequest, KeyChangeWaiting, OwnerChain,
    OwnerChangeFinished, OwnerChangeState, OwnerChangeWaiting, OwnerKeyChangeRequest,
    RestoreFolderKeyRequest, RestoreGroupSecretRequest,
};
use keystead_core::directory::{
    DirectoryEntry, EarlierOwnerKeys, KeyChange, OwnerAnchor, OwnerHandover, SignedBefore,
    follow_owner, signature_digest,
};
use keystead_core::groups::GroupEntry;
use keystead_core::ids::DeviceId;
use keystead_core::items::EncryptedItem;
use keystead_core::keys::{AccountKeys, AccountPublicKeys, AccountSecret};
use keystead_core::settings::Settings;

use super::{SyncSummary, Vault};
use crate::http::Failure;
use crate::profile::{
    KitChangeEnd, KitChangeEnded, KitRestore, MAX_RECOVERED_KEYS, OWNER, OwnerChangeNotice,
    WaitingKitChange,
};

/// Changing a Recovery Kit came with 0.40.0.
const NEEDS_0_40: &str = "the server is older than Keystead 0.40.0 and can't change a \
                          Recovery Kit; update it to 0.40.0 or later";

/// What this run knows of a change of this account's kit.
#[derive(Default)]
pub(super) struct KitRun {
    /// The keys from the new secret the platform keeps, while a change started here waits.
    new_keys: Option<AccountKeys>,
    /// When this run got them: a sync that began before can't tell whether the change
    /// still waits.
    since: Option<Instant>,
    /// A change of this account's kit waiting for the owner, as the last sync said.
    member: Option<KeyChangeWaiting>,
    /// The owner's change while it waits, as the last sync said (owner only).
    owner: Option<OwnerChangeWaiting>,
    /// A sync has said whether one waits. Until then, the profile says what an earlier run's
    /// last sync did.
    heard: bool,
    /// Moved to the new keys on unlocking, as an earlier run had done without its app
    /// hearing so: the settings as the old keys opened them, for the next sync to seal again
    /// with the new ones before it says the change is done.
    resealing: Option<Settings>,
    /// Moved to the new keys, and no sync has said so yet: one that failed after moving.
    untold: bool,
}

impl KitRun {
    /// What the last sync page said about changes of this account's kit.
    pub(super) fn heard(
        &mut self,
        member: Option<KeyChangeWaiting>,
        owner: Option<OwnerChangeWaiting>,
    ) {
        self.member = member;
        self.owner = owner;
        self.heard = true;
    }

    /// The change that waits, as the last sync said, for the profile to keep.
    fn waiting(&self) -> Option<WaitingKitChange> {
        if let Some(waiting) = &self.owner {
            return Some(WaitingKitChange {
                device_id: waiting.device_id,
                device_name: waiting.device_name.clone(),
                started_at: waiting.started_at,
                until: waiting.finishes_at,
                lapses_at: waiting.lapses_at,
                fingerprint: waiting.handover.to.fingerprint(),
                owner: true,
            });
        }
        self.member.as_ref().map(|waiting| WaitingKitChange {
            device_id: waiting.device_id,
            device_name: waiting.device_name.clone(),
            started_at: waiting.started_at,
            until: waiting.expires_at,
            lapses_at: Some(waiting.expires_at),
            fingerprint: waiting.keys.fingerprint(),
            owner: false,
        })
    }
}

/// A change of this account's Recovery Kit while it waits, for the app to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KitChangeState {
    /// Started on this device, which finishes it.
    pub here: bool,
    /// The device it was started on. If it's signed out or removed, the change ends without
    /// being done, so apps say so first.
    pub device_id: DeviceId,
    pub device_name: String,
    /// Unix seconds.
    pub started_at: i64,
    /// For a member's change, when it lapses unless the owner approves it; for the owner's,
    /// when it takes effect. Unix seconds.
    pub until: i64,
    /// When it lapses if it isn't done, in Unix seconds. `None` for the owner's on a server
    /// before 0.56.0, where it waits until it's cancelled.
    pub lapses_at: Option<i64>,
    /// The new keys' fingerprint, which a member reads to the owner.
    pub fingerprint: String,
    /// The owner's own change, which waits until `until` instead of for an approval.
    pub owner: bool,
}

/// What starting a change gives the app to show: the new keys' fingerprint.
#[derive(Clone, Debug)]
pub struct KitChangeStarted {
    pub fingerprint: String,
    /// The owner's change: it takes effect on its own after the wait.
    pub owner: bool,
    /// Why it isn't known whether it started: the server's answer never came, though it may
    /// have had the request. The platform keeps the new secret, the only one there is if it
    /// did, and the next sync says: it waits ([`Vault::kit_change`]), or it ended
    /// ([`SyncSummary::kit_change_ended`], [`KitChangeEnd::NotStarted`]).
    pub unanswered: Option<String>,
}

/// Whether the server may have done what it was asked though this is how that ended: no
/// answer came, or one from it, or a proxy in front of it, about its own trouble.
fn may_be_done(failure: &Failure) -> bool {
    matches!(
        failure,
        Failure::Transport(_) | Failure::Status { code: 500.., .. }
    )
}

impl Vault {
    /// Starts changing this account's Recovery Kit to `new_secret`, which the platform
    /// keeps, as it keeps the account's, until a sync says the change is done or ended.
    /// From now on the old kit adds no device. A member's change waits for the owner to
    /// approve the new keys' fingerprint; the owner's, for the server's wait.
    pub fn start_kit_change(&mut self, new_secret: &AccountSecret) -> Result<KitChangeStarted> {
        if !self.server_health()?.key_changes {
            bail!(NEEDS_0_40);
        }
        // As the directory is now: the owner may have approved this account since.
        self.users()?;
        let new = AccountKeys::derive(new_secret);
        let me = self.profile.user_id;
        let current = self.profile.trusted_entry(me).context(
            "the owner hasn't approved this account yet; change your kit once they have",
        )?;
        let revision = current
            .revision
            .checked_add(1)
            .context("this account's keys can't change again")?;
        let owner = me == OWNER;
        // Kept before asking, in case this run ends before the answer comes.
        self.set_unanswered(true);
        self.save()?;
        let answer = if owner {
            let request = OwnerKeyChangeRequest {
                handover: OwnerHandover::sign(revision, &self.keys, &new),
            };
            self.call(|client| client.post::<_, ()>("/v1/owner/key-change", &request))
        } else {
            let request = KeyChangeRequest {
                change: KeyChange::sign(me, revision, &self.keys, &new),
            };
            self.call(|client| client.post::<_, ()>("/v1/key-change", &request))
        };
        let unanswered = match &answer {
            Ok(Err(failure)) if may_be_done(failure) => Some(failure.to_string()),
            _ => {
                self.set_unanswered(false);
                // The next sync saves it if this can't.
                let _ = self.save();
                None
            }
        };
        match answer? {
            Ok(()) => {}
            Err(_) if unanswered.is_some() => {}
            Err(Failure::Status {
                code: 404 | 405, ..
            }) => bail!(NEEDS_0_40),
            Err(error) => return Err(error.into()),
        }
        let fingerprint = new.public().fingerprint();
        self.kit.new_keys = Some(new);
        self.kit.since = Some(Instant::now());
        self.prepare_kit_restores();
        Ok(KitChangeStarted {
            fingerprint,
            owner,
            unanswered,
        })
    }

    /// Whether the server's answer to starting a change here is still to come.
    fn set_unanswered(&mut self, unanswered: bool) {
        self.profile
            .replace(|profile| &mut profile.kit_change_unanswered, unanswered);
    }

    /// The new secret again, after unlocking, while a change started on this device waits:
    /// a sync finishes the change with it once it's approved, or its wait is over. If an
    /// earlier run finished it but its app never heard so (it locked or quit before the
    /// sync's answer), and still keeps the old secret as the account's, this moves to the
    /// new keys at once, as what's here opens only with them now; the next sync says the
    /// change is done, for the platform to keep the new secret.
    pub fn resume_kit_change(&mut self, new_secret: &AccountSecret) {
        let new = AccountKeys::derive(new_secret);
        let new_public = new.public();
        if self.keys.public() == new_public {
            return;
        }
        if self.moved_to(&new_public) {
            let settings = self.take_new_keys(new);
            // The next sync saves it if this can't.
            let _ = self.save();
            self.kit.resealing = Some(settings);
            return;
        }
        self.kit.new_keys = Some(new);
        self.kit.since = Some(Instant::now());
        self.prepare_kit_restores();
    }

    /// Whether this account has moved to `new` already: the owner's keys pinned here, as
    /// after finishing the hand-over on this device; a member's approved in the directory.
    fn moved_to(&self, new: &AccountPublicKeys) -> bool {
        let me = self.profile.user_id;
        (me == OWNER && self.profile.owner == *new)
            || self
                .profile
                .trusted_entry(me)
                .is_some_and(|entry| entry.keys == *new)
    }

    /// Stops a change of this account's kit before it's done, from any of its devices. On
    /// the device that started it, the platform drops the new secret.
    pub fn cancel_kit_change(&mut self) -> Result<()> {
        self.profile.kit_restores.clear();
        let me = self.profile.user_id;
        let path = if me == OWNER {
            "/v1/owner/key-change".to_owned()
        } else {
            format!("/v1/users/{me}/recovery")
        };
        match self.call(|client| client.delete::<()>(&path))? {
            Ok(()) | Err(Failure::Status { code: 404, .. }) => {}
            Err(error) => return Err(error.into()),
        }
        self.kit.new_keys = None;
        self.kit.since = None;
        self.forget_waiting_change();
        self.save()
    }

    /// Nothing waits any more, as this device just saw to: nothing to say about it.
    fn forget_waiting_change(&mut self) {
        self.kit.member = None;
        self.kit.owner = None;
        self.set_unanswered(false);
        self.profile
            .replace(|profile| &mut profile.kit_change_waiting, None);
    }

    /// Another of the account's devices was just removed from here. A change of the kit
    /// started on it ended with it, as the person was told before removing it.
    pub(super) fn removed_device(&mut self, device: DeviceId) {
        if self
            .kit_change()
            .is_some_and(|change| change.device_id == device)
        {
            self.forget_waiting_change();
        }
    }

    /// A change of this account's kit while it waits, as the last sync said, in an earlier
    /// run if this one hasn't had one.
    pub fn kit_change(&self) -> Option<KitChangeState> {
        let waiting = if self.kit.heard {
            self.kit.waiting()
        } else {
            // Not one that was done since: this account has its keys now.
            self.profile
                .kit_change_waiting
                .clone()
                .filter(|waiting| !self.has_keys(&waiting.fingerprint))
        }?;
        Some(KitChangeState {
            here: waiting.device_id == self.profile.device_id,
            device_id: waiting.device_id,
            device_name: waiting.device_name,
            started_at: waiting.started_at,
            until: waiting.until,
            lapses_at: waiting.lapses_at,
            fingerprint: waiting.fingerprint,
            owner: waiting.owner,
        })
    }

    /// Whether this account's keys are the ones with `fingerprint`.
    fn has_keys(&self, fingerprint: &str) -> bool {
        self.keys.public().fingerprint() == fingerprint
    }

    /// After a sync: keeps the change that waits in the profile, and once none does any
    /// more, says it ended, and why, unless it was done. Every device of the account says
    /// so, not only the one it was started on: that one may be gone, and whoever saved the
    /// new kit would otherwise find out only when they need it.
    pub(super) fn note_kit_change(&mut self, summary: &SyncSummary) {
        if let Some(waiting) = self.kit.waiting() {
            self.profile
                .replace(|profile| &mut profile.kit_change_waiting, Some(waiting));
            self.profile
                .replace(|profile| &mut profile.kit_change_ended, None);
            self.set_unanswered(false);
            return;
        }
        if self.kit.new_keys.is_some() {
            // Started here, and not known to have ended: the sync may have begun before it.
            return;
        }
        let ended = match self.profile.kit_change_waiting.clone() {
            Some(waiting) if self.has_keys(&waiting.fingerprint) => None,
            Some(waiting) => {
                let here = waiting.device_id == self.profile.device_id;
                let gone = if here {
                    false
                } else {
                    match self.devices() {
                        Ok(devices) => !devices.iter().any(|row| row.id == waiting.device_id),
                        // Said after the next sync instead.
                        Err(_) => return,
                    }
                };
                Some(KitChangeEnded {
                    device_name: waiting.device_name,
                    here,
                    owner: waiting.owner,
                    why: if gone {
                        KitChangeEnd::DeviceGone
                    } else if waiting.lapses_at.is_some_and(|at| unix_now() >= at) {
                        KitChangeEnd::Lapsed
                    } else {
                        KitChangeEnd::Cancelled
                    },
                })
            }
            // Started here and cancelled elsewhere before a sync here saw it wait, or asked
            // for here, and the server never had it.
            None if summary.kit_change_ended => Some(KitChangeEnded {
                device_name: String::new(),
                here: true,
                owner: self.profile.user_id == OWNER,
                why: if self.profile.kit_change_unanswered {
                    KitChangeEnd::NotStarted
                } else {
                    KitChangeEnd::Cancelled
                },
            }),
            None => {
                // Done since, if one was asked for here.
                self.set_unanswered(false);
                return;
            }
        };
        self.set_unanswered(false);
        self.profile
            .replace(|profile| &mut profile.kit_change_waiting, None);
        if ended.is_some() {
            self.profile
                .replace(|profile| &mut profile.kit_change_ended, ended);
        }
    }

    /// That a change of this account's kit ended without being done, until the person
    /// dismisses it.
    pub fn kit_change_ended(&self) -> Option<&KitChangeEnded> {
        self.profile.kit_change_ended.as_ref()
    }

    pub fn dismiss_kit_change_ended(&mut self) -> Result<()> {
        self.profile
            .replace(|profile| &mut profile.kit_change_ended, None);
        self.save()
    }

    /// After a sync: moves this account to its new keys if the change started here was
    /// approved, or its wait is over; says so if it ended without. `began` is when the
    /// sync's fetch began.
    pub(super) fn progress_kit_change(&mut self, began: Instant, summary: &mut SyncSummary) {
        // Moved to the new keys on unlocking: the rest of the move, then say so.
        if let Some(settings) = self.kit.resealing.take() {
            self.finish_switch(settings, summary);
            summary.kit_changed = true;
            return;
        }
        let Some(new) = self.kit.new_keys.as_ref() else {
            return;
        };
        let new_public = new.public();
        let me = self.profile.user_id;
        // Done already: approved (a member), or finished in an earlier run (the owner).
        let done = self.moved_to(&new_public);
        if me == OWNER && !done {
            let ready = self.kit.owner.as_ref().filter(|waiting| {
                waiting.device_id == self.profile.device_id && waiting.handover.to == new_public
            });
            if let Some(waiting) = ready {
                if unix_now() < waiting.finishes_at {
                    return;
                }
                let waiting = waiting.clone();
                if let Err(error) = self.finish_owner_change(&waiting, summary) {
                    summary.rekey_problems.push(format!(
                        "couldn't finish changing your Recovery Kit ({error:#})"
                    ));
                }
                return;
            }
        } else if done {
            if let Some(new) = self.kit.new_keys.take() {
                self.switch_keys(new, summary);
                summary.kit_changed = true;
            }
            self.kit.since = None;
            return;
        } else if self.kit.member.is_some() {
            return;
        }
        // Nothing waits any more, and the sync began after this run had the new keys:
        // someone cancelled it, the owner started a recovery instead, or it lapsed. Or the
        // owner approved it after this sync fetched the directory and before its last page:
        // the directory now says which.
        if !self.kit.since.is_some_and(|since| began >= since) {
            return;
        }
        if me != OWNER {
            if self.users().is_err() {
                // Asked again at the next sync.
                return;
            }
            let approved = self
                .profile
                .trusted_entry(me)
                .is_some_and(|entry| entry.keys == new_public);
            if approved && let Some(new) = self.kit.new_keys.take() {
                self.switch_keys(new, summary);
                self.kit.since = None;
                summary.kit_changed = true;
                return;
            }
            if self
                .profile
                .directory
                .iter()
                .any(|entry| entry.user_id == me && entry.recovering && entry.kit_change)
            {
                return;
            }
        }
        self.kit.new_keys = None;
        self.kit.since = None;
        self.profile.kit_restores.clear();
        let _ = self.save();
        summary.kit_change_ended = true;
    }

    /// While a change started here waits: this account's folder keys and group secrets,
    /// wrapped for the new keys, kept in the profile, for any that came or got a new key
    /// since. Taken before a sync takes anything in, so what one takes away is still there
    /// to give back once the change is done.
    pub(super) fn prepare_kit_restores(&mut self) {
        let Some(new) = self.kit.new_keys.as_ref() else {
            return;
        };
        let new_public = new.public();
        let have: Vec<_> = self
            .profile
            .kit_restores
            .iter()
            .map(KitRestore::place)
            .collect();
        let mut more = Vec::new();
        for (&group_id, record) in &self.profile.groups {
            if have.contains(&(None, Some(group_id), record.generation)) {
                continue;
            }
            let Ok(secret) =
                self.keys
                    .unwrap_group_secret(&record.wrapped_secret, group_id, record.generation)
            else {
                continue;
            };
            if let Ok(wrapped_secret) =
                new_public.wrap_group_secret(&secret, group_id, record.generation)
            {
                more.push(KitRestore::Group {
                    group_id,
                    generation: record.generation,
                    wrapped_secret,
                });
            }
        }
        for (&folder_id, record) in &self.profile.folders {
            if record.via_group.is_some()
                || have.contains(&(Some(folder_id), None, record.generation))
            {
                continue;
            }
            let Ok(key) = record.open_key(&self.keys, &self.groups, folder_id) else {
                continue;
            };
            if let Ok(wrapped_key) = new_public.wrap_folder_key(&key, folder_id) {
                more.push(KitRestore::Folder {
                    folder_id,
                    generation: record.generation,
                    wrapped_key,
                });
            }
        }
        if more.is_empty() {
            return;
        }
        // A newer key's copy replaces the older one's.
        for restore in &more {
            let (folder, group, _) = restore.place();
            self.profile.kit_restores.retain(|kept| {
                let (kept_folder, kept_group, _) = kept.place();
                (kept_folder, kept_group) != (folder, group)
            });
        }
        self.profile.kit_restores.extend(more);
        let _ = self.save();
    }

    /// Gives the account's folders and groups to its new keys, from the copies kept for
    /// them, until each is done or no longer waits for one (a newer key reached it, or it's
    /// gone); the rest the next sync tries again.
    pub(super) fn give_kit_restores(&mut self, summary: &mut SyncSummary) {
        if self.kit.new_keys.is_some() || self.profile.kit_restores.is_empty() {
            return;
        }
        let me = self.profile.user_id;
        let mut group_jobs = Vec::new();
        let mut folder_jobs = Vec::new();
        for restore in self.profile.kit_restores.clone() {
            match &restore {
                KitRestore::Group {
                    group_id,
                    generation,
                    wrapped_secret,
                } => {
                    let path = format!("/v1/groups/{group_id}/members/{me}/secret");
                    let request = RestoreGroupSecretRequest {
                        generation: *generation,
                        wrapped_secret: wrapped_secret.clone(),
                    };
                    group_jobs.push((restore, path, request));
                }
                KitRestore::Folder {
                    folder_id,
                    generation,
                    wrapped_key,
                } => {
                    let path = format!("/v1/folders/{folder_id}/members/{me}/key");
                    let request = RestoreFolderKeyRequest {
                        generation: *generation,
                        wrapped_key: wrapped_key.clone(),
                    };
                    folder_jobs.push((restore, path, request));
                }
            }
        }
        let mut left = Vec::new();
        // Groups first: folders shared with them open through them.
        for (restore, outcome) in self
            .put_restores_parallel(group_jobs, &[403, 404, 409])
            .into_iter()
            .chain(self.put_restores_parallel(folder_jobs, &[403, 404, 409]))
        {
            if let Err(error) = outcome {
                summary.rekey_problems.push(format!(
                    "couldn't give your new keys a folder or group yet ({error:#})"
                ));
                left.push(restore);
            }
        }
        if self.profile.kit_restores != left {
            self.profile.kit_restores = left;
            let _ = self.save();
        }
    }

    /// A member's change approved: the directory a sync just fetched lists this account's
    /// new keys, approved by the owner. Moves to them before the sync takes anything else
    /// in, as what it brings may already be waiting for copies for the new keys.
    pub(super) fn switch_if_approved(
        &mut self,
        entries: &[DirectoryEntry],
        summary: &mut SyncSummary,
    ) {
        let me = self.profile.user_id;
        let Some(new) = self.kit.new_keys.as_ref() else {
            return;
        };
        if me == OWNER {
            return;
        }
        let new_public = new.public();
        let approved = entries.iter().any(|entry| {
            entry.user_id == me
                && entry.keys == new_public
                && entry
                    .verify_checked(self.profile.owner_keys(), &self.profile.checked)
                    .is_ok()
        });
        if approved && let Some(new) = self.kit.new_keys.take() {
            self.switch_keys(new, summary);
            self.kit.since = None;
            self.kit.member = None;
            summary.kit_changed = true;
        }
    }

    /// The owner's change, after the wait: signs the owner's entry for the new keys with
    /// them, and the list of what the old keys had signed; wraps members' escrowed personal
    /// keys for the new ones; then pins them here and moves this account to them.
    fn finish_owner_change(
        &mut self,
        waiting: &OwnerChangeWaiting,
        summary: &mut SyncSummary,
    ) -> Result<()> {
        let new = self
            .kit
            .new_keys
            .take()
            .context("this device doesn't hold the new keys")?;
        match self.hand_owner_keys_over(&new, waiting) {
            Ok(revoked_invites) => {
                self.kit.since = None;
                self.kit.owner = None;
                self.switch_keys(new, summary);
                summary.kit_changed = true;
                summary.revoked_invites = revoked_invites;
                Ok(())
            }
            Err(error) => {
                // Kept for the next sync to try again.
                self.kit.new_keys = Some(new);
                Err(error)
            }
        }
    }

    /// Finishes the owner's change on the server, and pins the new keys here. Returns the
    /// invites that stopped working.
    fn hand_owner_keys_over(
        &mut self,
        new: &AccountKeys,
        waiting: &OwnerChangeWaiting,
    ) -> Result<Vec<String>> {
        let state: OwnerChangeState =
            self.call(|client| client.get("/v1/owner/key-change", &[]))??;
        let current = self
            .profile
            .trusted_entry(OWNER)
            .cloned()
            .context("the owner's entry doesn't check out")?;
        if waiting.handover.from != current.keys
            || waiting.handover.revision != current.revision + 1
        {
            bail!("the owner's keys changed since this change started; cancel it");
        }
        let old_public = current.keys.clone();
        // What this app holds that the old keys signed, in case the server left any out,
        // and what only the owner signs, from the directory.
        let items = self
            .profile
            .items
            .values()
            .filter(|item| item.author == OWNER && item.verify(&old_public).is_ok())
            .map(EncryptedItem::signature_digest);
        let groups = self
            .profile
            .team_groups
            .iter()
            .flat_map(|group| &group.entries)
            .filter(|entry| entry.signer == OWNER && entry.verify(&old_public).is_ok())
            .map(GroupEntry::signature_digest);
        let directory = self.profile.directory.iter().flat_map(|entry| {
            entry
                .approval
                .iter()
                .chain(entry.removal.iter())
                .chain(entry.retired.iter().map(|retired| &retired.approval))
                .map(|signature| signature_digest(signature.as_slice()))
                .collect::<Vec<_>>()
        });
        let lists = self
            .profile
            .signed_before
            .iter()
            .chain(
                self.profile
                    .earlier_owners
                    .iter()
                    .map(|earlier| &earlier.signed),
            )
            .map(|list| signature_digest(list.approval.as_slice()));
        let mut signed_before = SignedBefore::new(
            OWNER,
            current.revision,
            state
                .signed
                .into_iter()
                .chain(items)
                .chain(groups)
                .chain(directory)
                .chain(lists),
        );
        signed_before.approve(new);
        let mut entry = DirectoryEntry::new(OWNER, &current.name, new.public());
        entry.revision = waiting.handover.revision;
        entry.approve(new);
        // Every member's escrowed key, or none: the server takes them all or nothing.
        let mut escrows = Vec::new();
        for escrowed in &state.escrows {
            let key = self
                .keys
                .unwrap_personal_key(&escrowed.wrapped_key, escrowed.user_id)
                .with_context(|| {
                    format!(
                        "{}'s personal key in escrow doesn't open with your keys",
                        self.profile.user_name(escrowed.user_id)
                    )
                })?;
            escrows.push(EscrowedKey {
                user_id: escrowed.user_id,
                wrapped_key: new.public().wrap_personal_key(&key, escrowed.user_id)?,
            });
        }
        let request = FinishOwnerChangeRequest {
            approval: entry.approval.clone().expect("just approved"),
            signed_before: signed_before.clone(),
            escrows,
        };
        let finished: OwnerChangeFinished =
            self.call(|client| client.post("/v1/owner/key-change/finish", &request))??;
        // The new keys are the owner's here from now on, the old ones only for what they
        // had signed, as every member's app will have it.
        let revision = waiting.handover.revision;
        {
            let profile = &mut *self.profile;
            profile.earlier_owners.push(EarlierOwnerKeys {
                revision: current.revision,
                keys: old_public,
                signed: signed_before.clone(),
            });
            profile.owner = new.public();
            profile.owner_revision = revision;
            if profile.signed_before(OWNER, current.revision).is_none() {
                profile.signed_before.push(signed_before);
            }
            let pinned = profile.key_revisions.entry(OWNER).or_insert(0);
            *pinned = (*pinned).max(revision);
            profile.invalidate_cache();
        }
        self.save()?;
        Ok(finished.revoked_invites)
    }

    /// Moves this account to its new keys while this device still holds the old ones: the
    /// account's folders and groups get copies for the new keys (kept in the profile first,
    /// so none is lost if giving them back fails), the old personal key goes with the new
    /// keys to open what it sealed, and the settings are sealed again. Its picture is kept
    /// to sign again once the directory lists the new keys. What was shared with it
    /// directly comes back through others' apps, as after a recovery.
    fn switch_keys(&mut self, new: AccountKeys, summary: &mut SyncSummary) {
        let settings = self.take_new_keys(new);
        if let Err(error) = self.save() {
            summary.rekey_problems.push(format!("{error:#}"));
        }
        self.finish_switch(settings, summary);
    }

    /// The part of moving to the new keys this device does on its own, while it still
    /// holds the old ones: copies of the account's folders and groups for the new keys,
    /// kept to give them, the old personal key wrapped for the new keys, its picture kept
    /// to sign again; then the new keys are this vault's. Returns the settings as the old
    /// keys open them, to seal again. Until a sync says the change is done, each says so.
    fn take_new_keys(&mut self, new: AccountKeys) -> Settings {
        let me = self.profile.user_id;
        let new_public = new.public();
        let settings = self.settings();
        // Copies of anything not prepared yet, while the old keys still open it.
        self.kit.new_keys = Some(new);
        self.prepare_kit_restores();
        let Some(new) = self.kit.new_keys.take() else {
            return settings;
        };
        let earlier = new_public.wrap_personal_key(&self.keys.personal_key(), me);
        self.keep_avatar_for_new_keys(&new_public);
        // The groups' copies here are for the new keys once given to them (by an earlier
        // run, when unlocking), for the old ones until then.
        let mut keyring = self.profile.group_keyring(&new);
        for (&group_id, record) in &self.profile.groups {
            if !keyring.contains(group_id) {
                let _ = self
                    .profile
                    .add_group_keys(&mut keyring, &self.keys, group_id, record);
            }
        }
        self.groups = keyring;
        self.keys = new;
        self.clear_unlocked_key_caches();
        if let Ok(wrapped) = earlier
            && self.profile.recovered_personal_keys.len() < MAX_RECOVERED_KEYS
        {
            self.profile.recovered_personal_keys.push(wrapped);
        }
        self.kit.untold = true;
        settings
    }

    /// The rest of moving to the new keys, with the server: the account's folders and
    /// groups given to them, and its settings sealed again.
    fn finish_switch(&mut self, settings: Settings, summary: &mut SyncSummary) {
        self.give_kit_restores(summary);
        if settings != Default::default()
            && let Err(error) = self.change_settings(settings)
        {
            summary.rekey_problems.push(format!(
                "couldn't seal your settings with your new keys ({error:#})"
            ));
        }
    }

    /// Follows the owner's hand-overs if the directory names the owner at a later revision
    /// than this device pinned: every step must hold together from the keys it pinned, and
    /// keep the earlier ones it took. Then the owner's keys here are the new ones, and the
    /// old count only for what they had signed. Says so, once, on a member's device.
    pub(super) fn follow_owner(&mut self, entries: &[DirectoryEntry]) -> Result<bool> {
        let Some(owner) = entries.iter().find(|entry| entry.user_id == OWNER) else {
            return Ok(false);
        };
        if owner.revision <= self.profile.owner_revision {
            return Ok(false);
        }
        let chain: OwnerChain = match self.call(|client| client.get("/v1/owner/keys", &[]))? {
            Ok(chain) => chain,
            Err(Failure::Status {
                code: 404 | 405, ..
            }) => bail!(UNCHECKED_OWNER),
            Err(error) => return Err(error.into()),
        };
        let followed = follow_owner(
            OwnerAnchor::Pinned(&self.profile.owner, self.profile.owner_revision),
            &chain.steps,
        )
        .map_err(|_| anyhow::anyhow!(UNCHECKED_OWNER))?;
        if followed.revision != owner.revision || followed.keys != owner.keys {
            bail!(UNCHECKED_OWNER);
        }
        // One hand-over for each revision: the server can't show another later.
        for kept in &self.profile.earlier_owners {
            if !followed.earlier.contains(kept) {
                bail!(
                    "the server shows the team's owner changing their keys in two different \
                     ways. Don't trust this server, and tell the owner."
                );
            }
        }
        let fingerprint = followed.keys.fingerprint();
        let profile = &mut *self.profile;
        for earlier in &followed.earlier {
            if profile.signed_before(OWNER, earlier.revision).is_none() {
                profile.signed_before.push(earlier.signed.clone());
            }
        }
        profile.owner = followed.keys;
        profile.owner_revision = followed.revision;
        profile.earlier_owners = followed.earlier;
        let pinned = profile.key_revisions.entry(OWNER).or_insert(0);
        *pinned = (*pinned).max(followed.revision);
        if profile.user_id != OWNER {
            profile.owner_change_notice = Some(OwnerChangeNotice {
                revision: followed.revision,
                at: unix_now(),
                fingerprint,
            });
        }
        profile.invalidate_cache();
        Ok(true)
    }

    /// Whether this account moved to new keys and no sync has said so yet, as after one
    /// that failed once it had: true once, for the sync to say so.
    pub(super) fn kit_change_untold(&mut self) -> bool {
        std::mem::take(&mut self.kit.untold)
    }

    /// That the team's owner changed their Recovery Kit, until the person dismisses it.
    pub fn owner_change_notice(&self) -> Option<&OwnerChangeNotice> {
        self.profile.owner_change_notice.as_ref()
    }

    pub fn dismiss_owner_change_notice(&mut self) -> Result<()> {
        if self.profile.owner_change_notice.is_some() {
            self.profile.owner_change_notice = None;
            self.save()?;
        }
        Ok(())
    }
}

/// What a device says when the owner's keys changed in a way it can't follow.
const UNCHECKED_OWNER: &str = "the team's owner has new keys that this device can't check \
                               against the ones it trusts. Don't trust this server, and tell \
                               the owner.";

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64)
}
