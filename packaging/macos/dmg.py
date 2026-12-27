#!/usr/bin/python3
"""Draw `dmg.svg`, what the window of the disk image shows behind the icons, into `dmg.png` and
`dmg@2x.png`, on Linux: python3-gi, librsvg's loader and Noto Sans CJK JP do it.

    packaging/macos/dmg.py
"""
from pathlib import Path

import gi

gi.require_version("GdkPixbuf", "2.0")
from gi.repository import GdkPixbuf  # noqa: E402

HERE = Path(__file__).resolve().parent

for name, width in (("dmg.png", 640), ("dmg@2x.png", 1280)):
    drawn = GdkPixbuf.Pixbuf.new_from_file_at_scale(str(HERE / "dmg.svg"), width, -1, True)
    if not drawn.savev(str(HERE / name), "png", [], []) or drawn.get_width() != width:
        raise SystemExit(f"could not draw {name}")
