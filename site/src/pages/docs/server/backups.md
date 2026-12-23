---
title: Backups and restoring
nav: Backups and restoring
description: Back up the Keystead server's database with backup.sh, every night with cron, copy backups off the machine, restore one with restore.sh, and bring a server back on a new machine.
---

# Backups and restoring

Everything the server knows is one SQLite database in the `keystead_keystead-data` Docker volume: encrypted logins and folders, plus people's names and public keys. A backup reveals no passwords, but it's everything: **without it, your team starts over.**

## Taking a backup

`deploy/backup.sh` copies the database. A running server from 0.54.0 on makes the copy itself (`keystead-server backup`), consistent and without stopping, so nobody's app notices. An older server, or one that can't, stops for the second or so the copy takes, then starts again:

```sh
cd keystead/deploy
./backup.sh                    # into deploy/backups
./backup.sh /some/other/folder # or anywhere else
```

Each backup is a folder, named for when it was made and the server's version, readable only by you, with the database and the `compose.yaml` and `.env` the server ran with:

```text
keystead-2026-12-02T141500Z-0.23.0/
    db_dump.tgz       the database
    compose.yaml
    .env
```

## Every night, keeping two weeks

Add a line with `crontab -e`, as a user that can run `docker`, with the path to your checkout:

```crontab
30 3 * * * $HOME/keystead/deploy/backup.sh --keep 14 >/dev/null
```

`--keep 14` deletes all but the newest 14 backups after each one. Only errors are written out, which cron mails to you if the server can send mail.

## Keep a copy elsewhere

A lost server shouldn't take its backups with it. Copy each one off the machine, for example from your own computer:

```sh
scp -r server:keystead/deploy/backups/keystead-2026-12-02T141500Z-0.23.0 .
```

The backup holds the encrypted logins and people's names and keys, so keep the copies where you'd keep anything private.

## Restoring

To put a backup's database back, replacing everything on the server now:

```sh
cd keystead/deploy
./restore.sh backups/keystead-2026-12-02T141500Z-0.23.0
```

- It asks first, and keeps the database it replaces in a new backup folder in `deploy/backups`: restoring that one undoes it.
- It puts back only the database. `compose.yaml` and `.env` stay as they are; the backup's copies are there to compare, or to copy by hand.
- The folder's `db_dump.tgz` works on its own too, as does a single-file backup made as older versions of this guide said.

## A new machine

The same backup brings a server back on another machine:

::: steps
1. Copy the backup's folder to the new machine.
2. Follow [step 1 of the production guide](/docs/server/production/#1-start-the-keystead-server) up to, not including, `docker compose up -d`, taking the backup's `.env` as yours: `cp keystead-…-0.23.0/.env .env`.
3. Run `./restore.sh` with the backup's folder, then `docker compose up -d`.
4. Carry on from [step 2](/docs/server/production/#2-set-up-cloudflare), pointing your domain's DNS at the new machine.
:::

::: important Keep the version in the backup's name
Run the server version the backup was made with: its `KEYSTEAD_VERSION` is in the backup's name and `.env`. A newer server upgrades a backup as it starts, but an older one may not open one made by a newer one. `restore.sh` says so if they differ.
:::

## After a restore

The server then knows nothing of what changed after the backup was made:

- People's apps keep their newer copies, and most say the server has older ones than they've seen. From then on they pick up what changes.
- Ask people to save again what they changed since the backup: editing a login saves it past what anyone saw, so everyone gets it.
- A login added since the backup has to be added again.

## Your own copy, as a person

Anyone can also keep a copy of every login they can open, independent of the server: an [encrypted KeePass export](/docs/use/import-export/#exporting). While Keystead is early software, it's a good idea.
