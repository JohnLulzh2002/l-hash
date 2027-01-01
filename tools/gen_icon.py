"""Generate the L-Hash application icon.

Draws a padlock inside a magnifying glass with Pillow, then writes:
  - assets/icon.png  (256x256)
  - assets/icon.ico  (16/24/32/48/64/128/256)
"""

import io
import math
import struct
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "assets"

BG = (16, 24, 40, 255)
GLASS = (30, 46, 70, 255)
RING = (203, 232, 255, 255)
LOCK = (251, 191, 36, 255)
KEY = (16, 24, 40, 255)


def render_icon(size: int, supersample: int = 4) -> Image.Image:
    s = size * supersample
    img = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)

    def sc(v: float) -> float:
        return v * s

    def box(x0: float, y0: float, x1: float, y1: float) -> list[float]:
        return [sc(x0), sc(y0), sc(x1), sc(y1)]

    # Rounded square tile background.
    d.rounded_rectangle(box(0.04, 0.04, 0.96, 0.96), radius=sc(0.21), fill=BG)

    # Magnifying glass: handle behind the lens ring.
    cx, cy, r = 0.435, 0.425, 0.285
    ring_w = 0.062
    ang = math.radians(45)
    hx0 = cx + (r - ring_w * 0.35) * math.cos(ang)
    hy0 = cy + (r - ring_w * 0.35) * math.sin(ang)
    hx1, hy1 = 0.81, 0.81
    hw = 0.084
    d.line([sc(hx0), sc(hy0), sc(hx1), sc(hy1)], fill=RING, width=int(sc(hw)))
    for px, py in [(hx0, hy0), (hx1, hy1)]:
        rr = hw / 2
        d.ellipse(box(px - rr, py - rr, px + rr, py + rr), fill=RING)

    # Lens: outer ring + inner glass.
    d.ellipse(box(cx - r, cy - r, cx + r, cy + r), fill=RING)
    ir = r - ring_w
    d.ellipse(box(cx - ir, cy - ir, cx + ir, cy + ir), fill=GLASS)

    # Padlock inside the lens, centered on the lens center (shackle top to body bottom).
    bw, bh = 0.235, 0.165
    sr = 0.088
    sw = 0.040
    bx0 = cx - bw / 2
    by0 = cy - (bh - sr) / 2
    bx1 = bx0 + bw
    by1 = by0 + bh
    d.rounded_rectangle(box(bx0, by0, bx1, by1), radius=sc(0.034), fill=LOCK)

    # Shackle: upper half circle whose ends meet the body top.
    d.arc(
        box(cx - sr, by0 - sr, cx + sr, by0 + sr),
        start=180,
        end=360,
        fill=LOCK,
        width=int(sc(sw)),
    )

    # Keyhole.
    kx, ky = cx, by0 + bh * 0.40
    kr = 0.026
    d.ellipse(box(kx - kr, ky - kr, kx + kr, ky + kr), fill=KEY)
    d.rounded_rectangle(
        box(kx - 0.015, ky, kx + 0.015, ky + 0.062), radius=sc(0.012), fill=KEY
    )

    return img.resize((size, size), Image.LANCZOS)


def png_bytes(img: Image.Image) -> bytes:
    buf = io.BytesIO()
    img.save(buf, format="PNG", optimize=True)
    return buf.getvalue()


def write_ico(images: list[tuple[int, bytes]], path: Path) -> None:
    count = len(images)
    header = struct.pack("<HHH", 0, 1, count)
    entries = b""
    offset = 6 + 16 * count
    data = b""
    for size, blob in images:
        dim = 0 if size >= 256 else size
        entries += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(blob), offset)
        offset += len(blob)
        data += blob
    path.write_bytes(header + entries + data)


def main() -> None:
    ASSETS.mkdir(parents=True, exist_ok=True)
    sizes = [16, 24, 32, 48, 64, 128, 256]
    rendered = {size: render_icon(size) for size in sizes}

    rendered[256].save(ASSETS / "icon.png", format="PNG", optimize=True)
    write_ico([(size, png_bytes(rendered[size])) for size in sizes], ASSETS / "icon.ico")
    print(f"wrote {ASSETS / 'icon.png'} and {ASSETS / 'icon.ico'}")


if __name__ == "__main__":
    main()
