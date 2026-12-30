#!/usr/bin/env python3
"""Builds the Keystead website into site/dist, with nothing but Python's standard library.

    python3 site/build.py              # build, then check every internal link and anchor
    python3 site/build.py --serve      # build, then serve dist on http://127.0.0.1:8000
    python3 site/build.py --external   # also check that external links answer (slow)

Pages are in src/pages: Markdown (.md) with a front matter block, or HTML (.html) for the
home page. src/pages/docs/backups.md becomes docs/backups/index.html. Links between pages
are written from the site's root ("/docs/backups/#cron") and come out relative, so the site
works under any address or folder. See site/README.md for the Markdown this understands.
"""

import argparse
import hashlib
import html
import http.server
import json
import re
import shutil
import struct
import sys
import urllib.error
import urllib.request
from functools import partial
from html.parser import HTMLParser
from pathlib import Path

SITE = Path(__file__).resolve().parent
SRC = SITE / "src"
DIST = SITE / "dist"
REPO = SITE.parent
GITHUB = "https://github.com/elquimista/keystead"

# The docs' sidebar, in order: a heading, then its pages (paths under src/pages/docs).
NAV = [
    ("Get started", ["index", "quick-start", "how-it-works"]),
    ("Run the server", [
        "server/local", "server/production", "server/setup-code", "server/backups",
        "server/updating", "server/troubleshooting", "server/reference",
    ]),
    ("Install the apps", ["apps/mac", "apps/windows", "apps/updates"]),
    ("Your team", ["team/invite", "team/sharing", "team/leaving"]),
    ("Your account", ["account/recovery-kit", "account/devices", "account/unlocking"]),
    ("Everyday use", ["use/copy-and-search", "use/logins", "use/import-export"]),
    ("Command line", ["cli"]),
]


def version():
    """The release version, from the workspace's Cargo.toml (one version for everything)."""
    text = (REPO / "Cargo.toml").read_text()
    match = re.search(r'^\[workspace\.package\][^\[]*?^version\s*=\s*"([^"]+)"', text, re.M | re.S)
    if not match:
        match = re.search(r'^version\s*=\s*"([^"]+)"', text, re.M)
    return match.group(1)


VERSION = version()


# ---------------------------------------------------------------------------------------
# Markdown, the subset these pages use
# ---------------------------------------------------------------------------------------

INLINE_TAGS = "kbd|span|br|abbr|small|sup|sub|em|strong|a|mark|svg|path|circle|rect|g|wbr"
TAG = re.compile(rf"</?(?:{INLINE_TAGS})(?:\s[^<>]*)?/?>")
# Lines that start raw HTML blocks, passed through as they are until a blank line.
BLOCK_TAG = re.compile(
    r"</?(?:div|figure|section|aside|table|p|ul|ol|details|summary|picture|nav|header|footer|"
    r"dl|hr|img|button|form|svg|h[1-6]|blockquote)\b|<!--"
)


def slugify(text):
    text = re.sub(r"<[^>]+>", "", text)
    text = html.unescape(text).lower()
    text = re.sub(r"[’'`]", "", text)
    text = re.sub(r"[^a-z0-9]+", "-", text)
    return text.strip("-") or "section"


def smart_quotes(text):
    """Curly quotes and apostrophes in prose (never in code, tags or attributes)."""
    text = re.sub(r"(\w)'(\w)", "\\1’\\2", text)  # don't, team's
    text = re.sub(r"(\w)'(?=\s|$|[.,;:!?)])", "\\1’", text)  # teams'
    text = re.sub(r"(^|[\s(\[{—–-])'", "\\1‘", text)
    text = text.replace("'", "’")
    text = re.sub(r'(^|[\s(\[{—–-])"', "\\1“", text)
    text = text.replace('"', "”")
    return text


def inline(text):
    """Code spans, links, bold, italics, whitelisted tags; everything else escaped."""
    stash = []

    def keep(value):
        stash.append(value)
        return f"\x00{len(stash) - 1}\x00"

    # Code spans first: their contents are taken as they are.
    text = re.sub(r"`([^`]+)`", lambda m: keep(f"<code>{html.escape(m.group(1), quote=False)}</code>"), text)
    # Links: [text](url). The text is formatted too.
    def link(m):
        label, url = m.group(1), m.group(2).strip()
        # Marked as opening another site, except a release's file, which just downloads.
        external = url.startswith(("http://", "https://")) and "/releases/download/" not in url
        attrs = f'href="{html.escape(url)}"'
        if external:
            attrs += ' class="ext"'
        return keep(f"<a {attrs}>") + label + keep("</a>")

    text = re.sub(r"\[([^\]]+)\]\(([^)\s]+)\)", link, text)
    text = TAG.sub(lambda m: keep(m.group(0)), text)
    text = re.sub(r"&(?=[a-zA-Z#][a-zA-Z0-9]*;)", "\x01", text)  # entities written on purpose
    text = html.escape(text, quote=False).replace("\x01", "&")
    text = smart_quotes(text)
    text = re.sub(r"\*\*(?=\S)(.+?)(?<=\S)\*\*", r"<strong>\1</strong>", text)
    text = re.sub(r"(?<![\w*])\*(?=\S)(.+?)(?<=\S)\*(?![\w*])", r"<em>\1</em>", text)
    text = text.replace(" -- ", " – ")
    while "\x00" in text:
        text = re.sub(r"\x00(\d+)\x00", lambda m: stash[int(m.group(1))], text)
    return text


def highlight(code, lang):
    """Escapes code, and dims shell, YAML and nginx comments."""
    lines = []
    for line in code.split("\n"):
        escaped = html.escape(line, quote=False)
        if lang in ("sh", "bash", "shell", "console", "yaml", "nginx", "ini", "env", "powershell", "text", "crontab"):
            match = re.search(r"(^|\s)(#.*)$", line)
            if match and not _in_quotes(line, match.start(2)):
                head, comment = line[: match.start(2)], line[match.start(2):]
                escaped = html.escape(head, quote=False) + f'<span class="c">{html.escape(comment, quote=False)}</span>'
        lines.append(escaped)
    return "\n".join(lines)


def _in_quotes(line, index):
    single = double = False
    for char in line[:index]:
        if char == "'" and not double:
            single = not single
        elif char == '"' and not single:
            double = not double
    return single or double


class Page:
    def __init__(self, source):
        self.source = source
        self.meta, self.body = front_matter(source.read_text())
        rel = source.relative_to(SRC / "pages").with_suffix("")
        self.key = rel.as_posix()  # docs/server/local
        if rel.name == "index":
            self.out = (DIST / rel).with_suffix(".html")
            self.url = "/" + (rel.parent.as_posix() + "/" if rel.parent.as_posix() != "." else "")
        elif rel.name == "404":
            self.out = DIST / "404.html"
            self.url = "/404.html"
        else:
            self.out = DIST / rel / "index.html"
            self.url = "/" + rel.as_posix() + "/"
        self.title = self.meta.get("title", rel.name)
        self.headings = []  # (level, id, text) for the table of contents and search
        self.ids = set()


def front_matter(text):
    meta = {}
    if text.startswith("---\n"):
        end = text.index("\n---\n", 4)
        for line in text[4:end].splitlines():
            if ":" in line:
                key, value = line.split(":", 1)
                meta[key.strip()] = value.strip()
        text = text[end + 5:]
    return meta, text


class Markdown:
    """Turns the pages' Markdown into HTML, recording headings on the page as it goes."""

    def __init__(self, page):
        self.page = page

    def heading_id(self, text, wanted=None):
        base = wanted or slugify(text)
        candidate, n = base, 2
        while candidate in self.page.ids:
            candidate, n = f"{base}-{n}", n + 1
        self.page.ids.add(candidate)
        return candidate

    def render(self, text):
        return "\n".join(self.blocks(text.split("\n")))

    def blocks(self, lines):
        out, i = [], 0
        while i < len(lines):
            line = lines[i]
            stripped = line.strip()
            if not stripped:
                i += 1
                continue
            if stripped.startswith("```"):
                i = self.fence(lines, i, out)
            elif stripped.startswith(":::"):
                i = self.container(lines, i, out)
            elif re.match(r"#{1,4} ", stripped):
                self.heading(stripped, out)
                i += 1
            elif stripped.startswith("!shot "):
                out.append(self.shot(stripped[6:]))
                i += 1
            elif stripped.startswith("!pair "):
                parts = [p.strip() for p in stripped[6:].split("|")]
                mac, win = parts[0].split()
                out.append(pair(mac, win, parts[1], parts[2], parts[3] if len(parts) > 3 else ""))
                i += 1
            elif stripped.startswith(">"):
                i = self.quote(lines, i, out)
            elif stripped.startswith("|") and i + 1 < len(lines) and re.match(r"^\|?[\s:|-]+\|?$", lines[i + 1].strip()) and "-" in lines[i + 1]:
                i = self.table(lines, i, out)
            elif re.match(r"(-|\d+\.) ", stripped):
                i = self.list(lines, i, out)
            elif re.match(BLOCK_TAG, stripped):
                block = []
                while i < len(lines) and lines[i].strip():
                    block.append(lines[i])
                    i += 1
                out.append("\n".join(block))
            else:
                para = []
                while i < len(lines) and lines[i].strip() and not self.starts_block(lines, i):
                    para.append(lines[i].strip())
                    i += 1
                out.append(f"<p>{inline(' '.join(para))}</p>")
        return out

    def starts_block(self, lines, i):
        s = lines[i].strip()
        return (
            s.startswith(("```", ":::", ">", "!shot ", "!pair ", "|"))
            or re.match(r"#{1,4} ", s)
            or re.match(r"(-|\d+\.) ", s)
        )

    def heading(self, text, out):
        level = len(text) - len(text.lstrip("#"))
        content = text[level:].strip()
        wanted = None
        match = re.search(r"\s*\{#([\w-]+)\}$", content)
        if match:
            wanted, content = match.group(1), content[: match.start()]
        rendered = inline(content)
        if level == 1:
            out.append(f"<h1>{rendered}</h1>")
            return
        anchor = self.heading_id(content, wanted)
        self.page.headings.append((level, anchor, re.sub(r"<[^>]+>", "", rendered)))
        out.append(
            f'<h{level} id="{anchor}"><a class="anchor" href="#{anchor}" aria-hidden="true" tabindex="-1">#</a>{rendered}</h{level}>'
        )

    def fence(self, lines, i, out):
        info = lines[i].strip()[3:].strip()
        lang = info.split()[0] if info else ""
        title = re.search(r'title="([^"]*)"', info)
        indent = len(lines[i]) - len(lines[i].lstrip())
        i += 1
        code = []
        while i < len(lines) and lines[i].strip() != "```":
            code.append(lines[i][indent:] if lines[i][:indent].strip() == "" else lines[i])
            i += 1
        body = highlight("\n".join(code), lang)
        head = ""
        if title:
            head = f'<div class="code-title">{html.escape(title.group(1))}</div>'
        label = f' data-lang="{lang}"' if lang else ""
        out.append(f'<div class="code"{label}>{head}<pre><code>{body}</code></pre></div>')
        return i + 1

    def container(self, lines, i, out):
        header = lines[i].strip()[3:].strip()
        name, _, args = header.partition(" ")
        depth, i, inner = 1, i + 1, []
        while i < len(lines):
            s = lines[i].strip()
            if s == ":::":
                depth -= 1
                if depth == 0:
                    break
            elif s.startswith(":::") and len(s) > 3:
                depth += 1
            inner.append(lines[i])
            i += 1
        if name == "tabs":
            out.append(self.tabs(inner))
        elif name == "steps":
            out.append(f'<div class="steps">{self.render(chr(10).join(inner))}</div>')
        elif name in ("note", "tip", "warning", "important"):
            out.append(self.callout(name, args, inner))
        elif name == "columns":
            cols = "\n".join(inner).split("\n@col\n")
            out.append('<div class="columns">' + "".join(f"<div>{self.render(c)}</div>" for c in cols) + "</div>")
        else:
            out.append(f'<div class="{html.escape(name)}">{self.render(chr(10).join(inner))}</div>')
        return i + 1

    def tabs(self, inner):
        panes, current = [], None
        for line in inner:
            if line.strip().startswith("@tab "):
                current = [line.strip()[5:].strip(), []]
                panes.append(current)
            elif current is not None:
                current[1].append(line)
        group = f"tabs-{len(self.page.ids)}"
        self.page.ids.add(group)
        buttons, bodies = [], []
        for n, (label, body) in enumerate(panes):
            pid = f"{group}-{n}"
            selected = "true" if n == 0 else "false"
            tabindex = "" if n == 0 else ' tabindex="-1"'
            buttons.append(
                f'<button type="button" role="tab" id="{pid}-tab" aria-controls="{pid}" '
                f'aria-selected="{selected}"{tabindex}>{inline(label)}</button>'
            )
            bodies.append(
                f'<div class="tab-pane" role="tabpanel" id="{pid}" aria-labelledby="{pid}-tab" data-label="{html.escape(label)}">'
                f"{self.render(chr(10).join(body))}</div>"
            )
        return f'<div class="tabs" data-tabs><div class="tab-list" role="tablist">{"".join(buttons)}</div>{"".join(bodies)}</div>'

    def callout(self, kind, title, inner):
        labels = {"note": "Note", "tip": "Tip", "warning": "Warning", "important": "Important"}
        heading = inline(title) if title else labels[kind]
        return (
            f'<aside class="callout callout-{kind}"><p class="callout-title">{heading}</p>'
            f'{self.render(chr(10).join(inner))}</aside>'
        )

    def quote(self, lines, i, out):
        inner = []
        while i < len(lines) and lines[i].strip().startswith(">"):
            inner.append(re.sub(r"^\s*> ?", "", lines[i]))
            i += 1
        out.append(f"<blockquote>{self.render(chr(10).join(inner))}</blockquote>")
        return i

    def table(self, lines, i, out):
        def cells(row):
            row = row.strip().strip("|")
            return [c.strip() for c in re.split(r"(?<!\\)\|", row)]

        head = cells(lines[i])
        aligns = []
        for spec in cells(lines[i + 1]):
            aligns.append("right" if spec.endswith(":") and not spec.startswith(":") else "")
        i += 2
        rows = []
        while i < len(lines) and lines[i].strip().startswith("|"):
            rows.append(cells(lines[i]))
            i += 1

        def cell(tag, text, n):
            align = f' class="r"' if n < len(aligns) and aligns[n] else ""
            return f"<{tag}{align}>{inline(text.replace(chr(92) + '|', '|'))}</{tag}>"

        thead = "<tr>" + "".join(cell("th", c, n) for n, c in enumerate(head)) + "</tr>"
        tbody = "".join("<tr>" + "".join(cell("td", c, n) for n, c in enumerate(r)) + "</tr>" for r in rows)
        out.append(f'<div class="table"><table><thead>{thead}</thead><tbody>{tbody}</tbody></table></div>')
        return i

    def list(self, lines, i, out):
        first = lines[i]
        indent = len(first) - len(first.lstrip())
        ordered = bool(re.match(r"\s*\d+\. ", first))
        marker = re.compile(r"^\s{%d}(\d+\.|-) " % indent)
        items = []
        while i < len(lines):
            line = lines[i]
            if not line.strip():
                # Blank lines between items keep the list going.
                j = i
                while j < len(lines) and not lines[j].strip():
                    j += 1
                nxt = marker.match(lines[j]) if j < len(lines) else None
                if nxt and bool(re.match(r"\d", nxt.group(1))) == ordered:
                    i = j
                    continue
                break
            match = marker.match(line)
            if match and (bool(re.match(r"\d", match.group(1))) == ordered):
                width = match.end()
                body = [line[width:]]
                i += 1
                while i < len(lines):
                    nxt = lines[i]
                    if not nxt.strip():
                        # A blank line continues the item only if indented text follows.
                        j = i
                        while j < len(lines) and not lines[j].strip():
                            j += 1
                        if j < len(lines) and len(lines[j]) - len(lines[j].lstrip()) >= width:
                            body.extend([""] * (j - i))
                            i = j
                            continue
                        break
                    lead = len(nxt) - len(nxt.lstrip())
                    if lead >= width or (lead > indent and not marker.match(nxt)):
                        body.append(nxt[min(lead, width):])
                        i += 1
                    elif marker.match(nxt):
                        break
                    elif lead <= indent and not self.starts_block(lines, i):
                        body.append(nxt.strip())  # a lazy continuation line
                        i += 1
                    else:
                        break
                items.append(body)
            else:
                break
        def tight(body):
            text = "\n".join(body)
            return "\n\n" not in text.strip() and not any(self.starts_block(body, n) for n in range(1, len(body)))

        # A list is loose if any item has more than one block: then every item's text is a
        # paragraph, so the items are spaced alike.
        loose = not all(tight(body) for body in items)
        rendered = []
        for body in items:
            if tight(body):
                text = inline(" ".join(b.strip() for b in body))
                rendered.append(f"<li><p>{text}</p></li>" if loose else f"<li>{text}</li>")
            else:
                rendered.append(f"<li>{self.render(chr(10).join(body))}</li>")
        tag = "ol" if ordered else "ul"
        out.append(f"<{tag}>{''.join(rendered)}</{tag}>")
        return i

    def shot(self, spec):
        """!shot name | alt text | caption: a screenshot, its light and dark pictures."""
        parts = [p.strip() for p in spec.split("|")]
        name, alt = parts[0], parts[1] if len(parts) > 1 else ""
        caption = parts[2] if len(parts) > 2 else ""
        return figure(name, alt, caption)


# ---------------------------------------------------------------------------------------
# Screenshots
# ---------------------------------------------------------------------------------------

def png_size(path):
    with open(path, "rb") as f:
        head = f.read(24)
    width, height = struct.unpack(">II", head[16:24])
    return width, height


def frame(name, alt, eager=False):
    """A screenshot's frame: its light and dark pictures, of which CSS shows the theme's.

    Pictures are src/static/img/shots/<name>-light.png and -dark.png, drawn at twice their
    size on screen (Retina, and the Windows ones rendered at 200%). One with no light version
    (the app's demo couldn't draw it in light mode) shows its dark one in both themes.
    """
    shots = SRC / "static/img/shots"
    imgs = []
    themes = ("light", "dark") if (shots / f"{name}-light.png").exists() else ("dark",)
    for theme in themes:
        path = shots / f"{name}-{theme}.png"
        if not path.exists():
            raise SystemExit(f"missing screenshot {path.relative_to(SITE)}")
        width, height = png_size(path)
        loading = "eager" if eager else "lazy"
        only = f' class="only-{theme}"' if len(themes) == 2 else ""
        imgs.append(
            f'<img{only} src="/img/shots/{name}-{theme}.png" width="{width // 2}" height="{height // 2}" '
            f'alt="{html.escape(alt)}" loading="{loading}" decoding="async">'
        )
    return f'<div class="shot-frame">{"".join(imgs)}</div>'


def kind(name):
    return "mac" if name.startswith("mac-") else "win"


def figure(name, alt, caption="", classes="shot", eager=False):
    """One screenshot, with its caption."""
    cap = f"<figcaption>{inline(caption)}</figcaption>" if caption else ""
    return f'<figure class="{classes} shot-{kind(name)}">{frame(name, alt, eager)}{cap}</figure>'


PAIRS = [0]


def pair(mac, win, mac_alt, win_alt, caption="", eager=False):
    """The same screen on a Mac and on Windows, with a switch between them. The site's script
    shows the visitor's platform first; without it, both show, one under the other."""
    PAIRS[0] += 1
    base = f"pair-{PAIRS[0]}"
    buttons, panes = [], []
    for n, (label, name, alt) in enumerate((("Mac", mac, mac_alt), ("Windows", win, win_alt))):
        pid = f"{base}-{label.lower()}"
        selected = "true" if n == 0 else "false"
        tabindex = "" if n == 0 else ' tabindex="-1"'
        buttons.append(
            f'<button type="button" role="tab" id="{pid}-tab" aria-controls="{pid}" aria-selected="{selected}"'
            f'{tabindex} data-platform="{label}">{label}</button>'
        )
        panes.append(
            f'<div class="pair-pane shot-{kind(name)}" role="tabpanel" id="{pid}" aria-labelledby="{pid}-tab" '
            f'data-platform="{label}" data-label="{label}">{frame(name, alt, eager)}</div>'
        )
    cap = f"<figcaption>{inline(caption)}</figcaption>" if caption else ""
    return (
        '<figure class="shot shot-pair" data-pair>'
        f'<div class="platform-switch pair-switch" role="tablist" aria-label="Which app" hidden>{"".join(buttons)}</div>'
        f'<div class="pair-panes">{"".join(panes)}</div>{cap}</figure>'
    )


# ---------------------------------------------------------------------------------------
# Layout
# ---------------------------------------------------------------------------------------

def nav_pages(pages):
    by_key = {p.key: p for p in pages}
    ordered = []
    for section, keys in NAV:
        for key in keys:
            page = by_key.get(f"docs/{key}")
            if page is None:
                raise SystemExit(f"NAV lists docs/{key}, which has no page")
            ordered.append((section, page))
    return ordered


def sidebar(current, ordered):
    out, last = [], None
    for section, page in ordered:
        if section != last:
            if last is not None:
                out.append("</ul></div>")
            out.append(f'<div class="side-group"><p class="side-heading">{html.escape(section)}</p><ul>')
            last = section
        here = ' aria-current="page"' if page is current else ""
        label = page.meta.get("nav", page.title)
        out.append(f'<li><a href="{page.url}"{here}>{inline(label)}</a></li>')
    out.append("</ul></div>")
    return "".join(out)


def toc(page):
    items = [(lvl, anchor, text) for lvl, anchor, text in page.headings if lvl in (2, 3)]
    if len(items) < 2:
        return ""
    lis = "".join(f'<li class="toc-{lvl}"><a href="#{anchor}">{text}</a></li>' for lvl, anchor, text in items)
    return f'<nav class="toc" aria-label="On this page"><p class="toc-heading">On this page</p><ul>{lis}</ul></nav>'


def prev_next(page, ordered):
    pages = [p for _, p in ordered]
    if page not in pages:
        return ""
    n = pages.index(page)
    out = ['<nav class="pager" aria-label="Previous and next pages">']
    if n > 0:
        p = pages[n - 1]
        out.append(f'<a class="pager-prev" href="{p.url}"><span>Previous</span>{inline(p.meta.get("nav", p.title))}</a>')
    else:
        out.append("<span></span>")
    if n + 1 < len(pages):
        p = pages[n + 1]
        out.append(f'<a class="pager-next" href="{p.url}"><span>Next</span>{inline(p.meta.get("nav", p.title))}</a>')
    out.append("</nav>")
    return "".join(out)


def edit_link(page):
    rel = page.source.relative_to(REPO).as_posix()
    return f'{GITHUB}/blob/main/{rel}'


def render_page(page, ordered, layout, partials):
    body = page.body
    for name, text in partials.items():
        body = body.replace("{{" + name + "}}", text)
    # {{download}}: where this release's files are, such as {{download}}/Keystead-<version>-macos.zip.
    body = body.replace("{{download}}", f"{GITHUB}/releases/download/v{VERSION}")
    body = body.replace("{{version}}", VERSION).replace("{{github}}", GITHUB)
    body = body.replace("{{minor}}", ".".join(VERSION.split(".")[:2]))
    is_doc = page.key.startswith("docs/")
    if page.source.suffix == ".md":
        content = Markdown(page).render(body)
        page.content = content
    else:
        content = expand_shots(body)
        for match in re.finditer(r'<h([23]) id="([^"]+)"[^>]*>(.*?)</h\1>', content, re.S):
            page.headings.append((int(match.group(1)), match.group(2), re.sub(r"<[^>]+>", "", match.group(3)).strip()))
    if is_doc:
        section = next((s for s, p in ordered if p is page), "")
        main = (
            '<div class="docs">'
            f'<aside class="sidebar" id="sidebar" aria-label="Documentation"><nav>{sidebar(page, ordered)}</nav></aside>'
            '<main id="main" class="doc">'
            f'<p class="eyebrow">{html.escape(section)}</p>'
            f'<article class="prose">{content}</article>'
            f'<p class="doc-foot"><a class="ext" href="{edit_link(page)}">Edit this page on GitHub</a></p>'
            f"{prev_next(page, ordered)}</main>"
            f'<div class="toc-wrap">{toc(page)}</div>'
            "</div>"
        )
        body_class = "page-doc"
    else:
        main = f'<main id="main">{content}</main>'
        body_class = page.meta.get("class", "page-plain")
    drawer = f'<nav class="drawer-docs" aria-label="Documentation">{sidebar(page, ordered)}</nav>' if is_doc else ""
    title = page.title if page.key == "index" else f"{page.title} · Keystead"
    if page.meta.get("full_title"):
        title = page.meta["full_title"]
    description = page.meta.get("description", "").replace("{{version}}", VERSION)
    out = layout
    for key, value in {
        "title": html.escape(re.sub(r"<[^>]+>", "", title)),
        "description": html.escape(description),
        "body_class": body_class,
        "main": main,
        "drawer": drawer,
        "version": VERSION,
        "github": GITHUB,
    }.items():
        out = out.replace("{{" + key + "}}", value)
    return out


def expand_shots(text):
    """In HTML pages, <!-- shot name | alt | caption --> becomes a screenshot's figure."""
    def repl(m):
        parts = [p.strip() for p in m.group(1).split("|")]
        name, alt = parts[0], parts[1] if len(parts) > 1 else ""
        caption = parts[2] if len(parts) > 2 else ""
        classes = parts[3] if len(parts) > 3 else "shot"
        return figure(name, alt, caption, classes=classes, eager="eager" in classes)

    return re.sub(r"<!--\s*shot\s+(.*?)\s*-->", repl, text)


def relative_links(text, url):
    """Rewrites links from the site's root ("/docs/…") as relative to the page at `url`."""
    path = url.strip("/")
    if url.endswith(".html"):
        depth = path.count("/")
    else:
        depth = path.count("/") + 1 if path else 0
    prefix = "../" * depth

    def repl(m):
        attr, quote, target = m.group(1), m.group(2), m.group(3)
        rel = prefix + target[1:]
        if rel == "":
            rel = "./"
        return f"{attr}={quote}{rel}"

    return re.sub(r'\b(href|src|data-root)=(["\'])(/(?!/)[^"\']*)', repl, text)


# ---------------------------------------------------------------------------------------
# Building
# ---------------------------------------------------------------------------------------

def build():
    if DIST.exists():
        shutil.rmtree(DIST)
    shutil.copytree(SRC / "static", DIST)
    layout = (SRC / "layout.html").read_text()
    partials = {p.stem: p.read_text().strip() for p in (SRC / "partials").glob("*")}
    pages = [Page(p) for p in sorted((SRC / "pages").rglob("*")) if p.suffix in (".md", ".html")]
    ordered = nav_pages(pages)
    for page in pages:
        if page.meta.get("draft") == "true":
            continue
        text = render_page(page, ordered, layout, partials)
        # 404.html is served for any missing address, at any depth, so its links can't be
        # relative: it alone assumes the site is at the root of its domain, as it always is
        # on Cloudflare Pages.
        if page.key != "404":
            text = relative_links(text, page.url)
        page.out.parent.mkdir(parents=True, exist_ok=True)
        page.out.write_text(text)
    write_search(pages, ordered)
    return pages


def plain(fragment):
    """Text of an HTML fragment, for search: no tags, code blocks or screenshots."""
    fragment = re.sub(r'<div class="code".*?</div>', " ", fragment, flags=re.S)
    fragment = re.sub(r"<figure.*?</figure>", " ", fragment, flags=re.S)
    fragment = re.sub(r'<a class="anchor"[^>]*>#</a>', "", fragment)
    # Block tags end words; inline ones don't ("<strong>Done</strong>." stays "Done.").
    fragment = re.sub(r"</?(?:p|li|ul|ol|h[1-6]|td|th|tr|table|div|aside|blockquote|br)\b[^>]*>", " ", fragment)
    text = html.unescape(re.sub(r"<[^>]+>", "", fragment))
    return re.sub(r"\s+", " ", text).strip()


def write_search(pages, ordered):
    """search.json, for the docs' search: each page and each of its sections, with its text."""
    entries = []
    sections = {p.key: s for s, p in ordered}
    for page in pages:
        if page.key == "404":
            continue
        title = re.sub(r"<[^>]+>", "", page.title)
        url = page.url.lstrip("/")
        content = getattr(page, "content", "")
        parts = re.split(r'(<h[23] id="[^"]+">.*?</h[23]>)', content, flags=re.S)
        intro = plain(re.sub(r"<h1>.*?</h1>", "", parts[0], flags=re.S)) if content else ""
        entries.append({"t": title, "u": url, "s": sections.get(page.key, "Keystead"),
                        "x": (page.meta.get("description", "") + " " + intro).strip()})
        for n in range(1, len(parts), 2):
            match = re.match(r'<h[23] id="([^"]+)">(.*?)</h[23]>', parts[n], re.S)
            entries.append({"t": plain(match.group(2)), "u": f"{url}#{match.group(1)}", "s": title, "h": 1,
                            "x": plain(parts[n + 1]) if n + 1 < len(parts) else ""})
    (DIST / "search.json").write_text(json.dumps(entries, ensure_ascii=False, separators=(",", ":")))


# ---------------------------------------------------------------------------------------
# Checking links
# ---------------------------------------------------------------------------------------

class Links(HTMLParser):
    def __init__(self):
        super().__init__()
        self.links, self.ids = [], set()

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if "id" in attrs:
            self.ids.add(attrs["id"])
        if tag == "a" and "name" in attrs:
            self.ids.add(attrs["name"])
        for key in ("href", "src"):
            if attrs.get(key):
                self.links.append(attrs[key])


def check(external=False):
    pages = {}
    for path in DIST.rglob("*.html"):
        parser = Links()
        parser.feed(path.read_text())
        pages[path.resolve()] = parser
    root = DIST.resolve()
    problems, outside = [], set()
    for path, parser in pages.items():
        for link in parser.links:
            if link.startswith(("http://", "https://")):
                outside.add(link.split("#")[0] if "github.com" not in link else link)
                continue
            if link.startswith(("mailto:", "data:")):
                continue
            part, _, fragment = link.partition("#")
            if not part:
                target = path
            elif part.startswith("/"):
                target = root / part.lstrip("/")
            else:
                target = (path.parent / part).resolve()
            if target.is_dir():
                target = target / "index.html"
            name = path.relative_to(root)
            if not target.exists():
                problems.append(f"{name}: {link} (no such file)")
            elif root not in target.parents and target != root:
                problems.append(f"{name}: {link} (outside the site)")
            elif fragment and target.suffix == ".html" and fragment not in pages[target].ids:
                problems.append(f"{name}: {link} (no #{fragment} there)")
    if external:
        pending = []
        for url in sorted(outside):
            status = fetch_status(url)
            local = url.startswith(f"{GITHUB}/blob/main/") and (REPO / url.split("/blob/main/", 1)[1].split("#")[0]).exists()
            if status == 404 and local:
                pending.append(url)  # here, but not pushed yet
            elif status is None or status >= 400:
                problems.append(f"external: {url} answered {status}")
            else:
                print(f"  {status} {url}")
        if pending:
            print(f"  {len(pending)} links to files in this checkout that aren't on GitHub's main yet, such as")
            print(f"    {pending[0]}")
    return problems, outside


def fetch_status(url):
    request = urllib.request.Request(url, method="HEAD", headers={"User-Agent": "link-check"})
    for attempt in (request, urllib.request.Request(url, headers={"User-Agent": "link-check"})):
        try:
            with urllib.request.urlopen(attempt, timeout=20) as response:
                return response.status
        except urllib.error.HTTPError as error:
            if error.code in (403, 405) and attempt is request:
                continue
            return error.code
        except Exception:
            return None
    return None


def serve(port):
    handler = partial(http.server.SimpleHTTPRequestHandler, directory=str(DIST))
    with http.server.ThreadingHTTPServer(("127.0.0.1", port), handler) as server:
        print(f"Serving dist on http://127.0.0.1:{port}/ (Ctrl-C stops)")
        server.serve_forever()


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--serve", action="store_true", help="serve dist after building")
    parser.add_argument("--port", type=int, default=8000)
    parser.add_argument("--external", action="store_true", help="check external links too")
    args = parser.parse_args()
    pages = build()
    problems, outside = check(external=args.external)
    count = sum(1 for _ in DIST.rglob("*.html"))
    if problems:
        print("Broken links:", *problems, sep="\n  ")
        sys.exit(1)
    external = "checked" if args.external else "not checked (--external checks them)"
    print(f"Built {count} pages into {DIST.relative_to(REPO)} (Keystead {VERSION}): every internal link and "
          f"anchor resolves; {len(outside)} external links {external}.")
    if args.serve:
        serve(args.port)


if __name__ == "__main__":
    main()
