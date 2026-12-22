#!/usr/bin/env python3
"""Copies the apps' demo screenshots into the site, light and dark, under the site's names.

The pictures come from the apps' own demo modes, with made-up data, never a real account:

- Mac: the Debug app's `-demo -snapshot` (see apps/macos/README.md), run once as it is and
  once with `-NSRequiresAquaSystemAppearance YES` for light mode. For the site, the Debug
  app is built with the Release app's name and icon, so the pictures say "Keystead":

      xcodebuild -project Keystead.xcodeproj -scheme Keystead -configuration Debug \\
        -derivedDataPath build/SiteShots build CODE_SIGN_IDENTITY=- \\
        INFOPLIST_KEY_CFBundleDisplayName=Keystead ASSETCATALOG_COMPILER_APPICON_NAME=AppIcon

  Launch it through LaunchServices, so it's the active app and its windows draw focused (run
  from a shell, macOS 14 and later keep it behind the app in front, and the pictures show
  inactive windows), and leave the Mac alone until it quits, about ten minutes a run:

      open -W -n -a build/SiteShots/Build/Products/Debug/Keystead.app --args -demo -snapshot
      open -W -n -a build/SiteShots/Build/Products/Debug/Keystead.app --args -demo -snapshot \\
        -NSRequiresAquaSystemAppearance YES

  It writes to ~/Library/Containers/io.github.elquimista.Keystead.dev/Data/tmp/snapshots,
  emptied by each run: copy each run's folder away before the next.
- Windows: the Debug app's `--snapshot <file> <page> [options] light|dark` on a Windows PC
  (see apps/windows/README.md), with the options listed in WIN below. For the site it's built
  from a throwaway copy of apps/windows/Keystead with two changes: the Release icon in place of
  the Debug one (in Keystead.csproj, ApplicationIcon and the AppIcon.png resource), and
  `var dpi = new DpiScale(2, 2);` in App.xaml.cs's Snapshot, so pictures are drawn at 200%.
  The copy keeps the Debug build's name and folders, so it never touches a real account.

    python3 site/tools/copy_shots.py --mac-dark DIR --mac-light DIR --win DIR

Windows pictures lose their title bar, which names the Debug build "Keystead Dev"; pages
whose content shows that name (the lock screen, the tray panel, the account page) aren't
used. A picture with no light version is shown dark in both themes.
"""

import argparse
import shutil
import struct
import sys
import tempfile
import zlib
from pathlib import Path

SHOTS = Path(__file__).resolve().parent.parent / "src/static/img/shots"

# The site's name: the Mac snapshot it comes from.
MAC = {
    "mac-main": "6-login",
    "mac-welcome": "w1c-no-hover",
    "mac-join": "w2-join",
    "mac-lock": "w9-locked",
    "mac-kit": "5a-recovery-kit-sheet",
    "mac-invite": "6e12d-invite-sheet",
    "mac-people": "3-person-waiting",
    "mac-access": "6c11-folder-access-sheet",
    "mac-history": "6c2c-history-sheet",
    "mac-tochange": "6a06-bank-again",
    "mac-health": "h0c-checked",
    "mac-panel": "p1-panel",
    "mac-quicksearch": "6h2-quick-search-unlocked-here-quick-search",
    "mac-updates": "s-settings-updates",
    "mac-security": "s-settings-security",
    "mac-share": "6b-share-login-sheet",
    "mac-recover": "w5-recover",
    "mac-addthismac": "w4-add-this-mac",
}

# The site's name: the Windows snapshot's page, as the PC's script named its files
# (win-<page>-<theme>.png), and the --snapshot options it was taken with.
WIN = {
    "win-main": "main",                 # unlocked select=GitHub
    "win-welcome": "welcome",           # welcome
    "win-join": "jointeam",             # jointeam
    "win-setup": "newserver",           # newserver
    "win-chooseunlock": "chooseunlock", # chooseunlock
    "win-recover": "recover",           # recover
    "win-addthispc": "addthispc",       # addthispc
    "win-quicksearch": "quicksearch",   # unlocked quicksearch query=aws (a window of its own)
    "win-kit": "kit",                   # unlocked kit aftersetup
    "win-invite": "invite",             # unlocked section=People invite
    "win-people": "people",             # unlocked section=People "person=Alex Kim"
    "win-health": "health",             # unlocked "section=Password health"
    "win-tochange": "tochange",         # unlocked "select=AWS root"
    "win-history": "history",           # unlocked select=GitHub history
    "win-access": "sharefolder",        # unlocked sharefolder=Production
    "win-share": "share",               # unlocked select=GitHub ask=share
}
# Pixels of title bar to cut from the top of the window's pictures, at 200%.
WIN_TITLE_BAR = 96


def crop_top(src, dest, pixels):
    """Cuts `pixels` rows off a PNG's top, with Python alone (sips ignores --cropOffset)."""
    data = Path(src).read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    chunks, pos = [], 8
    while pos < len(data):
        length = struct.unpack(">I", data[pos:pos + 4])[0]
        chunks.append((data[pos + 4:pos + 8], data[pos + 8:pos + 8 + length]))
        pos += 12 + length
    header = chunks[0][1]
    width, height, depth, colour = struct.unpack(">IIBB", header[:10])
    if depth != 8 or colour not in (2, 6) or header[12] != 0:
        raise SystemExit(f"{src}: only 8-bit RGB or RGBA PNGs without interlacing can be cropped")
    bpp = 4 if colour == 6 else 3
    stride = width * bpp
    raw = zlib.decompress(b"".join(body for kind, body in chunks if kind == b"IDAT"))
    rows, prev = [], bytearray(stride)
    for y in range(height):
        kind = raw[y * (stride + 1)]
        line = bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
        for x in range(stride):
            a = line[x - bpp] if x >= bpp else 0
            b = prev[x]
            c = prev[x - bpp] if x >= bpp else 0
            if kind == 1:
                line[x] = (line[x] + a) & 255
            elif kind == 2:
                line[x] = (line[x] + b) & 255
            elif kind == 3:
                line[x] = (line[x] + (a + b) // 2) & 255
            elif kind == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[x] = (line[x] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append(bytes(line))
        prev = line
    kept = rows[pixels:]
    body = zlib.compress(b"".join(b"\x00" + row for row in kept), 9)

    def chunk(kind, payload):
        return struct.pack(">I", len(payload)) + kind + payload + struct.pack(">I", zlib.crc32(kind + payload))

    out = data[:8] + chunk(b"IHDR", struct.pack(">II", width, len(kept)) + header[8:])
    for kind, payload in chunks[1:]:
        if kind in (b"sRGB", b"gAMA", b"iCCP", b"pHYs", b"cHRM"):
            out += chunk(kind, payload)
    out += chunk(b"IDAT", body) + chunk(b"IEND", b"")
    Path(dest).write_bytes(out)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--mac-dark", type=Path)
    parser.add_argument("--mac-light", type=Path)
    parser.add_argument("--win", type=Path)
    args = parser.parse_args()
    SHOTS.mkdir(parents=True, exist_ok=True)
    missing = []
    for theme, folder in (("dark", args.mac_dark), ("light", args.mac_light)):
        if not folder:
            continue
        for name, snapshot in MAC.items():
            src = folder / f"{snapshot}.png"
            if src.exists():
                shutil.copyfile(src, SHOTS / f"{name}-{theme}.png")
            elif theme == "dark":
                missing.append(str(src))
            else:
                print(f"no light {name}: it shows dark in both themes")
    if args.win:
        for name, page in WIN.items():
            cut = 0 if page == "quicksearch" else WIN_TITLE_BAR
            for theme in ("light", "dark"):
                src = args.win / f"win-{page}-{theme}.png"
                if not src.exists():
                    missing.append(str(src))
                elif cut:
                    with tempfile.TemporaryDirectory() as tmp:
                        out = Path(tmp) / "cropped.png"
                        crop_top(src, out, cut)
                        shutil.copyfile(out, SHOTS / f"{name}-{theme}.png")
                else:
                    shutil.copyfile(src, SHOTS / f"{name}-{theme}.png")
    if missing:
        print("Missing:", *missing, sep="\n  ")
        sys.exit(1)
    print(f"Copied into {SHOTS}")


if __name__ == "__main__":
    main()
