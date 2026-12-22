---
title: Keystead documentation
nav: Overview
description: How to run a Keystead server for your team, install the Mac and Windows apps, and use them day to day.
---

# Keystead documentation

Keystead is a password manager for a team that runs its own server. Each person uses a native app on their Mac or Windows PC, or the command line. Everything is encrypted and decrypted on those devices. The server only stores what it can't read and passes it between them.

These pages are for two kinds of reader. Pick the one that sounds like you.

<div class="cards">
<a href="/docs/quick-start/"><strong>I'll run the server</strong><span>Try Keystead on your computer in a few minutes, then put it on a server with a domain name and HTTPS for your team.</span></a>
<a href="/docs/team/invite/#joining"><strong>Someone invited me</strong><span>Install the app, paste the invite line you were sent, and save your Recovery Kit. No terminal needed.</span></a>
</div>

## What's where

| If you want to… | Read |
| --- | --- |
| See it working in a few minutes | [Quick start](/docs/quick-start/) |
| Understand what's encrypted and who sees what | [How Keystead works](/docs/how-it-works/) |
| Run the server for real, behind nginx and Cloudflare | [Deploy to production](/docs/server/production/) |
| Keep backups and bring a server back | [Backups and restoring](/docs/server/backups/) |
| Move to a new release | [Updating the server](/docs/server/updating/) and [App updates](/docs/apps/updates/) |
| Install the app | [Mac](/docs/apps/mac/) or [Windows](/docs/apps/windows/) |
| Bring people in, share folders, make groups | [Your team](/docs/team/invite/) |
| Get back in after losing a computer | [Recovery Kit](/docs/account/recovery-kit/) |
| Work from a terminal, `pass`-style | [Command line](/docs/cli/) |

## A few words you'll meet

**The owner.** Whoever claims a new server with its one-time setup code becomes the team's owner: the one account that invites and approves people, removes them from the team and makes groups. Running the server doesn't make you the owner, and the server holds no key that opens anything.

**Logins.** What Keystead keeps: a name, a website, a username and password, and optionally notes, a one-time code, custom fields and more. A login lives in a folder, or outside folders as yours alone until you share it.

**Folders and groups.** Folders share many logins at once. Groups share folders and logins with several people at once, including people added to the group later.

**Roles.** Everyone who can open a folder or a login has a role there: *view*, *edit* or *manage*. Managers share, change roles and remove people.

**The Recovery Kit.** Your account's secret written as 24 words, with your server's address and the owner's fingerprint. It brings your account back on a new device when every device you had is gone. [More about it](/docs/account/recovery-kit/).

## Versions and compatibility

The server, the command line tool and the apps share one version number; this site describes Keystead {{version}}. Matching versions aren't what keeps them working together: each side checks what the other can do.

- **A new app works with an older server.** It checks what the server supports before using anything newer, then says what to update instead of failing.
- **A new server keeps older apps working**, or the release notes say which ones need updating, and why.

::: warning Keystead is early software
It hasn't had an independent security audit yet. Keep another copy of your passwords for now: **File › Export Logins…** on the Mac, **Export…** on the Windows app's account page, or `keystead export`, saves them to an encrypted KeePass file. See [Import and export](/docs/use/import-export/).
:::
