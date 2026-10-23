#!/usr/bin/env bash
# Extracts the MICROCOSM logo and HOLOGRAM wordmark from page 1 of the manual
# into crates/mc-plugin/assets/ (personal-use branding only).
#
# Page 1 is rendered at 300 dpi (2550x3300). The artwork sits on a near-black
# navy background (about rgb(0,0,22)), so the crops get an alpha channel derived
# from brightness. Crop boxes (left, top, right, bottom) in 300 dpi pixels:
#   microcosm_logo.png  110,110,570,420
#   hologram_logo.png   1715,236,2410,320
# Uses ImageMagick `magick` if installed, otherwise Pillow via `python3 -I`
# (set PYTHON to a venv interpreter that has Pillow, e.g. PYTHON=venv/bin/python).
set -euo pipefail
export PATH="/opt/homebrew/bin:$PATH"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT="$ROOT/crates/mc-plugin/assets"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$OUT"
pdftoppm -r 300 -f 1 -l 1 -png "$ROOT/MC_manual_WEB.pdf" "$TMP/p"
PAGE="$(ls "$TMP"/p-*.png | head -n1)"

if command -v magick >/dev/null 2>&1; then
  crop() { # name geometry(WxH+X+Y)
    magick "$PAGE" -crop "$2" +repage \
      \( +clone -colorspace Gray -level 12%,35% \) -alpha off -compose CopyOpacity -composite "$OUT/$1"
  }
  crop microcosm_logo.png 460x310+110+110
  crop hologram_logo.png 695x84+1715+236
else
  "${PYTHON:-python3}" -I - "$PAGE" "$OUT" <<'PY'
import sys
from PIL import Image
page, out = sys.argv[1], sys.argv[2]
im = Image.open(page).convert("RGB")
def crop(name, box):
    c = im.crop(box)
    px = c.load()
    rgba = Image.new("RGBA", c.size)
    o = rgba.load()
    for y in range(c.height):
        for x in range(c.width):
            r, g, b = px[x, y]
            a = max(0, min(255, int((max(r, g, b) - 30) * 255 / 70)))
            o[x, y] = (r, g, b, a)
    rgba.save(f"{out}/{name}")
crop("microcosm_logo.png", (110, 110, 570, 420))
crop("hologram_logo.png", (1715, 236, 2410, 320))
PY
fi
