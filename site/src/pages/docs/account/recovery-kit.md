---
title: Recovery Kit
description: What Keystead's Recovery Kit is, where to find it, how to keep it, how to recover on a new device, how to change a kit someone may have seen, and how the owner helps someone who lost everything.
---

# Recovery Kit

Your Recovery Kit is your account's secret written as **24 words**, with your server's address and your team owner's fingerprint. With it, you can bring your account back on a new device when every device you had is gone. Nobody else can do that for you: the server holds no key that opens your account.

!pair mac-kit win-kit | The Recovery Kit sheet in Keystead for Mac: 24 numbered words, hidden, with Show Words, Copy Words, the server and the owner's fingerprint, and Print | The Save your Recovery Kit dialog in Keystead for Windows: 24 numbered words, hidden, with Show words, Copy words, the server and the owner's fingerprint, and Print | The Recovery Kit. The words stay hidden until you ask.

::: important For the team's owner, it's everything
The owner's account exists only on their devices. If they're all lost and there's no Recovery Kit, nobody can invite or approve people on that server any more, and the team has to start over. Save it right after setting up, and add a [second device](/docs/account/devices/#adding-a-device) too.
:::

## Where to find it

Keystead shows the words only after you unlock with your device's key: Touch ID, Windows Hello or your password.

- **Mac:** **People › You**, or **Settings › Account**. The owner is asked to save it right after setup.
- **Windows:** the account page. It also shows after setting up a new team, and after recovering with help.
- **Command line:** `keystead recovery-kit`.

## Keeping it

- **Print it**, or **write the 24 words down by hand**, and keep the paper somewhere safe and offline, as you would a passport.
- **Don't photograph it**, and don't paste the words into a note, a chat or an email: anyone with them can be you on your team's server.
- **Copy Words** copies them to this computer's clipboard alone, for 30 seconds, kept out of clipboard history and other devices. Paste them only somewhere as safe as Keystead, such as another encrypted vault.

Keystead never stores the words anywhere. Apps show them hidden until you ask, and forget them when they lock.

## Recovering on a new device {#recovering-on-a-new-device}

::: steps
1. Install Keystead, and on its welcome page choose **Recover your account**.
2. Type or paste the 24 words, in order, into their numbered boxes. They stay hidden as you type, like a password.
3. Enter the server's address and the owner's fingerprint, both on the kit. The owner can leave their own fingerprint out.
4. Choose **Continue**. Keystead checks the kit with your server, and says so if it's an old one or its change isn't done yet.
5. Choose how to unlock Keystead on this device, and confirm.
6. Remove the device you lost: see [Devices](/docs/account/devices/#removing-a-lost-device).
:::

!pair mac-recover win-recover | The Recover your account page in Keystead for Mac, with the server address, the owner's fingerprint and 24 numbered boxes for the words | The Recover your account page in Keystead for Windows, with the server address, the owner's fingerprint and 24 numbered boxes for the words | Recovering: the words go in numbered boxes, laid out like the kit, hidden as you type.

Keystead checks the owner's fingerprint before registering anything, so a server pretending to be yours can't take your account.

## Changing your kit {#changing-your-kit}

If someone may have seen your words, change them (needs a 0.40.0 server). You get new words, and from the start the old ones add no device.

- **Mac:** **Change Recovery Kit…** in **Settings › Account** or **People › You**.
- **Windows:** **Change…** beside the Recovery Kit on the account page.
- **Command line:** `keystead recovery-kit --change`.

Then:

- **A member** reads the new fingerprint to the owner, who approves it, as for a recovery.
- **The owner's own change** takes effect after 72 hours, the next time Keystead is unlocked on the device that started it. Any of the owner's devices can cancel it meanwhile. Kits and invite lines made before keep working: apps follow the owner's keys from the old fingerprint.

::: important Keep the old kit until the change is done
The new words open nothing until then, and only the device that started the change can finish it. Signing out of that device, or removing it, cancels the change: the old kit works again, and the new one never will. Keystead warns you first, and your other devices say so afterwards.
:::

A change that isn't done in time lapses, as if you'd cancelled it: a member's after a week without the owner's approval, the owner's if the device that started it hasn't finished it a week after it was due (with a 0.56.0 server). So losing your only device halfway doesn't lock you out: at most ten days after you started, the old kit adds a device again. If someone else may have seen that kit, finish the change in time, or it works again for them too.

Until it's done, only the device that started the change makes changes for the account; then the account's other devices are signed out, and you add them again. A bar on every page says what's next.

## When the kit adds a device

The words alone add a device, without asking any other device. So whenever that happens, your other devices say so, with the new device's name and when it was added (with a 0.38.0 server), and macOS or Windows shows a notification, even while Keystead is locked (0.39.0). If it was you, choose **It was me**. If not, remove that device and [change your kit](#changing-your-kit).

## Recovering with the owner's help {#recovering-with-the-owners-help}

Lost every device *and* the Recovery Kit? The owner can help you back in with new keys (needs a 0.13.0 server):

::: steps
1. **The owner** chooses **Help Recover…** on your page under People, and sends you the line it shows.
2. **You**, on a new device: **Recover your account**, then **Recover with your team owner's help**, and paste the line.
3. **You read your new fingerprint to the owner**, in person or on a call. The owner approves it.
4. As everyone's Keystead syncs, what's shared with you comes back. You get a new Recovery Kit: save it.
:::

Your old devices stop working. One you still have warns you on every page and can cancel a recovery you didn't ask for, unless the owner chose to sign your devices out when starting it.

```sh
keystead recovery start 2              # the owner: prints a line to send
keystead recover-with-help https://keys.example.com <token> --owner <owner's fingerprint>
keystead recovery approve 2 --fingerprint <their new fingerprint>
```

### Your own logins need escrow

What's shared with you comes back by itself. **Your own logins, and folders only you are in, come back only if you turned on escrow beforehand**: under **People › You** on a Mac, "Let the owner recover my own logins and folders", or on the Windows app's account page, or `keystead escrow on`.

Escrow lets the owner open those logins and folders. Turning it off later stops new copies, but can't take back what the owner may already have opened. Whether to turn it on is your choice, and depends on how much you trust your team's owner.
