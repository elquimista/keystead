//! What each `keystead` command does: load the CLI's keys, unlock the vault from
//! `keystead-client`, and call it.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use keystead_client::profile::{KitChangeEnd, KitChangeEnded};
use keystead_client::{
    ApprovedRecovery, ArchivedMany, DeletedMany, DeviceSetupLine, FolderDeletion, ImportPlan,
    ImportSummary, ImportedLogin, JoiningDevice, KdbxExport, KitChangeState, NewAccount, NewFolder,
    PasswordHealth, RecoveryClaim, RecoveryLine, RecoveryProgress, RecoveryRequest, RenamedFolder,
    SharedMany, Vault, claim_recovery, finish_recovery, read_kdbx, recovery_progress,
};
pub use keystead_client::{
    DeletedRow, DeviceRow, EditOutcome, GroupRow, GroupShareRow, HealthRow, HistoryRow, InviteInfo,
    ItemRow, MemberRow, SettingsSaved, ShareWith, SyncSummary, ToChangeRow, UserRow, Whoami,
    generate_password,
};
pub use keystead_core::api::{PendingInvite, Role};
use keystead_core::ids::{DeviceId, ItemId, UserId};
use keystead_core::items::{CustomField, Details, Overview, Related, SIGN_IN_ACCOUNTS, SignIn};
use keystead_core::keys::{AccountKeys, AccountSecret, SoftwareDeviceKey};
use keystead_core::otp::OneTimeCode;
pub use keystead_core::settings::HealthProblem;

use crate::device::{DeviceFile, profile_path};

/// Claims a new server with its setup code. The caller becomes user 1, the owner.
pub fn setup(home: &Path, server: &str, setup_code: &str, name: &str) -> Result<Whoami> {
    refuse_existing(home)?;
    let secret = AccountSecret::generate();
    let key = Arc::new(SoftwareDeviceKey::generate());
    let vault = keystead_client::setup(
        &profile_path(home),
        new_account(server, &secret, &key),
        setup_code,
        name,
    )?;
    DeviceFile::new(&key, &secret).save(home)?;
    Ok(vault.whoami())
}

/// Joins with an invite, pinning the owner's keys after checking their fingerprint. With
/// the invite's key, the owner's app approves the account on its own.
pub fn join(
    home: &Path,
    server: &str,
    token: &str,
    owner_fingerprint: &str,
    invite_key: Option<&str>,
) -> Result<Whoami> {
    refuse_existing(home)?;
    let secret = AccountSecret::generate();
    let key = Arc::new(SoftwareDeviceKey::generate());
    let vault = keystead_client::join(
        &profile_path(home),
        new_account(server, &secret, &key),
        token,
        owner_fingerprint,
        invite_key,
    )?;
    DeviceFile::new(&key, &secret).save(home)?;
    Ok(vault.whoami())
}

/// Recovers an account onto this machine with the words from its recovery kit, then
/// fetches its folders and logins. The owner can leave out the owner's fingerprint.
pub fn recover(
    home: &Path,
    server: &str,
    owner_fingerprint: Option<&str>,
    words: &str,
) -> Result<Whoami> {
    refuse_existing(home)?;
    let secret = AccountSecret::from_recovery_words(words)?;
    let key = Arc::new(SoftwareDeviceKey::generate());
    let mut vault = keystead_client::recover(
        &profile_path(home),
        new_account(server, &secret, &key),
        owner_fingerprint,
    )?;
    DeviceFile::new(&key, &secret).save(home)?;
    if let Err(error) = vault.sync() {
        eprintln!("warning: recovered, but couldn't sync yet ({error:#}); run `keystead sync`");
    }
    Ok(vault.whoami())
}

/// Recovers an account onto this machine with the owner's help: makes new keys, sends them
/// with the owner's line, shows their fingerprint to read to the owner, and waits until the
/// owner approves them; then fetches what's there. The keys are kept from the start, so if
/// waiting stops (Ctrl-C, a dropped connection), running it again sends the same keys and
/// picks up where it left off, even after the owner approved.
pub fn recover_with_help(
    home: &Path,
    line: &str,
    device_name: &str,
    show: impl Fn(&RecoveryClaim),
    still_trying: impl Fn(&anyhow::Error),
) -> Result<Whoami> {
    let line = RecoveryLine::parse(line)?;
    let earlier = if profile_path(home).exists() {
        None
    } else {
        DeviceFile::load(home)
            .ok()
            .and_then(|file| Some((file.recovering_device()?, file)))
    };
    let (device_id, secret, key) = match earlier {
        Some((device_id, file)) => (device_id, file.secret()?, Arc::new(file.key()?)),
        None => {
            refuse_existing(home)?;
            let secret = AccountSecret::generate();
            let key = SoftwareDeviceKey::generate();
            let device_id = DeviceId::random();
            DeviceFile::recovering(&key, &secret, device_id).save(home)?;
            (device_id, secret, Arc::new(key))
        }
    };
    let account = NewAccount {
        server: &line.server,
        secret: &secret,
        device_id,
        device_name,
        signer: key.clone(),
    };
    let claim = claim_recovery(&line, &account)?;
    show(&claim);
    loop {
        match recovery_progress(&line) {
            Ok(RecoveryProgress::Approved) => break,
            Ok(RecoveryProgress::Waiting) => {}
            Ok(RecoveryProgress::Ended) => {
                DeviceFile::delete(home)?;
                bail!("the owner cancelled this recovery, or it expired; ask them to start again")
            }
            Err(error) => still_trying(&error),
        }
        std::thread::sleep(RECOVERY_POLL);
    }
    let mut vault = finish_recovery(&profile_path(home), account, &line).context(
        "the owner approved, but this machine couldn't finish; run the same command again",
    )?;
    DeviceFile::new(&key, &secret).save(home)?;
    if let Err(error) = vault.sync() {
        eprintln!("warning: recovered, but couldn't sync yet ({error:#}); run `keystead sync`");
    }
    Ok(vault.whoami())
}

/// How often a machine recovering with the owner's help asks whether they've approved.
const RECOVERY_POLL: Duration = Duration::from_secs(3);

/// Starts a recovery with the owner's help for someone (owner only); returns the line to
/// send them.
pub fn start_recovery(home: &Path, user: UserId, sign_out_devices: bool) -> Result<RecoveryLine> {
    open(home)?.start_recovery(user, sign_out_devices)
}

pub fn recovery_request(home: &Path, user: UserId) -> Result<Option<RecoveryRequest>> {
    open(home)?.recovery_request(user)
}

pub fn approve_recovery(home: &Path, user: UserId, fingerprint: &str) -> Result<ApprovedRecovery> {
    open(home)?.approve_recovery(user, fingerprint)
}

/// Cancels a recovery: someone's (owner), or this account's own.
pub fn cancel_recovery(home: &Path, user: Option<UserId>) -> Result<()> {
    let mut vault = open(home)?;
    let user = user.unwrap_or(vault.whoami().user_id);
    vault.cancel_recovery(user)
}

/// Turns escrow on or off; `None` only says whether it's on.
pub fn escrow(home: &Path, on: Option<bool>) -> Result<bool> {
    let mut vault = refreshed(home)?;
    if let Some(on) = on {
        vault.set_escrow(on)?;
    }
    Ok(vault.whoami().escrow)
}

/// Adds another device to this account from this machine: shows the setup line, waits for
/// the new device to join, asks for the code it shows (three tries), and sends it the
/// account secret, sealed for it. Returns its name.
pub fn add_device(
    home: &Path,
    show_line: impl Fn(&str),
    ask_code: impl Fn(&str) -> Result<String>,
) -> Result<String> {
    let secret = DeviceFile::load(home)?.secret()?;
    let mut vault = open(home)?;
    let line = vault.start_adding_device()?;
    show_line(&line.command());
    let deadline = Instant::now() + TRANSFER_WAIT;
    let name = loop {
        if let Some(name) = vault.new_device()? {
            break name;
        }
        if Instant::now() > deadline {
            vault.cancel_adding_device();
            bail!("no device joined in ten minutes; start again");
        }
        std::thread::sleep(POLL_EVERY);
    };
    let mut tries = 0;
    loop {
        let code = ask_code(&name)?;
        match vault.send_account_to_new_device(&code, &secret) {
            Ok(name) => return Ok(name),
            Err(error) if tries < 2 => {
                tries += 1;
                eprintln!("{error:#}");
            }
            Err(error) => {
                vault.cancel_adding_device();
                return Err(error);
            }
        }
    }
}

/// Adds this machine to an account from a device that already has it: joins with the setup
/// line, shows the code to type there, waits for the account secret, then registers this
/// machine as recovery does, checking the owner's fingerprint from the line.
pub fn add_this_device(
    home: &Path,
    line: &str,
    name: &str,
    show_code: impl Fn(&str),
) -> Result<Whoami> {
    refuse_existing(home)?;
    let joining = JoiningDevice::start(DeviceSetupLine::parse(line)?, name)?;
    show_code(joining.code());
    let deadline = Instant::now() + TRANSFER_WAIT;
    let secret = loop {
        if let Some(secret) = joining.poll()? {
            break secret;
        }
        if Instant::now() > deadline {
            bail!("the other device sent nothing in ten minutes; start again there");
        }
        std::thread::sleep(POLL_EVERY);
    };
    let key = Arc::new(SoftwareDeviceKey::generate());
    let account = NewAccount {
        server: &joining.line().server,
        secret: &secret,
        device_id: DeviceId::random(),
        device_name: name,
        signer: key.clone(),
    };
    let mut vault = joining.finish(&profile_path(home), account)?;
    DeviceFile::new(&key, &secret).save(home)?;
    if let Err(error) = vault.sync() {
        eprintln!("warning: added, but couldn't sync yet ({error:#}); run `keystead sync`");
    }
    Ok(vault.whoami())
}

/// How long either side of adding a device waits for the other, and how often it asks.
const TRANSFER_WAIT: Duration = Duration::from_secs(10 * 60);
const POLL_EVERY: Duration = Duration::from_secs(2);

/// A change of this account's Recovery Kit, as `keystead recovery-kit --change` shows it.
pub struct KitChangeShown {
    /// The new kit's words, for a change started on this machine.
    pub words: Option<String>,
    pub state: Option<KitChangeState>,
    pub me: Whoami,
}

/// Starts changing this account's Recovery Kit, or shows the change started here that waits.
/// The new secret is kept beside the account's before the server hears of it.
pub fn change_kit(home: &Path) -> Result<KitChangeShown> {
    let mut vault = open(home)?;
    let summary = vault.sync()?;
    after_sync(home, &summary)?;
    let mut device = DeviceFile::load(home)?;
    if let Some(state) = vault.kit_change() {
        let words = match device.new_secret()? {
            Some(new) if state.here => Some(new.recovery_words().to_string()),
            _ => bail!(
                "a change of your Recovery Kit started on \u{201c}{}\u{201d} is waiting. If it \
                 wasn't you, cancel it with `keystead recovery-kit --cancel`",
                state.device_name
            ),
        };
        return Ok(KitChangeShown {
            words,
            state: Some(state),
            me: vault.whoami(),
        });
    }
    let new = AccountSecret::generate();
    device.set_new_secret(Some(&new));
    device.save(home)?;
    let started = match vault.start_kit_change(&new) {
        Ok(started) => started,
        Err(error) => {
            device.set_new_secret(None);
            device.save(home)?;
            return Err(error);
        }
    };
    let synced = vault.sync();
    if let Some(why) = started.unanswered {
        // It may have started all the same: the sync says, or a later one.
        let Ok(summary) = &synced else {
            bail!(
                "{why}. The change of your Recovery Kit may have started all the same. Once the \
                 server answers again, run this again: it shows your new kit if it did, or \
                 starts the change"
            );
        };
        if summary.kit_change_ended {
            after_sync(home, summary)?;
            vault.dismiss_kit_change_ended()?;
            bail!("the change of your Recovery Kit didn't start: {why}. Try again");
        }
    }
    after_sync(home, &synced?)?;
    Ok(KitChangeShown {
        words: Some(new.recovery_words().to_string()),
        state: vault.kit_change(),
        me: vault.whoami(),
    })
}

/// A change of this account's kit while it waits, as the last sync said, without asking the
/// server: signing out of the device that started it, or removing it, ends the change.
pub fn waiting_kit_change(home: &Path) -> Result<Option<KitChangeState>> {
    Ok(open(home)?.kit_change())
}

/// What ended a change of this account's kit without it being done, and what that means.
pub fn kit_change_ended_text(ended: &KitChangeEnded) -> String {
    let device = if ended.here {
        "this machine".to_owned()
    } else if ended.device_name.is_empty() {
        "another device".to_owned()
    } else {
        format!("\u{201c}{}\u{201d}", ended.device_name)
    };
    let how = match ended.why {
        KitChangeEnd::NotStarted => {
            return "The change of your Recovery Kit you asked for on this machine didn't start: \
                    the server didn't get it. Your kit works as it did."
                .into();
        }
        KitChangeEnd::Cancelled => format!("started on {device} was cancelled"),
        KitChangeEnd::DeviceGone => format!(
            "ended without being done: {device}, where it was started, was signed out or removed"
        ),
        KitChangeEnd::Lapsed if ended.owner => format!(
            "started on {device} lapsed: it wasn't finished {} in the week after it was due",
            if ended.here { "here" } else { "there" }
        ),
        KitChangeEnd::Lapsed => {
            format!("started on {device} ended: the team's owner didn't approve it in time")
        }
    };
    format!(
        "The change of your Recovery Kit {how}. The new kit from it opens nothing; your kit from \
         before works as it did."
    )
}

/// Stops a change of this account's kit before it's done, from any of its devices.
pub fn cancel_kit_change(home: &Path) -> Result<()> {
    open(home)?.cancel_kit_change()?;
    let mut device = DeviceFile::load(home)?;
    if device.new_secret()?.is_some() {
        device.set_new_secret(None);
        device.save(home)?;
    }
    Ok(())
}

/// After a sync: a change of the kit started here that's done makes the new secret the
/// account's; one that ended drops it.
fn after_sync(home: &Path, summary: &SyncSummary) -> Result<()> {
    if !summary.kit_changed && !summary.kit_change_ended {
        return Ok(());
    }
    let mut device = DeviceFile::load(home)?;
    if summary.kit_changed {
        device.take_new_secret();
    } else {
        device.set_new_secret(None);
    }
    device.save(home)?;
    Ok(())
}

/// The account's recovery kit: its secret as 24 words, plus who and where it's for.
pub fn recovery_kit(home: &Path) -> Result<(String, Whoami)> {
    let device = DeviceFile::load(home)?;
    let whoami = open(home)?.whoami();
    Ok((device.secret()?.recovery_words().to_string(), whoami))
}

/// Signs this machine out: the server forgets it, and its profile and keys are deleted.
/// Returns why the server couldn't be told, if it couldn't.
pub fn sign_out(home: &Path) -> Result<Option<String>> {
    let not_told = open(home)?.sign_out()?;
    DeviceFile::delete(home)?;
    Ok(not_told)
}

pub fn devices(home: &Path) -> Result<Vec<DeviceRow>> {
    open(home)?.devices()
}

pub fn remove_device(home: &Path, device: DeviceId) -> Result<()> {
    open(home)?.remove_device(device)
}

/// Whether the team takes devices without a security chip, after deciding it if asked to,
/// and the names of those who have one (owner only).
pub fn software_devices(home: &Path, allow: Option<bool>) -> Result<(bool, Vec<String>)> {
    let mut vault = open(home)?;
    if let Some(allow) = allow {
        vault.take_software_devices(allow)?;
    }
    let devices = vault.software_devices()?.context(
        "the server is older than Keystead 0.55.0 and doesn't know computers without a \
         security chip (TPM); update it to 0.55.0 or later",
    )?;
    let users = vault.users()?;
    let name = |id: &UserId| {
        users
            .iter()
            .find(|user| user.user_id == *id)
            .map_or_else(|| format!("user {id}"), |user| user.name.clone())
    };
    Ok((devices.allowed, devices.people.iter().map(name).collect()))
}

/// Renames one of the account's devices; returns the name as the server keeps it.
pub fn rename_device(home: &Path, device: DeviceId, name: &str) -> Result<String> {
    open(home)?.rename_device(device, name)
}

/// The person added this device with the Recovery Kit themselves: stop warning about it.
pub fn dismiss_kit_device(home: &Path, device: DeviceId) -> Result<()> {
    open(home)?.dismiss_kit_device(device)
}

pub fn invite(home: &Path, name: &str) -> Result<InviteInfo> {
    open(home)?.invite(name)
}

/// The invites nobody has used yet; `None` if the server is too old to list them.
pub fn pending_invites(home: &Path) -> Result<Option<Vec<PendingInvite>>> {
    open(home)?.pending_invites()
}

pub fn revoke_invite(home: &Path, id: i64) -> Result<()> {
    open(home)?.revoke_invite(id)
}

pub fn whoami(home: &Path) -> Result<Whoami> {
    Ok(open(home)?.whoami())
}

pub fn users(home: &Path) -> Result<Vec<UserRow>> {
    open(home)?.users()
}

pub fn approve(home: &Path, user: UserId, fingerprint: &str) -> Result<String> {
    open(home)?.approve(user, fingerprint)
}

pub fn create_folder(home: &Path, name: &str) -> Result<()> {
    open(home)?.create_folder(name).map(|_| ())
}

/// Creates a folder inside another, shared like it unless private.
pub fn create_folder_inside(
    home: &Path,
    parent: &str,
    name: &str,
    share_like_parent: bool,
) -> Result<NewFolder> {
    open(home)?.create_folder_inside(parent, name, share_like_parent)
}

pub fn rename_folder(home: &Path, folder: &str, name: &str) -> Result<RenamedFolder> {
    open(home)?.rename_folder(folder, name)
}

pub fn move_folder(home: &Path, folder: &str, into: Option<&str>) -> Result<RenamedFolder> {
    open(home)?.move_folder(folder, into)
}

/// What deleting a folder would delete, fetched fresh.
pub fn folder_deletion(home: &Path, folders: &[String]) -> Result<FolderDeletion> {
    open(home)?.folder_deletion(folders)
}

pub fn delete_folder(home: &Path, folder: &str, logins: usize) -> Result<SyncSummary> {
    open(home)?.delete_folder(folder, logins)
}

/// Deletes folders, each with the number of logins agreed for it, the deepest first.
pub fn delete_folders(home: &Path, folders: &[(String, usize)]) -> Result<SyncSummary> {
    open(home)?.delete_folders(folders)
}

pub fn share_folder(home: &Path, folder: &str, user: UserId, role: Role) -> Result<String> {
    open(home)?.share_folder(folder, user, role)
}

/// Everyone in a folder and the groups it's shared with.
pub fn folder_members(home: &Path, folder: &str) -> Result<(Vec<MemberRow>, Vec<GroupShareRow>)> {
    refreshed(home)?.folder_sharing(folder)
}

/// Shares a folder with a group. Returns the group's name.
pub fn share_folder_with_group(
    home: &Path,
    folder: &str,
    group: &str,
    role: Role,
) -> Result<String> {
    open(home)?.share_folder_with_group(folder, group, role)
}

pub fn set_folder_group_role(home: &Path, folder: &str, group: &str, role: Role) -> Result<()> {
    refreshed(home)?.set_folder_group_role(folder, group, role)
}

/// Stops sharing a folder with a group; then the folder gets a new key.
pub fn remove_group_from_folder(home: &Path, folder: &str, group: &str) -> Result<SyncSummary> {
    refreshed(home)?.remove_group_from_folder(folder, group)
}

pub fn groups(home: &Path) -> Result<Vec<GroupRow>> {
    Ok(refreshed(home)?.groups())
}

/// Makes a group (owner only) with the caller and these people in it.
pub fn create_group(home: &Path, name: &str, members: &[UserId]) -> Result<()> {
    open(home)?.create_group(name, members).map(|_| ())
}

/// Adds someone to a group. Returns their name.
pub fn add_to_group(home: &Path, group: &str, user: UserId) -> Result<String> {
    open(home)?.add_to_group(group, user)
}

/// Takes someone out of a group, or the caller; then the group gets a new key.
pub fn remove_from_group(home: &Path, group: &str, user: UserId) -> Result<SyncSummary> {
    refreshed(home)?.remove_from_group(group, user)
}

pub fn delete_group(home: &Path, group: &str) -> Result<SyncSummary> {
    refreshed(home)?.delete_group(group)
}

pub fn leave_group(home: &Path, group: &str) -> Result<SyncSummary> {
    let mut vault = refreshed(home)?;
    let me = vault.whoami().user_id;
    vault.remove_from_group(group, me)
}

pub fn rename_group(home: &Path, group: &str, name: &str) -> Result<()> {
    open(home)?.rename_group(group, name)
}

pub fn set_group_manager(home: &Path, group: &str, user: UserId, manager: bool) -> Result<()> {
    open(home)?.set_group_manager(group, user, manager)
}

pub fn set_folder_role(home: &Path, folder: &str, user: UserId, role: Role) -> Result<()> {
    refreshed(home)?.set_folder_role(folder, user, role)
}

/// Takes someone out of a folder, then gives the folder a new key.
pub fn remove_from_folder(home: &Path, folder: &str, user: UserId) -> Result<()> {
    refreshed(home)?.remove_from_folder(folder, user)
}

pub fn leave_folder(home: &Path, folder: &str) -> Result<()> {
    let mut vault = refreshed(home)?;
    let me = vault.whoami().user_id;
    vault.remove_from_folder(folder, me)
}

/// Removes someone from the team (owner only). Returns their name, and how many of the
/// passwords they could see the caller can change.
pub fn remove_user(home: &Path, user: UserId) -> Result<(String, usize)> {
    let mut vault = open(home)?;
    let name = vault.remove_user(user)?;
    let to_change = vault.to_change()?;
    Ok((
        name,
        to_change.iter().filter(|row| row.user_id == user).count(),
    ))
}

/// Passwords to change, most recent first.
pub fn to_change(home: &Path) -> Result<Vec<ToChangeRow>> {
    refreshed(home)?.to_change()
}

/// The logins you can change whose password is weak, reused or over a year old, after a
/// sync. Worked out here; nothing about the passwords is kept.
pub fn health(home: &Path) -> Result<PasswordHealth> {
    refreshed(home)?.password_health(now())
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64)
}

/// `color` as a tile's colour: one of the names there are, or empty for the automatic one.
pub fn tile_color(color: &str) -> Result<String> {
    let color = color.trim().to_lowercase();
    if color.is_empty() || keystead_core::items::TILE_COLORS.contains(&color.as_str()) {
        Ok(color)
    } else {
        bail!(
            "there's no colour called {color:?}; choose one of {}",
            keystead_core::items::TILE_COLORS.join(", ")
        )
    }
}

/// `icon` as what a tile shows: a symbol's name (symbol:database, or database), an emoji
/// (emoji:🛰️, or just the emoji), or empty for the login's letter.
pub fn tile_icon(icon: &str) -> Result<String> {
    let icon = icon.trim();
    if icon.is_empty() {
        return Ok(String::new());
    }
    let symbols = keystead_core::items::TILE_SYMBOLS;
    let name = icon.strip_prefix("symbol:").unwrap_or(icon).to_lowercase();
    if symbols.contains(&name.as_str()) {
        return Ok(format!("symbol:{name}"));
    }
    let emoji = icon.strip_prefix("emoji:").unwrap_or(icon);
    // An emoji is no ASCII; anything else is a symbol name that isn't one.
    if !emoji.is_ascii() && emoji.chars().count() <= 8 {
        return Ok(format!("emoji:{emoji}"));
    }
    bail!(
        "there's no symbol called {name:?}; choose one of {}, or give an emoji",
        symbols.join(", ")
    )
}

/// Ignores what Password Health finds wrong with a login's password now, on each of your
/// devices, whatever its password is from then on. Returns what it ignored, none if there
/// was nothing, and where that was saved.
pub fn ignore_health(
    home: &Path,
    login: &str,
    folder: Option<&str>,
) -> Result<(Vec<HealthProblem>, SettingsSaved)> {
    let mut vault = open(home)?;
    vault.sync()?;
    let item_id = vault.find_item(login, folder)?;
    let problems = vault
        .password_health(now())?
        .rows
        .iter()
        .find(|row| row.item_id == item_id)
        .map(|row| row.unignored())
        .unwrap_or_default();
    if problems.is_empty() {
        return Ok((problems, SettingsSaved::Everywhere));
    }
    let saved = vault.ignore_health(item_id, &problems)?;
    Ok((problems, saved))
}

/// Shows what Password Health finds wrong with a login's password again. Returns what was
/// ignored, none if nothing was, and where the change was saved.
pub fn stop_ignoring_health(
    home: &Path,
    login: &str,
    folder: Option<&str>,
) -> Result<(Vec<HealthProblem>, SettingsSaved)> {
    let mut vault = open(home)?;
    vault.sync()?;
    let item_id = vault.find_item(login, folder)?;
    let ignored: Vec<HealthProblem> = vault.health_ignored(item_id).into_iter().collect();
    if ignored.is_empty() {
        return Ok((ignored, SettingsSaved::Everywhere));
    }
    let saved = vault.stop_ignoring_health(item_id)?;
    Ok((ignored, saved))
}

/// Takes logins off the list of passwords to change: one login (for everyone, or one
/// person), or everything one person could see. Returns how many entries went.
pub fn dismiss(
    home: &Path,
    login: Option<&str>,
    folder: Option<&str>,
    user: Option<UserId>,
) -> Result<usize> {
    let mut vault = open(home)?;
    vault.sync()?;
    let item = login
        .map(|name| vault.find_item(name, folder))
        .transpose()?;
    let entries: Vec<_> = vault
        .to_change()?
        .into_iter()
        .filter(|row| item.is_none_or(|id| id == row.item_id))
        .filter(|row| user.is_none_or(|user| user == row.user_id))
        .map(|row| (row.item_id, row.user_id))
        .collect();
    for &(item_id, user) in &entries {
        vault.dismiss(item_id, user)?;
    }
    Ok(entries.len())
}

pub fn folders(home: &Path) -> Result<Vec<String>> {
    refreshed(home)?.folders()
}

/// Your folders, fetched fresh, each with whether it's archived as a whole.
pub fn folders_archived(home: &Path) -> Result<Vec<(String, bool)>> {
    let vault = refreshed(home)?;
    let archived = vault.archived_folders()?;
    Ok(vault
        .folders()?
        .into_iter()
        .map(|name| {
            let is = archived.contains(&name);
            (name, is)
        })
        .collect())
}

/// Archives a folder as a whole, with its logins and the folders inside it, for everyone
/// who has it.
pub fn archive_folder(home: &Path, folder: &str, reason: &str) -> Result<ArchivedMany> {
    open(home)?.archive_folder(folder, reason)
}

/// Brings an archived folder back into use: the logins archived with it.
pub fn unarchive_folder(home: &Path, folder: &str) -> Result<ArchivedMany> {
    open(home)?.unarchive_folder(folder)
}

/// Adds a login to a folder, or with no folder as the caller's own.
pub fn add(home: &Path, folder: Option<&str>, overview: Overview, details: Details) -> Result<()> {
    open(home)?.add(folder, overview, details).map(|_| ())
}

/// How `--sign-in` names a way to sign in, as a login keeps it: `email` for an emailed code,
/// an account Keystead names by its own name (Google is `google`), or any other account by
/// the name given; empty for a password.
pub fn sign_in_with(text: &str) -> String {
    let text = text.trim();
    if text.is_empty() || text.eq_ignore_ascii_case(SignIn::EMAIL) {
        return text.to_lowercase();
    }
    SIGN_IN_ACCOUNTS
        .iter()
        .find(|account| account.eq_ignore_ascii_case(text))
        .map_or_else(
            || format!("{}{text}", SignIn::OTHER),
            |account| (*account).to_owned(),
        )
}

/// A login of yours by name, in any folder, for linking another login to it.
pub fn find_login(home: &Path, name: &str) -> Result<ItemId> {
    refreshed(home)?.find_item(name, None)
}

/// A login and its label as `--related` gives them: "VoIP line=Phone number", or a name
/// alone for no label.
pub fn related_spec(spec: &str) -> (String, String) {
    match spec.rsplit_once('=') {
        Some((login, label)) => (login.trim().to_owned(), label.trim().to_owned()),
        None => (spec.trim().to_owned(), String::new()),
    }
}

/// Related logins as `--related` gives them, found by name.
pub fn related_logins(home: &Path, specs: &[String]) -> Result<Vec<Related>> {
    if specs.is_empty() {
        return Ok(Vec::new());
    }
    let vault = refreshed(home)?;
    specs
        .iter()
        .map(|spec| {
            let (name, label) = related_spec(spec);
            Ok(Related {
                login: vault.find_item(&name, None)?,
                label,
                unknown: Default::default(),
            })
        })
        .collect()
}

/// A login's related logins, a line each: "VoIP line (Phone number)", or "a login you can't
/// open" for one shared without it.
pub fn related_lines(home: &Path, overview: &Overview) -> Result<Vec<String>> {
    if overview.related.is_empty() {
        return Ok(Vec::new());
    }
    let rows = refreshed(home)?.list()?;
    Ok(overview
        .related
        .iter()
        .map(|related| {
            let name = rows
                .iter()
                .find(|row| row.id == related.login)
                .map_or("a login you can't open", |row| row.name.as_str());
            match related.label.is_empty() {
                true => name.to_owned(),
                false => format!("{name} ({})", related.label),
            }
        })
        .collect())
}

/// The logins of yours that link to one as related, by name, each with its label, and
/// "archived" after the label for one that is.
pub fn linked_from(home: &Path, name: &str, folder: Option<&str>) -> Result<Vec<(String, String)>> {
    let vault = refreshed(home)?;
    let item_id = vault.find_item(name, folder)?;
    Ok(vault
        .linked_from(item_id)?
        .into_iter()
        .map(|(row, label)| {
            let label = match (row.archived_at.is_some(), label.is_empty()) {
                (false, _) => label,
                (true, true) => "archived".to_owned(),
                (true, false) => format!("{label}, archived"),
            };
            (row.name, label)
        })
        .collect())
}

/// How a login signs in, said in a line: "signs in with Google as ops@example.com, through
/// Ops Google account", "signs in with a code or link sent to ops@example.com", or None for
/// a password.
pub fn signs_in(home: &Path, overview: &Overview) -> Result<Option<String>> {
    let Some(sign_in) = &overview.sign_in else {
        return Ok(None);
    };
    let mut line = if sign_in.by_email() {
        "signs in with a code or link sent to".to_owned()
    } else {
        format!("signs in with {}", sign_in.name())
    };
    if !overview.username.is_empty() {
        line += if sign_in.by_email() { " " } else { " as " };
        line += &overview.username;
    }
    if let Some(login) = sign_in.login {
        let vault = refreshed(home)?;
        match vault.list()?.into_iter().find(|row| row.id == login) {
            Some(row) => line += &format!(", through {}", row.name),
            None => line += ", through a login you can't open",
        }
    }
    Ok(Some(line))
}

/// Shares one login with an approved user. Returns their name.
pub fn share(
    home: &Path,
    name: &str,
    folder: Option<&str>,
    user: UserId,
    role: Role,
) -> Result<String> {
    let mut vault = open(home)?;
    vault.sync()?;
    let item_id = vault.find_item(name, folder)?;
    vault.share_item(item_id, user, role)
}

/// Shares several logins at once with an approved user or a group. Returns their name
/// and what was done.
pub fn share_many(
    home: &Path,
    names: &[String],
    folder: Option<&str>,
    with: ShareWith<'_>,
    role: Role,
) -> Result<(String, SharedMany)> {
    let mut vault = open(home)?;
    vault.sync()?;
    let ids = names
        .iter()
        .map(|name| vault.find_item(name, folder))
        .collect::<Result<Vec<_>>>()?;
    let who = match with {
        ShareWith::User(user) => vault.profile().user_name(user),
        ShareWith::Group(group) => group.to_owned(),
    };
    let summary = vault.share_many_reporting(&ids, with, role, &mut |_, _| {})?;
    Ok((who, summary))
}

/// Takes away someone's copy of a login. Returns their name.
pub fn unshare(home: &Path, name: &str, folder: Option<&str>, user: UserId) -> Result<String> {
    let mut vault = open(home)?;
    vault.sync()?;
    let item_id = vault.find_item(name, folder)?;
    vault.unshare_item(item_id, user)
}

/// Shares one login with a group. Returns the group's name.
pub fn share_with_group(
    home: &Path,
    name: &str,
    folder: Option<&str>,
    group: &str,
    role: Role,
) -> Result<String> {
    let mut vault = open(home)?;
    vault.sync()?;
    let item_id = vault.find_item(name, folder)?;
    vault.share_item_with_group(item_id, group, role)
}

/// Takes a group's copy of a login away. Returns the group's name.
pub fn unshare_group(home: &Path, name: &str, folder: Option<&str>, group: &str) -> Result<String> {
    let mut vault = open(home)?;
    vault.sync()?;
    let item_id = vault.find_item(name, folder)?;
    vault.unshare_item_group(item_id, group)
}

pub fn list(home: &Path) -> Result<Vec<ItemRow>> {
    let vault = refreshed(home)?;
    let too_new = vault.too_new();
    if too_new > 0 {
        eprintln!(
            "warning: {too_new} login(s) are from a newer Keystead and don't show; update to see \
             them"
        );
    }
    vault.list()
}

pub fn show(home: &Path, name: &str, folder: Option<&str>) -> Result<(Overview, Details)> {
    let vault = refreshed(home)?;
    vault.open_item(vault.find_item(name, folder)?)
}

pub fn edit(home: &Path, name: &str, folder: Option<&str>, password: &str) -> Result<EditOutcome> {
    let mut vault = open(home)?;
    vault.sync()?;
    let item_id = vault.find_item(name, folder)?;
    vault.edit(item_id, password)
}

/// Archives a login whose account is no longer in use, for everyone who has it, with why
/// in a few words (empty for none).
pub fn archive(home: &Path, name: &str, folder: Option<&str>, reason: &str) -> Result<EditOutcome> {
    let mut vault = open(home)?;
    vault.sync()?;
    let item_id = vault.find_item(name, folder)?;
    vault.archive(item_id, reason)
}

/// Brings an archived login back into use, for everyone who has it.
pub fn unarchive(home: &Path, name: &str, folder: Option<&str>) -> Result<EditOutcome> {
    let mut vault = open(home)?;
    vault.sync()?;
    let item_id = vault.find_item(name, folder)?;
    vault.unarchive(item_id)
}

/// What to change in a login; `None` keeps the field as it is.
#[derive(Default)]
pub struct Changes {
    pub name: Option<String>,
    pub username: Option<String>,
    pub url: Option<String>,
    /// Empty to remove it.
    pub description: Option<String>,
    /// What the login calls its password, such as "Passcode"; empty or "Password" for
    /// "Password".
    pub password_label: Option<String>,
    /// Its tile's colour, by name; empty for the automatic one.
    pub tile_color: Option<String>,
    /// What its tile shows, `symbol:` or `emoji:` and what; empty for its letter. It
    /// replaces a website's icon.
    pub tile_icon: Option<String>,
    /// Fetch the site's icon (or take one another login keeps for it) and keep it.
    pub website_icon: bool,
    /// How it signs in, as [`sign_in_with`] gives it; empty for its password.
    pub sign_in: Option<String>,
    /// The login, by name, that holds the mailbox or account it signs in with; empty for
    /// none.
    pub sign_in_login: Option<String>,
    pub notes: Option<String>,
    pub password: Option<String>,
    /// A one-time code setup; empty to remove it.
    pub otp: Option<String>,
    /// Custom fields to set: one with the same name, in any case, gets the new value, else
    /// it's added.
    pub set_fields: Vec<CustomField>,
    /// Custom fields to remove, by name, in any case.
    pub remove_fields: Vec<String>,
    /// Logins to relate, by name, each with its label: one already related gets the new
    /// label, else it's added.
    pub set_related: Vec<(String, String)>,
    /// Logins to no longer relate, by name.
    pub unrelate: Vec<String>,
}

/// Changes some of a login's fields and keeps the rest.
pub fn update(
    home: &Path,
    name: &str,
    folder: Option<&str>,
    changes: Changes,
) -> Result<EditOutcome> {
    let mut vault = open(home)?;
    vault.sync()?;
    let item_id = vault.find_item(name, folder)?;
    let (mut overview, mut details) = vault.open_item(item_id)?;
    if let Some(name) = changes.name {
        overview.name = name;
    }
    if let Some(username) = changes.username {
        overview.username = username;
    }
    if let Some(url) = changes.url {
        overview.url = url;
    }
    if let Some(description) = changes.description {
        overview.description = description;
    }
    if let Some(label) = changes.password_label {
        overview.password_label = label;
    }
    if let Some(color) = changes.tile_color {
        overview.tile_color = color;
    }
    if let Some(icon) = changes.tile_icon {
        overview.tile_icon = icon;
        overview.tile_image = Default::default();
    }
    if changes.website_icon {
        let icon = match vault.saved_website_icon(&overview.url) {
            Some(saved) => saved,
            None => keystead_client::icons::fetch_website_icon(&overview.url)?,
        };
        overview.tile_image = icon.into();
    }
    if let Some(with) = changes.sign_in {
        // The same way kept as it is, with anything a newer app added to it.
        if overview.sign_in.as_ref().map(|sign_in| &sign_in.with) != Some(&with) {
            let login = overview.sign_in.as_ref().and_then(|sign_in| sign_in.login);
            overview.sign_in = (!with.is_empty()).then(|| SignIn {
                with,
                login,
                ..SignIn::default()
            });
        }
    }
    if let Some(login) = changes.sign_in_login {
        let login = if login.is_empty() {
            None
        } else {
            Some(vault.find_item(&login, None)?)
        };
        match &mut overview.sign_in {
            Some(sign_in) => sign_in.login = login,
            None if login.is_none() => {}
            None => bail!("it signs in with its password; say how with --sign-in"),
        }
    }
    if let Some(notes) = changes.notes {
        details.notes = notes;
    }
    if let Some(password) = changes.password {
        details.password = password;
    }
    if let Some(otp) = changes.otp {
        details.otp = otp;
    }
    for name in &changes.remove_fields {
        match shown_field_at(&overview, name) {
            Some(at) => {
                overview.shown_fields.remove(at);
            }
            None => {
                let at = field_at(&details, name)?;
                details.fields.remove(at);
            }
        }
    }
    for name in &changes.unrelate {
        let login = vault.find_item(name, None)?;
        let before = overview.related.len();
        overview.related.retain(|related| related.login != login);
        if overview.related.len() == before {
            bail!("{name} isn't related to this login");
        }
    }
    for (name, label) in changes.set_related {
        let login = vault.find_item(&name, None)?;
        match overview
            .related
            .iter_mut()
            .find(|related| related.login == login)
        {
            Some(related) => related.label = label,
            None => overview.related.push(Related {
                login,
                label,
                unknown: Default::default(),
            }),
        }
    }
    // One shown rather than hidden stays shown; a new one is hidden.
    for field in changes.set_fields {
        if let Some(at) = shown_field_at(&overview, &field.name) {
            overview.shown_fields[at].value.clone_from(&field.value);
            continue;
        }
        match field_at(&details, &field.name) {
            Ok(at) => details.fields[at].value.clone_from(&field.value),
            Err(_) => details.fields.push(field),
        }
    }
    vault.update(item_id, &overview, &details)
}

/// The value of a login's custom field, hidden or shown, by name, in any case.
pub fn custom_field<'a>(
    overview: &'a Overview,
    details: &'a Details,
    name: &str,
) -> Result<&'a str> {
    if let Some(at) = shown_field_at(overview, name) {
        return Ok(&overview.shown_fields[at].value);
    }
    Ok(&details.fields[field_at(details, name)?].value)
}

/// Where a login's custom field shown rather than hidden is, by name, in any case.
fn shown_field_at(overview: &Overview, name: &str) -> Option<usize> {
    let name = name.trim().to_lowercase();
    overview
        .shown_fields
        .iter()
        .position(|field| field.name.trim().to_lowercase() == name)
}

/// Where a login's custom field is, by name, in any case. The error doesn't repeat the
/// name, as for names that come decrypted.
fn field_at(details: &Details, name: &str) -> Result<usize> {
    let name = name.trim().to_lowercase();
    details
        .fields
        .iter()
        .position(|field| field.name.trim().to_lowercase() == name)
        .ok_or_else(|| anyhow!("it has no custom field by that name; `show --fields` lists them"))
}

/// Every login you can open, after a sync, in a KeePass file encrypted with `passphrase`,
/// saved as `file`: a new file only you can read.
pub fn export(home: &Path, file: &Path, passphrase: &str) -> Result<KdbxExport> {
    let export = refreshed(home)?.export_kdbx(passphrase)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut out = match options.open(file) {
        Ok(out) => out,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            bail!("{} already exists; choose another name", file.display())
        }
        Err(error) => bail!("couldn't create {}: {error}", file.display()),
    };
    if let Err(error) =
        std::io::Write::write_all(&mut out, &export.file).and_then(|()| out.sync_all())
    {
        // Encrypted, but half a file is no use to anyone; it goes.
        drop(out);
        let _ = std::fs::remove_file(file);
        bail!("couldn't write {}: {error}", file.display());
    }
    Ok(export)
}

/// Reads the logins in an export file (.kdbx) with its passphrase. Nothing is saved.
pub fn read_export(file: &Path, passphrase: &str) -> Result<Vec<ImportedLogin>> {
    let bytes = std::fs::read(file)
        .map_err(|error| anyhow::anyhow!("couldn't read {}: {error}", file.display()))?;
    read_kdbx(&bytes, passphrase)
}

/// What importing would do.
pub fn plan_import(
    home: &Path,
    logins: &[ImportedLogin],
    unfiled: Option<&str>,
) -> Result<ImportPlan> {
    open(home)?.plan_import(logins, unfiled)
}

/// Imports the logins, creating the folders they need.
pub fn import(
    home: &Path,
    logins: &[ImportedLogin],
    unfiled: Option<&str>,
) -> Result<ImportSummary> {
    open(home)?.import(logins, unfiled)
}

/// Logins deleted in the last 30 days that this account can bring back, newest first.
pub fn deleted(home: &Path) -> Result<Vec<DeletedRow>> {
    open(home)?.deleted()?.ok_or_else(|| {
        anyhow::anyhow!(
            "the server is older than Keystead 0.9.0 and keeps nothing of deleted logins"
        )
    })
}

/// Brings back a recently deleted login.
pub fn undelete(home: &Path, name: &str, folder: Option<&str>) -> Result<EditOutcome> {
    let mut vault = open(home)?;
    let item_id = find_deleted(&mut vault, name, folder)?;
    vault.undelete(item_id)
}

/// Deletes a deleted login for good.
pub fn purge(home: &Path, name: &str, folder: Option<&str>) -> Result<()> {
    let mut vault = open(home)?;
    let item_id = find_deleted(&mut vault, name, folder)?;
    vault.purge(item_id)
}

fn find_deleted(vault: &mut Vault, name: &str, folder: Option<&str>) -> Result<ItemId> {
    let rows = vault.deleted()?.unwrap_or_default();
    let matches: Vec<_> = rows
        .iter()
        .filter(|row| {
            row.name == name && folder.is_none_or(|folder| row.folder.as_deref() == Some(folder))
        })
        .collect();
    match matches.as_slice() {
        [row] => Ok(row.item_id),
        [] => bail!("no login named {name:?} was deleted in the last 30 days"),
        _ => bail!("several deleted logins are named {name:?}; add --folder"),
    }
}

/// A login's history, newest first.
pub fn history(home: &Path, name: &str, folder: Option<&str>) -> Result<Vec<HistoryRow>> {
    let mut vault = open(home)?;
    vault.sync()?;
    let item_id = vault.find_item(name, folder)?;
    vault.history(item_id)
}

/// One earlier version of a login, decrypted.
pub fn history_version(
    home: &Path,
    name: &str,
    folder: Option<&str>,
    version: u64,
) -> Result<(Overview, Details)> {
    let mut vault = open(home)?;
    vault.sync()?;
    let item_id = vault.find_item(name, folder)?;
    vault.history(item_id)?;
    vault.history_version(item_id, version)
}

/// Brings back an earlier version of a login.
pub fn restore(home: &Path, name: &str, folder: Option<&str>, version: u64) -> Result<EditOutcome> {
    let mut vault = open(home)?;
    vault.sync()?;
    let item_id = vault.find_item(name, folder)?;
    vault.history(item_id)?;
    vault.restore(item_id, version)
}

/// A login's current one-time code.
pub fn one_time_code(home: &Path, name: &str, folder: Option<&str>) -> Result<OneTimeCode> {
    let vault = refreshed(home)?;
    vault
        .one_time_code(vault.find_item(name, folder)?)?
        .ok_or_else(|| anyhow::anyhow!("{name} has no one-time codes; add them with edit --otp"))
}

/// Moves a login to another folder, or out of folders as the caller's own.
pub fn move_item(
    home: &Path,
    name: &str,
    folder: Option<&str>,
    to: Option<&str>,
) -> Result<EditOutcome> {
    let mut vault = open(home)?;
    vault.sync()?;
    let item_id = vault.find_item(name, folder)?;
    vault.move_item(item_id, to)
}

/// Deletes a login for everyone who can open it.
pub fn remove(home: &Path, name: &str, folder: Option<&str>) -> Result<EditOutcome> {
    let mut vault = open(home)?;
    vault.sync()?;
    let item_id = vault.find_item(name, folder)?;
    vault.delete(item_id)
}

/// Deletes several logins at once, by name; one that isn't found stops it before anything
/// is deleted.
pub fn remove_many(home: &Path, names: &[String], folder: Option<&str>) -> Result<DeletedMany> {
    let mut vault = open(home)?;
    vault.sync()?;
    let ids = names
        .iter()
        .map(|name| vault.find_item(name, folder))
        .collect::<Result<Vec<_>>>()?;
    vault.delete_many(&ids)
}

/// What a sync brought, with what it says about changes of Recovery Kits.
pub struct SyncReport {
    pub summary: SyncSummary,
    /// A change of this account's kit while it waits.
    pub kit_change: Option<KitChangeState>,
    /// One ended without being done, on whichever device: told once.
    pub kit_change_ended: Option<KitChangeEnded>,
    /// The team's owner changed their kit: their new fingerprint, told once.
    pub owner_changed: Option<String>,
}

pub fn sync(home: &Path) -> Result<SyncReport> {
    let mut vault = open(home)?;
    let summary = vault.sync()?;
    after_sync(home, &summary)?;
    let owner_changed = vault
        .owner_change_notice()
        .map(|notice| notice.fingerprint.clone());
    if owner_changed.is_some() {
        vault.dismiss_owner_change_notice()?;
    }
    let kit_change_ended = vault.kit_change_ended().cloned();
    if kit_change_ended.is_some() {
        vault.dismiss_kit_change_ended()?;
    }
    Ok(SyncReport {
        summary,
        kit_change: vault.kit_change(),
        kit_change_ended,
        owner_changed,
    })
}

pub fn warn_rejected(summary: &SyncSummary) {
    for name in &summary.approved {
        eprintln!("Approved {name}, who joined with your invite.");
    }
    if summary.older > 0 || summary.server_went_back {
        eprintln!("warning: {}", older_note(summary));
    }
    if summary.rejected > 0 {
        eprintln!(
            "warning: ignored {} change(s) by someone who isn't approved, who was removed \
             from the team, or who can only view the folder",
            summary.rejected
        );
    }
    for problem in &summary.rekey_problems {
        eprintln!("warning: couldn't give a folder or group its new key ({problem}); will retry");
    }
    // The kit's words alone add a device, so whoever has them may have.
    for device in &summary.kit_devices {
        let name = if device.name.is_empty() {
            "an unnamed device".to_owned()
        } else {
            format!("\u{201c}{}\u{201d}", device.name)
        };
        eprintln!(
            "warning: {name} was added to your account with your Recovery Kit{}. Not you? \
             Remove it with `keystead devices remove {id}`, as whoever added it has your kit's \
             words. If it was you: `keystead devices was-me {id}`.",
            device
                .added_at
                .map(|at| format!(" on {}", date(at)))
                .unwrap_or_default(),
            id = device.id,
        );
    }
}

/// What to say when the server sent older copies than this device had seen, or its
/// change numbers went back.
pub fn older_note(summary: &SyncSummary) -> String {
    let what = if summary.older > 0 {
        format!(
            "the server sent older copies of {} login(s), folder(s) or group(s) than this \
             device has already seen, and it kept its own",
            summary.older
        )
    } else {
        "the server's changes went back to an earlier point".to_owned()
    };
    format!(
        "{what}. If the server was restored from a backup, save your recent changes again; \
         if not, don't trust it"
    )
}

fn open(home: &Path) -> Result<Vault> {
    let mut device = DeviceFile::load(home)?;
    let mut vault = Vault::open(
        &profile_path(home),
        &device.secret()?,
        Arc::new(device.key()?),
    )?;
    // A change of the kit started here: done already (the directory lists the new keys
    // for this account), so the new secret is the account's; or still waiting.
    if let Some(new) = device.new_secret()? {
        let fingerprint = AccountKeys::derive(&new).public().fingerprint();
        let me = vault.whoami().user_id;
        let done = vault
            .known_users()
            .iter()
            .any(|user| user.user_id == me && user.approved && user.fingerprint == fingerprint);
        if done {
            device.take_new_secret();
            device.save(home)?;
            vault = Vault::open(&profile_path(home), &new, Arc::new(device.key()?))?;
            eprintln!("Your Recovery Kit changed: `keystead recovery-kit` shows the new one.");
        } else {
            vault.resume_kit_change(&new);
        }
    }
    let me = vault.whoami();
    if !me.private_connection {
        eprintln!(
            "warning: {} is an http:// address, so anyone on the network can read and change \
             what Keystead sends to it. Give the server an https:// address.",
            me.server
        );
    }
    Ok(vault)
}

/// Opens and syncs. If the server can't be reached, carries on with the local copy
/// after a warning.
fn refreshed(home: &Path) -> Result<Vault> {
    let mut vault = open(home)?;
    match vault.sync() {
        Ok(summary) => warn_rejected(&summary),
        Err(error) => eprintln!("warning: couldn't sync ({error:#}); showing the local copy"),
    }
    Ok(vault)
}

fn new_account<'a>(
    server: &'a str,
    secret: &'a AccountSecret,
    key: &Arc<SoftwareDeviceKey>,
) -> NewAccount<'a> {
    NewAccount {
        server,
        secret,
        device_id: DeviceId::random(),
        device_name: "Command line",
        signer: key.clone(),
    }
}

fn refuse_existing(home: &Path) -> Result<()> {
    if profile_path(home).exists() || DeviceFile::exists(home) {
        bail!(
            "{} already has a profile; set KEYSTEAD_HOME to use another folder",
            home.display()
        );
    }
    Ok(())
}

/// A day as `2026-12-11`, in UTC, from seconds since 1970.
pub fn date(seconds: i64) -> String {
    // Howard Hinnant's days-to-civil algorithm.
    let days = seconds.div_euclid(86_400) + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}
