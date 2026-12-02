"""Make the iOS app icon (opaque 1024 square; iOS rounds the corners itself) and the
in-app logo from macos/AppIcon.png. Run from the repo root: python3 ios/scripts/make_icon.py"""
import json, os
from PIL import Image

src = Image.open("macos/AppIcon.png").convert("RGBA")
tile = src.crop(src.getbbox())                      # the rounded ink tile
# ink colour from just inside the tile's left edge, halfway down
ink = tile.getpixel((12, tile.height // 2))[:3]
size = 1024
# scale the tile past the canvas so its rounded corners fall outside
big = tile.resize((int(size * 1.08), int(size * 1.08)), Image.LANCZOS)
canvas = Image.new("RGB", (size, size), ink)
off = (size - big.width) // 2
canvas.paste(big, (off, off), big)

out = "ios/App/Assets.xcassets"
os.makedirs(f"{out}/AppIcon.appiconset", exist_ok=True)
os.makedirs(f"{out}/Logo.imageset", exist_ok=True)
canvas.save(f"{out}/AppIcon.appiconset/AppIcon.png")
json.dump({"images": [{"filename": "AppIcon.png", "idiom": "universal", "platform": "ios", "size": "1024x1024"}],
           "info": {"author": "xcode", "version": 1}}, open(f"{out}/AppIcon.appiconset/Contents.json", "w"), indent=2)
canvas.resize((180, 180), Image.LANCZOS).save(f"{out}/Logo.imageset/Logo.png")
json.dump({"images": [{"filename": "Logo.png", "idiom": "universal"}], "info": {"author": "xcode", "version": 1}},
          open(f"{out}/Logo.imageset/Contents.json", "w"), indent=2)
json.dump({"info": {"author": "xcode", "version": 1}}, open(f"{out}/Contents.json", "w"), indent=2)
print("ink", ink)
