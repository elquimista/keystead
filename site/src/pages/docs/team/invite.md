---
title: Invite and join
description: How a Keystead team's owner invites someone with an invite line, how that person joins in the Mac or Windows app, and how the owner's app approves them - on its own, or after comparing fingerprints.
---

# Invite and join

People join a Keystead team with an **invite line** from the team's owner. The line carries everything the app needs: the server, a one-time token, the owner's fingerprint and a key made for that invite. There's no account to sign up for and no email to confirm.

## Inviting someone {#inviting}

*For the team's owner.*

::: tabs
@tab Mac
1. Open **People** in the sidebar and choose **Invite**.
2. Type the person's name, as the team will see it, and create the invite.
3. Copy the invite line and send it to them directly, for example in a private message.

@tab Windows
1. Open **People** under Team in the navigation pane, and choose the invite button beside the search.
2. Type the person's name, as the team will see it, and choose **Create invite**.
3. Copy the invite line and send it to them directly. It's copied to this PC only, kept out of clipboard history.

@tab Command line
```sh
keystead invite "Mo Chen"        # prints the line to send
keystead invites                 # the invites nobody has used yet, to revoke one
```
:::

!pair mac-invite win-invite | The Invite sheet in Keystead for Mac, asking for the new person's name | The Invite someone dialog in Keystead for Windows, asking for the new person's name | Inviting someone: a name, then a line to send them.

- **An invite works once, for seven days.** Until it's used, the person shows under People as invited, where you can **revoke** it if it went to the wrong place: its line stops working at once.
- **Send it privately.** Whoever uses the line first joins as that person.
- People who join need **Keystead 0.18.0 or later**: older apps can't read the lines.

## Joining {#joining}

*For the person invited. You'll need the invite line, and a few minutes.*

::: steps
1. **Install Keystead** on your [Mac](/docs/apps/mac/) or [Windows PC](/docs/apps/windows/).
2. **Choose Join a team** and paste the whole invite line you were sent.
3. **Choose how to unlock Keystead**: Touch ID or your Mac's password, Windows Hello, or a Keystead password of your own. Confirm when asked.
4. **Wait a moment for approval.** Your owner's Keystead approves you on its own, usually within moments of your joining. Until then you can't save logins or make folders.
5. **Save your Recovery Kit**: **People › You** on a Mac, the account page on Windows. It's 24 words that bring your account back if you lose this computer. [Why it matters](/docs/account/recovery-kit/).
:::

!pair mac-join win-join | The Join Your Team page in Keystead for Mac, with a box for the invite line | The Join a team page in Keystead for Windows, with a box for the invite | Joining: paste the whole line you were sent.

What's shared with you appears as the owner, or anyone else, shares folders and logins with you. Nothing is shared until someone does.

## Approving

The owner's Keystead approves whoever joins with an invite line on its own, as the key on the line proves the keys they joined with are theirs. With a server on 0.31.0 or later that happens as soon as they join; with an older one, within a minute or so.

Sometimes it can't, and the person waits for the owner:

- they joined with a line from an older Keystead;
- or their keys don't match the invite, and a warning says so.

Then **approve them only after they read you the fingerprint their Keystead shows**, in person or on a call, never by message. On the person's page under People, choose **Approve…** and type what they read out. Keystead checks it against the keys they joined with, ignoring spaces, dashes and capitals.

```sh
keystead users                                   # who's waiting
keystead approve 3 --fingerprint 3f2a-9c1e-…     # the owner, from the command line
```

!pair mac-people win-people | People in Keystead for Mac, with Sam waiting for approval and an Approve button by their fingerprint | People in Keystead for Windows, with Alex Kim waiting for approval and an Approve button by their fingerprint | People shows who's waiting, approved, invited or removed.

## Then share

A new person sees nothing until something is shared with them. Share folders or single logins with them, or add them to a group: see [Folders, sharing and groups](/docs/team/sharing/).
