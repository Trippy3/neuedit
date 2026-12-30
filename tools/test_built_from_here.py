#!/usr/bin/env python3
"""Tests of built_from_here.py: python3 -I tools/test_built_from_here.py"""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import built_from_here as here  # noqa: E402

LOCK = '''[[package]]
name = "zbus"
version = "5.19.2"
source = "registry"

[[package]]
name = "gpui-base"
version = "1.0.0-rc.1+2"
'''


def binary(*libraries):
    paths = [f"/home/someone/.cargo/registry/src/index.crates.io-0123/{name}/src/lib.rs" for name in libraries]
    return b"\0\x7f".join(path.encode() for path in paths) + b"\0/elsewhere/other-9.9.9/src/lib.rs"


class BuiltFromHere(unittest.TestCase):
    def test_the_same_libraries(self):
        self.assertIsNone(here.problem(binary("zbus-5.19.2", "gpui-base-1.0.0-rc.1+2"), LOCK))

    def test_a_library_of_the_build_before(self):
        self.assertEqual(here.problem(binary("zbus-5.19.1", "zbus-5.19.2"), LOCK), "Cargo.lock does not have zbus 5.19.1")

    def test_a_library_that_is_gone(self):
        self.assertIn("glib 0.18.5", here.problem(binary("zbus-5.19.2", "glib-0.18.5"), LOCK))

    def test_a_binary_that_does_not_say(self):
        self.assertIn("does not say", here.problem(b"\x7fELF", LOCK))

    def test_the_lock_file_of_this_source(self):
        self.assertGreater(len(here.locked(here.LOCK.read_text(encoding="utf-8"))), 100)


if __name__ == "__main__":
    unittest.main()
