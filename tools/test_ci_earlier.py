#!/usr/bin/env python3
"""python3 -I tools/test_ci_earlier.py"""

import sys
import unittest
from datetime import datetime, timedelta, timezone
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ci_earlier  # noqa: E402
import release  # noqa: E402

NOW = datetime(2027, 1, 15, 12, tzinfo=timezone.utc)


def jobs(days=1, **changed):
    """What GitHub tells of a run on every macOS, `days` ago."""
    ended = (NOW - timedelta(days=days)).strftime("%Y-%m-%dT%H:%M:%SZ")
    told = [{"name": f"macos ({name})", "labels": [runner], "conclusion": "success", "completed_at": ended}
            for name, runner in release.SYSTEMS.items()]
    return [{"name": "macos-systems", "labels": ["ubuntu-24.04"], "conclusion": "success", "completed_at": ended},
            {**told[0], **changed}, *told[1:]]


class Passed(unittest.TestCase):
    def test_all_of_them(self):
        self.assertTrue(ci_earlier.all_passed(jobs(), NOW))

    def test_one_that_did_not(self):
        for changed in ({"conclusion": "cancelled"}, {"conclusion": "skipped"}, {"conclusion": None}, {"labels": ["macos-14"]}, {"name": "macos (14)"}):
            with self.subTest(changed):
                self.assertFalse(ci_earlier.all_passed(jobs(**changed), NOW))

    def test_the_everyday_one_alone(self):
        self.assertFalse(ci_earlier.all_passed([job for job in jobs() if job["name"] == f"macos ({release.EVERYDAY})"], NOW))
        self.assertFalse(ci_earlier.all_passed([], NOW))

    def test_too_long_ago(self):
        self.assertTrue(ci_earlier.all_passed(jobs(days=ci_earlier.DAYS - 0.1), NOW))
        self.assertFalse(ci_earlier.all_passed(jobs(days=ci_earlier.DAYS + 0.1), NOW))
        # One of them tried again since does not make the others newer.
        self.assertFalse(ci_earlier.all_passed(jobs(days=20, completed_at="2027-01-15T11:00:00Z"), NOW))

    def test_the_commits(self):
        answers = {"runs": {"workflow_runs": [{"id": 3, "head_sha": "c"}, {"id": 2, "head_sha": "b"}, {"id": 1, "head_sha": "a"}]},
                   3: {"jobs": jobs(conclusion="failure")}, 2: {"jobs": jobs()}, 1: {"jobs": jobs(days=30)}}
        asked = []

        def ask(path, **fields):
            asked.append((path, fields))
            return answers["runs"] if path.endswith("/runs") else answers[int(path.split("/")[-2])]

        with mock.patch.object(ci_earlier, "ask", ask):
            self.assertEqual(list(ci_earlier.passed(NOW)), [(2, "b")])
        # Only those with the right to write here can start one, and `main` has only what was merged.
        self.assertEqual(asked[0][0], "actions/workflows/macos.yml/runs")
        self.assertEqual({name: asked[0][1][name] for name in ("event", "branch", "status")},
                         {"event": "workflow_dispatch", "branch": "main", "status": "success"})


if __name__ == "__main__":
    unittest.main()
