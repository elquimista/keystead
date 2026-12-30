---
title: App updates
nav: Updates
description: How Keystead's Mac and Windows apps find and install updates from 0.52.0, how each update is checked against Keystead's release key, what the check sends, and the one-time manual step from older versions.
---

# App updates

From **0.52.0**, both apps install updates themselves. Once a day, and whenever you ask, Keystead checks for a newer release. When there is one, it tells you, and installs it when you say, but only if the release is signed with Keystead's release key.

## On a Mac

- **Keystead › Check for Updates…** checks now. **Settings › Updates** shows the version and turns the daily check on or off; it's on by default.
- An update the daily check finds shows as a notice in the window and the menu bar panel, rather than a window over whatever you're doing.
- **Install…** shows what changed, downloads the update, installs it and relaunches Keystead.
- Settings › Updates can also download updates on their own and install them when Keystead quits.

!shot mac-updates | Keystead's Settings window on the Updates tab: version 0.52.1, Check Now, and switches to check for updates automatically and to download and install them automatically | Settings › Updates on a Mac.

The Mac app uses [Sparkle](https://sparkle-project.org), the update framework many Mac apps use.

## On Windows

- The account page's **Updates** section shows the version, when Keystead last checked, and **What's new** (the release's page); it checks now, and turns checking on its own off. From 0.56.0, **Check for updates** is also at the foot of the lock screen and the welcome screen.
- Ten seconds after opening, then whenever a day has passed, Keystead checks. When there's a newer version, a notice over the window and the tray panel say so, with **Install and restart**. A notice you close stays closed until a newer version.
- **Install and restart** downloads the update, showing how far it's got (**Stop** stops it), then quits as **Quit** does, asking about anything you're editing.
  - **Installed** with the setup, Keystead runs the new setup without its pages, which opens Keystead again when it's done.
  - **Portable**, the new `Keystead.exe` takes the old one's place and starts.
- Cancelled at the question about editing, the update installs when Keystead next quits.

## Only signed updates

Every release has a small feed for each app, signed with Keystead's **release key**, an Ed25519 key whose public half is built into every app. An app installs an update only if:

- the feed's signature is the release key's;
- it lists the right app, and a version newer than yours, so an older release's feed can't take you back;
- the file it downloads is the very one the release built: on a Mac, signed with the release key and by the same team as the app you have; on Windows, with the length and SHA-256 the feed lists, and saying it's that version.

A file changed since the release, or a feed signed with any other key, isn't installed.

## What a check sends

- **Mac:** it reads the latest release's feed from GitHub, sending only Keystead's version, nothing about the Mac.
- **Windows:** it asks GitHub for the repository's latest release, sending only the app's name and version as its user agent, such as `Keystead-Windows/{{version}}`.

Nothing is downloaded until you choose to install. To check only by hand, turn the daily check off: **Settings › Updates** on a Mac, the account page's Updates section on Windows.

## From an older version, once by hand

Versions before 0.52.0 can tell you about a new release, but not install it. Install 0.52.0 or later by hand once, and from then on Keystead updates itself:

| You have | Do this once |
| --- | --- |
| Mac, 0.51.x | Keystead tells you about the new version and opens its page: download `Keystead-{{version}}-macos.zip` and install it as [the first time](/docs/apps/mac/#installing). |
| Mac, 0.50.0 or earlier | It doesn't see releases after the Mac download was renamed in 0.51.0, so it won't tell you: download [`Keystead-{{version}}-macos.zip`]({{download}}/Keystead-{{version}}-macos.zip) yourself. |
| Windows, 0.51.x or earlier | Download the new installer or zip and open it, as [the first time](/docs/apps/windows/#installing). Your account stays. |

Each new version you download by hand asks once to be let through: **Open Anyway** on a Mac, **Run anyway** on Windows.

## The server updates separately

The apps don't update the server, and don't need to: a new app works with an older server, saying what to update for anything it can't do yet. Whoever runs the server updates it when they choose: see [Updating the server](/docs/server/updating/).
