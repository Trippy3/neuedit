#!/usr/bin/env python3
"""Have Codemagic try a pull request too, when GitHub had no Mac for it:

    python3 -I tools/ci_elsewhere.py RUN

Looks at the first attempt of the workflow run RUN. If all that was missing is the one Mac of an
ordinary change, the pull request gets the label LABEL, which starts codemagic.yaml there. GitHub
goes on trying (tools/ci_again.py), and nothing here says that a check has passed: what Codemagic
finds stands beside GitHub's checks under a name of its own. Not for pull requests from other
repositories, nor for Dependabot's. Needs `gh` with the right to write `pull-requests`. Runs
nothing of a pull request.
"""

import os
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ci_again  # noqa: E402
import release  # noqa: E402

LABEL = "codemagic"
WORKFLOW = "macOS"


def label(number, there):
    """Puts the label on. It starts something only when it is new there."""
    labels = f"{ci_again.repository()}/issues/{number}/labels"
    if there:
        ci_again.gh("--method", "DELETE", f"{labels}/{LABEL}")
    ci_again.gh("--method", "POST", labels, "-f", f"labels[]={LABEL}")


def reason_not_to(run, jobs):
    if run["event"] != "pull_request" or run["name"] != WORKFLOW:
        return "not the macOS checks of a pull request"
    if run["head_repository"]["full_name"] != os.environ["GITHUB_REPOSITORY"]:
        return "from another repository"
    if run["head_branch"].startswith("dependabot/"):
        return "from Dependabot"
    if any(job["conclusion"] not in ("success", "skipped") and not ci_again.never_got_a_mac(job) for job in jobs):
        return "not for want of a Mac"
    macs = [job for job in jobs if set(job["labels"]) & set(release.SYSTEMS.values()) and job["conclusion"] != "skipped"]
    if len(macs) != 1 or macs[0]["labels"] != [release.SYSTEMS[release.EVERYDAY]] or macs[0]["conclusion"] == "success":
        return "more than the one everyday Mac, or none missing"
    return None


def look_at(number):
    run = ci_again.ask(f"actions/runs/{number}")
    jobs = ci_again.ask(f"actions/runs/{number}/attempts/1/jobs?per_page=100")["jobs"]
    reason = reason_not_to(run, jobs)
    pull = None if reason else ci_again.pull_of(run)
    if pull is None:
        print(f"run {number}: {reason or 'there is a newer commit, or nobody waits for it'}", flush=True)
        return
    label(pull["number"], LABEL in [there["name"] for there in pull["labels"]])
    print(f"run {number}: no Mac; Codemagic tries pull request {pull['number']}", flush=True)


if __name__ == "__main__":
    if len(sys.argv) != 2 or not sys.argv[1].isascii() or not sys.argv[1].isdigit():
        raise SystemExit(__doc__)
    look_at(int(sys.argv[1]))
