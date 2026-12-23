//! Account, folder, item and device keys.
//!
//! A user's account keys come from one 32-byte secret, which each device keeps wrapped
//! by its own hardware key. Folder keys are wrapped for each member's account key; item
//! keys for each person an item is shared with directly. Every wrapped key names the
//! scheme that wrapped it, so each platform can use what its hardware supports.

use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};

use chacha20poly1305::aead::{Aead, AeadCore, Payload};
use chacha20poly1305::{Key, KeyInit, XChaCha20Poly1305, XNonce};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use hkdf::Hkdf;
use hpke::aead::ChaCha20Poly1305;
use hpke::kdf::HkdfSha256;
use hpke::kem::X25519HkdfSha256;
use hpke::{Deserializable, Kem as _, OpModeR, OpModeS, Serializable};
use rand::RngCore;
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::Error;
use crate::encoding::{Bytes, Key32, transcript};
use crate::ids::{DeviceId, FolderId, GroupId, ItemId, UserId};
use crate::invites::InviteKey;

type Kem = X25519HkdfSha256;
type KemPrivateKey = <Kem as hpke::Kem>::PrivateKey;
type KemPublicKey = <Kem as hpke::Kem>::PublicKey;
type EncappedKey = <Kem as hpke::Kem>::EncappedKey;

const ACCOUNT_ENCRYPTION_INFO: &[u8] = b"keystead/account/encryption/v1";
const ACCOUNT_SIGNING_INFO: &[u8] = b"keystead/account/signing/v1";
const ACCOUNT_PERSONAL_INFO: &[u8] = b"keystead/account/personal/v1";
const ACCOUNT_INVITES_INFO: &[u8] = b"keystead/account/invites/v1";
const FOLDER_KEY_INFO: &[u8] = b"keystead/folder-key/v1";
const ITEM_KEY_INFO: &[u8] = b"keystead/item-key/v1";
const GROUP_SECRET_INFO: &[u8] = b"keystead/group-secret/v1";
const GROUP_ENCRYPTION_INFO: &[u8] = b"keystead/group/encryption/v1";
const GROUP_CHAIN_INFO: &[u8] = b"keystead/group/chain/v1";
const DEVICE_TRANSFER_INFO: &[u8] = b"keystead/device-transfer/v1";
const PERSONAL_KEY_INFO: &[u8] = b"keystead/personal-key/v1";
/// Names a signature `CheckedSignatures` remembers; never signed or sent.
const CHECKED_SIGNATURE: &str = "keystead/checked-signature/v1";
const WINDOWS_HELLO_INFO: &[u8] = b"keystead/windows-hello-unlock/v1";
const WINDOWS_PASSWORD_INFO: &[u8] = b"keystead/windows-password-unlock/v1";
const ACCOUNT_SECRET_DOMAIN: &str = "keystead/account-secret/v1";

/// The 32 random bytes every account key comes from. Devices store it wrapped by their
/// hardware key; it never reaches the server unwrapped.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct AccountSecret([u8; 32]);

impl AccountSecret {
    pub fn generate() -> Self {
        let mut bytes = [0u8; 32];
        OsRng.fill_bytes(&mut bytes);
        Self(bytes)
    }

    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The raw secret, for wrapping it to a device key.
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// The secret as a recovery kit's 24 words: the BIP 39 English encoding of its 32
    /// bytes, where the last word also carries a checksum.
    pub fn recovery_words(&self) -> Zeroizing<String> {
        let mnemonic =
            bip39::Mnemonic::from_entropy(&self.0).expect("32 bytes is valid BIP 39 entropy");
        Zeroizing::new(mnemonic.to_string())
    }

    /// Reads a recovery kit's words back: exactly the 24 words, in order, separated by
    /// spaces or line breaks, as BIP 39 wallets take them. Capitals read as lowercase;
    /// anything else, such as numbers or punctuation, is refused rather than guessed at.
    pub fn from_recovery_words(text: &str) -> Result<Self, Error> {
        let words: Zeroizing<Vec<String>> =
            Zeroizing::new(text.split_whitespace().map(str::to_lowercase).collect());
        if let Some(index) = words
            .iter()
            .position(|word| !word.chars().all(|c| c.is_ascii_alphabetic()))
        {
            return Err(Error::RecoveryWords(format!(
                "word {} has something other than letters; enter only the 24 words, in order, \
                 with no numbers or punctuation",
                index + 1
            )));
        }
        if words.len() != 24 {
            return Err(Error::RecoveryWords(format!(
                "a recovery kit has 24 words, not {}",
                words.len()
            )));
        }
        Self::from_ordered_words(&words).map_err(recovery_error)
    }

    fn from_ordered_words(words: &[String]) -> Result<Self, bip39::Error> {
        let mnemonic = bip39::Mnemonic::parse_in_normalized(
            bip39::Language::English,
            &Zeroizing::new(words.join(" ")),
        )?;
        let entropy = Zeroizing::new(mnemonic.to_entropy());
        let bytes: [u8; 32] = entropy
            .as_slice()
            .try_into()
            .map_err(|_| bip39::Error::BadWordCount(words.len()))?;
        Ok(Self(bytes))
    }
}

fn recovery_error(error: bip39::Error) -> Error {
    Error::RecoveryWords(match error {
        bip39::Error::UnknownWord(index) => {
            format!("word {} isn't on the recovery kit word list", index + 1)
        }
        bip39::Error::InvalidChecksum => {
            "the words don't check out; one is probably mistyped or out of order".to_owned()
        }
        other => format!("those aren't recovery kit words ({other})"),
    })
}

/// A user's private keys: one for opening wrapped keys, one for signing, a symmetric
/// personal key for items outside folders, and a seed for the owner's invite keys.
pub struct AccountKeys {
    encryption: KemPrivateKey,
    encryption_public: KemPublicKey,
    signing: SigningKey,
    personal: Zeroizing<[u8; 32]>,
    invites: Zeroizing<[u8; 32]>,
}

impl AccountKeys {
    /// Derives every key from the secret with HKDF-SHA256, using a different `info` for
    /// each, so the same secret always gives the same keys.
    pub fn derive(secret: &AccountSecret) -> Self {
        let hkdf = Hkdf::<Sha256>::new(None, &secret.0);
        let expand = |info: &[u8]| {
            let mut out = Zeroizing::new([0u8; 32]);
            hkdf.expand(info, &mut *out)
                .expect("32 bytes is a valid HKDF output length");
            out
        };
        let encryption_seed = expand(ACCOUNT_ENCRYPTION_INFO);
        let signing_seed = expand(ACCOUNT_SIGNING_INFO);

        let (encryption, encryption_public) = Kem::derive_keypair(&*encryption_seed);
        Self {
            encryption,
            encryption_public,
            signing: SigningKey::from_bytes(&signing_seed),
            personal: expand(ACCOUNT_PERSONAL_INFO),
            invites: expand(ACCOUNT_INVITES_INFO),
        }
    }

    /// The key for an invite this account makes, as the team's owner, for `name`, from
    /// the invite's random `nonce`. The owner's app makes it again from the same two to
    /// check whoever joined with it, so it keeps nothing; nobody without the account's
    /// secret can make it.
    pub fn invite_key(&self, nonce: &[u8], name: &str) -> InviteKey {
        InviteKey::derive(&self.invites, nonce, name)
    }

    /// The personal key on its own, to tell which of this account's items are sealed with
    /// it and which with an earlier one.
    pub fn personal_key(&self) -> PersonalKey {
        PersonalKey(self.personal.clone())
    }

    /// The personal key's cipher. Only this account can make it, so what it seals opens
    /// for this account alone.
    pub(crate) fn personal_cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new(Key::from_slice(&*self.personal))
    }

    pub fn public(&self) -> AccountPublicKeys {
        let mut encryption = [0u8; 32];
        encryption.copy_from_slice(&self.encryption_public.to_bytes());
        AccountPublicKeys {
            encryption: Key32(encryption),
            signing: Key32(self.signing.verifying_key().to_bytes()),
        }
    }

    pub fn sign(&self, message: &[u8]) -> Bytes {
        Bytes(self.signing.sign(message).to_bytes().to_vec())
    }

    pub fn unwrap_folder_key(
        &self,
        wrapped: &WrappedKey,
        folder_id: FolderId,
    ) -> Result<FolderKey, Error> {
        self.unwrap(wrapped, FOLDER_KEY_INFO, folder_id.as_bytes())
            .map(FolderKey)
    }

    /// Opens an item key that was shared with this account directly.
    pub fn unwrap_item_key(&self, wrapped: &WrappedKey, item_id: ItemId) -> Result<ItemKey, Error> {
        self.unwrap(wrapped, ITEM_KEY_INFO, item_id.as_bytes())
            .map(ItemKey)
    }

    /// Opens a group's secret, wrapped for this account as one of its members.
    pub fn unwrap_group_secret(
        &self,
        wrapped: &WrappedKey,
        group: GroupId,
        generation: u32,
    ) -> Result<GroupSecret, Error> {
        self.unwrap(
            wrapped,
            GROUP_SECRET_INFO,
            &group_secret_aad(group, generation),
        )
        .map(GroupSecret)
    }

    /// This account's personal key, wrapped for someone else: the team owner, when the
    /// account opts in to escrow, so its own items can come back after a recovery.
    pub fn wrap_personal_key_for(
        &self,
        recipient: &AccountPublicKeys,
        me: UserId,
    ) -> Result<WrappedKey, Error> {
        recipient.wrap(&self.personal, PERSONAL_KEY_INFO, &personal_key_aad(me))
    }

    /// Opens a personal key wrapped for this account: `user`'s in escrow, for the owner,
    /// or this account's earlier one after a recovery.
    pub fn unwrap_personal_key(
        &self,
        wrapped: &WrappedKey,
        user: UserId,
    ) -> Result<PersonalKey, Error> {
        self.unwrap(wrapped, PERSONAL_KEY_INFO, &personal_key_aad(user))
            .map(|bytes| PersonalKey(Zeroizing::new(bytes)))
    }

    fn unwrap(&self, wrapped: &WrappedKey, info: &[u8], aad: &[u8]) -> Result<[u8; 32], Error> {
        hpke_unwrap(&self.encryption, wrapped, info, aad)
    }
}

fn hpke_unwrap(
    private: &KemPrivateKey,
    wrapped: &WrappedKey,
    info: &[u8],
    aad: &[u8],
) -> Result<[u8; 32], Error> {
    let plaintext = hpke_open(private, wrapped, info, aad)?;
    plaintext.as_slice().try_into().map_err(|_| Error::Decrypt)
}

/// Opens what [`hpke_seal`] sealed, of any length.
fn hpke_open(
    private: &KemPrivateKey,
    wrapped: &WrappedKey,
    info: &[u8],
    aad: &[u8],
) -> Result<Zeroizing<Vec<u8>>, Error> {
    if wrapped.scheme != WrapScheme::HpkeX25519Sha256ChaCha20Poly1305 {
        return Err(Error::UnsupportedScheme(wrapped.scheme));
    }
    let encapped =
        EncappedKey::from_bytes(wrapped.encapsulated_key.as_slice()).map_err(|_| Error::Decrypt)?;
    Ok(Zeroizing::new(
        hpke::single_shot_open::<ChaCha20Poly1305, HkdfSha256, Kem>(
            &OpModeR::Base,
            private,
            &encapped,
            info,
            wrapped.ciphertext.as_slice(),
            aad,
        )
        .map_err(|_| Error::Decrypt)?,
    ))
}

fn hpke_wrap(
    recipient: &Key32,
    key: &[u8; 32],
    info: &[u8],
    aad: &[u8],
) -> Result<WrappedKey, Error> {
    hpke_seal(recipient, key, info, aad)
}

/// Seals bytes of any length for an X25519 public key, with HPKE, as keys are wrapped.
pub(crate) fn hpke_seal(
    recipient: &Key32,
    plaintext: &[u8],
    info: &[u8],
    aad: &[u8],
) -> Result<WrappedKey, Error> {
    let recipient = KemPublicKey::from_bytes(&recipient.0).map_err(|_| Error::InvalidKey)?;
    // A fresh key to encapsulate, from the operating system's random source.
    let (encapped, ciphertext) = hpke::single_shot_seal::<ChaCha20Poly1305, HkdfSha256, Kem>(
        &OpModeS::Base,
        &recipient,
        info,
        plaintext,
        aad,
    )
    .map_err(|_| Error::InvalidKey)?;
    Ok(WrappedKey {
        scheme: WrapScheme::HpkeX25519Sha256ChaCha20Poly1305,
        encapsulated_key: Bytes(encapped.to_bytes().to_vec()),
        ciphertext: Bytes(ciphertext),
    })
}

/// Binds a wrapped personal key to the account it belongs to.
fn personal_key_aad(user: UserId) -> Vec<u8> {
    transcript("keystead/personal-key/v1", &[&user.to_be_bytes()])
}

/// An account's personal key on its own: in escrow with the team owner, or an earlier
/// one brought back after a recovery, to open the account's own items sealed with it.
#[derive(Clone)]
pub struct PersonalKey(Zeroizing<[u8; 32]>);

impl PersonalKey {
    pub(crate) fn cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new(Key::from_slice(&*self.0))
    }
}

fn group_secret_aad(group: GroupId, generation: u32) -> Vec<u8> {
    transcript(
        "keystead/group-secret/v1",
        &[group.as_bytes(), &generation.to_be_bytes()],
    )
}

/// The 32 random bytes a group's keys come from. Each member holds it, wrapped for their
/// account key; it changes when someone leaves the group.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct GroupSecret([u8; 32]);

impl GroupSecret {
    pub fn generate() -> Self {
        let mut bytes = [0u8; 32];
        OsRng.fill_bytes(&mut bytes);
        Self(bytes)
    }

    pub(crate) fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub(crate) fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }
}

/// A group's keys, derived from its secret with HKDF-SHA256 like an account's: an X25519
/// key that folder and item keys shared with the group are wrapped to, and a symmetric key
/// that seals the group's previous secret into its chain.
pub struct GroupKeys {
    encryption: KemPrivateKey,
    public: Key32,
    chain: Zeroizing<[u8; 32]>,
}

impl GroupKeys {
    pub fn derive(secret: &GroupSecret) -> Self {
        let hkdf = Hkdf::<Sha256>::new(None, &secret.0);
        let expand = |info: &[u8]| {
            let mut out = Zeroizing::new([0u8; 32]);
            hkdf.expand(info, &mut *out)
                .expect("32 bytes is a valid HKDF output length");
            out
        };
        let (encryption, public) = Kem::derive_keypair(&*expand(GROUP_ENCRYPTION_INFO));
        let mut key = [0u8; 32];
        key.copy_from_slice(&public.to_bytes());
        Self {
            encryption,
            public: Key32(key),
            chain: expand(GROUP_CHAIN_INFO),
        }
    }

    /// The public key folder and item keys are wrapped to; the owner signs it into the
    /// group's entry.
    pub fn public(&self) -> Key32 {
        self.public
    }

    pub fn unwrap_folder_key(
        &self,
        wrapped: &WrappedKey,
        folder: FolderId,
    ) -> Result<FolderKey, Error> {
        hpke_unwrap(
            &self.encryption,
            wrapped,
            FOLDER_KEY_INFO,
            folder.as_bytes(),
        )
        .map(FolderKey)
    }

    pub fn unwrap_item_key(&self, wrapped: &WrappedKey, item: ItemId) -> Result<ItemKey, Error> {
        hpke_unwrap(&self.encryption, wrapped, ITEM_KEY_INFO, item.as_bytes()).map(ItemKey)
    }

    pub(crate) fn chain_cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new(Key::from_slice(&*self.chain))
    }
}

impl Key32 {
    /// Wraps a folder key for the group whose public key this is.
    pub fn wrap_folder_key(&self, key: &FolderKey, folder: FolderId) -> Result<WrappedKey, Error> {
        hpke_wrap(self, &key.0, FOLDER_KEY_INFO, folder.as_bytes())
    }

    /// Wraps an item key for the group whose public key this is.
    pub fn wrap_item_key(&self, key: &ItemKey, item: ItemId) -> Result<WrappedKey, Error> {
        hpke_wrap(self, &key.0, ITEM_KEY_INFO, item.as_bytes())
    }
}

/// Account signatures a device has already found good, so checking the same one again,
/// as a device does with signed entries at each sync, costs a SHA-256 hash rather than an
/// Ed25519 verification. Each is remembered by a digest of the key, the message and the
/// signature together, so it vouches for that signature alone; bad ones aren't remembered.
/// In memory only, in two generations of [`CheckedSignatures::MAX`] each, rotating the
/// older generation out when the current one fills so vaults larger than one generation do
/// not thrash from cold.
#[derive(Debug, Default)]
pub struct CheckedSignatures(Mutex<CheckedSet>);

#[derive(Debug, Default)]
struct CheckedSet {
    current: HashSet<[u8; 32]>,
    older: HashSet<[u8; 32]>,
}

impl CheckedSignatures {
    /// Entries per generation (two generations kept: about 8 MB at most).
    pub const MAX: usize = 100_000;

    fn contains(&self, id: &[u8; 32]) -> bool {
        let checked = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        checked.current.contains(id) || checked.older.contains(id)
    }

    fn insert(&self, id: [u8; 32]) {
        let mut checked = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if checked.current.contains(&id) || checked.older.contains(&id) {
            return;
        }
        if checked.current.len() >= Self::MAX {
            let mut recycled = std::mem::take(&mut checked.older);
            recycled.clear();
            checked.older = std::mem::replace(&mut checked.current, recycled);
        }
        checked.current.insert(id);
    }

    /// How many unique signatures it currently remembers across both generations.
    pub fn len(&self) -> usize {
        let checked = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        checked.current.len() + checked.older.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A user's public keys, as published in the directory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountPublicKeys {
    /// X25519 public key that folder keys are wrapped to.
    pub encryption: Key32,
    /// Ed25519 public key that checks the user's signatures.
    pub signing: Key32,
}

impl AccountPublicKeys {
    pub fn wrap_folder_key(
        &self,
        key: &FolderKey,
        folder_id: FolderId,
    ) -> Result<WrappedKey, Error> {
        self.wrap(&key.0, FOLDER_KEY_INFO, folder_id.as_bytes())
    }

    /// Wraps an item key for this account, to share the item with it directly.
    pub fn wrap_item_key(&self, key: &ItemKey, item_id: ItemId) -> Result<WrappedKey, Error> {
        self.wrap(&key.0, ITEM_KEY_INFO, item_id.as_bytes())
    }

    /// Wraps a group's secret for this account, as one of its members.
    pub fn wrap_group_secret(
        &self,
        secret: &GroupSecret,
        group: GroupId,
        generation: u32,
    ) -> Result<WrappedKey, Error> {
        self.wrap(
            &secret.0,
            GROUP_SECRET_INFO,
            &group_secret_aad(group, generation),
        )
    }

    /// Wraps `user`'s personal key for this account: the owner hands an escrowed one to
    /// the account's new keys after a recovery.
    pub fn wrap_personal_key(&self, key: &PersonalKey, user: UserId) -> Result<WrappedKey, Error> {
        self.wrap(&key.0, PERSONAL_KEY_INFO, &personal_key_aad(user))
    }

    fn wrap(&self, key: &[u8; 32], info: &[u8], aad: &[u8]) -> Result<WrappedKey, Error> {
        hpke_wrap(&self.encryption, key, info, aad)
    }

    pub fn verify(&self, message: &[u8], signature: &[u8]) -> Result<(), Error> {
        let key = VerifyingKey::from_bytes(&self.signing.0).map_err(|_| Error::InvalidKey)?;
        let signature = Signature::from_slice(signature).map_err(|_| Error::BadSignature)?;
        key.verify_strict(message, &signature)
            .map_err(|_| Error::BadSignature)
    }

    /// Whether `checked` already remembers this signature as good for these keys.
    pub(crate) fn is_checked(
        &self,
        message: &[u8],
        signature: &[u8],
        checked: &CheckedSignatures,
    ) -> bool {
        checked.contains(&checked_signature_id(&self.signing.0, message, signature))
    }

    /// [`verify`](Self::verify), skipping the check for a signature `checked` already
    /// found good, and remembering this one if it is.
    pub fn verify_checked(
        &self,
        message: &[u8],
        signature: &[u8],
        checked: &CheckedSignatures,
    ) -> Result<(), Error> {
        let id = checked_signature_id(&self.signing.0, message, signature);
        if checked.contains(&id) {
            return Ok(());
        }
        self.verify(message, signature)?;
        checked.insert(id);
        Ok(())
    }

    /// The code people compare to confirm they hold the right keys: the first 16 bytes
    /// (128 bits) of a SHA-256 hash of both keys, as eight groups of four hex digits.
    /// Keystead before 0.20.0 showed the first five groups (80 bits); see
    /// [`fingerprint_matches`](Self::fingerprint_matches).
    pub fn fingerprint(&self) -> String {
        let digest = Sha256::new()
            .chain_update(b"keystead/fingerprint/v1")
            .chain_update(self.encryption.0)
            .chain_update(self.signing.0)
            .finalize();
        hex_groups(&digest[..16])
    }

    /// Whether a fingerprint someone gives (typed in, read out, or on an invite line or a
    /// Recovery Kit) is these keys'; spacing, dashes and case don't matter. Its first five
    /// groups alone, as Keystead before 0.20.0 showed and printed fingerprints, still
    /// match, as strong as they ever were; one given in full must match in full.
    pub fn fingerprint_matches(&self, given: &str) -> bool {
        let given = normalize_fingerprint(given);
        let full = self.fingerprint();
        given == full || given == full[..EARLIER_FINGERPRINT_LEN]
    }
}

/// The first 80 bits of a digest as five groups of four hex digits: "1a2b-3c4d-…".
/// How long a fingerprint was before 0.20.0: five groups of four, with their dashes.
const EARLIER_FINGERPRINT_LEN: usize = 24;

fn checked_signature_id(signing: &[u8; 32], message: &[u8], signature: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for part in [
        CHECKED_SIGNATURE.as_bytes(),
        signing.as_slice(),
        message,
        signature,
    ] {
        hasher.update((part.len() as u32).to_be_bytes());
        hasher.update(part);
    }
    hasher.finalize().into()
}

/// A fingerprint as typed or read out, in the form `fingerprint` gives, whatever spacing,
/// dashes or case were used: "AB12 cd34ef56 7890-abcd" becomes "ab12-cd34-ef56-7890-abcd".
/// Anything else typed stays in, so it can't match by accident.
pub fn normalize_fingerprint(text: &str) -> String {
    let characters: Vec<char> = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    characters
        .chunks(4)
        .map(|group| group.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("-")
}

fn hex_groups(digest: &[u8]) -> String {
    digest
        .chunks(2)
        .map(|pair| format!("{:02x}{:02x}", pair[0], pair[1]))
        .collect::<Vec<_>>()
        .join("-")
}

/// A one-time key a new device makes to receive its account's secret from a device the
/// account already has. It never leaves the new device, and is dropped once used.
pub struct TransferKey {
    private: KemPrivateKey,
    public: Key32,
}

impl TransferKey {
    pub fn generate() -> Self {
        let mut seed = Zeroizing::new([0u8; 32]);
        OsRng.fill_bytes(&mut *seed);
        let (private, public) = Kem::derive_keypair(&*seed);
        let mut key = [0u8; 32];
        key.copy_from_slice(&public.to_bytes());
        Self {
            private,
            public: Key32(key),
        }
    }

    pub fn public(&self) -> Key32 {
        self.public
    }

    /// Opens what [`AccountSecret::seal_for_new_device`] sealed for this key in transfer
    /// `transfer` (its token).
    pub fn open_account_secret(
        &self,
        wrapped: &WrappedKey,
        transfer: &str,
    ) -> Result<AccountSecret, Error> {
        hpke_unwrap(
            &self.private,
            wrapped,
            DEVICE_TRANSFER_INFO,
            &transfer_aad(transfer, &self.public),
        )
        .map(AccountSecret)
    }

    /// Opens bytes of any length sealed for this key ([`hpke_seal`]).
    pub(crate) fn open(
        &self,
        sealed: &WrappedKey,
        info: &[u8],
        aad: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, Error> {
        hpke_open(&self.private, sealed, info, aad)
    }
}

impl AccountSecret {
    /// Seals this secret for a new device's [`TransferKey`], with HPKE, bound to transfer
    /// `transfer` (its token). Check [`transfer_code`] with the person first: the server
    /// passes the key along, and could pass its own.
    pub fn seal_for_new_device(
        &self,
        recipient: &Key32,
        transfer: &str,
    ) -> Result<WrappedKey, Error> {
        hpke_wrap(
            recipient,
            &self.0,
            DEVICE_TRANSFER_INFO,
            &transfer_aad(transfer, recipient),
        )
    }
}

/// The code both devices show while adding a device: 80 bits of the transfer and the new
/// device's transfer key, so a key the server swapped in shows a different code, and one
/// can't be found to match. Formatted like fingerprints.
pub fn transfer_code(transfer: &str, key: &Key32) -> String {
    let digest = Sha256::digest(transcript(
        "keystead/device-transfer-code/v1",
        &[transfer.as_bytes(), &key.0],
    ));
    // Five groups, which someone types: unchanged by the longer fingerprints of 0.20.0.
    hex_groups(&digest[..10])
}

fn transfer_aad(transfer: &str, key: &Key32) -> Vec<u8> {
    transcript(
        "keystead/device-transfer/v1",
        &[transfer.as_bytes(), &key.0],
    )
}

/// The symmetric key of one folder. It seals the folder's info and the keys of the items
/// in it. (Format 1 items were encrypted with it directly.)
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct FolderKey([u8; 32]);

impl FolderKey {
    pub fn generate() -> Self {
        let mut bytes = [0u8; 32];
        OsRng.fill_bytes(&mut bytes);
        Self(bytes)
    }

    /// A fingerprint of this key as `folder`'s: enough to recognise the key later, not to
    /// open anything. A device keeps it, also after leaving the folder, to tell the
    /// folder's real keys from one the server made up.
    pub fn pin(&self, folder: FolderId) -> Key32 {
        Key32(
            Sha256::digest(transcript(
                "keystead/folder-key-pin/v1",
                &[folder.as_bytes(), &self.0],
            ))
            .into(),
        )
    }

    pub(crate) fn cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new(Key::from_slice(&self.0))
    }

    /// The key a format 1 item's parts were encrypted with: the folder key itself.
    pub(crate) fn format_1_item_key(&self) -> ItemKey {
        ItemKey(self.0)
    }

    pub(crate) fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub(crate) fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }
}

/// The symmetric key that encrypts one item. It reaches people through the item's folder
/// key, its owner's personal key, or a copy wrapped for each person it's shared with.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct ItemKey([u8; 32]);

impl ItemKey {
    pub fn generate() -> Self {
        let mut bytes = [0u8; 32];
        OsRng.fill_bytes(&mut bytes);
        Self(bytes)
    }

    pub(crate) fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub(crate) fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub(crate) fn cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new(Key::from_slice(&self.0))
    }
}

/// How a key was wrapped. Stored with every wrapped key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WrapScheme {
    /// HPKE (RFC 9180) base mode with DHKEM(X25519, HKDF-SHA256), HKDF-SHA256 and
    /// ChaCha20-Poly1305. Used for folder keys wrapped to account keys.
    #[serde(rename = "hpke-x25519-sha256-chacha20poly1305")]
    HpkeX25519Sha256ChaCha20Poly1305,
    /// HPKE base mode with DHKEM(P-256, HKDF-SHA256), HKDF-SHA256 and AES-256-GCM. Used
    /// by macOS to wrap the account secret to a Secure Enclave key; handled in Swift.
    #[serde(rename = "hpke-p256-sha256-aes256gcm")]
    HpkeP256Sha256Aes256Gcm,
    /// A key from a Windows Hello signature with HKDF-SHA256, then XChaCha20-Poly1305. Used
    /// by Windows to wrap the account secret (see [`WindowsHello`]).
    #[serde(rename = "windows-hello-hkdf-sha256-xchacha20poly1305")]
    WindowsHelloHkdfSha256XChaCha20Poly1305,
    /// The same, with the signature of a TPM key a Keystead password opens. Used by Windows
    /// to wrap the account secret for that password (see [`WindowsPassword`]).
    #[serde(rename = "windows-password-hkdf-sha256-xchacha20poly1305")]
    WindowsPasswordHkdfSha256XChaCha20Poly1305,
}

impl WrapScheme {
    /// The scheme's name, as it appears in JSON.
    pub fn name(self) -> &'static str {
        match self {
            Self::HpkeX25519Sha256ChaCha20Poly1305 => "hpke-x25519-sha256-chacha20poly1305",
            Self::HpkeP256Sha256Aes256Gcm => "hpke-p256-sha256-aes256gcm",
            Self::WindowsHelloHkdfSha256XChaCha20Poly1305 => {
                "windows-hello-hkdf-sha256-xchacha20poly1305"
            }
            Self::WindowsPasswordHkdfSha256XChaCha20Poly1305 => {
                "windows-password-hkdf-sha256-xchacha20poly1305"
            }
        }
    }
}

/// What opens the account secret on Windows: the Windows Hello key's signature over a
/// random challenge kept beside the wrapped secret. Windows Hello keys are RSA with
/// PKCS#1 v1.5 signatures, the same for the same message every time, so the signature is
/// a key only Windows Hello gives, after the person's PIN, face or fingerprint. The secret
/// is wrapped with a key from it (HKDF-SHA256, salted with the challenge), in
/// XChaCha20-Poly1305 with the Windows Hello key's public key as associated data, so it
/// opens only with that key. See docs/format.md.
pub struct WindowsHello<'a> {
    /// The Windows Hello key's signature over `challenge`.
    pub signature: &'a [u8],
    /// 32 random bytes, made once and kept beside the wrapped secret.
    pub challenge: &'a [u8],
    /// The Windows Hello key's public key, as Windows gives it.
    pub public_key: &'a [u8],
}

impl WindowsHello<'_> {
    fn cipher(&self, info: &[u8]) -> Result<XChaCha20Poly1305, Error> {
        if self.challenge.len() != 32 || self.signature.is_empty() || self.public_key.is_empty() {
            return Err(Error::InvalidKey);
        }
        let mut key = Zeroizing::new([0u8; 32]);
        Hkdf::<Sha256>::new(Some(self.challenge), self.signature)
            .expand(info, key.as_mut_slice())
            .expect("32 bytes is a valid HKDF-SHA256 output length");
        Ok(XChaCha20Poly1305::new(Key::from_slice(key.as_slice())))
    }

    fn associated_data(&self) -> Vec<u8> {
        transcript(ACCOUNT_SECRET_DOMAIN, &[self.public_key])
    }
}

/// What opens the account secret on Windows for a Keystead password: the signature, over
/// the same kind of random challenge, of an RSA key in the PC's TPM that the TPM uses only
/// with that password, checking it itself and refusing more tries after too many wrong
/// ones. Its PKCS#1 v1.5 signatures are the same every time too, so the wrapping is
/// [`WindowsHello`]'s, with its own scheme name and HKDF info, and the TPM key's public key
/// as associated data. See docs/format.md.
pub type WindowsPassword<'a> = WindowsHello<'a>;

/// Which of Windows' two wrappings: its scheme and HKDF info.
#[derive(Clone, Copy)]
enum WindowsWrap {
    Hello,
    Password,
}

impl WindowsWrap {
    fn scheme(self) -> WrapScheme {
        match self {
            Self::Hello => WrapScheme::WindowsHelloHkdfSha256XChaCha20Poly1305,
            Self::Password => WrapScheme::WindowsPasswordHkdfSha256XChaCha20Poly1305,
        }
    }

    fn info(self) -> &'static [u8] {
        match self {
            Self::Hello => WINDOWS_HELLO_INFO,
            Self::Password => WINDOWS_PASSWORD_INFO,
        }
    }
}

impl AccountSecret {
    /// Wraps the secret for Windows Hello, with
    /// `windows-hello-hkdf-sha256-xchacha20poly1305` and a random nonce.
    pub fn wrap_for_windows_hello(&self, hello: &WindowsHello) -> Result<WrappedKey, Error> {
        self.wrap_for_windows(
            WindowsWrap::Hello,
            hello,
            &XChaCha20Poly1305::generate_nonce(&mut OsRng),
        )
    }

    /// Wraps the secret for a Keystead password on Windows, with
    /// `windows-password-hkdf-sha256-xchacha20poly1305` and a random nonce: `key` holds the
    /// TPM password key's signature over the challenge, and its public key.
    pub fn wrap_for_windows_password(&self, key: &WindowsPassword) -> Result<WrappedKey, Error> {
        self.wrap_for_windows(
            WindowsWrap::Password,
            key,
            &XChaCha20Poly1305::generate_nonce(&mut OsRng),
        )
    }

    #[cfg(test)]
    fn wrap_for_windows_hello_with(
        &self,
        hello: &WindowsHello,
        nonce: &XNonce,
    ) -> Result<WrappedKey, Error> {
        self.wrap_for_windows(WindowsWrap::Hello, hello, nonce)
    }

    fn wrap_for_windows(
        &self,
        wrap: WindowsWrap,
        hello: &WindowsHello,
        nonce: &XNonce,
    ) -> Result<WrappedKey, Error> {
        let aad = hello.associated_data();
        let ciphertext = hello
            .cipher(wrap.info())?
            .encrypt(
                nonce,
                Payload {
                    msg: &self.0,
                    aad: &aad,
                },
            )
            .map_err(|_| Error::Decrypt)?;
        Ok(WrappedKey {
            scheme: wrap.scheme(),
            encapsulated_key: Bytes(nonce.to_vec()),
            ciphertext: Bytes(ciphertext),
        })
    }

    /// Opens a secret wrapped by [`Self::wrap_for_windows_hello`]: only with the same
    /// Windows Hello key's signature over the same challenge.
    pub fn unwrap_for_windows_hello(
        wrapped: &WrappedKey,
        hello: &WindowsHello,
    ) -> Result<Self, Error> {
        Self::unwrap_for_windows(WindowsWrap::Hello, wrapped, hello)
    }

    /// Opens a secret wrapped by [`Self::wrap_for_windows_password`]: only with the same TPM
    /// key's signature over the same challenge, which the TPM gives only for the password.
    pub fn unwrap_for_windows_password(
        wrapped: &WrappedKey,
        key: &WindowsPassword,
    ) -> Result<Self, Error> {
        Self::unwrap_for_windows(WindowsWrap::Password, wrapped, key)
    }

    fn unwrap_for_windows(
        wrap: WindowsWrap,
        wrapped: &WrappedKey,
        hello: &WindowsHello,
    ) -> Result<Self, Error> {
        if wrapped.scheme != wrap.scheme() {
            return Err(Error::UnsupportedScheme(wrapped.scheme));
        }
        let nonce = wrapped.encapsulated_key.as_slice();
        if nonce.len() != 24 {
            return Err(Error::Decrypt);
        }
        let aad = hello.associated_data();
        let opened = Zeroizing::new(
            hello
                .cipher(wrap.info())?
                .decrypt(
                    XNonce::from_slice(nonce),
                    Payload {
                        msg: wrapped.ciphertext.as_slice(),
                        aad: &aad,
                    },
                )
                .map_err(|_| Error::Decrypt)?,
        );
        let bytes: [u8; 32] = opened.as_slice().try_into().map_err(|_| Error::Decrypt)?;
        Ok(Self(bytes))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WrappedKey {
    pub scheme: WrapScheme,
    pub encapsulated_key: Bytes,
    pub ciphertext: Bytes,
}

/// How a device signs in to the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceKeyScheme {
    /// Ed25519. Used by the CLI, which keeps a software key.
    #[serde(rename = "ed25519")]
    Ed25519,
    /// ECDSA over P-256 with SHA-256; the key is SEC1-encoded and signatures are the raw
    /// 64-byte r and s. Used by Secure Enclave keys on macOS.
    #[serde(rename = "ecdsa-p256-sha256")]
    EcdsaP256Sha256,
}

/// A device's public sign-in key, registered with the server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevicePublicKey {
    pub scheme: DeviceKeyScheme,
    pub key: Bytes,
}

impl DevicePublicKey {
    /// Whether the key is a valid one of its scheme.
    pub fn check(&self) -> Result<(), Error> {
        match self.scheme {
            DeviceKeyScheme::Ed25519 => {
                let key: [u8; 32] = self
                    .key
                    .as_slice()
                    .try_into()
                    .map_err(|_| Error::InvalidKey)?;
                VerifyingKey::from_bytes(&key).map_err(|_| Error::InvalidKey)?;
            }
            DeviceKeyScheme::EcdsaP256Sha256 => {
                p256::ecdsa::VerifyingKey::from_sec1_bytes(self.key.as_slice())
                    .map_err(|_| Error::InvalidKey)?;
            }
        }
        Ok(())
    }

    fn scheme_name(&self) -> &'static [u8] {
        match self.scheme {
            DeviceKeyScheme::Ed25519 => b"ed25519",
            DeviceKeyScheme::EcdsaP256Sha256 => b"ecdsa-p256-sha256",
        }
    }

    pub fn verify(&self, message: &[u8], signature: &[u8]) -> Result<(), Error> {
        match self.scheme {
            DeviceKeyScheme::Ed25519 => {
                let key: [u8; 32] = self
                    .key
                    .as_slice()
                    .try_into()
                    .map_err(|_| Error::InvalidKey)?;
                let key = VerifyingKey::from_bytes(&key).map_err(|_| Error::InvalidKey)?;
                let signature =
                    Signature::from_slice(signature).map_err(|_| Error::BadSignature)?;
                key.verify_strict(message, &signature)
                    .map_err(|_| Error::BadSignature)
            }
            DeviceKeyScheme::EcdsaP256Sha256 => {
                let key = p256::ecdsa::VerifyingKey::from_sec1_bytes(self.key.as_slice())
                    .map_err(|_| Error::InvalidKey)?;
                let signature = p256::ecdsa::Signature::from_slice(signature)
                    .map_err(|_| Error::BadSignature)?;
                p256::ecdsa::signature::Verifier::verify(&key, message, &signature)
                    .map_err(|_| Error::BadSignature)
            }
        }
    }
}

/// The bytes a device signs to sign in: the server's random challenge, bound to the
/// device's id.
pub fn sign_in_message(device_id: DeviceId, challenge: &[u8]) -> Vec<u8> {
    transcript("keystead/sign-in/v1", &[device_id.as_bytes(), challenge])
}

/// The bytes a new device's account signature covers when the account is recovered on
/// it: the server's random challenge, bound to the device's id and public key, so the
/// signature can't enroll any other device.
pub fn recovery_message(
    challenge: &[u8],
    device_id: DeviceId,
    device_key: &DevicePublicKey,
) -> Vec<u8> {
    let scheme: &[u8] = match device_key.scheme {
        DeviceKeyScheme::Ed25519 => b"ed25519",
        DeviceKeyScheme::EcdsaP256Sha256 => b"ecdsa-p256-sha256",
    };
    transcript(
        "keystead/recover/v1",
        &[
            challenge,
            device_id.as_bytes(),
            scheme,
            device_key.key.as_slice(),
        ],
    )
}

/// The bytes an account signs to give one of its devices a new sign-in key: the account,
/// the device and the new key, so the signature can't move any other device to any
/// other key.
pub fn device_key_message(
    user: UserId,
    device_id: DeviceId,
    device_key: &DevicePublicKey,
) -> Vec<u8> {
    transcript(
        "keystead/device-key/v1",
        &[
            &user.0.to_be_bytes(),
            device_id.as_bytes(),
            device_key.scheme_name(),
            device_key.key.as_slice(),
        ],
    )
}

/// A device key kept in software, for the CLI. The apps keep theirs in the Secure
/// Enclave or TPM instead.
pub struct SoftwareDeviceKey(SigningKey);

impl SoftwareDeviceKey {
    pub fn generate() -> Self {
        let mut seed = Zeroizing::new([0u8; 32]);
        OsRng.fill_bytes(&mut *seed);
        Self(SigningKey::from_bytes(&seed))
    }

    pub fn from_bytes(bytes: &[u8; 32]) -> Self {
        Self(SigningKey::from_bytes(bytes))
    }

    pub fn to_bytes(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.0.to_bytes())
    }

    pub fn public(&self) -> DevicePublicKey {
        DevicePublicKey {
            scheme: DeviceKeyScheme::Ed25519,
            key: Bytes(self.0.verifying_key().to_bytes().to_vec()),
        }
    }

    pub fn sign(&self, message: &[u8]) -> Bytes {
        Bytes(self.0.sign(message).to_bytes().to_vec())
    }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::*;

    #[test]
    fn a_remembered_signature_vouches_for_itself_alone() {
        let keys = AccountKeys::derive(&AccountSecret::generate());
        let other = AccountKeys::derive(&AccountSecret::generate());
        let signature = keys.sign(b"Bob may view the bank login");
        let checked = CheckedSignatures::default();

        // A bad one isn't remembered, and still fails the second time.
        for _ in 0..2 {
            assert!(
                keys.public()
                    .verify_checked(b"Bob may edit it", signature.as_slice(), &checked)
                    .is_err()
            );
        }
        assert!(checked.is_empty());

        // A good one is, and passes again.
        for _ in 0..2 {
            keys.public()
                .verify_checked(
                    b"Bob may view the bank login",
                    signature.as_slice(),
                    &checked,
                )
                .unwrap();
        }
        assert_eq!(checked.len(), 1);

        // It counts for nothing else: another message, signature or key is checked in full.
        let mut changed = signature.0.clone();
        changed[0] ^= 1;
        assert!(
            keys.public()
                .verify_checked(b"Bob may edit it", signature.as_slice(), &checked)
                .is_err()
        );
        assert!(
            keys.public()
                .verify_checked(b"Bob may view the bank login", &changed, &checked)
                .is_err()
        );
        assert!(
            other
                .public()
                .verify_checked(
                    b"Bob may view the bank login",
                    signature.as_slice(),
                    &checked
                )
                .is_err()
        );
        assert_eq!(checked.len(), 1);
    }

    #[test]
    fn checked_signatures_rotate_generations_when_full() {
        let keys = AccountKeys::derive(&AccountSecret::generate());
        let checked = CheckedSignatures::default();
        let make_id = |index: usize, tag: u8| -> [u8; 32] {
            [index as u8, (index >> 8) as u8, (index >> 16) as u8, tag]
                .repeat(8)
                .try_into()
                .unwrap()
        };
        for index in 0..CheckedSignatures::MAX {
            checked.insert(make_id(index, 1));
        }
        assert_eq!(checked.len(), CheckedSignatures::MAX);
        // Rotating into the second generation preserves the first generation instead of
        // wiping all 100k remembered signatures at once.
        let signature = keys.sign(b"one more");
        keys.public()
            .verify_checked(b"one more", signature.as_slice(), &checked)
            .unwrap();
        assert_eq!(checked.len(), CheckedSignatures::MAX + 1);
        assert!(checked.contains(&make_id(0, 1)));

        // Filling the second generation and inserting one more drops the oldest generation
        // while keeping the recent one bounded below 2 * MAX.
        for index in 1..CheckedSignatures::MAX {
            checked.insert(make_id(index, 2));
        }
        assert_eq!(checked.len(), CheckedSignatures::MAX * 2);
        checked.insert(make_id(0, 3));
        assert_eq!(checked.len(), CheckedSignatures::MAX + 1);
        assert!(!checked.contains(&make_id(0, 1)));
        assert!(checked.contains(&make_id(1, 2)));
    }

    #[test]
    fn recovery_words_follow_bip_39() {
        // The standard BIP 39 test vector for 32 zero bytes.
        let words = AccountSecret::from_bytes([0; 32]).recovery_words();
        assert_eq!(*words, format!("{}art", "abandon ".repeat(23)));

        let secret = AccountSecret::generate();
        let back = AccountSecret::from_recovery_words(&secret.recovery_words()).unwrap();
        assert_eq!(back.as_bytes(), secret.as_bytes());
    }

    #[test]
    fn recovery_words_may_be_spaced_and_capitalised_freely() {
        let secret = AccountSecret::generate();
        let words = secret.recovery_words();
        // In capitals, four to a line, with extra spaces: as typed from paper.
        let typed: String = words
            .split(' ')
            .enumerate()
            .map(|(index, word)| {
                let separator = if index % 4 == 3 { "\n" } else { "   " };
                format!("{}{separator}", word.to_uppercase())
            })
            .collect();
        let back = AccountSecret::from_recovery_words(&typed).unwrap();
        assert_eq!(back.as_bytes(), secret.as_bytes());
    }

    #[test]
    fn anything_but_the_words_in_order_is_refused() {
        let words = AccountSecret::generate().recovery_words();
        let numbered: String = words
            .split(' ')
            .enumerate()
            .map(|(index, word)| format!("{}. {word}\n", index + 1))
            .collect();
        for text in [numbered, words.replace(' ', ", ")] {
            match AccountSecret::from_recovery_words(&text) {
                Err(Error::RecoveryWords(reason)) => {
                    assert!(reason.contains("only the 24 words"), "{reason}")
                }
                other => panic!("accepted {text:?}: {:?}", other.is_ok()),
            }
        }
    }

    #[test]
    fn mistyped_recovery_words_are_refused_with_a_reason() {
        let reason = |text: &str| match AccountSecret::from_recovery_words(text) {
            Err(Error::RecoveryWords(reason)) => reason,
            other => panic!("expected a refusal, got {:?}", other.is_ok()),
        };
        let words = AccountSecret::from_bytes([0; 32]).recovery_words();
        assert!(reason("abandon abandon").contains("24 words, not 2"));
        assert!(reason(&words.replacen("abandon", "abandn", 1)).contains("word 1 "));
        // Every word valid, but the last one's checksum doesn't match.
        assert!(reason(&words.replace("art", "abandon")).contains("mistyped"));
    }

    #[test]
    fn a_recovery_signature_covers_the_new_device() {
        let device = DeviceId::random();
        let key = SoftwareDeviceKey::generate().public();
        let other_key = SoftwareDeviceKey::generate().public();
        let message = recovery_message(b"challenge", device, &key);
        assert_ne!(message, recovery_message(b"challenge", device, &other_key));
        assert_ne!(
            message,
            recovery_message(b"challenge", DeviceId::random(), &key)
        );
        assert_ne!(message, recovery_message(b"other", device, &key));
    }

    #[test]
    fn the_same_secret_gives_the_same_keys() {
        let secret = AccountSecret::from_bytes([7; 32]);
        assert_eq!(
            AccountKeys::derive(&secret).public(),
            AccountKeys::derive(&secret).public()
        );
        assert_ne!(
            AccountKeys::derive(&secret).public(),
            AccountKeys::derive(&AccountSecret::from_bytes([8; 32])).public()
        );
    }

    #[test]
    fn a_folder_key_opens_only_for_its_member_and_folder() {
        let alice = AccountKeys::derive(&AccountSecret::generate());
        let bob = AccountKeys::derive(&AccountSecret::generate());
        let folder = FolderId::random();
        let key = FolderKey::generate();
        let wrapped = alice.public().wrap_folder_key(&key, folder).unwrap();

        assert_eq!(alice.unwrap_folder_key(&wrapped, folder).unwrap().0, key.0);
        assert!(bob.unwrap_folder_key(&wrapped, folder).is_err());
        assert!(
            alice
                .unwrap_folder_key(&wrapped, FolderId::random())
                .is_err()
        );

        let mut tampered = wrapped.clone();
        tampered.ciphertext.0[0] ^= 1;
        assert!(alice.unwrap_folder_key(&tampered, folder).is_err());
    }

    #[test]
    fn a_scheme_this_build_cant_open_is_reported() {
        let alice = AccountKeys::derive(&AccountSecret::generate());
        let folder = FolderId::random();
        let mut wrapped = alice
            .public()
            .wrap_folder_key(&FolderKey::generate(), folder)
            .unwrap();
        wrapped.scheme = WrapScheme::HpkeP256Sha256Aes256Gcm;
        assert!(matches!(
            alice.unwrap_folder_key(&wrapped, folder),
            Err(Error::UnsupportedScheme(
                WrapScheme::HpkeP256Sha256Aes256Gcm
            ))
        ));
    }

    #[test]
    fn an_item_key_opens_only_for_its_recipient_and_item() {
        let alice = AccountKeys::derive(&AccountSecret::generate());
        let bob = AccountKeys::derive(&AccountSecret::generate());
        let item = ItemId::random();
        let key = ItemKey::generate();
        let wrapped = bob.public().wrap_item_key(&key, item).unwrap();

        assert_eq!(bob.unwrap_item_key(&wrapped, item).unwrap().0, key.0);
        assert!(alice.unwrap_item_key(&wrapped, item).is_err());
        assert!(bob.unwrap_item_key(&wrapped, ItemId::random()).is_err());
        // A wrapped item key isn't a wrapped folder key, even with the same id bytes.
        let folder = FolderId::from_str(&item.to_string()).unwrap();
        assert!(bob.unwrap_folder_key(&wrapped, folder).is_err());
    }

    #[test]
    fn wrap_schemes_have_stable_names() {
        for scheme in [
            WrapScheme::HpkeX25519Sha256ChaCha20Poly1305,
            WrapScheme::HpkeP256Sha256Aes256Gcm,
            WrapScheme::WindowsHelloHkdfSha256XChaCha20Poly1305,
            WrapScheme::WindowsPasswordHkdfSha256XChaCha20Poly1305,
        ] {
            assert_eq!(
                serde_json::to_string(&scheme).unwrap(),
                format!("\"{}\"", scheme.name())
            );
        }
        assert_eq!(
            WrapScheme::HpkeX25519Sha256ChaCha20Poly1305.name(),
            "hpke-x25519-sha256-chacha20poly1305"
        );
        assert!(serde_json::from_str::<WrapScheme>("\"rot13\"").is_err());
    }

    fn hello<'a>(
        signature: &'a [u8],
        challenge: &'a [u8],
        public_key: &'a [u8],
    ) -> WindowsHello<'a> {
        WindowsHello {
            signature,
            challenge,
            public_key,
        }
    }

    #[test]
    fn the_account_secret_opens_for_windows_hello_only_with_the_same_signature_and_key() {
        let secret = AccountSecret::generate();
        let (signature, challenge, public_key) = ([1u8; 256], [2u8; 32], [3u8; 270]);
        let wrapped = secret
            .wrap_for_windows_hello(&hello(&signature, &challenge, &public_key))
            .unwrap();
        assert_eq!(
            wrapped.scheme,
            WrapScheme::WindowsHelloHkdfSha256XChaCha20Poly1305
        );
        let opened = AccountSecret::unwrap_for_windows_hello(
            &wrapped,
            &hello(&signature, &challenge, &public_key),
        )
        .unwrap();
        assert_eq!(opened.as_bytes(), secret.as_bytes());

        // Another signature, as after Windows Hello was reset, another challenge, or another
        // key's public key: none opens it.
        let mut other_signature = signature;
        other_signature[0] ^= 1;
        for (signature, challenge, public_key) in [
            (&other_signature[..], &challenge[..], &public_key[..]),
            (&signature[..], &[9u8; 32][..], &public_key[..]),
            (&signature[..], &challenge[..], &[4u8; 270][..]),
        ] {
            assert!(matches!(
                AccountSecret::unwrap_for_windows_hello(
                    &wrapped,
                    &hello(signature, challenge, public_key)
                ),
                Err(Error::Decrypt)
            ));
        }
        // Nor does a wrapped key of another scheme, or one changed.
        let mut other = wrapped.clone();
        other.scheme = WrapScheme::HpkeP256Sha256Aes256Gcm;
        assert!(matches!(
            AccountSecret::unwrap_for_windows_hello(
                &other,
                &hello(&signature, &challenge, &public_key)
            ),
            Err(Error::UnsupportedScheme(
                WrapScheme::HpkeP256Sha256Aes256Gcm
            ))
        ));
        let mut changed = wrapped;
        changed.ciphertext.0[0] ^= 1;
        assert!(
            AccountSecret::unwrap_for_windows_hello(
                &changed,
                &hello(&signature, &challenge, &public_key)
            )
            .is_err()
        );
        // A challenge that isn't 32 bytes isn't taken.
        assert!(matches!(
            secret.wrap_for_windows_hello(&hello(&signature, &[2u8; 16], &public_key)),
            Err(Error::InvalidKey)
        ));
    }

    /// Pins the construction, so another implementation can check against it and a change
    /// here can't go unnoticed: Windows devices keep what it wrapped.
    #[test]
    fn windows_hello_wrapping_matches_its_known_answer() {
        let secret = AccountSecret::from_bytes([7u8; 32]);
        let wrapped = secret
            .wrap_for_windows_hello_with(
                &hello(&[1u8; 256], &[2u8; 32], b"public key"),
                XNonce::from_slice(&[3u8; 24]),
            )
            .unwrap();
        assert_eq!(
            serde_json::to_string(&wrapped).unwrap(),
            "{\"scheme\":\"windows-hello-hkdf-sha256-xchacha20poly1305\",\
             \"encapsulated_key\":\"AwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMD\",\
             \"ciphertext\":\"tUKzXLSc0vxK1el3QovPe5b8aDo_mQ7bUYk2wf6MoHB49oiMe2LMXBGztneaHRr1\"}"
        );
    }

    #[test]
    fn the_account_secret_opens_for_a_windows_password_only_with_its_own_wrapping() {
        let secret = AccountSecret::generate();
        let (signature, challenge, public_key) = ([4u8; 256], [5u8; 32], [6u8; 294]);
        let key = hello(&signature, &challenge, &public_key);
        let wrapped = secret.wrap_for_windows_password(&key).unwrap();
        assert_eq!(
            wrapped.scheme,
            WrapScheme::WindowsPasswordHkdfSha256XChaCha20Poly1305
        );
        let opened = AccountSecret::unwrap_for_windows_password(&wrapped, &key).unwrap();
        assert_eq!(opened.as_bytes(), secret.as_bytes());
        // Another signature, as from another password's key, doesn't open it.
        let other = [7u8; 256];
        assert!(
            AccountSecret::unwrap_for_windows_password(
                &wrapped,
                &hello(&other, &challenge, &public_key)
            )
            .is_err()
        );
        // Neither wrapping opens as the other, even with the same signature and key: the
        // scheme names differ, and so do the keys they come from.
        assert!(matches!(
            AccountSecret::unwrap_for_windows_hello(&wrapped, &key),
            Err(Error::UnsupportedScheme(_))
        ));
        let mut relabelled = wrapped.clone();
        relabelled.scheme = WrapScheme::WindowsHelloHkdfSha256XChaCha20Poly1305;
        assert!(AccountSecret::unwrap_for_windows_hello(&relabelled, &key).is_err());
    }

    #[test]
    fn windows_password_wrapping_matches_its_known_answer() {
        let secret = AccountSecret::from_bytes([7u8; 32]);
        let wrapped = secret
            .wrap_for_windows(
                WindowsWrap::Password,
                &hello(&[1u8; 256], &[2u8; 32], b"public key"),
                XNonce::from_slice(&[3u8; 24]),
            )
            .unwrap();
        // Also checked against an implementation of its own, outside this crate.
        assert_eq!(
            serde_json::to_string(&wrapped).unwrap(),
            "{\"scheme\":\"windows-password-hkdf-sha256-xchacha20poly1305\",\
             \"encapsulated_key\":\"AwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMD\",\
             \"ciphertext\":\"AX69O7BsM4hZl9q7KIhXWmVrlfe2rsSbfiNLANHU1tsDjlF4f4tBcWJJJ7cwF6hC\"}"
        );
    }

    #[test]
    fn account_signatures_verify() {
        let keys = AccountKeys::derive(&AccountSecret::generate());
        let signature = keys.sign(b"hello");
        assert!(keys.public().verify(b"hello", signature.as_slice()).is_ok());
        assert!(
            keys.public()
                .verify(b"hullo", signature.as_slice())
                .is_err()
        );
    }

    #[test]
    fn an_account_secret_reaches_a_new_device_only_for_its_transfer() {
        let secret = AccountSecret::generate();
        let new_device = TransferKey::generate();
        let wrapped = secret
            .seal_for_new_device(&new_device.public(), "token-1")
            .unwrap();
        let opened = new_device.open_account_secret(&wrapped, "token-1").unwrap();
        assert_eq!(opened.0, secret.0);
        // Another transfer, or another key, can't open it.
        assert!(new_device.open_account_secret(&wrapped, "token-2").is_err());
        assert!(
            TransferKey::generate()
                .open_account_secret(&wrapped, "token-1")
                .is_err()
        );
        // The code depends on the key and the transfer.
        let code = transfer_code("token-1", &new_device.public());
        assert_eq!(code.len(), 24);
        assert_ne!(code, transfer_code("token-2", &new_device.public()));
        assert_ne!(
            code,
            transfer_code("token-1", &TransferKey::generate().public())
        );
    }

    #[test]
    fn fingerprints_are_eight_groups_of_four() {
        let fingerprint = AccountKeys::derive(&AccountSecret::generate())
            .public()
            .fingerprint();
        assert_eq!(fingerprint.len(), 39);
        assert_eq!(fingerprint.split('-').count(), 8);
    }

    /// A fingerprint matches however it's typed; the first five groups, as Keystead before
    /// 0.20.0 gave them, do too; anything shorter, longer or different doesn't.
    #[test]
    fn fingerprints_match_typed_any_way_and_in_their_earlier_short_form() {
        let keys = AccountKeys::derive(&AccountSecret::generate()).public();
        let full = keys.fingerprint();
        let groups: Vec<&str> = full.split('-').collect();
        for given in [
            full.clone(),
            full.to_uppercase(),
            full.replace('-', " "),
            full.replace('-', ""),
            format!("  {}\n", groups.join(" ")),
            groups[..5].join("-"),
            groups[..5].join("").to_uppercase(),
        ] {
            assert!(keys.fingerprint_matches(&given), "{given:?}");
        }
        let other = AccountKeys::derive(&AccountSecret::generate()).public();
        for given in [
            groups[..4].join("-"),
            groups[..6].join("-"),
            groups[..7].join("-"),
            format!("{full}-0000"),
            other.fingerprint(),
            other.fingerprint()[..24].to_owned(),
        ] {
            assert!(!keys.fingerprint_matches(&given), "{given:?}");
        }
        assert_eq!(
            normalize_fingerprint("AB12 cd34ef56 7890-abcd"),
            "ab12-cd34-ef56-7890-abcd"
        );
        assert_ne!(
            normalize_fingerprint("ab12-cd34-ef56-7890-abcO"),
            "ab12-cd34-ef56-7890-abco0"
        );
    }

    #[test]
    fn software_device_keys_sign_in() {
        let device = SoftwareDeviceKey::generate();
        let message = sign_in_message(DeviceId::random(), b"challenge");
        let signature = device.sign(&message);
        assert!(
            device
                .public()
                .verify(&message, signature.as_slice())
                .is_ok()
        );
        assert!(
            device
                .public()
                .verify(b"other", signature.as_slice())
                .is_err()
        );
    }

    #[test]
    fn secure_enclave_style_p256_keys_sign_in() {
        use p256::ecdsa::signature::Signer as _;

        // From random bytes, like a Secure Enclave key: one out of range is all but
        // impossible, and tried again.
        let key = loop {
            let mut bytes = [0u8; 32];
            OsRng.fill_bytes(&mut bytes);
            if let Ok(key) = p256::ecdsa::SigningKey::from_slice(&bytes) {
                break key;
            }
        };
        let public = DevicePublicKey {
            scheme: DeviceKeyScheme::EcdsaP256Sha256,
            key: Bytes(key.verifying_key().to_sec1_point(false).as_bytes().to_vec()),
        };
        let message = sign_in_message(DeviceId::random(), b"challenge");
        let signature: p256::ecdsa::Signature = key.sign(&message);
        assert!(public.verify(&message, &signature.to_bytes()).is_ok());
        assert!(public.verify(b"other", &signature.to_bytes()).is_err());
    }
}
