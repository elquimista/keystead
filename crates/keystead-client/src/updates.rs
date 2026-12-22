//! Updates for the Windows app (0.52.0 and later): whether a newer Keystead is out, and
//! downloading it to install. The Mac app uses Sparkle, with a feed of its own signed by
//! the same key.
//!
//! Each release carries a feed for each Windows app, `updates-windows-x64.json` and
//! `updates-windows-arm64.json`: the version, its page, and each file's name, length and
//! SHA-256, signed with the release key (Ed25519, as Sparkle's EdDSA). The app reads the
//! latest release's feed, checks its signature with the key built in here, and keeps a
//! download only if its length and SHA-256 are the feed's. The signed feed names the app and
//! the version, so neither the other processor's feed nor an older release's can stand in
//! for it. Only the app's name and version are sent, as the user agent.

use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{Context, bail, ensure};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The public half of the key that signs each release's update feeds; its private half,
/// kept by the release workflow (`UPDATE_SIGNING_KEY`), signs them. The Mac app's
/// Info.plist has it too, as Sparkle's `SUPublicEDKey`.
pub const RELEASE_KEY: &str = "Yu4j/XQ9oNQspC2L3heGs9zMCGRB/cOmRQ2c2DEEQZs=";

/// Where release pages and their files are; links elsewhere are refused.
const RELEASES: &str = "https://github.com/elquimista/keystead/releases/";

/// The latest final release's files: GitHub leaves out drafts and pre-releases.
const LATEST: &str = "https://github.com/elquimista/keystead/releases/latest/download/";

/// The most a feed may be, and a file.
const MAX_FEED: u64 = 64 * 1024;
const MAX_FILE: u64 = 512 * 1024 * 1024;

/// Which app is asking: the Windows app for the PC's processor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum App {
    WindowsX64,
    WindowsArm64,
}

impl App {
    /// As feeds and file names have it: "windows-x64".
    pub fn name(self) -> &'static str {
        match self {
            App::WindowsX64 => "windows-x64",
            App::WindowsArm64 => "windows-arm64",
        }
    }

    pub fn from_name(name: &str) -> Option<App> {
        [App::WindowsX64, App::WindowsArm64]
            .into_iter()
            .find(|app| app.name() == name)
    }

    /// The name of its feed on each release.
    pub fn feed(self) -> String {
        format!("updates-{}.json", self.name())
    }

    /// The name of one of its files on a release of `version`.
    pub fn file(self, kind: Kind, version: &str) -> String {
        match kind {
            Kind::Setup => format!("Keystead-{version}-{}-setup.exe", self.name()),
            Kind::Portable => format!("Keystead-{version}-{}.zip", self.name()),
        }
    }
}

/// Which of an app's files: its installer, for a Keystead installed with it, or the zip
/// with the portable exe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Setup,
    Portable,
}

/// A newer release, from its signed feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    /// "0.52.0".
    pub version: String,
    /// The release's page: what changed.
    pub page: String,
    pub setup: UpdateFile,
    pub portable: UpdateFile,
}

impl Update {
    pub fn file(&self, kind: Kind) -> &UpdateFile {
        match kind {
            Kind::Setup => &self.setup,
            Kind::Portable => &self.portable,
        }
    }
}

/// One of a release's files, as its signed feed describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateFile {
    pub name: String,
    pub url: String,
    pub length: u64,
    pub sha256: [u8; 32],
}

/// What a feed's signature covers.
#[derive(Debug, Serialize, Deserialize)]
struct Feed {
    app: String,
    version: String,
    page: String,
    files: Vec<FeedFile>,
}

#[derive(Debug, Serialize, Deserialize)]
struct FeedFile {
    name: String,
    length: u64,
    /// Lowercase hex.
    sha256: String,
}

/// A feed as published: its JSON as text, and the signature of that text's bytes, so what's
/// checked is exactly what was signed.
#[derive(Serialize, Deserialize)]
struct SignedFeed {
    signed: String,
    /// Base64, as Sparkle's.
    signature: String,
}

/// Where feeds and files come from, and the key that signs them.
#[derive(Clone)]
struct Source {
    /// Where the latest feed is, by its name.
    feeds: String,
    /// Where a release's files are, by version and name; None for the releases'.
    files: Option<String>,
    key: VerifyingKey,
}

impl Source {
    fn releases() -> anyhow::Result<Source> {
        Ok(Source {
            feeds: LATEST.to_owned(),
            files: None,
            key: verifying_key(RELEASE_KEY)?,
        })
    }

    fn file_url(&self, version: &str, name: &str) -> String {
        match &self.files {
            Some(base) => format!("{base}{name}"),
            None => format!("{RELEASES}download/v{version}/{name}"),
        }
    }

    /// Whether a link is one this source's feeds and files may point at.
    fn allows(&self, link: &str) -> bool {
        link.starts_with(RELEASES)
            || self
                .files
                .as_deref()
                .is_some_and(|base| link.starts_with(base))
    }
}

/// A test server's feeds and key instead of the releases', in debug builds only.
static TEST_SOURCE: Mutex<Option<Source>> = Mutex::new(None);

/// Reads feeds and files from `base` (a test server's, such as `http://127.0.0.1:8000/`),
/// checked with `key` (base64), instead of the releases'. Debug builds only: a release
/// build refuses, so nothing but the release key's signature is ever trusted there.
pub fn use_test_source(base: &str, key: &str) -> anyhow::Result<()> {
    ensure!(
        cfg!(debug_assertions),
        "a test source is for debug builds only"
    );
    ensure!(
        base.ends_with('/'),
        "the test source's address must end with /"
    );
    let source = Source {
        feeds: base.to_owned(),
        files: Some(base.to_owned()),
        key: verifying_key(key)?,
    };
    *TEST_SOURCE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(source);
    Ok(())
}

fn source() -> anyhow::Result<Source> {
    let test = TEST_SOURCE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    match test {
        Some(source) => Ok(source),
        None => Source::releases(),
    }
}

fn verifying_key(base64: &str) -> anyhow::Result<VerifyingKey> {
    let bytes: [u8; 32] = BASE64
        .decode(base64)
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .context("the update key isn't an Ed25519 public key")?;
    VerifyingKey::from_bytes(&bytes).context("the update key isn't an Ed25519 public key")
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .build()
}

/// Reads the latest release's feed for `app`, sending only `user_agent`, and returns the
/// release if its feed is signed with the release key and it's newer than `current`.
/// Blocks on the network.
pub fn check(app: App, current: &str, user_agent: &str) -> anyhow::Result<Option<Update>> {
    let source = source()?;
    let url = format!("{}{}", source.feeds, app.feed());
    let text = match agent().get(&url).set("User-Agent", user_agent).call() {
        Ok(response) => {
            let mut text = String::new();
            response
                .into_reader()
                .take(MAX_FEED + 1)
                .read_to_string(&mut text)
                .context("the release's update feed wasn't readable")?;
            ensure!(
                text.len() as u64 <= MAX_FEED,
                "the release's update feed is too long"
            );
            text
        }
        // No release yet, or not this app's feed on it yet: each app's job attaches its
        // files on its own.
        Err(ureq::Error::Status(404, _)) => return Ok(None),
        Err(ureq::Error::Status(403 | 429, _)) => {
            bail!("GitHub is limiting how often it's asked; try again in an hour")
        }
        Err(ureq::Error::Status(code, _)) => bail!("GitHub answered {code}"),
        Err(ureq::Error::Transport(error)) => bail!("couldn't reach GitHub: {error}"),
    };
    let feed = verify(app, &text, &source.key)?;
    newer(app, current, feed, &source)
}

/// The feed in `text`, if it's signed with `key` and for `app`.
fn verify(app: App, text: &str, key: &VerifyingKey) -> anyhow::Result<Feed> {
    let signed: SignedFeed =
        serde_json::from_str(text).context("the release's update feed wasn't readable")?;
    let signature: [u8; 64] = BASE64
        .decode(&signed.signature)
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .context("the release's update feed has no readable signature")?;
    key.verify_strict(signed.signed.as_bytes(), &Signature::from_bytes(&signature))
        .map_err(|_| {
            anyhow::anyhow!("the release's update feed isn't signed by Keystead's release key")
        })?;
    let feed: Feed = serde_json::from_str(&signed.signed)
        .context("the release's update feed wasn't readable")?;
    ensure!(
        feed.app == app.name(),
        "the release's update feed is for {}, not this app",
        feed.app
    );
    Ok(feed)
}

/// The release the feed describes, if it's newer than `current`, with both of `app`'s files.
fn newer(app: App, current: &str, feed: Feed, source: &Source) -> anyhow::Result<Option<Update>> {
    let (Some(latest), Some(running)) = (numbers(&feed.version), numbers(current)) else {
        return Ok(None);
    };
    if latest <= running {
        return Ok(None);
    }
    ensure!(
        source.allows(&feed.page),
        "the release's update feed points somewhere unexpected"
    );
    let file = |kind: Kind| -> anyhow::Result<UpdateFile> {
        let name = app.file(kind, &feed.version);
        let listed = feed
            .files
            .iter()
            .find(|file| file.name == name)
            .with_context(|| format!("the release's update feed doesn't list {name}"))?;
        let sha256: [u8; 32] = hex_bytes(&listed.sha256)
            .context("the release's update feed has an unreadable checksum")?;
        ensure!(
            listed.length > 0 && listed.length <= MAX_FILE,
            "the release's update feed gives {name} an unlikely length"
        );
        Ok(UpdateFile {
            url: source.file_url(&feed.version, &name),
            name,
            length: listed.length,
            sha256,
        })
    };
    Ok(Some(Update {
        setup: file(Kind::Setup)?,
        portable: file(Kind::Portable)?,
        page: feed.page,
        version: feed.version,
    }))
}

/// Downloads the newest release's `kind` of file for `app` to `to`, if it's newer than
/// `current`: the feed is read and checked again first, so only a file a signed feed lists
/// is fetched. `progress` hears bytes done of the total, and stops the download by
/// returning false. Returns the version downloaded, or None if there's no newer one; the
/// file is kept only if its length and SHA-256 are the feed's. Blocks on the network.
pub fn download(
    app: App,
    current: &str,
    user_agent: &str,
    kind: Kind,
    to: &Path,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> anyhow::Result<Option<String>> {
    let Some(update) = check(app, current, user_agent)? else {
        return Ok(None);
    };
    let file = update.file(kind);
    ensure!(
        source()?.allows(&file.url),
        "the release's update feed points somewhere unexpected"
    );
    let response = match agent().get(&file.url).set("User-Agent", user_agent).call() {
        Ok(response) => response,
        Err(ureq::Error::Status(code, _)) => bail!("GitHub answered {code} for {}", file.name),
        Err(ureq::Error::Transport(error)) => bail!("couldn't reach GitHub: {error}"),
    };
    save_checked(response.into_reader(), file, to, progress)?;
    Ok(Some(update.version))
}

/// Writes what `reader` gives to `to`, keeping it only if it's `file`'s length and SHA-256.
fn save_checked(
    mut reader: impl Read,
    file: &UpdateFile,
    to: &Path,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> anyhow::Result<()> {
    let result = (|| {
        let mut out = BufWriter::new(
            File::create(to).with_context(|| format!("couldn't save {}", file.name))?,
        );
        let mut hasher = Sha256::new();
        let mut done = 0_u64;
        let mut buffer = vec![0_u8; 64 * 1024];
        loop {
            let read = reader
                .read(&mut buffer)
                .with_context(|| format!("the download of {} stopped", file.name))?;
            if read == 0 {
                break;
            }
            done += read as u64;
            ensure!(
                done <= file.length,
                "{} is longer than its release says; it wasn't kept",
                file.name
            );
            hasher.update(&buffer[..read]);
            out.write_all(&buffer[..read])
                .with_context(|| format!("couldn't save {}", file.name))?;
            ensure!(progress(done, file.length), "the download was stopped");
        }
        out.flush()
            .with_context(|| format!("couldn't save {}", file.name))?;
        ensure!(
            done == file.length,
            "the download of {} stopped before its end",
            file.name
        );
        ensure!(
            hasher.finalize().as_slice() == file.sha256,
            "{} isn't the file its release lists; it wasn't kept",
            file.name
        );
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(to);
    }
    result
}

/// The public half, base64, of the key whose private half is `seed`, as Sparkle's
/// `generate_keys -x` exports it (the base64 of its 32-byte seed): for checking a release's
/// key is the one the apps trust, `RELEASE_KEY`.
pub fn public_key(seed: &str) -> anyhow::Result<String> {
    Ok(BASE64.encode(signing_key(seed)?.verifying_key().to_bytes()))
}

fn signing_key(seed: &str) -> anyhow::Result<SigningKey> {
    let seed: [u8; 32] = BASE64
        .decode(seed.trim())
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .context(
            "the signing key isn't an Ed25519 seed, as Sparkle's generate_keys -x exports it",
        )?;
    Ok(SigningKey::from_bytes(&seed))
}

/// The signed feed for `app`'s `setup` and `portable` files of `version`, as the release
/// workflow publishes it (`updates-windows-x64.json`), signed with the release key's private
/// half: `seed`, as Sparkle's `generate_keys -x` exports it (the base64 of its 32-byte seed).
pub fn sign_feed(
    app: App,
    version: &str,
    setup: &Path,
    portable: &Path,
    seed: &str,
) -> anyhow::Result<String> {
    let key = signing_key(seed)?;
    let mut files = Vec::new();
    for (kind, path) in [(Kind::Setup, setup), (Kind::Portable, portable)] {
        let name = app.file(kind, version);
        ensure!(
            path.file_name().and_then(|name| name.to_str()) == Some(name.as_str()),
            "{} should be named {name}",
            path.display()
        );
        let mut reader = File::open(path).with_context(|| format!("couldn't read {name}"))?;
        let mut hasher = Sha256::new();
        let length = std::io::copy(&mut reader, &mut hasher)
            .with_context(|| format!("couldn't read {name}"))?;
        files.push(FeedFile {
            name,
            length,
            sha256: hex(hasher.finalize().as_slice()),
        });
    }
    let feed = Feed {
        app: app.name().to_owned(),
        version: version.to_owned(),
        page: format!("{RELEASES}tag/v{version}"),
        files,
    };
    let signed = serde_json::to_string(&feed)?;
    let signature = BASE64.encode(key.sign(signed.as_bytes()).to_bytes());
    Ok(serde_json::to_string_pretty(&SignedFeed {
        signed,
        signature,
    })?)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hex_bytes(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 {
        return None;
    }
    let mut bytes = [0_u8; 32];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some(bytes)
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

    /// A made-up key, never a release's: the seed 0, 1, …, 31.
    const TEST_SEED: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

    fn test_key() -> SigningKey {
        SigningKey::from_bytes(&std::array::from_fn(|index| index as u8))
    }

    fn test_source() -> Source {
        Source {
            feeds: LATEST.to_owned(),
            files: None,
            key: test_key().verifying_key(),
        }
    }

    /// A folder of its own, deleted with it.
    struct Folder(std::path::PathBuf);

    impl Folder {
        fn new() -> Folder {
            static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("keystead-updates-{}-{count}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Folder(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A release's two files for `app`, in a folder of their own, and its signed feed.
    fn signed(app: App, version: &str) -> (Folder, String) {
        let folder = Folder::new();
        let setup = folder.path().join(app.file(Kind::Setup, version));
        let portable = folder.path().join(app.file(Kind::Portable, version));
        std::fs::write(&setup, b"setup").unwrap();
        std::fs::write(&portable, b"portable zip").unwrap();
        let feed = sign_feed(app, version, &setup, &portable, TEST_SEED).unwrap();
        (folder, feed)
    }

    #[test]
    fn signatures_are_sparkles() {
        // What Sparkle 2.11.0's `sign_update --ed-key-file -` printed for this message with
        // the test seed: the release workflow's Mac and Windows signatures are the same kind.
        let sparkle = "ACn7+Hj2S/+SV6+I0u/KuizFgLu2lbEfMJVrwJjvUadP56dPIDFG1RNFu2iICDXN9dGYPyQM5J+h5msBoqeRDA==";
        let ours = BASE64.encode(test_key().sign(b"Keystead update feed").to_bytes());
        assert_eq!(ours, sparkle);
    }

    #[test]
    fn the_release_key_is_a_key() {
        verifying_key(RELEASE_KEY).unwrap();
        assert_eq!(
            public_key(TEST_SEED).unwrap(),
            BASE64.encode(test_key().verifying_key().to_bytes())
        );
        assert!(public_key("not a key").is_err());
    }

    #[test]
    fn a_signed_newer_feed_is_an_update() {
        let (_folder, text) = signed(App::WindowsX64, "0.52.0");
        let feed = verify(App::WindowsX64, &text, &test_source().key).unwrap();
        let update = newer(App::WindowsX64, "0.51.1", feed, &test_source())
            .unwrap()
            .unwrap();
        assert_eq!(update.version, "0.52.0");
        assert_eq!(
            update.page,
            "https://github.com/elquimista/keystead/releases/tag/v0.52.0"
        );
        assert_eq!(update.setup.name, "Keystead-0.52.0-windows-x64-setup.exe");
        assert_eq!(
            update.setup.url,
            "https://github.com/elquimista/keystead/releases/download/v0.52.0/Keystead-0.52.0-windows-x64-setup.exe"
        );
        assert_eq!(update.setup.length, 5);
        assert_eq!(
            update.setup.sha256.as_slice(),
            Sha256::digest(b"setup").as_slice()
        );
        assert_eq!(update.portable.name, "Keystead-0.52.0-windows-x64.zip");
        assert_eq!(update.portable.length, 12);
    }

    #[test]
    fn versions_compare_as_numbers() {
        for (current, latest, newer_one) in [
            ("0.51.1", "0.52.0", true),
            ("0.9.0", "0.10.0", true),
            ("0.13.1", "0.13.10", true),
            ("0.52.0", "0.52.0", false),
            ("0.53.0", "0.52.0", false),
        ] {
            let (_folder, text) = signed(App::WindowsArm64, latest);
            let feed = verify(App::WindowsArm64, &text, &test_source().key).unwrap();
            let update = newer(App::WindowsArm64, current, feed, &test_source()).unwrap();
            assert_eq!(update.is_some(), newer_one, "{current} → {latest}");
        }
    }

    #[test]
    fn only_a_feed_signed_with_the_key_for_this_app_counts() {
        let (_folder, text) = signed(App::WindowsX64, "0.52.0");
        // Another key.
        let other = SigningKey::from_bytes(&[7; 32]).verifying_key();
        assert!(verify(App::WindowsX64, &text, &other).is_err());
        // The release key, which didn't sign it.
        assert!(verify(App::WindowsX64, &text, &verifying_key(RELEASE_KEY).unwrap()).is_err());
        // The other processor's app.
        assert!(verify(App::WindowsArm64, &text, &test_source().key).is_err());
        // Changed after signing: a newer version, or another checksum.
        let mut tampered: SignedFeed = serde_json::from_str(&text).unwrap();
        tampered.signed = tampered.signed.replace("0.52.0", "0.53.0");
        let tampered = serde_json::to_string(&tampered).unwrap();
        assert!(verify(App::WindowsX64, &tampered, &test_source().key).is_err());
    }

    #[test]
    fn a_feed_must_list_both_files_and_point_at_releases() {
        let key = test_key();
        let publish = |feed: &Feed| {
            let signed = serde_json::to_string(feed).unwrap();
            let signature = BASE64.encode(key.sign(signed.as_bytes()).to_bytes());
            serde_json::to_string(&SignedFeed { signed, signature }).unwrap()
        };
        let file = |name: &str| FeedFile {
            name: name.to_owned(),
            length: 3,
            sha256: hex(&[1; 32]),
        };
        let mut feed = Feed {
            app: "windows-x64".to_owned(),
            version: "0.52.0".to_owned(),
            page: "https://github.com/elquimista/keystead/releases/tag/v0.52.0".to_owned(),
            files: vec![file("Keystead-0.52.0-windows-x64-setup.exe")],
        };
        let check = |feed: &Feed| {
            let verified = verify(App::WindowsX64, &publish(feed), &key.verifying_key())?;
            newer(App::WindowsX64, "0.51.1", verified, &test_source())
        };
        assert!(check(&feed).is_err(), "without the portable zip");
        feed.files.push(file("Keystead-0.52.0-windows-x64.zip"));
        assert!(check(&feed).unwrap().is_some());
        feed.page = "https://example.com/keystead".to_owned();
        assert!(check(&feed).is_err(), "a page elsewhere");
    }

    fn update_file(bytes: &[u8]) -> UpdateFile {
        UpdateFile {
            name: "Keystead-0.52.0-windows-x64-setup.exe".to_owned(),
            url: String::new(),
            length: bytes.len() as u64,
            sha256: Sha256::digest(bytes).into(),
        }
    }

    #[test]
    fn a_download_is_kept_only_if_it_is_the_listed_file() {
        let folder = Folder::new();
        let to = folder.path().join("setup.exe");
        let file = update_file(b"the real setup");
        let mut heard = Vec::new();
        save_checked(&b"the real setup"[..], &file, &to, &mut |done, total| {
            heard.push((done, total));
            true
        })
        .unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"the real setup");
        assert_eq!(heard.last(), Some(&(14, 14)));

        // Other bytes of the same length, fewer, more, or stopped: nothing is left.
        for bytes in [
            &b"the fake setup"[..],
            b"the real",
            b"the real setup, and more",
        ] {
            assert!(save_checked(bytes, &file, &to, &mut |_, _| true).is_err());
            assert!(!to.exists());
        }
        assert!(save_checked(&b"the real setup"[..], &file, &to, &mut |_, _| false).is_err());
        assert!(!to.exists());
    }

    /// Reads the latest release's Windows feeds for real, as the apps do, and checks they're
    /// signed with the release key and list both files: `cargo test -p keystead-client updates
    /// -- --ignored`, once a release with feeds (0.52.0 or later) is out.
    #[test]
    #[ignore]
    fn the_latest_releases_feeds_are_signed() {
        for app in [App::WindowsX64, App::WindowsArm64] {
            let update = check(app, "0.0.1", "Keystead-test")
                .unwrap()
                .unwrap_or_else(|| panic!("the latest release has no {}", app.feed()));
            assert!(update.setup.url.starts_with(RELEASES), "{update:?}");
            assert!(update.portable.url.starts_with(RELEASES), "{update:?}");
        }
    }

    #[test]
    fn a_test_source_is_for_debug_builds_only() {
        // Tests are debug builds, so it's taken here; a release build's core refuses.
        let key = BASE64.encode(test_key().verifying_key().to_bytes());
        assert_eq!(
            use_test_source("http://127.0.0.1:8000/", &key).is_ok(),
            cfg!(debug_assertions)
        );
        *TEST_SOURCE.lock().unwrap() = None;
    }
}
