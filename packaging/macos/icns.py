#!/usr/bin/python3
"""Draw `icon.svg` into `neuedit.icns`, and `icon-dev.svg`, the trial's, into `neuedit-dev.icns`,
on Linux: python3-gi and librsvg's loader do it.

    packaging/macos/icns.py
"""
import struct
from pathlib import Path

import gi

gi.require_version("GdkPixbuf", "2.0")
from gi.repository import GdkPixbuf  # noqa: E402

HERE = Path(__file__).resolve().parent
# The kinds that hold a PNG, by its size; a size for Retina is a kind of its own.
KINDS = [(b"icp4", 16), (b"icp5", 32), (b"ic11", 32), (b"ic12", 64), (b"ic07", 128), (b"ic13", 256),
         (b"ic08", 256), (b"ic14", 512), (b"ic09", 512), (b"ic10", 1024)]


def png(svg: str, size: int) -> bytes:
    drawn = GdkPixbuf.Pixbuf.new_from_file_at_size(str(HERE / svg), size, size)
    done, data = drawn.save_to_bufferv("png", [], [])
    if not done or drawn.get_width() != size:
        raise SystemExit(f"could not draw the icon at {size}")
    return data


for svg, icns in (("icon.svg", "neuedit.icns"), ("icon-dev.svg", "neuedit-dev.icns")):
    pictures = {size: png(svg, size) for _, size in KINDS}
    parts = b"".join(kind + struct.pack(">I", len(pictures[size]) + 8) + pictures[size] for kind, size in KINDS)
    (HERE / icns).write_bytes(b"icns" + struct.pack(">I", len(parts) + 8) + parts)
