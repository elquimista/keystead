# Keystead data format (draft)

This is the format the server, the CLI and the apps agree on. `crates/keystead-core` is
its reference implementation; change the two together. The server stores and relays
only the encrypted forms described here and never holds a key that can open them.

## Who's who

- The **team owner** (or just "the owner") is the server's first user, who claimed it with
  the setup code. There's one per server. They invite and approve everyone (see
  Directory), remove people from the team and make groups. Whoever runs the server isn't
  a role: unless they're also the owner, they hold no keys.
- An **item's owner** (its `owner` field) is the person who made an item outside folders.
  Apps show it as "Shared by" and "Made it", so it's never confused with the team owner.
- **Managers** run a group or a folder; folders and items give people and groups a
  **role** (see Roles).

## Encoding

- Messages are JSON over HTTPS, under `/v1`.
- Bytes (keys, nonces, ciphertexts, signatures) are **unpadded base64url** strings.
- Folder, item and device ids are random UUIDs (version 4) chosen by the client, so
  things can be created and encrypted offline. User ids are integers from the server.
- Integers inside signed or bound data are big-endian: user ids as 8-byte signed,
  versions as 8-byte unsigned.

### Transcripts

Everything signed, and all associated data for encryption, is built as a *transcript*:
a domain string followed by fields, each prefixed with its length as a 4-byte
big-endian number. The prefixes mean different splits of the same bytes never collide
(an absent field is an empty one), and the domain strings (each ending in a version like
`/v1`) mean a signature for one purpose can't be reused for another.

```
transcript(domain, f1, f2, …) = len(domain) ‖ domain ‖ len(f1) ‖ f1 ‖ len(f2) ‖ f2 ‖ …
```

## Keys

| Key | What it is | Where it lives |
| --- | --- | --- |
| Account secret | 32 random bytes per user | On each device, wrapped by that device's hardware key; the CLI keeps it in the login Keychain on a Mac, elsewhere in a file only the user can read |
| Account encryption key | X25519, derived from the secret | Derived in memory at unlock |
| Account signing key | Ed25519, derived from the secret | Derived in memory at unlock |
| Account personal key | 32 bytes, derived from the secret | Derived in memory at unlock |
| Folder key | 32 random bytes per folder, replaced after someone loses access | Wrapped for each member's account encryption key and each group's key; each older key sealed with the next |
| Item key | 32 random bytes per item version | With the item: sealed with its folder key or its owner's personal key, and wrapped for each person and group it's shared with |
| Group secret | 32 random bytes per group, replaced after someone leaves | Wrapped for each member's account encryption key; each older secret sealed with the next |
| Group keys | An X25519 key and a chain key, derived from the group secret | Derived in memory; the public key is in the group's signed entry |
| Device key | Signs the device in to the server | Secure Enclave, TPM, or (CLI) with the account secret |
| Recovery kit | The account secret as 24 words | On paper, with the user |

**Deriving account keys.** HKDF-SHA256 with no salt, input = the account secret:

- `info = "keystead/account/encryption/v1"` gives 32 bytes, fed to HPKE `DeriveKeyPair`
  for DHKEM(X25519, HKDF-SHA256).
- `info = "keystead/account/signing/v1"` gives the 32-byte Ed25519 seed.
- `info = "keystead/account/personal/v1"` gives the personal key, an XChaCha20-Poly1305
  key only this account can make. It seals the keys of the account's own items outside
  folders, so opening those costs no public-key operation, and the account's personal
  settings (see Personal settings).
- `info = "keystead/account/invites/v1"` gives the invite seed, from which the owner's app
  makes each invite's key (0.18.0 and later; see Approving with an invite's key).

**Fingerprint.** `SHA-256("keystead/fingerprint/v1" ‖ encryption public key ‖ signing
public key)`, first 16 bytes (128 bits), written as eight groups of four hex digits
(`3f2a-9c1e-5b7d-4e8a-9c21-07bd-e14f-6a30`). People compare it to confirm a key belongs to
who they think. Before 0.20.0 it was the first 10 bytes, the first five of those groups;
where someone gives a fingerprint (typed in, read out, on an invite or new-device line or a
Recovery Kit), those five groups alone still match, as strong as they were, and one given
in full must match in full. Spacing, dashes and case don't count.

### Wrapped keys

Every wrapped key says how it was wrapped:

```json
{ "scheme": "hpke-x25519-sha256-chacha20poly1305",
  "encapsulated_key": "…", "ciphertext": "…" }
```

| Scheme | Construction | Used for |
| --- | --- | --- |
| `hpke-x25519-sha256-chacha20poly1305` | HPKE (RFC 9180) base mode: DHKEM(X25519, HKDF-SHA256), HKDF-SHA256, ChaCha20-Poly1305 | Folder and item keys wrapped for account or group keys; group secrets wrapped for account keys |
| `hpke-p256-sha256-aes256gcm` | HPKE base mode: DHKEM(P-256, HKDF-SHA256), HKDF-SHA256, AES-256-GCM | The account secret wrapped for a macOS Secure Enclave key (Swift side) |
| `windows-hello-hkdf-sha256-xchacha20poly1305` | A key from a Windows Hello signature with HKDF-SHA256, then XChaCha20-Poly1305; `encapsulated_key` is the 24-byte nonce | The account secret wrapped on Windows (see below) |

Unknown schemes are rejected, never guessed. New platforms add new schemes; existing
data stays readable.

**Folder keys** use `info = "keystead/folder-key/v1"` and associated data = the
folder id's 16 bytes, so a wrapped key can't be moved to another folder.

**Item keys** shared with a person directly use `info = "keystead/item-key/v1"` and
associated data = the item id's 16 bytes.

Folder and item keys shared with a **group** are wrapped the same way, for the group's
public key instead of a person's.

**Group secrets** use `info = "keystead/group-secret/v1"` and associated data =
`transcript("keystead/group-secret/v1", group id, generation)`, so a wrapped secret can't
pass for another group's or another generation's.

**The account secret on a Mac** is wrapped for the device's Secure Enclave key with
`hpke-p256-sha256-aes256gcm`, `info = "keystead/account-secret/v1"` and no associated
data. It stays on that Mac, next to the Secure Enclave key's handle; the handle only works
in that Mac's Secure Enclave, after Touch ID or the Mac password. A Mac set to unlock with
a Keystead password instead (0.22.0 and later) wraps it the same way twice: to a key only
Touch ID opens, and to one only that password opens, Apple's application password, which
the Secure Enclave checks; the key the Mac password opened is forgotten. Next to it, each
key wraps the random secret that opens the Mac's sign-in key, with
`info = "keystead/sign-in-key-secret/v1"` (see A new sign-in key).

**The account secret on Windows** is wrapped with
`windows-hello-hkdf-sha256-xchacha20poly1305`. The PC keeps a Windows Hello key
(`KeyCredentialManager`), RSA with PKCS#1 v1.5 signatures, which are the same for the same
message every time, and 32 random bytes, the challenge, made when it's set up. Windows
Hello signs the challenge after the person's PIN, face or fingerprint; the wrapping key is
HKDF-SHA256 with the signature as input, the challenge as salt and
`info = "keystead/windows-hello-unlock/v1"`, 32 bytes. The secret is sealed with it in
XChaCha20-Poly1305, with a random nonce and associated data =
`transcript("keystead/account-secret/v1", public key)`, the Windows Hello key's public key
as Windows gives it, so it opens only with that key. The wrapped secret, the challenge and
the public key stay on that PC; the signature is never stored. Resetting Windows Hello
("I forgot my PIN") deletes the key, and the PC goes through adding a new device again.
`keystead-core` has a known answer for it (`windows_hello_wrapping_matches_its_known_answer`).

**For a Keystead password on Windows** (0.44.0 and later), the account secret is also
wrapped, or only wrapped on a PC without Windows Hello, with
`windows-password-hkdf-sha256-xchacha20poly1305`: the same construction, with
`info = "keystead/windows-password-unlock/v1"`, and the signature of another key: RSA-2048
in the PC's TPM, made through Windows' Platform Crypto Provider with the password as its
usage authorisation, so the TPM checks the password itself and its dictionary-attack
protection stops guessing. It signs the same challenge (PKCS#1 v1.5, SHA-256) only with the
password, and its public key (SubjectPublicKeyInfo) is the associated data's. The password
is never stored, nor anything made from it. Neither wrapping opens as the other. While a
change of the Recovery Kit started on that PC waits, its new secret is wrapped both ways
too. `keystead-core` has a known answer for it
(`windows_password_wrapping_matches_its_known_answer`).

### Keys without a security chip

(0.55.0 and later; `software_devices` in `GET /v1/health`.) A PC without a TPM that can make
the keys above keeps the account secret and its sign-in key, an Ed25519 one, sealed for a
Keystead password alone. Nothing stops someone with a copy of the PC's disk from trying
passwords: that's what a TPM is for. So the password is longer, each try is made costly, and
the team's owner decides whether such devices may join at all.

- **The password** has at least 15 characters (NIST SP 800-63B-4's minimum for a password on
  its own), counted as Unicode characters, and zxcvbn scores it 4 of 4. Apps suggest one of
  five words picked at random from BIP 39's list, joined with hyphens (55 bits). Windows Hello
  isn't offered: without a TPM its PIN could be guessed the same way, and it's short.
- **The scheme**, `argon2id-hkdf-sha256-xchacha20poly1305`: Argon2id (RFC 9106, version 1.3)
  turns the password, as UTF-8, and a random 32-byte salt into 32 bytes. HKDF-SHA256 with
  those as input, the same salt and `info` = the part's context makes a key for each part,
  sealed with it in XChaCha20-Poly1305 with a random nonce and associated data = the same
  context, `transcript("keystead/software-keys/v1", part, memory in KiB, passes, lanes, salt)`,
  the three numbers as 4 bytes each, big endian. The parts are `sign-in-key`,
  `account-secret` and `new-account-secret`, 32 bytes each. No part opens as another, or with
  another cost than it was sealed with.
- **The cost** is kept beside them: 256 MiB, 3 passes and 4 lanes. Readers take 64 MiB to
  2 GiB, 1 to 32 passes and 1 to 16 lanes, and refuse anything else before starting.
- **On disk** it's one JSON object: `{"scheme", "cost": {"memory_kib", "passes", "lanes"},
  "salt", "sign_in_key", "account_secret", "new_account_secret"}`, each part
  `{"nonce", "ciphertext"}`. `new_account_secret` is there while a change of the Recovery Kit
  started on that device waits. Once it's done, `account_secret` is left out and the new one
  is the account's, as that happens without the password being asked; the next time the
  password seals them, it's `account_secret` again. If the change ends undone, the new one goes.
- **Changing the password** opens them with the old one and seals them again with a new salt.

`keystead-core` has a known answer for it (`sealed_keys_match_their_known_answer`).

**What the server knows.** A device being added says where its keys are kept in
`key_storage`: `hardware` (a Secure Enclave or TPM) or `password` (as here); the command line
and older apps leave it out. It's in `SetupRequest`, `AcceptInviteRequest`, `RecoverRequest`
and `ClaimRecoveryRequest`, and `DeviceInfo` lists it. The server answers 403 for a
`password` device unless the team takes them: off at first, on when the team is set up from
such a device, and the owner's to change with `PUT /v1/software-devices`. The owner's own
account can always be recovered on one, as nobody else could allow it for them. Turning it
off keeps devices added already. It's a rule for honest apps: the server can't check where a key
is kept, so a changed app could claim otherwise. `Health.software_devices` says whether the
team takes them, before anything is set up; older servers leave it out, and apps then ask for
the server to be updated rather than adding a device it wouldn't know to mark.

### Recovery kit

The recovery kit is the account secret written as words, so a user can bring their account
back on a new device when every device they had is gone:

- **The words** are the BIP 39 English mnemonic of the 32-byte secret: 24 words, the last of
  which also carries a checksum. Kits show them in six rows of four, numbered across the
  rows. Readers take exactly the 24 words, in order, separated by spaces or line breaks;
  capitals read as lowercase. Anything else, such as numbers or punctuation, is refused, as
  is a word that isn't on the list or a checksum that doesn't match.
- **Alongside the words** the kit shows the server address and the owner's fingerprint. A
  recovering device needs the fingerprint to check the owner, just as an invite carries it.
- The kit is printed or written down and kept offline. Apps only show it after the user
  unlocks with their device key, and never store it.

### Device keys and sign-in

A device registers a public key with one of these schemes:

| Scheme | Key encoding | Signature encoding | Used by |
| --- | --- | --- | --- |
| `ed25519` | 32 bytes | 64 bytes | CLI; Windows without a TPM (see Keys without a security chip) |
| `ecdsa-p256-sha256` | SEC1 (65-byte uncompressed) | raw r ‖ s, 64 bytes | macOS Secure Enclave; Windows TPM (Platform Crypto Provider) |

To sign in, the device asks for a random challenge and signs
`transcript("keystead/sign-in/v1", device id, challenge)`. The server answers with a
short-lived bearer token (15 minutes).

Before a session ends, the device can swap it for a fresh one without its key
(`POST /v1/sign-in/renew`). A Mac's key needs Touch ID or the Mac's password for every
use, so renewing lets it ask only when it unlocks; when it would have to sign in again
while unlocked, the Mac app locks instead of asking, unless the key opens with a secret
of its own (see A new sign-in key), which the app keeps in memory while unlocked.
Clients renew once half the session has passed, and sign in again only when it has ended
or the server has forgotten it (after a restart). The old session still ends when it
would have. Sessions renew for up to 24 hours after the device signed in with its key,
so a copied token can't be kept alive for good; after that the server answers 403, and
the device uses the session until it ends, then signs in with its key. Older servers
answer 404, and the device signs in each time instead.

**A new sign-in key** (0.22.0 and later): a device signed in can register another key in
place of its own with `PUT /v1/devices/key`, `{"device_key", "signature"}`, where the
signature is the account signing key's over
`transcript("keystead/device-key/v1", user id (8 bytes), device id, scheme, key)`. A session
token alone, which whoever holds it could use, can't swap in a key of its own; the account
can. The server answers 403 for a signature that doesn't match, and keeps the device's
sessions. The Mac app does this when it starts unlocking with a Keystead password: its new
Secure Enclave key opens only with a random secret wrapped next to the account secret, so
whatever unlocks the Mac opens the sign-in key too, and signing in never asks for the Mac
password.

A device has at most eight sessions at a time, and four challenges waiting; one more ends
or drops its oldest (0.16.0 and later). An app has two sessions while it renews, and each
command-line command signs in for its own, so this is only met by a device that signs in
or renews over and over. The same goes for an account's recovery challenges (see below).

An account can have several devices. Each has an optional name, like "Ana's MacBook Pro",
and the time it was added. A signed-in device can list the account's devices and remove the
others; a removed device's sessions end at once.

**Renaming a device** (0.46.0 and later; `"device_names": true` in `GET /v1/health`): any of
the account's signed-in devices can rename any of them, itself too, with
`PUT /v1/devices/{id}/name`, `{"name"}`. A name only tells devices apart, and nothing goes
by it: apps tell devices apart by id, and mark the one they run on and how and when each
was added. So that a name can't disguise one device as another, servers keep every device
name as `clean_device_name` makes it, when a device is added too: without control
characters or the invisible ones that change how the text around them reads (direction
marks, embeddings, overrides and isolates, U+061C, U+200B, U+200E, U+200F, U+202A–U+202E,
U+2060–U+2064, U+2066–U+2069, U+180E, U+FEFF and the soft hyphen U+00AD), with each run of
spaces, tabs or line breaks as one space and none at either end. Joiners (U+200C, U+200D)
stay, as emoji and some scripts need them. Apps clean names the same way before showing
them, as older servers kept them as given. A rename answers 400 for a name that's then empty
or longer than 100 characters, and 404 for a device that isn't the account's. Older servers
answer 404. A device removes itself by **signing out**
(`POST /v1/sign-out`), and then deletes its profile and keys. Servers before sign-out
existed answer 404; the device still deletes its own data, and stays listed until removed
from another device.

An account has at most ten devices (0.18.0 and later). Starting to add one from another
device (`POST /v1/device-transfers`) answers 409 at the limit, saying to remove one first.
A device added with the account secret (`POST /v1/recover`), as with a Recovery Kit, is
added anyway, in place of the account's oldest device, whose sessions end: someone who
has lost every device can't remove one first. Recovering with the owner's help replaces
all of them with one.

**Recovering an account on a new device** uses the account signing key instead of an
existing device:

1. The device derives the account keys from the kit's secret and sends their public half
   to `POST /v1/recover/challenge`. The server answers with a random challenge and the
   owner's directory entry; or, for keys no account has now, 403 saying why as far as it
   knows (0.56.0 and later): a newer kit replaced them, they're the new ones of a change
   that hasn't taken effect yet (see Changing a Recovery Kit), their account was removed,
   or this server doesn't know them. Apps ask this once before the person chooses how to
   unlock the new device, so a kit that opens nothing says so first, and again to recover.
2. The device checks the owner's fingerprint against the kit and the owner's
   self-approval, before registering anything. The owner may leave the fingerprint out:
   the device then checks that the owner's keys are the ones it derived, which is just as
   strong, since only the account secret gives those keys.
3. It signs `transcript("keystead/recover/v1", challenge, device id, device key scheme,
   device key)` with the account signing key, and sends that with its new device key to
   `POST /v1/recover`. The server checks the signature against the account's registered
   signing key, so only the account secret can add a device this way.
4. The device signs in as usual and checks the directory: the owner's keys must still match
   the kit's fingerprint (or the derived keys), and the account's own entry must carry the
   keys it derived and, unless it's the owner's, the owner's approval. Without that the
   device signs itself out again and keeps nothing: an account the owner hasn't approved
   yet takes no second device, by kit or from another device, until they have. A server
   can register keys of its own under anyone's name, but can't make the owner's approval.

**Adding a device from another** (0.8.0 and later) lets a device the account already has
hand the account secret to a new one, without the recovery kit:

1. The existing device starts a transfer (`POST /v1/device-transfers`) and shows a setup
   line: `keystead add-device <server> <token> --owner <owner's fingerprint>`. The person
   copies it to the new device. It holds nothing secret.
2. The new device makes a one-time X25519 **transfer key** and joins with the token, its
   name and the key's public half (`POST …/join`, no session; once per transfer). It shows
   the **transfer code**: the first 80 bits of
   `SHA-256(transcript("keystead/device-transfer-code/v1", token, transfer key))`, in five
   groups of four hex digits like a fingerprint before 0.20.0.
3. The existing device fetches the key (`GET …/{id}`) and computes the code itself. The
   person types the new device's code into it; only if they match does it seal the account
   secret for the key with HPKE (as for wrapped keys, info `keystead/device-transfer/v1`,
   associated data `transcript("keystead/device-transfer/v1", token, transfer key)`) and
   send it (`PUT …/{id}/secret`). A server that swapped in a key of its own would show a
   different code, and can't find a key whose code matches.
4. The new device asks for the sealed secret (`POST …/claim`, no session) until it's there,
   opens it, and then registers itself exactly as recovery does, with the line's owner
   fingerprint, so a secret the server made up wouldn't match the owner-signed directory.
   It also sends the line's token as `RecoverRequest.transfer` (0.38.0 and later), so the
   server records it as added from another device (see How a device was added).

**How a device was added** (0.38.0 and later). The server records it with each device, as
`DeviceInfo.added_with`: `setup` (claiming the server), `invite` (joining), `help`
(recovering with the owner's help), `device` (from another of the account's devices) or
`kit` (the account secret alone, as a Recovery Kit gives it); absent for devices added
before. A device registering with `POST /v1/recover` counts as `device` only if it names,
as `transfer`, the token of a transfer of the same account whose secret was claimed in the
last ten minutes, which it uses up; the server keeps a claimed transfer's token hash that
long for this alone. Otherwise, a made-up token, another account's or none, it counts as
`kit`: no other device was asked.

Whoever has a Recovery Kit's words can add a device with them, so the account's other devices
say so. A sync's last page lists, as `kit_devices`, the account's devices added with the kit
after the calling device was added (by `added_at`, then the order the server stored them),
so one added later isn't told of those it found there. Apps say so on each device until the
person removes that device, or says they added it themselves, which each device remembers
for itself; a device the server stops listing is forgotten. A waiting device (see Waiting
for changes) is answered as soon as one is added, as it changes the page's tag. This is the
server's word: a server could leave a device out, so it tells someone their kit was used
with an honest server, not that it wasn't. Servers before 0.38.0 list none, and apps say
nothing; apps before 0.38.0 add devices from another without a token, so those count as
`kit`.

**While a device is locked** (0.39.0 and later) it can't sign in: a Mac's sign-in key needs
Touch ID or the Mac's password for every use. So each device gives itself a **check
token**, 32 random bytes, at its first sync after each unlock (`PUT /v1/devices/watch`,
`{"token"}`), and hourly while no server has taken it, as when the server was updated while
the device was unlocked; the same one each time, so a server restored from a backup gets it
back. The server keeps its SHA-256 with the device, and forgets it when the device is
removed. With it alone, in the `Keystead-Watch` header (never the address),
`GET /v1/devices/kit` answers `{"devices"}`: the same list as a sync's `kit_devices` for
that device, and 401 for a token no device has. It opens nothing else and can't sign in, so
it isn't a secret: the device keeps it in its profile (`watch_token`), beside the list of
devices added with the kit it already keeps, and apps read it from there while locked and
ask every minute. On a device they haven't said so for, they post a notification of the
operating system, as well as the notice inside the app. Whoever copies a profile learns
only what it says already, and the names of devices added with the kit afterwards, and
when. Servers before 0.39.0 answer 404, and apps then ask only while unlocked.

**What the device has seen** (0.32.0 and later) goes with the secret, so the new device
starts where the one adding it is, instead of taking whatever the server shows on its
first sync (see Older copies, Signed removals, and escrow above). The device adding it
writes a **handover**, a JSON object whose empty fields are left out:

- `items`: each item's newest version it has seen, held or dropped, by item id;
- `folders`: each folder's `[generation, revision]`, likewise;
- `groups`: the revision of each group's latest entry;
- `key_revisions`: the highest key revision the owner approved for each person, by user id;
- `removals`: the user ids whose removal the owner signed;
- `folder_pins`: for each folder it has had, its first key's fingerprint,
  `SHA-256(transcript("keystead/folder-key-pin/v1", folder id, first key))`. Every later
  key's chain leads back to it (see Removing access, and new keys), so a device keeping it
  takes no key for the folder that isn't one of its own;
- `membership`: 1 once the server has kept folders' and groups' signed members, 2 once it
  has kept folders' signed roles too, 3 once it has kept those of items shared directly;
- `item_entries`: the revision of each item's latest entry (see Signed roles on items
  shared directly);
- `outside_folders` (0.34.0 and later): for each folder seen from outside (see Folders seen
  from outside), `[revision, digest]` of the latest entry it has: SHA-256 of that entry's
  signature, as an entry's `previous` names it;
- `escrow_off_at`: the number of the agreement to escrow the account withdrew last;
- `recovered_personal_keys`: the account's earlier personal keys, after recovering with
  the owner's help.

It's sealed with HPKE for the transfer key like the secret (info
`keystead/device-handover/v1`, associated data
`transcript("keystead/device-handover/v1", token, transfer key)`), and the account signs
`transcript("keystead/device-handover-signed/v1", token, transfer key, scheme,
encapsulated key, ciphertext)`. Both go in `SendAccountSecretRequest.handover` as
`{sealed, signature}`, and come back in `ClaimedAccountSecret.handover` with the secret.
Item versions are left out if the handover would be more than 1.4 MB of JSON (about 30,000
items), so the request stays under the 2 MB a request can be.

The new device checks the signature against the account keys from the secret it opened,
and stops if it doesn't verify: the server made it up, or passed on one from another
transfer. Before its first sync it takes the newer of each: what it remembers of items,
folders, groups and items' entries, as for ones it dropped; the higher key revision; every removal; each
folder pin it doesn't have; the higher `membership` and `escrow_off_at`; each earlier
personal key that opens with the account's keys (eight at most); and of each folder seen
from outside, the later entry. It then turns away what the other device would, and takes
a folder's entries from outside only if the one at that revision has that digest, until it
has them: an older copy otherwise, as a member's device's would be.

The server can't read the handover, change it or pass on another, but it can leave it
out, and a server or an app before 0.32.0 doesn't pass one on: the new device then starts
with nothing, as before, apart from the copies below.

**Copies kept on the server** (0.33.0 and later) are for a device set up from a Recovery
Kit, which has no other device to start from. After a sync, each device keeps its own
handover on the server (`PUT /v1/devices/seen`), when it has changed since the one it kept
last and at most once an hour, as it may be large, plus at the first sync each time the
app opens the vault. It's sealed like personal settings, with XChaCha20-Poly1305 under the
account's personal key, associated data `transcript("keystead/seen-copy/v1", user id,
device id)`, and the account signs `transcript("keystead/seen-copy-signed/v1", user id,
device id, nonce, ciphertext)`: `{"sealed": {"nonce", "ciphertext"}, "signature"}`. So the
server can't read one or make one up, and neither can the team's owner, who holds the
personal key of anyone with escrow on but not their account key.

The server keeps each device's latest copy, also after the device is removed, as a lost
device's copy is the one that's needed, up to an account's ten newest, and gives them only
to its own account's devices (`GET /v1/devices/seen`). A device recovering with its kit,
or added from another, takes each copy that checks out against the account's keys, the
newer of each as from a handover, before its first sync. The server can hold copies back
or hand back older ones, so they protect less than a handover from a device: they're as
current as the last one kept. A device recovered with the owner's help has new keys, and
can't open the copies made with the old ones.

Transfers expire after ten minutes, an account has at most three open at once, and a
claimed or cancelled one is gone. The server only ever sees the public key and the sealed
secret.

**Recovering with the owner's help** (0.13.0 and later) is for someone who lost every
device and their recovery kit. Their old keys are gone, so they get new ones:

1. The owner starts it (`POST /v1/users/{id}/recovery`) and sends the person the line it
   gives: `keystead recover-with-help <server> <token> --owner <owner's fingerprint>`. It
   works once, for a week; starting again replaces it. Devices the person still has see
   `recovering` on their directory entry and can cancel (`DELETE …/recovery`). With
   `?sign_out_devices=true` the server removes their devices at once instead, so a lost one
   that still works can't cancel it or change escrow; if they still have one after all,
   their recovery kit registers it again (see Recovery kit).
2. The new device makes a new account secret and device key and sends their public halves
   with the token (`POST /v1/recovery/claim`, no session). Only that device may send them
   again. It then asks `POST /v1/recovery/state` until the owner approves.
3. The owner fetches the new keys (`GET …/recovery`) and compares their fingerprint with
   the person, in person or on a call. Only if it matches does the owner sign the person's
   entry with the new keys at the next revision, and the list of what the old keys had
   signed (see Directory), and send both (`POST …/recovery/approval`).
4. The server keeps the old keys as retired, removes the old devices and registers the new
   one. The new device signs in, checks the owner against the line's fingerprint, and
   checks that the owner approved its keys.

Everything wrapped for the old keys then waits for a copy for the new ones. Each sync's
`restore` lists what the caller can give back: any member of a folder or group wraps its
current key or secret again (`PUT /v1/folders/{id}/members/{user}/key`,
`PUT /v1/groups/{id}/members/{user}/secret`), and anyone who can change a login shared
with them directly saves it again. Folders and groups they had also get new keys, as when
someone leaves, since the old keys were on a lost device. A save always wraps each
person's copy again for their current keys. Until a copy is made, it gives no access.
Nothing goes on passwords to change: it's the same person.

**Escrow** (opt-in, not for the owner) lets what only the person could open come back
too: their own items outside folders, and folders nobody else can open. Their app wraps
the account's personal key for the owner (`PUT /v1/escrow`, `DELETE /v1/escrow` to stop),
with HPKE, info `keystead/personal-key/v1` and associated data
`transcript("keystead/personal-key/v1", user id)`, and sends the person's agreement,
signed with their account key, as `consent`:

```
transcript("keystead/escrow-consent/v2", user id, revision, sequence (8 bytes))
```

`sequence` is how many times the account has turned escrow on, sent beside it
(`EscrowRequest.sequence`, 0.18.0 and later; `"escrow": 2` in `GET /v1/health`). Before
then the agreement signed no number: `transcript("keystead/escrow-consent/v1", user id,
revision)`, which counts as sequence 0.

The server keeps it in their directory entry (`escrow_consent`, with `escrow_sequence`),
and apps do what a sync asks for escrow (`escrow_needed`, `escrow_folders`) only when it
verifies against the account's current keys, so a server can't turn escrow on for anyone.
The server refuses escrow changes while a recovery of the account is waiting for
approval, so a lost device can't take escrow away or swap it just before.

**Turning escrow off is the last word.** An agreement stays valid once signed, so a server
could show one that was withdrawn again, and the person's app would go back to putting
folder keys in escrow. So:

- A device that turns escrow off remembers the sequence of the agreement it withdrew,
  before telling the server, and from then on takes only an agreement with a higher one.
  Turning escrow on again signs the next number past both what it remembers and what the
  directory shows.
- The server keeps the last sequence after escrow is turned off, and refuses an agreement
  that doesn't go past it (409): one sent again from a copied session can't turn escrow
  back on. It takes one without a number, from apps before 0.18.0, only while the account
  has never sent a numbered one; after that it tells those apps to update.
- Apps before 0.18.0 can't check a numbered agreement and show escrow as off.
- With a server before 0.18.0 a device signs no number, as before, and can't tell a
  withdrawn agreement from a new one.

A device that never saw escrow turned off, such as a new one, can still be shown a
withdrawn agreement as standing. One added from another device takes that device's number
(0.32.0 and later), and one set up from a Recovery Kit the highest in the copies its
account's devices kept on the server (0.33.0 and later; see Adding a device from another).

When approving, the owner's app opens the escrowed key and wraps it the same way for the
new keys; the person's sync gets it as `recovered_key`, opens their own items with it
and saves them again under the new personal key. The escrowed key stays until the
account escrows a key for its new revision, so a recovery the new device never finished
can be done again without losing anything. The new device agrees to escrow again with its
new keys, and escrows its new personal key (`escrow_needed`), only if the person's earlier
keys had agreed: from 0.15.0 the server keeps the `escrow_consent` that stood with each set
of retired keys (with its `escrow_sequence` from 0.18.0; see Directory), and the device
checks that signature against keys the owner approved. Otherwise escrow stays off until the person turns it on. What comes back
from escrow doesn't count, as that is the server's say: anyone can wrap a key for an
account and call it its earlier personal key. Turning escrow off also drops the
agreements kept with earlier keys.
Turning escrow off doesn't take back a key the owner may already have opened: the
personal key comes from the account secret and stays the same.

For each folder they're in themselves that nobody else can open, directly or through a
group, their app also puts a copy of the folder's current key in escrow, sealed with
XChaCha20-Poly1305 under the personal key with associated data
`transcript("keystead/folder-key/escrow/v1", folder id, generation, user id)`
(`PUT /v1/folders/{id}/escrow`). Each sync's `escrow_folders` lists the folders whose
current key has no copy yet: new ones, and ones with a new key. A client puts a folder's key
in escrow only if the folder's signed members name its own account and nobody else (see
Signed members), whatever the list says. The server drops a
folder's copy as soon as anyone else can open the folder, since they can give it back,
and when the person leaves it or turns escrow off. After a recovery, `restore.escrowed`
lists these folders with their copies. The person's app opens each with the earlier
personal key and gives itself the folder back with the same
`PUT /v1/folders/{id}/members/{user}/key`, which the server allows for oneself only with a
copy at the folder's current generation. The folder then gets a new key like any other
the old keys opened, and a copy of that goes back in escrow. Folders reached only through
a group stay out of escrow.

The owner can open an escrowed account's own items and those folders at any time; apps
say so. Without escrow, they don't come back for them.

### Changing a Recovery Kit

From 0.40.0 (`"key_changes": true` in `GET /v1/health`) an account can get a new account
secret, so new words and new keys, from a device the person still has: for a kit someone
may have seen. The device's platform makes
the new secret and keeps it as it keeps the account's, until the change is done or ends;
the app holds the keys from it while unlocked. From the start the old kit adds no device
(`POST /v1/recover/challenge` and `POST /v1/recover` answer 403), the account adds none from
another (`POST /v1/device-transfers` answers 409), and only the device that started the
change makes changes for the account: anything but reading, cancelling, signing out and
managing devices answers 409 from its other devices. So the list of what the old keys had
signed, made when the change is approved or finished, holds nothing another device signed
meanwhile, such as one someone added with the old kit before; apps tell the account's
devices about those (see Recovering on a new device), to remove them first.

**A member's change** waits for the owner, as a recovery does. The device sends the new
public keys, signed with the keys now and the new ones (`POST /v1/key-change`,
`{"change": {"user_id", "revision", "keys", "by_old", "by_new"}}`), both over

```
transcript("keystead/key-change/v1", user id, new revision, old encryption key,
           old signing key, new encryption key, new signing key)
```

The server takes it from an approved member, never the owner, with the revision one above
theirs and both signatures good, and only if no recovery or change of theirs waits. It
waits as a recovery (a week), marked: the directory entry has `"recovering": true` and
`"kit_change": true`, `GET /v1/users/{id}/recovery` says `"kit_change": true`, and the
last sync page of each of the account's devices carries `key_change` (`KeyChangeWaiting`:
the device it was started on, when, when it lapses, the new revision and keys). Any of
them, or the owner, cancels it with `DELETE /v1/users/{id}/recovery`; a recovery the owner
starts replaces it. The owner approves it exactly as a recovery, after hearing the new
fingerprint from the person: the entry at the next revision and the signed list of what
the old keys signed (`POST /v1/users/{id}/recovery/approval`). The server then keeps the
device that asked, as it was added, removes the account's other devices, and marks what
the old keys could open as waiting for copies for the new ones, as after a recovery.

The device that asked moves to the new keys when a sync's directory lists them, approved,
before taking the rest of that sync in: it still holds the old keys, so it gives the
account's folders and groups to the new ones itself (`PUT /v1/folders/{id}/members/{user}/key`
and `PUT /v1/groups/{id}/members/{user}/secret`, which the server allows for oneself from
the device that changed the account's keys), keeps the old personal key wrapped for the
new keys as after a recovery to seal its own items again, seals its settings again, and
signs the person's picture again (see A person's picture). What was shared with it
directly comes back through others' apps, as after a recovery. The sync that moves it says
so, for the platform to keep the new secret instead of the old; if the app never hears it
(it locked, or the sync failed afterwards), the next sync says so, and a device unlocked
with the old secret and the new one moves to the new keys at once, as what it has opens
only with them. A sync that no longer shows the change, begun after the app had the new
keys, means it ended: the platform drops the new secret.

Only the device that started a change can finish it, so signing out of that device or
removing it ends the change: apps say so before doing either. Each device keeps the change
that waits in its profile (`kit_change_waiting`). Once a sync shows none, and the account's
keys aren't the change's, it ended without being done, and every device of the account says
so until dismissed (`kit_change_ended`), with why: the device it was started on is no longer
listed, its time ran out (`expires_at` for a member's, `lapses_at` for the owner's), or it was
cancelled. The new kit from it, which the person
may have saved, opens nothing, and the one from before works again. A new kit carries the
fingerprint of its own keys, not the account's at the time.

If the server's answer to starting a change never comes (the connection failed, or a 5xx),
the change may have started all the same, and then the device holds the only copy of the new
secret. So it notes that before asking (`kit_change_unanswered` in the profile), keeps the
secret, and starts no other change until a sync settles it: either the change waits, as if
the answer had come, or it doesn't, and then the device drops the secret and says that the
change didn't start.

**The owner's change.** Nobody can vouch for the owner's new keys, so the old keys hand
over to them: `POST /v1/owner/key-change`, `{"handover": {"revision", "from", "to",
"by_old", "by_new"}}`, both signatures over

```
transcript("keystead/owner-keys/v1", new revision, old encryption key, old signing key,
           new encryption key, new signing key)
```

The server takes it only once every device of everyone on the team runs Keystead 0.40.0
or later, which follows the owner's keys: every request from the apps and the CLI carries
their version in `Keystead-Version`, and the server notes it for the device at sign-in. It
answers 409 naming the devices that don't. The change waits 72 hours (`finishes_at`); the
last sync page of each of the owner's devices carries `owner_change`
(`OwnerChangeWaiting`), and any of them cancels it with `DELETE /v1/owner/key-change`. If
the device that started it is removed or signs out, it ends. From 0.56.0 it also lapses a
week after the wait (`lapses_at`) if that device hasn't finished it, as if cancelled:
otherwise an owner who lost their only device while a change waited could never get back
in, as the old kit adds no device while it waits, and the new one none until it's done.
The refusals say when the old kit works again. After the wait, that
device finishes it on a sync: it gets `GET /v1/owner/key-change` (the digests of every
signature the server holds by the owner's keys: as any account's, and the directory's
approvals, removals and lists' approvals; and members' personal keys in escrow, wrapped
for the old keys), adds what it holds itself, and sends `POST /v1/owner/key-change/finish`
with its own entry at the new revision, approved by the new keys; the list of what the old
keys had signed, `SignedBefore` for user 1 at the old revision, signed by the new keys; and
the escrowed personal keys wrapped for the new keys. The server retires the old keys with
the list, keeps the step (`{"handover", "signed_before"}`), revokes the invites nobody
used (their names come back, for the owner to send again), removes the owner's other
devices, and marks what the old keys could open as after a recovery. The device moves to
the new keys as a member's does.

**Following the owner's keys.** `GET /v1/owner/keys`, without signing in, lists every step,
oldest first (`OwnerChain`). An app that sees the owner's entry at a higher revision than
it pinned follows them from its pinned keys: both signatures of every step, revisions one
apart, each starting from the keys the last ended with, each list signed by the step's new
keys, and its pinned keys at their revision in the chain. Steps it took before must be
there unchanged: one hand-over for each revision. Then the owner's keys are the new ones
(`owner`, `owner_revision`), and each earlier set (`earlier_owners`, with its list) verifies
an owner signature only if the signature's digest is on its list: directory approvals,
removals, lists, group and folder entries, item versions. Lines and kits made before name
the owner's fingerprint then; a new device follows the chain from the keys it names: later
keys vouch for earlier ones, as every hand-over names both. Members' apps say once that the
owner changed their kit, with the new fingerprint (`owner_change_notice`), and offer a new
kit to print.

## Items

An item version has two encrypted parts:

- **Overview** (decrypted at unlock, searchable): `{"name", "username", "url", "tags"}`,
  plus `"one_time_code": true` when the details hold a one-time code setup, so lists can
  offer the code without opening every item, `"fields"`, the names of its custom fields
  in order, so apps can show a row for each, and `"description"` (both format 5),
  `"password_label"` (format 6), `"tile_color"` and `"tile_icon"` (format 7), and
  `"tile_image"`, `"sign_in"`, `"archived"`, `"related"` and `"shown_fields"` (format 8).
  From format 8 on,
  apps keep any other key an overview has, from a newer app, as it is when they save the
  item.
- **Details** (decrypted only when used): `{"password", "notes"}`, plus `"otp"` for
  one-time codes (format 4) and `"fields"` for custom fields (format 5).

**One-time codes** (0.6.0 and later) are time-based codes (TOTP, RFC 6238) for sites that
ask for a second factor. `otp` holds their setup as the `otpauth://totp/…` link a site's
QR code carries (algorithm SHA1, SHA256 or SHA512, 6 to 8 digits, any period); a setup key
typed in instead becomes `otpauth://totp/?secret=<base32>`. Counter-based codes (HOTP)
aren't supported. Clients make the codes from the link and the clock, with the `totp-rs`
crate, and never store them.

**A description** (0.21.0 and later) says in a few words what a login is for, as
Passbolt's descriptions do. It's in the overview, so apps show it without asking and
search it like the name, unlike the notes, which stay in the details: secrets belong in
the notes. Exports write it as an unprotected KeePass field named `Description`, and
imports read one back; a protected field of that name stays a custom field.

**A password's name** (0.25.0 and later): `password_label` is what a login calls its
password where "Password" doesn't fit, such as "Passcode", "Passphrase" or "PIN", at most
40 characters. Apps name the password with it wherever they show it, and it's the login's
password all the same: copied, checked by Password Health and tracked by To Change as any
other. It's left out for "Password": clients trim it and keep "Password", in any case, as
no name.

**A tile's colour and icon** (0.26.0 and later): apps show each login as a tile, by
default the first letter of its name on a colour picked from its website. `tile_color`
names another colour, and `tile_icon` what the tile shows instead of the letter:
`symbol:` and a symbol's name, or `emoji:` and an emoji. Both are names every app knows, not
anything of one platform's own, so apps on any system show the same choice, each drawn its
own platform's way:

- Colours: `blue`, `indigo`, `purple`, `pink`, `red`, `orange`, `yellow`, `green`, `mint`,
  `teal`, `brown`, `gray`, each drawn as the platform's own shade of it, in light and dark.
- Symbols: `key`, `lock`, `shield`, `server`, `database`, `drive`, `cloud`, `globe`,
  `router`, `wifi`, `mail`, `chat`, `card`, `bank`, `money`, `cart`, `briefcase`, `person`,
  `people`, `home`, `building`, `terminal`, `code`, `computer`, `laptop`, `phone`,
  `printer`, `camera`, `game`, `tools`, `document`, `chart`, `calendar`, `airplane`, `car`,
  `music`, `video`, `star`, `heart`. The Mac draws them as SF Symbols, which Apple licenses
  for its own platforms only; other apps draw them with Microsoft's Fluent System Icons
  (MIT), which has each of them. A symbol joins this list only once every app's icon set has
  it.

An app draws a colour or symbol it doesn't know, from a newer app, as the automatic colour
or the letter, and keeps it as it is when it saves the login, so these lists can grow
without a new format. Either left out is the default. Each is at most 64 bytes.

**A website's icon, or a picture** (0.27.0 and later): `tile_image` is a PNG 64 pixels
square of at most 16 KB, shown on the login's tile in place of `tile_icon`: the icon of the
site the login's URL is on, or a picture someone chose for it (pasted, dropped or picked
from a file), drawn the same way. Nothing records which; to apps, a login's picture is its
site's icon, so logins for the same site (the same host, but for a leading `www.`) take
it from one that has it rather than fetching, and a login on a subdomain with none, such
as status.example.com, takes that of the domain it was registered under, example.com. A device fetches a site's icon once, when
someone asks for it, from that site only, and any its home page redirects to, as a browser
would (the icons the page it lands on names, the largest first, Apple's touch icons
included, then the site's own `/apple-touch-icon.png` and `/favicon.ico`, then the
`/favicon.ico` of each site the redirects went by, nearest first; a bare address that
gives none is tried again with `www.`; a subdomain that gives none falls back to the
domain it was registered under, as the Public Suffix List says, never one many owners
share such as github.io), over https:// with no cookies. Either way the
device decodes the picture with limits and draws it again as that PNG, keeping nothing of
the original; then it's kept in the login like everything else, encrypted, so nobody
fetches it again. No icon service is asked, and the server never learns which sites
logins are for.

**How a login signs in** (0.29.0 and later), when it has no password: `sign_in` is
`{"with", "login"}`. `with` is `email` for a code or link sent by email, or the account
elsewhere it signs in with: `google`, `apple`, `microsoft`, `github`, or `other:` and the
account's name as someone typed it, such as `other:Okta`, at most 40 characters. The
login's `username` is then the address the code goes to, or the account to pick in the
site's chooser. `login`, when there is one, is the id of the login that holds that mailbox
or account, so apps can open it from here and list on it what signs in with it; anyone who
can't open that login sees only that there is one. Apps show a `with` they don't know, from
a newer app, with its first letter capitalized, and keep it, and any key inside `sign_in`
they don't know, as it is when they save the login. Saving a login with a way to sign in
leaves its password and the password's name empty; its one-time codes and custom fields
stay. Without `sign_in`, a login signs in with its password.

**An archived login** (0.30.0 and later) is one put away because its account is no longer in
use, closed or blocked by its admin, and kept as it is for the record: `archived` is
`{"at", "reason"}`, when it was archived in seconds since 1970, by the clock of the device
that did, and why in a few words, such as "Account closed", at most 100 characters, or left
out. Apps show archived logins apart from the rest, in an Archive of their own, and leave
them out of their other lists, search and quick search; Password Health and To Change don't
list them, though another login's password the same as an archived one's still counts as
reused. Everything else about the login stays: its folder, who has it, its fields and its
history. Unarchiving takes `archived` away. Apps keep a key inside it they don't know as it
is when they save the login.

**An archived folder** (0.30.0 and later) is one archived as a whole, with its logins and
the folders inside it. Nothing about the folder itself changes: each of its logins is
archived, and `archived` also has `"folder"`, the folder's ID. A folder counts as archived
while it and the folders inside it have logins, every one of them is archived, and at least
one says it was archived with this folder; apps then show it, with the folders inside it, in
Archive rather than among the folders in use. Archiving logins one at a time doesn't do
this, even the last one in use, unless others in the folder were archived with it before.
Archiving a folder leaves logins already archived on their own as they are, unless all of
them are, when they too say the folder, keeping when and why. Unarchiving the folder brings
back the logins that say it, and those archived on their own stay archived. Adding a login
to the folder, moving one into it, or unarchiving one brings the folder back among the
folders in use.

**Related logins** (0.30.0 and later) are other logins a login goes with, such as the VoIP
account its phone number is on, or the mailbox its recovery email is: `related` is a list of
`{"login", "label"}`, in the order shown, at most 20. `login` is the other login's id;
`label` says what it is to this login in a few words, such as "Phone number", at most 40
characters, or is left out. A login can't be related to itself, or to the same login twice.
Apps show each as a link that opens the other login, and list on that login every login of
theirs that links to it, so it's clear what depends on it before it's closed; anyone who
can't open the other login sees only that there is one. Apps keep a key inside an entry
they don't know as it is when they save the login.

**Custom fields** (0.21.0 and later) are a login's fields of its own, such as a PIN or a
recovery code: `fields` is a list of `{"name", "value"}`, in the order shown, each name
used once in the login. Every value is as secret as the password, so apps hide it until
asked, copy it the way they copy passwords, and leave it out of search; only the names are
also in the overview. Imports turn a
KeePass entry's other fields into custom fields, and exports write them back as protected
KeePass fields.

**Shown custom fields** (0.45.0 and later) are custom fields whose values aren't secret,
such as an account number to read out over the phone: apps show them on the login's page
without asking, copy them as they copy usernames, and search them like the description.
Their values are in the overview, not the details, in `shown_fields`, a list of
`{"name", "value", "at"}`: `at` is the field's place among all the login's custom fields,
counted from 0. Apps list the hidden ones, from `fields`, with each shown one put at its
place, in order of `at`, or last when there are fewer fields than that. A name is still
used once in the login, shown or hidden. Apps keep a key inside an entry they don't know
as it is when they save the login. Apps from 0.27.0 keep `shown_fields` without showing
them, and as they may then remove hidden fields, a shown one's place can be past the end.
Exports write them as unprotected KeePass fields; imports make every field hidden, as a
KeePass file leaves most fields unprotected whatever they hold.

Each part is its JSON encoding, encrypted with **XChaCha20-Poly1305** under the item's
own key, with a fresh random 24-byte nonce and associated data:

```
transcript("keystead/item/v2", item id, version, "overview" | "details")
```

So a part can't be swapped with the other part, moved to another item, or replayed as a
different version.

### Who can open an item

An item is either **in a folder** or **outside folders**, owned by the user who made it.
Its key travels with it, in `keys`, once for each way in:

| Copy | When | How |
| --- | --- | --- |
| `folder` | The item is in a folder | XChaCha20-Poly1305 under the folder key, associated data `transcript("keystead/item-key/folder/v1", item id, folder id)` |
| `owner` | The item is outside folders | XChaCha20-Poly1305 under the owner's personal key, associated data `transcript("keystead/item-key/personal/v1", item id, owner user id)` |
| `people` | For each person it's shared with directly | `{"user_id", "wrapped_key"}`, the item key wrapped for their account key (see Wrapped keys) |
| `groups` | For each group it's shared with directly (format 3) | `{"group_id", "generation", "wrapped_key"}`, the item key wrapped for that generation of the group's key |

So folder members open an item through the folder, its owner through their personal key,
and anyone it was shared with through their own copy or their group's. Sharing an item
with someone or a group is saving a new version with a copy for them. They get that item
only, not the rest of its folder. A person or group gets at most one copy, and the owner
none in `people`.

An item with copies for groups is **format 3**; one without is format 2, which apps from
before groups can still open. The two differ only in the group copies and in signing
them: format 3 signs `transcript("keystead/item-signature/v3", …)` with the same parts as
below, plus, after the people, the number of groups (4 bytes) and per group: group id,
generation (4 bytes), wrapped key scheme name, encapsulated key, ciphertext. An item goes
back to format 2 when its last group copy is removed.

An item whose details hold a one-time code is **format 4**, with or without group copies.
It's laid out and signed exactly like format 3 (the format number is the first signed
part); only its details differ. The new number is what protects the code: apps from before
0.6.0 can't open format 4, where they would otherwise open the item, save it without the
`otp` they don't know, and lose it. Removing the code takes the item back to format 3 or 2.

An item whose details hold custom fields, or whose overview has a description, is
**format 5**, with or without a one-time code or group copies, laid out and signed like
format 4, for the same reason: apps from before 0.21.0 can't open it, where they would
otherwise save it without the `fields` or `description` they don't know. Removing the
last field and the description takes it back to format 4, 3 or 2.

An item whose overview has a `password_label` is **format 6**, laid out and signed like
format 5, for the same reason with apps from before 0.25.0. Calling the password
"Password" again takes it back to format 5, 4, 3 or 2.

An item whose overview has a `tile_color` or `tile_icon` is **format 7**, laid out and
signed like format 6, for the same reason with apps from before 0.26.0. Going back to the
letter on the automatic colour takes it back to the format it would otherwise be.

An item whose overview has a `tile_image`, a `sign_in`, `archived`, `related` or
`shown_fields`, or any key its app doesn't know, is **format 8**, laid out and signed like format 7, for the same reason with
apps from before 0.27.0.
Apps from 0.27.0 keep keys they don't know, so what a newer app adds to an overview needs
no new format to survive their saves: it's format 8 too.

Clients that meet a format newer than theirs leave the item out and say how many there are,
rather than failing.

```json
{ "id": "…", "format": 2, "folder_id": "…", "version": 3, "author": 2, "deleted": false,
  "keys": { "folder": { "nonce": "…", "ciphertext": "…" },
            "people": [ { "user_id": 4, "wrapped_key": { … } } ] },
  "overview": { "nonce": "…", "ciphertext": "…" },
  "details":  { "nonce": "…", "ciphertext": "…" },
  "signature": "…" }
```

An item outside folders has `"owner": <user id>` and `keys.owner` instead of `folder_id`
and `keys.folder`. Absent fields are left out.

- `version` starts at 1 and goes up by exactly one per saved change. Since 0.12.0 a
  version may put the item in another folder, or out of folders as its author's own
  (see Moving an item).
- `author` is the user who saved this version. Their **account signing key** signs the
  whole version, key copies included, so the server can't add anyone:

  ```
  transcript("keystead/item-signature/v2", format (1 byte), item id, folder id or empty,
             owner or empty, version, author, deleted (1 byte),
             has folder copy (1 byte), its nonce, its ciphertext,
             has owner copy (1 byte), its nonce, its ciphertext,
             number of people (4 bytes),
             then per person: user id, wrapped key scheme name, encapsulated key, ciphertext,
             overview nonce, overview ciphertext, details nonce, details ciphertext)
  ```

  An absent copy has empty nonce and ciphertext fields.
- A deletion is a signed version with `"deleted": true`, empty parts and the same key
  copies, so everyone who could open the item hears about it.
- Clients must verify the signature against the author's approved directory entry. For
  an item in a folder with signed roles they also check that its author could save it
  there, and open it only through the folder's copy of its key (see Signed roles).
- A version must have the shape of its format, and clients and servers refuse one that
  doesn't, whatever its signature: either a folder with the folder's copy or an owner with
  the owner's, each person and each group once and never the owner among the people, and
  copies for groups only from format 3 on (always in format 3, optionally in format 4).
  A format's signature covers only the fields that format has, so one of them added to an
  older format's version would ride along unsigned.
- Saving gives every group its copy at the group's current generation (see Groups).

### Format 1

Items saved by Keystead 0.1 have no `format` field, no `owner` and no `keys`: they are
format 1, and one that has an owner or key copies is refused. Their parts are encrypted with the **folder key itself**, with associated data
`transcript("keystead/item/v1", item id, folder id, version, part)`, and signed as
`transcript("keystead/item-signature/v1", item id, folder id, version, author, deleted,
overview nonce, overview ciphertext, details nonce, details ciphertext)`. Clients still
open them, and save the next version as format 2 with a new item key. An item never goes
back to format 1.

**Folder info** (`{"name"}`) is encrypted with the folder key, with associated data
`transcript("keystead/folder-info/v1", folder id)`. **Renaming** a folder is a rekey (see
Removing access, and new keys) with the new name in its info: members get it as a
`rekeyed` entry, so it works with every server and app that has rekeys.

Folders nest by name only: apps show "Engineering / Databases" (parts joined by
`" / "`) inside "Engineering". Each folder still has its own key and its own people and
groups; sharing one never shares another. A folder made inside another may start out
shared like it, which is just sharing it with the same people and groups. Renaming a
folder renames the folders inside it that the renamer manages; the rest keep their names.

**Deleting a folder** (0.13.0 and later; `DELETE /v1/folders/{id}?logins=N`, managers)
deletes it for everyone with the items in it, their history and their passwords to
change, for good: no one could open them without the folder's key. So clients first save
each item they can open as the manager's own, with a new key and no other copies, and then
delete it as any item is deleted; it goes to their Recently Deleted, and brought back, it's
theirs alone (apps before 0.21.1 didn't, and their folders' items went for good). `logins`
is how many live items the manager agreed to delete; if the folder has another number, the
server refuses. Everyone
who could open the folder gets `left`, and then `left_item` for any of its items they had
without it, as when they're removed. Folders inside it by name stay.

## Directory

The server lists every user's public keys, but a server that swapped in its own key
could read everything shared with that user. So each entry carries the **team owner's
signature**, given after the owner compares the user's fingerprint in person or on a
call, or by the owner's app once the person proves their keys with their invite's key
(0.18.0 and later; see Approving with an invite's key):

```
transcript("keystead/directory-entry/v1", user id, name, encryption key, signing key)
```

The owner approves their own entry at setup. A client joining the team pins the owner's
keys (by fingerprint, from the invite) and shares only with entries whose signature
verifies against them, and that aren't marked `"removed": true` (see Removing access).
A plain approval is always of revision 0 (`POST /v1/users/{id}/approval`, which the server
refuses for later revisions), and the owner's app never approves someone again it has
seen approved: keys after a recovery are approved with the recovery.

After a recovery with the owner's help, an entry has new keys at a higher `revision`
(0.13.0 and later; absent means 0), signed as

```
transcript("keystead/directory-entry/v2", user id, revision, name, encryption key, signing key)
```

Clients remember the highest revision the owner approved for each person and never share
with an earlier one, so a server can't swap old keys back in. The owner's app remembers
the revision it approves as it approves it. The earlier keys stay
listed under `retired`, each with its revision, name and the owner's approval as given
(and, from 0.15.0, the person's `escrow_consent` if it stood when the keys were replaced),
so what they signed still verifies, but only what they had signed by the recovery.
Someone holding the lost device's secret can't sign anything new with them.

When approving, the owner's app signs a list of it (`SignedBefore`): the SHA-256 digest of
each signature, of item versions and group entries, sorted, without repeats, as

```
transcript("keystead/signed-before-recovery/v1", user id, revision, digest, digest, …)
```

where `revision` is the retired keys'. The digests come from the server, which lists
everything the person signed that it holds (`GET …/recovery`'s `signed`: every item
version, current or in history, deleted or not, and every group entry), and from the
owner's own copy, in case the server left some out. The list goes with the approval and
is served at `GET /v1/users/{id}/retired/{revision}`. Clients fetch each list once,
check the owner's signature, and keep it. A retired key then verifies a version or an
entry only if its signature's digest is on that list; clients treat anything else as
unsigned. Digests of signatures, not of messages, so a server can't list a message
prepared in advance for whoever holds the old keys to sign later: only the key's holder
can make a signature. What was signed before the approval still verifies, as with any
lost device until then.

Unsigned flags show who has `escrow` on, as the server says, and who is `recovering`. Clients before 0.13.0
can't check a revision above 0, and stop trusting that person until they're updated.

Someone who changes their Recovery Kit gets new keys the same way (0.40.0 and later); the
owner hands theirs over instead, and from then on the owner's earlier keys verify only
what their list names (see Changing a Recovery Kit).

**Signed removals** (0.32.0 and later). `"removed": true` is the server's word, which only
takes access away, so apps have always acted on it. A server could also leave it out, or
take it back, so the owner signs each removal too:

```
transcript("keystead/team-removal/v1", user id)
```

for good, whatever keys the person has or had, and never the owner's own. The entry of
someone removed carries it as `removal`. With it, the owner signs a list of what the
person's keys had signed by then, as after a recovery (`SignedBefore`, of their current
revision), with `"removal": true`, signed as

```
transcript("keystead/signed-before-removal/v1", user id, revision, digest, digest, …)
```

from what the server holds that they signed (`GET /v1/users/{id}/removal`'s `signed`:
every login version, current or in history, every folder and group entry) and what the
owner's app holds, and served like a recovery's at `GET /v1/users/{id}/retired/{revision}`.
Clients keep every removal whose signature verifies against the pinned owner, whatever the
server says later, fetch its list once, and from then on:

- treat the person as removed: share nothing with them, and wrap no key for them, a
  folder's or group's new key included, whoever the server lists;
- take a signature of theirs only if it's on the list, wherever and whenever they first
  see what it signed: what they signed before the removal still counts, on a new device
  or in a folder joined later, and nothing they sign afterwards does. Until a device has
  the list, nothing of theirs counts. A server can still hold back a removal from a device
  that hasn't seen it, as it can hold back anything, and what it left off the list stops
  counting. A device added from another starts with the removals that one keeps (see
  Adding a device from another);
- if they manage a folder or group whose latest signed entry still names the person,
  give it a new key without them, whether or not the server asks (`rekey_needed`), as
  one that hides the removal wouldn't. A folder shared with a group waiting for its new
  key waits for it, as the server takes the folder's only after.

The owner's app signs removals from before 0.32.0, which have neither, at its next sync,
with `PUT /v1/users/{id}/removal` (`{"removal", "signed_before"}`), the list made from what
the server holds then. Servers before 0.32.0 answer 405 or 404, and removals stay
unsigned; other apps then act on the server's word as before.

### Approving with an invite's key

(0.18.0 and later; `"invite_keys": true` in `GET /v1/health`.) An invite can stand in for
the fingerprint check. The owner's app picks a random 16-byte `nonce` for each invite,
sends it with the invite's name (`InviteRequest.nonce`), and puts the invite's **key** on
the line, where the server never sees it:

```
key = HKDF-SHA256(no salt, input = invite seed,
                  info = transcript("keystead/invite-key/v1", nonce, name))   32 bytes
```

The line is `keystead join <server> <token> --owner <fingerprint> --key <key>`, the key
as unpadded base64url. Joining, the new person's app sends, with its keys
(`AcceptInviteRequest.proof`),

```
proof = HMAC-SHA256(key, transcript("keystead/invite-proof/v1", encryption key, signing key))
```

The server keeps the invite's nonce with the account, and lists both on its directory entry
as `"invite": {"nonce", "proof"}` until the owner approves it. When the owner's app syncs,
it makes the key again from the nonce and the name the entry has, and approves on its own,
as above, anyone whose proof checks out (compared in constant time), who is at revision 0,
whom it has never seen approved, and who is the only entry listed with that nonce and with
those keys. A server can't make a proof for keys of its own, can't move a proof to
another name or invite, and can't pass one off as two people. An entry whose proof doesn't
check out may have had its keys swapped: the owner's app says so, and leaves it to a
fingerprint check. So does an entry without one, as from a line without a key.

The key is only as safe as the line: someone who reads it before the person it was for
joins in their place. The invite then works for nobody else, so that person finds it
used, and the owner removes the impostor. Comparing fingerprints remains the stronger
check, and People keeps showing everyone's.

Servers before 0.18.0 drop the nonce and the proof; the owner's app checks `invite_keys`
first and makes lines without a key there. Apps before 0.18.0 can't read a line with a key.

## Groups

A group is people shared with as one. Sharing a folder or item with a group is one copy
of its key, wrapped for the group's key, however many people are in it; adding someone to
the group is one copy of the group's secret for them, and they get everything shared with
it. Groups don't contain groups.

**Deriving group keys.** HKDF-SHA256 with no salt, input = the group secret:

- `info = "keystead/group/encryption/v1"` gives 32 bytes, fed to HPKE `DeriveKeyPair`
  for DHKEM(X25519, HKDF-SHA256): the key folder and item keys are wrapped for.
- `info = "keystead/group/chain/v1"` gives the chain key, an XChaCha20-Poly1305 key that
  seals the previous secret.

**Entries.** Whoever shares with a group needs its real public key, so a group's public
facts form a signed entry, with a new revision for each change:

```json
{ "group_id": "…", "revision": 2, "name": "Engineering", "generation": 1,
  "encryption": "…", "managers": [1, 4], "signer": 1, "signature": "…" }
```

`managers` are user ids in ascending order. The signer's account signing key signs:

```
transcript("keystead/group-entry/v1", group id, revision (4 bytes), name,
           generation (4 bytes), encryption public key, number of managers (4 bytes),
           then each manager's user id, signer)
```

Clients check every revision, oldest first, before using a group's key: revision 1 is at
generation 1 and signed by the owner; each later revision is the next number, signed by
the owner or by a manager named in the revision before it; and its key is either the same
at the same generation, or a new one at the next generation. Each signer must be in the
approved directory. A member also checks that the secret they were given derives the
latest revision's key.

**Members** (0.15.0 and later). An entry also names who is in the group: `"members"`, user
ids in ascending order, and its signature then covers them, under its own domain:

```
transcript("keystead/group-entry/v2", group id, revision, name, generation, encryption
           public key, number of managers, each manager, number of members (4 bytes),
           then each member's user id, signer)
```

An entry without `members` is from before, and signs as above. Once an entry names them,
every later one does. With the same key people are only added, since whoever holds the
secret keeps it; an entry for a new key names those who stay, and nobody new. So someone
who left stays on the list until the group's next key, which they don't get. Adding
someone comes with the next entry, naming them too. The first entry to name a group's
members, for a group from before, names exactly who the server lists: the owner's app, or
a manager's in it, signs it at its next sync.

Clients give a group's secret only to whom its latest entry names: when the group gets a
new one, to those of them the server still lists, and refusing if the server lists anyone
else; and to someone who recovered, only if they're named (see Recovering with the owner's
help). The server's list is only ever taken as who has left.

The owner makes groups, and is the first member and manager of each one they make.
Managers add people, but only managers who are in the group, since that hands over its
secret; the owner and managers in the group remove people, rename it and change its
managers. A manager who has left the group stops being one at its next revision, and the
server stops taking their changes at once.

**Deleting a group** (0.10.0 and later; `DELETE /v1/groups/{id}`, the owner and managers in
it). Everyone in it loses what only the group gave them, as if each had left: their feeds
get `left_group` and the `left` and `left_item` entries that follow, folders they lost are
marked for new keys, those who keep a folder another way get its key again (`rekeyed`),
and what they could see goes on the passwords to change. The server forgets the group's
keys, and keeps its entries on record (`Groups.former`, 0.15.0 and later), as folder
entries its members signed are checked against them. It refuses while the group is the only manager of a folder. Items keep
their copy for the deleted group until next saved; clients then drop it, and anyone who
can save may (as for people removed from the team).

**New secrets.** When someone leaves, the group needs a new secret, the next generation:
a manager in it makes one, wraps it for exactly the remaining members, signs the next
revision with the new key, and seals the previous secret with the new chain key:

```
link = XChaCha20-Poly1305 under the new chain key, of the previous secret, with associated
       data transcript("keystead/group-key-chain/v1", group id, new generation)
```

Members holding the newest secret open every older one through the chain, so whatever
was shared with older generations still opens; whoever left never gets a newer one. Each
sync tells a group's managers in it when it needs a new secret (`group_rekey_needed`).

Sharing a folder with a group names both the folder key's generation and the group's,
and both must be current. `Groups` (from `GET /v1/groups`) lists every group with its
`entries`, its `members` and whether it `needs_rekey`, and in `former` the entries of
each group since deleted; for an account the owner hasn't approved, both are empty. `Members` also lists the `groups` a folder or item is shared
with, with their roles.

## API

All requests except health, setup, sign-in, accepting an invite and recovery need
`Authorization: Bearer <token>`. Errors return `{"error": "…"}` with the usual status
codes (400, 401, 403, 404, 409, 429).

**Server addresses.** Clients talk to the server over HTTPS, and leave its certificate to
the operating system, as a browser does: what it trusts counts, a company's own
certificate authority included (0.18.0 and later; before, only the roots bundled with the
client). Over plain HTTP, anyone on the network could read session tokens and stand in for
the server, so from 0.18.0 a new account or device refuses an `http://` address unless it's
this computer (`localhost`, a name ending in `.localhost`, `127.0.0.0/8` or `::1`). Devices
added before keep the address they have, and say it isn't private.

**Lists that seldom change** (0.19.0 and later). `GET /v1/directory`, `GET /v1/groups`,
`GET /v1/exposures`, `GET /v1/avatars`, `GET /v1/settings` and `GET /v1/password-ages`
answer with a weak `ETag`, and `304 Not Modified` with no body to a request whose
`If-None-Match` names it. Weak, as proxies that compress answers drop strong tags. A
client sends a tag only while its local copy hasn't changed since it got that list, so what
it keeps on a 304 is what the tag was given for. Older servers ignore `If-None-Match` and
send the list.

| Method and path | Request | Response | Who |
| --- | --- | --- | --- |
| `GET /v1/health` | | `Health` | Anyone |
| `POST /v1/setup` | `SetupRequest` | `Enrolled` | Whoever runs the server, with the code it printed |
| `POST /v1/sign-in/challenge` | `ChallengeRequest` | `Challenge` | Any device |
| `POST /v1/sign-in` | `SignInRequest` | `Session` | Any device |
| `POST /v1/sign-in/renew` | | `Session` | A signed-in device |
| `POST /v1/invites` | `InviteRequest` | `Invite` | Owner |
| `GET /v1/invites` | | `Invites` | Owner |
| `DELETE /v1/invites/{id}` | | 204 | Owner |
| `POST /v1/invites/accept` | `AcceptInviteRequest` | `Enrolled` | Invitee, with the token |
| `POST /v1/recover/challenge` | `RecoveryChallengeRequest` | `RecoveryChallenge` | A device with the account secret |
| `POST /v1/recover` | `RecoverRequest` | `Enrolled` | A device with the account secret |
| `GET /v1/devices` | | `DeviceList` | Members |
| `GET /v1/software-devices` | | `SoftwareDevices` | Owner (0.55.0 and later) |
| `PUT /v1/software-devices` | `SoftwareDevicesRequest` | 204 | Owner (0.55.0 and later) |
| `PUT /v1/devices/watch` | `WatchTokenRequest` | 204 | The device signed in, for itself (0.39.0 and later) |
| `GET /v1/devices/kit` | | `KitDevices` | A device's check token, in `Keystead-Watch` (0.39.0 and later) |
| `DELETE /v1/devices/{id}` | | 204 | The device's own account, from another device |
| `PUT /v1/devices/{id}/name` | `DeviceNameRequest` | 204 | The device's own account, from any of its devices (0.46.0 and later) |
| `PUT /v1/devices/key` | `ReplaceDeviceKeyRequest` | 204 | The device signed in, with its account's signature (0.22.0 and later) |
| `POST /v1/sign-out` | | 204 | The device itself, which is then forgotten |
| `POST /v1/users/{id}/approval` | `ApprovalRequest` | 204 | Owner |
| `GET /v1/directory` | | `Directory` | Members |
| `DELETE /v1/users/{id}` | | 204 | Owner, for anyone but themselves |
| `GET /v1/users/{id}/removal` | | `Removal` | Owner (0.17.0) |
| `POST /v1/users/{id}/removal` | `RemoveUserRequest` | 204 | Owner, for anyone but themselves (0.17.0) |
| `PUT /v1/users/{id}/removal` | `SignedRemoval` | 204, or 409 if they're still on the team | Owner, for anyone removed but themselves (0.32.0) |
| `POST /v1/users/{id}/recovery` | | `RecoveryStarted` | Owner, for anyone approved but themselves |
| `GET /v1/users/{id}/recovery` | | `RecoveryInProgress` | Owner |
| `DELETE /v1/users/{id}/recovery` | | 204 | Owner, or the person themselves |
| `POST /v1/users/{id}/recovery/approval` | `ApproveRecoveryRequest` | 204 | Owner |
| `GET /v1/users/{id}/retired/{revision}` | | `SignedBefore` | Anyone signed in |
| `POST /v1/key-change` | `KeyChangeRequest` | 204 | Anyone approved but the owner, for themselves (0.40.0) |
| `POST /v1/owner/key-change` | `OwnerKeyChangeRequest` | 204, or 409 naming devices that can't follow it | Owner (0.40.0) |
| `GET /v1/owner/key-change` | | `OwnerChangeState` | Owner (0.40.0) |
| `DELETE /v1/owner/key-change` | | 204 | Owner, any device (0.40.0) |
| `POST /v1/owner/key-change/finish` | `FinishOwnerChangeRequest` | `OwnerChangeFinished` | The owner's device that started it, after the wait (0.40.0) |
| `GET /v1/owner/keys` | | `OwnerChain` | Anyone, without signing in (0.40.0) |
| `POST /v1/recovery/claim` | `ClaimRecoveryRequest` | `RecoveryClaimed` | The new device, with the token |
| `POST /v1/recovery/state` | `RecoveryTokenRequest` | `RecoveryState` | The new device, with the token |
| `PUT /v1/escrow` | `EscrowRequest` | 204 | Anyone but the owner, for themselves |
| `DELETE /v1/escrow` | | 204 | Anyone, for themselves |
| `PUT /v1/folders/{id}/escrow` | `FolderEscrowRequest` | 204 | Anyone with escrow on, for a folder only they can open |
| `POST /v1/device-transfers` | | `DeviceTransfer` | Any signed-in device |
| `POST /v1/device-transfers/join` | `JoinDeviceTransferRequest` | 204 | The new device, with the token |
| `GET /v1/device-transfers/{id}` | | `DeviceTransferState` | The account that started it |
| `PUT /v1/device-transfers/{id}/secret` | `SendAccountSecretRequest` | 204 | The account that started it |
| `POST /v1/device-transfers/claim` | `ClaimDeviceTransferRequest` | `ClaimedAccountSecret` | The new device, with the token |
| `PUT /v1/devices/seen` | `SeenCopy` | 204 | Any signed-in device, its own copy (0.33.0 and later) |
| `GET /v1/devices/seen` | | `SeenCopies` | Any signed-in device, its account's copies (0.33.0 and later) |
| `DELETE /v1/device-transfers/{id}` | | 204 | The account that started it |
| `POST /v1/folders` | `CreateFolderRequest` | 201 | Members; they manage it |
| `POST /v1/folders/{id}/members` | `AddMemberRequest` | 204 | Folder managers |
| `GET /v1/folders/{id}/members` | | `Members` | Folder members |
| `PUT /v1/folders/{id}/members/{user}` | `RoleRequest` | 204 | Folder managers |
| `DELETE /v1/folders/{id}/members/{user}` | | 204 | Folder managers, or the member themselves |
| `PUT /v1/folders/{id}/members/{user}/key` | `RestoreFolderKeyRequest` | 204 | Folder members, for someone who recovered; themselves, from escrow |
| `DELETE /v1/folders/{id}?logins=N` | | 204 | Folder managers |
| `POST /v1/folders/{id}/rekey` | `RekeyRequest` | 204 | Folder managers |
| `PUT /v1/folders/{id}/entries` | `FolderEntryRequest` | 204 | Folder managers: once for its members (0.15.0), once for its roles (0.17.0) |
| `POST /v1/folders/{id}/groups` | `AddFolderGroupRequest` | 204 | Folder managers |
| `PUT /v1/folders/{id}/groups/{group}` | `RoleRequest` | 204 | Folder managers |
| `DELETE /v1/folders/{id}/groups/{group}` | | 204 | Folder managers |
| `POST /v1/groups` | `CreateGroupRequest` | 201 | Owner |
| `GET /v1/groups` | | `Groups` | Members |
| `PUT /v1/groups/{id}` | `UpdateGroupRequest` | 204 | Owner, and the group's managers in it |
| `POST /v1/groups/{id}/members` | `AddGroupMemberRequest` | 204 | The group's managers in it (the owner too, if in it) |
| `DELETE /v1/groups/{id}/members/{user}` | | 204 | Owner and the group's managers in it, or the member themselves |
| `POST /v1/groups/{id}/rekey` | `GroupRekeyRequest` | 204 | The group's managers in it (the owner too, if in it) |
| `PUT /v1/groups/{id}/members/{user}/secret` | `RestoreGroupSecretRequest` | 204 | Group members, for someone who recovered |
| `DELETE /v1/groups/{id}` | | 204 | Owner, and the group's managers in it |
| `PUT /v1/items/{id}` | `PutItemRequest` | 200 with the saved item, or 409 `Conflict` | Editors and managers of the item (see Roles) |
| `POST /v1/items` | `PutItemsRequest` | `SavedItems`, or the first one's error | As `PUT` for each; at most 500, all saved or none (0.19.0 and later) |
| `GET /v1/items/{id}/people` | | `Members` | Anyone who can open the item |
| `GET /v1/items/{id}/history` | | `ItemHistory` | Editors and managers of the item |
| `GET /v1/deleted` | | `DeletedItems` | Members; only items they can change |
| `DELETE /v1/deleted/{id}` | | 204 | Editors and managers of the deleted item |
| `POST /v1/deleted/purge` | `PurgeItemsRequest` | 204, or the first one's error | As `DELETE` for each; at most 500, all or none (0.23.0 and later) |
| `PUT /v1/items/{id}/people/{user}` | `RoleRequest` | 204 | Managers of the item |
| `PUT /v1/items/{id}/groups/{group}` | `RoleRequest` | 204 | Managers of the item |
| `PUT /v1/items/{id}/entries` | `ItemEntryRequest` | 204 | Managers of the item (0.32.0 and later; see Signed roles on items shared directly) |
| `DELETE /v1/items/{id}/exposures/{user}` | | 204 | Editors and managers of the item |
| `GET /v1/exposures` | | `Exposures` | Members; only items they can change |
| `GET /v1/password-ages` | | `PasswordAges` | Members; items they can open |
| `GET /v1/settings` | | `PersonalSettings` | Anyone signed in, their own (0.24.0 and later) |
| `PUT /v1/settings` | `PutSettingsRequest` | 204, or 409 if another device saved first | Anyone signed in, their own (0.24.0 and later) |
| `GET /v1/sync?cursor=N&limit=M` | | `SyncPage` | Members |
| `GET /v1/sync/wait?cursor=N&view=V&seconds=S` | | `WaitAnswer` | Anyone signed in (0.31.0 and later) |

`Health` is `{"status", "version", "item_format"}`. `item_format` is the newest item
format the server stores; servers older than 0.2.0 leave it out and store only format 1,
so clients check it before saving. Servers with groups (0.4.0 and later) say 3, with
one-time codes (0.6.0 and later) 4, with custom fields (0.21.0 and later) 5, with
password names (0.25.0 and later) 6, with tile colours and icons (0.26.0 and later) 7,
and with website icons (0.27.0 and later) 8.
Later
servers add `membership` (see Signed members, Signed roles and Signed roles on items
shared directly), `escrow` (see Escrow), `invite_keys` (see Approving with an invite's
key), `settings` (see Personal settings) and `software_devices` (see Keys without a security
chip); a field left out means the server doesn't do
that.

**Setup.** The setup code works once, and (0.16.0 and later) for a day from the server's
first start: after that `POST /v1/setup` answers 403 to the right code too, and an
unclaimed server makes a new code when it's restarted. A wrong code is 403, a server
already set up 409.

**Too many requests.** A proxy in front of the server may limit how many requests one
address makes, as the nginx configuration in `deploy/` does, and answer 429 without
asking the server. The server answers 429 itself to a device waiting for changes a fifth
time at once (see Waiting for changes).

**Invites.** An invite's token works once, and (0.16.0 and later) for seven days:
`Invite` is `{"token", "expires_at"}`. The server keeps only the token's SHA-256, so the
owner can't be shown an invite's line again. `Invites` lists the ones nobody has used and
that haven't run out, oldest first, each as `{"id", "name", "created_at", "expires_at"}`;
ids are never used again. Deleting one revokes it: its token stops working at once.
Accepting a token that was used, revoked or has run out answers 403. A nonce that isn't 16
bytes, or a proof that isn't 32, answers 400, and the invite still works. Invites made before
0.16.0 run out seven days after the server is updated. Servers before 0.16.0 answer 404
or 405 to listing and revoking, leave out `expires_at`, and their invites work until
used; clients say to update the server instead of failing.

When saving an item, the server checks that the path and body ids match, the session's
user is the author and the version is `base_version + 1`, or from 0.17.0 up to 1,000,000
past that (see Older copies), or 1 for a new item. The
author must be an editor or manager of the current version (see Roles); a new item must
be in a folder where the author edits or manages, or be the author's own. Adding anyone
to `people`, or dropping anyone, takes a manager, except that anyone who can save may
drop people the owner removed from the team. The item can't go back to format 1, and
everyone newly in `people` must be approved and not removed.

**Moving an item** (0.12.0 and later) is saving a version with another `folder_id`, or
none and the author as `owner`, under a new item key sealed for the new place; people and
groups it's shared with directly keep their copies. The author must be able to change it
(edit or manage) and to add items to the new folder; an item in no folder can only be
moved by its owner. Members of the old folder who can't reach it now lose it like anyone
removed: their feed gets `left_item` with `"moved": true`, telling devices to drop the
copy that still says it's in one of their folders, and it goes on their passwords to
change. Servers before 0.12.0 refuse moves. Apps before 0.12.0 ignore `moved`, so they
keep showing a moved item in its old folder until they're updated. Adding
or dropping a group also takes a manager; a group new to the item gets its copy at the
group's current generation, and no copy may name a generation the group hasn't reached.
`PutItemRequest.roles` gives the roles of people new to `people`, and `group_roles` those
of groups new to `groups`, and `password_changed` (left out when false) that its password
differs from the previous version's (see Passwords to change). A live version may follow a
deletion marker, which brings the item back (see Recently deleted). If another version was
saved first, it answers 409 with that version. A client keeps the answer to a save only
if it's the version it sent, and a 409's version only if it's of the same item and signed
by an approved author. If that version is older than the client's own copy, the server is
behind, and the client saves its version again on top of it (see Older copies). A first
version under an id already in use
gets the item there back the same way only if the caller can open it; anyone else gets a
409 with just an error, so an id kept by someone who lost access shows them nothing.

### Roles

Everyone who can open a folder or an item has a role there:

| Role | Can |
| --- | --- |
| `view` | Open and copy |
| `edit` | Also save new versions: change and delete items |
| `manage` | Also share, change roles, remove people, and give a folder a new key |

A folder's creator manages it, and so does an item's owner. Saving and sharing also take
the owner's approval: until the owner approves an account that joined with an invite, the
server refuses (403) its saving anything (an item of its own or in a folder, a new folder)
and its sharing a folder or an item with anyone or any group (0.20.0 and later; before,
an account not yet approved kept folders and items of its own). An invite can leak; with
an invite's key the owner's app approves an honest joiner at its next sync. A folder or item shared with
a group gives the group a role, which is everyone's in it. Someone with access more than
one way (through a folder, directly, through groups) gets the highest role. A folder
always keeps at least one manager, a person or a group. Members and shares from before roles existed are managers, since everyone could
do everything then. The server keeps and enforces roles; reading depends only on the keys
someone holds. In a folder, roles are also signed by its managers, and clients go by that
(0.17.0 and later; see Signed roles); so are those of an item shared directly (0.32.0 and
later; see Signed roles on items shared directly).

### Removing access, and new keys

A manager removes someone from a folder (`DELETE …/members/{user}`), or a member leaves.
Their access ends at once, their feed gets a `left` entry, and the folder is marked as
needing a new key. A manager's client then **rekeys** it: it makes a new folder key,
wraps it for exactly the remaining members and the groups it's shared with (each at the
group's current generation), seals the folder info with it, and seals the previous key
with it:

```
link = XChaCha20-Poly1305 under the new key, of the previous key, with associated data
       transcript("keystead/folder-key-chain/v1", folder id, new generation)
```

Generations count up from 0. A member holding the newest key opens every older one
through the chain, so items saved under any of them still open; someone removed never
gets a newer key. Adding a member names the generation it wrapped, which must still be
the current one. Each sync tells managers which of their folders need a new key
(`SyncPage.rekey_needed`), so it happens even if the manager who removed someone wasn't
the one to do it.

Clients give an item a **new item key every time they save it**, with fresh copies for
its folder (under the folder's current key), its owner, its people and its groups (under
each group's current key), so what's saved after someone lost access is out of their
reach. The exception is an item outside
folders saved by someone other than its owner: only the owner can seal the owner's copy,
so the key stays until the owner saves it.

Taking someone's copy of an item away is a new version without it; their feed gets a
`left_item` entry, and their devices drop the item unless one of their folders still has
it.

**Leaving a group.** The owner or a manager takes someone out of a group, or a member
leaves. Whatever only the group gave them ends at once: their feed gets `left_group`, then
`left` and `left_item` entries for what they lost. The group is marked for a new secret,
and each folder they lost for a new key. A manager in the group rekeys it first (see
Groups); a folder shared with a group waiting for its new secret isn't in anyone's
`rekey_needed`, and the server refuses its rekey, because the folder's new key would go to
the group's old one. Stopping sharing a folder with a group works like removing each of
its members who has no other way in. Someone who keeps a folder another way gets its
current key again (`rekeyed`), as their copy may have been the group's.

**Removing someone from the team** (`DELETE /v1/users/{id}`, owner only) ends their
sessions and removes their devices, takes them out of every group and folder (marking
each for a new key) and every item shared with them. Their directory entry stays, with `"removed":
true`, so what they signed still verifies; nobody can share with them again, and their
account can't be recovered: recovery challenges given out before the removal stop working
with it. Removing someone already removed answers 404, and removes any device the account
still has. A folder left without a manager, a person or a group, gets one: whoever has
been in it longest. Where the folder's roles are signed, the owner signs that person in
(see Signed roles), and a plain `DELETE` answers 409. An item outside folders left
without one is managed by everyone it was shared with. Clients drop removed people's
copies from items as they save them. From 0.32.0 the owner's client removes with
`POST /v1/users/{id}/removal`, sending its signature as `removal` and its list as
`signed_before` (see Signed removals); the server refuses either without the other, and
a signature or list that doesn't verify against the owner's keys, is for someone else or
another revision, or is a recovery's list (400). Servers before 0.32.0 ignore them.

**History** (0.7.0 and later). When a version replaces another, the server keeps the one
replaced, as stored, with when it was saved (`saved_at`, seconds since 1970, set by the
server and not signed; absent for versions saved before 0.7.0). It keeps the last 10
earlier versions of each item. `GET …/history` returns
the current version and the kept ones, newest first, to the item's editors and managers;
viewers get only the current version, through sync. Clients verify each version's
signature like any other and leave out ones that fail, so a server can't slip in a version
nobody saved. A version opens with the keys of its time: a folder's members open them all
through the folder's key chain, but someone an item was shared with directly opens only
versions that had a copy for them. Bringing a version back saves its overview and details
as a new version, and doesn't count as a new password (see below), since it isn't one.

**Recently deleted** (0.9.0 and later). Deleting an item saves its deletion marker as
usual, and the server keeps its earlier versions (and passwords to change) for 30 days
after it, then forgets them within the hour (0.19.0 tidies hourly, earlier servers at the
next save); the marker stays, for everyone's devices. `GET /v1/deleted`
lists the items deleted in that time that the caller can change, each with its signed
marker, its last version before it, and when it was deleted. Clients verify both and
decrypt the last version to show it. Saving a live version on top of a deletion marker
brings the item back (to everyone with a key copy, as for any version); clients save the
last version's overview and details, which doesn't count as a new password.
`DELETE /v1/deleted/{id}` forgets a deleted item's history at once, and
`POST /v1/deleted/purge` several items' (0.23.0 and later; older servers answer 405, or
404 before 0.9.0, so clients forget them one at a time). An item the server doesn't have
is a 400 there, never a 404. Items deleted on servers before 0.9.0 lost their history when
deleted, so they can't come back.

**Passwords to change** (0.5.0 and later). New keys protect what's saved afterwards, but
passwords someone already saw can't be taken back. So whenever someone loses access to an
item (any of the ways above, or leaving), the server records an **exposure**: the item,
the user and when (`since`, seconds since 1970). It ends when:

- a version with a new password is saved: the client compares it with the previous
  version's and says so with `PutItemRequest.password_changed`, as only clients can read
  passwords;
- the item is deleted;
- someone who can change the item dismisses it
  (`DELETE /v1/items/{id}/exposures/{user}`), for example when the person only moved to
  another team;
- or, for as long as they can open the item again (and aren't removed from the team), it
  isn't listed.

`GET /v1/exposures` lists them for the items the caller can change (edit or manage), so
the remover sees what they can fix, and the managers of folders the remover can't open see
the rest. Servers before 0.5.0 record nothing and answer 404; clients then show no list.

**Password health** (0.13.0 and later) is worked out by apps from the passwords they can
open, in memory: weak ones (zxcvbn scores them below 3), ones other items share, and ones
set over a year ago. Only that last part comes from the server: it records when each
item's password was last set, when the item is created or saved with `password_changed`,
and `GET /v1/password-ages` lists it for the items the caller can open. Items saved before
0.13.0 count from when they were last saved; before 0.7.0, from nothing.

**Sync** returns feed entries after the cursor, in change-number order, from one
consistent snapshot:

- `item`: the latest version of each changed item the user can open (in their folders,
  their own, or shared with them or their groups directly). An item shared directly
  arrives this way: sharing saved a new version, with a new change number. So does an
  item reached through a group joined after its latest version, at the join's number.
- `joined`: the folder key wrapped for the user, or for a group they're in
  (`via_group`: `{"group_id", "generation"}`), with its `generation` and `chain`, plus the
  folder's info, items and signed `entries` (see Signed members). A folder too big for a
  page comes in parts (see below).
- `left`: drop a folder, keeping its items that were also shared with the user directly.
- `rekeyed`: a folder the user can open has a new key: the new one wrapped for them or
  their group (`via_group`), its generation, the whole chain and the info sealed with it.
  A client takes a `joined` or `rekeyed` for a folder it has had only if it's one of the
  folder's own keys: it opens, isn't of an earlier generation than the one the client
  has, and its chain leads back to the folder's first key. The client remembers that
  key's fingerprint, SHA-256 of `transcript("keystead/folder-key-pin/v1", folder id,
  key)`, for every folder it has had, also after leaving, and keeps it on the device.
  Anyone can wrap a key for an account, the server included; a made-up key has no chain to
  the first one. A folder the client has never had is taken on its key opening alone
  (see Not in this format yet).
- `left_item`: the user lost direct access to an item; with `"moved": true`, it moved to a
  folder they can't open, so drop it whatever folder the local copy names.
- `group`: the user joined a group, or one they're in changed: its `entries`, its current
  secret wrapped for them with its `generation`, and the `chain` to older ones. It comes
  before anything that needs the group's keys.
- `left_group`: forget a group's keys.

Change numbers only go up. From 0.17.0 each is also at least the time it was given out, in
milliseconds since 1970, so a server restored from a backup numbers its new changes past
anything a device saw before the restore, instead of giving the same numbers to other
changes, which devices would skip. When caught up, a page's `cursor` is the newest change
number, from 0.17.0 even if the cursor asked with is higher: that happens only if the
server went back, and the client takes the lower number and says so. Servers before then
answer with the higher one.

**Pages.** A page holds up to `limit` entries (500 unless asked, 1,000 at most) and, from
0.17.0, about 4 MB of items: it ends before the entry that would take it over, though it
always takes one. `more` says to ask again from `cursor`. So an answer stays under the
10 MB that apps before 0.17.0 can read, with one exception, next.

**A big folder, in parts** (0.17.0 and later). A folder with more than a page of items
when someone joins it comes first on a page, alone. A client that asks with `parts=true`
gets the `joined` entry with the first of the folder's items, then pages of `item` entries
with the rest, oldest change first. Until the last part the page's `cursor` is the one
asked with, `more` is true, and `resume` says where the part ended: the client asks again
with the same cursor and `resume` set to it. A `resume` that isn't of the join now first
is ignored, so a client that stopped halfway starts the folder again. The last part has
no `resume` and moves the cursor to the join. Only items from before the join are in the
parts; whatever changed in the folder since follows the join, like any change.

A client that doesn't ask for parts gets all those items on the `joined` entry at once,
as before 0.17.0, however big that is. Servers before 0.17.0 ignore `parts` and send
every joined folder whole, with what changed since; a client reads such an answer up to
256 MB.

The last page also carries the user's `roles` (in each folder, and on each item shared
with them or their groups directly, the highest of the ways in), and from 0.19.0 their
`roles_tag`. A client that sends that back as `roles_tag=…` gets `roles` left out while
they're the same, and keeps its own; older servers ignore it. Every page carries
`rekey_needed` and `group_rekey_needed`, plus, from 0.13.0, `restore`, `recovered_key`,
`escrow_needed` and `escrow_folders` (see Recovering with the owner's help). The prototype in
`prototypes/change-feed` shows why each item arrives exactly once.

**Waiting for changes** (0.31.0 and later). So that apps sync when something changes rather
than every few minutes, `GET /v1/sync/wait?cursor=N&view=V&seconds=S` answers `WaitAnswer`,
`{"changed", "view"}`, as soon as a sync would bring the caller something new. `cursor` is
where their last sync left their feed. `view` is a tag the server makes of everything else
a sync fetches for them: the directory, groups, passwords to change, their settings,
everyone's pictures, and what the feed's last page carries besides entries. The answer is
`"changed": true` with the view as it is now:

- at once if the feed has entries for them past `cursor`, or the server went back to before
  it; if the view differs from `view`; or if `view` is left out;
- otherwise as soon as a write changes either, once writes that come together (an import
  in batches) have had a quarter of a second to land.

Otherwise, after `seconds` (50 unless asked, 55 at most, under the 60 seconds nginx and
many proxies give a server to answer), it's `"changed": false` with the same view. A change
the caller can't see doesn't answer them, so waiting doesn't tell anyone when others are
busy. A client sends back the `view` of an answer only once a sync that started after
that answer has worked, so nothing is taken as fetched before it is; the first wait after
unlocking has none, and is answered at once. A device may wait four times at once: a fifth
is 429. A server stopping answers every wait at once, unchanged. Waiting doesn't renew the
session: a client renews a session half over before it waits, and a wait with an ended
session is 401, after which the client syncs, which signs in again. Servers before 0.31.0
answer 404, and clients sync every few minutes instead.

### Signed members

(0.15.0 and later; `"membership": 1` in `GET /v1/health`.) The server keeps who is in each
folder, but clients hand a folder's key on: to everyone in it when it gets a new key, and
to someone who recovered. A server that could say who the members are could get the key
handed to anyone the owner approved. So who is in a folder is signed, in entries with
numbered revisions like a group's:

```json
{
  "folder_id": "…", "revision": 3, "generation": 1, "key": "…",
  "members": [1, 2], "groups": ["…"], "previous": "…", "signer": 1, "signature": "…"
}
```

`members` are the user ids the folder is shared with directly, and `groups` the groups,
both in ascending order. `key` is a fingerprint of the folder key of `generation`:
SHA-256 of `transcript("keystead/folder-key-pin/v1", folder id, key)`. `previous` is
SHA-256 of the previous entry's signature, left out in the first. The signer's account
signing key signs:

```
transcript("keystead/folder-entry/v1", folder id, revision (4 bytes), generation (4 bytes),
           key fingerprint, number of members (4 bytes), each member's user id, number of
           groups (4 bytes), each group's id, previous, signer)
```

Clients check every entry, oldest first:

- Revision 1 is signed by someone it names, or someone in a group it names. Each later
  one is the next number, names the one before it in `previous`, and is signed by someone
  the one before it names, or someone in a group it names.
- With the same key (same `generation` and `key`), people and groups are only added. An
  entry for the next generation is for a new key, and names those who stay and nobody new.
- Each signer must be in the approved directory, with the keys they had (see Directory).
- Who is in a group comes from the group's own signed members: for an entry the client is
  seeing for the first time on a folder it already has, the group's latest entry (or, for
  a group since deleted, its last); for earlier entries, any of the group's entries, as its
  members may have been others then.

A folder's entries come with it (`joined`, `rekeyed`, and `Members.entries`). A client
takes a folder only if its entries check out, continue the ones the client has, are for
the folder's current key (the latest entry's `generation` and `key` match the key the
client was given) and name the client's account or a group it's in. A folder that has had
entries never goes back to having none.

Every change to who a folder is shared with comes with its next entry, which the server
checks says exactly that change: making a folder (its maker alone), sharing it with a
person or a group (one more name), and giving it a new key (exactly who's in it now).
Removing someone doesn't: they stay named until the folder's next key, which they don't
get. A change without an entry, to a folder that has entries, is refused (409), so apps
before 0.15.0 can't share or re-key such folders.

Clients give a folder's key only to whom its latest entry names. A new key goes to those
of them the server still lists, and a client refuses to make one if the server lists
anyone the entry doesn't name. Someone who recovered gets their copy again only if they're
named. The server's list is only ever taken as who has left.

**Folders from before.** A folder made before 0.15.0 has no entries. One of its managers'
apps signs its first at its next sync (`PUT /v1/folders/{id}/entries`), naming exactly who
the server lists, for the folder's current key. That once, the server's list is taken at
its word. Until then clients open the folder but put nothing new into it, since a folder
only its key vouches for could be anyone's. A manager who has the folder only through a
group signs once the group's own members are signed.

**What this doesn't cover.** A removal is the server's word until the folder's next key. A
device with no history of a folder, such as a new one, checks the entries it's given from
the first, so a server can still show it an earlier state of the folder as the current
one. And clients that only ever talk to a server from before 0.15.0 take its lists at its
word, as before; once a client has seen a server keep signed members, it doesn't go back.

### Older copies

Everything a server hands out is signed, but so is an older copy: an earlier version of an
item, an earlier key of a folder with the entries it had then, a group's entries cut back
to an earlier revision. A server could hand one out as if it were the current one, to put
back a password that was changed or someone who was taken out.

A client keeps the newest it has seen of each item (its `version`), each folder (its key's
`generation` and its latest entry's `revision`) and each group (its latest entry's
`revision`). What it holds says that. When it drops something, after losing a login,
leaving a folder or seeing a group deleted, it remembers how far it had seen it, until it
holds something at least that new again. Then:

- An item older than the client's copy, or than what it remembers of one it dropped, is
  ignored. So is a folder record or group with an earlier generation or fewer entries.
  The client keeps what it has and the sync says so.
- An equal version is the same one, and is taken: as when someone is added back.
- A save answered with an older version than the client's (409) means the server is
  behind. The client sends the version it sealed again, on top of the server's copy
  (`base_version` set to the server's). Its number is past everything the client has
  seen, so every client takes it. Servers before 0.17.0 take only the version right after
  their own, and refuse it (400); the client then says to update the server.
- A save answered 404 says the server doesn't have the item: deleted for good, or a
  server restored from before it existed. The client says so and doesn't re-create it.

**A server restored from a backup** looks exactly like this. Clients keep their newer
copies, follow the server's change numbers down and warn. A device that first syncs again
after new changes were made isn't warned, as nothing it gets is older. What was saved after the backup
was made isn't on the server, and only each author can save their versions again: people
save their recent changes again. Their newer copies are what they edit, and their saves go
past the versions others saw.

**What this doesn't cover.** A device that has never seen something has nothing to compare
with: one that never had a folder, or a new device not added from another and set up
before its account's devices kept copies of what they've seen on the server (see Adding a
device from another), can be shown an older state as the current one. A device set up from
a Recovery Kit is only as safe as the newest copy the server gives it. Only a log of every
change, signed and kept by every device, would close that.

### Signed roles

(0.17.0 and later; `"membership": 2` in `GET /v1/health`.) Before, the entries said who is
in a folder and the server alone said what each may do. A server that lied could let a
viewer's changes through to everyone, or let a viewer share the folder. So an entry also
carries the roles:

```json
{ "…": "as above", "roles": { "members": ["manage", "view"], "groups": ["edit"] } }
```

`roles.members` are the roles of `members`, in their order, and `roles.groups` those of
`groups`. With roles, the signature is over another domain and two more parts, so an
entry can't pass for one without them and its roles can't be taken off:

```
transcript("keystead/folder-entry/v2", …the parts above…,
           each member's role (1 byte each: 1 view, 2 edit, 3 manage), each group's role)
```

Apps before 0.17.0 can't check such an entry: they keep what they have of the folder and
take no change to it until they're updated.

Clients check, with the rest:

- An entry with roles has one for each member and each group, and at least one of them
  is `manage`. Once an entry has roles, every later one does.
- It is signed by someone the entry before makes a manager: by their own role, or that of
  a group they're in. The first entry of a folder is signed by someone it makes a manager
  itself.
- The team's owner may sign an entry that changes roles and nothing else, whether or not
  they're in the folder. That is for a folder whose only manager leaves the team.
- An entry from before roles were signed makes everyone it names a manager, as everyone
  was. The first entry with roles after such ones is signed by anyone they name.

Every change to a folder then comes with its next entry, roles included, and the server
checks they say what its own lists say: sharing with a person or a group (their role),
changing a role (`RoleRequest.entry`, which is new), and a new key (those who stay, as
they were). A change without roles to a folder that has them is refused (409), as is a
change of role without an entry.

**Saving.** A client refuses a version of an item in one of its folders if the most its
author ever was in that folder, by its entries, is a viewer: the version counts as not
signed. The server refuses such a save too (403), also from someone the item is shared
with directly to edit: in a folder with signed roles, a viewer of the folder views its
items. Someone the entries never named passes, as an item in a folder can also be shared
with someone outside it, whose role only the server keeps. And in a folder with signed
roles a client opens an item only through the copy of its key sealed with the folder's
key, never through a copy made out to its own account or a group: whoever wrote a version
that opens either knew one of the folder's keys or kept a copy sealed by someone who did.
A version put there by someone outside, under a key of their own, doesn't open.

**Changing things.** A client signs the next entry of a folder only if the latest makes
its account a manager, whatever the server says.

**Removing a folder's only manager from the team.** The server can't pick the next one:
its choice wouldn't be signed. `GET /v1/users/{id}/removal` lists the folders with signed
roles that the person alone manages and others are in, each with its entries and whom the
server suggests (`promote`: whoever has been in it longest). The owner's client checks
each folder's entries, that they make the person a manager, and that they name the one
suggested; it signs the next entry, the same but with that one a manager, and sends them
with `POST /v1/users/{id}/removal` (`{"promotions": [entry, …]}`). The server makes them
managers in its lists too, takes only a rise to manager, and refuses the removal (409) if
one is missing. The new manager then gives the folder its new key.

**Folders from before.** A folder with entries but no roles gets them from one of its
managers' apps at its next sync: an entry that changes nothing else, with the roles the
server lists (`PUT /v1/folders/{id}/entries`). That once, the server's list of roles is
taken at its word. Someone it no longer lists, who stays named until the folder's next
key, is written down as a manager, like everyone from before roles.

**What this doesn't cover.** Someone who could once edit a folder can still
be passed off as the author of a later version, since nothing signed says when a version
was written. A new device not added from another, which a server can show an earlier
state of a folder (see Older copies), can be shown one from before its roles were signed. (A group's managers were
signed from the start: only the owner, or a manager the previous entry names, signs a
group's next entry; see Groups.)

### Signed roles on items shared directly

(0.32.0 and later; `"membership": 3` in `GET /v1/health`.) Sharing an item with someone
or a group is a version with their copy of its key, which its author signs; their role
there was the server's word alone. A server that lied could let someone it was shared
with to view save a change everyone took. So an item shared directly also has signed
**item entries**, like a folder's: whom it's shared with and each one's role.

```json
{ "item_id": "…", "revision": 2, "members": [3, 5], "groups": ["…"],
  "roles": { "members": ["view", "edit"], "groups": ["edit"] },
  "previous": "…", "signer": 1, "signature": "…" }
```

`members` (sorted) are the people it's shared with directly, its owner aside, and
`groups` (sorted) the groups, with `roles` as a folder entry's. `previous` is SHA-256 of
the previous entry's signature, left out in the first. The signer signs

```
transcript("keystead/item-entry/v1", item id, revision (4 bytes),
           number of members (4 bytes), each member's user id,
           number of groups (4 bytes), each group id, previous, signer,
           each member's role (1 byte each: 1 view, 2 edit, 3 manage), each group's role)
```

An item's entries aren't rooted in themselves, as a folder's are, but in whoever manages
the item apart from them where it is now: its owner, outside folders, or anyone the
folder's signed entries ever made a manager. Clients check, oldest first:

- The first has revision 1; each next one revision one more, the same item, and the
  previous entry's digest. Each is signed by an approved person (see Directory).
- The latest is signed by someone who manages the item apart from its entries, or by a
  manager the entry before names (themselves or through a group they're in), which in
  turn was, back to someone who does. That one vouches for everything before it, which
  its entry follows.

**Saving.** A client refuses a version whose author the item's place doesn't let save
it (its owner, outside folders; the folder's entries, if they name the author) and its
entries never made an editor or a manager: the version counts as not signed. A version
that moves the item is checked where the client last had it too, as moving takes being
able to change it there. A client takes an item's entries only if they go on from those
it has; fewer, or ones that don't follow on, are an older copy, and it keeps its own.

The entries of every item a user sees come with their roles at the end of a sync
(`Roles.item_entries`, under the same tag), and with an item's people
(`Members.item_entries`). A client takes them in before the sync's items, as those may be
by people they make editors, and asks for an item's again before refusing a version of
it.

**Changing things.** Every change to whom an item is shared with, or a role there, comes
with its next entry, signed by the one making it: `PutItemRequest.entry` with the version
that adds or drops a copy, and `RoleRequest.item_entry` with a change of role. The server
checks the entry follows the latest and says what its own lists now say, everyone it
lists (the owner aside) with their role; someone or a group it no longer lists, as after
a removal from the team, may stay named with the role they had. Once an item has entries,
a change without one is refused (409). Dropping the copies of people removed from the
team, or of deleted groups, is anyone's to do and needs none.

**Items from before, and moves.** `PUT /v1/items/{id}/entries` (`{"entry": …}`, managers)
takes an item's first entry, naming whom the server lists now, or its next one, changing
nothing. At each sync, a client signs one wherever it manages an item apart from its
entries: an item shared directly with no entries gets its first, the server's list taken
at its word that once; one whose entries don't trace back to anyone who manages it where
it is now gets the next. That is for an item moved out of its folder: its entries trace
back to the folder's managers, and the mover, its owner now, signs for it again as soon as
it's moved.

**Folders seen from outside** (0.34.0 and later). Someone an item in a folder is shared
with directly, who isn't in the folder, gets the folder's signed entries too, to tell who
may change the item there as its members do: with their roles at the end of a sync
(`Roles.folder_entries`, each folder's oldest first, under the same tag), and with the
item's people (`Members.entries`, for an item in a folder the caller isn't in). A client
checks them as a member checks a folder's (see Signed roles) except for the key fingerprint
they name, which it can't check without the key: the first it's shown are taken at the
server's word, and from then on only entries that go on from those, as with an item's
entries. Its client then refuses a version by someone those entries make no more than a
viewer, and checks the item's own entries back to the folder's managers, where before 0.34.0
it took the server's word for both. Older servers send none, and nothing changes.

**What this doesn't cover.** Someone outside an item's folder takes the server's word for
the folder's members the first time they're shown them, unless their device was added from
another, or set up from the Recovery Kit with another's copy, that had them (see the
handover's `outside_folders`). (They can't save an item in a folder anyway: a client opens
one only through the folder's copy of its key; see Signed roles.) As in folders, someone
who was once an editor can still be passed off as the author of a later version, and a new
device not added from another can be shown an earlier state of an item's entries.

### Personal settings

From 0.24.0 the server keeps each person's personal settings, the same on each of their
devices, without being able to read them: for now, the Password Health findings they
ignore. `PersonalSettings` is `{"version", "sealed"}`: version 0, with `sealed` left out,
until the person saves some. Opened, they're JSON:

```json
{ "health_ignored": { "<item id>": ["weak", "reused", "old"] } }
```

`health_ignored` lists, for each login, the findings about its password the person doesn't
want to be warned about (`weak`, `reused`, `old`), whatever the password is from then on;
a finding not listed shows. Keys an app doesn't know it keeps as they are when it saves,
for newer apps.

`sealed` is `{"nonce", "ciphertext"}`: the JSON sealed with the account's personal key,
XChaCha20-Poly1305 with a random 24-byte nonce, and as associated data

```
transcript("keystead/settings/v1", user id, version)
```

so the server can't pass one person's settings off as another's, or one version as
another.

`PUT /v1/settings` takes `PutSettingsRequest`, `{"base_version", "version", "sealed"}`.
`version` must be `base_version + 1` and the ciphertext at most 256 KB (400 otherwise),
and `base_version` the version the server has, 0 for none: otherwise another device saved
first, and it answers 409. That device then gets the newer version, makes its change again
on top of it (for each login, and each other key, whichever side changed it wins, its own
if both did) and saves that. Removing someone from the team deletes theirs.

Devices keep the settings in their local copy, sealed the same way: the server's latest
version they've seen, and their own changes on top, sealed as the next version, which is
how they're saved. So changes work offline, and reach the server at the next sync. A
server before 0.24.0 answers 404: changes stay on that device until it's updated, and apps
say so. A server with an older version than a device has seen (restored from a backup)
gets the device's settings saved on top of what it has. Settings that don't open, sealed
with the personal key an account had before a recovery, count as none.

### A person's picture

From 0.28.0 each person may give themselves a picture, which everyone in the team sees
beside their name. A picture isn't secret, as a name isn't: the server keeps it as it comes
and anyone in the team may fetch it. `Avatar` is

```json
{ "user_id": 2, "version": 3, "png": "<base64url>", "revision": 0, "signature": "<base64url>" }
```

`png` is a PNG 128 pixels square of at most 64 KB, drawn again by the device from whatever
picture the person chose (its middle cropped square), nothing of the original kept; empty
when they took their picture away. `version` is 1 for their first picture and one more each
time they change it or take it away. `signature` is their Ed25519 signature, with their
keys at their directory entry's `revision`, over

```
transcript("keystead/avatar/v1", user id, revision, version, SHA-256(png))
```

so the server can't put a picture on someone, nor change one. Apps keep a picture only if
it verifies against its owner's approved directory entry (see Directory), at the revision
the entry has now, and never take an older version than one they have: an earlier picture
was signed too. A picture signed with keys someone had before a recovery counts as none
until they set one again, over the version the server has. After a change of their
Recovery Kit (see Changing a Recovery Kit), the device that made it, which checked their
picture against the old keys, signs it again with the new ones as the next version, once
the directory lists them, so it stays.

`GET /v1/avatars` gives `Avatars`, `{"avatars": [Avatar, ...]}`, everyone's as each last set
it, with a tag (see `/v1/sync`) so a device gets the list only when it changed.
`PUT /v1/avatar` takes `PutAvatarRequest`, `{"base_version", "avatar"}`: the caller's own
picture (403 for anyone else's), a PNG within the size or empty (400 otherwise), as
`base_version + 1` over the version the server has, 0 for none, and 409 if another of their
devices set it first: that device gets the list and sets its picture again over the newer
version. Removing someone from the team deletes theirs. Devices keep everyone's verified
pictures in their local copy, unencrypted, so a lock screen can show its owner's before
unlocking. A server before 0.28.0 answers 404, and apps don't offer pictures.

## Not in this format yet

- Groups inside groups (on purpose: no loops, and access stays easy to follow).
