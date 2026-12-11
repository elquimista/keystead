#!/bin/zsh
# Makes the Windows app's icons from the Mac app's, on a Mac with ImageMagick
# (`brew install imagemagick`): Keystead.ico, and Keystead-Dev.ico for Debug builds. Run it
# again whenever the Mac icon changes; the .ico files are committed, so Windows builds don't
# need it.
#
# Windows draws app icons without macOS's margin and shadow, so each takes the Mac icon's
# plate alone (824 pixels square, 100 in from each side of the 1024-pixel icon, as Apple's
# template places it), with a margin of a 32nd of the icon above 20 pixels, at the sizes
# Windows asks for: 16, 20, 24 and 32 pixels in lists and the taskbar, 40, 48 and 64 on
# larger displays, and 256 for large icons in File Explorer.
set -euo pipefail

here=${0:A:h}
mac="$here/../../macos/Keystead/Assets.xcassets"
out="$here/../Keystead/Assets"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$out"

for name in AppIcon AppIcon-Dev; do
  icon=${name/AppIcon/Keystead}
  magick "$mac/$name.appiconset/icon_512x512@2x.png" -crop 824x824+100+100 +repage "$work/plate.png"
  sizes=()
  for size in 256 64 48 40 32 24 20 16; do
    margin=$(( size > 20 ? (size + 16) / 32 : 0 ))
    inner=$(( size - 2 * margin ))
    magick "$work/plate.png" -filter Lanczos -resize "${inner}x${inner}" \
      -background none -gravity center -extent "${size}x${size}" "PNG32:$work/$size.png"
    sizes+=("$work/$size.png")
  done
  # Each size as PNG inside the .ico, as Windows has read them since Vista: ImageMagick
  # would store them uncompressed, at five times the size.
  python3 -I - "$out/$icon.ico" "${sizes[@]}" <<'EOF'
import struct, sys
out, files = sys.argv[1], sys.argv[2:]
images = []
for path in files:
    data = open(path, "rb").read()
    width, height = struct.unpack(">II", data[16:24])
    images.append((width, height, data))
header = struct.pack("<HHH", 0, 1, len(images))
offset = len(header) + 16 * len(images)
entries, blobs = b"", b""
for width, height, data in images:
    # 0 stands for 256 in the directory.
    entries += struct.pack("<BBBBHHII", width % 256, height % 256, 0, 0, 1, 32, len(data), offset)
    offset += len(data)
    blobs += data
open(out, "wb").write(header + entries + blobs)
EOF
  echo "Wrote $out/$icon.ico"
done
