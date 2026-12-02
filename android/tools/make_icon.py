"""Adaptive-icon foreground from macos/AppIcon.png.

The macOS icon is an ink tile with ivory keycaps. Android draws its own mask, so we
take the inside of the tile (keycaps on ink) and place it in the 66/108 safe zone of
a 432 px (108 dp @ xxxhdpi) canvas; the background layer is the same ink colour.
Run from the repo root: python3 android/tools/make_icon.py
"""
from PIL import Image

src = Image.open("macos/AppIcon.png").convert("RGBA")
w, h = src.size
# inside of the rounded tile (tile spans ~9%..91% of the canvas)
inner = src.crop((int(w * 0.17), int(h * 0.17), int(w * 0.83), int(h * 0.83)))
ink = inner.getpixel((6, 6))[:3]
print("ink colour", "#%02X%02X%02X" % ink)

canvas = Image.new("RGBA", (432, 432), (0, 0, 0, 0))
size = 300  # a little over the 264 px safe zone; the outer edge is plain ink anyway
canvas.paste(inner.resize((size, size), Image.LANCZOS), ((432 - size) // 2, (432 - size) // 2))
out = "android/app/src/main/res/drawable-xxxhdpi/ic_launcher_foreground.png"
import os
os.makedirs(os.path.dirname(out), exist_ok=True)
canvas.save(out)
print("wrote", out)
