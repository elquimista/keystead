//! Messages exchanged with the server over HTTPS as JSON, under `/v1`.
//!
//! The server and every client use these same types. Anything secret inside them is
//! already encrypted; the server never sees a plaintext name, password or key.

use serde::{Deserialize, Serialize};

use crate::directory::{DirectoryEntry, KeyChange, OwnerHandover, OwnerStep, SignedBefore};
use crate::encoding::{Bytes, Key32};
use crate::folders::FolderEntry;
use crate::groups::GroupEntry;
use crate::handover::{SealedHandover, SeenCopy};
use crate::ids::{DeviceId, FolderId, GroupId, ItemId, UserId};
use crate::items::{EncryptedItem, Sealed};
use crate::keys::{AccountPublicKeys, DevicePublicKey, WrappedKey};
use crate::shares::ItemEntry;

/// What someone may do with a folder or a login they can open. Roles are kept and enforced
/// by the server; what anyone can read comes from the keys they hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Open and copy.
    View,
    /// Also change and delete logins.
    Edit,
    /// Also share, change roles and remove people.
    Manage,
}

impl Role {
    /// What shares made before roles existed get: everyone could do everything then.
    pub fn before_roles() -> Self {
        Self::Manage
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::Edit => "edit",
            Self::Manage => "manage",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "view" => Some(Self::View),
            "edit" => Some(Self::Edit),
            "manage" => Some(Self::Manage),
            _ => None,
        }
    }
}

/// `GET /v1/health`: answered without signing in.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Health {
    pub status: String,
    pub version: String,
    /// The newest item format the server stores. Servers older than 0.2.0 don't say,
    /// and only store format 1.
    #[serde(default = "item_format_1")]
    pub item_format: u8,
    /// 1 if the server keeps folders' and groups' signed members (0.15.0 and later), 2 if
    /// it keeps folders' signed roles too (0.17.0 and later), 3 if it keeps the signed
    /// roles of logins shared directly too (0.32.0 and later); 0, or left out, if it only
    /// keeps its own lists.
    #[serde(default)]
    pub membership: u8,
    /// 2 if agreements to escrow sign a number that only goes up (0.18.0 and later); 0, or
    /// left out, before.
    #[serde(default)]
    pub escrow: u8,
    /// Whether the server keeps an invite's nonce and the proof of whoever joined with it,
    /// so the owner's app can approve them on its own (0.18.0 and later).
    #[serde(default)]
    pub invite_keys: bool,
    /// Whether the server keeps each person's personal settings for all their devices
    /// (`/v1/settings`, 0.24.0 and later).
    #[serde(default)]
    pub settings: bool,
    /// Whether the server keeps people's pictures (`/v1/avatars`, 0.28.0 and later).
    #[serde(default)]
    pub avatars: bool,
    /// Whether people can change their Recovery Kit, the owner too, and the server keeps
    /// the owner's hand-overs (`/v1/key-change`, `/v1/owner/keys`, 0.40.0 and later).
    #[serde(default)]
    pub key_changes: bool,
    /// Whether a device can rename the account's devices (`PUT /v1/devices/{id}/name`,
    /// 0.46.0 and later).
    #[serde(default)]
    pub device_names: bool,
    /// Whether the team takes devices that keep their keys protected by a password alone
    /// ([`KeyStorage::Password`]), as its owner decides; absent before 0.55.0, whose servers
    /// don't know them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub software_devices: Option<bool>,
}

fn item_format_1() -> u8 {
    1
}

/// `POST /v1/setup`: whoever runs a new server claims it with the code it printed.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetupRequest {
    pub setup_code: String,
    pub name: String,
    pub keys: AccountPublicKeys,
    pub device_id: DeviceId,
    pub device_key: DevicePublicKey,
    /// A name to tell the device apart, like "Ana's MacBook Pro". Optional.
    #[serde(default)]
    pub device_name: String,
    /// How the device keeps its keys, as its app says (0.55.0 and later).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_storage: Option<KeyStorage>,
    /// The owner's own directory entry signature (the entry gets user id 1).
    pub approval: Bytes,
}

/// Returned by setup and by accepting an invite.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Enrolled {
    pub user_id: UserId,
}

/// `POST /v1/sign-in/challenge`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChallengeRequest {
    pub device_id: DeviceId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Challenge {
    pub challenge: Bytes,
}

/// `POST /v1/sign-in`: the device signs `keys::sign_in_message(device_id, challenge)`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SignInRequest {
    pub device_id: DeviceId,
    pub challenge: Bytes,
    pub signature: Bytes,
}

/// `PUT /v1/devices/key` (0.22.0 and later): a new sign-in key for the device signed in,
/// with the account's signature over `keys::device_key_message(user, device, key)`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReplaceDeviceKeyRequest {
    pub device_key: DevicePublicKey,
    pub signature: Bytes,
}

/// A short-lived session, sent as `Authorization: Bearer <token>`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    pub token: String,
    pub user_id: UserId,
    pub expires_in_seconds: u64,
}

/// `POST /v1/invites` (owner only).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InviteRequest {
    pub name: String,
    /// The invite's random nonce (`invites::NONCE_LEN` bytes), from which, with the name,
    /// the owner's app made the key on the invite line (0.18.0 and later). The server
    /// keeps it, and lists it with whoever joins with the invite.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nonce: Option<Bytes>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Invite {
    /// Single-use secret for the invitee.
    pub token: String,
    /// When it stops working, in seconds since 1970 (0.16.0 and later: seven days after
    /// it's made; servers before that don't say, and their invites don't expire).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
}

/// `GET /v1/invites` (owner only, 0.16.0 and later): the invites nobody has used yet, that
/// still work, oldest first. `DELETE /v1/invites/{id}` takes one back.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Invites {
    pub invites: Vec<PendingInvite>,
}

/// An invite that hasn't been used: who it was made for, and until when it works. Its
/// token isn't kept anywhere, only a hash of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingInvite {
    pub id: i64,
    pub name: String,
    pub created_at: i64,
    pub expires_at: i64,
}

/// `POST /v1/invites/accept`: the invitee registers their keys and first device.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AcceptInviteRequest {
    pub token: String,
    pub keys: AccountPublicKeys,
    pub device_id: DeviceId,
    pub device_key: DevicePublicKey,
    #[serde(default)]
    pub device_name: String,
    /// How the device keeps its keys, as its app says (0.55.0 and later).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_storage: Option<KeyStorage>,
    /// With an invite whose line carries a key (0.18.0 and later): the key's proof of
    /// `keys`, 32 bytes, which the server lists with the new account until the owner
    /// approves it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof: Option<Bytes>,
}

/// `POST /v1/recover/challenge`: a new device asks to recover the account with these
/// public keys.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecoveryChallengeRequest {
    pub keys: AccountPublicKeys,
}

/// The answer to `RecoveryChallengeRequest`: a challenge to sign, and the owner's directory
/// entry, so the device can check the owner's fingerprint from the recovery kit before it
/// registers anything.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecoveryChallenge {
    pub challenge: Bytes,
    pub owner: DirectoryEntry,
}

/// `POST /v1/recover`: registers a new device for an existing account. The account's
/// signing key signs `recovery_message(challenge, device_id, device_key)`, which only
/// someone with the account secret (from a recovery kit) can do. Answered with `Enrolled`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecoverRequest {
    pub challenge: Bytes,
    pub device_id: DeviceId,
    pub device_key: DevicePublicKey,
    #[serde(default)]
    pub device_name: String,
    /// How the device keeps its keys, as its app says (0.55.0 and later).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_storage: Option<KeyStorage>,
    pub signature: Bytes,
    /// For a device added from another one: the token of the transfer it got the account
    /// secret through (0.38.0 and later). Without one whose secret was claimed, the
    /// device counts as added with the Recovery Kit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer: Option<String>,
}

/// How a device was added to its account, as the server recorded it (0.38.0 and later).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AddedWith {
    /// Claiming the server with its setup code: the owner's first device.
    Setup,
    /// Joining the team with an invite.
    Invite,
    /// The account secret alone, as a Recovery Kit gives it: no other device was asked.
    Kit,
    /// From another of the account's devices, with the code it showed.
    Device,
    /// Recovering with the owner's help.
    Help,
    /// A way a newer server knows.
    #[serde(other)]
    Other,
}

/// How a device keeps its sign-in key and account secret, as its app says when it's added
/// (0.55.0 and later). Nothing proves it: it tells a team's owner about devices whose apps
/// are honest, which is all a server could know.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyStorage {
    /// In the device's security chip: a Secure Enclave or a TPM.
    Hardware,
    /// In software, protected by a password alone (see `software_keys`): a PC without a TPM.
    Password,
    /// A way a newer app knows.
    #[serde(other)]
    Other,
}

/// `GET /v1/software-devices` (owner, 0.55.0 and later): whether the team takes devices
/// that keep their keys protected by a password alone, and who has one.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SoftwareDevices {
    pub allowed: bool,
    /// Everyone with such a device, in order, once each.
    pub people: Vec<UserId>,
}

/// `PUT /v1/software-devices` (owner, 0.55.0 and later): takes such devices from now on, or
/// no longer. Those added already stay.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct SoftwareDevicesRequest {
    pub allowed: bool,
}

/// One of the signed-in user's devices.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub device_id: DeviceId,
    /// Empty for devices registered before devices had names.
    pub name: String,
    /// Seconds since the Unix epoch; absent for devices registered before this was kept.
    pub added_at: Option<i64>,
    /// The device making this request.
    pub current: bool,
    /// How it was added; absent for devices added before servers kept it (0.38.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_with: Option<AddedWith>,
    /// How it keeps its keys, as its app said; absent for the CLI and for devices added
    /// before servers kept it (0.55.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_storage: Option<KeyStorage>,
}

/// `PUT /v1/devices/{id}/name` (0.46.0 and later): a new name for one of the signed-in
/// user's devices, this one or another. The server keeps it as [`clean_device_name`] makes
/// it, and refuses one that's then empty or longer than 100 characters.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeviceNameRequest {
    pub name: String,
}

/// A device's name as servers keep it (0.46.0 and later) and apps show it: without control
/// characters or the invisible ones that change how the text around them reads (direction
/// marks and overrides, zero-width spaces, a soft hyphen), so they can't make one device
/// look like another; each run of spaces, tabs or line breaks becomes one space, with none
/// at either end. Joiners stay, as emoji and some scripts need them. A name only tells
/// devices apart: nothing goes by it.
pub fn clean_device_name(name: &str) -> String {
    let kept: String = name
        .chars()
        .filter(|&c| c.is_whitespace() || !(c.is_control() || changes_text_unseen(c)))
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Characters that show nothing themselves but change how text reads: Unicode's direction
/// marks, embeddings, overrides and isolates, zero-width spaces and invisible operators,
/// the byte order mark and the soft hyphen.
fn changes_text_unseen(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// `PUT /v1/devices/watch` (0.39.0 and later): the signed-in device's check token, 32
/// random bytes. With it alone, the device can ask which of its account's devices were
/// added with the Recovery Kit (`GET /v1/devices/kit`) while it's locked, when it can't
/// sign in; it opens nothing else. The server keeps only its SHA-256.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WatchTokenRequest {
    pub token: Bytes,
}

/// `GET /v1/devices/kit`, with a device's check token in the `Keystead-Watch` header
/// (0.39.0 and later): the account's devices added with the Recovery Kit since that device
/// was added, as a sync's `kit_devices` lists them.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct KitDevices {
    pub devices: Vec<DeviceInfo>,
}

/// The header a device's check token goes in, never the address: `GET /v1/devices/kit`.
pub const WATCH_HEADER: &str = "Keystead-Watch";

/// The header every request from Keystead's apps and CLI carries (0.40.0 and later): their
/// version, like `0.40.0`. The server notes it for the device at sign-in, so the owner's
/// app can tell which devices can follow a change of the owner's keys.
pub const VERSION_HEADER: &str = "Keystead-Version";

/// `POST /v1/key-change` (0.40.0 and later): someone asks, from a device they have, for
/// new keys when they change their Recovery Kit. The owner approves them as after a
/// recovery (`POST /v1/users/{id}/recovery/approval`). Not for the owner, who uses
/// `POST /v1/owner/key-change`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KeyChangeRequest {
    pub change: KeyChange,
}

/// A change of this account's Recovery Kit waiting for the owner's approval, as the
/// account's devices see it on a sync's last page (0.40.0 and later).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyChangeWaiting {
    /// The device it was started on, which finishes it.
    pub device_id: DeviceId,
    pub device_name: String,
    /// Unix seconds.
    pub started_at: i64,
    /// When it lapses if the owner hasn't approved it, in Unix seconds.
    pub expires_at: i64,
    pub revision: u32,
    pub keys: AccountPublicKeys,
}

/// `POST /v1/owner/key-change` (0.40.0 and later): the owner starts changing their
/// Recovery Kit, handing their keys over to new ones. It takes effect after a wait
/// (`OwnerChangeWaiting::finishes_at`), when the device that started it finishes it. If
/// that device hasn't a week later (`OwnerChangeWaiting::lapses_at`), it lapses.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OwnerKeyChangeRequest {
    pub handover: OwnerHandover,
}

/// The owner's change of their Recovery Kit while it waits, as the owner's devices see it
/// on a sync's last page (0.40.0 and later). Any of them can cancel it
/// (`DELETE /v1/owner/key-change`); until it's done, only the device that started it makes
/// changes as the owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerChangeWaiting {
    pub device_id: DeviceId,
    pub device_name: String,
    /// Unix seconds.
    pub started_at: i64,
    /// From when the device that started it can finish it, in Unix seconds.
    pub finishes_at: i64,
    /// When it lapses if that device hasn't finished it, in Unix seconds, so an owner who
    /// lost it isn't locked out: the kit from before works again. `None` from servers
    /// before 0.56.0, where it waits until it's cancelled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lapses_at: Option<i64>,
    pub handover: OwnerHandover,
}

/// `POST /v1/owner/key-change/finish` (0.40.0 and later): after the wait, the device that
/// started the owner's change finishes it: the owner's entry for the new keys, signed by
/// them; the list of what the old keys had signed, signed by the new; and members'
/// personal keys in escrow, wrapped for the new keys.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FinishOwnerChangeRequest {
    pub approval: Bytes,
    pub signed_before: SignedBefore,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub escrows: Vec<EscrowedKey>,
}

/// `GET /v1/owner/key-change` (owner, 0.40.0 and later): the owner's change while it
/// waits, with what finishing it needs: digests of everything the server holds that the
/// owner's keys signed, and members' personal keys in escrow, wrapped for them.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct OwnerChangeState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<OwnerChangeWaiting>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signed: Vec<Bytes>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub escrows: Vec<EscrowedKey>,
}

/// Someone's personal key in escrow, wrapped for the owner.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EscrowedKey {
    pub user_id: UserId,
    pub wrapped_key: WrappedKey,
}

/// The answer to finishing the owner's change: the names of the invites nobody had used,
/// which stopped working with the old keys.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct OwnerChangeFinished {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revoked_invites: Vec<String>,
}

/// `GET /v1/owner/keys` (0.40.0 and later), without signing in: every change of the
/// owner's keys, oldest first, for apps to follow from the keys they pinned, or from a
/// fingerprint on a line or a Recovery Kit made before.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct OwnerChain {
    pub steps: Vec<OwnerStep>,
}

/// `GET /v1/devices`: the signed-in user's devices.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeviceList {
    pub devices: Vec<DeviceInfo>,
}

/// `POST /v1/users/{user_id}/approval` (owner only): the owner's signature over the
/// user's directory entry, given after comparing fingerprints.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub approval: Bytes,
}

/// `POST /v1/users/{user_id}/recovery` (owner): a one-time token for someone who lost
/// every device and their recovery kit, to send them like an invite.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecoveryStarted {
    pub token: String,
}

/// `GET /v1/users/{user_id}/recovery` (owner): a recovery waiting for approval.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecoveryInProgress {
    /// The new keys, once the person has used the token on their new device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<AccountPublicKeys>,
    /// Their personal key in escrow, wrapped for the owner, if they turned escrow on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escrow: Option<WrappedKey>,
    /// Digests of everything the server holds that they signed: every login version,
    /// including history and Recently Deleted, and every group change. The owner's app
    /// adds what it holds and signs the list when approving.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signed: Vec<Bytes>,
    /// They asked for these keys themselves, changing their Recovery Kit from a device
    /// they still have (0.40.0 and later), rather than recovering with a line.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kit_change: bool,
}

/// `POST /v1/recovery/claim`: the new device sends its new keys and its device key. It
/// signs in only once the owner approves them.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClaimRecoveryRequest {
    pub token: String,
    pub keys: AccountPublicKeys,
    pub device_id: DeviceId,
    pub device_key: DevicePublicKey,
    #[serde(default)]
    pub device_name: String,
    /// How the device keeps its keys, as its app says (0.55.0 and later).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_storage: Option<KeyStorage>,
}

/// Whose account a recovery token is for.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecoveryClaimed {
    pub user_id: UserId,
    pub name: String,
}

/// `POST /v1/recovery/state`: whether the owner has approved yet. A cancelled or expired
/// recovery answers 404.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecoveryTokenRequest {
    pub token: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecoveryState {
    pub approved: bool,
}

/// `POST /v1/users/{user_id}/recovery/approval` (owner): the owner's signature over the
/// person's entry with the new keys at the next revision, the owner's list of what their
/// old keys had signed, and their escrowed personal key wrapped again for the new keys, if
/// there was one.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApproveRecoveryRequest {
    pub revision: u32,
    pub approval: Bytes,
    pub signed_before: SignedBefore,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personal_key: Option<WrappedKey>,
}

/// `PUT /v1/escrow`: this account's personal key, wrapped for the owner, and its
/// agreement, signed with its keys (see `directory::escrow_consent`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EscrowRequest {
    pub wrapped_key: WrappedKey,
    pub consent: Bytes,
    /// The number the agreement signs (0.18.0 and later): past the last one this account
    /// used. 0, or left out, for an agreement that signs none, from apps before then.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub sequence: u64,
}

fn is_zero_u64(number: &u64) -> bool {
    *number == 0
}

/// `PUT /v1/folders/{folder_id}/members/{user_id}/key`: a folder member gives someone
/// who recovered a copy of the folder's current key for their new keys.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RestoreFolderKeyRequest {
    pub generation: u32,
    pub wrapped_key: WrappedKey,
}

/// `PUT /v1/groups/{group_id}/members/{user_id}/secret`: a group member gives someone who
/// recovered a copy of the group's current secret for their new keys.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RestoreGroupSecretRequest {
    pub generation: u32,
    pub wrapped_secret: WrappedKey,
}

/// `PUT /v1/folders/{folder_id}/escrow`: the folder's current key sealed with the caller's
/// personal key, for a folder nobody else can open, while the caller has escrow on.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FolderEscrowRequest {
    pub generation: u32,
    pub sealed: Sealed,
}

/// Copies someone who recovered is waiting for, that this user can give them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restore {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<FolderMember>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<GroupMember>,
    /// Logins shared with them directly, to save again with a copy for their new keys.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<ItemId>,
    /// After this user recovered: folders only they could open, with the copy of each
    /// one's key they put in escrow, to give themselves back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub escrowed: Vec<EscrowedFolder>,
}

impl Restore {
    pub fn is_empty(&self) -> bool {
        self.folders.is_empty()
            && self.groups.is_empty()
            && self.items.is_empty()
            && self.escrowed.is_empty()
    }
}

/// A folder's key at `generation`, sealed with its member's personal key for escrow.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EscrowedFolder {
    pub folder_id: FolderId,
    pub generation: u32,
    pub sealed: Sealed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderMember {
    pub folder_id: FolderId,
    pub user_id: UserId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupMember {
    pub group_id: GroupId,
    pub user_id: UserId,
}

/// `GET /v1/directory`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Directory {
    pub entries: Vec<DirectoryEntry>,
}

/// `POST /v1/folders`: creates a folder with the creator as its first member.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CreateFolderRequest {
    pub folder_id: FolderId,
    pub info: Sealed,
    /// The folder key, wrapped for the creator.
    pub wrapped_key: WrappedKey,
    /// The folder's first signed entry: the creator alone (0.15.0 and later).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<FolderEntry>,
}

/// `POST /v1/folders/{folder_id}/members` (managers).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AddMemberRequest {
    pub user_id: UserId,
    /// The folder key, wrapped for the new member.
    pub wrapped_key: WrappedKey,
    #[serde(default = "Role::before_roles")]
    pub role: Role,
    /// The generation of the folder key that was wrapped; it must still be the current one.
    #[serde(default)]
    pub generation: u32,
    /// The folder's next signed entry, with the new member in it: needed once the folder
    /// has entries (0.15.0 and later).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<FolderEntry>,
}

/// Someone who can open a folder or a login, and their role.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub user_id: UserId,
    pub role: Role,
}

/// A group that can open a folder or a login, and its role there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupShare {
    pub group_id: GroupId,
    pub role: Role,
}

/// `GET /v1/folders/{folder_id}/members` and `GET /v1/items/{item_id}/people`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Members {
    pub members: Vec<Member>,
    /// Groups it's shared with. Servers before 0.4.0 don't have groups.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<GroupShare>,
    /// A folder's signed entries, oldest first (0.15.0 and later); none for a folder nobody
    /// has signed for yet. For an item, those of its folder if the caller isn't in it
    /// (0.34.0 and later; none before), as in `Roles::folder_entries`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<FolderEntry>,
    /// An item's signed entries, oldest first (0.32.0 and later); none for a folder, or an
    /// item nobody has signed for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub item_entries: Vec<ItemEntry>,
}

/// `PUT /v1/folders/{folder_id}/entries` (managers): the first signed entry of a folder
/// from before 0.15.0, naming exactly who it's shared with now; or the first entry with
/// roles of a folder from before 0.17.0, changing nothing else.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FolderEntryRequest {
    pub entry: FolderEntry,
}

/// `PUT /v1/folders/{folder_id}/members/{user_id}` and
/// `PUT /v1/items/{item_id}/people/{user_id}` (managers): changes someone's role.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoleRequest {
    pub role: Role,
    /// For a folder: its next signed entry, with the new role (0.17.0 and later). Needed
    /// once the folder's roles are signed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<FolderEntry>,
    /// For a login: its next signed entry, with the new role (0.32.0 and later). Needed
    /// once the login has entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_entry: Option<ItemEntry>,
}

/// `PUT /v1/items/{item_id}/entries` (managers, 0.32.0 and later): the first signed entry
/// of a login shared directly before, naming whom it's shared with now; or the next entry,
/// changing nothing, signed by someone who manages it where it is now.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ItemEntryRequest {
    pub entry: ItemEntry,
}

/// `GET /v1/users/{user_id}/removal` (owner): the folders with signed roles that removing
/// this person from the team would leave without a manager (0.17.0 and later).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Removal {
    pub folders: Vec<ManagerlessFolder>,
    /// Digests of everything they signed that the server holds (0.32.0 and later), as for
    /// a recovery, for the owner's list of it (see `SignedBefore`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signed: Vec<Bytes>,
}

/// A folder about to lose its only manager, for the owner to sign someone else in.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ManagerlessFolder {
    pub folder_id: FolderId,
    /// Its signed entries, oldest first.
    pub entries: Vec<FolderEntry>,
    /// Whoever has been in it longest, whom the server suggests.
    pub promote: UserId,
}

/// `POST /v1/users/{user_id}/removal` (owner): removes someone from the team, like
/// `DELETE /v1/users/{user_id}`, with the next entry of each folder they alone managed:
/// its roles, signed by the owner, with a new manager (0.17.0 and later).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RemoveUserRequest {
    pub promotions: Vec<FolderEntry>,
    /// The owner's signature removing them (0.32.0 and later; see
    /// `directory::sign_removal`), with the owner's list of what they had signed by then.
    /// Both or neither. Older servers ignore them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removal: Option<Bytes>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed_before: Option<SignedBefore>,
}

/// `PUT /v1/users/{user_id}/removal` (owner, 0.32.0 and later): the owner's signature on
/// a removal made before removals were signed.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SignedRemoval {
    pub removal: Bytes,
    pub signed_before: SignedBefore,
}

/// One link of a folder's or group's key chain: the key of `generation - 1`, sealed with
/// the key of `generation`. Holding the newest key opens every older one, and so every
/// item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyLink {
    pub generation: u32,
    pub previous: Sealed,
}

/// A folder key wrapped for one member.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MemberKey {
    pub user_id: UserId,
    pub wrapped_key: WrappedKey,
}

/// A folder key wrapped for one generation of a group's key.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GroupFolderKey {
    pub group_id: GroupId,
    pub group_generation: u32,
    pub wrapped_key: WrappedKey,
}

/// `POST /v1/folders/{folder_id}/rekey` (managers): gives the folder a new key, after
/// someone lost access to it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RekeyRequest {
    /// The new key's generation: the current one plus one.
    pub generation: u32,
    /// The new key, wrapped for every current member and nobody else.
    pub wrapped_keys: Vec<MemberKey>,
    /// And for every group the folder is shared with, at the group's current key.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub group_keys: Vec<GroupFolderKey>,
    /// The previous key, sealed with the new one.
    pub previous: Sealed,
    /// The folder's info, sealed with the new key.
    pub info: Sealed,
    /// The folder's next signed entry, for the new key and exactly who gets it: needed
    /// once the folder has entries (0.15.0 and later).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<FolderEntry>,
}

/// `PUT /v1/items/{item_id}`: saves a new version. `base_version` is the version the
/// edit started from, or `None` for a new item. A stale base gets `409 Conflict` with
/// a [`Conflict`] body. Sharing an item directly is saving a version whose key copies
/// include the new person.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PutItemRequest {
    pub base_version: Option<u64>,
    pub item: EncryptedItem,
    /// Roles for the people this version gives a key copy to for the first time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<Member>,
    /// Roles for the groups this version gives a key copy to for the first time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub group_roles: Vec<GroupShare>,
    /// This version has a different password from the one before, so people who lost
    /// access earlier no longer know it: the server drops the item's [`Exposure`]s.
    /// Servers before 0.5.0 ignore it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub password_changed: bool,
    /// The item's next signed entry, when this version changes whom it's shared with
    /// directly (0.32.0 and later). Needed once the item has entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<ItemEntry>,
}

/// `POST /v1/items` (0.19.0 and later): several versions saved in one go, each as with
/// `PUT /v1/items/{item_id}`, all of them or none. Servers before 0.19.0 answer 404.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PutItemsRequest {
    pub items: Vec<PutItemRequest>,
}

/// The answer to `POST /v1/items`: what was saved, in the order asked.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedItems {
    pub items: Vec<EncryptedItem>,
}

/// `GET /v1/settings` (0.24.0 and later): the caller's personal settings, sealed with their
/// personal key. Version 0, with nothing sealed, until they first save some.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PersonalSettings {
    pub version: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sealed: Option<Sealed>,
}

/// `PUT /v1/settings`: the caller's settings as `version`, saved over `base_version`, the
/// one they last had. The server takes it only if that's still the latest and `version` is
/// one more, so one device's change never quietly undoes another's.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PutSettingsRequest {
    pub base_version: u64,
    pub version: u64,
    pub sealed: Sealed,
}

/// `GET /v1/avatars` (0.28.0 and later): everyone's picture, as each last set it. Check each
/// against its owner's directory entry before showing it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Avatars {
    pub avatars: Vec<crate::avatars::Avatar>,
}

/// `PUT /v1/avatar` (0.28.0 and later): the caller's picture as `avatar.version`, set over
/// `base_version`, the one they last had. As with settings, the server takes it only if
/// that's still the latest and the version is one more.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PutAvatarRequest {
    pub base_version: u64,
    pub avatar: crate::avatars::Avatar,
}

/// `GET /v1/password-ages` (0.13.0 and later): when the password of each live item the
/// caller can open was last set.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PasswordAges {
    pub items: Vec<PasswordAge>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PasswordAge {
    pub item_id: ItemId,
    /// Seconds since 1970 (UTC), as the server recorded it; unknown for items last saved
    /// before 0.7.0.
    pub since: Option<i64>,
}

/// Someone who could open an item lost access to it, so they may still know its password.
/// It stays until a version with a new password is saved, the item is deleted, someone
/// dismisses it, or they get access again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exposure {
    pub item_id: ItemId,
    pub user_id: UserId,
    /// When they last lost access, in seconds since 1970 (UTC).
    pub since: i64,
}

/// `GET /v1/exposures`: the exposures of every item the caller can change (edit or
/// manage). Servers before 0.5.0 answer 404.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Exposures {
    pub exposures: Vec<Exposure>,
}

/// `POST /v1/device-transfers` (any signed-in device): starts adding a device to the
/// caller's account. The token goes to the new device in a setup line; the transfer
/// expires after `expires_in_seconds`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeviceTransfer {
    pub id: String,
    pub token: String,
    pub expires_in_seconds: u64,
}

/// `POST /v1/device-transfers/join` (the new device, without a session): its name, and the
/// one-time key the account secret is to be sealed for. Once per transfer.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JoinDeviceTransferRequest {
    pub token: String,
    pub device_name: String,
    pub transfer_key: Key32,
}

/// `GET /v1/device-transfers/{id}` (the device that started it): whether the new device
/// has joined yet, and with what.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DeviceTransferState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer_key: Option<Key32>,
}

/// `PUT /v1/device-transfers/{id}/secret` (the device that started it): the account
/// secret, sealed for the new device's transfer key.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SendAccountSecretRequest {
    pub wrapped_secret: WrappedKey,
    /// What the sending device has seen, sealed for the new device too (0.32.0 and later;
    /// older servers drop it). See `keystead_core::handover`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handover: Option<SealedHandover>,
}

/// `GET /v1/devices/seen` (0.33.0 and later): the copies of what the caller's account's
/// devices have seen, as each kept it with `PUT /v1/devices/seen` (a [`SeenCopy`]), for a
/// device set up from the Recovery Kit to start from. Devices since removed keep theirs.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SeenCopies {
    pub copies: Vec<DeviceSeenCopy>,
}

/// One device's copy of what it has seen.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeviceSeenCopy {
    pub device_id: DeviceId,
    pub copy: SeenCopy,
}

/// `POST /v1/device-transfers/claim` (the new device, without a session).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClaimDeviceTransferRequest {
    pub token: String,
}

/// The answer to a claim: the sealed secret once it's there, after which the transfer is
/// gone; until then, nothing.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ClaimedAccountSecret {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrapped_secret: Option<WrappedKey>,
    /// What the other device had seen, as it sent it, with the secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handover: Option<SealedHandover>,
}

/// A deleted item that can still be brought back: its signed deletion marker, and the last
/// version before it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeletedItem {
    /// When it was deleted, in seconds since 1970 (UTC). Set by the server.
    pub deleted_at: i64,
    pub deleted: EncryptedItem,
    pub last: EncryptedItem,
}

/// `GET /v1/deleted`: the items deleted in the last 30 days that the caller can change
/// (edit or manage), newest first. Servers before 0.9.0 answer 404.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DeletedItems {
    pub items: Vec<DeletedItem>,
}

/// `POST /v1/deleted/purge` (0.23.0 and later): deleted items to forget at once, each as
/// with `DELETE /v1/deleted/{id}`, all of them or none. Servers before 0.23.0 answer 405
/// (404 before 0.9.0).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PurgeItemsRequest {
    pub item_ids: Vec<ItemId>,
}

/// One version of an item as the server keeps it, with when it was saved.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedVersion {
    /// Seconds since 1970 (UTC); absent for versions saved before 0.7.0. Set by the server,
    /// so not signed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_at: Option<i64>,
    pub item: EncryptedItem,
}

/// `GET /v1/items/{item_id}/history` (editors and managers of the item): its current
/// version and the earlier ones the server keeps, newest first. Servers before 0.7.0 keep
/// none and answer 404.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ItemHistory {
    pub versions: Vec<SavedVersion>,
}

/// `POST /v1/folders/{folder_id}/groups` (folder managers): shares a folder with a group.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AddFolderGroupRequest {
    pub group_id: GroupId,
    /// The folder's current key, wrapped for the group's current key.
    pub wrapped_key: WrappedKey,
    pub group_generation: u32,
    pub role: Role,
    /// The generation of the folder key that was wrapped.
    pub generation: u32,
    /// The folder's next signed entry, with the group in it: needed once the folder has
    /// entries (0.15.0 and later).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<FolderEntry>,
}

/// A group's secret wrapped for one of its members.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GroupMemberKey {
    pub user_id: UserId,
    pub wrapped_secret: WrappedKey,
}

/// `POST /v1/groups` (owner): makes a group, with the owner's signed first entry and its
/// secret wrapped for each first member, the owner among them.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CreateGroupRequest {
    pub entry: GroupEntry,
    pub members: Vec<GroupMemberKey>,
}

/// `GET /v1/groups`: every group on the team, so anyone can share with them.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Groups {
    pub groups: Vec<GroupInfo>,
    /// The signed entries of groups since deleted (0.15.0 and later): folder entries
    /// their members signed are still checked against them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub former: Vec<Vec<GroupEntry>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupInfo {
    /// Every revision of the group's entry, oldest first; apps check them all.
    pub entries: Vec<GroupEntry>,
    pub members: Vec<UserId>,
    /// Someone left, and the group is waiting for a manager's app to give it a new key.
    #[serde(default)]
    pub needs_rekey: bool,
}

/// `POST /v1/groups/{group_id}/members` (managers in the group): adds someone, with the
/// group's current secret wrapped for them.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AddGroupMemberRequest {
    pub user_id: UserId,
    pub generation: u32,
    pub wrapped_secret: WrappedKey,
    /// The group's next signed entry, with the new member in it: needed once the group's
    /// members are signed (0.15.0 and later).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<GroupEntry>,
}

/// `PUT /v1/groups/{group_id}` (owner and managers): the next revision of the group's
/// entry with the same key, to rename it or change its managers.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpdateGroupRequest {
    pub entry: GroupEntry,
}

/// `POST /v1/groups/{group_id}/rekey` (managers in the group): a new secret after someone
/// left: the next entry with its key, the secret wrapped for every current member, and
/// the previous secret sealed under the new one.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GroupRekeyRequest {
    pub entry: GroupEntry,
    pub members: Vec<GroupMemberKey>,
    pub previous: Sealed,
}

/// Which group key a folder key was wrapped for, when it reaches someone through a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViaGroup {
    pub group_id: GroupId,
    pub generation: u32,
}

/// The `409 Conflict` body: someone saved first, and this is their version.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Conflict {
    pub current: EncryptedItem,
}

/// `GET /v1/sync?cursor=N&limit=M`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SyncPage {
    pub entries: Vec<SyncEntry>,
    /// Where the next sync starts.
    pub cursor: i64,
    /// More entries are waiting; sync again right away.
    pub more: bool,
    /// This page is part of a folder too big for one, and the cursor hasn't moved: pass
    /// this back as `resume` for the next part (0.17.0 and later).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume: Option<String>,
    /// Folders this user manages that need a new key, because someone lost access.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rekey_needed: Vec<FolderId>,
    /// This user's roles, on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roles: Option<Roles>,
    /// A tag of the caller's roles, on the last page (0.19.0 and later). A client that
    /// sends it back as `roles_tag` gets `roles` left out while they're the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roles_tag: Option<String>,
    /// Groups this user manages that need a new key, because someone left. Folders shared
    /// with them wait for it, and aren't in `rekey_needed` until then.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub group_rekey_needed: Vec<GroupId>,
    /// Copies this user can give people who recovered with the owner's help (0.13.0 and
    /// later).
    #[serde(default, skip_serializing_if = "Restore::is_empty")]
    pub restore: Restore,
    /// After this user recovered with the owner's help: their earlier personal key,
    /// wrapped for their current keys, if it was in escrow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovered_key: Option<WrappedKey>,
    /// This user has escrow on, but no personal key for their current keys is in escrow
    /// (after a recovery).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub escrow_needed: bool,
    /// This user has escrow on, and these folders only they can open have no copy of
    /// their current key in escrow.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub escrow_folders: Vec<FolderId>,
    /// On the last page: the account's other devices added with its Recovery Kit, the
    /// account secret alone, since the calling device was added (0.38.0 and later). Whoever
    /// has the kit's words can add one; apps say so on the account's other devices.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kit_devices: Vec<DeviceInfo>,
    /// On the last page: a change of this account's Recovery Kit waiting for the owner's
    /// approval (0.40.0 and later), for every device of the account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_change: Option<KeyChangeWaiting>,
    /// On the last page, for the owner's devices: the owner's change of their Recovery Kit
    /// while it waits (0.40.0 and later).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_change: Option<OwnerChangeWaiting>,
}

/// `GET /v1/sync/wait?cursor=N&view=V&seconds=S` (0.31.0 and later): answered as soon as a
/// sync would bring the caller something new, or after `seconds` if nothing does.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WaitAnswer {
    /// Something the caller sees changed: sync, then wait again with this answer's `view`.
    pub changed: bool,
    /// A tag of everything a sync fetches for the caller besides their change feed, as of
    /// this answer.
    pub view: String,
}

/// A user's role in each folder they're in and on each login shared with them directly,
/// the highest of the ways they reach it: themselves or through a group.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Roles {
    pub folders: Vec<FolderRole>,
    pub items: Vec<ItemRole>,
    /// The signed entries of every login this user sees that has them, each login's
    /// oldest first (0.32.0 and later).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub item_entries: Vec<ItemEntry>,
    /// The signed entries of each folder this user isn't in but has logins of, shared with
    /// them directly, each folder's oldest first (0.34.0 and later): who may change those
    /// logins there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folder_entries: Vec<FolderEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderRole {
    pub folder_id: FolderId,
    pub role: Role,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemRole {
    pub item_id: ItemId,
    pub role: Role,
}

/// One entry of the feed, in change-number order.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SyncEntry {
    /// The latest version of an item in one of the user's folders, or one they own or
    /// that was shared with them directly.
    Item { seq: i64, item: EncryptedItem },
    /// The user joined a folder, themselves or through a group. Carries the folder key
    /// wrapped for them or the group (its current generation, and the chain to older
    /// ones), the folder's info, and its items up to the page's cursor.
    Joined {
        seq: i64,
        folder_id: FolderId,
        info: Sealed,
        wrapped_key: WrappedKey,
        #[serde(default)]
        generation: u32,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        chain: Vec<KeyLink>,
        /// Set when `wrapped_key` is wrapped for a group's key, not the user's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        via_group: Option<ViaGroup>,
        items: Vec<EncryptedItem>,
        /// The folder's signed entries, oldest first (0.15.0 and later).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        entries: Vec<FolderEntry>,
    },
    /// The user lost access to a folder; drop its local copy.
    Left { seq: i64, folder_id: FolderId },
    /// A folder the user is in got a new key: the new one wrapped for them, the whole
    /// chain to older ones, and the info sealed with the new key.
    Rekeyed {
        seq: i64,
        folder_id: FolderId,
        info: Sealed,
        wrapped_key: WrappedKey,
        generation: u32,
        chain: Vec<KeyLink>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        via_group: Option<ViaGroup>,
        /// The folder's signed entries, oldest first (0.15.0 and later).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        entries: Vec<FolderEntry>,
    },
    /// The user lost direct access to a login; drop it unless a folder still gives it. With
    /// `moved`, it went to a folder they can't open (or out of folders), so drop it even
    /// if the copy they have says it's in one of theirs.
    LeftItem {
        seq: i64,
        item_id: ItemId,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        moved: bool,
    },
    /// The user joined a group, or one they're in changed: its entries, its current
    /// secret wrapped for them, and the chain to older secrets. Comes before anything
    /// that needs the group's key.
    Group {
        seq: i64,
        group_id: GroupId,
        entries: Vec<GroupEntry>,
        generation: u32,
        wrapped_secret: WrappedKey,
        chain: Vec<KeyLink>,
    },
    /// The user left a group; forget its keys.
    LeftGroup { seq: i64, group_id: GroupId },
}

impl SyncEntry {
    pub fn seq(&self) -> i64 {
        match self {
            Self::Item { seq, .. }
            | Self::Joined { seq, .. }
            | Self::Left { seq, .. }
            | Self::Rekeyed { seq, .. }
            | Self::LeftItem { seq, .. }
            | Self::Group { seq, .. }
            | Self::LeftGroup { seq, .. } => *seq,
        }
    }
}

/// The body of every error response.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ErrorBody {
    pub error: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_names_lose_what_could_disguise_them() {
        // An override that would show "Ana's Mac" backwards-and-forwards, a zero-width
        // space, a line break and runs of spaces.
        assert_eq!(
            clean_device_name("  Ana\u{2019}s \u{202E}caM\u{202C}\u{200B}\n\t Mini  "),
            "Ana\u{2019}s caM Mini"
        );
        assert_eq!(
            clean_device_name("Bob\u{0007}\u{FEFF}\u{2066}PC\u{2069}"),
            "BobPC"
        );
        // Joiners stay: emoji and some scripts need them.
        assert_eq!(
            clean_device_name("👩\u{200D}💻 Laptop"),
            "👩\u{200D}💻 Laptop"
        );
        assert_eq!(clean_device_name("\u{200F}\u{200E} \n"), "");
    }

    #[test]
    fn sync_entries_are_tagged_by_type() {
        let entry = SyncEntry::Left {
            seq: 7,
            folder_id: FolderId::random(),
        };
        let json = serde_json::to_value(&entry).unwrap();
        assert_eq!(json["type"], "left");
        assert_eq!(json["seq"], 7);
        let decoded: SyncEntry = serde_json::from_value(json).unwrap();
        assert_eq!(decoded.seq(), 7);
    }
}
