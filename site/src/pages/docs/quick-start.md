---
title: Quick start
description: Run a Keystead server on your own computer with Docker, claim it with its setup code and set up a team in the Mac or Windows app, in about ten minutes.
---

# Quick start

Run the server on your own computer, claim it, and set up a team in the app. It takes about ten minutes and leaves nothing behind once you remove it.

This trial runs on your computer only, so nobody else can join it. When you're ready for your team, [deploy to production](/docs/server/production/): a server with a domain name and HTTPS.

## What you need

- [Docker](https://docs.docker.com/get-started/get-docker/) with Compose (Docker Desktop has it), and `git`.
- A Mac on macOS 14 or later, or a Windows 10 (version 2004 or later) or Windows 11 PC, for the app. Or the [command line tool](/docs/cli/), if you prefer.

::: steps
1. **Start the server.** Keystead's server is published as an image with each release, `ghcr.io/elquimista/keystead-server`. The repository's `deploy` folder runs it with Docker Compose, listening only on your computer's `127.0.0.1`:

   ```sh
   git clone https://github.com/elquimista/keystead.git
   cd keystead/deploy
   cp .env.example .env        # pins the release in KEYSTEAD_VERSION
   docker compose up -d
   ```

   Check that it answers:

   ```sh
   curl http://127.0.0.1:8080/v1/health
   ```

   It replies with `"status":"ok"`, its version and what it supports. Port 8080 taken? Set `KEYSTEAD_PORT` in `.env` to another, and use that port below.

2. **Find the setup code.** On its first start, the server prints a one-time code to its log:

   ```sh
   docker compose logs server
   ```

   ```text title="docker compose logs server"
   This server isn't set up yet. Setup code: K7QM-4WNP-ZR8D
   Use it once to become the owner, for example: keystead setup <server> K7QM-4WNP-ZR8D
   ```

   Yours will differ. Whoever uses the code first becomes the team's owner, so on a real server, [claim it right away](/docs/server/setup-code/).

3. **Install the app.** Download it from the [latest release]({{github}}/releases/latest). It isn't signed by Apple or Microsoft yet, so the first time it opens you'll confirm it once: see [Mac](/docs/apps/mac/) or [Windows](/docs/apps/windows/) for the exact steps.

4. **Set up a new team.** Open Keystead and choose **Set up a new team**. Enter:

   - Server address: `http://127.0.0.1:8080` (plain `http://` is accepted only for a server on the same computer)
   - the setup code from step 2
   - your name, as your team will see it

   Then choose how to unlock Keystead: Touch ID or your Mac's password on a Mac, Windows Hello on a PC, or a Keystead password of your own. You're now the owner.

5. **Save your Recovery Kit.** Keystead shows it right after setup: 24 words that bring your account back if this computer is lost. For a trial it matters little; for your real team it's essential. [Why](/docs/account/recovery-kit/).

6. **Try it.** Add a login with **+**, then copy its password: Keystead clears it from the clipboard after 30 seconds. Press <kbd>⇧</kbd><kbd>⌘</kbd><kbd>Space</kbd> on a Mac, or <kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>Space</kbd> on Windows, for quick search over any app.
:::

!pair mac-main win-main | Keystead's main window on a Mac: folders and people on the left, logins in the middle, the selected login's details on the right | Keystead's main window on Windows: the navigation pane, the list of logins, and the selected login's details | The app on a Mac and on Windows, here with made-up demo data.

## Trying it with two people

Inviting someone needs a server they can reach, so on a trial that only your computer can reach, try it with the command line tool instead: [the CLI page](/docs/cli/#try-it-with-two-accounts) runs two accounts side by side, an owner and the person they invite.

## Removing the trial

First sign out in the app, so it forgets the trial account and its keys: on a Mac, **Vault › Sign Out** (also under **People › You** and **Settings › Account**); on Windows, **Sign out…** beside this PC in the account page's list of devices. Then, from the `deploy` folder:

```sh
docker compose down -v      # stops the server and deletes its data (-v)
```

::: important Your real team starts on its real address
Every app stores the server's address when it sets up or joins, and there's no way to move people to another address later. So don't carry the trial over: set up your team's server on the domain name you'll keep, as [Deploy to production](/docs/server/production/) describes.
:::

## Where next

<div class="cards">
<a href="/docs/server/production/"><strong>Deploy to production</strong><span>Docker, nginx and Cloudflare on a small Linux server, step by step.</span></a>
<a href="/docs/how-it-works/"><strong>How Keystead works</strong><span>What's encrypted where, and what the server and Cloudflare can see.</span></a>
</div>
