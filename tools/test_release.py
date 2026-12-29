#!/usr/bin/env python3
"""Tests of release.py: python3 -I tools/test_release.py"""

import hashlib
import importlib.util
import os
import re
import shutil
import subprocess
import tempfile
import textwrap
import unittest
from pathlib import Path
from unittest import mock

spec = importlib.util.spec_from_file_location("release", Path(__file__).with_name("release.py"))
release = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release)
from try_apt import make_deb, make_key  # noqa: E402  (`release` has found the folder)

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

    def test_a_release_folds_its_changes(self):
        # What people read first is written by hand above them, and says the same in short.
        folded = "<details>\n<summary>All changes</summary>\n\n- First.\n\n### Fixed\n\n- One.\n\n</details>\n\n## Install"
        self.assertTrue(release.notes(CHANGELOG, "0.1.0").startswith(folded))
        self.assertNotIn("<details>", release.notes(CHANGELOG, "0.2.0-rc.1"))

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

    def image(self, version, releases, spoil=False):
        """What is fetched for a Mac, if each of `releases` has its disk image."""

        def output(*command):
            match command:
                case ["gh", "api", "--paginate", "repos/o/r/releases", *_]:
                    return "\n".join(releases)
                case ["gh", "release", "download", tag, "--pattern", name, "--pattern", "SHA256SUMS", "--dir", folder]:
                    self.assertEqual(name, release.dmg_file(tag[1:]))
                    Path(folder).mkdir()
                    Path(folder, name).write_text(tag)
                    Path(folder, "SHA256SUMS").write_text(f"{hashlib.sha256(tag.encode() + b'x' * spoil).hexdigest()}  {name}\n")
                case _:
                    self.fail(command)

        with mock.patch.object(release, "output", output), mock.patch.dict(os.environ, GITHUB_REPOSITORY="o/r"):
            return release.fetch_older_image(version, self.into)

    def test_a_mac_updates_what_people_have(self):
        for version, releases, older in (("0.4.0", ["v0.4.0", "v0.4.0-rc.1", "v0.3.2", "v0.3.10", "nightly"], "v0.3.10"),
                                         ("0.4.0-rc.2", ["v0.4.0-rc.1", "v0.3.2"], "v0.3.2"), ("0.1.0", ["v0.1.0"], None)):
            with self.subTest(version):
                self.assertEqual(self.image(version, releases), older)
                shutil.rmtree(self.into, ignore_errors=True)

    def test_a_disk_image_that_is_not_the_right_one_stops_it(self):
        with self.assertRaises(SystemExit):
            self.image("0.4.0", ["v0.3.2"], spoil=True)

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


class GitHub(unittest.TestCase):
    """GitHub is played by `github`, which forgets the tag of a draft when a change does not name it."""

    def setUp(self):
        self.changes = []
        self.tags = ["v0.1.0"]
        self.forgets = False
        self.releases = [
            {"id": 1, "name": "Neu Edit 0.0.9", "tag_name": "v0.0.9", "draft": False, "prerelease": False, "body": "",
             "assets": []},
            {"id": 2, "name": "Neu Edit 0.1.0", "tag_name": "v0.1.0", "draft": True, "prerelease": False,
             "body": "- One.\r\n\r\n## Install\r\n", "assets": [{"name": "SHA256SUMS", "digest": "sha256:1"}]},
        ]
        patched = mock.patch.object(release, "github", self.github)
        patched.start()
        self.addCleanup(patched.stop)

    @property
    def draft(self):
        return self.releases[1]

    def github(self, path, change=None):
        if path.startswith("releases?"):
            return self.releases
        if path.startswith("git/ref/tags/"):
            if path.removeprefix("git/ref/tags/") not in self.tags:
                raise subprocess.CalledProcessError(1, "gh")
            return {}
        number = next(at for at, one in enumerate(self.releases) if path == f"releases/{one['id']}")
        if change is not None:
            self.changes.append(change)
            forgotten = {"tag_name": "untagged-1"} if self.forgets or "tag_name" not in change else {}
            self.releases[number] = {**self.releases[number], **change, **forgotten}
        return self.releases[number]

class Drafts(GitHub):
    def setUp(self):
        super().setUp()
        patched = mock.patch.object(release, "check_index")  # Has tests of its own, below.
        self.check_index = patched.start()
        self.addCleanup(patched.stop)

    def test_text_goes_on_top_and_the_tag_stays(self):
        release.introduce("v0.1.0", "New.\n")
        self.assertEqual(self.draft["body"], "New.\n\n---\n\n- One.\n\n## Install")
        release.introduce("v0.1.0", "Newer.\n")
        self.assertEqual(self.draft["body"], "Newer.\n\n---\n\n- One.\n\n## Install")
        self.assertEqual((self.draft["tag_name"], self.draft["draft"]), ("v0.1.0", True))

    def test_text_that_could_not_be_replaced(self):
        for bad in ["", " \n", "One.\n\n---\n\nTwo.", "One.\n\n---"]:
            with self.subTest(bad), self.assertRaises(SystemExit):
                release.introduce("v0.1.0", bad)
        self.assertEqual(self.changes, [])

    def test_a_lost_tag_is_told_after_a_change(self):
        self.forgets = True
        with self.assertRaisesRegex(SystemExit, "tag_name is 'untagged-1'"):
            release.introduce("v0.1.0", "New.")

    def test_a_lost_tag_is_not_published_but_can_be_put_right(self):
        self.github("releases/2", {"body": "edited elsewhere"})
        with self.assertRaisesRegex(SystemExit, "untagged-1"):
            release.publish("v0.1.0")
        self.assertTrue(self.draft["draft"])
        release.introduce("v0.1.0", "New.")
        release.publish("v0.1.0")
        self.assertEqual((self.draft["tag_name"], self.draft["draft"]), ("v0.1.0", False))

    def test_what_is_not_published(self):
        for what, change in {
            "a candidate's draft": {"prerelease": True},
            "another title": {"name": "Neu Edit 0.2.0"},
            "published already": {"draft": False},
        }.items():
            kept = self.draft
            self.releases[1] = {**kept, **change}
            with self.subTest(what), self.assertRaises(SystemExit):
                release.publish("v0.1.0")
            self.releases[1] = kept
        self.releases.append({**self.draft, "id": 3})
        with self.subTest("two drafts"), self.assertRaises(SystemExit):
            release.publish("v0.1.0")
        self.releases.pop()
        self.tags = []
        with self.subTest("no such tag"), self.assertRaises(subprocess.CalledProcessError):
            release.publish("v0.1.0")
        self.assertEqual(self.changes, [])


class IndexForApt(GitHub):
    """With real packages and signatures. The files of the draft are those in the folder `held`."""

    def setUp(self):
        super().setUp()
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.key, self.other = (make_key(self.folder / f"home-{name}", name) for name in ("one", "two"))
        self.held = self.folder / "held"
        self.held.mkdir()
        self.hold("0.1.0")
        for name, stand_in in {"download": self.download, "upload": self.upload, "attested": self.attested,
                               "key_of": lambda tag: self.key.read_bytes()}.items():
            self.patch(release, name, stand_in)
        self.patch(release.apt_index, "KEY", self.key)
        self.patch(release.os.environ, "GNUPGHOME", str(self.folder / "home-one"), "dict")
        self.unattested = False

    def patch(self, where, name, value, kind="object"):
        patched = mock.patch.dict(where, {name: value}) if kind == "dict" else mock.patch.object(where, name, value)
        patched.start()
        self.addCleanup(patched.stop)

    def hold(self, version):
        """A package of `version`, by the name of 0.1.0's, and its SHA256SUMS."""
        deb = self.held / "neuedit_0.1.0-1_amd64.deb"
        shutil.move(make_deb(self.folder, version), deb)
        (self.held / "SHA256SUMS").write_text(f"{hashlib.sha256(deb.read_bytes()).hexdigest()}  {deb.name}\n")
        self.list_held()

    def list_held(self):
        files = [{"name": path.name, "digest": f"sha256:{hashlib.sha256(path.read_bytes()).hexdigest()}"}
                 for path in sorted(self.held.iterdir())]
        self.releases[1] = {**self.draft, "assets": files}

    def download(self, tag, folder, names):
        for name in names:
            shutil.copy(self.held / name, folder)

    def upload(self, tag, paths):
        for path in paths:
            shutil.copy(path, self.held)
        self.list_held()

    def attested(self, deb, tag):
        if self.unattested:
            raise subprocess.CalledProcessError(1, "gh")

    def refused(self, why=""):
        with self.assertRaisesRegex((SystemExit, subprocess.CalledProcessError), why):
            release.publish("v0.1.0")
        self.assertTrue(self.draft["draft"])
        self.assertNotIn(False, [change.get("draft") for change in self.changes])

    def test_it_is_added_may_be_made_again_and_is_published(self):
        for _ in range(2):
            release.sign_apt("v0.1.0")
            self.assertEqual([file["name"] for file in self.draft["assets"]],
                             ["InRelease", "Packages", "SHA256SUMS", "neuedit_0.1.0-1_amd64.deb"])
        self.assertTrue(self.draft["draft"])
        release.publish("v0.1.0")
        self.assertFalse(self.draft["draft"])

    def test_it_is_only_for_a_draft_in_order(self):
        with self.assertRaisesRegex(SystemExit, "candidate"):
            release.sign_apt("v0.1.0-rc.1")
        self.releases[1] = {**self.draft, "tag_name": "untagged-1"}
        with self.assertRaisesRegex(SystemExit, "untagged-1"):
            release.sign_apt("v0.1.0")

    def test_nothing_is_published_without_it(self):
        self.refused("sign-apt")
        release.sign_apt("v0.1.0")
        for name in release.apt_index.FILES:
            kept = (self.held / name).read_bytes()
            (self.held / name).unlink()
            self.list_held()
            with self.subTest(name):
                self.refused("sign-apt")
            (self.held / name).write_bytes(kept)

    def test_nothing_is_published_without_the_key_of_the_tag(self):
        release.sign_apt("v0.1.0")
        with mock.patch.object(release.apt_index, "KEY", self.folder / "none.gpg"):
            self.refused("no key")
        with mock.patch.object(release, "key_of", lambda tag: self.other.read_bytes()):
            self.refused("another key")

    def test_nothing_is_published_that_apt_would_refuse(self):
        release.sign_apt("v0.1.0")
        good = {path.name: path.read_bytes() for path in self.held.iterdir()}
        more = good["Packages"] + b"\nPackage: sudo\n"
        with mock.patch.dict(release.os.environ, GNUPGHOME=str(self.folder / "home-two")):
            foreign = release.apt_index.sign(release.apt_index.release_file(good["Packages"]), self.other)
        with mock.patch.object(release.apt_index, "ORIGIN", "Ubuntu"):  # The rule in the README goes by this name.
            renamed = release.apt_index.sign(release.apt_index.release_file(good["Packages"]), self.key)
        for what, files in {
            "another name, signed": {"InRelease": renamed},
            "a changed index": {"Packages": more},
            "a changed signature": {"InRelease": good["InRelease"].replace(b"Neu Edit", b"Old Edit")},
            "another key": {"InRelease": foreign},
            "more than Neu Edit, signed": {"Packages": more, "InRelease": release.apt_index.sign(
                release.apt_index.release_file(more), self.key)},
        }.items():
            for name, data in {**good, **files}.items():
                (self.held / name).write_bytes(data)
            self.list_held()
            with self.subTest(what):
                self.refused()

    def test_nothing_is_published_for_a_package_that_changed_since(self):
        release.sign_apt("v0.1.0")
        deb = self.held / "neuedit_0.1.0-1_amd64.deb"
        data = deb.read_bytes() + b"x"
        with self.subTest("without its checksum"):
            deb.write_bytes(data)
            self.list_held()
            self.refused("SHA256SUMS")
        with self.subTest("with its checksum"):
            (self.held / "SHA256SUMS").write_text(f"{hashlib.sha256(data).hexdigest()}  {deb.name}\n")
            self.list_held()
            self.refused("does not describe")
        with self.subTest("another version"):
            self.hold("0.1.1")
            self.refused()

    def test_nothing_is_published_that_was_made_elsewhere_or_is_not_what_was_checked(self):
        release.sign_apt("v0.1.0")
        self.unattested = True
        self.refused()
        self.unattested = False
        listed = self.draft["assets"]
        self.releases[1] = {**self.draft, "assets": [{**file, "digest": "sha256:0"} for file in listed]}
        self.refused("not the ones")


class TryingTheDiskImage(unittest.TestCase):
    """The steps of the job `try-dmg`, which go on after a failure, but not with a file that is not the one made."""

    def setUp(self):
        workflow = (release.ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        job = re.search(r"^  try-dmg:\n(.*?)^  [\w-]+:$", workflow, flags=re.MULTILINE | re.DOTALL)[1]
        self.steps = re.split(r"^      (?=- )", job, flags=re.MULTILINE)[1:]

    def step(self, words):
        found, = [step for step in self.steps if words in step]
        return found

    def condition(self, step):
        found = re.search(r"^        if: (.*)$", step, flags=re.MULTILINE)
        return found[1] if found else "${{ success() }}"

    def test_the_checksum_is_a_step_of_its_own(self):
        verified = self.step("shasum -a 256 --check --strict SHA256SUMS")
        self.assertIn("\n        id: verified\n", verified)
        self.assertNotIn("tools/", verified)
        self.assertEqual(self.condition(verified), "${{ success() }}")

    def test_nothing_uses_a_disk_image_that_is_not_verified(self):
        verified = self.steps.index(self.step("id: verified"))
        for number, step in enumerate(self.steps):
            if "tools/" in step:
                condition = self.condition(step)
                with self.subTest(condition):
                    self.assertGreater(number, verified)
                    self.assertTrue("success()" in condition or "steps.verified.outcome == 'success'" in condition
                                    or "steps.installed.outcome == 'success'" in condition)
        self.assertIn("steps.verified.outcome == 'success'", self.condition(self.step("id: installed")))

    def test_no_update_without_the_version_before(self):
        self.assertIn("steps.older.outcome != 'failure'", self.condition(self.step("id: installed")))
        self.assertIn("name: older-image", self.step("id: older\n"))

    def installed(self, wanted, files):
        """What the step that installs calls the script with, given the files there are."""
        run = textwrap.dedent(re.search(r"^        run: \|\n(.*)", self.step("id: installed"), flags=re.MULTILINE | re.DOTALL)[1])
        with tempfile.TemporaryDirectory() as folder:
            for name in ["dmg/new.dmg", *files]:
                path = Path(folder, name)
                path.parent.mkdir(exist_ok=True)
                path.touch()
            script = Path(folder, "tools/try-dmg-update.sh")
            script.parent.mkdir()
            script.write_text('#!/bin/bash\necho "$@"\n', encoding="utf-8")
            script.chmod(0o755)
            return subprocess.run(["bash", "-e", "-c", run], cwd=folder, env={**os.environ, "OLDER": wanted},
                                  capture_output=True, text=True)

    def test_the_version_before_is_there_if_it_is_wanted(self):
        self.assertEqual(self.installed("true", ["older-image/old.dmg"]).stdout, "dmg/new.dmg older-image/old.dmg\n")
        self.assertEqual(self.installed("false", []).stdout, "dmg/new.dmg\n")
        missing = self.installed("true", [])
        self.assertEqual((missing.returncode, missing.stdout), (1, "::error::the version before is not here\n"))


if __name__ == "__main__":
    unittest.main()
