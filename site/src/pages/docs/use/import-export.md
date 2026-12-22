---
title: Import and export
description: Move to Keystead from Passbolt, KeePass or KeePassXC with a KDBX file, and keep an encrypted KeePass export of every login you can open.
---

# Import and export

Keystead reads and writes KeePass files (`.kdbx`), the format KeePass, KeePassXC and Passbolt's export share. Everything is decrypted in memory only: nothing decrypted is written to disk.

## Importing {#importing}

Keystead imports a **Passbolt export** in the KDBX format, or a **KeePass or KeePassXC** file, with its passphrase.

::: steps
1. **From Passbolt**, export in the KDBX format, with a passphrase. From KeePass or KeePassXC, use your database file as it is.
2. **In Keystead**, choose **File › Import Logins…** on a Mac, or **Import…** on the Windows app's account page, pick the file and enter its passphrase.
3. **Check what it will do.** Keystead shows which folders the logins go into (new ones marked), and which are already here and left out. On Windows and the command line, logins in no folder can go into a folder of their own.
4. **Import.** A bar shows how far it's got; **Stop** stops after the batch under way.
:::

- **Folders become folders**: Passbolt's nested folders are named like "Engineering / Databases". New folders are yours alone until you share them; Passbolt's sharing doesn't come with the export, so share the folders with your groups afterwards.
- **One-time codes come along**, and other fields, such as Passbolt's custom fields, become custom fields.
- **Importing twice adds nothing**: logins already here are left out. So a stopped import can just be run again.

```sh
keystead import passbolt-export.kdbx                              # asks for the export's passphrase
keystead import passbolt-export.kdbx --unfiled-folder Imported    # logins in no folder go here
```

## Exporting {#exporting}

Export every login you can open to a new KeePass file, encrypted with a passphrase you choose. Folders become groups, and one-time codes and custom fields come along; KeePassXC and KeePass open it, and Keystead imports it back.

- **Mac:** **File › Export Logins…**, after Touch ID.
- **Windows:** **Export…** on the account page: a passphrase twice, where to save, then Windows Hello.
- **Command line:** `keystead export keystead-backup.kdbx`, which asks for a passphrase of at least 12 characters, twice.

The file is encrypted before it's written, with Argon2id over 128 MiB for each guess at the passphrase, and only you can read it. The command line never overwrites an existing file.

::: tip Keep one while Keystead is young
Keystead is early software. An encrypted export, kept somewhere safe and refreshed now and then, means your passwords never depend on one program.
:::
