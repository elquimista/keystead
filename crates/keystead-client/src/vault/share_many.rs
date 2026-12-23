//! Sharing several logins at once with a person or a group, as the apps do for logins
//! selected together: each as sharing one does, in a new version with a copy of its key.

use anyhow::Result;
use keystead_core::api::Role;
use keystead_core::groups::{GroupEntry, GroupKeyring};
use keystead_core::ids::{GroupId, ItemId, UserId};
use keystead_core::keys::AccountPublicKeys;

use super::{BATCH_LOGINS, NewVersion, People, Shared, Vault};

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
        {
            let roles = self.profile.role_lookup();
            for &item_id in item_ids {
                let current = self.live_item(item_id)?;
                if roles.item_role(current) < Role::Manage {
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
        }
        let total = shareable.len();
        let step_size = (total / 20).clamp(50, BATCH_LOGINS);
        progress(0, total);
        let mut done = 0;
        let mut again = Vec::new();
        self.with_coalesced_save(|vault| {
            for step in shareable.chunks(step_size) {
                let mut versions = Vec::with_capacity(step.len());
                for &item_id in step {
                    let current = vault.live_item(item_id)?.clone();
                    let change = match &recipient {
                        Recipient::User(user, keys) => People::Add(*user, keys, role),
                        Recipient::Group(_, entry) => People::AddGroup(entry, role),
                    };
                    let key = vault.item_key(&current)?;
                    let overview = current.open_overview(&key)?;
                    let details = current.open_details(&key)?;
                    let entry = vault.next_item_entry(&current, &change)?;
                    let (item, roles, group_roles, password_changed) =
                        vault.seal_version_with_pw(&current, &overview, &details, change, false)?;
                    versions.push(NewVersion {
                        current,
                        item,
                        roles,
                        group_roles,
                        entry,
                        password_changed,
                    });
                }
                let (saved, changed_first) = vault.put_versions(versions)?;
                summary.shared += saved.len();
                again.extend(changed_first);
                done += step.len();
                progress(done, total);
            }
            // Ones someone saved meanwhile: shared on top of their version, one at a time.
            for item_id in again {
                let outcome = match &recipient {
                    Recipient::User(user, keys) => {
                        vault.share_item_synced(item_id, *user, keys, role)?
                    }
                    Recipient::Group(group_id, entry) => {
                        vault.share_item_with_group_synced(item_id, *group_id, entry, role)?
                    }
                };
                match outcome {
                    Shared::Done => summary.shared += 1,
                    Shared::Already => summary.already += 1,
                    Shared::ChangedFirst => summary.changed_first += 1,
                }
            }
            Ok(summary)
        })
    }
}
