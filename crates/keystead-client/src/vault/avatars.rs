//! People's pictures (0.28.0 and later): yours, set from any of your devices and signed
//! with your keys, and everyone else's as each sync brings them, kept only once their
//! owner's signature checks out against their approved directory entry (see
//! `keystead_core::avatars`).

use anyhow::{Result, bail};
use keystead_core::api::{Avatars, PutAvatarRequest};
use keystead_core::avatars::Avatar;
use keystead_core::ids::UserId;
use keystead_core::keys::AccountPublicKeys;

use super::Vault;
use crate::http::Failure;

/// Pictures came with 0.28.0.
const NEEDS_0_28: &str = "the server is older than Keystead 0.28.0 and can't keep people's \
                          pictures; update it to 0.28.0 or later";

impl Vault {
    /// Whether the server keeps people's pictures (0.28.0 and later), as it last said.
    pub fn server_takes_avatars(&self) -> bool {
        self.server_health().is_ok_and(|health| health.avatars)
    }

    /// Someone's picture, a PNG, if they have one whose signature checked out.
    pub fn avatar(&self, user: UserId) -> Option<Vec<u8>> {
        self.avatar_slice(user).map(<[u8]>::to_vec)
    }

    pub(super) fn avatar_slice(&self, user: UserId) -> Option<&[u8]> {
        let avatars = &self.profile.avatars;
        let found = avatars
            .binary_search_by_key(&user, |avatar| avatar.user_id)
            .ok()
            .map(|idx| &avatars[idx])
            .or_else(|| avatars.iter().find(|avatar| avatar.user_id == user))?;
        (!found.png.is_empty()).then_some(found.png.as_slice())
    }

    /// Sets your picture, a PNG as [`crate::icons::avatar_png`] drew it, for everyone in
    /// the team; empty takes it away. Another of your devices having set it first, it tries
    /// once more over theirs; so it does over one the server has that no longer counts,
    /// signed with keys this account had before a recovery.
    pub fn set_avatar(&mut self, png: &[u8]) -> Result<()> {
        if !self.server_takes_avatars() {
            bail!(NEEDS_0_28);
        }
        let me = self.profile.user_id;
        let revision = self
            .profile
            .directory
            .iter()
            .find(|entry| entry.user_id == me)
            .map_or(0, |entry| entry.revision);
        let mut base_version = self
            .profile
            .avatars
            .iter()
            .find(|avatar| avatar.user_id == me)
            .map_or(0, |avatar| avatar.version);
        for _ in 0..2 {
            let avatar = Avatar::sign(&self.keys, me, revision, base_version + 1, png.to_vec());
            avatar.check()?;
            let request = PutAvatarRequest {
                base_version,
                avatar: avatar.clone(),
            };
            match self.call(|client| client.put::<_, ()>("/v1/avatar", &request))? {
                Ok(()) => {
                    let mut avatars = self.profile.avatars.clone();
                    avatars.retain(|kept| kept.user_id != me);
                    avatars.push(avatar);
                    avatars.sort_by_key(|kept| kept.user_id);
                    self.profile
                        .replace(|profile| &mut profile.avatars, avatars);
                    // This one replaces any still to be signed with new keys.
                    if self.profile.kit_avatar.is_some() {
                        self.profile.kit_avatar = None;
                    }
                    self.save()?;
                    return Ok(());
                }
                Err(Failure::Status { code: 404, .. }) => bail!(NEEDS_0_28),
                Err(Failure::Status { code: 409, .. }) => {
                    let latest: Avatars = self.call(|client| client.get("/v1/avatars", &[]))??;
                    // Over the version the server has, whether or not it still counts here.
                    base_version = latest
                        .avatars
                        .iter()
                        .find(|avatar| avatar.user_id == me)
                        .map_or(0, |avatar| avatar.version);
                    self.take_avatars(latest.avatars);
                }
                Err(error) => return Err(error.into()),
            }
        }
        bail!("another of your devices kept setting your picture first; try again")
    }

    /// Takes your picture away, for everyone in the team.
    pub fn remove_avatar(&mut self) -> Result<()> {
        self.set_avatar(&[])
    }

    /// Before this account moves to `new` keys, with a change of its Recovery Kit: keeps
    /// its picture, which this device took as checked against the old keys, for
    /// [`Vault::sign_avatar_again`] to sign with the new ones; unless it's signed with them
    /// already, as an earlier run of this device did.
    pub(super) fn keep_avatar_for_new_keys(&mut self, new: &AccountPublicKeys) {
        let me = self.profile.user_id;
        let Some(avatar) = self
            .profile
            .avatars
            .iter()
            .find(|avatar| avatar.user_id == me && !avatar.png.is_empty())
        else {
            return;
        };
        let signed_with_new = self.profile.trusted_entry(me).is_some_and(|entry| {
            entry.keys == *new && avatar.verify_checked(entry, &self.profile.checked).is_ok()
        });
        if !signed_with_new {
            self.profile.kit_avatar = Some(avatar.png.clone());
        }
    }

    /// After a change of this account's Recovery Kit: its picture, signed with the old keys,
    /// counts for nobody once the directory lists the new ones, so this device signs it
    /// again with them, as the next version. Until it can, each sync tries again.
    pub(super) fn sign_avatar_again(&mut self) {
        let Some(png) = self.profile.kit_avatar.clone() else {
            return;
        };
        let me = self.profile.user_id;
        let listed = self
            .profile
            .trusted_entry(me)
            .is_some_and(|entry| entry.keys == self.keys.public());
        if listed {
            let _ = self.set_avatar(png.as_slice());
        }
    }

    /// Takes in everyone's pictures as the server gave them, keeping only those whose
    /// owner's signature checks out against their approved directory entry, and never an
    /// older version than this device has: an earlier picture was signed too, and a server
    /// could hand it back.
    pub(super) fn take_avatars(&mut self, avatars: Vec<Avatar>) {
        let mut trusted: Vec<Avatar> =
            avatars
                .into_iter()
                .filter(|avatar| {
                    self.profile
                        .trusted_entry(avatar.user_id)
                        .is_some_and(|entry| {
                            avatar.verify_checked(entry, &self.profile.checked).is_ok()
                        })
                })
                .map(|avatar| {
                    match self.profile.avatars.iter().find(|kept| {
                        kept.user_id == avatar.user_id && kept.version > avatar.version
                    }) {
                        Some(newer) => newer.clone(),
                        None => avatar,
                    }
                })
                .collect();
        trusted.sort_by_key(|avatar| avatar.user_id);
        self.profile
            .replace(|profile| &mut profile.avatars, trusted);
    }
}
