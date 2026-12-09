//! Sharing several logins at once with a person or a group, as the apps do for logins
//! selected together: each as sharing one does, in a new version with a copy of its key.

use anyhow::Result;
use keystead_core::api::Role;
use keystead_core::groups::{GroupEntry, GroupKeyring};
use keystead_core::ids::{GroupId, ItemId, UserId};
use keystead_core::keys::AccountPublicKeys;

use super::{DELETE_STEP_LOGINS, NewVersion, People, Shared, Vault};

/// Whom several logins are shared with.
#[derive(Debug, Clone, Copy)]
pub enum ShareWith<'a> {
    User(UserId),
    /// A group, by name.
    Group(&'a str),
}

/// What sharing several logins did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SharedMany {
    pub shared: usize,
    /// Logins you can only view or edit, which only their managers can share: left as they
    /// are.
    pub not_managed: usize,
    /// Logins the person or group already had directly, or the person made: left as they
    /// are.
    pub already: usize,
    /// Logins others kept saving newer versions of meanwhile, to share again.
    pub changed_first: usize,
}

/// The person or group, with what sharing with them needs.
enum Recipient {
    User(UserId, AccountPublicKeys),
    Group(GroupId, GroupEntry),
}

impl Vault {
    /// Shares several logins with a person or a group, each as `share_item` or
    /// `share_item_with_group` does, in the order given, a batch at a time: one request and
    /// one write of the profile each, rather than one per login. Ones you don't manage, or
    /// that already reach them directly, stay as they are; the summary says how many.
    /// `progress` hears how many of the rest are done.
    pub fn share_many_reporting(
        &mut self,
        item_ids: &[ItemId],
        with: ShareWith<'_>,
        role: Role,
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<SharedMany> {
        self.check_server_takes_items()?;
        if let ShareWith::Group(_) = with {
            self.check_server_has_groups()?;
        }
        self.sync_first()?;
        let recipient = match with {
            ShareWith::User(user) => Recipient::User(user, self.shareable_keys(user)?),
            ShareWith::Group(name) => {
                let group_id = self.profile.find_group(name)?;
                Recipient::Group(group_id, self.profile.team_group(group_id)?.1.clone())
            }
        };
        let mut summary = SharedMany::default();
        let mut shareable = Vec::new();
        for &item_id in item_ids {
            let current = self.live_item(item_id)?;
            if self.profile.item_role(current) < Role::Manage {
                summary.not_managed += 1;
                continue;
            }
            let already = match &recipient {
                Recipient::User(user, _) => {
                    current.reaches_directly(*user, &GroupKeyring::default())
                }
                Recipient::Group(group_id, _) => current
                    .keys
                    .groups
                    .iter()
                    .any(|copy| copy.group_id == *group_id),
            };
            if already {
                summary.already += 1;
            } else {
                shareable.push(item_id);
            }
        }
        let total = shareable.len();
        progress(0, total);
        let mut done = 0;
        let mut again = Vec::new();
        for step in shareable.chunks(DELETE_STEP_LOGINS) {
            let mut versions = Vec::new();
            for &item_id in step {
                let current = self.live_item(item_id)?.clone();
                let change = match &recipient {
                    Recipient::User(user, keys) => People::Add(*user, keys, role),
                    Recipient::Group(_, entry) => People::AddGroup(entry, role),
                };
                let key = self.item_key(&current)?;
                let overview = current.open_overview(&key)?;
                let details = current.open_details(&key)?;
                let entry = self.next_item_entry(&current, &change)?;
                let (item, roles, group_roles, password_changed) =
                    self.seal_version(&current, &overview, &details, change, true)?;
                versions.push(NewVersion {
                    current,
                    item,
                    roles,
                    group_roles,
                    entry,
                    password_changed,
                });
            }
            let (saved, changed_first) = self.put_versions(versions)?;
            summary.shared += saved.len();
            again.extend(changed_first);
            self.save()?;
            done += step.len();
            progress(done, total);
        }
        // Ones someone saved meanwhile: shared on top of their version, one at a time.
        for item_id in again {
            let outcome = match &recipient {
                Recipient::User(user, keys) => {
                    self.share_item_synced(item_id, *user, keys, role)?
                }
                Recipient::Group(group_id, entry) => {
                    self.share_item_with_group_synced(item_id, *group_id, entry, role)?
                }
            };
            match outcome {
                Shared::Done => summary.shared += 1,
                Shared::Already => summary.already += 1,
                Shared::ChangedFirst => summary.changed_first += 1,
            }
        }
        Ok(summary)
    }
}
