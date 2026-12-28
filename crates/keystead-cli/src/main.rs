//! `keystead`: the team password manager from the terminal, with pass-style commands.
//!
//! The profile lives in `~/.config/keystead`, or in `KEYSTEAD_HOME` if set (handy for
//! trying two accounts side by side).

use std::io::{BufRead, IsTerminal};
use std::process::ExitCode;

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};
use keystead_cli::commands::{self, EditOutcome, ShareWith};
use keystead_cli::default_home;
use keystead_core::api::AddedWith;
use keystead_core::ids::{DeviceId, UserId};
use keystead_core::items::{CustomField, Details, Overview, SignIn};
use zeroize::Zeroizing;

/// Team password manager, from the terminal.
#[derive(Parser)]
#[command(name = "keystead", version, arg_required_else_help = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Claim a new server with its setup code and become your team's owner. Leave the code
    /// out to be asked for it
    Setup {
        server: String,
        setup_code: Option<String>,
        #[arg(long)]
        name: String,
    },
    /// Invite someone to the server (owner only): the line works once, for seven days
    Invite { name: String },
    /// List the invites nobody has used yet, or revoke one (owner only)
    Invites {
        #[command(subcommand)]
        action: Option<InvitesCommand>,
    },
    /// Join a server with an invite
    Join {
        server: String,
        /// Tokens are base64url, so one can start with a dash
        #[arg(allow_hyphen_values = true)]
        token: String,
        /// The owner's fingerprint, from the invite
        #[arg(long)]
        owner: String,
        /// The invite's key, from the invite: with it, the owner's app approves you on its own.
        /// It's base64url, so it can start with a dash
        #[arg(long, allow_hyphen_values = true)]
        key: Option<String>,
    },
    /// Show your account and fingerprint
    Whoami,
    /// Show your recovery kit: 24 words that bring your account back on a new device.
    /// --change gives the account new words, for a kit someone may have seen
    RecoveryKit {
        /// Change your Recovery Kit: new words and new keys. A member's change waits for the
        /// owner to approve the new fingerprint; the owner's takes effect after 72 hours.
        /// From the start, the old kit adds no device
        #[arg(long, conflicts_with = "cancel")]
        change: bool,
        /// Cancel a change of your Recovery Kit that's waiting, from any of your devices
        #[arg(long)]
        cancel: bool,
    },
    /// Add this machine to your account from a device that already has it: run
    /// `keystead devices add` there (or Add a Device in the app) and use the line it shows
    AddDevice {
        server: String,
        /// Tokens are base64url, so one can start with a dash
        #[arg(allow_hyphen_values = true)]
        token: String,
        /// The owner's fingerprint, from the line
        #[arg(long)]
        owner: String,
        /// How this machine shows in your list of devices
        #[arg(long, default_value = "Command line")]
        name: String,
    },
    /// Recover your account on this machine with the owner's help, when you've lost every
    /// device and your recovery kit: use the line the owner sends you
    RecoverWithHelp {
        server: String,
        /// Tokens are base64url, so one can start with a dash
        #[arg(allow_hyphen_values = true)]
        token: String,
        /// The owner's fingerprint, from the line
        #[arg(long)]
        owner: String,
        /// How this machine shows in your list of devices
        #[arg(long, default_value = "Command line")]
        name: String,
    },
    /// Help someone recover who lost every device and their recovery kit (owner only)
    #[command(subcommand)]
    Recovery(RecoveryCommand),
    /// Whether the owner can recover your own logins and folders if you lose everything (escrow)
    Escrow {
        #[arg(value_enum)]
        set: Option<OnOff>,
    },
    /// Recover your account on this machine with the words from your recovery kit
    Recover {
        server: String,
        /// The owner's fingerprint, from the recovery kit; the owner can leave it out
        #[arg(long)]
        owner: Option<String>,
    },
    /// Sign out: this machine forgets your account; you'll need your recovery kit to use it
    /// here again
    SignOut {
        /// Don't ask for confirmation
        #[arg(long)]
        yes: bool,
    },
    /// List your devices, rename them, or remove a lost one
    Devices {
        #[command(subcommand)]
        action: Option<DevicesCommand>,
    },
    /// List users and whether the owner approved them
    Users,
    /// Approve a user after comparing fingerprints with them (owner only)
    Approve {
        user_id: i64,
        /// The fingerprint the user read out to you
        #[arg(long)]
        fingerprint: String,
    },
    /// Create, share and list folders
    #[command(subcommand)]
    Folder(FolderCommand),
    /// Groups of people that folders and logins can be shared with as one
    #[command(subcommand)]
    Group(GroupCommand),
    /// Add a login: to a folder, or without one as your own until you share it
    Add {
        name: String,
        #[arg(long)]
        folder: Option<String>,
        #[arg(long)]
        username: Option<String>,
        #[arg(long)]
        url: Option<String>,
        /// What it's for: shown and searched like the name. Keep secrets in custom fields
        #[arg(long)]
        description: Option<String>,
        /// What it calls its password, such as Passcode, Passphrase or PIN (needs a 0.25.0
        /// server)
        #[arg(long, value_name = "NAME")]
        password_name: Option<String>,
        /// Its tile's colour: blue, indigo, purple, pink, red, orange, yellow, green, mint,
        /// teal, brown or gray (needs a 0.26.0 server)
        #[arg(long)]
        color: Option<String>,
        /// What its tile shows: a symbol, such as database or wifi, or an emoji (needs a
        /// 0.26.0 server)
        #[arg(long)]
        icon: Option<String>,
        /// Generate a random password instead of asking for one
        #[arg(long, conflicts_with = "sign_in")]
        generate: bool,
        /// How it signs in, with no password: email, for a code or link sent to its
        /// username, or the account it signs in with: google, apple, microsoft, github or
        /// any other's name (needs a 0.27.0 server)
        #[arg(long, value_name = "HOW")]
        sign_in: Option<String>,
        /// The login, by name, that holds the mailbox or account it signs in with
        #[arg(long, value_name = "LOGIN", requires = "sign_in")]
        sign_in_login: Option<String>,
        /// Its one-time codes: the otpauth:// link from the site's QR code, or the setup key
        /// the site shows for typing in. Give - to be asked for it, which keeps it out of
        /// `ps` and your shell's history
        #[arg(long, value_name = "LINK_OR_KEY", allow_hyphen_values = true)]
        otp: Option<String>,
        /// A custom field, such as a PIN: its value is asked for, hidden like the password.
        /// Give it again for more
        #[arg(long = "field", value_name = "NAME")]
        fields: Vec<String>,
        /// Another login it goes with, by name, and what it is to this one after an =,
        /// such as "VoIP line=Phone number" (needs a 0.27.0 server). Give it again for more
        #[arg(long = "related", value_name = "LOGIN[=LABEL]")]
        related: Vec<String>,
    },
    /// Share one login with an approved user or a group, without the rest of its folder;
    /// --also shares more at once
    Share {
        name: String,
        #[arg(required_unless_present = "group")]
        user_id: Option<i64>,
        /// Share with this group instead of one person
        #[arg(long, conflicts_with = "user_id")]
        group: Option<String>,
        #[arg(long)]
        folder: Option<String>,
        #[arg(long, value_enum, default_value_t = RoleArg::Edit)]
        role: RoleArg,
        /// Another login to share at once; ones you don't manage, or that they already
        /// have, are left as they are. Give it again for more
        #[arg(long = "also", value_name = "NAME")]
        also: Vec<String>,
    },
    /// Take away someone's or a group's copy of a login (managers)
    Unshare {
        name: String,
        #[arg(required_unless_present = "group")]
        user_id: Option<i64>,
        #[arg(long, conflicts_with = "user_id")]
        group: Option<String>,
        #[arg(long)]
        folder: Option<String>,
    },
    /// Remove someone from the team: their devices stop working and they lose every
    /// folder and login (owner only)
    RemoveUser {
        user_id: i64,
        /// Don't ask for confirmation
        #[arg(long)]
        yes: bool,
    },
    /// List logins in use; archived ones with --archived
    Ls {
        /// List the archived logins instead, with when and why
        #[arg(long)]
        archived: bool,
    },
    /// Archive a login whose account is no longer in use, closed or blocked: it's kept as
    /// it is for everyone who has it, out of ls and the apps' lists (needs a 0.27.0 server)
    Archive {
        name: String,
        #[arg(long)]
        folder: Option<String>,
        /// Why, in a few words, such as "Account closed"
        #[arg(long)]
        reason: Option<String>,
    },
    /// Bring an archived login back into use
    Unarchive {
        name: String,
        #[arg(long)]
        folder: Option<String>,
    },
    /// Print a login's password, or its notes or a custom field
    Show {
        name: String,
        #[arg(long)]
        folder: Option<String>,
        /// Print the notes instead of the password
        #[arg(long)]
        notes: bool,
        /// Print the description instead of the password
        #[arg(long, conflicts_with = "notes")]
        description: bool,
        /// Print this custom field's value instead of the password
        #[arg(long, value_name = "NAME", conflicts_with_all = ["notes", "description"])]
        field: Option<String>,
        /// List the names of its custom fields
        #[arg(long, conflicts_with_all = ["notes", "description", "field"])]
        fields: bool,
        /// List the logins it goes with, each with its label
        #[arg(long, conflicts_with_all = ["notes", "description", "field", "fields"])]
        related: bool,
        /// List the logins of yours that link to it as related, each with its label
        #[arg(long, conflicts_with_all = ["notes", "description", "field", "fields", "related"])]
        linked_from: bool,
    },
    /// Change a login: its password by default, or the fields given
    Edit {
        name: String,
        #[arg(long)]
        folder: Option<String>,
        /// A new name for the login
        #[arg(long)]
        rename: Option<String>,
        #[arg(long)]
        username: Option<String>,
        #[arg(long)]
        url: Option<String>,
        /// What it's for: shown and searched like the name; empty to remove it
        #[arg(long)]
        description: Option<String>,
        /// What it calls its password, such as Passcode, Passphrase or PIN; empty for
        /// Password again (a name needs a 0.25.0 server)
        #[arg(long, value_name = "NAME")]
        password_name: Option<String>,
        /// Its tile's colour, such as indigo; empty for the automatic one (needs a 0.26.0
        /// server)
        #[arg(long)]
        color: Option<String>,
        /// What its tile shows: a symbol, such as database or wifi, or an emoji; empty for its
        /// letter (needs a 0.26.0 server)
        #[arg(long, conflicts_with = "website_icon")]
        icon: Option<String>,
        /// Show its website's icon on its tile: fetched from the login's site, once, and kept
        /// in the login (needs a 0.27.0 server)
        #[arg(long)]
        website_icon: bool,
        /// How it signs in, with no password: email, google, apple, microsoft, github or
        /// any other account's name; empty for a password again, which --password sets
        /// (needs a 0.27.0 server)
        #[arg(long, value_name = "HOW", conflicts_with = "generate")]
        sign_in: Option<String>,
        /// The login, by name, that holds the mailbox or account it signs in with; empty
        /// for none
        #[arg(long, value_name = "LOGIN")]
        sign_in_login: Option<String>,
        #[arg(long)]
        notes: Option<String>,
        /// Also ask for a new password when changing other fields
        #[arg(long)]
        password: bool,
        /// Generate a random password instead of asking for one
        #[arg(long)]
        generate: bool,
        /// Set up one-time codes: the otpauth:// link from the site's QR code, or the setup
        /// key the site shows for typing in. Give - to be asked for it, which keeps it out
        /// of `ps` and your shell's history
        #[arg(
            long,
            value_name = "LINK_OR_KEY",
            conflicts_with = "no_otp",
            allow_hyphen_values = true
        )]
        otp: Option<String>,
        /// Stop keeping one-time codes for it
        #[arg(long)]
        no_otp: bool,
        /// Set a custom field, adding it if it's new, hidden like the password: its value is
        /// asked for. One shown rather than hidden, set in the apps, stays shown. Give it
        /// again for more
        #[arg(long = "field", value_name = "NAME")]
        fields: Vec<String>,
        /// Remove a custom field. Give it again for more
        #[arg(long = "remove-field", value_name = "NAME")]
        remove_fields: Vec<String>,
        /// Relate another login, by name, with what it is to this one after an =, or give
        /// one already related a new label. Give it again for more
        #[arg(long = "related", value_name = "LOGIN[=LABEL]")]
        related: Vec<String>,
        /// No longer relate this login. Give it again for more
        #[arg(long = "unrelate", value_name = "LOGIN")]
        unrelate: Vec<String>,
    },
    /// List a login's earlier versions and what each changed (editors and managers), or
    /// print one version's password
    History {
        name: String,
        #[arg(long)]
        folder: Option<String>,
        /// Print this version's password instead
        #[arg(long, value_name = "VERSION")]
        show: Option<u64>,
    },
    /// Bring back an earlier version of a login, as a new version
    Restore {
        name: String,
        version: u64,
        #[arg(long)]
        folder: Option<String>,
    },
    /// Print a login's current one-time code
    Otp {
        name: String,
        #[arg(long)]
        folder: Option<String>,
    },
    /// Delete logins for everyone who can open them: one, or several named at once
    Rm {
        #[arg(required = true, value_name = "NAME")]
        names: Vec<String>,
        /// Where the logins are, if a name is in more than one place
        #[arg(long)]
        folder: Option<String>,
        /// Don't ask for confirmation
        #[arg(long)]
        yes: bool,
    },
    /// Export every login you can open to a new KeePass file (.kdbx), encrypted with a
    /// passphrase you choose. KeePassXC and KeePass open it, and `import` reads it back
    Export { file: std::path::PathBuf },
    /// Import logins from a Passbolt export, or a KeePass or KeePassXC file (.kdbx). Shows
    /// what it would do first
    Import {
        file: std::path::PathBuf,
        /// Put logins that aren't in a folder into this folder, instead of keeping them as
        /// your own
        #[arg(long, value_name = "FOLDER")]
        unfiled_folder: Option<String>,
        /// Import without asking
        #[arg(long)]
        yes: bool,
    },
    /// Move a login to another folder (--to), or out of folders as your own (--own). Who
    /// had it only through its old folder loses it
    Mv {
        name: String,
        /// The folder it's in now, if several logins have that name
        #[arg(long)]
        folder: Option<String>,
        #[arg(
            long,
            value_name = "FOLDER",
            required_unless_present = "own",
            conflicts_with = "own"
        )]
        to: Option<String>,
        /// Out of folders: only you, and whoever it's shared with directly, keep it
        #[arg(long)]
        own: bool,
    },
    /// List logins deleted in the last 30 days that you can bring back
    Deleted,
    /// Bring back a login deleted in the last 30 days
    Undelete {
        name: String,
        #[arg(long)]
        folder: Option<String>,
    },
    /// Delete a deleted login for good now, instead of after 30 days
    Purge {
        name: String,
        #[arg(long)]
        folder: Option<String>,
        /// Don't ask for confirmation
        #[arg(long)]
        yes: bool,
    },
    /// Password health: logins you can change whose password is weak, reused or over a
    /// year old
    Health {
        #[command(subcommand)]
        action: Option<HealthCommand>,
    },
    /// List passwords to change: logins you can change that someone could open before
    /// losing access
    ToChange {
        #[command(subcommand)]
        action: Option<ToChangeCommand>,
    },
    /// Fetch changes from the server
    Sync,
}

#[derive(Subcommand)]
enum HealthCommand {
    /// Stop warning about what's wrong with a login's password now, on each of your
    /// devices, whatever its password is from then on: a PIN that can only be six digits
    /// is weak by necessity
    Ignore {
        login: String,
        #[arg(long)]
        folder: Option<String>,
    },
    /// Warn about a login's password again
    Unignore {
        login: String,
        #[arg(long)]
        folder: Option<String>,
    },
}

#[derive(Subcommand)]
enum ToChangeCommand {
    /// Take logins off the list without changing them: one login, everything one person
    /// could see, or both
    Dismiss {
        #[arg(required_unless_present = "user")]
        login: Option<String>,
        #[arg(long, requires = "login")]
        folder: Option<String>,
        /// Only for this person
        #[arg(long)]
        user: Option<i64>,
    },
}

#[derive(Subcommand)]
enum InvitesCommand {
    /// Revoke an invite nobody has used: its line stops working at once
    Revoke { id: i64 },
}

#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum Decision {
    Allow,
    Refuse,
}

#[derive(Subcommand)]
enum DevicesCommand {
    /// Add another device to your account: shows a line for it, then asks for the code it
    /// shows, and sends it your account, sealed so only it can open it
    Add,
    /// Remove one of your other devices, such as a lost one; it can't sign in any more
    Remove {
        device_id: String,
        /// Don't ask, even if a change of your Recovery Kit started on it would end
        #[arg(long)]
        yes: bool,
    },
    /// Rename one of your devices, this one or another
    Rename { device_id: String, name: String },
    /// Whether the team takes computers without a security chip (TPM), whose keys a
    /// password alone protects, and who has one; `allow` or `refuse` them (owner only;
    /// needs a 0.55.0 server)
    WithoutTpm { decision: Option<Decision> },
    /// Say you added a device with your Recovery Kit yourself, so it's not warned about
    WasMe { device_id: String },
}

#[derive(Subcommand)]
enum RecoveryCommand {
    /// Start: prints a line to send them, like an invite
    Start {
        user_id: i64,
        /// Sign out their devices now, so a lost one that still works can't cancel it
        #[arg(long)]
        sign_out_devices: bool,
    },
    /// Whether they've used the line yet, and the new fingerprint
    Status { user_id: i64 },
    /// Approve their new keys after they read you the fingerprint their new device shows
    Approve {
        user_id: i64,
        #[arg(long)]
        fingerprint: String,
    },
    /// Cancel a recovery that isn't approved yet; without a user, your own
    Cancel { user_id: Option<i64> },
}

#[derive(Clone, Copy, ValueEnum)]
enum OnOff {
    On,
    Off,
}

#[derive(Subcommand)]
enum FolderCommand {
    /// Create a folder, or one inside another (named "Parent / Name"), which starts out
    /// shared like its parent
    Create {
        name: String,
        /// Create it inside this folder
        #[arg(long, value_name = "FOLDER")]
        inside: Option<String>,
        /// With --inside: don't share it like its parent; only you can open it
        #[arg(long, requires = "inside")]
        private: bool,
    },
    /// Share a folder with an approved user or a group (managers)
    Share {
        folder: String,
        #[arg(required_unless_present = "group")]
        user_id: Option<i64>,
        /// Share with this group instead of one person
        #[arg(long, conflicts_with = "user_id")]
        group: Option<String>,
        #[arg(long, value_enum, default_value_t = RoleArg::Edit)]
        role: RoleArg,
    },
    /// List who is in a folder and the groups it's shared with, with their roles
    Members { folder: String },
    /// Change someone's role in a folder (managers)
    Role {
        folder: String,
        user_id: i64,
        #[arg(value_enum)]
        role: RoleArg,
    },
    /// Change a group's role in a folder (managers)
    GroupRole {
        folder: String,
        group: String,
        #[arg(value_enum)]
        role: RoleArg,
    },
    /// Take someone or a group out of a folder; it then gets a new key (managers)
    Remove {
        folder: String,
        #[arg(required_unless_present = "group")]
        user_id: Option<i64>,
        #[arg(long, conflicts_with = "user_id")]
        group: Option<String>,
    },
    /// Leave a folder
    Leave { folder: String },
    /// Rename a folder, and the folders inside it you manage (managers)
    Rename { folder: String, name: String },
    /// Move a folder into another, or out to the top, with the folders inside it you manage;
    /// who can open each stays the same (managers)
    Move {
        folder: String,
        /// The folder it goes into; without it, out to the top
        #[arg(long)]
        into: Option<String>,
    },
    /// Archive a folder as a whole, with its logins and the folders inside it: kept as it is
    /// for everyone who has it, in Archive in the apps (managers; needs a 0.27.0 server)
    Archive {
        folder: String,
        /// Why, in a few words, such as "Contract ended"
        #[arg(long)]
        reason: Option<String>,
    },
    /// Bring an archived folder back into use: the logins archived with it (managers)
    Unarchive { folder: String },
    /// Delete folders for everyone, their logins going to your Recently Deleted; folders
    /// inside them stay, unless --with-inside (managers)
    Delete {
        #[arg(required = true)]
        folders: Vec<String>,
        /// Delete the folders inside them too, with their logins: those you manage
        #[arg(long)]
        with_inside: bool,
        /// Don't ask for confirmation
        #[arg(long)]
        yes: bool,
    },
    /// List your folders
    List,
}

#[derive(Subcommand)]
enum GroupCommand {
    /// List the team's groups and who is in them
    List,
    /// Make a group with you and these people in it, and you as its manager (owner only)
    Create { name: String, user_ids: Vec<i64> },
    /// Add someone to a group: they get everything shared with it (its managers)
    Add { group: String, user_id: i64 },
    /// Take someone out of a group; it then gets a new key (owner and its managers)
    Remove { group: String, user_id: i64 },
    /// Leave a group
    Leave { group: String },
    /// Delete a group: everyone in it loses what only it gave them (owner and its managers)
    Delete {
        group: String,
        /// Don't ask for confirmation
        #[arg(long)]
        yes: bool,
    },
    /// Rename a group (owner and its managers)
    Rename { group: String, name: String },
    /// Make someone in a group one of its managers (owner and its managers)
    Manager {
        group: String,
        user_id: i64,
        /// Stop them being a manager instead
        #[arg(long)]
        remove: bool,
    },
}

/// What someone may do with a folder or a login.
#[derive(Clone, Copy, ValueEnum)]
enum RoleArg {
    /// Open and copy
    View,
    /// Also change and delete logins
    Edit,
    /// Also share, change roles and remove people
    Manage,
}

impl From<RoleArg> for commands::Role {
    fn from(role: RoleArg) -> Self {
        match role {
            RoleArg::View => Self::View,
            RoleArg::Edit => Self::Edit,
            RoleArg::Manage => Self::Manage,
        }
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    let home = default_home()?;
    match cli.command {
        Command::Setup {
            server,
            setup_code,
            name,
        } => {
            let setup_code = match setup_code {
                Some(code) => code,
                None => secret_line("Setup code, from the server's log (hidden): ")?,
            };
            let me = commands::setup(&home, &server, &setup_code, &name)?;
            println!("You're now your team's owner on {}.", me.server);
            println!("Your fingerprint: {}", me.fingerprint);
            note_where_keys_are(&home);
        }
        Command::Invite { name } => {
            let invite = commands::invite(&home, &name)?;
            match invite.expires_at {
                Some(expires) => println!(
                    "Send {name} this command. It works once, until {}:\n",
                    date(expires)
                ),
                None => println!("Send {name} this command. It works once:\n"),
            }
            println!("  {}\n", invite.command());
            if invite.key.is_some() {
                println!("Once they've joined, your next sync approves them: the key on the");
                println!("line proves their keys are theirs. They need Keystead 0.20.0 or later.");
            } else {
                println!("They need Keystead 0.20.0 or later. Then compare fingerprints with");
                println!("them and run:");
                println!("  keystead approve <their user id> --fingerprint <their fingerprint>");
            }
            if invite.expires_at.is_some() {
                println!("\nTo revoke it before they use it, see `keystead invites`.");
            }
        }
        Command::Invites { action: None } => match commands::pending_invites(&home)? {
            None => println!(
                "The server is older than Keystead 0.16.0 and doesn't list invites: they work \
                 until used. Update it to 0.16.0 or later."
            ),
            Some(invites) if invites.is_empty() => println!("No invites are waiting."),
            Some(invites) => {
                let rows = invites
                    .into_iter()
                    .map(|invite| {
                        vec![
                            invite.id.to_string(),
                            invite.name,
                            date(invite.created_at),
                            date(invite.expires_at),
                        ]
                    })
                    .collect();
                print_table(&["ID", "FOR", "MADE", "WORKS UNTIL"], rows);
            }
        },
        Command::Invites {
            action: Some(InvitesCommand::Revoke { id }),
        } => {
            commands::revoke_invite(&home, id)?;
            println!("Revoked. Its line doesn't work any more.");
        }
        Command::Join {
            server,
            token,
            owner,
            key,
        } => {
            let me = commands::join(&home, &server, &token, &owner, key.as_deref())?;
            println!("Joined {} as {} (user {}).", me.server, me.name, me.user_id);
            println!("Your fingerprint: {}", me.fingerprint);
            if key.is_some() {
                println!("The owner's Keystead approves you the next time it syncs; until then,");
                println!("you can't add logins. If it doesn't, read them your fingerprint, in");
                println!("person or on a call.");
            } else {
                println!("Read it to the owner, in person or on a call, so they can approve you;");
                println!("until then, you can't add logins.");
            }
            note_where_keys_are(&home);
        }
        Command::Whoami => {
            let me = commands::whoami(&home)?;
            println!("{} (user {}) on {}", me.name, me.user_id, me.server);
            println!("Fingerprint: {}", me.fingerprint);
            if me.recovering {
                println!(
                    "The owner has started a recovery for your account. If you didn't ask for \
                     it, run `keystead recovery cancel`."
                );
            }
        }
        Command::RecoveryKit { cancel: true, .. } => {
            commands::cancel_kit_change(&home)?;
            println!(
                "Cancelled the change of your Recovery Kit. Your current kit works as before."
            );
        }
        Command::RecoveryKit { change: true, .. } => {
            let shown = commands::change_kit(&home)?;
            let me = &shown.me;
            if let Some(words) = &shown.words {
                println!("Your new Recovery Kit for {} on {}\n", me.name, me.server);
                print_words(words);
                println!();
                println!("Write these down now and keep them somewhere safe and offline.");
            }
            match &shown.state {
                Some(state) if state.owner => {
                    println!(
                        "Its fingerprint: {}\nIt takes effect on {}, at this machine's first \
                         sync after that. Until then only this machine makes changes as the \
                         owner, and any of your devices can cancel it. Your old kit adds no \
                         device from now on.",
                        state.fingerprint,
                        commands::date(state.until)
                    );
                    if let Some(at) = state.lapses_at {
                        println!(
                            "If this machine hasn't synced by {}, the change lapses: the new kit \
                             never works, and your old one does again.",
                            commands::date(at)
                        );
                    }
                }
                Some(state) => println!(
                    "Read this fingerprint to the team's owner, in person or on a call, for them \
                     to approve it: {}\nThen run `keystead sync` here: this machine moves to the \
                     new kit, and your other devices are signed out. Until then your old kit \
                     adds no device, and only this machine makes changes for your account. The \
                     change lapses on {} if the owner hasn't approved it.",
                    state.fingerprint,
                    commands::date(state.until)
                ),
                None => println!("Your Recovery Kit changed."),
            }
        }
        Command::RecoveryKit { .. } => {
            let (words, me) = commands::recovery_kit(&home)?;
            println!("Recovery kit for {} on {}\n", me.name, me.server);
            print_words(&words);
            println!("\nYour fingerprint:    {}", me.fingerprint);
            println!("Owner's fingerprint: {}\n", me.owner_fingerprint);
            println!("Anyone with these words can be you on this server. Write them down, keep");
            println!("them somewhere safe and offline, and don't store them on a computer.");
            println!(
                "To recover: keystead recover {} --owner {}",
                me.server, me.owner_fingerprint
            );
        }
        Command::AddDevice {
            server,
            token,
            owner,
            name,
        } => {
            let line = format!("{server} {token} --owner {owner}");
            let me = commands::add_this_device(&home, &line, &name, |code| {
                println!("On your other device, type this code: {code}");
                println!("Waiting for it, for up to ten minutes…");
            })?;
            println!(
                "Added this machine to {}'s account (user {}) on {}.",
                me.name, me.user_id, me.server
            );
            note_where_keys_are(&home);
        }
        Command::RecoverWithHelp {
            server,
            token,
            owner,
            name,
        } => {
            let line = format!("{server} {token} --owner {owner}");
            let warned = std::cell::Cell::new(false);
            let me = commands::recover_with_help(
                &home,
                &line,
                &name,
                |claim| {
                    println!("New keys for {} (user {}).", claim.name, claim.user_id);
                    println!("Your new fingerprint: {}", claim.fingerprint);
                    println!(
                        "Read it to the owner, in person or on a call, so they can approve it."
                    );
                    println!(
                        "Waiting for them… (if this stops, run the same command again to carry on)"
                    );
                },
                |error| {
                    if !warned.replace(true) {
                        eprintln!("Can't reach the server ({error:#}); still trying.");
                    }
                },
            )?;
            println!(
                "Recovered {} (user {}) on {}. What's shared with you comes back as others' \
                 apps sync.",
                me.name, me.user_id, me.server
            );
            println!("Save your new recovery kit now: `keystead recovery-kit`.");
            note_where_keys_are(&home);
        }
        Command::Recovery(RecoveryCommand::Start {
            user_id,
            sign_out_devices,
        }) => {
            let line = commands::start_recovery(&home, UserId(user_id), sign_out_devices)?;
            if sign_out_devices {
                println!("Their devices are signed out.");
            }
            println!("Send this line to them, privately; it works once, for a week:\n");
            println!("{}\n", line.command());
            println!("Then approve with the fingerprint their new device shows:");
            println!("keystead recovery approve {user_id} --fingerprint <fingerprint>");
        }
        Command::Recovery(RecoveryCommand::Status { user_id }) => {
            match commands::recovery_request(&home, UserId(user_id))? {
                None => println!("No recovery is waiting for user {user_id}."),
                Some(request) => {
                    println!(
                        "{}",
                        if request.claimed {
                            "They've used the line on their new device. Approve with the \
                             fingerprint it shows, as they read it to you."
                        } else {
                            "They haven't used the line yet."
                        }
                    );
                    println!(
                        "{}",
                        if request.escrow {
                            "Their own logins and folders come back too: they turned escrow on."
                        } else {
                            "Their own logins and the folders only they're in won't come back: escrow is off."
                        }
                    );
                }
            }
        }
        Command::Recovery(RecoveryCommand::Approve {
            user_id,
            fingerprint,
        }) => {
            let approved = commands::approve_recovery(&home, UserId(user_id), &fingerprint)?;
            println!(
                "Approved {}'s new keys. Their old devices no longer work; what's shared with \
                 them comes back as apps sync.",
                approved.name
            );
            if !approved.own_logins {
                println!(
                    "Their own logins and the folders only they were in don't come back: \
                     escrow was off."
                );
            }
        }
        Command::Recovery(RecoveryCommand::Cancel { user_id }) => {
            commands::cancel_recovery(&home, user_id.map(UserId))?;
            println!("Cancelled.");
        }
        Command::Escrow { set } => {
            let on = commands::escrow(&home, set.map(|set| matches!(set, OnOff::On)))?;
            if on {
                println!(
                    "Escrow is on: if you lose every device and your recovery kit, the owner can \
                     bring back your own logins and the folders only you are in. The owner can \
                     open them at any time."
                );
            } else {
                println!(
                    "Escrow is off: only your recovery kit can bring back your own logins and \
                     the folders only you are in."
                );
            }
        }
        Command::Recover { server, owner } => {
            // The account secret itself, as words: wiped from memory once used.
            let words = Zeroizing::new(if std::io::stdin().is_terminal() {
                rpassword::prompt_password("The 24 words from your recovery kit (hidden): ")?
            } else {
                let mut text = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)?;
                text
            });
            let me = commands::recover(&home, &server, owner.as_deref(), &words)?;
            println!(
                "Recovered {} (user {}) on {}.",
                me.name, me.user_id, me.server
            );
            println!("Remove your lost device with `keystead devices remove <id>`.");
            note_where_keys_are(&home);
        }
        Command::SignOut { yes } => {
            let me = commands::whoami(&home)?;
            if commands::waiting_kit_change(&home)?.is_some_and(|change| change.here) {
                println!(
                    "Your new Recovery Kit hasn't taken effect yet, and only this machine can \
                     finish the change. Signing out cancels it: the new kit won't work, and your \
                     current one keeps working."
                );
            }
            if !yes {
                if !std::io::stdin().is_terminal() {
                    anyhow::bail!("add --yes to sign out without being asked");
                }
                println!(
                    "This machine will forget {} on {}. To use the account here again, you'll",
                    me.name, me.server
                );
                println!("need your recovery kit.");
                print!("Sign out? [y/N] ");
                std::io::Write::flush(&mut std::io::stdout())?;
                let mut answer = String::new();
                std::io::stdin().lock().read_line(&mut answer)?;
                if !matches!(answer.trim(), "y" | "Y" | "yes") {
                    println!("Not signed out.");
                    return Ok(());
                }
            }
            match commands::sign_out(&home)? {
                None => println!("Signed out. The server has forgotten this machine."),
                Some(reason) => {
                    println!("Signed out here, but the server couldn't be told ({reason}).");
                    println!(
                        "Remove this machine from another device: keystead devices remove <id>"
                    );
                }
            }
        }
        Command::Devices { action: None } => {
            let rows = commands::devices(&home)?
                .into_iter()
                .map(|device| {
                    let mut name = if device.name.is_empty() {
                        "(unnamed)".to_owned()
                    } else {
                        device.name
                    };
                    if device.current {
                        name.push_str(" (this device)");
                    }
                    if device.password_only {
                        name.push_str(" (no security chip)");
                    }
                    let added = device.added_at.map(date).unwrap_or_default();
                    let with = match device.added_with {
                        Some(AddedWith::Setup) => "setting up the server",
                        Some(AddedWith::Invite) => "an invite",
                        Some(AddedWith::Kit) => "the Recovery Kit",
                        Some(AddedWith::Device) => "another device",
                        Some(AddedWith::Help) => "the owner's help",
                        Some(AddedWith::Other) | None => "",
                    };
                    vec![device.id.to_string(), name, added, with.to_owned()]
                })
                .collect();
            print_table(&["ID", "NAME", "ADDED", "ADDED WITH"], rows);
        }
        Command::Devices {
            action: Some(DevicesCommand::WasMe { device_id }),
        } => {
            let device = device_id.parse().map_err(|_| {
                anyhow::anyhow!("{device_id} isn't a device id; see `keystead devices`")
            })?;
            commands::dismiss_kit_device(&home, device)?;
            println!("OK: that device won't be mentioned again on this one.");
        }
        Command::Devices {
            action: Some(DevicesCommand::Add),
        } => {
            let name = commands::add_device(
                &home,
                |line| {
                    println!("On the new device, run this (or paste it into the app):\n");
                    println!("  {line}\n");
                    println!("Waiting for it, for up to ten minutes…");
                },
                |name| {
                    print!("Type the code {name} shows: ");
                    std::io::Write::flush(&mut std::io::stdout())?;
                    let mut code = String::new();
                    std::io::stdin().lock().read_line(&mut code)?;
                    Ok(code)
                },
            )?;
            println!("Sent. {name} now finishes adding itself.");
        }
        Command::Devices {
            action: Some(DevicesCommand::WithoutTpm { decision }),
        } => {
            let (allowed, people) =
                commands::software_devices(&home, decision.map(|to| to == Decision::Allow))?;
            println!(
                "{}",
                if allowed {
                    "The team takes computers without a security chip (TPM)."
                } else {
                    "The team doesn't take computers without a security chip (TPM)."
                }
            );
            if !people.is_empty() {
                println!(
                    "{} with one: {}{}",
                    if people.len() == 1 {
                        "Person"
                    } else {
                        "People"
                    },
                    people.join(", "),
                    if allowed { "" } else { " (theirs stay)" }
                );
            }
        }
        Command::Devices {
            action: Some(DevicesCommand::Remove { device_id, yes }),
        } => {
            let device: DeviceId = device_id.parse().map_err(|_| {
                anyhow::anyhow!("{device_id} isn't a device id; see `keystead devices`")
            })?;
            if commands::waiting_kit_change(&home)?.is_some_and(|change| change.device_id == device)
            {
                println!(
                    "A change of your Recovery Kit was started on that device and isn't done. \
                     Removing the device cancels it: the new kit from it won't work, and your \
                     current one keeps working. If it wasn't you who started it, remove the \
                     device, then change your kit yourself: whoever did has its words."
                );
                if !yes {
                    if !std::io::stdin().is_terminal() {
                        anyhow::bail!("add --yes to remove it without being asked");
                    }
                    print!("Remove it? [y/N] ");
                    std::io::Write::flush(&mut std::io::stdout())?;
                    let mut answer = String::new();
                    std::io::stdin().lock().read_line(&mut answer)?;
                    if !matches!(answer.trim(), "y" | "Y" | "yes") {
                        println!("Not removed.");
                        return Ok(());
                    }
                }
            }
            commands::remove_device(&home, device)?;
            println!("Removed {device_id}. It can't sign in any more.");
        }
        Command::Devices {
            action: Some(DevicesCommand::Rename { device_id, name }),
        } => {
            let device = device_id.parse().map_err(|_| {
                anyhow::anyhow!("{device_id} isn't a device id; see `keystead devices`")
            })?;
            let name = commands::rename_device(&home, device, &name)?;
            println!("Renamed {device_id} to {name}.");
        }
        Command::Users => {
            let rows = commands::users(&home)?
                .into_iter()
                .map(|user| {
                    let mut status = if user.removed {
                        "removed"
                    } else if user.recovering && user.kit_change {
                        "changing their Recovery Kit"
                    } else if user.recovering {
                        "recovering"
                    } else if user.approved {
                        "approved"
                    } else if user.invite_mismatch {
                        "waiting, keys don't match the invite"
                    } else {
                        "waiting"
                    }
                    .to_owned();
                    if user.keys_replaced {
                        status.push_str(", recovered");
                    }
                    if user.escrow {
                        status.push_str(", escrow");
                    }
                    vec![
                        user.user_id.to_string(),
                        user.name,
                        status,
                        user.fingerprint,
                    ]
                })
                .collect();
            print_table(&["ID", "NAME", "STATUS", "FINGERPRINT"], rows);
        }
        Command::Approve {
            user_id,
            fingerprint,
        } => {
            let name = commands::approve(&home, UserId(user_id), &fingerprint)?;
            println!("Approved {name}.");
        }
        Command::Folder(FolderCommand::Create {
            name, inside: None, ..
        }) => {
            commands::create_folder(&home, &name)?;
            println!("Created folder {name}.");
        }
        Command::Folder(FolderCommand::Create {
            name,
            inside: Some(parent),
            private,
        }) => {
            let created = commands::create_folder_inside(&home, &parent, &name, !private)?;
            if created.shared_with.is_empty() {
                println!("Created folder {}; only you can open it.", created.name);
            } else {
                println!(
                    "Created folder {}, shared like {parent} with {}.",
                    created.name,
                    created.shared_with.join(", ")
                );
            }
            for problem in &created.problems {
                eprintln!("warning: couldn't share it with {problem}");
            }
        }
        Command::Folder(FolderCommand::Share {
            folder,
            user_id,
            group,
            role,
        }) => {
            let name = match (user_id, group) {
                (Some(user_id), _) => {
                    commands::share_folder(&home, &folder, UserId(user_id), role.into())?
                }
                (None, Some(group)) => {
                    commands::share_folder_with_group(&home, &folder, &group, role.into())?
                }
                (None, None) => unreachable!("clap requires one"),
            };
            println!("Shared {folder} with {name}.");
        }
        Command::Folder(FolderCommand::Members { folder }) => {
            let (members, groups) = commands::folder_members(&home, &folder)?;
            let mut rows: Vec<Vec<String>> = members
                .into_iter()
                .map(|member| {
                    let name = if member.me {
                        format!("{} (you)", member.name)
                    } else {
                        member.name
                    };
                    vec![
                        member.user_id.to_string(),
                        name,
                        member.role.name().to_owned(),
                    ]
                })
                .collect();
            rows.extend(groups.into_iter().map(|group| {
                let mine = if group.mine { ", you're in it" } else { "" };
                vec![
                    "-".to_owned(),
                    format!("{} (group{mine})", group.name),
                    group.role.name().to_owned(),
                ]
            }));
            print_table(&["ID", "NAME", "ROLE"], rows);
        }
        Command::Folder(FolderCommand::GroupRole {
            folder,
            group,
            role,
        }) => {
            commands::set_folder_group_role(&home, &folder, &group, role.into())?;
            println!("Changed {group}'s role in {folder}.");
        }
        Command::Folder(FolderCommand::Role {
            folder,
            user_id,
            role,
        }) => {
            commands::set_folder_role(&home, &folder, UserId(user_id), role.into())?;
            println!("Changed their role in {folder}.");
        }
        Command::Folder(FolderCommand::Remove {
            folder,
            user_id,
            group,
        }) => match (user_id, group) {
            (Some(user_id), _) => {
                commands::remove_from_folder(&home, &folder, UserId(user_id))?;
                println!("Removed them from {folder}, and gave it a new key.");
            }
            (None, Some(group)) => {
                let summary = commands::remove_group_from_folder(&home, &folder, &group)?;
                commands::warn_rejected(&summary);
                println!("Removed {group} from {folder}.");
            }
            (None, None) => unreachable!("clap requires one"),
        },
        Command::Group(GroupCommand::List) => {
            let rows = commands::groups(&home)?
                .into_iter()
                .map(|group| {
                    let members: Vec<String> = group
                        .members
                        .iter()
                        .map(|member| {
                            let mut name = format!("{} ({})", member.name, member.user_id);
                            if member.manager {
                                name.push('*');
                            }
                            name
                        })
                        .collect();
                    let you = if group.can_manage {
                        "manage"
                    } else if group.member {
                        "member"
                    } else {
                        "-"
                    };
                    vec![group.name, you.to_owned(), members.join(", ")]
                })
                .collect();
            print_table(&["GROUP", "YOU", "MEMBERS (* MANAGES)"], rows);
        }
        Command::Group(GroupCommand::Create { name, user_ids }) => {
            let members: Vec<UserId> = user_ids.into_iter().map(UserId).collect();
            commands::create_group(&home, &name, &members)?;
            println!("Created group {name}. You're its manager.");
        }
        Command::Group(GroupCommand::Add { group, user_id }) => {
            let name = commands::add_to_group(&home, &group, UserId(user_id))?;
            println!("Added {name} to {group}.");
        }
        Command::Group(GroupCommand::Remove { group, user_id }) => {
            let summary = commands::remove_from_group(&home, &group, UserId(user_id))?;
            commands::warn_rejected(&summary);
            println!("Removed them from {group}.");
            if summary.rekeyed == 0 {
                println!("One of its managers' apps gives it a new key when it next syncs.");
            }
        }
        Command::Group(GroupCommand::Delete { group, yes }) => {
            if !yes {
                if !std::io::stdin().is_terminal() {
                    anyhow::bail!("add --yes to delete the group without being asked");
                }
                println!("Everyone in {group} loses what only the group gave them, and folders");
                println!("shared with it get new keys.");
                print!("Delete {group}? [y/N] ");
                std::io::Write::flush(&mut std::io::stdout())?;
                let mut answer = String::new();
                std::io::stdin().lock().read_line(&mut answer)?;
                if !matches!(answer.trim(), "y" | "Y" | "yes") {
                    println!("Not deleted.");
                    return Ok(());
                }
            }
            let summary = commands::delete_group(&home, &group)?;
            commands::warn_rejected(&summary);
            println!("Deleted {group}.");
        }
        Command::Group(GroupCommand::Leave { group }) => {
            commands::leave_group(&home, &group)?;
            println!("Left {group}.");
        }
        Command::Group(GroupCommand::Rename { group, name }) => {
            commands::rename_group(&home, &group, &name)?;
            println!("Renamed {group} to {name}.");
        }
        Command::Group(GroupCommand::Manager {
            group,
            user_id,
            remove,
        }) => {
            commands::set_group_manager(&home, &group, UserId(user_id), !remove)?;
            if remove {
                println!("They no longer manage {group}.");
            } else {
                println!("They now manage {group}.");
            }
        }
        Command::Folder(FolderCommand::Rename { folder, name }) => {
            let renamed = commands::rename_folder(&home, &folder, &name)?;
            println!("Renamed {folder} to {}.", renamed.name);
            for kept in &renamed.kept {
                println!("{kept} kept its name: you don't manage it.");
            }
            for problem in &renamed.problems {
                eprintln!("warning: couldn't rename {problem}");
            }
        }
        Command::Folder(FolderCommand::Move { folder, into }) => {
            let moved = commands::move_folder(&home, &folder, into.as_deref())?;
            println!("Moved {folder} to {}.", moved.name);
            for kept in &moved.kept {
                println!("{kept} stayed where it is: you don't manage it.");
            }
            for problem in &moved.problems {
                eprintln!("warning: couldn't move {problem}");
            }
        }
        Command::Folder(FolderCommand::Delete {
            folders,
            with_inside,
            yes,
        }) => {
            let plan = commands::folder_deletion(&home, &folders)?;
            let named = plan
                .folders
                .iter()
                .map(|folder| folder.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let one = plan.folders.len() == 1;
            let (it, its) = if one {
                ("it", "Its")
            } else {
                ("them", "Their")
            };
            if let Some(folder) = plan.folders.iter().find(|folder| !folder.manage) {
                anyhow::bail!("you need manage access to delete {:?}", folder.name);
            }
            let (deleted, staying): (Vec<_>, Vec<_>) = plan
                .inside
                .iter()
                .partition(|inside| with_inside && inside.manage);
            if !yes {
                if !std::io::stdin().is_terminal() {
                    anyhow::bail!("add --yes to delete without being asked");
                }
                let own = |count: fn(&keystead_client::FolderContents) -> usize| {
                    plan.folders.iter().map(count).sum::<usize>()
                };
                let logins = own(|folder| folder.logins);
                println!("Everyone in {named} loses {it}.");
                if logins > 0 {
                    let noun = if logins == 1 { "login" } else { "logins" };
                    println!(
                        "{its} {logins} {noun} are deleted with {it} for everyone, including \
                         anyone they're shared with directly. `keystead deleted` lists them \
                         for 30 days, and `undelete` brings one back as yours alone."
                    );
                }
                let unreadable = own(|folder| folder.unreadable)
                    + deleted
                        .iter()
                        .map(|inside| inside.unreadable)
                        .sum::<usize>();
                if unreadable > 0 {
                    println!(
                        "{unreadable} this machine can't open go for good: a newer Keystead \
                         saved them."
                    );
                }
                let to_change = own(|folder| folder.to_change);
                if to_change > 0 {
                    println!(
                        "{to_change} of their passwords are on the list to change; that's \
                         forgotten too."
                    );
                }
                if !deleted.is_empty() {
                    let logins: usize = deleted.iter().map(|inside| inside.logins).sum();
                    println!(
                        "{} folders inside {it} go too, with their {logins} logins.",
                        deleted.len()
                    );
                }
                if !staying.is_empty() {
                    println!(
                        "{} folders inside {it} stay{}.",
                        staying.len(),
                        if with_inside {
                            ": you don't manage them"
                        } else {
                            "; --with-inside deletes those you manage too"
                        }
                    );
                }
                print!("Delete {named}? [y/N] ");
                std::io::Write::flush(&mut std::io::stdout())?;
                let mut answer = String::new();
                std::io::stdin().lock().read_line(&mut answer)?;
                if !matches!(answer.trim(), "y" | "Y" | "yes") {
                    println!("Not deleted.");
                    return Ok(());
                }
            }
            let chosen: Vec<(String, usize)> = plan
                .folders
                .iter()
                .chain(deleted.iter().copied())
                .map(|folder| (folder.name.clone(), folder.logins))
                .collect();
            let summary = commands::delete_folders(&home, &chosen)?;
            commands::warn_rejected(&summary);
            if deleted.is_empty() {
                println!("Deleted {named}.");
            } else {
                println!("Deleted {named} and {} folders inside {it}.", deleted.len());
            }
        }
        Command::Folder(FolderCommand::Leave { folder }) => {
            commands::leave_folder(&home, &folder)?;
            println!("Left {folder}.");
        }
        Command::Folder(FolderCommand::List) => {
            for (name, archived) in commands::folders_archived(&home)? {
                if archived {
                    println!("{name} (archived)");
                } else {
                    println!("{name}");
                }
            }
        }
        Command::Folder(FolderCommand::Archive { folder, reason }) => {
            let summary =
                commands::archive_folder(&home, &folder, reason.as_deref().unwrap_or(""))?;
            println!("Archived {folder}: {} login(s).", summary.changed);
            if summary.unchanged > 0 {
                println!(
                    "{} archived on their own stay as they are.",
                    summary.unchanged
                );
            }
            if summary.view_only > 0 {
                println!(
                    "{} you can only view stay in use, so {folder} stays in use.",
                    summary.view_only
                );
            }
            if summary.changed_first > 0 {
                eprintln!(
                    "warning: {} were changed by someone else first and kept their version",
                    summary.changed_first
                );
            }
        }
        Command::Folder(FolderCommand::Unarchive { folder }) => {
            let summary = commands::unarchive_folder(&home, &folder)?;
            println!(
                "Unarchived {folder}: {} login(s) back in use.",
                summary.changed
            );
            if summary.changed_first > 0 {
                eprintln!(
                    "warning: {} were changed by someone else first and kept their version",
                    summary.changed_first
                );
            }
        }
        Command::Add {
            name,
            folder,
            username,
            url,
            description,
            password_name,
            color,
            icon,
            generate,
            sign_in,
            sign_in_login,
            otp,
            fields,
            related,
        } => {
            let related = commands::related_logins(&home, &related)?;
            let tile_color = color
                .map(|color| commands::tile_color(&color))
                .transpose()?;
            let tile_icon = icon.map(|icon| commands::tile_icon(&icon)).transpose()?;
            let sign_in = sign_in
                .map(|with| commands::sign_in_with(&with))
                .filter(|with| !with.is_empty());
            let login = sign_in_login
                .map(|login| commands::find_login(&home, &login))
                .transpose()?;
            // Nothing to ask for: it has no password.
            let password = match sign_in {
                Some(_) => String::new(),
                None => password(generate)?,
            };
            let otp = one_time_code(otp)?.unwrap_or_default();
            let details = Details {
                password,
                notes: String::new(),
                otp,
                fields: field_values(fields)?,
            };
            let overview = Overview {
                name: name.clone(),
                username: username.unwrap_or_default(),
                url: url.unwrap_or_default(),
                description: description.unwrap_or_default(),
                password_label: password_name.unwrap_or_default(),
                tile_color: tile_color.unwrap_or_default(),
                tile_icon: tile_icon.unwrap_or_default(),
                sign_in: sign_in.map(|with| SignIn {
                    with,
                    login,
                    ..SignIn::default()
                }),
                related,
                ..Overview::default()
            };
            commands::add(&home, folder.as_deref(), overview, details)?;
            match folder {
                Some(folder) => println!("Added {name} to {folder}."),
                None => println!("Added {name}. Only you can see it until you share it."),
            }
        }
        Command::Share {
            name,
            user_id,
            group,
            folder,
            role,
            also,
        } => {
            if !also.is_empty() {
                let names: Vec<String> = std::iter::once(name).chain(also).collect();
                let with = match (user_id, group.as_deref()) {
                    (Some(user_id), _) => ShareWith::User(UserId(user_id)),
                    (None, Some(group)) => ShareWith::Group(group),
                    (None, None) => unreachable!("clap requires one"),
                };
                let (who, summary) =
                    commands::share_many(&home, &names, folder.as_deref(), with, role.into())?;
                println!("Shared {} with {who}.", logins(summary.shared));
                if summary.already > 0 {
                    println!("{} already had them.", logins(summary.already));
                }
                if summary.not_managed > 0 {
                    println!(
                        "{} weren't shared: only their managers can share them.",
                        logins(summary.not_managed)
                    );
                }
                if summary.changed_first > 0 {
                    println!(
                        "{} weren't shared: others kept saving newer versions. Run share again \
                         for them.",
                        logins(summary.changed_first)
                    );
                }
                return Ok(());
            }
            let who = match (user_id, group) {
                (Some(user_id), _) => commands::share(
                    &home,
                    &name,
                    folder.as_deref(),
                    UserId(user_id),
                    role.into(),
                )?,
                (None, Some(group)) => commands::share_with_group(
                    &home,
                    &name,
                    folder.as_deref(),
                    &group,
                    role.into(),
                )?,
                (None, None) => unreachable!("clap requires one"),
            };
            println!("Shared {name} with {who}.");
        }
        Command::Unshare {
            name,
            user_id,
            group,
            folder,
        } => {
            let who = match (user_id, group) {
                (Some(user_id), _) => {
                    commands::unshare(&home, &name, folder.as_deref(), UserId(user_id))?
                }
                (None, Some(group)) => {
                    commands::unshare_group(&home, &name, folder.as_deref(), &group)?
                }
                (None, None) => unreachable!("clap requires one"),
            };
            println!("{who} no longer has {name}.");
        }
        Command::RemoveUser { user_id, yes } => {
            if !yes {
                if !std::io::stdin().is_terminal() {
                    anyhow::bail!("add --yes to remove them without being asked");
                }
                println!("Their devices stop working and they lose every folder and login.");
                println!(
                    "Passwords they've already seen can't be taken back; change those \
                     (`keystead to-change` lists them)."
                );
                print!("Remove user {user_id} from the team? [y/N] ");
                std::io::Write::flush(&mut std::io::stdout())?;
                let mut answer = String::new();
                std::io::stdin().lock().read_line(&mut answer)?;
                if !matches!(answer.trim(), "y" | "Y" | "yes") {
                    println!("Not removed.");
                    return Ok(());
                }
            }
            let (name, to_change) = commands::remove_user(&home, UserId(user_id))?;
            println!("Removed {name} from the team.");
            if to_change > 0 {
                println!(
                    "They could see {to_change} password(s) you can change; \
                     `keystead to-change` lists them."
                );
            }
        }
        Command::Ls { archived: true } => {
            let rows = commands::list(&home)?
                .into_iter()
                .filter_map(|item| {
                    let at = item.archived_at?;
                    Some(vec![
                        item.folder.unwrap_or_else(|| "-".into()),
                        item.name,
                        item.username,
                        date(at),
                        item.archive_reason,
                    ])
                })
                .collect();
            print_table(&["FOLDER", "NAME", "USERNAME", "ARCHIVED", "WHY"], rows);
        }
        Command::Ls { archived: false } => {
            let (archived, in_use): (Vec<_>, Vec<_>) = commands::list(&home)?
                .into_iter()
                .partition(|item| item.archived_at.is_some());
            if !archived.is_empty() {
                eprintln!(
                    "{} archived login(s) not shown; `ls --archived` lists them",
                    archived.len()
                );
            }
            let rows = in_use
                .into_iter()
                .map(|item| {
                    let shared = shared(&item);
                    // How it signs in, if not with a password, after the address or account.
                    let username = match item.sign_in_name.as_str() {
                        "" => item.username,
                        how if item.username.is_empty() => format!("({how})"),
                        how => format!("{} ({how})", item.username),
                    };
                    vec![
                        item.folder.unwrap_or_else(|| "-".into()),
                        item.name,
                        username,
                        item.url,
                        shared,
                    ]
                })
                .collect();
            print_table(&["FOLDER", "NAME", "USERNAME", "URL", "SHARED"], rows);
        }
        Command::Archive {
            name,
            folder,
            reason,
        } => {
            let outcome = commands::archive(
                &home,
                &name,
                folder.as_deref(),
                reason.as_deref().unwrap_or(""),
            )?;
            saved_or_conflict(outcome, &format!("Archived {name}."));
        }
        Command::Unarchive { name, folder } => {
            let outcome = commands::unarchive(&home, &name, folder.as_deref())?;
            saved_or_conflict(outcome, &format!("Unarchived {name}."));
        }
        Command::Show {
            name,
            folder,
            notes,
            description,
            field,
            fields,
            related,
            linked_from,
        } => {
            if linked_from {
                for (login, label) in commands::linked_from(&home, &name, folder.as_deref())? {
                    match label.is_empty() {
                        true => println!("{login}"),
                        false => println!("{login} ({label})"),
                    }
                }
                return Ok(());
            }
            let (overview, details) = commands::show(&home, &name, folder.as_deref())?;
            if related {
                for line in commands::related_lines(&home, &overview)? {
                    println!("{line}");
                }
            } else if description {
                println!("{}", overview.description);
            } else if fields {
                for name in overview.field_names() {
                    println!("{name}");
                }
            } else if let Some(field) = field {
                println!("{}", commands::custom_field(&overview, &details, &field)?);
            } else if notes {
                println!("{}", details.notes);
            } else if let Some(line) = commands::signs_in(&home, &overview)?
                && details.password.is_empty()
            {
                // Nothing to print: say why, where a script won't take it for a password.
                eprintln!("{name} {line}; it has no password.");
            } else {
                println!("{}", details.password);
            }
        }
        Command::Edit {
            name,
            folder,
            rename,
            username,
            url,
            description,
            password_name,
            color,
            icon,
            website_icon,
            sign_in,
            sign_in_login,
            notes,
            password: new_password,
            generate,
            otp,
            no_otp,
            fields,
            remove_fields,
            related,
            unrelate,
        } => {
            let other_fields = rename.is_some()
                || username.is_some()
                || url.is_some()
                || description.is_some()
                || password_name.is_some()
                || color.is_some()
                || icon.is_some()
                || website_icon
                || sign_in.is_some()
                || sign_in_login.is_some()
                || notes.is_some()
                || otp.is_some()
                || no_otp
                || !fields.is_empty()
                || !remove_fields.is_empty()
                || !related.is_empty()
                || !unrelate.is_empty();
            // Without other fields, edit changes the password, as it always has. Asked for
            // first, then the code, then the custom fields, as piped lines come.
            // Checked before anything is asked for.
            let tile_color = color
                .map(|color| commands::tile_color(&color))
                .transpose()?;
            let tile_icon = icon.map(|icon| commands::tile_icon(&icon)).transpose()?;
            let password = if new_password || generate || !other_fields {
                Some(password(generate)?)
            } else {
                None
            };
            let otp = if no_otp {
                Some(String::new())
            } else {
                one_time_code(otp)?
            };
            let changes = commands::Changes {
                name: rename,
                username,
                url,
                description,
                password_label: password_name,
                tile_color,
                tile_icon,
                website_icon,
                sign_in: sign_in.map(|with| commands::sign_in_with(&with)),
                sign_in_login,
                notes,
                otp,
                password,
                set_fields: field_values(fields)?,
                remove_fields,
                set_related: related
                    .iter()
                    .map(|spec| commands::related_spec(spec))
                    .collect(),
                unrelate,
            };
            match commands::update(&home, &name, folder.as_deref(), changes)? {
                EditOutcome::Saved { version } => println!("Saved {name} (version {version})."),
                EditOutcome::Conflict { version, author } => {
                    println!("Not saved: {author} saved version {version} first.");
                    println!("Your copy now has their version; run edit again to replace it.");
                }
            }
        }
        Command::History {
            name,
            folder,
            show: Some(version),
        } => {
            let (_, details) = commands::history_version(&home, &name, folder.as_deref(), version)?;
            println!("{}", details.password);
        }
        Command::History {
            name,
            folder,
            show: None,
        } => {
            let rows: Vec<Vec<String>> = commands::history(&home, &name, folder.as_deref())?
                .into_iter()
                .map(|row| {
                    let changed = if !row.readable {
                        "(can't open: from before you had it)".to_owned()
                    } else if row.changes.is_empty() {
                        "-".to_owned()
                    } else {
                        row.changes.join(", ")
                    };
                    vec![
                        format!("{}{}", row.version, if row.current { " (now)" } else { "" }),
                        row.saved_at.map(date).unwrap_or_else(|| "-".into()),
                        row.author,
                        changed,
                    ]
                })
                .collect();
            print_table(&["VERSION", "SAVED", "BY", "CHANGED"], rows);
        }
        Command::Restore {
            name,
            version,
            folder,
        } => match commands::restore(&home, &name, folder.as_deref(), version)? {
            EditOutcome::Saved { version: saved } => {
                println!("Brought back version {version} of {name} as version {saved}.");
            }
            EditOutcome::Conflict { version, author } => {
                println!("Not saved: {author} saved version {version} first; try again.");
            }
        },
        Command::Otp { name, folder } => {
            let code = commands::one_time_code(&home, &name, folder.as_deref())?;
            println!("{}", code.code);
            if std::io::stdout().is_terminal() {
                eprintln!("Good for {} more second(s).", code.remaining);
            }
        }
        Command::Rm {
            mut names,
            folder,
            yes,
        } => {
            if !yes {
                if !std::io::stdin().is_terminal() {
                    anyhow::bail!("add --yes to delete without being asked");
                }
                if names.len() == 1 {
                    print!("Delete {} for everyone who can open it? [y/N] ", names[0]);
                } else {
                    print!(
                        "Delete these {} logins for everyone who can open them? [y/N] ",
                        names.len()
                    );
                }
                std::io::Write::flush(&mut std::io::stdout())?;
                let mut answer = String::new();
                std::io::stdin().lock().read_line(&mut answer)?;
                if !matches!(answer.trim(), "y" | "Y" | "yes") {
                    println!("Not deleted.");
                    return Ok(());
                }
            }
            if names.len() > 1 {
                let summary = commands::remove_many(&home, &names, folder.as_deref())?;
                println!(
                    "Deleted {} logins. `keystead deleted` lists them, and `undelete` brings one \
                     back for 30 days.",
                    summary.deleted
                );
                if summary.view_only > 0 {
                    println!("{} you can only view weren't deleted.", summary.view_only);
                }
                if summary.changed_first > 0 {
                    println!(
                        "{} weren't deleted: someone saved a newer version first. Your copy now \
                         has theirs; check them, then run rm again.",
                        summary.changed_first
                    );
                }
                return Ok(());
            }
            let name = names.remove(0);
            match commands::remove(&home, &name, folder.as_deref())? {
                EditOutcome::Saved { .. } => {
                    println!(
                        "Deleted {name}. `keystead undelete {name}` brings it back for 30 days."
                    );
                }
                EditOutcome::Conflict { version, author } => {
                    println!("Not deleted: {author} saved version {version} first.");
                    println!("Your copy now has their version; check it, then run rm again.");
                }
            }
        }
        Command::Export { file } => {
            let passphrase = if std::io::stdin().is_terminal() {
                let passphrase = Zeroizing::new(rpassword::prompt_password(format!(
                    "A passphrase for {}, at least {} characters (hidden): ",
                    file.display(),
                    keystead_client::MIN_EXPORT_PASSPHRASE
                ))?);
                let again =
                    Zeroizing::new(rpassword::prompt_password("The same passphrase again: ")?);
                if again != passphrase {
                    anyhow::bail!("the passphrases don't match");
                }
                passphrase
            } else {
                Zeroizing::new(secret_line("")?)
            };
            let export = commands::export(&home, &file, &passphrase)?;
            let logins = if export.logins == 1 {
                "login"
            } else {
                "logins"
            };
            println!(
                "Exported {} {logins} to {}. KeePassXC and KeePass open it with the passphrase, \
                 and `keystead import` reads it back. Keep it somewhere safe: it holds every \
                 password in it.",
                export.logins,
                file.display()
            );
            if export.left_out > 0 {
                eprintln!(
                    "warning: left out {} logins that a newer Keystead saved, or that didn't open",
                    export.left_out
                );
            }
        }
        Command::Import {
            file,
            unfiled_folder,
            yes,
        } => {
            let passphrase = Zeroizing::new(secret_line(&format!(
                "The passphrase {} was exported with (hidden): ",
                file.display()
            ))?);
            let logins = commands::read_export(&file, &passphrase)?;
            let plan = commands::plan_import(&home, &logins, unfiled_folder.as_deref())?;
            println!("{} has {} login(s):", file.display(), logins.len());
            for folder in &plan.folders {
                let new = if folder.new {
                    " (new folder, yours alone)"
                } else {
                    ""
                };
                println!("  {}: {}{new}", folder.name, folder.logins);
            }
            if plan.own > 0 {
                println!("  Your own, in no folder: {}", plan.own);
            }
            if plan.duplicates > 0 {
                println!("  Already here, left out: {}", plan.duplicates);
            }
            for (folder, count) in &plan.view_only {
                println!("  {folder}: {count} left out, as you can only view it");
            }
            if plan.one_time_codes > 0 {
                println!("  With one-time codes: {}", plan.one_time_codes);
            }
            if !yes {
                if !std::io::stdin().is_terminal() {
                    println!("Nothing imported yet; add --yes to import.");
                    return Ok(());
                }
                print!("Import them? [y/N] ");
                std::io::Write::flush(&mut std::io::stdout())?;
                let mut answer = String::new();
                std::io::stdin().lock().read_line(&mut answer)?;
                if !matches!(answer.trim(), "y" | "Y" | "yes") {
                    println!("Not imported.");
                    return Ok(());
                }
            }
            let summary = commands::import(&home, &logins, unfiled_folder.as_deref())?;
            println!(
                "Imported {} login(s), into {} new folder(s).",
                summary.added, summary.folders_created
            );
            if summary.folders_created > 0 {
                println!(
                    "New folders are yours alone until shared: keystead folder share NAME --group GROUP"
                );
            }
        }
        Command::Mv {
            name, folder, to, ..
        } => match commands::move_item(&home, &name, folder.as_deref(), to.as_deref())? {
            EditOutcome::Saved { .. } => match to {
                Some(to) => println!("Moved {name} to {to}."),
                None => println!("Moved {name} out of folders; it's your own now."),
            },
            EditOutcome::Conflict { author, .. } => {
                println!("Not moved: {author} changed it first; try again.");
            }
        },
        Command::Deleted => {
            let rows: Vec<Vec<String>> = commands::deleted(&home)?
                .into_iter()
                .map(|row| {
                    vec![
                        row.folder.unwrap_or_else(|| "-".into()),
                        row.name,
                        date(row.deleted_at),
                        row.deleted_by,
                        date(row.kept_until),
                    ]
                })
                .collect();
            if rows.is_empty() {
                println!("Nothing deleted in the last 30 days.");
            } else {
                print_table(&["FOLDER", "NAME", "DELETED", "BY", "UNTIL"], rows);
            }
        }
        Command::Undelete { name, folder } => {
            match commands::undelete(&home, &name, folder.as_deref())? {
                EditOutcome::Saved { .. } => println!("Brought back {name}."),
                EditOutcome::Conflict { author, .. } => {
                    println!("Not brought back: {author} changed it first.");
                }
            }
        }
        Command::Purge { name, folder, yes } => {
            if !yes {
                if !std::io::stdin().is_terminal() {
                    anyhow::bail!("add --yes to delete for good without being asked");
                }
                print!("Delete {name} for good? It can't be brought back. [y/N] ");
                std::io::Write::flush(&mut std::io::stdout())?;
                let mut answer = String::new();
                std::io::stdin().lock().read_line(&mut answer)?;
                if !matches!(answer.trim(), "y" | "Y" | "yes") {
                    println!("Kept.");
                    return Ok(());
                }
            }
            commands::purge(&home, &name, folder.as_deref())?;
            println!("Deleted {name} for good.");
        }
        Command::Health { action: None } => {
            let health = commands::health(&home)?;
            let (attention, ignored): (Vec<_>, Vec<_>) = health
                .rows
                .iter()
                .partition(|row| !row.unignored().is_empty());
            if attention.is_empty() {
                println!(
                    "Checked {} logins you can change: none has a weak, reused or old password{}.",
                    health.checked,
                    if ignored.is_empty() {
                        ""
                    } else {
                        " you don't ignore"
                    }
                );
            } else {
                println!("Checked {} logins you can change:", health.checked);
            }
            let line = |row: &commands::HealthRow, problems: &[commands::HealthProblem]| {
                let words: Vec<String> = problems
                    .iter()
                    .map(|problem| match problem {
                        commands::HealthProblem::Weak => "weak".to_owned(),
                        commands::HealthProblem::Reused => {
                            format!("same password as {}", row.reused_with.join(", "))
                        }
                        commands::HealthProblem::Old => format!(
                            "unchanged since {}",
                            row.old_since.map(date).unwrap_or_default()
                        ),
                    })
                    .collect();
                let folder = row
                    .folder
                    .as_ref()
                    .map(|folder| format!("  ({folder})"))
                    .unwrap_or_default();
                println!("  {}{folder}: {}", row.name, words.join("; "));
            };
            for row in &attention {
                line(row, &row.unignored());
            }
            if !ignored.is_empty() {
                println!("Ignored (keystead health unignore <login> to see one again):");
                for row in &ignored {
                    line(row, &row.ignored);
                }
            }
            if health.ignored_only_here {
                println!(
                    "What you ignore is kept on this device only; update the server to 0.24.0 \
                     or later to keep it for your other devices too."
                );
            }
            if !health.ages_known {
                println!(
                    "The server doesn't say when passwords were set; update it to 0.13.0 or \
                     later to see old ones."
                );
            }
        }
        Command::Health {
            action: Some(HealthCommand::Ignore { login, folder }),
        } => {
            let (problems, saved) = commands::ignore_health(&home, &login, folder.as_deref())?;
            if problems.is_empty() {
                println!("Password Health finds nothing to ignore for {login}.");
            } else {
                println!(
                    "Ignoring that {login}'s password is {}{}",
                    problem_words(&problems),
                    saved_where(saved)
                );
            }
        }
        Command::Health {
            action: Some(HealthCommand::Unignore { login, folder }),
        } => {
            let (ignored, saved) =
                commands::stop_ignoring_health(&home, &login, folder.as_deref())?;
            if ignored.is_empty() {
                println!("You don't ignore anything about {login}'s password.");
            } else {
                println!(
                    "No longer ignoring that {login}'s password is {}{}",
                    problem_words(&ignored),
                    saved_where(saved)
                );
            }
        }
        Command::ToChange { action: None } => {
            let rows = commands::to_change(&home)?;
            if rows.is_empty() {
                println!("Nothing to change.");
            }
            // One heading per person and day they lost access, most recent first.
            let mut heading = None;
            for row in rows {
                let this = (row.user_id, date(row.since));
                if heading.as_ref() != Some(&this) {
                    println!(
                        "{} (user {}) lost access {} and could have seen:",
                        row.user_name, row.user_id, this.1
                    );
                    heading = Some(this);
                }
                match row.folder {
                    Some(folder) => println!("  {}  ({folder})", row.name),
                    None => println!("  {}", row.name),
                }
            }
        }
        Command::ToChange {
            action:
                Some(ToChangeCommand::Dismiss {
                    login,
                    folder,
                    user,
                }),
        } => {
            let count =
                commands::dismiss(&home, login.as_deref(), folder.as_deref(), user.map(UserId))?;
            match count {
                0 => println!("Nothing like that to dismiss."),
                count => println!("Dismissed {count}."),
            }
        }
        Command::Sync => {
            let report = commands::sync(&home)?;
            let summary = &report.summary;
            commands::warn_rejected(summary);
            if summary.kit_changed {
                println!(
                    "Your Recovery Kit changed: the old one opens nothing now. `keystead \
                     recovery-kit` shows the new one. Add your other devices again from this one."
                );
            }
            if let Some(ended) = &report.kit_change_ended {
                println!("{}", commands::kit_change_ended_text(ended));
            }
            if !summary.revoked_invites.is_empty() {
                println!(
                    "These invites stopped working with your old keys; invite them again: {}",
                    summary.revoked_invites.join(", ")
                );
            }
            if let Some(state) = report.kit_change.as_ref().filter(|state| !state.here) {
                eprintln!(
                    "warning: a change of your Recovery Kit started on \u{201c}{}\u{201d} is \
                     waiting. If it wasn't you, cancel it with `keystead recovery-kit --cancel`.",
                    state.device_name
                );
            }
            if let Some(fingerprint) = &report.owner_changed {
                println!(
                    "The team's owner changed their Recovery Kit. Their fingerprint is now \
                     {fingerprint}. Your kit still works; `keystead recovery-kit` shows it with \
                     the new fingerprint."
                );
            }
            println!("Synced {} change(s).", summary.received);
        }
    }
    Ok(())
}

/// A Recovery Kit's 24 words, in six rows of four, numbered across the rows.
fn print_words(words: &str) {
    let words: Vec<&str> = words.split(' ').collect();
    for row in 0..6 {
        let line: Vec<String> = (0..4)
            .map(|column| {
                let index = row * 4 + column;
                format!("{:>4}  {:<10}", index + 1, words[index])
            })
            .collect();
        println!("{}", line.join("").trim_end());
    }
}

/// Where there's no login Keychain, says the keys are in a file that isn't encrypted.
fn note_where_keys_are(home: &std::path::Path) {
    if !keystead_cli::device::keys_in_keychain() {
        println!(
            "Your keys are in {}: only you can read it, but it isn't encrypted.",
            home.join("device.json").display()
        );
    }
}

/// A secret asked for: a hidden prompt on a terminal, or one line from piped input.
fn secret_line(prompt: &str) -> Result<String> {
    if std::io::stdin().is_terminal() {
        return Ok(rpassword::prompt_password(prompt)?);
    }
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(line.trim_end_matches(['\r', '\n']).to_owned())
}

/// The custom fields named with `--field`, each value asked for hidden, like the password
/// (piped, a line each, after the password and a one-time code setup).
/// "1 login", "3 logins".
fn logins(count: usize) -> String {
    if count == 1 {
        "1 login".to_owned()
    } else {
        format!("{count} logins")
    }
}

fn field_values(names: Vec<String>) -> Result<Vec<CustomField>> {
    names
        .into_iter()
        .map(|name| {
            let value = secret_line(&format!("{} (hidden): ", name.trim()))?;
            Ok(CustomField { name, value })
        })
        .collect()
}

/// The one-time code setup given with `--otp`: asked for with `-` (piped, the line after
/// the password), else as given, which other people on this computer can see in `ps`,
/// and which stays in the shell's history.
fn one_time_code(given: Option<String>) -> Result<Option<String>> {
    match given.as_deref() {
        None => Ok(None),
        Some("-") => Ok(Some(secret_line(
            "One-time code setup, the otpauth:// link or setup key (hidden): ",
        )?)),
        Some(_) => {
            eprintln!(
                "Note: a one-time code setup typed in the command can be seen by others on \
                 this computer and stays in your shell's history; give --otp - to be asked \
                 for it instead."
            );
            Ok(given)
        }
    }
}

/// A generated password, a hidden prompt on a terminal, or one line from piped input.
fn password(generate: bool) -> Result<String> {
    if generate {
        return Ok(commands::generate_password());
    }
    if std::io::stdin().is_terminal() {
        // Some sign-ins have none, such as with an emailed code.
        return Ok(rpassword::prompt_password("Password (Return for none): ")?);
    }
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(line.trim_end_matches(['\r', '\n']).to_owned())
}

/// How a login is shared outside its folder: "from Ana", "with you", "with Bob, Carol".
fn shared(item: &commands::ItemRow) -> String {
    let mut parts = Vec::new();
    match &item.owner {
        Some(owner) => parts.push(format!("from {owner}")),
        None if item.shared_with_me => parts.push("with you".to_owned()),
        None => {}
    }
    let mut with = item.shared_with.clone();
    with.extend(
        item.shared_with_groups
            .iter()
            .map(|group| format!("{group} (group)")),
    );
    if !with.is_empty() {
        parts.push(format!("with {}", with.join(", ")));
    }
    parts.join("; ")
}

/// A Unix timestamp as a UTC date, like 2026-11-23.
/// "weak, reused and over a year old"
fn problem_words(problems: &[commands::HealthProblem]) -> String {
    let words: Vec<&str> = problems
        .iter()
        .map(|problem| match problem {
            commands::HealthProblem::Weak => "weak",
            commands::HealthProblem::Reused => "reused",
            commands::HealthProblem::Old => "over a year old",
        })
        .collect();
    match words.split_last() {
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// How a change to your settings ends its sentence: where it was saved.
fn saved_where(saved: commands::SettingsSaved) -> &'static str {
    match saved {
        commands::SettingsSaved::Everywhere => ", on each of your devices.",
        commands::SettingsSaved::Later => {
            " here; it reaches your other devices at the next sync, as the server couldn't \
             be reached."
        }
        commands::SettingsSaved::OnlyHere => {
            " on this device only; update the server to 0.24.0 or later to keep it for your \
             other devices too."
        }
    }
}

/// Says a change was saved, or that someone else saved first, as edit says.
fn saved_or_conflict(outcome: EditOutcome, saved: &str) {
    match outcome {
        EditOutcome::Saved { .. } => println!("{saved}"),
        EditOutcome::Conflict { version, author } => {
            println!("Not saved: {author} saved version {version} first.");
            println!("Your copy now has their version; run it again to change that one.");
        }
    }
}

fn date(seconds: i64) -> String {
    keystead_cli::commands::date(seconds)
}

fn print_table(headers: &[&str], rows: Vec<Vec<String>>) {
    let mut widths: Vec<usize> = headers.iter().map(|header| header.len()).collect();
    for row in &rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.chars().count());
        }
    }
    let line = |cells: Vec<&str>| {
        let padded: Vec<String> = cells
            .iter()
            .zip(&widths)
            .map(|(cell, width)| format!("{cell:<width$}"))
            .collect();
        println!("{}", padded.join("  ").trim_end());
    };
    line(headers.to_vec());
    for row in &rows {
        line(row.iter().map(String::as_str).collect());
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::{Cli, Command, date};

    #[test]
    fn tokens_and_keys_may_start_with_a_dash() {
        let cli = Cli::try_parse_from([
            "keystead",
            "join",
            "https://keys.example.com",
            "-tok",
            "--owner",
            "ab12-cd34",
            "--key",
            "-zAb",
        ])
        .unwrap();
        let Command::Join {
            token, owner, key, ..
        } = cli.command
        else {
            panic!("not a join");
        };
        assert_eq!((token.as_str(), owner.as_str()), ("-tok", "ab12-cd34"));
        assert_eq!(key.as_deref(), Some("-zAb"));
        for command in ["add-device", "recover-with-help"] {
            let args = [
                "keystead",
                command,
                "https://keys.example.com",
                "-tok",
                "--owner",
                "ab12",
            ];
            assert!(Cli::try_parse_from(args).is_ok(), "{command}");
        }
    }

    /// Secrets can be asked for rather than typed into the command: `--otp -`, and a setup
    /// command without its code.
    #[test]
    fn secrets_can_be_left_out_of_the_command() {
        for command in ["add", "edit"] {
            let cli = Cli::try_parse_from(["keystead", command, "GitHub", "--otp", "-"]).unwrap();
            let otp = match cli.command {
                Command::Add { otp, .. } | Command::Edit { otp, .. } => otp,
                _ => panic!("not {command}"),
            };
            assert_eq!(otp.as_deref(), Some("-"), "{command}");
        }
        let cli = Cli::try_parse_from([
            "keystead",
            "setup",
            "https://keys.example.com",
            "--name",
            "Alice",
        ])
        .unwrap();
        let Command::Setup { setup_code, .. } = cli.command else {
            panic!("not a setup");
        };
        assert_eq!(setup_code, None);
    }

    #[test]
    fn dates_are_utc_calendar_days() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(951_782_400), "2000-02-29");
        assert_eq!(date(1_704_067_199), "2023-12-31");
        assert_eq!(date(1_704_067_200), "2024-01-01");
    }
}
