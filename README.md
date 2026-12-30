# Keystead

A self-hosted team password manager with native desktop apps. Keystead keeps the
simple, local-first design of the Unix [`pass`](https://www.passwordstore.org/) tool
and adds what teams need: sharing with people and groups, account recovery, and an
app for colleagues who never open a terminal.

**Status:** early setup. Nothing is usable yet.

## Layout

| Path | What it is |
| --- | --- |
| `crates/keystead-core` | Shared Rust library: data format, crypto, sync and search |
| `crates/keystead-server` | The server (`keystead-server`), one binary per organization |
| `crates/keystead-client` | The client side shared by the CLI and the apps: sign-in, sync, verification, actions |
| `crates/keystead-cli` | The command-line tool (`keystead`) with pass-style commands |
| `crates/keystead-ffi` | The core's bindings (UniFFI), linked into the Mac app (Swift) and the Windows app (C#) |
| `apps/macos` | The macOS app, with a main window and a menu bar icon (SwiftUI, Xcode project); see its [README](apps/macos/README.md) |
| `apps/windows` | The Windows app (WPF on .NET 10); see its [README](apps/windows/README.md) |
| `docs/format.md` | The data format and API spec (version 1 draft) |
| `prototypes/change-feed` | Prototype: the server's change feed on SQLite with 50 devices editing at once |
| `prototypes/secure-enclave` | Prototype: a Secure Enclave device key unlocking the account key |
| `prototypes/unlock-search` | Prototype: unlock and search speed for vaults of up to 100,000 items |

An Ubuntu app comes after macOS and Windows.

## Building

Requirements: Rust (stable, via rustup) and, for the macOS app, Xcode 16 or later.

```sh
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

Run the server. It listens on `127.0.0.1:8080` (set `KEYSTEAD_LISTEN` to change it) and
keeps its database in `./keystead-data` (set `KEYSTEAD_DATA`). On first start it prints a
one-time setup code, which works for a day; after that, restarting a server nobody has
claimed prints a new one. Whoever uses it, in the Mac app (Set up a new team) or with
`keystead setup`, becomes the team's **owner**: the one account that invites and approves
people, removes them from the team and makes groups. Running the server doesn't make you
the owner, and the server holds no key that opens anything.

```sh
cargo run -p keystead-server
curl http://127.0.0.1:8080/v1/health
```

Or run it in Docker. The image is small (about 57 MB), runs as a non-root user and keeps
its database in a named volume, so data survives restarts and rebuilds:

```sh
docker compose up -d              # build and start on 127.0.0.1:8080 (KEYSTEAD_PORT to change)
docker compose logs server        # shows the one-time setup code on first start
docker compose down               # stop; add -v to also delete the data
```

Each release publishes the image as `ghcr.io/elquimista/keystead-server` (see
[Releasing](#releasing)). To run it for your team on a server with a domain name and HTTPS,
see [`deploy/README.md`](deploy/README.md).

The API is specified in [`docs/format.md`](docs/format.md).

## Try it with the CLI

With the server running, use `KEYSTEAD_HOME` to keep two accounts apart in separate
terminals:

```sh
cargo build -p keystead-cli          # builds target/debug/keystead

# Alice: claim the server and invite Bob
export KEYSTEAD_HOME=/tmp/alice
keystead setup http://127.0.0.1:8080 <setup code> --name Alice
keystead invite Bob                  # prints the join command for Bob; it works once, for a week
                                     # (`keystead invites` lists and revokes unused ones)

# Bob, in another terminal
export KEYSTEAD_HOME=/tmp/bob
keystead join http://127.0.0.1:8080 <token> --owner <Alice's fingerprint> --key <key>

# Alice: her next sync approves Bob, as the invite's key proves his keys are his; then share
keystead users                       # syncs the list; Bob shows as approved
keystead folder create Production
keystead folder share Production 2
keystead add "AWS root" --folder Production --username root@example.com

# Alice: a login of her own, then share just that one with Bob
keystead add Bank
keystead share Bank 2

# Bob
keystead ls
keystead show "AWS root"             # the password; --notes or --description for those
keystead edit "AWS root"             # new password; or --rename, --username, --url, --description, --notes
keystead rm Bank                     # delete for everyone who can open it (asks first)
keystead rm Bank Mail VPN            # several at once
keystead mv "AWS root" --to Staging  # move to another folder; --own takes it out of folders
```

To move from Passbolt, export from it in the KDBX format (with a passphrase), then import
the file; a KeePass or KeePassXC file works the same way. Passbolt folders become folders
(nested ones named like "Engineering / Databases"), one-time codes come along, and other
fields, such as Passbolt's custom fields, become custom fields (into the notes with a
server older than 0.21.0). It shows what it would do and asks first; logins already here
are left out, so importing twice adds nothing:

```sh
keystead import passbolt-export.kdbx                          # asks for the export's passphrase
keystead import passbolt-export.kdbx --unfiled-folder Imported   # logins in no folder go here
```

New folders are yours alone until shared. Passbolt's sharing doesn't come with the export:
share the folders with your groups afterwards.

To keep a copy of your own, export every login you can open to a KeePass file, encrypted
with a passphrase of at least 12 characters (Argon2id over 128 MiB per guess). Folders
become groups, and one-time codes and custom fields come along; KeePassXC and KeePass open
it, and `import` reads it back. Only you can read the new file, and it never overwrites one:

```sh
keystead export keystead-backup.kdbx   # asks for a passphrase, twice
```

A deleted login can be brought back for 30 days (needs a 0.9.0 server):

```sh
keystead deleted                     # what was deleted, by whom, and until when it's kept
keystead undelete Bank               # bring it back, for everyone who had it
keystead purge Bank                  # delete it for good now (asks first)
```

For sites that ask for a one-time code, keep its setup with the login: the `otpauth://`
link from the site's QR code, or the setup key it shows for typing in (needs a 0.6.0
server).

```sh
keystead edit GitHub --otp -    # asks for the setup key or otpauth:// link; --no-otp removes it
keystead otp GitHub                               # the current code
```

A login can also keep fields of its own, such as a PIN or a recovery code, each as hidden
as the password (needs a 0.21.0 server):

```sh
keystead edit Bank --field PIN       # asks for the value, hidden; give --field again for more
keystead show Bank --fields          # their names
keystead show Bank --field PIN       # one's value
keystead edit Bank --remove-field PIN
```

Where a login calls its password something else, such as a passcode or a PIN, it can say
so (needs a 0.25.0 server; apps before 0.25.0 skip such logins, saying a newer Keystead
saved them):

```sh
keystead edit "Backup disk" --password-name Passphrase
keystead edit "Backup disk" --password-name ""    # "Password" again
```

A login's tile, in the apps, can have a colour and a symbol or emoji of its own (needs a
0.26.0 server; apps before 0.26.0 skip such logins):

```sh
keystead edit "Production DB" --color indigo --icon database
keystead edit Starlink --icon 🛰️
keystead edit "Production DB" --color "" --icon ""   # its letter on the automatic colour
keystead edit GitHub --website-icon     # github.com's icon, fetched from github.com once and kept (0.27.0 server)
```

A login that signs in without a password, with a code or link sent by email or with an account
elsewhere such as Sign in with Google, can say so instead of keeping an empty password,
and link the login that holds that mailbox or account (needs a 0.27.0 server; apps before
0.27.0 skip such logins):

```sh
keystead add "Design tool" --username ops@example.com --sign-in google --sign-in-login "Ops Google account"
keystead edit "Issue tracker" --sign-in email     # a code or link sent to its username
keystead edit Wiki --sign-in Okta                 # any other account, by name
keystead edit Wiki --sign-in "" --password        # back to a password
keystead show "Design tool"                       # says how it signs in, as it has no password
```

A login whose account is no longer in use, closed or blocked by its admin, can be archived
rather than deleted: it's kept as it is for everyone who has it, out of `ls` and the apps'
lists (needs a 0.27.0 server; apps before 0.27.0 skip archived logins):

```sh
keystead archive "Old CRM" --reason "Account closed"
keystead ls --archived                  # archived logins, with when and why
keystead unarchive "Old CRM"
```

A whole folder can be archived, with its logins and the folders inside it: the apps then
show it in Archive rather than among the folders in use. Archiving logins one at a time
doesn't move their folder. Logins already archived on their own keep when and why, and stay
archived when the folder comes back (managers):

```sh
keystead folder archive "Old Agency" --reason "Contract ended"
keystead folder list                    # "Old Agency (archived)"
keystead folder unarchive "Old Agency"
```

A login can link other logins it goes with, each with a label: the VoIP account its phone
number is on, or the mailbox its recovery email is. The other login lists what links to
it, so it's clear what depends on it before it's closed (needs a 0.27.0 server; apps before
0.27.0 skip such logins):

```sh
keystead edit Bank --related "VoIP line=Phone number"   # add one, or give it a new label
keystead edit Bank --unrelate "VoIP line"
keystead show Bank --related                            # VoIP line (Phone number)
keystead show "VoIP line" --linked-from                 # Bank (Phone number)
```

The server keeps each login's last 10 earlier versions (needs a 0.7.0 server), for its
editors and managers:

```sh
keystead history Bank                # versions, who saved each, when, and what changed
keystead history Bank --show 3       # version 3's password
keystead restore Bank 3              # bring version 3 back, as a new version
```

Everyone who can open a folder or a login has a role: `view`, `edit` or `manage`.
Managers share (`--role`, edit by default), change roles and remove people; removing
someone from a folder gives it a new key, so they can't read what's saved afterwards.

```sh
keystead folder share Production 3 --role view
keystead folder members Production   # who is in it, with roles
keystead folder role Production 3 edit
keystead folder remove Production 3  # takes them out and changes the folder's key
keystead folder leave Production
keystead folder create Databases --inside Production   # "Production / Databases", shared like Production
keystead folder create Keys --inside Production --private
keystead folder rename Production Prod   # and the folders inside it you manage
keystead folder delete Old               # its logins go to your Recently Deleted (asks first)
keystead folder delete Old --with-inside # and the folders inside it you manage
keystead folder delete Old Staging       # several at once
keystead unshare Bank 2              # take away someone's copy of one login
keystead remove-user 3               # owner: remove someone from the team (asks first)
```

A login added without `--folder` is yours alone until you share it. `keystead share`
shares one login, from a folder or not, without the rest of its folder; `--also` shares
more at once (`keystead share Bank 2 --also Mail --also VPN`), leaving any you don't
manage, or that they already have, as they are.

New keys protect what's saved after someone loses access, but not passwords they already
saw. Keystead keeps a list of those for everyone who can change them, until a new password
is saved (needs a 0.5.0 server):

```sh
keystead to-change                       # who lost access, and which passwords they could see
keystead edit "AWS root"                 # a new password takes it off the list
keystead to-change dismiss Bank          # keep a password as it is
keystead to-change dismiss --user 3      # everything user 3 could see, if they only moved teams
```

Password health lists the logins you can change whose password is weak, used for other
logins too, or unchanged for over a year (old ones need a 0.13.0 server). It's worked out
on your machine; nothing about the passwords is kept. A finding you can't do anything
about, such as a PIN that can only be six digits, can be ignored: it's listed apart from
then on, on each of your devices (with a 0.24.0 server; an older one keeps it on that
device), and a new kind of problem with that password still shows:

```sh
keystead health
keystead health ignore "Emulator PIN"     # stop warning about what's wrong with it now
keystead health unignore "Emulator PIN"   # warn about it again
```

Groups share folders and logins with several people at once, and people added later get
them too. The owner makes groups; a group's managers add and remove people. Taking
someone out gives the group, and the folders shared with it, new keys.

```sh
keystead group create Engineering 2 3   # owner: a group with Bob and Carol, Alice managing
keystead group list
keystead folder share Production --group Engineering --role edit
keystead share Bank --group Engineering --role view
keystead group add Engineering 4
keystead group remove Engineering 3     # takes Carol out; new keys for the group and its folders
keystead group manager Engineering 2    # Bob can add and remove people too (--remove undoes it)
keystead group rename Engineering Platform
keystead folder group-role Production Platform view
keystead folder remove Production --group Platform
keystead unshare Bank --group Platform
keystead group leave Platform
keystead group delete Platform          # everyone loses what only it gave them (asks first)
```

To use the account on another machine too, add it from one that has it (needs a 0.8.0
server). The new machine shows a code; typing it on the old one sends the account across,
sealed so only the new machine can open it:

```sh
keystead devices add                 # Alice: prints a line for the new machine, then asks for its code
keystead add-device http://127.0.0.1:8080 <token> --owner <owner's fingerprint>  # on the new machine
```

Each account has a recovery kit: its secret as 24 words, to bring it back on a new device.

```sh
keystead recovery-kit                # Alice: show the words, server and fingerprints
keystead recover http://127.0.0.1:8080 --owner <owner's fingerprint>  # on a new device
keystead recover http://127.0.0.1:8080  # the owner can leave out --owner
keystead devices                     # list this account's devices
keystead devices remove <device id>  # lock out a lost one
keystead devices rename <device id> <name>  # rename one, this machine or another (0.46.0 server)
keystead devices without-tpm         # the owner: whether the team takes PCs without a TPM (0.55.0 server)
keystead devices without-tpm allow   # take them; refuse stops it, keeping those already added
keystead sign-out                    # this machine forgets the account (asks first)
```

If someone may have seen your kit, change it (needs a 0.40.0 server): you get new words,
and from the start the old ones add no device. A member reads the new fingerprint to the
owner, who approves it as for a recovery; the owner's own change takes effect after 72
hours, which any of the owner's devices can cancel meanwhile. Either way, until it's done
only the device that started it makes changes for the account, and then the account's
other devices are signed out. Kits and lines made before still work after the owner's
change: apps follow the owner's keys from the old fingerprint.

```sh
keystead recovery-kit --change       # start, or show the change waiting, with the new words
keystead recovery approve <user id> --fingerprint <fingerprint>  # the owner
keystead sync                        # the device that started it moves to the new kit
keystead recovery-kit --cancel       # stop it, from any of the account's devices
```

Lost every device and the recovery kit too? The owner can help you back in with new keys
(needs a 0.13.0 server). Once the owner approves them, what's shared with you comes back as
everyone's apps sync. Your own logins, and the folders only you are in, come back only if
you turned on escrow beforehand, which lets the owner open them. Turning escrow off later
stops new copies, but can't take back what the owner may already have opened:

```sh
keystead escrow on                   # Bob, beforehand: let the owner recover his own logins and folders
keystead recovery start 2            # Alice: prints a line to send Bob (--sign-out-devices: his devices stop working now)
keystead recover-with-help http://127.0.0.1:8080 <token> --owner <owner's fingerprint>  # Bob, on a new machine: shows his new fingerprint and waits; if it stops, run it again
keystead recovery approve 2 --fingerprint <Bob's new fingerprint>  # Alice, after he reads it out
keystead recovery cancel             # Bob, on a device he still has, if he didn't ask for it
```

The CLI keeps the shared `profile.json` (the same format the Mac app uses) and
`device.json`. On a Mac its keys, the account secret and this machine's sign-in key, are in
your login Keychain under "Keystead CLI", and `device.json` only names the item; keys from
an older CLI move there the next time you run a command. The first run of a newly built
`keystead` may ask to use them: choose Always Allow. Elsewhere the keys are in
`$KEYSTEAD_HOME/device.json`, readable only by you but not encrypted.

Build the macOS app (signing is covered in [apps/macos/README.md](apps/macos/README.md)):

```sh
cd apps/macos
scripts/build-core.sh       # once after cloning; Xcode keeps it up to date afterwards
open Keystead.xcodeproj
```

If you installed rustup with Homebrew, `cargo` isn't on your PATH by default. Add
`/opt/homebrew/opt/rustup/bin` to it, for example in `~/.zshrc`:

```sh
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
```

## Releasing

### One version for everything

The server, the CLI and the apps share one version number and one tag, `v<version>`. A
release that changes only the Mac app, or only the server, still takes the next version, and
the release workflow publishes the server image under it either way. The image may then be
the same as the previous release's; the release notes say so, and updating the server is
optional.

Versions follow semantic versioning: from here on, the patch number for fixes (0.3.1) and
the minor number for new features or format changes (0.4.0). Before 1.0, a minor release may need the server
updated first; the release notes and `deploy/README.md` say so when it does.

### Keeping apps and servers compatible

Matching versions aren't what keeps the parts working together; each side checks what the
other can do:

- **A new app works with an older server.** It checks before using anything newer (the
  `item_format` from `/v1/health`, or a 404 from an endpoint the server doesn't have yet),
  then explains what to update instead of failing. Signing out against a 0.2.0 server, for
  example, still wipes the Mac and says the server couldn't be told.
- **A new server keeps older apps working**, or the release notes say which ones need
  updating and why, as 0.2.0 did for the login format.

Separate versions per part (`server-v…`, `mac-v…`) are worth it only once parts ship on
very different schedules; until then they'd add a compatibility table to keep up to date.

### Release checklist

1. Bump the version in all three places:
   - `version` in the root `Cargo.toml`;
   - `MARKETING_VERSION` in `apps/macos/Config/Base.xcconfig`, plus 1 on
     `CURRENT_PROJECT_VERSION` (the build number);
   - `KEYSTEAD_VERSION` in `deploy/.env.example`.
2. Run `cargo clean`, then the checks (`cargo fmt --all --check`, `cargo clippy --workspace
   --all-targets -- -D warnings`, `cargo test --workspace`), which also update `Cargo.lock`.
   Cleaning costs little here: the new version makes every Keystead crate build afresh
   anyway, and Cargo never deletes what it built for the old one, so without it `target/`
   keeps a full set of copies per release (about 200 GB after the first 30 or so). The Mac
   app's core library is in `apps/macos/Frameworks`, so the app still builds.
3. If whoever runs the server must do something when updating, such as updating the
   server before the apps, add it to the Updating section of `deploy/README.md`.
4. Add a `## 0.2.1` section at the top of [`CHANGELOG.md`](CHANGELOG.md): what changed in
   the server and in the apps, and whether the server has to be updated first. It becomes
   the top of the tag's GitHub release.
5. Commit as "Release 0.2.1", then tag and push:

   ```sh
   git tag -a v0.2.1 -m "Keystead 0.2.1"
   git push origin main v0.2.1
   ```

The tag must be on `main` and match the version in all three files, a final release needs
its section in `CHANGELOG.md` (the workflow checks these), and CI (the Rust checks, the
dependency check and the server image) must pass on the tagged commit. Files already on the
tag's GitHub release are never replaced; delete one there first to replace it on purpose. The
[release workflow](.github/workflows/release.yml) then:

- publishes `ghcr.io/elquimista/keystead-server` for `linux/amd64` and `linux/arm64`,
  tagged `0.2.1`, `0.2` and `latest`. Pre-releases such as `v0.3.0-rc.1` get only their own
  tag;
- makes the tag's GitHub release, if there isn't one yet: the version's notes from
  `CHANGELOG.md`, then how to install each app. A release made by hand before keeps its
  notes. A pre-release's GitHub release is marked as one;
- builds the Mac app on the tagged commit with the [macOS workflow](.github/workflows/macos.yml),
  checks it's the tag's version and runs on Apple silicon and Intel, and attaches
  `Keystead-0.2.1-macos.zip` and its SHA-256 checksum to the release, with
  `updates-macos.xml`, the feed the Mac app's updates read, signed (see Signing updates);
- builds the Windows app on the tagged commit with the
  [Windows workflow](.github/workflows/windows.yml), on an x64 and an ARM64 runner, checks
  each starts and is the tag's version, and attaches the installers,
  `Keystead-0.2.1-windows-x64-setup.exe` and `Keystead-0.2.1-windows-arm64-setup.exe`, and
  the portable `Keystead-0.2.1-windows-x64.zip` and `Keystead-0.2.1-windows-arm64.zip`, with
  their checksums, to the release, with `updates-windows-x64.json` and
  `updates-windows-arm64.json`, the signed feeds each processor's Windows app reads;
- once both apps are on the release, builds the website from the tagged commit, checks its
  links and publishes it to Cloudflare Pages, so its version, file names and docs match what
  the Download buttons get. Not for a pre-release, or once a newer release is out; setup in
  [`site/README.md`](site/README.md#publishing-on-cloudflare-pages).

Each zip's and installer's build provenance is recorded, so `gh attestation verify Keystead-0.2.1-macos.zip --repo
elquimista/keystead` shows this workflow built it from the tag.

The image doesn't wait for the apps, and the apps don't wait for each other: GitHub's macOS
runners can queue for a long time (you can use [your own Mac](#building-the-mac-app-on-your-own-mac)
instead). If an app's job fails or never gets a runner, use
**Re-run failed jobs** on the run; the image and the other app are unaffected, and the app
is attached when it succeeds. Each app's updates offer a release only once its feed is
there; apps before 0.52.0, which only point at the release's page, once its zip is.

After the first release, GitHub may list the image as private: on the repository's
**Packages** entry, open **Package settings** and change the visibility to public, so
servers can pull it without logging in.

### Signing updates

From 0.52.0 the apps install updates themselves, but only a release whose feed is signed
with the release key: an Ed25519 key, as Sparkle's EdDSA, whose public half is built into
each app (`KEYSTEAD_UPDATE_KEY` in `apps/macos/Config/Base.xcconfig`, `RELEASE_KEY` in
`crates/keystead-client/src/updates.rs`). The feed lists each file's signature (the Mac zip)
or SHA-256 (the Windows installers and zips), and the version, so neither a changed file nor
an older release's feed is installed. Its private half is in the owner's login keychain,
made with Sparkle's `generate_keys --account keystead`, and in the `release` environment's
`UPDATE_SIGNING_KEY` secret, which the macOS and Windows workflows sign with: the Mac zip and
its feed with Sparkle's `sign_update` (`apps/macos/scripts/write-update-feed.sh`), each
Windows feed with `cargo run -p keystead-client --example sign_update_feed`. Each checks first
that the key's public half is the one built in, so a wrong secret stops the release rather
than publishing feeds no app takes; without the secret, the apps' jobs stop with an error and
nothing is attached. The Windows jobs use the `release` environment for that, as the Mac
app's does for its certificate, so approving a release lets them all run.

Once, on the owner's Mac:

1. Copy the key from the keychain (macOS may ask to allow it); `generate_keys` is in the
   `bin` folder of Sparkle's release, `Sparkle-2.11.0.tar.xz`:

   ```sh
   ./bin/generate_keys --account keystead -x /dev/stdout | pbcopy
   ```

2. On GitHub, in the repository's **Settings** › **Environments** › **release**, add the
   environment secret `UPDATE_SIGNING_KEY` and paste it.
3. Clear the clipboard: `pbcopy < /dev/null`.

After a release, `cargo test -p keystead-client updates -- --ignored` reads its Windows feeds
as the apps do and checks their signatures.

Keep a copy of the key somewhere safe, as a password manager's secure note: without it, no
app takes another update until everyone installs one by hand with a new key built in, and
anyone with it can make updates the apps would install.

### Publishing the Mac app

The macOS workflow signs the app it attaches with the owner's Apple Development
certificate, from the secrets of the `release` environment, with a secure timestamp. Every version is then
recognised as the same app, so macOS lets an update into the data the last one left, and
the signature stays valid after the certificate expires. Without the secrets, the Mac
app's job stops with an error and nothing is attached; the server image is unaffected.

Once, and again whenever the certificate is renewed (it lasts a year):

1. In Keychain Access, under **login** › **My Certificates**, right-click
   **Apple Development: …** and choose **Export**. Save it as a `.p12` with a strong
   password.
2. Copy it as text:

   ```sh
   base64 -i ~/Desktop/Certificates.p12 | pbcopy
   ```

3. On GitHub, in the repository's **Settings** › **Environments** › **release**, add two
   environment secrets: `MACOS_CERTIFICATE_P12` (the text you copied) and
   `MACOS_CERTIFICATE_PASSWORD` (the export password). The team comes from the
   certificate.
4. Delete the `.p12`.

The `release` environment is set, under **Deployment branches and tags**, to tags matching
`v*` only, so the certificate exists just for release runs: a workflow on any other branch
can't read it, whoever wrote it. Keep the two secrets there and not among the repository's
own secrets, which any workflow can read.

The workflow builds and tests the app first, signed ad hoc, so the certificate isn't on
the runner while code from the app's Rust and Swift dependencies runs. Only then does one
step put it in a keychain of its own, with a random password, its key imported so it can't
be exported again; codesign signs the app as Xcode does on the owner's Mac, with a secure
timestamp, and the keychain is deleted as the step ends.

The workflows run other people's actions with that certificate and the right to publish.
Each is pinned to an exact commit (`uses: owner/action@<commit> # v1.2.3`), not to a label
like `@v4` that its owner could move to other code. To update one, change the commit and
the version in its comment together, after a look at what changed. A release builds the
Mac app without the build cache, so what's signed comes from the tagged commit alone.

The app still isn't notarized, so macOS asks people to choose **Open Anyway** in System
Settings › Privacy & Security for each new version, and Apple means Apple Development
certificates for development rather than for handing apps out. That's fine for a few
testers, not for rolling out to a team: notarizing needs a Developer ID certificate (the
paid Apple Developer Program), then the same secrets for it plus notarization credentials,
for the macOS workflow to sign, notarize and staple with (see
[apps/macos/README.md](apps/macos/README.md)).

### Building the Mac app on your own Mac

GitHub's macOS runners can queue for a long time. The repository variable `MACOS_RUNNER`
picks what builds the Mac app instead, on releases and when the macOS workflow is run by
hand:

- **To use your own**, in the repository's **Settings** › **Secrets and variables** ›
  **Actions** › **Variables**, add `MACOS_RUNNER` with the label of your runner, such as
  `keystead-mac`. It has to be a repository variable: one in the `release` environment is
  read too late to choose the runner.
- **To go back to GitHub's**, delete it.

Set it before you tag: GitHub doesn't say whether running a job again reads it afresh. If
no runner with that label is online, the job waits for one, for up to 24 hours. Pull requests
are always built on GitHub's runner.

The Mac needs Xcode and Rust (rustup's or Homebrew's `rustup`; the job finds either, on the
PATH or not). The app is built with the same Xcode there as on GitHub's runner, 26.3, as that
decides whether it takes on macOS 26's new look: `XCODE` in the
[macOS workflow](.github/workflows/macos.yml) says which. Install it in `/Applications`, under
any name. A Mac with only another Xcode 26 builds with that and warns; one without any stops
the job. The job's log says which it used. To add the Mac, open **Settings**
› **Actions** › **Runners** › **New self-hosted runner** and follow the steps there, with
`--labels keystead-mac --ephemeral` after `./config.sh …`: it then takes one job and is
removed.

**This repository is public, so take care.** GitHub advises against runners of your own on
public repositories: a pull request can change the workflow to ask for yours by its label,
and then runs its code on that Mac. So:

- under **Settings** › **Actions** › **General**, choose **Require approval for all external
  contributors**, and read what a pull request changes in `.github` before approving it;
- have the runner online only while a release needs it;
- best, run it in a virtual machine made for it, with none of your own files or accounts. The
  signing certificate and the update key are there while a release is signed.

The build provenance of a release says which workflow and tag the app came from, not whose
Mac built it.

### Publishing the Windows app

The Windows app isn't signed yet: there's no Windows code-signing certificate. Windows
SmartScreen then says it protected the PC the first time each version opens, until someone
chooses **More info** › **Run anyway**, as the release notes explain. Signing needs a
code-signing certificate, from a certificate authority or Microsoft's own signing service,
and a signing step in the Windows workflow, kept to tag runs as the Mac app's certificate
is. Signed builds also start with fewer warnings as the certificate gains SmartScreen's
trust.

The workflow builds each zip and installer with `apps/windows/scripts/package.ps1`, which
anyone can run on a Windows PC with Inno Setup to make the same for that kind of processor
(see [apps/windows/README.md](apps/windows/README.md)); it installs Inno Setup, a version
pinned by its SHA-256, from Inno Setup's own GitHub releases. Running the Windows workflow by
hand from the Actions tab keeps them for a week, to try a build before a release.

## License

Not chosen yet.
