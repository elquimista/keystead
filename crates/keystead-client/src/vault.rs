//! An unlocked vault: the profile plus the account keys, able to sign in and act.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use keystead_core::api::Avatars;
use keystead_core::api::{
    AcceptInviteRequest, AddFolderGroupRequest, AddGroupMemberRequest, AddMemberRequest, AddedWith,
    ApprovalRequest, ClaimDeviceTransferRequest, ClaimedAccountSecret, Conflict,
    CreateFolderRequest, CreateGroupRequest, DeletedItems, DeviceInfo, DeviceList,
    DeviceNameRequest, DeviceTransfer, DeviceTransferState, Directory, Enrolled, Exposure,
    Exposures, GroupFolderKey, GroupInfo, GroupMemberKey, GroupRekeyRequest, GroupShare, Groups,
    Health, Invite, InviteRequest, Invites, ItemEntryRequest, ItemHistory,
    JoinDeviceTransferRequest, KeyLink, KeyStorage, KitDevices, Member, MemberKey, Members,
    OwnerChain, PendingInvite, PersonalSettings, PurgeItemsRequest, PutItemRequest,
    PutItemsRequest, RecoverRequest, RecoveryChallenge, RecoveryChallengeRequest, RekeyRequest,
    Removal, RemoveUserRequest, ReplaceDeviceKeyRequest, Role, RoleRequest, SavedItems, SeenCopies,
    SendAccountSecretRequest, SetupRequest, SignedRemoval, SoftwareDevices, SoftwareDevicesRequest,
    SyncEntry, SyncPage, UpdateGroupRequest, WATCH_HEADER, WaitAnswer, WatchTokenRequest,
    clean_device_name,
};
use keystead_core::avatars::Avatar;
use keystead_core::directory::{
    DirectoryEntry, EarlierOwnerKeys, OwnerAnchor, OwnerKeys, SignedBefore, follow_owner,
    sign_removal,
};
use keystead_core::encoding::{Bytes, Key32};
use keystead_core::folders::FolderEntry;
use keystead_core::groups::{GroupEntry, GroupKeyring};
use keystead_core::handover::Handover;
use keystead_core::ids::{DeviceId, FolderId, GroupId, ItemId, UserId};
use keystead_core::invites::InviteKey;
use keystead_core::items::{
    Details, EncryptedItem, FolderInfo, GroupKeyCopy, ITEM_FORMAT, ItemKeys, ItemVersion, Overview,
    PersonKey, SIGN_IN_ACCOUNTS, SignIn,
};
use keystead_core::keys::{
    AccountKeys, AccountPublicKeys, AccountSecret, FolderKey, GroupKeys, GroupSecret, ItemKey,
    PersonalKey, TransferKey, device_key_message, normalize_fingerprint, recovery_message,
    transfer_code,
};
use keystead_core::otp::{self, OneTimeCode};
use keystead_core::shares::ItemEntry;
use rand::Rng;
use rand::rngs::OsRng;
use sha2::{Digest, Sha256};
use zeroize::Zeroize;

use crate::DeviceSigner;
use crate::export::{KdbxWriter, MIN_EXPORT_PASSPHRASE, PreparedKdbx};
use crate::http::{Client, Failure, Fresh, check_server_address, private_connection};
use crate::import::ImportedLogin;
use crate::profile::{FolderRecord, GroupRecord, OWNER, Profile, group_revision};

mod archive;
mod avatars;
mod health;
mod kit_change;
mod membership;
mod recovery;
mod settings;
mod share_many;
mod tiles;

pub use archive::{ArchivedMany, LoginPlace, archived_folders, in_folder};
pub use share_many::{ShareWith, SharedMany};

pub use health::{
    HealthCheck, HealthRow, OLD_AFTER_SECONDS, PasswordHealth, device_password_problem,
};
pub use kit_change::{KitChangeStarted, KitChangeState};
use recovery::RecoveryDuties;
pub use recovery::{
    ApprovedRecovery, RecoveryClaim, RecoveryLine, RecoveryProgress, RecoveryRequest,
    claim_recovery, finish_recovery, recovery_approved, recovery_progress,
};
pub use settings::SettingsSaved;
pub use tiles::{WebsiteIconJob, tile_image_id};

/// What an older server answers for something it doesn't have yet: 404 on the whole route.
const NEEDS_0_2: &str = "the server is older than Keystead 0.2.0 and can't do this yet; \
                         update it to 0.2.0 or later";
/// Groups came with 0.4.0; an older server doesn't have them.
const NEEDS_0_4: &str = "the server is older than Keystead 0.4.0 and doesn't have groups; \
                         update it to 0.4.0 or later";
/// One-time codes came with 0.6.0 (item format 4); an older server can't store them.
const NEEDS_0_6: &str = "the server is older than Keystead 0.6.0 and can't store one-time \
                         codes; update it to 0.6.0 or later";
/// Renaming devices came with 0.46.0.
const NEEDS_0_46_DEVICE_NAMES: &str = "the server is older than Keystead 0.46.0 and can't \
                                       rename devices; update it to 0.46.0 or later";
/// Replacing a device's sign-in key came with 0.22.0.
const NEEDS_0_22_DEVICE_KEY: &str = "the server is older than Keystead 0.22.0 and can't give \
                                     this device a new sign-in key; update it to 0.22.0 or later";
/// Custom fields and descriptions came with 0.21.0 (item format 5); an older server can't
/// store them.
const NEEDS_0_21: &str = "the server is older than Keystead 0.21.0 and can't store custom \
                          fields or descriptions; update it to 0.21.0 or later";
/// Website icons saved in logins came with item format 8, in 0.27.0.
const NEEDS_0_27: &str = "the server is older than Keystead 0.27.0 and can't store a website's \
                          icon; update it to 0.27.0 or later";
/// Saying how a login signs in came with 0.29.0, as item format 8, which servers store
/// from 0.27.0.
const NEEDS_0_27_SIGN_IN: &str = "the server is older than Keystead 0.27.0 and can't store \
                                  how a login signs in; update it to 0.27.0 or later";
/// Archiving logins came with 0.30.0, as item format 8, which servers store from 0.27.0.
const NEEDS_0_27_ARCHIVE: &str = "the server is older than Keystead 0.27.0 and can't store \
                                  archived logins; update it to 0.27.0 or later";
/// Related logins came with 0.30.0, as item format 8, which servers store from 0.27.0.
const NEEDS_0_27_RELATED: &str = "the server is older than Keystead 0.27.0 and can't store \
                                  related logins; update it to 0.27.0 or later";
/// Custom fields shown rather than hidden came with 0.45.0, as item format 8, which servers
/// store from 0.27.0.
const NEEDS_0_27_SHOWN_FIELDS: &str = "the server is older than Keystead 0.27.0 and can't \
                                       store custom fields that aren't hidden; update it to \
                                       0.27.0 or later";
/// The longest the name of another account a login signs in with may be: a few words.
pub const MAX_ACCOUNT_NAME: usize = 40;
/// Tiles with a colour or icon came with item format 7, in 0.26.0.
const NEEDS_0_26: &str = "the server is older than Keystead 0.26.0 and can't store a login's \
                          colour or icon; update it to 0.26.0 or later";
/// The longest a tile's colour or icon may be, as names and an emoji go.
const MAX_TILE_VALUE: usize = 64;
/// The longest a password's name may be: a few words.
pub const MAX_PASSWORD_LABEL: usize = 40;
/// Naming a login's password came with item format 6, in 0.25.0.
const NEEDS_0_25: &str = "the server is older than Keystead 0.25.0 and can't store a name \
                          for a password; update it to 0.25.0 or later";
/// Recently deleted came with 0.9.0; an older server forgets a deleted login at once.
const NEEDS_0_9: &str = "the server is older than Keystead 0.9.0 and keeps nothing of deleted \
                         logins; update it to 0.9.0 or later";
/// History came with 0.7.0; an older server keeps only each login's latest version.
const NEEDS_0_7: &str = "the server is older than Keystead 0.7.0 and keeps no history; update \
                         it to 0.7.0 or later";
/// Adding a device from another came with 0.8.0.
const NEEDS_0_8: &str = "the server is older than Keystead 0.8.0 and can't add a device from \
                         another; update it, or use your Recovery Kit on the new device";
/// Devices that keep their keys protected by a password alone came with 0.55.0; an older
/// server would add one without the owner's say, or anyone knowing.
const NEEDS_0_55: &str = "the server is older than Keystead 0.55.0 and doesn't know computers \
                          without a security chip (TPM); update it to 0.55.0 or later";
const NOT_TAKEN: &str = "this team doesn't take computers without a security chip (TPM). Its \
                         owner can allow them";
/// Moving logins came with 0.12.0; an older server refuses any change of folder or owner.
const NEEDS_0_12: &str = "the server is older than Keystead 0.12.0 and can't move logins; \
                          update it to 0.12.0 or later";
/// Revoking invites came with 0.16.0.
const NEEDS_0_16: &str = "the server is older than Keystead 0.16.0 and can't revoke invites; \
                          update it to 0.16.0 or later";
/// Deleting folders came with 0.13.0.
const NEEDS_0_13: &str = "the server is older than Keystead 0.13.0 and can't delete folders; \
                          update it to 0.13.0 or later";
/// What a server answers for sign-out if it's from before sign-out existed.
const NO_SIGN_OUT: &str = "the server is too old to forget a device that signs out; update it";
const PAGE_SIZE: i64 = 500;
/// The most logins an import saves in one request, and about the most bytes.
const BATCH_LOGINS: usize = 200;
const BATCH_BYTES: usize = 1_000_000;
/// Logins deleted at a time, with a folder or several selected, so the progress of a big
/// delete moves.
const DELETE_STEP_LOGINS: usize = 50;
/// Deleted logins forgotten in one request when deleting them for good, so a progress bar
/// moves and Stop is heard between requests. The server takes up to 500.
const PURGE_STEP_LOGINS: usize = 100;
/// How long what the server says it can do is taken as still true.
const HEALTH_KEPT: Duration = Duration::from_secs(5 * 60);
/// How long a transport failure on `/v1/health` is remembered so repeated UI capability
/// queries don't block sequentially on TCP connect timeouts while offline.
const HEALTH_OFFLINE_COOLDOWN: Duration = Duration::from_secs(15);
/// Maximum number of inspected login histories kept cached in memory while unlocked.
const MAX_HISTORY_CACHED: usize = 16;
/// Sign in again this long before the server's session would expire.
const SESSION_MARGIN: Duration = Duration::from_secs(60);
/// How long a wait for changes asks the server to hold on (`ChangeWait`): under the 60
/// seconds proxies such as nginx give a server to answer. The server takes up to 55.
pub const WAIT_SECONDS: u64 = 50;
/// How much longer than that the wait gives the server's answer to arrive.
const WAIT_MARGIN: Duration = Duration::from_secs(30);

/// When to renew a session, and when it can't be used any more.
#[derive(Clone, Copy, Debug)]
struct SessionTimes {
    renew_after: Instant,
    valid_until: Instant,
}

#[derive(Debug, PartialEq, Eq)]
enum SessionStep {
    Use,
    Renew,
    SignIn,
}

impl SessionTimes {
    /// For a session the server gave for `seconds`, asked for at `asked`.
    fn new(asked: Instant, seconds: u64) -> Self {
        let lifetime = Duration::from_secs(seconds);
        Self {
            renew_after: asked + lifetime / 2,
            valid_until: asked + lifetime.saturating_sub(SESSION_MARGIN),
        }
    }

    /// The server won't renew this session any more (it renews for a while after signing
    /// in with the key, then wants the key again): use it until it ends, then sign in.
    fn stop_renewing(&mut self) {
        self.renew_after = self.valid_until;
    }

    fn step(&self, now: Instant) -> SessionStep {
        if now >= self.valid_until {
            SessionStep::SignIn
        } else if now >= self.renew_after {
            SessionStep::Renew
        } else {
            SessionStep::Use
        }
    }
}

/// The connection to the server: the session, and what signing in again takes. A sync
/// fetches with a copy of it while the vault is free (`Vault::begin_sync`).
#[derive(Clone)]
struct Connection {
    device_id: DeviceId,
    signer: Arc<dyn DeviceSigner>,
    client: Client,
    session: Option<SessionTimes>,
    /// Whether the server renews sessions; servers from before that answer 404.
    server_renews: bool,
    /// Goes up with every sign-in, renewal and sign-out, so a sync that fetched with a
    /// copy knows whether this one moved on meanwhile.
    generation: u64,
}

impl Connection {
    fn new(server: &str, device_id: DeviceId, signer: Arc<dyn DeviceSigner>) -> Self {
        Self {
            device_id,
            signer,
            client: Client::new(server),
            session: None,
            server_renews: true,
            generation: 0,
        }
    }

    /// Runs a request, signing in first when there's no valid session and once more if
    /// the server has forgotten it (for example after a restart). A session half over is
    /// renewed first, so the device key, which may need Touch ID, is used as little as
    /// possible. The outer error is a sign-in failure; the inner one is the request's own.
    fn call<T>(
        &mut self,
        request: impl Fn(&Client) -> Result<T, Failure>,
    ) -> Result<Result<T, Failure>> {
        let result = request(&self.ready()?);
        if let Err(Failure::Status { code: 401, .. }) = result {
            self.sign_in()?;
            return Ok(request(&self.client));
        }
        Ok(result)
    }

    /// The client to send requests with: signed in, and a session half over renewed, as
    /// `call` does before each request; for requests sent at once from several threads (see
    /// `SyncFetch`), which then sign in again themselves if the server forgot the session.
    fn ready(&mut self) -> Result<Client> {
        let step = match self.session {
            Some(session) => session.step(Instant::now()),
            None => SessionStep::SignIn,
        };
        match step {
            SessionStep::Use => {}
            SessionStep::Renew => self.renew(),
            SessionStep::SignIn => self.sign_in()?,
        }
        Ok(self.client.clone())
    }

    fn sign_in(&mut self) -> Result<()> {
        let asked = Instant::now();
        let session = self.client.sign_in(self.device_id, self.signer.as_ref())?;
        self.session = Some(SessionTimes::new(asked, session.expires_in_seconds));
        self.generation += 1;
        Ok(())
    }

    /// Swaps a session half over for a fresh one, without the device key. If that fails,
    /// the session still works until it ends, and the next request tries again. A server
    /// too old to renew (404) isn't asked again, and its sessions are signed in afresh; a
    /// session the server won't renew any more (403, some hours after signing in) is used
    /// until it ends, then the device signs in with its key.
    fn renew(&mut self) {
        if !self.server_renews || self.session.is_none() {
            return;
        }
        let asked = Instant::now();
        match self.client.renew() {
            Ok(session) => {
                self.session = Some(SessionTimes::new(asked, session.expires_in_seconds));
            }
            Err(Failure::Status { code: 404, .. }) => self.server_renews = false,
            Err(Failure::Status { code: 403, .. }) => {
                if let Some(session) = &mut self.session {
                    session.stop_renewing();
                }
            }
            Err(_) => return,
        }
        self.generation += 1;
    }

    /// Forgets the session, after signing out, keeping the underlying HTTP agent.
    fn forget(&mut self) {
        self.client.clear_token();
        self.session = None;
        self.generation += 1;
    }
}

#[derive(Debug)]
pub struct Whoami {
    pub name: String,
    pub user_id: UserId,
    pub fingerprint: String,
    pub server: String,
    pub is_owner: bool,
    /// The owner's fingerprint, as this device pinned it. A recovery kit carries it.
    pub owner_fingerprint: String,
    /// The owner keeps this account's personal key in escrow, to recover its own logins.
    pub escrow: bool,
    /// The owner has started a recovery for this account. If it wasn't asked for, cancel it.
    pub recovering: bool,
    /// False for a server at an http:// address on another machine, which devices added
    /// before 0.18.0 could use: anyone on the network could read and change what goes to
    /// it. Give the server an https:// address.
    pub private_connection: bool,
}

/// An invite: everything a new user needs to join, including the owner's fingerprint so
/// they can check they reached the right server.
#[derive(Debug, PartialEq, Eq)]
pub struct InviteInfo {
    pub server: String,
    pub token: String,
    pub owner_fingerprint: String,
    /// The invite's key, which never reaches the server: joining proves with it that the
    /// keys the new account registers are its own, and the owner's app then approves it on
    /// its own (0.18.0 and later; see `keystead_core::invites`). None on a server older
    /// than 0.18.0, whose owner compares fingerprints instead.
    pub key: Option<String>,
    /// When it stops working, in seconds since 1970, for one just made on a server that
    /// says (0.16.0 and later); a line someone pasted doesn't carry it.
    pub expires_at: Option<i64>,
}

impl InviteInfo {
    /// The invite as one line to send:
    /// `keystead join <server> <token> --owner <fingerprint> --key <key>`, without the key
    /// on a server older than 0.18.0. The CLI runs it as a command; the apps accept it
    /// pasted whole. Apps before 0.18.0 can't read a line with a key.
    pub fn command(&self) -> String {
        let mut line = format!(
            "keystead join {} {} --owner {}",
            self.server, self.token, self.owner_fingerprint
        );
        if let Some(key) = &self.key {
            line.push_str(" --key ");
            line.push_str(key);
        }
        line
    }

    /// Reads an invite line back, with or without the leading `keystead join`, and
    /// with the parts on separate lines if a mail client wrapped it.
    pub fn parse(text: &str) -> Result<Self> {
        let mut words: Vec<&str> = text.split_whitespace().collect();
        if words.first() == Some(&"keystead") {
            words.remove(0);
        }
        if words.first() == Some(&"join") {
            words.remove(0);
        }
        let owner = words
            .iter()
            .position(|&word| word == "--owner")
            .filter(|&index| index + 1 < words.len())
            .context("an invite ends with --owner and the owner's fingerprint")?;
        let owner_fingerprint = words[owner + 1].to_owned();
        words.drain(owner..=owner + 1);
        let key = match words.iter().position(|&word| word == "--key") {
            Some(index) => {
                // Checked here, so a line cut short fails before anything reaches the
                // server.
                let key = words
                    .get(index + 1)
                    .filter(|key| InviteKey::decode(key).is_ok())
                    .context(BROKEN_INVITE_KEY)?
                    .to_string();
                words.drain(index..=index + 1);
                Some(key)
            }
            None => None,
        };
        match words.as_slice() {
            [server, token] if server.starts_with("http://") || server.starts_with("https://") => {
                Ok(Self {
                    server: (*server).to_owned(),
                    token: (*token).to_owned(),
                    owner_fingerprint,
                    key,
                    expires_at: None,
                })
            }
            _ => bail!("an invite has a server address starting with http and a token"),
        }
    }
}

/// The most a handover may be as JSON before its logins are left out (see `Vault::handover`).
const HANDOVER_MOST: usize = 1_400_000;

/// How often a device keeps a copy of what it has seen on the server, at most.
const SEEN_COPY_EVERY: Duration = Duration::from_secs(60 * 60);

/// How long after a sync an action that syncs first takes it as its own (see
/// `Vault::sync_first`): long enough for an app to sync with the vault free and then run
/// the action, short enough that the action works from what the server has now.
const SYNCED_JUST_NOW: Duration = Duration::from_secs(2);

const BROKEN_INVITE_KEY: &str =
    "the invite's key, after --key, is cut short or mistyped. Copy the whole invite line again";

/// What a new device needs to join its account from a device the account already has:
/// `keystead add-device <server> <token> --owner <fingerprint>`, as one line to copy over.
/// It holds nothing secret: the code check and the owner's fingerprint protect the rest.
#[derive(Clone, Debug)]
pub struct DeviceSetupLine {
    pub server: String,
    pub token: String,
    pub owner_fingerprint: String,
}

impl DeviceSetupLine {
    pub fn command(&self) -> String {
        format!(
            "keystead add-device {} {} --owner {}",
            self.server, self.token, self.owner_fingerprint
        )
    }

    /// Reads a setup line back, with or without the leading `keystead add-device`.
    pub fn parse(text: &str) -> Result<Self> {
        let mut words: Vec<&str> = text.split_whitespace().collect();
        if words.first() == Some(&"keystead") {
            words.remove(0);
        }
        if words.first() == Some(&"add-device") {
            words.remove(0);
        }
        let owner = words
            .iter()
            .position(|&word| word == "--owner")
            .filter(|&index| index + 1 < words.len())
            .context("a setup line ends with --owner and the owner's fingerprint")?;
        let owner_fingerprint = words[owner + 1].to_owned();
        words.drain(owner..=owner + 1);
        match words.as_slice() {
            [server, token] if server.starts_with("http://") || server.starts_with("https://") => {
                Ok(Self {
                    server: (*server).to_owned(),
                    token: (*token).to_owned(),
                    owner_fingerprint,
                })
            }
            _ => bail!("a setup line has a server address starting with http and a token"),
        }
    }
}

/// A new device waiting to join its account: it has sent its one-time key, shows a code
/// for the person to type on their other device, and asks for the account secret until
/// it arrives. Then [`finish`](Self::finish) registers it.
pub struct JoiningDevice {
    line: DeviceSetupLine,
    client: Client,
    key: TransferKey,
    code: String,
    /// What the other device had seen, once it came with the secret.
    handover: Mutex<Option<Handover>>,
}

impl JoiningDevice {
    pub fn start(line: DeviceSetupLine, device_name: &str) -> Result<Self> {
        check_server_address(&line.server)?;
        let client = Client::new(&line.server);
        let key = TransferKey::generate();
        let request = JoinDeviceTransferRequest {
            token: line.token.clone(),
            device_name: device_name.to_owned(),
            transfer_key: key.public(),
        };
        match client.post::<_, ()>("/v1/device-transfers/join", &request) {
            Ok(()) => {}
            Err(Failure::Status { code: 404, .. }) => bail!(
                "this setup line has expired or was already used (or the server is older than \
                 0.8.0); start again on your other device"
            ),
            Err(error) => return Err(error.into()),
        }
        let code = transfer_code(&line.token, &key.public());
        Ok(Self {
            line,
            client,
            key,
            code,
            handover: Mutex::new(None),
        })
    }

    /// The code to type on the other device.
    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn line(&self) -> &DeviceSetupLine {
        &self.line
    }

    /// Asks once whether the other device has sent the account secret yet. What it had
    /// seen comes with it, from 0.32.0, and must be signed by the account.
    pub fn poll(&self) -> Result<Option<AccountSecret>> {
        let request = ClaimDeviceTransferRequest {
            token: self.line.token.clone(),
        };
        let claimed: ClaimedAccountSecret =
            match self.client.post("/v1/device-transfers/claim", &request) {
                Ok(claimed) => claimed,
                Err(Failure::Status { code: 404, .. }) => bail!(
                    "adding this device expired, or was stopped on your other device; start again"
                ),
                Err(error) => return Err(error.into()),
            };
        let Some(wrapped) = claimed.wrapped_secret else {
            return Ok(None);
        };
        let secret = self
            .key
            .open_account_secret(&wrapped, &self.line.token)
            .context("what arrived wasn't sealed for this device; start again")?;
        if let Some(sealed) = claimed.handover {
            let account = AccountKeys::derive(&secret).public();
            let handover = sealed.open(&self.key, &self.line.token, &account).context(
                "what came with the account secret isn't from your other device. Don't \
                     trust this server",
            )?;
            *self
                .handover
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(handover);
        }
        Ok(Some(secret))
    }

    /// Registers this device once [`poll`](Self::poll) has the account secret, as
    /// [`recover`] does, on the line's server with its owner, and starting from what the
    /// other device had seen. Call `sync` afterwards to fetch folders and logins.
    pub fn finish(&self, path: &Path, account: NewAccount<'_>) -> Result<Vault> {
        let handover = self
            .handover
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        let account = NewAccount {
            server: &self.line.server,
            ..account
        };
        let from = FromDevice {
            handover,
            token: &self.line.token,
        };
        recover_with(
            path,
            account,
            Some(&self.line.owner_fingerprint),
            Some(from),
        )
    }
}

/// While this device is locked, and can't sign in: which of its account's devices were
/// added with the Recovery Kit since it was, that the person hasn't said were theirs, asked
/// with the check token in the profile at `profile` (see `Vault::give_watch_token`). `None`
/// if it has none yet or the server doesn't know it (the device was removed, or the server
/// is older than 0.39.0): an unlocked sync gives it one again.
pub fn kit_devices_while_locked(profile: &Path) -> Result<Option<Vec<DeviceRow>>> {
    let label = Profile::watch_label(profile)?;
    let Some(token) = label.token else {
        return Ok(None);
    };
    let client = Client::new(&label.server);
    match client.get_with_header::<KitDevices>("/v1/devices/kit", WATCH_HEADER, &token.to_base64())
    {
        Ok(kit) => Ok(Some(
            kit.devices
                .into_iter()
                .filter(|device| !label.known.contains(&device.device_id))
                .map(DeviceRow::from)
                .collect(),
        )),
        Err(Failure::Status {
            code: 401 | 404 | 405,
            ..
        }) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// How long a device waits to give its check token again while no server has taken it.
const WATCH_RETRY: Duration = Duration::from_secs(60 * 60);

/// Whether a sync gives the server this device's check token: the first after the vault was
/// opened, the same token again so a server restored from a backup gets it back; then, while
/// no server has taken one (`taken`), hourly, so a server updated to 0.39.0 while this device
/// was unlocked gets it without another unlock.
fn watch_due(tried: Option<Instant>, taken: bool, now: Instant) -> bool {
    match tried {
        None => true,
        Some(at) => !taken && now.saturating_duration_since(at) >= WATCH_RETRY,
    }
}

/// What a device added from another brings to registering: what that one had seen, and
/// the transfer's token, so the server counts it as added from a device, not the kit.
struct FromDevice<'a> {
    handover: Option<Handover>,
    token: &'a str,
}

#[derive(Debug)]
pub struct UserRow {
    pub user_id: UserId,
    pub name: String,
    pub approved: bool,
    pub is_owner: bool,
    /// The owner removed them from the team.
    pub removed: bool,
    pub fingerprint: String,
    /// They let the owner recover their own logins.
    pub escrow: bool,
    /// The owner has started a recovery for them that isn't approved yet.
    pub recovering: bool,
    /// With `recovering`: it's a change of their Recovery Kit they asked for, from a
    /// device they have, waiting for the owner to approve it (0.40.0 and later).
    pub kit_change: bool,
    /// Their keys were replaced, after recovering with the owner's help or changing their
    /// Recovery Kit.
    pub keys_replaced: bool,
    /// For the owner: they joined with an invite's key, but it doesn't prove the keys the
    /// server lists for them. Approve them only if the fingerprint they read out matches.
    pub invite_mismatch: bool,
    /// Their picture, by its contents (see [`tile_image_id`]), so an app can draw each once
    /// ([`Vault::avatar`] gets it). Empty for none.
    pub avatar_id: String,
}

/// Someone who can open a folder or a login, with their role.
#[derive(Debug)]
pub struct MemberRow {
    pub user_id: UserId,
    pub name: String,
    pub role: Role,
    /// This account.
    pub me: bool,
}

/// One of this account's devices.
#[derive(Debug)]
pub struct DeviceRow {
    pub id: DeviceId,
    /// Empty for devices registered before devices had names.
    pub name: String,
    /// Seconds since the Unix epoch, when known.
    pub added_at: Option<i64>,
    /// The device this vault runs on.
    pub current: bool,
    /// How it was added, when the server kept it (0.38.0 and later).
    pub added_with: Option<AddedWith>,
    /// Its keys are protected by a password alone, as it has no security chip (0.55.0 and
    /// later).
    pub password_only: bool,
}

impl From<DeviceInfo> for DeviceRow {
    /// Its name as 0.46.0 and later servers keep it, from older ones too.
    fn from(device: DeviceInfo) -> Self {
        DeviceRow {
            id: device.device_id,
            name: clean_device_name(&device.name),
            added_at: device.added_at,
            current: device.current,
            added_with: device.added_with,
            password_only: device.key_storage == Some(KeyStorage::Password),
        }
    }
}

#[derive(Debug)]
pub struct ItemRow {
    pub id: ItemId,
    /// The item's folder, if it's in one of yours.
    pub folder: Option<String>,
    pub name: String,
    pub username: String,
    pub url: String,
    /// Whose item it is, for an item outside folders that isn't yours.
    pub owner: Option<String>,
    /// Everyone it's shared with directly, by name, except you.
    pub shared_with: Vec<String>,
    /// The groups it's shared with directly, by name.
    pub shared_with_groups: Vec<String>,
    /// You can open it only because it was shared with you directly.
    pub shared_with_me: bool,
    /// What you may do with it.
    pub role: Role,
    /// It has one-time codes ([`Vault::one_time_code`]).
    pub has_one_time_code: bool,
    /// The names of its custom fields, hidden and shown, in order; the hidden ones' values
    /// are in its details.
    pub fields: Vec<String>,
    /// Its custom fields shown rather than hidden, by name, with their values.
    pub shown_fields: Vec<(String, String)>,
    /// What it's for, searched like the name.
    pub description: String,
    /// What it calls its password, such as "Passcode", or empty for "Password".
    pub password_label: String,
    /// Its tile's colour, by name, or empty for the automatic one.
    pub tile_color: String,
    /// What its tile shows: `symbol:` and a name, `emoji:` and an emoji, or empty for its
    /// letter.
    pub tile_icon: String,
    /// Names the website icon it keeps, if any, by its contents: the same for the same icon,
    /// so an app can draw each once ([`Vault::tile_image`] gets it). Empty for none.
    pub tile_image_id: String,
    /// How it signs in when it has no password: `email` for an emailed code, an account
    /// elsewhere such as `google`, or `other:` and an account's name; empty for its
    /// password.
    pub sign_in: String,
    /// What to call that: "By email", "Google", or the name typed; empty for a password.
    pub sign_in_name: String,
    /// The login that holds the mailbox or account it signs in with, if one is linked. It
    /// may be one you can't open.
    pub sign_in_login: Option<ItemId>,
    /// When it was archived, in seconds since 1970, if it is: its account is no longer in
    /// use ([`Vault::archive`]).
    pub archived_at: Option<i64>,
    /// Why it was archived, in a few words, or empty.
    pub archive_reason: String,
    /// The folder it was archived with, by name, when its whole folder was
    /// ([`Vault::archive_folder`]) and that's one of yours.
    pub archived_with: Option<String>,
    /// Other logins it goes with, in order, each with what it is to this one. They may be
    /// ones you can't open.
    pub related: Vec<RelatedLink>,
}

/// Another login one goes with, and what it is to it, such as "Phone number".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelatedLink {
    pub login: ItemId,
    pub label: String,
}

/// A login deleted in the last 30 days, which can still be brought back.
#[derive(Debug)]
pub struct DeletedRow {
    pub item_id: ItemId,
    pub name: String,
    pub username: String,
    /// Its folder, if it's in one of yours.
    pub folder: Option<String>,
    pub deleted_by: String,
    /// When it was deleted, and until when it can be brought back, in seconds since 1970.
    pub deleted_at: i64,
    pub kept_until: i64,
}

/// What an import would do.
#[derive(Debug, Default)]
pub struct ImportPlan {
    /// The folders logins go into, by name, with whether they're new.
    pub folders: Vec<ImportFolder>,
    /// Logins that stay your own: those without a folder, unless they go into one.
    pub own: usize,
    /// Logins already here (same folder, name and username), left out.
    pub duplicates: usize,
    /// Folders you can only view, so their logins are left out, with how many.
    pub view_only: Vec<(String, usize)>,
    /// Logins that bring a one-time code.
    pub one_time_codes: usize,
    /// Logins that bring custom fields: the KeePass fields other than the standard ones.
    pub custom_fields: usize,
    /// The server is older than 0.21.0, so those fields, and descriptions, go into each
    /// login's notes, as "Name: value" lines, instead.
    pub fields_into_notes: bool,
}

#[derive(Debug)]
pub struct ImportFolder {
    pub name: String,
    /// It doesn't exist yet and will be created, for you only.
    pub new: bool,
    pub logins: usize,
}

/// What an import did.
#[derive(Debug, Default)]
pub struct ImportSummary {
    pub added: usize,
    pub folders_created: usize,
    pub duplicates: usize,
    /// Logins for folders you can only view.
    pub left_out: usize,
    /// Stopped before the end: the rest weren't imported. Importing again leaves out
    /// those already here.
    pub stopped: bool,
}

/// Logins written to a KeePass file.
pub struct KdbxExport {
    /// The file, encrypted with the passphrase chosen.
    pub file: Vec<u8>,
    pub logins: usize,
    /// Logins left out: ones a newer Keystead wrote, or that didn't open.
    pub left_out: usize,
}

/// Where one imported login goes.
enum Destination {
    Own,
    Folder(FolderId),
    NewFolder(String),
    LeftOut,
}

/// One version of a login in its history.
#[derive(Debug)]
pub struct HistoryRow {
    pub version: u64,
    pub author: String,
    /// When it was saved, in seconds since 1970 (UTC); unknown for versions saved before
    /// 0.7.0.
    pub saved_at: Option<i64>,
    /// The login as it is now.
    pub current: bool,
    /// This account can open it: it holds a key this version was shared with (for example
    /// not a version from before the login was shared with them directly).
    pub readable: bool,
    /// What this version changed from the one before: "name", "username", "website",
    /// "description", "password", "password's name", "sign-in", "related logins",
    /// "archived", "icon", "notes", "one-time code" and "custom fields", or "created". Empty if none of those did,
    /// for example when only who has it changed, or if the version before isn't known.
    pub changes: Vec<String>,
}

/// What separates a folder from the one it's inside, in folder names: "Engineering /
/// Databases".
pub const FOLDER_SEPARATOR: &str = " / ";

/// A folder made inside another.
#[derive(Debug, Default)]
pub struct NewFolder {
    /// Its full name, "Parent / Name".
    pub name: String,
    /// Who it was shared with, like its parent; groups are marked "(group)".
    pub shared_with: Vec<String>,
    /// Anyone it couldn't be shared with, and why.
    pub problems: Vec<String>,
}

/// A folder renamed, with the folders inside it.
#[derive(Debug, Default)]
pub struct RenamedFolder {
    /// Its new name.
    pub name: String,
    /// Folders inside it that kept their names: this account doesn't manage them.
    pub kept: Vec<String>,
    /// Folders inside it that couldn't be renamed, and why.
    pub problems: Vec<String>,
}

/// Where a folder would go, to ask about before moving it.
#[derive(Debug)]
pub struct FolderMove {
    /// Its name there, "Clients / AWS".
    pub name: String,
    /// Folders inside it that go with it: those this account manages.
    pub inside: usize,
    /// Folders inside it that stay where they are: this account doesn't manage them.
    pub kept: usize,
    /// Someone else can open it, or a folder going with it, and so sees it move.
    pub seen_by_others: bool,
}

/// What deleting folders deletes, to ask about first.
#[derive(Debug)]
pub struct FolderDeletion {
    /// The folders asked about, in the order asked, each with its logins.
    pub folders: Vec<FolderContents>,
    /// Folders inside them that weren't asked about, by name, which stay unless deleted
    /// with them ([`delete_folders`](Vault::delete_folders)).
    pub inside: Vec<FolderContents>,
}

/// A folder about to be deleted, or one inside it, with what's in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderContents {
    pub name: String,
    /// Logins in it, including any this app can't open; they're deleted with it. Those it
    /// can open go to Recently Deleted, as yours.
    pub logins: usize,
    /// Of those, the ones this app can't open, which go for good.
    pub unreadable: usize,
    /// How many of their passwords are on the list to change; deleting forgets that.
    pub to_change: usize,
    /// You manage it, so it can be deleted.
    pub manage: bool,
}

/// A password to change: someone lost access to a login while its password stayed the
/// same, so they may still know it.
#[derive(Debug)]
pub struct ToChangeRow {
    pub item_id: ItemId,
    pub name: String,
    /// The login's folder, if it's in one of yours.
    pub folder: Option<String>,
    /// Who lost access.
    pub user_id: UserId,
    pub user_name: String,
    /// When they lost access, in seconds since 1970 (UTC).
    pub since: i64,
}

/// A group on the team.
#[derive(Debug)]
pub struct GroupRow {
    pub id: GroupId,
    pub name: String,
    /// Its members, managers first, then by name.
    pub members: Vec<GroupMemberRow>,
    /// This account is in it.
    pub member: bool,
    /// This account can rename it, change its managers and remove people: the owner, or
    /// a manager in it.
    pub can_manage: bool,
    /// This account can add people: it can manage the group and is in it, as adding
    /// someone means handing them the group's key.
    pub can_add: bool,
}

#[derive(Debug)]
pub struct GroupMemberRow {
    pub user_id: UserId,
    pub name: String,
    pub manager: bool,
    /// This account.
    pub me: bool,
}

/// A group that can open a folder or a login, with its role.
#[derive(Debug)]
pub struct GroupShareRow {
    pub group_id: GroupId,
    pub name: String,
    pub role: Role,
    /// This account is in the group.
    pub mine: bool,
}

/// What bringing back several logins did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct UndeletedMany {
    pub brought_back: usize,
    /// Someone saved a newer version first, so they stay as that; the local copy has it.
    pub changed_first: usize,
    /// No longer in Recently Deleted: someone brought them back or deleted them for good.
    pub gone: usize,
}

/// What deleting several logins did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct DeletedMany {
    pub deleted: usize,
    /// Someone saved a newer version first, so they weren't deleted; the local copy has
    /// their version, to look at first.
    pub changed_first: usize,
    /// Logins you can only view, which you can't delete, left as they are.
    pub view_only: usize,
}

/// What moving several logins at once did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct MovedMany {
    pub moved: usize,
    /// Logins already in that folder (or already yours outside folders).
    pub already: usize,
    /// Logins you can only view, or outside folders owned by someone else.
    pub not_allowed: usize,
    /// Logins someone saved a newer version of first, left as they saved them.
    pub changed_first: usize,
}

#[derive(Debug)]
pub enum EditOutcome {
    Saved {
        version: u64,
    },
    /// Someone saved first. The local copy now holds their version.
    Conflict {
        version: u64,
        author: String,
    },
}

#[derive(Debug, Default)]
pub struct SyncSummary {
    pub received: usize,
    /// Whether anything visible to the user (logins, folders, groups, directory, pictures,
    /// exposures, roles, settings, kit devices or kit changes) changed during this sync, as
    /// opposed to an idle sync or an echo of a save already held here.
    pub changed: bool,
    /// Items dropped because their author isn't approved, the signature failed, the owner
    /// signed the author's removal from the team, or the folder's signed roles never let
    /// the author do more than view.
    pub rejected: usize,
    /// Folders this account manages that got a new key after someone lost access.
    pub rekeyed: usize,
    /// Why a folder that needs a new key didn't get one this time; the next sync retries.
    pub rekey_problems: Vec<String>,
    /// Copies made for people who recovered with the owner's help.
    pub restored: usize,
    /// Logins, folders and groups the server sent older than this device had already
    /// seen; it kept what it had (see `Seen`).
    pub older: usize,
    /// The server's change numbers went back, as when it's restored from a backup.
    pub server_went_back: bool,
    /// People the owner's app approved, who joined with an invite's key (see
    /// [`Vault::approve_invited`]).
    pub approved: Vec<String>,
    /// The account's devices added with its Recovery Kit that the person hasn't said were
    /// theirs ([`Vault::kit_devices`]).
    pub kit_devices: Vec<DeviceRow>,
    /// The change of this account's Recovery Kit started on this device is done: the
    /// platform keeps the new secret from now on, in place of the old (0.40.0 and later).
    pub kit_changed: bool,
    /// The change of this account's Recovery Kit started on this device ended without
    /// being done: cancelled, or lapsed. The platform drops the new secret; the old one
    /// stays.
    pub kit_change_ended: bool,
    /// After the owner's change of their kit: the invites nobody had used, which stopped
    /// working.
    pub revoked_invites: Vec<String>,
}

/// What enrolling a new device needs, whatever the platform.
pub struct NewAccount<'a> {
    pub server: &'a str,
    pub secret: &'a AccountSecret,
    pub device_id: DeviceId,
    /// How the device shows in the account's device list, like "Ana's MacBook Pro".
    pub device_name: &'a str,
    pub signer: Arc<dyn DeviceSigner>,
}

/// Whether the team on `server` takes devices that keep their keys protected by a password
/// alone, such as PCs without a TPM (0.55.0 and later), before anything is set up. None if
/// its server is older, and doesn't know them.
pub fn takes_software_devices(server: &str) -> Result<Option<bool>> {
    check_server_address(server)?;
    let health: Health = Client::new(server).get("/v1/health", &[])?;
    Ok(health.software_devices)
}

/// Refuses early, before anything reaches the server, a device whose keys a password alone
/// protects, where the team doesn't take them: an older server would add it without anyone
/// knowing. With `may_be_owner`, the server decides: a new team's owner does by setting it
/// up, and recovering an account, the owner's is always taken.
fn check_key_storage(account: &NewAccount<'_>, may_be_owner: bool) -> Result<()> {
    if account.signer.key_storage() != Some(KeyStorage::Password) {
        return Ok(());
    }
    match takes_software_devices(account.server)? {
        None => bail!(NEEDS_0_55),
        Some(false) if !may_be_owner => bail!(NOT_TAKEN),
        Some(_) => Ok(()),
    }
}

/// Claims a new server with its setup code. The caller becomes user 1, the owner.
pub fn setup(path: &Path, account: NewAccount<'_>, setup_code: &str, name: &str) -> Result<Vault> {
    check_server_address(account.server)?;
    check_key_storage(&account, true)?;
    let keys = AccountKeys::derive(account.secret);
    let mut entry = DirectoryEntry::new(OWNER, name, keys.public());
    entry.approve(&keys);
    let enrolled: Enrolled = Client::new(account.server).post(
        "/v1/setup",
        &SetupRequest {
            setup_code: setup_code.trim().to_owned(),
            name: name.to_owned(),
            keys: keys.public(),
            device_id: account.device_id,
            device_key: account.signer.public_key(),
            device_name: account.device_name.to_owned(),
            key_storage: account.signer.key_storage(),
            approval: entry.approval.clone().expect("just approved"),
        },
    )?;
    let mut profile = Profile::new(
        account.server,
        name,
        enrolled.user_id,
        account.device_id,
        keys.public(),
    );
    profile.directory = vec![entry];
    Vault::create(path, profile, keys, account.signer)
}

/// Joins with an invite, and pins the owner's keys after checking their fingerprint.
/// Nothing is saved if the fingerprint doesn't match. With the invite's `key` (0.18.0 and
/// later), proves with it that the keys registered are this account's, so the owner's app
/// can approve it on its own.
pub fn join(
    path: &Path,
    account: NewAccount<'_>,
    token: &str,
    owner_fingerprint: &str,
    key: Option<&str>,
) -> Result<Vault> {
    check_server_address(account.server)?;
    check_key_storage(&account, false)?;
    let keys = AccountKeys::derive(account.secret);
    // Before anything reaches the server, so a mistyped key leaves no trace.
    let proof = key
        .map(|key| InviteKey::decode(key).map(|key| key.prove(&keys.public())))
        .transpose()
        .context(BROKEN_INVITE_KEY)?;
    let mut client = Client::new(account.server);
    let enrolled: Enrolled = client.post(
        "/v1/invites/accept",
        &AcceptInviteRequest {
            token: token.trim().to_owned(),
            keys: keys.public(),
            device_id: account.device_id,
            device_key: account.signer.public_key(),
            device_name: account.device_name.to_owned(),
            key_storage: account.signer.key_storage(),
            proof,
        },
    )?;
    client.sign_in(account.device_id, account.signer.as_ref())?;
    let directory: Directory = client.get("/v1/directory", &[])?;

    let owner = owner_entry(&directory)?;
    let trusted = check_owner(
        &client,
        owner,
        Owner::Fingerprint(owner_fingerprint),
        "ask the owner for a new invite",
    )?;
    let name = directory
        .entries
        .iter()
        .find(|entry| entry.user_id == enrolled.user_id)
        .map(|entry| entry.name.clone())
        .context("the server didn't list the new account")?;

    let mut profile = Profile::new(
        account.server,
        &name,
        enrolled.user_id,
        account.device_id,
        owner.keys.clone(),
    );
    profile.trust_owner(trusted);
    profile.set_directory(directory.entries);
    Vault::create(path, profile, keys, account.signer)
}

/// What a Recovery Kit is for, once its server has said it takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KitCheck {
    /// The team's owner's account, whose devices the team always takes, one without a
    /// security chip too.
    pub owner: bool,
}

/// Checks a Recovery Kit with its server before a device is set up with it, so a kit that
/// opens nothing says why before the person chooses how to unlock: the account has these
/// keys, its kit isn't being replaced, and the owner's fingerprint is the kit's (or, left
/// out, the account is the owner's). It registers nothing; [`recover`] checks it all again.
pub fn check_recovery_kit(
    server: &str,
    secret: &AccountSecret,
    owner_fingerprint: Option<&str>,
) -> Result<KitCheck> {
    check_server_address(server)?;
    let public = AccountKeys::derive(secret).public();
    let challenge = ask_to_recover(
        &Client::new(server),
        &public,
        expected_owner(owner_fingerprint, &public),
    )?;
    Ok(KitCheck {
        owner: challenge.owner.keys == public,
    })
}

/// Who a Recovery Kit says the owner is: the fingerprint typed from it, or, left out, the
/// account itself, as the owner may.
fn expected_owner<'a>(fingerprint: Option<&'a str>, me: &'a AccountPublicKeys) -> Owner<'a> {
    match fingerprint.map(str::trim).filter(|text| !text.is_empty()) {
        Some(fingerprint) => Owner::Fingerprint(fingerprint),
        None => Owner::Me(me),
    }
}

const CHECK_KIT_OWNER: &str = "check the owner's fingerprint on your recovery kit";

/// Asks `client`'s server for a challenge to recover the account with `keys`, and checks
/// its owner before anything is registered, so a mistyped fingerprint leaves no trace.
fn ask_to_recover(
    client: &Client,
    keys: &AccountPublicKeys,
    expected: Owner<'_>,
) -> Result<RecoveryChallenge> {
    let request = RecoveryChallengeRequest { keys: keys.clone() };
    let challenge: RecoveryChallenge = match client.post("/v1/recover/challenge", &request) {
        Ok(challenge) => challenge,
        Err(Failure::Status { code: 404, .. }) => bail!(NEEDS_0_2),
        Err(error) => return Err(kit_refused(error)),
    };
    check_owner(client, &challenge.owner, expected, CHECK_KIT_OWNER)?;
    Ok(challenge)
}

/// What servers before 0.56.0 say to every kit they have no account for.
const NO_ACCOUNT_BEFORE_0_56: &str = "this server has no account for that recovery kit";

/// Why the server won't take a Recovery Kit, in its own words, which say what to do; an
/// older server doesn't know why, so what it may be instead.
fn kit_refused(failure: Failure) -> anyhow::Error {
    let said = match &failure {
        Failure::Status { code: 403, body } => body["error"].as_str(),
        _ => None,
    };
    match said {
        Some(NO_ACCOUNT_BEFORE_0_56) => anyhow::anyhow!(
            "no account on this server uses this Recovery Kit now. If you changed your kit, \
             the old one opens nothing any more: use the newest. A new kit works once its \
             change has taken effect, and never if that was cancelled. Or this kit may be for \
             another server"
        ),
        Some(said) => anyhow::anyhow!("{said}"),
        None => failure.into(),
    }
}

/// Recovers an account onto a new device with its secret, from a recovery kit. The account
/// key signs for the new device; then, as when joining, the owner's keys are pinned only
/// if their fingerprint matches the one on the kit. The owner can leave the fingerprint
/// out: their own keys, from the secret, are checked instead. Nothing is saved unless
/// everything checks out. Call `sync` afterwards to fetch the account's folders and logins.
pub fn recover(
    path: &Path,
    account: NewAccount<'_>,
    owner_fingerprint: Option<&str>,
) -> Result<Vault> {
    recover_with(path, account, owner_fingerprint, None)
}

/// [`recover`], starting from what another device of the account had seen, when it added
/// this one.
fn recover_with(
    path: &Path,
    account: NewAccount<'_>,
    owner_fingerprint: Option<&str>,
    from_device: Option<FromDevice<'_>>,
) -> Result<Vault> {
    let (handover, transfer) = match from_device {
        Some(from) => (from.handover, Some(from.token.to_owned())),
        None => (None, None),
    };
    check_server_address(account.server)?;
    check_key_storage(&account, transfer.is_none())?;
    let keys = AccountKeys::derive(account.secret);
    let public = keys.public();
    let expected = expected_owner(owner_fingerprint, &public);
    let mut client = Client::new(account.server);
    let challenge = ask_to_recover(&client, &public, expected)?;
    let device_key = account.signer.public_key();
    let signature = keys.sign(&recovery_message(
        challenge.challenge.as_slice(),
        account.device_id,
        &device_key,
    ));
    let enrolled: Enrolled = client
        .post(
            "/v1/recover",
            &RecoverRequest {
                challenge: challenge.challenge,
                device_id: account.device_id,
                device_key,
                device_name: account.device_name.to_owned(),
                key_storage: account.signer.key_storage(),
                signature,
                transfer,
            },
        )
        .map_err(kit_refused)?;
    client.sign_in(account.device_id, account.signer.as_ref())?;
    let directory: Directory = client.get("/v1/directory", &[])?;

    let owner = owner_entry(&directory)?;
    let trusted = check_owner(&client, owner, expected, CHECK_KIT_OWNER)?;
    let me = directory
        .entries
        .iter()
        .find(|entry| entry.user_id == enrolled.user_id)
        .context("the server didn't list the recovered account")?;
    if me.keys != keys.public() {
        bail!("the server lists different keys for this account. Don't trust this server.");
    }
    // The owner vouches for every account but their own. Without that, the secret this
    // device was given proves nothing: a server can register keys from a secret it made
    // up under anyone's name, and would then read what the device saves as its own. The
    // device comes off the account again, so nothing half-added is left behind.
    if me.user_id != owner.user_id && me.verify(trusted.keys()).is_err() {
        let _ = client.post_empty::<()>("/v1/sign-out");
        if me.approval.is_none() {
            bail!(
                "the owner hasn't approved this account yet. Ask them to approve you, then \
                 add this device again."
            );
        }
        bail!("the owner's approval of this account doesn't check out. Don't trust this server.");
    }
    let mut profile = Profile::new(
        account.server,
        &me.name,
        enrolled.user_id,
        account.device_id,
        owner.keys.clone(),
    );
    profile.trust_owner(trusted);
    if let Some(handover) = handover {
        profile.take_handover(handover, &keys);
    }
    // And what the account's devices kept on the server (0.33.0 and later), as for one
    // set up from the Recovery Kit, which has no device adding it: the newer of each. The
    // server can hold copies back, or hand back older ones, but can't read or make one up.
    if let Ok(kept) = client.get::<SeenCopies>("/v1/devices/seen", &[]) {
        for kept in kept.copies {
            if let Ok(handover) = kept.copy.open(&keys, enrolled.user_id, kept.device_id) {
                profile.take_handover(handover, &keys);
            }
        }
    }
    profile.set_directory(directory.entries);
    Vault::create(path, profile, keys, account.signer)
}

fn owner_entry(directory: &Directory) -> Result<&DirectoryEntry> {
    directory
        .entries
        .iter()
        .find(|entry| entry.user_id == OWNER)
        .context("the server has no owner")
}

/// Who the server's owner must be.
#[derive(Clone, Copy)]
enum Owner<'a> {
    /// Whoever has this fingerprint, from an invite or a recovery kit.
    Fingerprint(&'a str),
    /// This account itself: an owner recovering without typing their fingerprint.
    Me(&'a AccountPublicKeys),
}

/// The owner's keys a new device trusts: the ones in use, and the earlier ones they handed
/// over from, if they changed their Recovery Kit (0.40.0 and later).
pub(crate) struct TrustedOwner {
    pub keys: AccountPublicKeys,
    pub revision: u32,
    pub earlier: Vec<EarlierOwnerKeys>,
}

impl TrustedOwner {
    pub fn keys(&self) -> OwnerKeys<'_> {
        OwnerKeys {
            current: &self.keys,
            earlier: &self.earlier,
        }
    }
}

/// Checks the owner is who `expected` says and their self-approval verifies. If the owner
/// changed their Recovery Kit since the line or kit was made, follows their hand-overs from
/// the keys it names to the ones in use. `advice` says what to do if not.
fn check_owner(
    client: &Client,
    owner: &DirectoryEntry,
    expected: Owner<'_>,
    advice: &str,
) -> Result<TrustedOwner> {
    if owner.user_id != OWNER {
        bail!("the server sent someone else as the owner. Don't trust this server.");
    }
    let trusted = if owner.revision == 0 {
        TrustedOwner {
            keys: owner.keys.clone(),
            revision: 0,
            earlier: Vec::new(),
        }
    } else {
        let chain: OwnerChain = client.get("/v1/owner/keys", &[])?;
        let anchor = match expected {
            Owner::Fingerprint(fingerprint) => OwnerAnchor::Fingerprint(fingerprint),
            Owner::Me(keys) => OwnerAnchor::Pinned(keys, owner.revision),
        };
        match follow_owner(anchor, &chain.steps) {
            Ok(followed) if followed.keys == owner.keys && followed.revision == owner.revision => {
                TrustedOwner {
                    keys: followed.keys,
                    revision: followed.revision,
                    earlier: followed.earlier,
                }
            }
            _ => TrustedOwner {
                keys: owner.keys.clone(),
                revision: owner.revision,
                earlier: Vec::new(),
            },
        }
    };
    let self_approved = owner.verify(trusted.keys()).is_ok();
    // A fingerprint of earlier keys counts if the hand-overs lead from them to these.
    let named = |fingerprint: &str| {
        trusted.keys.fingerprint_matches(fingerprint)
            || trusted
                .earlier
                .iter()
                .any(|earlier| earlier.keys.fingerprint_matches(fingerprint))
    };
    match expected {
        Owner::Fingerprint(fingerprint) => {
            if !named(fingerprint) || !self_approved {
                bail!(
                    "the owner's fingerprint on this server is {}, not {}. Don't trust this \
                     server; {advice}.",
                    owner.keys.fingerprint(),
                    normalize_fingerprint(fingerprint)
                );
            }
        }
        Owner::Me(keys) => {
            if owner.keys != *keys || !self_approved {
                bail!(
                    "this account isn't the owner of this server. If you're not the owner, \
                     enter the owner's fingerprint from your recovery kit; if you are, check \
                     the server address, and don't trust this server."
                );
            }
        }
    }
    Ok(trusted)
}

/// How a generated password is made: how long, and whether digits and symbols go in with
/// the letters. Look-alikes are left out: no l, I or O, no 0 or 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PasswordRecipe {
    /// Characters, kept within `PASSWORD_LENGTHS`.
    pub length: usize,
    pub digits: bool,
    pub symbols: bool,
}

impl Default for PasswordRecipe {
    fn default() -> Self {
        Self {
            length: 24,
            digits: true,
            symbols: true,
        }
    }
}

/// How long a generated password can be: long enough to hold each kind of character, and
/// as long as any site is likely to take.
pub const PASSWORD_LENGTHS: std::ops::RangeInclusive<usize> = 8..=256;

/// The symbols a generated password can have, the ones sites refuse least.
pub const PASSWORD_SYMBOLS: &str = "-_.!@#%^*";

/// A random password, made as `recipe` says. Each kind of character in it appears at least
/// once, as many sites ask.
pub fn generate_password_with(recipe: PasswordRecipe) -> String {
    let length = recipe
        .length
        .clamp(*PASSWORD_LENGTHS.start(), *PASSWORD_LENGTHS.end());
    let mut kinds: Vec<&[u8]> = vec![b"abcdefghijkmnopqrstuvwxyz", b"ABCDEFGHJKLMNPQRSTUVWXYZ"];
    if recipe.digits {
        kinds.push(b"23456789");
    }
    if recipe.symbols {
        kinds.push(PASSWORD_SYMBOLS.as_bytes());
    }
    let characters = kinds.concat();
    let mut rng = OsRng;
    loop {
        let password: Vec<u8> = (0..length)
            .map(|_| characters[rng.gen_range(0..characters.len())])
            .collect();
        // Drawn again until each kind is there, rather than putting one of each in: every
        // password that has them stays as likely as any other.
        if kinds
            .iter()
            .all(|kind| password.iter().any(|c| kind.contains(c)))
        {
            return String::from_utf8(password).expect("generated passwords are ASCII");
        }
    }
}

/// A random 24-character password of letters, digits and symbols.
pub fn generate_password() -> String {
    generate_password_with(PasswordRecipe::default())
}

/// The network half of a sync. It needs nothing from the vault but a copy of its
/// connection and where its feed stands, so an app can run it with the vault free, and
/// opening and copying logins doesn't wait on the server: `Vault::begin_sync`, then
/// `fetch`, then `Vault::finish_sync`, which takes in what came back. `Vault::sync` does
/// all three.
pub struct SyncFetch {
    connection: Connection,
    /// The vault's connection and profile as they were at the start, to tell whether
    /// either moved on while this fetched.
    connection_generation: u64,
    changes: u64,
    cursor: i64,
    /// The tags of the lists the vault has, if nothing changed it since it got them.
    tags: SyncTags,
    /// The view in the last answer to a wait when this began, which this fetch is from
    /// then on (see `Views`).
    view: Option<String>,
    /// There's none, and the app waits for changes: this takes the server's before
    /// fetching (see `Vault::will_wait_for_changes`).
    takes_view: bool,
    fetched: Fetched,
    /// When it began.
    began: Instant,
}

/// Tags of the lists a sync got, which a server on 0.19.0 or later gives, so the next one
/// gets them only if they changed (see `Client::get_unless`, and `roles_tag` on a sync
/// page).
#[derive(Clone, Debug, Default)]
struct SyncTags {
    directory: Option<String>,
    groups: Option<String>,
    exposures: Option<String>,
    settings: Option<String>,
    roles: Option<String>,
    avatars: Option<String>,
}

/// What a sync's fetch brought, in the order it asks.
#[derive(Default)]
struct Fetched {
    directory: Option<Fresh<Vec<DirectoryEntry>>>,
    /// The team's groups; `None` inside from a server before 0.4.0, which has none.
    groups: Option<Fresh<Option<Groups>>>,
    exposures: Option<Fresh<Vec<Exposure>>>,
    /// This account's settings; `None` inside from a server before 0.24.0, which doesn't
    /// keep them.
    settings: Option<Fresh<Option<PersonalSettings>>>,
    /// Everyone's picture; `None` inside from a server before 0.28.0, which keeps none.
    avatars: Option<Fresh<Option<Vec<Avatar>>>>,
    pages: Vec<SyncPage>,
    /// What stopped the fetch, if anything did.
    failure: Option<anyhow::Error>,
}

impl SyncFetch {
    /// Asks the server for everything new since the vault's last sync. Doesn't fail: what
    /// stops it is kept, and `Vault::finish_sync` reports it.
    pub fn fetch(&mut self) {
        if let Err(error) = self.try_fetch() {
            self.fetched.failure = Some(error);
        }
    }

    fn try_fetch(&mut self) -> Result<()> {
        // What the server's state is now, if this vault hasn't heard since it opened and
        // the app waits for changes: the first wait goes on from it, rather than answering at
        // once that something changed and calling for the same sync again. Taken before the
        // rest, so whatever changes after it is in this fetch or wakes that wait. Servers
        // before 0.31.0 answer 404, and nothing here needs it.
        if self.takes_view {
            let query = [
                ("cursor", self.cursor.to_string()),
                ("seconds", "1".to_owned()),
            ];
            if let Ok(answer) = self.connection.call(|client| {
                client.get_slowly::<WaitAnswer>("/v1/sync/wait", &query, Duration::from_secs(10))
            })? {
                self.view = Some(answer.view);
            }
        }
        // The lists and the feed's first page at once, each a request of its own, so a
        // distant server takes one round trip for them all rather than one each.
        let client = self.connection.ready()?;
        let tags = self.tags.clone();
        let first_page = self.page_query(self.cursor, None);
        let (directory, groups, exposures, settings, avatars, page) = std::thread::scope(|scope| {
            let directory = scope.spawn(|| {
                client.get_unless::<Directory>("/v1/directory", tags.directory.as_deref())
            });
            let groups =
                scope.spawn(|| client.get_unless::<Groups>("/v1/groups", tags.groups.as_deref()));
            let exposures = scope.spawn(|| {
                client.get_unless::<Exposures>("/v1/exposures", tags.exposures.as_deref())
            });
            let settings = scope.spawn(|| {
                client.get_unless::<PersonalSettings>("/v1/settings", tags.settings.as_deref())
            });
            let avatars = scope
                .spawn(|| client.get_unless::<Avatars>("/v1/avatars", tags.avatars.as_deref()));
            let page = client.get::<SyncPage>("/v1/sync", &first_page);
            (
                joined(directory),
                joined(groups),
                joined(exposures),
                joined(settings),
                joined(avatars),
                page,
            )
        });
        // The server forgot the session (it restarted, say): one by one, each signing in
        // again if it has to.
        let forgotten = |result: &Result<(), &Failure>| {
            matches!(result, Err(Failure::Status { code: 401, .. }))
        };
        if [
            directory.as_ref().map(|_| ()),
            groups.as_ref().map(|_| ()),
            exposures.as_ref().map(|_| ()),
            settings.as_ref().map(|_| ()),
            avatars.as_ref().map(|_| ()),
            page.as_ref().map(|_| ()),
        ]
        .iter()
        .any(forgotten)
        {
            return self.fetch_one_by_one();
        }
        self.take_lists(directory, groups, exposures, settings, avatars)?;
        self.take_pages(page?)
    }

    /// As `try_fetch`, a request at a time, each signing in again if the server forgot the
    /// session.
    fn fetch_one_by_one(&mut self) -> Result<()> {
        let tags = self.tags.clone();
        let directory = self.connection.call(|client| {
            client.get_unless::<Directory>("/v1/directory", tags.directory.as_deref())
        })?;
        let groups = self
            .connection
            .call(|client| client.get_unless::<Groups>("/v1/groups", tags.groups.as_deref()))?;
        let exposures = self.connection.call(|client| {
            client.get_unless::<Exposures>("/v1/exposures", tags.exposures.as_deref())
        })?;
        let settings = self.connection.call(|client| {
            client.get_unless::<PersonalSettings>("/v1/settings", tags.settings.as_deref())
        })?;
        let avatars = self
            .connection
            .call(|client| client.get_unless::<Avatars>("/v1/avatars", tags.avatars.as_deref()))?;
        self.take_lists(directory, groups, exposures, settings, avatars)?;
        let first_page = self.page_query(self.cursor, None);
        let page = self
            .connection
            .call(|client| client.get::<SyncPage>("/v1/sync", &first_page))??;
        self.take_pages(page)
    }

    /// Keeps what came of the lists a sync fetches, as the server had them. Servers before
    /// 0.4.0 have no groups, before 0.5.0 no passwords to change, before 0.24.0 no personal
    /// settings, before 0.28.0 no pictures: each answers 404, which is none.
    fn take_lists(
        &mut self,
        directory: Result<Fresh<Directory>, Failure>,
        groups: Result<Fresh<Groups>, Failure>,
        exposures: Result<Fresh<Exposures>, Failure>,
        settings: Result<Fresh<PersonalSettings>, Failure>,
        avatars: Result<Fresh<Avatars>, Failure>,
    ) -> Result<()> {
        self.fetched.directory = Some(changed(directory?, |directory| directory.entries));
        self.fetched.groups = Some(match groups {
            Ok(groups) => changed(groups, Some),
            Err(Failure::Status { code: 404, .. }) => Fresh::Changed {
                value: None,
                tag: None,
            },
            Err(error) => return Err(error.into()),
        });
        self.fetched.exposures = Some(match exposures {
            Ok(list) => changed(list, |list| list.exposures),
            Err(Failure::Status { code: 404, .. }) => Fresh::Changed {
                value: Vec::new(),
                tag: None,
            },
            Err(error) => return Err(error.into()),
        });
        self.fetched.settings = Some(match settings {
            Ok(settings) => changed(settings, Some),
            Err(Failure::Status { code: 404, .. }) => Fresh::Changed {
                value: None,
                tag: None,
            },
            Err(error) => return Err(error.into()),
        });
        self.fetched.avatars = Some(match avatars {
            Ok(list) => changed(list, |list| Some(list.avatars)),
            Err(Failure::Status { code: 404, .. }) => Fresh::Changed {
                value: None,
                tag: None,
            },
            Err(error) => return Err(error.into()),
        });
        Ok(())
    }

    /// What asks the server for a page of the feed from `cursor`. A server on 0.17.0 or later
    /// sends a big folder in parts when asked, going on from `resume`; an older one ignores
    /// this and sends it whole.
    fn page_query(&self, cursor: i64, resume: Option<String>) -> Vec<(&'static str, String)> {
        let mut query = vec![
            ("cursor", cursor.to_string()),
            ("limit", PAGE_SIZE.to_string()),
            ("parts", "true".to_owned()),
        ];
        query.extend(resume.map(|resume| ("resume", resume)));
        query.extend(self.tags.roles.clone().map(|tag| ("roles_tag", tag)));
        query
    }

    /// Keeps a page of the feed, and the pages after it, as the server says there are more.
    fn take_pages(&mut self, mut page: SyncPage) -> Result<()> {
        loop {
            let (cursor, resume, more) = (page.cursor, page.resume.clone(), page.more);
            self.fetched.pages.push(page);
            if !more {
                return Ok(());
            }
            let query = self.page_query(cursor, resume);
            page = self
                .connection
                .call(|client| client.get("/v1/sync", &query))??;
        }
    }
}

/// What a request sent on another thread came to; one that panicked is a failure.
fn joined<T>(handle: std::thread::ScopedJoinHandle<'_, Result<T, Failure>>) -> Result<T, Failure> {
    handle.join().unwrap_or_else(|_| {
        Err(Failure::Transport(
            "a request to the server stopped short".into(),
        ))
    })
}

/// Something new with what's needed of it, or still the same.
fn changed<T, U>(fresh: Fresh<T>, take: impl FnOnce(T) -> U) -> Fresh<U> {
    match fresh {
        Fresh::Changed { value, tag } => Fresh::Changed {
            value: take(value),
            tag,
        },
        Fresh::Same => Fresh::Same,
    }
}

/// What the server said a device sees, as far as waiting for changes needs (`ChangeWait`).
#[derive(Debug, Default)]
struct Views {
    /// The view in the last answer whose changes a sync has since fetched, which the next
    /// wait sends: anything different from it is a change.
    synced: Option<String>,
    /// The view in the last answer.
    answered: Option<String>,
}

/// Waiting on the server for something new to sync (0.31.0 and later): `Vault::begin_wait`,
/// then `wait`, then a sync if it says so. It holds the session but none of the vault's
/// keys, nor the device key, so an app can leave it waiting on another thread while the
/// vault is free, and locking frees the keys at once.
pub struct ChangeWait {
    /// `None` when the session has ended: the next sync signs in again.
    client: Option<Client>,
    cursor: i64,
    views: Arc<Mutex<Views>>,
}

/// What waiting on the server came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waited {
    /// Something this device sees changed, or the session needs signing in again: sync.
    Changed,
    /// Nothing changed meanwhile: wait again.
    Quiet,
    /// The server is older than 0.31.0 and can't wait: sync every few minutes instead.
    Unsupported,
}

impl ChangeWait {
    /// Waits up to `seconds` (the server takes up to 55; see `WAIT_SECONDS`) for anything
    /// a sync would bring this device. Blocks until the server answers. Fails if the
    /// server can't be reached.
    pub fn wait(&self, seconds: u64) -> Result<Waited> {
        let Some(client) = &self.client else {
            return Ok(Waited::Changed);
        };
        let synced = self.views().synced.clone();
        let mut query = vec![
            ("cursor", self.cursor.to_string()),
            ("seconds", seconds.to_string()),
        ];
        query.extend(synced.map(|view| ("view", view)));
        let timeout = Duration::from_secs(seconds) + WAIT_MARGIN;
        match client.get_slowly::<WaitAnswer>("/v1/sync/wait", &query, timeout) {
            Ok(answer) => {
                self.views().answered = Some(answer.view);
                Ok(if answer.changed {
                    Waited::Changed
                } else {
                    Waited::Quiet
                })
            }
            Err(Failure::Status { code: 404, .. }) => Ok(Waited::Unsupported),
            // The server forgot the session, as after a restart: the sync signs in again.
            Err(Failure::Status { code: 401, .. }) => Ok(Waited::Changed),
            Err(error) => Err(error.into()),
        }
    }

    fn views(&self) -> std::sync::MutexGuard<'_, Views> {
        self.views
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Unwrapped folder keys and decrypted folder name kept strictly in memory while unlocked.
/// Each [`FolderKey`] zeroizes itself on drop; `name` is explicitly zeroized on drop.
struct CachedFolder {
    generation: u32,
    info_nonce: Bytes,
    wrapped_ct: Bytes,
    keys: Vec<FolderKey>,
    name: String,
}

impl Drop for CachedFolder {
    fn drop(&mut self) {
        self.name.zeroize();
    }
}

/// Decrypted searchable fields of one item version, kept strictly in memory while unlocked
/// (without keeping the raw `tile_image` PNG bytes) and explicitly zeroized on drop.
pub(super) struct CachedOverview {
    pub version: u64,
    pub signature: Vec<u8>,
    pub folder_id: Option<FolderId>,
    pub name: String,
    pub username: String,
    pub url: String,
    pub description: String,
    pub one_time_code: bool,
    pub fields: Vec<String>,
    pub shown_fields: Vec<(String, String)>,
    pub password_label: String,
    pub tile_color: String,
    pub tile_icon: String,
    pub tile_image_id: String,
    pub sign_in: String,
    pub sign_in_name: String,
    pub sign_in_login: Option<ItemId>,
    pub archived_at: Option<i64>,
    pub archive_reason: String,
    pub archived_folder: Option<FolderId>,
    pub related: Vec<RelatedLink>,
}

impl Drop for CachedOverview {
    fn drop(&mut self) {
        self.name.zeroize();
        self.username.zeroize();
        self.url.zeroize();
        self.description.zeroize();
        for field in &mut self.fields {
            field.zeroize();
        }
        for (k, v) in &mut self.shown_fields {
            k.zeroize();
            v.zeroize();
        }
        self.password_label.zeroize();
        self.tile_color.zeroize();
        self.tile_icon.zeroize();
        self.tile_image_id.zeroize();
        self.sign_in.zeroize();
        self.sign_in_name.zeroize();
        self.archive_reason.zeroize();
        for link in &mut self.related {
            link.label.zeroize();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalAbilities {
    pub names_passwords: bool,
    pub tiles: bool,
    pub website_icons: bool,
    pub sign_in: bool,
    pub related: bool,
    pub archive: bool,
    pub avatars: bool,
}

enum HealthCache {
    Empty,
    Known(Instant, Health),
    Unreachable(Instant, String),
}

pub struct Vault {
    path: PathBuf,
    profile: Tracked,
    keys: AccountKeys,
    connection: Connection,
    /// Reference count of nested multi-step operations coalescing disk writes (`with_coalesced_save`).
    defer_saves: u32,
    /// The tags of the lists the last sync got, and how many changes the profile had
    /// then: they're sent only while it has had none since, so a list kept because the
    /// server says it's the same is the one the tag was given for.
    tags: SyncTags,
    tags_at: Option<u64>,
    /// What the server said this device sees, for waiting on it (see `ChangeWait`). Kept
    /// only while unlocked.
    views: Arc<Mutex<Views>>,
    /// The app waits for changes (`will_wait_for_changes`): a sync with no view yet takes
    /// the server's first, so the first wait goes on from it.
    takes_view: bool,
    /// How many changes the profile had when it last held every retired keys' list its
    /// directory calls for (see `fetch_signed_before`).
    signed_before_complete: Option<u64>,
    /// Retired `(UserId, revision)` pairs for which the server answered 404 (pre-0.32.0
    /// retirements), remembered in memory so idle syncs don't re-query them.
    missing_retired_lists: HashSet<(UserId, u32)>,
    /// Profile change watermarks for `sign_members_from_before` and
    /// `sign_item_entries_from_before`.
    signed_members_at: Option<u64>,
    signed_items_at: Option<u64>,
    /// Profile `(changes, recovered_personal_keys.len())` watermark when no own items remain
    /// under earlier personal keys.
    legacy_personal_checked: Option<(u64, usize)>,
    /// Unwrapped `recovered_personal_keys`, kept strictly in memory while unlocked.
    recovered_keys_cache: Mutex<Option<(usize, Key32, Vec<PersonalKey>)>>,
    /// Unwrapped folder keys & names, kept strictly in memory while unlocked.
    folder_cache: Mutex<HashMap<FolderId, Arc<CachedFolder>>>,
    /// Decrypted item overview summaries, kept strictly in memory while unlocked.
    overview_cache: Mutex<HashMap<ItemId, Arc<CachedOverview>>>,
    /// The server stores this build's item format; checked before the first save.
    server_takes_items: bool,
    /// Whether the server saves several logins in one request (0.19.0 and later), once
    /// an import has asked.
    server_takes_batches: Option<bool>,
    /// Whether the server deletes several logins for good in one request (0.23.0 and
    /// later), once asked.
    server_purges_batches: Option<bool>,
    /// Whether the server keeps personal settings (0.24.0 and later), once a sync or a
    /// save has asked.
    server_keeps_settings: Option<bool>,
    /// Whether the server keeps the owner's signature on removals (0.32.0 and later), once
    /// the owner's app has asked it to keep one from before.
    server_keeps_removals: Option<bool>,
    /// Whether the server keeps devices' copies of what they've seen (0.33.0 and later),
    /// once known in this run.
    server_keeps_seen: Option<bool>,
    /// When this run last kept a copy of what this device has seen on the server.
    seen_copy_at: Option<Instant>,
    /// When this run last gave the server this device's check token, or tried to (see
    /// `give_watch_token`).
    watch_tried: Option<Instant>,
    /// How many requests this vault has made through `call`.
    requests: u64,
    /// When a sync last finished, with the profile's changes and `requests` then: while
    /// neither has moved, for `SYNCED_JUST_NOW`, an action's first sync has nothing to add
    /// (see `sync_first`).
    synced: Option<(u64, u64, Instant)>,
    /// Password Health's verdict on each login's password, weak or not, for the version
    /// it was given for: a digest of that version's signature. Never the password.
    health_scores: HashMap<ItemId, ([u8; 32], bool)>,
    /// The server's health, and when it was asked (see `server_health`).
    health: RefCell<HealthCache>,
    /// What the server says it keeps signed (see `membership_level`), once asked.
    server_membership: Option<u8>,
    /// Whether an author could save into a folder, by its signed roles, while a sync
    /// applies logins (see `apply_item`).
    could_save: HashMap<(FolderId, UserId), Option<bool>>,
    /// The keys of the groups this account is in, from the profile.
    groups: GroupKeyring,
    /// A change of this account's Recovery Kit, as this run knows it.
    kit: kit_change::KitRun,
    /// Login histories fetched this session, by login, newest first; kept encrypted,
    /// bounded to `MAX_HISTORY_CACHED`.
    history: HashMap<ItemId, Vec<EncryptedItem>>,
    history_order: VecDeque<ItemId>,
    /// A device being added from this one: the transfer's id and token.
    adding_device: Option<(String, String)>,
    /// The last version of each recently deleted login fetched this session; encrypted.
    deleted: HashMap<ItemId, EncryptedItem>,
}

/// The profile, and whether it has changed since it was last written. Every change goes
/// through `DerefMut`, which marks it, so `Vault::save` writes only after one: a sync that
/// brings nothing new doesn't rewrite the whole file, about 1 KB per login. Reading
/// doesn't mark it, so code that only might change something reads first.
struct Tracked {
    profile: Profile,
    changed: bool,
    /// How many times it was changed, written or not: a sync that fetched while the vault
    /// was free checks nothing changed it meanwhile.
    changes: u64,
    /// How many times user-visible data (anything other than `cursor`, `seen_copy`, and
    /// `watch_token`) changed, so `SyncSummary::changed` stays false on idle/echo syncs.
    data_changes: u64,
}

impl Tracked {
    /// Sets one of the profile's fields, marking it changed only if the value differs.
    fn replace<T: PartialEq>(&mut self, field: fn(&mut Profile) -> &mut T, value: T) {
        let slot = field(&mut self.profile);
        if *slot != value {
            *slot = value;
            self.changed = true;
            self.changes += 1;
            self.data_changes += 1;
        }
    }

    /// Sets an internal sync-housekeeping field (`cursor`, `seen_copy`, `watch_token`)
    /// without marking user-visible vault contents as changed.
    fn replace_housekeeping<T: PartialEq>(&mut self, field: fn(&mut Profile) -> &mut T, value: T) {
        let slot = field(&mut self.profile);
        if *slot != value {
            *slot = value;
            self.changed = true;
            self.changes += 1;
        }
    }

    /// Takes the server's directory, if it isn't the one the profile has.
    fn take_directory(&mut self, entries: Vec<DirectoryEntry>) {
        if self.profile.directory != entries {
            self.set_directory(entries);
        }
    }
}

impl std::ops::Deref for Tracked {
    type Target = Profile;

    fn deref(&self) -> &Profile {
        &self.profile
    }
}

impl std::ops::DerefMut for Tracked {
    fn deref_mut(&mut self) -> &mut Profile {
        self.changed = true;
        self.changes += 1;
        self.data_changes += 1;
        &mut self.profile
    }
}

impl Vault {
    /// Unlocks an enrolled device's vault. Doesn't touch the network.
    pub fn open(
        path: &Path,
        secret: &AccountSecret,
        signer: Arc<dyn DeviceSigner>,
    ) -> Result<Self> {
        let profile = Profile::load(path)?;
        let keys = AccountKeys::derive(secret);
        Ok(Self {
            path: path.to_owned(),
            groups: profile.group_keyring(&keys),
            connection: Connection::new(&profile.server, profile.device_id, signer),
            defer_saves: 0,
            tags: SyncTags::default(),
            tags_at: None,
            takes_view: false,
            views: Arc::default(),
            signed_before_complete: None,
            missing_retired_lists: HashSet::new(),
            signed_members_at: None,
            signed_items_at: None,
            legacy_personal_checked: None,
            recovered_keys_cache: Mutex::new(None),
            folder_cache: Mutex::new(HashMap::new()),
            overview_cache: Mutex::new(HashMap::new()),
            profile: Tracked {
                profile,
                changed: false,
                changes: 0,
                data_changes: 0,
            },
            keys,
            server_takes_items: false,
            server_takes_batches: None,
            server_purges_batches: None,
            server_keeps_settings: None,
            server_keeps_removals: None,
            server_keeps_seen: None,
            seen_copy_at: None,
            watch_tried: None,
            kit: kit_change::KitRun::default(),
            requests: 0,
            synced: None,
            health_scores: HashMap::new(),
            health: RefCell::new(HealthCache::Empty),
            server_membership: None,
            could_save: HashMap::new(),
            history: HashMap::new(),
            history_order: VecDeque::new(),
            adding_device: None,
            deleted: HashMap::new(),
        })
    }

    pub fn exists(path: &Path) -> bool {
        path.exists()
    }

    fn create(
        path: &Path,
        profile: Profile,
        keys: AccountKeys,
        signer: Arc<dyn DeviceSigner>,
    ) -> Result<Self> {
        let mut vault = Self {
            path: path.to_owned(),
            connection: Connection::new(&profile.server, profile.device_id, signer),
            defer_saves: 0,
            tags: SyncTags::default(),
            tags_at: None,
            takes_view: false,
            views: Arc::default(),
            signed_before_complete: None,
            missing_retired_lists: HashSet::new(),
            signed_members_at: None,
            signed_items_at: None,
            legacy_personal_checked: None,
            recovered_keys_cache: Mutex::new(None),
            folder_cache: Mutex::new(HashMap::new()),
            overview_cache: Mutex::new(HashMap::new()),
            profile: Tracked {
                profile,
                changed: true,
                changes: 0,
                data_changes: 0,
            },
            keys,
            server_takes_items: false,
            server_takes_batches: None,
            server_purges_batches: None,
            server_keeps_settings: None,
            server_keeps_removals: None,
            server_keeps_seen: None,
            seen_copy_at: None,
            watch_tried: None,
            kit: kit_change::KitRun::default(),
            requests: 0,
            synced: None,
            health_scores: HashMap::new(),
            health: RefCell::new(HealthCache::Empty),
            server_membership: None,
            could_save: HashMap::new(),
            history: HashMap::new(),
            history_order: VecDeque::new(),
            adding_device: None,
            deleted: HashMap::new(),
            groups: GroupKeyring::default(),
        };
        vault.save()?;
        Ok(vault)
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// Whether the server renews sessions without the device key, as far as this session
    /// has seen. A server from before 0.14.0 doesn't, so the device signs in with its key
    /// each time a session ends, every 15 minutes.
    pub fn server_renews_sessions(&self) -> bool {
        self.connection.server_renews
    }

    pub fn whoami(&self) -> Whoami {
        let me = self
            .profile
            .directory
            .iter()
            .find(|entry| entry.user_id == self.profile.user_id);
        Whoami {
            name: self.profile.name.clone(),
            user_id: self.profile.user_id,
            fingerprint: self.keys.public().fingerprint(),
            server: self.profile.server.clone(),
            is_owner: self.profile.user_id == OWNER,
            owner_fingerprint: self.profile.owner.fingerprint(),
            escrow: self.escrow_on(),
            recovering: me.is_some_and(|entry| entry.recovering && !entry.kit_change),
            private_connection: private_connection(&self.profile.server),
        }
    }

    /// Pulls feed pages until caught up, then saves. Every item must be signed by an
    /// author the owner approved; anything else is dropped. Apps that open logins while
    /// a sync waits on the server do its three steps themselves (see `SyncFetch`).
    pub fn sync(&mut self) -> Result<SyncSummary> {
        let mut fetch = self.begin_sync();
        fetch.fetch();
        self.finish_sync(fetch)
    }

    /// Starts a sync: what its fetch needs, with a copy of the connection, so the vault
    /// can be left free while it runs (see `SyncFetch`).
    pub fn begin_sync(&self) -> SyncFetch {
        if matches!(&*self.health.borrow(), HealthCache::Unreachable(..)) {
            *self.health.borrow_mut() = HealthCache::Empty;
        }
        let view = self.views().answered.clone();
        SyncFetch {
            takes_view: self.takes_view && view.is_none(),
            connection: self.connection.clone(),
            connection_generation: self.connection.generation,
            changes: self.profile.changes,
            cursor: self.profile.cursor,
            tags: match self.tags_at {
                Some(at) if at == self.profile.changes => self.tags.clone(),
                _ => SyncTags::default(),
            },
            view,
            fetched: Fetched::default(),
            began: Instant::now(),
        }
    }

    /// Says the app will wait on the server for changes after its syncs (see `ChangeWait`):
    /// a sync then takes what the server has before fetching, if no wait has said yet, so
    /// the first wait goes on from it rather than answering at once that something changed
    /// and calling for the same sync again. One more request, the first time.
    pub fn will_wait_for_changes(&mut self) {
        self.takes_view = true;
    }

    /// Starts waiting on the server for changes (see `ChangeWait`), renewing a session half
    /// over first, as a sync would, so waiting for hours doesn't end it. Without a session
    /// that still works, the wait says to sync, which signs in again.
    pub fn begin_wait(&mut self) -> ChangeWait {
        let step = |connection: &Connection| {
            connection
                .session
                .map(|session| session.step(Instant::now()))
        };
        if step(&self.connection) == Some(SessionStep::Renew) {
            self.connection.renew();
        }
        let usable = matches!(
            step(&self.connection),
            Some(SessionStep::Use | SessionStep::Renew)
        );
        ChangeWait {
            client: usable.then(|| self.connection.client.clone()),
            cursor: self.profile.cursor,
            views: self.views.clone(),
        }
    }

    fn views(&self) -> std::sync::MutexGuard<'_, Views> {
        self.views
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Takes in what a sync's fetch brought, then does what it calls for: new keys,
    /// approvals, and what people who recovered are waiting for, which may ask the server
    /// more. If the vault changed while it fetched (a login saved, say), what came back
    /// may be from before that, so it fetches again here instead.
    pub fn finish_sync(&mut self, fetch: SyncFetch) -> Result<SyncSummary> {
        self.with_coalesced_save(|vault| vault.finish_sync_inner(fetch))
    }

    fn finish_sync_inner(&mut self, fetch: SyncFetch) -> Result<SyncSummary> {
        let mut summary = SyncSummary::default();
        let data_before = self.profile.data_changes;
        let kit_before = self.kit_change();
        let began = fetch.began;
        // While a change of this account's kit started here waits: copies for the new keys
        // of what this sync may take away.
        self.prepare_kit_restores();
        let (mut folders, mut groups, mut duties) = self.take_fetched(fetch, &mut summary)?;
        // Removals from before they were signed get the owner's signature.
        self.sign_removals_from_before();
        // Groups and folders still naming someone the owner signed out of the team get a
        // new key from this app if it manages them, whether the server asks or not.
        for group_id in self.groups_naming_removed() {
            if !groups.contains(&group_id) {
                groups.push(group_id);
            }
        }
        // If it doesn't work out, they stay waiting: the next sync tries again, and the
        // owner can still approve them by comparing fingerprints, which says what's wrong.
        summary.approved = self.approve_invited().unwrap_or_default();
        // Changes to the settings made here while the server couldn't be reached, or before
        // it kept them. If it doesn't work out, the next sync tries again.
        if self.server_keeps_settings == Some(true) && self.profile.settings.unsaved.is_some() {
            let _ = self.save_settings();
        }
        self.sign_members_from_before();
        self.sign_item_entries_from_before();
        // Someone left these groups: give each a new key first, as folders shared with them
        // wait for it.
        if !groups.is_empty() {
            for group_id in groups {
                match self.rekey_group(group_id) {
                    Ok(()) => summary.rekeyed += 1,
                    Err(error) => summary.rekey_problems.push(format!("{error:#}")),
                }
            }
            (folders, _, duties) = self.pull(&mut summary)?;
        }
        for folder_id in self.folders_naming_removed() {
            if !folders.contains(&folder_id) {
                folders.push(folder_id);
            }
        }
        let rekeyed = self.rekey_folders(folders, &mut summary);
        // This account's own folders came back from escrow after a recovery: take them,
        // give them new keys too, as the lost device had the old ones, and put those in
        // escrow.
        if self.do_recovery_duties(duties, &rekeyed, &mut summary) {
            let (folders, _, duties) = self.pull(&mut summary)?;
            let rekeyed = self.rekey_folders(folders, &mut summary);
            self.put_folders_in_escrow(duties.escrow_folders, &rekeyed, &mut summary);
        }
        // A change of this account's kit started here: done once approved, or its wait is
        // over. Then what moved to the new keys comes in, and gets new keys itself.
        self.progress_kit_change(began, &mut summary);
        if !summary.kit_changed {
            // Any not given to the new keys yet, after an earlier one.
            self.give_kit_restores(&mut summary);
        }
        if summary.kit_changed {
            let (folders, _, duties) = self.pull(&mut summary)?;
            let rekeyed = self.rekey_folders(folders, &mut summary);
            self.do_recovery_duties(duties, &rekeyed, &mut summary);
        }
        // This account's picture, signed with its new keys now the directory lists them.
        self.sign_avatar_again();
        self.keep_seen_copy();
        self.note_kit_change(&summary);
        let now = Instant::now();
        if watch_due(self.watch_tried, self.profile.watch_token.is_some(), now) {
            self.watch_tried = Some(now);
            self.give_watch_token();
        }
        self.synced = Some((self.profile.changes, self.requests, Instant::now()));
        summary.kit_devices = self.kit_devices();
        // Moved to new keys in this sync, or in one that failed afterwards: said once.
        if self.kit_change_untold() {
            summary.kit_changed = true;
        }
        summary.changed = self.profile.data_changes != data_before
            || self.kit_change() != kit_before
            || summary.kit_changed
            || summary.kit_change_ended
            || summary.rekeyed > 0
            || summary.restored > 0
            || !summary.approved.is_empty();
        Ok(summary)
    }

    /// An action's sync before it changes anything: a sync, unless one has just finished
    /// and this vault has neither changed nor asked the server anything since, as when an
    /// app syncs with the vault free and then runs the action (see `SYNCED_JUST_NOW`). The
    /// action then holds the vault only for its own requests, so copying a password
    /// meanwhile doesn't wait for the sync as well.
    fn sync_first(&mut self) -> Result<()> {
        let fresh = self.synced.is_some_and(|(changes, requests, at)| {
            changes == self.profile.changes
                && requests == self.requests
                && at.elapsed() < SYNCED_JUST_NOW
        });
        if !fresh {
            self.sync()?;
        }
        Ok(())
    }

    /// Keeps a copy of what this device has seen on the server, for a device of this
    /// account set up from the Recovery Kit to start from (see
    /// `keystead_core::handover::SeenCopy`): when it has changed, and at most once an hour
    /// as it may be large. If it doesn't work out, a later sync tries again.
    fn keep_seen_copy(&mut self) {
        if self.server_keeps_seen == Some(false)
            || self
                .seen_copy_at
                .is_some_and(|at| at.elapsed() < SEEN_COPY_EVERY)
        {
            return;
        }
        let Ok((handover, json)) = self.handover_json() else {
            return;
        };
        let digest = Bytes(Sha256::digest(&json).to_vec());
        if self.profile.seen_copy.as_ref() == Some(&digest) {
            return;
        }
        let (me, device) = (self.profile.user_id, self.profile.device_id);
        let Ok(copy) = handover.seal_copy(&self.keys, me, device) else {
            return;
        };
        match self.call(|client| client.put::<_, ()>("/v1/devices/seen", &copy)) {
            Ok(Ok(())) => {
                self.server_keeps_seen = Some(true);
                self.seen_copy_at = Some(Instant::now());
                self.profile
                    .replace_housekeeping(|profile| &mut profile.seen_copy, Some(digest));
                let _ = self.save();
            }
            Ok(Err(Failure::Status {
                code: 404 | 405, ..
            })) => self.server_keeps_seen = Some(false),
            _ => {}
        }
    }

    /// Signs whom logins are shared with directly, where this account manages them apart
    /// from their entries: as their owner, or a manager of their folder. A login shared
    /// before 0.32.0 gets its first entry, naming whom the server lists, its word taken
    /// that once. One whose latest entry doesn't trace back to anyone who manages it where
    /// it is now, as after it moved, gets the next, changing nothing. If it doesn't work
    /// out, the next sync tries again.
    fn sign_item_entries_from_before(&mut self) {
        if self.signed_items_at == Some(self.profile.changes) {
            return;
        }
        if !self.item_roles().unwrap_or(false) {
            return;
        }
        let due: Vec<EncryptedItem> = self
            .profile
            .items
            .values()
            .filter(|item| self.item_entry_due(item))
            .cloned()
            .collect();
        let mut all_ok = true;
        let _ = self.with_coalesced_save(|vault| {
            for item in due {
                if vault.sign_item_entry(&item).is_err() {
                    all_ok = false;
                }
            }
            Ok(())
        });
        if all_ok {
            self.signed_items_at = Some(self.profile.changes);
        }
    }

    /// `sign_item_entries_from_before` for one login.
    fn sign_item_entry_if_due(&mut self, item_id: ItemId) {
        if !self.item_roles().unwrap_or(false) {
            return;
        }
        if let Some(item) = self
            .profile
            .items
            .get(&item_id)
            .filter(|item| self.item_entry_due(item))
            .cloned()
        {
            let _ = self.sign_item_entry(&item);
        }
    }

    /// Whether this account should sign for whom a login is shared with: it manages the
    /// login apart from its entries, and it's shared directly without any, or its entries
    /// don't trace back to anyone who manages it where it is now.
    fn item_entry_due(&self, item: &EncryptedItem) -> bool {
        let profile = &*self.profile;
        let entries = profile
            .item_entries
            .get(&item.id)
            .filter(|entries| !entries.is_empty());
        let shared = !item.keys.people.is_empty() || !item.keys.groups.is_empty();
        !item.deleted
            && (entries.is_some() || shared)
            && profile.manages_at(item, profile.user_id) == Some(true)
            && entries
                .is_none_or(|entries| profile.item_entries_check(entries, item) == Some(false))
    }

    /// Signs a login's next entry as `sign_item_entries_from_before` says.
    fn sign_item_entry(&mut self, item: &EncryptedItem) -> Result<()> {
        let mut entry = self.item_entry_base(item)?;
        entry.sign(self.profile.user_id, &self.keys);
        let path = format!("/v1/items/{}/entries", item.id);
        let request = ItemEntryRequest {
            entry: entry.clone(),
        };
        let () = self.call(|client| client.put(&path, &request))??;
        self.keep_item_entry(entry);
        self.save()
    }

    /// Groups this account manages whose latest signed entry still lists someone whose
    /// removal from the team the owner signed.
    fn groups_naming_removed(&self) -> Vec<GroupId> {
        let me = self.profile.user_id;
        self.profile
            .team_groups
            .iter()
            .filter_map(|info| {
                let latest = self.profile.verify_group(&info.entries).ok()?;
                let named = latest.members.as_ref()?;
                (latest.managers.contains(&me)
                    && self.profile.groups.contains_key(&latest.group_id)
                    && named
                        .iter()
                        .any(|user| self.profile.removals.contains(user)))
                .then_some(latest.group_id)
            })
            .collect()
    }

    /// Folders this account manages whose latest signed entry still lists someone whose
    /// removal from the team the owner signed. Not one shared with a group that's waiting
    /// for its own new key: the server takes the folder's only after.
    fn folders_naming_removed(&self) -> Vec<FolderId> {
        let me = self.profile.user_id;
        let waiting = |group: &GroupId| {
            self.profile.team_groups.iter().any(|info| {
                info.needs_rekey && info.entries.first().is_some_and(|e| e.group_id == *group)
            })
        };
        self.profile
            .folders
            .iter()
            .filter_map(|(&folder_id, record)| {
                let latest = record.entries.last()?;
                let manages = latest
                    .role_of(me, |group, user| self.profile.in_group(group, user, true))
                    == Some(Role::Manage);
                let names = latest
                    .members
                    .iter()
                    .any(|user| self.profile.removals.contains(user));
                (manages && names && !latest.groups.iter().any(waiting)).then_some(folder_id)
            })
            .collect()
    }

    /// As the team's owner: signs the removals made before removals were signed, with the
    /// list of what the server holds that they signed, so every app can hold on to them. A
    /// server that can't keep them (before 0.32.0) isn't asked again this session; any
    /// other failure waits for the next sync.
    fn sign_removals_from_before(&mut self) {
        if self.profile.user_id != OWNER || self.server_keeps_removals == Some(false) {
            return;
        }
        let unsigned: Vec<UserId> = self
            .profile
            .directory
            .iter()
            .filter(|entry| {
                entry.removed
                    && entry.user_id != OWNER
                    && !entry
                        .removal_verifies_checked(self.profile.owner_keys(), &self.profile.checked)
            })
            .map(|entry| entry.user_id)
            .collect();
        for user in unsigned {
            let path = format!("/v1/users/{user}/removal");
            let listed = match self.call(|client| client.get::<Removal>(&path, &[])) {
                Ok(Ok(removal)) => removal.signed,
                Ok(Err(Failure::Status {
                    code: 404 | 405, ..
                })) => {
                    self.server_keeps_removals = Some(false);
                    return;
                }
                _ => return,
            };
            let (removal, signed_before) = self.removal_of(user, listed);
            let request = SignedRemoval {
                removal,
                signed_before,
            };
            match self.call(|client| client.put::<_, ()>(&path, &request)) {
                // Kept here at once, as when removing someone, not only from the next sync.
                Ok(Ok(())) => {
                    self.server_keeps_removals = Some(true);
                    self.profile.removals.insert(user);
                    let _ = self.profile.add_signed_before(request.signed_before);
                    self.profile.invalidate_cache();
                    let _ = self.save();
                }
                Ok(Err(Failure::Status {
                    code: 404 | 405, ..
                })) => {
                    self.server_keeps_removals = Some(false);
                    return;
                }
                _ => return,
            }
        }
    }

    /// Someone lost access to these folders: gives each a new key, so what's saved from now
    /// on is out of their reach. If it fails, the next sync asks again. Returns the folders
    /// that got one.
    fn rekey_folders(
        &mut self,
        folders: Vec<FolderId>,
        summary: &mut SyncSummary,
    ) -> Vec<FolderId> {
        let mut rekeyed = Vec::new();
        for folder_id in folders {
            match self.rekey(folder_id) {
                Ok(()) => {
                    summary.rekeyed += 1;
                    rekeyed.push(folder_id);
                }
                Err(error) => summary.rekey_problems.push(format!("{error:#}")),
            }
        }
        rekeyed
    }

    /// The directory, the team's groups, and the feed until caught up; then saves. Returns
    /// the folders and groups this account should give new keys, and what it should do for
    /// people who recovered.
    fn pull(
        &mut self,
        summary: &mut SyncSummary,
    ) -> Result<(Vec<FolderId>, Vec<GroupId>, RecoveryDuties)> {
        let mut fetch = self.begin_sync();
        fetch.fetch();
        self.take_fetched(fetch, summary)
    }

    /// Takes the fetch's connection if the vault's didn't move on meanwhile, and takes in
    /// what it brought, unless something changed the profile meanwhile: then it pulls
    /// again, with the vault held.
    fn take_fetched(
        &mut self,
        fetch: SyncFetch,
        summary: &mut SyncSummary,
    ) -> Result<(Vec<FolderId>, Vec<GroupId>, RecoveryDuties)> {
        let SyncFetch {
            connection,
            connection_generation,
            changes,
            cursor: _,
            tags,
            view,
            takes_view: _,
            fetched,
            began: _,
        } = fetch;
        if self.connection.generation == connection_generation {
            self.connection = connection;
        }
        if self.profile.changes != changes {
            return self.pull(summary);
        }
        // Until this works out, the tags held are of lists the profile may no longer
        // have as they were.
        self.tags_at = None;
        let (pulled, tags) = self.apply_fetched(fetched, tags, summary)?;
        self.tags = tags;
        self.tags_at = Some(self.profile.changes);
        // Everything up to that answer is here now; the next wait goes on from it, and the
        // next sync too, if it was this one's own (see `SyncFetch::try_fetch`).
        if view.is_some() {
            let mut views = self.views();
            if views.answered.is_none() {
                views.answered.clone_from(&view);
            }
            views.synced = view;
        }
        Ok(pulled)
    }

    /// Takes in a fetch's directory, groups, passwords to change and feed pages, in that
    /// order, then saves. A list the server says is the same as the one the profile has
    /// stays. If the fetch stopped partway, what came before is taken in and what stopped
    /// it is the error, as when each was taken in as it came. Returns the tags of the
    /// lists the profile now has.
    #[allow(clippy::type_complexity)]
    fn apply_fetched(
        &mut self,
        fetched: Fetched,
        mut tags: SyncTags,
        summary: &mut SyncSummary,
    ) -> Result<((Vec<FolderId>, Vec<GroupId>, RecoveryDuties), SyncTags)> {
        let Fetched {
            directory,
            groups,
            exposures,
            settings,
            avatars,
            mut pages,
            failure,
        } = fetched;
        let Some(directory) = directory else {
            return Err(failure.unwrap_or_else(|| anyhow::anyhow!("the sync fetched nothing")));
        };
        // Each list replaces the profile's only if it differs, so a sync that brings
        // nothing new leaves the profile as it was, and `save` doesn't write it.
        if let Fresh::Changed { value, tag } = directory {
            // The owner's new keys, if they changed their kit, before anything is checked
            // against them.
            self.follow_owner(&value)?;
            // A change of this account's kit approved just now: moved to the new keys while
            // the profile still has everything the old ones open.
            self.switch_if_approved(&value, summary);
            self.profile.take_directory(value);
            tags.directory = tag;
        }
        self.fetch_signed_before()?;
        self.could_save.clear();
        match groups {
            Some(Fresh::Changed {
                value: Some(groups),
                tag,
            }) => {
                let listed = self.newest_groups(groups.groups, summary);
                self.profile
                    .replace(|profile| &mut profile.team_groups, listed);
                self.profile
                    .replace(|profile| &mut profile.former_groups, groups.former);
                tags.groups = tag;
            }
            // No groups on this server: one before 0.4.0, which never had any, so the
            // list is empty already. A newer one saying so (a broken or lying one) leaves
            // the groups as they were, so a save doesn't drop their copies of a login.
            Some(Fresh::Changed { value: None, .. }) => tags.groups = None,
            Some(Fresh::Same) | None => {}
        }
        if let Some(Fresh::Changed { value, tag }) = exposures {
            self.profile
                .replace(|profile| &mut profile.exposures, value);
            tags.exposures = tag;
        }
        match settings {
            Some(Fresh::Changed {
                value: Some(settings),
                tag,
            }) => {
                self.take_settings(settings)?;
                tags.settings = tag;
            }
            Some(Fresh::Changed { value: None, .. }) => {
                self.server_keeps_settings = Some(false);
                tags.settings = None;
            }
            Some(Fresh::Same) => {
                self.server_keeps_settings = Some(true);
            }
            None => {}
        }
        if let Some(Fresh::Changed {
            value: Some(avatars),
            tag,
        }) = avatars
        {
            self.take_avatars(avatars);
            tags.avatars = tag;
        }
        // Whom logins are shared with comes with the roles, on the last page. It's taken in
        // first, as the logins before it may be by people it makes editors.
        if let Some(roles) = pages
            .last_mut()
            .filter(|page| !page.more)
            .and_then(|page| page.roles.as_mut())
        {
            let folders = std::mem::take(&mut roles.folder_entries);
            self.take_outside_folders(folders, summary);
            let entries = std::mem::take(&mut roles.item_entries);
            self.take_item_entries(entries, summary);
        }
        let mut last = None;
        for page in pages {
            summary.received += page.entries.len();
            // A server on 0.17.0 or later answers with a lower cursor if its change
            // numbers went back; from there on it sends what changes, as usual.
            summary.server_went_back |= page.cursor < self.profile.cursor;
            for entry in page.entries {
                self.apply_entry(entry, summary);
            }
            self.profile
                .replace_housekeeping(|profile| &mut profile.cursor, page.cursor);
            if !page.more {
                // Left out when the tag sent says this device has them already.
                tags.roles = page.roles_tag;
                if page.roles.is_some() {
                    self.profile
                        .replace(|profile| &mut profile.roles, page.roles);
                }
                let duties = RecoveryDuties {
                    restore: page.restore,
                    recovered_key: page.recovered_key,
                    escrow_needed: page.escrow_needed,
                    escrow_folders: page.escrow_folders,
                };
                // Devices added with the kit, as the server lists them now; what this
                // device was told about and the server no longer lists is forgotten.
                let listed: BTreeSet<DeviceId> = page
                    .kit_devices
                    .iter()
                    .map(|device| device.device_id)
                    .collect();
                // Through `replace`, so a sync that changes nothing writes nothing.
                let known = self
                    .profile
                    .kit_devices_known
                    .intersection(&listed)
                    .copied()
                    .collect();
                self.profile
                    .replace(|profile| &mut profile.kit_devices_known, known);
                self.profile
                    .replace(|profile| &mut profile.kit_devices, page.kit_devices);
                self.kit.heard(page.key_change, page.owner_change);
                last = Some((page.rekey_needed, page.group_rekey_needed, duties));
            }
        }
        if let Some(error) = failure {
            return Err(error);
        }
        self.prune_outside_folders();
        let last = last.context("the server never sent the feed's last page")?;
        self.save()?;
        Ok((last, tags))
    }

    /// Everyone on the server, and whether the pinned owner approved them.
    pub fn users(&mut self) -> Result<Vec<UserRow>> {
        let directory: Directory = self.call(|client| client.get("/v1/directory", &[]))??;
        self.follow_owner(&directory.entries)?;
        self.profile.take_directory(directory.entries);
        self.save()?;
        // As after a sync: whoever is left waits for the next try, or for the owner.
        let _ = self.approve_invited();
        Ok(self.known_users())
    }

    /// Everyone as of the last sync or [`Vault::users`], without asking the server.
    pub fn known_users(&self) -> Vec<UserRow> {
        self.profile
            .directory
            .iter()
            .map(|entry| UserRow {
                user_id: entry.user_id,
                name: entry.name.clone(),
                approved: self.profile.trusted_entry(entry.user_id) == Some(entry),
                is_owner: entry.user_id == OWNER,
                removed: self.profile.is_removed(entry.user_id),
                fingerprint: entry.keys.fingerprint(),
                escrow: entry.consented_to_escrow_checked(&self.profile.checked),
                recovering: entry.recovering,
                kit_change: entry.recovering && entry.kit_change,
                keys_replaced: entry.revision > 0,
                invite_mismatch: self.invite_mismatch(entry),
                avatar_id: self
                    .avatar_slice(entry.user_id)
                    .map(tile_image_id)
                    .unwrap_or_default(),
            })
            .collect()
    }

    /// Creates a single-use invite (owner only). On a server on 0.18.0 or later, its line
    /// carries a key made from a random nonce and `name`, so this app can approve whoever
    /// joins with it on its own (see [`Vault::approve_invited`]).
    pub fn invite(&mut self, name: &str) -> Result<InviteInfo> {
        let health: Health = self.server_health()?;
        let nonce = health.invite_keys.then(InviteKey::new_nonce);
        let request = InviteRequest {
            name: name.to_owned(),
            nonce: nonce.map(|nonce| Bytes(nonce.to_vec())),
        };
        let invite: Invite = self.call(|client| client.post("/v1/invites", &request))??;
        Ok(InviteInfo {
            server: self.profile.server.clone(),
            token: invite.token,
            owner_fingerprint: self.profile.owner.fingerprint(),
            key: nonce.map(|nonce| self.keys.invite_key(&nonce, name).encode()),
            expires_at: invite.expires_at,
        })
    }

    /// The invites nobody has used yet (owner only), oldest first, fetched fresh; `None`
    /// if the server is older than 0.16.0, whose invites don't run out and aren't listed.
    pub fn pending_invites(&mut self) -> Result<Option<Vec<PendingInvite>>> {
        match self.call(|client| client.get::<Invites>("/v1/invites", &[]))? {
            Ok(list) => Ok(Some(list.invites)),
            Err(Failure::Status {
                code: 404 | 405, ..
            }) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// Revokes an invite nobody has used (owner only): its line stops working at once.
    pub fn revoke_invite(&mut self, id: i64) -> Result<()> {
        let path = format!("/v1/invites/{id}");
        match self.call(|client| client.delete::<()>(&path))? {
            Ok(()) => Ok(()),
            Err(Failure::Status { code: 404, .. }) if self.pending_invites()?.is_some() => {
                bail!("that invite isn't waiting any more: it was used, revoked, or ran out")
            }
            Err(Failure::Status {
                code: 404 | 405, ..
            }) => bail!(NEEDS_0_16),
            Err(error) => Err(error.into()),
        }
    }

    /// Approves a user (owner only), but only if the fingerprint they read out matches. Only
    /// someone this app never saw approved: keys replaced in a recovery are approved with it.
    pub fn approve(&mut self, user: UserId, fingerprint: &str) -> Result<String> {
        let directory: Directory = self.call(|client| client.get("/v1/directory", &[]))??;
        self.profile.set_directory(directory.entries.clone());
        if self.profile.key_revisions.contains_key(&user) {
            bail!(
                "they're approved already. If the server shows them as waiting, don't approve \
                 them again: someone may have tampered with it."
            );
        }
        let shown = directory
            .entries
            .into_iter()
            .find(|entry| entry.user_id == user)
            .with_context(|| format!("no user {user}"))?;
        if !shown.keys.fingerprint_matches(fingerprint) {
            bail!(
                "that isn't the fingerprint of {}'s keys on the server. Check it with them \
                 again; if it still doesn't match, don't approve: the keys may have been \
                 swapped.",
                shown.name
            );
        }
        self.sign_approval(user, &shown.name, shown.keys)?;
        Ok(shown.name)
    }

    /// Approves, as the owner, everyone who joined with the key on an invite this owner
    /// made for them, and proved with it that the keys the server lists are theirs
    /// (0.18.0 and later). Anyone else waits for the owner to compare fingerprints, as
    /// before. Goes by the directory as last fetched, and fetches it again if it approved
    /// anyone. Returns their names.
    pub fn approve_invited(&mut self) -> Result<Vec<String>> {
        if self.profile.user_id != OWNER {
            return Ok(Vec::new());
        }
        let ready: Vec<DirectoryEntry> = self
            .profile
            .directory
            .iter()
            .filter(|entry| self.proven_by_invite(entry))
            .cloned()
            .collect();
        let mut approved = Vec::new();
        for entry in ready {
            self.sign_approval(entry.user_id, &entry.name, entry.keys)?;
            approved.push(entry.name);
        }
        if !approved.is_empty() {
            let directory: Directory = self.call(|client| client.get("/v1/directory", &[]))??;
            self.profile.set_directory(directory.entries);
            self.save()?;
        }
        Ok(approved)
    }

    /// Whether this owner's app may approve someone on its own: someone it never saw
    /// approved, at the keys they joined with, who proved them with the key of an invite
    /// this owner made for them under the name the server lists; and the only one listed
    /// with that invite, or with those keys, so a server can't pass one proof off twice.
    fn proven_by_invite(&self, entry: &DirectoryEntry) -> bool {
        let Some(invite) = &entry.invite else {
            return false;
        };
        entry.user_id != OWNER
            && !self.profile.is_removed(entry.user_id)
            && entry.revision == 0
            && !self.profile.key_revisions.contains_key(&entry.user_id)
            && self.profile.directory.iter().all(|other| {
                other.user_id == entry.user_id
                    || (other.keys != entry.keys
                        && other
                            .invite
                            .as_ref()
                            .is_none_or(|theirs| theirs.nonce != invite.nonce))
            })
            && invite.holds(&self.keys, entry)
    }

    /// For the owner: someone waiting who joined with an invite's key, but whose keys on
    /// the server it doesn't prove. The server may have swapped them: approve them only if
    /// the fingerprint they read out matches.
    fn invite_mismatch(&self, entry: &DirectoryEntry) -> bool {
        self.profile.user_id == OWNER
            && !self.profile.key_revisions.contains_key(&entry.user_id)
            && entry
                .invite
                .as_ref()
                .is_some_and(|invite| !invite.holds(&self.keys, entry))
    }

    /// Signs someone's first keys as the owner, at revision 0 whatever the server says,
    /// and sends the approval.
    fn sign_approval(&mut self, user: UserId, name: &str, keys: AccountPublicKeys) -> Result<()> {
        let mut entry = DirectoryEntry::new(user, name, keys);
        entry.approve(&self.keys);
        let request = ApprovalRequest {
            approval: entry.approval.clone().expect("just approved"),
        };
        let path = format!("/v1/users/{user}/approval");
        let () = self.call(|client| client.post(&path, &request))??;
        Ok(())
    }

    /// This account's devices, from the server.
    pub fn devices(&mut self) -> Result<Vec<DeviceRow>> {
        let list: DeviceList = match self.call(|client| client.get("/v1/devices", &[]))? {
            Ok(list) => list,
            Err(Failure::Status { code: 404, .. }) => bail!(NEEDS_0_2),
            Err(error) => return Err(error.into()),
        };
        Ok(list.devices.into_iter().map(DeviceRow::from).collect())
    }

    /// The account's other devices added with its Recovery Kit since this one was added,
    /// that this device hasn't been told about yet ([`Vault::dismiss_kit_device`]), from
    /// the last sync (0.38.0 and later). The kit's words alone add a device, with no other
    /// device asked, so whoever has them may have: apps say so until the person says it
    /// was them or removes it.
    pub fn kit_devices(&self) -> Vec<DeviceRow> {
        self.profile
            .kit_devices
            .iter()
            .filter(|device| !self.profile.kit_devices_known.contains(&device.device_id))
            .cloned()
            .map(DeviceRow::from)
            .collect()
    }

    /// Gives this device a check token, at its first sync after each unlock (0.39.0 and
    /// later servers), and hourly while no server has taken one (see `watch_due`): the one
    /// it has, so a server restored from a backup gets it back, or a new one. With it, the
    /// device asks while locked which of the account's devices were added with the Recovery
    /// Kit ([`kit_devices_while_locked`]), and nothing else. A server too old to take one,
    /// or one that can't be reached, is skipped quietly: the device then asks only while
    /// unlocked, as before.
    fn give_watch_token(&mut self) {
        let token = self.profile.watch_token.clone().unwrap_or_else(|| {
            Bytes::from(
                keystead_core::keys::AccountSecret::generate()
                    .as_bytes()
                    .to_vec(),
            )
        });
        let request = WatchTokenRequest {
            token: token.clone(),
        };
        if let Ok(Ok(())) = self.call(|client| client.put::<_, ()>("/v1/devices/watch", &request)) {
            self.profile
                .replace_housekeeping(|profile| &mut profile.watch_token, Some(token));
        }
    }

    /// The person says they added this device with the kit themselves: it's no longer
    /// shown in [`Vault::kit_devices`] on this device.
    pub fn dismiss_kit_device(&mut self, device: DeviceId) -> Result<()> {
        self.profile.kit_devices_known.insert(device);
        self.save()
    }

    /// Removes another of this account's devices, such as a lost one: it can't sign in
    /// any more. The device it runs on can't remove itself this way; see `sign_out`.
    pub fn remove_device(&mut self, device: DeviceId) -> Result<()> {
        let path = format!("/v1/devices/{device}");
        let () = self.call(|client| client.delete(&path))??;
        // Gone: nothing more to say about it, before the next sync too.
        if self
            .profile
            .kit_devices
            .iter()
            .any(|kit| kit.device_id == device)
        {
            self.profile
                .kit_devices
                .retain(|kit| kit.device_id != device);
        }
        self.removed_device(device);
        self.save()
    }

    /// Renames one of the account's devices, this one or another (0.46.0 and later
    /// servers). The server keeps the name as [`clean_device_name`] makes it, so returns
    /// that. A name only tells devices apart: nothing goes by it.
    pub fn rename_device(&mut self, device: DeviceId, name: &str) -> Result<String> {
        let name = clean_device_name(name);
        if name.is_empty() {
            bail!("a device needs a name");
        }
        let path = format!("/v1/devices/{device}/name");
        let request = DeviceNameRequest { name: name.clone() };
        match self.call(|client| client.put::<_, ()>(&path, &request))? {
            Ok(()) => {}
            Err(Failure::Status { code: 400, body }) => match body["error"].as_str() {
                Some(message) => bail!("{message}"),
                None => bail!("the server didn't take that name"),
            },
            Err(Failure::Status {
                code: 404 | 405, ..
            }) if !self.server_health()?.device_names => bail!(NEEDS_0_46_DEVICE_NAMES),
            Err(Failure::Status { code: 404, .. }) => {
                bail!("that device isn't on your account any more")
            }
            Err(error) => return Err(error.into()),
        }
        // Said with its new name where the kit added it, before the next sync too.
        if let Some(kit) = self
            .profile
            .kit_devices
            .iter_mut()
            .find(|kit| kit.device_id == device)
        {
            kit.name = name.clone();
            self.save()?;
        }
        Ok(name)
    }

    /// Signs this device out: the server forgets it, so its key can't sign in again, and
    /// the profile is deleted. Platform code then deletes the keys it keeps. Works offline
    /// too; then the server still lists the device until it's removed from another one.
    /// Returns why the server couldn't be told, if it couldn't. Don't use the vault
    /// afterwards.
    /// Gives this device the sign-in key `signer` holds, in place of the one it signs in
    /// with now (0.22.0 and later), as when the Mac app puts it behind the same password as
    /// the account. The account signs the new key, so a session alone couldn't. The new
    /// key signs once here first, so a key that can't sign is never registered; afterwards
    /// this device signs in with it.
    pub fn replace_device_key(&mut self, signer: Arc<dyn DeviceSigner>) -> Result<()> {
        let device_key = signer.public_key();
        let probe = b"keystead/device-key-check";
        device_key
            .verify(probe, signer.sign(probe)?.as_slice())
            .context("the new sign-in key didn't sign as it should")?;
        let message =
            device_key_message(self.profile.user_id, self.connection.device_id, &device_key);
        let request = ReplaceDeviceKeyRequest {
            device_key,
            signature: self.keys.sign(&message),
        };
        match self.call(|client| client.put::<_, ()>("/v1/devices/key", &request))? {
            Ok(()) => {}
            Err(Failure::Status {
                code: 404 | 405, ..
            }) => bail!(NEEDS_0_22_DEVICE_KEY),
            Err(error) => return Err(error.into()),
        }
        self.connection.signer = signer;
        // Signed in with the new key at once, so the next sign-in isn't the first. The
        // server has the new key whether or not this works (it's out of reach, say), so it
        // doesn't fail the swap: the caller must keep the new key either way, and the next
        // request signs in again.
        let _ = self.connection.sign_in();
        Ok(())
    }

    pub fn sign_out(&mut self) -> Result<Option<String>> {
        let not_told = match self.call(|client| client.post_empty::<()>("/v1/sign-out")) {
            Ok(Ok(())) => None,
            Ok(Err(Failure::Status { code: 404, .. })) => Some(NO_SIGN_OUT.to_owned()),
            Ok(Err(error)) => Some(error.to_string()),
            Err(error) => Some(format!("{error:#}")),
        };
        for candidate in [
            self.path.clone(),
            crate::profile::label_path(&self.path),
            crate::profile::avatars_path(&self.path),
        ] {
            match std::fs::remove_file(&candidate) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error).with_context(|| format!("deleting {}", candidate.display()));
                }
                _ => {}
            }
        }
        self.connection.forget();
        Ok(not_told)
    }

    pub fn create_folder(&mut self, name: &str) -> Result<FolderId> {
        let folder_id = FolderId::random();
        let key = FolderKey::generate();
        let record = FolderRecord {
            info: FolderInfo {
                name: name.to_owned(),
            }
            .seal(folder_id, &key)?,
            wrapped_key: self.keys.public().wrap_folder_key(&key, folder_id)?,
            generation: 0,
            chain: Vec::new(),
            via_group: None,
            entries: Vec::new(),
        };
        let mut record = record;
        if self.membership()? {
            let me = self.profile.user_id;
            let mut entry = FolderEntry::first(folder_id, 0, &key, vec![me], Vec::new());
            if self.signed_roles()? {
                entry = entry.with_roles(|_| Role::Manage, |_| Role::Manage);
            }
            entry.sign(me, &self.keys);
            record.entries.push(entry);
        }
        let request = CreateFolderRequest {
            folder_id,
            info: record.info.clone(),
            wrapped_key: record.wrapped_key.clone(),
            entry: record.entries.first().cloned(),
        };
        let () = self.call(|client| client.post("/v1/folders", &request))??;
        self.profile.folders.insert(folder_id, record);
        self.profile.invalidate_cache();
        self.pin_folder(folder_id);
        self.save()?;
        Ok(folder_id)
    }

    /// Makes a level a folder, yours, if it isn't one (see `folder_or_level`): to share,
    /// rename or delete it as one.
    pub fn make_folder(&mut self, name: &str) -> Result<()> {
        self.sync_first()?;
        self.folder_or_level(name)?;
        Ok(())
    }

    /// The folder named `name`, made first if it's a level that isn't a folder: one apps show
    /// because folders are inside it ("Clients" for "Clients / Acme"), as imports before
    /// 0.23.0 left. Made only for you, as any new folder is, when something goes in it.
    fn folder_or_level(&mut self, name: &str) -> Result<FolderId> {
        let folders = self.folders()?;
        let prefix = format!("{name}{FOLDER_SEPARATOR}");
        if !folders.iter().any(|folder| folder == name)
            && folders.iter().any(|folder| folder.starts_with(&prefix))
        {
            return self.create_folder(name);
        }
        self.find_folder_cached(name)
    }

    /// Creates a folder inside another: named "Parent / Name", which apps show nested.
    /// Each folder keeps its own sharing; with `share_like_parent` the new one starts out
    /// shared with the same people and groups as its parent, in the same roles. Returns its
    /// full name, who it was shared with, and anyone it couldn't be shared with, and why.
    pub fn create_folder_inside(
        &mut self,
        parent: &str,
        name: &str,
        share_like_parent: bool,
    ) -> Result<NewFolder> {
        let name = name.trim();
        if name.is_empty() {
            bail!("a folder needs a name");
        }
        self.sync_first()?;
        self.folder_or_level(parent)?;
        let full = format!("{parent}{FOLDER_SEPARATOR}{name}");
        if self.folders()?.contains(&full) {
            bail!("there's already a folder named {full:?}");
        }
        let (members, groups) = if share_like_parent {
            self.folder_sharing(parent)?
        } else {
            (Vec::new(), Vec::new())
        };
        self.create_folder(&full)?;
        let mut created = NewFolder {
            name: full.clone(),
            ..NewFolder::default()
        };
        for member in members.iter().filter(|member| !member.me) {
            match self.share_folder(&full, member.user_id, member.role) {
                Ok(name) => created.shared_with.push(name),
                Err(error) => created.problems.push(format!("{}: {error:#}", member.name)),
            }
        }
        for group in groups {
            match self.share_folder_with_group(&full, &group.name, group.role) {
                Ok(name) => created.shared_with.push(format!("{name} (group)")),
                Err(error) => created
                    .problems
                    .push(format!("{} (group): {error:#}", group.name)),
            }
        }
        Ok(created)
    }

    /// Renames a folder, and the folders inside it that this account manages ("Old /
    /// Databases" becomes "New / Databases"); the others keep their names. A folder's name
    /// is sealed with its key, so each gets a new key with its new name, which reaches every
    /// device the way new keys do. Managers only.
    pub fn rename_folder(&mut self, folder: &str, name: &str) -> Result<RenamedFolder> {
        let name = name.trim();
        if name.is_empty() {
            bail!("a folder needs a name");
        }
        self.sync_first()?;
        let folder_id = self.find_folder_cached(folder)?;
        if self.profile.folder_role(folder_id) != Role::Manage {
            bail!("you need manage access to rename {folder:?}");
        }
        if name == folder {
            bail!("it's already named {name:?}");
        }
        let names = self
            .profile
            .folders
            .keys()
            .map(|&id| Ok((id, self.cached_folder_name(id)?)))
            .collect::<Result<Vec<_>>>()?;
        let prefix = format!("{folder}{FOLDER_SEPARATOR}");
        let mut renamed = RenamedFolder {
            name: name.to_owned(),
            ..RenamedFolder::default()
        };
        let mut inside = Vec::new();
        for (id, old) in &names {
            let Some(rest) = old.strip_prefix(&prefix) else {
                continue;
            };
            if self.profile.folder_role(*id) == Role::Manage {
                inside.push((*id, old.clone(), format!("{name}{FOLDER_SEPARATOR}{rest}")));
            } else {
                renamed.kept.push(old.clone());
            }
        }
        // No two folders may end up with one name.
        let moving: HashSet<FolderId> = inside.iter().map(|(id, ..)| *id).collect();
        let targets = std::iter::once(name).chain(inside.iter().map(|(.., new)| new.as_str()));
        for target in targets {
            if names
                .iter()
                .any(|(id, other)| other == target && *id != folder_id && !moving.contains(id))
            {
                bail!("there's already a folder named {target:?}");
            }
        }
        self.rekey_as(folder_id, Some(name))?;
        for (id, old, new) in inside {
            if let Err(error) = self.rekey_as(id, Some(&new)) {
                renamed.problems.push(format!("{old}: {error:#}"));
            }
        }
        renamed.kept.sort();
        Ok(renamed)
    }

    /// Where moving a folder would put it, and whether anyone else would see it move, to
    /// ask about first: into `parent`, a folder or a level the apps show, or with `None` out
    /// to the top. Fetched fresh. Fails, saying why, where it can't go (see
    /// [`move_folder`](Self::move_folder)).
    pub fn folder_move(&mut self, folder: &str, parent: Option<&str>) -> Result<FolderMove> {
        self.sync_first()?;
        let names = self.folders()?;
        let name = self.moved_folder_name(&names, folder, parent)?;
        let mut moving = vec![folder];
        let mut kept = 0;
        for other in names
            .iter()
            .filter(|other| *other != folder && in_folder(other, folder))
        {
            if self.profile.folder_role(self.find_folder_cached(other)?) == Role::Manage {
                moving.push(other);
            } else {
                kept += 1;
            }
        }
        let mut seen_by_others = false;
        // A level isn't a folder yet: it becomes one of yours alone.
        for each in moving
            .iter()
            .filter(|each| names.iter().any(|name| name == *each))
        {
            let (members, groups) = self.folder_sharing(each)?;
            if !groups.is_empty() || members.iter().any(|member| !member.me) {
                seen_by_others = true;
                break;
            }
        }
        Ok(FolderMove {
            name,
            inside: moving.len() - 1,
            kept,
            seen_by_others,
        })
    }

    /// Moves a folder into another, a folder or a level the apps show, or with `None` out to
    /// the top: renames it "Parent / Name", with the folders inside it this account manages,
    /// as [`rename_folder`](Self::rename_folder) does, so everyone who can open them sees
    /// them there. Who can open each stays the same. A level that isn't a folder becomes one
    /// of yours first. Managers only; not into itself or a folder inside it, where it is
    /// already, beside a folder or level with its name, or into or out of an archived folder.
    pub fn move_folder(&mut self, folder: &str, parent: Option<&str>) -> Result<RenamedFolder> {
        self.sync_first()?;
        let names = self.folders()?;
        let name = self.moved_folder_name(&names, folder, parent)?;
        self.folder_or_level(folder)?;
        self.rename_folder(folder, &name)
    }

    /// The name `folder` would have in `parent` (or at the top), if it can go there.
    fn moved_folder_name(
        &self,
        names: &[String],
        folder: &str,
        parent: Option<&str>,
    ) -> Result<String> {
        // A folder, or a level: one with folders inside it.
        let shown = |name: &str| names.iter().any(|other| in_folder(other, name));
        if !shown(folder) {
            bail!("there's no folder named {folder:?}");
        }
        if names.iter().any(|name| name == folder)
            && self.profile.folder_role(self.find_folder_cached(folder)?) != Role::Manage
        {
            bail!("you need manage access to move {folder:?}");
        }
        let (current, last) = match folder.rsplit_once(FOLDER_SEPARATOR) {
            Some((above, last)) => (Some(above), last),
            None => (None, folder),
        };
        if let Some(parent) = parent {
            if in_folder(parent, folder) {
                bail!("{folder:?} can't go inside itself");
            }
            if !shown(parent) {
                bail!("there's no folder named {parent:?}");
            }
        }
        if current == parent {
            bail!("{folder:?} is there already");
        }
        let archived = self.archived_folders()?;
        if archived.iter().any(|root| in_folder(folder, root)) {
            bail!("{folder:?} is archived: unarchive it first");
        }
        if let Some(parent) = parent
            && archived.iter().any(|root| in_folder(parent, root))
        {
            bail!("{parent:?} is archived, and nothing new goes in an archived folder");
        }
        let name = match parent {
            Some(parent) => format!("{parent}{FOLDER_SEPARATOR}{last}"),
            None => last.to_owned(),
        };
        if shown(&name) {
            bail!("there's already a folder named {name:?}");
        }
        Ok(name)
    }

    /// What deleting folders would delete, fetched fresh, to ask about first: each one's
    /// own logins, and each folder inside them, not asked about, with its own.
    pub fn folder_deletion<S: AsRef<str>>(&mut self, folders: &[S]) -> Result<FolderDeletion> {
        self.sync_first()?;
        let mut chosen = Vec::new();
        for folder in folders {
            let name = folder.as_ref();
            let id = self.find_folder_cached(name)?;
            if !chosen.iter().any(|(_, other)| *other == id) {
                chosen.push((name.to_owned(), id));
            }
        }
        let prefixes: Vec<String> = chosen
            .iter()
            .map(|(name, _)| format!("{name}{FOLDER_SEPARATOR}"))
            .collect();
        let mut inside = Vec::new();
        for &id in self.profile.folders.keys() {
            if chosen.iter().any(|(_, other)| *other == id) {
                continue;
            }
            let name = self.cached_folder_name(id)?;
            if prefixes.iter().any(|prefix| name.starts_with(prefix)) {
                inside.push(self.contents_of(name, id));
            }
        }
        inside.sort_by(|a, b| a.name.cmp(&b.name));
        let folders = chosen
            .into_iter()
            .map(|(name, id)| self.contents_of(name, id))
            .collect();
        Ok(FolderDeletion { folders, inside })
    }

    fn contents_of(&self, name: String, folder_id: FolderId) -> FolderContents {
        let (logins, unreadable, to_change) = self.folder_contents(folder_id);
        FolderContents {
            name,
            logins,
            unreadable,
            to_change,
            manage: self.profile.folder_role(folder_id) == Role::Manage,
        }
    }

    /// How many live logins a folder has, how many of them this app can't open, and how
    /// many of their passwords are on the list to change.
    fn folder_contents(&self, folder_id: FolderId) -> (usize, usize, usize) {
        let live: Vec<&EncryptedItem> = self
            .profile
            .items
            .values()
            .filter(|item| item.folder_id == Some(folder_id) && !item.deleted)
            .collect();
        let unreadable = live.iter().filter(|item| !self.can_open(item)).count();
        let logins: HashSet<ItemId> = live.iter().map(|item| item.id).collect();
        let to_change: HashSet<ItemId> = self
            .profile
            .exposures
            .iter()
            .map(|exposure| exposure.item_id)
            .filter(|item_id| logins.contains(item_id))
            .collect();
        (logins.len(), unreadable, to_change.len())
    }

    /// Whether this app can open an item: a format it knows, with a key it holds.
    fn can_open(&self, item: &EncryptedItem) -> bool {
        item.format <= ITEM_FORMAT && self.item_key(item).is_ok()
    }

    /// Deletes a folder for everyone, with its logins and their history, for good
    /// (managers). `logins` is how many logins the caller agreed to delete with it, from
    /// [`folder_deletion`](Self::folder_deletion); if that's changed, nothing is deleted.
    /// Folders inside it stay.
    pub fn delete_folder(&mut self, folder: &str, logins: usize) -> Result<SyncSummary> {
        self.delete_one_folder(folder, logins, &mut |_| {})?;
        self.sync()
    }

    /// Deletes several folders for everyone, each as [`delete_folder`](Self::delete_folder)
    /// does, with the number of logins agreed for each: a folder and those inside it, say.
    /// The deepest go first, so one that can't be deleted stops it with the folders around
    /// it still there; the error says how many went before.
    pub fn delete_folders(&mut self, folders: &[(String, usize)]) -> Result<SyncSummary> {
        self.delete_folders_reporting(folders, &mut |_, _| {})
    }

    /// [`delete_folders`](Self::delete_folders), telling `progress` how many of the agreed
    /// logins have gone, of how many, at the start and after each step, for a progress bar.
    /// A login has gone once it's in Recently Deleted, or, if this app can't open it, once
    /// its folder is deleted.
    pub fn delete_folders_reporting(
        &mut self,
        folders: &[(String, usize)],
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<SyncSummary> {
        let mut ordered: Vec<&(String, usize)> = folders.iter().collect();
        ordered.sort_by_key(|(name, _)| std::cmp::Reverse(name.matches(FOLDER_SEPARATOR).count()));
        let total = folders.iter().map(|(_, logins)| logins).sum();
        let mut gone = 0;
        progress(gone, total);
        for (done, (folder, logins)) in ordered.iter().enumerate() {
            let step = &mut |more| {
                gone += more;
                progress(gone, total);
            };
            if let Err(error) = self.delete_one_folder(folder, *logins, step) {
                self.sync()?;
                if done == 0 {
                    return Err(error);
                }
                return Err(error.context(format!(
                    "deleted {done} of the {} folders, then stopped",
                    ordered.len()
                )));
            }
        }
        self.sync()
    }

    /// Deletes a folder on the server, without syncing after. Each login in it this app
    /// can open goes to Recently Deleted first, as the caller's own: saved as theirs, then
    /// deleted as any login is, so they can bring it back for 30 days. The server deletes
    /// the rest with the folder, for good: no one there could open them after. `gone` hears
    /// how many more logins have gone after each step.
    fn delete_one_folder(
        &mut self,
        folder: &str,
        logins: usize,
        gone: &mut dyn FnMut(usize),
    ) -> Result<()> {
        let folder_id = self.find_folder_cached(folder)?;
        if self.profile.folder_role(folder_id) != Role::Manage {
            bail!("you need manage access to delete {folder:?}");
        }
        if self.server_version()? < (0, 13) {
            bail!(NEEDS_0_13);
        }
        let live: Vec<EncryptedItem> = self
            .profile
            .items
            .values()
            .filter(|item| item.folder_id == Some(folder_id) && !item.deleted)
            .cloned()
            .collect();
        if live.len() != logins {
            bail!(
                "the folder has another number of logins now than when you were asked; look again"
            );
        }

        // Each as the caller's own, with a new key: the folder's goes with it. A few at a
        // time, each saved, then deleted as any login is: into Recently Deleted.
        let me = self.profile.user_id;
        let readable: Vec<&EncryptedItem> =
            live.iter().filter(|item| self.can_open(item)).collect();
        for step in readable.chunks(DELETE_STEP_LOGINS) {
            let mut own = Vec::new();
            for current in step {
                let old_key = self.item_key(current)?;
                let overview = current.open_overview(&old_key)?;
                let details = current.open_details(&old_key)?;
                let key = ItemKey::generate();
                let keys = ItemKeys {
                    owner: Some(key.seal_for_owner(current.id, me, &self.keys)),
                    ..ItemKeys::default()
                };
                let at = ItemVersion {
                    id: current.id,
                    folder_id: None,
                    owner: Some(me),
                    version: current.version + 1,
                    author: me,
                };
                own.push(PutItemRequest {
                    base_version: Some(current.version),
                    item: EncryptedItem::seal(at, &key, keys, &self.keys, &overview, &details)?,
                    roles: Vec::new(),
                    group_roles: Vec::new(),
                    password_changed: false,
                    entry: self.entry_sharing_with_nobody(current)?,
                });
            }
            self.put_batches(own)?;
            let mut tombstones = Vec::new();
            for moved in step {
                let current = self.live_item(moved.id)?.clone();
                let (_, keys) = self.next_keys(&current)?;
                tombstones.push(PutItemRequest {
                    base_version: Some(current.version),
                    item: EncryptedItem::tombstone(self.next_version(&current), keys, &self.keys),
                    roles: Vec::new(),
                    group_roles: Vec::new(),
                    password_changed: false,
                    entry: None,
                });
            }
            self.put_batches(tombstones)?;
            gone(step.len());
        }
        self.save()?;

        let logins = live.len() - readable.len();
        let path = format!("/v1/folders/{folder_id}?logins={logins}");
        match self.call(|client| client.delete::<()>(&path))? {
            Ok(()) => {
                gone(logins);
                Ok(())
            }
            Err(Failure::Status {
                code: 404 | 405, ..
            }) if self.server_version()? < (0, 13) => bail!(NEEDS_0_13),
            Err(error) => Err(error.into()),
        }
    }

    /// Shares a folder with an approved user by wrapping its current key for them.
    pub fn share_folder(&mut self, folder: &str, user: UserId, role: Role) -> Result<String> {
        self.sync_first()?;
        let folder_id = self.find_folder_cached(folder)?;
        let recipient = self.shareable_keys(user)?;
        let key = self.cached_folder_key(folder_id)?;
        let entry = self.next_folder_entry(folder_id, |entry| entry.put_member(user, role))?;
        let request = AddMemberRequest {
            user_id: user,
            wrapped_key: recipient.wrap_folder_key(&key, folder_id)?,
            role,
            generation: self.profile.folders[&folder_id].generation,
            entry: entry.clone(),
        };
        let path = format!("/v1/folders/{folder_id}/members");
        let () = self.call(|client| client.post(&path, &request))??;
        if let Some(entry) = entry {
            self.keep_folder_entry(folder_id, entry);
            self.save()?;
        }
        Ok(self.profile.user_name(user))
    }

    /// Everyone in a folder, with their roles.
    pub fn folder_members(&mut self, folder: &str) -> Result<Vec<MemberRow>> {
        Ok(self.folder_sharing(folder)?.0)
    }

    /// Everyone in a folder and every group it's shared with, with their roles.
    pub fn folder_sharing(&mut self, folder: &str) -> Result<(Vec<MemberRow>, Vec<GroupShareRow>)> {
        let folder_id = self.find_folder_cached(folder)?;
        let path = format!("/v1/folders/{folder_id}/members");
        let members: Members = self.call(|client| client.get(&path, &[]))??;
        let groups = self.group_share_rows(&members.groups);
        Ok((self.member_rows(members), groups))
    }

    /// Changes someone's role in a folder (managers only).
    pub fn set_folder_role(&mut self, folder: &str, user: UserId, role: Role) -> Result<()> {
        let folder_id = self.find_folder_cached(folder)?;
        let path = format!("/v1/folders/{folder_id}/members/{user}");
        let entry = self.next_role_entry(folder_id, |entry| entry.put_member(user, role))?;
        let request = RoleRequest {
            role,
            entry: entry.clone(),
            item_entry: None,
        };
        let () = self.call(|client| client.put(&path, &request))??;
        if let Some(entry) = entry {
            self.keep_folder_entry(folder_id, entry);
            self.save()?;
        }
        Ok(())
    }

    /// Takes someone out of a folder (managers), or this account (anyone). Their access
    /// ends at once; then the folder gets a new key, so they can't read what's saved
    /// from now on.
    pub fn remove_from_folder(&mut self, folder: &str, user: UserId) -> Result<()> {
        let folder_id = self.find_folder_cached(folder)?;
        let path = format!("/v1/folders/{folder_id}/members/{user}");
        let () = self.call(|client| client.delete(&path))??;
        if user == self.profile.user_id {
            // The feed says whether this account lost the folder: not if a group of its
            // still gives it.
            self.sync()?;
        } else {
            // If this fails, the next sync of any manager tries again.
            self.rekey(folder_id)?;
        }
        Ok(())
    }

    /// Gives a folder a new key, wrapped for each current member and group, with the old
    /// key sealed under it so older items still open.
    fn rekey(&mut self, folder_id: FolderId) -> Result<()> {
        self.rekey_as(folder_id, None)
    }

    /// Gives a folder a new key, and with `name`, a new name sealed with it.
    fn rekey_as(&mut self, folder_id: FolderId, name: Option<&str>) -> Result<()> {
        let record = self
            .profile
            .folders
            .get(&folder_id)
            .context("you don't have access to that folder")?;
        let generation = record.generation + 1;
        let old = self.cached_folder_key(folder_id)?;
        let mut info = FolderInfo::open(&record.info, folder_id, &old)?;
        if let Some(name) = name {
            name.clone_into(&mut info.name);
        }
        // Who gets the new key: those the folder's signed entries name, less whoever the
        // server says has left. Its word only ever takes someone off the list; a name it
        // adds is refused, as the key would go to them.
        let signs = self.membership()?;
        if signs && !self.sign_folder_members(folder_id)? {
            bail!(
                "nobody has signed for this folder's members yet, and this account can't: \
                 it needs one of its managers"
            );
        }
        let mut members: Members = if signs {
            self.folder_members_now(folder_id)?
        } else {
            let path = format!("/v1/folders/{folder_id}/members");
            self.call(|client| client.get(&path, &[]))??
        };
        // Nor to anyone the owner removed from the team, whatever the server lists.
        members
            .members
            .retain(|member| !self.profile.is_removed(member.user_id));
        let roles = signs && self.signed_roles()?;
        let record = &self.profile.folders[&folder_id];
        let key = FolderKey::generate();
        let entry = match record.entries.last() {
            Some(latest) if signs => {
                let users: Vec<UserId> = members.members.iter().map(|m| m.user_id).collect();
                let groups: Vec<GroupId> = members.groups.iter().map(|g| g.group_id).collect();
                if !users.iter().all(|user| latest.members.contains(user))
                    || !groups.iter().all(|group| latest.groups.contains(group))
                {
                    bail!(
                        "the server lists someone in this folder whom its signed members \
                         don't. Don't trust this server"
                    );
                }
                // The new key is for who's in the folder now, each with the role they had.
                let mut entry = latest.next_generation(&key);
                if latest.roles.is_none() && roles {
                    entry = Self::with_listed_roles(entry, &members);
                }
                for &user in latest.members.iter().filter(|user| !users.contains(user)) {
                    entry.drop_member(user);
                }
                for &group in latest.groups.iter().filter(|group| !groups.contains(group)) {
                    entry.drop_group(group);
                }
                entry.sign(self.profile.user_id, &self.keys);
                Some(entry)
            }
            _ => None,
        };
        let mut wrapped_keys = Vec::new();
        for member in &members.members {
            let recipient = self.profile.trusted_keys(member.user_id).with_context(|| {
                format!(
                    "{} isn't approved by the owner",
                    self.profile.user_name(member.user_id)
                )
            })?;
            wrapped_keys.push(MemberKey {
                user_id: member.user_id,
                wrapped_key: recipient.wrap_folder_key(&key, folder_id)?,
            });
        }
        let mut group_keys = Vec::new();
        for share in &members.groups {
            let (_, entry) = self.profile.team_group(share.group_id)?;
            group_keys.push(GroupFolderKey {
                group_id: share.group_id,
                group_generation: entry.generation,
                wrapped_key: entry.encryption.wrap_folder_key(&key, folder_id)?,
            });
        }
        let request = RekeyRequest {
            generation,
            wrapped_keys,
            group_keys,
            previous: key.seal_previous(&old, folder_id, generation),
            info: info.seal(folder_id, &key)?,
            entry,
        };
        let path = format!("/v1/folders/{folder_id}/rekey");
        let () = self.call(|client| client.post(&path, &request))??;
        // Keep it as this account's own copy if it's a member itself, else as the copy for
        // the group it came through.
        let mine = members
            .members
            .iter()
            .any(|member| member.user_id == self.profile.user_id);
        let (wrapped_key, via_group) = if mine {
            (self.keys.public().wrap_folder_key(&key, folder_id)?, None)
        } else {
            let copy = request
                .group_keys
                .iter()
                .find(|copy| {
                    self.groups
                        .get(copy.group_id, copy.group_generation)
                        .is_some()
                })
                .context("this account isn't in the folder or any of its groups")?;
            let via = keystead_core::api::ViaGroup {
                group_id: copy.group_id,
                generation: copy.group_generation,
            };
            (copy.wrapped_key.clone(), Some(via))
        };
        let record = self
            .profile
            .folders
            .get_mut(&folder_id)
            .expect("checked above");
        record.chain.push(KeyLink {
            generation,
            previous: request.previous,
        });
        record.generation = generation;
        record.info = request.info;
        record.wrapped_key = wrapped_key;
        record.via_group = via_group;
        record.entries.extend(request.entry);
        self.profile.invalidate_cache();
        self.save()
    }

    /// Removes someone from the team (owner only): their devices stop working, and they
    /// lose every folder and login. Folders they were in get new keys from their managers.
    pub fn remove_user(&mut self, user: UserId) -> Result<String> {
        let name = self.profile.user_name(user);
        match self.new_managers_after(user)? {
            Some((promotions, signed)) => {
                let path = format!("/v1/users/{user}/removal");
                // Signed, with what they had signed by now, so no server can take it back
                // or pass anything off as theirs from then on (0.32.0 and later keep it).
                let (removal, list) = self.removal_of(user, signed);
                let request = RemoveUserRequest {
                    promotions,
                    removal: Some(removal),
                    signed_before: Some(list.clone()),
                };
                let () = self.call(|client| client.post(&path, &request))??;
                self.profile.removals.insert(user);
                self.profile.add_signed_before(list)?;
                self.profile.invalidate_cache();
            }
            None => {
                let path = format!("/v1/users/{user}");
                let () = self.call(|client| client.delete(&path))??;
            }
        }
        self.sync()?;
        Ok(name)
    }

    /// For the folders with signed roles that `user` alone manages: the next entry of
    /// each, signed by this account as the team's owner, making someone else in it a
    /// manager. The server's own choice wouldn't count with anyone's app. None with a
    /// server that doesn't keep roles, which picks a manager itself.
    ///
    /// The server says which folders and suggests whom, whoever has been in each longest.
    /// This signs only where the folder's own entries check out and make `user` one of
    /// its managers, and only for someone they name who is still on the team. With them,
    /// what the server lists of everything `user` signed (0.32.0 and later).
    fn new_managers_after(
        &mut self,
        user: UserId,
    ) -> Result<Option<(Vec<FolderEntry>, Vec<Bytes>)>> {
        if !self.signed_roles()? {
            return Ok(None);
        }
        self.sync()?;
        let path = format!("/v1/users/{user}/removal");
        let removal: Removal = self.call(|client| client.get(&path, &[]))??;
        let me = self.profile.user_id;
        let mut promotions = Vec::new();
        for folder in removal.folders {
            let latest = self
                .profile
                .verify_folder(&folder.entries, 0)
                .ok()
                .filter(|latest| latest.folder_id == folder.folder_id)
                .context("a folder's signed members don't check out. Don't trust this server")?;
            let manages = latest
                .role_of(user, |group, who| self.profile.in_group(group, who, true))
                == Some(Role::Manage);
            let promote = folder.promote;
            if !manages
                || promote == user
                || !latest.members.contains(&promote)
                || self.profile.trusted_keys(promote).is_none()
            {
                bail!(
                    "the server asked for a new manager of a folder that doesn't need one, \
                     or for someone who isn't in it. Don't trust this server"
                );
            }
            let mut entry = latest.next();
            entry.put_member(promote, Role::Manage);
            entry.sign(me, &self.keys);
            promotions.push(entry);
        }
        Ok(Some((promotions, removal.signed)))
    }

    /// As the team's owner: the signature removing `user` from the team, and the list of
    /// what they had signed by then: what the server lists (`listed`), and what this app
    /// holds that they signed, in case it left any out.
    fn removal_of(&self, user: UserId, listed: Vec<Bytes>) -> (Bytes, SignedBefore) {
        let entry = self.profile.trusted_entry(user);
        let keys = entry.map(|entry| &entry.keys);
        let signed = |verify: &dyn Fn(&AccountPublicKeys) -> bool| keys.is_some_and(verify);
        let items = self
            .profile
            .items
            .values()
            .filter(|item| item.author == user && signed(&|keys| item.verify(keys).is_ok()))
            .map(EncryptedItem::signature_digest);
        let groups = self
            .profile
            .team_groups
            .iter()
            .flat_map(|group| &group.entries)
            .filter(|entry| entry.signer == user && signed(&|keys| entry.verify(keys).is_ok()))
            .map(GroupEntry::signature_digest);
        let folders = self
            .profile
            .folders
            .values()
            .flat_map(|record| &record.entries)
            .filter(|entry| entry.signer == user && signed(&|keys| entry.verify(keys).is_ok()))
            .map(FolderEntry::signature_digest);
        let shares = self
            .profile
            .item_entries
            .values()
            .flatten()
            .filter(|entry| entry.signer == user && signed(&|keys| entry.verify(keys).is_ok()))
            .map(ItemEntry::signature_digest);
        let revision = entry.map_or(0, |entry| entry.revision);
        let digests = listed
            .into_iter()
            .chain(items)
            .chain(groups)
            .chain(folders)
            .chain(shares);
        let mut list = SignedBefore::new(user, revision, digests).for_removal();
        list.approve(&self.keys);
        (sign_removal(&self.keys, user), list)
    }

    // MARK: Groups

    /// Every group on the team whose entries check out, from the last sync, by name.
    pub fn groups(&self) -> Vec<GroupRow> {
        let me = self.profile.user_id;
        let mut rows: Vec<GroupRow> = self
            .profile
            .team_groups
            .iter()
            .filter_map(|info| {
                let entry = self.profile.verify_group(&info.entries).ok()?;
                let mut members: Vec<GroupMemberRow> = info
                    .members
                    .iter()
                    .map(|&user| GroupMemberRow {
                        user_id: user,
                        name: self.profile.user_name(user),
                        manager: entry.is_manager(user),
                        me: user == me,
                    })
                    .collect();
                members.sort_by(|a, b| (!a.manager, &a.name).cmp(&(!b.manager, &b.name)));
                let member = info.members.contains(&me);
                let can_manage = me == OWNER || (member && entry.is_manager(me));
                Some(GroupRow {
                    id: entry.group_id,
                    name: entry.name.clone(),
                    members,
                    member,
                    can_manage,
                    can_add: can_manage && member,
                })
            })
            .collect();
        rows.sort_by(|a, b| a.name.cmp(&b.name));
        rows
    }

    /// Makes a group (owner only) with this account and these people in it, and this
    /// account as its manager.
    pub fn create_group(&mut self, name: &str, members: &[UserId]) -> Result<GroupId> {
        if self.profile.user_id != OWNER {
            bail!("only the owner can make groups");
        }
        if name.trim().is_empty() {
            bail!("a group needs a name");
        }
        self.check_server_has_groups()?;
        self.sync_first()?;
        if self.profile.find_group(name).is_ok() {
            bail!("there's already a group named {name:?}");
        }
        let me = self.profile.user_id;
        let group_id = GroupId::random();
        let secret = GroupSecret::generate();
        let mut entry = GroupEntry::first(group_id, name, &GroupKeys::derive(&secret), vec![me]);
        if self.membership()? {
            let mut everyone = members.to_vec();
            everyone.push(me);
            entry = entry.with_members(everyone);
        }
        entry.sign(me, &self.keys);
        let mut copies = vec![GroupMemberKey {
            user_id: me,
            wrapped_secret: self.keys.public().wrap_group_secret(&secret, group_id, 1)?,
        }];
        for &user in members {
            if copies.iter().any(|copy| copy.user_id == user) {
                continue;
            }
            let recipient = self.shareable_keys(user)?;
            copies.push(GroupMemberKey {
                user_id: user,
                wrapped_secret: recipient.wrap_group_secret(&secret, group_id, 1)?,
            });
        }
        let request = CreateGroupRequest {
            entry,
            members: copies,
        };
        let () = self.call(|client| client.post("/v1/groups", &request))??;
        self.sync()?;
        Ok(group_id)
    }

    /// Adds someone to a group (its managers in it), with a copy of its key: they get
    /// everything shared with it.
    pub fn add_to_group(&mut self, group: &str, user: UserId) -> Result<String> {
        self.check_server_has_groups()?;
        self.sync_first()?;
        let group_id = self.profile.find_group(group)?;
        let recipient = self.shareable_keys(user)?;
        let record = self
            .profile
            .groups
            .get(&group_id)
            .context("only people in a group can add others to it")?;
        let secret =
            self.keys
                .unwrap_group_secret(&record.wrapped_secret, group_id, record.generation)?;
        let generation = record.generation;
        let wrapped_secret = recipient.wrap_group_secret(&secret, group_id, generation)?;
        let entry = if self.membership()? {
            if !self.sign_group_members(group_id)? {
                bail!(
                    "nobody has signed for this group's members yet. The owner or one of \
                     its managers needs to open Keystead 0.15 or later first"
                );
            }
            let (_, latest) = self.profile.team_group(group_id)?;
            let mut members = latest.members.clone().unwrap_or_default();
            members.push(user);
            let mut entry = latest.next().with_members(members);
            entry.sign(self.profile.user_id, &self.keys);
            Some(entry)
        } else {
            None
        };
        let request = AddGroupMemberRequest {
            user_id: user,
            generation,
            wrapped_secret,
            entry: entry.clone(),
        };
        let path = format!("/v1/groups/{group_id}/members");
        let () = self.call(|client| client.post(&path, &request))??;
        if let Some(entry) = entry {
            self.keep_group_entry(group_id, entry);
            self.save()?;
        }
        Ok(self.profile.user_name(user))
    }

    /// Takes someone out of a group (the owner and its managers), or this account out of
    /// one (anyone). What the group gave them ends at once; then a manager in it gives the
    /// group a new key, and its folders too, so they can't read what's shared from now on.
    pub fn remove_from_group(&mut self, group: &str, user: UserId) -> Result<SyncSummary> {
        let group_id = self.profile.find_group(group)?;
        let path = format!("/v1/groups/{group_id}/members/{user}");
        let () = self.call(|client| client.delete(&path))??;
        // If this account manages the group, the new keys come from here.
        self.sync()
    }

    /// Deletes a group (the owner, or a manager in it). Its members lose what only it gave
    /// them; folders shared with it get new keys, here if this account manages them.
    pub fn delete_group(&mut self, group: &str) -> Result<SyncSummary> {
        self.check_server_has_groups()?;
        let group_id = self.profile.find_group(group)?;
        let path = format!("/v1/groups/{group_id}");
        match self.call(|client| client.delete::<()>(&path))? {
            Ok(()) => {}
            Err(Failure::Status { code: 405, .. }) => {
                bail!("the server is older than Keystead 0.10.0 and can't delete groups; update it")
            }
            Err(error) => return Err(error.into()),
        }
        self.sync()
    }

    pub fn rename_group(&mut self, group: &str, name: &str) -> Result<()> {
        if name.trim().is_empty() {
            bail!("a group needs a name");
        }
        self.sync_first()?;
        let group_id = self.profile.find_group(group)?;
        if self
            .profile
            .find_group(name)
            .is_ok_and(|other| other != group_id)
        {
            bail!("there's already a group named {name:?}");
        }
        self.change_group(group_id, |entry| entry.name = name.to_owned())
    }

    /// Makes someone in a group one of its managers, or not (the owner and its managers).
    pub fn set_group_manager(&mut self, group: &str, user: UserId, manager: bool) -> Result<()> {
        self.sync_first()?;
        let group_id = self.profile.find_group(group)?;
        let (info, _) = self.profile.team_group(group_id)?;
        if !info.members.contains(&user) {
            bail!("{} isn't in the group", self.profile.user_name(user));
        }
        self.change_group(group_id, |entry| {
            entry.managers.retain(|&other| other != user);
            if manager {
                entry.managers.push(user);
            }
        })
    }

    /// Signs and sends the next revision of a group's entry, with the same key.
    fn change_group(
        &mut self,
        group_id: GroupId,
        change: impl FnOnce(&mut GroupEntry),
    ) -> Result<()> {
        let (members, mut entry) = {
            let (info, latest) = self.profile.team_group(group_id)?;
            (info.members.clone(), latest.next())
        };
        // Managers who left the group stop being managers.
        entry.managers.retain(|manager| members.contains(manager));
        change(&mut entry);
        entry.sign(self.profile.user_id, &self.keys);
        let path = format!("/v1/groups/{group_id}");
        let request = UpdateGroupRequest { entry };
        let () = self.call(|client| client.put(&path, &request))??;
        self.sync()?;
        Ok(())
    }

    /// Gives a group a new secret after someone left, wrapped for each current member,
    /// with the old one sealed under it so what was shared with older keys still opens.
    fn rekey_group(&mut self, group_id: GroupId) -> Result<()> {
        let mut record = self
            .profile
            .groups
            .get(&group_id)
            .context("this account isn't in that group")?
            .clone();
        let old =
            self.keys
                .unwrap_group_secret(&record.wrapped_secret, group_id, record.generation)?;
        let signs = self.membership()?;
        let (mut members, entries) = {
            let (info, _) = self.profile.team_group(group_id)?;
            (info.members.clone(), info.entries.clone())
        };
        members.retain(|&user| !self.profile.is_removed(user));
        let latest = self.profile.verify_group(&entries)?;
        if latest.generation != record.generation {
            bail!("the group's key changed; sync and try again");
        }
        let secret = GroupSecret::generate();
        let group_keys = GroupKeys::derive(&secret);
        let mut entry = latest.next_generation(&group_keys);
        entry.managers.retain(|manager| members.contains(manager));
        // Who gets the new secret: those the group's signed entries name, less whoever
        // the server says has left. A name it adds is refused.
        if signs {
            if let Some(signed) = &latest.members
                && !members.iter().all(|user| signed.contains(user))
            {
                bail!(
                    "the server lists someone in this group whom its signed members don't. \
                     Don't trust this server"
                );
            }
            entry = entry.with_members(members.clone());
        }
        entry.sign(self.profile.user_id, &self.keys);
        let generation = entry.generation;
        let mut copies = Vec::new();
        for &user in &members {
            let recipient = self.profile.trusted_keys(user).with_context(|| {
                format!(
                    "{} isn't approved by the owner",
                    self.profile.user_name(user)
                )
            })?;
            copies.push(GroupMemberKey {
                user_id: user,
                wrapped_secret: recipient.wrap_group_secret(&secret, group_id, generation)?,
            });
        }
        let previous = group_keys.seal_previous(&old, group_id, generation);
        let request = GroupRekeyRequest {
            entry: entry.clone(),
            members: copies,
            previous: previous.clone(),
        };
        let path = format!("/v1/groups/{group_id}/rekey");
        let () = self.call(|client| client.post(&path, &request))??;
        record.entries = entries;
        record.entries.push(entry);
        record.generation = generation;
        record.wrapped_secret = self
            .keys
            .public()
            .wrap_group_secret(&secret, group_id, generation)?;
        record.chain.push(KeyLink {
            generation,
            previous,
        });
        let _ = self
            .profile
            .add_group_keys(&mut self.groups, &self.keys, group_id, &record);
        self.profile.groups.insert(group_id, record);
        self.profile.invalidate_cache();
        self.save()
    }

    /// Shares a folder with a group (folder managers): its key wrapped for the group's.
    pub fn share_folder_with_group(
        &mut self,
        folder: &str,
        group: &str,
        role: Role,
    ) -> Result<String> {
        self.check_server_has_groups()?;
        self.sync_first()?;
        let folder_id = self.find_folder_cached(folder)?;
        let group_id = self.profile.find_group(group)?;
        let key = self.cached_folder_key(folder_id)?;
        let signed = self.next_folder_entry(folder_id, |entry| entry.put_group(group_id, role))?;
        let (_, entry) = self.profile.team_group(group_id)?;
        let request = AddFolderGroupRequest {
            group_id,
            wrapped_key: entry.encryption.wrap_folder_key(&key, folder_id)?,
            group_generation: entry.generation,
            role,
            generation: self.profile.folders[&folder_id].generation,
            entry: signed.clone(),
        };
        let name = entry.name.clone();
        let path = format!("/v1/folders/{folder_id}/groups");
        let () = self.call(|client| client.post(&path, &request))??;
        if let Some(signed) = signed {
            self.keep_folder_entry(folder_id, signed);
            self.save()?;
        }
        Ok(name)
    }

    /// Changes a group's role in a folder (managers only).
    pub fn set_folder_group_role(&mut self, folder: &str, group: &str, role: Role) -> Result<()> {
        let folder_id = self.find_folder_cached(folder)?;
        let group_id = self.profile.find_group(group)?;
        let path = format!("/v1/folders/{folder_id}/groups/{group_id}");
        let entry = self.next_role_entry(folder_id, |entry| entry.put_group(group_id, role))?;
        let request = RoleRequest {
            role,
            entry: entry.clone(),
            item_entry: None,
        };
        let () = self.call(|client| client.put(&path, &request))??;
        if let Some(entry) = entry {
            self.keep_folder_entry(folder_id, entry);
            self.save()?;
        }
        Ok(())
    }

    /// Stops sharing a folder with a group (managers only). Its members lose the folder,
    /// unless they have it another way; then the folder gets a new key.
    pub fn remove_group_from_folder(&mut self, folder: &str, group: &str) -> Result<SyncSummary> {
        let folder_id = self.find_folder_cached(folder)?;
        let group_id = self.profile.find_group(group)?;
        let path = format!("/v1/folders/{folder_id}/groups/{group_id}");
        let () = self.call(|client| client.delete(&path))??;
        self.sync()
    }

    /// Shares one login with a group, in a new version with a copy of its key for the
    /// group's key.
    pub fn share_item_with_group(
        &mut self,
        item_id: ItemId,
        group: &str,
        role: Role,
    ) -> Result<String> {
        self.check_server_has_groups()?;
        self.check_server_takes_items()?;
        self.sync_first()?;
        let group_id = self.profile.find_group(group)?;
        let entry = self.profile.team_group(group_id)?.1.clone();
        match self.share_item_with_group_synced(item_id, group_id, &entry, role)? {
            Shared::Done => Ok(entry.name),
            Shared::Already => bail!("this login is already shared with {}", entry.name),
            Shared::ChangedFirst => bail!("others kept changing this login; try sharing it again"),
        }
    }

    /// Shares one login with a group, as `share_item_with_group` does, once synced.
    fn share_item_with_group_synced(
        &mut self,
        item_id: ItemId,
        group_id: GroupId,
        entry: &GroupEntry,
        role: Role,
    ) -> Result<Shared> {
        for _ in 0..3 {
            let current = self.live_item(item_id)?.clone();
            if current
                .keys
                .groups
                .iter()
                .any(|copy| copy.group_id == group_id)
            {
                return Ok(Shared::Already);
            }
            let key = self.item_key(&current)?;
            let overview = current.open_overview(&key)?;
            let details = current.open_details(&key)?;
            let change = People::AddGroup(entry, role);
            if let EditOutcome::Saved { .. } =
                self.save_version_with(&current, &overview, &details, change, false)?
            {
                self.save()?;
                return Ok(Shared::Done);
            }
        }
        self.save()?;
        Ok(Shared::ChangedFirst)
    }

    /// Takes a group's copy of a login away (managers only), in a new version with a new
    /// key where possible.
    pub fn unshare_item_group(&mut self, item_id: ItemId, group: &str) -> Result<String> {
        self.check_server_takes_items()?;
        self.sync_first()?;
        let group_id = self.profile.find_group(group)?;
        let name = self.profile.group_name(group_id);
        for _ in 0..3 {
            let current = self.live_item(item_id)?.clone();
            if !current
                .keys
                .groups
                .iter()
                .any(|copy| copy.group_id == group_id)
            {
                bail!("this login isn't shared with {name}");
            }
            let key = self.item_key(&current)?;
            let overview = current.open_overview(&key)?;
            let details = current.open_details(&key)?;
            let change = People::DropGroup(group_id);
            if let EditOutcome::Saved { .. } =
                self.save_version_with(&current, &overview, &details, change, false)?
            {
                self.save()?;
                return Ok(name);
            }
        }
        self.save()?;
        bail!("others kept changing this login; try again")
    }

    /// Changes the role of a group a login is shared with (managers only).
    pub fn set_item_group_role(&mut self, item_id: ItemId, group: &str, role: Role) -> Result<()> {
        let group_id = self.profile.find_group(group)?;
        let path = format!("/v1/items/{item_id}/groups/{group_id}");
        self.put_item_role(item_id, &path, role, |entry| {
            entry.put_group(group_id, role)
        })
    }

    fn group_share_rows(&self, shares: &[GroupShare]) -> Vec<GroupShareRow> {
        shares
            .iter()
            .map(|share| GroupShareRow {
                group_id: share.group_id,
                name: self.profile.group_name(share.group_id),
                role: share.role,
                mine: self.profile.groups.contains_key(&share.group_id),
            })
            .collect()
    }

    fn member_rows(&self, members: Members) -> Vec<MemberRow> {
        members
            .members
            .into_iter()
            .map(|member| MemberRow {
                user_id: member.user_id,
                name: self.profile.user_name(member.user_id),
                role: member.role,
                me: member.user_id == self.profile.user_id,
            })
            .collect()
    }

    /// An approved, current member's keys, for sharing with them.
    fn shareable_keys(&self, user: UserId) -> Result<AccountPublicKeys> {
        let name = self.profile.user_name(user);
        if user == self.profile.user_id {
            bail!("that's you");
        }
        if self.profile.is_removed(user) {
            bail!("{name} was removed from the team");
        }
        self.profile
            .trusted_keys(user)
            .with_context(|| format!("{name} isn't approved by the owner yet"))
    }

    fn forget_folder(&mut self, folder_id: FolderId) {
        // Keep the folder's items that were also shared with us, or a group of ours, directly.
        let me = self.profile.user_id;
        // Its first key's fingerprint stays, to recognise the folder if it comes back.
        self.pin_folder(folder_id);
        if let Some(record) = self.profile.folders.remove(&folder_id) {
            self.profile.seen.folders.insert(folder_id, record.reach());
        }
        self.folder_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&folder_id);
        let groups = &self.groups;
        let profile = &mut *self.profile;
        let seen = &mut profile.seen.items;
        let seen_entries = &mut profile.seen.item_entries;
        let item_entries = &mut profile.item_entries;
        let mut dropped_ids = Vec::new();
        profile.items.retain(|_, item| {
            let keep = item.folder_id != Some(folder_id) || item.reaches_directly(me, groups);
            if !keep {
                seen.insert(item.id, item.version);
                if let Some(entries) = item_entries.remove(&item.id)
                    && let Some(latest) = entries.last()
                {
                    let slot = seen_entries.entry(item.id).or_insert(0);
                    *slot = (*slot).max(latest.revision);
                }
                dropped_ids.push(item.id);
            }
            keep
        });
        profile.invalidate_cache();
        if !dropped_ids.is_empty() {
            let mut overviews = self
                .overview_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            for id in dropped_ids {
                overviews.remove(&id);
            }
        }
    }

    /// Each folder's ID, name and this account's role in it, from the local copy. The ID
    /// stays the same when the folder is renamed, and unlike the name it isn't secret: the
    /// apps remember folders by it, such as which ones are collapsed.
    pub fn folder_roles(&self) -> Result<Vec<(FolderId, String, Role)>> {
        let roles = self.profile.role_lookup();
        self.profile
            .folders
            .keys()
            .map(|&folder_id| {
                let role = if self.profile.roles.is_none() {
                    Role::Manage
                } else {
                    self.profile.folder_role(folder_id)
                };
                let _ = &roles;
                Ok((folder_id, self.cached_folder_name(folder_id)?, role))
            })
            .collect()
    }

    /// Folder names, from the local copy.
    pub fn folders(&self) -> Result<Vec<String>> {
        let mut names = self
            .profile
            .folders
            .keys()
            .map(|&folder_id| self.cached_folder_name(folder_id))
            .collect::<Result<Vec<_>>>()?;
        names.sort();
        Ok(names)
    }

    /// Every live item's searchable fields, from the local copy. Passwords stay encrypted.
    pub fn list(&self) -> Result<Vec<ItemRow>> {
        let me = self.profile.user_id;
        let folder_names = self.ensure_all_folders()?;
        self.ensure_overviews_with_folders(&folder_names)?;
        let overviews = self
            .overview_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut rows = Vec::with_capacity(overviews.len());
        // Looked up once per listing, not once per login: roles, people's names, and the
        // team's groups, each of which is checked against its signatures.
        let roles = self.profile.role_lookup();
        let mut names: HashMap<UserId, &str> = HashMap::with_capacity(self.profile.directory.len());
        for entry in &self.profile.directory {
            names.entry(entry.user_id).or_insert(&entry.name);
        }
        let name = |user: UserId| {
            names
                .get(&user)
                .map_or_else(|| format!("user {user}"), |name| (*name).to_owned())
        };
        let on_team: HashSet<GroupId> = self
            .profile
            .team_groups
            .iter()
            .filter_map(|info| info.entries.first().map(|entry| entry.group_id))
            .collect();
        let mut group_names: HashMap<GroupId, String> = HashMap::new();
        for item in self.openable_items() {
            let Some(cached) = overviews.get(&item.id).filter(|c| {
                c.version == item.version
                    && c.folder_id == item.folder_id
                    && c.signature == item.signature.as_slice()
            }) else {
                continue;
            };
            let folder = item
                .folder_id
                .and_then(|folder_id| folder_names.get(&folder_id))
                .map(|entry| entry.name.clone());
            let mut shared_with_groups = Vec::new();
            for copy in &item.keys.groups {
                if on_team.contains(&copy.group_id) {
                    let group = group_names
                        .entry(copy.group_id)
                        .or_insert_with(|| self.profile.group_name(copy.group_id));
                    shared_with_groups.push(group.clone());
                }
            }
            let archived_with = match cached.archived_folder {
                Some(with) if Some(with) == item.folder_id => folder.clone(),
                Some(with) => folder_names.get(&with).map(|entry| entry.name.clone()),
                None => None,
            };
            rows.push(ItemRow {
                id: item.id,
                folder,
                name: cached.name.clone(),
                username: cached.username.clone(),
                url: cached.url.clone(),
                owner: item.owner.filter(|&owner| owner != me).map(name),
                shared_with: item
                    .keys
                    .people
                    .iter()
                    .filter(|person| person.user_id != me)
                    .map(|person| name(person.user_id))
                    .collect(),
                shared_with_groups,
                shared_with_me: item
                    .folder_id
                    .is_none_or(|id| !folder_names.contains_key(&id))
                    && item.owner != Some(me),
                role: roles.item_role(item),
                has_one_time_code: cached.one_time_code,
                fields: cached.fields.clone(),
                shown_fields: cached.shown_fields.clone(),
                description: cached.description.clone(),
                password_label: cached.password_label.clone(),
                tile_color: cached.tile_color.clone(),
                tile_icon: cached.tile_icon.clone(),
                tile_image_id: cached.tile_image_id.clone(),
                sign_in: cached.sign_in.clone(),
                sign_in_name: cached.sign_in_name.clone(),
                sign_in_login: cached.sign_in_login,
                archived_at: cached.archived_at,
                archive_reason: cached.archive_reason.clone(),
                archived_with,
                related: cached.related.clone(),
            });
        }
        drop(overviews);
        rows.sort_by(|a, b| (&a.folder, &a.name).cmp(&(&b.folder, &b.name)));
        Ok(rows)
    }

    /// Live items this build can open; ones a newer Keystead wrote are left out (see
    /// [`too_new`](Self::too_new)) rather than failing the whole list.
    fn openable_items(&self) -> impl Iterator<Item = &EncryptedItem> {
        self.profile
            .items
            .values()
            .filter(|item| !item.deleted && item.format <= ITEM_FORMAT)
    }

    /// How many logins a newer Keystead wrote, in a format this build can't open. They
    /// show up again after updating.
    pub fn too_new(&self) -> usize {
        self.profile
            .items
            .values()
            .filter(|item| !item.deleted && item.format > ITEM_FORMAT)
            .count()
    }

    /// The login's current one-time code, if it has one codes come from.
    pub fn one_time_code(&self, item_id: ItemId) -> Result<Option<OneTimeCode>> {
        let (_, details) = self.open_item(item_id)?;
        if details.otp.is_empty() {
            return Ok(None);
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .context("the clock is before 1970")?
            .as_secs();
        Ok(Some(otp::code_at(&details.otp, now)?))
    }

    /// Passwords to change, from the last sync: for each login this account can change, the
    /// people who lost access to it while its password stayed the same. Most recent first.
    /// Saving a new password, or deleting the login, takes it off the list. A login that
    /// signs in without a password has none to change, so it isn't listed; the login it
    /// signs in through is, if they could open that one too. Nor is an archived one.
    pub fn to_change(&self) -> Result<Vec<ToChangeRow>> {
        let roles = self.profile.role_lookup();
        let mut rows = Vec::new();
        for exposure in &self.profile.exposures {
            let Some(item) = self
                .profile
                .items
                .get(&exposure.item_id)
                .filter(|item| !item.deleted && item.format <= ITEM_FORMAT)
            else {
                continue;
            };
            if roles.item_role(item) < Role::Edit {
                continue;
            }
            let folder = match item.folder_id {
                Some(folder_id) if self.profile.folders.contains_key(&folder_id) => {
                    Some(self.cached_folder_name(folder_id)?)
                }
                _ => None,
            };
            let name = match self.cached_overview(item) {
                Some(cached) => {
                    if !cached.sign_in.is_empty() || cached.archived_at.is_some() {
                        continue;
                    }
                    cached.name.clone()
                }
                None => {
                    let overview = item.open_overview(&self.item_key(item)?)?;
                    if overview.sign_in.is_some() || overview.archived.is_some() {
                        continue;
                    }
                    overview.name
                }
            };
            rows.push(ToChangeRow {
                item_id: item.id,
                name,
                folder,
                user_id: exposure.user_id,
                user_name: self.profile.user_name(exposure.user_id),
                since: exposure.since,
            });
        }
        rows.sort_by(|a, b| {
            (b.since, &a.user_name, &a.folder, &a.name).cmp(&(
                a.since,
                &b.user_name,
                &b.folder,
                &b.name,
            ))
        });
        Ok(rows)
    }

    /// A login's history: the current version and the earlier ones the server keeps (up to
    /// ten), newest first, fetched fresh. Editors and managers only. Versions whose
    /// signature doesn't check out are left out, so a server can't slip any in.
    pub fn history(&mut self, item_id: ItemId) -> Result<Vec<HistoryRow>> {
        let path = format!("/v1/items/{item_id}/history");
        let list: ItemHistory = match self.call(|client| client.get(&path, &[]))? {
            Ok(list) => list,
            Err(Failure::Status { code: 404, .. }) if self.server_version()? < (0, 7) => {
                bail!(NEEDS_0_7)
            }
            Err(error) => return Err(error.into()),
        };
        let mut versions = Vec::new();
        for saved in list.versions {
            let item = saved.item;
            let signed =
                self.profile.signed_by_author(&item) && self.profile.author_could_save(&item);
            if item.id != item_id || item.deleted || item.format > ITEM_FORMAT || !signed {
                continue;
            }
            let opened = self.open_version(&item).ok();
            versions.push((saved.saved_at, item, opened));
        }
        let rows = versions
            .iter()
            .enumerate()
            .map(|(index, (saved_at, item, opened))| {
                let before = versions
                    .get(index + 1)
                    .and_then(|(_, _, opened)| opened.as_ref());
                let changes = match (opened, before) {
                    (Some(this), Some(before)) => changes(before, this),
                    (Some(_), None) if item.version == 1 => vec!["created".to_owned()],
                    _ => Vec::new(),
                };
                HistoryRow {
                    version: item.version,
                    author: self.profile.user_name(item.author),
                    saved_at: *saved_at,
                    current: index == 0,
                    readable: opened.is_some(),
                    changes,
                }
            })
            .collect();
        if !self.history.contains_key(&item_id) {
            while self.history.len() >= MAX_HISTORY_CACHED {
                let Some(oldest) = self.history_order.pop_front() else {
                    self.history.clear();
                    break;
                };
                self.history.remove(&oldest);
            }
            self.history_order.push_back(item_id);
        }
        self.history.insert(
            item_id,
            versions.into_iter().map(|(_, item, _)| item).collect(),
        );
        Ok(rows)
    }

    /// Logins deleted in the last 30 days that this account can change, newest first,
    /// fetched fresh; `None` if the server is older than 0.9.0 and keeps none. Deletion
    /// markers and last versions whose signatures don't check out are left out.
    pub fn deleted(&mut self) -> Result<Option<Vec<DeletedRow>>> {
        let list: DeletedItems = match self.call(|client| client.get("/v1/deleted", &[]))? {
            Ok(list) => list,
            Err(Failure::Status { code: 404, .. }) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let signed = |item: &EncryptedItem| {
            self.profile.signed_by_author(item) && self.profile.author_could_save(item)
        };
        let mut rows = Vec::new();
        let mut kept = HashMap::new();
        for entry in list.items {
            let (deleted, last) = (entry.deleted, entry.last);
            if !deleted.deleted
                || last.deleted
                || last.id != deleted.id
                || last.version >= deleted.version
                || last.format > ITEM_FORMAT
                || !signed(&deleted)
                || !signed(&last)
            {
                continue;
            }
            let Ok((overview, _)) = self.open_version(&last) else {
                continue;
            };
            let folder = last
                .folder_id
                .filter(|folder_id| self.profile.folders.contains_key(folder_id))
                .map(|folder_id| self.cached_folder_name(folder_id))
                .transpose()?;
            rows.push(DeletedRow {
                item_id: last.id,
                name: overview.name,
                username: overview.username,
                folder,
                deleted_by: self.profile.user_name(deleted.author),
                deleted_at: entry.deleted_at,
                kept_until: entry.deleted_at + DELETED_KEPT_SECONDS,
            });
            kept.insert(last.id, last);
        }
        self.deleted = kept;
        Ok(Some(rows))
    }

    /// Brings back a login from the list last fetched with [`deleted`](Self::deleted): its
    /// last version, saved as a new one, so everyone who had it gets it again.
    pub fn undelete(&mut self, item_id: ItemId) -> Result<EditOutcome> {
        let last = self
            .deleted
            .get(&item_id)
            .cloned()
            .context("that login isn't in Recently Deleted; look at it again")?;
        let (overview, details) = self.open_version(&last)?;
        self.check_server_takes_items()?;
        let details = self.prepare_details(details)?;
        self.sync_first()?;
        let current = self
            .profile
            .items
            .get(&item_id)
            .filter(|item| item.deleted)
            .cloned()
            .context("that login isn't deleted any more")?;
        let outcome = self.save_version_with(&current, &overview, &details, People::Same, false)?;
        self.deleted.remove(&item_id);
        self.save()?;
        Ok(outcome)
    }

    /// Brings back several logins from the list last fetched with [`deleted`](Self::deleted),
    /// each as [`undelete`](Self::undelete) does, after one sync, a batch at a time with a
    /// 0.19.0 server. `progress` hears how many are done, of how many, at the start and
    /// after each step, and says whether to go on: false stops it there. One someone
    /// brought back or deleted for good meanwhile is left out; one someone changed first
    /// stays as they saved it.
    pub fn undelete_many(
        &mut self,
        item_ids: &[ItemId],
        progress: &mut dyn FnMut(usize, usize) -> bool,
    ) -> Result<UndeletedMany> {
        self.check_server_takes_items()?;
        self.sync_first()?;
        let mut summary = UndeletedMany::default();
        let total = item_ids.len();
        let step_size = (total / 20).clamp(50, BATCH_LOGINS);
        let mut done = 0;
        let mut go_on = progress(done, total);
        for step in item_ids.chunks(step_size) {
            if !go_on {
                break;
            }
            let mut versions = Vec::new();
            for item_id in step {
                let last = self.deleted.get(item_id).cloned();
                let current = self
                    .profile
                    .items
                    .get(item_id)
                    .filter(|item| item.deleted)
                    .cloned();
                let (Some(last), Some(current)) = (last, current) else {
                    summary.gone += 1;
                    continue;
                };
                let (overview, details) = self.open_version(&last)?;
                let details = self.prepare_details(details)?;
                let (item, ..) =
                    self.seal_version_with_pw(&current, &overview, &details, People::Same, false)?;
                versions.push(NewVersion::plain(current, item));
            }
            done += step.len();
            let (saved, changed_first) = self.put_versions(versions)?;
            for item_id in &saved {
                self.deleted.remove(item_id);
            }
            summary.brought_back += saved.len();
            summary.changed_first += changed_first.len();
            go_on = progress(done, total);
        }
        self.save()?;
        Ok(summary)
    }

    /// Deletes a login for good now, instead of after 30 days: the server forgets its
    /// earlier versions, so it can't be brought back.
    pub fn purge(&mut self, item_id: ItemId) -> Result<()> {
        let path = format!("/v1/deleted/{item_id}");
        match self.call(|client| client.delete::<()>(&path))? {
            Ok(()) => {}
            Err(Failure::Status { code: 404, .. }) if self.server_version()? < (0, 9) => {
                bail!(NEEDS_0_9)
            }
            Err(error) => return Err(error.into()),
        }
        self.deleted.remove(&item_id);
        Ok(())
    }

    /// Deletes logins in Recently Deleted for good, each as [`purge`](Self::purge) does:
    /// many to a request with a 0.23.0 server, one at a time with an older one. `progress`
    /// hears how many have gone, of how many, at the start and after each request, and says
    /// whether to go on: false stops it there. Returns how many went. One that can't go
    /// stops it with an error saying how many went before.
    pub fn purge_many(
        &mut self,
        item_ids: &[ItemId],
        progress: &mut dyn FnMut(usize, usize) -> bool,
    ) -> Result<usize> {
        let total = item_ids.len();
        let mut done = 0;
        let mut go_on = progress(done, total);
        while go_on && done < total {
            let step = match self.server_purges_batches {
                Some(false) => 1,
                _ => PURGE_STEP_LOGINS,
            };
            let now = &item_ids[done..total.min(done + step)];
            match self.purge_step(now) {
                Ok(true) => {}
                // An older server: one at a time from here.
                Ok(false) => continue,
                Err(error) if done == 0 => return Err(error),
                Err(error) => {
                    return Err(
                        error.context(format!("deleted {done} of {total} for good, then stopped"))
                    );
                }
            }
            done += now.len();
            go_on = progress(done, total);
        }
        Ok(done)
    }

    /// Deletes some logins for good in one request, or one alone as `purge` does. False if
    /// the server can't take several, and none went.
    fn purge_step(&mut self, item_ids: &[ItemId]) -> Result<bool> {
        if let [item_id] = item_ids {
            self.purge(*item_id)?;
            return Ok(true);
        }
        let request = PurgeItemsRequest {
            item_ids: item_ids.to_vec(),
        };
        match self.call(|client| client.post::<_, ()>("/v1/deleted/purge", &request))? {
            Ok(()) => {}
            // 405 from a server before 0.23.0, 404 before 0.9.0: never an unknown login.
            Err(Failure::Status {
                code: 404 | 405, ..
            }) => {
                self.server_purges_batches = Some(false);
                return Ok(false);
            }
            Err(error) => return Err(error.into()),
        }
        self.server_purges_batches = Some(true);
        for item_id in item_ids {
            self.deleted.remove(item_id);
        }
        Ok(true)
    }

    /// One version from the history last fetched with [`history`](Self::history), decrypted.
    pub fn history_version(&self, item_id: ItemId, version: u64) -> Result<(Overview, Details)> {
        let item = self
            .history
            .get(&item_id)
            .and_then(|versions| versions.iter().find(|item| item.version == version))
            .context("that version isn't in the history; look at the history again")?;
        self.open_version(item)
    }

    /// Brings back an earlier version's name, username, website, password, notes and
    /// one-time code, as a new version on top of the latest. Who has the login stays as it
    /// is. Passwords to change stay listed, as the old password isn't a new one.
    pub fn restore(&mut self, item_id: ItemId, version: u64) -> Result<EditOutcome> {
        let (overview, details) = self.history_version(item_id, version)?;
        self.check_server_takes_items()?;
        let details = self.prepare_details(details)?;
        self.sync_first()?;
        let current = self.live_item(item_id)?.clone();
        if current.version == version {
            bail!("that's already the current version");
        }
        let outcome = self.save_version_with(&current, &overview, &details, People::Same, false)?;
        self.save()?;
        Ok(outcome)
    }

    fn open_version(&self, item: &EncryptedItem) -> Result<(Overview, Details)> {
        let key = self.item_key(item)?;
        Ok((item.open_overview(&key)?, item.open_details(&key)?))
    }

    /// What the server says it is and can do, asked at most every few minutes over the
    /// connection already open: some actions depend on it, and a server updated meanwhile
    /// shows within that time.
    fn server_health(&self) -> Result<Health> {
        match &*self.health.borrow() {
            HealthCache::Known(asked, health) if asked.elapsed() < HEALTH_KEPT => {
                return Ok(health.clone());
            }
            HealthCache::Unreachable(asked, message)
                if asked.elapsed() < HEALTH_OFFLINE_COOLDOWN =>
            {
                return Err(Failure::Transport(message.clone()).into());
            }
            _ => {}
        }
        match self.connection.client.get::<Health>("/v1/health", &[]) {
            Ok(health) => {
                *self.health.borrow_mut() = HealthCache::Known(Instant::now(), health.clone());
                Ok(health)
            }
            Err(Failure::Transport(message)) => {
                *self.health.borrow_mut() =
                    HealthCache::Unreachable(Instant::now(), message.clone());
                Err(Failure::Transport(message).into())
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Whether the team takes devices that keep their keys protected by a password alone,
    /// and who has one: for its owner. None if the server is older than 0.55.0.
    pub fn software_devices(&mut self) -> Result<Option<SoftwareDevices>> {
        match self.call(|client| client.get("/v1/software-devices", &[]))? {
            Ok(devices) => Ok(Some(devices)),
            Err(Failure::Status { code: 404, .. }) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// Takes such devices from now on, or no longer (owner only). Those added already stay.
    pub fn take_software_devices(&mut self, allowed: bool) -> Result<()> {
        let request = SoftwareDevicesRequest { allowed };
        match self.call(|client| client.put::<_, ()>("/v1/software-devices", &request))? {
            Ok(()) => Ok(()),
            Err(Failure::Status {
                code: 404 | 405, ..
            }) => bail!(NEEDS_0_55),
            Err(error) => Err(error.into()),
        }
    }

    /// The server's version, as (major, minor).
    fn server_version(&self) -> Result<(u64, u64)> {
        let health: Health = self.server_health()?;
        let mut parts = health
            .version
            .split('.')
            .map(|part| part.parse().unwrap_or(0));
        Ok((parts.next().unwrap_or(0), parts.next().unwrap_or(0)))
    }

    /// Starts adding a device to this account: returns the line to copy to it. The new
    /// device then shows a code, which goes to [`send_account_to_new_device`](Self::send_account_to_new_device).
    /// It expires after ten minutes.
    pub fn start_adding_device(&mut self) -> Result<DeviceSetupLine> {
        self.cancel_adding_device();
        let transfer: DeviceTransfer =
            match self.call(|client| client.post_empty("/v1/device-transfers"))? {
                Ok(transfer) => transfer,
                Err(Failure::Status { code: 404, .. }) => bail!(NEEDS_0_8),
                // At the most devices an account can have: the server says which to remove.
                Err(Failure::Status { code: 409, body }) => match body["error"].as_str() {
                    Some(message) => bail!("{message}"),
                    None => bail!("this account has as many devices as it can have"),
                },
                Err(error) => return Err(error.into()),
            };
        self.adding_device = Some((transfer.id, transfer.token.clone()));
        Ok(DeviceSetupLine {
            server: self.profile.server.clone(),
            token: transfer.token,
            owner_fingerprint: self.profile.owner.fingerprint(),
        })
    }

    /// The new device's name, once it has joined with the setup line.
    pub fn new_device(&mut self) -> Result<Option<String>> {
        let state = self.transfer_state()?;
        Ok(state
            .transfer_key
            .and(state.device_name.map(|name| clean_device_name(&name))))
    }

    /// Sends this account's secret to the new device, sealed for its one-time key, if
    /// `code` is the one it shows. Returns its name. The new device then finishes on its
    /// own.
    pub fn send_account_to_new_device(
        &mut self,
        code: &str,
        secret: &AccountSecret,
    ) -> Result<String> {
        let (id, token) = self
            .adding_device
            .clone()
            .context("start adding a device first")?;
        let state = self.transfer_state()?;
        let key = state
            .transfer_key
            .context("the new device hasn't joined yet: paste the setup line into it first")?;
        let tidy = |code: &str| {
            code.chars()
                .filter(char::is_ascii_alphanumeric)
                .collect::<String>()
                .to_ascii_lowercase()
        };
        if tidy(code) != tidy(&transfer_code(&token, &key)) {
            bail!(
                "that isn't the code: check it against your new device. If you typed exactly \
                 what it shows, stop: something between the two devices isn't passing things \
                 on honestly"
            );
        }
        if AccountKeys::derive(secret).public() != self.keys.public() {
            bail!("that secret isn't this account's");
        }
        let request = SendAccountSecretRequest {
            wrapped_secret: secret.seal_for_new_device(&key, &token)?,
            handover: Some(self.handover()?.seal(&self.keys, &key, &token)?),
        };
        let path = format!("/v1/device-transfers/{id}/secret");
        let () = self.call(|client| client.put(&path, &request))??;
        self.adding_device = None;
        Ok(state
            .device_name
            .map(|name| clean_device_name(&name))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "the new device".into()))
    }

    /// How far this device has seen everything, and what it keeps whatever the server
    /// says, for a new device of this account to start from (see
    /// `keystead_core::handover`). Each login's version is left out if there are so many
    /// that it wouldn't fit in a request.
    fn handover(&self) -> Result<Handover> {
        Ok(self.handover_json()?.0)
    }

    /// Builds `Handover` and its serialized JSON once, prioritizing live item rollback
    /// versions over historical dropped `seen.items` and `item_entries` if approaching
    /// `HANDOVER_MOST`.
    fn handover_json(&self) -> Result<(Handover, Vec<u8>)> {
        let profile = &self.profile;
        let live_items: std::collections::BTreeMap<ItemId, u64> = profile
            .items
            .values()
            .map(|item| (item.id, item.version))
            .collect();
        let mut items = profile.seen.items.clone();
        for (&id, &version) in &live_items {
            let seen = items.entry(id).or_insert(0);
            *seen = (*seen).max(version);
        }
        let mut folders = profile.seen.folders.clone();
        let mut folder_pins = profile.folder_pins.clone();
        for (&folder_id, record) in &profile.folders {
            let (generation, revision) = record.reach();
            let seen = folders.entry(folder_id).or_insert((0, 0));
            *seen = (seen.0.max(generation), seen.1.max(revision));
            if let std::collections::btree_map::Entry::Vacant(pin) = folder_pins.entry(folder_id)
                && let Ok(keys) = self.cached_folder_keys(folder_id)
                && let Some(first) = keys.last()
            {
                pin.insert(first.pin(folder_id));
            }
        }
        let group_ids = profile
            .team_groups
            .iter()
            .filter_map(|info| info.entries.first().map(|entry| entry.group_id))
            .chain(profile.groups.keys().copied())
            .chain(profile.seen.groups.keys().copied());
        let groups = group_ids
            .map(|group_id| (group_id, self.group_seen(group_id)))
            .filter(|&(_, revision)| revision > 0)
            .collect();
        let mut item_entries = profile.seen.item_entries.clone();
        for (&item_id, entries) in &profile.item_entries {
            if let Some(latest) = entries.last() {
                let seen = item_entries.entry(item_id).or_insert(0);
                *seen = (*seen).max(latest.revision);
            }
        }
        let mut outside_folders = profile.seen.outside_folders.clone();
        for (&folder_id, entries) in &profile.outside_folders {
            if let Some(latest) = entries.last()
                && outside_folders
                    .get(&folder_id)
                    .is_none_or(|&(seen, _)| seen <= latest.revision)
            {
                outside_folders.insert(folder_id, (latest.revision, latest.signature_digest()));
            }
        }
        let mut handover = Handover {
            items,
            folders,
            groups,
            item_entries,
            outside_folders,
            key_revisions: profile.key_revisions.clone(),
            removals: profile.removals.clone(),
            folder_pins,
            membership: if profile.item_roles {
                3
            } else if profile.signed_roles {
                2
            } else {
                u8::from(profile.membership)
            },
            escrow_off_at: profile.escrow_off_at,
            recovered_personal_keys: profile.recovered_personal_keys.clone(),
        };
        let mut json = serde_json::to_vec(&handover)?;
        if json.len() > HANDOVER_MOST && handover.items.len() > live_items.len() {
            handover.items = live_items;
            json = serde_json::to_vec(&handover)?;
        }
        if json.len() > HANDOVER_MOST && !handover.item_entries.is_empty() {
            handover.item_entries.clear();
            json = serde_json::to_vec(&handover)?;
        }
        if json.len() > HANDOVER_MOST {
            handover.items.clear();
            json = serde_json::to_vec(&handover)?;
        }
        Ok((handover, json))
    }

    /// Stops waiting for a new device; the setup line stops working.
    pub fn cancel_adding_device(&mut self) {
        if let Some((id, _)) = self.adding_device.take() {
            let path = format!("/v1/device-transfers/{id}");
            // Best effort: it expires by itself anyway.
            let _ = self.call(|client| client.delete::<()>(&path));
        }
    }

    fn transfer_state(&mut self) -> Result<DeviceTransferState> {
        let (id, _) = self
            .adding_device
            .clone()
            .context("start adding a device first")?;
        let path = format!("/v1/device-transfers/{id}");
        match self.call(|client| client.get(&path, &[]))? {
            Ok(state) => Ok(state),
            Err(Failure::Status { code: 404, .. }) => {
                self.adding_device = None;
                bail!("adding a device expired after ten minutes; start again")
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Takes a login off the list of passwords to change for one person: someone who can
    /// change it decided it doesn't need changing.
    pub fn dismiss(&mut self, item_id: ItemId, user: UserId) -> Result<()> {
        let path = format!("/v1/items/{item_id}/exposures/{user}");
        let () = self.call(|client| client.delete(&path))??;
        self.profile
            .exposures
            .retain(|exposure| (exposure.item_id, exposure.user_id) != (item_id, user));
        self.save()
    }

    /// Takes every login off the list for one person, as when they only moved teams.
    /// Returns how many.
    pub fn dismiss_all(&mut self, user: UserId) -> Result<usize> {
        let items: Vec<ItemId> = self
            .to_change()?
            .into_iter()
            .filter(|row| row.user_id == user)
            .map(|row| row.item_id)
            .collect();
        self.with_coalesced_save(|vault| {
            for &item_id in &items {
                vault.dismiss(item_id, user)?;
            }
            Ok(items.len())
        })
    }

    /// Takes a login off the list of passwords to change for everyone listed on it,
    /// saving the profile once. Returns how many people's entries were dismissed.
    pub fn dismiss_item(&mut self, item_id: ItemId) -> Result<usize> {
        let users: Vec<UserId> = self
            .to_change()?
            .into_iter()
            .filter(|row| row.item_id == item_id)
            .map(|row| row.user_id)
            .collect();
        self.with_coalesced_save(|vault| {
            for &user in &users {
                vault.dismiss(item_id, user)?;
            }
            Ok(users.len())
        })
    }

    pub fn find_item(&self, name: &str, folder: Option<&str>) -> Result<ItemId> {
        let folder_id = folder
            .map(|folder| self.find_folder_cached(folder))
            .transpose()?;
        let _ = self.ensure_overviews();
        let mut matches = Vec::new();
        for item in self.openable_items() {
            if folder_id.is_some_and(|folder_id| Some(folder_id) != item.folder_id) {
                continue;
            }
            let item_name = match self.cached_overview(item) {
                Some(cached) => cached.name.clone(),
                None => item.open_overview(&self.item_key(item)?)?.name,
            };
            if item_name == name {
                matches.push(item.id);
            }
        }
        match matches.as_slice() {
            [item_id] => Ok(*item_id),
            [] => bail!("no login named {name:?}"),
            _ => bail!("several logins are named {name:?}; add --folder"),
        }
    }

    /// Decrypts one item, details included.
    pub fn open_item(&self, item_id: ItemId) -> Result<(Overview, Details)> {
        let item = self.live_item(item_id)?;
        let key = self.item_key(item)?;
        Ok((item.open_overview(&key)?, item.open_details(&key)?))
    }

    /// Adds a login to a folder, or with no folder as your own: only you can open it until
    /// you share it.
    pub fn add(
        &mut self,
        folder: Option<&str>,
        overview: Overview,
        details: Details,
    ) -> Result<ItemId> {
        self.check_server_takes_items()?;
        let overview = self.prepare_overview(&overview)?;
        let details = without_password(&overview, self.prepare_details(details)?);
        fields_named_once(&overview, &details)?;
        self.sync_first()?;
        let folder_id = folder
            .map(|folder| self.folder_or_level(folder))
            .transpose()?;
        let id = self.put_new(folder_id, &overview, &details)?;
        self.save()?;
        Ok(id)
    }

    /// Saves a new login in a folder, or as this account's own; the caller saves the
    /// profile.
    fn put_new(
        &mut self,
        folder_id: Option<FolderId>,
        overview: &Overview,
        details: &Details,
    ) -> Result<ItemId> {
        let request = self.new_version(folder_id, overview, details)?;
        let id = request.item.id;
        self.put_each(vec![request])?;
        Ok(id)
    }

    /// The first version of a new login, sealed for its folder or for this account, ready
    /// to save.
    fn new_version(
        &mut self,
        folder_id: Option<FolderId>,
        overview: &Overview,
        details: &Details,
    ) -> Result<PutItemRequest> {
        if let Some(folder_id) = folder_id {
            self.folder_ready(folder_id)?;
        }
        let me = self.profile.user_id;
        let id = ItemId::random();
        let key = ItemKey::generate();
        let mut keys = ItemKeys::default();
        let at = match folder_id {
            Some(folder_id) => {
                let folder_key = self.cached_folder_key(folder_id)?;
                keys.folder = Some(key.seal_for_folder(id, folder_id, &folder_key));
                ItemVersion {
                    id,
                    folder_id: Some(folder_id),
                    owner: None,
                    version: 1,
                    author: me,
                }
            }
            None => {
                keys.owner = Some(key.seal_for_owner(id, me, &self.keys));
                ItemVersion {
                    id,
                    folder_id: None,
                    owner: Some(me),
                    version: 1,
                    author: me,
                }
            }
        };
        Ok(PutItemRequest {
            base_version: None,
            item: EncryptedItem::seal(at, &key, keys, &self.keys, overview, details)?,
            roles: Vec::new(),
            group_roles: Vec::new(),
            password_changed: false,
            entry: None,
        })
    }

    /// Saves new logins' first versions: in one request to a server that takes several
    /// (0.19.0 and later). Otherwise, or if that doesn't work out, one at a time as
    /// before, so the first that can't be saved says why, and those before it stay saved.
    /// Saves versions a batch at a time, under the size a request can be behind nginx.
    fn put_batches(&mut self, requests: Vec<PutItemRequest>) -> Result<()> {
        let mut batch = Vec::new();
        let mut batch_bytes = 0;
        for request in requests {
            let bytes = approx_request_bytes(&request);
            if !batch.is_empty()
                && (batch.len() == BATCH_LOGINS || batch_bytes + bytes > BATCH_BYTES)
            {
                self.put_batch(std::mem::take(&mut batch))?;
                batch_bytes = 0;
            }
            batch.push(request);
            batch_bytes += bytes;
        }
        self.put_batch(batch)
    }

    fn put_batch(&mut self, requests: Vec<PutItemRequest>) -> Result<()> {
        if requests.len() < 2 || self.server_takes_batches == Some(false) {
            return self.put_each(requests);
        }
        let batch = PutItemsRequest { items: requests };
        match self.call(|client| client.post::<_, SavedItems>("/v1/items", &batch))? {
            Ok(saved) => {
                if saved.items.len() != batch.items.len() {
                    bail!("the server answered with other logins than were saved");
                }
                let saved = batch
                    .items
                    .iter()
                    .zip(saved.items)
                    .map(|(request, saved)| kept(&request.item, saved))
                    .collect::<Result<Vec<_>>>()?;
                for item in saved {
                    self.profile.items.insert(item.id, item);
                }
                for request in batch.items {
                    if let Some(entry) = request.entry {
                        self.keep_item_entry(entry);
                    }
                }
                self.server_takes_batches = Some(true);
                return Ok(());
            }
            Err(Failure::Status {
                code: 404 | 405, ..
            }) => self.server_takes_batches = Some(false),
            Err(_) => {}
        }
        self.put_each(batch.items)
    }

    /// Saves versions one request each.
    fn put_each(&mut self, requests: Vec<PutItemRequest>) -> Result<()> {
        for request in requests {
            let path = format!("/v1/items/{}", request.item.id);
            let saved: EncryptedItem = self.call(|client| client.put(&path, &request))??;
            self.profile
                .items
                .insert(request.item.id, kept(&request.item, saved)?);
            if let Some(entry) = request.entry {
                self.keep_item_entry(entry);
            }
        }
        Ok(())
    }

    /// The next entry of a login that a version stops sharing directly with anyone, if
    /// its sharing is signed.
    fn entry_sharing_with_nobody(&mut self, current: &EncryptedItem) -> Result<Option<ItemEntry>> {
        let signed = self
            .profile
            .item_entries
            .get(&current.id)
            .is_some_and(|entries| !entries.is_empty());
        if !signed {
            return Ok(None);
        }
        let mut entry = self.item_entry_base(current)?;
        for user in entry.members.clone() {
            entry.drop_member(user);
        }
        for group in entry.groups.clone() {
            entry.drop_group(group);
        }
        entry.sign(self.profile.user_id, &self.keys);
        Ok(Some(entry))
    }

    /// Every login this account can open, from the local copy, in a KeePass file (.kdbx)
    /// encrypted with `passphrase`: each folder a group (nested by name, even when empty),
    /// and logins outside folders at the top. It opens in KeePassXC or KeePass and
    /// imports back. Built in memory; the caller saves it.
    pub fn export_kdbx(&self, passphrase: &str) -> Result<KdbxExport> {
        self.prepare_export_kdbx(passphrase)?.encrypt(passphrase)
    }

    /// Decrypts every openable login into an in-memory [`PreparedKdbx`] so the expensive
    /// Argon2id KDF + KDBX encryption can run without holding a lock on [`Vault`].
    pub fn prepare_export_kdbx(&self, passphrase: &str) -> Result<PreparedKdbx> {
        if passphrase.chars().count() < MIN_EXPORT_PASSPHRASE {
            bail!(
                "use a passphrase of at least {MIN_EXPORT_PASSPHRASE} characters: anyone with \
                 the file can try to guess it"
            );
        }
        let mut writer = KdbxWriter::new();
        let mut folders = HashMap::new();
        for &folder_id in self.profile.folders.keys() {
            let name = self.cached_folder_name(folder_id)?;
            writer.folder(&name);
            folders.insert(folder_id, name);
        }
        let mut left_out = self.too_new();
        for item in self.openable_items() {
            let folder = item
                .folder_id
                .and_then(|folder_id| folders.get(&folder_id))
                .map(String::as_str);
            let opened = self
                .item_key(item)
                .and_then(|key| Ok((item.open_overview(&key)?, item.open_details(&key)?)));
            match opened {
                Ok((overview, details)) => writer.add(folder, &overview, &details),
                Err(_) => left_out += 1,
            }
        }
        Ok(PreparedKdbx { writer, left_out })
    }

    /// What importing these logins would do, after a sync: which folders they go into
    /// (existing ones you can edit, or new ones), how many stay your own, and what's left
    /// out. Logins without a folder go into `unfiled` if given, or stay your own.
    pub fn plan_import(
        &mut self,
        logins: &[ImportedLogin],
        unfiled: Option<&str>,
    ) -> Result<ImportPlan> {
        self.sync_first()?;
        Ok(self.plan(logins, unfiled)?.0)
    }

    /// Imports these logins as [`plan_import`](Self::plan_import) says: creates the new
    /// folders and adds every login that isn't left out. Folders are created only for you;
    /// share them afterwards.
    pub fn import(
        &mut self,
        logins: &[ImportedLogin],
        unfiled: Option<&str>,
    ) -> Result<ImportSummary> {
        self.import_reporting(logins, unfiled, &mut |_, _| true)
    }

    /// [`import`](Self::import), telling `progress` how many logins are imported, of how
    /// many, at the start and after each batch, about a twentieth of them (20 to 200), and
    /// asking it whether to go on: false stops it after the batch under way.
    pub fn import_reporting(
        &mut self,
        logins: &[ImportedLogin],
        unfiled: Option<&str>,
        progress: &mut dyn FnMut(usize, usize) -> bool,
    ) -> Result<ImportSummary> {
        self.check_server_takes_items()?;
        if logins.iter().any(|login| !login.details.otp.is_empty()) {
            let health: Health = self.server_health()?;
            if health.item_format < 4 {
                bail!(NEEDS_0_6);
            }
        }
        self.sync_first()?;
        self.with_coalesced_save(|vault| {
            let (plan, destinations) = vault.plan(logins, unfiled)?;
            let fields_into_notes = plan.fields_into_notes;
            let mut summary = ImportSummary {
                duplicates: plan.duplicates,
                left_out: plan.view_only.iter().map(|(_, count)| count).sum(),
                ..ImportSummary::default()
            };
            let mut folder_ids: HashMap<String, FolderId> = HashMap::new();
            // The levels above new folders, which have no logins of their own (see `plan`).
            for level in plan
                .folders
                .iter()
                .filter(|folder| folder.new && folder.logins == 0)
            {
                let folder_id = vault.create_folder(&level.name)?;
                summary.folders_created += 1;
                folder_ids.insert(level.name.clone(), folder_id);
            }
            // Saved a batch at a time, under the 2 MB a request can be behind nginx, and small
            // enough for the progress to move.
            let total = destinations
                .iter()
                .filter(|destination| !matches!(destination, Destination::LeftOut))
                .count();
            let step = (total / 20).clamp(20.min(total.max(1)), BATCH_LOGINS);
            let mut go_on = progress(0, total);
            let mut batch = Vec::new();
            let mut batch_bytes = 0;
            for (login, destination) in logins.iter().zip(destinations) {
                if matches!(destination, Destination::LeftOut) {
                    continue;
                }
                if !go_on {
                    summary.stopped = true;
                    break;
                }
                let folder_id = match destination {
                    Destination::LeftOut => continue,
                    Destination::Own => None,
                    Destination::Folder(folder_id) => Some(folder_id),
                    Destination::NewFolder(name) => Some(match folder_ids.get(&name) {
                        Some(&folder_id) => folder_id,
                        None => {
                            let folder_id = vault.create_folder(&name)?;
                            summary.folders_created += 1;
                            folder_ids.insert(name, folder_id);
                            folder_id
                        }
                    }),
                };
                let mut overview = login.overview.clone();
                if overview.name.trim().is_empty() {
                    overview.name = "Untitled".to_owned();
                }
                let older = !login.details.fields.is_empty() || !overview.description.is_empty();
                let request = if fields_into_notes && older {
                    let details = crate::import::fields_into_notes(&overview, &login.details);
                    overview.description.clear();
                    vault.new_version(folder_id, &overview, &details)?
                } else {
                    vault.new_version(folder_id, &overview, &login.details)?
                };
                let bytes = approx_request_bytes(&request);
                if !batch.is_empty() && batch_bytes + bytes > BATCH_BYTES {
                    summary.added += batch.len();
                    vault.put_batch(std::mem::take(&mut batch))?;
                    batch_bytes = 0;
                    go_on = progress(summary.added, total);
                }
                batch.push(request);
                batch_bytes += bytes;
                if batch.len() == step {
                    summary.added += batch.len();
                    vault.put_batch(std::mem::take(&mut batch))?;
                    batch_bytes = 0;
                    go_on = progress(summary.added, total);
                }
            }
            if !batch.is_empty() {
                summary.added += batch.len();
                vault.put_batch(batch)?;
                progress(summary.added, total);
            }
            Ok(summary)
        })
    }

    /// Where each login goes, and the plan that adds up to.
    fn plan(
        &self,
        logins: &[ImportedLogin],
        unfiled: Option<&str>,
    ) -> Result<(ImportPlan, Vec<Destination>)> {
        let me = self.profile.user_id;
        let _ = self.ensure_overviews();
        // Existing folders by name: one you can edit if there's such a one, else any.
        let mut folders: HashMap<String, (FolderId, Role)> = HashMap::new();
        for &folder_id in self.profile.folders.keys() {
            let name = self.cached_folder_name(folder_id)?;
            let role = self.profile.folder_role(folder_id);
            let better = folders.get(&name).is_none_or(|&(_, known)| role > known);
            if better {
                folders.insert(name, (folder_id, role));
            }
        }
        // What's already here, to leave out: by folder (or your own), name and username.
        let mut existing: HashSet<(Option<FolderId>, String, String)> = HashSet::new();
        for item in self.openable_items() {
            let mine = item.folder_id.is_none() && item.owner == Some(me);
            if item.folder_id.is_none() && !mine {
                continue;
            }
            let (name, username) = match self.cached_overview(item) {
                Some(cached) => (cached.name.clone(), cached.username.clone()),
                None => {
                    let overview = item.open_overview(&self.item_key(item)?)?;
                    (overview.name, overview.username)
                }
            };
            existing.insert((item.folder_id, name, username));
        }

        let mut plan = ImportPlan::default();
        let mut counts: Vec<(String, bool, usize)> = Vec::new();
        let mut view_only: Vec<(String, usize)> = Vec::new();
        let mut destinations = Vec::with_capacity(logins.len());
        for login in logins {
            let folder = login.folder.as_deref().or(unfiled);
            let destination = match folder {
                None => Destination::Own,
                Some(name) => match folders.get(name) {
                    Some(&(_, Role::View)) => Destination::LeftOut,
                    Some(&(folder_id, _)) => Destination::Folder(folder_id),
                    None => Destination::NewFolder(name.to_owned()),
                },
            };
            let place = match destination {
                Destination::Folder(folder_id) => Some(Some(folder_id)),
                Destination::Own => Some(None),
                _ => None,
            };
            let duplicate = place.is_some_and(|folder_id| {
                existing.contains(&(
                    folder_id,
                    login.overview.name.clone(),
                    login.overview.username.clone(),
                ))
            });
            let destination = if duplicate {
                plan.duplicates += 1;
                Destination::LeftOut
            } else {
                destination
            };
            match (&destination, folder) {
                (Destination::LeftOut, Some(name)) if !duplicate => {
                    match view_only.iter_mut().find(|(known, _)| known == name) {
                        Some((_, count)) => *count += 1,
                        None => view_only.push((name.to_owned(), 1)),
                    }
                }
                (Destination::Own, _) => plan.own += 1,
                (Destination::Folder(_) | Destination::NewFolder(_), Some(name)) => {
                    let new = matches!(destination, Destination::NewFolder(_));
                    match counts.iter_mut().find(|(known, _, _)| known == name) {
                        Some((_, _, count)) => *count += 1,
                        None => counts.push((name.to_owned(), new, 1)),
                    }
                }
                _ => {}
            }
            if !matches!(destination, Destination::LeftOut) && !login.details.otp.is_empty() {
                plan.one_time_codes += 1;
            }
            if !matches!(destination, Destination::LeftOut) && !login.details.fields.is_empty() {
                plan.custom_fields += 1;
            }
            destinations.push(destination);
        }
        let described = logins
            .iter()
            .any(|login| !login.overview.description.is_empty());
        if plan.custom_fields > 0 || described {
            plan.fields_into_notes = self.server_health()?.item_format < 5;
        }
        // The levels above a new folder that aren't folders yet become folders too, with no
        // logins of their own, so every level apps show is a folder you can open and add to.
        let new: Vec<String> = counts
            .iter()
            .filter(|(_, new, _)| *new)
            .map(|(name, _, _)| name.clone())
            .collect();
        for name in new {
            let parts: Vec<&str> = name.split(FOLDER_SEPARATOR).collect();
            for depth in 1..parts.len() {
                let above = parts[..depth].join(FOLDER_SEPARATOR);
                if !folders.contains_key(&above)
                    && !counts.iter().any(|(known, ..)| *known == above)
                {
                    counts.push((above, true, 0));
                }
            }
        }
        counts.sort();
        plan.folders = counts
            .into_iter()
            .map(|(name, new, logins)| ImportFolder { name, new, logins })
            .collect();
        plan.view_only = view_only;
        Ok((plan, destinations))
    }

    /// Saves new contents for a login (name, username, website, tags, password and notes)
    /// on top of the latest version this device has seen. Its folder and who can open it
    /// stay as they are. Start from `open_item` to keep what isn't changing.
    pub fn update(
        &mut self,
        item_id: ItemId,
        overview: &Overview,
        details: &Details,
    ) -> Result<EditOutcome> {
        if overview.name.trim().is_empty() {
            bail!("a login needs a name");
        }
        self.check_server_takes_items()?;
        let overview = self.prepare_overview(overview)?;
        if overview
            .sign_in
            .as_ref()
            .is_some_and(|sign_in| sign_in.login == Some(item_id))
        {
            bail!("a login can't sign in with itself");
        }
        if overview
            .related
            .iter()
            .any(|related| related.login == item_id)
        {
            bail!("a login can't be related to itself");
        }
        let details = without_password(&overview, self.prepare_details(details.clone())?);
        fields_named_once(&overview, &details)?;
        self.sync_first()?;
        let current = self.live_item(item_id)?.clone();
        let outcome = self.save_version(&current, &overview, &details, People::Same)?;
        self.save()?;
        Ok(outcome)
    }

    /// Deletes a login for everyone who can open it: a signed version marked deleted, which
    /// everyone's sync then removes. If someone saved a newer version first, nothing is
    /// deleted and the local copy takes their version, so it can be looked at first.
    pub fn delete(&mut self, item_id: ItemId) -> Result<EditOutcome> {
        self.check_server_takes_items()?;
        self.sync_first()?;
        let current = self.live_item(item_id)?.clone();
        let (_, keys) = self.next_keys(&current)?;
        let tombstone = EncryptedItem::tombstone(self.next_version(&current), keys, &self.keys);
        let outcome = self.put_version(&current, tombstone, Vec::new(), Vec::new(), false)?;
        self.save()?;
        Ok(outcome)
    }

    /// Deletes several logins for everyone who can open them, as [`delete`](Self::delete)
    /// does each, after one sync, and a batch at a time with a 0.19.0 server. A batch is
    /// saved whole or not at all, so one with a login someone changed first is deleted one
    /// by one, leaving that login as they saved it. Logins you can only view are left out.
    pub fn delete_many(&mut self, item_ids: &[ItemId]) -> Result<DeletedMany> {
        self.delete_many_reporting(item_ids, &mut |_, _| {})
    }

    /// [`delete_many`](Self::delete_many), telling `progress` how many of the logins that
    /// can be deleted (not those you can only view) are done, of how many, at the start and
    /// after each step, for a progress bar. One someone changed first counts as done.
    pub fn delete_many_reporting(
        &mut self,
        item_ids: &[ItemId],
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<DeletedMany> {
        self.check_server_takes_items()?;
        self.sync_first()?;
        let mut summary = DeletedMany::default();
        let mut deletable = Vec::new();
        {
            let roles = self.profile.role_lookup();
            for &item_id in item_ids {
                let current = self.live_item(item_id)?;
                if roles.item_role(current) == Role::View {
                    summary.view_only += 1;
                } else {
                    deletable.push(current.clone());
                }
            }
        }
        let total = deletable.len();
        let step_size = (total / 20).clamp(50, BATCH_LOGINS);
        let mut done = 0;
        progress(done, total);
        for step in deletable.chunks(step_size) {
            let mut chunk = Vec::new();
            for current in step {
                let (_, keys) = self.next_keys(current)?;
                let tombstone =
                    EncryptedItem::tombstone(self.next_version(current), keys, &self.keys);
                chunk.push(NewVersion::plain(current.clone(), tombstone));
            }
            done += step.len();
            let (saved, changed_first) = self.put_versions(chunk)?;
            summary.deleted += saved.len();
            summary.changed_first += changed_first.len();
            progress(done, total);
        }
        self.save()?;
        Ok(summary)
    }

    /// Saves each new version on top of the current one it goes with, all in one request
    /// with a 0.19.0 server. One the server refuses whole, such as for a login someone
    /// changed first, goes one by one, leaving such a login as they saved it. Returns the
    /// logins saved, and those someone changed first. The caller saves the profile.
    fn put_versions(&mut self, versions: Vec<NewVersion>) -> Result<(Vec<ItemId>, Vec<ItemId>)> {
        if versions.len() > 1 && self.server_takes_batches != Some(false) {
            let batch = PutItemsRequest {
                items: versions
                    .iter()
                    .map(|version| PutItemRequest {
                        base_version: Some(version.current.version),
                        item: version.item.clone(),
                        roles: version.roles.clone(),
                        group_roles: version.group_roles.clone(),
                        password_changed: version.password_changed,
                        entry: version.entry.clone(),
                    })
                    .collect(),
            };
            match self.call(|client| client.post::<_, SavedItems>("/v1/items", &batch))? {
                Ok(saved) if saved.items.len() == batch.items.len() => {
                    let mut ids = Vec::new();
                    for (request, saved) in batch.items.into_iter().zip(saved.items) {
                        let saved = kept(&request.item, saved)?;
                        if let Some(entry) = request.entry {
                            self.keep_item_entry(entry);
                        }
                        // Deleted, or with a new password, the server forgets who could
                        // have seen the old one too.
                        if request.password_changed || saved.deleted {
                            self.profile
                                .exposures
                                .retain(|exposure| exposure.item_id != saved.id);
                        }
                        ids.push(saved.id);
                        self.profile.items.insert(saved.id, saved);
                    }
                    self.server_takes_batches = Some(true);
                    return Ok((ids, Vec::new()));
                }
                Err(Failure::Status {
                    code: 404 | 405, ..
                }) => self.server_takes_batches = Some(false),
                // Not saved, such as for a login someone changed first: one by one.
                _ => {}
            }
        }
        let mut ids = Vec::new();
        let mut changed_first = Vec::new();
        for version in versions {
            let id = version.current.id;
            let outcome = self.put_version_with(
                &version.current,
                version.item,
                (version.roles, version.group_roles, version.entry),
                version.password_changed,
            )?;
            match outcome {
                EditOutcome::Saved { .. } => ids.push(id),
                EditOutcome::Conflict { .. } => changed_first.push(id),
            }
        }
        Ok((ids, changed_first))
    }

    /// Saves a new password on top of the latest version this device has seen.
    pub fn edit(&mut self, item_id: ItemId, password: &str) -> Result<EditOutcome> {
        self.check_server_takes_items()?;
        self.sync_first()?;
        let current = self.live_item(item_id)?.clone();
        let key = self.item_key(&current)?;
        let overview = current.open_overview(&key)?;
        let mut details = current.open_details(&key)?;
        let password_changed = details.password != password;
        details.password = password.to_owned();
        let outcome = self.save_version_with_pw(
            &current,
            &overview,
            &details,
            People::Same,
            password_changed,
        )?;
        self.save()?;
        Ok(outcome)
    }

    /// Moves a login to another folder, or out of folders as your own (`None`), in a new
    /// version with a new key. Everyone who had it only through its old folder loses it,
    /// and its password goes on their passwords to change; people and groups it's shared
    /// with directly keep it. A login in no folder can only be moved by its owner.
    pub fn move_item(&mut self, item_id: ItemId, to: Option<&str>) -> Result<EditOutcome> {
        self.check_server_takes_items()?;
        if self.server_version()? < (0, 12) {
            bail!(NEEDS_0_12);
        }
        self.sync_first()?;
        let current = self.live_item(item_id)?.clone();
        let me = self.profile.user_id;
        if current.owner.is_some_and(|owner| owner != me) {
            bail!("only its owner can move a login that's in no folder");
        }
        let destination = to.map(|folder| self.folder_or_level(folder)).transpose()?;
        if destination == current.folder_id && (destination.is_some() || current.owner == Some(me))
        {
            bail!("it's already there");
        }
        if let Some(folder_id) = destination
            && self.profile.folder_role(folder_id) < Role::Edit
        {
            bail!("you can only view that folder, so you can't move logins into it");
        }
        if self.profile.item_role(&current) < Role::Edit {
            bail!("you can only view this login, so you can't move it");
        }
        if let Some(folder_id) = destination {
            self.folder_ready(folder_id)?;
        }
        let folder_key = destination
            .map(|folder_id| self.cached_folder_key(folder_id))
            .transpose()?;
        let item = self.seal_moved_version(&current, destination, folder_key.as_ref())?;
        let outcome = self.put_version(&current, item, Vec::new(), Vec::new(), false)?;
        // Whom it's shared with, signed for again where it is now if this account manages
        // it there, so what its direct editors save counts at once.
        if matches!(outcome, EditOutcome::Saved { .. }) {
            self.sign_item_entry_if_due(item_id);
        }
        self.save()?;
        Ok(outcome)
    }

    /// Moves several logins at once to `to` (or out of folders as your own when `None`),
    /// after one sync, in batch requests with a single profile write at the end.
    pub fn move_many(&mut self, item_ids: &[ItemId], to: Option<&str>) -> Result<MovedMany> {
        self.check_server_takes_items()?;
        if self.server_version()? < (0, 12) {
            bail!(NEEDS_0_12);
        }
        self.sync_first()?;
        let destination = to.map(|folder| self.folder_or_level(folder)).transpose()?;
        if let Some(folder_id) = destination {
            if self.profile.folder_role(folder_id) < Role::Edit {
                bail!("you can only view that folder, so you can't move logins into it");
            }
            self.folder_ready(folder_id)?;
        }
        let folder_key = destination
            .map(|folder_id| self.cached_folder_key(folder_id))
            .transpose()?;
        let me = self.profile.user_id;
        let mut summary = MovedMany::default();
        let mut movable = Vec::new();
        {
            let roles = self.profile.role_lookup();
            for &item_id in item_ids {
                let current = self.live_item(item_id)?;
                if destination == current.folder_id
                    && (destination.is_some() || current.owner == Some(me))
                {
                    summary.already += 1;
                    continue;
                }
                if current.owner.is_some_and(|owner| owner != me)
                    || roles.item_role(current) < Role::Edit
                {
                    summary.not_allowed += 1;
                    continue;
                }
                movable.push(current.clone());
            }
        }
        let step_size = (movable.len() / 20).clamp(50, BATCH_LOGINS);
        let mut moved_ids = Vec::with_capacity(movable.len());
        self.with_coalesced_save(|vault| {
            for step in movable.chunks(step_size) {
                let mut versions = Vec::with_capacity(step.len());
                for current in step {
                    let item =
                        vault.seal_moved_version(current, destination, folder_key.as_ref())?;
                    versions.push(NewVersion::plain(current.clone(), item));
                }
                let (saved, changed_first) = vault.put_versions(versions)?;
                summary.moved += saved.len();
                summary.changed_first += changed_first.len();
                moved_ids.extend(saved);
            }
            for item_id in moved_ids {
                vault.sign_item_entry_if_due(item_id);
            }
            Ok(summary)
        })
    }

    fn seal_moved_version(
        &self,
        current: &EncryptedItem,
        destination: Option<FolderId>,
        folder_key: Option<&FolderKey>,
    ) -> Result<EncryptedItem> {
        let me = self.profile.user_id;
        let item_id = current.id;
        let old_key = self.item_key(current)?;
        let overview = current.open_overview(&old_key)?;
        let details = current.open_details(&old_key)?;
        let key = ItemKey::generate();
        let mut keys = ItemKeys::default();
        match (destination, folder_key) {
            (Some(folder_id), Some(folder_key)) => {
                keys.folder = Some(key.seal_for_folder(item_id, folder_id, folder_key));
            }
            (Some(folder_id), None) => {
                let folder_key = self.cached_folder_key(folder_id)?;
                keys.folder = Some(key.seal_for_folder(item_id, folder_id, &folder_key));
            }
            (None, _) => keys.owner = Some(key.seal_for_owner(item_id, me, &self.keys)),
        }
        // People and groups it's shared with keep it; the new owner needs no copy of their
        // own.
        for person in &current.keys.people {
            if self.profile.is_removed(person.user_id)
                || (destination.is_none() && person.user_id == me)
            {
                continue;
            }
            let recipient = self
                .profile
                .trusted_keys(person.user_id)
                .context("someone this login is shared with isn't approved")?;
            keys.people.push(PersonKey {
                user_id: person.user_id,
                wrapped_key: recipient.wrap_item_key(&key, item_id)?,
            });
        }
        for copy in &current.keys.groups {
            if !self.profile.group_exists(copy.group_id) {
                continue;
            }
            let (_, entry) = self.profile.team_group(copy.group_id)?;
            keys.groups.push(GroupKeyCopy {
                group_id: copy.group_id,
                generation: entry.generation,
                wrapped_key: entry.encryption.wrap_item_key(&key, item_id)?,
            });
        }
        let at = ItemVersion {
            id: item_id,
            folder_id: destination,
            owner: destination.is_none().then_some(me),
            version: current.version + 1,
            author: me,
        };
        Ok(EncryptedItem::seal(
            at, &key, keys, &self.keys, &overview, &details,
        )?)
    }

    /// Shares one login with an approved user by giving them a copy of its key, in a new
    /// version. They see that login only, not the rest of its folder.
    pub fn share_item(&mut self, item_id: ItemId, user: UserId, role: Role) -> Result<String> {
        self.check_server_takes_items()?;
        self.sync_first()?;
        let name = self.profile.user_name(user);
        let recipient = self.shareable_keys(user)?;
        match self.share_item_synced(item_id, user, &recipient, role)? {
            Shared::Done => Ok(name),
            Shared::Already => bail!("this login is already shared with {name}"),
            Shared::ChangedFirst => bail!("others kept changing this login; try sharing it again"),
        }
    }

    /// Shares one login with a user, as `share_item` does, once synced.
    fn share_item_synced(
        &mut self,
        item_id: ItemId,
        user: UserId,
        recipient: &AccountPublicKeys,
        role: Role,
    ) -> Result<Shared> {
        // Sharing doesn't depend on what the login says, so if someone saved first, share
        // their version instead.
        for _ in 0..3 {
            let current = self.live_item(item_id)?.clone();
            if current.reaches_directly(user, &GroupKeyring::default()) {
                return Ok(Shared::Already);
            }
            let key = self.item_key(&current)?;
            let overview = current.open_overview(&key)?;
            let details = current.open_details(&key)?;
            let change = People::Add(user, recipient, role);
            if let EditOutcome::Saved { .. } =
                self.save_version_with(&current, &overview, &details, change, false)?
            {
                self.save()?;
                return Ok(Shared::Done);
            }
        }
        self.save()?;
        Ok(Shared::ChangedFirst)
    }

    /// Takes away someone's copy of a login (managers only), in a new version with a new
    /// key where possible, and their devices drop it.
    pub fn unshare_item(&mut self, item_id: ItemId, user: UserId) -> Result<String> {
        self.check_server_takes_items()?;
        self.sync_first()?;
        let name = self.profile.user_name(user);
        for _ in 0..3 {
            let current = self.live_item(item_id)?.clone();
            if !current
                .keys
                .people
                .iter()
                .any(|person| person.user_id == user)
            {
                bail!("this login isn't shared with {name} directly");
            }
            let key = self.item_key(&current)?;
            let overview = current.open_overview(&key)?;
            let details = current.open_details(&key)?;
            if let EditOutcome::Saved { .. } =
                self.save_version_with(&current, &overview, &details, People::Drop(user), false)?
            {
                self.save()?;
                return Ok(name);
            }
        }
        self.save()?;
        bail!("others kept changing this login; try again")
    }

    /// Who has a login directly: its owner and everyone it's shared with, with roles.
    pub fn item_people(&mut self, item_id: ItemId) -> Result<Vec<MemberRow>> {
        Ok(self.item_sharing(item_id)?.0)
    }

    /// Who has a login directly, and the groups it's shared with, with roles.
    pub fn item_sharing(
        &mut self,
        item_id: ItemId,
    ) -> Result<(Vec<MemberRow>, Vec<GroupShareRow>)> {
        let path = format!("/v1/items/{item_id}/people");
        let members: Members = self.call(|client| client.get(&path, &[]))??;
        let groups = self.group_share_rows(&members.groups);
        Ok((self.member_rows(members), groups))
    }

    /// Changes the role of someone a login is shared with directly (managers only).
    pub fn set_item_role(&mut self, item_id: ItemId, user: UserId, role: Role) -> Result<()> {
        let path = format!("/v1/items/{item_id}/people/{user}");
        self.put_item_role(item_id, &path, role, |entry| entry.put_member(user, role))
    }

    /// Saves the next version of `current` with these contents, adding or dropping one
    /// person's or group's key copy if asked. A format 1 item becomes format 2 here. If
    /// someone else saved first, the local copy takes their version instead.
    ///
    /// Each version gets a new item key when this account can seal every copy, so anyone
    /// who has lost access can't read what's saved from now on. Only an item's owner can
    /// seal the owner's copy, so others saving an item outside folders keep its key.
    fn save_version(
        &mut self,
        current: &EncryptedItem,
        overview: &Overview,
        details: &Details,
        change: People<'_>,
    ) -> Result<EditOutcome> {
        self.save_version_with(current, overview, details, change, true)
    }

    /// Like `save_version`. `password_may_be_new` is false when bringing back an earlier
    /// version: its password isn't one nobody saw, so passwords to change stay listed.
    fn save_version_with(
        &mut self,
        current: &EncryptedItem,
        overview: &Overview,
        details: &Details,
        change: People<'_>,
        password_may_be_new: bool,
    ) -> Result<EditOutcome> {
        let entry = self.next_item_entry(current, &change)?;
        let (item, roles, group_roles, password_changed) =
            self.seal_version(current, overview, details, change, password_may_be_new)?;
        self.put_version_with(current, item, (roles, group_roles, entry), password_changed)
    }

    fn save_version_with_pw(
        &mut self,
        current: &EncryptedItem,
        overview: &Overview,
        details: &Details,
        change: People<'_>,
        password_changed: bool,
    ) -> Result<EditOutcome> {
        let entry = self.next_item_entry(current, &change)?;
        let (item, roles, group_roles, password_changed) =
            self.seal_version_with_pw(current, overview, details, change, password_changed)?;
        self.put_version_with(current, item, (roles, group_roles, entry), password_changed)
    }

    /// The login's next signed entry, for a change to whom it's shared with, if the server
    /// keeps them: on top of the latest this device has; for a login without entries, the
    /// first, naming whom the server lists now with the change made.
    fn next_item_entry(
        &mut self,
        current: &EncryptedItem,
        change: &People<'_>,
    ) -> Result<Option<ItemEntry>> {
        if matches!(change, People::Same) || !self.item_roles()? {
            return Ok(None);
        }
        let mut entry = self.item_entry_base(current)?;
        match *change {
            People::Same => {}
            People::Add(user, _, role) => entry.put_member(user, role),
            People::Drop(user) => entry.drop_member(user),
            People::AddGroup(group, role) => entry.put_group(group.group_id, role),
            People::DropGroup(group_id) => entry.drop_group(group_id),
        }
        entry.sign(self.profile.user_id, &self.keys);
        Ok(Some(entry))
    }

    /// The next entry of a login, unsigned, to change: after the latest this device has,
    /// or the first, naming whom the server lists now (its owner aside) with their roles.
    fn item_entry_base(&mut self, current: &EncryptedItem) -> Result<ItemEntry> {
        if let Some(latest) = self
            .profile
            .item_entries
            .get(&current.id)
            .and_then(|entries| entries.last())
        {
            return Ok(latest.next());
        }
        let mut entry = ItemEntry::first(current.id);
        // Shared directly with nobody, as no copy of its key says: nobody to ask about.
        if current.keys.people.is_empty() && current.keys.groups.is_empty() {
            return Ok(entry);
        }
        let path = format!("/v1/items/{}/people", current.id);
        let listed: Members = self.call(|client| client.get(&path, &[]))??;
        for member in listed.members {
            if Some(member.user_id) != current.owner {
                entry.put_member(member.user_id, member.role);
            }
        }
        for share in listed.groups {
            entry.put_group(share.group_id, share.role);
        }
        Ok(entry)
    }

    /// Adds an entry the server took to the login's entries here.
    fn keep_item_entry(&mut self, entry: ItemEntry) {
        let entries = self.profile.item_entries.entry(entry.item_id).or_default();
        if entries.last().map_or(0, |latest| latest.revision) + 1 == entry.revision {
            entries.push(entry);
        }
    }

    /// Changes a role on a login (`set_item_role`, `set_item_group_role`), with the next
    /// signed entry if the server keeps them.
    fn put_item_role(
        &mut self,
        item_id: ItemId,
        path: &str,
        role: Role,
        change: impl FnOnce(&mut ItemEntry),
    ) -> Result<()> {
        let item_entry = if self.item_roles()? {
            let current = self.live_item(item_id)?.clone();
            let mut entry = self.item_entry_base(&current)?;
            change(&mut entry);
            entry.sign(self.profile.user_id, &self.keys);
            Some(entry)
        } else {
            None
        };
        let request = RoleRequest {
            role,
            entry: None,
            item_entry: item_entry.clone(),
        };
        let () = self.call(|client| client.put(path, &request))??;
        if let Some(entry) = item_entry {
            self.keep_item_entry(entry);
            self.save()?;
        }
        Ok(())
    }

    /// The version after `current` with these contents, sealed, with the roles to send and
    /// whether its password is new, as [`save_version_with`](Self::save_version_with)
    /// saves it.
    fn seal_version(
        &self,
        current: &EncryptedItem,
        overview: &Overview,
        details: &Details,
        change: People<'_>,
        password_may_be_new: bool,
    ) -> Result<(EncryptedItem, Vec<Member>, Vec<GroupShare>, bool)> {
        let password_changed = password_may_be_new
            && !current.deleted
            && current.open_details(&self.item_key(current)?)?.password != details.password;
        self.seal_version_with_pw(current, overview, details, change, password_changed)
    }

    pub(super) fn seal_version_with_pw(
        &self,
        current: &EncryptedItem,
        overview: &Overview,
        details: &Details,
        change: People<'_>,
        password_changed: bool,
    ) -> Result<(EncryptedItem, Vec<Member>, Vec<GroupShare>, bool)> {
        let me = self.profile.user_id;
        let fresh = current.owner.is_none() || current.owner == Some(me);
        let (key, mut keys) = if fresh {
            let key = ItemKey::generate();
            let mut keys = ItemKeys::default();
            if let Some(folder_id) = current.folder_id {
                let folder_key = self.cached_folder_key(folder_id)?;
                keys.folder = Some(key.seal_for_folder(current.id, folder_id, &folder_key));
            }
            if let Some(owner) = current.owner {
                keys.owner = Some(key.seal_for_owner(current.id, owner, &self.keys));
            }
            for person in &current.keys.people {
                // People the owner removed from the team are dropped as the item is saved.
                if self.profile.is_removed(person.user_id) {
                    continue;
                }
                let recipient = self
                    .profile
                    .trusted_keys(person.user_id)
                    .context("someone this login is shared with isn't approved")?;
                keys.people.push(PersonKey {
                    user_id: person.user_id,
                    wrapped_key: recipient.wrap_item_key(&key, current.id)?,
                });
            }
            // Groups get the new key at their current generation; deleted ones are dropped.
            for copy in &current.keys.groups {
                if !self.profile.group_exists(copy.group_id) {
                    continue;
                }
                let (_, entry) = self.profile.team_group(copy.group_id)?;
                keys.groups.push(GroupKeyCopy {
                    group_id: copy.group_id,
                    generation: entry.generation,
                    wrapped_key: entry.encryption.wrap_item_key(&key, current.id)?,
                });
            }
            (key, keys)
        } else {
            let key = self.item_key(current)?;
            let mut keys = current.keys.clone();
            keys.people
                .retain(|person| !self.profile.is_removed(person.user_id));
            // Each person's copy is made again for their current keys: someone who recovered
            // with the owner's help gets one for their new keys.
            for person in &mut keys.people {
                if let Some(recipient) = self.profile.trusted_keys(person.user_id) {
                    person.wrapped_key = recipient.wrap_item_key(&key, current.id)?;
                }
            }
            keys.groups
                .retain(|copy| self.profile.group_exists(copy.group_id));
            (key, keys)
        };
        let mut roles = Vec::new();
        let mut group_roles = Vec::new();
        match change {
            People::Same => {}
            People::Add(user_id, recipient, role) => {
                keys.people.push(PersonKey {
                    user_id,
                    wrapped_key: recipient.wrap_item_key(&key, current.id)?,
                });
                roles.push(Member { user_id, role });
            }
            People::Drop(user_id) => keys.people.retain(|person| person.user_id != user_id),
            People::AddGroup(group, role) => {
                keys.groups.push(GroupKeyCopy {
                    group_id: group.group_id,
                    generation: group.generation,
                    wrapped_key: group.encryption.wrap_item_key(&key, current.id)?,
                });
                group_roles.push(GroupShare {
                    group_id: group.group_id,
                    role,
                });
            }
            People::DropGroup(group_id) => keys.groups.retain(|copy| copy.group_id != group_id),
        }
        let password_changed = password_changed && !current.deleted;
        let item = EncryptedItem::seal(
            self.next_version(current),
            &key,
            keys,
            &self.keys,
            overview,
            details,
        )?;
        Ok((item, roles, group_roles, password_changed))
    }

    /// The key and key copies for a deletion marker after `current`: the same ones, or for
    /// a format 1 item, a new key of its own sealed for its folder.
    fn next_keys(&self, current: &EncryptedItem) -> Result<(ItemKey, ItemKeys)> {
        if current.format < 2 {
            let folder_id = current
                .folder_id
                .context("a format 1 item is always in a folder")?;
            let folder_key = self.cached_folder_key(folder_id)?;
            let key = ItemKey::generate();
            let keys = ItemKeys {
                folder: Some(key.seal_for_folder(current.id, folder_id, &folder_key)),
                ..ItemKeys::default()
            };
            Ok((key, keys))
        } else {
            Ok((self.item_key(current)?, current.keys.clone()))
        }
    }

    fn next_version(&self, current: &EncryptedItem) -> ItemVersion {
        ItemVersion {
            id: current.id,
            folder_id: current.folder_id,
            owner: current.owner,
            version: current.version + 1,
            author: self.profile.user_id,
        }
    }

    /// Saves `item` as the version after `current`. If someone else saved first, the local
    /// copy takes their version instead.
    fn put_version(
        &mut self,
        current: &EncryptedItem,
        item: EncryptedItem,
        roles: Vec<Member>,
        group_roles: Vec<GroupShare>,
        password_changed: bool,
    ) -> Result<EditOutcome> {
        self.put_version_with(current, item, (roles, group_roles, None), password_changed)
    }

    /// [`put_version`](Self::put_version), with the login's next signed entry when the
    /// version changes whom it's shared with.
    fn put_version_with(
        &mut self,
        current: &EncryptedItem,
        item: EncryptedItem,
        (roles, group_roles, entry): (Vec<Member>, Vec<GroupShare>, Option<ItemEntry>),
        password_changed: bool,
    ) -> Result<EditOutcome> {
        let request = PutItemRequest {
            base_version: Some(current.version),
            item,
            roles,
            group_roles,
            password_changed,
            entry: entry.clone(),
        };
        let path = format!("/v1/items/{}", current.id);
        let mut result = self.call(|client| client.put::<_, EncryptedItem>(&path, &request))?;
        // The server has an older copy than this device, signed and of this login: it was
        // restored from a backup, or keeps newer versions back. The edit goes on top of
        // its copy, with the version this device sealed, past what it has seen, so every
        // app takes it. Servers before 0.17.0 take only the version after their own.
        let behind = match &result {
            Err(Failure::Status { code: 409, body }) => {
                serde_json::from_value::<Conflict>(body.clone())
                    .ok()
                    .map(|conflict| conflict.current)
                    .filter(|theirs| {
                        theirs.id == current.id
                            && theirs.version < current.version
                            && self.profile.signed_by_author(theirs)
                            && self.profile.author_could_save(theirs)
                    })
                    .map(|theirs| theirs.version)
            }
            _ => None,
        };
        if let Some(base) = behind {
            let again = PutItemRequest {
                base_version: Some(base),
                ..request.clone()
            };
            result = match self.call(|client| client.put::<_, EncryptedItem>(&path, &again))? {
                Err(Failure::Status { code: 400, .. }) => bail!(
                    "the server has an older copy of this login than this device has seen, as \
                     if it was restored from a backup, and is older than Keystead 0.17.0, which \
                     can save over it. Update the server to 0.17.0 or later"
                ),
                other => other,
            };
        }
        Ok(match result {
            Err(Failure::Status { code: 404, .. }) => bail!(
                "the server doesn't have this login: it was deleted for good, or the server \
                     was restored from a backup from before it existed. Add it again if you \
                     still need it"
            ),
            Ok(saved) => {
                let saved = kept(&request.item, saved)?;
                let version = saved.version;
                if let Some(entry) = entry {
                    self.keep_item_entry(entry);
                }
                // The server forgets who could have seen the old password too.
                if password_changed || saved.deleted {
                    self.profile
                        .exposures
                        .retain(|exposure| exposure.item_id != saved.id);
                }
                self.profile.items.insert(saved.id, saved);
                EditOutcome::Saved { version }
            }
            Err(Failure::Status { code: 409, body }) => {
                let theirs = serde_json::from_value::<Conflict>(body)?.current;
                // Another version of this login, by someone approved: not whatever
                // the server would like kept in its place.
                if theirs.id != current.id {
                    bail!("the server answered with a different login");
                }
                if !self.profile.signed_by_author(&theirs) {
                    if self.profile.is_removed(theirs.author) {
                        bail!(
                            "the newer version is by someone removed from the team, signed \
                             after. Don't trust this server"
                        );
                    }
                    bail!("the newer version isn't signed by an approved author");
                }
                if !self.profile.author_could_save(&theirs) {
                    bail!(
                        "the newer version is by someone who can only view this \
                             login. Don't trust this server"
                    );
                }
                let outcome = EditOutcome::Conflict {
                    version: theirs.version,
                    author: self.profile.user_name(theirs.author),
                };
                self.profile.items.insert(theirs.id, theirs);
                outcome
            }
            Err(error) => return Err(error.into()),
        })
    }

    /// Whether a folder's record from the server may be kept: its key opens, and it's one
    /// of the folder's own keys. Anyone can wrap a key for an account, the server
    /// included, so for a folder this device has had, opening isn't enough: the record
    /// mustn't go back a generation, and its chain must lead to the folder's first key.
    /// A made-up key can't, as each link is sealed with keys only members hold.
    fn accepts_folder(&mut self, folder_id: FolderId, record: &FolderRecord) -> bool {
        if record
            .open_key(&self.keys, &self.groups, folder_id)
            .is_err()
        {
            return false;
        }
        self.pin_folder(folder_id);
        let held = self.profile.folders.get(&folder_id);
        if held.is_some_and(|held| record.generation < held.generation) {
            return false;
        }
        let first = record
            .key_at(&self.keys, &self.groups, folder_id, 0)
            .map(|key| key.pin(folder_id));
        match (self.profile.folder_pins.get(&folder_id), first) {
            (Some(pin), first) => first.is_ok_and(|first| first == *pin),
            (None, Ok(first)) => {
                self.profile.folder_pins.insert(folder_id, first);
                true
            }
            // Nothing to compare with, here or there: as before pins.
            (None, Err(_)) => true,
        }
    }

    /// Remembers the first key of a folder that's here, for `accepts_folder`.
    fn pin_folder(&mut self, folder_id: FolderId) {
        if self.profile.folder_pins.contains_key(&folder_id) {
            return;
        }
        let first = self
            .profile
            .folders
            .get(&folder_id)
            .and_then(|record| record.key_at(&self.keys, &self.groups, folder_id, 0).ok());
        if let Some(first) = first {
            self.profile
                .folder_pins
                .insert(folder_id, first.pin(folder_id));
        }
    }

    fn live_item(&self, item_id: ItemId) -> Result<&EncryptedItem> {
        self.profile
            .items
            .get(&item_id)
            .filter(|item| !item.deleted)
            .context("no such login")
    }

    /// The key that opens an item, through its folder if it's in one of ours, or directly
    /// (to us or a group of ours).
    fn item_key(&self, item: &EncryptedItem) -> Result<ItemKey> {
        let folder_keys = match item.folder_id {
            Some(folder_id) if self.profile.folders.contains_key(&folder_id) => {
                self.cached_folder_keys(folder_id)?
            }
            _ => Vec::new(),
        };
        self.item_key_with(item, &folder_keys)
    }

    /// [`item_key`](Self::item_key) with the keys of the item's folder (if it's in one of
    /// ours) already unwrapped, for going through many items.
    fn item_key_with(&self, item: &EncryptedItem, folder_keys: &[FolderKey]) -> Result<ItemKey> {
        // In a folder with signed roles, only the copy sealed with the folder's key
        // counts: whoever saved it then knew a key of the folder's, or kept the copy of
        // someone who did. A copy made out to this account alone could be anyone's.
        if item
            .folder_id
            .is_some_and(|folder| self.profile.folder_has_roles(folder))
        {
            return folder_keys
                .iter()
                .find_map(|key| item.unlock_in_folder(key).ok())
                .context("this login doesn't open with its folder's key");
        }
        unlock_with(
            item,
            folder_keys,
            &self.keys,
            self.profile.user_id,
            &self.groups,
        )
        .or_else(|error| self.recovered_owner_key(item).ok_or(error))
    }

    /// Servers older than 0.2.0 store only format 1 items; saving to one would fail with
    /// a confusing error, so say why up front.
    fn check_server_takes_items(&mut self) -> Result<()> {
        if self.server_takes_items {
            return Ok(());
        }
        let health: Health = self.server_health()?;
        if health.item_format < 2 {
            bail!(NEEDS_0_2);
        }
        self.server_takes_items = true;
        Ok(())
    }

    /// `overview` as it's kept: its description and its password's name trimmed, and
    /// "Password" as no name, and no name with a way to sign in, and its shown custom fields
    /// as the hidden ones are (see `with_custom_fields`). Servers before 0.21.0 can't store
    /// a description, nor before 0.25.0 a name, nor before 0.27.0 a way to sign in or a
    /// shown field.
    fn prepare_overview(&self, overview: &Overview) -> Result<Overview> {
        let mut overview = overview.clone();
        overview.description = overview.description.trim().to_owned();
        if !overview.description.is_empty() && self.server_health()?.item_format < 5 {
            bail!(NEEDS_0_21);
        }
        overview
            .shown_fields
            .retain(|field| !field.name.trim().is_empty() || !field.value.is_empty());
        let mut names = HashSet::new();
        for field in &mut overview.shown_fields {
            let name = field.name.trim();
            if name.is_empty() {
                bail!("a custom field needs a name");
            }
            if !names.insert(name.to_lowercase()) {
                bail!("two custom fields have the same name; give each its own");
            }
            field.name = name.to_owned();
        }
        if !overview.shown_fields.is_empty() && self.server_health()?.item_format < 8 {
            bail!(NEEDS_0_27_SHOWN_FIELDS);
        }
        if let Some(archived) = &mut overview.archived {
            archived.reason = archived.reason.trim().to_owned();
            if archived.reason.chars().count() > keystead_core::items::MAX_ARCHIVE_REASON {
                bail!("why it's archived is too long");
            }
            if self.server_health()?.item_format < 8 {
                bail!(NEEDS_0_27_ARCHIVE);
            }
        }
        overview.sign_in = overview
            .sign_in
            .take()
            .map(kept_sign_in)
            .transpose()?
            .flatten();
        for related in &mut overview.related {
            related.label = related.label.trim().to_owned();
            if related.label.chars().count() > keystead_core::items::MAX_RELATED_LABEL {
                bail!(
                    "a related login's label can be at most {} characters",
                    keystead_core::items::MAX_RELATED_LABEL
                );
            }
        }
        if !overview.related.is_empty() {
            if overview.related.len() > keystead_core::items::MAX_RELATED {
                bail!(
                    "a login can have at most {} related logins",
                    keystead_core::items::MAX_RELATED
                );
            }
            let mut seen = HashSet::new();
            if !overview
                .related
                .iter()
                .all(|related| seen.insert(related.login))
            {
                bail!("the same login is related twice");
            }
            if self.server_health()?.item_format < 8 {
                bail!(NEEDS_0_27_RELATED);
            }
        }
        if overview.sign_in.is_some() {
            // There's no password to name.
            overview.password_label.clear();
            if self.server_health()?.item_format < 8 {
                bail!(NEEDS_0_27_SIGN_IN);
            }
        }
        overview.password_label = overview.password_label.trim().to_owned();
        if overview.password_label.eq_ignore_ascii_case("password") {
            overview.password_label.clear();
        }
        if overview.password_label.chars().count() > MAX_PASSWORD_LABEL {
            bail!("a password's name can be at most {MAX_PASSWORD_LABEL} characters");
        }
        if !overview.password_label.is_empty() && self.server_health()?.item_format < 6 {
            bail!(NEEDS_0_25);
        }
        // Kept as they are otherwise: a name a newer app chose stays when this one saves.
        overview.tile_color = overview.tile_color.trim().to_owned();
        overview.tile_icon = overview.tile_icon.trim().to_owned();
        if overview.tile_color.len() > MAX_TILE_VALUE || overview.tile_icon.len() > MAX_TILE_VALUE {
            bail!("a tile's colour or icon is too long");
        }
        if (!overview.tile_color.is_empty() || !overview.tile_icon.is_empty())
            && self.server_health()?.item_format < 7
        {
            bail!(NEEDS_0_26);
        }
        let image = overview.tile_image.as_slice();
        if !image.is_empty() {
            if image.len() > keystead_core::items::MAX_TILE_IMAGE || !image.starts_with(b"\x89PNG")
            {
                bail!("a website's icon must be a small PNG");
            }
            if self.server_health()?.item_format < 8 {
                bail!(NEEDS_0_27);
            }
        }
        Ok(overview)
    }

    /// Whether the server stores logins with a website's icon (0.27.0 and later), as far
    /// as it last said.
    pub fn server_takes_website_icons(&self) -> bool {
        self.server_health()
            .map_or(self.profile.item_roles, |health| health.item_format >= 8)
    }

    /// Whether the server stores how a login signs in when it has no password (0.27.0 and
    /// later, as item format 8), as far as it last said.
    pub fn server_takes_sign_in(&self) -> bool {
        self.server_takes_website_icons()
    }

    /// Logins that may hold the mailbox or account a login signs in with, to offer for
    /// linking it: for a code or link by email, those on a mail service's site (Gmail,
    /// Outlook, iCloud, Fastmail…) or at a mail. or webmail. address; for an account
    /// elsewhere, those on its own sites (accounts.google.com for Google), or for another,
    /// those whose site or name has its name. With an address or account typed, only those
    /// with that username: the mailbox of that address, not every mail login. Never other
    /// logins merely with the same username: those are services that use the address. By
    /// name; `except`, the login itself, is left out, as are logins that sign in some other
    /// way themselves.
    pub fn sign_in_candidates(
        &self,
        with: &str,
        username: &str,
        except: Option<ItemId>,
    ) -> Result<Vec<ItemId>> {
        let with = with.trim();
        let username = username.trim();
        let mut rows: Vec<ItemRow> = self
            .list()?
            .into_iter()
            .filter(|row| {
                Some(row.id) != except && row.sign_in.is_empty() && row.archived_at.is_none()
            })
            .filter(|row| could_hold(with, row))
            .filter(|row| username.is_empty() || row.username.trim().eq_ignore_ascii_case(username))
            .collect();
        rows.sort_by_cached_key(|row| row.name.to_lowercase());
        Ok(rows.into_iter().map(|row| row.id).collect())
    }

    /// Whether the server stores related logins (0.27.0 and later, as item format 8), as far
    /// as it last said.
    pub fn server_takes_related(&self) -> bool {
        self.server_takes_website_icons()
    }

    /// The logins you can open that link to this one as related, by name, each with its
    /// label: what depends on it, such as the logins whose phone number is on this VoIP
    /// account. Archived ones too, as an old account linked to the one that replaced it;
    /// their rows say they're archived.
    pub fn linked_from(&self, item_id: ItemId) -> Result<Vec<(ItemRow, String)>> {
        let mut rows: Vec<(ItemRow, String)> = self
            .list()?
            .into_iter()
            .filter_map(|row| {
                let label = row
                    .related
                    .iter()
                    .find(|related| related.login == item_id)?
                    .label
                    .clone();
                Some((row, label))
            })
            .collect();
        rows.sort_by_cached_key(|(row, _)| row.name.to_lowercase());
        Ok(rows)
    }

    /// The logins you can open that sign in with this one, by name: those linked to it as
    /// the mailbox or account they sign in with, but not those archived.
    pub fn signing_in_with(&self, item_id: ItemId) -> Result<Vec<ItemRow>> {
        let mut rows: Vec<ItemRow> = self
            .list()?
            .into_iter()
            .filter(|row| row.sign_in_login == Some(item_id) && row.archived_at.is_none())
            .collect();
        rows.sort_by_cached_key(|row| row.name.to_lowercase());
        Ok(rows)
    }

    /// The website icon a login keeps, empty for none.
    pub fn tile_image(&self, item_id: ItemId) -> Result<Vec<u8>> {
        let item = self.live_item(item_id)?;
        let key = self.item_key(item)?;
        Ok(item.open_overview(&key)?.tile_image.0)
    }

    /// The website icon a login here already keeps for the same site as `url` (see
    /// [`crate::icons::site_of`]), or else for the domain that site was registered under
    /// (see [`crate::icons::main_site_of`]: example.com's for status.example.com), so it
    /// isn't fetched again; None if none does.
    pub fn saved_website_icon(&self, url: &str) -> Option<Vec<u8>> {
        let site = crate::icons::site_of(url)?;
        let main = crate::icons::main_site_of(url);
        let mut kept = self.kept_icons(
            &[Some(site.clone()), main.clone()]
                .into_iter()
                .flatten()
                .collect(),
        );
        kept.remove(&site)
            .or_else(|| main.and_then(|main| kept.remove(&main)))
    }

    /// Whether the server stores logins whose tile has a colour or icon (0.26.0 and later),
    /// as far as it last said.
    pub fn server_takes_tiles(&self) -> bool {
        self.server_health()
            .map_or(self.profile.item_roles, |health| health.item_format >= 7)
    }

    /// Whether the server stores logins whose password has a name (0.25.0 and later), as
    /// far as it last said.
    pub fn server_names_passwords(&self) -> bool {
        self.server_health()
            .map_or(self.profile.item_roles, |health| health.item_format >= 6)
    }

    /// What the server supports according to the last cached health check or local profile
    /// capabilities, without contacting the server.
    pub fn local_abilities(&self) -> LocalAbilities {
        match &*self.health.borrow() {
            HealthCache::Known(_, health) => LocalAbilities {
                names_passwords: health.item_format >= 6,
                tiles: health.item_format >= 7,
                website_icons: health.item_format >= 8,
                sign_in: health.item_format >= 8,
                related: health.item_format >= 8,
                archive: health.item_format >= 8,
                avatars: health.avatars,
            },
            HealthCache::Empty | HealthCache::Unreachable(_, _) => {
                let modern = self.profile.item_roles;
                LocalAbilities {
                    names_passwords: modern,
                    tiles: modern,
                    website_icons: modern,
                    sign_in: modern,
                    related: modern,
                    archive: modern,
                    avatars: modern || !self.profile.avatars.is_empty(),
                }
            }
        }
    }

    /// `details` as it's kept: its one-time code checked, and its custom fields named.
    fn prepare_details(&mut self, details: Details) -> Result<Details> {
        let details = self.with_one_time_code(details)?;
        self.with_custom_fields(details)
    }

    /// `details` with its custom fields as they're kept: names trimmed, rows with neither
    /// name nor value left out, each name once. Servers before 0.21.0 can't store them.
    /// The errors don't repeat a name: it's decrypted data.
    fn with_custom_fields(&self, mut details: Details) -> Result<Details> {
        details
            .fields
            .retain(|field| !field.name.trim().is_empty() || !field.value.is_empty());
        let mut names = HashSet::new();
        for field in &mut details.fields {
            let name = field.name.trim();
            if name.is_empty() {
                bail!("a custom field needs a name");
            }
            if !names.insert(name.to_lowercase()) {
                bail!("two custom fields have the same name; give each its own");
            }
            field.name = name.to_owned();
        }
        if !details.fields.is_empty() && self.server_health()?.item_format < 5 {
            bail!(NEEDS_0_21);
        }
        Ok(details)
    }

    /// `details` with its one-time code setup, if any, in the form it's kept: a checked
    /// otpauth:// link. Servers before 0.6.0 can't store one.
    fn with_one_time_code(&mut self, mut details: Details) -> Result<Details> {
        if details.otp.trim().is_empty() {
            details.otp.clear();
            return Ok(details);
        }
        details.otp = otp::normalize(&details.otp)?;
        let health: Health = self.server_health()?;
        if health.item_format < 4 {
            bail!(NEEDS_0_6);
        }
        Ok(details)
    }

    /// Servers older than 0.4.0 have no groups, and don't store items shared with them.
    fn check_server_has_groups(&mut self) -> Result<()> {
        let health: Health = self.server_health()?;
        if health.item_format < 3 {
            bail!(NEEDS_0_4);
        }
        Ok(())
    }

    fn apply_entry(&mut self, entry: SyncEntry, summary: &mut SyncSummary) {
        if !matches!(entry, SyncEntry::Item { .. }) {
            // Folders, groups or their members may change with it.
            self.could_save.clear();
        }
        match entry {
            SyncEntry::Item { item, .. } => self.apply_item(item, summary),
            SyncEntry::Joined {
                folder_id,
                info,
                wrapped_key,
                generation,
                chain,
                via_group,
                items,
                entries,
                ..
            } => {
                let record = FolderRecord {
                    info,
                    wrapped_key,
                    generation,
                    chain,
                    via_group,
                    entries,
                };
                if self.older_folder(folder_id, &record) {
                    summary.older += 1;
                    return;
                }
                if !self.accepts_members(folder_id, &record)
                    || !self.accepts_folder(folder_id, &record)
                {
                    summary.rejected += items.len();
                    return;
                }
                if let Some(outside) = self.profile.outside_folders.get(&folder_id)
                    && record.entries.get(..outside.len()) == Some(outside.as_slice())
                {
                    self.profile.outside_folders.remove(&folder_id);
                }
                self.profile.folders.insert(folder_id, record);
                self.profile.seen.folders.remove(&folder_id);
                self.profile.invalidate_cache();
                self.could_save.clear();
                for item in items {
                    self.apply_item(item, summary);
                }
            }
            SyncEntry::Rekeyed {
                folder_id,
                info,
                wrapped_key,
                generation,
                chain,
                via_group,
                entries,
                ..
            } => {
                // Only for a folder already here, and only one of its own keys, not older
                // than the one here, with members that check out.
                let record = FolderRecord {
                    info,
                    wrapped_key,
                    generation,
                    chain,
                    via_group,
                    entries,
                };
                if self.profile.folders.contains_key(&folder_id)
                    && self.older_folder(folder_id, &record)
                {
                    summary.older += 1;
                } else if self.profile.folders.contains_key(&folder_id)
                    && self.accepts_members(folder_id, &record)
                    && self.accepts_folder(folder_id, &record)
                {
                    self.profile.folders.insert(folder_id, record);
                    self.profile.invalidate_cache();
                }
            }
            SyncEntry::Group {
                group_id,
                entries,
                generation,
                wrapped_secret,
                chain,
                ..
            } => {
                // Only a group whose entries check out and whose secret matches them.
                let record = GroupRecord {
                    entries,
                    generation,
                    wrapped_secret,
                    chain,
                };
                let held = self.profile.groups.get(&group_id);
                if group_revision(&record.entries) < self.group_seen(group_id)
                    || held.is_some_and(|held| record.generation < held.generation)
                {
                    summary.older += 1;
                    return;
                }
                if self
                    .profile
                    .add_group_keys(&mut self.groups, &self.keys, group_id, &record)
                    .is_ok()
                {
                    self.profile.groups.insert(group_id, record);
                    self.profile.invalidate_cache();
                } else {
                    summary.rejected += 1;
                }
            }
            SyncEntry::LeftGroup { group_id, .. } => {
                // What the group alone gave arrives as leaves of its own.
                self.profile.groups.remove(&group_id);
                self.groups.remove(group_id);
                self.profile.invalidate_cache();
            }
            SyncEntry::Left { folder_id, .. } => self.forget_folder(folder_id),
            SyncEntry::LeftItem { item_id, moved, .. } => {
                // Keep it if one of our folders still has it, unless it moved: then the
                // folder on our copy is out of date.
                let in_folder = !moved
                    && self.profile.items.get(&item_id).is_some_and(|item| {
                        item.folder_id
                            .is_some_and(|folder_id| self.profile.folders.contains_key(&folder_id))
                    });
                if !in_folder && let Some(item) = self.profile.items.remove(&item_id) {
                    self.profile.seen.items.insert(item_id, item.version);
                    if let Some(entries) = self.profile.item_entries.remove(&item_id)
                        && let Some(latest) = entries.last()
                    {
                        let slot = self.profile.seen.item_entries.entry(item_id).or_insert(0);
                        *slot = (*slot).max(latest.revision);
                    }
                    self.overview_cache
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .remove(&item_id);
                }
            }
        }
    }

    fn apply_item(&mut self, item: EncryptedItem, summary: &mut SyncSummary) {
        if !self.profile.signed_by_author(&item) {
            summary.rejected += 1;
            return;
        }
        // Not older than this device has seen, whether it holds the login or did.
        let seen = match self.profile.items.get(&item.id) {
            Some(local) => Some(local.version),
            None => self.profile.seen.items.get(&item.id).copied(),
        };
        if seen.is_some_and(|seen| item.version < seen) {
            summary.older += 1;
            return;
        }
        // By the signed roles of its folder or its own, not the server's word. A change to
        // whom it's shared with that came after this sync's roles is asked for once more
        // first.
        if !self.author_could_save_cached(&item)
            && !(self.refetch_item_entries(item.id, summary)
                && self.author_could_save_cached(&item))
        {
            summary.rejected += 1;
            return;
        }
        if self
            .profile
            .items
            .get(&item.id)
            .is_none_or(|local| local.version < item.version)
        {
            self.profile.seen.items.remove(&item.id);
            self.profile.items.insert(item.id, item);
        }
    }

    /// [`Profile::author_could_save`], with what each folder says of each author worked
    /// out once while nothing but logins arrives.
    fn author_could_save_cached(&mut self, item: &EncryptedItem) -> bool {
        let (profile, cache) = (&*self.profile, &mut self.could_save);
        profile.author_could_save_with(item, |place| match place.folder_id {
            Some(folder_id) => *cache
                .entry((folder_id, item.author))
                .or_insert_with(|| profile.folder_says(item.author, place)),
            None => profile.folder_says(item.author, place),
        })
    }

    /// Asks the server again for the signed entries of a login that has some here: true if
    /// newer ones came.
    fn refetch_item_entries(&mut self, item_id: ItemId, summary: &mut SyncSummary) -> bool {
        // And those of the folder it's in, where this device isn't.
        let outside = self
            .profile
            .items
            .get(&item_id)
            .and_then(|item| item.folder_id)
            .filter(|folder_id| !self.profile.folders.contains_key(folder_id));
        let held = |vault: &Self| {
            let folder =
                outside.and_then(|folder_id| vault.profile.outside_folders.get(&folder_id));
            vault.profile.item_entries.get(&item_id).map_or(0, Vec::len)
                + folder.map_or(0, Vec::len)
        };
        let before = held(self);
        if before == 0 && outside.is_none() {
            return false;
        }
        let path = format!("/v1/items/{item_id}/people");
        let listed: Members = match self.call(|client| client.get(&path, &[])) {
            Ok(Ok(listed)) => listed,
            _ => return false,
        };
        if outside.is_some() {
            self.take_outside_folders(listed.entries, summary);
        }
        self.take_item_entries(listed.item_entries, summary);
        held(self) > before
    }

    /// Takes in the signed entries of folders this account isn't in but has logins of,
    /// shared with it directly (see `Profile::outside_folders`): each folder's, if they check
    /// out and go on from what this device has. The first it's shown is taken at the
    /// server's word. Fewer, or ones that don't follow on, are an older copy, and it keeps
    /// its own; a folder it's in goes by its own record.
    fn take_outside_folders(&mut self, entries: Vec<FolderEntry>, summary: &mut SyncSummary) {
        let mut by_folder: std::collections::BTreeMap<FolderId, Vec<FolderEntry>> =
            std::collections::BTreeMap::new();
        for entry in entries {
            by_folder.entry(entry.folder_id).or_default().push(entry);
        }
        for (folder_id, entries) in by_folder {
            if self.profile.folders.contains_key(&folder_id) {
                continue;
            }
            let held = self.profile.outside_folders.get(&folder_id);
            let known = held.map_or(0, Vec::len);
            let follows = held.is_none_or(|held| entries.get(..held.len()) == Some(held));
            // As far as another device of this account had them, and the same entries.
            let seen = self.profile.seen.outside_folders.get(&folder_id);
            let reaches = seen.is_none_or(|(revision, digest)| {
                entries
                    .get((*revision as usize).wrapping_sub(1))
                    .is_some_and(|entry| {
                        entry.revision == *revision && entry.signature_digest() == *digest
                    })
            });
            if !follows || !reaches {
                summary.older += 1;
                continue;
            }
            if entries.len() > known && self.profile.verify_folder(&entries, known).is_ok() {
                self.profile.outside_folders.insert(folder_id, entries);
                self.profile.seen.outside_folders.remove(&folder_id);
                self.profile.invalidate_cache();
                // What the folder says of each author may have changed.
                self.could_save.clear();
            }
        }
    }

    /// Takes in the signed entries of logins shared directly: each login's, if they go on
    /// from what this device has. Fewer, or ones that don't follow on, are an older copy,
    /// and the device keeps its own, as it does a login's.
    fn take_item_entries(&mut self, entries: Vec<ItemEntry>, summary: &mut SyncSummary) {
        let mut by_item: std::collections::BTreeMap<ItemId, Vec<ItemEntry>> =
            std::collections::BTreeMap::new();
        for entry in entries {
            by_item.entry(entry.item_id).or_default().push(entry);
        }
        for (item_id, entries) in by_item {
            let held = self.profile.item_entries.get(&item_id);
            let held_len = held.map_or(0, Vec::len);
            let seen = self
                .profile
                .seen
                .item_entries
                .get(&item_id)
                .copied()
                .unwrap_or(0);
            let newest = entries.last().map_or(0, |entry| entry.revision);
            let follows = held.is_none_or(|held| entries.get(..held.len()) == Some(held));
            if newest < seen || !follows {
                summary.older += 1;
                continue;
            }
            if entries.len() > held_len {
                self.profile.item_entries.insert(item_id, entries);
                if self.profile.seen.item_entries.contains_key(&item_id) {
                    self.profile.seen.item_entries.remove(&item_id);
                }
            }
        }
    }

    /// Whether a folder's record from the server goes less far than this device has
    /// seen of the folder: an earlier key, or fewer signed entries.
    fn older_folder(&self, folder_id: FolderId, record: &FolderRecord) -> bool {
        let seen = match self.profile.folders.get(&folder_id) {
            Some(held) => held.reach(),
            None => self
                .profile
                .seen
                .folders
                .get(&folder_id)
                .copied()
                .unwrap_or_default(),
        };
        let (generation, revision) = record.reach();
        generation < seen.0 || revision < seen.1
    }

    /// How far this device has seen a group: its latest entry's revision, in the team's
    /// list, in its keys if this account is in it, or from before it was deleted.
    fn group_seen(&self, group_id: GroupId) -> u32 {
        let listed = self
            .profile
            .team_groups
            .iter()
            .find(|info| info.entries.first().is_some_and(|e| e.group_id == group_id))
            .map(|info| group_revision(&info.entries));
        let held = self
            .profile
            .groups
            .get(&group_id)
            .map(|record| group_revision(&record.entries));
        let gone = self.profile.seen.groups.get(&group_id).copied();
        listed.max(held).max(gone).unwrap_or(0)
    }

    /// The team's groups as the server lists them, except that a group listed less far
    /// than this device has seen it keeps the copy this device has, and one this device
    /// saw deleted can't come back as it was. A group that leaves the list is remembered.
    fn newest_groups(
        &mut self,
        listed: Vec<GroupInfo>,
        summary: &mut SyncSummary,
    ) -> Vec<GroupInfo> {
        let id = |info: &GroupInfo| info.entries.first().map(|entry| entry.group_id);
        let mut newest = Vec::with_capacity(listed.len());
        for info in listed {
            let Some(group_id) = id(&info) else {
                continue;
            };
            if group_revision(&info.entries) >= self.group_seen(group_id) {
                // Read first: a sync that changes nothing leaves the profile unchanged.
                if self.profile.seen.groups.contains_key(&group_id) {
                    self.profile.seen.groups.remove(&group_id);
                }
                newest.push(info);
                continue;
            }
            summary.older += 1;
            let held = self
                .profile
                .team_groups
                .iter()
                .find(|held| id(held) == Some(group_id));
            newest.extend(held.cloned());
        }
        let gone: Vec<_> = self
            .profile
            .team_groups
            .iter()
            .filter_map(|held| {
                let group_id = id(held)?;
                let listed = newest.iter().any(|info| id(info) == Some(group_id));
                (!listed).then(|| (group_id, group_revision(&held.entries)))
            })
            .collect();
        for (group_id, revision) in gone {
            self.profile.seen.groups.insert(group_id, revision);
        }
        newest
    }

    /// Runs a request on the vault's connection (`Connection::call`).
    fn call<T>(
        &mut self,
        request: impl Fn(&Client) -> Result<T, Failure>,
    ) -> Result<Result<T, Failure>> {
        self.requests += 1;
        let outcome = self.connection.call(request);
        if matches!(&outcome, Ok(Ok(_) | Err(Failure::Status { .. })))
            && matches!(&*self.health.borrow(), HealthCache::Unreachable(..))
        {
            *self.health.borrow_mut() = HealthCache::Empty;
        }
        outcome
    }

    /// Writes the profile, if it changed since it was last written and no outer multi-step
    /// operation is coalescing saves.
    fn save(&mut self) -> Result<()> {
        if self.defer_saves == 0 && self.profile.changed {
            self.profile.profile.save(&self.path)?;
            self.profile.changed = false;
        }
        Ok(())
    }

    /// Coalesces any nested `self.save()` calls inside `f` into a single disk write when
    /// the outermost operation finishes, still flushing partial progress if `f` fails.
    pub(super) fn with_coalesced_save<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        self.defer_saves += 1;
        let result = f(self);
        self.defer_saves -= 1;
        if self.defer_saves == 0 {
            let save_result = self.save();
            if result.is_ok() {
                save_result?;
            }
        }
        result
    }

    /// Prunes `outside_folders` chains whose folders are no longer referenced by any held
    /// item outside our own folders, recording their latest revision and signature digest in
    /// `seen.outside_folders` so anti-rollback checks stay intact.
    fn prune_outside_folders(&mut self) {
        if self.profile.outside_folders.is_empty() {
            return;
        }
        let referenced: HashSet<FolderId> = self
            .profile
            .items
            .values()
            .filter_map(|item| item.folder_id)
            .filter(|folder_id| !self.profile.folders.contains_key(folder_id))
            .collect();
        let stale: Vec<FolderId> = self
            .profile
            .outside_folders
            .keys()
            .copied()
            .filter(|folder_id| !referenced.contains(folder_id))
            .collect();
        if stale.is_empty() {
            return;
        }
        let profile = &mut *self.profile;
        for folder_id in stale {
            if let Some(entries) = profile.outside_folders.remove(&folder_id)
                && !profile.folders.contains_key(&folder_id)
                && let Some(latest) = entries.last()
                && profile
                    .seen
                    .outside_folders
                    .get(&folder_id)
                    .is_none_or(|&(seen, _)| seen <= latest.revision)
            {
                profile
                    .seen
                    .outside_folders
                    .insert(folder_id, (latest.revision, latest.signature_digest()));
            }
        }
        profile.invalidate_cache();
    }

    pub(super) fn clear_unlocked_key_caches(&self) {
        *self
            .recovered_keys_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        self.folder_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
    }

    fn cached_folder(&self, folder_id: FolderId) -> Result<Arc<CachedFolder>> {
        let record = self
            .profile
            .folders
            .get(&folder_id)
            .context("you don't have access to that folder")?;
        {
            let cache = self
                .folder_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(cached) = cache.get(&folder_id)
                && cached.generation == record.generation
                && cached.info_nonce == record.info.nonce
                && cached.wrapped_ct == record.wrapped_key.ciphertext
            {
                return Ok(Arc::clone(cached));
            }
        }
        let keys = self
            .profile
            .folder_keys(&self.keys, &self.groups, folder_id)?;
        let current = keys.first().context("folder has no current key")?;
        let name = FolderInfo::open(&record.info, folder_id, current)?.name;
        let built = Arc::new(CachedFolder {
            generation: record.generation,
            info_nonce: record.info.nonce.clone(),
            wrapped_ct: record.wrapped_key.ciphertext.clone(),
            keys,
            name,
        });
        self.folder_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(folder_id, Arc::clone(&built));
        Ok(built)
    }

    pub(super) fn cached_folder_name(&self, folder_id: FolderId) -> Result<String> {
        Ok(self.cached_folder(folder_id)?.name.clone())
    }

    pub(super) fn cached_folder_key(&self, folder_id: FolderId) -> Result<FolderKey> {
        self.cached_folder(folder_id)?
            .keys
            .first()
            .cloned()
            .context("folder has no current key")
    }

    pub(super) fn cached_folder_keys(&self, folder_id: FolderId) -> Result<Vec<FolderKey>> {
        Ok(self.cached_folder(folder_id)?.keys.clone())
    }

    pub(super) fn find_folder_cached(&self, name: &str) -> Result<FolderId> {
        let mut matches = Vec::new();
        for &folder_id in self.profile.folders.keys() {
            if self.cached_folder_name(folder_id)? == name {
                matches.push(folder_id);
            }
        }
        match matches.as_slice() {
            [folder_id] => Ok(*folder_id),
            [] => bail!("no folder named {name:?}"),
            _ => bail!("several folders are named {name:?}"),
        }
    }

    fn ensure_all_folders(&self) -> Result<HashMap<FolderId, Arc<CachedFolder>>> {
        let mut all = HashMap::with_capacity(self.profile.folders.len());
        for &folder_id in self.profile.folders.keys() {
            all.insert(folder_id, self.cached_folder(folder_id)?);
        }
        let mut cache = self
            .folder_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache.retain(|id, _| all.contains_key(id));
        Ok(all)
    }

    pub(super) fn cached_overview(&self, item: &EncryptedItem) -> Option<Arc<CachedOverview>> {
        let cache = self
            .overview_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache
            .get(&item.id)
            .filter(|c| {
                c.version == item.version
                    && c.folder_id == item.folder_id
                    && c.signature == item.signature.as_slice()
            })
            .cloned()
    }

    pub(super) fn ensure_overviews(&self) -> Result<()> {
        let folders = self.ensure_all_folders()?;
        self.ensure_overviews_with_folders(&folders)
    }

    fn ensure_overviews_with_folders(
        &self,
        folders: &HashMap<FolderId, Arc<CachedFolder>>,
    ) -> Result<()> {
        let missing: Vec<&EncryptedItem> = {
            let mut cache = self
                .overview_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            cache.retain(|id, _| {
                self.profile
                    .items
                    .get(id)
                    .is_some_and(|item| !item.deleted && item.format <= ITEM_FORMAT)
            });
            self.openable_items()
                .filter(|item| {
                    cache.get(&item.id).is_none_or(|c| {
                        c.version != item.version
                            || c.folder_id != item.folder_id
                            || c.signature != item.signature.as_slice()
                    })
                })
                .collect()
        };
        if missing.is_empty() {
            return Ok(());
        }
        let me = self.profile.user_id;
        let profile = &*self.profile;
        let keys = &self.keys;
        let groups = &self.groups;
        let earlier_personal = self.cached_recovered_personal_keys();
        let decrypt_one = |item: &EncryptedItem| -> Result<Option<(ItemId, Arc<CachedOverview>)>> {
            let folder_keys = item
                .folder_id
                .and_then(|id| folders.get(&id))
                .map_or(&[][..], |entry| entry.keys.as_slice());
            let key = if item
                .folder_id
                .is_some_and(|folder| profile.folder_has_roles(folder))
            {
                folder_keys
                    .iter()
                    .find_map(|k| item.unlock_in_folder(k).ok())
            } else {
                unlock_with(item, folder_keys, keys, me, groups)
                    .ok()
                    .or_else(|| {
                        earlier_personal
                            .iter()
                            .find_map(|personal| item.unlock_as_owner(personal, me).ok())
                    })
            };
            let Some(key) = key else {
                return Ok(None);
            };
            let overview = item.open_overview(&key)?;
            let fields = overview.field_names();
            let shown_fields = overview
                .shown_fields
                .into_iter()
                .map(|field| (field.name, field.value))
                .collect();
            let tile_id = tile_image_id(overview.tile_image.as_slice());
            let (sign_in, sign_in_name, sign_in_login) = match overview.sign_in {
                Some(s) => {
                    let display = s.name();
                    (s.with, display, s.login)
                }
                None => (String::new(), String::new(), None),
            };
            let (archived_at, archive_reason, archived_folder) = match overview.archived {
                Some(a) => (Some(a.at), a.reason, a.folder),
                None => (None, String::new(), None),
            };
            let related = overview
                .related
                .into_iter()
                .map(|r| RelatedLink {
                    login: r.login,
                    label: r.label,
                })
                .collect();
            Ok(Some((
                item.id,
                Arc::new(CachedOverview {
                    version: item.version,
                    signature: item.signature.0.clone(),
                    folder_id: item.folder_id,
                    name: overview.name,
                    username: overview.username,
                    url: overview.url,
                    description: overview.description,
                    one_time_code: overview.one_time_code,
                    fields,
                    shown_fields,
                    password_label: overview.password_label,
                    tile_color: overview.tile_color,
                    tile_icon: overview.tile_icon,
                    tile_image_id: tile_id,
                    sign_in,
                    sign_in_name,
                    sign_in_login,
                    archived_at,
                    archive_reason,
                    archived_folder,
                    related,
                }),
            )))
        };

        const PARALLEL_THRESHOLD: usize = 64;
        let decrypted: Vec<(ItemId, Arc<CachedOverview>)> = if missing.len() < PARALLEL_THRESHOLD {
            let mut out = Vec::with_capacity(missing.len());
            for item in missing {
                if let Some(pair) = decrypt_one(item)? {
                    out.push(pair);
                }
            }
            out
        } else {
            let workers = std::thread::available_parallelism()
                .map_or(1, std::num::NonZero::get)
                .min(missing.len().div_ceil(PARALLEL_THRESHOLD))
                .max(1);
            let chunk_size = missing.len().div_ceil(workers);
            type DecryptedChunk = Vec<(ItemId, Arc<CachedOverview>)>;
            let results: Vec<Result<DecryptedChunk>> = std::thread::scope(|scope| {
                let handles: Vec<_> = missing
                    .chunks(chunk_size)
                    .map(|chunk| {
                        scope.spawn(move || {
                            let mut out = Vec::with_capacity(chunk.len());
                            for &item in chunk {
                                if let Some(pair) = decrypt_one(item)? {
                                    out.push(pair);
                                }
                            }
                            Ok(out)
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|h| {
                        h.join()
                            .unwrap_or_else(|_| Err(anyhow::anyhow!("decrypt worker panicked")))
                    })
                    .collect()
            });
            let mut out = Vec::with_capacity(missing.len());
            for res in results {
                out.extend(res?);
            }
            out
        };
        let mut cache = self
            .overview_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for (id, entry) in decrypted {
            cache.insert(id, entry);
        }
        Ok(())
    }
}

fn approx_request_bytes(request: &PutItemRequest) -> usize {
    512 + request.item.overview.ciphertext.0.len() * 4 / 3
        + request.item.details.ciphertext.0.len() * 4 / 3
        + (request.item.keys.people.len() + request.item.keys.groups.len()) * 256
}

/// What the server answers a save with, if it's the version just sealed here; that's the
/// only thing a save puts in the local copy. A server can't slip another login, or
/// another version of this one, in with its answer.
fn kept(sent: &EncryptedItem, saved: EncryptedItem) -> Result<EncryptedItem> {
    if saved != *sent {
        bail!("the server answered the save with something else than what was saved");
    }
    Ok(saved)
}

/// What sharing one login came to.
enum Shared {
    Done,
    /// The person or group already had it directly.
    Already,
    /// Others kept saving newer versions while it was tried.
    ChangedFirst,
}

/// How a save changes who has a login directly.
/// A login's next version, sealed, to save with others (`Vault::put_versions`), with what
/// saving it alone would send along: roles for whoever it's newly shared with, its next
/// signed entry, and whether its password is new.
struct NewVersion {
    current: EncryptedItem,
    item: EncryptedItem,
    roles: Vec<Member>,
    group_roles: Vec<GroupShare>,
    entry: Option<ItemEntry>,
    password_changed: bool,
}

impl NewVersion {
    /// A version that changes nothing about whom the login is shared with.
    fn plain(current: EncryptedItem, item: EncryptedItem) -> Self {
        Self {
            current,
            item,
            roles: Vec::new(),
            group_roles: Vec::new(),
            entry: None,
            password_changed: false,
        }
    }
}

pub(super) enum People<'a> {
    Same,
    Add(UserId, &'a AccountPublicKeys, Role),
    Drop(UserId),
    AddGroup(&'a GroupEntry, Role),
    DropGroup(GroupId),
}

/// How long a deleted login can be brought back.
const DELETED_KEPT_SECONDS: i64 = 30 * 86_400;

/// Which of a login's fields differ between two of its versions.
fn changes(before: &(Overview, Details), after: &(Overview, Details)) -> Vec<String> {
    let ((before_overview, before_details), (after_overview, after_details)) = (before, after);
    [
        ("name", before_overview.name != after_overview.name),
        (
            "username",
            before_overview.username != after_overview.username,
        ),
        ("website", before_overview.url != after_overview.url),
        (
            "description",
            before_overview.description != after_overview.description,
        ),
        (
            "password",
            before_details.password != after_details.password,
        ),
        (
            "password's name",
            before_overview.password_label != after_overview.password_label,
        ),
        ("sign-in", before_overview.sign_in != after_overview.sign_in),
        (
            "related logins",
            before_overview.related != after_overview.related,
        ),
        (
            "archived",
            before_overview.archived != after_overview.archived,
        ),
        (
            "icon",
            before_overview.tile_color != after_overview.tile_color
                || before_overview.tile_icon != after_overview.tile_icon
                || before_overview.tile_image != after_overview.tile_image,
        ),
        ("notes", before_details.notes != after_details.notes),
        ("one-time code", before_details.otp != after_details.otp),
        (
            "custom fields",
            before_details.fields != after_details.fields
                || before_overview.shown_fields != after_overview.shown_fields,
        ),
    ]
    .into_iter()
    .filter(|(_, changed)| *changed)
    .map(|(field, _)| field.to_owned())
    .collect()
}

/// Fails if a custom field shown and one hidden have the same name: each is used once in a
/// login, in any case. The error doesn't repeat it: it's decrypted data.
fn fields_named_once(overview: &Overview, details: &Details) -> Result<()> {
    let shown: HashSet<String> = overview
        .shown_fields
        .iter()
        .map(|field| field.name.to_lowercase())
        .collect();
    if details
        .fields
        .iter()
        .any(|field| shown.contains(&field.name.to_lowercase()))
    {
        bail!("two custom fields have the same name; give each its own");
    }
    Ok(())
}

/// A way to sign in as it's kept: `with` trimmed, another account's name trimmed, and one
/// this build names itself, typed as another, by its own name ("other:GitHub" is
/// `github`). None for nothing to say, which is a password.
fn kept_sign_in(mut sign_in: SignIn) -> Result<Option<SignIn>> {
    sign_in.with = sign_in.with.trim().to_owned();
    if let Some(name) = sign_in.with.strip_prefix(SignIn::OTHER) {
        let name = name.trim();
        if name.is_empty() {
            bail!("name the account it signs in with");
        }
        if name.chars().count() > MAX_ACCOUNT_NAME {
            bail!("an account's name can be at most {MAX_ACCOUNT_NAME} characters");
        }
        let known = SIGN_IN_ACCOUNTS
            .iter()
            .find(|account| keystead_core::items::sign_in_name(account).eq_ignore_ascii_case(name));
        sign_in.with = match known {
            Some(account) => (*account).to_owned(),
            None => format!("{}{name}", SignIn::OTHER),
        };
    }
    if sign_in.with.len() > MAX_TILE_VALUE {
        bail!("how a login signs in is too long");
    }
    Ok((!sign_in.with.is_empty()).then_some(sign_in))
}

/// `details` as a login keeps them: with a way to sign in, without a password, which
/// would otherwise stay hidden and checked by Password Health though nobody uses it.
fn without_password(overview: &Overview, mut details: Details) -> Details {
    if overview.sign_in.is_some() {
        zeroize::Zeroize::zeroize(&mut details.password);
    }
    details
}

/// Mail services' own sites, where the login of a mailbox an emailed code or link goes to
/// would be, with their subdomains: Gmail and Google Workspace, Outlook and Microsoft 365,
/// iCloud Mail, and other mail services people use.
const MAIL_SITES: &[&str] = &[
    "google.com",
    "gmail.com",
    "microsoft.com",
    "microsoftonline.com",
    "live.com",
    "outlook.com",
    "office.com",
    "office365.com",
    "icloud.com",
    "apple.com",
    "fastmail.com",
    "proton.me",
    "protonmail.com",
    "zoho.com",
    "zoho.eu",
    "yahoo.com",
    "aol.com",
    "gmx.com",
    "gmx.net",
    "hey.com",
    "tuta.com",
    "tutanota.com",
    "mailbox.org",
    "posteo.de",
    "migadu.com",
    "runbox.com",
    "yandex.com",
    "mail.ru",
];

/// Whether `row` may be the login of the mailbox or account a login signs in `with` (see
/// [`Vault::sign_in_candidates`]).
fn could_hold(with: &str, row: &ItemRow) -> bool {
    let host = crate::icons::site_of(&row.url);
    let on = |sites: &[&str]| {
        host.as_deref().is_some_and(|host| {
            sites
                .iter()
                .any(|site| host == *site || host.ends_with(&format!(".{site}")))
        })
    };
    if with == SignIn::EMAIL {
        return on(MAIL_SITES)
            || host
                .as_deref()
                .is_some_and(|host| host.starts_with("mail.") || host.starts_with("webmail."));
    }
    let sites = account_sites(with);
    if !sites.is_empty() {
        return on(sites);
    }
    // Another account, by the name typed for it: "Okta" for acme.okta.com or a login named
    // "Okta (Acme)".
    let name = keystead_core::items::sign_in_name(with).to_lowercase();
    let squeezed: String = name.chars().filter(|c| c.is_alphanumeric()).collect();
    !squeezed.is_empty()
        && (host.as_deref().is_some_and(|host| host.contains(&squeezed))
            || row.name.to_lowercase().contains(&name))
}

/// The sites of an account elsewhere a login signs in with, where its own login would be:
/// accounts.google.com and gmail.com for Google.
fn account_sites(with: &str) -> &'static [&'static str] {
    match with {
        "google" => &["google.com", "gmail.com"],
        "apple" => &["apple.com", "icloud.com"],
        "microsoft" => &[
            "microsoft.com",
            "microsoftonline.com",
            "live.com",
            "outlook.com",
            "office.com",
        ],
        "github" => &["github.com"],
        _ => &[],
    }
}

fn unlock_with(
    item: &EncryptedItem,
    folder_keys: &[FolderKey],
    keys: &AccountKeys,
    me: UserId,
    groups: &GroupKeyring,
) -> Result<ItemKey> {
    for folder_key in folder_keys {
        if let Ok(key) = item.unlock_with(Some(folder_key), keys, me, groups) {
            return Ok(key);
        }
    }
    Ok(item.unlock_with(None, keys, me, groups)?)
}

#[cfg(test)]
mod tests {
    use keystead_core::keys::{AccountSecret, SoftwareDeviceKey};

    use super::*;

    #[test]
    fn the_check_token_is_given_after_each_unlock_and_hourly_until_taken() {
        let start = Instant::now();
        let later = |minutes: u64| start + Duration::from_secs(minutes * 60);
        // The first sync after unlocking, taken before or not.
        assert!(watch_due(None, false, start));
        assert!(watch_due(None, true, start));
        // Taken: not again until the next unlock.
        assert!(!watch_due(Some(start), true, later(1)));
        assert!(!watch_due(Some(start), true, later(600)));
        // Not taken, as by a server before 0.39.0: again after an hour, not before.
        assert!(!watch_due(Some(start), false, later(1)));
        assert!(!watch_due(Some(start), false, later(59)));
        assert!(watch_due(Some(start), false, later(60)));
    }

    /// The server says why itself from 0.56.0; before, this does, without its status code.
    #[test]
    fn a_kit_refused_says_what_to_do_whatever_the_server() {
        let refused = |code, body| kit_refused(Failure::Status { code, body }).to_string();
        let older = refused(403, serde_json::json!({ "error": NO_ACCOUNT_BEFORE_0_56 }));
        assert!(older.contains("use the newest"), "{older}");
        let newer = refused(403, serde_json::json!({ "error": "it was replaced" }));
        assert_eq!(newer, "it was replaced");
        // Not from Keystead's server, as from a proxy in front of it.
        assert_eq!(refused(403, serde_json::Value::Null), "server answered 403");
        assert_eq!(refused(500, serde_json::Value::Null), "server answered 500");
    }

    #[test]
    fn generated_passwords_follow_their_recipe() {
        let lower = |c: char| c.is_ascii_lowercase();
        let upper = |c: char| c.is_ascii_uppercase();
        let digit = |c: char| c.is_ascii_digit();
        let symbol = |c: char| PASSWORD_SYMBOLS.contains(c);
        assert_eq!(generate_password().chars().count(), 24);
        // The shortest, many times over: each kind there every time, nothing else.
        for _ in 0..500 {
            let password = generate_password_with(PasswordRecipe {
                length: 8,
                ..Default::default()
            });
            assert_eq!(password.len(), 8);
            for kind in [lower, upper, digit, symbol] {
                assert!(password.chars().any(kind), "{password}");
            }
            assert!(!password.contains(['l', 'I', 'O', '0', '1']), "{password}");
        }
        let letters = generate_password_with(PasswordRecipe {
            length: 40,
            digits: false,
            symbols: false,
        });
        assert!(letters.chars().all(|c| lower(c) || upper(c)), "{letters}");
        let no_symbols = generate_password_with(PasswordRecipe {
            length: 40,
            symbols: false,
            ..Default::default()
        });
        assert!(no_symbols.chars().any(digit));
        assert!(!no_symbols.chars().any(symbol), "{no_symbols}");
        // Kept within the lengths there are.
        for (asked, made) in [(0, 8), (3, 8), (256, 256), (10_000, 256)] {
            let password = generate_password_with(PasswordRecipe {
                length: asked,
                ..Default::default()
            });
            assert_eq!(password.len(), made);
        }
    }

    /// A vault that has never talked to a server, to feed entries a server might send.
    fn offline_vault() -> Vault {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        // A folder of its own: saving a profile makes its folder private.
        let folder = std::env::temp_dir().join(format!(
            "keystead-vault-unit-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let path = folder.join("profile.json");
        let keys = AccountKeys::derive(&AccountSecret::generate());
        let profile = Profile::new(
            "http://127.0.0.1:9",
            "Olivia",
            OWNER,
            DeviceId::random(),
            keys.public(),
        );
        let vault = Vault::create(
            &path,
            profile,
            keys,
            Arc::new(SoftwareDeviceKey::generate()),
        )
        .unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        vault
    }

    /// A folder's record as the server sends it: `keys` oldest first, the last one current
    /// and wrapped for the vault's account.
    fn folder_record(vault: &Vault, folder_id: FolderId, keys: &[&FolderKey]) -> FolderRecord {
        let current = keys.last().unwrap();
        FolderRecord {
            info: FolderInfo {
                name: "Production".into(),
            }
            .seal(folder_id, current)
            .unwrap(),
            wrapped_key: vault
                .keys
                .public()
                .wrap_folder_key(current, folder_id)
                .unwrap(),
            generation: keys.len() as u32 - 1,
            chain: keys
                .windows(2)
                .zip(1..)
                .map(|(pair, generation)| KeyLink {
                    generation,
                    previous: pair[1].seal_previous(pair[0], folder_id, generation),
                })
                .collect(),
            via_group: None,
            entries: Vec::new(),
        }
    }

    fn joined(folder_id: FolderId, record: FolderRecord) -> SyncEntry {
        SyncEntry::Joined {
            seq: 1,
            folder_id,
            info: record.info,
            wrapped_key: record.wrapped_key,
            generation: record.generation,
            chain: record.chain,
            via_group: None,
            items: Vec::new(),
            entries: record.entries,
        }
    }

    fn rekeyed(folder_id: FolderId, record: FolderRecord) -> SyncEntry {
        SyncEntry::Rekeyed {
            seq: 1,
            folder_id,
            info: record.info,
            wrapped_key: record.wrapped_key,
            generation: record.generation,
            chain: record.chain,
            via_group: None,
            entries: record.entries,
        }
    }

    /// The generation of the folder's key here, and whether it's `key`.
    fn holds(vault: &Vault, folder_id: FolderId, key: &FolderKey) -> Option<u32> {
        let record = vault.profile.folders.get(&folder_id)?;
        let held = record
            .open_key(&vault.keys, &vault.groups, folder_id)
            .unwrap();
        (held.pin(folder_id) == key.pin(folder_id)).then_some(record.generation)
    }

    #[test]
    fn a_known_folder_only_takes_keys_of_its_own() {
        let mut vault = offline_vault();
        let mut summary = SyncSummary::default();
        let folder_id = FolderId::random();
        let (first, second, third) = (
            FolderKey::generate(),
            FolderKey::generate(),
            FolderKey::generate(),
        );
        // What a server can make without any member's help: a key of its own, wrapped for
        // the account, alone or on top of a chain that doesn't open to the real keys.
        let made_up = FolderKey::generate();

        let record = folder_record(&vault, folder_id, &[&first]);
        vault.apply_entry(joined(folder_id, record), &mut summary);
        assert_eq!(holds(&vault, folder_id, &first), Some(0));

        // The folder again, or a new key for it, with a made-up key: ignored.
        let record = folder_record(&vault, folder_id, &[&made_up]);
        vault.apply_entry(joined(folder_id, record), &mut summary);
        let record = folder_record(&vault, folder_id, &[&made_up]);
        vault.apply_entry(rekeyed(folder_id, record), &mut summary);
        let record = folder_record(&vault, folder_id, &[&FolderKey::generate(), &made_up]);
        vault.apply_entry(rekeyed(folder_id, record), &mut summary);
        assert_eq!(holds(&vault, folder_id, &first), Some(0));

        // A real new key, whose chain leads back to the first: taken.
        let record = folder_record(&vault, folder_id, &[&first, &second]);
        vault.apply_entry(rekeyed(folder_id, record), &mut summary);
        assert_eq!(holds(&vault, folder_id, &second), Some(1));
        // The older key again: ignored.
        let record = folder_record(&vault, folder_id, &[&first]);
        vault.apply_entry(rekeyed(folder_id, record), &mut summary);
        assert_eq!(holds(&vault, folder_id, &second), Some(1));

        // Leaving doesn't forget which folder it was: it can't come back with a made-up
        // key, and does come back with a real one.
        vault.apply_entry(SyncEntry::Left { seq: 2, folder_id }, &mut summary);
        assert!(!vault.profile.folders.contains_key(&folder_id));
        let record = folder_record(&vault, folder_id, &[&made_up]);
        vault.apply_entry(joined(folder_id, record), &mut summary);
        assert!(!vault.profile.folders.contains_key(&folder_id));
        let record = folder_record(&vault, folder_id, &[&first, &second, &third]);
        vault.apply_entry(joined(folder_id, record), &mut summary);
        assert_eq!(holds(&vault, folder_id, &third), Some(2));

        // The fingerprints survive a save and a load.
        let saved = serde_json::to_string(&*vault.profile).unwrap();
        let loaded: Profile = serde_json::from_str(&saved).unwrap();
        assert_eq!(
            loaded.folder_pins.get(&folder_id),
            Some(&first.pin(folder_id))
        );
    }

    #[test]
    fn a_folders_members_must_be_signed_by_people_the_owner_approved() {
        let mut vault = offline_vault();
        let mut summary = SyncSummary::default();
        let me = vault.profile.user_id;
        let mut entry = DirectoryEntry::new(me, "Olivia", vault.keys.public());
        entry.approve(&vault.keys);
        vault.profile.set_directory(vec![entry]);
        let stranger = AccountKeys::derive(&AccountSecret::generate());

        let signed = |vault: &Vault, folder_id, key: &FolderKey, by: UserId, keys: &AccountKeys| {
            let mut record = folder_record(vault, folder_id, &[key]);
            let mut entry = FolderEntry::first(folder_id, 0, key, vec![me, by], Vec::new());
            entry.sign(by, keys);
            record.entries.push(entry);
            record
        };
        // A folder whose members someone the owner never approved signed for: what a
        // server, or anyone, can make up. Not taken.
        let (made_up, key) = (FolderId::random(), FolderKey::generate());
        let record = signed(&vault, made_up, &key, UserId(9), &stranger);
        vault.apply_entry(joined(made_up, record), &mut summary);
        assert!(!vault.profile.folders.contains_key(&made_up));

        // One this account signed for is.
        let (folder_id, key) = (FolderId::random(), FolderKey::generate());
        let mut record = folder_record(&vault, folder_id, &[&key]);
        let mut entry = FolderEntry::first(folder_id, 0, &key, vec![me], Vec::new());
        let keys = &vault.keys;
        entry.sign(me, keys);
        record.entries.push(entry.clone());
        vault.apply_entry(joined(folder_id, record), &mut summary);
        assert_eq!(holds(&vault, folder_id, &key), Some(0));

        // Not with entries for another key than the one that came with them.
        let other = FolderId::random();
        let mut record = folder_record(&vault, other, &[&FolderKey::generate()]);
        let mut for_key = FolderEntry::first(other, 0, &key, vec![me], Vec::new());
        for_key.sign(me, &vault.keys);
        record.entries.push(for_key);
        vault.apply_entry(joined(other, record), &mut summary);
        assert!(!vault.profile.folders.contains_key(&other));

        // And a folder that has had signed members doesn't go back to having none, or to
        // others than the ones here.
        let record = folder_record(&vault, folder_id, &[&key]);
        vault.apply_entry(rekeyed(folder_id, record), &mut summary);
        assert_eq!(vault.profile.folders[&folder_id].entries, [entry.clone()]);
        let mut record = folder_record(&vault, folder_id, &[&key]);
        let mut again = FolderEntry::first(folder_id, 0, &key, vec![me], Vec::new());
        again.groups.push(GroupId::random());
        again.sign(me, &vault.keys);
        record.entries.push(again);
        vault.apply_entry(rekeyed(folder_id, record), &mut summary);
        assert_eq!(vault.profile.folders[&folder_id].entries, [entry]);
    }

    #[test]
    fn a_profile_from_before_fingerprints_gets_them_from_the_folders_it_has() {
        let mut vault = offline_vault();
        let mut summary = SyncSummary::default();
        let folder_id = FolderId::random();
        let (first, second) = (FolderKey::generate(), FolderKey::generate());
        let record = folder_record(&vault, folder_id, &[&first, &second]);
        vault.profile.folders.insert(folder_id, record);
        assert!(vault.profile.folder_pins.is_empty());

        let record = folder_record(&vault, folder_id, &[&FolderKey::generate()]);
        vault.apply_entry(joined(folder_id, record), &mut summary);
        let made_up = FolderKey::generate();
        let record = folder_record(&vault, folder_id, &[&first, &second, &made_up]);
        vault.apply_entry(rekeyed(folder_id, record), &mut summary);
        // That last one is a real chain, so it's taken; the one before it wasn't.
        assert_eq!(holds(&vault, folder_id, &made_up), Some(2));
        assert_eq!(
            vault.profile.folder_pins.get(&folder_id),
            Some(&first.pin(folder_id))
        );
    }

    #[test]
    fn a_save_keeps_only_the_version_it_sealed() {
        let keys = AccountKeys::derive(&AccountSecret::generate());
        let seal = |name: &str| {
            let id = ItemId::random();
            let key = ItemKey::generate();
            let item_keys = ItemKeys {
                owner: Some(key.seal_for_owner(id, OWNER, &keys)),
                ..ItemKeys::default()
            };
            let at = ItemVersion {
                id,
                folder_id: None,
                owner: Some(OWNER),
                version: 1,
                author: OWNER,
            };
            let overview = Overview {
                name: name.into(),
                ..Overview::default()
            };
            EncryptedItem::seal(at, &key, item_keys, &keys, &overview, &Details::default()).unwrap()
        };
        let sent = seal("Bank");
        assert_eq!(kept(&sent, sent.clone()).unwrap(), sent);
        // Another login, even one validly signed by this account, isn't what was saved.
        assert!(kept(&sent, seal("Planted")).is_err());
        let mut altered = sent.clone();
        altered.version = 2;
        assert!(kept(&sent, altered).is_err());
    }

    #[test]
    fn a_session_is_renewed_halfway_and_signed_in_again_near_its_end() {
        let asked = Instant::now();
        let session = SessionTimes::new(asked, 15 * 60);
        let at = |seconds| session.step(asked + Duration::from_secs(seconds));
        assert_eq!(at(0), SessionStep::Use);
        assert_eq!(at(449), SessionStep::Use);
        assert_eq!(at(450), SessionStep::Renew);
        assert_eq!(at(839), SessionStep::Renew);
        assert_eq!(at(840), SessionStep::SignIn);
        // Shorter than the margin: signed in afresh each time, never used stale.
        let short = SessionTimes::new(asked, 30);
        assert_eq!(short.step(asked), SessionStep::SignIn);

        // Once the server won't renew it, the session is used to its end.
        let mut refused = session;
        refused.stop_renewing();
        let at = |seconds| refused.step(asked + Duration::from_secs(seconds));
        assert_eq!(at(450), SessionStep::Use);
        assert_eq!(at(839), SessionStep::Use);
        assert_eq!(at(840), SessionStep::SignIn);
    }

    #[test]
    fn invites_survive_the_trip_through_a_message() {
        let mut invite = InviteInfo {
            server: "https://keys.example.com".into(),
            token: "tok_123".into(),
            owner_fingerprint: "ab12cd34".into(),
            key: None,
            expires_at: None,
        };
        assert_eq!(InviteInfo::parse(&invite.command()).unwrap(), invite);
        // Wrapped by a mail client, without the command name, with stray spaces.
        let wrapped = "  https://keys.example.com\n tok_123\n--owner ab12cd34\n";
        assert_eq!(InviteInfo::parse(wrapped).unwrap(), invite);

        // With a key (0.18.0 and later), which must come through whole.
        let owner = AccountKeys::derive(&AccountSecret::generate());
        let key = owner.invite_key(&InviteKey::new_nonce(), "Sam").encode();
        invite.key = Some(key.clone());
        assert_eq!(InviteInfo::parse(&invite.command()).unwrap(), invite);
        let wrapped = format!("https://keys.example.com tok_123\n--owner ab12cd34 --key\n{key}");
        assert_eq!(InviteInfo::parse(&wrapped).unwrap(), invite);
        let cut = invite.command();
        let error = InviteInfo::parse(&cut[..cut.len() - 3]).unwrap_err();
        assert!(error.to_string().contains("cut short"), "{error}");
        let error = InviteInfo::parse(cut.trim_end_matches(&key)).unwrap_err();
        assert!(error.to_string().contains("cut short"), "{error}");
    }

    #[test]
    fn malformed_invites_are_rejected() {
        for text in [
            "",
            "keystead join https://keys.example.com tok_123",
            "keystead join https://keys.example.com tok_123 --owner",
            "keystead join keys.example.com tok_123 --owner ab12",
            "keystead join https://keys.example.com --owner ab12",
            "keystead join https://keys.example.com tok_123 extra --owner ab12",
        ] {
            assert!(InviteInfo::parse(text).is_err(), "accepted {text:?}");
        }
    }
}
