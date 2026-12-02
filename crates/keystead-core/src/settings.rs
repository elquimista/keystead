//! Personal settings: what one person chooses for themselves, the same on each of their
//! devices, such as the Password Health findings they ignore. Sealed with their account's
//! personal key, so the server keeps them for every device without being able to read them,
//! and bound to who they're for and their version, so the server can't pass one person's
//! settings off as another's, or one version as another (see docs/format.md, Personal
//! settings).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::Error;
use crate::encoding::transcript;
use crate::ids::{ItemId, UserId};
use crate::items::{Sealed, open_part, seal_part};
use crate::keys::AccountKeys;

const SETTINGS_DOMAIN: &str = "keystead/settings/v1";

/// The most a person's sealed settings may be, as the server takes them: far more than any
/// list of ignored findings needs.
pub const MAX_SEALED_SETTINGS: usize = 256 * 1024;

/// A Password Health finding about a login's password.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthProblem {
    /// Easy to guess.
    Weak,
    /// The same as another login's.
    Reused,
    /// Unchanged for over a year.
    Old,
}

/// One person's settings.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// The Password Health findings this person ignores, by login: a login's PIN that can
    /// only be six digits is weak by necessity. A finding not listed for a login shows.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub health_ignored: BTreeMap<ItemId, BTreeSet<HealthProblem>>,
    /// Settings a newer app keeps, kept as they are when this one saves.
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

impl Settings {
    /// Seals these settings for `me`, as `version`, with `account`'s personal key.
    pub fn seal(&self, account: &AccountKeys, me: UserId, version: u64) -> Result<Sealed, Error> {
        let plaintext = Zeroizing::new(serde_json::to_vec(self).map_err(|_| Error::Decrypt)?);
        Ok(seal_part(
            &account.personal_cipher(),
            &settings_aad(me, version),
            &plaintext,
        ))
    }

    /// Opens `me`'s settings of `version`, sealed with `account`'s personal key.
    pub fn open(
        sealed: &Sealed,
        account: &AccountKeys,
        me: UserId,
        version: u64,
    ) -> Result<Settings, Error> {
        let plaintext = Zeroizing::new(open_part(
            &account.personal_cipher(),
            &settings_aad(me, version),
            sealed,
        )?);
        serde_json::from_slice(&plaintext).map_err(|_| Error::Decrypt)
    }
}

fn settings_aad(me: UserId, version: u64) -> Vec<u8> {
    transcript(
        SETTINGS_DOMAIN,
        &[&me.0.to_be_bytes(), &version.to_be_bytes()],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::AccountSecret;

    fn account() -> AccountKeys {
        AccountKeys::derive(&AccountSecret::generate())
    }

    #[test]
    fn settings_open_only_for_whom_and_which_version_they_were_sealed() {
        let keys = account();
        let mut settings = Settings::default();
        let item = ItemId::random();
        settings
            .health_ignored
            .insert(item, [HealthProblem::Weak].into_iter().collect());
        let sealed = settings.seal(&keys, UserId(7), 3).unwrap();
        assert_eq!(
            Settings::open(&sealed, &keys, UserId(7), 3).unwrap(),
            settings
        );
        // Not as another person's, another version, or with another account's key.
        assert!(Settings::open(&sealed, &keys, UserId(8), 3).is_err());
        assert!(Settings::open(&sealed, &keys, UserId(7), 2).is_err());
        assert!(Settings::open(&sealed, &account(), UserId(7), 3).is_err());
    }

    #[test]
    fn settings_keep_what_a_newer_app_added() {
        let json = r#"{"health_ignored":{},"theme":"dark"}"#;
        let settings: Settings = serde_json::from_str(json).unwrap();
        assert_eq!(
            settings.other.get("theme").and_then(|v| v.as_str()),
            Some("dark")
        );
        let written = serde_json::to_string(&settings).unwrap();
        assert!(written.contains(r#""theme":"dark""#));
    }
}
