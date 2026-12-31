#!/usr/bin/env python3
"""python3 -I tools/test_ci_elsewhere.py"""

import os
import re
import subprocess
import sys
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ci_again  # noqa: E402
import ci_elsewhere  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
HERE, OLD, NEW = "someone/neuedit", "a" * 40, "b" * 40
GOOD = {"id": 1, "name": "macos-systems", "conclusion": "success", "runner_name": "GitHub Actions 1", "labels": ["ubuntu-24.04"]}
SKIPPED = {"id": 2, "name": "trial", "conclusion": "skipped", "runner_name": None, "labels": ["macos-15"]}
NO_MAC = {"id": 3, "name": "macos (26)", "conclusion": "cancelled", "runner_name": "", "labels": ["macos-26"]}


class Elsewhere(unittest.TestCase):
    def asked(self, jobs=(GOOD, SKIPPED, NO_MAC), labels=(), said=ci_again.GIVEN_UP, pull=None, **run):
        """What is asked of GitHub that changes something there."""
        run = {"event": "pull_request", "name": "macOS", "head_sha": OLD, "head_branch": "feat/a",
               "head_repository": {"full_name": HERE, "owner": {"login": "someone"}}, **run}
        pull = {"number": 5, "head": {"sha": OLD}, "draft": False, "labels": [{"name": name} for name in labels], **(pull or {})}

        def ask(path):
            match path.split("?")[0].split("/"):
                case ["actions", "runs", "7"]:
                    return run
                case ["actions", "runs", "7", "attempts", "1", "jobs"]:
                    return {"jobs": list(jobs)}
                case ["check-runs", _, "annotations"]:
                    return [{"message": said, "annotation_level": "failure"}]
                case ["pulls"]:
                    return [pull]
            raise AssertionError(path)

        changes = []
        with mock.patch.multiple(ci_again, ask=ask, gh=lambda *words: changes.append(words[1:])), \
                mock.patch.dict(os.environ, GITHUB_REPOSITORY=HERE):
            ci_elsewhere.look_at(7)
        return changes

    PUT = ("POST", f"repos/{HERE}/issues/5/labels", "-f", "labels[]=codemagic")

    def test_no_mac(self):
        self.assertEqual(self.asked(), [self.PUT])

    def test_a_label_from_before_is_put_on_anew(self):
        self.assertEqual(self.asked(labels=["bug", "codemagic"]), [("DELETE", f"repos/{HERE}/issues/5/labels/codemagic"), self.PUT])

    def test_nothing_else(self):
        ran = {**NO_MAC, "runner_name": "GitHub Actions 2"}
        elsewhere = {"full_name": "other/neuedit", "owner": {"login": "other"}}
        for what, case in {
            "it failed": {"jobs": [GOOD, {**ran, "conclusion": "failure"}]},
            "it passed": {"jobs": [GOOD, {**ran, "conclusion": "success"}]},
            "someone cancelled it": {"said": "The run was canceled by @someone."},
            "something else failed": {"jobs": [{**GOOD, "conclusion": "failure"}, NO_MAC]},
            "no Mac was needed": {"jobs": [GOOD, SKIPPED]},
            "another version of macOS": {"jobs": [{**NO_MAC, "labels": ["macos-15"]}]},
            "every version, before a release": {"jobs": [NO_MAC, {**ran, "labels": ["macos-15"], "conclusion": "success"}]},
            "the disk image": {"name": "Release"},
            "by hand": {"event": "workflow_dispatch"},
            "another repository": {"head_repository": elsewhere},
            "Dependabot": {"head_branch": "dependabot/cargo/a-1.0.1"},
            "a newer commit": {"pull": {"head": {"sha": NEW}}},
            "a draft": {"pull": {"draft": True}},
        }.items():
            with self.subTest(what):
                self.assertEqual(self.asked(**case), [])

    def test_github_refuses(self):
        def refuse(*_):
            raise subprocess.CalledProcessError(1, "gh")
        with mock.patch.object(ci_again, "gh", refuse), mock.patch.dict(os.environ, GITHUB_REPOSITORY=HERE), \
                self.assertRaises(subprocess.CalledProcessError):
            ci_elsewhere.label(5, False)


class SameChecks(unittest.TestCase):
    def test_codemagic_runs_what_github_runs(self):
        """The checks are written down twice. Whoever changes one is told of the other."""
        def checks(text):
            text = re.sub(r"(?m)^\s*#.*", "", text)  # Comments may name other tools.
            return set(re.findall(r"tools/\w[\w-]*\.(?:py|swift)|cargo \w+ [^\n\"]*", text))
        github = (ROOT / ".github/workflows/macos.yml").read_text(encoding="utf-8")
        job = github[github.index("\n  macos:\n"):github.index("\n  trial:\n")]
        codemagic = (ROOT / "codemagic.yaml").read_text(encoding="utf-8")
        self.assertEqual(checks(job), checks(codemagic) - {"tools/codemagic_allow.py"})


if __name__ == "__main__":
    unittest.main()
