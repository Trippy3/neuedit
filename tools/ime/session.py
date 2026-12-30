"""Run IME cases, each in a session of its own: a private X server (Xvfb), D-Bus, HOME, XDG
folders and NE_INSTANCE_DIR. The desktop's input method and settings are not touched.

    python3 tools/ime/session.py [--binary NE] CASE.SPEED|GROUP[.SPEED]...

See README.md. A case's folder (target/ime-runs/) is kept if it fails, or with NE_KEEP=1.
Exits 1 if a case fails, other than in the way it is known to (`cases.KNOWN`): a timeout, a
crash or a case without a result is always a failure.
"""

import argparse
import ctypes
import fcntl
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import psutil

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
RUNS = ROOT / "target" / "ime-runs"
sys.path.insert(0, str(HERE))
from cases import CASES, GROUPS  # noqa: E402

# The person at this machine comes first: wait while it is busy.
MOST_LOAD, LEAST_MEMORY = 8.0, 2 * 1024**3
PRIVATE = ("IBUS", "DBUS", "MOZC", "XDG_", "FCITX", "GTK_IM", "QT_IM", "WAYLAND_DISPLAY", "DISPLAY",
           "SESSION_MANAGER", "XAUTHORITY", "NE_INSTANCE_DIR")


def wait_for_room():
    while os.getloadavg()[0] > MOST_LOAD or psutil.virtual_memory().available < LEAST_MEMORY:
        print("waiting: the machine is busy", flush=True)
        time.sleep(6)


def expand(names):
    for name in names:
        base, _, speed = name.partition(".")
        speed = speed or "s"
        for case in GROUPS.get(base, [base]):
            if case not in CASES or speed not in ("s", "m", "b"):
                sys.exit(f"no case {case}.{speed}")
            yield f"{case}.{speed}"


def end_children():
    """End what the case left running; orphans come to this process (subreaper)."""
    for attempt in range(4):
        children = psutil.Process().children(recursive=True)
        if not children:
            return
        for child in children:
            try:
                child.terminate() if attempt < 2 else child.kill()
            except psutil.NoSuchProcess:
                pass
        psutil.wait_procs(children, timeout=0.5)


def run(binary, case):
    home = Path(tempfile.mkdtemp(prefix=case + "-", dir=RUNS))
    # Not in `home`: a socket's path may have 107 bytes at most.
    instance = tempfile.mkdtemp(prefix="ne-ime-")
    env = {name: value for name, value in os.environ.items() if not name.startswith(PRIVATE)}
    env.update(
        HOME=str(home), XDG_CONFIG_HOME=str(home / "conf"), XDG_DATA_HOME=str(home / "data"),
        XDG_CACHE_HOME=str(home / "cache"), XDG_STATE_HOME=str(home / "state"),
        XDG_RUNTIME_DIR=str(home), XDG_SESSION_TYPE="x11", GSETTINGS_BACKEND="memory",
        XMODIFIERS="@im=fcitx" if env.get("NE_FCITX_ROOT") else "@im=ibus",
        NE_INSTANCE_DIR=instance, VK_ICD_FILENAMES="/nonexistent", LC_ALL="C.UTF-8",
        PYTHONDONTWRITEBYTECODE="1",
    )
    command = ["xvfb-run", "-a", "-s", "-screen 0 1280x960x24 -nolisten tcp", "dbus-run-session", "--",
               "python3", "-u", str(HERE / "driver.py"), binary, case]
    log = home / "all.log"
    try:
        with open(log, "w") as output:
            subprocess.run(command, cwd=home, env=env, stdout=output, stderr=subprocess.STDOUT, timeout=60)
    except subprocess.TimeoutExpired:
        pass
    finally:
        end_children()
        shutil.rmtree(instance, ignore_errors=True)
    text = log.read_text(errors="replace")
    result = next((line for line in text.splitlines() if line.startswith("RESULT")), None)
    if result is None:
        last = text.strip().splitlines()[-1:] or ["no output"]
        result = f"RESULT {case} NO-RESULT {last[0]}"
    fine = result.split()[2] in ("OK", "OK-CARET", "KNOWN")
    print(result, "" if fine else f"[{home}]", flush=True)
    if fine and not os.environ.get("NE_KEEP"):
        shutil.rmtree(home, ignore_errors=True)
    return fine


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", default=str(ROOT / "target/release/neuedit"))
    parser.add_argument("cases", nargs="+")
    args = parser.parse_args()
    binary = str(Path(args.binary).resolve(strict=True))
    if subprocess.run([sys.executable, "-I", str(ROOT / "tools/built_from_here.py"), binary]).returncode:
        sys.exit(1)
    assert ctypes.CDLL(None).prctl(36, 1, 0, 0, 0) == 0  # PR_SET_CHILD_SUBREAPER
    # One at a time on this machine: the cases are timed, and the person here needs it too.
    RUNS.mkdir(parents=True, exist_ok=True)
    lock = open(RUNS / ".lock", "w")
    fcntl.flock(lock, fcntl.LOCK_EX)
    failed = []
    cases = list(expand(args.cases))
    for case in cases:
        wait_for_room()
        if not run(binary, case):
            failed.append(case)
    print(f"{len(cases)} cases, failures: {len(failed)} {' '.join(failed)}")
    sys.exit(bool(failed))


if __name__ == "__main__":
    main()
