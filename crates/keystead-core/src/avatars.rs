//! People's pictures (0.28.0 and later): each person may give themselves a picture, which
//! everyone in the team sees beside their name. It isn't secret, as a name isn't, so the
//! server keeps it as it comes and anyone in the team may fetch it. Each carries its
//! owner's signature, made with the keys the owner approved for them, over who it's for,
//! which keys, its version and its contents, so the server can't put a picture on someone
//! nor pass an older one off as the latest (see docs/format.md, A person's picture).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::Error;
use crate::directory::DirectoryEntry;
use crate::encoding::{Bytes, transcript};
use crate::ids::UserId;
use crate::keys::{AccountKeys, CheckedSignatures};

const AVATAR_DOMAIN: &str = "keystead/avatar/v1";

/// How many pixels square a picture is.
pub const AVATAR_SIZE: u32 = 128;
/// The most a picture may be: a 128-pixel photo as a PNG fits.
pub const MAX_AVATAR: usize = 64 * 1024;

/// One person's picture, as they last set it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Avatar {
    pub user_id: UserId,
    /// 1 for their first picture, one more each time they change it or take it away.
    pub version: u64,
    /// A PNG [`AVATAR_SIZE`] pixels square, at most [`MAX_AVATAR`]; empty when they took
    /// their picture away.
    pub png: Bytes,
    /// Which of their keys signed it: their directory entry's `revision` then.
    #[serde(default)]
    pub revision: u32,
    /// Their signature, with those keys.
    pub signature: Bytes,
}

impl Avatar {
    /// `user_id`'s picture as `version`, signed with their keys at `revision`.
    pub fn sign(
        keys: &AccountKeys,
        user_id: UserId,
        revision: u32,
        version: u64,
        png: Vec<u8>,
    ) -> Avatar {
        let signature = keys.sign(&message(user_id, revision, version, &png));
        Avatar {
            user_id,
            version,
            png: png.into(),
            revision,
            signature,
        }
    }

    /// Whether it's a picture at all: a PNG within the size, or none.
    pub fn check(&self) -> Result<(), Error> {
        let png = self.png.as_slice();
        if png.len() > MAX_AVATAR || (!png.is_empty() && !png.starts_with(b"\x89PNG")) {
            return Err(Error::InvalidItem(
                "a person's picture is a PNG of at most 64 KB",
            ));
        }
        Ok(())
    }

    /// Checks it's the picture of the person `entry` lists, signed with their current
    /// keys. Check `entry` itself first, with the owner's signature.
    pub fn verify(&self, entry: &DirectoryEntry) -> Result<(), Error> {
        self.check()?;
        if entry.user_id != self.user_id || entry.revision != self.revision {
            return Err(Error::BadSignature);
        }
        entry.keys.verify(
            &message(
                self.user_id,
                self.revision,
                self.version,
                self.png.as_slice(),
            ),
            self.signature.as_slice(),
        )
    }

    /// [`verify`](Self::verify), remembering a good signature in `checked`.
    pub fn verify_checked(
        &self,
        entry: &DirectoryEntry,
        checked: &CheckedSignatures,
    ) -> Result<(), Error> {
        self.check()?;
        if entry.user_id != self.user_id || entry.revision != self.revision {
            return Err(Error::BadSignature);
        }
        entry.keys.verify_checked(
            &message(
                self.user_id,
                self.revision,
                self.version,
                self.png.as_slice(),
            ),
            self.signature.as_slice(),
            checked,
        )
    }
}

fn message(user_id: UserId, revision: u32, version: u64, png: &[u8]) -> Vec<u8> {
    transcript(
        AVATAR_DOMAIN,
        &[
            &user_id.to_be_bytes(),
            &revision.to_be_bytes(),
            &version.to_be_bytes(),
            &Sha256::digest(png),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::AccountSecret;

    fn entry(keys: &AccountKeys, user: i64) -> DirectoryEntry {
        DirectoryEntry {
            user_id: UserId(user),
            name: "Mo".into(),
            keys: keys.public(),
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

    #[test]
    fn a_picture_verifies_only_as_signed_by_whom_for_whom() {
        let keys = AccountKeys::derive(&AccountSecret::generate());
        let png = b"\x89PNG a picture".to_vec();
        let avatar = Avatar::sign(&keys, UserId(7), 0, 3, png.clone());
        assert!(avatar.verify(&entry(&keys, 7)).is_ok());
        // Not on someone else, nor with another version, picture or person's keys.
        assert!(avatar.verify(&entry(&keys, 8)).is_err());
        let mut later = avatar.clone();
        later.version = 4;
        assert!(later.verify(&entry(&keys, 7)).is_err());
        let mut swapped = avatar.clone();
        swapped.png = b"\x89PNG another".to_vec().into();
        assert!(swapped.verify(&entry(&keys, 7)).is_err());
        let other = AccountKeys::derive(&AccountSecret::generate());
        assert!(avatar.verify(&entry(&other, 7)).is_err());
        // Taking it away is signed too; something that isn't a PNG isn't a picture.
        assert!(
            Avatar::sign(&keys, UserId(7), 0, 4, Vec::new())
                .verify(&entry(&keys, 7))
                .is_ok()
        );
        assert!(
            Avatar::sign(&keys, UserId(7), 0, 5, b"GIF89a".to_vec())
                .verify(&entry(&keys, 7))
                .is_err()
        );
    }
}
