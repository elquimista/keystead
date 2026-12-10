//! Windows Hello prototype: checks the Windows unlock design on real hardware.
//!
//! A Windows Hello key (`KeyCredentialManager`) can only sign, not decrypt. So the app
//! signs a fixed per-install challenge after Windows Hello's prompt, and derives the key
//! that wraps the account secret from that signature. That works only if the signature is
//! the same every time: Windows Hello keys are RSA with PKCS#1 v1.5 signatures, which are
//! deterministic, and this checks it, with timings.
//!
//! ```text
//! hello-proto info      Windows Hello availability
//! hello-proto setup     create the key, wrap a new account secret
//! hello-proto unlock    sign again, unwrap, compare, print timings
//! hello-proto repeat    sign the challenge twice in a row and compare
//! hello-proto reset     delete the key and the stored data
//! ```

mod wrap;

#[cfg(windows)]
mod hello;

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    hello::run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!(
        "The Windows Hello prototype runs on Windows only; see prototypes/windows-hello/README.md."
    );
    std::process::exit(1);
}
