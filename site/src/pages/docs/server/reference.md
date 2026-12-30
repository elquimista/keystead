---
title: Server reference
nav: Reference
description: The Keystead server's settings, files, health check, container hardening, image tags, request limits and sessions, in one place.
---

# Server reference

## Settings

The server takes its settings from environment variables. The image sets the first two for the container (`0.0.0.0:8080` and `/data`); the Compose files read the others from `.env`.

| Variable | Default | What it does |
| --- | --- | --- |
| `KEYSTEAD_LISTEN` | `127.0.0.1:8080` | The address and port the server listens on |
| `KEYSTEAD_DATA` | `keystead-data` | The folder for its database, `keystead.sqlite` (`/data` in the image) |
| `KEYSTEAD_VERSION` | none | In `deploy/.env`: the release to run, such as `{{version}}`. Compose won't start without it |
| `KEYSTEAD_PORT` | `8080` | In `.env` or the environment: the port published on the machine's `127.0.0.1` |

## Files and data

| What | Where |
| --- | --- |
| The database | `keystead.sqlite`, in the `keystead_keystead-data` Docker volume (the `deploy` Compose project is always named `keystead`) |
| Backups | `deploy/backups/keystead-<time>-<version>/`, unless you give `backup.sh` another folder |
| nginx's site | `/etc/nginx/sites-available/keystead`, from `deploy/keystead.nginx.conf` |
| Cloudflare's Origin certificate | `/etc/ssl/keystead/origin.pem` and `origin.key` |

Once an hour the server forgets what deleted logins kept for more than 30 days.

## The health check

`GET /v1/health` needs no sign-in and says what the server is and what it can do. Apps read it to decide what to offer:

```sh
curl -s https://keys.example.com/v1/health
```

```json
{"status":"ok","version":"{{version}}","item_format":8,"membership":3,"escrow":2,"invite_keys":true,"settings":true,"avatars":true,"key_changes":true,"device_names":true}
```

`keystead-server healthcheck` asks a running server the same and exits non-zero if it doesn't answer, for container health checks without `curl`.

## The container

Both Compose files run the server the same way:

- published on `127.0.0.1` only, so nothing outside the machine reaches it but through nginx;
- a read-only file system: it writes only its database, in the volume, and a 16 MB `/tmp`;
- no Linux capabilities (`cap_drop: ALL`), and no way to gain any (`no-new-privileges`);
- as a user without root, on a distroless base image with no shell, restarted unless you stop it.

The image is about 57 MB, and checks its own health every 30 seconds with `keystead-server healthcheck`.

## Images and tags

Each release publishes `ghcr.io/elquimista/keystead-server` for `linux/amd64` and `linux/arm64`:

| Tag | Moves? |
| --- | --- |
| `{{version}}` | Never: this release |
| `{{minor}}` | To each patch release of {{minor}} |
| `latest` | To each release |

A pre-release such as `1.0.0-rc.1` gets only its own tag. `deploy/.env` pins an exact version on purpose.

## Request limits

`deploy/keystead.nginx.conf` limits requests per client address, as Cloudflare reports it:

| Requests | Rate | Burst |
| --- | --- | --- |
| Setup, signing in, accepting an invite, recovery and adding a device | 10 a second | 200 |
| Everything | 50 a second | 500 |

Over a limit, nginx answers `429`. Request bodies are limited to 2 MB, by nginx and by the server.

## Sessions and syncing

- A device signs in by signing a challenge with its own key, and gets a session of 15 minutes, which it renews without its key for up to 24 hours. A device has at most eight sessions and four waiting challenges at a time.
- Apps on 0.31.0 and later keep one request open while unlocked, answered within 55 seconds, and sync as soon as the server says something changed; at least every 15 minutes otherwise.
- A restart forgets sessions, so each device signs in with its key again; a Mac locks and asks to be unlocked rather than macOS asking out of the blue, unless it unlocks with a Keystead password.

## Resources

1 CPU and 1 GB of memory are plenty for the server. It's one process with one SQLite database; building the image yourself needs about 2 GB of memory.
