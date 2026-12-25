---
title: How Keystead works
description: What Keystead encrypts, where its keys live, how people trust each other's keys, and what the server and Cloudflare can and can't see.
---

# How Keystead works

All encryption and decryption happens on people's devices. The server stores and passes along only encrypted data, and never holds a key that can open it. This page explains how, in plain terms; the precise version is the [data format spec]({{github}}/blob/main/docs/format.md).

<div class="flow-line"><span>Mac, PC or CLI</span><i>encrypts</i>→<span>HTTPS</span>→<span>Keystead server</span><i>stores what it can’t read</i>→<span>Other people’s devices</span><i>decrypt</i></div>

## Your account lives on your devices

Each account starts as **32 random bytes, the account secret**, made on the device that sets it up. From it Keystead derives your keys: one to receive encrypted keys from others (X25519), one to sign what you do (Ed25519), and one only you can make, which seals your own logins outside folders.

The secret never reaches the server. On each device it's kept wrapped by that device's hardware:

| Device | Where the secret is kept | What opens it |
| --- | --- | --- |
| Mac | Wrapped for a key in the Mac's Secure Enclave, which never leaves it | Touch ID or the Mac's password, or a Keystead password you choose |
| Windows PC | Wrapped with a key from a Windows Hello signature; the PC's sign-in key is in its TPM | Windows Hello (PIN, face or fingerprint), or a Keystead password the TPM checks |
| Windows PC without a TPM | Sealed for a long Keystead password with Argon2id, and the sign-in key with it. Only on teams whose owner allows it | That password alone |
| Command line | On a Mac, in your login Keychain; elsewhere in a file only you can read, not encrypted | Your Mac login, or your user account |

A second device gets the secret from one you already have, sealed so only the new device can open it, or from your [Recovery Kit](/docs/account/recovery-kit/): the same secret written as 24 words.

## Logins are encrypted one by one

Every version of a login has a key of its own. A login is two encrypted parts:

- **The overview**: name, website, username, description and the names of its fields. Apps decrypt these once you unlock, to list and search them.
- **The details**: password, notes, one-time code setup and hidden fields, decrypted only when you show or copy them.

Each part is sealed with **XChaCha20-Poly1305**, bound to the login, its version and which part it is, so the server can't swap parts between logins or pass off an old version as a new one.

The login's key travels with it, once for each way in: sealed with its folder's key, or with your personal key for a login of your own, and wrapped (with **HPKE**, RFC 9180) for each person and group it's shared with directly.

## Folders and groups share keys, not passwords

A folder has a key, wrapped for each member and each group it's shared with. A group has a secret, wrapped for each person in it, from which its own keys are derived; sharing with a group is one copy of a key, however many people are in it.

**When someone loses access**, the folder or group gets a new key, so they can't read anything saved afterwards. New keys can't take back passwords they already saw, so Keystead lists those under **To Change** for everyone who can change them, until a new password is saved. See [When someone leaves](/docs/team/leaving/).

## Trusting each other's keys

A server that can't read anything could still lie about whose key is whose. Keystead doesn't take its word:

- **Fingerprints.** Every account has one, eight groups of four characters such as `3f2a-9c1e-5b7d-4e8a-9c21-07bd-e14f-6a30`, made from its public keys. Comparing it, in person or on a call, proves a key belongs to who you think.
- **Invites carry keys.** An invite line carries the owner's fingerprint and a key made for that invite, so the person joining knows they're talking to the right team, and the owner's app approves them on its own: the invite's key proves the keys they joined with are theirs.
- **Signed membership.** Who is in each folder and group, and their roles, are signed by the people who manage them. Apps hand keys only to the people those signatures name and go by the signed roles, so a change made by someone who may only view is ignored.
- **No going back.** Apps keep the newest copy they've seen of every login, folder and group, and say so if the server hands them an older one.

## Signing in

Each device has its own sign-in key: in the Secure Enclave on a Mac, in the TPM on a Windows PC (or, on a PC without one, sealed for its Keystead password). To sign in it signs a random challenge from the server and gets a session that lasts 15 minutes, which it renews without its key for up to 24 hours. After that it signs in with its key again; on a Mac, Keystead locks and asks you to unlock rather than macOS asking out of the blue.

## What the server and Cloudflare can see

In [production](/docs/server/production/), HTTPS ends at Cloudflare, so Cloudflare can read the requests just as the server can. Neither can read what's encrypted.

::: columns
### They see

- People's names, public keys, fingerprints and pictures
- Group names, and who is in which folder and group, with roles
- Encrypted logins and folders, their sizes and when they change
- Session tokens, and which device syncs when
@col
### They can't see

- Passwords, notes, one-time codes and custom fields
- Login names, websites and usernames
- Folder names
- Your account secret or Recovery Kit
:::

A backup of the server's database is everything it knows. It reveals no passwords, but without it your team starts over: see [Backups](/docs/server/backups/).

## Built on established cryptography

Keystead uses well-known constructions through established Rust crates, and no home-made cryptography: HPKE (X25519, HKDF-SHA256, ChaCha20-Poly1305), XChaCha20-Poly1305, Ed25519 signatures, ECDSA P-256 for hardware keys, HKDF-SHA256, BIP 39 words for the Recovery Kit, and Argon2id for exported KeePass files. The apps share one Rust core with the command line tool, so the same code does the cryptography everywhere.

::: warning No independent audit yet
Keystead is early software and hasn't had an independent security audit. Weigh that before trusting it with everything, and keep an [encrypted export](/docs/use/import-export/#exporting) of your passwords somewhere safe for now.
:::
