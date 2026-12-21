//! Whether a newer Keystead is out: this repository's latest GitHub release, if it's newer
//! than the running app and has that app attached (the Mac app, or the Windows app for the
//! PC's processor). Nothing is downloaded or installed here; the app points the person at
//! the release's page.

use std::time::Duration;

use anyhow::{Context, bail};
use serde::Deserialize;

/// The latest release: GitHub leaves out drafts and pre-releases.
pub const LATEST_RELEASE: &str = "https://api.github.com/repos/elquimista/keystead/releases/latest";

/// Where release pages and their files are; links elsewhere are refused.
const RELEASES: &str = "https://github.com/elquimista/keystead/releases/";

/// Which app is asking. A release counts as an update for it once its own zip is attached,
/// as the release workflow names them, since each app's job attaches its zip separately.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum App {
    /// `Keystead-<version>-macos.zip` (0.51.0 and later; before, `Keystead-<version>.zip`).
    Mac,
    /// `Keystead-<version>-windows-x64.zip`.
    WindowsX64,
    /// `Keystead-<version>-windows-arm64.zip`, for PCs with an ARM processor.
    WindowsArm64,
}

impl App {
    /// The name of its zip on a release of `version`.
    fn zip(self, version: &str) -> String {
        match self {
            App::Mac => format!("Keystead-{version}-macos.zip"),
            App::WindowsX64 => format!("Keystead-{version}-windows-x64.zip"),
            App::WindowsArm64 => format!("Keystead-{version}-windows-arm64.zip"),
        }
    }
}

/// A release newer than the running app, with that app attached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    /// "0.14.0".
    pub version: String,
    /// The release's page: what changed, and how to install it.
    pub page: String,
    /// The app's zip.
    pub download: String,
}

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Debug, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

/// Asks GitHub for the latest release, sending only `user_agent` (which GitHub requires),
/// and returns it if it's newer than `current` and has `app`'s zip. Blocks on the network.
pub fn check(app: App, current: &str, user_agent: &str) -> anyhow::Result<Option<Update>> {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(15))
        .build();
    let response = agent
        .get(LATEST_RELEASE)
        .set("Accept", "application/vnd.github+json")
        .set("User-Agent", user_agent)
        .call();
    let release: Release = match response {
        Ok(response) => response
            .into_json()
            .context("GitHub's answer about releases wasn't readable")?,
        // No releases yet.
        Err(ureq::Error::Status(404, _)) => return Ok(None),
        Err(ureq::Error::Status(403 | 429, _)) => {
            bail!("GitHub is limiting how often it's asked; try again in an hour")
        }
        Err(ureq::Error::Status(code, _)) => bail!("GitHub answered {code}"),
        Err(ureq::Error::Transport(error)) => bail!("couldn't reach GitHub: {error}"),
    };
    newer(app, current, &release)
}

/// The release, if it's a final release newer than `current` with `app`'s zip attached,
/// and its links are this repository's.
fn newer(app: App, current: &str, release: &Release) -> anyhow::Result<Option<Update>> {
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let version = release.tag_name.trim_start_matches('v');
    let (Some(latest), Some(running)) = (numbers(version), numbers(current)) else {
        return Ok(None);
    };
    if latest <= running {
        return Ok(None);
    }
    let zip = app.zip(version);
    let Some(asset) = release.assets.iter().find(|asset| asset.name == zip) else {
        // This app isn't attached (yet): nothing to point anyone at.
        return Ok(None);
    };
    let download = format!("{RELEASES}download/");
    if !release.html_url.starts_with(RELEASES) || !asset.browser_download_url.starts_with(&download)
    {
        bail!("GitHub's answer about releases pointed somewhere unexpected");
    }
    Ok(Some(Update {
        version: version.to_owned(),
        page: release.html_url.clone(),
        download: asset.browser_download_url.clone(),
    }))
}

/// "0.13.1" as numbers to compare; None for anything else, like "0.14.0-rc.1".
fn numbers(version: &str) -> Option<Vec<u64>> {
    let parts = version
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<Vec<u64>>>()?;
    (!parts.is_empty()).then_some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, assets: &[&str]) -> Release {
        serde_json::from_value(serde_json::json!({
            "tag_name": tag,
            "html_url": format!("https://github.com/elquimista/keystead/releases/tag/{tag}"),
            "draft": false,
            "prerelease": false,
            "assets": assets.iter().map(|name| serde_json::json!({
                "name": name,
                "browser_download_url":
                    format!("https://github.com/elquimista/keystead/releases/download/{tag}/{name}"),
            })).collect::<Vec<_>>(),
        }))
        .unwrap()
    }

    #[test]
    fn a_newer_release_with_the_mac_app_is_an_update() {
        let update = newer(
            App::Mac,
            "0.13.1",
            &release(
                "v0.14.0",
                &[
                    "Keystead-0.14.0-macos.zip.sha256",
                    "Keystead-0.14.0-macos.zip",
                ],
            ),
        )
        .unwrap()
        .unwrap();
        assert_eq!(update.version, "0.14.0");
        assert_eq!(
            update.page,
            "https://github.com/elquimista/keystead/releases/tag/v0.14.0"
        );
        assert_eq!(
            update.download,
            "https://github.com/elquimista/keystead/releases/download/v0.14.0/Keystead-0.14.0-macos.zip"
        );
    }

    #[test]
    fn versions_compare_as_numbers() {
        let zip = |v: &str| format!("Keystead-{v}-macos.zip");
        assert!(
            newer(App::Mac, "0.9.0", &release("v0.10.0", &[&zip("0.10.0")]))
                .unwrap()
                .is_some()
        );
        assert!(
            newer(App::Mac, "0.13.1", &release("v0.13.10", &[&zip("0.13.10")]))
                .unwrap()
                .is_some()
        );
        assert!(
            newer(App::Mac, "0.13.1", &release("v1.0.0", &[&zip("1.0.0")]))
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn the_same_or_an_older_release_is_not() {
        assert_eq!(
            newer(
                App::Mac,
                "0.13.1",
                &release("v0.13.1", &["Keystead-0.13.1-macos.zip"])
            )
            .unwrap(),
            None
        );
        assert_eq!(
            newer(
                App::Mac,
                "0.14.0",
                &release("v0.13.1", &["Keystead-0.13.1-macos.zip"])
            )
            .unwrap(),
            None
        );
    }

    #[test]
    fn a_release_without_the_mac_app_is_not() {
        assert_eq!(
            newer(App::Mac, "0.13.1", &release("v0.14.0", &[])).unwrap(),
            None
        );
        assert_eq!(
            newer(
                App::Mac,
                "0.13.1",
                &release("v0.14.0", &["Keystead-0.13.1-macos.zip"])
            )
            .unwrap(),
            None
        );
    }

    #[test]
    fn each_app_needs_its_own_zip() {
        let both = release(
            "v0.37.0",
            &[
                "Keystead-0.37.0-macos.zip",
                "Keystead-0.37.0-windows-x64.zip",
                "Keystead-0.37.0-windows-x64.zip.sha256",
                "Keystead-0.37.0-windows-arm64.zip",
            ],
        );
        for (app, zip) in [
            (App::Mac, "Keystead-0.37.0-macos.zip"),
            (App::WindowsX64, "Keystead-0.37.0-windows-x64.zip"),
            (App::WindowsArm64, "Keystead-0.37.0-windows-arm64.zip"),
        ] {
            let update = newer(app, "0.36.0", &both).unwrap().unwrap();
            assert_eq!(
                update.download,
                format!("https://github.com/elquimista/keystead/releases/download/v0.37.0/{zip}")
            );
        }
        // Each app's job attaches its zip on its own: a release with only the Mac app
        // isn't one for Windows yet, nor one with only the x64 zip for an ARM PC.
        let mac_only = release("v0.37.0", &["Keystead-0.37.0-macos.zip"]);
        assert_eq!(newer(App::WindowsX64, "0.36.0", &mac_only).unwrap(), None);
        let x64_only = release("v0.37.0", &["Keystead-0.37.0-windows-x64.zip"]);
        assert_eq!(newer(App::WindowsArm64, "0.36.0", &x64_only).unwrap(), None);
        assert_eq!(newer(App::Mac, "0.36.0", &x64_only).unwrap(), None);
    }

    #[test]
    fn drafts_and_pre_releases_are_not() {
        let mut draft = release("v0.14.0", &["Keystead-0.14.0-macos.zip"]);
        draft.draft = true;
        assert_eq!(newer(App::Mac, "0.13.1", &draft).unwrap(), None);
        let mut pre = release("v0.14.0", &["Keystead-0.14.0-macos.zip"]);
        pre.prerelease = true;
        assert_eq!(newer(App::Mac, "0.13.1", &pre).unwrap(), None);
        assert_eq!(
            newer(
                App::Mac,
                "0.13.1",
                &release("v0.14.0-rc.1", &["Keystead-0.14.0-rc.1-macos.zip"])
            )
            .unwrap(),
            None
        );
    }

    #[test]
    fn links_elsewhere_are_refused() {
        let mut elsewhere = release("v0.14.0", &["Keystead-0.14.0-macos.zip"]);
        elsewhere.html_url = "https://example.com/keystead".into();
        assert!(newer(App::Mac, "0.13.1", &elsewhere).is_err());
        let mut download = release("v0.14.0", &["Keystead-0.14.0-macos.zip"]);
        download.assets[0].browser_download_url =
            "https://example.com/Keystead-0.14.0-macos.zip".into();
        assert!(newer(App::Mac, "0.13.1", &download).is_err());
    }

    #[test]
    fn reads_githubs_answer() {
        let answer = r#"{"tag_name":"v0.14.0","html_url":"https://github.com/elquimista/keystead/releases/tag/v0.14.0",
            "draft":false,"prerelease":false,"name":"Keystead 0.14.0","body":"Notes",
            "assets":[{"name":"Keystead-0.14.0-macos.zip","size":9804619,
            "browser_download_url":"https://github.com/elquimista/keystead/releases/download/v0.14.0/Keystead-0.14.0-macos.zip"}]}"#;
        let release: Release = serde_json::from_str(answer).unwrap();
        assert_eq!(
            newer(App::Mac, "0.13.1", &release)
                .unwrap()
                .unwrap()
                .version,
            "0.14.0"
        );
    }

    /// Asks GitHub itself: `cargo test -p keystead-client updates -- --ignored`. Needs the
    /// network, and a release newer than 0.35.0 with the Mac and Windows apps (0.13.1 was
    /// the first with the Mac app, 0.36.0 the first with Windows').
    #[test]
    #[ignore = "asks GitHub"]
    fn asks_github() {
        for app in [App::Mac, App::WindowsX64, App::WindowsArm64] {
            let update = check(app, "0.35.0", "Keystead-test").unwrap().unwrap();
            assert!(update.download.ends_with(&app.zip(&update.version)));
            assert_eq!(check(app, &update.version, "Keystead-test").unwrap(), None);
        }
    }
}
