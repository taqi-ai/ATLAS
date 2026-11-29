# SPDX-License-Identifier: GPL-3.0-only
# Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
"""Draw the KRNELL brand files from the original renders.

    python scripts/trace-brand.py <wordmark-render.png> brand

The mark is built from its own geometry (every sloping edge is at 45 degrees).
The wordmark is traced from the render and its edges are straightened. Writes
SVG and transparent PNG files in white and black. Needs Pillow, numpy and
OpenCV.
"""

import sys
from pathlib import Path

import cv2
import numpy as np
from PIL import Image, ImageDraw

# Mark units. The long diagonal is the line x + y = 430, and the lower triangle
# hangs from it.
MARK = [
    [(0, 184), (184, 0), (430, 0), (0, 430)],
    [(219, 211), (438, 430), (219, 430)],
]
MARK_SIZE = (438, 430)
# Wordmark position beside the mark, taken from the chosen lockup.
WORD_LEFT, WORD_WIDTH, WORD_MIDDLE = 493, 920, 214.5
COLOURS = {"white": "#ffffff", "black": "#0b0b0b"}
UP = 4  # tracing resolution multiplier


def trace(path: Path):
    grey = cv2.imread(str(path), cv2.IMREAD_GRAYSCALE)
    if grey is None:
        sys.exit(f"Cannot read {path}")
    big = cv2.resize(grey, None, fx=UP, fy=UP, interpolation=cv2.INTER_CUBIC)
    big = cv2.GaussianBlur(big, (5, 5), 0)
    _, mask = cv2.threshold(big, 127, 255, cv2.THRESH_BINARY)
    contours, tree = cv2.findContours(mask, cv2.RETR_CCOMP, cv2.CHAIN_APPROX_NONE)
    shapes = []
    for contour in contours:
        if cv2.contourArea(contour) < 400 * UP * UP:
            continue  # specks
        points = cv2.approxPolyDP(contour, 1.6 * UP, True)[:, 0, :].astype(float) / UP
        shapes.append(points)
    holes = [h for h in tree[0] if h[3] != -1]
    return grey, shapes, len(holes)


def straighten(shapes):
    """Make near-level edges level, then align edges that share a line."""
    for axis in (1, 0):  # horizontal edges share y, vertical edges share x
        flat = []  # (value, shape, index a, index b)
        for s, pts in enumerate(shapes):
            n = len(pts)
            for a in range(n):
                b = (a + 1) % n
                across = abs(pts[b][axis] - pts[a][axis])
                along = abs(pts[b][1 - axis] - pts[a][1 - axis])
                if along > 6 and across < 0.07 * along:
                    flat.append(((pts[a][axis] + pts[b][axis]) / 2, s, a, b))
        flat.sort()
        groups = []
        for edge in flat:
            if groups and edge[0] - groups[-1][-1][0] <= 2.5:
                groups[-1].append(edge)
            else:
                groups.append([edge])
        for group in groups:
            value = round(float(np.mean([e[0] for e in group])) * 2) / 2
            for _, s, a, b in group:
                shapes[s][a][axis] = value
                shapes[s][b][axis] = value
    cleaned = []
    for pts in shapes:
        keep = []
        n = len(pts)
        for i in range(n):
            p, q, r = pts[i - 1], pts[i], pts[(i + 1) % n]
            ax, ay = q - p
            bx, by = r - q
            length = max(np.hypot(*(r - p)), 1e-6)
            # Drop points that sit on a straight line between their neighbours.
            if abs(ax * by - ay * bx) / length > 1.2:
                keep.append(q)
        cleaned.append(np.array(keep))
    return cleaned


def mismatch(grey, shapes):
    """Share of the lettering that differs between the render and the trace."""
    big = Image.new("L", (grey.shape[1] * UP, grey.shape[0] * UP), 0)
    draw = ImageDraw.Draw(big)
    for pts in shapes:
        draw.polygon([(x * UP, y * UP) for x, y in pts], fill=255)
    mine = np.array(big.resize((grey.shape[1], grey.shape[0]), Image.LANCZOS)) > 127
    theirs = grey > 127
    return (mine ^ theirs).sum() / theirs.sum()


def svg(shapes, width, height, colour):
    path = "".join(
        "M" + " L".join(f"{x:.2f} {y:.2f}".replace(".00", "") for x, y in pts) + "Z"
        for pts in shapes
    )
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width:g} {height:g}" '
        f'role="img" aria-label="KRNELL"><path fill="{colour}" d="{path}"/></svg>\n'
    )


def png(shapes, width, height, colour, pixels_wide, file: Path):
    scale = pixels_wide / width
    over = 4
    size = (round(width * scale), round(height * scale))
    alpha = Image.new("L", (size[0] * over, size[1] * over), 0)
    draw = ImageDraw.Draw(alpha)
    for pts in shapes:
        draw.polygon([(x * scale * over, y * scale * over) for x, y in pts], fill=255)
    alpha = alpha.resize(size, Image.LANCZOS)
    rgb = tuple(int(colour[i : i + 2], 16) for i in (1, 3, 5))
    image = Image.new("RGBA", size, rgb + (0,))
    image.putalpha(alpha)
    image.save(file)


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    source, out = Path(sys.argv[1]), Path(sys.argv[2])
    out.mkdir(parents=True, exist_ok=True)
    grey, raw, holes = trace(source)
    if holes:
        sys.exit("The wordmark has enclosed holes, which this script does not draw")
    shapes = straighten([p.copy() for p in raw])
    shapes.sort(key=lambda p: (p[:, 0].min(), p[:, 1].min()))
    print(f"{len(shapes)} letter shapes, difference from the render {mismatch(grey, shapes):.2%}")

    every = np.vstack(shapes)
    lo, hi = every.min(axis=0), every.max(axis=0)
    word_w, word_h = hi - lo
    word = [p - lo for p in shapes]
    mark = [np.array(p, float) for p in MARK]
    scale = WORD_WIDTH / word_w
    beside = [p * scale + (WORD_LEFT, WORD_MIDDLE - word_h * scale / 2) for p in word]
    pieces = {
        "mark": (mark, *MARK_SIZE, 1024),
        "wordmark": (word, float(word_w), float(word_h), 2000),
        "lockup": (mark + beside, WORD_LEFT + WORD_WIDTH, MARK_SIZE[1], 2400),
    }
    for name, (parts, width, height, pixels) in pieces.items():
        for tone, colour in COLOURS.items():
            stem = out / f"krnell-{name}-{tone}"
            stem.with_suffix(".svg").write_text(svg(parts, width, height, colour), encoding="utf-8")
            png(parts, width, height, colour, pixels, stem.with_suffix(".png"))
    # A copy on the original black, for places that cannot show transparency.
    lock = Image.open(out / "krnell-lockup-white.png")
    pad = round(lock.height * 0.35)
    card = Image.new("RGBA", (lock.width + 2 * pad, lock.height + 2 * pad), (0, 0, 0, 255))
    card.alpha_composite(lock, (pad, pad))
    card.convert("RGB").save(out / "krnell-lockup-on-black.png")
    print(f"Written to {out}")


if __name__ == "__main__":
    main()
