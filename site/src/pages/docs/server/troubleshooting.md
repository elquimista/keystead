---
title: Troubleshooting the server
nav: Troubleshooting
description: What to do when Keystead's apps report 403, 503 or 429 from the server, how to read the server's log, run without Cloudflare's proxy, or build the image yourself.
---

# Troubleshooting the server

## Reading the log

```sh
cd keystead/deploy
docker compose logs -f server     # follow it; Ctrl-C stops following
```

It logs no passwords or other secrets: the server never sees them. A healthy start ends with a line such as `keystead-server {{version}} listening on …`.

To check the server answers, on the machine itself and then through Cloudflare:

```sh
curl -s http://127.0.0.1:8080/v1/health
curl -s https://keys.example.com/v1/health
```

If the first works and the second doesn't, look at nginx (`sudo nginx -t`, `sudo journalctl -u nginx`), the firewall and Cloudflare's settings.

## "Server answered 403" or 503, without a reason

Cloudflare probably challenged or blocked the app. Look in Cloudflare's **Security › Events** for your hostname, then check [step 2 of the production guide](/docs/server/production/#2-set-up-cloudflare): Bot Fight Mode off, Browser Integrity Check off for the hostname, and not "I'm Under Attack" mode. The app isn't a web browser and can't answer a challenge page.

## "Server answered 429"

nginx turned the request away: that address made more requests than `keystead.nginx.conf` allows. The limits are far above what a team's apps make, even a large office behind one address. If yours meets them, raise `rate` and `burst` there and reload nginx.

## The setup code doesn't work

A setup code works once, for a day from the server's first start. If the day has passed, `docker compose restart server` makes a new one: use the last code in the log. Once someone has claimed the server, there's no code any more. See [Claim the server](/docs/server/setup-code/).

## `nginx -t` reports a duplicate default server

Another site already claims port 443 with `default_server`. Remove that word from one of them; Keystead's configuration uses it to answer nothing for names that aren't yours.

## The app says to update the server

The app is newer than the server and wants something the server doesn't do yet. It keeps working for everything else. [Update the server](/docs/server/updating/) when you can.

## Apps sync every five minutes instead of at once

From 0.31.0, apps wait on the server and sync as soon as something changes, keeping one request open for up to 55 seconds. If that request fails, they fall back to syncing every five minutes. Check that nginx gives the server at least 60 seconds (`proxy_read_timeout`, 60 seconds by default), and that the server is 0.31.0 or later.

## Running without Cloudflare's proxy

With the proxy off (the grey cloud), apps would see Cloudflare's Origin CA certificate, which only Cloudflare trusts, and refuse to connect. Before turning the proxy off:

- switch nginx to a certificate apps trust, such as Let's Encrypt's (certbot), and open port 443 to everyone;
- change the `map` in `keystead.nginx.conf` so that `$keystead_client` is always `$binary_remote_addr`: without Cloudflare in front, anyone could send a `CF-Connecting-IP` of their own and get around the limits.

A certificate from your own certificate authority works too, once each computer running Keystead trusts it.

## Building the image yourself

Instead of a published image, from the repository's root:

```sh
docker build -t ghcr.io/elquimista/keystead-server:local .
```

Then set `KEYSTEAD_VERSION=local` in `deploy/.env` and run `docker compose up -d`. The build compiles the server and needs about 2 GB of memory.

## Something else

Search the [issues]({{github}}/issues), or open one with what the app said and the server's log around that time. Never paste setup codes, invite lines, Recovery Kit words or passwords into an issue.
