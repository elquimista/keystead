# Keystead's website

The website: what Keystead is, how to download it, and its documentation. It's a static site
built by `build.py` with nothing but Python 3's standard library: no Node, no packages, no
fonts or scripts from anywhere else, no analytics.

```sh
python3 site/build.py            # build into site/dist and check every link and anchor
python3 site/build.py --serve    # the same, then serve it on http://127.0.0.1:8000
python3 site/build.py --external # also check that external links answer (slow)
```

`site/dist` is what gets published; git ignores it.

## Layout

| Path | What it is |
| --- | --- |
| `build.py` | The build: pages into the layout, Markdown into HTML, the docs' sidebar (`NAV`), the search index, and the link check |
| `wrangler.toml` | Where and how it's published (see [Publishing](#publishing-on-cloudflare)) |
| `src/layout.html` | Every page's frame: the header, the mobile menu, the footer and the search dialog |
| `src/pages/` | The pages. `index.html` and `download.html` are HTML; `docs/**/*.md` are Markdown |
| `src/partials/` | Snippets pages include as `{{name}}`; `mark-hero.svg` is the home page's animated mark |
| `src/static/` | Copied as it is: `css/site.css`, `js/`, `img/`, Cloudflare's `_headers`, `robots.txt` |
| `tools/make_mark.py` | Draws the key ring mark as SVG from the Mac icon's geometry |
| `tools/copy_shots.py` | Copies the apps' demo screenshots into `src/static/img/shots` |

## Writing pages

A docs page is `src/pages/docs/<path>.md`, published at `/docs/<path>/`, and listed in
`NAV` at the top of `build.py`, which sets the sidebar's order and the previous and next
links. It starts with front matter:

```markdown
---
title: Backups and restoring
nav: Backups                 # optional: a shorter name for the sidebar
description: One sentence, for search engines and link previews.
---

# Backups and restoring
```

The Markdown is the usual: headings (`## Title {#custom-id}` sets an id), paragraphs,
lists, tables, `code`, **bold**, *italics*, links and fenced code (` ```sh title="file" `).
Straight quotes become curly ones outside code. Lines starting with a block-level HTML tag
pass through as HTML until a blank line. Besides that:

- **Links between pages** are written from the site's root, `/docs/server/backups/#cron`,
  and come out relative, so the site works at any address. The link check fails the build
  if a page or an anchor doesn't exist.
- `{{version}}` is the release in the root `Cargo.toml`, `{{minor}}` its first two numbers,
  `{{github}}` the repository's address, and `{{download}}` where that release's files are,
  for links that download one, such as `{{download}}/Keystead-{{version}}-macos.zip`.
- `!shot name | alt text | caption` shows a screenshot, `src/static/img/shots/<name>-light.png`
  and `-dark.png`, the one for the theme in use. Pictures are drawn at twice their size on
  screen (shown at half their pixels).
- `!pair mac-name win-name | Mac alt text | Windows alt text | caption` shows the same screen
  on a Mac and on Windows, with a switch between them that follows the tabs' choice, and the
  visitor's platform until they choose.
- Containers, closed by `:::`:
  - `::: steps` around an ordered list draws numbered steps along a line;
  - `::: note`, `::: tip`, `::: warning` or `::: important`, optionally with a title after
    it, draws a callout;
  - `::: tabs` with `@tab Mac`, `@tab Windows`, `@tab Command line` lines draws tabs. A
    choice in one set picks the same tab in every set, and is remembered; Windows PCs see
    Windows first. Without script, all tabs show;
  - `::: columns` with an `@col` line between them.

Describe only what Keystead does, from the READMEs, the changelog, `docs/format.md` and the
code, and update the pages when a release changes what they say.

## Screenshots

Every screenshot is of an app's demo mode, with made-up data. `tools/copy_shots.py` says how
each was taken and copies them in under the site's names; run it with the snapshot folders
after taking new ones. Never use a picture of a real account.

## Publishing on Cloudflare

A Cloudflare Worker named `keystead` serves the site: only the files in `site/dist`, with no
code of its own. [`wrangler.toml`](wrangler.toml) says which Worker and how.

The [release workflow](../.github/workflows/release.yml) publishes it. Once both apps are on a
release's GitHub page, its `website` job builds the site from the tagged commit, checks its
links and uploads `site/dist` to the Worker with Wrangler, Cloudflare's own tool. Its Download
buttons and links fetch that release's files directly, so they work from then on, and its docs
describe what's out, never what isn't yet. It does nothing for a pre-release, which GitHub's
latest release leaves out, or once a newer release is the latest, so an older run can't put an
older site back. The release doesn't wait for it: if it fails, fix what it says, then re-run
the job from the release's run in the Actions tab.

Setting it up is done once, by whoever owns the Cloudflare account and the repository:

1. **The Worker**, under **Workers & Pages** in Cloudflare's dashboard. The job publishes only
   to one that's there already, so a wrong account or name stops it rather than making a
   second site. Its address ends in `workers.dev`; Cloudflare lists Pages projects, whose
   addresses end in `pages.dev`, in the same place, but the job doesn't publish to those.
2. **An API token** for it, from **My Profile › API Tokens** or the account's own API
   tokens: a custom token with one permission, **Account › Workers Scripts › Edit**, for
   the account the Worker is in only.
3. **In GitHub, Settings › Environments › release**, which only version tags may use, add:
   - the secret `CLOUDFLARE_API_TOKEN`: the token;
   - the secret `CLOUDFLARE_ACCOUNT_ID`: the 32 letters and digits after
     `dash.cloudflare.com/` in the dashboard's address while the Worker is open.
4. Leave **Web Analytics** off. The site's `_headers` allows no script from anywhere else,
   so anything a proxy tried to inject wouldn't run anyway.

The site is then at the Worker's address. To add a domain later, use the Worker's **Settings ›
Domains & Routes**: no page needs changing, as every link is relative, and publishing leaves
the domain alone. Only `404.html`, which Cloudflare serves for any missing address, links from
the root, which is where the Worker serves the site.

To publish between releases, such as a fix to the docs, build and publish by hand with Node
installed; Wrangler asks you to sign in to Cloudflare the first time:

```sh
python3 site/build.py
npx wrangler deploy --config site/wrangler.toml
```

That publishes the docs as they are where you run it; on `main`, they may describe what
isn't released yet. Once the root `Cargo.toml` has the next version, its Download links
fail until that release has its files. The next release's job replaces them.
