---
title: Updating the server
nav: Updating the server
description: Move a Keystead server to a new release - back up, pin the version in .env, pull and restart - and which releases asked for more than that.
---

# Updating the server

Releases are listed on the repository's [Releases page]({{github}}/releases), each with what changed and whether the server has to be updated first. The server only changes when you change `KEYSTEAD_VERSION` in `deploy/.env`: an update is always your choice.

## Updating

::: steps
1. **Back up first.** A new version may upgrade the database, and going back to an older version means restoring a backup made before:

   ```sh
   cd keystead/deploy
   ./backup.sh
   ```

2. **Pick up changes to the deploy files**, then set the new release:

   ```sh
   cd keystead
   git pull
   cd deploy
   nano .env                      # set KEYSTEAD_VERSION to the new release, such as {{version}}
   ```

3. **Pull the image and restart:**

   ```sh
   docker compose pull
   docker compose up -d
   ```

4. **Check** it answers with the new version:

   ```sh
   curl -s http://127.0.0.1:8080/v1/health
   ```
:::

The data stays in its volume across updates.

## In what order

The server, the command line tool and the apps share one version number, but they don't have to match:

- **A new app works with an older server.** It checks what the server can do first, and says what to update instead of failing. A feature that needs a newer server is greyed out, or says so.
- **A new server keeps older apps working**, or its release notes say which need updating, and why.

So you can usually update in any order. When the order matters, the release notes say so, most often *update the server first, then everyone's apps*: a release that brings a new kind of login, which only a new server stores, and older apps skip. Versions follow semantic versioning: the patch number for fixes (0.52.**1**), the minor number for new features or format changes (0.**52**.0). Before 1.0, a minor release may need the server updated first.

Many releases change only the apps. The image is published again under the new version anyway, and the notes say updating the server is optional.

## Releases that asked for more

Most updates are the four steps above. These asked for something extra; the full notes for every version are in [`deploy/README.md`]({{github}}/blob/main/deploy/README.md#updating).

| Version | What to do |
| --- | --- |
| 0.40.0 | Update the server first. The owner can't change their Recovery Kit until every device on the team has opened Keystead 0.40.0 since the update; the server names the devices that haven't. |
| 0.31.0 | Apps wait on the server for changes, keeping one request open for up to 55 seconds. If you lowered nginx's `proxy_read_timeout`, raise it to 60 seconds or more. |
| 0.21.0, 0.25.0, 0.26.0, 0.27.0 | New kinds of logins: custom fields, password names, tiles, then website icons, archiving and more. Update the server first, then everyone's apps, before people start using them. |
| 0.19.0 | `git pull` brings a hardened `compose.yaml`. Copy the new `keystead.nginx.conf` over yours, putting your domain and port back in. |
| 0.16.0 | Copy the new `keystead.nginx.conf` over yours, putting your domain and port back in: it adds the request limits. |
| 0.15.0 | Security fixes on the server and in the apps: update both, the server first, after a backup. Have the owner and the folders' managers open the new app first. |
| 0.13.1 | 0.13.0's image was never published; a 0.12.0 server goes straight to 0.13.1, backup included. |

Older steps, back to 0.2.0, are in the same notes.

## The apps

The apps update themselves from 0.52.0: see [App updates](/docs/apps/updates/). They don't need anything from the server to do it, and a new app keeps working with your server until you update it.
