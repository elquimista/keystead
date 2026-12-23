//! Items and folder metadata.
//!
//! Each item version has two encrypted parts: the overview (searchable fields, decrypted
//! at unlock) and the details (password and notes, decrypted only when used). Both are
//! encrypted with the item's own key, which travels with the item sealed for each way in:
//! its folder's key, its owner's personal key, and a copy wrapped for each person and
//! group it's shared with directly. Every ciphertext is bound to its item, version and
//! part, and the author signs the whole version, key copies included, so nothing can be
//! swapped, replayed or altered unnoticed.
//!
//! Items saved by Keystead 0.1 are format 1: encrypted with their folder key directly,
//! with no key of their own. They still open, and become format 2 when next saved. Format 3
//! is format 2 with copies for groups; items not shared with a group stay format 2, so
//! older apps keep opening them. Formats 4 to 8 hold what older apps would drop when saving
//! (a one-time code; custom fields or a description; a name for the password; a tile's
//! colour or icon; a website's icon, how it signs in, that it's archived, or related
//! logins), so those apps
//! leave such items out instead. From
//! format 8 on, an overview keeps the keys it doesn't know, so a newer app's additions need
//! no new format to survive an older app's save.

use std::fmt;

use chacha20poly1305::aead::{Aead, AeadCore, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::Error;
use crate::encoding::{Bytes, TranscriptWriter, transcript};
use crate::groups::GroupKeyring;
use crate::ids::{FolderId, GroupId, ItemId, UserId};
use crate::keys::{
    AccountKeys, AccountPublicKeys, CheckedSignatures, FolderKey, ItemKey, PersonalKey, WrappedKey,
};

impl FolderKey {
    /// Seals the folder's previous key with this one, the key of `generation`: one link of
    /// the folder's key chain. Whoever holds the newest key can open every older one.
    pub fn seal_previous(&self, previous: &FolderKey, folder: FolderId, generation: u32) -> Sealed {
        seal_part(
            &self.cipher(),
            &chain_aad(folder, generation),
            previous.as_bytes(),
        )
    }

    /// Opens the previous key from a chain link sealed with this one.
    pub fn open_previous(
        &self,
        sealed: &Sealed,
        folder: FolderId,
        generation: u32,
    ) -> Result<FolderKey, Error> {
        let plaintext = Zeroizing::new(open_part(
            &self.cipher(),
            &chain_aad(folder, generation),
            sealed,
        )?);
        let bytes: [u8; 32] = plaintext
            .as_slice()
            .try_into()
            .map_err(|_| Error::Decrypt)?;
        Ok(FolderKey::from_bytes(bytes))
    }

    /// A copy of this key, the key of `generation`, sealed with `me`'s personal key for
    /// escrow: for a folder only they can open, so it comes back with their own logins
    /// after a recovery.
    pub fn seal_for_escrow(
        &self,
        account: &AccountKeys,
        folder: FolderId,
        generation: u32,
        me: UserId,
    ) -> Sealed {
        seal_part(
            &account.personal_cipher(),
            &escrow_aad(folder, generation, me),
            self.as_bytes(),
        )
    }
}

impl PersonalKey {
    /// Opens a folder key `me` sealed with this personal key for escrow.
    pub fn open_escrowed_folder_key(
        &self,
        sealed: &Sealed,
        folder: FolderId,
        generation: u32,
        me: UserId,
    ) -> Result<FolderKey, Error> {
        let plaintext = Zeroizing::new(open_part(
            &self.cipher(),
            &escrow_aad(folder, generation, me),
            sealed,
        )?);
        let bytes: [u8; 32] = plaintext
            .as_slice()
            .try_into()
            .map_err(|_| Error::Decrypt)?;
        Ok(FolderKey::from_bytes(bytes))
    }
}

fn chain_aad(folder: FolderId, generation: u32) -> Vec<u8> {
    transcript(
        "keystead/folder-key-chain/v1",
        &[folder.as_bytes(), &generation.to_be_bytes()],
    )
}

fn escrow_aad(folder: FolderId, generation: u32, me: UserId) -> Vec<u8> {
    transcript(
        "keystead/folder-key/escrow/v1",
        &[
            folder.as_bytes(),
            &generation.to_be_bytes(),
            &me.to_be_bytes(),
        ],
    )
}

/// The newest item format this build writes: 8 for items with a website's icon saved for
/// their tile, 7 for items whose tile has a colour or icon chosen for it, 6 for items whose
/// password has a name of its own, 5 for items with custom fields or a description, 4 for
/// items with a one-time code, 3 for items shared with a group, 2 for the rest.
pub const ITEM_FORMAT: u8 = 8;

/// A website's icon, as a login keeps it for its tile: a PNG this many pixels square.
pub const TILE_IMAGE_SIZE: u32 = 64;

/// The most a login's website icon may be, encoded.
pub const MAX_TILE_IMAGE: usize = 16 * 1024;

/// What an overview has that this build doesn't know, from a newer app: kept as it is, so
/// saving the item here doesn't drop it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Unknown(pub serde_json::Map<String, serde_json::Value>);

// JSON has no NaN, so a value always equals itself.
impl Eq for Unknown {}

/// The colours a login's tile can be, by name: each app draws a name in its own platform's
/// shade of that colour, in light and dark. An app draws one it doesn't know, from a newer
/// app, as the automatic colour, and keeps it as it is when it saves the login.
pub const TILE_COLORS: &[&str] = &[
    "blue", "indigo", "purple", "pink", "red", "orange", "yellow", "green", "mint", "teal",
    "brown", "gray",
];

/// The symbols a login's tile can show, by name. Each app maps them to an icon set it may
/// use: SF Symbols on the Mac, Microsoft's Fluent icons elsewhere; each is in both. An app
/// draws one it doesn't know, from a newer app, as the login's letter, and keeps it as it is
/// when it saves the login.
pub const TILE_SYMBOLS: &[&str] = &[
    "key",
    "lock",
    "shield",
    "server",
    "database",
    "drive",
    "cloud",
    "globe",
    "router",
    "wifi",
    "mail",
    "chat",
    "card",
    "bank",
    "money",
    "cart",
    "briefcase",
    "person",
    "people",
    "home",
    "building",
    "terminal",
    "code",
    "computer",
    "laptop",
    "phone",
    "printer",
    "camera",
    "game",
    "tools",
    "document",
    "chart",
    "calendar",
    "airplane",
    "car",
    "music",
    "video",
    "star",
    "heart",
];

/// The accounts elsewhere a login can sign in with, by name, as [`SignIn::with`] names
/// them. Any other is `other:` and the account's name, as someone typed it. An app shows a
/// name it doesn't know, from a newer app, with its first letter capitalized, and keeps it
/// as it is when it saves the login.
pub const SIGN_IN_ACCOUNTS: &[&str] = &["google", "apple", "microsoft", "github"];

/// How a login signs in when it has no password: with a code or link sent by email, or
/// with an account elsewhere, such as Sign in with Google (format 8). The login's username
/// is the address the code goes to, or the account to pick.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignIn {
    /// `email` for a code or link sent by email, one of [`SIGN_IN_ACCOUNTS`], or `other:`
    /// and an account's name.
    pub with: String,
    /// The login that holds the mailbox or the account, if it's in Keystead. Whoever can't
    /// open that login sees that there is one, and not what it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<ItemId>,
    /// Keys a newer app added, kept as they are.
    #[serde(flatten)]
    pub unknown: Unknown,
}

impl SignIn {
    /// A code or link sent by email.
    pub const EMAIL: &'static str = "email";
    /// Before the name, for an account elsewhere this build doesn't name itself.
    pub const OTHER: &'static str = "other:";

    /// The code or link comes by email.
    pub fn by_email(&self) -> bool {
        self.with == Self::EMAIL
    }

    /// What to call it: "By email", "Google", "GitHub", or the name someone typed for
    /// another account.
    pub fn name(&self) -> String {
        sign_in_name(&self.with)
    }
}

/// What to call a way of signing in, by its [`SignIn::with`]: "By email", "Google",
/// "Apple", "Microsoft", "GitHub", the name typed after `other:`, or one from a newer app
/// with its first letter capitalized.
pub fn sign_in_name(with: &str) -> String {
    match with {
        SignIn::EMAIL => "By email".into(),
        "google" => "Google".into(),
        "apple" => "Apple".into(),
        "microsoft" => "Microsoft".into(),
        "github" => "GitHub".into(),
        _ => match with.strip_prefix(SignIn::OTHER) {
            Some(name) => name.trim().to_owned(),
            None => {
                let mut chars = with.chars();
                chars
                    .next()
                    .map(|first| first.to_uppercase().chain(chars).collect())
                    .unwrap_or_default()
            }
        },
    }
}

/// The most a reason for archiving a login may be, in characters: a few words.
pub const MAX_ARCHIVE_REASON: usize = 100;

/// A login put away because its account is no longer in use, closed or blocked, and kept as
/// it is for the record (format 8). Apps show archived logins apart from the rest and leave
/// them out of search and password checks; unarchiving takes this away.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Archived {
    /// When it was archived, in seconds since 1970, by the clock of the device that did.
    pub at: i64,
    /// Why, in a few words, such as "Account closed"; empty for no reason given.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// The folder it was archived with, when its whole folder was: while every login in that
    /// folder and the folders inside it is archived, apps show the folder in Archive, not
    /// among the folders in use. None for a login archived on its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<FolderId>,
    /// Keys a newer app added, kept as they are.
    #[serde(flatten)]
    pub unknown: Unknown,
}

/// The most a related login's label may be, in characters: a few words.
pub const MAX_RELATED_LABEL: usize = 40;

/// The most related logins one login may have.
pub const MAX_RELATED: usize = 20;

/// Another login this one goes with, such as the VoIP account its phone number is on, or
/// the mailbox its recovery email is (format 8). Apps show it as a link that opens it, and
/// list on that login every login linking to it. Whoever can't open that login sees that
/// there is one, and not what it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Related {
    pub login: ItemId,
    /// What it is to this login, in a few words, such as "Phone number"; empty for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Keys a newer app added, kept as they are.
    #[serde(flatten)]
    pub unknown: Unknown,
}

/// A custom field shown rather than hidden (format 8), such as an account number or a
/// region: its value isn't secret, so it's kept here in the overview, shown and searched like
/// the description, instead of in the details with the hidden ones. `at` is its place among
/// all the login's custom fields, counted from 0, so they keep their order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownField {
    pub name: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub at: u32,
    /// Keys a newer app added, kept as they are.
    #[serde(flatten)]
    pub unknown: Unknown,
}

/// A login's custom fields in the order shown: `hidden`, the details' fields or their names
/// in the overview, with each of `shown` made by `make` and put at its place, or last where
/// there are fewer fields than that, as when an app from before shown fields removed some.
pub fn fields_in_order<T>(
    hidden: impl IntoIterator<Item = T>,
    shown: &[ShownField],
    make: impl Fn(&ShownField) -> T,
) -> Vec<T> {
    let mut fields: Vec<T> = hidden.into_iter().collect();
    let mut placed: Vec<&ShownField> = shown.iter().collect();
    placed.sort_by_key(|field| field.at);
    for field in placed {
        let at = usize::try_from(field.at).map_or(fields.len(), |at| at.min(fields.len()));
        fields.insert(at, make(field));
    }
    fields
}

/// A login's custom fields, in the order shown, each with whether it's hidden, split as
/// they're kept: the hidden ones for the details, in order, and the shown ones for the
/// overview, each with its place. Rows with neither name nor value are left out first.
pub fn split_fields(
    fields: impl IntoIterator<Item = (CustomField, bool)>,
) -> (Vec<CustomField>, Vec<ShownField>) {
    let mut hidden = Vec::new();
    let mut shown = Vec::new();
    let kept = fields
        .into_iter()
        .filter(|(field, _)| !field.name.trim().is_empty() || !field.value.is_empty());
    for (at, (field, is_hidden)) in kept.enumerate() {
        if is_hidden {
            hidden.push(field);
        } else {
            shown.push(ShownField {
                name: field.name.clone(),
                value: field.value.clone(),
                at: u32::try_from(at).unwrap_or(u32::MAX),
                unknown: Unknown::default(),
            });
        }
    }
    (hidden, shown)
}

/// The searchable fields of an item.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Overview {
    pub name: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// What the login is for, in a few words: shown and searched like the name, unlike
    /// the notes, which stay in the details (format 5).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The details hold a one-time code setup, so lists can offer the code without
    /// opening every login. [`EncryptedItem::seal`] keeps it in step.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub one_time_code: bool,
    /// The names of the custom fields in the details, in order, so apps can show a row
    /// for each without opening the details; the values stay there (format 5).
    /// [`EncryptedItem::seal`] keeps it in step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
    /// Custom fields shown rather than hidden, with their values and places (format 8);
    /// [`Overview::field_names`] puts them in order with the hidden ones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shown_fields: Vec<ShownField>,
    /// What the login calls its password, such as "Passcode", "Passphrase" or "PIN", or
    /// empty for "Password" (format 6). Apps name the password with it wherever they show
    /// it; it's the login's password all the same. [`EncryptedItem::seal`] trims it, and
    /// keeps "Password" as empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub password_label: String,
    /// The colour of the login's tile, one of [`TILE_COLORS`], or empty for one picked from
    /// its website (format 7).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tile_color: String,
    /// What the login's tile shows: `symbol:` and one of [`TILE_SYMBOLS`], `emoji:` and an
    /// emoji, or empty for the first letter of its name (format 7).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tile_icon: String,
    /// Its website's icon, fetched from the site once, or a picture someone chose for it: a
    /// PNG [`TILE_IMAGE_SIZE`] pixels square kept here, shown on its tile in place of
    /// `tile_icon`; empty for none (format 8).
    #[serde(default, skip_serializing_if = "Bytes::is_empty")]
    pub tile_image: Bytes,
    /// How it signs in when it has no password: an emailed code, or an account elsewhere
    /// (format 8). None for a password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign_in: Option<SignIn>,
    /// That it's archived, when and why (format 8); None for a login in use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<Archived>,
    /// Other logins this one goes with, in the order shown, each with a label (format 8).
    /// [`EncryptedItem::seal`] trims the labels.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub related: Vec<Related>,
    /// Keys a newer app added, kept as they are (format 8 and later).
    #[serde(flatten)]
    pub unknown: Unknown,
}

impl<'de> Deserialize<'de> for Overview {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        enum Field {
            Name,
            Username,
            Url,
            Tags,
            Description,
            OneTimeCode,
            Fields,
            ShownFields,
            PasswordLabel,
            TileColor,
            TileIcon,
            TileImage,
            SignIn,
            Archived,
            Related,
            Unknown(String),
        }

        impl<'de> Deserialize<'de> for Field {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                struct FieldVisitor;

                impl serde::de::Visitor<'_> for FieldVisitor {
                    type Value = Field;

                    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                        f.write_str("an overview field name")
                    }

                    fn visit_str<E: serde::de::Error>(self, key: &str) -> Result<Field, E> {
                        Ok(match key {
                            "name" => Field::Name,
                            "username" => Field::Username,
                            "url" => Field::Url,
                            "tags" => Field::Tags,
                            "description" => Field::Description,
                            "one_time_code" => Field::OneTimeCode,
                            "fields" => Field::Fields,
                            "shown_fields" => Field::ShownFields,
                            "password_label" => Field::PasswordLabel,
                            "tile_color" => Field::TileColor,
                            "tile_icon" => Field::TileIcon,
                            "tile_image" => Field::TileImage,
                            "sign_in" => Field::SignIn,
                            "archived" => Field::Archived,
                            "related" => Field::Related,
                            other => Field::Unknown(other.to_owned()),
                        })
                    }
                }

                deserializer.deserialize_str(FieldVisitor)
            }
        }

        struct OverviewVisitor;

        impl<'de> serde::de::Visitor<'de> for OverviewVisitor {
            type Value = Overview;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an item overview object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Overview, A::Error> {
                let mut name: Option<String> = None;
                let mut overview = Overview::default();
                while let Some(key) = map.next_key::<Field>()? {
                    match key {
                        Field::Name => name = Some(map.next_value()?),
                        Field::Username => overview.username = map.next_value()?,
                        Field::Url => overview.url = map.next_value()?,
                        Field::Tags => overview.tags = map.next_value()?,
                        Field::Description => overview.description = map.next_value()?,
                        Field::OneTimeCode => overview.one_time_code = map.next_value()?,
                        Field::Fields => overview.fields = map.next_value()?,
                        Field::ShownFields => overview.shown_fields = map.next_value()?,
                        Field::PasswordLabel => overview.password_label = map.next_value()?,
                        Field::TileColor => overview.tile_color = map.next_value()?,
                        Field::TileIcon => overview.tile_icon = map.next_value()?,
                        Field::TileImage => overview.tile_image = map.next_value()?,
                        Field::SignIn => overview.sign_in = map.next_value()?,
                        Field::Archived => overview.archived = map.next_value()?,
                        Field::Related => overview.related = map.next_value()?,
                        Field::Unknown(key) => {
                            overview.unknown.0.insert(key, map.next_value()?);
                        }
                    }
                }
                overview.name = name.ok_or_else(|| serde::de::Error::missing_field("name"))?;
                Ok(overview)
            }
        }

        deserializer.deserialize_map(OverviewVisitor)
    }
}

impl Overview {
    /// The names of all its custom fields, hidden and shown, in the order shown.
    pub fn field_names(&self) -> Vec<String> {
        fields_in_order(self.fields.iter().cloned(), &self.shown_fields, |field| {
            field.name.clone()
        })
    }

    /// What to call the password: its label, or "Password".
    pub fn password_name(&self) -> &str {
        if self.password_label.is_empty() {
            "Password"
        } else {
            &self.password_label
        }
    }
}

/// `label` as it's kept: trimmed, and empty for "Password" in any case, which needs no
/// format 6.
fn kept_password_label(label: &str) -> String {
    let label = label.trim();
    if label.eq_ignore_ascii_case("password") {
        String::new()
    } else {
        label.to_owned()
    }
}

/// The sensitive fields of an item. Wiped from memory when dropped.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct Details {
    pub password: String,
    #[serde(default)]
    pub notes: String,
    /// The `otpauth://totp/…` link one-time codes come from, or empty (format 4; see
    /// [`crate::otp`]).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub otp: String,
    /// Fields of the login's own, such as a PIN or a recovery code, in order (format 5).
    /// Every value here is as secret as the password: apps hide it until asked. Those shown
    /// instead are in the overview.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<CustomField>,
}

/// A login's field of its own, hidden: a name, unique within the login, and a secret value.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct CustomField {
    pub name: String,
    pub value: String,
}

impl fmt::Debug for CustomField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CustomField(redacted)")
    }
}

impl fmt::Debug for Details {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Details(redacted)")
    }
}

/// A nonce and the XChaCha20-Poly1305 ciphertext it goes with.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sealed {
    pub nonce: Bytes,
    pub ciphertext: Bytes,
}

/// An item's key, sealed for everyone who can open the item.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemKeys {
    /// Sealed with the folder key, for an item in a folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<Sealed>,
    /// Sealed with the owner's personal key, for an item outside any folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<Sealed>,
    /// Wrapped for each person the item is shared with directly.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<PersonKey>,
    /// Wrapped for each group the item is shared with directly (format 3).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<GroupKeyCopy>,
}

impl ItemKeys {
    pub fn is_empty(&self) -> bool {
        self.folder.is_none()
            && self.owner.is_none()
            && self.people.is_empty()
            && self.groups.is_empty()
    }

    /// The format an item with these copies is written in.
    fn format(&self) -> u8 {
        if self.groups.is_empty() { 2 } else { 3 }
    }
}

/// An item key wrapped for one person's account key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonKey {
    pub user_id: UserId,
    pub wrapped_key: WrappedKey,
}

/// An item key wrapped for one generation of a group's key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupKeyCopy {
    pub group_id: GroupId,
    pub generation: u32,
    pub wrapped_key: WrappedKey,
}

/// One version of an item, as stored on the server and sent between devices.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncryptedItem {
    pub id: ItemId,
    /// 2 for items with their own key, 3 if they're also shared with a group, 4 if their
    /// details hold a one-time code (whether or not they're shared with a group). Keystead
    /// 0.1's items have no `format`: they're 1.
    #[serde(default = "format_1", skip_serializing_if = "is_format_1")]
    pub format: u8,
    /// The folder the item is in, if any. Every format 1 item is in one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<FolderId>,
    /// Whose item it is, for an item outside any folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<UserId>,
    /// Starts at 1 and goes up by one with every saved change.
    pub version: u64,
    pub author: UserId,
    /// A deleted item keeps a signed version with empty parts.
    pub deleted: bool,
    /// Format 2 and 3: the item's key, sealed for everyone who can open it.
    #[serde(default, skip_serializing_if = "ItemKeys::is_empty")]
    pub keys: ItemKeys,
    pub overview: Sealed,
    pub details: Sealed,
    /// The author's Ed25519 signature over the whole version.
    pub signature: Bytes,
}

fn format_1() -> u8 {
    1
}

fn is_format_1(format: &u8) -> bool {
    *format == 1
}

/// The fields that identify one item version, for building it. An item has a folder or
/// an owner, never both.
#[derive(Clone, Copy, Debug)]
pub struct ItemVersion {
    pub id: ItemId,
    pub folder_id: Option<FolderId>,
    pub owner: Option<UserId>,
    pub version: u64,
    pub author: UserId,
}

impl EncryptedItem {
    /// Encrypts and signs a version of an item with its key. `keys` must already hold the
    /// key's copies: for its folder or owner, and for anyone it's shared with.
    ///
    /// An item with a one-time code is format 4, which apps from before 0.6.0 can't open:
    /// they would otherwise drop the code when saving the login. One with custom fields or
    /// a description is format 5, for the same reason with apps from before 0.21.0, one
    /// whose password has a name of its own format 6, with apps from before 0.25.0, one
    /// whose tile has a colour or icon chosen for it format 7, with apps from before 0.26.0,
    /// and one with a website's icon, a way to sign in, that's archived, related logins,
    /// custom fields shown rather than hidden, or keys from a newer app format 8, with apps
    /// from before 0.27.0.
    pub fn seal(
        at: ItemVersion,
        key: &ItemKey,
        keys: ItemKeys,
        author_keys: &AccountKeys,
        overview: &Overview,
        details: &Details,
    ) -> Result<Self, Error> {
        let has_code = !details.otp.is_empty();
        let password_label = kept_password_label(&overview.password_label);
        let tile_color = overview.tile_color.trim().to_owned();
        let tile_icon = overview.tile_icon.trim().to_owned();
        let sign_in = overview
            .sign_in
            .clone()
            .map(|sign_in| SignIn {
                with: sign_in.with.trim().to_owned(),
                ..sign_in
            })
            .filter(|sign_in| !sign_in.with.is_empty());
        let related = overview
            .related
            .iter()
            .map(|related| Related {
                label: related.label.trim().to_owned(),
                ..related.clone()
            })
            .collect::<Vec<_>>();
        let format = if !overview.tile_image.is_empty()
            || sign_in.is_some()
            || overview.archived.is_some()
            || !related.is_empty()
            || !overview.shown_fields.is_empty()
            || !overview.unknown.0.is_empty()
        {
            8
        } else if !tile_color.is_empty() || !tile_icon.is_empty() {
            7
        } else if !password_label.is_empty() {
            6
        } else if !details.fields.is_empty() || !overview.description.is_empty() {
            5
        } else if has_code {
            4
        } else {
            keys.format()
        };
        let overview = Overview {
            one_time_code: has_code,
            fields: details
                .fields
                .iter()
                .map(|field| field.name.clone())
                .collect(),
            password_label,
            tile_color,
            tile_icon,
            sign_in,
            related,
            ..overview.clone()
        };
        Self::seal_format(format, at, key, keys, author_keys, &overview, details)
    }

    /// Encrypts and signs a format 1 version, as Keystead 0.1 did: with the folder key
    /// itself. Only for tests that need old data.
    #[doc(hidden)]
    pub fn seal_format_1(
        at: ItemVersion,
        folder_key: &FolderKey,
        author_keys: &AccountKeys,
        overview: &Overview,
        details: &Details,
    ) -> Result<Self, Error> {
        Self::seal_format(
            1,
            at,
            &folder_key.format_1_item_key(),
            ItemKeys::default(),
            author_keys,
            overview,
            details,
        )
    }

    fn seal_format(
        format: u8,
        at: ItemVersion,
        key: &ItemKey,
        keys: ItemKeys,
        author_keys: &AccountKeys,
        overview: &Overview,
        details: &Details,
    ) -> Result<Self, Error> {
        let mut item = Self::unsigned(format, at, keys);
        let cipher = key.cipher();
        let overview_json = serde_json::to_vec(overview)?;
        let details_json = Zeroizing::new(serde_json::to_vec(details)?);
        item.overview = seal_part(&cipher, &item.part_aad("overview"), &overview_json);
        item.details = seal_part(&cipher, &item.part_aad("details"), &details_json);
        item.signature = author_keys.sign(&item.signed_message());
        Ok(item)
    }

    /// A signed marker that the item was deleted in this version. It keeps the key copies,
    /// so everyone who could open the item hears about it.
    pub fn tombstone(at: ItemVersion, keys: ItemKeys, author_keys: &AccountKeys) -> Self {
        let mut item = Self::unsigned(keys.format(), at, keys);
        item.deleted = true;
        item.signature = author_keys.sign(&item.signed_message());
        item
    }

    fn unsigned(format: u8, at: ItemVersion, keys: ItemKeys) -> Self {
        Self {
            id: at.id,
            format,
            folder_id: at.folder_id,
            owner: at.owner,
            version: at.version,
            author: at.author,
            deleted: false,
            keys,
            overview: Sealed::default(),
            details: Sealed::default(),
            signature: Bytes::default(),
        }
    }

    /// SHA-256 of the signature: what goes on the owner's list of what someone's keys had
    /// signed before a recovery. Only someone holding the key could have made the
    /// signature, so the list can't name a version signed later.
    pub fn signature_digest(&self) -> Bytes {
        Bytes(Sha256::digest(self.signature.as_slice()).to_vec())
    }

    /// Checks the author's signature, and that the item has the shape of its format, so
    /// that every field that says where it is or who can open it is one the signature
    /// covers. Callers must also check that the author was allowed to edit the item.
    pub fn verify(&self, author_keys: &AccountPublicKeys) -> Result<(), Error> {
        self.check_shape().map_err(Error::InvalidItem)?;
        author_keys.verify(&self.signed_message(), self.signature.as_slice())
    }

    /// [`verify`](Self::verify), remembering a good signature in `checked`.
    pub fn verify_checked(
        &self,
        author_keys: &AccountPublicKeys,
        checked: &CheckedSignatures,
    ) -> Result<(), Error> {
        self.check_shape().map_err(Error::InvalidItem)?;
        author_keys.verify_checked(&self.signed_message(), self.signature.as_slice(), checked)
    }

    /// Whether the item's fields fit its format: what servers store and clients accept.
    /// Each format's signature covers only the fields that format has, so one that came
    /// with more (a format 1 item with an owner or key copies, a format 2 item with copies
    /// for groups) would carry them unsigned. Formats newer than this build knows pass:
    /// their shape is theirs to say.
    pub fn check_shape(&self) -> Result<(), &'static str> {
        match self.format {
            1 => {
                if self.folder_id.is_none() || self.owner.is_some() || !self.keys.is_empty() {
                    return Err("a format 1 item is in a folder and has no key copies");
                }
            }
            2..=ITEM_FORMAT => {
                let keys = &self.keys;
                // Formats 4 and 5 (a one-time code or custom fields in the details) may
                // have group copies or not.
                if self.format < 4 && (self.format == 3) == keys.groups.is_empty() {
                    return Err("format 3 items, and only they, have copies for groups");
                }
                let mut groups = Vec::new();
                for copy in &keys.groups {
                    if groups.contains(&copy.group_id) {
                        return Err("each group gets one copy of an item's key");
                    }
                    groups.push(copy.group_id);
                }
                let in_folder = self.folder_id.is_some();
                let owned = self.owner.is_some();
                if in_folder == owned
                    || keys.folder.is_some() != in_folder
                    || keys.owner.is_some() != owned
                {
                    return Err("an item has either a folder or an owner, with its key copy");
                }
                let mut people = Vec::new();
                for person in &keys.people {
                    if Some(person.user_id) == self.owner || people.contains(&person.user_id) {
                        return Err("each person gets one copy of an item's key");
                    }
                    people.push(person.user_id);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The key that opens this item, through whatever access `me` has: the item's folder
    /// (pass the folder key if `me` is a member), being its owner, or a copy shared with
    /// `me` directly.
    pub fn unlock(
        &self,
        folder_key: Option<&FolderKey>,
        account: &AccountKeys,
        me: UserId,
    ) -> Result<ItemKey, Error> {
        self.unlock_with(folder_key, account, me, &GroupKeyring::default())
    }

    /// Like [`unlock`](Self::unlock), and also through a copy for a group `me` is in.
    pub fn unlock_with(
        &self,
        folder_key: Option<&FolderKey>,
        account: &AccountKeys,
        me: UserId,
        groups: &GroupKeyring,
    ) -> Result<ItemKey, Error> {
        match self.format {
            1 => folder_key
                .map(FolderKey::format_1_item_key)
                .ok_or(Error::Decrypt),
            2..=ITEM_FORMAT => {
                if let (Some(folder_id), Some(sealed), Some(folder_key)) =
                    (self.folder_id, &self.keys.folder, folder_key)
                {
                    let aad = folder_copy_aad(self.id, folder_id);
                    if let Ok(key) = open_key(&folder_key.cipher(), &aad, sealed) {
                        return Ok(key);
                    }
                }
                if let (Some(sealed), true) = (&self.keys.owner, self.owner == Some(me)) {
                    let aad = owner_copy_aad(self.id, me);
                    if let Ok(key) = open_key(&account.personal_cipher(), &aad, sealed) {
                        return Ok(key);
                    }
                }
                if let Some(person) = self.keys.people.iter().find(|person| person.user_id == me)
                    && let Ok(key) = account.unwrap_item_key(&person.wrapped_key, self.id)
                {
                    return Ok(key);
                }
                self.keys
                    .groups
                    .iter()
                    .filter_map(|copy| {
                        let keys = groups.get(copy.group_id, copy.generation)?;
                        keys.unwrap_item_key(&copy.wrapped_key, self.id).ok()
                    })
                    .next()
                    .ok_or(Error::Decrypt)
            }
            other => Err(Error::UnsupportedFormat(other)),
        }
    }

    /// The key that opens this item, from the copy sealed with its folder's key and no
    /// other: what a member of a folder goes by where the folder's roles are signed.
    pub fn unlock_in_folder(&self, folder_key: &FolderKey) -> Result<ItemKey, Error> {
        match (self.format, self.folder_id, &self.keys.folder) {
            (1, _, _) => Ok(folder_key.format_1_item_key()),
            (2..=ITEM_FORMAT, Some(folder_id), Some(sealed)) => {
                let aad = folder_copy_aad(self.id, folder_id);
                open_key(&folder_key.cipher(), &aad, sealed)
            }
            (2..=ITEM_FORMAT, _, _) => Err(Error::Decrypt),
            (other, _, _) => Err(Error::UnsupportedFormat(other)),
        }
    }

    /// The key of one of `me`'s own items, from the owner's copy sealed with an earlier
    /// personal key, brought back after a recovery.
    pub fn unlock_as_owner(&self, personal: &PersonalKey, me: UserId) -> Result<ItemKey, Error> {
        match (&self.keys.owner, self.owner == Some(me), self.format) {
            (Some(sealed), true, 2..=ITEM_FORMAT) => {
                open_key(&personal.cipher(), &owner_copy_aad(self.id, me), sealed)
            }
            _ => Err(Error::Decrypt),
        }
    }

    pub fn open_overview(&self, key: &ItemKey) -> Result<Overview, Error> {
        let plaintext = open_part(&key.cipher(), &self.part_aad("overview"), &self.overview)?;
        Ok(serde_json::from_slice(&plaintext)?)
    }

    pub fn open_details(&self, key: &ItemKey) -> Result<Details, Error> {
        let plaintext = Zeroizing::new(open_part(
            &key.cipher(),
            &self.part_aad("details"),
            &self.details,
        )?);
        Ok(serde_json::from_slice(&plaintext)?)
    }

    /// Whether `user` can open the item without being in its folder: as its owner, or
    /// because it was shared with them or a group they're in (`groups`) directly.
    pub fn reaches_directly(&self, user: UserId, groups: &GroupKeyring) -> bool {
        self.owner == Some(user)
            || self.keys.people.iter().any(|person| person.user_id == user)
            || self
                .keys
                .groups
                .iter()
                .any(|copy| groups.contains(copy.group_id))
    }

    fn part_aad(&self, part: &str) -> Vec<u8> {
        let version = self.version.to_be_bytes();
        if self.format == 1 {
            let folder = self.folder_id.map(|id| *id.as_bytes()).unwrap_or_default();
            transcript(
                "keystead/item/v1",
                &[self.id.as_bytes(), &folder, &version, part.as_bytes()],
            )
        } else {
            transcript(
                "keystead/item/v2",
                &[self.id.as_bytes(), &version, part.as_bytes()],
            )
        }
    }

    fn signed_message(&self) -> Vec<u8> {
        if self.format == 1 {
            let folder = self.folder_id.map(|id| *id.as_bytes()).unwrap_or_default();
            return transcript(
                "keystead/item-signature/v1",
                &[
                    self.id.as_bytes(),
                    &folder,
                    &self.version.to_be_bytes(),
                    &self.author.to_be_bytes(),
                    &[u8::from(self.deleted)],
                    self.overview.nonce.as_slice(),
                    self.overview.ciphertext.as_slice(),
                    self.details.nonce.as_slice(),
                    self.details.ciphertext.as_slice(),
                ],
            );
        }
        let domain = if self.format >= 3 {
            "keystead/item-signature/v3"
        } else {
            "keystead/item-signature/v2"
        };
        let capacity = 4
            + domain.len()
            + 160
            + self.overview.ciphertext.0.len()
            + self.details.ciphertext.0.len()
            + (self.keys.people.len() + self.keys.groups.len()) * 160;
        // Absent fields are empty parts; the length prefixes keep that unambiguous.
        let mut out = TranscriptWriter::with_capacity(domain, capacity);
        out.part(&[self.format]);
        out.part(self.id.as_bytes());
        match self.folder_id {
            Some(id) => out.part(id.as_bytes()),
            None => out.part(&[]),
        }
        match self.owner {
            Some(owner) => out.part(&owner.to_be_bytes()),
            None => out.part(&[]),
        }
        out.part(&self.version.to_be_bytes());
        out.part(&self.author.to_be_bytes());
        out.part(&[u8::from(self.deleted)]);
        for copy in [&self.keys.folder, &self.keys.owner] {
            match copy {
                Some(sealed) => {
                    out.part(&[1]);
                    out.part(sealed.nonce.as_slice());
                    out.part(sealed.ciphertext.as_slice());
                }
                None => {
                    out.part(&[0]);
                    out.part(&[]);
                    out.part(&[]);
                }
            }
        }
        out.u32(self.keys.people.len() as u32);
        for person in &self.keys.people {
            out.part(&person.user_id.to_be_bytes());
            out.part(person.wrapped_key.scheme.name().as_bytes());
            out.part(person.wrapped_key.encapsulated_key.as_slice());
            out.part(person.wrapped_key.ciphertext.as_slice());
        }
        // Format 3 adds the group copies; format 2 has none, and signs as it always did.
        // Format 4 signs as 3 does: only its details differ, and the format is signed.
        if self.format >= 3 {
            out.u32(self.keys.groups.len() as u32);
            for copy in &self.keys.groups {
                out.part(copy.group_id.as_bytes());
                out.u32(copy.generation);
                out.part(copy.wrapped_key.scheme.name().as_bytes());
                out.part(copy.wrapped_key.encapsulated_key.as_slice());
                out.part(copy.wrapped_key.ciphertext.as_slice());
            }
        }
        for sealed in [&self.overview, &self.details] {
            out.part(sealed.nonce.as_slice());
            out.part(sealed.ciphertext.as_slice());
        }
        out.finish()
    }
}

impl ItemKey {
    /// This key's copy for the item's folder, sealed with the folder key.
    pub fn seal_for_folder(
        &self,
        item: ItemId,
        folder: FolderId,
        folder_key: &FolderKey,
    ) -> Sealed {
        seal_part(
            &folder_key.cipher(),
            &folder_copy_aad(item, folder),
            self.as_bytes(),
        )
    }

    /// This key's copy for the item's owner, sealed with their personal key.
    pub fn seal_for_owner(&self, item: ItemId, owner: UserId, owner_keys: &AccountKeys) -> Sealed {
        seal_part(
            &owner_keys.personal_cipher(),
            &owner_copy_aad(item, owner),
            self.as_bytes(),
        )
    }
}

/// A folder's own metadata, encrypted with its key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderInfo {
    pub name: String,
}

impl FolderInfo {
    pub fn seal(&self, folder_id: FolderId, folder_key: &FolderKey) -> Result<Sealed, Error> {
        let plaintext = serde_json::to_vec(self)?;
        Ok(seal_part(
            &folder_key.cipher(),
            &folder_aad(folder_id),
            &plaintext,
        ))
    }

    pub fn open(
        sealed: &Sealed,
        folder_id: FolderId,
        folder_key: &FolderKey,
    ) -> Result<Self, Error> {
        let plaintext = open_part(&folder_key.cipher(), &folder_aad(folder_id), sealed)?;
        Ok(serde_json::from_slice(&plaintext)?)
    }
}

fn folder_aad(folder_id: FolderId) -> Vec<u8> {
    transcript("keystead/folder-info/v1", &[folder_id.as_bytes()])
}

fn folder_copy_aad(item: ItemId, folder: FolderId) -> Vec<u8> {
    transcript(
        "keystead/item-key/folder/v1",
        &[item.as_bytes(), folder.as_bytes()],
    )
}

fn owner_copy_aad(item: ItemId, owner: UserId) -> Vec<u8> {
    transcript(
        "keystead/item-key/personal/v1",
        &[item.as_bytes(), &owner.to_be_bytes()],
    )
}

fn open_key(cipher: &XChaCha20Poly1305, aad: &[u8], sealed: &Sealed) -> Result<ItemKey, Error> {
    let plaintext = Zeroizing::new(open_part(cipher, aad, sealed)?);
    let bytes: [u8; 32] = plaintext
        .as_slice()
        .try_into()
        .map_err(|_| Error::Decrypt)?;
    Ok(ItemKey::from_bytes(bytes))
}

pub(crate) fn seal_part(cipher: &XChaCha20Poly1305, aad: &[u8], plaintext: &[u8]) -> Sealed {
    let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
    let ciphertext = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .expect("XChaCha20-Poly1305 encryption cannot fail for in-memory data");
    Sealed {
        nonce: Bytes(nonce.to_vec()),
        ciphertext: Bytes(ciphertext),
    }
}

pub(crate) fn open_part(
    cipher: &XChaCha20Poly1305,
    aad: &[u8],
    sealed: &Sealed,
) -> Result<Vec<u8>, Error> {
    if sealed.nonce.as_slice().len() != 24 {
        return Err(Error::Decrypt);
    }
    let nonce = XNonce::from_slice(sealed.nonce.as_slice());
    cipher
        .decrypt(
            nonce,
            Payload {
                msg: sealed.ciphertext.as_slice(),
                aad,
            },
        )
        .map_err(|_| Error::Decrypt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::AccountSecret;

    const ALICE: UserId = UserId(1);
    const BOB: UserId = UserId(2);

    struct Fixture {
        alice: AccountKeys,
        bob: AccountKeys,
        folder_id: FolderId,
        folder_key: FolderKey,
        overview: Overview,
        details: Details,
    }

    fn fixture() -> Fixture {
        Fixture {
            alice: AccountKeys::derive(&AccountSecret::generate()),
            bob: AccountKeys::derive(&AccountSecret::generate()),
            folder_id: FolderId::random(),
            folder_key: FolderKey::generate(),
            overview: Overview {
                name: "GitHub".into(),
                username: "alice@example.com".into(),
                url: "https://github.com".into(),
                tags: vec!["engineering".into()],
                description: String::new(),
                one_time_code: false,
                fields: Vec::new(),
                shown_fields: Vec::new(),
                password_label: String::new(),
                tile_color: String::new(),
                tile_icon: String::new(),
                tile_image: Bytes::default(),
                sign_in: None,
                archived: None,
                related: Vec::new(),
                unknown: Unknown::default(),
            },
            details: Details {
                password: "correct horse battery staple".into(),
                notes: String::new(),
                otp: String::new(),
                fields: Vec::new(),
            },
        }
    }

    /// Alice's item in the folder, or (with `folder` false) her own outside any folder,
    /// shared with Bob directly if `with_bob`.
    fn seal(f: &Fixture, folder: bool, with_bob: bool) -> (EncryptedItem, ItemKey) {
        let id = ItemId::random();
        let key = ItemKey::generate();
        let mut keys = ItemKeys::default();
        let at = if folder {
            keys.folder = Some(key.seal_for_folder(id, f.folder_id, &f.folder_key));
            ItemVersion {
                id,
                folder_id: Some(f.folder_id),
                owner: None,
                version: 1,
                author: ALICE,
            }
        } else {
            keys.owner = Some(key.seal_for_owner(id, ALICE, &f.alice));
            ItemVersion {
                id,
                folder_id: None,
                owner: Some(ALICE),
                version: 1,
                author: ALICE,
            }
        };
        if with_bob {
            keys.people.push(PersonKey {
                user_id: BOB,
                wrapped_key: f.bob.public().wrap_item_key(&key, id).unwrap(),
            });
        }
        let item = EncryptedItem::seal(at, &key, keys, &f.alice, &f.overview, &f.details).unwrap();
        (item, key)
    }

    fn opens(
        item: &EncryptedItem,
        folder_key: Option<&FolderKey>,
        keys: &AccountKeys,
        me: UserId,
    ) -> bool {
        item.unlock(folder_key, keys, me)
            .and_then(|key| item.open_details(&key))
            .is_ok()
    }

    #[test]
    fn an_item_in_a_folder_opens_with_the_folder_key() {
        let f = fixture();
        let (item, key) = seal(&f, true, false);
        let opened = item.unlock(Some(&f.folder_key), &f.bob, BOB).unwrap();
        assert_eq!(item.open_overview(&opened).unwrap(), f.overview);
        assert_eq!(item.open_details(&key).unwrap(), f.details);
        assert!(item.verify(&f.alice.public()).is_ok());

        assert!(!opens(&item, Some(&FolderKey::generate()), &f.bob, BOB));
        assert!(!opens(&item, None, &f.alice, ALICE));
    }

    #[test]
    fn an_item_outside_folders_opens_only_for_its_owner() {
        let f = fixture();
        let (item, _) = seal(&f, false, false);
        assert!(opens(&item, None, &f.alice, ALICE));
        assert!(!opens(&item, None, &f.bob, BOB));
        // Bob claiming to be Alice still lacks her personal key.
        assert!(!opens(&item, None, &f.bob, ALICE));
        let none = GroupKeyring::default();
        assert!(item.reaches_directly(ALICE, &none));
        assert!(!item.reaches_directly(BOB, &none));
    }

    #[test]
    fn a_shared_item_opens_for_the_person_it_was_shared_with() {
        let f = fixture();
        let (item, _) = seal(&f, false, true);
        assert!(opens(&item, None, &f.bob, BOB));
        assert!(opens(&item, None, &f.alice, ALICE));
        assert!(item.reaches_directly(BOB, &GroupKeyring::default()));

        let stranger = AccountKeys::derive(&AccountSecret::generate());
        assert!(!opens(&item, None, &stranger, UserId(3)));
        assert!(!opens(&item, None, &stranger, BOB));

        // An item in a folder can be shared with someone outside it too.
        let (in_folder, _) = seal(&f, true, true);
        assert!(opens(&in_folder, None, &f.bob, BOB));
    }

    #[test]
    fn key_copies_are_bound_to_their_item_and_folder() {
        let f = fixture();
        let (item, _) = seal(&f, true, false);
        let mut moved = item.clone();
        moved.folder_id = Some(FolderId::random());
        assert!(!opens(&moved, Some(&f.folder_key), &f.bob, BOB));

        let (other, _) = seal(&f, true, false);
        let mut swapped = other.clone();
        swapped.keys = item.keys.clone();
        assert!(!opens(&swapped, Some(&f.folder_key), &f.bob, BOB));
    }

    #[test]
    fn the_signature_covers_who_can_open_it() {
        let f = fixture();
        let (item, key) = seal(&f, false, false);
        let mut added = item.clone();
        added.keys.people.push(PersonKey {
            user_id: BOB,
            wrapped_key: f.bob.public().wrap_item_key(&key, item.id).unwrap(),
        });
        assert!(added.verify(&f.alice.public()).is_err());

        let mut moved = item.clone();
        moved.owner = Some(BOB);
        assert!(moved.verify(&f.alice.public()).is_err());
    }

    #[test]
    fn parts_cannot_be_swapped_or_moved_to_another_version() {
        let f = fixture();
        let (item, key) = seal(&f, true, false);

        let mut swapped = item.clone();
        std::mem::swap(&mut swapped.overview, &mut swapped.details);
        assert!(swapped.open_overview(&key).is_err());

        let mut bumped = item.clone();
        bumped.version = 2;
        assert!(bumped.open_overview(&key).is_err());
        assert!(bumped.verify(&f.alice.public()).is_err());
    }

    #[test]
    fn tampering_or_a_wrong_author_fails_the_signature() {
        let f = fixture();
        let (mut item, _) = seal(&f, true, false);
        assert!(item.verify(&f.bob.public()).is_err());

        item.details.ciphertext.0[0] ^= 1;
        assert!(item.verify(&f.alice.public()).is_err());
    }

    #[test]
    fn fields_a_format_doesnt_sign_make_an_item_invalid() {
        let f = fixture();
        let stranger = AccountKeys::derive(&AccountSecret::generate());
        let invalid = |item: &EncryptedItem| {
            matches!(item.verify(&f.alice.public()), Err(Error::InvalidItem(_)))
        };

        // Format 2 doesn't sign copies for groups, so it can't have any: one slipped in
        // would be shared with on the next save.
        let (item, key) = seal(&f, true, true);
        assert_eq!(item.format, 2);
        assert!(item.verify(&f.alice.public()).is_ok());
        let mut with_group = item.clone();
        with_group.keys.groups.push(GroupKeyCopy {
            group_id: GroupId::random(),
            generation: 1,
            wrapped_key: stranger.public().wrap_item_key(&key, item.id).unwrap(),
        });
        assert!(invalid(&with_group));

        // Format 1 signs neither an owner nor key copies.
        let at = ItemVersion {
            id: ItemId::random(),
            folder_id: Some(f.folder_id),
            owner: None,
            version: 1,
            author: ALICE,
        };
        let first =
            EncryptedItem::seal_format_1(at, &f.folder_key, &f.alice, &f.overview, &f.details)
                .unwrap();
        let mut owned = first.clone();
        owned.owner = Some(BOB);
        assert!(invalid(&owned));
        let mut copied = first.clone();
        copied.keys.people.push(PersonKey {
            user_id: BOB,
            wrapped_key: stranger.public().wrap_item_key(&key, first.id).unwrap(),
        });
        assert!(invalid(&copied));

        // An item is in a folder or has an owner, with that copy, and each person once.
        let mut both = item.clone();
        both.owner = Some(ALICE);
        assert!(invalid(&both));
        let mut twice = item.clone();
        twice.keys.people.push(twice.keys.people[0].clone());
        assert!(invalid(&twice));
    }

    #[test]
    fn format_1_items_still_open_and_verify() {
        let f = fixture();
        let at = ItemVersion {
            id: ItemId::random(),
            folder_id: Some(f.folder_id),
            owner: None,
            version: 1,
            author: ALICE,
        };
        let item =
            EncryptedItem::seal_format_1(at, &f.folder_key, &f.alice, &f.overview, &f.details)
                .unwrap();
        assert_eq!(item.format, 1);
        assert!(item.verify(&f.alice.public()).is_ok());
        let key = item.unlock(Some(&f.folder_key), &f.bob, BOB).unwrap();
        assert_eq!(item.open_details(&key).unwrap(), f.details);
        assert!(item.unlock(None, &f.alice, ALICE).is_err());

        // Stored exactly as Keystead 0.1 wrote it: no format, owner or keys.
        let json = serde_json::to_value(&item).unwrap();
        for field in ["format", "owner", "keys"] {
            assert!(json.get(field).is_none(), "{field} was written");
        }
        let decoded: EncryptedItem = serde_json::from_value(json).unwrap();
        assert_eq!(decoded, item);
    }

    #[test]
    fn an_item_shared_with_a_group_is_format_3_and_opens_for_its_members() {
        use crate::groups::GroupEntry;
        use crate::keys::{GroupKeys, GroupSecret};

        let f = fixture();
        let group = GroupId::random();
        let secret = GroupSecret::generate();
        let group_keys = GroupKeys::derive(&secret);
        let mut entry = GroupEntry::first(group, "Support", &group_keys, vec![ALICE]);
        entry.sign(ALICE, &f.alice);

        let id = ItemId::random();
        let key = ItemKey::generate();
        let keys = ItemKeys {
            owner: Some(key.seal_for_owner(id, ALICE, &f.alice)),
            groups: vec![GroupKeyCopy {
                group_id: group,
                generation: 1,
                wrapped_key: group_keys.public().wrap_item_key(&key, id).unwrap(),
            }],
            ..ItemKeys::default()
        };
        let at = ItemVersion {
            id,
            folder_id: None,
            owner: Some(ALICE),
            version: 1,
            author: ALICE,
        };
        let item = EncryptedItem::seal(at, &key, keys, &f.alice, &f.overview, &f.details).unwrap();
        assert_eq!(item.format, 3);
        assert!(item.verify(&f.alice.public()).is_ok());

        // Bob is in the group, so his keyring has its keys.
        let mut keyring = GroupKeyring::default();
        keyring.add(&entry, secret, &[]).unwrap();
        let opened = item.unlock_with(None, &f.bob, BOB, &keyring).unwrap();
        assert_eq!(item.open_details(&opened).unwrap(), f.details);
        assert!(item.reaches_directly(BOB, &keyring));
        assert!(item.unlock(None, &f.bob, BOB).is_err());
        assert!(!item.reaches_directly(BOB, &GroupKeyring::default()));

        // The group copies are signed.
        let mut dropped = item.clone();
        dropped.keys.groups.clear();
        assert!(dropped.verify(&f.alice.public()).is_err());
        let mut bumped = item.clone();
        bumped.keys.groups[0].generation = 2;
        assert!(bumped.verify(&f.alice.public()).is_err());

        // Without groups it's format 2 again.
        let (plain, _) = seal(&f, false, true);
        assert_eq!(plain.format, 2);
    }

    #[test]
    fn unknown_formats_are_reported() {
        let f = fixture();
        let (mut item, _) = seal(&f, true, false);
        item.format = ITEM_FORMAT + 1;
        assert!(matches!(
            item.unlock(Some(&f.folder_key), &f.bob, BOB),
            Err(Error::UnsupportedFormat(format)) if format == ITEM_FORMAT + 1
        ));
    }

    #[test]
    fn a_one_time_code_makes_format_4() {
        let f = fixture();
        let (plain, _) = seal(&f, true, false);
        let key = plain.unlock(Some(&f.folder_key), &f.bob, BOB).unwrap();
        let mut details = plain.open_details(&key).unwrap();
        details.otp = "otpauth://totp/?secret=JBSWY3DPEHPK3PXP".into();
        let at = ItemVersion {
            id: plain.id,
            folder_id: plain.folder_id,
            owner: None,
            version: 2,
            author: ALICE,
        };
        // The overview says so whatever the caller passed, so lists can offer codes.
        let item = EncryptedItem::seal(
            at,
            &key,
            plain.keys.clone(),
            &f.alice,
            &f.overview,
            &details,
        )
        .unwrap();
        assert_eq!(item.format, 4);
        item.verify(&f.alice.public()).unwrap();
        assert!(item.open_overview(&key).unwrap().one_time_code);
        assert_eq!(item.open_details(&key).unwrap().otp, details.otp);
        // The format is signed: calling it 3, so an older app would open and save it
        // without the code, breaks the signature.
        let mut relabeled = item.clone();
        relabeled.format = 3;
        assert!(relabeled.verify(&f.alice.public()).is_err());
    }

    #[test]
    fn custom_fields_make_format_5() {
        let f = fixture();
        let (plain, _) = seal(&f, true, false);
        let key = plain.unlock(Some(&f.folder_key), &f.bob, BOB).unwrap();
        let mut details = plain.open_details(&key).unwrap();
        details.otp = "otpauth://totp/?secret=JBSWY3DPEHPK3PXP".into();
        details.fields = vec![
            CustomField {
                name: "PIN".into(),
                value: "4321".into(),
            },
            CustomField {
                name: "Recovery code".into(),
                value: "abcd-efgh".into(),
            },
        ];
        let at = ItemVersion {
            id: plain.id,
            folder_id: plain.folder_id,
            owner: None,
            version: 2,
            author: ALICE,
        };
        let item = EncryptedItem::seal(
            at,
            &key,
            plain.keys.clone(),
            &f.alice,
            &f.overview,
            &details,
        )
        .unwrap();
        // With a one-time code too, the fields decide: format 5.
        assert_eq!(item.format, 5);
        item.verify(&f.alice.public()).unwrap();
        assert_eq!(item.open_details(&key).unwrap(), details);
        // The overview names them, whatever the caller passed, so apps can show their rows.
        assert_eq!(
            item.open_overview(&key).unwrap().fields,
            ["PIN", "Recovery code"]
        );
        assert_eq!(
            format!("{:?}", details.fields[0]),
            "CustomField(redacted)",
            "values never show in logs"
        );
        // The format is signed: calling it 4, so an app from before custom fields would
        // open and save it without them, breaks the signature.
        let mut relabeled = item.clone();
        relabeled.format = 4;
        assert!(relabeled.verify(&f.alice.public()).is_err());

        // Without fields it goes back to format 4, for its code.
        details.fields.clear();
        let at = ItemVersion { version: 3, ..at };
        let item = EncryptedItem::seal(
            at,
            &key,
            plain.keys.clone(),
            &f.alice,
            &f.overview,
            &details,
        )
        .unwrap();
        assert_eq!(item.format, 4);
        assert!(item.open_overview(&key).unwrap().fields.is_empty());

        // A description alone makes format 5 too, and is in the overview, signed with it.
        let described = Overview {
            description: "The team's AWS root account".into(),
            ..f.overview.clone()
        };
        let at = ItemVersion { version: 4, ..at };
        let item =
            EncryptedItem::seal(at, &key, plain.keys.clone(), &f.alice, &described, &details)
                .unwrap();
        assert_eq!(item.format, 5);
        item.verify(&f.alice.public()).unwrap();
        assert_eq!(
            item.open_overview(&key).unwrap().description,
            "The team's AWS root account"
        );
    }

    #[test]
    fn a_named_password_makes_format_6() {
        let f = fixture();
        let (plain, _) = seal(&f, true, false);
        let key = plain.unlock(Some(&f.folder_key), &f.bob, BOB).unwrap();
        let details = plain.open_details(&key).unwrap();
        let named = Overview {
            password_label: "  Passphrase ".into(),
            ..f.overview.clone()
        };
        let at = ItemVersion {
            id: plain.id,
            folder_id: plain.folder_id,
            owner: None,
            version: 2,
            author: ALICE,
        };
        let item =
            EncryptedItem::seal(at, &key, plain.keys.clone(), &f.alice, &named, &details).unwrap();
        assert_eq!(item.format, 6);
        item.verify(&f.alice.public()).unwrap();
        let opened = item.open_overview(&key).unwrap();
        assert_eq!(opened.password_label, "Passphrase", "trimmed");
        assert_eq!(opened.password_name(), "Passphrase");
        // The format is signed: calling it 5, so an app from before names would open and
        // save it without one, breaks the signature.
        let mut relabeled = item.clone();
        relabeled.format = 5;
        assert!(relabeled.verify(&f.alice.public()).is_err());

        // Named "Password", in any case, it's kept as no name, in the format it had before.
        let plain_name = Overview {
            password_label: "password".into(),
            ..f.overview.clone()
        };
        let at = ItemVersion { version: 3, ..at };
        let item = EncryptedItem::seal(
            at,
            &key,
            plain.keys.clone(),
            &f.alice,
            &plain_name,
            &details,
        )
        .unwrap();
        assert_eq!(item.format, 2);
        let opened = item.open_overview(&key).unwrap();
        assert!(opened.password_label.is_empty());
        assert_eq!(opened.password_name(), "Password");
    }

    #[test]
    fn a_tiles_colour_or_icon_makes_format_7() {
        let f = fixture();
        let (plain, _) = seal(&f, true, false);
        let key = plain.unlock(Some(&f.folder_key), &f.bob, BOB).unwrap();
        let details = plain.open_details(&key).unwrap();
        let at = ItemVersion {
            id: plain.id,
            folder_id: plain.folder_id,
            owner: None,
            version: 2,
            author: ALICE,
        };
        let tiled = Overview {
            tile_color: " indigo ".into(),
            tile_icon: "symbol:database".into(),
            ..f.overview.clone()
        };
        let item =
            EncryptedItem::seal(at, &key, plain.keys.clone(), &f.alice, &tiled, &details).unwrap();
        assert_eq!(item.format, 7);
        item.verify(&f.alice.public()).unwrap();
        let opened = item.open_overview(&key).unwrap();
        assert_eq!(
            (opened.tile_color.as_str(), opened.tile_icon.as_str()),
            ("indigo", "symbol:database")
        );
        // The format is signed: an app from before tiles can't be handed it as format 6.
        let mut relabeled = item.clone();
        relabeled.format = 6;
        assert!(relabeled.verify(&f.alice.public()).is_err());

        // An emoji alone does it too, and one a newer app might write is kept as it is.
        let emoji = Overview {
            tile_icon: "emoji:🛰️".into(),
            ..f.overview.clone()
        };
        let at = ItemVersion { version: 3, ..at };
        let item =
            EncryptedItem::seal(at, &key, plain.keys.clone(), &f.alice, &emoji, &details).unwrap();
        assert_eq!(item.format, 7);
        assert_eq!(item.open_overview(&key).unwrap().tile_icon, "emoji:🛰️");

        // Back to the letter on the automatic colour, it's the format it was before.
        let at = ItemVersion { version: 4, ..at };
        let item = EncryptedItem::seal(
            at,
            &key,
            plain.keys.clone(),
            &f.alice,
            &f.overview,
            &details,
        )
        .unwrap();
        assert_eq!(item.format, 2);
    }

    #[test]
    fn a_website_icon_makes_format_8_and_unknown_keys_are_kept() {
        let f = fixture();
        let (plain, _) = seal(&f, true, false);
        let key = plain.unlock(Some(&f.folder_key), &f.bob, BOB).unwrap();
        let details = plain.open_details(&key).unwrap();
        let at = ItemVersion {
            id: plain.id,
            folder_id: plain.folder_id,
            owner: None,
            version: 2,
            author: ALICE,
        };
        let iconed = Overview {
            tile_image: Bytes(b"\x89PNG fake".to_vec()),
            ..f.overview.clone()
        };
        let item =
            EncryptedItem::seal(at, &key, plain.keys.clone(), &f.alice, &iconed, &details).unwrap();
        assert_eq!(item.format, 8);
        item.verify(&f.alice.public()).unwrap();
        assert_eq!(
            item.open_overview(&key).unwrap().tile_image,
            iconed.tile_image
        );
        let mut relabeled = item.clone();
        relabeled.format = 7;
        assert!(relabeled.verify(&f.alice.public()).is_err());

        // A key from a newer app survives opening and sealing here, as it was.
        let newer: Overview =
            serde_json::from_str(r#"{"name":"GitHub","tile_badge":{"text":"2FA"}}"#).unwrap();
        assert_eq!(newer.unknown.0["tile_badge"]["text"], "2FA");
        let at = ItemVersion { version: 3, ..at };
        let item =
            EncryptedItem::seal(at, &key, plain.keys.clone(), &f.alice, &newer, &details).unwrap();
        let kept = item.open_overview(&key).unwrap();
        assert_eq!(kept.unknown, newer.unknown);
        assert!(
            serde_json::to_string(&kept)
                .unwrap()
                .contains(r#""tile_badge":{"text":"2FA"}"#)
        );
    }

    #[test]
    fn a_way_to_sign_in_makes_format_8() {
        let f = fixture();
        let (plain, _) = seal(&f, true, false);
        let key = plain.unlock(Some(&f.folder_key), &f.bob, BOB).unwrap();
        let details = plain.open_details(&key).unwrap();
        let at = ItemVersion {
            id: plain.id,
            folder_id: plain.folder_id,
            owner: None,
            version: 2,
            author: ALICE,
        };
        let account = ItemId::random();
        let signing_in = Overview {
            sign_in: Some(SignIn {
                with: " google ".into(),
                login: Some(account),
                ..SignIn::default()
            }),
            ..f.overview.clone()
        };
        let item = EncryptedItem::seal(
            at,
            &key,
            plain.keys.clone(),
            &f.alice,
            &signing_in,
            &details,
        )
        .unwrap();
        assert_eq!(item.format, 8);
        let opened = item.open_overview(&key).unwrap().sign_in.unwrap();
        assert_eq!(opened.with, "google");
        assert_eq!(opened.login, Some(account));
        assert_eq!(opened.name(), "Google");

        // Nothing to say is a password, and no format 8.
        let blank = Overview {
            sign_in: Some(SignIn {
                with: "  ".into(),
                ..SignIn::default()
            }),
            ..f.overview.clone()
        };
        let at = ItemVersion { version: 3, ..at };
        let item =
            EncryptedItem::seal(at, &key, plain.keys.clone(), &f.alice, &blank, &details).unwrap();
        assert_eq!(item.format, 2);
        assert_eq!(item.open_overview(&key).unwrap().sign_in, None);

        // A key a newer app adds inside it survives here, as it was.
        let newer: Overview =
            serde_json::from_str(r#"{"name":"Wiki","sign_in":{"with":"okta","tenant":"acme"}}"#)
                .unwrap();
        let sign_in = newer.sign_in.clone().unwrap();
        assert_eq!(sign_in.name(), "Okta");
        assert_eq!(sign_in.unknown.0["tenant"], "acme");
        let at = ItemVersion { version: 4, ..at };
        let item =
            EncryptedItem::seal(at, &key, plain.keys.clone(), &f.alice, &newer, &details).unwrap();
        assert_eq!(item.open_overview(&key).unwrap().sign_in, newer.sign_in);
    }

    #[test]
    fn an_archived_login_is_format_8_and_keeps_why() {
        let f = fixture();
        let (plain, _) = seal(&f, true, false);
        let key = plain.unlock(Some(&f.folder_key), &f.bob, BOB).unwrap();
        let details = plain.open_details(&key).unwrap();
        let at = ItemVersion {
            id: plain.id,
            folder_id: plain.folder_id,
            owner: None,
            version: 2,
            author: ALICE,
        };
        let archived = Overview {
            archived: Some(Archived {
                at: 1_796_000_000,
                reason: "Account closed".into(),
                ..Archived::default()
            }),
            ..f.overview.clone()
        };
        let item = EncryptedItem::seal(at, &key, plain.keys.clone(), &f.alice, &archived, &details)
            .unwrap();
        assert_eq!(item.format, 8);
        assert_eq!(
            item.open_overview(&key).unwrap().archived,
            archived.archived
        );
        // Archived with its folder, it says which.
        let folder = FolderId::random();
        let with_folder = Overview {
            archived: Some(Archived {
                folder: Some(folder),
                ..archived.archived.clone().unwrap()
            }),
            ..f.overview.clone()
        };
        let at = ItemVersion { version: 3, ..at };
        let item = EncryptedItem::seal(
            at,
            &key,
            plain.keys.clone(),
            &f.alice,
            &with_folder,
            &details,
        )
        .unwrap();
        assert_eq!(item.format, 8);
        let opened = item.open_overview(&key).unwrap().archived.unwrap();
        assert_eq!(opened.folder, Some(folder));
        assert_eq!(opened.reason, "Account closed");
        // Unarchived, it goes back to the format it would otherwise be.
        let at = ItemVersion { version: 4, ..at };
        let item = EncryptedItem::seal(
            at,
            &key,
            plain.keys.clone(),
            &f.alice,
            &f.overview,
            &details,
        )
        .unwrap();
        assert_eq!(item.format, 2);
    }

    #[test]
    fn related_logins_are_format_8_and_keep_what_a_newer_app_added() {
        let f = fixture();
        let (plain, _) = seal(&f, true, false);
        let key = plain.unlock(Some(&f.folder_key), &f.bob, BOB).unwrap();
        let details = plain.open_details(&key).unwrap();
        let at = ItemVersion {
            id: plain.id,
            folder_id: plain.folder_id,
            owner: None,
            version: 2,
            author: ALICE,
        };
        let keys = plain.keys.clone();
        let voip = ItemId::random();
        let related = Overview {
            related: vec![Related {
                login: voip,
                label: "  Phone number ".into(),
                unknown: Unknown::default(),
            }],
            ..f.overview.clone()
        };
        let item =
            EncryptedItem::seal(at, &key, keys.clone(), &f.alice, &related, &details).unwrap();
        assert_eq!(item.format, 8);
        let opened = item.open_overview(&key).unwrap().related;
        assert_eq!(opened.len(), 1);
        assert_eq!(
            (opened[0].login, opened[0].label.as_str()),
            (voip, "Phone number")
        );

        // A key a newer app put inside one stays when this one saves the login again.
        let json = format!(
            r#"{{"name":"Bank","related":[{{"login":"{voip}","label":"Phone","since":3}}]}}"#
        );
        let newer: Overview = serde_json::from_str(&json).unwrap();
        assert_eq!(newer.related[0].unknown.0["since"], 3);
        let at = ItemVersion { version: 3, ..at };
        let item = EncryptedItem::seal(at, &key, keys, &f.alice, &newer, &details).unwrap();
        assert_eq!(item.open_overview(&key).unwrap().related, newer.related);
    }

    #[test]
    fn shown_fields_are_format_8_and_keep_their_places() {
        let f = fixture();
        let (plain, _) = seal(&f, true, false);
        let key = plain.unlock(Some(&f.folder_key), &f.bob, BOB).unwrap();
        let at = ItemVersion {
            id: plain.id,
            folder_id: plain.folder_id,
            owner: None,
            version: 2,
            author: ALICE,
        };
        let field = |name: &str, value: &str| CustomField {
            name: name.into(),
            value: value.into(),
        };
        // Account ID shown, between two hidden ones; an empty row left out first.
        let (hidden, shown) = split_fields([
            (field("PIN", "1234"), true),
            (field("", ""), false),
            (field("Account ID", "1234-5678"), false),
            (field("Recovery code", "abcd"), true),
        ]);
        assert_eq!(
            hidden
                .iter()
                .map(|field| field.name.as_str())
                .collect::<Vec<_>>(),
            ["PIN", "Recovery code"]
        );
        assert_eq!(
            shown
                .iter()
                .map(|field| (field.name.as_str(), field.value.as_str(), field.at))
                .collect::<Vec<_>>(),
            [("Account ID", "1234-5678", 1)]
        );
        let mut details = f.details.clone();
        details.fields = hidden;
        let overview = Overview {
            shown_fields: shown,
            ..f.overview.clone()
        };
        let item = EncryptedItem::seal(at, &key, plain.keys.clone(), &f.alice, &overview, &details)
            .unwrap();
        assert_eq!(item.format, 8);
        let opened = item.open_overview(&key).unwrap();
        assert_eq!(opened.fields, ["PIN", "Recovery code"]);
        assert_eq!(opened.field_names(), ["PIN", "Account ID", "Recovery code"]);
        // Only the hidden values are in the details.
        let opened_details = item.open_details(&key).unwrap();
        assert_eq!(opened_details.fields.len(), 2);

        // With hidden ones gone, as an app from before shown fields can remove them, a
        // shown one past the end comes last, and two keep their order.
        let after = Overview {
            fields: vec!["PIN".into()],
            shown_fields: vec![
                ShownField {
                    name: "Region".into(),
                    at: 5,
                    ..ShownField::default()
                },
                ShownField {
                    name: "Account ID".into(),
                    at: 1,
                    ..ShownField::default()
                },
            ],
            ..Overview::default()
        };
        assert_eq!(after.field_names(), ["PIN", "Account ID", "Region"]);

        // A key a newer app put inside one stays.
        let newer: Overview = serde_json::from_str(
            r#"{"name":"Bank","shown_fields":[{"name":"Region","value":"eu","at":0,"kind":"url"}]}"#,
        )
        .unwrap();
        assert_eq!(newer.shown_fields[0].unknown.0["kind"], "url");
        let json = serde_json::to_value(&newer).unwrap();
        assert_eq!(json["shown_fields"][0]["kind"], "url");
    }

    #[test]
    fn sign_in_names() {
        assert_eq!(sign_in_name("email"), "By email");
        assert_eq!(sign_in_name("github"), "GitHub");
        assert_eq!(sign_in_name("other: Company SSO "), "Company SSO");
        assert_eq!(sign_in_name("okta"), "Okta");
        assert_eq!(sign_in_name(""), "");
    }

    #[test]
    fn tombstones_are_signed() {
        let f = fixture();
        let (item, _) = seal(&f, false, true);
        let at = ItemVersion {
            id: item.id,
            folder_id: None,
            owner: Some(ALICE),
            version: 2,
            author: BOB,
        };
        let tombstone = EncryptedItem::tombstone(at, item.keys.clone(), &f.bob);
        assert!(tombstone.deleted);
        assert!(tombstone.verify(&f.bob.public()).is_ok());
        assert!(tombstone.reaches_directly(BOB, &GroupKeyring::default()));

        let mut undeleted = tombstone.clone();
        undeleted.deleted = false;
        assert!(undeleted.verify(&f.bob.public()).is_err());
    }

    #[test]
    fn items_survive_json() {
        let f = fixture();
        let (item, _) = seal(&f, false, true);
        let json = serde_json::to_value(&item).unwrap();
        assert_eq!(json["format"], 2);
        assert!(json.get("folder_id").is_none());
        let decoded: EncryptedItem = serde_json::from_value(json).unwrap();
        assert_eq!(decoded, item);
        assert!(decoded.verify(&f.alice.public()).is_ok());
    }

    #[test]
    fn folder_info_is_bound_to_its_folder() {
        let key = FolderKey::generate();
        let folder = FolderId::random();
        let info = FolderInfo {
            name: "Engineering".into(),
        };
        let sealed = info.seal(folder, &key).unwrap();
        assert_eq!(FolderInfo::open(&sealed, folder, &key).unwrap(), info);
        assert!(FolderInfo::open(&sealed, FolderId::random(), &key).is_err());
    }

    #[test]
    fn a_folder_key_chain_opens_older_keys_only_in_order() {
        let folder = FolderId::random();
        let old = FolderKey::generate();
        let new = FolderKey::generate();
        let link = new.seal_previous(&old, folder, 1);
        let opened = new.open_previous(&link, folder, 1).unwrap();
        assert_eq!(opened.as_bytes(), old.as_bytes());
        assert!(old.open_previous(&link, folder, 1).is_err());
        assert!(new.open_previous(&link, folder, 2).is_err());
        assert!(new.open_previous(&link, FolderId::random(), 1).is_err());
    }

    #[test]
    fn an_escrowed_folder_key_opens_with_its_owners_personal_key_only() {
        let f = fixture();
        let folder = FolderId::random();
        let key = FolderKey::generate();
        let me = UserId(2);
        let sealed = key.seal_for_escrow(&f.alice, folder, 3, me);
        let personal = f.alice.personal_key();
        let opened = personal
            .open_escrowed_folder_key(&sealed, folder, 3, me)
            .unwrap();
        assert_eq!(opened.as_bytes(), key.as_bytes());
        assert!(
            personal
                .open_escrowed_folder_key(&sealed, folder, 2, me)
                .is_err()
        );
        assert!(
            personal
                .open_escrowed_folder_key(&sealed, FolderId::random(), 3, me)
                .is_err()
        );
        assert!(
            personal
                .open_escrowed_folder_key(&sealed, folder, 3, UserId(3))
                .is_err()
        );
        assert!(
            f.bob
                .personal_key()
                .open_escrowed_folder_key(&sealed, folder, 3, me)
                .is_err()
        );
    }

    #[test]
    fn details_never_print() {
        assert_eq!(format!("{:?}", fixture().details), "Details(redacted)");
    }
    /// An item whose content doesn't decode says where, never what it said: serde's own
    /// message would quote it.
    #[test]
    fn errors_about_decrypted_content_never_quote_it() {
        let keys = AccountKeys::derive(&AccountSecret::generate());
        let key = ItemKey::generate();
        let at = ItemVersion {
            id: ItemId::random(),
            folder_id: None,
            owner: Some(UserId(1)),
            version: 1,
            author: UserId(1),
        };
        let item_keys = ItemKeys {
            owner: Some(key.seal_for_owner(at.id, UserId(1), &keys)),
            ..ItemKeys::default()
        };
        let overview = Overview {
            name: "Bank".into(),
            ..Overview::default()
        };
        let details = Details {
            password: "pw".into(),
            notes: String::new(),
            otp: String::new(),
            fields: Vec::new(),
        };
        let mut item =
            EncryptedItem::seal(at, &key, item_keys, &keys, &overview, &details).unwrap();
        item.overview = seal_part(
            &key.cipher(),
            &item.part_aad("overview"),
            br#"{"name": "Bank", "one_time_code": "hunter2-secret"}"#,
        );
        item.details = seal_part(
            &key.cipher(),
            &item.part_aad("details"),
            br#"{"password": 7, "notes": "hunter2-secret"}"#,
        );
        for error in [
            item.open_overview(&key).unwrap_err(),
            item.open_details(&key).unwrap_err(),
        ] {
            let shown = format!("{error} {error:?}");
            assert!(shown.contains("unexpected content"), "{shown}");
            assert!(
                !shown.contains("hunter2") && !shown.contains("`7`"),
                "{shown}"
            );
        }
    }
}
