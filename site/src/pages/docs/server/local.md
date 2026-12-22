---
title: Run the server on your computer
nav: Try it locally
description: Three ways to run the Keystead server locally - the published Docker image, an image built from source with compose.yaml, or straight from Cargo - and how to stop it and remove its data.
---

# Run the server on your computer

To try Keystead, or to work on it, run the server on your own computer. It's one small program with one SQLite database. There are three ways to run it; the first is quickest.

## With the published image

Each release publishes the server as `ghcr.io/elquimista/keystead-server`, for `linux/amd64` and `linux/arm64`. The repository's `deploy/compose.yaml` runs it, pinned to the release in `deploy/.env`:

```sh
git clone https://github.com/elquimista/keystead.git
cd keystead/deploy
cp .env.example .env
docker compose up -d
docker compose logs server        # the one-time setup code
```

This is the same setup the [production guide](/docs/server/production/) uses, so what you try is what you'll run. The [quick start](/docs/quick-start/) carries on from here.

## Built from source, with compose.yaml

`compose.yaml` at the repository's root builds the image from your checkout instead, and runs it on `127.0.0.1:8080`:

```sh
cd keystead
docker compose up -d              # build and start (KEYSTEAD_PORT to change the port)
docker compose logs server        # shows the one-time setup code on first start
docker compose down               # stop; add -v to also delete the data
```

The build compiles the server in Docker and needs about 2 GB of memory. The image it makes is small, about 57 MB, and runs as a user without root.

## With Cargo, without Docker

With [Rust](https://rustup.rs) installed (the repository pins the toolchain in `rust-toolchain.toml`):

```sh
cargo run --release -p keystead-server
curl http://127.0.0.1:8080/v1/health
```

It listens on `127.0.0.1:8080` and keeps its database in `./keystead-data`. Two environment variables change that:

| Variable | Default | What it sets |
| --- | --- | --- |
| `KEYSTEAD_LISTEN` | `127.0.0.1:8080` | The address and port to listen on |
| `KEYSTEAD_DATA` | `keystead-data` | The folder for the database, `keystead.sqlite` |

More in the [reference](/docs/server/reference/).

## The setup code

On its first start, a server nobody has claimed prints a one-time setup code, which works for a day:

```text
This server isn't set up yet. Setup code: K7QM-4WNP-ZR8D
Use it once to become the owner, for example: keystead setup <server> K7QM-4WNP-ZR8D
It works until …. After that, restart the server for a new one.
```

Whoever uses it becomes the team's owner. See [Claim the server](/docs/server/setup-code/).

## Connecting from the apps

Apps set up, join and recover only with an `https://` address, or `http://` for a server on the same computer, such as `http://127.0.0.1:8080`. A colleague's computer can't reach your `127.0.0.1`, so for a team, [deploy to a server](/docs/server/production/) with a domain name and HTTPS.

## Stopping, and starting over

```sh
docker compose stop               # stop; the data stays
docker compose start              # start again
docker compose down -v            # stop and delete everything, data included
```

The data is in a Docker volume, so it survives restarts, `docker compose down` and new images. Only `-v` deletes it, and with it the team: everyone would have to set up again.
