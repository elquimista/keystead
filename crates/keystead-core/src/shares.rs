//! Whom a login is shared with directly, and their roles, signed (0.32.0 and later).
//!
//! Sharing a login with someone gives them a copy of its key in a new version, which its
//! author signs. Their role there, what they may do with it, was the server's word alone:
//! a server that lied could let a viewer's changes through to everyone. So a login shared
//! directly also has signed entries, like a folder's: who it's shared with and each
//! one's role, and which groups.
//!
//! A login's entries aren't rooted in themselves, as a folder's are, but in whoever
//! manages it apart from them, where it is now: its owner, outside folders, or its
//! folder's managers, by the folder's signed entries. The latest entry is signed by one of
//! them, or by a manager the entry before names, which in turn was, back to one of them.
//! That one vouches for everything before, which its entry follows: as when a login moves,
//! and someone who manages it in its new place signs its entries again.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::Error;
use crate::api::Role;
use crate::encoding::{Bytes, TranscriptWriter};
use crate::folders::{EntryRoles, drop_one, put, role_code};
use crate::ids::{GroupId, ItemId, UserId};
use crate::keys::{AccountKeys, AccountPublicKeys, CheckedSignatures};

/// One revision of whom a login is shared with directly, signed by whoever made it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemEntry {
    pub item_id: ItemId,
    /// 1 for the first, one more for each change.
    pub revision: u32,
    /// Everyone it's shared with directly, its owner aside. Sorted.
    pub members: Vec<UserId>,
    /// The groups it's shared with. Sorted.
    pub groups: Vec<GroupId>,
    /// What each of them may do.
    pub roles: EntryRoles,
    /// SHA-256 of the previous entry's signature; empty in the first.
    #[serde(default, skip_serializing_if = "Bytes::is_empty")]
    pub previous: Bytes,
    pub signer: UserId,
    pub signature: Bytes,
}

impl ItemEntry {
    /// The first entry of a login, naming nobody yet: add them, then sign.
    pub fn first(item_id: ItemId) -> Self {
        Self {
            item_id,
            revision: 1,
            members: Vec::new(),
            groups: Vec::new(),
            roles: EntryRoles {
                members: Vec::new(),
                groups: Vec::new(),
            },
            previous: Bytes::default(),
            signer: UserId(0),
            signature: Bytes::default(),
        }
    }

    /// The next entry, unsigned, to change and then sign.
    pub fn next(&self) -> Self {
        Self {
            revision: self.revision + 1,
            previous: self.signature_digest(),
            signer: UserId(0),
            signature: Bytes::default(),
            ..self.clone()
        }
    }

    /// Adds someone, or changes their role.
    pub fn put_member(&mut self, user: UserId, role: Role) {
        put(&mut self.members, Some(&mut self.roles.members), user, role);
    }

    pub fn drop_member(&mut self, user: UserId) {
        drop_one(&mut self.members, Some(&mut self.roles.members), user);
    }

    /// Adds a group, or changes its role.
    pub fn put_group(&mut self, group: GroupId, role: Role) {
        put(&mut self.groups, Some(&mut self.roles.groups), group, role);
    }

    pub fn drop_group(&mut self, group: GroupId) {
        drop_one(&mut self.groups, Some(&mut self.roles.groups), group);
    }

    /// The role this entry gives someone it names directly.
    pub fn member_role(&self, user: UserId) -> Option<Role> {
        let at = self
            .members
            .binary_search(&user)
            .ok()
            .or_else(|| self.members.iter().position(|&member| member == user))?;
        self.roles.members.get(at).copied()
    }

    /// The role this entry gives a group it names.
    pub fn group_role(&self, group: GroupId) -> Option<Role> {
        let at = self
            .groups
            .binary_search(&group)
            .ok()
            .or_else(|| self.groups.iter().position(|&named| named == group))?;
        self.roles.groups.get(at).copied()
    }

    /// The most `user` may do by this entry: their own role or that of a group they're
    /// in, whichever is higher; none if it doesn't reach them.
    pub fn role_of(
        &self,
        user: UserId,
        in_group: impl Fn(GroupId, UserId) -> bool,
    ) -> Option<Role> {
        let through = self
            .groups
            .iter()
            .filter(|&&group| in_group(group, user))
            .filter_map(|&group| self.group_role(group))
            .max();
        self.member_role(user).max(through)
    }

    /// Whether two entries name the same people and groups, with the same roles.
    pub fn same_shares(&self, other: &Self) -> bool {
        (&self.members, &self.groups, &self.roles) == (&other.members, &other.groups, &other.roles)
    }

    pub fn sign(&mut self, signer: UserId, keys: &AccountKeys) {
        self.signer = signer;
        self.signature = keys.sign(&self.signed_message());
    }

    /// Checks this entry's signature alone; [`verify_item_entries`] checks the login's.
    pub fn verify(&self, signer: &AccountPublicKeys) -> Result<(), Error> {
        signer.verify(&self.signed_message(), self.signature.as_slice())
    }

    /// [`verify`](Self::verify), remembering a good signature in `checked` (see
    /// [`CheckedSignatures`]).
    pub fn verify_checked(
        &self,
        signer: &AccountPublicKeys,
        checked: &CheckedSignatures,
    ) -> Result<(), Error> {
        signer.verify_checked(&self.signed_message(), self.signature.as_slice(), checked)
    }

    /// SHA-256 of the signature: what the next entry names as `previous`, and what goes on
    /// the owner's list of what someone's keys had signed.
    pub fn signature_digest(&self) -> Bytes {
        Bytes(Sha256::digest(self.signature.as_slice()).to_vec())
    }

    fn signed_message(&self) -> Vec<u8> {
        let domain = "keystead/item-entry/v1";
        let capacity = 4
            + domain.len()
            + 72
            + self.members.len() * 12
            + self.groups.len() * 20
            + self.previous.0.len()
            + self.roles.members.len()
            + self.roles.groups.len();
        let mut out = TranscriptWriter::with_capacity(domain, capacity);
        out.part(self.item_id.as_bytes());
        out.u32(self.revision);
        out.u32(self.members.len() as u32);
        for user in &self.members {
            out.part(&user.to_be_bytes());
        }
        out.u32(self.groups.len() as u32);
        for group in &self.groups {
            out.part(group.as_bytes());
        }
        out.part(self.previous.as_slice());
        out.part(&self.signer.to_be_bytes());
        out.part_iter(
            self.roles.members.len(),
            self.roles.members.iter().map(role_code),
        );
        out.part_iter(
            self.roles.groups.len(),
            self.roles.groups.iter().map(role_code),
        );
        out.finish()
    }
}

/// Checks every entry of a login, oldest first, and returns the latest.
///
/// `signed` says whether an entry's signer signed it, with keys the owner approved.
/// `manages` says whether someone manages the login apart from its entries, where it is
/// now: its owner, or a manager of its folder. `in_group` says whether someone is in a
/// group; `latest` is true for the login's last entry, where only the group's current
/// members count.
pub fn verify_item_entries(
    entries: &[ItemEntry],
    signed: impl Fn(&ItemEntry) -> bool,
    manages: impl Fn(UserId) -> bool,
    in_group: impl Fn(GroupId, UserId, bool) -> bool,
) -> Result<&ItemEntry, Error> {
    let mut previous: Option<&ItemEntry> = None;
    // Whether the entry so far traces back to someone `manages` accepts.
    let mut vouched = false;
    for (index, entry) in entries.iter().enumerate() {
        verify_item_step(previous, entry)?;
        if !signed(entry) {
            return Err(Error::InvalidShares(
                "a change to whom it's shared with isn't signed by an approved person",
            ));
        }
        let latest = index + 1 == entries.len();
        let named = previous.is_some_and(|previous| {
            previous.role_of(entry.signer, |group, user| in_group(group, user, latest))
                == Some(Role::Manage)
        });
        vouched = manages(entry.signer) || (vouched && named);
        previous = Some(entry);
    }
    let Some(latest) = previous else {
        return Err(Error::InvalidShares("it has no entries"));
    };
    if !vouched {
        return Err(Error::InvalidShares(
            "its latest change isn't by someone who manages it",
        ));
    }
    Ok(latest)
}

/// Checks one entry against the one before it (none for a login's first): everything but
/// its signature and who signed it.
pub fn verify_item_step(previous: Option<&ItemEntry>, entry: &ItemEntry) -> Result<(), Error> {
    let bad = |reason: &'static str| Err(Error::InvalidShares(reason));
    if !entry.members.is_sorted_by(|a, b| a < b) || !entry.groups.is_sorted_by(|a, b| a < b) {
        return bad("the people and groups aren't in order");
    }
    if entry.roles.members.len() != entry.members.len()
        || entry.roles.groups.len() != entry.groups.len()
    {
        return bad("the roles don't match the people and groups");
    }
    match previous {
        None if entry.revision != 1 || !entry.previous.is_empty() => {
            bad("the first entry is missing")
        }
        None => Ok(()),
        Some(previous) if entry.item_id != previous.item_id => {
            bad("the entries are for different logins")
        }
        Some(previous)
            if entry.revision != previous.revision + 1
                || entry.previous != previous.signature_digest() =>
        {
            bad("a change is missing")
        }
        Some(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::AccountSecret;

    struct Person {
        id: UserId,
        keys: AccountKeys,
    }

    fn person(id: i64) -> Person {
        Person {
            id: UserId(id),
            keys: AccountKeys::derive(&AccountSecret::generate()),
        }
    }

    /// The latest entry's revision, if the chain checks out with `managers` managing the
    /// login otherwise and `group` the members of every group.
    fn check(
        entries: &[ItemEntry],
        people: &[&Person],
        managers: &[UserId],
        group: &[UserId],
    ) -> Result<u32, Error> {
        verify_item_entries(
            entries,
            |entry| {
                people
                    .iter()
                    .find(|person| person.id == entry.signer)
                    .is_some_and(|person| entry.verify(&person.keys.public()).is_ok())
            },
            |user| managers.contains(&user),
            |_, user, _| group.contains(&user),
        )
        .map(|latest| latest.revision)
    }

    #[test]
    fn entries_trace_back_to_whoever_manages_the_login_otherwise() {
        let (owner, bob, carol, mallory) = (person(1), person(2), person(3), person(4));
        let people = [&owner, &bob, &carol, &mallory];
        let item = ItemId::random();

        // The owner shares with Bob to manage and Carol to view; Bob shares with a group.
        let mut first = ItemEntry::first(item);
        first.put_member(carol.id, Role::View);
        first.put_member(bob.id, Role::Manage);
        first.sign(owner.id, &owner.keys);
        assert_eq!(first.members, [bob.id, carol.id]);
        let mut second = first.next();
        let group = GroupId::random();
        second.put_group(group, Role::Edit);
        second.sign(bob.id, &bob.keys);
        let chain = [first.clone(), second.clone()];
        assert_eq!(check(&chain, &people, &[owner.id], &[]).unwrap(), 2);
        assert_eq!(second.role_of(carol.id, |_, _| false), Some(Role::View));
        assert_eq!(second.role_of(carol.id, |_, _| true), Some(Role::Edit));

        // Carol, a viewer, can't sign the next change, nor Mallory, named nowhere.
        for who in [&carol, &mallory] {
            let mut third = second.next();
            third.put_member(who.id, Role::Manage);
            third.sign(who.id, &who.keys);
            let chain = [first.clone(), second.clone(), third];
            assert!(check(&chain, &people, &[owner.id], &[]).is_err());
        }

        // Nobody manages it otherwise, as after it moved: nothing traces back, until
        // someone who manages it in its new place signs it again.
        assert!(check(&chain, &people, &[], &[]).is_err());
        let mut again = second.next();
        again.sign(carol.id, &carol.keys);
        assert!(again.same_shares(&second));
        let chain = [first.clone(), second.clone(), again];
        assert_eq!(check(&chain, &people, &[carol.id], &[]).unwrap(), 3);

        // A first entry by someone who doesn't manage it otherwise.
        let mut forged = ItemEntry::first(item);
        forged.put_member(mallory.id, Role::Edit);
        forged.sign(mallory.id, &mallory.keys);
        assert!(check(&[forged.clone()], &people, &[owner.id], &[]).is_err());
        // Changed after signing, or not linked to the one before.
        let mut changed = first.clone();
        changed.roles.members[1] = Role::Manage;
        assert!(check(&[changed], &people, &[owner.id], &[]).is_err());
        let mut unlinked = forged.next();
        unlinked.revision = 2;
        unlinked.sign(owner.id, &owner.keys);
        assert!(check(&[first, unlinked], &people, &[owner.id], &[]).is_err());
    }

    #[test]
    fn a_manager_through_a_group_signs_only_while_in_it() {
        let (owner, dave) = (person(1), person(5));
        let people = [&owner, &dave];
        let mut first = ItemEntry::first(ItemId::random());
        let group = GroupId::random();
        first.put_group(group, Role::Manage);
        first.sign(owner.id, &owner.keys);
        let mut second = first.next();
        second.put_member(UserId(9), Role::View);
        second.sign(dave.id, &dave.keys);
        let chain = [first, second];
        assert!(check(&chain, &people, &[owner.id], &[dave.id]).is_ok());
        assert!(check(&chain, &people, &[owner.id], &[]).is_err());
    }
}
