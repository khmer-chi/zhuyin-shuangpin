"""Make windows/zhuyin.ico from macos/AppIcon.png (needs Pillow)."""
from pathlib import Path

from PIL import Image

root = Path(__file__).resolve().parent.parent
img = Image.open(root / "macos" / "AppIcon.png").convert("RGBA")
img.save(root / "windows" / "zhuyin.ico", sizes=[(16, 16), (20, 20), (24, 24), (32, 32), (48, 48), (64, 64), (256, 256)])
