//! The Keystead client, exposed to Swift and C#. UniFFI generates the Swift side from the
//! `#[uniffi::export]` items here (`apps/macos/scripts/build-core.sh` runs the generator),
//! and uniffi-bindgen-cs the C# side (`apps/windows/scripts/build-core.ps1`).
//!
//! Keep this layer thin: it converts types and errors, and the logic stays in
//! `keystead-client` and `keystead-core`. The account keys live inside [`Vault`] and never
//! cross into Swift or C#; only what the user asks to see does.

use std::fmt;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use zeroize::Zeroizing;

use keystead_client::SettingsSaved as CoreSettingsSaved;
use keystead_client::{
    EditOutcome, GroupShareRow, InviteInfo, MemberRow, NewAccount, ShareWith, SyncSummary,
};
use keystead_core::api::{KeyStorage, Role as CoreRole};
use keystead_core::encoding::Bytes;
use keystead_core::ids::{DeviceId, ItemId, UserId};
use keystead_core::items::{
    CustomField, Details, Overview, Related, ShownField, SignIn, fields_in_order, split_fields,
};
use keystead_core::keys::{
    AccountKeys, AccountSecret, DeviceKeyScheme, DevicePublicKey, SoftwareDeviceKey, WindowsHello,
    WindowsPassword, WrappedKey,
};
use keystead_core::settings::HealthProblem as CoreHealthProblem;
use keystead_core::software_keys::{SoftwareKeys, SoftwareKeysError};

uniffi::setup_scaffolding!();

#[derive(Debug, uniffi::Error)]
pub enum CoreError {
    /// The caller passed something malformed.
    InvalidInput { message: String },
    /// The operation failed: server, decryption or storage.
    Failed { message: String },
    /// The server gave no answer, and why in plain words: a phrase, for the app to make a
    /// sentence of or to put in one.
    NoAnswer { message: String },
    /// The passphrase doesn't open the file: ask again, as for a wrong password.
    WrongPassphrase { message: String },
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput { message }
            | Self::Failed { message }
            | Self::NoAnswer { message }
            | Self::WrongPassphrase { message } => f.write_str(message),
        }
    }
}

impl std::error::Error for CoreError {}

impl From<anyhow::Error> for CoreError {
    fn from(error: anyhow::Error) -> Self {
        let message = format!("{error:#}");
        if keystead_client::http::is_no_answer(&error) {
            Self::NoAnswer { message }
        } else {
            Self::Failed { message }
        }
    }
}

/// Lets a Swift signer report an error UniFFI didn't expect.
impl From<uniffi::UnexpectedUniFFICallbackError> for CoreError {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failed {
            message: error.reason,
        }
    }
}

/// The device's sign-in key. The Mac app implements it with a Secure Enclave key, the
/// Windows app with a key in the TPM or, on a PC without one, with a `SoftwareSigner`.
#[uniffi::export(with_foreign)]
pub trait DeviceSigner: Send + Sync {
    /// The public key: P-256, SEC1-encoded (65 bytes, uncompressed), for a key in a security
    /// chip; or a `SoftwareSigner`'s, Ed25519 (32 bytes).
    fn public_key(&self) -> Vec<u8>;
    /// An ECDSA P-256 signature with SHA-256 over `message`, as raw r‖s (64 bytes); or a
    /// `SoftwareSigner`'s, Ed25519 (64 bytes).
    fn sign(&self, message: Vec<u8>) -> Result<Vec<u8>, CoreError>;
}

/// An Ed25519 public key's length, in bytes.
const SOFTWARE_KEY_LENGTH: usize = 32;

/// The sign-in key of a device without a security chip: made and used here, and kept only
/// sealed for its password (`seal_software_keys`). The app's `DeviceSigner` passes it on.
#[derive(uniffi::Object)]
pub struct SoftwareSigner(SoftwareDeviceKey);

#[uniffi::export]
impl SoftwareSigner {
    /// A new key.
    #[uniffi::constructor]
    pub fn generate() -> Self {
        Self(SoftwareDeviceKey::generate())
    }

    pub fn public_key(&self) -> Vec<u8> {
        self.0.public().key.0
    }

    pub fn sign(&self, message: Vec<u8>) -> Vec<u8> {
        self.0.sign(&message).0
    }
}

/// A device's keys, opened with its password (`open_software_keys`).
#[derive(uniffi::Record)]
pub struct OpenedSoftwareKeys {
    pub signer: Arc<SoftwareSigner>,
    pub account_secret: Vec<u8>,
    /// While a change of the Recovery Kit started on this device waits: its new secret.
    pub new_account_secret: Option<Vec<u8>>,
}

/// What's wrong with `password` for protecting a device's keys on its own, in words for
/// under its field; nil if nothing is.
#[uniffi::export]
pub fn device_password_problem(password: String) -> Option<String> {
    keystead_client::device_password_problem(&password)
}

/// A password for a device's keys on their own, easy to type: five unrelated words.
#[uniffi::export]
pub fn suggest_device_password() -> String {
    keystead_core::software_keys::suggest_password().to_string()
}

/// Seals a device's keys for `password`, on one without a security chip, as JSON for the app
/// to keep (docs/format.md, "Keys without a security chip"). Takes about a second.
#[uniffi::export]
pub fn seal_software_keys(
    password: String,
    signer: Arc<SoftwareSigner>,
    account_secret: Vec<u8>,
    new_account_secret: Option<Vec<u8>>,
) -> Result<String, CoreError> {
    if let Some(problem) = device_password_problem(password.clone()) {
        return Err(CoreError::InvalidInput { message: problem });
    }
    let secret = account_secret_from(account_secret)?;
    let new_secret = new_account_secret.map(account_secret_from).transpose()?;
    let sealed = SoftwareKeys::seal(&password, &signer.0, &secret, new_secret.as_ref())
        .map_err(|error| invalid(&error.to_string()))?;
    serde_json::to_string(&sealed).map_err(|error| CoreError::Failed {
        message: error.to_string(),
    })
}

/// Opens a device's keys sealed by `seal_software_keys`; `WrongPassphrase` if the password
/// isn't the one. Takes about a second, as every guess would.
#[uniffi::export]
pub fn open_software_keys(
    sealed: String,
    password: String,
) -> Result<OpenedSoftwareKeys, CoreError> {
    let sealed: SoftwareKeys = serde_json::from_str(&sealed).map_err(|_| CoreError::Failed {
        message: SoftwareKeysError::Unreadable.to_string(),
    })?;
    let opened = sealed.open(&password).map_err(|error| match error {
        SoftwareKeysError::WrongPassword => CoreError::WrongPassphrase {
            message: error.to_string(),
        },
        _ => CoreError::Failed {
            message: error.to_string(),
        },
    })?;
    Ok(OpenedSoftwareKeys {
        signer: Arc::new(SoftwareSigner(opened.sign_in_key)),
        account_secret: opened.account_secret.as_bytes().to_vec(),
        new_account_secret: opened
            .new_account_secret
            .map(|secret| secret.as_bytes().to_vec()),
    })
}

/// A change of the Recovery Kit started on this device is over: `sealed` with the new
/// account secret as the account's if it's `done`, otherwise without it. Needs no password.
#[uniffi::export]
pub fn software_keys_after_kit_change(sealed: String, done: bool) -> Result<String, CoreError> {
    let failed = |message: String| CoreError::Failed { message };
    let sealed: SoftwareKeys = serde_json::from_str(&sealed)
        .map_err(|_| failed(SoftwareKeysError::Unreadable.to_string()))?;
    serde_json::to_string(&sealed.after_kit_change(done)).map_err(|error| failed(error.to_string()))
}

/// The server an invite, a recovery line or another device's setup line names; nil if
/// `text` is none of them.
#[uniffi::export]
pub fn server_in_line(text: String) -> Option<String> {
    InviteInfo::parse(&text)
        .map(|invite| invite.server)
        .or_else(|_| keystead_client::DeviceSetupLine::parse(&text).map(|line| line.server))
        .ok()
        .or_else(|| recovery_line(&text).ok().map(|line| line.server))
}

/// Whether the team on `server` takes devices without a security chip (0.55.0 and later),
/// asked before anything is set up; nil if its server is older and doesn't know them.
#[uniffi::export]
pub fn takes_software_devices(server: String) -> Result<Option<bool>, CoreError> {
    Ok(keystead_client::takes_software_devices(&server)?)
}

/// Whether the team takes devices without a security chip, and who has one: for its owner.
#[derive(uniffi::Record)]
pub struct SoftwareDevices {
    pub allowed: bool,
    /// Everyone with such a device, by id.
    pub people: Vec<i64>,
}

/// Presents a Swift signer to the client library.
struct SignerAdapter(Arc<dyn DeviceSigner>);

impl keystead_client::DeviceSigner for SignerAdapter {
    fn public_key(&self) -> DevicePublicKey {
        let key = self.0.public_key();
        DevicePublicKey {
            scheme: if key.len() == SOFTWARE_KEY_LENGTH {
                DeviceKeyScheme::Ed25519
            } else {
                DeviceKeyScheme::EcdsaP256Sha256
            },
            key: Bytes(key),
        }
    }

    /// Only a `SoftwareSigner` has an Ed25519 key: security chips make P-256 ones.
    fn key_storage(&self) -> Option<KeyStorage> {
        Some(if self.0.public_key().len() == SOFTWARE_KEY_LENGTH {
            KeyStorage::Password
        } else {
            KeyStorage::Hardware
        })
    }

    fn sign(&self, message: &[u8]) -> anyhow::Result<Bytes> {
        Ok(Bytes(self.0.sign(message.to_vec())?))
    }
}

/// Hears how far a long job has got, such as deleting folders, for a progress bar: `done`
/// of `total`. Called on the thread doing the job. Returns whether to go on: a job that
/// can stop part way, such as deleting logins for good, stops there; one that can't,
/// such as deleting folders, goes on either way.
#[uniffi::export(with_foreign)]
pub trait JobProgress: Send + Sync {
    fn advanced(&self, done: u64, total: u64) -> bool;
}

/// What sharing several logins did.
#[derive(uniffi::Record)]
pub struct SharedLogins {
    pub shared: u32,
    /// Ones you can only view or edit, which only their managers can share.
    pub not_managed: u32,
    /// Ones the person or group already had directly, or the person made.
    pub already: u32,
    /// Ones others kept saving newer versions of meanwhile, to share again.
    pub changed_first: u32,
}

/// A picture to put on a login's tile in [`Vault::set_tile_images`].
#[derive(uniffi::Record)]
pub struct TileImageUpdate {
    pub item_id: String,
    pub png: Vec<u8>,
}

/// What changing several logins' tiles at once did.
#[derive(uniffi::Record)]
pub struct ChangedLogins {
    pub changed: u32,
    pub unchanged: u32,
    pub view_only: u32,
    pub changed_first: u32,
}

impl From<keystead_client::ArchivedMany> for ChangedLogins {
    fn from(summary: keystead_client::ArchivedMany) -> Self {
        Self {
            changed: count(summary.changed),
            unchanged: count(summary.unchanged),
            view_only: count(summary.view_only),
            changed_first: count(summary.changed_first),
        }
    }
}

/// What moving several logins at once did.
#[derive(uniffi::Record)]
pub struct MovedLogins {
    pub moved: u32,
    pub already: u32,
    pub not_allowed: u32,
    pub changed_first: u32,
}

impl From<keystead_client::MovedMany> for MovedLogins {
    fn from(summary: keystead_client::MovedMany) -> Self {
        Self {
            moved: count(summary.moved),
            already: count(summary.already),
            not_allowed: count(summary.not_allowed),
            changed_first: count(summary.changed_first),
        }
    }
}

/// What the server supports according to the last cached health check or local profile
/// state, read without contacting the server.
#[derive(uniffi::Record, Clone, Copy)]
pub struct LocalAbilities {
    pub names_passwords: bool,
    pub tiles: bool,
    pub website_icons: bool,
    pub sign_in: bool,
    pub related: bool,
    pub archive: bool,
    pub avatars: bool,
}

impl From<keystead_client::LocalAbilities> for LocalAbilities {
    fn from(abilities: keystead_client::LocalAbilities) -> Self {
        Self {
            names_passwords: abilities.names_passwords,
            tiles: abilities.tiles,
            website_icons: abilities.website_icons,
            sign_in: abilities.sign_in,
            related: abilities.related,
            archive: abilities.archive,
            avatars: abilities.avatars,
        }
    }
}

/// Everything the desktop apps need from the local copy on unlock or after a sync, read
/// under a single vault lock without contacting the server.
#[derive(uniffi::Record)]
pub struct LocalSnapshot {
    pub identity: Identity,
    pub items: Vec<ItemSummary>,
    pub archived_folders: Vec<String>,
    pub too_new: u32,
    pub folders: Vec<FolderSummary>,
    pub to_change: Vec<ToChange>,
    pub groups: Vec<GroupSummary>,
    pub known_users: Vec<User>,
    pub kit_devices: Vec<AccountDevice>,
    pub kit_change: Option<KitChange>,
    pub kit_change_ended: Option<KitChangeEnded>,
    pub owner_change_notice: Option<OwnerChangeNotice>,
    pub abilities: LocalAbilities,
}

/// A site whose icon some logins can take, fetched once for them all.
#[derive(uniffi::Record)]
pub struct WebsiteIconJob {
    /// Its whole host, without a leading "www.", for saying which site had no icon.
    pub site: String,
    /// The website to fetch the icon from.
    pub url: String,
    /// The icon a login here already keeps for the site, so it needn't be fetched.
    pub saved: Option<Vec<u8>>,
    pub item_ids: Vec<String>,
}

#[derive(uniffi::Record)]
pub struct Identity {
    pub name: String,
    pub user_id: i64,
    pub fingerprint: String,
    pub server: String,
    pub is_owner: bool,
    /// The owner's fingerprint, as this device pinned it. Recovery kits carry it.
    pub owner_fingerprint: String,
    /// The owner keeps this account's personal key in escrow, to recover its own logins and
    /// the folders only it is in.
    pub escrow: bool,
    /// The owner has started a recovery for this account; cancel it if it wasn't asked for.
    pub recovering: bool,
    /// False for a server at an http:// address on another machine, which Macs added before
    /// 0.18.0 could use: anyone on the network could read and change what goes to it.
    pub private_connection: bool,
}

/// A recovery the owner started, waiting for approval.
#[derive(uniffi::Record)]
pub struct PendingRecovery {
    /// The person has used the line on their new device. Its fingerprint isn't here: the
    /// owner hears it from them, and approving checks it.
    pub claimed: bool,
    /// Their own logins and folders come back too: their personal key is in escrow.
    pub escrow: bool,
    /// They're changing their Recovery Kit from a device they have, not recovering: the
    /// new keys' fingerprint is on that device (0.40.0 and later).
    pub kit_change: bool,
}

/// A change of this account's Recovery Kit while it waits (0.40.0 and later).
#[derive(uniffi::Record)]
pub struct KitChange {
    /// Started on this device, which finishes it; keep its new secret until a sync says
    /// `kit_changed` or `kit_change_ended`.
    pub here: bool,
    /// The device it was started on. Signing out of it or removing it ends the change
    /// without being done: say so first.
    pub device_id: String,
    pub device_name: String,
    /// Unix seconds.
    pub started_at: i64,
    /// A member's change lapses then unless the owner approves it; the owner's takes
    /// effect then. Unix seconds.
    pub until: i64,
    /// When it lapses if it isn't done, in Unix seconds; none for the owner's on a server
    /// before 0.56.0, where it waits until it's cancelled.
    pub lapses_at: Option<i64>,
    /// The new keys' fingerprint, which a member reads to the owner.
    pub fingerprint: String,
    /// The owner's own change, which waits until `until` instead of for an approval.
    pub owner: bool,
}

/// What starting a change of the kit gives (`Vault::start_kit_change`).
#[derive(uniffi::Record)]
pub struct KitChangeStarted {
    /// The new keys' fingerprint.
    pub fingerprint: String,
    /// Why it isn't known whether it started, if the server's answer never came.
    pub unanswered: Option<String>,
}

/// A change of this account's Recovery Kit that ended without being done: say so until
/// it's dismissed, on whichever device. The new kit from it opens nothing; the one from
/// before still works.
#[derive(uniffi::Record)]
pub struct KitChangeEnded {
    /// The device it was started on; empty if it has no name.
    pub device_name: String,
    /// It was started on this device.
    pub here: bool,
    /// It was the owner's own.
    pub owner: bool,
    pub why: KitChangeEnd,
}

/// Why a change of a Recovery Kit ended without being done.
#[derive(uniffi::Enum)]
pub enum KitChangeEnd {
    /// On one of the account's devices, or, a member's, by the owner.
    Cancelled,
    /// The device it was started on was signed out or removed.
    DeviceGone,
    /// The owner didn't approve a member's in time, or the device the owner's was started
    /// on wasn't there to finish it.
    Lapsed,
    /// It never started: the server didn't answer when this device asked for it, and it
    /// turned out not to have it.
    NotStarted,
}

/// The team's owner changed their Recovery Kit (0.40.0 and later): say so once, with
/// their new fingerprint, and offer a new kit to print, as the old one names the old
/// fingerprint (it still works).
#[derive(uniffi::Record)]
pub struct OwnerChangeNotice {
    /// When this device followed the change, Unix seconds.
    pub at: i64,
    pub fingerprint: String,
}

/// A recovery the owner approved.
#[derive(uniffi::Record)]
pub struct RecoveryApproval {
    pub name: String,
    /// Their own logins and folders come back: their personal key was in escrow.
    pub own_logins: bool,
}

/// A line from the owner for recovering with their help.
#[derive(uniffi::Record)]
pub struct RecoveryLineInfo {
    pub server: String,
    pub owner_fingerprint: String,
}

/// Whose account a recovery line is for, and the new keys' fingerprint to read to the
/// owner.
#[derive(uniffi::Record)]
pub struct RecoveryClaimInfo {
    pub user_id: i64,
    pub name: String,
    pub fingerprint: String,
}

/// One of the account's devices.
#[derive(uniffi::Record)]
pub struct AccountDevice {
    pub device_id: String,
    /// Empty for devices registered before devices had names.
    pub name: String,
    /// Seconds since the Unix epoch, when known.
    pub added_at: Option<i64>,
    /// The device this app runs on.
    pub current: bool,
    /// How it was added: `setup`, `invite`, `kit` (the Recovery Kit's words alone),
    /// `device` (from another of the account's devices) or `help` (recovering with the
    /// owner's help); empty when the server didn't keep it (before 0.38.0).
    pub added_with: String,
    /// Its keys are protected by a password alone: it has no security chip.
    pub password_only: bool,
}

impl From<keystead_client::DeviceRow> for AccountDevice {
    fn from(device: keystead_client::DeviceRow) -> Self {
        use keystead_core::api::AddedWith;
        AccountDevice {
            device_id: device.id.to_string(),
            name: device.name,
            added_at: device.added_at,
            current: device.current,
            added_with: match device.added_with {
                Some(AddedWith::Setup) => "setup",
                Some(AddedWith::Invite) => "invite",
                Some(AddedWith::Kit) => "kit",
                Some(AddedWith::Device) => "device",
                Some(AddedWith::Help) => "help",
                Some(AddedWith::Other) | None => "",
            }
            .to_owned(),
            password_only: device.password_only,
        }
    }
}

/// An invite to join a server. `command` is the line to send to the new user.
#[derive(uniffi::Record)]
pub struct Invitation {
    pub server: String,
    pub token: String,
    pub owner_fingerprint: String,
    /// The invite's key: joining with it, the new person is approved by the owner's app on
    /// its own. None from a server older than 0.18.0, or from a line without one.
    pub key: Option<String>,
    pub command: String,
    /// When it stops working; none from a server older than 0.16.0, whose invites work
    /// until used, and none for an invite read from its line.
    pub expires_at: Option<i64>,
}

/// An invite nobody has used yet, as the owner sees it. The line itself isn't kept.
#[derive(uniffi::Record)]
pub struct PendingInvitation {
    pub id: i64,
    pub name: String,
    pub created_at: i64,
    pub expires_at: i64,
}

impl From<InviteInfo> for Invitation {
    fn from(invite: InviteInfo) -> Self {
        Self {
            command: invite.command(),
            server: invite.server,
            token: invite.token,
            owner_fingerprint: invite.owner_fingerprint,
            key: invite.key,
            expires_at: invite.expires_at,
        }
    }
}

/// Someone on the server. Their fingerprint is left out on purpose: the owner approves
/// by typing in the one the user reads out, not by copying the server's.
#[derive(uniffi::Record)]
pub struct User {
    pub user_id: i64,
    pub name: String,
    /// The owner has checked their fingerprint and signed their keys.
    pub approved: bool,
    pub is_owner: bool,
    /// The owner removed them from the team.
    pub removed: bool,
    /// They let the owner recover their own logins and folders (escrow).
    pub escrow: bool,
    /// The owner has started a recovery for them that isn't approved yet.
    pub recovering: bool,
    /// With `recovering`: they're changing their Recovery Kit, waiting for the owner to
    /// approve it after hearing the new fingerprint (0.40.0 and later).
    pub kit_change: bool,
    /// Their keys were replaced after recovering with the owner's help, or changing their
    /// Recovery Kit.
    pub keys_replaced: bool,
    /// For the owner: they joined with an invite's key, but it doesn't prove the keys the
    /// server lists for them. Approve them only if the fingerprint they read out matches.
    pub invite_mismatch: bool,
    /// Their picture by its contents, so an app draws each once (`avatar` gets it); empty
    /// for none.
    pub avatar_id: String,
}

/// What someone may do with a folder or a login.
#[derive(uniffi::Enum, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Open and copy.
    View,
    /// Also change and delete logins.
    Edit,
    /// Also share, change roles and remove people.
    Manage,
}

impl From<CoreRole> for Role {
    fn from(role: CoreRole) -> Self {
        match role {
            CoreRole::View => Self::View,
            CoreRole::Edit => Self::Edit,
            CoreRole::Manage => Self::Manage,
        }
    }
}

impl From<Role> for CoreRole {
    fn from(role: Role) -> Self {
        match role {
            Role::View => Self::View,
            Role::Edit => Self::Edit,
            Role::Manage => Self::Manage,
        }
    }
}

/// Someone who can open a folder or a login, and their role.
#[derive(uniffi::Record)]
pub struct Person {
    pub user_id: i64,
    pub name: String,
    pub role: Role,
    pub is_me: bool,
}

impl From<MemberRow> for Person {
    fn from(row: MemberRow) -> Self {
        Self {
            user_id: row.user_id.0,
            name: row.name,
            role: row.role.into(),
            is_me: row.me,
        }
    }
}

/// A group that can open a folder or a login, and its role there.
#[derive(uniffi::Record)]
pub struct GroupShare {
    pub group_id: String,
    pub name: String,
    pub role: Role,
    /// You're in the group.
    pub is_mine: bool,
}

impl From<GroupShareRow> for GroupShare {
    fn from(row: GroupShareRow) -> Self {
        Self {
            group_id: row.group_id.to_string(),
            name: row.name,
            role: row.role.into(),
            is_mine: row.mine,
        }
    }
}

/// Everyone who can open a folder or a login directly, and the groups it's shared with.
#[derive(uniffi::Record)]
pub struct Sharing {
    pub people: Vec<Person>,
    pub groups: Vec<GroupShare>,
}

/// Someone in a group.
#[derive(uniffi::Record)]
pub struct GroupMember {
    pub user_id: i64,
    pub name: String,
    pub is_manager: bool,
    pub is_me: bool,
}

/// A group on the team, and what you can do with it.
#[derive(uniffi::Record)]
pub struct GroupSummary {
    pub id: String,
    pub name: String,
    /// Managers first, then by name.
    pub members: Vec<GroupMember>,
    /// You're in it.
    pub is_member: bool,
    /// You can rename it, change its managers and remove people: you're the owner, or a
    /// manager in it.
    pub can_manage: bool,
    /// You can add people: you can manage it and you're in it.
    pub can_add: bool,
}

/// A folder and your role in it.
#[derive(uniffi::Record)]
pub struct FolderSummary {
    /// Stays the same when the folder is renamed. Not secret, unlike the name, so the apps
    /// can keep it on disk, such as for which folders are collapsed.
    pub id: String,
    pub name: String,
    pub role: Role,
}

/// How saving a change to a login went: changing it, or deleting it.
#[derive(uniffi::Enum)]
pub enum SaveOutcome {
    Saved {
        version: u64,
    },
    /// Someone saved a newer version first, so nothing changed; the local copy now holds
    /// theirs.
    Conflict {
        version: u64,
        author: String,
    },
}

impl From<EditOutcome> for SaveOutcome {
    fn from(outcome: EditOutcome) -> Self {
        match outcome {
            EditOutcome::Saved { version } => Self::Saved { version },
            EditOutcome::Conflict { version, author } => Self::Conflict { version, author },
        }
    }
}

/// A login's secret fields, decrypted when asked for.
#[derive(uniffi::Record)]
pub struct LoginDetails {
    pub password: String,
    pub notes: String,
    /// The otpauth:// link one-time codes come from, or empty.
    pub one_time_code: String,
    /// Its custom fields, hidden and shown, in order.
    pub fields: Vec<LoginField>,
}

/// A login's custom field. A hidden one's value is as secret as the password: hidden until
/// asked for, and copied the same way. One not hidden is shown and copied as the username
/// is, and needs a 0.27.0 server (`server_takes_related`).
#[derive(uniffi::Record, Clone)]
pub struct LoginField {
    pub name: String,
    pub value: String,
    #[uniffi(default = true)]
    pub hidden: bool,
}

/// A login's custom fields, hidden and shown, in the order shown.
fn login_fields(overview: &Overview, details: &Details) -> Vec<LoginField> {
    let hidden = details.fields.iter().map(|field| LoginField {
        name: field.name.clone(),
        value: field.value.clone(),
        hidden: true,
    });
    fields_in_order(hidden, &overview.shown_fields, shown_field)
}

fn shown_field(field: &ShownField) -> LoginField {
    LoginField {
        name: field.name.clone(),
        value: field.value.clone(),
        hidden: false,
    }
}

/// Custom fields as they're kept: the hidden ones for the details, and the shown ones for
/// the overview, keeping what a newer app added to one of the same name in `before`.
fn custom_fields(
    fields: Vec<LoginField>,
    before: &[ShownField],
) -> (Vec<CustomField>, Vec<ShownField>) {
    let (hidden, mut shown) = split_fields(fields.into_iter().map(|field| {
        (
            CustomField {
                name: field.name,
                value: field.value,
            },
            field.hidden,
        )
    }));
    for field in &mut shown {
        if let Some(earlier) = before.iter().find(|earlier| earlier.name == field.name) {
            field.unknown = earlier.unknown.clone();
        }
    }
    (hidden, shown)
}

/// The fields of a login the app edits, for adding or saving one.
#[derive(uniffi::Record)]
pub struct LoginFields {
    pub name: String,
    pub username: String,
    pub url: String,
    pub password: String,
    pub notes: String,
    /// An otpauth:// link or a site's setup key for one-time codes, or empty for none.
    pub one_time_code: String,
    /// Custom fields, hidden and shown, in order; rows with neither name nor value are left
    /// out.
    pub fields: Vec<LoginField>,
    /// What it's for, searchable; secrets belong in the notes.
    pub description: String,
    /// What it calls its password, such as "Passcode", or empty for "Password". Needs a
    /// 0.25.0 server (`server_names_passwords`).
    pub password_label: String,
    /// Its tile's colour, one of `tile_colors`, or empty for the automatic one. Needs a
    /// 0.26.0 server (`server_takes_tiles`), as does `tile_icon`.
    pub tile_color: String,
    /// What its tile shows: `symbol:` and one of `tile_symbols`, `emoji:` and an emoji, or
    /// empty for its letter.
    pub tile_icon: String,
    /// Its website's icon, a PNG from `website_icon`, shown in place of `tile_icon`: empty
    /// to remove it, or nil to keep what it has. Needs a 0.27.0 server
    /// (`server_takes_website_icons`).
    pub tile_image: Option<Vec<u8>>,
    /// How it signs in when it has no password: `email`, one of `sign_in_accounts`, or
    /// `other:` and an account's name; empty for its password. With one, the password and
    /// its name are left out. Needs a 0.27.0 server (`server_takes_sign_in`).
    pub sign_in: String,
    /// The id of the login that holds the mailbox or account it signs in with, or empty.
    pub sign_in_login: String,
    /// Other logins it goes with, in order, each with a label. Needs a 0.27.0 server
    /// (`server_takes_related`).
    pub related: Vec<RelatedLogin>,
}

/// Another login one goes with, by id, and what it is to it, such as "Phone number"; empty
/// for no label.
#[derive(uniffi::Record, Clone)]
pub struct RelatedLogin {
    pub login: String,
    pub label: String,
}

/// Where a login is, for [`archived_folders`]: its folder, whether it's archived, and the
/// folder it was archived with, as its `ItemSummary` says.
#[derive(uniffi::Record)]
pub struct FolderLogin {
    pub folder: Option<String>,
    pub archived: bool,
    pub archived_with: Option<String>,
}

/// A login deleted in the last 30 days, which can still be brought back.
#[derive(uniffi::Record)]
pub struct DeletedLogin {
    pub item_id: String,
    pub name: String,
    pub username: String,
    /// Its folder, if it's in one of yours.
    pub folder: Option<String>,
    pub deleted_by: String,
    /// When it was deleted, and until when it can be brought back, in seconds since 1970.
    pub deleted_at: i64,
    pub kept_until: i64,
}

/// One version of a login in its history.
#[derive(uniffi::Record)]
pub struct HistoryEntry {
    pub version: u64,
    pub author: String,
    /// When it was saved, in seconds since 1970 (UTC); unknown before 0.7.0.
    pub saved_at: Option<i64>,
    /// The login as it is now.
    pub current: bool,
    /// You can open it; versions from before a login was shared with you directly can't be.
    pub readable: bool,
    /// What it changed from the version before: "name", "username", "website",
    /// "description", "password", "password's name", "sign-in", "archived", "icon", "notes",
    /// "one-time code", "custom fields", or "created".
    pub changes: Vec<String>,
}

/// A version from a login's history, every field as it was then.
#[derive(uniffi::Record)]
pub struct HistoryVersion {
    pub name: String,
    pub username: String,
    pub url: String,
    pub description: String,
    /// What it called its password, such as "Passcode", or empty for "Password".
    pub password_label: String,
    pub password: String,
    /// How it signed in, as `ItemSummary.sign_in` says, and what to call that; empty for
    /// its password.
    pub sign_in: String,
    pub sign_in_name: String,
    /// It was archived, and why, or empty.
    pub archived: bool,
    pub archive_reason: String,
    pub notes: String,
    /// It had one-time codes.
    pub has_one_time_code: bool,
    /// Its custom fields, in order.
    pub fields: Vec<LoginField>,
}

/// A folder made inside another.
#[derive(uniffi::Record)]
pub struct FolderCreated {
    /// Its full name, "Parent / Name".
    pub name: String,
    /// Who it was shared with, like its parent; groups are marked "(group)".
    pub shared_with: Vec<String>,
    /// Anyone it couldn't be shared with, and why.
    pub problems: Vec<String>,
}

/// Logins written to a KeePass file, for the app to save.
#[derive(uniffi::Record)]
pub struct ExportedFile {
    /// The file, encrypted with the passphrase chosen.
    pub data: Vec<u8>,
    pub logins: u32,
    /// Logins left out: ones a newer Keystead saved, or that didn't open.
    pub left_out: u32,
}

/// A folder renamed, with the folders inside it.
#[derive(uniffi::Record)]
pub struct FolderRenamed {
    pub name: String,
    /// Folders inside it that kept their names: you don't manage them.
    pub kept: Vec<String>,
    /// Folders inside it that couldn't be renamed, and why.
    pub problems: Vec<String>,
}

/// Where a folder would go, to ask about before moving it.
#[derive(uniffi::Record)]
pub struct FolderMove {
    /// Its name there, "Clients / AWS".
    pub name: String,
    /// Folders inside it that go with it: those you manage.
    pub inside: u32,
    /// Folders inside it that stay where they are: you don't manage them.
    pub kept: u32,
    /// Someone else can open it, or a folder going with it, and so sees it move.
    pub seen_by_others: bool,
}

/// What bringing back several logins did.
#[derive(uniffi::Record)]
pub struct UndeletedLogins {
    pub brought_back: u32,
    /// Someone saved a newer version first; they stay as that.
    pub changed_first: u32,
    /// No longer in Recently Deleted: someone brought them back or deleted them for good.
    pub gone: u32,
}

/// What deleting folders deletes, to ask about first.
#[derive(uniffi::Record)]
pub struct FolderDeletion {
    /// The folders asked about, in the order asked, each with its logins.
    pub folders: Vec<FolderContents>,
    /// Folders inside them that weren't asked about, which stay unless deleted with them
    /// (`delete_folders`).
    pub inside: Vec<FolderContents>,
}

/// A folder about to be deleted, or one inside it, with what's in it.
#[derive(uniffi::Record)]
pub struct FolderContents {
    pub name: String,
    /// Logins in it, deleted with it: to Recently Deleted as yours, or for good if this
    /// app can't open them.
    pub logins: u64,
    /// Of those, the ones this app can't open, which go for good.
    pub unreadable: u64,
    /// How many of their passwords are on To Change, which deleting forgets.
    pub to_change: u64,
    /// You manage it, so it can be deleted.
    pub manage: bool,
}

impl From<keystead_client::FolderContents> for FolderContents {
    fn from(folder: keystead_client::FolderContents) -> Self {
        Self {
            name: folder.name,
            logins: folder.logins as u64,
            unreadable: folder.unreadable as u64,
            to_change: folder.to_change as u64,
            manage: folder.manage,
        }
    }
}

/// A folder to delete, with the number of its logins that was agreed to.
#[derive(uniffi::Record)]
pub struct FolderToDelete {
    pub name: String,
    pub logins: u64,
}

/// A folder an import puts logins into, or leaves out.
#[derive(uniffi::Record)]
pub struct ImportFolderSummary {
    pub name: String,
    /// It doesn't exist yet and will be created, for you only.
    pub new: bool,
    pub logins: u32,
}

/// What deleting several logins did.
#[derive(uniffi::Record)]
pub struct DeletedLogins {
    pub deleted: u32,
    /// Someone saved a newer version first; this Mac now has theirs.
    pub changed_first: u32,
    /// Ones you can only view, which you can't delete.
    pub view_only: u32,
}

/// What an import would do.
#[derive(uniffi::Record)]
pub struct ImportPreview {
    pub folders: Vec<ImportFolderSummary>,
    /// Logins that stay your own, in no folder.
    pub own: u32,
    /// Logins already here, left out.
    pub duplicates: u32,
    /// Folders you can only view, whose logins are left out.
    pub view_only: Vec<ImportFolderSummary>,
    pub one_time_codes: u32,
    /// Logins that bring custom fields.
    pub custom_fields: u32,
    /// The server is older than 0.21.0: those fields go into each login's notes instead.
    pub fields_into_notes: bool,
}

/// What an import did.
#[derive(uniffi::Record)]
pub struct ImportResult {
    pub added: u32,
    pub folders_created: u32,
    pub duplicates: u32,
    pub left_out: u32,
    /// Stopped before the end; importing again leaves out those already here.
    pub stopped: bool,
}

/// Logins read from an export file (a Passbolt export, or a KeePass or KeePassXC file),
/// held in memory until imported; nothing is saved by reading.
#[derive(uniffi::Object)]
pub struct LoginExport {
    logins: Vec<keystead_client::ImportedLogin>,
}

#[uniffi::export]
impl LoginExport {
    /// Reads a .kdbx file with the passphrase it was exported with.
    #[uniffi::constructor]
    pub fn read(file: Vec<u8>, passphrase: String) -> Result<Arc<Self>, CoreError> {
        let logins = keystead_client::read_kdbx(&file, &passphrase).map_err(|error| {
            let message = format!("{error:#}");
            if error.is::<keystead_client::WrongPassphrase>() {
                CoreError::WrongPassphrase { message }
            } else {
                CoreError::InvalidInput { message }
            }
        })?;
        Ok(Arc::new(Self { logins }))
    }

    pub fn count(&self) -> u32 {
        count(self.logins.len())
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// A login's current one-time code.
#[derive(uniffi::Record)]
pub struct OneTimeCode {
    pub code: String,
    /// Seconds each code lasts, usually 30.
    pub period: u64,
    /// Seconds this one has left.
    pub remaining: u64,
}

/// An item's searchable fields, and who it's shared with. The password stays encrypted
/// until asked for.
#[derive(uniffi::Record)]
pub struct ItemSummary {
    pub id: String,
    /// Its folder, if it's in one of yours. Without one, it's yours alone or was shared
    /// with you directly.
    pub folder: Option<String>,
    pub name: String,
    pub username: String,
    pub url: String,
    /// Whose it is, for a login outside folders that isn't yours.
    pub owner: Option<String>,
    /// Everyone it's shared with directly, except you.
    pub shared_with: Vec<String>,
    /// The groups it's shared with directly.
    pub shared_with_groups: Vec<String>,
    /// You can open it only because it was shared with you, or a group you're in, directly.
    pub shared_with_me: bool,
    /// What you may do with it.
    pub role: Role,
    /// It has one-time codes.
    pub has_one_time_code: bool,
    /// The names of its custom fields, hidden and shown, in order; `field_value` decrypts
    /// a hidden one, and `shown_fields` has the shown ones' values.
    pub fields: Vec<String>,
    /// What it's for: shown without asking, and searched like the name.
    pub description: String,
    /// What it calls its password, such as "Passcode", or empty for "Password".
    pub password_label: String,
    /// Its tile's colour, by name, or empty for the automatic one.
    pub tile_color: String,
    /// What its tile shows: `symbol:` and a name, `emoji:` and an emoji, or empty for its
    /// letter. A name this app doesn't know shows as the automatic colour or the letter.
    pub tile_icon: String,
    /// Names the website icon it keeps by its contents, the same for the same icon, or
    /// empty for none; `tile_image` gets it.
    pub tile_image_id: String,
    /// How it signs in when it has no password: `email` for an emailed code, an account
    /// elsewhere such as `google`, or `other:` and a name; empty for its password. Its
    /// username is then the address or the account.
    pub sign_in: String,
    /// What to call that: "By email", "Google", or the name typed; empty for a password.
    pub sign_in_name: String,
    /// The id of the login that holds the mailbox or account it signs in with, or empty.
    /// It may be one you can't open.
    pub sign_in_login: String,
    /// When it was archived, in seconds since 1970, if it is: its account is no longer in
    /// use. Apps show it apart from the rest.
    pub archived_at: Option<i64>,
    /// Why it was archived, in a few words, or empty.
    pub archive_reason: String,
    /// The folder it was archived with, when its whole folder was and that's one of yours.
    /// [`archived_folders`] says which folders are archived.
    #[uniffi(default = None)]
    pub archived_with: Option<String>,
    /// Other logins it goes with, in order, each with a label. They may be ones you can't
    /// open.
    pub related: Vec<RelatedLogin>,
    /// Its custom fields shown rather than hidden, with their values; `fields` has their
    /// names in order with the hidden ones'.
    #[uniffi(default = [])]
    pub shown_fields: Vec<LoginField>,
}

impl From<keystead_client::UserRow> for User {
    fn from(user: keystead_client::UserRow) -> Self {
        User {
            user_id: user.user_id.0,
            name: user.name,
            approved: user.approved,
            is_owner: user.is_owner,
            removed: user.removed,
            escrow: user.escrow,
            recovering: user.recovering,
            kit_change: user.kit_change,
            keys_replaced: user.keys_replaced,
            invite_mismatch: user.invite_mismatch,
            avatar_id: user.avatar_id,
        }
    }
}

/// A password to change: someone lost access to a login while its password stayed the
/// same, so they may still know it.
#[derive(uniffi::Record)]
pub struct ToChange {
    pub item_id: String,
    pub name: String,
    /// The login's folder, if it's in one of yours.
    pub folder: Option<String>,
    /// Who lost access.
    pub user_id: i64,
    pub user_name: String,
    /// When they lost access, in seconds since 1970 (UTC).
    pub since: i64,
}

/// A Password Health finding about a login's password.
#[derive(uniffi::Enum, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum HealthProblem {
    /// Easy to guess.
    Weak,
    /// The same as another login's.
    Reused,
    /// Unchanged for over a year.
    Old,
}

impl From<CoreHealthProblem> for HealthProblem {
    fn from(problem: CoreHealthProblem) -> Self {
        match problem {
            CoreHealthProblem::Weak => Self::Weak,
            CoreHealthProblem::Reused => Self::Reused,
            CoreHealthProblem::Old => Self::Old,
        }
    }
}

impl From<HealthProblem> for CoreHealthProblem {
    fn from(problem: HealthProblem) -> Self {
        match problem {
            HealthProblem::Weak => Self::Weak,
            HealthProblem::Reused => Self::Reused,
            HealthProblem::Old => Self::Old,
        }
    }
}

/// Where a change to your settings was saved.
#[derive(uniffi::Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum SettingsSaved {
    /// On the server, for each of your devices.
    Everywhere,
    /// On this Mac; the server couldn't be reached, and the next sync saves it there.
    Later,
    /// Only on this Mac: the server is older than 0.24.0 and doesn't keep settings. They go
    /// to it once it's updated.
    OnlyHere,
}

impl From<CoreSettingsSaved> for SettingsSaved {
    fn from(saved: CoreSettingsSaved) -> Self {
        match saved {
            CoreSettingsSaved::Everywhere => Self::Everywhere,
            CoreSettingsSaved::Later => Self::Later,
            CoreSettingsSaved::OnlyHere => Self::OnlyHere,
        }
    }
}

/// A login you can change whose password needs attention.
#[derive(uniffi::Record)]
pub struct HealthLogin {
    pub item_id: String,
    pub name: String,
    pub username: String,
    /// The login's folder, if it's in one of yours.
    pub folder: Option<String>,
    /// Easy to guess.
    pub weak: bool,
    /// The other logins you can open that have the same password, by name, told apart where
    /// they share one: "GitHub (Work)".
    pub reused_with: Vec<String>,
    /// Those logins' ids, in the same order.
    pub reused_ids: Vec<String>,
    /// When the password was set, if over a year ago, in seconds since 1970 (UTC).
    pub old_since: Option<i64>,
    /// Which of these findings you ignore for this login, on each of your Macs. One you
    /// don't ignore still needs attention.
    pub ignored: Vec<HealthProblem>,
}

/// What a password health check found.
#[derive(uniffi::Record)]
pub struct PasswordHealth {
    /// Logins that need attention, those with most problems you don't ignore first; those
    /// whose every problem you ignore last.
    pub logins: Vec<HealthLogin>,
    /// How many logins with a password you can change were checked.
    pub checked: u32,
    /// The server says when passwords were set (0.13.0 and later), so old ones can show.
    pub ages_known: bool,
    /// The findings you ignore are kept only on this Mac, as the server is older than
    /// 0.24.0.
    pub ignored_only_here: bool,
}

#[derive(uniffi::Record)]
pub struct SyncResult {
    pub received: u32,
    /// Items ignored because no approved user signed them, their author was removed from
    /// the team, or could only view the folder.
    pub rejected: u32,
    /// Why a folder or group you manage didn't get the new key it needs; the next sync
    /// retries.
    pub rekey_problems: Vec<String>,
    /// Logins, folders and groups the server sent older than this Mac had already seen;
    /// it kept its own.
    pub older: u32,
    /// The server's change numbers went back, as when it's restored from a backup.
    pub server_went_back: bool,
    /// People the owner's app approved because they joined with an invite's key.
    pub approved: Vec<String>,
    /// The change of this account's Recovery Kit started on this device is done: keep its
    /// new secret from now on, in place of the old, and show the new kit to save.
    pub kit_changed: bool,
    /// It ended without being done (cancelled, or lapsed): drop the new secret.
    pub kit_change_ended: bool,
    /// After the owner's change of their kit: invites nobody had used, which stopped
    /// working, to send again.
    pub revoked_invites: Vec<String>,
    /// Whether the local vault's items, folders, groups, directory, exposures, avatars or
    /// settings changed during this sync (false for idle or self-echo cursor advances).
    #[uniffi(default = true)]
    pub changed: bool,
}

impl From<SyncSummary> for SyncResult {
    fn from(summary: SyncSummary) -> Self {
        Self {
            received: summary.received.try_into().unwrap_or(u32::MAX),
            rejected: summary.rejected.try_into().unwrap_or(u32::MAX),
            rekey_problems: summary.rekey_problems,
            older: summary.older.try_into().unwrap_or(u32::MAX),
            server_went_back: summary.server_went_back,
            approved: summary.approved,
            kit_changed: summary.kit_changed,
            kit_change_ended: summary.kit_change_ended,
            revoked_invites: summary.revoked_invites,
            changed: summary.changed,
        }
    }
}

/// An unlocked vault. Every method blocks on the network or disk, so call it off the
/// main thread.
#[derive(uniffi::Object)]
pub struct Vault {
    inner: Mutex<keystead_client::Vault>,
}

#[uniffi::export]
impl Vault {
    /// Claims a new server with the setup code it printed on first start. The caller
    /// becomes the owner.
    // Swift calls this with every argument labeled, so a long list reads fine there.
    #[allow(clippy::too_many_arguments)]
    #[uniffi::constructor]
    pub fn setup(
        profile_path: String,
        server: String,
        setup_code: String,
        name: String,
        account_secret: Vec<u8>,
        device_id: String,
        device_name: String,
        signer: Arc<dyn DeviceSigner>,
    ) -> Result<Arc<Self>, CoreError> {
        let secret = account_secret_from(account_secret)?;
        let vault = keystead_client::setup(
            Path::new(&profile_path),
            NewAccount {
                server: &server,
                secret: &secret,
                device_id: device_id_from(&device_id)?,
                device_name: &device_name,
                signer: Arc::new(SignerAdapter(signer)),
            },
            &setup_code,
            &name,
        )?;
        Ok(Arc::new(Self {
            inner: Mutex::new(vault),
        }))
    }

    /// Joins a server with an invite, checking the owner's fingerprint that came with it.
    /// Saves the profile at `profile_path` only if everything checks out. With the
    /// invite's `key`, the owner's app approves the new account on its own.
    // Swift calls this with every argument labeled, so a long list reads fine there.
    #[allow(clippy::too_many_arguments)]
    #[uniffi::constructor]
    pub fn join(
        profile_path: String,
        server: String,
        token: String,
        owner_fingerprint: String,
        key: Option<String>,
        account_secret: Vec<u8>,
        device_id: String,
        device_name: String,
        signer: Arc<dyn DeviceSigner>,
    ) -> Result<Arc<Self>, CoreError> {
        let secret = account_secret_from(account_secret)?;
        let vault = keystead_client::join(
            Path::new(&profile_path),
            NewAccount {
                server: &server,
                secret: &secret,
                device_id: device_id_from(&device_id)?,
                device_name: &device_name,
                signer: Arc::new(SignerAdapter(signer)),
            },
            &token,
            &owner_fingerprint,
            key.as_deref(),
        )?;
        Ok(Arc::new(Self {
            inner: Mutex::new(vault),
        }))
    }

    /// Recovers an account onto this device with its secret, from a recovery kit's words
    /// (see `account_secret_from_recovery_words`). Checks the owner's fingerprint from the
    /// kit before registering anything; the owner can pass none, and their own keys are
    /// checked instead. Sync afterwards to fetch folders and logins.
    #[uniffi::constructor]
    pub fn recover(
        profile_path: String,
        server: String,
        owner_fingerprint: Option<String>,
        account_secret: Vec<u8>,
        device_id: String,
        device_name: String,
        signer: Arc<dyn DeviceSigner>,
    ) -> Result<Arc<Self>, CoreError> {
        let secret = account_secret_from(account_secret)?;
        let vault = keystead_client::recover(
            Path::new(&profile_path),
            NewAccount {
                server: &server,
                secret: &secret,
                device_id: device_id_from(&device_id)?,
                device_name: &device_name,
                signer: Arc::new(SignerAdapter(signer)),
            },
            owner_fingerprint.as_deref(),
        )?;
        Ok(Arc::new(Self {
            inner: Mutex::new(vault),
        }))
    }

    /// Finishes recovering with the owner's help once they approved the new keys (see
    /// `claim_recovery`): signs in and saves the profile, after checking the owner against
    /// the line. Sync afterwards to fetch folders and logins.
    #[uniffi::constructor]
    pub fn finish_recovery(
        profile_path: String,
        line: String,
        account_secret: Vec<u8>,
        device_id: String,
        device_name: String,
        signer: Arc<dyn DeviceSigner>,
    ) -> Result<Arc<Self>, CoreError> {
        let line = recovery_line(&line)?;
        let secret = account_secret_from(account_secret)?;
        let vault = keystead_client::finish_recovery(
            Path::new(&profile_path),
            NewAccount {
                server: &line.server,
                secret: &secret,
                device_id: device_id_from(&device_id)?,
                device_name: &device_name,
                signer: Arc::new(SignerAdapter(signer)),
            },
            &line,
        )?;
        Ok(Arc::new(Self {
            inner: Mutex::new(vault),
        }))
    }

    /// Unlocks an enrolled device's vault from its saved profile. Doesn't use the network.
    #[uniffi::constructor]
    pub fn open(
        profile_path: String,
        account_secret: Vec<u8>,
        signer: Arc<dyn DeviceSigner>,
    ) -> Result<Arc<Self>, CoreError> {
        let secret = account_secret_from(account_secret)?;
        let vault = keystead_client::Vault::open(
            Path::new(&profile_path),
            &secret,
            Arc::new(SignerAdapter(signer)),
        )?;
        Ok(Arc::new(Self {
            inner: Mutex::new(vault),
        }))
    }

    /// Whether the server renews sessions without the device key (0.14.0 and later), as far
    /// as this session has seen; if not, signing in with the key comes every 15 minutes.
    pub fn server_renews_sessions(&self) -> Result<bool, CoreError> {
        Ok(self.vault()?.server_renews_sessions())
    }

    pub fn identity(&self) -> Result<Identity, CoreError> {
        Ok(identity_from(self.vault()?.whoami()))
    }

    /// Reads the entire unlocked local state under a single vault lock without contacting
    /// the server, for instant offline-safe unlock and post-sync reloads.
    pub fn local_snapshot(&self) -> Result<LocalSnapshot, CoreError> {
        let vault = self.vault()?;
        let identity = identity_from(vault.whoami());
        let items: Vec<ItemSummary> = vault.list()?.into_iter().map(item_summary_from).collect();
        let archived_folders = if items.iter().any(|item| item.archived_with.is_some()) {
            let places: Vec<keystead_client::LoginPlace<'_>> = items
                .iter()
                .filter_map(|item| {
                    item.folder
                        .as_deref()
                        .map(|folder| keystead_client::LoginPlace {
                            folder: Some(folder),
                            archived: item.archived_at.is_some(),
                            archived_with: item.archived_with.as_deref(),
                        })
                })
                .collect();
            keystead_client::archived_folders(&places)
                .into_iter()
                .collect()
        } else {
            Vec::new()
        };
        let too_new = u32::try_from(vault.too_new()).unwrap_or(u32::MAX);
        let folders = vault
            .folder_roles()?
            .into_iter()
            .map(|(id, name, role)| FolderSummary {
                id: id.to_string(),
                name,
                role: role.into(),
            })
            .collect();
        let to_change = vault.to_change()?.into_iter().map(to_change_from).collect();
        let groups = vault.groups().into_iter().map(group_summary_from).collect();
        let known_users = vault.known_users().into_iter().map(User::from).collect();
        let kit_devices = vault
            .kit_devices()
            .into_iter()
            .map(AccountDevice::from)
            .collect();
        let kit_change = vault.kit_change().map(kit_change_from);
        let kit_change_ended = vault.kit_change_ended().map(kit_change_ended_from);
        let owner_change_notice = vault.owner_change_notice().map(owner_change_from);
        let abilities = vault.local_abilities().into();
        Ok(LocalSnapshot {
            identity,
            items,
            archived_folders,
            too_new,
            folders,
            to_change,
            groups,
            known_users,
            kit_devices,
            kit_change,
            kit_change_ended,
            owner_change_notice,
            abilities,
        })
    }

    /// Starts a recovery with the owner's help for someone who lost every device and their
    /// recovery kit (owner only). Returns the line to send them.
    pub fn start_recovery(
        &self,
        user_id: i64,
        sign_out_devices: bool,
    ) -> Result<String, CoreError> {
        Ok(self
            .vault()?
            .start_recovery(UserId(user_id), sign_out_devices)?
            .command())
    }

    /// Someone's recovery waiting for approval, if any (owner only).
    pub fn recovery_request(&self, user_id: i64) -> Result<Option<PendingRecovery>, CoreError> {
        Ok(self
            .vault()?
            .recovery_request(UserId(user_id))?
            .map(|request| PendingRecovery {
                claimed: request.claimed,
                escrow: request.escrow,
                kit_change: request.kit_change,
            }))
    }

    /// Approves someone's new keys after they read out the fingerprint (owner only).
    pub fn approve_recovery(
        &self,
        user_id: i64,
        fingerprint: String,
    ) -> Result<RecoveryApproval, CoreError> {
        let approved = self
            .vault()?
            .approve_recovery(UserId(user_id), &fingerprint)?;
        Ok(RecoveryApproval {
            name: approved.name,
            own_logins: approved.own_logins,
        })
    }

    /// Cancels a recovery that isn't approved yet: the owner, anyone's; anyone, their own.
    pub fn cancel_recovery(&self, user_id: i64) -> Result<(), CoreError> {
        Ok(self.vault()?.cancel_recovery(UserId(user_id))?)
    }

    /// Lets the owner recover this account's own logins and the folders only it is in
    /// (escrow), or stops it. Turning it on syncs, to put those folders in escrow.
    pub fn set_escrow(&self, on: bool) -> Result<(), CoreError> {
        Ok(self.vault()?.set_escrow(on)?)
    }

    /// The account's devices, from the server.
    pub fn devices(&self) -> Result<Vec<AccountDevice>, CoreError> {
        Ok(self
            .vault()?
            .devices()?
            .into_iter()
            .map(AccountDevice::from)
            .collect())
    }

    /// The account's other devices added with its Recovery Kit since this one was added,
    /// that the person hasn't said were theirs, from the last sync (0.38.0 and later
    /// servers). The kit's words alone add a device, so whoever has them may have: show
    /// each until it's removed or the person says it was them.
    pub fn kit_devices(&self) -> Result<Vec<AccountDevice>, CoreError> {
        Ok(self
            .vault()?
            .kit_devices()
            .into_iter()
            .map(AccountDevice::from)
            .collect())
    }

    /// The person added this device with the kit themselves: stop saying so on this device.
    pub fn dismiss_kit_device(&self, device_id: String) -> Result<(), CoreError> {
        Ok(self
            .vault()?
            .dismiss_kit_device(device_id_from(&device_id)?)?)
    }

    /// Starts changing this account's Recovery Kit to `new_secret`, 32 random bytes the
    /// app makes and keeps as it keeps the account secret, until a sync says
    /// `kit_changed` (keep it instead of the old) or `kit_change_ended` (drop it). From now
    /// on the old kit adds no device. Returns the new keys' fingerprint: a member reads it
    /// to the owner, who approves it; the owner's change takes effect after a wait. If the
    /// server's answer never came, it isn't known whether it started, and the next sync
    /// says: keep the secret all the same, as it's the only one there is if it did.
    pub fn start_kit_change(&self, new_secret: Vec<u8>) -> Result<KitChangeStarted, CoreError> {
        let secret = account_secret_from(new_secret)?;
        let started = self.vault()?.start_kit_change(&secret)?;
        Ok(KitChangeStarted {
            fingerprint: started.fingerprint,
            unanswered: started.unanswered,
        })
    }

    /// The new secret again after unlocking, while a change started on this device waits,
    /// for a sync to finish it with.
    pub fn resume_kit_change(&self, new_secret: Vec<u8>) -> Result<(), CoreError> {
        let secret = account_secret_from(new_secret)?;
        self.vault()?.resume_kit_change(&secret);
        Ok(())
    }

    /// Stops a change of this account's kit before it's done, from any of its devices; on
    /// the one that started it, drop the new secret.
    pub fn cancel_kit_change(&self) -> Result<(), CoreError> {
        Ok(self.vault()?.cancel_kit_change()?)
    }

    /// A change of this account's kit while it waits, as the last sync said.
    pub fn kit_change(&self) -> Result<Option<KitChange>, CoreError> {
        Ok(self.vault()?.kit_change().map(kit_change_from))
    }

    /// That a change of this account's kit ended without being done, until dismissed.
    pub fn kit_change_ended(&self) -> Result<Option<KitChangeEnded>, CoreError> {
        Ok(self.vault()?.kit_change_ended().map(kit_change_ended_from))
    }

    pub fn dismiss_kit_change_ended(&self) -> Result<(), CoreError> {
        Ok(self.vault()?.dismiss_kit_change_ended()?)
    }

    /// That the team's owner changed their Recovery Kit, until dismissed.
    pub fn owner_change_notice(&self) -> Result<Option<OwnerChangeNotice>, CoreError> {
        Ok(self.vault()?.owner_change_notice().map(owner_change_from))
    }

    pub fn dismiss_owner_change_notice(&self) -> Result<(), CoreError> {
        Ok(self.vault()?.dismiss_owner_change_notice()?)
    }

    /// Gives this Mac the sign-in key `signer` holds, in place of the one it signs in with
    /// now, signed by the account (0.22.0 and later servers). Later sign-ins use it.
    pub fn replace_device_key(&self, signer: Arc<dyn DeviceSigner>) -> Result<(), CoreError> {
        self.vault()?
            .replace_device_key(Arc::new(SignerAdapter(signer)))?;
        Ok(())
    }

    /// Removes another of the account's devices, such as a lost Mac.
    /// Signs this device out: the server forgets it and the profile is deleted. Delete the
    /// device's own keys afterwards, and drop this vault. Returns why the server couldn't be
    /// told, if it couldn't; the device then stays listed until it's removed from another
    /// one.
    pub fn sign_out(&self) -> Result<Option<String>, CoreError> {
        Ok(self.vault()?.sign_out()?)
    }

    pub fn remove_device(&self, device_id: String) -> Result<(), CoreError> {
        Ok(self.vault()?.remove_device(device_id_from(&device_id)?)?)
    }

    /// Renames one of the account's devices, this one or another (0.46.0 and later
    /// servers); returns the name as the server keeps it, without characters that could
    /// disguise it.
    pub fn rename_device(&self, device_id: String, name: String) -> Result<String, CoreError> {
        Ok(self
            .vault()?
            .rename_device(device_id_from(&device_id)?, &name)?)
    }

    /// Whether the team takes devices without a security chip, and who has one (owner
    /// only); nil if the server is older than 0.55.0.
    pub fn software_devices(&self) -> Result<Option<SoftwareDevices>, CoreError> {
        Ok(self
            .vault()?
            .software_devices()?
            .map(|devices| SoftwareDevices {
                allowed: devices.allowed,
                people: devices.people.into_iter().map(|user| user.0).collect(),
            }))
    }

    /// Takes such devices from now on, or no longer (owner only). Those added already stay.
    pub fn take_software_devices(&self, allowed: bool) -> Result<(), CoreError> {
        Ok(self.vault()?.take_software_devices(allowed)?)
    }

    /// Starts adding another device to this account; returns the setup line to copy to it.
    /// It expires after ten minutes.
    pub fn start_adding_device(&self) -> Result<String, CoreError> {
        Ok(self.vault()?.start_adding_device()?.command())
    }

    /// The new device's name, once it has joined with the setup line.
    pub fn new_device(&self) -> Result<Option<String>, CoreError> {
        Ok(self.vault()?.new_device()?)
    }

    /// Sends this account's secret to the new device, sealed for it, if `code` is the one
    /// it shows. Returns its name.
    pub fn send_account_to_new_device(
        &self,
        code: String,
        account_secret: Vec<u8>,
    ) -> Result<String, CoreError> {
        let secret = account_secret_from(account_secret)?;
        Ok(self.vault()?.send_account_to_new_device(&code, &secret)?)
    }

    /// Stops adding a device; the setup line stops working.
    pub fn cancel_adding_device(&self) -> Result<(), CoreError> {
        self.vault()?.cancel_adding_device();
        Ok(())
    }

    /// Fetches changes from the server and saves them. The vault is free while it waits
    /// on the server, so copying a password meanwhile doesn't wait for the sync.
    pub fn sync(&self) -> Result<SyncResult, CoreError> {
        let mut fetch = self.vault()?.begin_sync();
        fetch.fetch();
        Ok(self.vault()?.finish_sync(fetch)?.into())
    }

    /// Says this app waits on the server for changes after its syncs (`begin_wait`), before
    /// the first: that sync then takes what the server has first, so the first wait goes on
    /// from it rather than answering at once and calling for the same sync again.
    pub fn will_wait_for_changes(&self) -> Result<(), CoreError> {
        self.vault()?.will_wait_for_changes();
        Ok(())
    }

    /// Starts waiting on the server for changes; call `wait` on what this returns, off the
    /// main thread. It holds none of the vault's keys, so locking meanwhile frees them.
    pub fn begin_wait(&self) -> Result<Arc<ChangeWait>, CoreError> {
        Ok(Arc::new(ChangeWait {
            inner: self.vault()?.begin_wait(),
        }))
    }

    /// Every login's searchable fields, from the local copy.
    pub fn items(&self) -> Result<Vec<ItemSummary>, CoreError> {
        Ok(self
            .vault()?
            .list()?
            .into_iter()
            .map(item_summary_from)
            .collect())
    }

    /// Whether the server stores related logins (0.27.0 and later), as far as it last said;
    /// custom fields shown rather than hidden need the same.
    pub fn server_takes_related(&self) -> Result<bool, CoreError> {
        Ok(self.vault()?.server_takes_related())
    }

    /// The website icon a login keeps, a PNG; empty for none.
    pub fn tile_image(&self, item_id: String) -> Result<Vec<u8>, CoreError> {
        Ok(self.vault()?.tile_image(item_id_from(&item_id)?)?)
    }

    /// The icon of the website `url` is on, as a login keeps it: the one another login here
    /// already keeps for that site, or else fetched from the site itself, only, once. The
    /// vault is free while it's fetched.
    pub fn website_icon(&self, url: String) -> Result<Vec<u8>, CoreError> {
        if let Some(saved) = self.vault()?.saved_website_icon(&url) {
            return Ok(saved);
        }
        Ok(keystead_client::icons::fetch_website_icon(&url)?)
    }

    /// Whether the server stores logins with a website's icon (0.27.0 and later), as it
    /// last said.
    pub fn server_takes_website_icons(&self) -> Result<bool, CoreError> {
        Ok(self.vault()?.server_takes_website_icons())
    }

    /// Whether the server stores how a login signs in when it has no password (0.27.0 and
    /// later), as it last said.
    pub fn server_takes_sign_in(&self) -> Result<bool, CoreError> {
        Ok(self.vault()?.server_takes_sign_in())
    }

    /// Whether the server stores archived logins (0.27.0 and later), as it last said.
    pub fn server_takes_archive(&self) -> Result<bool, CoreError> {
        Ok(self.vault()?.server_takes_archive())
    }

    /// Archives logins whose accounts are no longer in use, for everyone who has them, with
    /// why in a few words (or empty). Returns how many were archived; one someone else
    /// changed first takes their version and isn't counted.
    pub fn archive_logins(&self, item_ids: Vec<String>, reason: String) -> Result<u32, CoreError> {
        let ids = item_ids
            .iter()
            .map(|id| item_id_from(id))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(count(
            self.synced_vault()?.archive_many(&ids, &reason)?.changed,
        ))
    }

    /// Brings archived logins back into use, for everyone who has them. Returns how many
    /// were.
    pub fn unarchive_logins(&self, item_ids: Vec<String>) -> Result<u32, CoreError> {
        let ids = item_ids
            .iter()
            .map(|id| item_id_from(id))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(count(self.synced_vault()?.unarchive_many(&ids)?.changed))
    }

    /// Archives a folder as a whole, for everyone who has it: every login in it and in the
    /// folders inside it, with why in a few words (or empty), so the folder goes to Archive
    /// with them. Logins already archived on their own stay as they are, and ones you can only
    /// view stay in use, keeping the folder in use. Needs manage access to the folder.
    /// Returns how many were archived.
    pub fn archive_folder(&self, folder: String, reason: String) -> Result<u32, CoreError> {
        Ok(count(
            self.synced_vault()?
                .archive_folder(&folder, &reason)?
                .changed,
        ))
    }

    /// Brings an archived folder back into use, for everyone who has it: the logins archived
    /// with it. Needs manage access to the folder. Returns how many came back.
    pub fn unarchive_folder(&self, folder: String) -> Result<u32, CoreError> {
        Ok(count(
            self.synced_vault()?.unarchive_folder(&folder)?.changed,
        ))
    }

    /// The logins that may hold the mailbox or account a login signs in with, by id, to
    /// offer for linking it: for a code or link by email, those on a mail service's site;
    /// for an account elsewhere, those on its own sites. With a username given, only those
    /// with that username. `item_id`, the login itself (empty for a new one), is left out.
    pub fn sign_in_candidates(
        &self,
        with: String,
        username: String,
        item_id: String,
    ) -> Result<Vec<String>, CoreError> {
        let except = (!item_id.is_empty())
            .then(|| item_id_from(&item_id))
            .transpose()?;
        Ok(self
            .vault()?
            .sign_in_candidates(&with, &username, except)?
            .into_iter()
            .map(|id| id.to_string())
            .collect())
    }

    /// Which of these logins can take their website's icon, by site, each to be fetched
    /// once (with [`fetch_website_icon`]) unless a login here already keeps it: the ones
    /// you can edit, with a website, that don't keep its icon yet.
    pub fn website_icon_jobs(
        &self,
        item_ids: Vec<String>,
    ) -> Result<Vec<WebsiteIconJob>, CoreError> {
        let ids = item_ids
            .iter()
            .map(|id| item_id_from(id))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(self
            .vault()?
            .website_icon_jobs(&ids)?
            .into_iter()
            .map(|job| WebsiteIconJob {
                site: job.site,
                url: job.url,
                saved: job.saved,
                item_ids: job.item_ids.iter().map(ToString::to_string).collect(),
            })
            .collect())
    }

    /// Whether the server keeps people's pictures (0.28.0 and later), as it last said.
    pub fn server_takes_avatars(&self) -> Result<bool, CoreError> {
        Ok(self.vault()?.server_takes_avatars())
    }

    /// Someone's picture, a PNG, if they have one whose signature checked out.
    pub fn avatar(&self, user_id: i64) -> Result<Option<Vec<u8>>, CoreError> {
        Ok(self.vault()?.avatar(keystead_core::ids::UserId(user_id)))
    }

    /// Sets your picture for everyone in the team, as [`avatar_picture`] drew it.
    pub fn set_avatar(&self, png: Vec<u8>) -> Result<(), CoreError> {
        Ok(self.vault()?.set_avatar(&png)?)
    }

    /// Takes your picture away, for everyone in the team.
    pub fn remove_avatar(&self) -> Result<(), CoreError> {
        Ok(self.vault()?.remove_avatar()?)
    }

    /// Puts a picture on a login's tile, its website's icon as fetched or one of your own
    /// as [`tile_picture`] drew it, in place of any symbol or emoji; its colour stays.
    pub fn set_tile_image(&self, item_id: String, png: Vec<u8>) -> Result<SaveOutcome, CoreError> {
        let item_id = item_id_from(&item_id)?;
        Ok(self.synced_vault()?.set_tile_image(item_id, &png)?.into())
    }

    /// Puts a login's tile back to its letter on the automatic colour.
    pub fn reset_tile(&self, item_id: String) -> Result<SaveOutcome, CoreError> {
        let item_id = item_id_from(&item_id)?;
        Ok(self.synced_vault()?.reset_tile(item_id)?.into())
    }

    /// Puts website or custom pictures on several logins' tiles in batch requests.
    pub fn set_tile_images(
        &self,
        updates: Vec<TileImageUpdate>,
    ) -> Result<ChangedLogins, CoreError> {
        let pairs = updates
            .into_iter()
            .map(|update| Ok((item_id_from(&update.item_id)?, update.png)))
            .collect::<Result<Vec<_>, CoreError>>()?;
        Ok(self.synced_vault()?.set_tile_images(&pairs)?.into())
    }

    /// Puts several logins' tiles back to their letter on the automatic colour in batch
    /// requests.
    pub fn reset_tiles(&self, item_ids: Vec<String>) -> Result<ChangedLogins, CoreError> {
        let ids = item_ids
            .iter()
            .map(|id| item_id_from(id))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(self.synced_vault()?.reset_tiles(&ids)?.into())
    }

    /// Whether the server stores logins whose tile has a colour or icon (0.26.0 and
    /// later), as it last said.
    pub fn server_takes_tiles(&self) -> Result<bool, CoreError> {
        Ok(self.vault()?.server_takes_tiles())
    }

    /// Whether the server stores logins whose password has a name of its own (0.25.0 and
    /// later), as it last said.
    pub fn server_names_passwords(&self) -> Result<bool, CoreError> {
        Ok(self.vault()?.server_names_passwords())
    }

    /// How many logins a newer Keystead wrote, in a format this build can't open; `items`
    /// leaves them out.
    pub fn too_new(&self) -> Result<u32, CoreError> {
        Ok(u32::try_from(self.vault()?.too_new()).unwrap_or(u32::MAX))
    }

    /// A login's current one-time code, if it has one-time codes.
    pub fn one_time_code(&self, item_id: String) -> Result<Option<OneTimeCode>, CoreError> {
        Ok(self
            .vault()?
            .one_time_code(item_id_from(&item_id)?)?
            .map(|code| OneTimeCode {
                code: code.code.clone(),
                period: code.period,
                remaining: code.remaining,
            }))
    }

    /// Decrypts one login's password.
    pub fn password(&self, item_id: String) -> Result<String, CoreError> {
        let (_, details) = self.vault()?.open_item(item_id_from(&item_id)?)?;
        Ok(details.password.clone())
    }

    /// Decrypts one of a login's custom fields, by its name, for copying it; a shown one's
    /// value is in its `ItemSummary` already.
    pub fn field_value(&self, item_id: String, name: String) -> Result<String, CoreError> {
        let (overview, details) = self.vault()?.open_item(item_id_from(&item_id)?)?;
        login_fields(&overview, &details)
            .into_iter()
            .find(|field| field.name == name)
            .map(|field| field.value)
            .ok_or_else(|| CoreError::Failed {
                message: "this login has no such custom field now".into(),
            })
    }

    /// Saves a new password for a login, on top of the latest version this device has.
    pub fn change_password(
        &self,
        item_id: String,
        password: String,
    ) -> Result<SaveOutcome, CoreError> {
        Ok(self
            .synced_vault()?
            .edit(item_id_from(&item_id)?, &password)?
            .into())
    }

    /// Decrypts one login's password and notes, for showing or editing them, with its
    /// custom fields, hidden and shown.
    pub fn details(&self, item_id: String) -> Result<LoginDetails, CoreError> {
        let (overview, details) = self.vault()?.open_item(item_id_from(&item_id)?)?;
        Ok(LoginDetails {
            password: details.password.clone(),
            notes: details.notes.clone(),
            one_time_code: details.otp.clone(),
            fields: login_fields(&overview, &details),
        })
    }

    /// Saves all of a login's fields at once, on top of the latest version this device has.
    /// Its folder and who can open it stay as they are.
    pub fn update_login(
        &self,
        item_id: String,
        fields: LoginFields,
    ) -> Result<SaveOutcome, CoreError> {
        let item_id = item_id_from(&item_id)?;
        let mut vault = self.synced_vault()?;
        // Start from the current version, so fields the app doesn't edit, like tags, stay.
        let (mut overview, mut details) = vault.open_item(item_id)?;
        overview.name = fields.name;
        overview.username = fields.username;
        overview.url = fields.url;
        overview.description = fields.description;
        overview.password_label = fields.password_label;
        overview.tile_color = fields.tile_color;
        overview.tile_icon = fields.tile_icon;
        if let Some(image) = fields.tile_image {
            overview.tile_image = image.into();
        }
        overview.sign_in = sign_in_from(fields.sign_in, &fields.sign_in_login, overview.sign_in)?;
        overview.related = related_from(fields.related, &overview.related)?;
        details.password = fields.password;
        details.notes = fields.notes;
        details.otp = fields.one_time_code;
        (details.fields, overview.shown_fields) =
            custom_fields(fields.fields, &overview.shown_fields);
        Ok(vault.update(item_id, &overview, &details)?.into())
    }

    /// A login's history, newest first, fetched fresh (editors and managers).
    pub fn history(&self, item_id: String) -> Result<Vec<HistoryEntry>, CoreError> {
        Ok(self
            .vault()?
            .history(item_id_from(&item_id)?)?
            .into_iter()
            .map(|row| HistoryEntry {
                version: row.version,
                author: row.author,
                saved_at: row.saved_at,
                current: row.current,
                readable: row.readable,
                changes: row.changes,
            })
            .collect())
    }

    /// A version from the history last fetched, every field as it was, for showing it.
    pub fn history_version(
        &self,
        item_id: String,
        version: u64,
    ) -> Result<HistoryVersion, CoreError> {
        let (overview, details) = self
            .vault()?
            .history_version(item_id_from(&item_id)?, version)?;
        let fields = login_fields(&overview, &details);
        Ok(HistoryVersion {
            name: overview.name,
            username: overview.username,
            url: overview.url,
            description: overview.description,
            password_label: overview.password_label,
            password: details.password.clone(),
            sign_in: overview
                .sign_in
                .as_ref()
                .map(|sign_in| sign_in.with.clone())
                .unwrap_or_default(),
            sign_in_name: overview
                .sign_in
                .as_ref()
                .map(SignIn::name)
                .unwrap_or_default(),
            archived: overview.archived.is_some(),
            archive_reason: overview
                .archived
                .as_ref()
                .map(|archived| archived.reason.clone())
                .unwrap_or_default(),
            notes: details.notes.clone(),
            has_one_time_code: !details.otp.is_empty(),
            fields,
        })
    }

    /// Brings back a version from the history last fetched, as a new version.
    pub fn restore_version(&self, item_id: String, version: u64) -> Result<SaveOutcome, CoreError> {
        Ok(self
            .synced_vault()?
            .restore(item_id_from(&item_id)?, version)?
            .into())
    }

    /// What importing an export would do. Logins in no folder go into `unfiled_folder`, or
    /// stay your own.
    pub fn plan_import(
        &self,
        export: Arc<LoginExport>,
        unfiled_folder: Option<String>,
    ) -> Result<ImportPreview, CoreError> {
        let plan = self
            .synced_vault()?
            .plan_import(&export.logins, unfiled_folder.as_deref())?;
        Ok(ImportPreview {
            folders: plan
                .folders
                .into_iter()
                .map(|folder| ImportFolderSummary {
                    name: folder.name,
                    new: folder.new,
                    logins: count(folder.logins),
                })
                .collect(),
            own: count(plan.own),
            duplicates: count(plan.duplicates),
            view_only: plan
                .view_only
                .into_iter()
                .map(|(name, logins)| ImportFolderSummary {
                    name,
                    new: false,
                    logins: count(logins),
                })
                .collect(),
            one_time_codes: count(plan.one_time_codes),
            custom_fields: count(plan.custom_fields),
            fields_into_notes: plan.fields_into_notes,
        })
    }

    /// Imports an export, creating the folders it needs (for you only).
    /// Imports logins read from an export, as `plan_import` showed. `progress` hears how
    /// many are imported, and can stop it between batches.
    pub fn import(
        &self,
        export: Arc<LoginExport>,
        unfiled_folder: Option<String>,
        progress: Arc<dyn JobProgress>,
    ) -> Result<ImportResult, CoreError> {
        let mut report = |done: usize, total: usize| progress.advanced(done as u64, total as u64);
        let summary = self.synced_vault()?.import_reporting(
            &export.logins,
            unfiled_folder.as_deref(),
            &mut report,
        )?;
        Ok(ImportResult {
            added: count(summary.added),
            folders_created: count(summary.folders_created),
            duplicates: count(summary.duplicates),
            left_out: count(summary.left_out),
            stopped: summary.stopped,
        })
    }

    /// Logins deleted in the last 30 days that you can bring back, newest first, fetched
    /// fresh; empty (`None`) if the server is older than 0.9.0 and keeps none.
    pub fn deleted_logins(&self) -> Result<Option<Vec<DeletedLogin>>, CoreError> {
        Ok(self.vault()?.deleted()?.map(|rows| {
            rows.into_iter()
                .map(|row| DeletedLogin {
                    item_id: row.item_id.to_string(),
                    name: row.name,
                    username: row.username,
                    folder: row.folder,
                    deleted_by: row.deleted_by,
                    deleted_at: row.deleted_at,
                    kept_until: row.kept_until,
                })
                .collect()
        }))
    }

    /// Brings back a login from the list last fetched, for everyone who had it.
    pub fn undelete_login(&self, item_id: String) -> Result<SaveOutcome, CoreError> {
        Ok(self
            .synced_vault()?
            .undelete(item_id_from(&item_id)?)?
            .into())
    }

    /// Deletes a deleted login for good now, instead of after 30 days.
    pub fn purge_login(&self, item_id: String) -> Result<(), CoreError> {
        Ok(self.vault()?.purge(item_id_from(&item_id)?)?)
    }

    /// Brings back logins from Recently Deleted, as `undelete_login` does each, a batch at
    /// a time. `progress` hears how many are done, and can stop it between batches.
    pub fn undelete_logins(
        &self,
        item_ids: Vec<String>,
        progress: Arc<dyn JobProgress>,
    ) -> Result<UndeletedLogins, CoreError> {
        let ids = item_ids
            .iter()
            .map(|id| item_id_from(id))
            .collect::<Result<Vec<_>, _>>()?;
        let mut report = |done: usize, total: usize| progress.advanced(done as u64, total as u64);
        let summary = self.synced_vault()?.undelete_many(&ids, &mut report)?;
        Ok(UndeletedLogins {
            brought_back: count(summary.brought_back),
            changed_first: count(summary.changed_first),
            gone: count(summary.gone),
        })
    }

    /// Deletes logins in Recently Deleted for good: many to a request with a 0.23.0
    /// server, one at a time with an older one. `progress` hears how many have gone, and
    /// can stop it between requests. Returns how many went.
    pub fn purge_logins(
        &self,
        item_ids: Vec<String>,
        progress: Arc<dyn JobProgress>,
    ) -> Result<u64, CoreError> {
        let item_ids = item_ids
            .iter()
            .map(|id| item_id_from(id))
            .collect::<Result<Vec<_>, _>>()?;
        let mut report = |done: usize, total: usize| progress.advanced(done as u64, total as u64);
        let went = self.vault()?.purge_many(&item_ids, &mut report)?;
        Ok(went as u64)
    }

    /// Moves a login to another folder, or out of folders as yours (`None`). Who had it
    /// only through its old folder loses it.
    pub fn move_login(
        &self,
        item_id: String,
        to_folder: Option<String>,
    ) -> Result<SaveOutcome, CoreError> {
        Ok(self
            .synced_vault()?
            .move_item(item_id_from(&item_id)?, to_folder.as_deref())?
            .into())
    }

    /// Moves several logins at once to another folder, or out of folders as yours (`None`),
    /// in batch requests.
    pub fn move_logins(
        &self,
        item_ids: Vec<String>,
        to_folder: Option<String>,
    ) -> Result<MovedLogins, CoreError> {
        let ids = item_ids
            .iter()
            .map(|id| item_id_from(id))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(self
            .synced_vault()?
            .move_many(&ids, to_folder.as_deref())?
            .into())
    }

    /// Deletes a login for everyone who can open it.
    pub fn delete_login(&self, item_id: String) -> Result<SaveOutcome, CoreError> {
        Ok(self.synced_vault()?.delete(item_id_from(&item_id)?)?.into())
    }

    /// Deletes several logins at once, for everyone who can open them. Ones you can only
    /// view, and ones someone changed first, stay; the summary says how many. `progress`
    /// hears how many of those that can be deleted are done.
    pub fn delete_logins(
        &self,
        item_ids: Vec<String>,
        progress: Arc<dyn JobProgress>,
    ) -> Result<DeletedLogins, CoreError> {
        let ids = item_ids
            .iter()
            .map(|id| item_id_from(id))
            .collect::<Result<Vec<_>, _>>()?;
        let mut report = |done: usize, total: usize| {
            progress.advanced(done as u64, total as u64);
        };
        let summary = self
            .synced_vault()?
            .delete_many_reporting(&ids, &mut report)?;
        Ok(DeletedLogins {
            deleted: count(summary.deleted),
            changed_first: count(summary.changed_first),
            view_only: count(summary.view_only),
        })
    }

    /// Everyone on the server, fetched fresh.
    pub fn users(&self) -> Result<Vec<User>, CoreError> {
        Ok(self.vault()?.users()?.into_iter().map(User::from).collect())
    }

    /// Everyone as of the last sync, without asking the server again.
    pub fn known_users(&self) -> Result<Vec<User>, CoreError> {
        Ok(self
            .vault()?
            .known_users()
            .into_iter()
            .map(User::from)
            .collect())
    }

    /// Creates a single-use invite (owner only). `name` is how the new user will appear.
    pub fn invite(&self, name: String) -> Result<Invitation, CoreError> {
        Ok(self.vault()?.invite(&name)?.into())
    }

    /// The invites nobody has used yet (owner only), oldest first, fetched fresh; `None`
    /// if the server is older than 0.16.0, which doesn't list them.
    pub fn pending_invites(&self) -> Result<Option<Vec<PendingInvitation>>, CoreError> {
        Ok(self.vault()?.pending_invites()?.map(|invites| {
            invites
                .into_iter()
                .map(|invite| PendingInvitation {
                    id: invite.id,
                    name: invite.name,
                    created_at: invite.created_at,
                    expires_at: invite.expires_at,
                })
                .collect()
        }))
    }

    /// Revokes an invite nobody has used (owner only): its line stops working at once.
    pub fn revoke_invite(&self, id: i64) -> Result<(), CoreError> {
        Ok(self.vault()?.revoke_invite(id)?)
    }

    /// Approves a user (owner only) if the fingerprint they read out matches their keys.
    /// Returns their name.
    pub fn approve(&self, user_id: i64, fingerprint: String) -> Result<String, CoreError> {
        Ok(self.vault()?.approve(UserId(user_id), &fingerprint)?)
    }

    pub fn create_folder(&self, name: String) -> Result<(), CoreError> {
        self.vault()?.create_folder(&name)?;
        Ok(())
    }

    /// Every login you can open, from the local copy, in a KeePass file (.kdbx) encrypted
    /// with `passphrase`. The vault lock is released before Argon2id encryption runs, so
    /// copying passwords meanwhile doesn't wait.
    pub fn export_logins(&self, passphrase: String) -> Result<ExportedFile, CoreError> {
        let prepared = self.vault()?.prepare_export_kdbx(&passphrase)?;
        let export = prepared.encrypt(&passphrase)?;
        Ok(ExportedFile {
            logins: count(export.logins),
            left_out: count(export.left_out),
            data: export.file,
        })
    }

    /// Renames a folder, and the folders inside it you manage (managers).
    pub fn rename_folder(&self, folder: String, name: String) -> Result<FolderRenamed, CoreError> {
        let renamed = self.synced_vault()?.rename_folder(&folder, &name)?;
        Ok(FolderRenamed {
            name: renamed.name,
            kept: renamed.kept,
            problems: renamed.problems,
        })
    }

    /// Where moving a folder into `parent` (a folder or a level; nil: out to the top) would
    /// put it, and whether anyone else would see it move, fetched fresh. Fails, saying why,
    /// where it can't go.
    pub fn folder_move(
        &self,
        folder: String,
        parent: Option<String>,
    ) -> Result<FolderMove, CoreError> {
        let plan = self
            .synced_vault()?
            .folder_move(&folder, parent.as_deref())?;
        Ok(FolderMove {
            name: plan.name,
            inside: count(plan.inside),
            kept: count(plan.kept),
            seen_by_others: plan.seen_by_others,
        })
    }

    /// Moves a folder into `parent` (a folder or a level; nil: out to the top), with the
    /// folders inside it you manage. Who can open each stays the same.
    pub fn move_folder(
        &self,
        folder: String,
        parent: Option<String>,
    ) -> Result<FolderRenamed, CoreError> {
        let moved = self
            .synced_vault()?
            .move_folder(&folder, parent.as_deref())?;
        Ok(FolderRenamed {
            name: moved.name,
            kept: moved.kept,
            problems: moved.problems,
        })
    }

    /// Makes a level the sidebar shows, with only folders inside it, a folder of yours, if
    /// it isn't one: to share, rename or delete it as one.
    pub fn make_folder(&self, name: String) -> Result<(), CoreError> {
        Ok(self.synced_vault()?.make_folder(&name)?)
    }

    /// What deleting folders would delete, fetched fresh.
    pub fn folder_deletion(&self, folders: Vec<String>) -> Result<FolderDeletion, CoreError> {
        let plan = self.synced_vault()?.folder_deletion(&folders)?;
        Ok(FolderDeletion {
            folders: plan.folders.into_iter().map(Into::into).collect(),
            inside: plan.inside.into_iter().map(Into::into).collect(),
        })
    }

    /// Deletes a folder and folders inside it for everyone, the deepest first, each with
    /// the number of logins from `folder_deletion` that was agreed to. `progress` hears how
    /// many of those logins have gone.
    pub fn delete_folders(
        &self,
        folders: Vec<FolderToDelete>,
        progress: Arc<dyn JobProgress>,
    ) -> Result<SyncResult, CoreError> {
        let folders: Vec<(String, usize)> = folders
            .into_iter()
            .map(|folder| {
                (
                    folder.name,
                    usize::try_from(folder.logins).unwrap_or(usize::MAX),
                )
            })
            .collect();
        let mut report = |done: usize, total: usize| {
            progress.advanced(done as u64, total as u64);
        };
        Ok(self
            .vault()?
            .delete_folders_reporting(&folders, &mut report)?
            .into())
    }

    /// Deletes a folder for everyone (managers): its logins go to your Recently Deleted,
    /// or for good if this app can't open them. `logins` is the number from
    /// `folder_deletion` that was agreed to.
    pub fn delete_folder(&self, folder: String, logins: u64) -> Result<SyncResult, CoreError> {
        let logins = usize::try_from(logins).unwrap_or(usize::MAX);
        Ok(self.vault()?.delete_folder(&folder, logins)?.into())
    }

    /// Creates a folder inside another, named "Parent / Name". With `share_like_parent`,
    /// it starts out shared with the parent's people and groups, in the same roles.
    pub fn create_folder_inside(
        &self,
        parent: String,
        name: String,
        share_like_parent: bool,
    ) -> Result<FolderCreated, CoreError> {
        let created =
            self.synced_vault()?
                .create_folder_inside(&parent, &name, share_like_parent)?;
        Ok(FolderCreated {
            name: created.name,
            shared_with: created.shared_with,
            problems: created.problems,
        })
    }

    /// Shares a folder with an approved user. Returns their name.
    /// Shares a folder with an approved user (managers). Returns their name.
    pub fn share_folder(
        &self,
        folder: String,
        user_id: i64,
        role: Role,
    ) -> Result<String, CoreError> {
        Ok(self
            .synced_vault()?
            .share_folder(&folder, UserId(user_id), role.into())?)
    }

    pub fn folders(&self) -> Result<Vec<String>, CoreError> {
        Ok(self.vault()?.folders()?)
    }

    /// Your folders with your role in each, from the local copy.
    pub fn folder_summaries(&self) -> Result<Vec<FolderSummary>, CoreError> {
        Ok(self
            .vault()?
            .folder_roles()?
            .into_iter()
            .map(|(id, name, role)| FolderSummary {
                id: id.to_string(),
                name,
                role: role.into(),
            })
            .collect())
    }

    /// Everyone in a folder, with their roles.
    pub fn folder_members(&self, folder: String) -> Result<Vec<Person>, CoreError> {
        Ok(self
            .vault()?
            .folder_members(&folder)?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// Changes someone's role in a folder (managers).
    pub fn set_folder_role(
        &self,
        folder: String,
        user_id: i64,
        role: Role,
    ) -> Result<(), CoreError> {
        Ok(self
            .vault()?
            .set_folder_role(&folder, UserId(user_id), role.into())?)
    }

    /// Takes someone out of a folder, or you, to leave it. Someone else's removal also
    /// gives the folder a new key.
    pub fn remove_from_folder(&self, folder: String, user_id: i64) -> Result<(), CoreError> {
        Ok(self.vault()?.remove_from_folder(&folder, UserId(user_id))?)
    }

    /// Removes someone from the team (owner only). Returns their name.
    pub fn remove_user(&self, user_id: i64) -> Result<String, CoreError> {
        Ok(self.vault()?.remove_user(UserId(user_id))?)
    }

    /// Passwords to change, from the last sync, most recent first: logins you can change
    /// that someone could open before losing access. Saving a new password, or deleting
    /// the login, takes it off.
    pub fn to_change(&self) -> Result<Vec<ToChange>, CoreError> {
        Ok(self
            .vault()?
            .to_change()?
            .into_iter()
            .map(to_change_from)
            .collect())
    }

    /// Checks the passwords of the logins you can change: weak ones, ones other logins
    /// share, and ones set over a year ago. Passwords are opened in memory only. Scoring
    /// them leaves the vault free, so copying a password meanwhile doesn't wait.
    pub fn password_health(&self) -> Result<PasswordHealth, CoreError> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() as i64);
        let mut check = self.vault()?.begin_health(now)?;
        check.score();
        let health = self.vault()?.finish_health(check)?;
        Ok(PasswordHealth {
            logins: health
                .rows
                .into_iter()
                .map(|row| HealthLogin {
                    item_id: row.item_id.to_string(),
                    name: row.name,
                    username: row.username,
                    folder: row.folder,
                    weak: row.weak,
                    reused_with: row.reused_with,
                    reused_ids: row.reused_ids.iter().map(ToString::to_string).collect(),
                    old_since: row.old_since,
                    ignored: row.ignored.into_iter().map(Into::into).collect(),
                })
                .collect(),
            checked: health.checked as u32,
            ages_known: health.ages_known,
            ignored_only_here: health.ignored_only_here,
        })
    }

    /// Ignores these Password Health findings for a login, on top of any you ignore
    /// already, on each of your Macs, whatever its password is from now on.
    pub fn ignore_health(
        &self,
        item_id: String,
        problems: Vec<HealthProblem>,
    ) -> Result<SettingsSaved, CoreError> {
        let problems: Vec<CoreHealthProblem> = problems.into_iter().map(Into::into).collect();
        Ok(self
            .vault()?
            .ignore_health(item_id_from(&item_id)?, &problems)?
            .into())
    }

    /// Shows a login's Password Health findings again.
    pub fn stop_ignoring_health(&self, item_id: String) -> Result<SettingsSaved, CoreError> {
        Ok(self
            .vault()?
            .stop_ignoring_health(item_id_from(&item_id)?)?
            .into())
    }

    /// Takes a login off the list for one person, without changing its password.
    pub fn dismiss_to_change(&self, item_id: String, user_id: i64) -> Result<(), CoreError> {
        Ok(self
            .vault()?
            .dismiss(item_id_from(&item_id)?, UserId(user_id))?)
    }

    /// Takes everything one person could see off the list. Returns how many.
    pub fn dismiss_all_to_change(&self, user_id: i64) -> Result<u32, CoreError> {
        let count = self.vault()?.dismiss_all(UserId(user_id))?;
        Ok(u32::try_from(count).unwrap_or(u32::MAX))
    }

    /// Takes a login off To Change for everyone listed on it, in one request and one save.
    pub fn dismiss_item_to_change(&self, item_id: String) -> Result<u32, CoreError> {
        let dismissed = self.vault()?.dismiss_item(item_id_from(&item_id)?)?;
        Ok(count(dismissed))
    }

    /// Adds a login to a folder, or with no folder as yours alone until you share it.
    /// Returns its id, to show it.
    pub fn add_login(
        &self,
        folder: Option<String>,
        fields: LoginFields,
    ) -> Result<String, CoreError> {
        let (hidden, shown_fields) = custom_fields(fields.fields, &[]);
        let overview = Overview {
            name: fields.name,
            username: fields.username,
            url: fields.url,
            description: fields.description,
            password_label: fields.password_label,
            tile_color: fields.tile_color,
            tile_icon: fields.tile_icon,
            tile_image: fields.tile_image.unwrap_or_default().into(),
            sign_in: sign_in_from(fields.sign_in, &fields.sign_in_login, None)?,
            related: related_from(fields.related, &[])?,
            shown_fields,
            ..Overview::default()
        };
        let details = Details {
            password: fields.password,
            notes: fields.notes,
            otp: fields.one_time_code,
            fields: hidden,
        };
        let id = self
            .synced_vault()?
            .add(folder.as_deref(), overview, details)?;
        Ok(id.to_string())
    }

    /// Shares one login with an approved user, without the rest of its folder. Returns
    /// their name.
    pub fn share_login(
        &self,
        item_id: String,
        user_id: i64,
        role: Role,
    ) -> Result<String, CoreError> {
        Ok(self.synced_vault()?.share_item(
            item_id_from(&item_id)?,
            UserId(user_id),
            role.into(),
        )?)
    }

    /// Shares several logins with a person (`user_id`) or, without one, a group (`group`, by
    /// name), each as `share_login` or `share_login_with_group` does. Ones you don't manage,
    /// or that already reach them directly, stay as they are; the summary says how many.
    /// `progress` hears how many of the rest are done.
    pub fn share_logins(
        &self,
        item_ids: Vec<String>,
        user_id: Option<i64>,
        group: Option<String>,
        role: Role,
        progress: Arc<dyn JobProgress>,
    ) -> Result<SharedLogins, CoreError> {
        let ids = item_ids
            .iter()
            .map(|id| item_id_from(id))
            .collect::<Result<Vec<_>, _>>()?;
        let with = match (user_id, group.as_deref()) {
            (Some(user_id), _) => ShareWith::User(UserId(user_id)),
            (None, Some(group)) => ShareWith::Group(group),
            (None, None) => {
                return Err(anyhow::anyhow!("pick someone or a group to share with").into());
            }
        };
        let mut report = |done: usize, total: usize| {
            progress.advanced(done as u64, total as u64);
        };
        let summary =
            self.synced_vault()?
                .share_many_reporting(&ids, with, role.into(), &mut report)?;
        Ok(SharedLogins {
            shared: count(summary.shared),
            not_managed: count(summary.not_managed),
            already: count(summary.already),
            changed_first: count(summary.changed_first),
        })
    }

    /// Who has a login directly: whoever made it and everyone it's shared with, with roles.
    pub fn login_people(&self, item_id: String) -> Result<Vec<Person>, CoreError> {
        Ok(self
            .vault()?
            .item_people(item_id_from(&item_id)?)?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// Changes the role of someone a login is shared with directly (managers).
    pub fn set_login_role(
        &self,
        item_id: String,
        user_id: i64,
        role: Role,
    ) -> Result<(), CoreError> {
        Ok(self
            .vault()?
            .set_item_role(item_id_from(&item_id)?, UserId(user_id), role.into())?)
    }

    /// Takes away someone's copy of a login (managers). Returns their name.
    pub fn unshare_login(&self, item_id: String, user_id: i64) -> Result<String, CoreError> {
        Ok(self
            .synced_vault()?
            .unshare_item(item_id_from(&item_id)?, UserId(user_id))?)
    }

    // Groups

    /// Every group on the team, from the local copy.
    pub fn groups(&self) -> Result<Vec<GroupSummary>, CoreError> {
        Ok(self
            .vault()?
            .groups()
            .into_iter()
            .map(group_summary_from)
            .collect())
    }

    /// Makes a group (owner only) with you and these people in it, and you as its manager.
    pub fn create_group(&self, name: String, member_ids: Vec<i64>) -> Result<(), CoreError> {
        let members: Vec<UserId> = member_ids.into_iter().map(UserId).collect();
        self.synced_vault()?.create_group(&name, &members)?;
        Ok(())
    }

    /// Adds someone to a group (its managers in it). Returns their name.
    pub fn add_to_group(&self, group: String, user_id: i64) -> Result<String, CoreError> {
        Ok(self.synced_vault()?.add_to_group(&group, UserId(user_id))?)
    }

    /// Deletes a group (the owner, or a manager in it): its members lose what only it gave
    /// them, and folders shared with it get new keys, here if you manage them.
    pub fn delete_group(&self, group: String) -> Result<SyncResult, CoreError> {
        Ok(self.vault()?.delete_group(&group)?.into())
    }

    /// Takes someone out of a group, or you, to leave it. The group, and folders shared
    /// with it, then get new keys.
    pub fn remove_from_group(&self, group: String, user_id: i64) -> Result<SyncResult, CoreError> {
        Ok(self
            .vault()?
            .remove_from_group(&group, UserId(user_id))?
            .into())
    }

    pub fn rename_group(&self, group: String, name: String) -> Result<(), CoreError> {
        Ok(self.synced_vault()?.rename_group(&group, &name)?)
    }

    /// Makes someone in a group one of its managers, or not.
    pub fn set_group_manager(
        &self,
        group: String,
        user_id: i64,
        manager: bool,
    ) -> Result<(), CoreError> {
        Ok(self
            .synced_vault()?
            .set_group_manager(&group, UserId(user_id), manager)?)
    }

    /// Everyone in a folder and every group it's shared with, with their roles.
    pub fn folder_sharing(&self, folder: String) -> Result<Sharing, CoreError> {
        let (people, groups) = self.vault()?.folder_sharing(&folder)?;
        Ok(Sharing {
            people: people.into_iter().map(Into::into).collect(),
            groups: groups.into_iter().map(Into::into).collect(),
        })
    }

    /// Shares a folder with a group (managers). Returns the group's name.
    pub fn share_folder_with_group(
        &self,
        folder: String,
        group: String,
        role: Role,
    ) -> Result<String, CoreError> {
        Ok(self
            .synced_vault()?
            .share_folder_with_group(&folder, &group, role.into())?)
    }

    pub fn set_folder_group_role(
        &self,
        folder: String,
        group: String,
        role: Role,
    ) -> Result<(), CoreError> {
        Ok(self
            .vault()?
            .set_folder_group_role(&folder, &group, role.into())?)
    }

    /// Stops sharing a folder with a group (managers); the folder then gets a new key.
    pub fn remove_group_from_folder(
        &self,
        folder: String,
        group: String,
    ) -> Result<SyncResult, CoreError> {
        Ok(self
            .vault()?
            .remove_group_from_folder(&folder, &group)?
            .into())
    }

    /// Who has a login directly, and the groups it's shared with, with roles.
    pub fn login_sharing(&self, item_id: String) -> Result<Sharing, CoreError> {
        let (people, groups) = self.vault()?.item_sharing(item_id_from(&item_id)?)?;
        Ok(Sharing {
            people: people.into_iter().map(Into::into).collect(),
            groups: groups.into_iter().map(Into::into).collect(),
        })
    }

    /// Shares one login with a group. Returns the group's name.
    pub fn share_login_with_group(
        &self,
        item_id: String,
        group: String,
        role: Role,
    ) -> Result<String, CoreError> {
        Ok(self.synced_vault()?.share_item_with_group(
            item_id_from(&item_id)?,
            &group,
            role.into(),
        )?)
    }

    pub fn set_login_group_role(
        &self,
        item_id: String,
        group: String,
        role: Role,
    ) -> Result<(), CoreError> {
        Ok(self
            .vault()?
            .set_item_group_role(item_id_from(&item_id)?, &group, role.into())?)
    }

    /// Takes a group's copy of a login away (managers). Returns the group's name.
    pub fn unshare_login_group(&self, item_id: String, group: String) -> Result<String, CoreError> {
        Ok(self
            .synced_vault()?
            .unshare_item_group(item_id_from(&item_id)?, &group)?)
    }
}

impl Vault {
    fn vault(&self) -> Result<MutexGuard<'_, keystead_client::Vault>, CoreError> {
        self.inner.lock().map_err(|_| CoreError::Failed {
            message: "the vault stopped working after an earlier error; lock and unlock again"
                .into(),
        })
    }

    /// The vault, held, for an action that syncs first: synced as `sync` does, with the
    /// vault free while it waits on the server, and held from then on, so the action's own
    /// sync has nothing to add (see `keystead_client::Vault::sync_first`). Copying a
    /// password meanwhile waits only for the action's own requests, and not at all if the
    /// server can't be reached.
    fn synced_vault(&self) -> Result<MutexGuard<'_, keystead_client::Vault>, CoreError> {
        let mut fetch = self.vault()?.begin_sync();
        fetch.fetch();
        let mut vault = self.vault()?;
        vault.finish_sync(fetch)?;
        Ok(vault)
    }
}

/// Checks a one-time code setup someone pasted or scanned (an otpauth:// link, or a site's
/// setup key) and says who it's for, like "GitHub (octocat)"; empty if it doesn't say.
#[uniffi::export]
pub fn describe_one_time_code(text: String) -> Result<String, CoreError> {
    let link = keystead_core::otp::normalize(&text).map_err(anyhow::Error::from)?;
    Ok(keystead_core::otp::label(&link).map_err(anyhow::Error::from)?)
}

/// The secret in a login's one-time code setup, to edit on its own: "JBSWY3DPEHPK3PXP" for
/// `otpauth://totp/GitHub:octocat?secret=JBSWY3DPEHPK3PXP&issuer=GitHub`.
#[uniffi::export]
pub fn one_time_code_secret(link: String) -> Result<String, CoreError> {
    Ok(keystead_core::otp::secret(&link).map_err(anyhow::Error::from)?)
}

/// The otpauth:// link in a one-time code QR code in an image file, such as a screenshot of
/// a site's setup page; none if there's no such code in it. For apps without a QR reader of
/// their own: the Windows app.
#[uniffi::export]
pub fn read_one_time_code_qr(image: Vec<u8>) -> Result<Option<String>, CoreError> {
    Ok(keystead_client::qr::one_time_code_from_image(&image)?)
}

/// The version of the core this app was built with.
/// The folders archived as a whole, by name: ones whose logins, and those in the folders
/// inside them, are all archived, at least one with that folder. Apps show them, with the
/// folders inside them, in Archive rather than among the folders in use.
#[uniffi::export]
pub fn archived_folders(logins: Vec<FolderLogin>) -> Vec<String> {
    let places: Vec<keystead_client::LoginPlace<'_>> = logins
        .iter()
        .map(|login| keystead_client::LoginPlace {
            folder: login.folder.as_deref(),
            archived: login.archived,
            archived_with: login.archived_with.as_deref(),
        })
        .collect();
    keystead_client::archived_folders(&places)
        .into_iter()
        .collect()
}

/// How long one of the client's requests took to be answered: its method, its path with ids
/// left out, the answer's status (0 for none) and the milliseconds until it came.
#[derive(uniffi::Record)]
pub struct RequestTiming {
    pub method: String,
    pub path: String,
    pub status: u16,
    pub millis: u64,
}

/// The requests answered since the last call, oldest first (at most the last 64), for an
/// app to log where a slow sync's time went. Nothing of what was sent or answered.
#[uniffi::export]
pub fn take_request_timings() -> Vec<RequestTiming> {
    keystead_client::http::take_request_times()
        .into_iter()
        .map(|time| RequestTiming {
            method: time.method,
            path: time.path,
            status: time.status,
            millis: time.millis,
        })
        .collect()
}

#[uniffi::export]
pub fn core_version() -> String {
    keystead_core::VERSION.to_owned()
}

/// A newer Keystead for the Windows app, from its release's signed feed.
#[derive(uniffi::Record)]
pub struct AppUpdate {
    /// "0.52.0".
    pub version: String,
    /// The release's page: what changed.
    pub page: String,
    /// The installer's size, in bytes, for a Keystead installed with it.
    pub setup_length: u64,
    /// The portable zip's size, in bytes.
    pub portable_length: u64,
}

impl From<keystead_client::updates::Update> for AppUpdate {
    fn from(update: keystead_client::updates::Update) -> Self {
        AppUpdate {
            version: update.version,
            page: update.page,
            setup_length: update.setup.length,
            portable_length: update.portable.length,
        }
    }
}

fn windows_app(arm64: bool) -> keystead_client::updates::App {
    if arm64 {
        keystead_client::updates::App::WindowsArm64
    } else {
        keystead_client::updates::App::WindowsX64
    }
}

/// Whether a newer Keystead than `current` is out for the Windows app for this PC's
/// processor (`arm64` for an ARM PC, otherwise x64): its release's feed, if it's signed with
/// the release key. Sends only the app's name and version. Blocks on the network.
#[uniffi::export]
pub fn check_for_windows_app_update(
    current: String,
    arm64: bool,
) -> Result<Option<AppUpdate>, CoreError> {
    let user_agent = format!("Keystead-Windows/{current}");
    let update = keystead_client::updates::check(windows_app(arm64), &current, &user_agent)?;
    Ok(update.map(AppUpdate::from))
}

/// Downloads the newest release's installer, or with `portable` its portable zip, to the
/// file `to`, if it's newer than `current`, after checking its feed's signature again. The
/// file is kept only if its length and SHA-256 are the signed feed's. `progress` hears
/// bytes done of the total, and stops the download by returning false. Returns the version
/// downloaded, or None if there's no newer one now. Blocks on the network.
#[uniffi::export]
pub fn download_windows_app_update(
    current: String,
    arm64: bool,
    portable: bool,
    to: String,
    progress: Arc<dyn JobProgress>,
) -> Result<Option<String>, CoreError> {
    use keystead_client::updates::Kind;
    let user_agent = format!("Keystead-Windows/{current}");
    let kind = if portable {
        Kind::Portable
    } else {
        Kind::Setup
    };
    Ok(keystead_client::updates::download(
        windows_app(arm64),
        &current,
        &user_agent,
        kind,
        std::path::Path::new(&to),
        &mut |done, total| progress.advanced(done, total),
    )?)
}

/// Reads update feeds and files from a test server at `base` (ending in /), checked with
/// `key` (an Ed25519 public key, base64), instead of the releases'. Debug builds of the core
/// only; a release build refuses.
#[uniffi::export]
pub fn use_test_update_source(base: String, key: String) -> Result<(), CoreError> {
    Ok(keystead_client::updates::use_test_source(&base, &key)?)
}

/// A fresh random device id.
#[uniffi::export]
pub fn new_device_id() -> String {
    DeviceId::random().to_string()
}

/// A device name as the server will keep it: without characters that could disguise it,
/// and each run of spaces as one. Apps check a new name with it before renaming.
#[uniffi::export]
pub fn clean_device_name(name: String) -> String {
    keystead_core::api::clean_device_name(&name)
}

/// A random password: `length` characters (see `password_rules`), letters with digits and
/// symbols if asked for, each kind at least once, look-alikes such as l, O and 0 left out.
#[uniffi::export]
pub fn generate_password(length: u32, digits: bool, symbols: bool) -> String {
    keystead_client::generate_password_with(keystead_client::PasswordRecipe {
        length: length as usize,
        digits,
        symbols,
    })
}

/// What generated passwords can be: how long, and which symbols they use.
#[derive(uniffi::Record)]
pub struct PasswordRules {
    pub min_length: u32,
    pub max_length: u32,
    /// "-_.!@#%^*".
    pub symbols: String,
}

#[uniffi::export]
pub fn password_rules() -> PasswordRules {
    PasswordRules {
        min_length: count(*keystead_client::PASSWORD_LENGTHS.start()),
        max_length: count(*keystead_client::PASSWORD_LENGTHS.end()),
        symbols: keystead_client::PASSWORD_SYMBOLS.to_owned(),
    }
}

/// Fetches the icon of the website `url` is on, from that site only, and draws it as a
/// login keeps it. Needs no vault, so several sites can be fetched at once.
#[uniffi::export]
pub fn fetch_website_icon(url: String) -> Result<Vec<u8>, CoreError> {
    Ok(keystead_client::icons::fetch_website_icon(&url)?)
}

/// Draws a picture someone chose for a tile (pasted, dropped or picked from a file) as a
/// login keeps it: 64 pixels square, a PNG of at most 16 KB, nothing of the original kept.
/// Fails for something that isn't a picture this can read, or one too small to draw.
#[uniffi::export]
pub fn tile_picture(image: Vec<u8>) -> Result<Vec<u8>, CoreError> {
    keystead_client::icons::tile_png(&image).map_err(|error| CoreError::InvalidInput {
        message: format!("{error:#}"),
    })
}

/// Whose account this Mac keeps, on which server, and their picture, for the lock screen.
#[derive(uniffi::Record)]
pub struct LockedAccount {
    pub name: String,
    pub server: String,
    /// Their picture, a PNG; None without one.
    pub avatar: Option<Vec<u8>>,
}

/// The account in the profile at `profile_path`, read without unlocking (neither its name,
/// its server nor its picture is secret), so the lock screen can say whose it is; None
/// without one.
#[uniffi::export]
pub fn locked_account(profile_path: String) -> Option<LockedAccount> {
    let label =
        keystead_client::profile::Profile::account_label(std::path::Path::new(&profile_path))
            .ok()?;
    Some(LockedAccount {
        name: label.name,
        server: label.server,
        avatar: (!label.avatar.is_empty()).then_some(label.avatar),
    })
}

/// While locked, when the app can't sign in: the account's devices added with the Recovery
/// Kit since this one was, that the person hasn't said were theirs, asked with the check
/// token an unlocked sync keeps in the profile at `profile_path`. None until it has one, or
/// if the server doesn't know it (the device was removed, or the server is older than
/// 0.39.0). Ask every minute or so, off the main thread: it's a request to the server.
#[uniffi::export]
pub fn locked_kit_devices(profile_path: String) -> Result<Option<Vec<AccountDevice>>, CoreError> {
    Ok(
        keystead_client::kit_devices_while_locked(std::path::Path::new(&profile_path))?
            .map(|devices| devices.into_iter().map(AccountDevice::from).collect()),
    )
}

/// Draws a picture someone chose for themselves (pasted, dropped, picked from a file or
/// their Mac's own) as everyone sees it: its middle cropped square, 128 pixels, a PNG,
/// nothing of the original kept. Fails for something that isn't a picture this can read.
#[uniffi::export]
pub fn avatar_picture(image: Vec<u8>) -> Result<Vec<u8>, CoreError> {
    keystead_client::icons::avatar_png(&image).map_err(|error| CoreError::InvalidInput {
        message: format!("{error:#}"),
    })
}

/// A website icon's name by its contents, as `ItemSummary.tile_image_id` gives it.
#[uniffi::export]
pub fn tile_image_id(png: Vec<u8>) -> String {
    keystead_client::tile_image_id(&png)
}

/// The accounts elsewhere a login can sign in with, by name (`google`…), in the order apps
/// offer them; any other is `other:` and its name.
#[uniffi::export]
pub fn sign_in_accounts() -> Vec<String> {
    keystead_core::items::SIGN_IN_ACCOUNTS
        .iter()
        .map(|name| (*name).to_owned())
        .collect()
}

/// What to call a way to sign in, by `ItemSummary.sign_in`: "By email", "Google", or the
/// name typed for another account.
#[uniffi::export]
pub fn sign_in_name(with: String) -> String {
    keystead_core::items::sign_in_name(&with)
}

/// The colours a login's tile can be, by name, in the order apps offer them.
#[uniffi::export]
pub fn tile_colors() -> Vec<String> {
    keystead_core::items::TILE_COLORS
        .iter()
        .map(|name| (*name).to_owned())
        .collect()
}

/// The symbols a login's tile can show, by name, in the order apps offer them. Each app maps
/// them to an icon set of its own platform.
#[uniffi::export]
pub fn tile_symbols() -> Vec<String> {
    keystead_core::items::TILE_SYMBOLS
        .iter()
        .map(|name| (*name).to_owned())
        .collect()
}

/// The shortest passphrase an export takes.
#[uniffi::export]
pub fn min_export_passphrase() -> u32 {
    count(keystead_client::MIN_EXPORT_PASSPHRASE)
}

/// The account secret as the 24 words of a recovery kit. The words are as secret as the
/// account itself: show them only for the user to write down or print.
#[uniffi::export]
pub fn recovery_words(account_secret: Vec<u8>) -> Result<String, CoreError> {
    Ok(account_secret_from(account_secret)?
        .recovery_words()
        .to_string())
}

/// The fingerprint of the account with this secret, for its Recovery Kit to carry: a new
/// kit's words give new keys, so a new fingerprint, before the change to them is done.
#[uniffi::export]
pub fn account_fingerprint(account_secret: Vec<u8>) -> Result<String, CoreError> {
    let secret = account_secret_from(account_secret)?;
    Ok(AccountKeys::derive(&secret).public().fingerprint())
}

/// Whose a Recovery Kit is, once its server has said it takes it.
#[derive(uniffi::Record)]
pub struct KitCheck {
    /// The team's owner's, whose devices the team always takes, one without a security chip
    /// too.
    pub owner: bool,
}

/// Checks a Recovery Kit's secret with its server, and the owner's fingerprint, before the
/// person chooses how to unlock: a kit that opens nothing says why. Registers nothing.
#[uniffi::export]
pub fn check_recovery_kit(
    server: String,
    account_secret: Vec<u8>,
    owner_fingerprint: Option<String>,
) -> Result<KitCheck, CoreError> {
    let secret = account_secret_from(account_secret)?;
    let kit = keystead_client::check_recovery_kit(&server, &secret, owner_fingerprint.as_deref())?;
    Ok(KitCheck { owner: kit.owner })
}

/// Wraps the account secret for Windows Hello, for the Windows app to keep beside it:
/// `signature` is the Windows Hello key's over `challenge`, 32 random bytes made once, and
/// `public_key` is that key's, as Windows gives it. Returns the wrapped key as JSON, in the
/// shape docs/format.md gives every wrapped key
/// (`windows-hello-hkdf-sha256-xchacha20poly1305`).
#[uniffi::export]
pub fn wrap_for_windows_hello(
    account_secret: Vec<u8>,
    signature: Vec<u8>,
    challenge: Vec<u8>,
    public_key: Vec<u8>,
) -> Result<String, CoreError> {
    let secret = account_secret_from(account_secret)?;
    let hello = WindowsHello {
        signature: &signature,
        challenge: &challenge,
        public_key: &public_key,
    };
    let wrapped = secret.wrap_for_windows_hello(&hello).map_err(|_| {
        invalid("a Windows Hello signature, a 32-byte challenge and a public key are needed")
    })?;
    serde_json::to_string(&wrapped).map_err(|error| CoreError::Failed {
        message: error.to_string(),
    })
}

/// Opens the account secret wrapped by `wrap_for_windows_hello`, with the same Windows
/// Hello key's signature over the same challenge.
#[uniffi::export]
pub fn unwrap_for_windows_hello(
    wrapped: String,
    signature: Vec<u8>,
    challenge: Vec<u8>,
    public_key: Vec<u8>,
) -> Result<Vec<u8>, CoreError> {
    let wrapped: WrappedKey =
        serde_json::from_str(&wrapped).map_err(|_| invalid("that isn't a wrapped key"))?;
    let hello = WindowsHello {
        signature: &signature,
        challenge: &challenge,
        public_key: &public_key,
    };
    let secret = AccountSecret::unwrap_for_windows_hello(&wrapped, &hello).map_err(|error| {
        CoreError::Failed {
            message: match error {
                keystead_core::Error::Decrypt => {
                    "Windows Hello's key doesn't open this PC's account secret".to_owned()
                }
                other => other.to_string(),
            },
        }
    })?;
    Ok(secret.as_bytes().to_vec())
}

/// Wraps the account secret for a Keystead password on Windows: `signature` is the TPM
/// password key's over `challenge`, and `public_key` that key's. The same as
/// `wrap_for_windows_hello`, with its own scheme
/// (`windows-password-hkdf-sha256-xchacha20poly1305`).
#[uniffi::export]
pub fn wrap_for_windows_password(
    account_secret: Vec<u8>,
    signature: Vec<u8>,
    challenge: Vec<u8>,
    public_key: Vec<u8>,
) -> Result<String, CoreError> {
    let secret = account_secret_from(account_secret)?;
    let key = WindowsPassword {
        signature: &signature,
        challenge: &challenge,
        public_key: &public_key,
    };
    let wrapped = secret.wrap_for_windows_password(&key).map_err(|_| {
        invalid("the password key's signature, a 32-byte challenge and a public key are needed")
    })?;
    serde_json::to_string(&wrapped).map_err(|error| CoreError::Failed {
        message: error.to_string(),
    })
}

/// Opens the account secret wrapped by `wrap_for_windows_password`, with the same TPM key's
/// signature over the same challenge.
#[uniffi::export]
pub fn unwrap_for_windows_password(
    wrapped: String,
    signature: Vec<u8>,
    challenge: Vec<u8>,
    public_key: Vec<u8>,
) -> Result<Vec<u8>, CoreError> {
    let wrapped: WrappedKey =
        serde_json::from_str(&wrapped).map_err(|_| invalid("that isn't a wrapped key"))?;
    let key = WindowsPassword {
        signature: &signature,
        challenge: &challenge,
        public_key: &public_key,
    };
    let secret = AccountSecret::unwrap_for_windows_password(&wrapped, &key).map_err(|error| {
        CoreError::Failed {
            message: match error {
                keystead_core::Error::Decrypt => {
                    "The Keystead password's key doesn't open this PC's account secret".to_owned()
                }
                other => other.to_string(),
            },
        }
    })?;
    Ok(secret.as_bytes().to_vec())
}

/// Reads the 24 words of a recovery kit back into the account secret. Spacing, case and
/// numbering don't matter; a mistyped word is reported.
#[uniffi::export]
pub fn account_secret_from_recovery_words(words: String) -> Result<Vec<u8>, CoreError> {
    let secret =
        keystead_core::keys::AccountSecret::from_recovery_words(&words).map_err(|error| {
            CoreError::InvalidInput {
                message: error.to_string(),
            }
        })?;
    Ok(secret.as_bytes().to_vec())
}

/// This Mac joining its account from a device the account already has: it has sent its
/// one-time key with the setup line, shows the code to type there, and waits for the
/// account secret. Then `Vault::recover`, with the line's server and owner fingerprint,
/// finishes.
/// Waiting on the server for something new to sync (`Vault::begin_wait`).
#[derive(uniffi::Object)]
pub struct ChangeWait {
    inner: keystead_client::ChangeWait,
}

/// What waiting on the server came to.
#[derive(uniffi::Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum WaitOutcome {
    /// Something you see changed, or signing in again is due: sync now.
    Changed,
    /// Nothing changed meanwhile: wait again.
    Quiet,
    /// The server is older than 0.31.0 and can't wait: sync every few minutes instead.
    Unsupported,
}

#[uniffi::export]
impl ChangeWait {
    /// Waits up to about a minute for anything a sync would bring. Blocks until the server
    /// answers; fails if it can't be reached.
    pub fn wait(&self) -> Result<WaitOutcome, CoreError> {
        Ok(match self.inner.wait(keystead_client::WAIT_SECONDS)? {
            keystead_client::Waited::Changed => WaitOutcome::Changed,
            keystead_client::Waited::Quiet => WaitOutcome::Quiet,
            keystead_client::Waited::Unsupported => WaitOutcome::Unsupported,
        })
    }
}

#[derive(uniffi::Object)]
pub struct DeviceJoin {
    inner: keystead_client::JoiningDevice,
}

#[uniffi::export]
impl DeviceJoin {
    /// Joins with a setup line pasted from the other device.
    #[uniffi::constructor]
    pub fn start(line: String, device_name: String) -> Result<Arc<Self>, CoreError> {
        let line = keystead_client::DeviceSetupLine::parse(&line).map_err(|error| {
            CoreError::InvalidInput {
                message: format!("{error:#}"),
            }
        })?;
        Ok(Arc::new(Self {
            inner: keystead_client::JoiningDevice::start(line, &device_name)?,
        }))
    }

    /// The code to type on the other device.
    pub fn code(&self) -> String {
        self.inner.code().to_owned()
    }

    pub fn server(&self) -> String {
        self.inner.line().server.clone()
    }

    pub fn owner_fingerprint(&self) -> String {
        self.inner.line().owner_fingerprint.clone()
    }

    /// Asks once for the account secret; empty until the other device sends it.
    pub fn poll(&self) -> Result<Option<Vec<u8>>, CoreError> {
        Ok(self.inner.poll()?.map(|secret| secret.as_bytes().to_vec()))
    }

    /// Registers this device once `poll` has the secret, as `Vault.recover` does, on the
    /// line's server with its owner, starting from what the other device had seen. Sync
    /// afterwards to fetch folders and logins.
    pub fn finish(
        &self,
        profile_path: String,
        account_secret: Vec<u8>,
        device_id: String,
        device_name: String,
        signer: Arc<dyn DeviceSigner>,
    ) -> Result<Arc<Vault>, CoreError> {
        let secret = account_secret_from(account_secret)?;
        let vault = self.inner.finish(
            Path::new(&profile_path),
            NewAccount {
                server: &self.inner.line().server,
                secret: &secret,
                device_id: device_id_from(&device_id)?,
                device_name: &device_name,
                signer: Arc::new(SignerAdapter(signer)),
            },
        )?;
        Ok(Arc::new(Vault {
            inner: Mutex::new(vault),
        }))
    }
}

/// Reads a line from the owner for recovering with their help.
#[uniffi::export]
pub fn parse_recovery_line(text: String) -> Result<RecoveryLineInfo, CoreError> {
    let line = recovery_line(&text)?;
    Ok(RecoveryLineInfo {
        server: line.server,
        owner_fingerprint: line.owner_fingerprint,
    })
}

/// Sends this device's new account keys for a recovery the owner started; nothing changes
/// until the owner approves. The signer only gives its public key here.
#[uniffi::export]
pub fn claim_recovery(
    line: String,
    account_secret: Vec<u8>,
    device_id: String,
    device_name: String,
    signer: Arc<dyn DeviceSigner>,
) -> Result<RecoveryClaimInfo, CoreError> {
    let line = recovery_line(&line)?;
    let secret = account_secret_from(account_secret)?;
    let claim = keystead_client::claim_recovery(
        &line,
        &NewAccount {
            server: &line.server,
            secret: &secret,
            device_id: device_id_from(&device_id)?,
            device_name: &device_name,
            signer: Arc::new(SignerAdapter(signer)),
        },
    )?;
    Ok(RecoveryClaimInfo {
        user_id: claim.user_id.0,
        name: claim.name,
        fingerprint: claim.fingerprint,
    })
}

/// Whether the owner has approved a recovery yet; a cancelled or expired one is an error.
#[uniffi::export]
pub fn recovery_approved(line: String) -> Result<bool, CoreError> {
    Ok(keystead_client::recovery_approved(&recovery_line(&line)?)?)
}

/// Where a recovery stands, for the new device waiting on it.
#[derive(uniffi::Enum)]
pub enum RecoveryProgress {
    Waiting,
    Approved,
    /// The owner cancelled it, or it expired.
    Ended,
}

/// Asks whether the owner has approved yet. An error means the server couldn't be asked:
/// keep waiting and ask again.
#[uniffi::export]
pub fn recovery_progress(line: String) -> Result<RecoveryProgress, CoreError> {
    Ok(
        match keystead_client::recovery_progress(&recovery_line(&line)?)? {
            keystead_client::RecoveryProgress::Waiting => RecoveryProgress::Waiting,
            keystead_client::RecoveryProgress::Approved => RecoveryProgress::Approved,
            keystead_client::RecoveryProgress::Ended => RecoveryProgress::Ended,
        },
    )
}

fn recovery_line(text: &str) -> Result<keystead_client::RecoveryLine, CoreError> {
    keystead_client::RecoveryLine::parse(text).map_err(|error| CoreError::InvalidInput {
        message: format!("{error:#}"),
    })
}

/// Why a server address typed in can't be used for a new account or device, or none if it
/// can: https://, or http:// for a server on this Mac.
#[uniffi::export]
pub fn server_address_problem(server: String) -> Option<String> {
    keystead_client::http::check_server_address(&server)
        .err()
        .map(|error| format!("{error:#}"))
}

/// Reads an invite pasted from a message.
#[uniffi::export]
pub fn parse_invite(text: String) -> Result<Invitation, CoreError> {
    InviteInfo::parse(&text)
        .map(Invitation::from)
        .map_err(|error| CoreError::InvalidInput {
            message: format!("{error:#}"),
        })
}

/// The account secret from Swift's bytes, which are wiped here once copied: the secret
/// opens everything. (`AccountSecret` wipes itself in turn.)
fn account_secret_from(bytes: Vec<u8>) -> Result<AccountSecret, CoreError> {
    let bytes = Zeroizing::new(bytes);
    if bytes.len() != 32 {
        return Err(invalid("an account secret is 32 bytes"));
    }
    let mut secret = Zeroizing::new([0u8; 32]);
    secret.copy_from_slice(&bytes);
    Ok(AccountSecret::from_bytes(*secret))
}

fn device_id_from(text: &str) -> Result<DeviceId, CoreError> {
    text.parse()
        .map_err(|_| invalid("the device id isn't a UUID"))
}

/// A way to sign in as the app gives it, keeping what a newer app added inside the one
/// `before` had, if it's the same way.
fn sign_in_from(
    with: String,
    login: &str,
    before: Option<SignIn>,
) -> Result<Option<SignIn>, CoreError> {
    if with.trim().is_empty() {
        return Ok(None);
    }
    let login = (!login.is_empty())
        .then(|| item_id_from(login))
        .transpose()?;
    let unknown = before
        .filter(|before| before.with == with.trim())
        .map(|before| before.unknown)
        .unwrap_or_default();
    Ok(Some(SignIn {
        with,
        login,
        unknown,
    }))
}

/// Related logins as an app gives them, keeping what a newer app added to each one it had.
fn related_from(links: Vec<RelatedLogin>, before: &[Related]) -> Result<Vec<Related>, CoreError> {
    links
        .into_iter()
        .map(|link| {
            let login = item_id_from(&link.login)?;
            let unknown = before
                .iter()
                .find(|related| related.login == login)
                .map(|related| related.unknown.clone())
                .unwrap_or_default();
            Ok(Related {
                login,
                label: link.label,
                unknown,
            })
        })
        .collect()
}

fn item_id_from(text: &str) -> Result<ItemId, CoreError> {
    text.parse()
        .map_err(|_| invalid("the item id isn't a UUID"))
}

fn invalid(message: &str) -> CoreError {
    CoreError::InvalidInput {
        message: message.to_owned(),
    }
}

fn identity_from(whoami: keystead_client::Whoami) -> Identity {
    Identity {
        name: whoami.name,
        user_id: whoami.user_id.0,
        fingerprint: whoami.fingerprint,
        server: whoami.server,
        is_owner: whoami.is_owner,
        owner_fingerprint: whoami.owner_fingerprint,
        escrow: whoami.escrow,
        recovering: whoami.recovering,
        private_connection: whoami.private_connection,
    }
}

fn item_summary_from(row: keystead_client::ItemRow) -> ItemSummary {
    ItemSummary {
        id: row.id.to_string(),
        folder: row.folder,
        name: row.name,
        username: row.username,
        url: row.url,
        owner: row.owner,
        shared_with: row.shared_with,
        shared_with_groups: row.shared_with_groups,
        shared_with_me: row.shared_with_me,
        role: row.role.into(),
        has_one_time_code: row.has_one_time_code,
        fields: row.fields,
        description: row.description,
        password_label: row.password_label,
        tile_color: row.tile_color,
        tile_icon: row.tile_icon,
        tile_image_id: row.tile_image_id,
        sign_in: row.sign_in,
        sign_in_name: row.sign_in_name,
        sign_in_login: row
            .sign_in_login
            .map(|id| id.to_string())
            .unwrap_or_default(),
        archived_at: row.archived_at,
        archive_reason: row.archive_reason,
        archived_with: row.archived_with,
        related: row
            .related
            .into_iter()
            .map(|related| RelatedLogin {
                login: related.login.to_string(),
                label: related.label,
            })
            .collect(),
        shown_fields: row
            .shown_fields
            .into_iter()
            .map(|(name, value)| LoginField {
                name,
                value,
                hidden: false,
            })
            .collect(),
    }
}

fn to_change_from(row: keystead_client::ToChangeRow) -> ToChange {
    ToChange {
        item_id: row.item_id.to_string(),
        name: row.name,
        folder: row.folder,
        user_id: row.user_id.0,
        user_name: row.user_name,
        since: row.since,
    }
}

fn group_summary_from(group: keystead_client::GroupRow) -> GroupSummary {
    GroupSummary {
        id: group.id.to_string(),
        name: group.name,
        members: group
            .members
            .into_iter()
            .map(|member| GroupMember {
                user_id: member.user_id.0,
                name: member.name,
                is_manager: member.manager,
                is_me: member.me,
            })
            .collect(),
        is_member: group.member,
        can_manage: group.can_manage,
        can_add: group.can_add,
    }
}

fn kit_change_from(change: keystead_client::KitChangeState) -> KitChange {
    KitChange {
        here: change.here,
        device_id: change.device_id.to_string(),
        device_name: change.device_name,
        started_at: change.started_at,
        until: change.until,
        lapses_at: change.lapses_at,
        fingerprint: change.fingerprint,
        owner: change.owner,
    }
}

fn kit_change_ended_from(ended: &keystead_client::profile::KitChangeEnded) -> KitChangeEnded {
    use keystead_client::profile::KitChangeEnd as End;
    KitChangeEnded {
        device_name: ended.device_name.clone(),
        here: ended.here,
        owner: ended.owner,
        why: match ended.why {
            End::Cancelled => KitChangeEnd::Cancelled,
            End::DeviceGone => KitChangeEnd::DeviceGone,
            End::Lapsed => KitChangeEnd::Lapsed,
            End::NotStarted => KitChangeEnd::NotStarted,
        },
    }
}

fn owner_change_from(notice: &keystead_client::profile::OwnerChangeNotice) -> OwnerChangeNotice {
    OwnerChangeNotice {
        at: notice.at,
        fingerprint: notice.fingerprint.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_fields_go_back_in_their_order_and_keep_what_a_newer_app_added() {
        let field = |name: &str, value: &str, hidden| LoginField {
            name: name.into(),
            value: value.into(),
            hidden,
        };
        let mut before: Overview = serde_json::from_str(
            r#"{"name":"Bank","shown_fields":[{"name":"Region","at":0,"kind":"x"}]}"#,
        )
        .unwrap();
        let (hidden, shown) = custom_fields(
            vec![
                field("PIN", "1234", true),
                field("Region", "eu", false),
                field("Recovery code", "abcd", true),
            ],
            &before.shown_fields,
        );
        assert_eq!(shown[0].at, 1);
        assert_eq!(shown[0].unknown.0["kind"], "x");
        before.shown_fields = shown;
        let mut details = Details::default();
        details.fields = hidden;
        let back = login_fields(&before, &details);
        assert_eq!(
            back.iter()
                .map(|field| (field.name.as_str(), field.value.as_str(), field.hidden))
                .collect::<Vec<_>>(),
            [
                ("PIN", "1234", true),
                ("Region", "eu", false),
                ("Recovery code", "abcd", true)
            ]
        );
    }

    #[test]
    fn the_account_secret_comes_back_for_a_windows_password_only_with_the_same_signature() {
        let secret = vec![5u8; 32];
        let (signature, challenge, public_key) = (vec![1u8; 256], vec![2u8; 32], vec![3u8; 294]);
        let wrapped = wrap_for_windows_password(
            secret.clone(),
            signature.clone(),
            challenge.clone(),
            public_key.clone(),
        )
        .unwrap();
        assert!(wrapped.contains("\"scheme\":\"windows-password-hkdf-sha256-xchacha20poly1305\""));
        assert_eq!(
            unwrap_for_windows_password(
                wrapped.clone(),
                signature.clone(),
                challenge.clone(),
                public_key.clone()
            )
            .unwrap(),
            secret
        );
        match unwrap_for_windows_password(
            wrapped.clone(),
            vec![9u8; 256],
            challenge.clone(),
            public_key.clone(),
        ) {
            Err(CoreError::Failed { message }) => assert_eq!(
                message,
                "The Keystead password's key doesn't open this PC's account secret"
            ),
            other => panic!("expected a failure, got {:?}", other.map(|_| ())),
        }
        // Windows Hello's unwrapping doesn't take it.
        assert!(unwrap_for_windows_hello(wrapped, signature, challenge, public_key).is_err());
    }

    #[test]
    fn the_account_secret_comes_back_from_windows_hello_only_with_the_same_signature() {
        let secret = vec![5u8; 32];
        let (signature, challenge, public_key) = (vec![1u8; 256], vec![2u8; 32], vec![3u8; 270]);
        let wrapped = wrap_for_windows_hello(
            secret.clone(),
            signature.clone(),
            challenge.clone(),
            public_key.clone(),
        )
        .unwrap();
        assert!(wrapped.contains("\"scheme\":\"windows-hello-hkdf-sha256-xchacha20poly1305\""));
        assert_eq!(
            unwrap_for_windows_hello(
                wrapped.clone(),
                signature,
                challenge.clone(),
                public_key.clone()
            )
            .unwrap(),
            secret
        );
        match unwrap_for_windows_hello(wrapped, vec![9u8; 256], challenge, public_key) {
            Err(CoreError::Failed { message }) => assert_eq!(
                message,
                "Windows Hello's key doesn't open this PC's account secret"
            ),
            other => panic!("expected a failure, got {:?}", other.map(|_| ())),
        }
        assert!(matches!(
            unwrap_for_windows_hello("{}".into(), vec![1], vec![2; 32], vec![3]),
            Err(CoreError::InvalidInput { .. })
        ));
    }

    #[test]
    fn malformed_input_is_rejected_before_anything_runs() {
        assert!(matches!(
            account_secret_from(vec![1, 2, 3]),
            Err(CoreError::InvalidInput { .. })
        ));
        assert!(new_device_id().parse::<DeviceId>().is_ok());
        assert_eq!(generate_password(24, true, true).chars().count(), 24);
        let rules = password_rules();
        assert_eq!((rules.min_length, rules.max_length), (8, 256));
        assert_eq!(generate_password(1_000, true, true).chars().count(), 256);
        assert!(matches!(
            parse_invite("keystead join nowhere".into()),
            Err(CoreError::InvalidInput { .. })
        ));
        let invite =
            parse_invite("keystead join https://k.example tok --owner ab12".into()).unwrap();
        assert_eq!(
            invite.command,
            "keystead join https://k.example tok --owner ab12"
        );
    }
}
