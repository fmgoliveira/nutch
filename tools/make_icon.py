"""Regenerates crates/nutch/assets/nutch.ico: a white capsule on transparent.

Usage: python tools/make_icon.py   (needs Pillow)
"""
from pathlib import Path
from PIL import Image, ImageDraw

SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
SUPER = 16  # supersampling factor
WIDTH, HEIGHT = 0.88, 0.40  # capsule size as a fraction of the canvas


def render(size: int) -> Image.Image:
    big = size * SUPER
    w, h = WIDTH * size, HEIGHT * size
    if size <= 48:  # snap to whole pixels so small sizes stay crisp
        w, h = round(w), round(h)
        if (size - h) % 2:
            h += 1
        if (size - w) % 2:
            w += 1
    x0, y0 = (size - w) / 2 * SUPER, (size - h) / 2 * SUPER
    img = Image.new("RGBA", (big, big), (255, 255, 255, 0))
    ImageDraw.Draw(img).rounded_rectangle(
        (x0, y0, x0 + w * SUPER - 1, y0 + h * SUPER - 1),
        radius=h * SUPER / 2,
        fill=(255, 255, 255, 255),
    )
    return img.resize((size, size), Image.LANCZOS)


out = Path(__file__).resolve().parent.parent / "crates/nutch/assets/nutch.ico"
frames = [render(s) for s in SIZES]
frames[-1].save(out, format="ICO", sizes=[(s, s) for s in SIZES], append_images=frames[:-1])
print(out, out.stat().st_size, "bytes")
