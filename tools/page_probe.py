"""Whether this Mac shows what WebKit draws, found out without Neu Edit.

GitHub's Macs with macOS 27.0.1 do not (seen in December 2026): text and SVGs in a page of WebKit's
are missing on the screen, in Safari too, while WebKit's own picture of the page has them. Its
process may not make the IOSurfaces they are drawn on. What cannot be seen there is no fault of
the app that shows the page, and it is no success either.
"""

import struct
import subprocess
from pathlib import Path

SOURCE = Path(__file__).with_suffix(".m")
SHOWN, NOT_SHOWN, UNCLEAR = "shown", "not shown", "unclear"
# Where each part of the page is, and its color.
PARTS = {"page": (0.05, "blue"), "box": (0.2, "red"), "svg": (0.5, "green"), "img": (0.8, "yellow")}
RIGHT = {name: color for name, (_, color) in PARTS.items()}
# What macOS paints is there, and what WebKit draws is not.
MISSING = {**RIGHT, "svg": "blue", "img": "blue"}
REFUSED = "IOSurface creation failed"
COLORS = {"red": (1, 0, 0), "green": (0, 1, 0), "blue": (0, 0, 1), "yellow": (1, 1, 0)}
FAR = 60  # The display's own colors differ a little from those that were asked for.


def color_at(bmp: bytes, x: float, y: float) -> str | None:
    """Which of the COLORS a picture mostly has there, if any. `x` and `y` are from 0 to 1."""
    start, (width, height), bits = *struct.unpack_from("<I", bmp, 10), struct.unpack_from("<ii", bmp, 18), bmp[28]
    line = (width * bits // 8 + 3) // 4 * 4
    row = int(abs(height) * y)
    row = abs(height) - 1 - row if height > 0 else row  # Mostly the lowest line comes first.
    at = start + row * line + int(width * x) * (bits // 8)
    blue, green, red = bmp[at:at + 3]
    found = (red, green, blue)
    for name, wanted in COLORS.items():
        if min(v for v, on in zip(found, wanted) if on) > max(v for v, on in zip(found, wanted) if not on) + FAR:
            return name
    return None


def color_in(picture: Path, x: float = 0.5, y: float = 0.5) -> str | None:
    bmp = picture.with_suffix(".bmp")
    subprocess.run(["sips", "-s", "format", "bmp", picture, "--out", bmp], capture_output=True, check=True, timeout=60)
    return color_at(bmp.read_bytes(), x, y)


def judge(screen: dict, own: dict, logged: list[str]) -> str:
    """From the colors on the screen and in WebKit's own picture, and what macOS logged. Only
    if all of it is as on GitHub's Macs, WebKit's drawings are not shown."""
    if screen == RIGHT:
        return SHOWN
    refused = any(SOURCE.stem in line and REFUSED in line for line in logged)
    return NOT_SHOWN if own == RIGHT and screen == MISSING and refused else UNCLEAR


def probe(folder: Path) -> str:
    """Opens a window for some seconds. Leaves its pictures and the log in `folder`."""
    program = folder / SOURCE.stem
    try:
        subprocess.run(["clang", "-fobjc-arc", "-framework", "AppKit", "-framework", "WebKit", SOURCE, "-o", program],
                       capture_output=True, check=True, timeout=60)
        subprocess.run([program, folder], capture_output=True, check=True, timeout=60)
        screen, own = ({name: color_in(folder / file, x) for name, (x, _) in PARTS.items()}
                       for file in ("screen.png", "own.png"))
        logged = subprocess.run(["log", "show", "--last", "2m", "--style", "compact", "--predicate",
                                 f'eventMessage CONTAINS "{REFUSED}"'], capture_output=True, text=True, timeout=60).stdout
    except (OSError, subprocess.SubprocessError, struct.error, ValueError) as error:
        print(f"      WebKit without Neu Edit: could not be tried: {error}", flush=True)
        return UNCLEAR
    (folder / "log.txt").write_text(logged, encoding="utf-8")
    found = judge(screen, own, logged.splitlines())
    print(f"      WebKit without Neu Edit: {found}; on the screen {screen}, its own picture {own}, "
          f"{logged.count(REFUSED)} times {REFUSED!r}", flush=True)
    return found
