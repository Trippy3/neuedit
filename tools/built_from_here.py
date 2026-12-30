#!/usr/bin/env python3
"""Whether a binary was built with the libraries of this Cargo.lock.

    python3 -I tools/built_from_here.py BINARY

A build that fails leaves the binary of the one before, and tests of that pass without saying
anything about the new code. Panic messages name the files of the libraries, with versions:
none may be of a version that Cargo.lock does not have. Changes to Neu Edit alone do not show
here, so look at how the build ended, too. To test another version on purpose: NE_ANY_BINARY=1.
"""
import os
import re
import sys
from pathlib import Path

LOCK = Path(__file__).resolve().parent.parent / "Cargo.lock"
# .../registry/src/index.crates.io-1949cf8c6b5b557f/zbus-5.19.2/src/...
PACKAGE = re.compile(r'^name = "(.+)"\nversion = "(.+)"$', re.MULTILINE)
SOURCE = re.compile(rb"registry/src/[^/\0]+/([A-Za-z0-9_-]+?)-(\d+\.\d+\.\d+[0-9A-Za-z.+-]*)/")


def libraries(binary):
    return {(name.decode(), version.decode()) for name, version in SOURCE.findall(binary)}


def locked(lock):
    return set(PACKAGE.findall(lock))


def problem(binary, lock):
    """What is wrong with it, or None."""
    found = libraries(binary)
    if not found:
        return "it does not say which libraries it was built with"
    strange = sorted(found - locked(lock))
    if strange:
        return "Cargo.lock does not have " + ", ".join(f"{name} {version}" for name, version in strange)
    return None


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    if os.environ.get("NE_ANY_BINARY") == "1":
        return
    path = Path(sys.argv[1])
    if not path.is_file():
        sys.exit(f"there is no {path}: build it first")
    wrong = problem(path.read_bytes(), LOCK.read_text(encoding="utf-8"))
    if wrong:
        sys.exit(f"{path} is not of this source: {wrong}. Build it again.")


if __name__ == "__main__":
    main()
