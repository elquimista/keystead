---
title: Claim the server
nav: Claim it with the setup code
description: How a new Keystead server's one-time setup code works, how to claim the server and become the team's owner in the Mac or Windows app or the CLI, and why to save the Recovery Kit right after.
---

# Claim the server

A new server belongs to nobody. The first person to use its one-time **setup code** becomes the team's **owner**: the one account that invites and approves people, removes them from the team and makes groups.

## The setup code

- The server prints it to its log on its first start, and only there.
- It's twelve characters in three groups, such as `K7QM-4WNP-ZR8D`, from an alphabet without look-alikes.
- It works **once**, and for **a day** from the server's first start.
- After a day, restarting a server nobody has claimed prints a new one.

Read it from the log, on the server:

```sh
cd keystead/deploy
docker compose logs server
```

```text
This server isn't set up yet. Setup code: K7QM-4WNP-ZR8D
Use it once to become the owner, for example: keystead setup <server> K7QM-4WNP-ZR8D
It works until …. After that, restart the server for a new one.
```

If the day has passed, make a new one and use the last code in the log:

```sh
docker compose restart server
docker compose logs server
```

::: warning Claim it right away
Until someone claims it, anyone who has the code can become the owner. Running the server doesn't make you the owner, and claiming doesn't need access to the server: only the code. Claim a new server as soon as it's reachable.
:::

## Setting up the team

The owner's account is made on the device that claims the server.

::: tabs
@tab Mac
1. Open Keystead and choose **Set up a new team**.
2. Enter the server's address, such as `https://keys.example.com`, the setup code, and your name as your team will see it.
3. Choose how to unlock Keystead: Touch ID or the Mac's password, or a Keystead password of your own, for a Mac you use over remote connections.
4. Confirm with Touch ID or your password. You're the owner.
5. Save your Recovery Kit when Keystead asks.

@tab Windows
1. Open Keystead and choose **Set up a new team**.
2. Enter the server's address, such as `https://keys.example.com`, the setup code, and your name as your team will see it.
3. Choose how to unlock Keystead: Windows Hello, or Windows Hello or a Keystead password (for Remote Desktop, where Windows Hello can't be used). On a PC without Windows Hello, the password alone.
4. Confirm with Windows Hello. You're the owner.
5. Save your Recovery Kit when Keystead shows it.

@tab Command line
```sh
keystead setup https://keys.example.com K7QM-4WNP-ZR8D --name "Sam Rivera"
keystead recovery-kit       # show the words, the server and the fingerprints
```

Leave the code out to be asked for it. See [the command line](/docs/cli/).
:::

!pair mac-welcome win-welcome | Keystead's welcome screen on a Mac, offering Join a team, Set up a new team, Add this Mac and Recover your account | Keystead's welcome page on Windows, offering Join a team, Set up a new team, Add this PC and Recover your account | The welcome screen offers four ways in. "Set up a new team" is for whoever runs the server.

## Save the Recovery Kit, now

The owner's account exists only on the computer that set it up. If that computer is lost or wiped, **the Recovery Kit is the only way to get the account back**. Without it, nobody can invite or approve people on that server any more, and the team has to start over on a new server.

Keystead asks for it right after setup, and it's always under **People › You** (and **Settings › Account**) on a Mac, on the account page on Windows, or `keystead recovery-kit`. Print it or write the 24 words down, and keep it somewhere safe and offline. [All about the Recovery Kit](/docs/account/recovery-kit/).

A second device of your own helps too: [add one](/docs/account/devices/#adding-a-device) from the first, without the kit.

## Next

[Invite your team](/docs/team/invite/): from **People**, one invite line per person.
