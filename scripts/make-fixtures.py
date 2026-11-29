# SPDX-License-Identifier: GPL-3.0-only
# Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
"""Create a synthetic, scattered two-wedding library for end-to-end testing.

    python scripts/make-fixtures.py <empty-output-folder>

Needs ffmpeg on PATH. Photos carry real EXIF capture dates and videos carry a
container creation time. Nothing outside the output folder is touched.
"""

import json
import os
import struct
import subprocess
import sys
import time
from pathlib import Path


def exif_segment(taken: str, make: str, model: str) -> bytes:
    """A minimal little-endian EXIF block with camera and DateTimeOriginal."""

    def ascii_field(s):
        return s.encode() + b"\x00"

    values = [ascii_field(make), ascii_field(model), ascii_field(taken)]
    ifd0_at = 8
    ifd0_size = 2 + 3 * 12 + 4
    data_at = ifd0_at + ifd0_size
    make_at = data_at
    model_at = make_at + len(values[0])
    exif_at = model_at + len(values[1])
    exif_size = 2 + 1 * 12 + 4
    taken_at = exif_at + exif_size
    tiff = b"II*\x00" + struct.pack("<I", ifd0_at)
    tiff += struct.pack("<H", 3)
    tiff += struct.pack("<HHII", 0x010F, 2, len(values[0]), make_at)
    tiff += struct.pack("<HHII", 0x0110, 2, len(values[1]), model_at)
    tiff += struct.pack("<HHII", 0x8769, 4, 1, exif_at)
    tiff += struct.pack("<I", 0)
    tiff += values[0] + values[1]
    tiff += struct.pack("<H", 1)
    tiff += struct.pack("<HHII", 0x9003, 2, len(values[2]), taken_at)
    tiff += struct.pack("<I", 0)
    tiff += values[2]
    body = b"Exif\x00\x00" + tiff
    return b"\xff\xe1" + struct.pack(">H", len(body) + 2) + body


def ffmpeg(*args):
    subprocess.run(["ffmpeg", "-loglevel", "error", "-y", *args], check=True)


SOURCES = ["testsrc2", "smptebars", "rgbtestsrc", "mandelbrot", "yuvtestsrc", "pal75bars"]


def photo(path: Path, seed: int, taken: str | None):
    path.parent.mkdir(parents=True, exist_ok=True)
    src = SOURCES[seed % len(SOURCES)]
    ffmpeg(
        "-f", "lavfi", "-i", f"{src}=size=640x480:rate=1",
        "-vf", f"hue=h={(seed * 47) % 360},noise=alls={seed % 9}:all_seed={seed}",
        "-frames:v", "1", "-q:v", "4", str(path),
    )
    if taken:
        data = path.read_bytes()
        assert data[:2] == b"\xff\xd8"
        path.write_bytes(data[:2] + exif_segment(taken, "Testcam", "TC-1") + data[2:])


def video(path: Path, seed: int, created: str | None):
    path.parent.mkdir(parents=True, exist_ok=True)
    args = ["-f", "lavfi", "-i", f"testsrc2=size=320x240:rate=12:duration={2 + seed % 3}"]
    args += ["-vf", f"hue=h={seed * 61 % 360}"]
    if created:
        args += ["-metadata", f"creation_time={created}"]
    ffmpeg(*args, "-c:v", "mpeg4", "-q:v", "8", str(path))


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    root = Path(sys.argv[1]).resolve()
    if root.exists() and any(root.iterdir()):
        sys.exit(f"{root} is not empty. Choose an empty folder.")
    lib = root / "library"

    # (relative path, EXIF time or None, expected event / part or None)
    photos = [
        ("Downloads/DSC_0101.jpg", "2023:10:12 19:30:00", "Saira Wedding/Mehndi"),
        ("Downloads/DSC_0102.jpg", "2023:10:14 20:10:00", "Saira Wedding/Baraat"),
        ("Downloads/DSC_0103.jpg", "2023:10:15 00:40:00", "Saira Wedding/Baraat"),
        ("Phone Backup/DCIM/Camera/IMG_5521.jpg", "2023:10:16 21:00:00", "Saira Wedding/Walima"),
        ("Phone Backup/DCIM/Camera/IMG_6001.jpg", "2024:04:07 18:00:00", "Bilal Wedding/Mehndi"),
        ("Phone Backup/DCIM/Camera/IMG_6002.jpg", "2024:04:08 21:15:00", "Bilal Wedding/Baraat"),
        ("Phone Backup/DCIM/Camera/IMG_6003.jpg", "2024:04:10 20:05:00", "Bilal Wedding/Walima"),
        ("Saira wedding Mehndi/m1.jpg", None, "Saira Wedding/Mehndi"),
        ("Saira wedding Walima/w1.jpg", "2023:10:16 20:00:00", "Saira Wedding/Walima"),
        ("Bilal wedding photos/a1.jpg", None, "Bilal Wedding/Photography"),
        ("Downloads/IMG-20240408-WA0004.jpg", None, "Bilal Wedding/Baraat"),
        ("Downloads/holiday.jpg", "2023:06:02 11:00:00", None),
        ("Downloads/unknown.jpg", None, None),
    ]
    videos = [
        ("Downloads/Saira wedding teaser.mp4", None, "Saira Wedding/Teaser"),
        ("Saira wedding Baraat/VID001.mp4", "2023-10-14T14:30:00Z", "Saira Wedding/Baraat"),
        ("Bilal wedding videos/entry.mp4", None, "Bilal Wedding/Videos"),
        ("Phone Backup/DCIM/Camera/VID_20240410_180000.mp4", None, "Bilal Wedding/Walima"),
    ]
    # Cases that must wait for a person.
    photos += [
        # Only the modified date falls inside an event.
        ("Downloads/scan_old.jpg", None, None),
        # The name says Saira, the camera says Bilal's Baraat day.
        ("Downloads/Saira portrait.jpg", "2024:04:08 19:00:00", None),
        # Names the occasion but not which one.
        ("Wedding/wedding.jpg", None, None),
        # Same name and destination as another file.
        ("Zed backup/Saira Walima/w1.jpg", "2023:10:16 22:00:00", None),
        # An everyday picture from the same month as a wedding, but not part of it.
        ("Downloads/DSC_0900.jpg", "2023:10:25 12:00:00", None),
    ]
    expected = {}
    for i, (rel, taken, want) in enumerate(photos, 1):
        photo(lib / rel, i, taken)
        expected[rel] = want
    for i, (rel, created, want) in enumerate(videos, 1):
        video(lib / rel, i, created)
        expected[rel] = want

    # Things that exercise other features.
    (lib / "Downloads/Copy of DSC_0101.jpg").write_bytes((lib / "Downloads/DSC_0101.jpg").read_bytes())
    ffmpeg("-i", str(lib / "Downloads/DSC_0102.jpg"), "-vf", "scale=320:240", str(lib / "Downloads/DSC_0102 small.jpg"))
    docs = root / "messy"
    for rel, body in {
        "Downloads/report.pdf": b"%PDF-1.4 test",
        "Downloads/electricity bill.pdf": b"%PDF-1.4 bill",
        "Downloads/tool-setup.exe": b"MZ test",
        "Downloads/backup.zip": b"PK\x05\x06" + b"\x00" * 18,
        "Downloads/Tax 2024/form16.pdf": b"%PDF-1.4 tax",
        "Downloads/The.Great.Film.2019.1080p.BluRay.mkv": b"film",
        "Downloads/The.Great.Film.2019.1080p.BluRay.en.srt": b"1",
        "Downloads/Some.Show.S02E05.mkv": b"episode",
        "Downloads/photo-that-is-a-program.jpg": b"MZ\x90\x00\x03\x00\x00\x00",
        "Downloads/big-video-notes.bin": os.urandom(3_000_000),
    }.items():
        p = docs / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_bytes(body)
    (docs / "Downloads/Empty folder/inner").mkdir(parents=True, exist_ok=True)

    # Files changed moments ago are deliberately skipped, so age everything.
    # Modified dates are meaningless on purpose: they are all the same day.
    old = time.mktime((2025, 6, 1, 12, 0, 0, 0, 0, -1))
    for p in root.rglob("*"):
        if p.is_file():
            os.utime(p, (old, old))
    inside = time.mktime((2023, 10, 14, 15, 0, 0, 0, 0, -1))
    os.utime(lib / "Downloads/scan_old.jpg", (inside, inside))

    events = [
        {
            "name": "Saira Wedding", "category": "Wedding",
            "dateFrom": "2023-10-12", "dateTo": "2023-10-16",
            "subEvents": [
                {"name": "Mehndi", "date": "2023-10-12"},
                {"name": "Baraat", "date": "2023-10-14"},
                {"name": "Walima", "date": "2023-10-16"},
                {"name": "Teaser"},
            ],
        },
        {
            "name": "Bilal Wedding", "category": "Wedding",
            "dateFrom": "2024-04-07", "dateTo": "2024-04-10",
            "subEvents": [
                {"name": "Mehndi", "date": "2024-04-07"},
                {"name": "Baraat", "date": "2024-04-08"},
                {"name": "Walima", "date": "2024-04-10"},
                {"name": "Photography"},
                {"name": "Videos"},
            ],
        },
    ]
    (root / "events.json").write_text(json.dumps(events, indent=2), encoding="utf-8")
    (root / "expected.json").write_text(json.dumps(expected, indent=2), encoding="utf-8")
    print(f"{len(photos)} photos and {len(videos)} videos written to {lib}")


if __name__ == "__main__":
    main()
