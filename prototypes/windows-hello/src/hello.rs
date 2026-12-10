//! The Windows side: the Windows Hello key, through `KeyCredentialManager`, and the
//! commands that run the unlock design with it.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use rand::RngCore;
use windows::Security::Credentials::{
    KeyCredential, KeyCredentialCreationOption, KeyCredentialManager, KeyCredentialRetrievalResult,
    KeyCredentialStatus,
};
use windows::Security::Cryptography::CryptographicBuffer;
use windows::Storage::Streams::IBuffer;
use windows::core::{Array, HSTRING};
use zeroize::Zeroizing;

use crate::wrap::{self, State, hex, unhex};

/// The key's name in Windows Hello, which keeps one per name for each Windows user: the
/// prototype's own, apart from anything else's.
const NAME: &str = "Keystead prototype";

pub fn run() -> Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("info") => info(),
        Some("setup") => setup(),
        Some("unlock") => unlock(),
        Some("repeat") => repeat(),
        Some("reset") => reset(),
        _ => {
            eprintln!("usage: hello-proto info | setup | unlock | repeat | reset");
            std::process::exit(2);
        }
    }
}

fn info() -> Result<()> {
    let started = Instant::now();
    let supported = KeyCredentialManager::IsSupportedAsync()?.join()?;
    println!(
        "Windows Hello available: {} (asked in {})",
        if supported { "yes" } else { "no" },
        ms(started.elapsed())
    );
    let result = KeyCredentialManager::OpenAsync(&name())?.join()?;
    match result.Status()? {
        KeyCredentialStatus::Success => println!("This prototype's key exists: run unlock."),
        KeyCredentialStatus::NotFound => println!("This prototype has no key yet: run setup."),
        status => println!("Opening this prototype's key: {}", describe(status)),
    }
    Ok(())
}

/// Creates the key, signs a new random challenge with it, and seals a new account secret
/// with the key derived from that signature.
fn setup() -> Result<()> {
    if !KeyCredentialManager::IsSupportedAsync()?.join()? {
        bail!(
            "Windows Hello isn't set up for this Windows user: set up a PIN in Settings › \
             Accounts › Sign-in options"
        );
    }
    println!("Windows Hello will ask you twice: to create the key, then to sign with it.");
    let started = Instant::now();
    let result = KeyCredentialManager::RequestCreateAsync(
        &name(),
        KeyCredentialCreationOption::ReplaceExisting,
    )?
    .join()?;
    let credential = credential(&result, "create the key")?;
    let created = started.elapsed();
    let public_key = bytes(&credential.RetrievePublicKeyWithDefaultBlobType()?)?;
    let public_key_sha256 = wrap::sha256(&public_key);

    let mut challenge = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut challenge);
    let started = Instant::now();
    let signature = sign(&credential, &challenge)?;
    let signed = started.elapsed();

    let mut secret = Zeroizing::new([0u8; 32]);
    rand::rngs::OsRng.fill_bytes(secret.as_mut());
    let key = wrap::unlock_key(&signature, &challenge);
    let (nonce, sealed) = wrap::seal(&key, &secret, &public_key_sha256)?;
    let state = State {
        challenge: hex(&challenge),
        public_key_sha256: hex(&public_key_sha256),
        key_type: wrap::key_type(&public_key).to_owned(),
        signature_bytes: signature.len(),
        nonce: hex(&nonce),
        sealed_secret: hex(&sealed),
        secret_sha256: hex(&wrap::sha256(secret.as_ref())),
    };
    let path = save(&state)?;

    println!(
        "Created a Windows Hello key: {}, {} bytes of public key, {}-byte signatures.",
        state.key_type,
        public_key.len(),
        state.signature_bytes
    );
    println!("  creating it, with your confirmation: {}", ms(created));
    println!("  signing, with your confirmation:     {}", ms(signed));
    println!("Saved to {}. Now run unlock.", path.display());
    Ok(())
}

/// Opens the key, signs the same challenge again, and opens the account secret with the
/// key derived from the new signature: that works only if it's the same signature.
fn unlock() -> Result<()> {
    let state = load()?;
    let challenge = unhex(&state.challenge)?;

    let started = Instant::now();
    let result = KeyCredentialManager::OpenAsync(&name())?.join()?;
    let credential = credential(&result, "open the key")?;
    let opened = started.elapsed();
    let public_key = bytes(&credential.RetrievePublicKeyWithDefaultBlobType()?)?;
    if hex(&wrap::sha256(&public_key)) != state.public_key_sha256 {
        bail!(
            "Windows Hello has another key under this name than at setup, as after a PIN \
             reset: run setup again"
        );
    }

    let started = Instant::now();
    let signature = sign(&credential, &challenge)?;
    let signed = started.elapsed();

    let started = Instant::now();
    let key = wrap::unlock_key(&signature, &challenge);
    let secret = wrap::open(
        &key,
        &unhex(&state.nonce)?,
        &unhex(&state.sealed_secret)?,
        &unhex(&state.public_key_sha256)?,
    );
    let unwrapped = started.elapsed();
    match secret {
        Ok(secret) if hex(&wrap::sha256(secret.as_ref())) == state.secret_sha256 => {
            println!(
                "Unlocked: the signature was the same as at setup, and the account secret opened."
            );
        }
        Ok(_) => bail!("something opened, but not the account secret saved at setup"),
        Err(_) => bail!(
            "The signature isn't the one setup made, so the account secret doesn't open: \
             Windows Hello's signatures aren't the same every time on this PC."
        ),
    }
    println!("  opening the key:                  {}", ms(opened));
    println!("  signing, with your confirmation:  {}", ms(signed));
    println!("  deriving the key and unwrapping:  {}", ms(unwrapped));
    Ok(())
}

/// Signs the challenge twice in a row, in one run, and compares the signatures.
fn repeat() -> Result<()> {
    let state = load()?;
    let challenge = unhex(&state.challenge)?;
    let result = KeyCredentialManager::OpenAsync(&name())?.join()?;
    let credential = credential(&result, "open the key")?;
    println!("Windows Hello may ask you twice.");
    let mut times = Vec::new();
    let mut signatures = Vec::new();
    for _ in 0..2 {
        let started = Instant::now();
        signatures.push(sign(&credential, &challenge)?);
        times.push(started.elapsed());
    }
    println!(
        "Two signatures in a row are {}.",
        if signatures[0] == signatures[1] {
            "identical"
        } else {
            "different"
        }
    );
    for (round, time) in times.iter().enumerate() {
        println!(
            "  signing {}, with your confirmation: {}",
            round + 1,
            ms(*time)
        );
    }
    Ok(())
}

fn reset() -> Result<()> {
    KeyCredentialManager::DeleteAsync(&name())?.join()?;
    let path = path()?;
    if path.exists() {
        std::fs::remove_file(&path).with_context(|| format!("removing {}", path.display()))?;
    }
    println!(
        "Deleted the prototype's Windows Hello key and {}.",
        path.display()
    );
    Ok(())
}

fn name() -> HSTRING {
    HSTRING::from(NAME)
}

fn credential(result: &KeyCredentialRetrievalResult, what: &str) -> Result<KeyCredential> {
    match result.Status()? {
        KeyCredentialStatus::Success => Ok(result.Credential()?),
        status => bail!("Windows Hello couldn't {what}: {}", describe(status)),
    }
}

/// Signs `data` with the key, after Windows Hello's prompt.
fn sign(credential: &KeyCredential, data: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let buffer = CryptographicBuffer::CreateFromByteArray(data)?;
    let result = credential.RequestSignAsync(&buffer)?.join()?;
    match result.Status()? {
        KeyCredentialStatus::Success => Ok(Zeroizing::new(bytes(&result.Result()?)?)),
        status => bail!("Windows Hello didn't sign: {}", describe(status)),
    }
}

fn bytes(buffer: &IBuffer) -> Result<Vec<u8>> {
    let mut out = Array::<u8>::new();
    CryptographicBuffer::CopyToByteArray(buffer, &mut out)?;
    Ok(out.to_vec())
}

fn describe(status: KeyCredentialStatus) -> String {
    match status {
        KeyCredentialStatus::UserCanceled => "you cancelled".to_owned(),
        KeyCredentialStatus::UserPrefersPassword => "you chose a password instead".to_owned(),
        KeyCredentialStatus::NotFound => "there's no such key".to_owned(),
        KeyCredentialStatus::CredentialAlreadyExists => "the key already exists".to_owned(),
        KeyCredentialStatus::SecurityDeviceLocked => {
            "the security chip is locked after too many tries".to_owned()
        }
        other => format!("status {}", other.0),
    }
}

/// Where the prototype keeps its state: `%LOCALAPPDATA%\KeysteadPrototype`, never the
/// roaming profile, or `KEYSTEAD_PROTO_DIR`.
fn path() -> Result<PathBuf> {
    let dir = match std::env::var_os("KEYSTEAD_PROTO_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA isn't set")?)
            .join("KeysteadPrototype"),
    };
    Ok(dir.join("state.json"))
}

fn save(state: &State) -> Result<PathBuf> {
    let path = path()?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    std::fs::write(&path, serde_json::to_vec_pretty(state)?)
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(path)
}

fn load() -> Result<State> {
    let path = path()?;
    let text = std::fs::read(&path)
        .with_context(|| format!("reading {}: run setup first", path.display()))?;
    Ok(serde_json::from_slice(&text)?)
}

fn ms(duration: Duration) -> String {
    format!("{:.1} ms", duration.as_secs_f64() * 1000.0)
}
