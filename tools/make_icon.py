"""Regenerates the icons in crates/nutch/assets: a capsule on transparent.

  nutch.ico        white with a thin dark outline (the exe icon, any background)
  nutch-light.ico  plain white, for the tray on a dark taskbar
  nutch-dark.ico   plain dark, for the tray on a light taskbar

Usage: python tools/make_icon.py   (needs Pillow)
"""
from pathlib import Path
from PIL import Image, ImageDraw

SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
SUPER = 16  # supersampling factor
WIDTH, HEIGHT = 0.90, 0.38  # outer capsule size as a fraction of the canvas
DARK = (24, 24, 24, 255)
WHITE = (255, 255, 255, 255)


def render(size: int, fill, outline) -> Image.Image:
    big = size * SUPER
    w, h = WIDTH * size, HEIGHT * size
    if size <= 48:  # snap to whole pixels so small sizes stay crisp
        w, h = round(w), round(h)
        if (size - h) % 2:
            h += 1
        if (size - w) % 2:
            w += 1
    x0, y0 = (size - w) / 2 * SUPER, (size - h) / 2 * SUPER
    stroke = max(1, round(size / 40)) * SUPER
    img = Image.new("RGBA", (big, big), (255, 255, 255, 0))
    draw = ImageDraw.Draw(img)
    x1, y1 = x0 + w * SUPER - 1, y0 + h * SUPER - 1
    if outline is None:
        draw.rounded_rectangle((x0, y0, x1, y1), radius=h * SUPER / 2, fill=fill)
    else:
        draw.rounded_rectangle((x0, y0, x1, y1), radius=h * SUPER / 2, fill=outline)
        draw.rounded_rectangle(
            (x0 + stroke, y0 + stroke, x1 - stroke, y1 - stroke),
            radius=h * SUPER / 2 - stroke,
            fill=fill,
        )
    return img.resize((size, size), Image.LANCZOS)


assets = Path(__file__).resolve().parent.parent / "crates/nutch/assets"
for name, fill, outline in [
    ("nutch.ico", WHITE, DARK),
    ("nutch-light.ico", WHITE, None),
    ("nutch-dark.ico", DARK, None),
]:
    frames = [render(s, fill, outline) for s in SIZES]
    out = assets / name
    frames[-1].save(out, format="ICO", sizes=[(s, s) for s in SIZES], append_images=frames[:-1])
    print(out, out.stat().st_size, "bytes")
