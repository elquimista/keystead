---
title: Keystead for Mac
nav: Mac
description: Install Keystead on a Mac - download the zip, move it to Applications, and choose Open Anyway the first time, since it isn't notarized yet - then get in, unlock and find your way around.
---

# Keystead for Mac

A native Mac app, with a main window and a menu bar icon. It runs on Macs with Apple silicon or Intel, on **macOS 14 or later**, and keeps your account's keys in the Mac's Secure Enclave.

!shot mac-main | Keystead's main window: the sidebar with All Logins, folders and Team, a list of logins, and a login's details with its password hidden | Made-up demo data.

## Installing

::: steps
1. **Download** `Keystead-{{version}}-macos.zip` from the [latest release]({{github}}/releases/latest).
2. **Open the zip**, which unpacks Keystead, and **move Keystead to Applications**.
3. **Open Keystead.** The first time, macOS says it can't check the app for malware and won't open it. Choose **Done**.
4. **Open Anyway.** In **System Settings › Privacy & Security**, scroll to Security and choose **Open Anyway** next to Keystead. Confirm when macOS asks, with your password or Touch ID. Keystead opens.
:::

::: note Why macOS asks
Keystead is signed, but not notarized by Apple yet: that takes Apple's paid Developer ID program. So macOS asks you to choose Open Anyway once for each new version you download. Since macOS 15, System Settings is the only way past that warning; right-clicking the app and choosing Open no longer does it.
:::

### Checking the download

Each release has the zip's SHA-256 checksum beside it, `Keystead-{{version}}-macos.zip.sha256`. Compare it in Terminal:

```sh
shasum -a 256 Keystead-{{version}}-macos.zip
```

Or confirm that the repository's release workflow built it from the release's tag, with the [GitHub CLI](https://cli.github.com):

```sh
gh attestation verify Keystead-{{version}}-macos.zip --repo elquimista/keystead
```

## Getting in

The first time Keystead opens, it offers four ways in:

| Choose | When |
| --- | --- |
| **Join a team** | Someone sent you an invite line. See [Invite and join](/docs/team/invite/#joining). |
| **Set up a new team** | You run the server and have its setup code. See [Claim the server](/docs/server/setup-code/). |
| **Add this Mac** | You already use Keystead on another computer. See [Devices](/docs/account/devices/#adding-a-device). |
| **Recover your account** | You have your Recovery Kit, or your team owner's help. See [Recovery Kit](/docs/account/recovery-kit/#recovering-on-a-new-device). |

!shot mac-welcome | Keystead's welcome screen on a Mac, offering Join a team, Set up a new team, Add this Mac and Recover your account | The welcome screen: four ways in.

Each then asks how you'll unlock Keystead: **Touch ID or your Mac's password**, or **a Keystead password** of your own, for a Mac you use over remote connections, whose apps can type your Mac's password for you. [More on unlocking](/docs/account/unlocking/).

## Finding your way around

- **The main window.** Folders and people on the left, logins in the middle, the one you pick on the right. Double-click a login, or press <kbd>Return</kbd> or <kbd>⌘</kbd><kbd>C</kbd>, to copy its password.
- **The menu bar icon** opens a panel to search and copy without the window. Settings › General can turn the Dock icon off, leaving only the menu bar icon.
- **Quick search**, <kbd>⇧</kbd><kbd>⌘</kbd><kbd>Space</kbd>, opens a search box over any app; <kbd>Return</kbd> copies the password and puts you back where you were, ready to paste.

!shot mac-panel | Keystead's menu bar panel: the person's name and server, a search field, recently copied logins and the rest | The menu bar panel. Your picture, name and server head it, then the logins you copied lately.

More in [Copying and quick search](/docs/use/copy-and-search/).

## Updates

From 0.52.0, Keystead installs updates itself: **Keystead › Check for Updates…**, and once a day on its own. See [App updates](/docs/apps/updates/).

## Signing out

**Vault › Sign Out** (also under **People › You** and **Settings › Account**), after a confirmation and Touch ID or your password. The server forgets this Mac, and the account's files and keys on it are deleted. Coming back takes your Recovery Kit, or adding the Mac from another of your devices.
