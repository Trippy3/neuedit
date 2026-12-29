"""Which commits of `main` were tried on every version of macOS not long ago, for tools/ci_jobs.py.

That is a run of the macOS workflow by hand, with "On every version of macOS" (RELEASING.md).
"""

import json
import os
import subprocess
from datetime import datetime, timedelta, timezone

import release

# GitHub changes its Macs without saying so.
DAYS = 14


def ask(path, **fields):
    """What GitHub answers. Needs `gh`, and in a workflow the right to read `actions`."""
    options = [part for name, value in fields.items() for part in ("-f", f"{name}={value}")]
    return json.loads(subprocess.run(["gh", "api", "--method", "GET", f"repos/{os.environ['GITHUB_REPOSITORY']}/{path}", *options],
                                     check=True, stdout=subprocess.PIPE, text=True).stdout)


def all_passed(jobs, now):
    """Whether these jobs of a run tried every version of macOS, on the Macs used today."""
    oldest = now - timedelta(days=DAYS)
    good = {(job["name"], label) for job in jobs if job["conclusion"] == "success"
            and datetime.fromisoformat(job["completed_at"].replace("Z", "+00:00")) >= oldest for label in job["labels"]}
    return all((f"macos ({name})", runner) in good for name, runner in release.SYSTEMS.items())


def passed(now=None):
    """The runs that did, and their commits: the newest first."""
    now = now or datetime.now(timezone.utc)
    runs = ask("actions/workflows/macos.yml/runs", event="workflow_dispatch", branch="main", status="success", per_page=20)
    for run in runs["workflow_runs"]:
        if all_passed(ask(f"actions/runs/{run['id']}/jobs", per_page=100)["jobs"], now):
            yield run["id"], run["head_sha"]
