#!/usr/bin/env python3
"""Tests of apt_index.py, with keys that are thrown away: python3 -I tools/test_apt_index.py"""

import hashlib
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import apt_index  # noqa: E402

DAY = 1_800_000_000


def gpg(home, *arguments):
    return subprocess.run(["gpg", "--homedir", home, "--batch", "--pinentry-mode", "loopback", "--passphrase", "",
                           *arguments], check=True, capture_output=True).stdout


def make_key(home, name):
    """A new key in `home`; returns a file with its public half."""
    home.mkdir(mode=0o700, exist_ok=True)
    gpg(home, "--quick-gen-key", f"{name} <{name}@example.invalid>", "ed25519", "sign", "never")
    public = home.parent / f"{name}.gpg"
    public.write_bytes(gpg(home, "--export", f"{name}@example.invalid"))
    return public


def make_deb(folder, version, name="neuedit", architecture="amd64"):
    """A package with nothing in it, named as package-deb.sh names it."""
    root = folder / "root"
    (root / "DEBIAN").mkdir(parents=True, exist_ok=True)
    (root / "DEBIAN/control").write_text(f"Package: {name}\nVersion: {version}-1\nArchitecture: {architecture}\n"
                                         "Maintainer: T <t@example.invalid>\nDescription: Trial\n Of nothing.\n")
    deb = folder / f"neuedit_{version}-1_amd64.deb"
    subprocess.run(["dpkg-deb", "--root-owner-group", "--build", root, deb], check=True, capture_output=True)
    return deb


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


if __name__ == "__main__":
    unittest.main()
