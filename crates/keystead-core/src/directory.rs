//! The directory of users and their public keys.
//!
//! The server stores the directory but can't be trusted with it: a server that swapped
//! in its own key could read everything shared with that user. So each entry carries the
//! team owner's signature, given after the owner checks the user's fingerprint in person
//! or on a call, or by the owner's app once the user proves their keys with their
//! invite's key (see `crate::invites`), and apps only share with entries whose signature
//! verifies.
//!
//! Someone who recovers with the owner's help gets new keys at the next `revision`. Apps
//! remember the highest revision they've seen for each person and never share with an
//! earlier one. The earlier keys stay listed, `retired`, so what they signed still
//! verifies, but only what they had signed by then: when approving, the owner signs a
//! list of it ([`SignedBefore`]), so whoever has the lost device can't sign anything new.
//!
//! Removing someone from the team is signed by the owner too (0.32.0 and later), so a
//! server can't take it back: apps remember it, never share with them again, and refuse
//! what they sign from then on (see [`DirectoryEntry::removal`]).
//!
//! Someone who changes their Recovery Kit (0.40.0 and later) gets new keys the same way,
//! asked for from a device they still have ([`KeyChange`]). The owner, whom nobody can
//! vouch for, hands their keys over instead ([`OwnerHandover`]), signed by the old keys
//! and the new; apps follow the hand-overs from the owner's keys they pinned, and from
//! then on take the old keys' signatures only for what the new keys listed
//! ([`OwnerKeys`]).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::Error;
use crate::encoding::{Bytes, TranscriptWriter, transcript};
use crate::ids::UserId;
use crate::keys::{AccountKeys, AccountPublicKeys, CheckedSignatures};

/// SHA-256 of a signature: what goes on a [`SignedBefore`] list. Only someone holding the
/// key could have made the signature, so a list can't name one made later.
pub fn signature_digest(signature: &[u8]) -> Bytes {
    Bytes(Sha256::digest(signature).to_vec())
}

/// The team owner's keys as an app trusts them: the ones in use, and each set the owner
/// changed from (0.40.0 and later), whose signatures count only for what's on the list of
/// what they had signed, which the next keys signed.
#[derive(Clone, Copy, Debug)]
pub struct OwnerKeys<'a> {
    pub current: &'a AccountPublicKeys,
    pub earlier: &'a [EarlierOwnerKeys],
}

/// Owner keys from before the owner changed their Recovery Kit, with the list of what they
/// had signed, checked against the keys that came next when an app took it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EarlierOwnerKeys {
    pub revision: u32,
    pub keys: AccountPublicKeys,
    pub signed: SignedBefore,
}

impl<'a> OwnerKeys<'a> {
    /// Owner keys that never changed, or whose earlier ones don't matter here.
    pub fn only(keys: &'a AccountPublicKeys) -> Self {
        Self {
            current: keys,
            earlier: &[],
        }
    }

    /// The owner's signature: by the keys in use, or by earlier keys if it's on their list.
    pub fn verify(&self, message: &[u8], signature: &[u8]) -> Result<(), Error> {
        if self.current.verify(message, signature).is_ok() {
            return Ok(());
        }
        let digest = signature_digest(signature);
        self.earlier
            .iter()
            .find(|earlier| {
                earlier.signed.contains(&digest) && earlier.keys.verify(message, signature).is_ok()
            })
            .map(|_| ())
            .ok_or(Error::BadSignature)
    }

    /// [`verify`](Self::verify), remembering a good signature in `checked`.
    pub fn verify_checked(
        &self,
        message: &[u8],
        signature: &[u8],
        checked: &CheckedSignatures,
    ) -> Result<(), Error> {
        if self.earlier.is_empty() {
            return self.current.verify_checked(message, signature, checked);
        }
        if self.current.is_checked(message, signature, checked) {
            return Ok(());
        }
        // Check whether an earlier owner key listed this signature digest before paying an
        // uncached failing Ed25519 verification against `self.current` on historical entries.
        let digest = signature_digest(signature);
        if self.earlier.iter().any(|earlier| {
            earlier.signed.contains(&digest)
                && earlier
                    .keys
                    .verify_checked(message, signature, checked)
                    .is_ok()
        }) {
            return Ok(());
        }
        self.current.verify_checked(message, signature, checked)
    }

    /// Whether `keys` are the owner's now or were before, from `revision` on.
    pub fn includes(&self, keys: &AccountPublicKeys) -> bool {
        self.current == keys || self.earlier.iter().any(|earlier| &earlier.keys == keys)
    }
}

/// The owner's keys handing over to new ones, when the owner changes their Recovery Kit
/// (0.40.0 and later). Both sign the old keys, the new and the new revision, so the old
/// keys vouch for the new, and the new for the old, as a line or kit made before names
/// them. Apps take one hand-over for each revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerHandover {
    /// The new keys' revision: one more than the old ones'.
    pub revision: u32,
    pub from: AccountPublicKeys,
    pub to: AccountPublicKeys,
    pub by_old: Bytes,
    pub by_new: Bytes,
}

impl OwnerHandover {
    /// The hand-over from `old` at `revision - 1` to `new` at `revision`, signed by both.
    pub fn sign(revision: u32, old: &AccountKeys, new: &AccountKeys) -> Self {
        let message = handover_message(revision, &old.public(), &new.public());
        Self {
            revision,
            from: old.public(),
            to: new.public(),
            by_old: old.sign(&message),
            by_new: new.sign(&message),
        }
    }

    /// Checks both signatures.
    pub fn verify(&self) -> Result<(), Error> {
        if self.revision == 0 || self.from == self.to {
            return Err(Error::BadSignature);
        }
        let message = handover_message(self.revision, &self.from, &self.to);
        self.from.verify(&message, self.by_old.as_slice())?;
        self.to.verify(&message, self.by_new.as_slice())
    }
}

fn handover_message(revision: u32, from: &AccountPublicKeys, to: &AccountPublicKeys) -> Vec<u8> {
    transcript(
        "keystead/owner-keys/v1",
        &[
            &revision.to_be_bytes(),
            &from.encryption.0,
            &from.signing.0,
            &to.encryption.0,
            &to.signing.0,
        ],
    )
}

/// One change of the owner's keys, as the server keeps it once done: the hand-over, and
/// the list of what the old keys had signed, signed by the new ones.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerStep {
    pub handover: OwnerHandover,
    pub signed_before: SignedBefore,
}

/// Where an app starts following the owner's hand-overs from.
#[derive(Clone, Copy, Debug)]
pub enum OwnerAnchor<'a> {
    /// The keys it pinned, at their revision.
    Pinned(&'a AccountPublicKeys, u32),
    /// A fingerprint from a line or a Recovery Kit, of the owner's keys then.
    Fingerprint(&'a str),
}

/// The owner's keys after following the hand-overs: the ones in use and their revision,
/// and every earlier set with its list, oldest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FollowedOwner {
    pub revision: u32,
    pub keys: AccountPublicKeys,
    pub earlier: Vec<EarlierOwnerKeys>,
}

/// Follows the owner's hand-overs, in order, from `anchor`. Every step must verify: both
/// signatures, revisions one apart, each starting from the keys the one before ended
/// with, and each list for the old keys signed by the new. Keys an app pinned must be in
/// the chain at their revision; a fingerprint must name keys in it. Steps before the
/// anchor count too: the keys after them vouched for them.
pub fn follow_owner(anchor: OwnerAnchor<'_>, steps: &[OwnerStep]) -> Result<FollowedOwner, Error> {
    for (index, step) in steps.iter().enumerate() {
        step.handover.verify()?;
        let list = &step.signed_before;
        if list.user_id != OWNER || list.revision + 1 != step.handover.revision || list.removal {
            return Err(Error::BadSignature);
        }
        list.verify(OwnerKeys::only(&step.handover.to))?;
        if let Some(next) = steps.get(index + 1) {
            if next.handover.revision != step.handover.revision + 1
                || next.handover.from != step.handover.to
            {
                return Err(Error::BadSignature);
            }
            // What these new keys signed for this step counts only if the keys after them
            // listed it when they took over: someone who got hold of them later can't make
            // up an earlier step of their own.
            let listed = |signature: &Bytes| {
                next.signed_before
                    .contains(&signature_digest(signature.as_slice()))
            };
            if !listed(&step.handover.by_new) || !listed(&list.approval) {
                return Err(Error::BadSignature);
            }
        }
    }
    // Keys at a revision are in the chain if a step ended with them, or started from them.
    let in_chain = |keys: &AccountPublicKeys, revision: u32| {
        steps.iter().any(|step| {
            (step.handover.revision == revision && &step.handover.to == keys)
                || (step.handover.revision == revision + 1 && &step.handover.from == keys)
        })
    };
    let anchored = match anchor {
        OwnerAnchor::Pinned(keys, revision) => steps.is_empty() || in_chain(keys, revision),
        OwnerAnchor::Fingerprint(fingerprint) => steps.iter().any(|step| {
            step.handover.from.fingerprint_matches(fingerprint)
                || step.handover.to.fingerprint_matches(fingerprint)
        }),
    };
    if !anchored {
        return Err(Error::BadSignature);
    }
    let Some(last) = steps.last() else {
        return match anchor {
            OwnerAnchor::Pinned(keys, revision) => Ok(FollowedOwner {
                revision,
                keys: keys.clone(),
                earlier: Vec::new(),
            }),
            OwnerAnchor::Fingerprint(_) => Err(Error::BadSignature),
        };
    };
    Ok(FollowedOwner {
        revision: last.handover.revision,
        keys: last.handover.to.clone(),
        earlier: steps
            .iter()
            .map(|step| EarlierOwnerKeys {
                revision: step.handover.revision - 1,
                keys: step.handover.from.clone(),
                signed: step.signed_before.clone(),
            })
            .collect(),
    })
}

/// Someone asking, from a device they still have, for new keys at the next revision when
/// they change their Recovery Kit (0.40.0 and later), signed with their keys now and the
/// new ones: the old show it's them, or someone with their kit; the new, that whoever asks
/// holds them. The owner approves the new keys only after checking their fingerprint with
/// the person, as after a recovery.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyChange {
    pub user_id: UserId,
    /// The new keys' revision: one more than now.
    pub revision: u32,
    pub keys: AccountPublicKeys,
    pub by_old: Bytes,
    pub by_new: Bytes,
}

impl KeyChange {
    pub fn sign(user_id: UserId, revision: u32, old: &AccountKeys, new: &AccountKeys) -> Self {
        let message = key_change_message(user_id, revision, &old.public(), &new.public());
        Self {
            user_id,
            revision,
            keys: new.public(),
            by_old: old.sign(&message),
            by_new: new.sign(&message),
        }
    }

    /// Checks both signatures, `old` being the person's keys now.
    pub fn verify(&self, old: &AccountPublicKeys) -> Result<(), Error> {
        if self.revision == 0 || old == &self.keys {
            return Err(Error::BadSignature);
        }
        let message = key_change_message(self.user_id, self.revision, old, &self.keys);
        old.verify(&message, self.by_old.as_slice())?;
        self.keys.verify(&message, self.by_new.as_slice())
    }
}

fn key_change_message(
    user_id: UserId,
    revision: u32,
    old: &AccountPublicKeys,
    new: &AccountPublicKeys,
) -> Vec<u8> {
    transcript(
        "keystead/key-change/v1",
        &[
            &user_id.to_be_bytes(),
            &revision.to_be_bytes(),
            &old.encryption.0,
            &old.signing.0,
            &new.encryption.0,
            &new.signing.0,
        ],
    )
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectoryEntry {
    pub user_id: UserId,
    pub name: String,
    pub keys: AccountPublicKeys,
    /// The owner's signature over the user id, name and keys. `None` until approved.
    pub approval: Option<Bytes>,
    /// The owner removed this person from the team. Their entry stays, so what they
    /// signed still verifies, but nobody shares with them any more. The server's word: it
    /// only ever takes access away.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removed: bool,
    /// The owner's signature saying so (0.32.0 and later), which apps keep, so a server
    /// can't put them back. Removals from before have none until the owner's app signs
    /// them on its next sync.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removal: Option<Bytes>,
    /// 0 for the keys someone joined with; one more each time the owner approves new keys
    /// for them after a recovery. Signed from 1 on.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub revision: u32,
    /// Earlier keys, each with the owner's approval as given, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retired: Vec<RetiredKeys>,
    /// They let the owner recover their own items (escrow), as the server says. Not signed:
    /// apps act on escrow only with `escrow_consent`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub escrow: bool,
    /// Their own signature, with their current keys, agreeing to escrow: the owner may keep
    /// their personal key, and the keys of folders only they are in sealed with it. Apps
    /// act on escrow only with it, so a server can't turn escrow on for anyone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escrow_consent: Option<Bytes>,
    /// The number `escrow_consent` signs (0.18.0 and later), one more each time they turn
    /// escrow on; 0 for an agreement from before, which signs none. Kept when they turn it
    /// off, so the next agreement goes past it. A device that saw escrow turned off takes
    /// only a later agreement, so an old one can't turn it back on.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub escrow_sequence: u64,
    /// The owner has started a recovery for them that isn't approved yet. Not signed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recovering: bool,
    /// With `recovering`: it's a change of their Recovery Kit they asked for from a device
    /// they have (0.40.0 and later), not a recovery the owner started. Not signed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kit_change: bool,
    /// How they joined, if with an invite that carried a key, until the owner approves
    /// them (0.18.0 and later). Not signed: the owner's app checks the proof itself, and
    /// approves them on its own if it holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invite: Option<InviteProof>,
}

/// What someone who joined with an invite's key sent (see `crate::invites`): the invite's
/// nonce, as the owner's app made it, and their proof, made with the key, of the keys they
/// joined with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InviteProof {
    pub nonce: Bytes,
    pub proof: Bytes,
}

impl InviteProof {
    /// Whether the person who joined proved, with the key of the invite `owner` made for
    /// them, that `entry`'s keys are the ones they joined with, under the name the invite
    /// was made for.
    pub fn holds(&self, owner: &AccountKeys, entry: &DirectoryEntry) -> bool {
        owner
            .invite_key(self.nonce.as_slice(), &entry.name)
            .verify(&entry.keys, &self.proof)
    }
}

/// Keys someone had before a recovery, with the owner's approval of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetiredKeys {
    pub revision: u32,
    pub name: String,
    pub keys: AccountPublicKeys,
    pub approval: Bytes,
    /// Their agreement to escrow, signed with these keys, if it stood when the keys were
    /// replaced (0.15.0 and later). It's how their next device knows they had agreed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escrow_consent: Option<Bytes>,
    /// The number it signs (see [`DirectoryEntry::escrow_sequence`]).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub escrow_sequence: u64,
}

fn is_zero(revision: &u32) -> bool {
    *revision == 0
}

fn is_zero_u64(number: &u64) -> bool {
    *number == 0
}

/// What the owner signs to approve `keys` for a user at a revision: revision 0 as it
/// always was, later ones with the revision in it.
fn approval_message(
    user_id: UserId,
    revision: u32,
    name: &str,
    keys: &AccountPublicKeys,
) -> Vec<u8> {
    if revision == 0 {
        transcript(
            "keystead/directory-entry/v1",
            &[
                &user_id.to_be_bytes(),
                name.as_bytes(),
                &keys.encryption.0,
                &keys.signing.0,
            ],
        )
    } else {
        transcript(
            "keystead/directory-entry/v2",
            &[
                &user_id.to_be_bytes(),
                &revision.to_be_bytes(),
                name.as_bytes(),
                &keys.encryption.0,
                &keys.signing.0,
            ],
        )
    }
}

impl DirectoryEntry {
    /// A new, unapproved entry at revision 0.
    pub fn new(user_id: UserId, name: &str, keys: AccountPublicKeys) -> Self {
        Self {
            user_id,
            name: name.to_owned(),
            keys,
            approval: None,
            removed: false,
            removal: None,
            revision: 0,
            retired: Vec::new(),
            escrow: false,
            escrow_consent: None,
            escrow_sequence: 0,
            recovering: false,
            kit_change: false,
            invite: None,
        }
    }

    /// Signs the entry as the team owner. The owner approves their own entry at setup.
    pub fn approve(&mut self, owner: &AccountKeys) {
        self.approval = Some(owner.sign(&self.approval_message()));
    }

    /// Checks the owner's signature. Entries without one are never trusted.
    pub fn verify(&self, owner: OwnerKeys<'_>) -> Result<(), Error> {
        let approval = self.approval.as_ref().ok_or(Error::BadSignature)?;
        owner.verify(&self.approval_message(), approval.as_slice())
    }

    /// [`verify`](Self::verify), remembering a good signature in `checked` (see
    /// [`CheckedSignatures`]).
    pub fn verify_checked(
        &self,
        owner: OwnerKeys<'_>,
        checked: &CheckedSignatures,
    ) -> Result<(), Error> {
        let approval = self.approval.as_ref().ok_or(Error::BadSignature)?;
        owner.verify_checked(&self.approval_message(), approval.as_slice(), checked)
    }

    pub fn approval_message(&self) -> Vec<u8> {
        approval_message(self.user_id, self.revision, &self.name, &self.keys)
    }

    /// Whether the owner signed this person's removal from the team. Never the owner's own.
    pub fn removal_verifies(&self, owner: OwnerKeys<'_>) -> bool {
        self.removal.as_ref().is_some_and(|removal| {
            verify_removal(owner, self.user_id, removal).is_ok() && self.user_id != OWNER
        })
    }

    /// [`removal_verifies`](Self::removal_verifies), remembering a good signature in `checked`.
    pub fn removal_verifies_checked(
        &self,
        owner: OwnerKeys<'_>,
        checked: &CheckedSignatures,
    ) -> bool {
        self.user_id != OWNER
            && self.removal.as_ref().is_some_and(|removal| {
                owner
                    .verify_checked(&removal_message(self.user_id), removal.as_slice(), checked)
                    .is_ok()
            })
    }

    /// Whether the person agreed to escrow with their current keys.
    pub fn consented_to_escrow(&self) -> bool {
        self.escrow_consent.as_ref().is_some_and(|consent| {
            let at = (self.revision, self.escrow_sequence);
            verify_escrow_consent(&self.keys, self.user_id, at, consent).is_ok()
        })
    }

    /// [`consented_to_escrow`](Self::consented_to_escrow), remembering a good signature in
    /// `checked`.
    pub fn consented_to_escrow_checked(&self, checked: &CheckedSignatures) -> bool {
        self.escrow_consent.as_ref().is_some_and(|consent| {
            let message = escrow_consent_message(self.user_id, self.revision, self.escrow_sequence);
            self.keys
                .verify_checked(&message, consent.as_slice(), checked)
                .is_ok()
        })
    }

    /// Whether this person had agreed to escrow with keys they had before their current
    /// ones: keys the owner approved, and their own signature made with them. After a
    /// recovery, that's what lets their new device agree again without asking; nobody
    /// else, the server included, can make that signature. Any earlier keys count, not
    /// just the last: a recovery whose device never finished leaves keys that agreed to
    /// nothing. Turning escrow off drops the agreements kept with earlier keys.
    pub fn earlier_keys_consented(&self, owner: OwnerKeys<'_>) -> bool {
        self.retired_keys(owner).into_iter().any(|retired| {
            retired.escrow_consent.as_ref().is_some_and(|consent| {
                let at = (retired.revision, retired.escrow_sequence);
                verify_escrow_consent(&retired.keys, self.user_id, at, consent).is_ok()
            })
        })
    }

    /// [`earlier_keys_consented`](Self::earlier_keys_consented), remembering good signatures in
    /// `checked`.
    pub fn earlier_keys_consented_checked(
        &self,
        owner: OwnerKeys<'_>,
        checked: &CheckedSignatures,
    ) -> bool {
        self.retired_keys_checked(owner, checked)
            .into_iter()
            .any(|retired| {
                retired.escrow_consent.as_ref().is_some_and(|consent| {
                    let message = escrow_consent_message(
                        self.user_id,
                        retired.revision,
                        retired.escrow_sequence,
                    );
                    retired
                        .keys
                        .verify_checked(&message, consent.as_slice(), checked)
                        .is_ok()
                })
            })
    }

    /// The keys the owner approved for this person before their current ones, from
    /// revisions before the current one. What they signed counts only if it's on the
    /// owner's [`SignedBefore`] list for that revision.
    pub fn retired_keys(&self, owner: OwnerKeys<'_>) -> Vec<&RetiredKeys> {
        self.retired
            .iter()
            .filter(|retired| {
                retired.revision < self.revision
                    && owner
                        .verify(
                            &approval_message(
                                self.user_id,
                                retired.revision,
                                &retired.name,
                                &retired.keys,
                            ),
                            retired.approval.as_slice(),
                        )
                        .is_ok()
            })
            .collect()
    }

    /// [`retired_keys`](Self::retired_keys), remembering good signatures in `checked`.
    pub fn retired_keys_checked(
        &self,
        owner: OwnerKeys<'_>,
        checked: &CheckedSignatures,
    ) -> Vec<&RetiredKeys> {
        self.retired
            .iter()
            .filter(|retired| {
                retired.revision < self.revision
                    && owner
                        .verify_checked(
                            &approval_message(
                                self.user_id,
                                retired.revision,
                                &retired.name,
                                &retired.keys,
                            ),
                            retired.approval.as_slice(),
                            checked,
                        )
                        .is_ok()
            })
            .collect()
    }
}

/// The team owner's account: user 1, who set the server up.
const OWNER: UserId = UserId(1);

/// The owner's signature removing `user_id` from the team, for good: whatever keys they
/// have or had (0.32.0 and later).
pub fn sign_removal(owner: &AccountKeys, user_id: UserId) -> Bytes {
    owner.sign(&removal_message(user_id))
}

/// Checks the owner's signature removing `user_id` from the team.
pub fn verify_removal(owner: OwnerKeys<'_>, user_id: UserId, removal: &Bytes) -> Result<(), Error> {
    owner.verify(&removal_message(user_id), removal.as_slice())
}

fn removal_message(user_id: UserId) -> Vec<u8> {
    transcript("keystead/team-removal/v1", &[&user_id.to_be_bytes()])
}

/// Someone's agreement to escrow, signed with their keys at `revision`, as the
/// `sequence`th time they turn it on (0.18.0 and later), or with `sequence` 0 as before,
/// signing no number.
pub fn escrow_consent(
    keys: &AccountKeys,
    user_id: UserId,
    (revision, sequence): (u32, u64),
) -> Bytes {
    keys.sign(&escrow_consent_message(user_id, revision, sequence))
}

/// Checks an agreement to escrow made with `keys` at `revision`, signing `sequence`.
pub fn verify_escrow_consent(
    keys: &AccountPublicKeys,
    user_id: UserId,
    (revision, sequence): (u32, u64),
    consent: &Bytes,
) -> Result<(), Error> {
    keys.verify(
        &escrow_consent_message(user_id, revision, sequence),
        consent.as_slice(),
    )
}

fn escrow_consent_message(user_id: UserId, revision: u32, sequence: u64) -> Vec<u8> {
    let (user, revision) = (user_id.to_be_bytes(), revision.to_be_bytes());
    if sequence == 0 {
        return transcript("keystead/escrow-consent/v1", &[&user, &revision]);
    }
    transcript(
        "keystead/escrow-consent/v2",
        &[&user, &revision, &sequence.to_be_bytes()],
    )
}

/// What someone's keys at `revision` had signed when the owner approved new keys for them
/// after a recovery or a change of their Recovery Kit: SHA-256 digests of the signatures
/// ([`signature_digest`]), in order. Signed by the owner; for the owner's own keys, by the
/// keys they handed over to. Those keys verify nothing else from then on,
/// so whoever has the lost device can't sign anything new in that person's name.
///
/// The owner makes one when removing someone from the team too (0.32.0 and later), of
/// their current keys, with `removal` set: from then on those keys verify only what's on
/// it, so nothing they sign afterwards counts, and everything they signed before does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedBefore {
    pub user_id: UserId,
    pub revision: u32,
    pub digests: Vec<Bytes>,
    pub approval: Bytes,
    /// Made when removing them from the team, not after a recovery; signed apart.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removal: bool,
}

impl SignedBefore {
    /// An unsigned list, in order and without repeats.
    pub fn new(user_id: UserId, revision: u32, digests: impl IntoIterator<Item = Bytes>) -> Self {
        let mut digests: Vec<Bytes> = digests.into_iter().collect();
        digests.sort();
        digests.dedup();
        Self {
            user_id,
            revision,
            digests,
            approval: Bytes::default(),
            removal: false,
        }
    }

    /// The same, as the list of what someone removed from the team had signed.
    pub fn for_removal(self) -> Self {
        Self {
            removal: true,
            ..self
        }
    }

    /// Signs the list as the team owner.
    pub fn approve(&mut self, owner: &AccountKeys) {
        self.approval = owner.sign(&self.message());
    }

    /// Checks the owner's signature, and that the list is in order without repeats.
    pub fn verify(&self, owner: OwnerKeys<'_>) -> Result<(), Error> {
        if !self.digests.is_sorted_by(|a, b| a < b) {
            return Err(Error::BadSignature);
        }
        owner.verify(&self.message(), self.approval.as_slice())
    }

    /// [`verify`](Self::verify), remembering a good signature in `checked`.
    pub fn verify_checked(
        &self,
        owner: OwnerKeys<'_>,
        checked: &CheckedSignatures,
    ) -> Result<(), Error> {
        if !self.digests.is_sorted_by(|a, b| a < b) {
            return Err(Error::BadSignature);
        }
        owner.verify_checked(&self.message(), self.approval.as_slice(), checked)
    }

    /// Whether these keys had signed what this digest names. Only for a verified list.
    pub fn contains(&self, digest: &Bytes) -> bool {
        self.digests.binary_search(digest).is_ok()
    }

    fn message(&self) -> Vec<u8> {
        let context = if self.removal {
            "keystead/signed-before-removal/v1"
        } else {
            "keystead/signed-before-recovery/v1"
        };
        let capacity = 4 + context.len() + 24 + self.digests.len() * 36;
        let mut out = TranscriptWriter::with_capacity(context, capacity);
        out.part(&self.user_id.to_be_bytes());
        out.u32(self.revision);
        for digest in &self.digests {
            out.part(digest.as_slice());
        }
        out.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::AccountSecret;

    fn entry(name: &str) -> (DirectoryEntry, AccountKeys) {
        let keys = AccountKeys::derive(&AccountSecret::generate());
        (DirectoryEntry::new(UserId(2), name, keys.public()), keys)
    }

    fn keys() -> AccountKeys {
        AccountKeys::derive(&AccountSecret::generate())
    }

    /// The owner changing keys through `keys`, oldest first, each step's list naming what
    /// the step before it signed, as the server lists it.
    fn chain(keys: &[&AccountKeys]) -> Vec<OwnerStep> {
        let mut steps: Vec<OwnerStep> = Vec::new();
        for (index, pair) in keys.windows(2).enumerate() {
            let before = steps
                .last()
                .map(|last| {
                    vec![
                        last.handover.by_new.clone(),
                        last.signed_before.approval.clone(),
                    ]
                })
                .unwrap_or_default();
            let signed: Vec<&Bytes> = before.iter().collect();
            steps.push(step(index as u32 + 1, pair[0], pair[1], &signed));
        }
        steps
    }

    /// The owner changing from `old` at `revision - 1` to `new`, with the list of what
    /// `old` had signed.
    fn step(revision: u32, old: &AccountKeys, new: &AccountKeys, signed: &[&Bytes]) -> OwnerStep {
        let mut list = SignedBefore::new(
            OWNER,
            revision - 1,
            signed
                .iter()
                .map(|signature| signature_digest(signature.as_slice())),
        );
        list.approve(new);
        OwnerStep {
            handover: OwnerHandover::sign(revision, old, new),
            signed_before: list,
        }
    }

    #[test]
    fn the_owners_old_keys_count_only_for_what_they_had_signed() {
        let (first, second) = (keys(), keys());
        let (mut bob, _) = entry("Bob");
        bob.approve(&first);
        let mut carol = DirectoryEntry::new(UserId(3), "Carol", keys().public());
        carol.approve(&first);
        // Bob's approval was on the list when the owner changed keys; Carol's, made after
        // with the old keys, wasn't.
        let steps = [step(1, &first, &second, &[bob.approval.as_ref().unwrap()])];
        let followed = follow_owner(OwnerAnchor::Pinned(&first.public(), 0), &steps).unwrap();
        assert_eq!((followed.revision, &followed.keys), (1, &second.public()));
        let owner = OwnerKeys {
            current: &followed.keys,
            earlier: &followed.earlier,
        };
        assert!(bob.verify(owner).is_ok());
        assert!(carol.verify(owner).is_err());
        // The new keys sign anything.
        carol.approve(&second);
        assert!(carol.verify(owner).is_ok());
        assert!(owner.includes(&first.public()) && owner.includes(&second.public()));
    }

    #[test]
    fn apps_follow_the_owners_handovers_from_pinned_keys_or_an_old_fingerprint() {
        let (a, b, c) = (keys(), keys(), keys());
        let steps = chain(&[&a, &b, &c]);
        for (pinned, revision) in [(&a, 0), (&b, 1), (&c, 2)] {
            let followed =
                follow_owner(OwnerAnchor::Pinned(&pinned.public(), revision), &steps).unwrap();
            assert_eq!(followed.keys, c.public());
            assert_eq!(followed.revision, 2);
            assert_eq!(followed.earlier.len(), 2);
            assert_eq!(followed.earlier[0].keys, a.public());
        }
        // A kit or line made before any change names the first keys; one made between, the
        // second: both lead to the keys now.
        for fingerprint in [a.public().fingerprint(), b.public().fingerprint()] {
            let followed = follow_owner(OwnerAnchor::Fingerprint(&fingerprint), &steps).unwrap();
            assert_eq!(followed.keys, c.public());
        }
        // Nothing to follow: the pinned keys stay.
        let none = follow_owner(OwnerAnchor::Pinned(&a.public(), 0), &[]).unwrap();
        assert_eq!((none.revision, none.keys), (0, a.public()));
    }

    #[test]
    fn a_chain_of_owner_keys_that_doesnt_hold_together_is_refused() {
        let (a, b, c, stranger) = (keys(), keys(), keys(), keys());
        let pinned = OwnerAnchor::Pinned(&a.public(), 0);
        // Keys an app never pinned, at the start or anywhere.
        let elsewhere = [step(1, &stranger, &b, &[])];
        assert!(follow_owner(pinned, &elsewhere).is_err());
        assert!(
            follow_owner(
                OwnerAnchor::Fingerprint(&a.public().fingerprint()),
                &elsewhere
            )
            .is_err()
        );
        // A gap between steps, or a skipped revision.
        assert!(
            follow_owner(pinned, &[step(1, &a, &b, &[]), step(2, &stranger, &c, &[])]).is_err()
        );
        assert!(follow_owner(pinned, &[step(1, &a, &b, &[]), step(3, &b, &c, &[])]).is_err());
        // Signed by the old keys only: someone else's new keys didn't sign it.
        let mut half = step(1, &a, &b, &[]);
        half.handover.to = stranger.public();
        assert!(follow_owner(pinned, &[half]).is_err());
        // Signed by the new keys only: the server can't hand the owner's keys to its own.
        let mut forged = step(1, &stranger, &b, &[]);
        forged.handover.from = a.public();
        assert!(follow_owner(pinned, &[forged]).is_err());
        // The list of what the old keys signed, by anyone but the new keys.
        let mut list = step(1, &a, &b, &[]);
        list.signed_before.approve(&a);
        assert!(follow_owner(pinned, &[list]).is_err());
        // An app at revision 1 shown a different hand-over to revision 1 than the one it took.
        let other = [step(1, &a, &c, &[])];
        assert!(follow_owner(OwnerAnchor::Pinned(&b.public(), 1), &other).is_err());
    }

    #[test]
    fn keys_that_leak_after_handing_over_cant_make_up_an_earlier_step() {
        let (a, b, c, stranger) = (keys(), keys(), keys(), keys());
        let honest = chain(&[&a, &b, &c]);
        // Whoever has B's kit later, with a server of theirs, shows a new device a first
        // step from keys of their own: B signs it, but C never listed that.
        let mut forged = honest.clone();
        forged[0] = step(1, &stranger, &b, &[]);
        let fingerprint = c.public().fingerprint();
        assert!(follow_owner(OwnerAnchor::Fingerprint(&fingerprint), &forged).is_err());
        assert!(follow_owner(OwnerAnchor::Fingerprint(&fingerprint), &honest).is_ok());
        // Nor a list of what A signed that C didn't see: a list B signs afresh.
        let mut relisted = honest.clone();
        relisted[0].signed_before = SignedBefore::new(OWNER, 0, [Bytes(vec![7; 32])]);
        relisted[0].signed_before.approve(&b);
        assert!(follow_owner(OwnerAnchor::Fingerprint(&fingerprint), &relisted).is_err());
    }

    #[test]
    fn a_key_change_is_signed_by_the_keys_now_and_the_new_ones() {
        let (old, new, stranger) = (keys(), keys(), keys());
        let change = KeyChange::sign(UserId(2), 1, &old, &new);
        assert!(change.verify(&old.public()).is_ok());
        // Not someone else's keys now, and not new keys the asker doesn't hold.
        assert!(change.verify(&stranger.public()).is_err());
        let mut swapped = change.clone();
        swapped.keys = stranger.public();
        assert!(swapped.verify(&old.public()).is_err());
        let mut other_revision = change.clone();
        other_revision.revision = 2;
        assert!(other_revision.verify(&old.public()).is_err());
        let mut other_person = change;
        other_person.user_id = UserId(3);
        assert!(other_person.verify(&old.public()).is_err());
    }

    #[test]
    fn only_the_owners_signature_removes_someone_and_only_them() {
        let owner = AccountKeys::derive(&AccountSecret::generate());
        let (mut bob, bob_keys) = entry("Bob");
        assert!(!bob.removal_verifies(OwnerKeys::only(&owner.public())));
        bob.removal = Some(sign_removal(&bob_keys, bob.user_id));
        assert!(!bob.removal_verifies(OwnerKeys::only(&owner.public())));
        bob.removal = Some(sign_removal(&owner, UserId(3)));
        assert!(!bob.removal_verifies(OwnerKeys::only(&owner.public())));
        bob.removal = Some(sign_removal(&owner, bob.user_id));
        assert!(bob.removal_verifies(OwnerKeys::only(&owner.public())));
        let mut owners = DirectoryEntry::new(OWNER, "Alice", owner.public());
        owners.removal = Some(sign_removal(&owner, OWNER));
        assert!(!owners.removal_verifies(OwnerKeys::only(&owner.public())));
    }

    #[test]
    fn a_list_made_at_a_removal_isnt_one_made_at_a_recovery() {
        let owner = AccountKeys::derive(&AccountSecret::generate());
        let digests = [Bytes(vec![1; 32]), Bytes(vec![2; 32])];
        let mut removal = SignedBefore::new(UserId(2), 0, digests.clone()).for_removal();
        removal.approve(&owner);
        assert!(removal.verify(OwnerKeys::only(&owner.public())).is_ok());
        let mut recovery = SignedBefore::new(UserId(2), 0, digests);
        recovery.approval = removal.approval.clone();
        assert!(recovery.verify(OwnerKeys::only(&owner.public())).is_err());
    }

    #[test]
    fn only_their_own_earlier_keys_say_they_had_agreed_to_escrow() {
        let owner = AccountKeys::derive(&AccountSecret::generate());
        let (mut bob, old) = entry("Bob");
        bob.approve(&owner);
        let new = AccountKeys::derive(&AccountSecret::generate());
        let recovered = |consent: Option<Bytes>, approved: bool| {
            let mut entry = bob.clone();
            entry.retired.push(RetiredKeys {
                revision: 0,
                name: bob.name.clone(),
                keys: bob.keys.clone(),
                approval: if approved {
                    bob.approval.clone().unwrap()
                } else {
                    Bytes(vec![0; 64])
                },
                escrow_consent: consent,
                escrow_sequence: 0,
            });
            entry.keys = new.public();
            entry.revision = 1;
            entry.approve(&owner);
            entry.earlier_keys_consented(OwnerKeys::only(&owner.public()))
        };
        // Their earlier keys' own signature, for the revision those keys had.
        assert!(recovered(
            Some(escrow_consent(&old, bob.user_id, (0, 0))),
            true
        ));
        assert!(!recovered(None, true));
        // Not someone else's signature, the owner's included; not one for another
        // revision or person; and not from keys the owner never approved.
        assert!(!recovered(
            Some(escrow_consent(&owner, bob.user_id, (0, 0))),
            true
        ));
        assert!(!recovered(
            Some(escrow_consent(&new, bob.user_id, (0, 0))),
            true
        ));
        assert!(!recovered(
            Some(escrow_consent(&old, bob.user_id, (1, 0))),
            true
        ));
        assert!(!recovered(
            Some(escrow_consent(&old, UserId(3), (0, 0))),
            true
        ));
        assert!(!recovered(
            Some(escrow_consent(&old, bob.user_id, (0, 0))),
            false
        ));
    }

    #[test]
    fn new_keys_after_a_recovery_sign_their_revision_and_the_old_ones_still_verify() {
        let owner = AccountKeys::derive(&AccountSecret::generate());
        let (mut bob, old) = entry("Bob");
        bob.approve(&owner);
        let mut recovered = bob.clone();
        let new = AccountKeys::derive(&AccountSecret::generate());
        recovered.retired.push(RetiredKeys {
            revision: 0,
            name: bob.name.clone(),
            keys: bob.keys.clone(),
            approval: bob.approval.clone().unwrap(),
            escrow_consent: None,
            escrow_sequence: 0,
        });
        recovered.keys = new.public();
        recovered.revision = 1;
        recovered.approve(&owner);
        assert!(recovered.verify(OwnerKeys::only(&owner.public())).is_ok());
        let retired: Vec<_> = recovered
            .retired_keys(OwnerKeys::only(&owner.public()))
            .into_iter()
            .map(|retired| retired.keys.clone())
            .collect();
        assert_eq!(retired, [old.public()]);

        // The revision is signed: the same keys can't pass for another revision.
        let mut replayed = recovered.clone();
        replayed.revision = 2;
        assert!(replayed.verify(OwnerKeys::only(&owner.public())).is_err());
        // A retired set that wasn't approved doesn't count.
        let mut forged = recovered.clone();
        forged.retired[0].keys = AccountKeys::derive(&AccountSecret::generate()).public();
        assert!(
            forged
                .retired_keys(OwnerKeys::only(&owner.public()))
                .is_empty()
        );
    }

    #[test]
    fn only_the_person_can_agree_to_escrow_and_only_for_their_current_keys() {
        let (mut bob, keys) = entry("Bob");
        assert!(!bob.consented_to_escrow());
        bob.escrow_consent = Some(escrow_consent(&keys, bob.user_id, (0, 0)));
        assert!(bob.consented_to_escrow());

        let server = AccountKeys::derive(&AccountSecret::generate());
        let mut forged = bob.clone();
        forged.escrow_consent = Some(escrow_consent(&server, bob.user_id, (0, 0)));
        assert!(!forged.consented_to_escrow());
        // Agreement given with earlier keys doesn't carry over to new ones.
        let mut recovered = bob.clone();
        recovered.keys = server.public();
        recovered.revision = 1;
        assert!(!recovered.consented_to_escrow());

        // From 0.18.0 an agreement signs the how-manyth time escrow is turned on, and only
        // that number goes with it: not another, nor none, nor one from before numbers.
        let second = escrow_consent(&keys, bob.user_id, (0, 2));
        let mut numbered = bob.clone();
        numbered.escrow_consent = Some(second.clone());
        numbered.escrow_sequence = 2;
        assert!(numbered.consented_to_escrow());
        for sequence in [0, 1, 3] {
            numbered.escrow_sequence = sequence;
            assert!(!numbered.consented_to_escrow(), "{sequence}");
        }
        let mut before = bob.clone();
        before.escrow_sequence = 1;
        assert!(!before.consented_to_escrow());
    }

    #[test]
    fn the_list_of_what_retired_keys_signed_is_the_owners() {
        let owner = AccountKeys::derive(&AccountSecret::generate());
        let digest = |byte: u8| Bytes(vec![byte; 32]);
        let mut list = SignedBefore::new(UserId(2), 0, [digest(3), digest(1), digest(3)]);
        assert_eq!(list.digests, [digest(1), digest(3)]);
        list.approve(&owner);
        assert!(list.verify(OwnerKeys::only(&owner.public())).is_ok());
        assert!(list.contains(&digest(3)));
        assert!(!list.contains(&digest(2)));

        // Nothing can be added, and it holds only for that person and revision.
        let mut added = list.clone();
        added.digests.push(digest(4));
        assert!(added.verify(OwnerKeys::only(&owner.public())).is_err());
        let mut other = list.clone();
        other.revision = 1;
        assert!(other.verify(OwnerKeys::only(&owner.public())).is_err());
        let mut someone_else = list.clone();
        someone_else.user_id = UserId(3);
        assert!(
            someone_else
                .verify(OwnerKeys::only(&owner.public()))
                .is_err()
        );
        let mut by_impostor = list.clone();
        by_impostor.approve(&AccountKeys::derive(&AccountSecret::generate()));
        assert!(
            by_impostor
                .verify(OwnerKeys::only(&owner.public()))
                .is_err()
        );
    }

    #[test]
    fn an_approved_entry_verifies_against_the_owner() {
        let owner = AccountKeys::derive(&AccountSecret::generate());
        let (mut bob, _) = entry("Bob");
        assert!(bob.verify(OwnerKeys::only(&owner.public())).is_err());

        bob.approve(&owner);
        assert!(bob.verify(OwnerKeys::only(&owner.public())).is_ok());
    }

    #[test]
    fn swapping_the_keys_or_name_breaks_the_approval() {
        let owner = AccountKeys::derive(&AccountSecret::generate());
        let (mut bob, _) = entry("Bob");
        bob.approve(&owner);

        let (mallory, _) = entry("Mallory");
        let mut swapped_keys = bob.clone();
        swapped_keys.keys = mallory.keys;
        assert!(
            swapped_keys
                .verify(OwnerKeys::only(&owner.public()))
                .is_err()
        );

        let mut renamed = bob.clone();
        renamed.name = "Robert".into();
        assert!(renamed.verify(OwnerKeys::only(&owner.public())).is_err());
    }

    #[test]
    fn only_the_owner_can_approve() {
        let owner = AccountKeys::derive(&AccountSecret::generate());
        let impostor = AccountKeys::derive(&AccountSecret::generate());
        let (mut bob, _) = entry("Bob");
        bob.approve(&impostor);
        assert!(bob.verify(OwnerKeys::only(&owner.public())).is_err());
    }
}
