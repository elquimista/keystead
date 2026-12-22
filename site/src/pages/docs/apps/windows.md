---
title: Keystead for Windows
nav: Windows
description: Install Keystead on a Windows PC - the installer or the portable zip, for x64 or ARM64 - get past SmartScreen with Run anyway, then get in, unlock and find your way around.
---

# Keystead for Windows

A native Windows 11-style app, with the same features as the Mac's and a search panel by the clock. It runs on **Windows 10 version 2004 or later, or Windows 11**, on x64 PCs and on PCs with an ARM processor, and keeps this PC's keys in its TPM.

!shot win-main | Keystead's main window on Windows: the navigation pane with All logins, folders and Team, the list of logins, and GitHub's details with its password hidden | Made-up demo data.

## Which download

Each release has the app for **x64** PCs and for PCs with an **ARM64** processor, such as a Snapdragon. **Settings › System › About** says which yours has. Each comes two ways:

| Download | What it is |
| --- | --- |
| `Keystead-{{version}}-windows-x64-setup.exe`<br>`Keystead-{{version}}-windows-arm64-setup.exe` | **The installer.** Installs Keystead for you alone, without an administrator, to `%LOCALAPPDATA%\Programs\Keystead`, with a shortcut in the Start menu and an entry in **Settings › Apps** to uninstall it. |
| `Keystead-{{version}}-windows-x64.zip`<br>`Keystead-{{version}}-windows-arm64.zip` | **Portable.** One file, `Keystead.exe`. Drag it out of the zip to a folder of its own, open it there, and pin it to Start or the taskbar if you like. |

Either way .NET is inside, so nothing else needs installing. The installed app starts a little faster: the portable exe unpacks its libraries to `%TEMP%` the first time it starts.

## Installing

::: steps
1. **Download** the installer or zip for your PC from the [latest release]({{github}}/releases/latest).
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

- **A TPM**, which every Windows 11 PC has: Keystead keeps the PC's sign-in key there, where it can't be copied.
- **Windows Hello** (a PIN is enough) to unlock, or a **Keystead password** of your own: for Remote Desktop, where Windows Hello can't be used, and for PCs without it.

## Getting in

The first time Keystead opens, its welcome page offers **Join a team**, **Set up a new team**, **Add this PC** and **Recover your account**, as on the Mac. Each then asks how you'll unlock Keystead: Windows Hello, or Windows Hello or a Keystead password; where Windows Hello isn't set up or can't be used, the password alone. See [Invite and join](/docs/team/invite/#joining) and [Unlocking](/docs/account/unlocking/).

!shot win-welcome | Keystead's welcome page on Windows, offering Join a team, Set up a new team, Add this PC and Recover your account | The welcome page: four ways in.

## Your account stays put

Your account isn't in the app: it stays in `%LOCALAPPDATA%\Keystead`. Updating, uninstalling, moving the exe, or going from the portable exe to the installer keeps it. The two are the same app, so only one runs at a time; starting Keystead again shows its window instead of a second copy.

## Finding your way around

- **The window** follows Windows 11's own apps: a navigation pane, the list, and the login you pick, with its search in the title bar.
- **Shortcuts** follow KeePass's: <kbd>Ctrl</kbd><kbd>C</kbd> copies the password, <kbd>Ctrl</kbd><kbd>B</kbd> the username, <kbd>Ctrl</kbd><kbd>T</kbd> the one-time code; <kbd>Ctrl</kbd><kbd>U</kbd> opens the website. <kbd>Enter</kbd> or a double-click copies the password too.
- **Quick search**, <kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>Space</kbd>, opens a search box over any app.
- **The notification area.** Keystead's icon by the clock opens a panel to search and copy without the window. Windows 11 keeps a new icon in the overflow (the **^** by the clock) until you drag it out, or turn it on in **Settings › Personalization › Taskbar › Other system tray icons**.
- **Closing the window** keeps Keystead running by the clock, so quick search and the panel still work; the first time, a notification says so. Quit from the icon's right-click menu, or turn this off in the account page's General section.

!shot win-quicksearch | Keystead's quick search on Windows, with "aws" typed and AWS root found, and the keys for copying its password, username, code and website | Quick search, over any app. The hints at its foot say which key copies what.

More in [Copying and quick search](/docs/use/copy-and-search/).

## Updates

From 0.52.0, Keystead installs updates itself, whether installed or portable: see [App updates](/docs/apps/updates/).
