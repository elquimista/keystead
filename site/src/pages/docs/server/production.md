---
title: Deploy to production
description: Run the Keystead server for your team on a Linux server - Docker for the server, nginx in front of it on the same machine, Cloudflare in front of nginx - step by step, with the firewall and optional Authenticated Origin Pulls.
---

# Deploy to production

This runs the Keystead server in Docker on a Linux server, behind nginx on the same machine, with Cloudflare in front, at `https://keys.example.com` (use your own domain throughout). It's the setup the repository's [`deploy` folder]({{github}}/tree/main/deploy) is made for.

<figure class="diagram" role="img" aria-label="Keystead app, over HTTPS to Cloudflare, over HTTPS to nginx, over plain HTTP on the same machine to the Keystead server">
<svg viewBox="0 0 760 132" aria-hidden="true">
<g class="nodes">
<rect class="box" x="1" y="30" width="150" height="62" rx="12"/><text x="76" y="58" text-anchor="middle">Keystead app</text><text class="sub" x="76" y="77" text-anchor="middle">Mac, PC or CLI</text>
<rect class="box" x="204" y="30" width="150" height="62" rx="12"/><text x="279" y="58" text-anchor="middle">Cloudflare</text><text class="sub" x="279" y="77" text-anchor="middle">proxy, TLS, rules</text>
<rect class="box" x="407" y="30" width="150" height="62" rx="12"/><text x="482" y="58" text-anchor="middle">nginx</text><text class="sub" x="482" y="77" text-anchor="middle">port 443, limits</text>
<rect class="box box-accent" x="609" y="30" width="150" height="62" rx="12"/><text x="684" y="58" text-anchor="middle">Keystead server</text><text class="sub" x="684" y="77" text-anchor="middle">127.0.0.1:8080</text>
</g>
<path class="wire" d="M151 61h53M354 61h53M557 61h52"/>
<path class="flow" d="M151 61h53M354 61h53M557 61h52"/>
<text class="label" x="178" y="22" text-anchor="middle">HTTPS</text>
<text class="label" x="381" y="22" text-anchor="middle">HTTPS</text>
<text class="label" x="583" y="22" text-anchor="middle">HTTP</text>
<text class="sub" x="583" y="114" text-anchor="middle">same machine</text>
<text class="sub" x="381" y="114" text-anchor="middle">only Cloudflare gets in</text>
</svg>
</figure>

- The Keystead server listens only on the machine's own `127.0.0.1`.
- The firewall lets only Cloudflare reach nginx.
- nginx limits how many requests each client address makes, so one address can't flood the server, and answers no other domain name.

**What Cloudflare sees.** HTTPS ends at Cloudflare, so Cloudflare can read the requests, just as the server can. Passwords and folder contents are encrypted on people's devices before they leave them, so neither sees those. Both see people's names and public keys, the encrypted logins, session tokens, and who syncs when. [More on what each side sees](/docs/how-it-works/#what-the-server-and-cloudflare-can-see).

## What you need

- **A Linux server with nginx**, on x86-64 or ARM. These steps use Ubuntu or Debian; other distributions work the same with their own paths. 1 CPU and 1 GB of memory are plenty.
- **[Docker Engine](https://docs.docker.com/engine/install/)** with the Compose plugin.
- **A domain on Cloudflare**, and a name in it for Keystead, such as `keys.example.com`.

::: important Choose the address you'll keep
Every app stores the server's address when it joins, and there's no way to move people to another one later. Pick the name you'll keep before anyone joins.
:::

## 1. Start the Keystead server

The server runs as the image published with each release. `deploy/.env` pins which release, so the server changes only when you change it:

```sh
git clone https://github.com/elquimista/keystead.git
cd keystead/deploy
cp .env.example .env           # check KEYSTEAD_VERSION; change KEYSTEAD_PORT if 8080 is taken
docker compose up -d
curl http://127.0.0.1:8080/v1/health
```

```env title="deploy/.env.example"
# The server release to run: a tag from https://github.com/elquimista/keystead/tags,
# without the "v". Pinned, so the server changes only when you change this.
KEYSTEAD_VERSION={{version}}

# The port the Keystead server listens on, on this machine's 127.0.0.1 only. nginx proxies
# to it; if you change it, change proxy_pass in keystead.nginx.conf to match.
KEYSTEAD_PORT=8080
```

The compose file runs the server with a read-only file system (it writes only its database, in a volume), no Linux capabilities and no way to gain any, and won't start without `KEYSTEAD_VERSION` rather than run whatever is newest.

## 2. Set up Cloudflare

In the Cloudflare dashboard, for your domain:

::: steps
1. **DNS.** Add an `A` record for `keys` with the server's IPv4 address (and an `AAAA` record if it has IPv6), with the proxy on (the orange cloud).
2. **SSL/TLS › Overview.** Set the encryption mode to **Full (strict)**.
3. **SSL/TLS › Edge Certificates.** Turn on **Always Use HTTPS**, and set the minimum TLS version to 1.2.
4. **SSL/TLS › Origin Server.** Create a certificate for `keys.example.com`. Keep the certificate and the private key it shows: Cloudflare shows the key only once.
5. **Keep Cloudflare's browser checks away from Keystead.** The Keystead app isn't a web browser, so anything that answers it with a challenge page breaks sign-in and sync:
   - **Security › Bots:** turn **Bot Fight Mode** off. It can't be turned off for just one hostname.
   - **Rules › Configuration Rules:** add a rule for *hostname equals* `keys.example.com` that turns **Browser Integrity Check** off.
   - Don't use "I'm Under Attack" mode for this hostname.
6. **Caching › Cache Rules.** Add a rule for *hostname equals* `keys.example.com` that **bypasses the cache**. Cloudflare doesn't cache API responses by default; this makes sure it never does.
:::

## 3. Put nginx in front of the server

Save the Origin certificate and its key where only root can read the key:

```sh
sudo mkdir -p /etc/ssl/keystead
sudo nano /etc/ssl/keystead/origin.pem    # paste the certificate
sudo nano /etc/ssl/keystead/origin.key    # paste the private key
sudo chmod 600 /etc/ssl/keystead/origin.key
```

Copy the site configuration, [`keystead.nginx.conf`]({{github}}/blob/main/deploy/keystead.nginx.conf), replace `keys.example.com` with your domain (and `8080` in the `upstream` block if you changed `KEYSTEAD_PORT`), enable it and reload nginx:

```sh
sudo cp keystead.nginx.conf /etc/nginx/sites-available/keystead
sudo nano /etc/nginx/sites-available/keystead
sudo ln -s /etc/nginx/sites-available/keystead /etc/nginx/sites-enabled/keystead
sudo nginx -t && sudo systemctl reload nginx
```

On distributions without `sites-available`, copy it to `/etc/nginx/conf.d/keystead.conf` instead.

What the configuration does:

- **Answers only your domain.** Any other name, such as a domain someone else points at this machine, gets no reply: nginx closes the connection. If `nginx -t` reports a duplicate default server, another site already claims port 443 with `default_server`; remove that word from one of them.
- **Limits each client address**, by the address Cloudflare passes in `CF-Connecting-IP`: 30 requests a second (bursts of 1,000) for signing in, joining, setup and recovery, and 200 a second (bursts of 5,000) for everything. That's far above what a team's apps make, even a large office behind one address. Over a limit, the answer is `429` and the server isn't asked.
- **Keeps connections open** to the server, lets apps' waits for changes stay open for a minute, speaks HTTP/2, compresses JSON answers, lets Cloudflare resume TLS sessions, turns on HSTS and hides nginx's version. Request bodies are limited to 2 MB, as the server's are, and 16 MB for the few requests that carry many logins at once.
- **For many devices at once**, hundreds or thousands each keeping a wait open, raise `worker_connections` to at least 8192 and set `worker_rlimit_nofile 65535;` in `/etc/nginx/nginx.conf`.

To check that other names reach nothing, from the server:

```sh
curl -sk --resolve other.example:443:127.0.0.1 https://other.example/v1/health   # Empty reply from server
```

## 4. Let only Cloudflare in

Allow SSH, and HTTPS only from [Cloudflare's addresses](https://www.cloudflare.com/ips/):

```sh
sudo ufw allow OpenSSH
for range in $(curl -s https://www.cloudflare.com/ips-v4) $(curl -s https://www.cloudflare.com/ips-v6); do
    sudo ufw allow proto tcp from "$range" to any port 443
done
sudo ufw enable
```

This applies to every site on this nginx; if other sites must stay reachable without Cloudflare, skip this step. Cloudflare's address list changes rarely: run the loop again if it does. The Keystead server's own port is published on `127.0.0.1` only, so it isn't reachable from outside, even though Docker bypasses `ufw` for the ports it publishes.

Check from your own computer:

```sh
curl https://keys.example.com/v1/health
```

### Optional: only through your own Cloudflare zone {#authenticated-origin-pulls}

The firewall lets in every Cloudflare customer, not only you, and step 3's configuration refuses their domains. **Authenticated Origin Pulls** closes the rest of that gap: Cloudflare shows a client certificate of your own on every connection to Keystead's hostname, and nginx turns away connections without it. Use Cloudflare's **Per-hostname** option, with a certificate you make, so it applies to `keys.example.com` alone. Don't use Cloudflare's own certificate (global Authenticated Origin Pulls): every Cloudflare customer shares it.

::: steps
1. **Make a certificate authority** and, signed by it, the client certificate Cloudflare will show (replace `keys.example.com`):

   ```sh
   cd /etc/ssl/keystead
   sudo openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -subj "/CN=Keystead origin pull CA" \
       -keyout origin-pull-ca.key -out origin-pull-ca.pem
   sudo openssl req -newkey rsa:2048 -nodes -subj "/CN=keys.example.com" \
       -keyout origin-pull.key -out origin-pull.csr
   printf 'basicConstraints=CA:FALSE\nkeyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage=clientAuth\n' \
       | sudo tee origin-pull.ext > /dev/null
   sudo openssl x509 -req -in origin-pull.csr -CA origin-pull-ca.pem -CAkey origin-pull-ca.key \
       -CAcreateserial -days 3650 -extfile origin-pull.ext -out origin-pull.pem
   ```

2. **Let nginx ask for it, without requiring it yet.** In `/etc/nginx/sites-available/keystead`, uncomment the `ssl_client_certificate` and `ssl_verify_client` lines, with `optional` in place of `on`, and reload nginx. Do this first: Cloudflare shows the certificate as soon as the next step associates it with your hostname.
3. **Upload it to Cloudflare.** In **SSL/TLS › Origin Server › Authenticated Origin Pulls**, in the **Per-hostname** section, choose **Upload certificate**. Paste `origin-pull.pem` and `origin-pull.key` (the client certificate, not the authority's: Cloudflare refuses a CA certificate here), choose **Continue** twice, then on **Associate Hostnames** enter `keys.example.com`, choose **Add**, then **Save**. Check Keystead still syncs.
4. **Require it.** Change `optional` to `on` and reload nginx. Keystead should still sync, and a request without the certificate should be refused, from the server:

   ```sh
   curl -sk -o /dev/null -w '%{http_code}\n' --resolve keys.example.com:443:127.0.0.1 https://keys.example.com/v1/health   # 400
   ```

5. **Clean up.** Cloudflare has the client key now: delete `origin-pull.key`, `origin-pull.csr` and `origin-pull.ext`, and move `origin-pull-ca.key` off the server. You need it only to make a new client certificate in ten years; without it, make a new authority then.
6. **Optionally**, in Cloudflare's **Notifications**, add the **Hostname-level Authenticated Origin Pulls Certificate Expiration Alert**, to hear 30 and 14 days before the certificate runs out.
:::

To undo it, comment the two lines out again and reload nginx: Keystead then works whether Cloudflare shows the certificate or not. To stop Cloudflare showing it too, follow [Cloudflare's rollback steps](https://developers.cloudflare.com/ssl/origin-configuration/authenticated-origin-pull/set-up/rollback/). Set this up at **Zone-level** before? It keeps working; [`deploy/README.md`]({{github}}/blob/main/deploy/README.md#optional-only-through-your-own-cloudflare-zone) says how to move to **Per-hostname**.

## 5. Claim the server, right away

Until someone claims it, anyone with the one-time setup code can become the owner. The code is only in the server's log, and works for a day from the server's first start:

```sh
docker compose logs server
```

In Keystead, choose **Set up a new team** and enter `https://keys.example.com`, the setup code and your name, then confirm with Touch ID or Windows Hello. You're the owner, and the code stops working. Then **save your Recovery Kit**: your account exists only on that computer, and if it's lost, the kit is the only way back. [Claim the server](/docs/server/setup-code/) has the details.

## 6. Invite your team

In Keystead, open **People** and choose **Invite**. Send each person their invite line directly, for example in a private message; it works once, for seven days. When they've joined, your Keystead approves them on its own the next time it syncs. Then share folders, or single logins, with them. See [Invite and join](/docs/team/invite/).

## Afterwards

<div class="cards">
<a href="/docs/server/backups/"><strong>Set up backups</strong><span>One command, or a nightly cron line that keeps two weeks.</span></a>
<a href="/docs/server/updating/"><strong>Updating</strong><span>Pin the next release in <code>.env</code>, pull, and start again.</span></a>
<a href="/docs/server/troubleshooting/"><strong>Troubleshooting</strong><span>403s from Cloudflare, 429s from nginx, logs and more.</span></a>
<a href="/docs/server/reference/"><strong>Reference</strong><span>Settings, ports, the health check, limits and files.</span></a>
</div>
