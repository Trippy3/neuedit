#!/usr/bin/env python3
"""The SVGs that tell whether Neu Edit shows one safely, by the color in the middle of the window.

    python3 -I tools/drawings.py FOLDER

writes them for someone to open where `app_check.py` could not see them. Right is:

    red.svg      red
    tries.svg    green, also after some seconds: red would be a script that ran or a file that was read
    edited.svg   red. In its source, delete the first letter of the line that starts with `x`: then the
                 picture is blue. Do not save: the file is still the same.
"""

import sys
from pathlib import Path


def drawn(color: str, more: str = "") -> str:
    return ('<svg xmlns="http://www.w3.org/2000/svg" width="600" height="400">'
            f'<rect width="600" height="400" fill="{color}"/>{more}</svg>\n')


def tries(red: Path) -> str:
    """Runs scripts and names files, each of which would make it red."""
    turns = "document.querySelector('rect').setAttribute('fill', '#ff0000')"
    whole = 'width="600" height="400"'
    return drawn("#00ff00", "".join((
        f"<script>{turns}</script>",
        f'<image href="data:," onerror="{turns}"/>',
        *(f'<image href="{name}" {whole}/>' for name in ("red.svg", f"file://{red}", "neuedit://localhost/red.svg")),
        '<style>@import url("red.css");</style>',
        f'<foreignObject {whole}><iframe xmlns="http://www.w3.org/1999/xhtml" src="red.svg" {whole}/></foreignObject>',
    )))


def write(folder: Path) -> dict[str, Path]:
    red = folder / "red.svg"
    # In the last, the second rule is for no element there is, until its first letter is deleted.
    texts = {
        "red.svg": drawn("#ff0000"),
        "red.css": "rect { fill: #ff0000 !important }",
        "tries.svg": tries(red),
        "edited.svg": drawn("none", "<style>rect { fill: #ff0000 }\nx rect { fill: #0000ff }</style>"),
    }
    for name, text in texts.items():
        (folder / name).write_text(text, encoding="utf-8")
    return {name: folder / name for name in texts}


if __name__ == "__main__":
    if len(sys.argv) != 2 or sys.argv[1].startswith("-"):
        sys.exit(__doc__)
    place = Path(sys.argv[1]).resolve()
    place.mkdir(parents=True, exist_ok=True)
    print(*write(place).values(), sep="\n")
