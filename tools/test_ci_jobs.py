#!/usr/bin/env python3
"""python3 -I tools/test_ci_jobs.py"""

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ci_jobs  # noqa: E402
import release  # noqa: E402

NOTHING, MAC, IMAGE, DEB = set(), {"mac"}, {"dmg"}, {"deb"}


class Files(unittest.TestCase):
    """What a pull request asks for by the files it changes, with the same version and dependencies."""

    def test_by_the_file(self):
        for name, needs in {
            "README.md": NOTHING,
            "docs/images/open.gif": NOTHING,
            "CHANGELOG.md": NOTHING,
            ".github/dependabot.yml": NOTHING,
            ".github/workflows/ci.yml": NOTHING,
            "deny.toml": NOTHING,
            "tools/smoke.py": NOTHING,
            "tools/try_apt.py": NOTHING,
            "vendor/gpui-fast-linux/src/linux/x11/client.rs": NOTHING,
            "tools/apt_index.py": DEB,
            "tools/release.py": DEB,
            "tools/package-deb.sh": DEB,
            "packaging/linux/io.github.Trippy3.neuedit.desktop": DEB,
            "tools/package-dmg.sh": IMAGE,
            "tools/try-dmg.sh": IMAGE,
            "packaging/licenses/taffy.txt": IMAGE | DEB,
            "tools/licenses.py": IMAGE | DEB,
            ".github/workflows/release.yml": IMAGE | DEB,
            "LICENSE": IMAGE | DEB,
            "THIRD_PARTY.md": IMAGE | DEB,
            "brand/icon.svg": IMAGE | DEB | MAC,  # Also shown in the app.
            "packaging/macos/Info.plist": IMAGE | MAC,
            "tools/package-app.py": IMAGE | MAC,
            "crates/neuedit/src/main.rs": MAC,
            "crates/neuedit/tests/sample.md": MAC,
            "tools/app_check.py": MAC,
            "rust-toolchain.toml": MAC,
            ".github/workflows/macos.yml": MAC,
        }.items():
            with self.subTest(name):
                self.assertEqual(ci_jobs.needs([name]), needs)

    def test_a_file_nobody_thought_of_is_common_code(self):
        for name in ("build.rs", "tools/new.py", ".cargo/config.toml", "vendor/another/src/lib.rs", ".github/workflows/new.yml"):
            with self.subTest(name):
                self.assertEqual(ci_jobs.needs([name]), MAC)
        self.assertEqual(ci_jobs.needs(["packaging/new.txt"]), MAC | IMAGE | DEB)

    def test_one_file_is_enough(self):
        self.assertEqual(ci_jobs.needs(["README.md", "tools/package-deb.sh", "crates/neuedit/src/main.rs"]), MAC | DEB)


class Manifests(unittest.TestCase):
    TEXT = ('[workspace.package]\nversion = "1.0.0"\n\n[workspace.dependencies]\nserde = "1"\n\n'
            '[target.\'cfg(target_os = "linux")\'.dependencies]\nx = "1"\n\n[dependencies.y]\nversion = "1"\n\n'
            '[profile.release]\nstrip = "debuginfo"\n')

    def test_dependencies_are_left_out(self):
        for old, new in (('serde = "1"', 'serde = "2"\nnew = "1"'), ('x = "1"', 'x = "2"'),
                         ('[dependencies.y]\nversion = "1"', '[dependencies.y]\nversion = "2"')):
            with self.subTest(new):
                changed = self.TEXT.replace(old, new)
                self.assertNotEqual(changed, self.TEXT)
                self.assertEqual(ci_jobs.beside_dependencies(changed), ci_jobs.beside_dependencies(self.TEXT))

    def test_nothing_else_is(self):
        for old, new in (("debuginfo", "none"), ("1.0.0", "1.0.1"), ("[profile.release]", "[patch.crates-io]\nz = {}\n[profile.release]")):
            with self.subTest(new):
                self.assertNotEqual(ci_jobs.beside_dependencies(self.TEXT.replace(old, new, 1)),
                                    ci_jobs.beside_dependencies(self.TEXT))


class Repository(unittest.TestCase):
    """Commits in a repository of its own, looked at as GitHub does: HEAD against the base."""

    MANIFEST = '[workspace.package]\nversion = "0.3.0"\n\n[workspace.dependencies]\nserde = "1"\n\n[profile.release]\nstrip = true\n'

    def setUp(self):
        folder = tempfile.TemporaryDirectory(prefix="neuedit-ci-")
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.git("init", "-q")
        self.commit({"Cargo.toml": self.MANIFEST, "Cargo.lock": "one\n", "crates/a/src/main.rs": "a\n", "README.md": "a\n"})
        for module in (ci_jobs, release):
            patch = mock.patch.object(module, "ROOT", self.root)
            patch.start()
            self.addCleanup(patch.stop)
        # What cargo would tell: here, what is in the lock file.
        patch = mock.patch.object(ci_jobs, "mac_dependencies", lambda folder: (folder / "Cargo.lock").read_text().split("linux")[0])
        patch.start()
        self.addCleanup(patch.stop)

    def git(self, *arguments):
        subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", *arguments],
                       cwd=self.root, check=True, capture_output=True)

    def commit(self, files):
        for name, text in files.items():
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "one")

    def told(self, base="HEAD~1"):
        jobs = ci_jobs.jobs(base)
        return [system["macos"] for system in jobs["systems"]], jobs["deb"], jobs["dmg"], [s["macos"] for s in jobs["dmg_systems"]]

    EVERYTHING = (list(release.SYSTEMS), True, True, list(release.SYSTEMS))

    def test_words(self):
        self.commit({"README.md": "b\n"})
        self.assertEqual(self.told(), ([], False, False, []))

    def test_code(self):
        self.commit({"crates/a/src/main.rs": "b\n"})
        self.assertEqual(self.told(), ([release.EVERYDAY], False, False, []))

    def test_a_file_that_moved_counts_at_both_places(self):
        self.git("mv", "crates/a/src/main.rs", "docs.md")
        self.commit({})
        self.assertEqual(self.told()[0], [release.EVERYDAY])

    def test_dependencies_for_linux_alone(self):
        self.commit({"Cargo.lock": "one\nlinux\n", "Cargo.toml": self.MANIFEST.replace('serde = "1"', 'serde = "1.1"')})
        self.assertEqual(self.told(), ([], False, False, []))

    def test_dependencies_for_a_mac(self):
        self.commit({"Cargo.lock": "two\n"})
        self.assertEqual(self.told(), ([release.EVERYDAY], False, False, []))

    def test_how_it_is_built(self):
        self.commit({"Cargo.toml": self.MANIFEST.replace("strip = true", "strip = false")})
        self.assertEqual(self.told(), ([release.EVERYDAY], True, True, []))

    def test_dependencies_that_cannot_be_told(self):
        self.commit({"Cargo.lock": "one\nlinux\n"})
        for failure in (OSError("no cargo"), subprocess.CalledProcessError(101, "cargo"), ValueError("no JSON"), KeyError("resolve")):
            with self.subTest(repr(failure)), mock.patch.object(ci_jobs, "mac_dependencies", side_effect=failure):
                self.assertEqual(self.told()[0], [release.EVERYDAY])

    def test_a_new_version(self):
        self.commit({"Cargo.toml": self.MANIFEST.replace("0.3.0", "0.4.0"), "Cargo.lock": "one\n"})
        self.assertEqual(self.told(), self.EVERYTHING)

    def test_without_a_base(self):
        self.assertEqual(self.told(None), self.EVERYTHING)

    def test_what_cannot_be_told_is_no_reason_to_try_less(self):
        self.assertEqual(self.told("nowhere"), self.EVERYTHING)
        self.git("commit", "-q", "--allow-empty", "-m", "nothing")
        self.assertEqual(self.told(), self.EVERYTHING)
        self.commit({"Cargo.toml": "[workspace]\n"})
        with self.assertRaises(SystemExit):  # The run fails: it is not taken for one that had nothing to try.
            self.told()
        self.commit({"Cargo.toml": self.MANIFEST})
        self.assertEqual(self.told(), self.EVERYTHING)

    def test_as_github_reads_it(self):
        self.commit({"README.md": "b\n"})
        lines = dict(line.split("=", 1) for line in ci_jobs.lines(ci_jobs.jobs("HEAD~1")))
        self.assertEqual(lines, {"systems": "[]", "deb": "false", "dmg": "false", "dmg_systems": "[]"})
        self.assertEqual(len(json.loads(dict(line.split("=", 1) for line in ci_jobs.lines(ci_jobs.jobs(None)))["systems"])), 3)


if __name__ == "__main__":
    unittest.main()
