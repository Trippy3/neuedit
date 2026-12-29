#!/usr/bin/env python3
"""python3 -I tools/test_ci_again.py"""

import subprocess
import sys
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ci_again  # noqa: E402
import release  # noqa: E402

GIVEN_UP = "The job was not acquired by Runner of type hosted even after multiple attempts"
CROWDED = "Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times."
OLD, NEW = "a" * 40, "b" * 40


class GitHub:
    """Answers as GitHub does. Each time it is run again, the next of `attempts` is what came of it."""

    def __init__(self, attempts, event="pull_request", head=OLD, first=1, **pull):
        self.attempts, self.first, self.number = attempts, first, 0
        self.run = {"event": event, "head_sha": OLD, "head_branch": "feat/a b", "head_repository": {"owner": {"login": "someone"}}}
        self.pulls = [{"head": {"sha": head}, "draft": False, **pull}]
        self.head = head

    def ask(self, path):
        jobs = self.attempts[self.number]
        match path.split("?")[0].split("/"):
            case ["actions", "runs", "7"]:
                bad = any(job[1] not in ("success", "skipped") for job in jobs)
                return {**self.run, "status": "completed", "conclusion": "failure" if bad else "success",
                        "run_attempt": self.first + self.number}
            case ["actions", "runs", "7", "jobs"]:
                return {"jobs": [{"id": number, "name": name, "conclusion": conclusion, "runner_name": runner,
                                  "labels": labels[0] if labels else ["macos-26"]}
                                 for number, (name, conclusion, runner, _, *labels) in enumerate(jobs)]}
            case ["check-runs", number, "annotations"]:
                return [{"message": message, "annotation_level": "notice" if message == CROWDED else "failure"}
                        for message in jobs[int(number)][3]]
            case ["pulls"]:
                assert "head=someone:feat%2Fa%20b" in path and "state=open" in path, path
                return self.pulls
            case ["git", "matching-refs", kind, "feat", "a%20b"]:
                other = {"ref": f"refs/{kind}/feat/a b2", "object": {"sha": OLD}}
                return [other, {"ref": f"refs/{kind}/feat/a b", "object": {"sha": self.head}}] if self.head else [other]
        raise AssertionError(path)

    def again(self, run):
        assert run == 7
        self.number += 1


GOOD = ("systems", "success", "GitHub Actions 1", [])
SKIPPED = ("trial", "skipped", None, [])
NO_MAC = ("macos (26)", "cancelled", "", [GIVEN_UP, CROWDED])


class Again(unittest.TestCase):
    def tried(self, github):
        with mock.patch.multiple(ci_again, ask=github.ask, again=github.again, wait=lambda run: None):
            ci_again.follow(7)
        return github.number

    def test_until_it_has_a_mac(self):
        self.assertEqual(self.tried(GitHub([[GOOD, SKIPPED, NO_MAC], [GOOD, NO_MAC], [GOOD, ("macos (26)", "success", "GitHub Actions 2", [])]])), 2)

    def test_nothing_else_is_run_again(self):
        for what, job in {
            "a failure": ("macos (26)", "failure", "GitHub Actions 2", ["Process completed with exit code 1."]),
            "one that took too long": ("macos (26)", "cancelled", "GitHub Actions 2", ["The job has exceeded the maximum execution time of 60m0s"]),
            "someone cancelled it": ("macos (26)", "cancelled", "", ["The run was canceled by @someone.", CROWDED]),
            "a newer push": ("dmg", "cancelled", "", ["Canceling since a higher priority waiting request for macos-1 exists"]),
            "given up, and cancelled by someone": ("macos (26)", "cancelled", "", [GIVEN_UP, "The run was canceled by @someone."]),
            "given up, and something new": ("macos (26)", "cancelled", "", ["In words nobody knows.", GIVEN_UP]),
            "no reason told": ("macos (26)", "cancelled", "", []),
            "Linux": ("deb", "cancelled", "", [GIVEN_UP], ["ubuntu-22.04"]),
            "a Mac that is not used here": ("macos (14)", "cancelled", "", [GIVEN_UP], ["macos-14"]),
            "one among other labels": ("macos (26)", "cancelled", "", [GIVEN_UP], ["self-hosted", "macos-26"]),
            "on nobody knows what": ("macos (26)", "cancelled", "", [GIVEN_UP], []),
            "a program that says so": ("macos (26)", "failure", "GitHub Actions 2", [GIVEN_UP]),
        }.items():
            with self.subTest(what):
                self.assertEqual(self.tried(GitHub([[GOOD, job]])), 0)
                self.assertEqual(self.tried(GitHub([[NO_MAC, job]])), 0)

    def test_on_every_mac_that_is_used(self):
        for runner in release.SYSTEMS.values():
            with self.subTest(runner):
                self.assertEqual(self.tried(GitHub([[("dmg", "cancelled", None, [GIVEN_UP], [runner])], [GOOD]])), 1)

    def test_it_ends(self):
        self.assertEqual(self.tried(GitHub([[NO_MAC]] * 20)), ci_again.TIMES)
        # Counted by GitHub, whoever ran it again and however often this is started.
        self.assertEqual(self.tried(GitHub([[NO_MAC]] * 20, first=ci_again.TIMES)), 1)
        self.assertEqual(self.tried(GitHub([[NO_MAC]] * 20, first=ci_again.TIMES + 1)), 0)

    def test_only_what_is_still_wanted(self):
        for event in ("pull_request", "push", "workflow_dispatch"):
            with self.subTest(event):
                self.assertEqual(self.tried(GitHub([[NO_MAC], [GOOD]], event=event)), 1)
                self.assertEqual(self.tried(GitHub([[NO_MAC], [GOOD]], event=event, head=NEW)), 0)
                self.assertEqual(self.tried(GitHub([[NO_MAC], [GOOD]], event=event, head=None)), 0)
        self.assertEqual(self.tried(GitHub([[NO_MAC], [GOOD]], draft=True)), 0)
        self.assertEqual(self.tried(GitHub([[NO_MAC], [GOOD]], event="schedule")), 0)
        closed = GitHub([[NO_MAC], [GOOD]])
        closed.pulls = []
        self.assertEqual(self.tried(closed), 0)

    def test_waiting_outlasts_a_few_errors(self):
        error = subprocess.CalledProcessError(1, "gh")
        for answers, fine in ([error] * (ci_again.PATIENCE - 1) + [{"status": "queued"}, error, {"status": "completed"}], True), ([error] * 50, False):
            with self.subTest(fine), mock.patch.object(ci_again.time, "sleep"), mock.patch.object(ci_again, "ask", side_effect=answers):
                if fine:
                    ci_again.wait(7)
                else:
                    self.assertRaises(subprocess.CalledProcessError, ci_again.wait, 7)

    def test_github_refuses(self):
        github = GitHub([[NO_MAC], [GOOD]])
        github.again = mock.Mock(side_effect=subprocess.CalledProcessError(1, "gh"))
        with self.assertRaises(subprocess.CalledProcessError):  # Seen as a run that failed, not left unsaid.
            self.tried(github)


if __name__ == "__main__":
    unittest.main()
