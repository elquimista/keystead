#!/usr/bin/env python3
"""Draws Keystead's mark, the key ring, as SVG for the website.

The geometry is the app icon's, from apps/macos/scripts/make-icons.swift: three keys on one
ring, each cut out of what's under it by a thin gap, on Apple's rounded tile with its teal
gradient. Run it again if that script's mark changes:

    python3 site/tools/make_mark.py

It writes src/static/img/mark.svg (the tile, for the favicon and the header) and
src/partials/mark-hero.svg (the same, with each key in a group of its own so the home page
can let them sway on the ring).
"""

import math
from pathlib import Path

SITE = Path(__file__).resolve().parent.parent

# Colours from make-icons.swift (Variant.release).
TOP, BOTTOM, SHADE = "#2FA894", "#0D524E", "#DCE9E6"

# A key pointing right with its bow at the origin, in the icon's 100-unit box, y up.
LENGTH, THICKNESS, START = 40.0, 7.5, 6.0
KEY_RECTS = [
    # x, y, width, height, corner radius: the shaft, then the two teeth.
    (START, -THICKNESS / 2, LENGTH, THICKNESS, 2.0),
    (START + LENGTH - 15, 0.0, 6.0, THICKNESS / 2 + 7, 1.5),
    (START + LENGTH - 6, 0.0, 6.0, THICKNESS / 2 + 4.5, 1.5),
]
BOW, HOLE = 10.25, 3.75
CX, CY = 50.0, 82.0
RING_RADIUS, RING_WIDTH = 13.0, 7.5
ANGLES = [("left", -0.5), ("right", 0.5), ("middle", 0.0)]  # drawing order
GAP = 3.2


# 2D affine matrices as (a, b, c, d, e, f): x' = a x + c y + e, y' = b x + d y + f.
def mul(m, n):
    a, b, c, d, e, f = m
    p, q, r, s, t, u = n
    return (a * p + c * q, b * p + d * q, a * r + c * s, b * r + d * s, a * t + c * u + e, b * t + d * u + f)


def translate(x, y):
    return (1, 0, 0, 1, x, y)


def scale(x, y):
    return (x, 0, 0, y, 0, 0)


def rotate(theta):
    return (math.cos(theta), math.sin(theta), -math.sin(theta), math.cos(theta), 0, 0)


def invert(m):
    a, b, c, d, e, f = m
    det = a * d - b * c
    return (d / det, -b / det, -c / det, a / det, (c * f - d * e) / det, (b * e - a * f) / det)


def point(m, x, y):
    a, b, c, d, e, f = m
    return (a * x + c * y + e, b * x + d * y + f)


def key_place(angle):
    """translate(50, 82) rotate(-90° + angle) translate(19, 0), as in make-icons.swift."""
    return mul(mul(translate(CX, CY), rotate(-math.pi / 2 + angle)), translate(19, 0))


def fmt(value):
    text = f"{value:.4f}".rstrip("0").rstrip(".")
    return "0" if text in ("-0", "") else text


def matrix(m):
    return "matrix(" + " ".join(fmt(v) for v in m) + ")"


def mark_bounds():
    outer = RING_RADIUS + RING_WIDTH / 2
    points = [(CX - outer, CY - outer), (CX + outer, CY + outer)]
    for _, angle in ANGLES:
        place = key_place(angle)
        points += [point(place, BOW * math.cos(t / 36 * math.pi), BOW * math.sin(t / 36 * math.pi)) for t in range(72)]
        for x, y, w, h, _ in KEY_RECTS:
            points += [point(place, px, py) for px in (x, x + w) for py in (y, y + h)]
    xs, ys = [p[0] for p in points], [p[1] for p in points]
    return min(xs), min(ys), max(xs), max(ys)


def mark(prefix, groups):
    """The tile and keys in a 100 × 100 view box: the icon's tile, without its margin."""
    x0, y0, x1, y1 = mark_bounds()
    # The icon centres the mark on its own outline; on the 1024 grid the tile is 824 wide and
    # the mark about 600 across, so here it spans ~73% of the tile.
    size = 0.73 * 100 / max(x1 - x0, y1 - y0)
    # From the mark's box (y up) into the tile's (y down).
    to_tile = mul(mul(translate(50, 50), scale(size, -size)), translate(-(x0 + x1) / 2, -(y0 + y1) / 2))

    def tile_paints(name, inverse):
        """The tile's gradient and light, as seen from a space `inverse` maps the tile into."""
        transform = f' gradientTransform="{matrix(inverse)}"' if inverse else ""
        return (
            f'<linearGradient id="{prefix}-tile{name}" x1="0" y1="0" x2="0" y2="100" '
            f'gradientUnits="userSpaceOnUse"{transform}>'
            f'<stop offset="0" stop-color="{TOP}"/><stop offset="1" stop-color="{BOTTOM}"/></linearGradient>'
            f'<radialGradient id="{prefix}-light{name}" cx="22" cy="12.6" r="87.4" '
            f'gradientUnits="userSpaceOnUse"{transform}>'
            '<stop offset="0" stop-color="#fff" stop-opacity=".28"/>'
            '<stop offset="1" stop-color="#fff" stop-opacity="0"/></radialGradient>'
        )

    def mark_paint(name, inverse):
        """White at the mark's top fading to the shade at its bottom, in the mark's box."""
        transform = f' gradientTransform="{matrix(inverse)}"' if inverse else ""
        return (
            f'<linearGradient id="{prefix}-mark{name}" x1="0" y1="{fmt(y1)}" x2="0" y2="{fmt(y0)}" '
            f'gradientUnits="userSpaceOnUse"{transform}>'
            f'<stop offset="0" stop-color="#fff"/><stop offset="1" stop-color="{SHADE}"/></linearGradient>'
        )

    defs = [tile_paints("", None), mark_paint("", None)]
    keys = []
    for name, angle in ANGLES:
        place = key_place(angle)
        # Each key's gap shows the tile under it, so its paints are the tile's, mapped into
        # the key's own space; the key's fill is the mark's gradient, mapped the same way.
        defs.append(tile_paints(f"-{name}", invert(mul(to_tile, place))))
        defs.append(mark_paint(f"-{name}", invert(place)))
        shapes = f'<circle r="{fmt(BOW)}"/>' + "".join(
            f'<rect x="{fmt(x)}" y="{fmt(y)}" width="{fmt(w)}" height="{fmt(h)}" rx="{fmt(r)}"/>'
            for x, y, w, h, r in KEY_RECTS
        )
        gap = (
            f'<g fill="none" stroke-width="{GAP}" stroke-linejoin="round">'
            f'<g stroke="url(#{prefix}-tile-{name})">{shapes}</g>'
            f'<g stroke="url(#{prefix}-light-{name})">{shapes}</g></g>'
        )
        hole = (
            f'<circle r="{fmt(HOLE)}" fill="url(#{prefix}-tile-{name})"/>'
            f'<circle r="{fmt(HOLE)}" fill="url(#{prefix}-light-{name})"/>'
        )
        key = f'<g transform="{matrix(place)}">{gap}<g fill="url(#{prefix}-mark-{name})">{shapes}</g>{hole}</g>'
        if groups:
            # The outer group sways about the ring's centre, in the mark's box.
            key = f'<g class="key key-{name}">{key}</g>'
        keys.append(key)

    return (
        "<defs>"
        + "".join(defs)
        + f'<filter id="{prefix}-shadow" x="-20%" y="-20%" width="140%" height="150%">'
        '<feDropShadow dx="0" dy="1.6" stdDeviation="1.8" flood-color="#000" flood-opacity=".34"/></filter>'
        "</defs>"
        f'<rect width="100" height="100" rx="22.5" fill="url(#{prefix}-tile)"/>'
        f'<rect width="100" height="100" rx="22.5" fill="url(#{prefix}-light)"/>'
        '<rect x=".5" y=".5" width="99" height="99" rx="22" fill="none" stroke="#fff" stroke-opacity=".22"/>'
        f'<g filter="url(#{prefix}-shadow)"><g transform="{matrix(to_tile)}">'
        f'<circle cx="{fmt(CX)}" cy="{fmt(CY)}" r="{fmt(RING_RADIUS)}" fill="none" '
        f'stroke="url(#{prefix}-mark)" stroke-width="{fmt(RING_WIDTH)}"/>'
        + "".join(keys)
        + "</g></g>"
    )


def main():
    (SITE / "src/static/img").mkdir(parents=True, exist_ok=True)
    (SITE / "src/partials").mkdir(parents=True, exist_ok=True)
    plain = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">' + mark("m", False) + "</svg>\n"
    (SITE / "src/static/img/mark.svg").write_text(plain)
    hero = (
        '<svg class="hero-mark" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" '
        'role="img" aria-label="Keystead\'s icon: three keys on one ring">'
        + mark("h", True)
        + "</svg>\n"
    )
    (SITE / "src/partials/mark-hero.svg").write_text(hero)
    print("wrote src/static/img/mark.svg and src/partials/mark-hero.svg")


if __name__ == "__main__":
    main()
