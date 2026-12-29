#!/usr/bin/env python3
"""Run what never got a Mac again, on GitHub:

    python3 -I tools/ci_again.py RUN

GitHub gives a job up that has waited 15 minutes for a Mac. This runs those jobs of the workflow
run RUN again, and waits for what comes of it, TIMES in all. Nothing else is run again: not a run
in which something failed or was cancelled by someone, and none of a commit that is no longer the
newest. Needs `gh` with the right to write `actions`. Runs nothing of a pull request.
"""

import json
import os
import subprocess
import sys
import time
from pathlib import Path
from urllib.parse import quote

sys.path.insert(0, str(Path(__file__).resolve().parent))
import release  # noqa: E402

TIMES = 5
# In the words of GitHub. If they change, nothing is run again.
GIVEN_UP = "The job was not acquired by Runner of type hosted"
PAUSE = 60
PATIENCE = 10  # Answers in a row that may fail while it waits.


def gh(*arguments):
    return subprocess.run(["gh", "api", *arguments], check=True, stdout=subprocess.PIPE, text=True).stdout


def repository():
    return f"repos/{os.environ['GITHUB_REPOSITORY']}"


def ask(path):
    return json.loads(gh(f"{repository()}/{path}"))


def again(run):
    gh("--method", "POST", f"{repository()}/actions/runs/{run}/rerun-failed-jobs")


def wait(run):
    failed = 0
    while True:
        time.sleep(PAUSE)  # At first, until it has begun.
        try:
            if ask(f"actions/runs/{run}")["status"] == "completed":
                return
            failed = 0
        except (subprocess.CalledProcessError, ValueError):
            failed += 1
            if failed == PATIENCE:
                raise


def stands_at(kind, name):
    """The commit of a branch (`heads`) or a tag (`tags`), or None if there is none of that name."""
    found = ask(f"git/matching-refs/{kind}/{quote(name)}")  # Those that begin so.
    return next((ref["object"]["sha"] for ref in found if ref["ref"] == f"refs/{kind}/{name}"), None)


def never_got_a_mac(job):
    """Whether it was for one of the Macs in tools/release.py, and ended for that reason alone."""
    if job["conclusion"] != "cancelled" or job["runner_name"]:
        return False
    if len(job["labels"]) != 1 or job["labels"][0] not in release.SYSTEMS.values():
        return False
    reasons = [note["message"] for note in ask(f"check-runs/{job['id']}/annotations") if note["annotation_level"] != "notice"]
    return bool(reasons) and all(GIVEN_UP in reason for reason in reasons)


def is_newest(run):
    """Whether the commit is still what the pull request, the branch or the tag stands at."""
    commit, name = run["head_sha"], run["head_branch"]
    match run["event"]:
        case "pull_request":
            owner = run["head_repository"]["owner"]["login"]
            pulls = ask(f"pulls?state=open&head={owner}:{quote(name, safe='')}")
            return any(pull["head"]["sha"] == commit and not pull["draft"] for pull in pulls)
        case "push":  # The Release workflow, for a tag.
            return stands_at("tags", name) == commit
        case "workflow_dispatch":
            return stands_at("heads", name) == commit
    return False


def reason_to_stop(number, run):
    bad = [job for job in ask(f"actions/runs/{number}/jobs?per_page=100")["jobs"] if job["conclusion"] not in ("success", "skipped")]
    if not bad:
        return "nothing is left to run again"
    if other := [job["name"] for job in bad if not never_got_a_mac(job)]:
        return f"not for want of a Mac: {', '.join(other)}"
    if run["run_attempt"] > TIMES:
        return f"it was run again {TIMES} times"
    if not is_newest(run):
        return "there is a newer commit, or nobody waits for it"
    return None


def follow(number):
    while True:
        run = ask(f"actions/runs/{number}")
        if reason := reason_to_stop(number, run):
            print(f"run {number}, attempt {run['run_attempt']}: {reason}", flush=True)
            return
        print(f"run {number}, attempt {run['run_attempt']}: no Mac; again", flush=True)
        again(number)
        wait(number)


if __name__ == "__main__":
    if len(sys.argv) != 2 or not sys.argv[1].isascii() or not sys.argv[1].isdigit():
        raise SystemExit(__doc__)
    follow(int(sys.argv[1]))
