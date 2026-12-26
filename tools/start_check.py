#!/usr/bin/env python3
"""Whether Neu Edit starts and shows files: for systems that `smoke.py`, which needs X11,
cannot run on.

    python3 -I tools/start_check.py NEUEDIT [PICTURES]

Shows Markdown, a source file and HTML, each in a process of its own, then has one `neuedit`
hand a file to another. On macOS the screen goes to the folder PICTURES after each: whether
what is shown is right is for someone to see there. A picture that cannot be taken is warned
of, and fails nothing. Takes no keyboard, but opens windows on the display it is run on.
"""

import os
import platform
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

FILES = {
    "見本.md": "# 見出し\n\n日本語の本文と**強調**。\n\n| 項目 | 値 |\n|---|---|\n| 件数 | 45 |\n\n"
             "```python\n# 集計\ndef total(x):\n    return x + 45\n```\n",
    "config.toml": "# 設定\n[package]\nname = \"日本語\"\ncount = 45\n",
    "report.html": "<!doctype html><meta charset=utf-8><title>報告</title>"
                   "<style>body { background: #268bd2; color: white; font-size: 40px }</style><p>日本語のページ</p>",
}
# A cold start on a slow machine; one that hangs is told from one that is slow.
PATIENCE = 60


def picture(folder: Path | None, name: str) -> None:
    if not folder or platform.system() != "Darwin":
        return
    time.sleep(2)
    file = folder / f"{name}.png"
    file.unlink(missing_ok=True)
    try:
        done = subprocess.run(["screencapture", "-x", file], capture_output=True, text=True, timeout=30)
        wrong = done.stderr.strip() or f"screencapture ended with {done.returncode}"
        taken = done.returncode == 0 and file.is_file() and file.stat().st_size > 0
    except (OSError, subprocess.TimeoutExpired) as error:
        wrong, taken = str(error), False
    if not taken:
        # GitHub shows a line that starts this way with the run, not only in its log.
        start = "::warning::" if os.environ.get("GITHUB_ACTIONS") else "WARN  "
        print(f"{start}no picture of {name}: {' '.join(wrong.split())}", flush=True)


def shown(neuedit: Path, file: Path, env: dict[str, str], pictures: Path | None) -> str | None:
    """Show `file` until it is on screen. Returns what went wrong."""
    wanted = "html_loaded" if file.suffix == ".html" else "first_frame"
    proc = subprocess.Popen([neuedit, "--foreground", file], env=dict(env, NE_TIMING="1"),
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    said: list[str] = []
    ready = threading.Event()

    def listen() -> None:
        for line in proc.stdout:
            said.append(line)
            if line.startswith(f"NE_MARK {wanted} "):
                ready.set()
        ready.set()

    listener = threading.Thread(target=listen, daemon=True)
    listener.start()
    ready.wait(PATIENCE)
    picture(pictures, file.stem)
    # It stays open: what ends right after its first frame has not started well.
    time.sleep(1)
    code = proc.poll()
    proc.kill()
    proc.wait()
    listener.join(5)
    print("".join(said), end="")
    if not any(line.startswith(f"NE_MARK {wanted} ") for line in said):
        return f"no {wanted} in {PATIENCE} s" if code is None else f"ended with {code} before {wanted}"
    return None if code is None else f"ended by itself with {code}"


def running(neuedit: Path) -> list[int]:
    found = subprocess.run(["pgrep", "-f", f"^{neuedit} "], capture_output=True, text=True)
    return [int(pid) for pid in found.stdout.split()]


def handed_over(neuedit: Path, files: list[Path], env: dict[str, str], pictures: Path | None) -> str | None:
    """`neuedit` gives the prompt back, and the next one hands its file to that process."""
    before: list[int] = []
    for file in files:
        # Not to pipes, which the process that stays would hold open.
        code = subprocess.run([neuedit, file], env=env, stdin=subprocess.DEVNULL, timeout=PATIENCE).returncode
        now = running(neuedit)
        if code != 0:
            return f"neuedit {file.name} ended with {code}"
        if len(now) != 1 or (before and now != before):
            return f"processes after {file.name}: {now}, before: {before}"
        before = now
    picture(pictures, "handed-over")
    return None if running(neuedit) == before else "ended by itself"


def main() -> None:
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__)
    pictures = Path(sys.argv[2]).resolve() if len(sys.argv) == 3 else None
    if pictures:
        pictures.mkdir(parents=True, exist_ok=True)
    # Its path may have 107 bytes at most with a socket's name in it, and fewer on macOS.
    folder = Path(tempfile.mkdtemp(prefix="ne-", dir="/tmp")).resolve()
    # A copy, so that the processes found by its path are these and nobody else's.
    neuedit = folder / "neuedit"
    shutil.copy2(sys.argv[1], neuedit)
    env = dict(os.environ, NE_INSTANCE_DIR=str(folder / "i"))
    files = []
    for name, text in FILES.items():
        files.append(folder / name)
        files[-1].write_text(text, encoding="utf-8")
    failed = 0
    checks = {f"shows {file.name}": (shown, file) for file in files}
    checks["a second neuedit hands its file over"] = (handed_over, files[:2])
    try:
        for name, (check, what) in checks.items():
            try:
                wrong = check(neuedit, what, env, pictures)
            except subprocess.TimeoutExpired as error:
                wrong = str(error)
            print(f"{'FAIL' if wrong else 'PASS'}  {name}" + (f"  ({wrong})" if wrong else ""), flush=True)
            failed += bool(wrong)
    finally:
        for pid in running(neuedit):
            os.kill(pid, 9)
        shutil.rmtree(folder, ignore_errors=True)
    print(f"{len(checks) - failed}/{len(checks)} passed")
    sys.exit(bool(failed))


if __name__ == "__main__":
    main()
