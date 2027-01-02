#!/usr/bin/env python3
"""Lets the checks see the screen and use other apps, on a Mac of Codemagic's that is thrown away.

NEVER RUN THIS ON A MAC THAT SOMEONE USES. It writes to the privacy settings of macOS and does not
set them back. It stops before it changes anything unless it is asked to by name, everything
Codemagic says about a build is there, and System Integrity Protection is off, which it is not on
a usual Mac. That guards against mistakes, and proves nothing about where it runs.

Their images have System Integrity Protection off for tests of apps, and allow Xcode's own test
runner alone. Their commands come in over SSH, so macOS asks about sshd's helper in place of each
of them: this allows that one the same.
"""

import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ASKED = "--change-this-throwaway-mac"
ROOT = Path(__file__).resolve().parent.parent
STORE = "Library/Application Support/com.apple.TCC/TCC.db"
SYSTEM, USER = Path("/", STORE), Path.home() / STORE
EVENTS = 'tell application "System Events" to get name of first process whose frontmost is true'
KEY = 'tell application "System Events" to key code 53'
CLIENT = "/usr/libexec/sshd-keygen-wrapper"
# From macOS 15 on it asks again for each program that takes pictures of the screen, and covers what
# they show. GitHub's images keep that away in the same file: configure-tccdb-macos.sh in
# github.com/actions/runner-images. The question named bash.
APPROVED = Path.home() / "Library/Group Containers/group.com.apple.replayd/ScreenCaptureApprovals.plist"
TAKERS = ("/bin/bash", "/bin/sh", CLIENT)
QUESTIONS = 'tell application "System Events" to count windows of process "UserNotificationCenter"'
COLUMNS = ("service", "client", "client_type", "auth_value", "auth_reason", "auth_version",
           "indirect_object_identifier_type", "indirect_object_identifier", "flags")


def run(*command, seconds=15):
    try:
        done = subprocess.run(command, capture_output=True, text=True, timeout=seconds)
        return done.returncode, (done.stdout + done.stderr).strip()
    except subprocess.TimeoutExpired:
        return None, f"no answer in {seconds} seconds"


def look(when):
    """Whether each thing that the checks need works."""
    with tempfile.TemporaryDirectory() as folder:
        found = {"screen": run("screencapture", "-x", f"{folder}/a.png"), "other apps": run("osascript", "-e", EVENTS),
                 "keys": run("osascript", "-e", KEY)}
    for name, (code, said) in found.items():
        print(f"RESULT {when}, {name}: {'works' if code == 0 else 'does not work'}; {said[:200]}", flush=True)
    return all(code == 0 for code, _ in found.values())


def explain():
    """What macOS noted about the commands above, when they still do not work."""
    _, log = run("log", "show", "--last", "2m", "--info", "--debug", "--style", "compact", "--predicate",
                 'subsystem == "com.apple.TCC" AND eventMessage CONTAINS "sshd-keygen-wrapper"', seconds=90)
    print("RESULT the log, its last lines:")
    print("\n".join(line[:600] for line in log.splitlines()[-12:]), flush=True)


def sql(store, text):
    return run("sudo", "-n", "sqlite3", store, text)


def allow():
    rows = [(SYSTEM, service, "NULL", "'UNUSED'") for service in
            ("kTCCServiceScreenCapture", "kTCCServiceAccessibility", "kTCCServicePostEvent")]
    rows.append((USER, "kTCCServiceAppleEvents", "0", "'com.apple.systemevents'"))
    for store, service, target_kind, target in rows:  # Client type 1: a path, not an identifier.
        code, said = sql(store, f"INSERT OR REPLACE INTO access ({', '.join(COLUMNS)}) VALUES "
                                f"('{service}', '{CLIENT}', 1, 2, 4, 1, {target_kind}, {target}, 0);")
        print(f"RESULT {service}: {'added' if code == 0 else said[:200]}", flush=True)


def approve_pictures():
    APPROVED.parent.mkdir(parents=True, exist_ok=True)
    for taker in TAKERS:
        code, said = run("defaults", "write", str(APPROVED), taker, "-date", "3024-01-01 00:00:00 +0000")
        print(f"RESULT pictures by {taker}: {'approved' if code == 0 else said[:200]}", flush=True)
    run("killall", "cfprefsd", "replayd")  # So that both read it anew.


def tell_of_questions():
    """Told only: the checks pass with a question on the screen, but their pictures are covered."""
    time.sleep(3)
    code, said = run("osascript", "-e", QUESTIONS)
    print("RESULT questions on the screen:", said if code == 0 else f"cannot tell; {said[:200]}")
    print("RESULT approved now:", " ".join(run("defaults", "read", str(APPROVED))[1].split())[:900], flush=True)


def reason_to_stop(arguments):
    """Why this is not the place, or None. Changes nothing."""
    if arguments != [ASKED]:
        return f"it changes the privacy settings of this Mac, and has to be asked to: {ASKED}"
    if sys.platform != "darwin" or os.environ.get("CI") != "true":
        return "only on a Mac of a CI service"
    if missing := [name for name in ("CM_BUILD_ID", "CM_PROJECT_ID", "CM_BUILD_DIR") if not os.environ.get(name)]:
        return f"only on a Mac of Codemagic's: no {', '.join(missing)}"
    if Path(os.environ["CM_BUILD_DIR"]).resolve() != ROOT:
        return "only from the folder that Codemagic builds in"
    code, said = run("csrutil", "status")
    if code != 0 or not said.endswith("status: disabled."):
        return f"only where System Integrity Protection is off: {said[:200]}"
    return None


def main(arguments):
    if reason := reason_to_stop(arguments):
        sys.exit(f"nothing was changed: {reason}")
    print("RESULT sudo without a password:", run("sudo", "-n", "true")[0] == 0)
    allow()  # Before the first try: a question left open on the screen would cover the checks.
    approve_pictures()
    run("sudo", "-n", "pkill", "-x", "tccd")
    time.sleep(3)
    if not look("allowed"):
        explain()
        sys.exit(1)
    tell_of_questions()


if __name__ == "__main__":
    main(sys.argv[1:])
