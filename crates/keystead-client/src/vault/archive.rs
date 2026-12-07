//! Archiving logins whose accounts are no longer in use: closed, or blocked by their admin.
//! An archived login keeps everything it has; apps show it apart from the rest, and leave it
//! out of search and password checks (see docs/format.md).

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use keystead_core::api::Role;
use keystead_core::ids::ItemId;
use keystead_core::items::{Archived, MAX_ARCHIVE_REASON};

use super::{EditOutcome, Vault};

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

    fn check_can_edit(&self, item_id: ItemId) -> Result<()> {
        let item = self.live_item(item_id)?;
        if self.profile.item_role(item) < Role::Edit {
            bail!("you can only view this login, so you can't archive or unarchive it");
        }
        Ok(())
    }
}
