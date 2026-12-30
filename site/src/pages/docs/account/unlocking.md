---
title: Unlocking and locking
nav: Unlocking and auto-lock
description: How Keystead unlocks - Touch ID or the Mac's password, Windows Hello, or a Keystead password for remote sessions - and when it locks on its own.
---

# Unlocking and locking

Keystead opens your account with your device's own security hardware, so unlocking is the same gesture you already use for your computer.

## On a Mac

- **Touch ID, or your Mac's password.** The default. Two Secure Enclave keys per Mac, one to sign in to the server and one to open your account's secret; one approval covers both.
- **A Keystead password**, for a Mac you use over remote connections, whose apps can type your Mac's password for you. Your Mac's password then opens nothing: Touch ID still unlocks, and the Keystead password, which the Secure Enclave checks, does the rest. Choose it while setting up, or later in **Settings › Security › Use a Keystead Password…**; **Use Mac Password Instead…** goes back.

Forgot your Keystead password? Touch ID still unlocks; without it, your [Recovery Kit](/docs/account/recovery-kit/).

!shot mac-lock | Keystead's lock screen on a Mac: the person's picture and name, and Unlock with Touch ID | The lock screen, laid out as the Mac's login window.

## On Windows

- **Windows Hello**: your PIN, face or fingerprint. Keystead waits for you to choose **Unlock with Windows Hello**, a click or <kbd>Enter</kbd>, rather than asking as soon as it opens.
- **A Keystead password**, for Remote Desktop, where Windows Hello can't be used, and for PCs without Windows Hello. It's checked by the PC's TPM, whose protection against guessing stops repeated tries: after the fifth wrong one in a row, each try waits longer, up to 15 minutes. Set it, change it or go back to Windows Hello alone in the account page's **Security** section.
- **A Keystead password alone**, on a [PC without a TPM](/docs/apps/windows/#without-a-tpm). There it has to be a long one, at least 15 characters, and Windows Hello can't take its place.

!shot win-chooseunlock | Choose how to unlock Keystead on Windows: Windows Hello, or Windows Hello or a Keystead password | Setting up a PC asks how you'll unlock Keystead.

Forgot it? Windows Hello still unlocks; without it, your Recovery Kit. Resetting Windows Hello's PIN ("I forgot my PIN") deletes its key, and the PC is added to your account again.

## Locking on its own

Keystead locks after **5 minutes** without your using it, whatever else you do on the computer. Change that in **Settings › Security** on a Mac, or the account page's Security section on Windows: from 1 minute to 4 hours, or only when the screen locks.

It also locks at once when:

- the screen locks, or another user takes over the screen;
- the computer or its display goes to sleep;
- on Windows, a Remote Desktop session is left.

Locking because you stepped away also clears the clipboard if it still holds a password Keystead copied.

!shot mac-security | Keystead's Settings window on the Security tab: Unlock with Touch ID or your Mac password, Use a Keystead Password, and Lock after not using Keystead for 5 minutes | Settings › Security on a Mac.

## Signing in again

Every 24 hours, and after the server restarts, a device signs in to the server with its key again. Rather than macOS asking for Touch ID out of the blue, the Mac app locks and says why; unlocking signs in. With a Keystead password, it signs in by itself and stays unlocked.

## Locking by hand

- **Mac:** the lock at the foot of the sidebar, <kbd>⇧</kbd><kbd>⌘</kbd><kbd>L</kbd>, or the menu bar panel.
- **Windows:** **Lock** beside your name at the foot of the navigation pane, or <kbd>Ctrl</kbd><kbd>L</kbd>.
- Locking forgets everything decrypted: passwords shown, Back and Forward, and the Recovery Kit if it was open.
