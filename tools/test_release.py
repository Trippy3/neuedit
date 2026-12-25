#!/usr/bin/env python3
"""Tests of release.py: python3 -I tools/test_release.py"""

import importlib.util
import shutil
import subprocess
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("release", Path(__file__).with_name("release.py"))
release = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release)

ORDER = ["0.1.0-rc.1", "0.1.0-rc.2", "0.1.0-rc.10", "0.1.0", "0.1.1", "0.2.0-rc.1", "0.2.0", "0.10.0", "1.0.0"]
CHANGELOG = """# Changelog

## Unreleased

- New.

## 0.1.0 - 2027-01-10

- First.

### Fixed

- One.

## 0.0.9 - 2027-01-01
"""


class Versions(unittest.TestCase):
    def test_only_versions_and_candidates_are_released(self):
        for bad in ["", "0.1", "01.0.0", "0.1.0-beta.1", "0.1.0-rc", "0.1.0-rc.0", "0.1.0-rc.1-1", "0.1.0+b",
                    "0.1.0\n", "0.1.0;id", "v0.1.0", "٠.١.٠"]:
            with self.subTest(bad), self.assertRaises(SystemExit):
                release.parse(bad)
        for bad in ["0.1.0", "vv0.1.0", "version", "v0.1.0 ", "v$(id)"]:
            with self.subTest(bad), self.assertRaises(SystemExit):
                release.from_tag(bad)
        self.assertEqual(release.from_tag("v0.1.0-rc.1"), "0.1.0-rc.1")

    def test_order(self):
        self.assertEqual(sorted(reversed(ORDER), key=release.parse), ORDER)

    @unittest.skipUnless(shutil.which("dpkg"), "needs dpkg")
    def test_debian_orders_them_the_same(self):
        for older, newer in zip(ORDER, ORDER[1:]):
            versions = [f"{release.deb_version(version)}-1" for version in (older, newer)]
            with self.subTest(versions):
                subprocess.run(["dpkg", "--compare-versions", versions[0], "lt", versions[1]], check=True)

    def test_previous(self):
        tags = ["v0.2.0", "nightly", "v0.1.0-rc.2", "v0.1.0", "v0.1.0-rc.1", "0.0.1", "v0.1.0-beta"]
        self.assertEqual(release.previous(tags, "0.1.0"), ["v0.1.0-rc.2", "v0.1.0-rc.1"])
        self.assertEqual(release.previous(tags, "0.1.0-rc.1"), [])


class Notes(unittest.TestCase):
    def test_a_version_has_its_own_part(self):
        self.assertEqual(release.changes(CHANGELOG, "0.1.0"), "- First.\n\n### Fixed\n\n- One.")

    def test_a_candidate_has_what_is_not_released(self):
        self.assertEqual(release.changes(CHANGELOG, "0.2.0-rc.1"), "- New.")
        self.assertTrue(release.notes(CHANGELOG, "0.2.0-rc.1").startswith("This is a candidate"))
        self.assertTrue(release.notes(CHANGELOG, "0.1.0").startswith("- First."))

    def test_nothing_said_is_refused(self):
        for version in ["0.2.0", "0.0.9"]:
            with self.subTest(version), self.assertRaises(SystemExit):
                release.changes(CHANGELOG, version)
        with self.assertRaises(SystemExit):
            release.changes(CHANGELOG.replace("- New.", ""), "0.2.0-rc.1")


if __name__ == "__main__":
    unittest.main()
