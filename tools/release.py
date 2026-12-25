#!/usr/bin/env python3
"""The rules for versions and tags, in one place for the scripts and the Release workflow.

    python3 -I tools/release.py deb-version 0.1.0-rc.1    0.1.0~rc.1, as Debian orders it
    python3 -I tools/release.py check v0.1.0              fails unless the tag fits this commit
    python3 -I tools/release.py notes v0.1.0              what the release says
    python3 -I tools/release.py previous v0.1.0 < TAGS    the tags of older versions, newest first

A version is X.Y.Z, or X.Y.Z-rc.N for a candidate. Nothing else is released.
"""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NUMBER = r"(0|[1-9][0-9]*)"
VERSION = re.compile(rf"{NUMBER}\.{NUMBER}\.{NUMBER}(?:-rc\.([1-9][0-9]*))?", re.ASCII)


def parse(version):
    """What versions are ordered by. A candidate comes before its version."""
    match = VERSION.fullmatch(version)
    if not match:
        raise SystemExit(f"not a version to release: {version!r} (X.Y.Z or X.Y.Z-rc.N)")
    major, minor, patch, candidate = match.groups()
    return int(major), int(minor), int(patch), float("inf") if candidate is None else int(candidate)


def is_candidate(version):
    return parse(version)[3] != float("inf")


def from_tag(tag):
    if not tag.startswith("v"):
        raise SystemExit(f"not a tag of a version: {tag!r} (vX.Y.Z or vX.Y.Z-rc.N)")
    parse(tag[1:])
    return tag[1:]


def deb_version(version):
    """Debian sorts 0.1.0-rc.1 after 0.1.0, and 0.1.0~rc.1 before it."""
    parse(version)
    return version.replace("-", "~")


def changes(changelog, version):
    """The part of the changelog for `version`. A candidate has what is not released yet,
    which is left there for the version itself."""
    heading = r"Unreleased" if is_candidate(version) else rf"{re.escape(version)} - [0-9]{{4}}-[0-9]{{2}}-[0-9]{{2}}"
    match = re.search(rf"^## {heading}\n(.*?)(?=^## |\Z)", changelog, re.MULTILINE | re.DOTALL)
    if not match or not match[1].strip():
        wanted = "Unreleased" if is_candidate(version) else f"{version} - YYYY-MM-DD"
        raise SystemExit(f"CHANGELOG.md says nothing under '## {wanted}'")
    return match[1].strip()


def notes(changelog, version):
    text = changes(changelog, version)
    candidate = "This is a candidate to try, not the release itself.\n\n" if is_candidate(version) else ""
    return f"""{candidate}{text}

## Install

Tested on Ubuntu 22.04 and 24.04, amd64. Download the `.deb` and `SHA256SUMS`, and in their folder:

```bash
sha256sum --check --ignore-missing SHA256SUMS
sudo apt install ./neuedit_*_amd64.deb
```

`neuedit_*_sources.tar` has the sources of the parts under the MPL and the EPL.
"""


def previous(tags, version):
    """The tags of versions before `version`, newest first. Other tags are passed over."""
    versions = [tag[1:] for tag in tags if tag.startswith("v") and VERSION.fullmatch(tag[1:])]
    older = [other for other in versions if parse(other) < parse(version)]
    return [f"v{other}" for other in sorted(older, key=parse, reverse=True)]


def crate_versions():
    command = ["cargo", "metadata", "--format-version", "1", "--locked", "--no-deps"]
    metadata = json.loads(subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, check=True).stdout)
    return {package["name"]: package["version"] for package in metadata["packages"]}


def check(version):
    for name, own in crate_versions().items():
        if own != version:
            raise SystemExit(f"the tag says {version}, and Cargo.toml {own} for {name}")
    changes((ROOT / "CHANGELOG.md").read_text(encoding="utf-8"), version)


def main(arguments):
    match arguments:
        case ["deb-version", version]:
            print(deb_version(version))
        case ["check", tag]:
            check(from_tag(tag))
        case ["notes", tag]:
            print(notes((ROOT / "CHANGELOG.md").read_text(encoding="utf-8"), from_tag(tag)), end="")
        case ["previous", tag]:
            print("".join(f"{older}\n" for older in previous(sys.stdin.read().split(), from_tag(tag))), end="")
        case _:
            raise SystemExit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
