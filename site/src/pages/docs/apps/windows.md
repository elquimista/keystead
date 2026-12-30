---
title: Keystead for Windows
nav: Windows
description: Install Keystead on a Windows PC - the installer or the portable zip, for x64 or ARM64 - get past SmartScreen with Run anyway, then get in, unlock and find your way around.
---

# Keystead for Windows

A native Windows 11-style app, with the same features as the Mac's and a search panel by the clock. It runs on **Windows 10 version 2004 or later, or Windows 11**, on x64 PCs and on PCs with an ARM processor, and keeps this PC's keys in its TPM, or behind a long password [on a PC without one](#without-a-tpm).

!shot win-main | Keystead's main window on Windows: the navigation pane with All logins, folders and Team, the list of logins, and GitHub's details with its password hidden | Made-up demo data.

## Which download

Each release has the app for **x64** PCs and for PCs with an **ARM64** processor, such as a Snapdragon. **Settings › System › About** says which yours has. Each comes two ways:

| Download | What it is |
| --- | --- |
| [`Keystead-{{version}}-windows-x64-setup.exe`]({{download}}/Keystead-{{version}}-windows-x64-setup.exe)<br>[`Keystead-{{version}}-windows-arm64-setup.exe`]({{download}}/Keystead-{{version}}-windows-arm64-setup.exe) | **The installer.** Installs Keystead for you alone, without an administrator, to `%LOCALAPPDATA%\Programs\Keystead`, with a shortcut in the Start menu and an entry in **Settings › Apps** to uninstall it. |
| [`Keystead-{{version}}-windows-x64.zip`]({{download}}/Keystead-{{version}}-windows-x64.zip)<br>[`Keystead-{{version}}-windows-arm64.zip`]({{download}}/Keystead-{{version}}-windows-arm64.zip) | **Portable.** One file, `Keystead.exe`. Drag it out of the zip to a folder of its own, open it there, and pin it to Start or the taskbar if you like. |

Either way .NET is inside, so nothing else needs installing. The installed app starts a little faster: the portable exe unpacks its libraries to `%TEMP%` the first time it starts.

## Installing

::: steps
1. **Download** the installer or zip for your PC, from [Which download](#which-download).
2. **Open it.** Windows says it protected your PC, because the app isn't signed yet.
3. **Choose More info, then Run anyway.** Windows asks once for each new version you download.
4. With the installer, follow its pages; Keystead is then in the Start menu.
:::

::: note Why SmartScreen asks
Signing a Windows app takes a code-signing certificate, which Keystead doesn't have yet. Until it does, SmartScreen warns about each new version the first time it opens. With the installer, Windows asks when setup opens rather than each time a new version's exe does.
:::

### Checking the download

Each file has its SHA-256 checksum beside it, as a `.sha256` file. In PowerShell:

```powershell
(Get-FileHash Keystead-{{version}}-windows-x64-setup.exe).Hash
```

Or confirm that the repository's release workflow built it from the release's tag, with the [GitHub CLI](https://cli.github.com):

```powershell
gh attestation verify Keystead-{{version}}-windows-x64-setup.exe --repo elquimista/keystead
```

## What it needs

- **A TPM 2.0**, a security chip Windows 11 asks for and most PCs made since 2016 have: Keystead keeps the PC's sign-in key there, where it can't be copied. If yours is missing or turned off, see [PCs without a TPM](#without-a-tpm).
- **Windows Hello** (a PIN is enough) to unlock, or a **Keystead password** of your own: for Remote Desktop, where Windows Hello can't be used, and for PCs without it.

## Getting in

The first time Keystead opens, its welcome page offers **Join a team**, **Set up a new team**, **Add this PC** and **Recover your account**, as on the Mac. Each then asks how you'll unlock Keystead: Windows Hello, or Windows Hello or a Keystead password; where Windows Hello isn't set up or can't be used, the password alone. See [Invite and join](/docs/team/invite/#joining) and [Unlocking](/docs/account/unlocking/).

!shot win-welcome | Keystead's welcome page on Windows, offering Join a team, Set up a new team, Add this PC and Recover your account | The welcome page: four ways in.

## PCs without a TPM {#without-a-tpm}

If Keystead says this PC's security chip isn't available, it may only be turned off. To check, press <kbd>Windows</kbd><kbd>R</kbd>, type `tpm.msc` and press <kbd>Enter</kbd>: it says whether Windows finds a TPM, and its version.

- **Turned off:** in the PC's UEFI (BIOS) settings, often under Security, turn on what's called **TPM**, **Security Device**, **Intel PTT** or **AMD fTPM**. Microsoft's [guide to turning on TPM 2.0](https://support.microsoft.com/windows/enable-tpm-2-0-on-your-pc-1fd5a332-360d-4f46-a1e7-ae6b0c90645c) shows how to get there.
- **TPM 1.2:** too old to make the keys Keystead uses. Some PCs can switch theirs to 2.0 in the same settings, or with an update from their maker.

If the PC really has none, a **Keystead password** can protect its keys instead, from 0.55.0 on (server and app). It takes the owner's say, because it's weaker:

- **Someone with a copy of the PC's disk can try passwords as long as they like.** A TPM stops them after a few; nothing here does. Each try is made slow (Argon2id with 256 MB of memory), and the password has to be long: at least 15 characters and hard to guess. **Suggest a password** picks five random words.
- **Windows Hello can't unlock Keystead there**, as its PIN is short and could be guessed the same way.
- **Turn on BitLocker or device encryption** if the PC has it, so its disk is no use to someone who takes it.

**The owner allows it** on their account page, under Devices, on Windows; under **People › You** on a Mac; or with `keystead devices without-tpm allow`. It's off until then, except on a team set up from such a PC. Those devices say **No TPM** in the device list, and the owner sees who has one under People. Turning it off again keeps the PCs already added: remove those yourself. An owner left with only their [Recovery Kit](/docs/account/recovery-kit/) can recover on such a PC either way. The server goes by what each app says about itself, as it can't look inside a PC.

Later, if the PC gets a TPM, sign out of Keystead on it and add it again.

## Your account stays put

Your account isn't in the app: it stays in `%LOCALAPPDATA%\Keystead`. Updating, uninstalling, moving the exe, or going from the portable exe to the installer keeps it. The two are the same app, so only one runs at a time; starting Keystead again shows its window instead of a second copy.

## Finding your way around

- **The window** follows Windows 11's own apps: a navigation pane, the list, and the login you pick, with its search in the title bar.
- **Shortcuts** follow KeePass's: <kbd>Ctrl</kbd><kbd>C</kbd> copies the password, <kbd>Ctrl</kbd><kbd>B</kbd> the username, <kbd>Ctrl</kbd><kbd>T</kbd> the one-time code; <kbd>Ctrl</kbd><kbd>U</kbd> opens the website. <kbd>Enter</kbd> or a double-click copies the password too. <kbd>Ctrl</kbd><kbd>1</kbd> to <kbd>Ctrl</kbd><kbd>8</kbd> go to the navigation pane's pages, from All logins to Groups.
- **Quick search**, <kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>Space</kbd>, opens a search box over any app.
- **The notification area.** Keystead's icon by the clock opens a panel to search and copy without the window. Windows 11 keeps a new icon in the overflow (the **^** by the clock) until you drag it out, or turn it on in **Settings › Personalization › Taskbar › Other system tray icons**.
- **Closing the window** keeps Keystead running by the clock, so quick search and the panel still work; the first time, a notification says so. Quit from the icon's right-click menu, or turn this off in the account page's General section.

!shot win-quicksearch | Keystead's quick search on Windows, with "aws" typed and AWS root found, and the keys for copying its password, username, code and website | Quick search, over any app. The hints at its foot say which key copies what.

More in [Copying and quick search](/docs/use/copy-and-search/).

## Updates

From 0.52.0, Keystead installs updates itself, whether installed or portable: see [App updates](/docs/apps/updates/).
