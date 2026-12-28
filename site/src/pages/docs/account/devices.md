---
title: Your devices
nav: Devices
description: Use your Keystead account on more than one computer - add a device from one you have, rename devices, remove a lost one, and sign out.
---

# Your devices

One account can be on several computers: a Mac, a Windows PC and the command line, in any mix. Each device has keys of its own, and your account's secret reaches a new one sealed so only it can open it.

## Adding a device {#adding-a-device}

From a device that already has your account, without the Recovery Kit (needs a 0.8.0 server):

::: steps
1. **On the device you have**, choose **Add a Device…**: under **People › You**, below Your devices, on a Mac; on the account page on Windows; `keystead devices add` on the command line. It shows a line.
2. **On the new device**, choose **Add this Mac** or **Add this PC** on the welcome page, and paste the line. It shows a short code.
3. **Back on the device you have**, type or paste that code and confirm with Touch ID, Windows Hello or your password. Your account goes across, sealed so only the new device can open it.
4. **The new device** sets itself up and asks how you'll unlock it. Your devices list it once it has.
:::

!pair mac-addthismac win-addthispc | The Add This Mac page in Keystead for Mac, with a box for the line from your other device | The Add this PC page in Keystead for Windows, with a box for the line from your other device | On the new device: paste the line, then type its code on the one you have.

The code isn't secret: it only proves you're pairing the device you think. A wrong code changes nothing. From the command line, the new machine runs `keystead add-device <server> <token> --owner <owner's fingerprint>` with the line's values.

What your first device has already seen goes with the account, signed by it, so the new device turns away whatever that one would, such as an older copy of a login (0.32.0 server and both devices).

## Renaming a device

**Rename…** beside each device (under **People › You** on a Mac, on the account page on Windows, or `keystead devices rename <id> <name>`) names it as it shows in Keystead on all your devices. The computer's own name stays as it is. Needs a 0.46.0 server.

## Removing a lost device {#removing-a-lost-device}

Lost a computer, or had one stolen? From any other device of yours, remove it from your list of devices: its sessions end at once, and it can't sign in again.

```sh
keystead devices                     # list this account's devices
keystead devices remove <device id>  # lock out a lost one
```

If you have no other device, recover on a new one with your [Recovery Kit](/docs/account/recovery-kit/#recovering-on-a-new-device), then remove the lost one from there. If someone may have seen your kit, [change it](/docs/account/recovery-kit/#changing-your-kit).

## Signing out

Signing out makes a device forget your account: the server forgets the device, and the account's files and keys on it are deleted. Coming back takes your Recovery Kit, or adding the device again from another.

- **Mac:** **Vault › Sign Out**, or under **People › You** or **Settings › Account**, after a confirmation and Touch ID or your password.
- **Windows:** **Sign out…** beside this PC in the account page's list of devices.
- **Command line:** `keystead sign-out`.

Keystead offers to show your Recovery Kit first, and warns an owner who's signing out of their only device. Save the kit before you go on. If a [change of your kit](/docs/account/recovery-kit/#changing-your-kit) started on this device isn't done yet, signing out cancels it, and Keystead says so first.
