//! Archiving logins whose accounts are no longer in use: closed, or blocked by their admin.
//! An archived login keeps everything it has; apps show it apart from the rest, and leave it
//! out of search and password checks. A folder can be archived as a whole, with its logins
//! (see docs/format.md).

use std::collections::{BTreeSet, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use keystead_core::api::Role;
use keystead_core::ids::ItemId;
use keystead_core::items::{Archived, MAX_ARCHIVE_REASON, Overview};

use super::{
    BATCH_LOGINS, EditOutcome, FOLDER_SEPARATOR, NewVersion, People, Vault, without_password,
};

/// Where a login is, as far as working out which folders are archived goes.
#[derive(Clone, Copy, Debug)]
pub struct LoginPlace<'a> {
    /// Its folder, by name, if it's in one of yours.
    pub folder: Option<&'a str>,
    pub archived: bool,
    /// The folder it was archived with, by name, if it was archived with its whole folder
    /// and that's one of yours.
    pub archived_with: Option<&'a str>,
}

/// Whether `folder` is `inside` or one of the folders in it.
pub fn in_folder(folder: &str, inside: &str) -> bool {
    folder
        .strip_prefix(inside)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(FOLDER_SEPARATOR))
}

/// The folders archived as a whole, by name: ones with logins in them or in the folders inside
/// them, every one archived, and at least one with that folder ([`Vault::archive_folder`]).
/// Archiving logins one at a time doesn't make a folder one, unless others in it were archived
/// with it before. Apps show these, with the folders inside them, in Archive rather than among
/// the folders in use.
pub fn archived_folders(logins: &[LoginPlace<'_>]) -> BTreeSet<String> {
    let mut candidates: BTreeSet<&str> = BTreeSet::new();
    let mut seen_unarchived: HashSet<&str> = HashSet::new();
    let mut unarchived_prefixes: HashSet<&str> = HashSet::new();

    for login in logins {
        if login.archived {
            if let (Some(with), Some(folder)) = (login.archived_with, login.folder)
                && in_folder(folder, with)
            {
                candidates.insert(with);
            }
        } else if let Some(folder) = login.folder
            && seen_unarchived.insert(folder)
        {
            unarchived_prefixes.insert(folder);
            for (pos, _) in folder.match_indices(FOLDER_SEPARATOR) {
                unarchived_prefixes.insert(&folder[..pos]);
            }
        }
    }

    candidates
        .into_iter()
        .filter(|candidate| !unarchived_prefixes.contains(candidate))
        .map(str::to_owned)
        .collect()
}

/// Now, in seconds since 1970.
fn now() -> Result<i64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("the clock is before 1970")?
        .as_secs()
        .try_into()
        .unwrap_or(i64::MAX))
}

fn checked_reason(reason: &str) -> Result<String> {
    let reason = reason.trim();
    if reason.chars().count() > MAX_ARCHIVE_REASON {
        bail!("why it's archived can be at most {MAX_ARCHIVE_REASON} characters");
    }
    Ok(reason.to_owned())
}

/// What archiving or unarchiving several logins did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ArchivedMany {
    pub changed: usize,
    /// Ones already so: archived with that reason, or in use.
    pub unchanged: usize,
    /// Ones you can only view, left as they are.
    pub view_only: usize,
    /// Ones someone saved a newer version of first, left as they saved them.
    pub changed_first: usize,
}

impl Vault {
    /// Whether the server stores archived logins (0.27.0 and later, as item format 8), as
    /// far as it last said.
    pub fn server_takes_archive(&self) -> bool {
        self.server_takes_website_icons()
    }

    /// Archives a login, now, with why in a few words (empty for no reason given), for
    /// everyone who has it. One already archived keeps when it was, and takes the new
    /// reason. Needs edit access.
    pub fn archive(&mut self, item_id: ItemId, reason: &str) -> Result<EditOutcome> {
        let reason = checked_reason(reason)?;
        self.sync_first()?;
        self.check_can_edit(item_id)?;
        let (mut overview, details) = self.open_item(item_id)?;
        if !rearchive(&mut overview, &reason, now()?) {
            return self.unchanged(item_id);
        }
        self.update(item_id, &overview, &details)
    }

    /// Brings an archived login back into use, for everyone who has it, as it was before.
    pub fn unarchive(&mut self, item_id: ItemId) -> Result<EditOutcome> {
        self.sync_first()?;
        self.check_can_edit(item_id)?;
        let (mut overview, details) = self.open_item(item_id)?;
        if overview.archived.take().is_none() {
            return self.unchanged(item_id);
        }
        self.update(item_id, &overview, &details)
    }

    /// Archives several logins at once, each as [`archive`](Self::archive) does, after one
    /// sync, a batch at a time with a 0.19.0 server: much quicker than one by one. Ones you
    /// can only view, and ones already archived for that reason, stay as they are.
    pub fn archive_many(&mut self, item_ids: &[ItemId], reason: &str) -> Result<ArchivedMany> {
        let reason = checked_reason(reason)?;
        let now = now()?;
        self.change_many(item_ids, |overview| rearchive(overview, &reason, now))
    }

    /// Archives a folder as a whole, for everyone who has it: every login in it and in the
    /// folders inside it, with why in a few words (empty for none), each saying it was
    /// archived with this folder, so the folder goes to Archive with them. Logins already
    /// archived on their own stay as they are, unless all of them are: then they too say this
    /// folder, keeping when and why. Logins you can only view stay in use, and so the folder
    /// stays among those in use. Needs manage access to the folder.
    pub fn archive_folder(&mut self, folder: &str, reason: &str) -> Result<ArchivedMany> {
        let reason = checked_reason(reason)?;
        self.sync_first()?;
        let folder_id = self.profile.find_folder(&self.keys, &self.groups, folder)?;
        if self.profile.folder_role(folder_id) != Role::Manage {
            bail!("you need manage access to archive {folder:?}");
        }
        let inside: Vec<_> = self
            .list()?
            .into_iter()
            .filter(|row| {
                row.folder
                    .as_deref()
                    .is_some_and(|name| in_folder(name, folder))
            })
            .collect();
        if inside.is_empty() {
            bail!("{folder:?} has no logins to archive; delete it instead");
        }
        let all_archived = inside.iter().all(|row| row.archived_at.is_some());
        let ids: Vec<ItemId> = inside.iter().map(|row| row.id).collect();
        let now = now()?;
        self.change_many(&ids, |overview| match &mut overview.archived {
            None => {
                overview.archived = Some(Archived {
                    at: now,
                    reason: reason.clone(),
                    folder: Some(folder_id),
                    ..Archived::default()
                });
                true
            }
            Some(archived) if all_archived && archived.folder != Some(folder_id) => {
                archived.folder = Some(folder_id);
                true
            }
            Some(_) => false,
        })
    }

    /// Brings an archived folder back into use, for everyone who has it: the logins in it and
    /// in the folders inside it that were archived with it. Those archived on their own stay
    /// archived. Needs manage access to the folder.
    pub fn unarchive_folder(&mut self, folder: &str) -> Result<ArchivedMany> {
        self.sync_first()?;
        let folder_id = self.profile.find_folder(&self.keys, &self.groups, folder)?;
        if self.profile.folder_role(folder_id) != Role::Manage {
            bail!("you need manage access to unarchive {folder:?}");
        }
        let ids: Vec<ItemId> = self
            .list()?
            .into_iter()
            .filter(|row| {
                row.folder
                    .as_deref()
                    .is_some_and(|name| in_folder(name, folder))
            })
            .filter(|row| row.archived_at.is_some())
            .map(|row| row.id)
            .collect();
        self.change_many(&ids, |overview| {
            let with_it = overview
                .archived
                .as_ref()
                .is_some_and(|archived| archived.folder == Some(folder_id));
            if with_it {
                overview.archived = None;
            }
            with_it
        })
    }

    /// The folders archived as a whole, by name ([`archived_folders`]), from the local copy.
    pub fn archived_folders(&self) -> Result<BTreeSet<String>> {
        let rows = self.list()?;
        let places: Vec<LoginPlace<'_>> = rows
            .iter()
            .map(|row| LoginPlace {
                folder: row.folder.as_deref(),
                archived: row.archived_at.is_some(),
                archived_with: row.archived_with.as_deref(),
            })
            .collect();
        Ok(archived_folders(&places))
    }

    /// Brings several archived logins back into use at once, each as
    /// [`unarchive`](Self::unarchive) does, after one sync, a batch at a time with a 0.19.0
    /// server. Ones you can only view, and ones in use, stay as they are.
    pub fn unarchive_many(&mut self, item_ids: &[ItemId]) -> Result<ArchivedMany> {
        self.change_many(item_ids, |overview| overview.archived.take().is_some())
    }

    /// Changes several logins' overviews with `change`, which says whether it changed one,
    /// and saves those it did after one sync, a batch at a time.
    pub(super) fn change_many(
        &mut self,
        item_ids: &[ItemId],
        mut change: impl FnMut(&mut Overview) -> bool,
    ) -> Result<ArchivedMany> {
        self.check_server_takes_items()?;
        self.sync_first()?;
        let roles = self.profile.role_lookup();
        let mut summary = ArchivedMany::default();
        let mut edits = Vec::new();
        for &item_id in item_ids {
            let current = self.live_item(item_id)?.clone();
            if roles.item_role(&current) < Role::Edit {
                summary.view_only += 1;
                continue;
            }
            let key = self.item_key(&current)?;
            let mut overview = current.open_overview(&key)?;
            if !change(&mut overview) {
                summary.unchanged += 1;
                continue;
            }
            let details = current.open_details(&key)?;
            edits.push((current, overview, details));
        }
        let step_size = (edits.len() / 20).clamp(50, BATCH_LOGINS);
        for step in edits.chunks(step_size) {
            let mut versions = Vec::with_capacity(step.len());
            for (current, overview, details) in step {
                let overview = self.prepare_overview(overview)?;
                let old_had_pw = !details.password.is_empty();
                let cleaned = without_password(&overview, self.prepare_details(details.clone())?);
                let pw_changed = old_had_pw && cleaned.password.is_empty();
                let (item, ..) = self.seal_version_with_pw(
                    current,
                    &overview,
                    &cleaned,
                    People::Same,
                    pw_changed,
                )?;
                versions.push(NewVersion::plain(current.clone(), item));
            }
            let (saved, changed_first) = self.put_versions(versions)?;
            summary.changed += saved.len();
            summary.changed_first += changed_first.len();
        }
        self.save()?;
        Ok(summary)
    }

    fn check_can_edit(&self, item_id: ItemId) -> Result<()> {
        let item = self.live_item(item_id)?;
        if self.profile.item_role(item) < Role::Edit {
            bail!("you can only view this login, so you can't archive or unarchive it");
        }
        Ok(())
    }
}

/// Archives a login with `reason`, `now`; one already archived keeps when it was, the folder
/// it was archived with, and keys a newer app added, and takes the new reason. Returns
/// whether that changed it.
fn rearchive(overview: &mut Overview, reason: &str, now: i64) -> bool {
    match &mut overview.archived {
        Some(archived) if archived.reason == reason => false,
        Some(archived) => {
            reason.clone_into(&mut archived.reason);
            true
        }
        None => {
            overview.archived = Some(Archived {
                at: now,
                reason: reason.to_owned(),
                ..Archived::default()
            });
            true
        }
    }
}
