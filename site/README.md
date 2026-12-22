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
  and `{{github}}` the repository's address.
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

## Publishing on Cloudflare Pages

The site is made for Cloudflare Pages, building from this repository. Setting it up is done
once, in the Cloudflare dashboard, by whoever owns the account:

1. **Workers & Pages › Create › Pages › Connect to Git**, and choose this repository.
2. Production branch `main`. Framework preset **None**.
3. Build command `python3 site/build.py`, build output directory `site/dist`, root
   directory left empty (the build reads the root `Cargo.toml` for the version).
4. Under **Settings › Build › Build watch paths**, include `site/*` and `Cargo.toml`, so a
   commit that changes neither doesn't rebuild the site. Cloudflare's build image has
   Python 3; to pin one, set the environment variable `PYTHON_VERSION`, such as `3.12`.
5. Leave **Web Analytics** off. The site's `_headers` allows no script from anywhere else,
   so anything a proxy tried to inject wouldn't run anyway.

It's then at `https://<project>.pages.dev`, rebuilt on every push to `main` that touches the
site, with a preview for other branches. To add a domain later, use the project's **Custom
domains**: no page needs changing, as every link is relative. Only `404.html`, which
Cloudflare serves for any missing address, links from the root, which is where Pages always
puts a site.

To publish without connecting the repository, build locally and upload `site/dist` with
Cloudflare's Wrangler (`npx wrangler pages deploy site/dist`), which needs Node.
