//! Groups: people shared with as one.
//!
//! A group has a secret that each member holds, wrapped for their account key, and its
//! keys come from that secret (see [`GroupKeys`]). Folder and item keys shared with the
//! group are wrapped to the group's public key, so sharing with a group of any size is one
//! copy, and adding someone to the group is one copy of its secret.
//!
//! Whoever shares with a group needs its real public key: a server that swapped in its own
//! could read whatever was shared. So a group's public facts (its name, current key,
//! managers and members) form a signed entry with numbered revisions. The team owner signs the first;
//! each later one is signed by the owner or by a manager named in the revision before it.
//! Apps check every revision before using the key.
//!
//! When someone leaves, the group gets a new secret, the next generation, with the previous
//! one sealed under it, so members can still open what was shared with older keys.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::Error;
use crate::api::KeyLink;
use crate::encoding::{Bytes, Key32, TranscriptWriter, transcript};
use crate::folders::is_sorted_subset;
use crate::ids::{GroupId, UserId};
use crate::items::{Sealed, open_part, seal_part};
use crate::keys::{AccountKeys, AccountPublicKeys, CheckedSignatures, GroupKeys, GroupSecret};

/// One revision of a group's public facts, signed by whoever made it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupEntry {
    pub group_id: GroupId,
    /// 1 for the first, one more for each change.
    pub revision: u32,
    pub name: String,
    /// Which secret the key comes from: 1 at first, one more each time someone leaves.
    pub generation: u32,
    /// The group's public key, that folder and item keys are wrapped to.
    pub encryption: Key32,
    /// Who adds and removes members, besides the owner. Sorted.
    pub managers: Vec<UserId>,
    /// Who is in the group, sorted: whom its secret is wrapped for when it gets a new one,
    /// or when someone who recovered needs it again. `None` in entries from before 0.15.0,
    /// which left that to the server; once an entry has it, every later one does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub members: Option<Vec<UserId>>,
    pub signer: UserId,
    pub signature: Bytes,
}

impl GroupEntry {
    /// The first revision of a new group, for the owner to sign.
    pub fn first(group_id: GroupId, name: &str, keys: &GroupKeys, managers: Vec<UserId>) -> Self {
        let mut entry = Self {
            group_id,
            revision: 1,
            name: name.into(),
            generation: 1,
            encryption: keys.public(),
            managers,
            members: None,
            signer: UserId(0),
            signature: Bytes::default(),
        };
        entry.managers.sort();
        entry.managers.dedup();
        entry
    }

    /// With who is in the group, for this entry to sign.
    pub fn with_members(mut self, mut members: Vec<UserId>) -> Self {
        members.sort();
        members.dedup();
        self.members = Some(members);
        self
    }

    /// Whether the group's signed members include `user`; false where they aren't signed.
    pub fn has_member(&self, user: UserId) -> bool {
        self.members
            .as_ref()
            .is_some_and(|members| members.contains(&user))
    }

    /// The next revision, unsigned, to change and then sign.
    pub fn next(&self) -> Self {
        Self {
            revision: self.revision + 1,
            signer: UserId(0),
            signature: Bytes::default(),
            ..self.clone()
        }
    }

    /// The next revision with a new key, for after someone left.
    pub fn next_generation(&self, keys: &GroupKeys) -> Self {
        Self {
            generation: self.generation + 1,
            encryption: keys.public(),
            ..self.next()
        }
    }

    pub fn sign(&mut self, signer: UserId, keys: &AccountKeys) {
        self.managers.sort();
        self.managers.dedup();
        if let Some(members) = &mut self.members {
            members.sort();
            members.dedup();
        }
        self.signer = signer;
        self.signature = keys.sign(&self.signed_message());
    }

    pub fn is_manager(&self, user: UserId) -> bool {
        self.managers.contains(&user)
    }

    /// Checks this revision's signature alone; [`verify_entries`] checks the whole group.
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

    /// SHA-256 of the signature: what goes on the owner's list of what someone's keys had
    /// signed before a recovery. Only someone holding the key could have made the
    /// signature, so the list can't name a revision signed later.
    pub fn signature_digest(&self) -> Bytes {
        Bytes(Sha256::digest(self.signature.as_slice()).to_vec())
    }

    fn signed_message(&self) -> Vec<u8> {
        let domain = if self.members.is_some() {
            "keystead/group-entry/v2"
        } else {
            "keystead/group-entry/v1"
        };
        let members_len = self.members.as_ref().map_or(0, |m| 8 + m.len() * 12);
        let capacity =
            4 + domain.len() + 96 + self.name.len() + self.managers.len() * 12 + members_len;
        let mut out = TranscriptWriter::with_capacity(domain, capacity);
        out.part(self.group_id.as_bytes());
        out.u32(self.revision);
        out.part(self.name.as_bytes());
        out.u32(self.generation);
        out.part(&self.encryption.0);
        out.u32(self.managers.len() as u32);
        for user in &self.managers {
            out.part(&user.to_be_bytes());
        }
        // An entry with members signs them, under its own domain: one from before, which
        // has none, signs as it always did.
        if let Some(members) = &self.members {
            out.u32(members.len() as u32);
            for user in members {
                out.part(&user.to_be_bytes());
            }
        }
        out.part(&self.signer.to_be_bytes());
        out.finish()
    }
}

/// Checks every revision of a group, oldest first, and returns the latest. `keys_of` gives
/// the public keys of a signer from the verified directory; `owner` is the team owner.
pub fn verify_entries(
    entries: &[GroupEntry],
    owner: UserId,
    keys_of: impl Fn(UserId) -> Option<AccountPublicKeys>,
) -> Result<&GroupEntry, Error> {
    verify_entries_with(entries, owner, |entry| {
        keys_of(entry.signer).is_some_and(|keys| entry.verify(&keys).is_ok())
    })
}

/// Like [`verify_entries`], where `signed` says whether an entry's signer signed it: with
/// their current keys, or with keys since retired that the owner's list says signed it
/// before a recovery.
pub fn verify_entries_with(
    entries: &[GroupEntry],
    owner: UserId,
    signed: impl Fn(&GroupEntry) -> bool,
) -> Result<&GroupEntry, Error> {
    let bad = |reason: &str| Err(Error::InvalidGroup(reason.into()));
    let Some(first) = entries.first() else {
        return bad("the group has no entries");
    };
    let mut previous: Option<&GroupEntry> = None;
    for entry in entries {
        if entry.group_id != first.group_id {
            return bad("the entries are for different groups");
        }
        if !entry.managers.is_sorted_by(|a, b| a < b) {
            return bad("the managers aren't in order");
        }
        if let Some(members) = &entry.members
            && !members.is_sorted_by(|a, b| a < b)
        {
            return bad("the members aren't in order");
        }
        match previous {
            None => {
                if entry.revision != 1 || entry.generation != 1 || entry.signer != owner {
                    return bad("the group's first entry isn't the owner's");
                }
            }
            Some(previous) => {
                if entry.revision != previous.revision + 1 {
                    return bad("a revision of the group is missing");
                }
                if entry.signer != owner && !previous.is_manager(entry.signer) {
                    return bad("a change to the group was made by someone who doesn't manage it");
                }
                let same_key = entry.generation == previous.generation
                    && entry.encryption == previous.encryption;
                let next_key = entry.generation == previous.generation + 1;
                if !same_key && !next_key {
                    return bad("the group's key changed out of order");
                }
                // Once the members are signed they stay signed. With the same key people
                // are only added: whoever holds the secret keeps it. A new key is for
                // those who stay, and nobody new.
                if let Some(before) = &previous.members {
                    let Some(now) = &entry.members else {
                        return bad("the group's members are no longer signed");
                    };
                    let (part, whole) = if same_key {
                        (before, now)
                    } else {
                        (now, before)
                    };
                    if !is_sorted_subset(part, whole) {
                        return bad("the group's members changed out of order");
                    }
                }
            }
        }
        if !signed(entry) {
            return bad("a change to the group isn't signed by an approved person");
        }
        previous = Some(entry);
    }
    Ok(previous.unwrap_or(first))
}

impl GroupKeys {
    /// Seals the group's previous secret with these keys, those of `generation`: one link
    /// of the group's chain. Whoever holds the newest secret can open every older one.
    pub fn seal_previous(&self, previous: &GroupSecret, group: GroupId, generation: u32) -> Sealed {
        seal_part(
            &self.chain_cipher(),
            &chain_aad(group, generation),
            previous.as_bytes(),
        )
    }

    /// Opens the previous secret from a chain link sealed with these keys.
    pub fn open_previous(
        &self,
        sealed: &Sealed,
        group: GroupId,
        generation: u32,
    ) -> Result<GroupSecret, Error> {
        let plaintext = Zeroizing::new(open_part(
            &self.chain_cipher(),
            &chain_aad(group, generation),
            sealed,
        )?);
        let bytes: [u8; 32] = plaintext
            .as_slice()
            .try_into()
            .map_err(|_| Error::Decrypt)?;
        Ok(GroupSecret::from_bytes(bytes))
    }
}

fn chain_aad(group: GroupId, generation: u32) -> Vec<u8> {
    transcript(
        "keystead/group-key-chain/v1",
        &[group.as_bytes(), &generation.to_be_bytes()],
    )
}

/// The keys of every group someone is in, each generation of each, to open folder and
/// item keys that were wrapped for a group.
#[derive(Default)]
pub struct GroupKeyring {
    keys: HashMap<(GroupId, u32), GroupKeys>,
    groups: HashSet<GroupId>,
}

impl GroupKeyring {
    /// Adds a group's keys: those of its current `secret`, and each older generation's,
    /// opened from the chain. Checks the current key against the group's verified entry,
    /// so a secret the server made up is never used. Replaces any older keys held for the
    /// same group once the full chain opens.
    pub fn add(
        &mut self,
        entry: &GroupEntry,
        secret: GroupSecret,
        chain: &[KeyLink],
    ) -> Result<(), Error> {
        let group = entry.group_id;
        let mut keys = GroupKeys::derive(&secret);
        if keys.public() != entry.encryption {
            return Err(Error::InvalidGroup(
                "the group's secret doesn't match its signed key".into(),
            ));
        }
        let mut by_gen: Option<HashMap<u32, &Sealed>> = None;
        let mut opened = Vec::with_capacity(entry.generation as usize);
        let mut generation = entry.generation;
        while generation > 1 {
            let direct = generation
                .checked_sub(2)
                .and_then(|idx| chain.get(idx as usize))
                .filter(|link| link.generation == generation)
                .map(|link| &link.previous);
            let sealed = match direct {
                Some(previous) => Some(previous),
                None => by_gen
                    .get_or_insert_with(|| {
                        chain
                            .iter()
                            .map(|link| (link.generation, &link.previous))
                            .collect()
                    })
                    .get(&generation)
                    .copied(),
            };
            let Some(sealed) = sealed else {
                break;
            };
            let previous = keys.open_previous(sealed, group, generation)?;
            let older = GroupKeys::derive(&previous);
            opened.push((generation, keys));
            keys = older;
            generation -= 1;
        }
        opened.push((generation, keys));
        if self.groups.contains(&group) {
            self.remove(group);
        }
        self.groups.insert(group);
        for (generation, group_keys) in opened {
            self.keys.insert((group, generation), group_keys);
        }
        Ok(())
    }

    pub fn remove(&mut self, group: GroupId) {
        if self.groups.remove(&group) {
            self.keys.retain(|(id, _), _| *id != group);
        }
    }

    pub fn get(&self, group: GroupId, generation: u32) -> Option<&GroupKeys> {
        self.keys.get(&(group, generation))
    }

    pub fn contains(&self, group: GroupId) -> bool {
        self.groups.contains(&group)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{AccountSecret, FolderKey, ItemKey};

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

    fn directory(people: &[&Person]) -> impl Fn(UserId) -> Option<AccountPublicKeys> + use<> {
        let keys: HashMap<UserId, AccountPublicKeys> =
            people.iter().map(|p| (p.id, p.keys.public())).collect();
        move |user| keys.get(&user).cloned()
    }

    #[test]
    fn a_group_key_opens_what_was_wrapped_for_it() {
        let secret = GroupSecret::generate();
        let keys = GroupKeys::derive(&secret);
        let folder = crate::ids::FolderId::random();
        let item = crate::ids::ItemId::random();
        let folder_key = FolderKey::generate();
        let item_key = ItemKey::generate();

        let wrapped = keys.public().wrap_folder_key(&folder_key, folder).unwrap();
        let opened = keys.unwrap_folder_key(&wrapped, folder).unwrap();
        assert_eq!(opened.as_bytes(), folder_key.as_bytes());
        assert!(
            keys.unwrap_folder_key(&wrapped, crate::ids::FolderId::random())
                .is_err()
        );

        let wrapped = keys.public().wrap_item_key(&item_key, item).unwrap();
        let opened = keys.unwrap_item_key(&wrapped, item).unwrap();
        assert_eq!(opened.as_bytes(), item_key.as_bytes());

        let other = GroupKeys::derive(&GroupSecret::generate());
        assert!(other.unwrap_item_key(&wrapped, item).is_err());
    }

    #[test]
    fn members_open_the_group_secret_for_its_generation_only() {
        let ana = person(2);
        let group = GroupId::random();
        let secret = GroupSecret::generate();
        let wrapped = ana
            .keys
            .public()
            .wrap_group_secret(&secret, group, 1)
            .unwrap();
        let opened = ana.keys.unwrap_group_secret(&wrapped, group, 1).unwrap();
        assert_eq!(opened.as_bytes(), secret.as_bytes());
        assert!(ana.keys.unwrap_group_secret(&wrapped, group, 2).is_err());
        assert!(
            ana.keys
                .unwrap_group_secret(&wrapped, GroupId::random(), 1)
                .is_err()
        );
    }

    #[test]
    fn signed_members_grow_with_the_same_key_and_shrink_with_a_new_one() {
        let (owner, ana, bob, mallory) = (person(1), person(2), person(3), person(4));
        let keys_of = directory(&[&owner, &ana, &bob, &mallory]);
        let group = GroupId::random();
        let keys = GroupKeys::derive(&GroupSecret::generate());
        let check = |entries: &[GroupEntry]| verify_entries(entries, owner.id, &keys_of).is_ok();

        // A group from before its members were signed; then an entry that names them.
        let mut first = GroupEntry::first(group, "Engineering", &keys, vec![ana.id]);
        first.sign(owner.id, &owner.keys);
        assert!(!first.has_member(ana.id));
        let mut named = first.next().with_members(vec![bob.id, ana.id]);
        named.sign(ana.id, &ana.keys);
        assert_eq!(named.members, Some(vec![ana.id, bob.id]));
        assert!(named.has_member(bob.id) && !named.has_member(mallory.id));
        assert!(check(&[first.clone(), named.clone()]));

        // The members are part of what's signed.
        let mut altered = named.clone();
        altered.members = Some(vec![ana.id, bob.id, mallory.id]);
        assert!(!check(&[first.clone(), altered]));
        // Once signed they stay signed.
        let mut unsigned = named.next();
        unsigned.members = None;
        unsigned.sign(ana.id, &ana.keys);
        assert!(!check(&[first.clone(), named.clone(), unsigned]));

        // With the same key people are added, not dropped.
        let mut dropped = named.next().with_members(vec![ana.id]);
        dropped.sign(ana.id, &ana.keys);
        assert!(!check(&[first.clone(), named.clone(), dropped]));
        let mut added = named.next().with_members(vec![ana.id, bob.id, mallory.id]);
        added.sign(ana.id, &ana.keys);
        assert!(check(&[first.clone(), named.clone(), added]));

        // A new key is for those who stay, and nobody new.
        let new_keys = GroupKeys::derive(&GroupSecret::generate());
        let mut rekeyed = named.next_generation(&new_keys).with_members(vec![ana.id]);
        rekeyed.sign(ana.id, &ana.keys);
        assert!(check(&[first.clone(), named.clone(), rekeyed]));
        let mut sneaked = named
            .next_generation(&new_keys)
            .with_members(vec![ana.id, mallory.id]);
        sneaked.sign(ana.id, &ana.keys);
        assert!(!check(&[first, named, sneaked]));
    }

    #[test]
    fn entries_verify_from_the_owner_through_managers() {
        let owner = person(1);
        let ana = person(2);
        let bob = person(3);
        let keys_of = directory(&[&owner, &ana, &bob]);
        let group = GroupId::random();
        let keys = GroupKeys::derive(&GroupSecret::generate());

        let mut first = GroupEntry::first(group, "Engineering", &keys, vec![ana.id]);
        first.sign(owner.id, &owner.keys);
        let mut renamed = first.next();
        renamed.name = "Platform".into();
        renamed.sign(ana.id, &ana.keys);
        let new_keys = GroupKeys::derive(&GroupSecret::generate());
        let mut rekeyed = renamed.next_generation(&new_keys);
        rekeyed.sign(ana.id, &ana.keys);

        let entries = vec![first.clone(), renamed.clone(), rekeyed.clone()];
        let latest = verify_entries(&entries, owner.id, &keys_of).unwrap();
        assert_eq!(latest, &rekeyed);
        assert_eq!(latest.generation, 2);

        // Bob doesn't manage the group, so his change doesn't count.
        let mut bobs = rekeyed.next();
        bobs.managers.push(bob.id);
        bobs.sign(bob.id, &bob.keys);
        let entries = vec![first.clone(), renamed.clone(), rekeyed.clone(), bobs];
        assert!(verify_entries(&entries, owner.id, &keys_of).is_err());

        // The first revision must be the owner's.
        let mut anas = GroupEntry::first(group, "Engineering", &keys, vec![ana.id]);
        anas.sign(ana.id, &ana.keys);
        assert!(verify_entries(&[anas], owner.id, &keys_of).is_err());

        // A server can't drop a revision, change a key without a new generation, or edit
        // a signed entry.
        assert!(verify_entries(&[first.clone(), rekeyed.clone()], owner.id, &keys_of).is_err());
        let mut swapped = renamed.clone();
        swapped.encryption = new_keys.public();
        swapped.sign(ana.id, &ana.keys);
        assert!(verify_entries(&[first.clone(), swapped], owner.id, &keys_of).is_err());
        let mut edited = renamed.clone();
        edited.name = "Finance".into();
        assert!(verify_entries(&[first, edited], owner.id, &keys_of).is_err());
    }

    #[test]
    fn the_chain_opens_older_generations_for_current_members_only() {
        let owner = person(1);
        let group = GroupId::random();
        let first_secret = GroupSecret::generate();
        let first_keys = GroupKeys::derive(&first_secret);
        let mut first = GroupEntry::first(group, "Ops", &first_keys, vec![owner.id]);
        first.sign(owner.id, &owner.keys);

        let second_secret = GroupSecret::generate();
        let second_keys = GroupKeys::derive(&second_secret);
        let mut second = first.next_generation(&second_keys);
        second.sign(owner.id, &owner.keys);
        let chain = vec![KeyLink {
            generation: 2,
            previous: second_keys.seal_previous(&first_secret, group, 2),
        }];

        let item = crate::ids::ItemId::random();
        let item_key = ItemKey::generate();
        let old_copy = first_keys.public().wrap_item_key(&item_key, item).unwrap();

        let mut keyring = GroupKeyring::default();
        keyring
            .add(
                &second,
                GroupSecret::from_bytes(*second_secret.as_bytes()),
                &chain,
            )
            .unwrap();
        let older = keyring.get(group, 1).unwrap();
        assert_eq!(
            older.unwrap_item_key(&old_copy, item).unwrap().as_bytes(),
            item_key.as_bytes()
        );

        // Someone who only had the first secret can't open the second.
        let mut stale = GroupKeyring::default();
        assert!(stale.add(&second, first_secret, &chain).is_err());
    }
}
