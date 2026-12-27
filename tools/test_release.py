#!/usr/bin/env python3
"""Tests of release.py: python3 -I tools/test_release.py"""

import hashlib
import importlib.util
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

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

    def test_what_has_to_update(self):
        tags = ["v0.2.0", "nightly", "v0.1.0-rc.2", "v0.1.0", "v0.1.0-rc.10", "v0.1.0-rc.1", "0.0.1", "v0.1.0-beta",
                "v0.1.1", "v0.2.0-rc.1"]
        published = ["v0.1.0", "v0.2.0"]
        for version, older in {
            "0.1.0-rc.1": None,
            # Nobody has the candidates before it, and one of them may have failed.
            "0.1.0-rc.10": None,
            "0.1.0": "v0.1.0-rc.10",
            "0.1.1": "v0.1.0",
            # 0.1.1 was tagged, but never published.
            "0.2.0-rc.1": "v0.1.0",
            "0.2.0": "v0.2.0-rc.1",
            "0.3.0": "v0.2.0",
        }.items():
            with self.subTest(version):
                self.assertEqual(release.updates_from(tags, published, version), older)


class Systems(unittest.TestCase):
    MANIFEST = '[workspace.package]\nversion = "0.3.0"\nedition = "2024"\n\n[dependencies]\nserde = { version = "1" }\n'

    def names(self, *manifests):
        return [system["macos"] for system in release.systems(*manifests)]

    def test_all_are_tried_before_a_release(self):
        for before in [None, self.MANIFEST.replace("0.3.0", "0.2.0"), self.MANIFEST.replace("0.3.0", "0.3.0-rc.1")]:
            with self.subTest(before):
                self.assertEqual(self.names(self.MANIFEST, before), list(release.SYSTEMS))

    def test_other_changes_are_tried_on_one(self):
        for before in [self.MANIFEST, self.MANIFEST.replace('"1"', '"2"')]:
            with self.subTest(before):
                self.assertEqual(self.names(self.MANIFEST, before), [release.EVERYDAY])

    def test_one_of_them_is_the_everyday_one(self):
        everyday = [system["macos"] for system in release.systems(self.MANIFEST) if system["everyday"]]
        self.assertEqual(everyday, [release.EVERYDAY])

    def test_no_version_is_no_reason_to_try_less(self):
        for manifests in [("", self.MANIFEST), (self.MANIFEST, ""), ("", "")]:
            with self.subTest(manifests), self.assertRaises(SystemExit):
                release.systems(*manifests)

    def test_the_notes_name_them(self):
        self.assertIn("tested on macOS 15, 26 and 27.", release.notes(CHANGELOG, "0.1.0"))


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

    def install(self, version, *files, sums=None):
        """What the notes' commands hand to sudo in a folder with `files`."""
        commands = release.notes(CHANGELOG, version).split("```bash\n")[1].split("```")[0]
        with tempfile.TemporaryDirectory() as folder:
            for name in files:
                Path(folder, name).write_text(name)
            own = release.deb_file(version)
            Path(folder, "SHA256SUMS").write_text(f"{hashlib.sha256(own.encode()).hexdigest()}  {own}\n" if sums is None else sums)
            done = subprocess.run(["bash", "-c", f'sudo() {{ echo "sudo $*"; }}\n{commands}'], cwd=folder,
                                  stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        return [line for line in done.stdout.splitlines() if line.startswith("sudo")], done.returncode

    def test_only_the_package_that_was_checked_is_installed(self):
        names = {"0.1.0": "neuedit_0.1.0-1_amd64.deb", "0.2.0-rc.1": "neuedit_0.2.0.rc.1-1_amd64.deb"}
        for version, own in names.items():
            with self.subTest(version):
                self.assertEqual(self.install(version, *names.values()), ([f"sudo apt install ./{own}"], 0))

    def test_nothing_is_installed_without_a_good_checksum(self):
        own = "neuedit_0.1.0-1_amd64.deb"
        for what, files, sums in [("another checksum", [own], f"{'0' * 64}  {own}\n"),
                                  ("only of another file", [own], f"{'0' * 64}  neuedit_0.1.0.rc.1-1_amd64.deb\n"),
                                  ("no checksums", [own], ""), ("no package", [], None)]:
            with self.subTest(what):
                installed, code = self.install("0.1.0", *files, sums=sums)
                self.assertEqual(installed, [])
                self.assertNotEqual(code, 0)


    @unittest.skipUnless(shutil.which("shasum"), "needs shasum")
    def test_the_disk_image_is_checked(self):
        own = release.dmg_file("0.1.0")
        self.assertEqual(own, "NeuEdit-0.1.0-macos-arm64.dmg")
        commands = release.notes(CHANGELOG, "0.1.0").split("```sh\n")[1].split("```")[0]
        right = f"{hashlib.sha256(own.encode()).hexdigest()}  {own}\n"
        other = f"{'0' * 64}  neuedit_0.1.0-1_amd64.deb\n" # Not downloaded, and not asked for.
        for what, sums, fine in [("right", other + right, True), ("another checksum", f"{'0' * 64}  {own}\n", False),
                                 ("only of another file", other, False), ("no checksums", "", False)]:
            with self.subTest(what), tempfile.TemporaryDirectory() as folder:
                Path(folder, own).write_text(own)
                Path(folder, "SHA256SUMS").write_text(sums)
                done = subprocess.run(["bash", "-c", commands], cwd=folder, capture_output=True)
                self.assertEqual(done.returncode == 0, fine, done)


@unittest.skipUnless(shutil.which("dpkg-deb"), "needs dpkg-deb")
class Older(unittest.TestCase):
    """What GitHub has is made up here; the packages are real, but empty."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.into = self.folder / "older"

    def package(self, version, name=None, spoil=False):
        """A folder as the workflow keeps it, with the package of `version`."""
        kept = Path(tempfile.mkdtemp(dir=self.folder))
        control = kept / "root/DEBIAN/control"
        control.parent.mkdir(parents=True)
        control.write_text(f"Package: neuedit\nVersion: {release.deb_version(version)}-1\nArchitecture: amd64\n"
                           "Maintainer: Nobody\nDescription: a test\n")
        control.parent.chmod(0o755)
        deb = kept / (name or release.deb_file(version))
        subprocess.run(["dpkg-deb", "--build", kept / "root", deb], stdout=subprocess.DEVNULL, check=True)
        shutil.rmtree(kept / "root")
        (kept / "SHA256SUMS").write_text(f"{hashlib.sha256(deb.read_bytes()).hexdigest()}  {deb.name}\n")
        if spoil:
            deb.write_bytes(deb.read_bytes() + b"x")
        return kept

    def fetch(self, version, tags, releases=None, runs=None):
        """`releases` and `runs` have the folder of each tag's package."""
        releases, runs, real = releases or {}, runs or {}, release.output

        def output(*command):
            match command:
                case ["git", "tag", "--list"]:
                    return "\n".join(tags)
                case ["git", "rev-parse", "--verify", _]:
                    return "abc\n"
                case ["gh", "api", "--paginate", "repos/o/r/releases", *_]:
                    return "\n".join(releases)
                case ["gh", "api", "--method", "GET", "repos/o/r/actions/workflows/release.yml/runs", *rest]:
                    self.assertIn("head_sha=abc", rest)
                    return next((f"{tag}\n" for tag in runs if f"branch={tag}" in rest), "")
                case ["gh", "release", "download", tag, *_]:
                    shutil.copytree(releases[tag], self.into)
                case ["gh", "run", "download", tag, *_]:
                    shutil.copytree(runs[tag], self.into)
                case ["dpkg-deb", *_]:
                    return real(*command)
                case _:
                    self.fail(command)

        with mock.patch.object(release, "output", output), mock.patch.dict(os.environ, GITHUB_REPOSITORY="o/r"):
            return release.fetch_older(version, self.into)

    def test_the_first_candidate_updates_nothing(self):
        self.assertIsNone(self.fetch("0.1.0-rc.1", ["v0.1.0-rc.1"]))
        self.assertFalse(self.into.exists())

    def test_a_version_updates_its_candidate(self):
        tags, candidate = ["v0.1.0-rc.1", "v0.1.0"], {"v0.1.0-rc.1": self.package("0.1.0-rc.1")}
        for kept in ({"runs": candidate}, {"releases": candidate}):
            with self.subTest(kept):
                self.assertEqual(self.fetch("0.1.0", tags, **kept), "v0.1.0-rc.1")
                self.assertTrue((self.into / "neuedit_0.1.0.rc.1-1_amd64.deb").exists())
                shutil.rmtree(self.into)

    def test_a_candidate_that_cannot_be_had_stops_it(self):
        with self.assertRaises(SystemExit):
            self.fetch("0.1.0", ["v0.1.0-rc.1", "v0.1.0"])

    def test_an_older_package_does_not_stand_in_for_it(self):
        with self.assertRaises(SystemExit):
            self.fetch("0.2.0", ["v0.1.0", "v0.2.0-rc.1", "v0.2.0-rc.2", "v0.2.0"],
                       releases={"v0.1.0": self.package("0.1.0")}, runs={"v0.2.0-rc.1": self.package("0.2.0-rc.1")})

    def test_a_package_that_is_not_the_right_one_stops_it(self):
        two = self.package("0.1.0-rc.1")
        shutil.copy(two / release.deb_file("0.1.0-rc.1"), two / "neuedit_other_amd64.deb")
        for what, kept in {
            "of another version": self.package("0.0.9"),
            "of another version, by the right name": self.package("0.0.9", release.deb_file("0.1.0-rc.1")),
            "changed since": self.package("0.1.0-rc.1", spoil=True),
            "one of two": two,
        }.items():
            with self.subTest(what), self.assertRaises(SystemExit):
                self.fetch("0.1.0", ["v0.1.0-rc.1"], runs={"v0.1.0-rc.1": kept})
            shutil.rmtree(self.into)


if __name__ == "__main__":
    unittest.main()
