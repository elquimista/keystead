//! What a device without a security chip keeps instead (0.55.0 and later): its sign-in key
//! and the account secret, sealed for a password.
//!
//! Nothing but the password stands between someone with a copy of the device's disk and the
//! account: unlike a TPM or a Secure Enclave, it can't refuse more tries. So the password is
//! a longer one ([`MIN_PASSWORD`]), and each try costs what Argon2id makes it cost. The
//! owner decides whether a team takes such devices ([`crate::api::Health::software_devices`]).
//! See docs/format.md, "Keys without a security chip".

use argon2::{Config, ThreadMode, Variant, Version};
use chacha20poly1305::aead::{Aead, AeadCore, KeyInit, OsRng, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use rand::{Rng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::encoding::{Bytes, transcript};
use crate::keys::{AccountSecret, SoftwareDeviceKey};

/// The shortest password that may protect a device's keys on its own, in characters: what
/// NIST SP 800-63B-4 asks of a password used as the only factor.
pub const MIN_PASSWORD: usize = 15;

/// A password to protect a device's keys on its own, easy to type: five words at random
/// from BIP 39's 2,048, joined with hyphens (55 bits, which Argon2id's cost makes far too
/// many to try).
pub fn suggest_password() -> Zeroizing<String> {
    let words = bip39::Language::English.word_list();
    let mut password = Zeroizing::new(String::with_capacity(48));
    for index in 0..5 {
        if index > 0 {
            password.push('-');
        }
        password.push_str(words[OsRng.gen_range(0..words.len())]);
    }
    password
}

const DOMAIN: &str = "keystead/software-keys/v1";

/// Why sealed keys didn't open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoftwareKeysError {
    WrongPassword,
    TooShort,
    Unreadable,
    /// Argon2id's memory can't be had now.
    NotEnoughMemory,
}

impl std::fmt::Display for SoftwareKeysError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WrongPassword => f.write_str("the password is incorrect"),
            Self::TooShort => write!(
                f,
                "the password is too short: at least {MIN_PASSWORD} characters"
            ),
            Self::Unreadable => {
                f.write_str("this device's keys were kept by a newer app, or their file is damaged")
            }
            Self::NotEnoughMemory => write!(
                f,
                "There isn't enough free memory: using the password takes {} MB for a moment. \
                 Close some other apps, then try again.",
                Argon2Cost::DEFAULT.memory_kib / 1024
            ),
        }
    }
}

impl std::error::Error for SoftwareKeysError {}

/// How the password was turned into a key. Only this one so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SoftwareKeysScheme {
    #[serde(rename = "argon2id-hkdf-sha256-xchacha20poly1305")]
    Argon2idHkdfSha256XChaCha20Poly1305,
}

/// What Argon2id costs, kept with what it seals so later versions can raise it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Argon2Cost {
    pub memory_kib: u32,
    pub passes: u32,
    pub lanes: u32,
}

impl Argon2Cost {
    /// 256 MiB, 3 passes, 4 lanes: four times the memory RFC 9106 recommends where memory
    /// is short, for PCs too old for a TPM 2.0 to take about a second over.
    pub const DEFAULT: Self = Self {
        memory_kib: 256 * 1024,
        passes: 3,
        lanes: 4,
    };

    /// Not less than RFC 9106's second recommended option, which an attacker who can change
    /// the file would gain nothing by lowering anyway; nor so much that opening a damaged
    /// one would exhaust the PC.
    fn acceptable(self) -> bool {
        (64 * 1024..=2 * 1024 * 1024).contains(&self.memory_kib)
            && (1..=32).contains(&self.passes)
            && (1..=16).contains(&self.lanes)
    }
}

/// One thing sealed: its nonce and ciphertext.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct SealedPart {
    nonce: Bytes,
    ciphertext: Bytes,
}

/// A device's keys, sealed for its password: what the device keeps on disk.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoftwareKeys {
    scheme: SoftwareKeysScheme,
    cost: Argon2Cost,
    /// 32 random bytes, new each time the keys are sealed.
    salt: Bytes,
    sign_in_key: SealedPart,
    /// Left out once a change of the Recovery Kit is done: the new one is the account's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account_secret: Option<SealedPart>,
    /// While a change of the Recovery Kit started on this device waits, and after it: the
    /// account's new secret, which took the other's place without the password being asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    new_account_secret: Option<SealedPart>,
}

/// A device's keys, opened.
pub struct OpenSoftwareKeys {
    pub sign_in_key: SoftwareDeviceKey,
    pub account_secret: AccountSecret,
    pub new_account_secret: Option<AccountSecret>,
}

/// Which of the sealed things: each has a key of its own, and doesn't open as another.
#[derive(Clone, Copy)]
enum Part {
    SignInKey,
    AccountSecret,
    NewAccountSecret,
}

impl Part {
    fn name(self) -> &'static [u8] {
        match self {
            Self::SignInKey => b"sign-in-key",
            Self::AccountSecret => b"account-secret",
            Self::NewAccountSecret => b"new-account-secret",
        }
    }
}

/// Whether `bytes` of memory can be had now. Windows refuses what it can't back, and the
/// Argon2 library would end the whole app then, as Rust does when memory runs out.
fn can_have_memory(bytes: usize) -> bool {
    let mut asked: Vec<u8> = Vec::new();
    let had = asked.try_reserve_exact(bytes).is_ok();
    // Kept from being optimized away, unused as it is.
    std::hint::black_box(asked.as_mut_ptr());
    had
}

/// The key Argon2id makes of a password, and what it was made with.
struct Opener<'a> {
    stretched: Zeroizing<Vec<u8>>,
    cost: Argon2Cost,
    salt: &'a [u8],
}

impl<'a> Opener<'a> {
    fn new(password: &str, cost: Argon2Cost, salt: &'a [u8]) -> Result<Self, SoftwareKeysError> {
        if !cost.acceptable() || salt.len() != 32 {
            return Err(SoftwareKeysError::Unreadable);
        }
        // With a little over, for its threads and whatever else runs meanwhile.
        if !can_have_memory((cost.memory_kib as usize + 16 * 1024) * 1024) {
            return Err(SoftwareKeysError::NotEnoughMemory);
        }
        let config = Config {
            variant: Variant::Argon2id,
            version: Version::Version13,
            mem_cost: cost.memory_kib,
            time_cost: cost.passes,
            lanes: cost.lanes,
            thread_mode: ThreadMode::Parallel,
            hash_length: 32,
            ..Config::default()
        };
        let stretched = argon2::hash_raw(password.as_bytes(), salt, &config)
            .map_err(|_| SoftwareKeysError::Unreadable)?;
        Ok(Self {
            stretched: Zeroizing::new(stretched),
            cost,
            salt,
        })
    }

    /// Everything the key was made with, and which part it's for.
    fn context(&self, part: Part) -> Vec<u8> {
        transcript(
            DOMAIN,
            &[
                part.name(),
                &self.cost.memory_kib.to_be_bytes(),
                &self.cost.passes.to_be_bytes(),
                &self.cost.lanes.to_be_bytes(),
                self.salt,
            ],
        )
    }

    fn cipher(&self, part: Part) -> XChaCha20Poly1305 {
        let mut key = Zeroizing::new([0u8; 32]);
        Hkdf::<Sha256>::new(Some(self.salt), &self.stretched)
            .expand(&self.context(part), key.as_mut_slice())
            .expect("32 bytes is a valid HKDF-SHA256 output length");
        XChaCha20Poly1305::new(Key::from_slice(key.as_slice()))
    }

    fn seal(&self, part: Part, secret: &[u8; 32], nonce: &XNonce) -> SealedPart {
        let ciphertext = self
            .cipher(part)
            .encrypt(
                nonce,
                Payload {
                    msg: secret,
                    aad: &self.context(part),
                },
            )
            .expect("32 bytes fit in one message");
        SealedPart {
            nonce: Bytes(nonce.to_vec()),
            ciphertext: Bytes(ciphertext),
        }
    }

    fn open(
        &self,
        part: Part,
        sealed: &SealedPart,
    ) -> Result<Zeroizing<[u8; 32]>, SoftwareKeysError> {
        if sealed.nonce.as_slice().len() != 24 {
            return Err(SoftwareKeysError::Unreadable);
        }
        let opened = Zeroizing::new(
            self.cipher(part)
                .decrypt(
                    XNonce::from_slice(sealed.nonce.as_slice()),
                    Payload {
                        msg: sealed.ciphertext.as_slice(),
                        aad: &self.context(part),
                    },
                )
                .map_err(|_| SoftwareKeysError::WrongPassword)?,
        );
        let bytes: [u8; 32] = opened
            .as_slice()
            .try_into()
            .map_err(|_| SoftwareKeysError::Unreadable)?;
        Ok(Zeroizing::new(bytes))
    }
}

impl SoftwareKeys {
    /// Seals a device's keys for `password`, with a new salt.
    pub fn seal(
        password: &str,
        sign_in_key: &SoftwareDeviceKey,
        account_secret: &AccountSecret,
        new_account_secret: Option<&AccountSecret>,
    ) -> Result<Self, SoftwareKeysError> {
        if password.chars().count() < MIN_PASSWORD {
            return Err(SoftwareKeysError::TooShort);
        }
        let mut salt = [0u8; 32];
        OsRng.fill_bytes(&mut salt);
        let nonces = std::array::from_fn(|_| XChaCha20Poly1305::generate_nonce(&mut OsRng));
        Self::seal_with(
            password,
            sign_in_key,
            account_secret,
            new_account_secret,
            Argon2Cost::DEFAULT,
            salt,
            &nonces,
        )
    }

    fn seal_with(
        password: &str,
        sign_in_key: &SoftwareDeviceKey,
        account_secret: &AccountSecret,
        new_account_secret: Option<&AccountSecret>,
        cost: Argon2Cost,
        salt: [u8; 32],
        nonces: &[XNonce; 3],
    ) -> Result<Self, SoftwareKeysError> {
        let opener = Opener::new(password, cost, &salt)?;
        Ok(Self {
            scheme: SoftwareKeysScheme::Argon2idHkdfSha256XChaCha20Poly1305,
            cost,
            salt: Bytes(salt.to_vec()),
            sign_in_key: opener.seal(Part::SignInKey, &sign_in_key.to_bytes(), &nonces[0]),
            account_secret: Some(opener.seal(
                Part::AccountSecret,
                account_secret.as_bytes(),
                &nonces[1],
            )),
            new_account_secret: new_account_secret
                .map(|secret| opener.seal(Part::NewAccountSecret, secret.as_bytes(), &nonces[2])),
        })
    }

    /// Opens a device's keys. Takes about a second, as every guess would.
    pub fn open(&self, password: &str) -> Result<OpenSoftwareKeys, SoftwareKeysError> {
        let opener = Opener::new(password, self.cost, self.salt.as_slice())?;
        let sign_in_key = opener.open(Part::SignInKey, &self.sign_in_key)?;
        // The password is the right one: anything else that doesn't open is damaged.
        let rest = |part, sealed| {
            opener
                .open(part, sealed)
                .map(|bytes| AccountSecret::from_bytes(*bytes))
                .map_err(|_| SoftwareKeysError::Unreadable)
        };
        let account_secret = self
            .account_secret
            .as_ref()
            .map(|sealed| rest(Part::AccountSecret, sealed))
            .transpose()?;
        let new_account_secret = self
            .new_account_secret
            .as_ref()
            .map(|sealed| rest(Part::NewAccountSecret, sealed))
            .transpose()?;
        let (account_secret, new_account_secret) = match (account_secret, new_account_secret) {
            (Some(secret), new) => (secret, new),
            (None, Some(new)) => (new, None),
            (None, None) => return Err(SoftwareKeysError::Unreadable),
        };
        Ok(OpenSoftwareKeys {
            sign_in_key: SoftwareDeviceKey::from_bytes(&sign_in_key),
            account_secret,
            new_account_secret,
        })
    }

    /// A change of the Recovery Kit started on this device is over: with `done`, the new
    /// account secret is the account's from now on, and the old one goes; otherwise the new
    /// one does. Needs no password. Nothing changes if none was waiting.
    #[must_use]
    pub fn after_kit_change(mut self, done: bool) -> Self {
        if self.account_secret.is_some() && self.new_account_secret.is_some() {
            if done {
                self.account_secret = None;
            } else {
                self.new_account_secret = None;
            }
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWORD: &str = "otter-lantern-gravel-seventy";

    /// Quicker than the real cost, and the least that opens.
    const LEAST: Argon2Cost = Argon2Cost {
        memory_kib: 64 * 1024,
        passes: 1,
        lanes: 4,
    };

    fn sealed(new: Option<[u8; 32]>) -> SoftwareKeys {
        SoftwareKeys::seal_with(
            PASSWORD,
            &SoftwareDeviceKey::from_bytes(&[1; 32]),
            &AccountSecret::from_bytes([2; 32]),
            new.map(AccountSecret::from_bytes).as_ref(),
            LEAST,
            [3; 32],
            &[[4; 24].into(), [5; 24].into(), [6; 24].into()],
        )
        .unwrap()
    }

    #[test]
    fn a_devices_keys_open_only_with_their_password() {
        let keys = sealed(Some([7; 32]));
        // As the device keeps them.
        let keys: SoftwareKeys =
            serde_json::from_str(&serde_json::to_string(&keys).unwrap()).unwrap();
        let opened = keys.open(PASSWORD).unwrap();
        assert_eq!(*opened.sign_in_key.to_bytes(), [1; 32]);
        assert_eq!(opened.account_secret.as_bytes(), &[2; 32]);
        assert_eq!(opened.new_account_secret.unwrap().as_bytes(), &[7; 32]);
        assert!(
            sealed(None)
                .open(PASSWORD)
                .unwrap()
                .new_account_secret
                .is_none()
        );
        for wrong in [
            "",
            "otter-lantern-gravel-seventz",
            "Otter-lantern-gravel-seventy",
        ] {
            assert_eq!(
                keys.open(wrong).err(),
                Some(SoftwareKeysError::WrongPassword)
            );
        }
    }

    #[test]
    fn too_little_memory_is_an_error_not_a_crash() {
        assert!(can_have_memory(1024 * 1024));
        assert!(!can_have_memory(isize::MAX as usize));
        assert_eq!(
            SoftwareKeysError::NotEnoughMemory.to_string(),
            "There isn't enough free memory: using the password takes 256 MB for a moment. \
             Close some other apps, then try again."
        );
    }

    #[test]
    fn nothing_of_the_keys_or_the_password_shows_in_what_is_kept() {
        let kept = serde_json::to_string(&sealed(Some([7; 32]))).unwrap();
        for secret in [[1u8; 32], [2; 32], [7; 32]] {
            let encoded = serde_json::to_string(&Bytes(secret.to_vec())).unwrap();
            assert!(!kept.contains(encoded.trim_matches('"')));
        }
        assert!(!kept.contains("otter"));
    }

    #[test]
    fn sealed_parts_dont_pass_for_one_another_or_with_another_cost() {
        let keys = sealed(Some([7; 32]));
        let mut swapped = keys.clone();
        std::mem::swap(&mut swapped.account_secret, &mut swapped.new_account_secret);
        assert_eq!(
            swapped.open(PASSWORD).err(),
            Some(SoftwareKeysError::Unreadable)
        );
        let mut cheaper = keys.clone();
        cheaper.cost.lanes = 1;
        assert_eq!(
            cheaper.open(PASSWORD).err(),
            Some(SoftwareKeysError::WrongPassword)
        );
        // Neither so cheap that guessing is easy, nor so costly it would exhaust the PC.
        for memory_kib in [8, 64 * 1024 - 1, u32::MAX] {
            let mut unacceptable = keys.clone();
            unacceptable.cost.memory_kib = memory_kib;
            assert_eq!(
                unacceptable.open(PASSWORD).err(),
                Some(SoftwareKeysError::Unreadable)
            );
        }
    }

    #[test]
    fn a_change_of_the_recovery_kit_ends_without_the_password() {
        let done = sealed(Some([7; 32])).after_kit_change(true);
        let opened = done.open(PASSWORD).unwrap();
        assert_eq!(opened.account_secret.as_bytes(), &[7; 32]);
        assert!(opened.new_account_secret.is_none());
        // Told twice, as after a crash in between, it stays.
        assert_eq!(done.clone().after_kit_change(true), done);
        assert_eq!(done.clone().after_kit_change(false), done);
        let cancelled = sealed(Some([7; 32])).after_kit_change(false);
        assert_eq!(cancelled, sealed(None));
    }

    #[test]
    fn sealing_takes_a_long_password_and_is_new_each_time() {
        let key = SoftwareDeviceKey::generate();
        let secret = AccountSecret::generate();
        let seal = |password: &str| SoftwareKeys::seal(password, &key, &secret, None);
        assert_eq!(
            seal("fourteen chars").err(),
            Some(SoftwareKeysError::TooShort)
        );
        let (first, second) = (seal(PASSWORD).unwrap(), seal(PASSWORD).unwrap());
        assert_eq!(first.cost, Argon2Cost::DEFAULT);
        assert_ne!(first.salt, second.salt);
        assert_ne!(first.account_secret, second.account_secret);
        let opened = first.open(PASSWORD).unwrap();
        assert_eq!(opened.account_secret.as_bytes(), secret.as_bytes());
        assert_eq!(opened.sign_in_key.public(), key.public());
    }

    #[test]
    fn suggested_passwords_are_long_enough_and_differ() {
        let suggested: Vec<_> = (0..50).map(|_| suggest_password()).collect();
        for password in &suggested {
            assert!(password.chars().count() >= MIN_PASSWORD, "{}", &**password);
            assert_eq!(password.split('-').count(), 5);
        }
        assert_ne!(suggested[0], suggested[1]);
    }

    #[test]
    fn sealed_keys_match_their_known_answer() {
        // Computed apart from this code: Argon2id by OpenSSL, the rest by a script.
        assert_eq!(
            serde_json::to_string(&sealed(Some([7; 32]))).unwrap(),
            "{\"scheme\":\"argon2id-hkdf-sha256-xchacha20poly1305\",\"cost\":{\"memory_ki\
             b\":65536,\"passes\":1,\"lanes\":4},\"salt\":\"AwMDAwMDAwMDAwMDAwMDAwMDAwMDA\
             wMDAwMDAwMDAwM\",\"sign_in_key\":{\"nonce\":\"BAQEBAQEBAQEBAQEBAQEBAQEBAQEBA\
             QE\",\"ciphertext\":\"p-vUoClhss4LvcSVqADm5m-tEVnamC36G-d801g2_ESxYPnfWWML1l\
             au9wcac0bd\"},\"account_secret\":{\"nonce\":\"BQUFBQUFBQUFBQUFBQUFBQUFBQUFBQ\
             UF\",\"ciphertext\":\"ZKCCUBFEzdHsIvZQB2e6AjOv3AyPHkkPbXDjgjpcTvuCQnkPeLDZsY\
             FSLyL378MY\"},\"new_account_secret\":{\"nonce\":\"BgYGBgYGBgYGBgYGBgYGBgYGBg\
             YGBgYG\",\"ciphertext\":\"eoS65IHc92cosKkcT0wJQXvmtgginYOqcVSj3q-HdT5uRQtM_2\
             waLmInbzZGjWN7\"}}"
        );
    }
}
