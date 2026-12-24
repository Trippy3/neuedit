"""Prompts shown again and again over a page's WebView, saved, discarded and cancelled.

    cases.py WORKDIR CASE...     run by run.sh, in a private session

A case is MODE-TIMES-END: the page in `source` or `view` mode, how many prompts are cancelled
first, and what the last one is answered with (`save`, `discard` or `cancel`). Each prompt must
be seen on the screen and be gone after it, and the file must hold what the answer says.
"""
import ctypes, shutil, subprocess, sys, time
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent.parent)); sys.dont_write_bytecode = True
import smoke as s
work, cases = Path(sys.argv[1]), sys.argv[2:]
d = ctypes.c_void_p(s.xlib.XOpenDisplay(None))

def shot(name):
    subprocess.run(["import", "-window", "root", str(work / f"{name}.png")])
    return work / f"{name}.png"

def differs(a, b):
    """How many pixels of two screenshots differ."""
    out = subprocess.run(["compare", "-metric", "AE", "-fuzz", "3%", str(a), str(b), "null:"], capture_output=True, text=True).stderr
    return int(float(out.split()[0]))

def run(case):
    folder = work / case; folder.mkdir(parents=True)
    page = folder / "b.html"; page.write_text(s.COLOR_PAGE)
    mode, times, end = case.split("-")          # source|view, how many cancelled, save|discard|cancel
    app = s.App(d, page, env={"RUST_BACKTRACE": "1"})
    notes = []
    try:
        for _ in range(3):
            if s.activate(d, app.win): break
            time.sleep(0.2)
        else: shot(f"{case}-inactive")
        app.keys("Control_L", "e"); app.keys("Control_L", "Home"); app.keys("x")
        if mode == "view":
            app.keys("Control_L", "e"); time.sleep(0.6)
        plain = shot(f"{case}-plain")
        def ask(n):
            app.request_close(); time.sleep(0.9)
            if app.proc.poll() is not None:
                notes.append(f"CRASHED at dialog {n}"); return False
            size = differs(plain, shot(f"{case}-dialog{n}"))
            if size < 20000: notes.append(f"dialog {n} NOT SHOWN ({size})")
            return True
        def press(*names):
            assert s.activate(d, app.win), "not active"
            app.keys(*names); time.sleep(0.5)
        for n in range(1, int(times) + 1):
            if not ask(n): break
            press("Escape")
            if app.proc.poll() is not None: notes.append(f"CRASHED after dialog {n}"); break
            left = differs(plain, shot(f"{case}-after{n}"))
            if left > 12000: notes.append(f"dialog {n} still there ({left})")
        else:
            if ask(int(times) + 1):
                if end == "save": press("Return")
                elif end == "discard": press("Left"); press("Return")
                else:
                    press("Escape")
                    if app.wait(1) is not None: notes.append("closed on cancel")
                    app.keys("Control_L", "s"); time.sleep(0.5)
                    app.request_close()
                code = app.wait(6)
                if code != 0: notes.append(f"exit {code}")
        wanted = s.COLOR_PAGE if end == "discard" else "x" + s.COLOR_PAGE
        if page.read_text() != wanted: notes.append("EDITS LOST" if end != "discard" else "WRONG FILE")
    except (AssertionError, SystemExit) as error:
        notes.append(f"stopped: {error}")
    error = app.stop()
    (work / f"{case}.stderr").write_text(error)
    line = next((l.strip() for l in error.splitlines() if "not configured" in l or "surface configuration" in l or "present mode" in l.lower()), "")
    print("RESULT", case, "OK" if not notes else "NG " + "; ".join(notes), "|", line, flush=True)

try:
    for case in cases: run(case)
finally:
    shutil.rmtree(s.INSTANCE_DIR, ignore_errors=True)
