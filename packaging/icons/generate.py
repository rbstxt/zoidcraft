#!/usr/bin/env python3
"""Rebuild every app icon from zoidcraft.svg. Needs macOS (iconutil) and rsvg-convert (brew install librsvg)."""
import re
import struct
import subprocess
import tempfile
from pathlib import Path

ICONS = Path(__file__).resolve().parent
PACKAGING = ICONS.parent
SVG = (ICONS / "zoidcraft.svg").read_text()


def png(size, mac=False):
    svg = SVG
    if size <= 32:  # the keyframe would only blur the Z
        svg = re.sub(r'<path id="keyframe".*?/>', "", svg)
    if mac:  # Apple's icon grid: an 824 px plate centred on a 1024 px canvas
        pad = 1024 * 100 / 824
        svg = svg.replace("0 0 1024 1024", f"{-pad} {-pad} {1024 + 2 * pad} {1024 + 2 * pad}")
    command = ["rsvg-convert", "-w", str(size), "-h", str(size)]
    return subprocess.run(command, input=svg.encode(), stdout=subprocess.PIPE, check=True).stdout


def ico(sizes):
    images = [png(size) for size in sizes]
    header, offset = struct.pack("<3H", 0, 1, len(sizes)), 6 + 16 * len(sizes)
    for size, data in zip(sizes, images):
        header += struct.pack("<4B2H2I", size % 256, size % 256, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    return header + b"".join(images)


for size in (32, 256, 512):
    (ICONS / f"zoidcraft-{size}.png").write_bytes(png(size))
(PACKAGING / "windows/zoidcraft.ico").write_bytes(ico((16, 24, 32, 48, 64, 128, 256)))
with tempfile.TemporaryDirectory(suffix=".iconset") as iconset:
    for size in (16, 32, 128, 256, 512):
        Path(iconset, f"icon_{size}x{size}.png").write_bytes(png(size, mac=True))
        Path(iconset, f"icon_{size}x{size}@2x.png").write_bytes(png(size * 2, mac=True))
    subprocess.run(["iconutil", "-c", "icns", iconset, "-o", PACKAGING / "macos/AppIcon.icns"], check=True)
