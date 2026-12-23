//! Changing logins' tiles a few at a time, as the apps do for several selected logins:
//! giving them their website's icon, each site fetched once for all its logins, or
//! putting them back to their letter. Fetching happens outside the vault (see
//! [`crate::icons`]), so the apps can fetch several sites at once and save each login as
//! its icon arrives.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use keystead_core::api::Role;
use keystead_core::ids::ItemId;

use super::{ArchivedMany, BATCH_LOGINS, EditOutcome, NewVersion, People, Vault, without_password};
use crate::icons::{main_site_of, site_of};

/// A site whose icon some logins can take, fetched once for them all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebsiteIconJob {
    /// The site, as [`site_of`] names it: its whole host, without a leading "www.".
    pub site: String,
    /// The first of those logins' websites, to fetch the icon from.
    pub url: String,
    /// The icon a login here already keeps for the site, so it needn't be fetched.
    pub saved: Option<Vec<u8>>,
    /// The logins, in the order asked for.
    pub item_ids: Vec<ItemId>,
}

/// Names a website icon by its contents: the first 8 bytes of its SHA-256, in hex. Empty
/// for none. The apps keep one picture per name, however many logins show it.
pub fn tile_image_id(image: &[u8]) -> String {
    if image.is_empty() {
        return String::new();
    }
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = <sha2::Sha256 as sha2::Digest>::digest(image);
    let mut out = [0u8; 16];
    for (i, &byte) in digest[..8].iter().enumerate() {
        out[i * 2] = HEX[usize::from(byte >> 4)];
        out[i * 2 + 1] = HEX[usize::from(byte & 0x0f)];
    }
    String::from_utf8(out.to_vec()).expect("hex digits are valid UTF-8")
}

impl Vault {
    /// Which of `item_ids` can take their website's icon, grouped by site in the order
    /// asked for: the logins you can edit, with a website, that don't keep its icon yet.
    /// Ones that aren't here any more are left out, as are the rest.
    pub fn website_icon_jobs(&self, item_ids: &[ItemId]) -> Result<Vec<WebsiteIconJob>> {
        let roles = self.profile.role_lookup();
        let _ = self.ensure_overviews();
        let mut jobs: Vec<WebsiteIconJob> = Vec::new();
        let mut by_site: HashMap<String, usize> = HashMap::new();
        for &item_id in item_ids {
            let Ok(item) = self.live_item(item_id) else {
                continue;
            };
            if roles.item_role(item) == Role::View {
                continue;
            }
            let (has_image, url) = match self.cached_overview(item) {
                Some(cached) => (!cached.tile_image_id.is_empty(), cached.url.clone()),
                None => {
                    let overview = item.open_overview(&self.item_key(item)?)?;
                    (!overview.tile_image.is_empty(), overview.url)
                }
            };
            if has_image {
                continue;
            }
            let Some(site) = site_of(&url) else {
                continue;
            };
            match by_site.get(&site) {
                Some(&index) => jobs[index].item_ids.push(item_id),
                None => {
                    by_site.insert(site.clone(), jobs.len());
                    jobs.push(WebsiteIconJob {
                        site,
                        url,
                        saved: None,
                        item_ids: vec![item_id],
                    });
                }
            }
        }
        // Icons already kept for each site, or for the domain it was registered under
        // (example.com's for status.example.com): one pass over every login for them all.
        if !jobs.is_empty() {
            let mains: Vec<Option<String>> =
                jobs.iter().map(|job| main_site_of(&job.url)).collect();
            let wanted = jobs
                .iter()
                .map(|job| job.site.clone())
                .chain(mains.iter().flatten().cloned())
                .collect();
            let kept = self.kept_icons(&wanted);
            for (job, main) in jobs.iter_mut().zip(mains) {
                job.saved = kept
                    .get(&job.site)
                    .or_else(|| main.and_then(|main| kept.get(&main)))
                    .cloned();
            }
        }
        Ok(jobs)
    }

    /// The icon a login here keeps for each of `sites` (as [`site_of`] names them), the
    /// first found for each: one pass over every login.
    pub(super) fn kept_icons(&self, sites: &HashSet<String>) -> HashMap<String, Vec<u8>> {
        let mut kept = HashMap::new();
        if sites.is_empty() {
            return kept;
        }
        let _ = self.ensure_overviews();
        for item in self.openable_items() {
            if kept.len() == sites.len() {
                break;
            }
            if let Some(cached) = self.cached_overview(item) {
                if cached.tile_image_id.is_empty() {
                    continue;
                }
                let Some(site) = site_of(&cached.url).filter(|site| sites.contains(site)) else {
                    continue;
                };
                if kept.contains_key(&site) {
                    continue;
                }
            }
            let Some(overview) = self
                .item_key(item)
                .ok()
                .and_then(|key| item.open_overview(&key).ok())
            else {
                continue;
            };
            if overview.tile_image.is_empty() {
                continue;
            }
            if let Some(site) = site_of(&overview.url).filter(|site| sites.contains(site)) {
                kept.entry(site).or_insert(overview.tile_image.0);
            }
        }
        kept
    }

    /// Puts a picture on a login's tile, `png` as [`crate::icons::fetch_website_icon`] or
    /// [`crate::icons::tile_png`] drew it (its website's icon or one of your own), in place
    /// of any symbol or emoji, as the apps' tile popover does; its colour stays. Saves
    /// nothing new if it already shows that picture.
    pub fn set_tile_image(&mut self, item_id: ItemId, png: &[u8]) -> Result<EditOutcome> {
        self.sync_first()?;
        let (mut overview, details) = self.open_item(item_id)?;
        if overview.tile_image.as_slice() == png && overview.tile_icon.is_empty() {
            return self.unchanged(item_id);
        }
        overview.tile_image = png.to_vec().into();
        overview.tile_icon.clear();
        self.update(item_id, &overview, &details)
    }

    /// Puts a login's tile back to its letter on the automatic colour: no colour, symbol,
    /// emoji or website icon of its own. Saves nothing new if it has none.
    pub fn reset_tile(&mut self, item_id: ItemId) -> Result<EditOutcome> {
        self.sync_first()?;
        let (mut overview, details) = self.open_item(item_id)?;
        if overview.tile_color.is_empty()
            && overview.tile_icon.is_empty()
            && overview.tile_image.is_empty()
        {
            return self.unchanged(item_id);
        }
        overview.tile_color.clear();
        overview.tile_icon.clear();
        overview.tile_image = Vec::new().into();
        self.update(item_id, &overview, &details)
    }

    /// Sets website/tile pictures on several logins at once, after one sync, in batch
    /// requests with a single profile write at the end.
    pub fn set_tile_images(&mut self, updates: &[(ItemId, Vec<u8>)]) -> Result<ArchivedMany> {
        self.check_server_takes_items()?;
        self.sync_first()?;
        let mut summary = ArchivedMany::default();
        let editable = {
            let roles = self.profile.role_lookup();
            let mut editable = Vec::with_capacity(updates.len());
            for (item_id, png) in updates {
                let current = self.live_item(*item_id)?.clone();
                if roles.item_role(&current) < Role::Edit {
                    summary.view_only += 1;
                    continue;
                }
                editable.push((current, png.as_slice()));
            }
            editable
        };
        let mut edits = Vec::new();
        for (current, png) in editable {
            let key = self.item_key(&current)?;
            let mut overview = current.open_overview(&key)?;
            if overview.tile_image.as_slice() == png && overview.tile_icon.is_empty() {
                summary.unchanged += 1;
                continue;
            }
            overview.tile_image = png.to_vec().into();
            overview.tile_icon.clear();
            let overview = self.prepare_overview(&overview)?;
            let details = without_password(
                &overview,
                self.prepare_details(current.open_details(&key)?)?,
            );
            edits.push((current, overview, details));
        }
        let step_size = (edits.len() / 20).clamp(50, BATCH_LOGINS);
        for step in edits.chunks(step_size) {
            let mut versions = Vec::with_capacity(step.len());
            for (current, overview, details) in step {
                let (item, ..) =
                    self.seal_version_with_pw(current, overview, details, People::Same, false)?;
                versions.push(NewVersion::plain(current.clone(), item));
            }
            let (saved, changed_first) = self.put_versions(versions)?;
            summary.changed += saved.len();
            summary.changed_first += changed_first.len();
        }
        self.save()?;
        Ok(summary)
    }

    /// Resets several logins' tiles to their letter on the automatic colour in batches,
    /// after one sync, with a single profile write.
    pub fn reset_tiles(&mut self, item_ids: &[ItemId]) -> Result<ArchivedMany> {
        self.change_many(item_ids, |overview| {
            if overview.tile_color.is_empty()
                && overview.tile_icon.is_empty()
                && overview.tile_image.is_empty()
            {
                return false;
            }
            overview.tile_color.clear();
            overview.tile_icon.clear();
            overview.tile_image = Vec::new().into();
            true
        })
    }

    /// The outcome of a change that had nothing to change: the version there is.
    pub(super) fn unchanged(&self, item_id: ItemId) -> Result<EditOutcome> {
        Ok(EditOutcome::Saved {
            version: self.live_item(item_id)?.version,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::tile_image_id;

    #[test]
    fn an_icon_is_named_by_its_contents() {
        assert_eq!(tile_image_id(&[]), "");
        assert_eq!(tile_image_id(b"png").len(), 16);
        assert_eq!(tile_image_id(b"png"), tile_image_id(b"png"));
        assert_ne!(tile_image_id(b"png"), tile_image_id(b"gif"));
    }
}
