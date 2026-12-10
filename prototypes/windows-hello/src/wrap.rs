//! The part of the unlock design that doesn't need Windows: the unlock key derived from
//! Windows Hello's signature, the account secret sealed with it, and what's kept on disk.
//! Tested on any platform.

#![cfg_attr(not(windows), allow(dead_code))]

use anyhow::{Context, Result, anyhow};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

/// Names the unlock key, and binds the sealed secret to it.
const INFO: &[u8] = b"keystead/windows-hello-unlock/v1";

/// What's kept on disk: nothing that opens anything without Windows Hello's signature.
/// The account secret itself isn't stored, only a digest to compare after unwrapping.
#[derive(Serialize, Deserialize)]
pub struct State {
    /// The random value this install signs, in hex.
    pub challenge: String,
    /// SHA-256 of the Windows Hello key's public key, in hex: the sealed secret is bound to
    /// it, so another key's signature can't open it even if it matched.
    pub public_key_sha256: String,
    /// The public key's algorithm, as read from it ("RSA" or "EC").
    pub key_type: String,
    /// The signature's length in bytes: 256 for RSA 2048.
    pub signature_bytes: usize,
    pub nonce: String,
    pub sealed_secret: String,
    /// SHA-256 of the account secret, in hex, to check the unwrapped one.
    pub secret_sha256: String,
}

/// The key that seals the account secret, from Windows Hello's signature over this
/// install's challenge: HKDF-SHA256 with the challenge as salt.
pub fn unlock_key(signature: &[u8], challenge: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut key = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(Some(challenge), signature)
        .expand(INFO, key.as_mut())
        .expect("32 bytes is a valid HKDF-SHA256 output length");
    key
}

/// Seals the account secret with the unlock key (XChaCha20-Poly1305, a random nonce),
/// bound to the Windows Hello key it came from. Returns the nonce and the ciphertext.
pub fn seal(
    key: &[u8; 32],
    secret: &[u8; 32],
    public_key_sha256: &[u8],
) -> Result<(Vec<u8>, Vec<u8>)> {
    let mut nonce = [0u8; 24];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let sealed = XChaCha20Poly1305::new(key.into())
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: secret,
                aad: &aad(public_key_sha256),
            },
        )
        .map_err(|_| anyhow!("sealing failed"))?;
    Ok((nonce.to_vec(), sealed))
}

/// Opens what `seal` sealed, or fails if the key, the nonce, the Windows Hello key or a
/// byte of it isn't the same.
pub fn open(
    key: &[u8; 32],
    nonce: &[u8],
    sealed: &[u8],
    public_key_sha256: &[u8],
) -> Result<Zeroizing<[u8; 32]>> {
    if nonce.len() != 24 {
        return Err(anyhow!("the nonce isn't 24 bytes"));
    }
    let opened = Zeroizing::new(
        XChaCha20Poly1305::new(key.into())
            .decrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: sealed,
                    aad: &aad(public_key_sha256),
                },
            )
            .map_err(|_| anyhow!("the secret doesn't open with this signature"))?,
    );
    let mut secret = Zeroizing::new([0u8; 32]);
    secret.copy_from_slice(opened.get(..32).context("the secret isn't 32 bytes")?);
    Ok(secret)
}

fn aad(public_key_sha256: &[u8]) -> Vec<u8> {
    [INFO, public_key_sha256].concat()
}

pub fn sha256(bytes: &[u8]) -> Vec<u8> {
    Sha256::digest(bytes).to_vec()
}

/// The public key's algorithm, from its X.509 SubjectPublicKeyInfo: the object identifier
/// it names.
pub fn key_type(subject_public_key_info: &[u8]) -> &'static str {
    const RSA: &[u8] = &[
        0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01,
    ];
    const EC: &[u8] = &[0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
    let has = |oid: &[u8]| subject_public_key_info.windows(oid.len()).any(|w| w == oid);
    if has(RSA) {
        "RSA"
    } else if has(EC) {
        "EC"
    } else {
        "unknown"
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn unhex(text: &str) -> Result<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return Err(anyhow!("odd number of hex digits"));
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).context("not hex"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_signature_opens_the_secret_and_nothing_else_does() {
        let (signature, challenge) = ([7u8; 256], [1u8; 32]);
        let secret = [9u8; 32];
        let public_key = sha256(b"public key");
        let (nonce, sealed) =
            seal(&unlock_key(&signature, &challenge), &secret, &public_key).unwrap();

        let opened = open(
            &unlock_key(&signature, &challenge),
            &nonce,
            &sealed,
            &public_key,
        )
        .unwrap();
        assert_eq!(*opened, secret);

        let mut other = signature;
        other[0] ^= 1;
        assert!(
            open(
                &unlock_key(&other, &challenge),
                &nonce,
                &sealed,
                &public_key
            )
            .is_err()
        );
        assert!(
            open(
                &unlock_key(&signature, &[2u8; 32]),
                &nonce,
                &sealed,
                &public_key
            )
            .is_err()
        );
        let other_key = sha256(b"another public key");
        assert!(
            open(
                &unlock_key(&signature, &challenge),
                &nonce,
                &sealed,
                &other_key
            )
            .is_err()
        );
        let mut changed = sealed.clone();
        changed[0] ^= 1;
        assert!(
            open(
                &unlock_key(&signature, &challenge),
                &nonce,
                &changed,
                &public_key
            )
            .is_err()
        );
    }

    #[test]
    fn the_key_type_comes_from_the_public_key() {
        // The start of an RSA and of a P-256 SubjectPublicKeyInfo.
        let rsa = unhex("30820122300d06092a864886f70d0101010500").unwrap();
        let ec = unhex("3059301306072a8648ce3d020106082a8648ce3d030107").unwrap();
        assert_eq!(key_type(&rsa), "RSA");
        assert_eq!(key_type(&ec), "EC");
        assert_eq!(key_type(b"nothing"), "unknown");
    }

    #[test]
    fn hex_goes_both_ways() {
        let bytes = [0u8, 1, 0xab, 0xff];
        assert_eq!(unhex(&hex(&bytes)).unwrap(), bytes);
        assert!(unhex("abc").is_err());
    }
}
