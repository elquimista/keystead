//! What a device has seen, handed to a new device of the same account with the account
//! secret, when the new device is added from it (0.32.0 and later).
//!
//! A device turns away what it knows is out of date: an older copy of a login, folder or
//! group, someone's keys from before they recovered, someone the owner removed, a folder
//! key that isn't one of the folder's own, an agreement to escrow it withdrew. A new
//! device has seen nothing, and would take whatever the server shows on its first sync.
//! This lets it start where the device adding it is.
//!
//! It's sealed for the new device's one-time transfer key, as the secret is, and signed
//! with the account's key, which the server doesn't have, over the transfer it belongs to.
//! The server can't read it, change it, or pass on one from another transfer. It can only
//! leave it out, as a server before 0.32.0 does: then the new device starts with nothing,
//! as before.
//!
//! From 0.33.0 each device also keeps a copy of its handover on the server ([`SeenCopy`]),
//! sealed with the account's personal key and signed with its account key, for a device
//! set up from the Recovery Kit, which has no other device to start from. The server can't
//! read or make one up, but it can hold copies back or hand back older ones, so this
//! protects less than a handover from a device.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::encoding::{Bytes, Key32, transcript};
use crate::ids::{DeviceId, FolderId, GroupId, ItemId, UserId};
use crate::items::{Sealed, open_part, seal_part};
use crate::keys::{AccountKeys, AccountPublicKeys, TransferKey, WrappedKey, hpke_seal};

/// HPKE's info, and the label of its associated data.
const SEALED: &str = "keystead/device-handover/v1";
/// The label of what the account signs.
const SIGNED: &str = "keystead/device-handover-signed/v1";
/// The associated data's label of a copy kept on the server.
const COPY_SEALED: &str = "keystead/seen-copy/v1";
/// The label of what the account signs of a copy kept on the server.
const COPY_SIGNED: &str = "keystead/seen-copy-signed/v1";

/// How far a device has seen everything, and what it keeps whatever the server says.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handover {
    /// Each item's newest version: those the device holds, and those it no longer does.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub items: BTreeMap<ItemId, u64>,
    /// Each folder's newest key generation and the revision of its latest signed entry.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub folders: BTreeMap<FolderId, (u32, u32)>,
    /// The revision of each group's latest entry.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub groups: BTreeMap<GroupId, u32>,
    /// The revision of the latest signed entry of whom each login is shared with directly
    /// (see `crate::shares`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub item_entries: BTreeMap<ItemId, u32>,
    /// Of each folder the account isn't in but has logins of, shared with it directly, the
    /// latest signed entry the device has: its revision and the SHA-256 of its signature
    /// (0.34.0 and later). Those entries are taken at the server's word the first time, so
    /// a new device takes only ones that reach this one.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub outside_folders: BTreeMap<FolderId, (u32, Bytes)>,
    /// The highest key revision the owner approved for each person.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub key_revisions: BTreeMap<UserId, u32>,
    /// People whose removal from the team the owner signed.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub removals: BTreeSet<UserId>,
    /// The fingerprint of each folder's first key ([`crate::keys::FolderKey::pin`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub folder_pins: BTreeMap<FolderId, Key32>,
    /// What the server has been seen to keep signed: 1 folders' and groups' members, 2
    /// folders' roles too, 3 the roles of logins shared directly too (`membership` in
    /// `/v1/health`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub membership: u8,
    /// The number of the agreement to escrow the account withdrew last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escrow_off_at: Option<u64>,
    /// After recovering with the owner's help: the account's earlier personal keys,
    /// wrapped for its keys now.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recovered_personal_keys: Vec<WrappedKey>,
}

fn is_zero(value: &u8) -> bool {
    *value == 0
}

/// A [`Handover`] on its way: sealed for the new device, signed by the account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealedHandover {
    /// The handover as JSON, sealed with HPKE for the new device's transfer key.
    pub sealed: WrappedKey,
    /// The account's signature over the transfer, the transfer key and `sealed`.
    pub signature: Bytes,
}

impl Handover {
    /// Seals this for a new device's transfer key, in transfer `transfer` (its token), and
    /// signs it with the account's key. Check the transfer code with the person first, as
    /// for the secret.
    pub fn seal(
        &self,
        keys: &AccountKeys,
        recipient: &Key32,
        transfer: &str,
    ) -> Result<SealedHandover, Error> {
        let plaintext = serde_json::to_vec(self)?;
        let sealed = hpke_seal(
            recipient,
            &plaintext,
            SEALED.as_bytes(),
            &sealed_aad(transfer, recipient),
        )?;
        let signature = keys.sign(&signed_message(transfer, recipient, &sealed));
        Ok(SealedHandover { sealed, signature })
    }
}

/// A device's handover kept on the server for the account's other devices, as one set up
/// from the Recovery Kit (0.33.0 and later): sealed with the account's personal key, bound
/// to the account and the device that made it, and signed with the account's key, so the
/// team's owner can't make one up either, even holding the personal key in escrow.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenCopy {
    pub sealed: Sealed,
    /// The account's signature over the account, the device, and `sealed`.
    pub signature: Bytes,
}

impl Handover {
    /// Seals this as `device`'s copy, for account `user` to keep on the server.
    pub fn seal_copy(
        &self,
        keys: &AccountKeys,
        user: UserId,
        device: DeviceId,
    ) -> Result<SeenCopy, Error> {
        let plaintext = serde_json::to_vec(self)?;
        let sealed = seal_part(&keys.personal_cipher(), &copy_aad(user, device), &plaintext);
        let signature = keys.sign(&copy_message(user, device, &sealed));
        Ok(SeenCopy { sealed, signature })
    }
}

impl SeenCopy {
    /// Checks the account's signature, then opens `device`'s copy of account `user`.
    pub fn open(
        &self,
        keys: &AccountKeys,
        user: UserId,
        device: DeviceId,
    ) -> Result<Handover, Error> {
        keys.public().verify(
            &copy_message(user, device, &self.sealed),
            self.signature.as_slice(),
        )?;
        let plaintext = open_part(
            &keys.personal_cipher(),
            &copy_aad(user, device),
            &self.sealed,
        )?;
        Ok(serde_json::from_slice(&plaintext)?)
    }
}

fn copy_aad(user: UserId, device: DeviceId) -> Vec<u8> {
    transcript(COPY_SEALED, &[&user.to_be_bytes(), device.as_bytes()])
}

fn copy_message(user: UserId, device: DeviceId, sealed: &Sealed) -> Vec<u8> {
    transcript(
        COPY_SIGNED,
        &[
            &user.to_be_bytes(),
            device.as_bytes(),
            sealed.nonce.as_slice(),
            sealed.ciphertext.as_slice(),
        ],
    )
}

impl SealedHandover {
    /// Checks the account's signature, then opens it with the transfer key it was sealed
    /// for. `account` is the account's keys, from the secret that came with it.
    pub fn open(
        &self,
        key: &TransferKey,
        transfer: &str,
        account: &AccountPublicKeys,
    ) -> Result<Handover, Error> {
        let recipient = key.public();
        account.verify(
            &signed_message(transfer, &recipient, &self.sealed),
            self.signature.as_slice(),
        )?;
        let plaintext = key.open(
            &self.sealed,
            SEALED.as_bytes(),
            &sealed_aad(transfer, &recipient),
        )?;
        Ok(serde_json::from_slice(&plaintext)?)
    }
}

fn sealed_aad(transfer: &str, recipient: &Key32) -> Vec<u8> {
    transcript(SEALED, &[transfer.as_bytes(), &recipient.0])
}

fn signed_message(transfer: &str, recipient: &Key32, sealed: &WrappedKey) -> Vec<u8> {
    transcript(
        SIGNED,
        &[
            transfer.as_bytes(),
            &recipient.0,
            sealed.scheme.name().as_bytes(),
            sealed.encapsulated_key.as_slice(),
            sealed.ciphertext.as_slice(),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::AccountSecret;

    fn handover() -> Handover {
        Handover {
            items: BTreeMap::from([(ItemId::random(), 7)]),
            folders: BTreeMap::from([(FolderId::random(), (2, 5))]),
            groups: BTreeMap::from([(GroupId::random(), 3)]),
            item_entries: BTreeMap::from([(ItemId::random(), 2)]),
            outside_folders: BTreeMap::from([(FolderId::random(), (3, Bytes(vec![7; 32])))]),
            key_revisions: BTreeMap::from([(UserId(2), 1)]),
            removals: BTreeSet::from([UserId(3)]),
            folder_pins: BTreeMap::from([(FolderId::random(), Key32([9; 32]))]),
            membership: 2,
            escrow_off_at: Some(4),
            recovered_personal_keys: Vec::new(),
        }
    }

    #[test]
    fn only_the_new_device_in_that_transfer_opens_it_and_only_from_its_account() {
        let account = AccountKeys::derive(&AccountSecret::generate());
        let key = TransferKey::generate();
        let sent = handover();
        let sealed = sent.seal(&account, &key.public(), "token").unwrap();
        assert_eq!(sealed.open(&key, "token", &account.public()).unwrap(), sent);

        // Another transfer's token, or another one-time key: as a server passing on one
        // sealed for another transfer would.
        assert!(sealed.open(&key, "other", &account.public()).is_err());
        assert!(
            sealed
                .open(&TransferKey::generate(), "token", &account.public())
                .is_err()
        );
        // Sealed by anyone else, the server included: anyone can seal for the key, but
        // only the account signs.
        let other = AccountKeys::derive(&AccountSecret::generate());
        let forged = Handover::default()
            .seal(&other, &key.public(), "token")
            .unwrap();
        assert!(forged.open(&key, "token", &account.public()).is_err());
        let resigned = SealedHandover {
            sealed: forged.sealed.clone(),
            signature: sealed.signature.clone(),
        };
        assert!(resigned.open(&key, "token", &account.public()).is_err());
        // A changed byte.
        let mut changed = sealed.clone();
        changed.sealed.ciphertext.0[0] ^= 1;
        assert!(changed.open(&key, "token", &account.public()).is_err());
    }

    #[test]
    fn a_copy_on_the_server_opens_only_for_its_account_and_device() {
        let secret = AccountSecret::generate();
        let account = AccountKeys::derive(&secret);
        let (me, device) = (UserId(2), DeviceId::random());
        let kept = handover();
        let copy = kept.seal_copy(&account, me, device).unwrap();
        assert_eq!(copy.open(&account, me, device).unwrap(), kept);

        // Passed off as another device's, or another account's.
        assert!(copy.open(&account, me, DeviceId::random()).is_err());
        assert!(copy.open(&account, UserId(3), device).is_err());
        let other = AccountKeys::derive(&AccountSecret::generate());
        assert!(copy.open(&other, me, device).is_err());
        // Sealed by another account, with this one's signature; or a byte changed.
        let forged = Handover::default().seal_copy(&other, me, device).unwrap();
        let resigned = SeenCopy {
            sealed: forged.sealed,
            signature: copy.signature.clone(),
        };
        assert!(resigned.open(&account, me, device).is_err());
        let mut changed = copy.clone();
        changed.sealed.ciphertext.0[0] ^= 1;
        assert!(changed.open(&account, me, device).is_err());
    }

    #[test]
    fn an_empty_one_is_an_empty_object() {
        assert_eq!(serde_json::to_string(&Handover::default()).unwrap(), "{}");
        let read: Handover = serde_json::from_str(r#"{"membership":1,"later":true}"#).unwrap();
        assert_eq!(read.membership, 1);
    }
}
