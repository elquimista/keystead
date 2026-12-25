---
title: The command line
nav: Command line
description: Build Keystead's command line tool from source, keep two accounts apart with KEYSTEAD_HOME, and every command, from setup and invites to folders, sharing, groups, history and recovery.
---

# The command line

`keystead` is Keystead's command line tool, with commands in the spirit of the Unix [`pass`](https://www.passwordstore.org/): `ls`, `show`, `add`, `edit`, `rm`, `mv`. It does everything the apps do, with the same client code underneath, and can stand in for an app entirely.

## Building it

There's no download of the CLI yet: build it from source with [Rust](https://rustup.rs) (stable; the repository pins the version it uses in `rust-toolchain.toml`).

```sh
git clone https://github.com/elquimista/keystead.git
cd keystead
cargo build --release -p keystead-cli        # makes target/release/keystead
```

Put `target/release/keystead` somewhere on your `PATH`.

## Where it keeps your account

- **On a Mac**, its keys, your account's secret and this machine's sign-in key, are in your login Keychain under "Keystead CLI". The first run of a newly built `keystead` may ask to use them: choose **Always Allow**.
- **Elsewhere**, the keys are in `$KEYSTEAD_HOME/device.json`, readable only by you but not encrypted.

`KEYSTEAD_HOME` sets the folder for its files, so several accounts can live side by side.

## Try it with two accounts {#try-it-with-two-accounts}

With a [server running locally](/docs/server/local/), keep two accounts apart in two terminals:

```sh
# Alice: claim the server and invite Bob
export KEYSTEAD_HOME=/tmp/alice
keystead setup http://127.0.0.1:8080 <setup code> --name Alice
keystead invite Bob                  # prints the join command for Bob; it works once, for a week
```

```sh
# Bob, in another terminal
export KEYSTEAD_HOME=/tmp/bob
keystead join http://127.0.0.1:8080 <token> --owner <Alice's fingerprint> --key <key>
```

```sh
# Alice: her next sync approves Bob, as the invite's key proves his keys are his; then share
keystead users                       # syncs the list; Bob shows as approved
keystead folder create Production
keystead folder share Production 2
keystead add "AWS root" --folder Production --username root@example.com
```

```sh
# Bob
keystead ls
keystead show "AWS root"             # the password; --notes or --description for those
```

## Commands

`keystead --help` lists them all, and `keystead <command> --help` explains each.

### Your account

| Command | What it does |
| --- | --- |
| `setup <server> [code] --name <name>` | Claim a new server with its setup code and become the team's owner |
| `join <server> <token> --owner <fp> --key <key>` | Join a team with an invite |
| `whoami` | Your account and fingerprint |
| `recovery-kit` | Show your Recovery Kit; `--change` gives the account new words, `--cancel` stops a change |
| `recover <server> --owner <fp>` | Bring your account back on this machine with your Recovery Kit |
| `devices`, `devices add`, `rename`, `remove`, `was-me` | List, add, rename or lock out your devices; say a device the kit added was you |
| `devices without-tpm [allow\|refuse]` | The owner's: whether the team takes [PCs without a TPM](/docs/apps/windows/#without-a-tpm), and who has one |
| `add-device <server> <token> --owner <fp>` | Add this machine from a device that already has your account |
| `escrow on`, `escrow off` | Whether the owner can recover your own logins and folders |
| `sign-out` | This machine forgets your account |
| `sync` | Fetch changes from the server |

### Logins

| Command | What it does |
| --- | --- |
| `ls`, `ls --archived` | Logins in use, or archived ones |
| `add <name> [--folder F] [--username U]` | Add a login, asking for its password |
| `show <name>` | Print its password; `--notes`, `--description`, `--fields`, `--field <name>`, `--related` for the rest |
| `edit <name>` | A new password; or `--rename`, `--username`, `--url`, `--notes`, `--otp -`, `--field`, `--color`, `--icon`, `--sign-in`, `--related`… |
| `otp <name>` | The current one-time code |
| `history <name>`, `restore <name> <version>` | Earlier versions, and bringing one back |
| `mv <name> --to <folder>`, `mv <name> --own` | Move to another folder, or out of folders as your own |
| `archive <name> --reason …`, `unarchive <name>` | Archive or unarchive |
| `rm <name>…` | Delete for everyone who can open it (asks first) |
| `deleted`, `undelete <name>`, `purge <name>` | Recently deleted logins |
| `health`, `health ignore <name>`, `health unignore <name>` | Password Health |
| `to-change`, `to-change dismiss …` | Passwords someone who lost access could still know |
| `import <file.kdbx>`, `export <file.kdbx>` | From Passbolt, KeePass or KeePassXC; to an encrypted KeePass file |

### Your team

| Command | What it does |
| --- | --- |
| `invite <name>`, `invites` | Invite someone (owner), list or revoke unused invites |
| `users`, `approve <id> --fingerprint <fp>` | Everyone on the team; approve someone after comparing fingerprints (owner) |
| `remove-user <id>` | Remove someone from the team (owner, asks first) |
| `folder list`, `create`, `share`, `members`, `role`, `group-role`, `remove`, `leave`, `rename`, `move`, `archive`, `unarchive`, `delete` | Folders and who's in them |
| `share <name> <id>`, `unshare <name> <id>` | Share a single login, or take it back; `--group`, `--role`, `--also` |
| `group create`, `list`, `add`, `remove`, `manager`, `rename`, `leave`, `delete` | Groups |
| `recovery start <id>`, `status`, `approve <id> --fingerprint <fp>`, `cancel` | Help someone who lost everything recover (owner), or cancel one |
| `recover-with-help <server> <token> --owner <fp>` | Recover with the owner's help |

Roles are `view`, `edit` and `manage`; sharing gives `edit` unless you say otherwise.
