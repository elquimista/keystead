//! Archiving logins whose accounts are no longer in use: closed, or blocked by their admin.
//! An archived login keeps everything it has; apps show it apart from the rest, and leave it
//! out of search and password checks (see docs/format.md).

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use keystead_core::api::Role;
use keystead_core::ids::ItemId;
use keystead_core::items::{Archived, MAX_ARCHIVE_REASON, Overview};

use super::{DELETE_STEP_LOGINS, EditOutcome, People, Vault, without_password};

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
        let reason = reason.trim();
        if reason.chars().count() > MAX_ARCHIVE_REASON {
            bail!("why it's archived can be at most {MAX_ARCHIVE_REASON} characters");
        }
        self.sync()?;
        self.check_can_edit(item_id)?;
        let (mut overview, details) = self.open_item(item_id)?;
        let at = match &overview.archived {
            Some(archived) if archived.reason == reason => return self.unchanged(item_id),
            Some(archived) => archived.at,
            None => SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .context("the clock is before 1970")?
                .as_secs()
                .try_into()
                .unwrap_or(i64::MAX),
        };
        let unknown = overview
            .archived
            .take()
            .map(|archived| archived.unknown)
            .unwrap_or_default();
        overview.archived = Some(Archived {
            at,
            reason: reason.to_owned(),
            unknown,
        });
        self.update(item_id, &overview, &details)
    }

    /// Brings an archived login back into use, for everyone who has it, as it was before.
    pub fn unarchive(&mut self, item_id: ItemId) -> Result<EditOutcome> {
        self.sync()?;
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
        let reason = reason.trim().to_owned();
        if reason.chars().count() > MAX_ARCHIVE_REASON {
            bail!("why it's archived can be at most {MAX_ARCHIVE_REASON} characters");
        }
        let now: i64 = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .context("the clock is before 1970")?
            .as_secs()
            .try_into()
            .unwrap_or(i64::MAX);
        self.change_many(item_ids, |overview| {
            let at = match &overview.archived {
                Some(archived) if archived.reason == reason => return false,
                Some(archived) => archived.at,
                None => now,
            };
            let unknown = overview
                .archived
                .take()
                .map(|archived| archived.unknown)
                .unwrap_or_default();
            overview.archived = Some(Archived {
                at,
                reason: reason.clone(),
                unknown,
            });
            true
        })
    }

    /// Brings several archived logins back into use at once, each as
    /// [`unarchive`](Self::unarchive) does, after one sync, a batch at a time with a 0.19.0
    /// server. Ones you can only view, and ones in use, stay as they are.
    pub fn unarchive_many(&mut self, item_ids: &[ItemId]) -> Result<ArchivedMany> {
        self.change_many(item_ids, |overview| overview.archived.take().is_some())
    }

    /// Changes several logins' overviews with `change`, which says whether it changed one,
    /// and saves those it did after one sync, a batch at a time.
    fn change_many(
        &mut self,
        item_ids: &[ItemId],
        mut change: impl FnMut(&mut Overview) -> bool,
    ) -> Result<ArchivedMany> {
        self.check_server_takes_items()?;
        self.sync()?;
        let mut summary = ArchivedMany::default();
        let mut edits = Vec::new();
        for &item_id in item_ids {
            let current = self.live_item(item_id)?.clone();
            if self.profile.item_role(&current) < Role::Edit {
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
        for step in edits.chunks(DELETE_STEP_LOGINS) {
            let mut versions = Vec::new();
            for (current, overview, details) in step {
                let overview = self.prepare_overview(overview)?;
                let details = without_password(&overview, self.prepare_details(details.clone())?);
                let (item, ..) =
                    self.seal_version(current, &overview, &details, People::Same, true)?;
                versions.push((current.clone(), item));
            }
            let (saved, changed_first) = self.put_versions(versions)?;
            summary.changed += saved.len();
            summary.changed_first += changed_first;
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
