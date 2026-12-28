"""One IME case, inside the private session `session.py` made. Not to be run by itself:

    driver.py BINARY CASE.SPEED

Prints `RESULT CASE.SPEED VERDICT ...`: OK, OK-CARET (the text is right, the click put the
cursor elsewhere), KNOWN (it failed the way `cases.KNOWN` says), NG, NG-REFUSED (a file
handed over was not opened) or NG-CRASHED.
"""

import ctypes
import os
import re
import shlex
import shutil
import signal
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from cases import CASES, KNOWN, READ, SAMPLE, THIRD, W  # noqa: E402

HERE = Path.cwd()
# Never the user's desktop, input method or settings.
assert os.environ["DISPLAY"] not in (":0", ":0.0") and os.environ["HOME"] == str(HERE)

xlib, xtst = ctypes.CDLL("libX11.so.6"), ctypes.CDLL("libXtst.so.6")
P, UL, I, UI = ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_uint
xlib.XOpenDisplay.restype, xlib.XOpenDisplay.argtypes = P, [ctypes.c_char_p]
xlib.XStringToKeysym.restype, xlib.XStringToKeysym.argtypes = UL, [ctypes.c_char_p]
xlib.XKeysymToKeycode.restype, xlib.XKeysymToKeycode.argtypes = ctypes.c_ubyte, [P, UL]
xlib.XInternAtom.restype, xlib.XInternAtom.argtypes = UL, [P, ctypes.c_char_p, I]
xlib.XSetInputFocus.argtypes = [P, UL, I, UL]
xlib.XMoveResizeWindow.argtypes = [P, UL, I, I, UI, UI]
xlib.XSendEvent.argtypes = [P, UL, I, ctypes.c_long, P]
xlib.XFlush.argtypes = [P]
xtst.XTestFakeKeyEvent.argtypes = [P, UI, I, UL]
xtst.XTestFakeMotionEvent.argtypes = [P, I, I, I, UL]
xtst.XTestFakeButtonEvent.argtypes = [P, UI, I, UL]
d = xlib.XOpenDisplay(None)


class ClientMessage(ctypes.Structure):
    _fields_ = [("type", I), ("serial", UL), ("send_event", I), ("display", P), ("window", UL),
                ("message_type", UL), ("format", I), ("data", ctypes.c_long * 5)]


class XEvent(ctypes.Union):
    _fields_ = [("client", ClientMessage), ("pad", ctypes.c_long * 24)]


BINARY, RUN = sys.argv[1], sys.argv[2]
NAME, SPEED = RUN.split(".")
CASE = CASES[NAME]
# Seconds between events: a person typing, faster than that, all at once.
PACE = {"s": 0.13, "m": 0.04, "b": 0}[SPEED]
FCITX = os.environ.get("NE_FCITX_ROOT")
# Where the tabs begin: after the buttons at their left.
TABS = 69
# Above y=60: Mozc's candidate window opens just below the first line.
SPOTS = {
    "end": (380, 54), "far": (300, 54), "mid": (108, 54), "inside": (68, 54), "start": (53, 54),
    "line2": (380, 78), "tab1": (TABS + 46, 16), "tab2": (TABS + 168, 16), "close1": (TABS + 116, 16),
    "menu": (1080, 16),
}
T0 = time.monotonic()
marks = open("marks.log", "w", buffering=1)


def mark(what):
    marks.write(f"{1000 * (time.monotonic() - T0):9.1f} {what}\n")


def until(test, what, limit=10):
    end = time.monotonic() + limit
    while time.monotonic() < end:
        if test():
            return
        time.sleep(0.05)
    raise SystemExit(f"timeout: {what}")


def out(*command, **more):
    return subprocess.run(command, capture_output=True, text=True, **more).stdout.strip()


def keycode(name):
    code = xlib.XKeysymToKeycode(d, xlib.XStringToKeysym(name.encode()))
    assert code, f"no key {name}"
    return code


def keys(combination, pace=0.13):
    mark("key " + combination)
    codes = [keycode(name) for name in combination.split("+")]
    for code in codes:
        xtst.XTestFakeKeyEvent(d, code, True, 0)
    for code in reversed(codes):
        xtst.XTestFakeKeyEvent(d, code, False, 0)
    xlib.XFlush(d)
    time.sleep(pace)


def click(spot, pace):
    window = SAMPLE_WINDOW
    if ":" in spot:
        window, spot = other_window(), spot.split(":")[1]
    left, top = origin(window) if CASE.layout in ("windows", "detach") else ORIGIN
    mark("click " + spot)

    def move(at):
        xtst.XTestFakeMotionEvent(d, -1, left + at[0], top + at[1], 0)

    def button(down):
        xtst.XTestFakeButtonEvent(d, 1, down, 0)

    if spot == "double":
        move(SPOTS["mid"])
        for down in (1, 0, 1, 0):
            button(down)
    elif spot == "drag":
        move(SPOTS["end"]), button(1), move((200, 54)), move(SPOTS["mid"]), button(0)
    elif spot == "shiftend":
        move(SPOTS["end"])
        xtst.XTestFakeKeyEvent(d, keycode("Shift_L"), True, 0)
        button(1), button(0)
        xtst.XTestFakeKeyEvent(d, keycode("Shift_L"), False, 0)
    else:
        move(SPOTS[spot]), button(1), button(0)
    xlib.XFlush(d)
    time.sleep(pace)


def find(title, limit=15):
    found = []

    def look():
        tree = out("xwininfo", "-root", "-tree")
        found[:] = [int(w, 16) for w, t in re.findall(r'(0x[0-9a-f]+) "([^"]*)"', tree) if t == title]
        return bool(found)

    until(look, f"window {title!r}", limit)
    # A window manager takes the window in first; until it shows, it cannot get the focus.
    until(lambda: "IsViewable" in out("xwininfo", "-id", hex(found[0])), f"{title!r} to show")
    return found[0]


def origin(window):
    info = out("xwininfo", "-id", hex(window))
    return [int(re.search(rf"Absolute upper-left {axis}:\s+(-?\d+)", info)[1]) for axis in "XY"]


def opened():
    tree = out("xwininfo", "-root", "-tree")
    return [int(window, 16) for window in re.findall(r'(0x[0-9a-f]+) "[^"]* — Neu Edit"', tree)]


def other_window():
    return WINDOWS["other.txt"]


def focus(window, wait=0.3):
    xlib.XSetInputFocus(d, window, 1, 0)
    xlib.XFlush(d)
    time.sleep(wait)


def ask_to_close(window):
    event = XEvent()
    message = event.client
    message.type, message.window, message.format = 33, window, 32
    message.message_type = xlib.XInternAtom(d, b"WM_PROTOCOLS", False)
    message.data[0] = xlib.XInternAtom(d, b"WM_DELETE_WINDOW", False)
    xlib.XSendEvent(d, window, False, 0, ctypes.byref(event))
    xlib.XFlush(d)


def signal_xim_server(what):
    """Only the server whose display and home are this session's."""
    mine = {f"DISPLAY={os.environ['DISPLAY']}".encode(), f"HOME={HERE}".encode()}
    signalled = 0
    for pid in out("pgrep", "-x", "fcitx5" if FCITX else "ibus-x11").split():
        environment = Path(f"/proc/{pid}/environ")
        if os.access(environment, os.R_OK) and mine <= set(environment.read_bytes().split(b"\0")):
            os.kill(int(pid), getattr(signal, "SIG" + what))
            mark(f"{what} XIM server {pid}")
            signalled += 1
    assert signalled, "no XIM server in this session"


def start_fcitx():
    assert CASE.im == "mozc", "the fake input methods are IBus engines"
    root = Path(FCITX)
    lib = root / "lib/x86_64-linux-gnu"
    env = dict(os.environ, LD_LIBRARY_PATH=str(lib), FCITX_ADDON_DIRS=str(lib / "fcitx5"),
               XDG_DATA_DIRS=f"{root}/share:/usr/share", FCITX_DATA_DIRS=str(root / "share/fcitx5"))
    settings = HERE / "conf/fcitx5"
    settings.mkdir(parents=True, exist_ok=True)
    (settings / "profile").write_text(
        "[Groups/0]\nName=Default\nDefault Layout=us\nDefaultIM=mozc\n\n[Groups/0/Items/0]\n"
        "Name=keyboard-us\nLayout=\n\n[Groups/0/Items/1]\nName=mozc\nLayout=\n\n[GroupOrder]\n0=Default\n")
    daemon = subprocess.Popen(
        [str(root / "bin/fcitx5"), "-D", "--disable=ibusfrontend,wayland,classicui,notificationitem"],
        env=env, stdout=open("fcitx.log", "w"), stderr=subprocess.STDOUT)
    until(lambda: "fcitx" in out("xprop", "-root", "XIM_SERVERS"), "fcitx5")

    def is_on():
        remote = str(root / "bin/fcitx5-remote")
        subprocess.run([remote, "-o"], env=env, capture_output=True)
        return out(remote, env=env) == "2"

    return [daemon], is_on


def start_ibus():
    daemon = subprocess.Popen(["ibus-daemon", "--xim", "-E", "disable"])
    until(lambda: out("ibus", "address").startswith("unix"), "ibus")
    started = [daemon]
    engine = "mozc-jp"
    if CASE.im != "mozc":
        engine = "fake"
        started.append(subprocess.Popen(
            ["/usr/bin/python3", str(Path(__file__).with_name("fakeim.py"))],
            env=dict(os.environ, FAKE_MODE=CASE.im), stdout=open("fake.log", "w"), stderr=subprocess.STDOUT))
        until(lambda: "FAKE ready" in Path("fake.log").read_text(), "the fake engine")

    def is_set():
        subprocess.run(["ibus", "engine", engine], capture_output=True)
        return out("ibus", "engine") == engine

    until(is_set, "engine")
    return started, is_set


def start_window_manager():
    command = os.environ.get("NE_TEST_WM") or shutil.which("fluxbox")
    assert command, "set NE_TEST_WM"
    if not CASE.focuses:
        (HERE / ".fluxbox").mkdir()
        (HERE / ".fluxbox/init").write_text("session.screen0.focusNewWindows: false\n")
    subprocess.Popen(shlex.split(command), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(0.5)


def verdict(want, got, notes):
    if NAME == "undo":
        # The marker, then the word (through its reading if converted), then nothing.
        first, middle, last = (notes.get(f"undo{n}") for n in (1, 2, 3))
        fine = first == W + CASE.doc and middle in (CASE.doc, "あかさか" + CASE.doc) and last == CASE.doc
        return "OK" if fine else "NG"
    if got == want:
        return "OK"
    plain = {name: text.replace("ｘ", "") for name, text in got.items()}
    if SPEED == "b" and plain == {name: text.replace("ｘ", "") for name, text in want.items()} and \
            all(got[name].count("ｘ") == want[name].count("ｘ") for name in want):
        return "OK-CARET"
    return "KNOWN" if RUN in KNOWN and got == {SAMPLE: KNOWN[RUN]} else "NG"


started, is_ready = start_fcitx() if FCITX else start_ibus()
subprocess.run(["xmodmap", "-e", "keycode 200 = Zenkaku_Hankaku"], check=True)
sample = HERE / "sample.txt"
sample.write_text(CASE.doc)
(HERE / THIRD).write_text("THIRD")
files = [sample]
if CASE.layout != "one":
    files.append(HERE / "other.txt")
    files[1].write_text("SECOND")
if CASE.layout == "windows":
    (HERE / "conf/neuedit").mkdir(parents=True)
    (HERE / "conf/neuedit/config.toml").write_text('window = "windows"')
    start_window_manager()
if CASE.layout == "detach":
    start_window_manager()
app = subprocess.Popen([BINARY, "--foreground", *map(str, files)], stdout=open("app.log", "w"), stderr=subprocess.STDOUT)
handed, notes, WINDOWS = [], {}, {}
try:
    if CASE.layout in ("tabs", "detach"):
        focus(find("other.txt — Neu Edit"), 0.8)
        keys("Control_L+Prior")
    SAMPLE_WINDOW = find("sample.txt — Neu Edit")
    time.sleep(1.5)  # The input context is made; nothing outside the app shows it.
    if CASE.layout == "windows":
        for at, file in enumerate(files):
            WINDOWS[file.name] = find(f"{file.name} — Neu Edit")
            xlib.XMoveResizeWindow(d, WINDOWS[file.name], 20 + 620 * at, 60, 600, 400)
        xlib.XFlush(d)
        time.sleep(0.6)
        if FCITX:  # fcitx5 keeps on and off per window.
            focus(other_window())
            keys("Control_L+space", 0.4)
            until(is_ready, "fcitx5 on in the other window")
    ORIGIN = origin(SAMPLE_WINDOW)
    focus(SAMPLE_WINDOW)
    if not FCITX:  # The panel starts late and can put the default engine back.
        until(is_ready, "engine, again")
    time.sleep(0.2)
    keys("Control_L+Home")
    if FCITX:
        keys("Control_L+space", 0.4)
        until(is_ready, "fcitx5 on")
    elif CASE.im == "mozc":
        keys("Zenkaku_Hankaku")
    time.sleep(0.2)
    for key in READ.split():
        keys(key, 0.06)
    time.sleep(0.25)

    for step in CASE.steps.split():
        if step[0] == "@":
            click(step[1:], PACE)
        elif step[0] == "~":
            time.sleep(float(step[1:]))
        elif step[0] != "!":
            keys(step, PACE)
        elif step[1:] in ("STOP", "KILL", "CONT"):
            signal_xim_server(step[1:])
        elif step == "!close":
            mark("close")
            ask_to_close(SAMPLE_WINDOW)
            time.sleep(PACE)
        elif step.startswith("!open:"):
            mark(step[1:])
            handed.append(subprocess.Popen([BINARY, step[6:] + ".txt"]))
            time.sleep(0.13)
        elif step.startswith("!focus:"):
            mark(step[1:])
            focus(WINDOWS[step[7:] + ".txt"], PACE)
        elif step == "!tonew":
            mark(step[1:])
            (window,) = set(opened()) - {SAMPLE_WINDOW}
            focus(window, PACE)
        elif step == "!away":
            mark(step[1:])
            focus(0, PACE)
        elif step in ("!stopapp", "!contapp"):
            mark(step[1:])
            app.send_signal(signal.SIGSTOP if step == "!stopapp" else signal.SIGCONT)
        elif step.startswith("!outside:"):
            mark("outside")
            sample.write_text(step[9:])
        elif step.startswith("!disk:"):
            name, text = step[6:].split("=")
            holds = (HERE / f"{name}.txt").read_text()
            assert holds == text, f"{name}.txt holds {holds!r} here, not {text!r}"
        else:
            keys("Control_L+s")
            time.sleep(0.3)
            notes[step[1:]] = sample.read_text()
    time.sleep(0.35)
    # Each `neuedit` that handed a file over is told that it was opened.
    refused = [process.wait(6) for process in handed if process.wait(6)]
    if CASE.layout == "windows":
        for window in WINDOWS.values():
            focus(window, 0.2)
            keys("Control_L+s", 0.25)
    elif CASE.layout == "detach" and app.poll() is None:
        there = opened()
        assert len(there) == (2 if CASE.moves else 1), f"windows: {len(there)}"
        for window in there:
            focus(window, 0.2)
            for _ in CASE.want:
                keys("Control_L+s", 0.3)
                keys("Control_L+Next", 0.2)
    elif app.poll() is None:
        for _ in CASE.want:
            keys("Control_L+s", 0.3)
            keys("Control_L+Next", 0.2)
    got = {name: (HERE / name).read_text() for name in CASE.want}
    crashed = app.poll() not in (None, 0)
    result = "NG-CRASHED" if crashed else "NG-REFUSED" if refused else verdict(CASE.want, got, notes)
    print("RESULT", RUN, result, *([notes] if notes else [got, "want", CASE.want]), flush=True)
finally:
    app.send_signal(signal.SIGCONT)
    for process in (app, *handed, *reversed(started)):
        process.terminate()
    app.wait(5)
