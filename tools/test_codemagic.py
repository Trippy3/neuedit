#!/usr/bin/env python3
"""python3 -I tools/test_codemagic.py"""

import re
import sys
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import codemagic_allow  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
THERE = {"CI": "true", "CM_BUILD_ID": "b", "CM_PROJECT_ID": "p", "CM_BUILD_DIR": str(ROOT)}
OFF = "System Integrity Protection status: disabled."


def without_comments(name):
    return re.sub(r"(?m)^\s*#.*\n", "", (ROOT / name).read_text(encoding="utf-8"))


class Allow(unittest.TestCase):
    def tried(self, arguments=(codemagic_allow.ASKED,), there=None, platform="darwin", protection=OFF):
        """What is run, and how it ends."""
        ran = []

        def run(*command, **_):
            ran.append(command)
            return 0, protection if command[0] == "csrutil" else ""

        with mock.patch.multiple(codemagic_allow, run=run, approve_pictures=lambda: ran.append(("pictures",))), \
                mock.patch.object(codemagic_allow.time, "sleep"), mock.patch.object(codemagic_allow.sys, "platform", platform), \
                mock.patch.dict(codemagic_allow.os.environ, THERE if there is None else there, clear=True), \
                mock.patch("builtins.print"):
            try:
                codemagic_allow.main(list(arguments))
            except SystemExit as end:
                return ran, str(end)
        return ran, None

    def test_on_codemagic(self):
        ran, end = self.tried()
        self.assertIsNone(end)
        self.assertIn(("pictures",), ran)
        self.assertEqual(sum("sqlite3" in command for command in ran), 4)

    def test_anywhere_else_nothing_is_changed(self):
        cases = {f"without {name}": {"there": {key: value for key, value in THERE.items() if key != name}} for name in THERE}
        cases |= {
            "nobody asked for it": {"arguments": ()},
            "something else was asked": {"arguments": (codemagic_allow.ASKED, "x")},
            "another folder": {"there": {**THERE, "CM_BUILD_DIR": "/"}},
            "Linux": {"platform": "linux"},
            "someone's Mac": {"protection": "System Integrity Protection status: enabled."},
            "it cannot be told": {"protection": ""},
        }
        for what, case in cases.items():
            with self.subTest(what):
                ran, end = self.tried(**case)
                self.assertTrue(end)
                self.assertLessEqual(set(ran), {("csrutil", "status")})


class Configuration(unittest.TestCase):
    def test_codemagic_runs_what_github_runs(self):
        """The checks are written down twice. Whoever changes one is told of the other."""
        def checks(text):
            return set(re.findall(r"tools/\w[\w-]*\.(?:py|swift)|cargo \w+ [^\n\"]*", text))
        github = without_comments(".github/workflows/macos.yml")
        job = github[github.index("\n  macos:\n"):github.index("\n  trial:\n")]
        self.assertEqual(checks(job), checks(without_comments("codemagic.yaml")) - {"tools/codemagic_allow.py"})

    def test_only_a_push_to_its_own_branches_starts_it(self):
        text = without_comments("codemagic.yaml")
        begin = text.index("    triggering:\n")
        self.assertEqual(text.count("triggering:"), 1)
        self.assertEqual(re.findall(r"- (.*)", text[begin:text.index("    environment:\n")]), ["push", 'pattern: "codemagic/*"'])

    def test_the_access_of_the_clone_is_gone_before_anything_else_runs(self):
        """Read only, never run here: it would remove the access of whoever runs this test."""
        first, second = without_comments("codemagic.yaml").split("      - name: ")[1:3]
        self.assertTrue(second.startswith("What is tried"))
        lines = [line.strip() for line in first.splitlines()]
        guard = lines.index('{ [ "${CI:-}" = true ] && [ -n "${CM_BUILD_ID:-}" ]; } || exit 1')
        for begin in ("git remote set-url origin https://github.com/", "printf", "git credential-cache exit",
                      "rm -f ~/.netrc ", "for scope in local global system"):
            self.assertGreater([line.startswith(begin) for line in lines].index(True), guard)
        self.assertEqual(lines[-1], "[ -z \"$(git config --name-only --get-regexp '^credential\\.')\" ]")


if __name__ == "__main__":
    unittest.main()
