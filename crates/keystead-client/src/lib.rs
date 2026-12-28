//! The client side of Keystead, shared by the CLI and the desktop apps: enrolling,
//! signing in, syncing and verifying the feed, the local encrypted copy, and every action
//! a member can take.
//!
//! Platform code supplies two things: the account secret (unwrapped however the platform
//! keeps it) and the device's sign-in key, through [`DeviceSigner`]. The CLI uses a
//! software key; macOS uses the Secure Enclave.

mod connect;
pub mod http;
pub mod icons;
pub mod profile;
pub mod qr;
mod vault;

pub mod export;
pub mod import;
pub mod updates;

pub use export::{MIN_EXPORT_PASSPHRASE, PreparedKdbx};
pub use import::{ImportedLogin, WrongPassphrase, read_kdbx};
pub use vault::{
    ApprovedRecovery, ArchivedMany, ChangeWait, DeletedMany, DeletedRow, DeviceRow,
    DeviceSetupLine, EditOutcome, FOLDER_SEPARATOR, FolderContents, FolderDeletion, FolderMove,
    GroupMemberRow, GroupRow, GroupShareRow, HealthCheck, HealthRow, HistoryRow, ImportFolder,
    ImportPlan, ImportSummary, InviteInfo, ItemRow, JoiningDevice, KdbxExport, KitChangeStarted,
    KitChangeState, KitCheck, LocalAbilities, LoginPlace, MAX_ACCOUNT_NAME, MemberRow, MovedMany,
    NewAccount, NewFolder, OLD_AFTER_SECONDS, PASSWORD_LENGTHS, PASSWORD_SYMBOLS, PasswordHealth,
    PasswordRecipe, RecoveryClaim, RecoveryLine, RecoveryProgress, RecoveryRequest, RelatedLink,
    RenamedFolder, SettingsSaved, ShareWith, SharedMany, SyncFetch, SyncSummary, ToChangeRow,
    UndeletedMany, UserRow, Vault, WAIT_SECONDS, Waited, WebsiteIconJob, Whoami, archived_folders,
    check_recovery_kit, claim_recovery, device_password_problem, finish_recovery,
    generate_password, generate_password_with, in_folder, join, kit_devices_while_locked, recover,
    recovery_approved, recovery_progress, setup, takes_software_devices, tile_image_id,
};

use keystead_core::api::KeyStorage;
use keystead_core::encoding::Bytes;
use keystead_core::keys::{DevicePublicKey, SoftwareDeviceKey};

/// A device's sign-in key. The private half stays wherever the platform keeps it.
pub trait DeviceSigner: Send + Sync {
    fn public_key(&self) -> DevicePublicKey;
    fn sign(&self, message: &[u8]) -> anyhow::Result<Bytes>;
    /// How the device keeps this key and the account secret, for the server's device list
    /// and the owner's say over devices without a security chip. None says nothing about it,
    /// as the CLI does.
    fn key_storage(&self) -> Option<KeyStorage> {
        None
    }
}

impl DeviceSigner for SoftwareDeviceKey {
    fn public_key(&self) -> DevicePublicKey {
        self.public()
    }

    fn sign(&self, message: &[u8]) -> anyhow::Result<Bytes> {
        Ok(SoftwareDeviceKey::sign(self, message))
    }
}
