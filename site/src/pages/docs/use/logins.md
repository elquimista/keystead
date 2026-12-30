---
title: Working with logins
nav: Logins
description: Add and edit logins in Keystead - passwords and the generator, one-time codes, custom fields, tiles and website icons, sign-ins without a password, related logins - and use history, Recently Deleted, Archive and Password Health.
---

# Working with logins

A login keeps a name, a website, a username and a password, and, as you need them, a description, notes, a one-time code, custom fields and links to other logins. Everyone who has a login sees the same thing.

## Adding and editing

**+** (<kbd>⌘</kbd><kbd>N</kbd> on a Mac, <kbd>Ctrl</kbd><kbd>N</kbd> on Windows) adds a login to the folder you're in, at the top of the list; outside folders it's yours alone until you share it. **Edit** (<kbd>⌘</kbd><kbd>E</kbd> or <kbd>Ctrl</kbd><kbd>E</kbd>) turns a login's rows into fields where they stand. Leaving a login with unsaved changes asks whether to save them.

**Duplicate** (<kbd>⌘</kbd><kbd>D</kbd> on a Mac, <kbd>Ctrl</kbd><kbd>D</kbd> on Windows; in the right-click and **More** menus on both) starts a copy of a login with everything it keeps, its password, one-time code and icon too, named "… copy" on a Mac and "… - Copy" on Windows. It's added only when you save it, in the same folder, or yours alone if you can't add logins there. It isn't shared with the people the original was shared with directly; a folder's people have it as they have the folder.

**Generate**, beside the password while editing, makes a random one, hidden until shown. Its arrow sets the length (8 to 256) and whether digits and symbols go in with the letters. Each kind it uses appears at least once, and look-alikes such as `l`, `I`, `O`, `0` and `1` are left out.

The password and notes stay hidden until you show them, and are decrypted only then.

## What a login can keep

| Part | What it's for |
| --- | --- |
| **Description** | What the login is for, in a few words. Shown without asking and found by search, so secrets belong in the notes. |
| **Notes** | Hidden until shown, never searched. |
| **One-time code** | The setup of a site's two-factor codes: paste the secret key it shows, or read its QR code from a screenshot. The login then shows the current code, with the seconds it has left, and copies it as it copies the password. |
| **Custom fields** | Fields of its own, such as a PIN or a recovery code, each as hidden as the password. One that isn't secret, such as an account number, can be shown instead: open the lock on its row while editing. |
| **A password's name** | When "Password" doesn't fit: Passcode, Passphrase, PIN or any other. |
| **Sign in with** | For a site with no password of its own: a code or link sent by email, or an account elsewhere such as Google, Apple, Microsoft or GitHub, linked to the login that holds that mailbox or account. |
| **Related logins** | Other logins it goes with, each with a label: the phone line its number is on, the mailbox its recovery email is. The other login lists what depends on it. |
| **A tile** | One of twelve colours, a symbol, an emoji, or the website's own icon, which each computer fetches from the site itself, once, and keeps in the login, encrypted. The server never fetches anything. |

## History

The server keeps each login's last 10 earlier versions: when each was saved, by whom, and what changed. **History…** (<kbd>⌘</kbd><kbd>Y</kbd> or <kbd>Ctrl</kbd><kbd>H</kbd>) shows them, with their secrets hidden as on the login's page; **Restore This Version…** saves one as a new version. For a login's editors and managers.

!pair mac-history win-history | The History sheet in Keystead for Mac: versions on the left with who saved each and what changed, and the picked version's fields on the right | GitHub's History in Keystead for Windows: versions on the left, the picked version's fields on the right | A login's history: who changed what, and when.

## Recently Deleted

A deleted login is gone for everyone who could open it, but stays in **Recently Deleted** for 30 days, for everyone who could edit it, with who deleted it and when. **Recover** brings it back for everyone who had it. **Delete…** deletes it for good.

## Archive

A login whose account is closed or no longer used can be **archived** instead of deleted. It keeps everything, its folder, sharing and history included, but leaves the lists and search for everyone who has it, and waits under **Archive**, saying why and when. **Unarchive** puts it back. A whole folder can be archived too.

## Password Health

**Password Health** lists the logins you can change whose password is **weak**, **reused** for other logins, or **unchanged for over a year**. It's worked out on your computer after unlocking, and nothing about the passwords leaves it. Each login's page shows what's wrong at the top, with **Change Password**.

A finding you can't do anything about, such as a PIN that can only be six digits, can be **ignored**. It's then listed apart, on each of your devices, and a new kind of problem with that password still shows.

!pair mac-health win-health | Password Health in Keystead for Mac, listing logins with weak, reused or old passwords | Password health in Keystead for Windows, listing logins with weak, reused or old passwords | Password Health: what to change first.

[To Change](/docs/team/leaving/#to-change), next to it, lists the passwords someone who lost access could still know.
