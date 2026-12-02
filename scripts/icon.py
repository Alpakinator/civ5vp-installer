"""The Windows icon (assets/icon/VP_logo.ico) from the program's icon, VP_logo.png.

VP_logo.png is rendered from the top bar's hex by crates/installer/tests/icon.rs; this makes the
sizes Windows asks an .ico for from it, each scaled down from the 512 px picture.
Run: uv run --no-project --with pillow python scripts/icon.py
"""

from pathlib import Path

from PIL import Image

ICON = Path(__file__).resolve().parent.parent / "assets" / "icon"
SIZES = [(16, 16), (20, 20), (24, 24), (32, 32), (40, 40), (48, 48), (64, 64), (128, 128), (256, 256)]

picture = Image.open(ICON / "VP_logo.png").convert("RGBA")
picture.save(ICON / "VP_logo.ico", sizes=SIZES)
print(f"{ICON / 'VP_logo.ico'}: {len(SIZES)} sizes from {picture.size[0]} px")
