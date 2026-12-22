//! Signs a Windows app's update feed, for the release workflow: reads the release key's
//! private half from standard input (the base64 of its 32-byte seed, as Sparkle's
//! `generate_keys -x` exports it) and prints the feed to publish as
//! `updates-windows-<processor>.json` (see `keystead_client::updates`).
//!
//! ```sh
//! echo "$UPDATE_SIGNING_KEY" | cargo run --profile app -p keystead-client --example sign_update_feed -- \
//!     windows-x64 0.52.0 Keystead-0.52.0-windows-x64-setup.exe Keystead-0.52.0-windows-x64.zip
//! echo "$UPDATE_SIGNING_KEY" | cargo run --profile app -p keystead-client --example sign_update_feed -- --check-key
//! ```
//!
//! Either refuses a key whose public half isn't `RELEASE_KEY`, the one the apps trust, so a
//! wrong secret fails the release rather than publishing feeds no app will take. `--check-key`
//! only checks it, as the macOS job does before Sparkle signs the Mac app's feed with it.
//! `--test-key` first takes any key, for trying updates with a test server.

use std::io::Read;
use std::path::Path;

use anyhow::{Context, bail};
use keystead_client::updates::{App, RELEASE_KEY, public_key, sign_feed};

fn main() -> anyhow::Result<()> {
    let mut arguments: Vec<String> = std::env::args().skip(1).collect();
    let any_key = arguments.first().is_some_and(|first| first == "--test-key");
    if any_key {
        arguments.remove(0);
    }
    let mut seed = String::new();
    std::io::stdin()
        .read_to_string(&mut seed)
        .context("couldn't read the key from standard input")?;
    let public = public_key(&seed)?;
    if !any_key && public != RELEASE_KEY {
        bail!(
            "this key's public half is {public}, not the release key the apps trust ({RELEASE_KEY}); \
             set UPDATE_SIGNING_KEY to the key `generate_keys --account keystead -x` exports"
        );
    }
    match arguments.as_slice() {
        [check] if check == "--check-key" => {
            println!(
                "{} ({public})",
                if any_key {
                    "a test key"
                } else {
                    "the release key"
                }
            );
        }
        [app, version, setup, portable] => {
            let app = App::from_name(app).with_context(|| format!("no app is named {app}"))?;
            let feed = sign_feed(app, version, Path::new(setup), Path::new(portable), &seed)?;
            println!("{feed}");
        }
        _ => bail!(
            "usage: sign_update_feed [--test-key] <windows-x64|windows-arm64> <version> <setup.exe> <portable.zip>, \
             or sign_update_feed --check-key; the key on standard input"
        ),
    }
    Ok(())
}
