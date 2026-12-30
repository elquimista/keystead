//! Who is in a folder or a group, as its members signed it.
//!
//! This device hands keys on: a folder's new key to everyone in it, a folder's or a
//! group's current key to someone who recovered. Whom it hands them to comes from the
//! folder's and the group's signed entries (see `keystead_core::folders` and
//! `keystead_core::groups`), not from the server's word. The server still says who has
//! left, which only ever takes access away.

use anyhow::{Context, Result, bail};
use keystead_core::api::{FolderEntryRequest, Health, Members, Role, UpdateGroupRequest};
use keystead_core::folders::FolderEntry;
use keystead_core::ids::{FolderId, GroupId, UserId};

use super::Vault;
use crate::http::Failure;
use crate::profile::{FolderRecord, OWNER};

const NOT_SIGNED: &str = "nobody has signed for this folder's members yet. One of its managers \
                          needs to open Keystead 0.15 or later first";

impl Vault {
    /// Whether the server keeps folders' and groups' signed members (0.15.0 and later).
    /// Once a server has, this device never goes back to taking its word for them.
    pub(super) fn membership(&mut self) -> Result<bool> {
        Ok(self.membership_level()? >= 1)
    }

    /// Whether the server keeps folders' signed roles too (0.17.0 and later). Once a
    /// server has, this device never goes back to taking its word for them either.
    pub(super) fn signed_roles(&mut self) -> Result<bool> {
        Ok(self.membership_level()? >= 2)
    }

    /// Whether the server keeps the signed roles of logins shared directly too (0.32.0 and
    /// later). Once a server has, this device never goes back to taking its word for them.
    pub(super) fn item_roles(&mut self) -> Result<bool> {
        Ok(self.membership_level()? >= 3)
    }

    /// What the server keeps signed: 0 nothing, 1 members, 2 folders' roles too, 3 logins'
    /// roles too. Asked once per run, unless this device already knows it keeps them all.
    fn membership_level(&mut self) -> Result<u8> {
        if self.profile.item_roles {
            return Ok(3);
        }
        let level = match self.server_membership {
            Some(level) => level,
            None => {
                let health: Health = self.server_health()?;
                self.server_membership = Some(health.membership);
                health.membership
            }
        };
        // Set only if new, so asking leaves an unchanged profile unwritten.
        let remembered = [
            self.profile.membership,
            self.profile.signed_roles,
            self.profile.item_roles,
        ];
        let reached = [level >= 1, level >= 2, level >= 3];
        if reached
            .iter()
            .zip(remembered)
            .any(|(&reached, remembered)| reached && !remembered)
        {
            self.profile.membership |= reached[0];
            self.profile.signed_roles |= reached[1];
            self.profile.item_roles |= reached[2];
        }
        let known = if self.profile.signed_roles {
            2
        } else {
            u8::from(self.profile.membership)
        };
        Ok(level.max(known))
    }

    /// A folder entry about to get its first roles: each member's and group's as the
    /// server lists them, the one time its word is taken for them. Whoever the server
    /// doesn't list any more keeps the entry's place until the folder's next key, with
    /// the role of everyone from before roles.
    pub(super) fn with_listed_roles(entry: FolderEntry, listed: &Members) -> FolderEntry {
        entry.with_roles(
            |user| {
                let member = listed.members.iter().find(|member| member.user_id == user);
                member.map_or_else(Role::before_roles, |member| member.role)
            },
            |group| {
                let share = listed.groups.iter().find(|share| share.group_id == group);
                share.map_or_else(Role::before_roles, |share| share.role)
            },
        )
    }

    /// Whether a folder's record from the server carries members this device can go by:
    /// signed entries that check out, continue the ones it has, are for the record's key,
    /// and name this account or a group it's in. A folder that has had entries never goes
    /// back to having none.
    pub(super) fn accepts_members(&self, folder_id: FolderId, record: &FolderRecord) -> bool {
        let known = self
            .profile
            .folders
            .get(&folder_id)
            .map_or(&[][..], |held| held.entries.as_slice());
        if record.entries.is_empty() {
            return known.is_empty();
        }
        // An entry kept here without its roles is the same entry: an app from before
        // 0.17.0, run on this device since, saves them without. The one with roles is
        // checked like any, and only it has a signature that holds.
        let same = |known: &FolderEntry, given: &FolderEntry| {
            known == given
                || (known.roles.is_none()
                    && FolderEntry {
                        roles: None,
                        ..given.clone()
                    } == *known)
        };
        if record.entries.len() < known.len()
            || !known
                .iter()
                .zip(&record.entries)
                .all(|(known, given)| same(known, given))
        {
            return false;
        }
        let Ok(latest) = self.profile.verify_folder(&record.entries, known.len()) else {
            return false;
        };
        let me = self.profile.user_id;
        latest.folder_id == folder_id
            && latest.generation == record.generation
            && record
                .open_key(&self.keys, &self.groups, folder_id)
                .is_ok_and(|key| key.pin(folder_id) == latest.key)
            && (latest.members.contains(&me)
                || latest
                    .groups
                    .iter()
                    .any(|&group| self.groups.contains(group)))
    }

    /// The folder's members as the server lists them, with its signed entries brought up
    /// to date here: sharing a folder doesn't reach everyone's feed, so the entries this
    /// device has may be behind.
    pub(super) fn folder_members_now(&mut self, folder_id: FolderId) -> Result<Members> {
        let path = format!("/v1/folders/{folder_id}/members");
        let members: Members = self.call(|client| client.get(&path, &[]))??;
        let record = self
            .profile
            .folders
            .get(&folder_id)
            .context("you don't have access to that folder")?;
        if members.entries != record.entries {
            let candidate = FolderRecord {
                info: record.info.clone(),
                wrapped_key: record.wrapped_key.clone(),
                generation: record.generation,
                chain: record.chain.clone(),
                via_group: record.via_group,
                entries: members.entries.clone(),
            };
            if !self.accepts_members(folder_id, &candidate) {
                bail!(
                    "this folder's signed members don't check out, or it changed since the \
                     last sync. Sync and try again"
                );
            }
            self.profile
                .folders
                .get_mut(&folder_id)
                .expect("checked above")
                .entries = candidate.entries;
            self.profile.invalidate_cache();
        }
        Ok(members)
    }

    /// Makes sure a folder has signed members. For one from before 0.15.0 that nobody has
    /// signed for, this account does, if it manages the folder, naming who the server
    /// lists: the one time its word is taken. Returns false if it's still unsigned.
    pub(super) fn sign_folder_members(&mut self, folder_id: FolderId) -> Result<bool> {
        Ok(self.signed_folder_members(folder_id)?.is_some())
    }

    /// As `sign_folder_members`, with the members the server lists, for who needs them too:
    /// asking again would cost another request for each folder. `None` if it's still unsigned.
    pub(super) fn signed_folder_members(&mut self, folder_id: FolderId) -> Result<Option<Members>> {
        if !self.membership()? {
            return Ok(None);
        }
        let members = self.folder_members_now(folder_id)?;
        let roles = self.signed_roles()?;
        let record = &self.profile.folders[&folder_id];
        if let Some(latest) = record.entries.last() {
            // Signed for before 0.17.0: a manager signs its roles too, changing nothing
            // else. If that doesn't work now, the next change to the folder does it.
            if roles
                && latest.roles.is_none()
                && self.profile.folder_role(folder_id) == Role::Manage
            {
                let mut entry = Self::with_listed_roles(latest.next(), &members);
                entry.sign(self.profile.user_id, &self.keys);
                let path = format!("/v1/folders/{folder_id}/entries");
                let request = FolderEntryRequest {
                    entry: entry.clone(),
                };
                if let Ok(Ok(())) = self.call(|client| client.put::<_, ()>(&path, &request)) {
                    self.keep_folder_entry(folder_id, entry);
                    self.save()?;
                }
            }
            return Ok(Some(members));
        }
        let me = self.profile.user_id;
        let users: Vec<UserId> = members.members.iter().map(|m| m.user_id).collect();
        let groups: Vec<GroupId> = members.groups.iter().map(|g| g.group_id).collect();
        let in_it = users.contains(&me)
            || groups
                .iter()
                .any(|&group| self.profile.in_group(group, me, true));
        if self.profile.folder_role(folder_id) != Role::Manage || !in_it {
            return Ok(None);
        }
        let key = record.open_key(&self.keys, &self.groups, folder_id)?;
        let mut entry = FolderEntry::first(folder_id, record.generation, &key, users, groups);
        if roles {
            entry = Self::with_listed_roles(entry, &members);
        }
        entry.sign(me, &self.keys);
        let path = format!("/v1/folders/{folder_id}/entries");
        let request = FolderEntryRequest {
            entry: entry.clone(),
        };
        match self.call(|client| client.put::<_, ()>(&path, &request))? {
            Ok(()) => {}
            // Another manager did meanwhile; theirs comes with the next look.
            Err(Failure::Status { code: 409, .. }) => return Ok(None),
            Err(error) => return Err(error.into()),
        }
        self.keep_folder_entry(folder_id, entry);
        self.save()?;
        Ok(Some(members))
    }

    /// The folder's next entry for this account to sign, changed by `change`, or `None`
    /// with a server that doesn't keep entries.
    pub(super) fn next_folder_entry(
        &mut self,
        folder_id: FolderId,
        change: impl FnOnce(&mut FolderEntry),
    ) -> Result<Option<FolderEntry>> {
        if !self.membership()? {
            return Ok(None);
        }
        if !self.sign_folder_members(folder_id)? {
            bail!(NOT_SIGNED);
        }
        let latest = self.profile.folders[&folder_id]
            .entries
            .last()
            .expect("signed above");
        let me = self.profile.user_id;
        let in_it = latest.members.contains(&me)
            || latest
                .groups
                .iter()
                .any(|&group| self.profile.in_group(group, me, true));
        if !in_it {
            bail!(
                "you're in this folder through a group whose members haven't been signed for \
                 yet. One of the group's managers needs to open Keystead 0.15 or later first"
            );
        }
        // Once roles are signed, only who they make a manager changes the folder: the
        // server's saying so isn't enough, and everyone else's app would refuse it.
        if latest.roles.is_some()
            && latest.role_of(me, |group, user| self.profile.in_group(group, user, true))
                != Some(Role::Manage)
        {
            bail!(
                "this folder's signed roles don't make you one of its managers. If the \
                 server says you are, don't trust this server"
            );
        }
        let mut entry = latest.next();
        if latest.roles.is_none() && self.signed_roles()? {
            // Still without roles (see `sign_folder_members`): this change brings them.
            let listed = self.folder_members_now(folder_id)?;
            entry = Self::with_listed_roles(entry, &listed);
        }
        change(&mut entry);
        entry.sign(me, &self.keys);
        Ok(Some(entry))
    }

    /// The folder's next entry for a change of role alone: none with a server that doesn't
    /// keep roles, where roles are its own to change.
    pub(super) fn next_role_entry(
        &mut self,
        folder_id: FolderId,
        change: impl FnOnce(&mut FolderEntry),
    ) -> Result<Option<FolderEntry>> {
        if !self.signed_roles()? {
            return Ok(None);
        }
        self.next_folder_entry(folder_id, change)
    }

    /// Keeps an entry this account just signed and the server took.
    pub(super) fn keep_folder_entry(&mut self, folder_id: FolderId, entry: FolderEntry) {
        if let Some(record) = self.profile.folders.get_mut(&folder_id) {
            record.entries.push(entry);
            self.profile.invalidate_cache();
        }
    }

    /// Before saving something new into a folder: with a server that keeps signed
    /// members, the folder has them. One that only its key vouches for could be anyone's,
    /// the server's included.
    pub(super) fn folder_ready(&mut self, folder_id: FolderId) -> Result<()> {
        if self.membership()?
            && self
                .profile
                .folders
                .get(&folder_id)
                .is_some_and(|record| record.entries.is_empty())
            && !self.sign_folder_members(folder_id)?
        {
            bail!(NOT_SIGNED);
        }
        Ok(())
    }

    /// Whether `user` is among a folder's signed members: whether this device may give
    /// them the folder's key. Always true with a server that doesn't keep entries, which
    /// is taken at its word as before.
    pub(super) fn folder_names(&mut self, folder_id: FolderId, user: UserId) -> Result<bool> {
        if !self.membership()? {
            return Ok(true);
        }
        let named = |vault: &Self| {
            vault
                .profile
                .folders
                .get(&folder_id)
                .and_then(|record| record.entries.last())
                .is_some_and(|latest| latest.members.contains(&user))
        };
        if named(self) {
            return Ok(true);
        }
        // They may have been added since this device last heard.
        self.sign_folder_members(folder_id)?;
        Ok(named(self))
    }

    /// Makes sure a group's members are signed. For a group from before 0.15.0, the owner
    /// or one of its managers in it signs who the server lists, the one time its word is
    /// taken. Returns false if they're still unsigned.
    pub(super) fn sign_group_members(&mut self, group_id: GroupId) -> Result<bool> {
        if !self.membership()? {
            return Ok(false);
        }
        let me = self.profile.user_id;
        let (info, latest) = self.profile.team_group(group_id)?;
        if latest.members.is_some() {
            return Ok(true);
        }
        let manages = me == OWNER || (latest.is_manager(me) && info.members.contains(&me));
        if !manages {
            return Ok(false);
        }
        let mut entry = latest.next().with_members(info.members.clone());
        entry.sign(me, &self.keys);
        let path = format!("/v1/groups/{group_id}");
        let request = UpdateGroupRequest {
            entry: entry.clone(),
        };
        match self.call(|client| client.put::<_, ()>(&path, &request))? {
            Ok(()) => {}
            Err(Failure::Status { code: 409, .. }) => return Ok(false),
            Err(error) => return Err(error.into()),
        }
        self.keep_group_entry(group_id, entry);
        self.save()?;
        Ok(true)
    }

    /// Keeps a group entry this account just signed and the server took.
    pub(super) fn keep_group_entry(
        &mut self,
        group_id: GroupId,
        entry: keystead_core::groups::GroupEntry,
    ) {
        let of_group =
            |entries: &[keystead_core::groups::GroupEntry]| entries[0].group_id == group_id;
        if let Some(info) = self
            .profile
            .team_groups
            .iter_mut()
            .find(|info| !info.entries.is_empty() && of_group(&info.entries))
        {
            info.entries.push(entry.clone());
        }
        if let Some(record) = self.profile.groups.get_mut(&group_id) {
            record.entries.push(entry);
        }
        self.profile.invalidate_cache();
    }

    /// Whether `user` is among a group's signed members: whether this device may give
    /// them the group's secret. Always true with a server that doesn't keep them.
    pub(super) fn group_names(&mut self, group_id: GroupId, user: UserId) -> Result<bool> {
        if !self.membership()? {
            return Ok(true);
        }
        self.sign_group_members(group_id)?;
        Ok(self
            .profile
            .team_group(group_id)
            .is_ok_and(|(_, latest)| latest.has_member(user)))
    }

    /// Signs for the members of the folders and groups from before 0.15.0 that this
    /// account can sign for, so they stop depending on the server's word. Problems wait
    /// for the next sync.
    pub(super) fn sign_members_from_before(&mut self) {
        if self.signed_members_at == Some(self.profile.changes) {
            return;
        }
        if !self.membership().unwrap_or(false) {
            return;
        }
        let mut all_ok = true;
        let groups: Vec<GroupId> = self
            .profile
            .team_groups
            .iter()
            .filter_map(|info| info.entries.last())
            .filter(|latest| latest.members.is_none())
            .map(|latest| latest.group_id)
            .collect();
        for group_id in groups {
            if self.sign_group_members(group_id).is_err() {
                all_ok = false;
            }
        }
        // Folders nobody signed for, and with a server that keeps roles, the ones whose
        // roles nobody signed.
        let roles = self.signed_roles().unwrap_or(false);
        let folders: Vec<FolderId> = self
            .profile
            .folders
            .iter()
            .filter(|(_, record)| match record.entries.last() {
                Some(latest) => roles && latest.roles.is_none(),
                None => true,
            })
            .map(|(&folder_id, _)| folder_id)
            .collect();
        for folder_id in folders {
            if self.sign_folder_members(folder_id).is_err() {
                all_ok = false;
            }
        }
        if all_ok {
            self.signed_members_at = Some(self.profile.changes);
        }
    }
}
