#!/usr/bin/env python3
"""python3 -I tools/test_ci_jobs.py"""

import contextlib
import io
import json
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ci_earlier  # noqa: E402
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
            ".github/workflows/macs-again.yml": NOTHING,
            "codemagic.yaml": NOTHING,
            "tools/codemagic_allow.py": NOTHING,
            "tools/ci_elsewhere.py": NOTHING,
            "deny.toml": NOTHING,
            "tools/smoke.py": NOTHING,
            "tools/ci_jobs.py": NOTHING,
            "tools/try_apt.py": NOTHING,
            "vendor/gpui-fast-linux/src/linux/x11/client.rs": NOTHING,
            "tools/apt_index.py": DEB,
            "tools/release.py": DEB,
            "tools/package-deb.sh": DEB,
            "packaging/linux/io.github.Trippy3.neuedit.desktop": DEB,
            "tools/package-dmg.sh": IMAGE,
            "tools/try-dmg.sh": IMAGE,
            "tools/try-dmg-update.sh": IMAGE,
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

        self.earlier([])

    def earlier(self, runs):
        """What GitHub tells of runs on every macOS."""
        patch = mock.patch.object(ci_earlier, "passed", side_effect=runs if isinstance(runs, Exception) else lambda: iter(runs))
        patch.start()
        self.addCleanup(patch.stop)

    def git(self, *arguments):
        return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", *arguments],
                              cwd=self.root, check=True, capture_output=True, text=True).stdout.strip()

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

    LOCK = '[[package]]\nname = "neuedit"\nversion = "0.3.0"\n\n[[package]]\nname = "serde"\nversion = "0.3.0"\n'

    def release_after(self, files, lock=lambda text: text.replace('"neuedit"\nversion = "0.3.0"', '"neuedit"\nversion = "0.4.0"')):
        """A commit that was tried on every macOS, one with `files`, and the one that sets the version."""
        self.commit({"Cargo.lock": self.LOCK})
        tried = self.git("rev-parse", "HEAD")
        self.commit({"docs/a.md": "a\n", **files})
        self.commit({"Cargo.toml": self.MANIFEST.replace("0.3.0", "0.4.0"), "Cargo.lock": lock(self.LOCK), "CHANGELOG.md": "a\n"})
        return tried

    LIGHT = ([], True, True, [])

    def test_a_new_version_of_what_was_tried(self):
        tried = self.release_after({"tools/smoke.py": "a\n", "packaging/linux/a.desktop": "a\n"})
        self.earlier([(2, "0" * 40), (1, tried)])  # The newer one is not in this repository.
        self.assertEqual(self.told(), self.LIGHT)
        # A tag, and a run by hand.
        self.assertEqual(self.told(None), self.EVERYTHING)

    def test_a_history_that_is_cut_off(self):
        tried = self.release_after({"packaging/linux/a.desktop": "a\n"})
        self.earlier([(1, tried)])
        for depth, told in ((2, self.EVERYTHING), (3, self.LIGHT)):
            with self.subTest(depth), tempfile.TemporaryDirectory(prefix="neuedit-ci-") as folder:
                self.git("clone", "-q", "--depth", str(depth), self.root.as_uri(), folder)
                said = io.StringIO()
                with mock.patch.object(ci_jobs, "ROOT", Path(folder)), contextlib.redirect_stderr(said):
                    self.assertEqual(self.told(), told)
                self.assertEqual("history" in said.getvalue(), depth == 2)

    def test_a_new_version_of_something_else(self):
        for files in ({"crates/a/src/main.rs": "b\n"}, {"packaging/macos/Info.plist": "b\n"}, {"tools/app_check.py": "b\n"},
                      {"tools/try-dmg.sh": "b\n"}, {".github/workflows/macos.yml": "b\n"}, {"rust-toolchain.toml": "b\n"},
                      {"crates/a/Cargo.toml": "[dependencies]\n"}):
            with self.subTest(list(files)):
                self.earlier([(1, self.release_after(files))])
                self.assertEqual(self.told(), self.EVERYTHING)
                self.git("reset", "-q", "--hard", "HEAD~3")

    def test_a_new_version_with_other_dependencies(self):
        self.earlier([(1, self.release_after({}, lock=lambda text: text.replace("0.3.0", "0.4.0")))])
        self.assertEqual(self.told(), self.EVERYTHING)

    def test_a_commit_that_is_not_part_of_it(self):
        self.release_after({})
        self.git("checkout", "-q", "--detach", "HEAD~2")
        self.commit({"docs/b.md": "b\n"})
        aside = self.git("rev-parse", "HEAD")
        self.git("checkout", "-q", "-")
        self.earlier([(1, aside)])
        self.assertEqual(self.told(), self.EVERYTHING)

    def test_github_does_not_answer(self):
        self.release_after({})
        for failure in (OSError("no gh"), subprocess.CalledProcessError(1, "gh"), KeyError("GITHUB_REPOSITORY"), ValueError("no JSON"), TypeError("null")):
            with self.subTest(repr(failure)):
                self.earlier(failure)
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


class Workflows(unittest.TestCase):
    def test_who_asks_has_the_whole_history(self):
        """What was tried before may be any number of commits ago."""
        asking = []
        for workflow in sorted((release.ROOT / ".github/workflows").glob("*.yml")):
            for job in re.split(r"^(?=  [\w-]+:$)", workflow.read_text(encoding="utf-8"), flags=re.MULTILINE):
                if re.search(r"python3 -I tools/ci_jobs\.py", job):
                    asking.append(workflow.name)
                    with self.subTest(workflow.name):
                        self.assertRegex(job, r"\n +fetch-depth: 0\b")
        self.assertEqual(asking, ["macos.yml", "release.yml"])


if __name__ == "__main__":
    unittest.main()
