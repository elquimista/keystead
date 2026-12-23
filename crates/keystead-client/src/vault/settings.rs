//! This account's personal settings, the same on each of its devices: the Password Health
//! findings it ignores. Sealed with its personal key, saved on the server (0.24.0 and later)
//! one version after another, and kept in the profile, so they work offline and with an
//! older server, which doesn't keep them: there they stay on this device until it does.

use std::collections::BTreeSet;

use anyhow::{Result, bail};
use keystead_core::api::{PersonalSettings, PutSettingsRequest};
use keystead_core::ids::ItemId;
use keystead_core::items::Sealed;
use keystead_core::settings::{HealthProblem, Settings};

use super::Vault;
use crate::http::Failure;
use crate::profile::SettingsRecord;

/// Where a change to the settings was saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSaved {
    /// On the server, for each of this account's devices.
    Everywhere,
    /// On this device; the server couldn't be reached, and the next sync saves it there.
    Later,
    /// Only on this device: the server is older than 0.24.0 and doesn't keep settings.
    /// They go to it once it's updated.
    OnlyHere,
}

/// How many times a save is tried again after another device saved first.
const SAVE_TRIES: usize = 5;

/// `mine` made from `base`, with what `theirs` changed from `base` meanwhile: for each
/// login, and each other setting, whichever changed it wins, this device if both did.
fn merge(base: &Settings, mine: &Settings, theirs: &Settings) -> Settings {
    let mut merged = theirs.clone();
    let logins: BTreeSet<ItemId> = base
        .health_ignored
        .keys()
        .chain(mine.health_ignored.keys())
        .copied()
        .collect();
    for item_id in logins {
        let before = base.health_ignored.get(&item_id);
        let now = mine.health_ignored.get(&item_id);
        if before != now {
            match now {
                Some(problems) => merged.health_ignored.insert(item_id, problems.clone()),
                None => merged.health_ignored.remove(&item_id),
            };
        }
    }
    let keys: BTreeSet<&String> = base.other.keys().chain(mine.other.keys()).collect();
    for key in keys {
        let before = base.other.get(key);
        let now = mine.other.get(key);
        if before != now {
            match now {
                Some(value) => merged.other.insert(key.clone(), value.clone()),
                None => merged.other.remove(key),
            };
        }
    }
    merged
}

impl Vault {
    /// This account's settings, with this device's changes the server doesn't have yet.
    /// Settings that don't open, sealed with a personal key this account had before a
    /// recovery, count as none.
    pub(crate) fn settings(&self) -> Settings {
        let record = &self.profile.settings;
        self.unsaved_settings(record)
            .or_else(|| self.saved_settings(record))
            .unwrap_or_default()
    }

    /// The Password Health findings this account ignores for a login.
    pub fn health_ignored(&self, item_id: ItemId) -> BTreeSet<HealthProblem> {
        self.settings()
            .health_ignored
            .remove(&item_id)
            .unwrap_or_default()
    }

    /// Ignores these Password Health findings for a login, on top of any it ignored
    /// already, whatever its password is from now on.
    pub fn ignore_health(
        &mut self,
        item_id: ItemId,
        problems: &[HealthProblem],
    ) -> Result<SettingsSaved> {
        let mut settings = self.settings();
        settings
            .health_ignored
            .entry(item_id)
            .or_default()
            .extend(problems.iter().copied());
        self.change_settings(settings)
    }

    /// Shows a login's Password Health findings again.
    pub fn stop_ignoring_health(&mut self, item_id: ItemId) -> Result<SettingsSaved> {
        let mut settings = self.settings();
        settings.health_ignored.remove(&item_id);
        self.change_settings(settings)
    }

    /// Whether this device has changes to the settings that only it has, because the
    /// server doesn't keep settings (before 0.24.0), as far as this session knows.
    pub fn settings_only_here(&self) -> bool {
        self.profile.settings.unsaved.is_some() && self.server_keeps_settings == Some(false)
    }

    fn saved_settings(&self, record: &SettingsRecord) -> Option<Settings> {
        let sealed = record.sealed.as_ref()?;
        Settings::open(sealed, &self.keys, self.profile.user_id, record.version).ok()
    }

    fn unsaved_settings(&self, record: &SettingsRecord) -> Option<Settings> {
        let sealed = record.unsaved.as_ref()?;
        Settings::open(sealed, &self.keys, self.profile.user_id, record.version + 1).ok()
    }

    /// Makes these the settings: keeps them here, then saves them on the server.
    pub(super) fn change_settings(&mut self, settings: Settings) -> Result<SettingsSaved> {
        self.with_coalesced_save(|vault| {
            let mut record = vault.profile.settings.clone();
            record.unsaved = vault.sealed_unless_saved(&record, settings)?;
            vault
                .profile
                .replace(|profile| &mut profile.settings, record);
            // Kept here whatever happens: if the server can't be reached, the next sync saves
            // them.
            Ok(vault.save_settings().unwrap_or(SettingsSaved::Later))
        })
    }

    /// `settings` sealed as the version after the record's, unless they're what the server
    /// has already.
    fn sealed_unless_saved(
        &self,
        record: &SettingsRecord,
        settings: Settings,
    ) -> Result<Option<Sealed>> {
        if record.version > 0 && self.saved_settings(record).as_ref() == Some(&settings) {
            return Ok(None);
        }
        if record.version == 0 && settings == Settings::default() {
            return Ok(None);
        }
        Ok(Some(settings.seal(
            &self.keys,
            self.profile.user_id,
            record.version + 1,
        )?))
    }

    /// Takes in the server's settings: a newer version than this device has, with this
    /// device's changes made again on top. If the server's version is older, as after it
    /// was restored from a backup, what this device has goes back to it, as changes on top
    /// of what it has. Settings sealed by this account can't be passed off as another
    /// version, or as another person's.
    pub(super) fn take_settings(&mut self, server: PersonalSettings) -> Result<()> {
        self.server_keeps_settings = Some(true);
        let record = self.profile.settings.clone();
        if server.version == record.version {
            return Ok(());
        }
        let base = self.saved_settings(&record).unwrap_or_default();
        let mine = self.unsaved_settings(&record);
        let theirs = SettingsRecord {
            version: server.version,
            sealed: server.sealed,
            unsaved: None,
        };
        let theirs_open = self.saved_settings(&theirs).unwrap_or_default();
        let settings = if server.version < record.version {
            Some(mine.unwrap_or(base))
        } else {
            mine.map(|mine| merge(&base, &mine, &theirs_open))
        };
        let mut next = theirs;
        if let Some(settings) = settings {
            next.unsaved = self.sealed_unless_saved(&next, settings)?;
        }
        self.profile.replace(|profile| &mut profile.settings, next);
        Ok(())
    }

    /// Saves this device's changes to the settings on the server, as the version after the
    /// one they're based on. If another device saved first, takes in what it saved and
    /// tries again.
    pub(super) fn save_settings(&mut self) -> Result<SettingsSaved> {
        for _ in 0..SAVE_TRIES {
            let record = self.profile.settings.clone();
            let Some(unsaved) = record.unsaved.clone() else {
                return Ok(SettingsSaved::Everywhere);
            };
            let request = PutSettingsRequest {
                base_version: record.version,
                version: record.version + 1,
                sealed: unsaved.clone(),
            };
            match self.call(|client| client.put::<_, ()>("/v1/settings", &request))? {
                Ok(()) => {
                    self.server_keeps_settings = Some(true);
                    let saved = SettingsRecord {
                        version: record.version + 1,
                        sealed: Some(unsaved),
                        unsaved: None,
                    };
                    self.profile.replace(|profile| &mut profile.settings, saved);
                    self.save()?;
                    return Ok(SettingsSaved::Everywhere);
                }
                Err(Failure::Status { code: 404, .. }) => {
                    self.server_keeps_settings = Some(false);
                    return Ok(SettingsSaved::OnlyHere);
                }
                Err(Failure::Status { code: 409, .. }) => {
                    let server: PersonalSettings =
                        self.call(|client| client.get("/v1/settings", &[]))??;
                    self.take_settings(server)?;
                    self.save()?;
                }
                Err(error) => return Err(error.into()),
            }
        }
        bail!("other devices kept saving their settings first; try again")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ignoring(entries: &[(ItemId, &[HealthProblem])]) -> Settings {
        let mut settings = Settings::default();
        for (item_id, problems) in entries {
            settings
                .health_ignored
                .insert(*item_id, problems.iter().copied().collect());
        }
        settings
    }

    #[test]
    fn a_merge_keeps_what_each_side_changed() {
        let [a, b, c] = [ItemId::random(), ItemId::random(), ItemId::random()];
        let base = ignoring(&[(a, &[HealthProblem::Weak]), (b, &[HealthProblem::Old])]);
        // This device stopped ignoring a and started on c; the other one changed b.
        let mine = ignoring(&[(b, &[HealthProblem::Old]), (c, &[HealthProblem::Reused])]);
        let theirs = ignoring(&[
            (a, &[HealthProblem::Weak]),
            (b, &[HealthProblem::Old, HealthProblem::Weak]),
        ]);
        let merged = merge(&base, &mine, &theirs);
        assert_eq!(
            merged,
            ignoring(&[
                (b, &[HealthProblem::Old, HealthProblem::Weak]),
                (c, &[HealthProblem::Reused]),
            ])
        );
    }
}
