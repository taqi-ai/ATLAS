# SPDX-License-Identifier: GPL-3.0-only
# Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
"""Draw the ATLAS brand files.

    python scripts/atlas-brand.py

The shapes are drawn as vectors from the approved ATLAS artwork, in the pixel
coordinates of a 2000 by 667 rendering of it. Writes brand/atlas/ and
app/icon.svg. Needs Pillow.
"""

import os
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "brand" / "atlas"
SETUP = ROOT / "app" / "src-tauri" / "installer"
FONTS = Path(os.environ.get("SystemRoot", r"C:\Windows")) / "Fonts"
WHITE, BLACK = "#ffffff", "#000000"

# A path is a start point followed by lines (x, y) and curves (c1, c2, end).
MARK = [
    # The bar and stem, with the rounded shoulder.
    [(356, 163), (576, 163), ((634.5, 163), (682, 211), (682, 269.5)), (682, 497), (579, 497), (579, 262), (356, 262)],
    # The bowl, with the square notch cut from its upper right.
    [(459.5, 262),
     ((397, 274), (350, 322), (350, 382)),
     ((350, 446), (398, 497.5), (459.5, 497.5)),
     ((522, 497.5), (572, 447), (579, 378.5)),
     (459.5, 378.5)],
]
WORD = [
    [(864, 243), (981, 411), (927, 411), (862.5, 319), (796, 411), (741, 411)],
    [(940.5, 243), (1093, 243), (1113.5, 280.5), (1051, 280.5), (1051, 411), (1004.5, 411), (1004.5, 280.5), (960, 280.5)],
    [(1130, 243), (1180, 243), (1180, 373.5), (1287.5, 373.5), (1262, 411), (1181, 411), (1130, 373.5)],
    [(1408, 243), (1520.5, 411), (1465.5, 411), (1406.5, 319), (1343.5, 411), (1288.5, 411)],
    [(1546, 243), (1672, 243), (1646, 280.5), (1553.5, 280.5), (1553.5, 309.5), (1647, 309.5), (1680, 342.5), (1680, 376),
     (1645, 411), (1544, 411), (1517.5, 373.5), (1634.5, 373.5), (1634.5, 347), (1546, 347), (1508, 310.5), (1508, 278)],
]


def bounds(paths):
    points = []
    for path in paths:
        for point in flatten(path):
            points.append(point)
    xs, ys = zip(*points)
    return min(xs), min(ys), max(xs), max(ys)


def flatten(path, steps=48):
    out = [path[0]]
    for item in path[1:]:
        if isinstance(item[0], tuple):
            (ax, ay), (bx, by), (cx, cy) = item
            x0, y0 = out[-1]
            for i in range(1, steps + 1):
                t = i / steps
                u = 1 - t
                out.append((
                    u**3 * x0 + 3 * u * u * t * ax + 3 * u * t * t * bx + t**3 * cx,
                    u**3 * y0 + 3 * u * u * t * ay + 3 * u * t * t * by + t**3 * cy,
                ))
        else:
            out.append(item)
    return out


def move(paths, dx, dy, scale=1.0):
    def at(p):
        return ((p[0] + dx) * scale, (p[1] + dy) * scale)

    return [[at(item) if not isinstance(item[0], tuple) else tuple(at(p) for p in item) for item in path] for path in paths]


def path_data(paths):
    def n(v):
        return f"{v:.2f}".rstrip("0").rstrip(".")

    parts = []
    for path in paths:
        parts.append(f"M{n(path[0][0])} {n(path[0][1])}")
        for item in path[1:]:
            if isinstance(item[0], tuple):
                parts.append("C" + " ".join(f"{n(x)} {n(y)}" for x, y in item))
            else:
                parts.append(f"L{n(item[0])} {n(item[1])}")
        parts.append("Z")
    return "".join(parts)


def svg(paths, width, height, colour, background=None, radius=0):
    ground = f'<rect width="{width:g}" height="{height:g}" rx="{radius:g}" fill="{background}"/>' if background else ""
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width:g} {height:g}" width="{width:g}" height="{height:g}" '
        f'role="img" aria-label="ATLAS">{ground}<path fill="{colour}" d="{path_data(paths)}"/></svg>\n'
    )


def render(paths, width, height, colour, pixels_wide, background=None, radius=0):
    scale = pixels_wide / width
    over = 4
    size = (round(width * scale), round(height * scale))
    big = (size[0] * over, size[1] * over)
    alpha = Image.new("L", big, 0)
    draw = ImageDraw.Draw(alpha)
    for path in paths:
        draw.polygon([(x * scale * over, y * scale * over) for x, y in flatten(path)], fill=255)
    alpha = alpha.resize(size, Image.LANCZOS)
    ink = Image.new("RGBA", size, colour)
    ink.putalpha(alpha)
    if not background:
        return ink
    ground = Image.new("L", big, 0)
    ImageDraw.Draw(ground).rounded_rectangle([0, 0, big[0] - 1, big[1] - 1], radius * scale * over, fill=255)
    canvas = Image.new("RGBA", size, background)
    canvas.putalpha(ground.resize(size, Image.LANCZOS))
    canvas.alpha_composite(ink)
    return canvas


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    pieces = {}
    for name, paths, pixels in (("mark", MARK, 1024), ("wordmark", WORD, 2000), ("lockup", MARK + WORD, 2400)):
        left, top, right, bottom = bounds(paths)
        pieces[name] = (move(paths, -left, -top), right - left, bottom - top, pixels)
    for name, (paths, width, height, pixels) in pieces.items():
        for tone, colour in (("white", WHITE), ("black", BLACK)):
            stem = OUT / f"atlas-{name}-{tone}"
            stem.with_suffix(".svg").write_text(svg(paths, width, height, colour), encoding="utf-8")
            render(paths, width, height, colour, pixels).save(stem.with_suffix(".png"))

    # The banner: white on black, cropped with even space around the lockup.
    lock, width, height, _ = pieces["lockup"]
    pad_x, pad_y = height * 0.55, height * 0.42
    banner = move(lock, pad_x, pad_y)
    w, h = width + 2 * pad_x, height + 2 * pad_y
    (OUT / "atlas-banner.svg").write_text(svg(banner, w, h, WHITE, BLACK), encoding="utf-8")
    render(banner, w, h, WHITE, 3000, BLACK).save(OUT / "atlas-banner.png")

    # The application icon: the mark on a black rounded square.
    mark, mw, mh, _ = pieces["mark"]
    canvas = 1024
    scale = canvas * 0.64 / max(mw, mh)
    icon = move(mark, (canvas / scale - mw) / 2, (canvas / scale - mh) / 2, scale)
    text = svg(icon, canvas, canvas, WHITE, BLACK, 190)
    (OUT / "atlas-icon.svg").write_text(text, encoding="utf-8")
    (ROOT / "app" / "icon.svg").write_text(text, encoding="utf-8")
    render(icon, canvas, canvas, WHITE, canvas, BLACK, 190).save(OUT / "atlas-icon.png")
    installer_art(pieces)
    print(f"Written to {OUT} and {SETUP}")


def installer_art(pieces):
    """The two pictures the Windows setup shows. NSIS wants bitmaps of 164 by
    314 (welcome and finish pages) and 150 by 57 (page header). They are drawn
    at twice that size so they stay sharp on scaled displays."""
    SETUP.mkdir(parents=True, exist_ok=True)
    k = 2

    def paste(canvas, art, centre_x, top):
        canvas.alpha_composite(art, (round(centre_x - art.width / 2), round(top)))

    def piece(name, colour, pixels_wide):
        paths, width, height, _ = pieces[name]
        return render(paths, width, height, colour, pixels_wide)

    side = Image.new("RGBA", (164 * k, 314 * k), BLACK)
    centre = side.width / 2
    paste(side, piece("mark", WHITE, 42 * k), centre, 96 * k)
    paste(side, piece("wordmark", WHITE, 84 * k), centre, 150 * k)
    krnell = Image.open(ROOT / "brand" / "krnell-lockup-white.png").convert("RGBA")
    krnell = krnell.resize((84 * k, round(84 * k * krnell.height / krnell.width)), Image.LANCZOS)
    paste(side, krnell, centre, 267 * k - krnell.height / 2)
    # The developer's credit: readable, and quieter than both brands.
    font = ImageFont.truetype(str(FONTS / "segoeui.ttf"), 9 * k)
    ImageDraw.Draw(side).text((centre, 290 * k), "developed by Taqi", font=font, fill="#8c8c8c", anchor="ma")
    side.convert("RGB").save(SETUP / "sidebar.bmp")

    # The mark in its black square, on the white header bar.
    header = Image.new("RGBA", (150 * k, 57 * k), WHITE)
    icon = Image.open(OUT / "atlas-icon.png").convert("RGBA").resize((43 * k, 43 * k), Image.LANCZOS)
    header.alpha_composite(icon, (150 * k - icon.width - 8 * k, 7 * k))
    header.convert("RGB").save(SETUP / "header.bmp")


if __name__ == "__main__":
    main()
