#!/usr/bin/env python3
"""Tests of apt_index.py, with keys that are thrown away: python3 -I tools/test_apt_index.py"""

import hashlib
import re
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import apt_index  # noqa: E402
import try_apt  # noqa: E402
from try_apt import make_deb, make_key  # noqa: E402

DAY = 1_800_000_000


class InFolder(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)


class Index(InFolder):
    def test_the_package_is_described_with_where_it_stays(self):
        deb = make_deb(self.folder, "0.4.0")
        text = apt_index.packages(deb, "0.4.0").decode()
        self.assertIn("Package: neuedit\nVersion: 0.4.0-1\n", text)
        self.assertIn(" Of nothing.\n", text)
        self.assertIn("\nFilename: download/v0.4.0/neuedit_0.4.0-1_amd64.deb\n", text)
        self.assertIn(f"\nSize: {deb.stat().st_size}\n", text)
        self.assertIn(f"\nSHA256: {hashlib.sha256(deb.read_bytes()).hexdigest()}\n", text)
        self.assertEqual(text.count("Package:"), 1)

    def test_another_package_or_version_is_refused(self):
        for deb, version in [(make_deb(self.folder, "0.4.0", name="sudo"), "0.4.0"),
                             (make_deb(self.folder, "0.4.1", architecture="arm64"), "0.4.1")]:
            with self.assertRaises(SystemExit):
                apt_index.packages(deb, version)
        other = make_deb(self.folder, "0.4.2").rename(self.folder / "neuedit_0.4.3-1_amd64.deb")
        with self.assertRaises(SystemExit):
            apt_index.packages(other, "0.4.3")

    def test_the_list_names_the_index_and_its_day(self):
        text = apt_index.release_file(b"Package: neuedit\n", DAY)
        self.assertIn("Origin: Neu Edit\n", text)
        self.assertIn("Date: Fri, 15 Jan 2027 08:00:00 GMT\n", text)
        self.assertTrue(text.endswith(f"SHA256:\n {hashlib.sha256(b'Package: neuedit' + bytes([10])).hexdigest()} 17 Packages\n"))


class Signature(InFolder):
    def test_it_is_signed_by_the_key_that_users_have(self):
        key = make_key(self.folder / "home", "one")
        with mock.patch.dict("os.environ", GNUPGHOME=str(self.folder / "home")):
            signed = apt_index.sign("Origin: Neu Edit\n", key)
        self.assertEqual(apt_index.verified(signed, key), "Origin: Neu Edit\n")

    def test_another_key_and_a_changed_list_are_refused(self):
        key, other = make_key(self.folder / "home", "one"), make_key(self.folder / "home2", "two")
        with mock.patch.dict("os.environ", GNUPGHOME=str(self.folder / "home")):
            signed = apt_index.sign("Origin: Neu Edit\n", key)
            with self.assertRaises(SystemExit):
                apt_index.sign("Origin: Neu Edit\n", other)
        for wrong, by in [(signed, other), (signed.replace(b"Neu Edit", b"Old Edit"), key), (b"Origin: Neu Edit\n", key)]:
            with self.assertRaises(SystemExit):
                apt_index.verified(wrong, by)

    def test_without_a_key_nothing_is_signed(self):
        with self.assertRaises(SystemExit):
            apt_index.sign("Origin: Neu Edit\n", self.folder / "none.gpg")


class Files(InFolder):
    def test_both_files_are_written_and_fit_the_package(self):
        key, deb = make_key(self.folder / "home", "one"), make_deb(self.folder, "0.4.0")
        with mock.patch.dict("os.environ", GNUPGHOME=str(self.folder / "home")):
            made = apt_index.write(deb, "0.4.0", self.folder, key)
        self.assertEqual([path.name for path in made], ["InRelease", "Packages"])
        apt_index.check(self.folder, deb, "0.4.0", key)
        packages = self.folder / "Packages"
        good = packages.read_bytes()
        packages.write_bytes(good + b"\nPackage: sudo\n")
        with self.assertRaises(SystemExit):
            apt_index.check(self.folder, deb, "0.4.0", key)
        packages.write_bytes(good)
        deb.write_bytes(deb.read_bytes() + b"x")
        with self.assertRaises(SystemExit):
            apt_index.check(self.folder, deb, "0.4.0", key)


class Readme(unittest.TestCase):
    """What users are told, in both languages."""

    def test_the_commands_are_the_same(self):
        for what in ("--show-keys", "tee /etc/apt", "apt install neuedit", "rm /etc/apt"):
            self.assertEqual(try_apt.commands_of(what), try_apt.commands_of(what, "README.ja.md"))

    def test_what_is_added_is_what_is_removed(self):
        added = try_apt.commands_of("--show-keys") + try_apt.commands_of("tee /etc/apt")
        files = [sorted(set(re.findall(r"/etc/apt/\S+/\S*neuedit\S*", commands)))
                 for commands in (added, try_apt.commands_of("rm /etc/apt"))]
        self.assertEqual(files[0], files[1])
        self.assertEqual(len(files[0]), 3)

    @unittest.skipUnless(apt_index.KEY.is_file(), "there is no key yet")
    def test_the_key_is_the_one_that_is_told(self):
        shown = apt_index.fingerprint(apt_index.KEY)
        for readme in ("README.md", "README.ja.md"):
            with self.subTest(readme):
                text = (apt_index.KEY.parents[2] / readme).read_text(encoding="utf-8")
                self.assertEqual((text.count(shown), text.count("FINGERPRINT")), (2, 0))  # Told, and compared.


if __name__ == "__main__":
    unittest.main()
