#!/usr/bin/env python3
"""Draws the test images in tests/assets/ (spec/tests.md 1).

    python3 tools/make-assets.py            # writes speaker.png and skyline.png
    sips -s format jpeg tests/assets/skyline.png --out tests/assets/skyline.jpg

speaker.png: product shot of a cylindrical smart speaker (fabric grille, light ring, shadow).
skyline.png: a city skyline at dusk (960x320 banner), the band under the cover title.
Plain Python (zlib + struct), 2x2 supersampling for smooth edges.
"""
import math
import os
import struct
import sys
import zlib

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "tests", "assets")


def write_png(path, w, h, pixel):
    rows = []
    for y in range(h):
        row = bytearray(b"\0")
        for x in range(w):
            acc = [0.0, 0.0, 0.0]
            for sy in (0.25, 0.75):
                for sx in (0.25, 0.75):
                    c = pixel(x + sx, y + sy)
                    for i in range(3):
                        acc[i] += c[i]
            row += bytes(max(0, min(255, round(v / 4))) for v in acc)
        rows.append(bytes(row))

    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

    data = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
    data += chunk(b"IDAT", zlib.compress(b"".join(rows), 9)) + chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(data)


def mix(a, b, t):
    t = max(0.0, min(1.0, t))
    return tuple(a[i] + (b[i] - a[i]) * t for i in range(3))


def speaker(x, y):
    H = 600
    # backdrop: warm studio gradient with a soft floor
    bg = mix((236, 239, 245), (205, 211, 224), y / H)
    floor_y = 470
    if y > floor_y:
        bg = mix((214, 218, 229), (190, 196, 210), (y - floor_y) / (H - floor_y))
    # contact shadow
    cx, top, bot, r = 400.0, 130.0, 470.0, 120.0
    dx, dy = (x - cx) / 170.0, (y - (bot + 6)) / 22.0
    d = dx * dx + dy * dy
    if d < 1.0:
        bg = mix(bg, (120, 126, 140), 0.55 * (1 - d) ** 1.5)
    # body: a cylinder with rounded top/bottom (ellipses with ry = 26)
    ry = 26.0
    inside = abs(x - cx) <= r and top <= y <= bot
    e_top = ((x - cx) / r) ** 2 + ((y - top) / ry) ** 2
    e_bot = ((x - cx) / r) ** 2 + ((y - bot) / ry) ** 2
    if not (inside or e_top <= 1 or e_bot <= 1):
        return bg
    u = (x - cx) / r  # -1..1 across the body
    shade = 0.55 + 0.45 * math.cos(max(-1.0, min(1.0, u)) * math.pi / 2 - 0.35)
    if e_top <= 1 and y <= top:
        # top cap: dark glass with a glowing ring
        ring = abs(math.sqrt(e_top) - 0.72)
        base = mix((40, 44, 56), (64, 70, 86), 1 - e_top)
        if ring < 0.05:
            base = mix(base, (120, 196, 255), 1 - ring / 0.05)
        return base
    # fabric grille: fine dot pattern on a slate-blue knit
    fabric = (78, 92, 128)
    gx, gy = (x * 0.9) % 6.0, (y * 0.9) % 6.0
    if (gx - 3) ** 2 + (gy - 3) ** 2 < 2.2:
        fabric = (58, 70, 102)
    col = tuple(c * shade for c in fabric)
    # specular highlight band on the left
    hl = math.exp(-((u + 0.45) / 0.12) ** 2)
    col = mix(col, (210, 220, 240), 0.35 * hl)
    # base trim
    if y > bot - 18:
        col = mix(col, (30, 33, 40), 0.85)
    return col


def skyline(x, y):
    # a 960x320 banner: the sky starts at the cover slide's background (#1C2454) so the band joins it
    H = 320
    sky = mix((28, 36, 84), (244, 150, 96), (y / H) ** 1.8)
    # sun glow
    d = math.hypot(x - 690, y - 200)
    sky = mix(sky, (255, 214, 150), max(0.0, 1 - d / 200) ** 2 * 0.8)
    # far and near rows of buildings
    def building(seed, xx):
        return 50 + ((int(xx // 46) * 7919 + seed) % 97) * 1.0
    h = building(31, x + 13)
    if y > H - h * 0.8 - 50:
        sky = mix(sky, (62, 58, 96), 0.85)
    h = building(57, x)
    top = H - h - 20
    if y > top:
        col = (34, 32, 58)
        wx, wy = x % 46, (y - top) % 18
        lit = ((int(x // 46) * 31 + int((y - top) // 18) * 17) % 5) < 2
        if 8 < wx < 38 and 6 < wy < 13 and lit:
            col = (255, 206, 128)
        return col
    return sky


def main():
    os.makedirs(OUT, exist_ok=True)
    which = sys.argv[1:] or ["speaker", "skyline"]
    if "speaker" in which:
        write_png(os.path.join(OUT, "speaker.png"), 800, 600, speaker)
    if "skyline" in which:
        write_png(os.path.join(OUT, "skyline.png"), 960, 320, skyline)


if __name__ == "__main__":
    main()
