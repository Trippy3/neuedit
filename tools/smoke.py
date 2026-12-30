#!/usr/bin/env python3
"""Drive `neuedit` on X11 to check saving and closing. Run it on a desktop you are not typing on.

    python3 -I tools/smoke.py WORKDIR [GROUP...]

`tools/smoke-parallel.sh` runs all the groups at once, each on a display of its own.

The checks work in a new folder made in WORKDIR, and touch nothing else there. It is
removed if they all pass, and left for a look if not. Keys are sent
with XTest only while Neu Edit's window is the active one, so a focus mix-up stops
the run instead of typing into another application. The app runs without an input
method (XMODIFIERS=@im=none) so keys arrive as typed.
"""
import ctypes, fcntl, http.server, json, os, re, select, shutil, signal, subprocess, sys, tempfile, termios, threading, time, zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BINARY = os.environ.get("NE_BINARY", str(ROOT / "target" / "release" / "neuedit"))
FIXTURES = ROOT / "tools" / "fixtures"

xlib = ctypes.CDLL("libX11.so.6")
xtst = ctypes.CDLL("libXtst.so.6")
xlib.XOpenDisplay.restype = ctypes.c_void_p
xlib.XOpenDisplay.argtypes = [ctypes.c_char_p]
xlib.XFlush.argtypes = [ctypes.c_void_p]
xlib.XCloseDisplay.argtypes = [ctypes.c_void_p]
xlib.XInternAtom.restype = ctypes.c_ulong
xlib.XInternAtom.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int]
xlib.XStringToKeysym.restype = ctypes.c_ulong
xlib.XStringToKeysym.argtypes = [ctypes.c_char_p]
xlib.XKeysymToKeycode.restype = ctypes.c_ubyte
xlib.XKeysymToKeycode.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
xlib.XSendEvent.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_long, ctypes.c_void_p]
xtst.XTestFakeKeyEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]
xtst.XTestFakeMotionEvent.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_ulong]
xtst.XTestFakeButtonEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]
xlib.XGetImage.restype = ctypes.c_void_p
xlib.XGetImage.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_int,
                           ctypes.c_uint, ctypes.c_uint, ctypes.c_ulong, ctypes.c_int]
xlib.XGetPixel.restype = ctypes.c_ulong
xlib.XGetPixel.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int]
xlib.XDestroyImage.argtypes = [ctypes.c_void_p]
xlib.XCreateSimpleWindow.restype = ctypes.c_ulong
xlib.XCreateSimpleWindow.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_int, ctypes.c_uint,
                                     ctypes.c_uint, ctypes.c_uint, ctypes.c_ulong, ctypes.c_ulong]
xlib.XDestroyWindow.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
xlib.XConvertSelection.argtypes = [ctypes.c_void_p] + [ctypes.c_ulong] * 5
xlib.XCheckTypedWindowEvent.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_void_p]
xlib.XGetWindowProperty.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_ulong, ctypes.c_long, ctypes.c_long,
                                    ctypes.c_int, ctypes.c_ulong] + [ctypes.c_void_p] * 5
xlib.XGetAtomName.restype = ctypes.c_void_p
xlib.XGetAtomName.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
xlib.XFree.argtypes = [ctypes.c_void_p]

# Xlib's default error handler exits the process; a window that went away mid-check
# (e.g. reading its pixels) should fail that check instead.
X_ERRORS = []
_X_ERROR_HANDLER = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p)(
    lambda display, event: X_ERRORS.append(event) or 0)
xlib.XSetErrorHandler(_X_ERROR_HANDLER)

# Red in light mode, blue in dark: shows where the preview is on screen and which
# color scheme WebKit was told.
COLOR_PAGE = """<!doctype html><meta charset="utf-8"><style>
html, body { margin: 0; height: 100%; background: #ff0000; }
@media (prefers-color-scheme: dark) { html, body { background: #0000ff; } }
</style><p>color</p>"""
# On the first tab's name: the buttons at the left of the tabs are 69 px wide.
FIRST_TAB = 69 + 40
# The buttons there: the folder pane, choosing files.
FOLDERS_BUTTON, OPEN_BUTTON = (20, 17), (48, 17)
RED, BLUE = 0xFF0000, 0x0000FF
GREEN_PAGE = """<!doctype html><meta charset="utf-8"><style>
html, body { margin: 0; height: 100%; background: #00ff00; }
</style><p>green</p>"""
GREEN = 0x00FF00

# A page whose own script tries to open a browser through IPC, without the token.
IPC_PAGE = """<!doctype html><meta charset="utf-8"><p>ipc</p><script>
try { window.ipc.postMessage('open\\nhttps://example.invalid/'); } catch (e) {}
try { window.webkit.messageHandlers.ipc.postMessage('x\\nopen\\nhttps://example.invalid/'); } catch (e) {}
</script>"""


class ClientMessage(ctypes.Structure):
    _fields_ = [("type", ctypes.c_int), ("serial", ctypes.c_ulong), ("send_event", ctypes.c_int),
                ("display", ctypes.c_void_p), ("window", ctypes.c_ulong), ("message_type", ctypes.c_ulong),
                ("format", ctypes.c_int), ("data", ctypes.c_long * 5)]


class XEvent(ctypes.Union):
    _fields_ = [("xclient", ClientMessage), ("pad", ctypes.c_long * 24)]


def find_window(title):
    tree = subprocess.run(["xwininfo", "-root", "-tree"], capture_output=True, text=True).stdout
    for line in tree.splitlines():
        match = re.match(r'\s*(0x[0-9a-f]+) "(.*)":', line)
        if match and match.group(2) == title:
            return int(match.group(1), 16)
    return None


def window_titles():
    tree = subprocess.run(["xwininfo", "-root", "-tree"], capture_output=True, text=True).stdout
    return set(re.findall(r'"([^"]*Neu Edit)"', tree))


xlib.XDefaultRootWindow.restype = ctypes.c_ulong
xlib.XDefaultRootWindow.argtypes = [ctypes.c_void_p]


def activate(display, win):
    """Ask the window manager to activate `win` (as a pager would), and wait for it."""
    ev = XEvent()
    ev.xclient.type = 33  # ClientMessage
    ev.xclient.window = win
    ev.xclient.message_type = xlib.XInternAtom(display, b"_NET_ACTIVE_WINDOW", 0)
    ev.xclient.format = 32
    ev.xclient.data[0] = 2  # source: pager
    mask = (1 << 19) | (1 << 20)  # SubstructureNotify | SubstructureRedirect
    xlib.XSendEvent(display, xlib.XDefaultRootWindow(display), 0, mask, ctypes.byref(ev))
    xlib.XFlush(display)
    return wait_for(lambda: active_window() == win, 2.0)


def active_window():
    out = subprocess.run(["xprop", "-root", "_NET_ACTIVE_WINDOW"], capture_output=True, text=True).stdout
    match = re.search(r"(0x[0-9a-f]+)", out)
    return int(match.group(1), 16) if match else None


RUNNING = []
# A private instance folder, so `neuedit` never hands files to the user's Neu Edit.
INSTANCE_DIR = tempfile.mkdtemp(prefix="ne-smoke-")
# Nothing listens there: GitHub is never asked for a new version from here.
NOBODY = "http://127.0.0.1:9/"
NE_ENV = dict(os.environ, XMODIFIERS="@im=none", NE_INSTANCE_DIR=INSTANCE_DIR, NE_UPDATE_URL=NOBODY)
DARK = lambda color: color is not None and sum((color >> shift) & 0xFF for shift in (16, 8, 0)) < 3 * 0x60
LIGHT = lambda color: color is not None and not DARK(color)
# Not for a pixel that could not be read, which is no other color.
OTHER = lambda color, than: color is not None and color != than


class App:
    def __init__(self, display, path, *more, title=None, env=None):
        self.d = display
        self.path = Path(path)
        paths = [str(path), *map(str, more)]
        title = title or f"{self.path.name} — Neu Edit"
        # Keys bypass the input method, whose state (e.g. Mozc in hiragana) would turn
        # them into uncommitted text. Japanese input is checked separately.
        env = dict(NE_ENV, **(env or {}))
        # In the foreground: the process started is the one that shows the windows.
        self.proc = subprocess.Popen([BINARY, "--foreground", *paths], stdout=subprocess.DEVNULL,
                                     stderr=subprocess.PIPE, text=True, env=env)
        RUNNING.append(self)
        self.win = None
        for _ in range(100):
            self.win = find_window(title)
            if self.win:
                break
            time.sleep(0.1)
        if not self.win:
            self.stop()
            raise SystemExit(f"window {title!r} not found")
        time.sleep(1.0)

    @classmethod
    def attach(cls, display, proc, win):
        """Drive a window of a process started some other way."""
        app = cls.__new__(cls)
        app.d, app.proc, app.win, app.path = display, proc, win, None
        RUNNING.append(app)
        return app

    def keys(self, *names):
        """Press and release the keysyms in `names` as one chord, e.g. keys("Control_L", "s")."""
        if active_window() != self.win:
            self.stop()
            raise SystemExit("Neu Edit is not the active window; no keys were sent")
        codes = [xlib.XKeysymToKeycode(self.d, xlib.XStringToKeysym(n.encode())) for n in names]
        for code in codes:
            xtst.XTestFakeKeyEvent(self.d, code, True, 0)
        for code in reversed(codes):
            xtst.XTestFakeKeyEvent(self.d, code, False, 0)
        xlib.XFlush(self.d)
        time.sleep(0.3)

    def click(self, dx, dy):
        """Click at (dx, dy) inside the window."""
        if active_window() != self.win:
            self.stop()
            raise SystemExit("Neu Edit is not the active window; no click was sent")
        info = subprocess.run(["xwininfo", "-id", hex(self.win)], capture_output=True, text=True).stdout
        x = int(re.search(r"Absolute upper-left X:\s+(-?\d+)", info).group(1))
        y = int(re.search(r"Absolute upper-left Y:\s+(-?\d+)", info).group(1))
        xtst.XTestFakeMotionEvent(self.d, -1, x + dx, y + dy, 0)
        xlib.XFlush(self.d)
        time.sleep(0.2)
        xtst.XTestFakeButtonEvent(self.d, 1, True, 0)
        xtst.XTestFakeButtonEvent(self.d, 1, False, 0)
        xlib.XFlush(self.d)
        time.sleep(0.5)

    def origin(self):
        info = subprocess.run(["xwininfo", "-id", hex(self.win)], capture_output=True, text=True).stdout
        return (int(re.search(r"Absolute upper-left X:\s+(-?\d+)", info).group(1)),
                int(re.search(r"Absolute upper-left Y:\s+(-?\d+)", info).group(1)))

    def drag(self, dx, dy, to_x, to_y):
        """Press at (dx, dy) inside the window and release at (to_x, to_y) on the screen,
        moving in steps. The press is inside the window, so the server gives the window
        the pointer until the release, wherever that is: nothing else is clicked."""
        if active_window() != self.win:
            self.stop()
            raise SystemExit("Neu Edit is not the active window; no drag was sent")
        x, y = self.origin()
        start_x, start_y = x + dx, y + dy
        xtst.XTestFakeMotionEvent(self.d, -1, start_x, start_y, 0)
        xlib.XFlush(self.d)
        time.sleep(0.2)
        xtst.XTestFakeButtonEvent(self.d, 1, True, 0)
        xlib.XFlush(self.d)
        steps = 20
        for step in range(1, steps + 1):
            xtst.XTestFakeMotionEvent(self.d, -1, start_x + (to_x - start_x) * step // steps,
                                      start_y + (to_y - start_y) * step // steps, 0)
            xlib.XFlush(self.d)
            time.sleep(0.03)
        time.sleep(0.2)
        xtst.XTestFakeButtonEvent(self.d, 1, False, 0)
        xlib.XFlush(self.d)
        time.sleep(0.5)

    def row(self, y, x=0, width=1100):
        """Colors of one row of the window's pixels (XWayland reads windows, not the root)."""
        image = xlib.XGetImage(self.d, self.win, x, y, width, 1, 0xFFFFFFFF, 2)  # ZPixmap
        if not image:
            return [None] * width
        try:
            return [xlib.XGetPixel(image, i, 0) & 0xFFFFFF for i in range(width)]
        finally:
            xlib.XDestroyImage(image)

    def pixel(self, x, y):
        return self.row(y, x, 1)[0]

    def last_tab_close_button(self):
        """Where to click the last tab's close button. Each column's color at y=8 (above
        the labels) is its background; the rightmost marks of the tabs below it are that
        button. Tab borders run the full height, so they are not marks. The document's
        controls sit at the bar's right end, past a wide gap: marks after it are not tabs."""
        background = self.row(8)
        marks = sorted({x for y in range(10, 24) for x, color in enumerate(self.row(y)) if color != background[x]})
        right = next((x for x, after in zip(marks, marks[1:]) if after - x > 100), marks[-1])
        marks = [x for x in marks if x <= right]
        button = [x for x in marks if x >= right - 14]
        return (min(button) + max(button)) // 2, 17

    def size(self):
        info = subprocess.run(["xwininfo", "-id", hex(self.win)], capture_output=True, text=True).stdout
        return (int(re.search(r"Width:\s+(\d+)", info).group(1)),
                int(re.search(r"Height:\s+(\d+)", info).group(1)))

    def title_has(self, text):
        return any(text in title for title in window_titles())

    def request_close(self):
        ev = XEvent()
        ev.xclient.type = 33  # ClientMessage
        ev.xclient.window = self.win
        ev.xclient.message_type = xlib.XInternAtom(self.d, b"WM_PROTOCOLS", 0)
        ev.xclient.format = 32
        ev.xclient.data[0] = xlib.XInternAtom(self.d, b"WM_DELETE_WINDOW", 0)
        xlib.XSendEvent(self.d, self.win, 0, 0, ctypes.byref(ev))
        xlib.XFlush(self.d)

    def wait(self, seconds):
        try:
            return self.proc.wait(seconds)
        except subprocess.TimeoutExpired:
            return None

    def stop(self):
        if self.proc is None:  # not started by the checks themselves
            return ""
        if self.proc.poll() is None:
            try:
                os.kill(self.proc.pid, signal.SIGCONT)  # in case a test stopped it
            except ProcessLookupError:
                pass
            self.proc.terminate()
            self.proc.wait(3)
        return self.proc.stderr.read() if self.proc.stderr else ""


def spawn_ne(*args, cwd=None):
    """Start `neuedit` without waiting; it is stopped at the end of the run."""
    proc = subprocess.Popen([BINARY, "--foreground", *map(str, args)], cwd=cwd, env=NE_ENV,
                            stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    App.attach(None, proc, None)
    return proc


def windows_titled(title):
    tree = subprocess.run(["xwininfo", "-root", "-tree"], capture_output=True, text=True).stdout
    return [int(m.group(1), 16) for m in re.finditer(r'(0x[0-9a-f]+) "(.*)":', tree) if m.group(2) == title]


def wait_for(condition, seconds=5.0):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if condition():
            return True
        time.sleep(0.1)
    return condition()


def run_ne(*args, cwd=None):
    """Run `neuedit` as a user does, to its end; return (exit code, seconds)."""
    started = time.monotonic()
    try:
        proc = subprocess.run([BINARY, *map(str, args)], cwd=cwd, env=NE_ENV, capture_output=True, timeout=10)
        return proc.returncode, time.monotonic() - started
    except subprocess.TimeoutExpired:
        return None, time.monotonic() - started


def check(name, ok, detail=""):
    print(f"{'PASS' if ok else 'FAIL'}  {name}" + (f"  ({detail})" if detail and not ok else ""), flush=True)
    return ok


def editing(d, work):
    """Editing, saving and closing, and pages with the keyboard."""
    results = []

    # 1. Edit and save keeps the BOM and CRLF line endings.
    env = work / "bom-crlf.env"
    env.write_bytes(b"\xef\xbb\xbfKEY=\xe5\x80\xa4\r\nOTHER=2\r\n")
    app = App(d, env)
    app.keys("x")
    results.append(check("typing marks the window unsaved", app.title_has("• bom-crlf.env")))
    app.keys("Control_L", "s")
    time.sleep(0.5)
    saved = env.read_bytes()
    results.append(check("save keeps BOM and CRLF", saved == b"\xef\xbb\xbfxKEY=\xe5\x80\xa4\r\nOTHER=2\r\n", repr(saved)))
    results.append(check("saving clears the unsaved mark", not app.title_has("• bom-crlf.env")))
    app.request_close()
    results.append(check("a saved window closes and the app exits", app.wait(5) == 0))
    app.stop()

    # 2. Closing with unsaved edits asks first and leaves the file alone.
    app = App(d, env)
    app.keys("y")
    app.request_close()
    results.append(check("unsaved edits keep the window open", app.wait(2) is None))
    app.stop()
    results.append(check("the file is untouched without saving", env.read_bytes() == saved))

    # 3. A file changed by another program is not overwritten silently.
    app = App(d, env)
    app.keys("z")
    env.write_bytes(b"CHANGED=1\n")
    time.sleep(0.6)
    app.keys("Control_L", "s")
    time.sleep(0.5)
    results.append(check("outside changes are not overwritten", env.read_bytes() == b"CHANGED=1\n"))
    app.stop()

    # 4. Undoing back to the saved text clears the unsaved mark.
    env.write_bytes(b"A=1\n")
    app = App(d, env)
    app.keys("x")
    app.keys("Control_L", "z")
    results.append(check("undo back to the saved text clears the mark", not app.title_has("• bom-crlf.env")))
    app.stop()

    # 5. Shortcuts work after clicking into the page (the WebView has the keyboard).
    page = work / "page.html"
    shutil.copy(FIXTURES / "block-test.html", page)
    app = App(d, page)
    time.sleep(1.0)
    app.click(500, 400)
    app.keys("Control_L", "e")
    app.keys("Control_L", "Home")  # the cursor comes to the text at the page's top
    app.keys("q")
    app.keys("Control_L", "s")
    time.sleep(0.5)
    results.append(check("Ctrl+E and Ctrl+S reach the app from the page", page.read_bytes().startswith(b"q")))
    app.stop()

    # 6. An HTML file opened through a symlink still shows after saving.
    (work / "real").mkdir(exist_ok=True)
    real = work / "real" / "report.html"
    shutil.copy(FIXTURES / "block-test.html", real)
    link = work / "link.html"
    link.unlink(missing_ok=True)
    link.symlink_to(real)
    app = App(d, link)
    time.sleep(1.0)
    app.keys("Control_L", "e")
    app.keys("Control_L", "Home")
    app.keys("q")
    app.keys("Control_L", "s")
    time.sleep(1.0)
    err = app.stop()
    results.append(check("saving through a symlink writes the real file", real.read_bytes().startswith(b"q")))
    # block-test.html itself asks for files that must be refused; only the page matters here.
    reload_refused = "refused neuedit://localhost/link.html" in err
    results.append(check("the preview reloads the file it showed", not reload_refused, err[-400:]))

    # 7. Page scripts cannot open a browser through IPC.
    ipc = work / "ipc.html"
    ipc.write_text(IPC_PAGE, encoding="utf-8")
    app = App(d, ipc)
    time.sleep(1.5)
    err = app.stop()
    ignored = err.count("ignored an IPC message without the page token")
    results.append(check("IPC without the token is ignored", ignored == 2 and "failed to open" not in err, err[-400:]))
    return results


def tabs(d, work):
    """Tabs, windows and prompts."""
    results = []

    # 8. Two files open as two tabs of one window; Ctrl+Tab switches between them.
    a, b = work / "a.env", work / "b.env"
    a.write_bytes(b"A=1\n")
    b.write_bytes(b"B=1\n")
    app = App(d, a, b, title="b.env — Neu Edit")
    app.keys("Control_L", "Tab")
    results.append(check("Ctrl+Tab selects the other tab", app.title_has("a.env — Neu Edit")))
    app.keys("x")
    app.keys("Control_L", "Tab")
    results.append(check("the window title follows the selected tab", app.title_has("b.env — Neu Edit")))
    app.request_close()
    results.append(check("an unsaved tab keeps the window open", app.wait(2) is None))
    results.append(check("the unsaved tab is shown to ask about it", app.title_has("• a.env")))
    app.stop()
    results.append(check("files are untouched without saving", a.read_bytes() == b"A=1\n"))

    # 9. Ctrl+W closes tabs; closing the last one closes the window.
    app = App(d, a, b, title="b.env — Neu Edit")
    app.keys("Control_L", "w")
    results.append(check("Ctrl+W closes the selected tab", app.title_has("a.env — Neu Edit")))
    app.keys("Control_L", "w")
    results.append(check("closing the last tab exits", app.wait(5) == 0))
    app.stop()

    # 10. The same file named twice opens once.
    alias = work / "alias.env"
    alias.unlink(missing_ok=True)
    alias.symlink_to(a)
    app = App(d, a, alias, title="a.env — Neu Edit")
    app.keys("Control_L", "w")
    results.append(check("a file named twice opens one tab", app.wait(5) == 0))
    app.stop()

    # 11. window = "windows" opens a window per file.
    config_home = work / "config"
    (config_home / "neuedit").mkdir(parents=True, exist_ok=True)
    (config_home / "neuedit" / "config.toml").write_text('window = "windows"\n')
    app = App(d, a, b, title="b.env — Neu Edit", env={"XDG_CONFIG_HOME": str(config_home)})
    results.append(check("window = \"windows\" opens a window per file",
                         find_window("a.env — Neu Edit") is not None))
    app.stop()

    # 12. Closing a window with HTML tabs does not abort (WebViews are released first).
    html = work / "block-test.html"
    shutil.copy(FIXTURES / "block-test.html", html)
    second = work / "second.html"
    shutil.copy(FIXTURES / "block-test.html", second)
    app = App(d, html, second, title="second.html — Neu Edit")
    time.sleep(1.5)
    app.keys("Control_L", "Tab")
    time.sleep(0.5)
    app.request_close()
    code = app.wait(5)
    err = app.stop()
    results.append(check("a window with two HTML tabs closes cleanly", code == 0, f"exit {code}: {err[-400:]}"))

    # 13. Closing an HTML tab while the window stays open does not abort either.
    app = App(d, html, a, title="a.env — Neu Edit")
    time.sleep(1.0)
    app.keys("Control_L", "Tab")
    app.keys("Control_L", "w")
    time.sleep(1.0)
    results.append(check("closing an HTML tab keeps the app running", app.wait(1) is None))
    results.append(check("closing an HTML tab selects the other tab", app.title_has("a.env — Neu Edit")))
    app.keys("Control_L", "w")
    code = app.wait(5)
    err = app.stop()
    results.append(check("closing an HTML tab does not abort", code == 0 and "Gdk-ERROR" not in err,
                         f"exit {code}: {err[-400:]}"))

    # 14. A second close request while the first is being asked about is ignored,
    # and Escape cancels: the keyboard still works afterwards.
    app = App(d, a, b, title="b.env — Neu Edit")
    app.keys("x")
    app.request_close()
    time.sleep(0.3)
    app.request_close()
    time.sleep(0.5)
    app.keys("Escape")
    app.keys("Control_L", "Tab")
    results.append(check("after a doubled close and Escape, Ctrl+Tab still works", app.title_has("a.env — Neu Edit")))
    app.stop()

    # 15. Cancelling the close of an unselected HTML tab does not put its page on screen.
    color = work / "color.html"
    color.write_text(COLOR_PAGE, encoding="utf-8")
    app = App(d, a, color, title="color.html — Neu Edit")
    time.sleep(1.0)
    results.append(check("the preview is on screen", app.pixel(300, 300) == RED, repr(app.pixel(300, 300))))
    app.keys("Control_L", "e")
    app.keys("x")
    app.keys("Control_L", "e")
    app.keys("Control_L", "Tab")
    time.sleep(0.3)
    results.append(check("an unselected tab's preview is hidden", OTHER(app.pixel(300, 300), RED)))
    app.click(*app.last_tab_close_button())
    time.sleep(0.5)
    app.keys("Escape")
    time.sleep(0.5)
    results.append(check("cancelling an unselected tab's close keeps its preview hidden",
                         OTHER(app.pixel(300, 300), RED) and app.title_has("a.env — Neu Edit"),
                         repr(app.pixel(300, 300))))
    # The same click asks again; "don't save" closes the tab (a click that missed
    # would leave it, and Left and Return would go to a.env).
    app.click(*app.last_tab_close_button())
    time.sleep(0.5)
    app.keys("Left")  # from "save" to "don't save"
    app.keys("Return")
    time.sleep(0.5)
    app.keys("Control_L", "Tab")
    time.sleep(0.3)
    results.append(check("…and the close button it clicked asks about that tab",
                         app.title_has("a.env — Neu Edit") and OTHER(app.pixel(300, 300), RED)
                         and color.read_text(encoding="utf-8") == COLOR_PAGE,
                         repr(app.pixel(300, 300))))
    app.stop()
    color.write_text(COLOR_PAGE, encoding="utf-8")
    return results


def handing_over(d, work):
    """Files and themes handed to a running `neuedit`."""
    results = []

    a, b = work / "a.env", work / "b.env"
    color = work / "color.html"
    color.write_text(COLOR_PAGE, encoding="utf-8")

    # 17. A second `neuedit` hands its file to the running one (relative to its own folder).
    a.write_bytes(b"A=1\n")
    b.write_bytes(b"B=1\n")
    app = App(d, a)
    code, seconds = run_ne("b.env", cwd=work)
    print(f"      handoff took {seconds * 1000:.0f} ms")
    results.append(check("a second neuedit hands over its file and exits", code == 0 and seconds < 1.0,
                         f"exit {code} after {seconds:.2f}s"))
    time.sleep(0.5)
    results.append(check("the handed-over file opens as a tab", app.title_has("b.env — Neu Edit")))
    app.keys("Control_L", "Tab")
    code, _ = run_ne(b)
    time.sleep(0.5)
    results.append(check("a file already open is selected, not opened again",
                         code == 0 and app.title_has("b.env — Neu Edit")))
    app.keys("Control_L", "w")
    app.keys("Control_L", "w")
    results.append(check("still two tabs: closing both exits", app.wait(5) == 0))
    app.stop()

    # 18. After the serving `neuedit` dies, the next one starts normally.
    app = App(d, a)
    app.proc.kill()
    app.proc.wait(3)
    app.stop()
    app = App(d, b)
    results.append(check("neuedit starts after the previous one was killed", app.proc.poll() is None))
    app.stop()

    # 19. Two `neuedit` started at once share one window: two files, two tabs.
    both = [spawn_ne(path) for path in (a, b)]
    wait_for(lambda: sum(proc.poll() is not None for proc in both) == 1)
    alive = [proc for proc in both if proc.poll() is None]
    exited = [proc.returncode for proc in both if proc.poll() is not None]
    time.sleep(1.0)
    windows = windows_titled("a.env — Neu Edit") + windows_titled("b.env — Neu Edit")
    results.append(check("two neuedit started at once leave one process and one window",
                         len(alive) == 1 and exited == [0] and len(windows) == 1,
                         f"alive {len(alive)}, exited {exited}, windows {len(windows)}"))
    if len(alive) == 1 and len(windows) == 1:
        app = App.attach(d, alive[0], windows[0])
        app.keys("Control_L", "w")
        app.keys("Control_L", "w")
        results.append(check("that window holds both files as tabs", app.wait(5) == 0))
    for proc in both:
        if proc.poll() is None:
            proc.terminate()
            proc.wait(3)

    # 20. The same file started twice at once opens one tab.
    both = [spawn_ne(a) for _ in range(2)]
    wait_for(lambda: sum(proc.poll() is not None for proc in both) == 1)
    alive = [proc for proc in both if proc.poll() is None]
    time.sleep(1.0)
    windows = windows_titled("a.env — Neu Edit")
    results.append(check("the same file started twice at once opens one window",
                         len(alive) == 1 and len(windows) == 1, f"alive {len(alive)}, windows {len(windows)}"))
    if len(alive) == 1 and len(windows) == 1:
        app = App.attach(d, alive[0], windows[0])
        app.keys("Control_L", "w")
        results.append(check("…and one tab", app.wait(5) == 0))
    for proc in both:
        if proc.poll() is None:
            proc.terminate()
            proc.wait(3)

    # 21. A file handed over just as the last window closes stays open, in one window
    # of one process. The sequence: stop the app, ask its window to close, start
    # `neuedit b.env`, resume; with a few timings, as the outcome depends on the order.
    for pause, gap in [(0.1, 0.15), (0.1, 0.05), (0.05, 0.3), (0.2, 0.15), (0.0, 0.0), (0.1, 0.5)]:
        app = App(d, a)
        os.kill(app.proc.pid, signal.SIGSTOP)
        time.sleep(pause)
        app.request_close()
        late = spawn_ne("b.env", cwd=work)
        time.sleep(gap)
        os.kill(app.proc.pid, signal.SIGCONT)
        wait_for(lambda: bool(windows_titled("b.env — Neu Edit")), 8.0)
        time.sleep(1.5)
        windows = windows_titled("b.env — Neu Edit")
        alive = [proc for proc in (app.proc, late) if proc.poll() is None]
        stays = len(windows) == 1 and len(alive) == 1 and late.returncode in (None, 0)
        if stays:
            owner = App.attach(d, alive[0], windows[0])
            # The window must take keys; not getting the focus fails the check.
            stays = activate(d, windows[0])
            if stays:
                owner.keys("Control_L", "w")
                stays = owner.wait(5) == 0
        results.append(check(f"a file handed over while quitting stays open ({pause}s, {gap}s)", stays,
                             f"windows {len(windows)}, alive {len(alive)}, sender {late.returncode}"))
        app.stop()
        late.terminate()
        late.wait(3)

    # 21b. Naming again files that are already open answers quickly: each window is
    # waited for once, however many of its files were named.
    many = []
    for index in range(30):
        path = work / f"many-{index:02}.env"
        path.write_bytes(f"N={index}\n".encode())
        many.append(path)
    app = App(d, *many, title="many-29.env — Neu Edit")
    code, seconds = run_ne(*many)
    results.append(check("naming 30 open files again answers within a second", code == 0 and seconds < 1.0,
                         f"exit {code} after {seconds:.2f}s"))
    app.stop()

    # 22. A running Neu Edit that does not answer: the sender fails, and does not
    # start a second one.
    app = App(d, a)
    os.kill(app.proc.pid, signal.SIGSTOP)
    code, seconds = run_ne("b.env", cwd=work)
    os.kill(app.proc.pid, signal.SIGCONT)
    results.append(check("an unanswered handover fails instead of starting another neuedit",
                         code not in (None, 0), f"exit {code} after {seconds:.1f}s"))
    time.sleep(1.0)
    results.append(check("…so the file opens once, in the running one",
                         len(windows_titled("b.env — Neu Edit")) == 1 and app.proc.poll() is None))
    app.stop()

    # 23. While a prompt is open, a handed-over file does not slip in behind it: the
    # window keeps its tab (and the keyboard stays with the prompt); the file opens in
    # a window of its own.
    a.write_bytes(b"A=1\n")
    b.write_bytes(b"B=1\n")
    app = App(d, a)
    app.keys("x")
    a.write_bytes(b"EXTERNAL=1\n")
    app.keys("Control_L", "s")
    time.sleep(0.5)
    code, _ = run_ne(b)
    time.sleep(0.5)
    results.append(check("a handed-over file does not take the tab behind an open prompt",
                         code == 0 and app.win in windows_titled("• a.env（外部で変更） — Neu Edit")
                         and len(windows_titled("b.env — Neu Edit")) == 1,
                         f"exit {code}"))
    app.stop()
    results.append(check("…and nothing was saved meanwhile",
                         a.read_bytes() == b"EXTERNAL=1\n" and b.read_bytes() == b"B=1\n"))

    # 24b. Switching the theme before any HTML preview exists (GTK not started yet).
    app = App(d, a)
    before = app.pixel(300, 300)
    app.keys("Control_L", "Shift_L", "t")
    time.sleep(0.5)
    results.append(check("switching the theme without an HTML preview works",
                         app.proc.poll() is None and LIGHT(before) and DARK(app.pixel(300, 300)),
                         f"exit {app.proc.poll()}, {before!r} -> {app.pixel(300, 300)!r}"))
    app.stop()

    # 24. --light / --dark given to a later `neuedit` reaches the running one.
    app = App(d, a)
    before = app.pixel(300, 300)
    code, _ = run_ne("--dark", b)
    time.sleep(0.5)
    after = app.pixel(300, 300)
    results.append(check("--dark given to a later neuedit changes the theme",
                         code == 0 and LIGHT(before) and DARK(after), f"{before!r} -> {after!r}"))
    app.stop()

    # 16. Switching the theme from another tab reaches the HTML preview too.
    app = App(d, a, color, title="color.html — Neu Edit")
    time.sleep(1.0)
    app.keys("Control_L", "Tab")
    app.keys("Control_L", "Shift_L", "t")
    app.keys("Control_L", "Tab")
    time.sleep(0.5)
    results.append(check("the preview follows a theme change made in another tab",
                         app.pixel(300, 300) == BLUE, repr(app.pixel(300, 300))))
    app.stop()
    return results


def serving():
    """The processes that are Neu Edit for this run's instance folder."""
    found = []
    for entry in Path("/proc").iterdir():
        try:
            if (entry.name.isdigit() and os.path.samefile(entry / "exe", BINARY)
                    and f"NE_INSTANCE_DIR={INSTANCE_DIR}\0".encode() in (entry / "environ").read_bytes()):
                found.append(int(entry.name))
        except OSError:
            pass  # it has ended, or is someone else's
    return found


def end_serving():
    for pid in serving():
        os.kill(pid, signal.SIGTERM)
    return wait_for(lambda: not serving())


def command(*args, env=None, more=""):
    """Run `neuedit` as a tool does that reads its output to the end; return (exit code,
    seconds, output), with None for the code if it is still there after a while. `more` are
    redirections of a shell's."""
    started = time.monotonic()
    shell = ["bash", "-c", f'exec "$0" "$@" {more}'] if more else []
    proc = subprocess.Popen([*shell, BINARY, *map(str, args)], env=dict(NE_ENV, **(env or {})), stdin=subprocess.DEVNULL,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    try:
        output, code = proc.communicate(timeout=15)[0], proc.returncode
    except subprocess.TimeoutExpired:
        proc.kill()
        end_serving()
        output, code = proc.communicate()[0], None
    return code, time.monotonic() - started, output


def giving_the_terminal_back(d, work):
    """`neuedit` ends once the files are open, and Neu Edit stays."""
    results = []
    title = lambda name: f"{name} — Neu Edit"
    text, page, missing = work / "back.txt", work / "back.html", work / "not-there.txt"
    text.write_text("A\n")
    page.write_text(COLOR_PAGE)

    # 1. The first start, without a file, with one, and with a page: the processes of its
    # WebView must not keep the output open either.
    for name, args, shown in [("without a file", [], BLANK), ("with a file", [text], title("back.txt")),
                              ("with a page", [page], title("back.html"))]:
        code, seconds, output = command(*args)
        stays = wait_for(lambda: len(windows_titled(shown)) == 1) and len(serving()) == 1
        results.append(check(f"the first neuedit {name} ends, and its window stays", code == 0 and stays and not output,
                             f"exit {code} after {seconds:.1f}s, {len(serving())} left, {output!r}"))
        # It holds nothing of the caller's, and is no part of its session.
        pids = serving()
        held = [os.readlink(f"/proc/{pid}/fd/{fd}") for pid in pids for fd in range(3)]
        results.append(check("…it holds none of the caller's input and output", held == ["/dev/null"] * 3, f"{held}"))
        results.append(check("…and is in a session of its own", pids and os.getsid(pids[0]) == pids[0]))
        if args == [page]:
            app = App.attach(d, None, find_window(shown))
            results.append(check("…and the page is drawn", wait_for(lambda: 0xFF0000 in app.row(300))))
        # 2. A later one hands its file over.
        code, seconds, output = command(text)
        results.append(check("a later one hands its file over", code == 0 and serving() == pids and not output
                             and wait_for(lambda: len(windows_titled(title("back.txt"))) == 1), f"exit {code}, {output!r}"))
        results.append(check("…and it ends when told to", end_serving()))

    # The output open under other numbers too, as wrappers of commands leave it.
    code, seconds, output = command(page, more="3>&1 9>&2")
    results.append(check("a caller with its output open twice does not wait either", code == 0 and not output
                         and wait_for(lambda: len(windows_titled(title("back.html"))) == 1) and len(serving()) == 1,
                         f"exit {code} after {seconds:.1f}s, {output!r}"))
    end_serving()

    # 3. Several at once: one Neu Edit with all the files, and all of them end.
    many = [work / f"at-once-{index}.txt" for index in range(4)]
    for path in many:
        path.write_text("x\n")
    procs = [subprocess.Popen([BINARY, str(path)], env=NE_ENV, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
             for path in many]
    codes = [proc.wait(20) for proc in procs]
    results.append(check("four started at once all end, and leave one Neu Edit", codes == [0] * 4 and len(serving()) == 1
                         and len(window_titles()) == 1, f"{codes}, {len(serving())} left, {window_titles()}"))
    app = App.attach(d, None, find_window(next(iter(window_titles()))))
    seen = set(window_titles())
    for _ in many:
        activate(d, app.win)
        app.keys("Control_L", "Tab")
        time.sleep(0.3)
        seen |= window_titles()
    results.append(check("…with a tab for each file", seen == {title(path.name) for path in many}, f"{seen}"))
    end_serving()

    # 4. A file that cannot be read is told, first or later; the others open.
    for name in ("the first", "a later"):
        code, _, output = command(missing, text)
        results.append(check(f"{name} neuedit tells which file it could not open",
                             code == 1 and f"{missing}（ファイルまたはフォルダーが見つかりません）" in output and str(text) not in output
                             and len(output.splitlines()) == 1 and len(serving()) == 1, f"exit {code}, {output!r}"))
    results.append(check("…and the others are open", len(window_titles()) == 1))
    missing.write_text("now it is\n")
    code, _, output = command(missing)
    results.append(check("naming it again once it is there opens it", code == 0 and not output
                         and wait_for(lambda: windows_titled(title("not-there.txt"))), f"exit {code}, {output!r}"))
    end_serving()
    code, _, output = command("--waitt")
    results.append(check("an option that is not there is an error of its own", code == 2 and "--waitt" in output
                         and not serving(), f"exit {code}, {output!r}"))

    # A name does not act on the terminal, whether it is the file's or that of one it leads to.
    odd, nowhere, link = work / "odd\n\x1b[31m.json", work / "nowhere\n\x1b[31m.txt", work / "leads-away.html"
    odd.write_text("{}\n")
    link.symlink_to(odd)
    for start in ("the first", "a later"):
        code, _, output = command(nowhere, link)
        results.append(check(f"{start} neuedit tells odd names in plain characters", code == 1
                             and len(output.splitlines()) == 2 and "\x1b" not in output
                             and "nowhere\ufffd\ufffd[31m.txt" in output and "odd\ufffd\ufffd[31m.json" in output,
                             f"exit {code}, {output!r}"))
    end_serving()

    # 5. Without a display it fails, and says so.
    code, seconds, output = command(text, env={"DISPLAY": ":987"})
    results.append(check("without a display it fails in time, and leaves nothing", code == 1 and output.strip()
                         and seconds < 10 and not serving(), f"exit {code} after {seconds:.1f}s, {output!r}"))

    # 6. The terminal closes: unsaved edits stay.
    master, slave = os.openpty()
    shell = subprocess.Popen(["bash", "-c", '"$0" "$1"; echo back; sleep 60', BINARY, str(text)], env=NE_ENV,
                             stdin=slave, stdout=slave, stderr=slave, start_new_session=True,
                             preexec_fn=lambda: fcntl.ioctl(0, termios.TIOCSCTTY, 0))
    os.close(slave)
    wait_for(lambda: windows_titled(title("back.txt")), 10.0)
    time.sleep(1.0)
    app = App.attach(d, None, find_window(title("back.txt")))
    activate(d, app.win)
    app.keys("x")
    dirty = f"• {title('back.txt')}"
    results.append(check("it can be edited while the terminal is there", wait_for(lambda: windows_titled(dirty))))
    os.close(master)  # the kernel ends what the terminal's session has in the foreground
    shell.wait(5)
    os.killpg(shell.pid, signal.SIGKILL) if shell.poll() is None else None
    time.sleep(1.0)
    results.append(check("unsaved edits stay when the terminal is closed", bool(windows_titled(dirty)) and len(serving()) == 1))
    end_serving()

    # 7. In the foreground it stays with the caller, and tells the same.
    app = App(d, text)
    results.append(check("--foreground stays until the window is closed", app.proc.poll() is None))
    app.request_close()
    results.append(check("…and then ends", app.wait(5) == 0))
    app.stop()
    gone = work / "gone.txt"
    app = App(d, gone, text, title=title("back.txt"))
    app.request_close()
    results.append(check("…with 1 if a file it was started with could not be read", app.wait(5) == 1))
    results.append(check("…which it has told", str(gone) in app.stop()))
    return results


def quitting(d, work):
    """Quitting (Ctrl+Q, Cmd+Q on macOS): all windows close, or none does."""
    results = []
    a, b, c = work / "quit-a.env", work / "quit-b.env", work / "quit-c.env"
    title_a, title_b = "quit-a.env — Neu Edit", "quit-b.env — Neu Edit"

    def two_windows(edit_a=False, edit_b=False):
        """A window with each file; b's is the active one."""
        a.write_bytes(b"A=1\n")
        b.write_bytes(b"B=1\n")
        app = App(d, a, b, title=title_b)
        app.keys("Control_L", "Shift_L", "n")
        second = new_window(d, app, title_b)
        first = App.attach(d, app.proc, app.win)
        if not second or windows_titled(title_a) != [first.win]:
            raise SystemExit(f"the tab did not move into a window of its own: {window_titles()}")
        if edit_a:
            activate(d, first.win)
            first.keys("x")
        activate(d, second.win)
        if edit_b:
            second.keys("y")
        return app, first, second

    def quit_from(window):
        window.keys("Control_L", "q")
        time.sleep(0.5)

    def answer(window, *keys):
        """Answer the question `window` came to the front with."""
        front = wait_for(lambda: active_window() == window.win, 3.0)
        time.sleep(0.3)
        if front:
            for key in keys:
                window.keys(key)
            time.sleep(0.3)
        return front

    # The question opens on "save"; Tab goes to "cancel", and once more to "do not save".
    SAVE, CANCEL, DROP = ("Return",), ("Escape",), ("Tab", "Tab", "Return")

    # Without unsaved edits, a window with a page among them.
    page = work / "quit.html"
    page.write_text(GREEN_PAGE, encoding="utf-8")
    a.write_bytes(b"A=1\n")
    app = App(d, a, page, title="quit.html — Neu Edit")
    app.keys("Control_L", "Shift_L", "n")
    new_window(d, app, "quit.html — Neu Edit")
    time.sleep(1.0)
    window = App.attach(d, app.proc, find_window(title_a))
    activate(d, window.win)
    quit_from(window)
    results.append(check("quitting closes every window and ends the app", app.wait(5) == 0))
    app.stop()

    # One question at a time, however often quitting is asked for; cancel keeps everything.
    app, first, second = two_windows(edit_b=True)
    quit_from(second)
    second.keys("Control_L", "q")
    stays = answer(second, *CANCEL) and app.wait(1) is None
    results.append(check("cancel keeps every window", stays and first.title_has(title_a) and second.title_has("• quit-b.env")))
    second.keys("z")
    results.append(check("no other question was behind it, and the edits are still there",
                         b.read_bytes() == b"B=1\n" and active_window() == second.win))
    quit_from(second)
    answer(second, *SAVE)
    results.append(check("saving on the way out saves, and quits", app.wait(5) == 0 and b.read_bytes() == b"yzB=1\n",
                         repr(b.read_bytes())))
    app.stop()

    # Cancelling at the second window gives back what was to be dropped in the first.
    app, first, second = two_windows(edit_a=True, edit_b=True)
    quit_from(second)
    asked = answer(second, *DROP) and answer(first, *CANCEL)
    stays = app.wait(1) is None and first.title_has("• quit-a.env") and second.title_has("• quit-b.env")
    activate(d, second.win)
    second.keys("Control_L", "s")
    time.sleep(0.5)
    results.append(check("cancel at the second window keeps the edits dropped in the first",
                         asked and stays and b.read_bytes() == b"yB=1\n", f"{asked} {stays} {b.read_bytes()!r}"))
    app.stop()

    # Each window's answer is for its own file.
    app, first, second = two_windows(edit_a=True, edit_b=True)
    quit_from(second)
    asked = answer(second, *DROP) and answer(first, *SAVE)
    results.append(check("each answer is for its own file", asked and app.wait(5) == 0
                         and (a.read_bytes(), b.read_bytes()) == (b"xA=1\n", b"B=1\n"),
                         f"{asked} {a.read_bytes()!r} {b.read_bytes()!r}"))
    app.stop()

    # What was typed after the answer was not part of it.
    app, first, second = two_windows(edit_a=True, edit_b=True)
    quit_from(second)
    asked = answer(second, *DROP) and wait_for(lambda: active_window() == first.win, 3.0)
    activate(d, second.win)
    second.keys("w")
    activate(d, first.win)
    asked = asked and answer(first, *DROP)
    again = answer(second) and app.wait(1) is None
    if again:
        answer(second, *SAVE)
    results.append(check("edits made after the answer are asked about again", asked and again and app.wait(5) == 0
                         and b.read_bytes() == b"ywB=1\n", f"{asked} {again} {b.read_bytes()!r}"))
    app.stop()

    # Files still come in while a window asks, and are not closed unasked.
    c.write_bytes(b"C=1\n")
    app, first, second = two_windows(edit_b=True)
    quit_from(second)
    came = subprocess.run([BINARY, str(c)], env=NE_ENV, stdin=subprocess.DEVNULL, capture_output=True, timeout=20)
    third = wait_for(lambda: app.title_has("quit-c.env"), 3.0)
    activate(d, second.win)
    answer(second, *SAVE)
    results.append(check("another neuedit is served while a window asks", came.returncode == 0 and third and app.wait(5) == 0,
                         f"{came.returncode} {came.stderr!r} {third}"))
    app.stop()

    # What cannot be saved keeps all windows.
    app, first, second = two_windows(edit_b=True)
    b.unlink()
    b.mkdir()
    quit_from(second)
    answer(second, *SAVE)
    stays = app.wait(1.5) is None and first.title_has(title_a) and first.title_has("quit-b.env")
    results.append(check("what cannot be saved keeps every window", stays))
    app.stop()
    b.rmdir()
    return results


def descendants(pid):
    """The processes that `pid` started, and those they did, by name."""
    parents, names = {}, {}
    for entry in Path("/proc").iterdir():
        try:
            if entry.name.isdigit():
                name, rest = (entry / "stat").read_text().split("(", 1)[1].rsplit(")", 1)
                parents[int(entry.name)], names[int(entry.name)] = int(rest.split()[1]), name
        except (OSError, IndexError):
            pass  # it has ended
    found = [pid]
    for one in found:
        found += [child for child, parent in parents.items() if parent == one]
    return sorted(names[one] for one in found[1:])


def held(pid):
    """What `pid` holds: memory in MB, watched files and folders, threads, and its processes."""
    status = Path(f"/proc/{pid}/status").read_text()
    watches = 0
    for info in Path(f"/proc/{pid}/fdinfo").iterdir():
        try:
            watches += info.read_text().count("inotify wd:")
        except OSError:
            pass  # closed meanwhile
    number = lambda name: int(re.search(rf"^{name}:\s+(\d+)", status, re.M).group(1))
    return {"MB": number("RssAnon") // 1024, "watches": watches, "threads": number("Threads"),
            "processes": descendants(pid)}


def staying(d, work):
    """Neu Edit without a window, as it stays on macOS (`NE_STAYS` makes it do so here)."""
    results = []
    title = lambda name: f"{name} — Neu Edit"
    # With one pool, the memory that glibc keeps for later is small beside that of a document.
    stays = {"NE_STAYS": "1", "MALLOC_ARENA_MAX": "1"}
    folders = [work / f"stay-{name}" for name in ("text", "page", "big")]
    for folder in folders:
        folder.mkdir()  # one watch each
    text, page, big = (folder / name for folder, name in zip(folders, ("stay.txt", "stay.html", "stay-big.md")))
    text.write_text("A\n")
    page.write_text(COLOR_PAGE)
    big.write_text("".join(f"## 見出し {n}\n\n本文の **段落** {n}。\n\n```rust\nlet x = {n};\n```\n\n" for n in range(3000)),
                   encoding="utf-8")

    def close_all():
        for name in (*(path.name for path in (text, page, big)), None):
            win = find_window(title(name) if name else BLANK)
            if win:
                App.attach(d, None, win).request_close()
        return wait_for(lambda: not window_titles())

    code, _, output = command(text, env=stays)
    pids = serving()
    closed = close_all()
    time.sleep(1)
    results.append(check("it stays when the last window closes", code == 0 and closed and len(pids) == 1 and serving() == pids,
                         f"exit {code}, {output!r}, {pids}, {serving()}"))
    before = held(pids[0])
    code, seconds, output = command(text)
    results.append(check("a file then opens in a new window of the same Neu Edit", code == 0 and serving() == pids
                         and wait_for(lambda: window_titles() == {title("stay.txt")}), f"exit {code}, {output!r}, {window_titles()}"))
    close_all()
    code, seconds, output = command()
    results.append(check("without a file, a window without one opens", code == 0 and serving() == pids
                         and wait_for(lambda: window_titles() == {BLANK}), f"exit {code}, {output!r}, {window_titles()}"))
    close_all()

    # What the windows held is let go. What the first round leaves is loaded once: the
    # grammars of the colors, and a watch that GTK's input method keeps once there was a page.
    rounds, full = [], None
    for _ in range(5):
        for path in (big, page, text):
            command(path)
        time.sleep(1.5)
        full = held(pids[0])
        close_all()
        time.sleep(1.5)
        rounds.append(held(pids[0]))
    first, last = rounds[0], rounds[-1]
    print(f"      after a small file: {before}\n      with three files: {full}")
    for number, one in enumerate(rounds, 1):
        print(f"      closed, round {number}: {one}")
    results.append(check("no file is watched any more", last["watches"] == first["watches"] <= full["watches"] - 3))
    pages = lambda one: sum("WebKitWebProces" in name for name in one["processes"])
    results.append(check("no page's process is left", pages(full) > 0 and pages(last) == 0, f"{full}, {last}"))
    results.append(check("no threads are gathered", last["threads"] <= first["threads"] + 2))
    results.append(check("no document's memory is gathered", last["MB"] - first["MB"] < 30 * (len(rounds) - 1),
                         [one["MB"] for one in rounds]))
    results.append(check("it ends when told to", end_serving()))

    # The caller in the foreground waits for the last window, and a start without one ends.
    app = App(d, text, env=stays)
    app.request_close()
    results.append(check("in the foreground it ends with the last window", app.wait(5) == 0))
    app.stop()
    code, _, output = command(text, env=dict(stays, DISPLAY=":nobody"))
    results.append(check("a start that gets no window ends", code == 1 and output and not serving(), f"exit {code}, {output!r}"))
    return results


class SelectionEvent(ctypes.Structure):
    _fields_ = [("type", ctypes.c_int), ("serial", ctypes.c_ulong), ("send_event", ctypes.c_int),
                ("display", ctypes.c_void_p), ("requestor", ctypes.c_ulong), ("selection", ctypes.c_ulong),
                ("target", ctypes.c_ulong), ("property", ctypes.c_ulong), ("time", ctypes.c_ulong)]


def clipboard(d, target):
    """What another program gets that asks for the clipboard as `target`: the names of the
    formats for TARGETS, else bytes. None if it is refused."""
    atom = lambda name: xlib.XInternAtom(d, name.encode(), 0)
    win = xlib.XCreateSimpleWindow(d, xlib.XDefaultRootWindow(d), 0, 0, 1, 1, 0, 0, 0)
    event = (ctypes.c_long * 24)()
    kind, size, count, left, data = ctypes.c_ulong(), ctypes.c_int(), ctypes.c_ulong(), ctypes.c_ulong(), ctypes.c_void_p()
    try:
        xlib.XConvertSelection(d, atom("CLIPBOARD"), atom(target), atom("NE_SMOKE"), win, 0)
        xlib.XFlush(d)
        if not wait_for(lambda: xlib.XCheckTypedWindowEvent(d, win, 31, event), 2.0):  # SelectionNotify
            return None
        if not SelectionEvent.from_buffer(event).property:
            return None
        xlib.XGetWindowProperty(d, win, atom("NE_SMOKE"), 0, 1 << 16, 0, 0, *map(
            ctypes.byref, (kind, size, count, left, data)))
        if size.value == 8:
            return ctypes.string_at(data, count.value)
        names = []
        for one in (ctypes.c_ulong * count.value).from_address(data.value):
            name = xlib.XGetAtomName(d, one)
            names.append(ctypes.string_at(name).decode())
            xlib.XFree(name)
        return names
    finally:
        if data.value:
            xlib.XFree(data)
        xlib.XDestroyWindow(d, win)


def copying_for_others(d, work):
    """Copied text comes in every format that Neu Edit offers it in: browsers do not take the
    one that most editors do."""
    text = "日本語 and text\n\tindented\n"
    document = work / "copied.txt"
    document.write_text(text)
    app = App(d, document)
    app.keys("Control_L", "a")
    app.keys("Control_L", "c")
    wait_for(lambda: clipboard(d, "TARGETS"))
    offered = clipboard(d, "TARGETS") or []
    results = [check("copied text is offered as UTF-8 text", {"UTF8_STRING", "text/plain;charset=utf-8"} <= set(offered), offered)]
    for name in offered:
        if name not in ("TARGETS", "SAVE_TARGETS"):
            got = clipboard(d, name)
            results.append(check(f"copied text comes as {name}", got == text.encode(), repr(got)))
    app.stop()
    return results


# A field that takes the keyboard. The page is red, and green once `ab` was typed there.
FIELD_PAGE = """<!doctype html><meta charset="utf-8"><style>
html, body { margin: 0; height: 100%; background: #ff0000; } textarea { margin: 100px 40px; width: 300px; height: 60px; }
</style><textarea oninput="if (this.value == 'ab') document.body.style.background = '#00ff00'"></textarea>"""
# Where the menu's button is, from the right end of the window.
MENU_BUTTON = 20


def app_menu(d, work):
    """The menu at the end of the tab bar, by keys and by mouse, over text and over a page."""
    results = []
    text = work / "menu.env"

    def saved(app):
        app.keys("Control_L", "s")
        time.sleep(0.4)
        return text.read_bytes()

    def press(app, *keys):
        for key in keys:
            app.keys(key)
        time.sleep(0.3)

    def button(app):
        app.click(app.size()[0] - MENU_BUTTON, 17)

    # Its items: new, open, save, save as, edit >, view >, tabs >, settings, about, quit.
    edit, view = ("Down",) * 5, ("Down",) * 6
    text.write_bytes(b"A=1\n")
    app = App(d, text)
    app.keys("x")
    press(app, "F10", *edit, "Right", "Return")
    results.append(check("undo from the menu, by keys alone", saved(app) == b"A=1\n", text.read_bytes()))
    app.keys("y")
    results.append(check("the text has the keyboard again", saved(app) == b"yA=1\n", text.read_bytes()))
    press(app, "F10", "Escape", "1", "F10", "F10", "2")
    results.append(check("Escape and F10 close it, and nothing typed is lost", saved(app) == b"y12A=1\n", text.read_bytes()))
    press(app, "F10", *edit, "Left", "Return")
    results.append(check("the left key goes into a menu that opens to the left, too", saved(app) != b"y12A=1\n", text.read_bytes()))

    text.write_bytes(b"A=1\n")
    time.sleep(1.0)
    app.keys("Control_L", "Home")
    app.keys("x")
    button(app)
    press(app, *edit, "Right", "Return")
    results.append(check("opened with the mouse, it is for the text too", saved(app) == b"A=1\n", text.read_bytes()))
    button(app)
    button(app)
    app.keys("z")
    results.append(check("a second click closes it", saved(app) == b"zA=1\n", text.read_bytes()))
    button(app)
    app.click(400, 400)
    app.keys("Control_L", "Home")
    app.keys("w")
    results.append(check("a click elsewhere closes it", saved(app) == b"wzA=1\n", text.read_bytes()))

    press(app, "F10", "Up", "Up", "Return")
    ground = lambda: any(0x41325D in app.row(y) for y in range(200, app.size()[1] - 200, 8))
    results.append(check("it has the app's icon", wait_for(ground, 3.0)))
    app.keys("q")
    press(app, "F10", "Return")
    app.keys("v")
    results.append(check("what this Neu Edit is, is shown, and closed by Enter", saved(app) == b"wvzA=1\n", text.read_bytes()))
    app.keys("u")
    app.keys("Control_L", "w")
    time.sleep(0.5)
    press(app, "F10", "Escape")
    app.keys("t")
    results.append(check("it does not open over a question", saved(app) == b"wvutzA=1\n", text.read_bytes()))
    app.stop()

    app = App(d, text)
    press(app, "F10", "Up", "Return")
    results.append(check("quitting is the last item", app.wait(5) == 0, app.proc.returncode))
    app.stop()

    note = work / "menu.md"
    note.write_text("note\n")
    app = App(d, note)
    press(app, "F10", *view, "Right", "Return")
    app.keys("s")
    app.keys("Control_L", "s")
    time.sleep(0.4)
    results.append(check("the source is shown from the menu", note.read_text() == "snote\n", note.read_text()))
    app.stop()

    page = work / "menu.html"
    page.write_text(FIELD_PAGE)
    app = App(d, page)
    red = wait_for(lambda: app.pixel(500, 600) == RED)
    app.click(150, 160)
    app.keys("a")
    app.keys("F10")
    still = app.pixel(500, 600)
    app.keys("Escape")
    app.keys("b")
    results.append(check("over a page it leaves the page on the screen, and gives its field the keyboard back",
                         red and still == RED and wait_for(lambda: app.pixel(500, 600) == GREEN),
                         f"{red} {still} {app.pixel(500, 600)}"))
    app.click(150, 160)
    app.keys("Control_L", "q")
    results.append(check("Ctrl+Q quits from a page", app.wait(5) == 0, app.proc.returncode))
    app.stop()
    return results


def png(width, height, color, clear=False):
    """A PNG: its left half in `color`, its right half in the opposite one, or clear."""
    left = color.to_bytes(3, "big") + b"\xff"
    right = b"\0" * 4 if clear else (0xFFFFFF - color).to_bytes(3, "big") + b"\xff"
    row = b"\0" + left * (width // 2) + right * (width - width // 2)
    chunk = lambda kind, data: (len(data).to_bytes(4, "big") + kind + data
                                + zlib.crc32(kind + data).to_bytes(4, "big"))
    header = width.to_bytes(4, "big") + height.to_bytes(4, "big") + bytes([8, 6, 0, 0, 0])
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
            + chunk(b"IDAT", zlib.compress(row * height, 1)) + chunk(b"IEND", b""))


def pictures(d, work):
    """Pictures on their own: shown, zoomed, followed on disk, never written, and let go of."""
    results = []
    title = lambda name: f"{name} — Neu Edit"
    path = work / "picture.png"
    left, right = (300, 420), (800, 420)
    shows = lambda app, at, color: wait_for(lambda: app.pixel(*at) == color)

    # Seen, and never written: a picture has no text that could be saved in its place.
    first = png(2000, 1000, RED)
    path.write_bytes(first)
    app = App(d, path)
    results.append(check("a picture is shown whole", shows(app, left, RED) and shows(app, right, 0x00FFFF)))
    for keys in (("x",), ("Control_L", "v"), ("Control_L", "e"), ("y",), ("Control_L", "s")):
        app.keys(*keys)
    results.append(check("keys and saving leave its file alone",
                         path.read_bytes() == first and app.title_has(title("picture.png"))))

    # Its own size: the middle is in the window, and dragging it moves it.
    app.keys("Control_L", "1")
    app.drag(300, 400, app.origin()[0] + 900, app.origin()[1] + 400)
    results.append(check("at its own size it is moved by dragging", shows(app, right, RED)))
    app.keys("Control_L", "0")
    results.append(check("Ctrl+0 fits it into the window again", shows(app, right, 0x00FFFF)))

    # Another program writes it.
    path.write_bytes(png(2000, 1000, BLUE))
    results.append(check("a picture changed at the same path is shown", shows(app, left, BLUE)
                         and not app.title_has("外部")))
    # As large and as old as the one before: a tool that copies may keep the time.
    as_large = max(len(png(2000, 1000, color)) for color in (RED, BLUE))
    path.write_bytes(png(2000, 1000, RED).ljust(as_large, b"\0"))
    shown = shows(app, left, RED)
    held = path.stat()
    path.write_bytes(png(2000, 1000, BLUE).ljust(as_large, b"\0"))
    os.utime(path, ns=(held.st_atime_ns, held.st_mtime_ns))
    results.append(check("a picture written over with the same size and time is shown",
                         shown and path.stat().st_size == held.st_size and shows(app, left, BLUE)))
    path.write_bytes(png(2000, 1000, GREEN)[:200])
    marked = wait_for(lambda: app.title_has("外部で変更"))
    results.append(check("while it cannot be read, the one before stays, marked",
                         marked and app.pixel(*left) == BLUE))
    path.write_bytes(png(1000, 2000, GREEN))
    results.append(check("a mended one is shown, and the mark goes", shows(app, (500, 420), GREEN)
                         and wait_for(lambda: not app.title_has("外部"))))
    path.unlink()
    gone = wait_for(lambda: app.title_has("削除済み"))
    app.keys("Control_L", "s")
    time.sleep(0.5)
    results.append(check("a deleted one stays on the screen, and saving does not make it again",
                         gone and app.pixel(500, 420) == GREEN and not path.exists()))
    path.write_bytes(first)
    results.append(check("made again, it is shown", shows(app, left, RED)))
    app.stop()

    # Broken from the start, and mended.
    path.write_bytes(first[:200])
    app = App(d, path)
    ground = app.pixel(*left)
    path.write_bytes(first)
    results.append(check("one that was broken when it was opened is shown once it is mended",
                         ground != RED and shows(app, left, RED)))
    app.stop()

    # The buttons over it, for those who do not know the keys. `edge` is above a picture that
    # fits, and in one that is a step larger.
    path.write_bytes(first)
    app = App(d, path)
    edge, bar = (300, 120), 761
    shows(app, left, RED)
    seen = []
    for x, inside in ((555, True), (471, False), (593, True), (627, False)):
        app.click(x, bar)
        seen.append(wait_for(lambda: (app.pixel(*edge) == RED) == inside))
    results.append(check("a click zooms in, zooms out, shows its own size, and fits it", all(seen), str(seen)))
    there = len(set(app.row(bar, 440, 220))) > 1
    xtst.XTestFakeMotionEvent(app.d, -1, app.origin()[0] + 300, app.origin()[1] + 400, 0)
    xlib.XFlush(app.d)
    results.append(check("the buttons go when the pointer rests",
                         there and wait_for(lambda: len(set(app.row(bar, 440, 220))) == 1, 6)))
    app.stop()

    # One that moves.
    app = App(d, FIXTURES / "pictures" / "moving.gif")
    colors = set()
    until = time.monotonic() + 4
    while time.monotonic() < until and len(colors) < 3:
        colors.add(app.pixel(550, 425))
        time.sleep(0.05)
    results.append(check("a moving picture plays", len(colors) > 1, str(colors)))
    app.stop()

    # Named like a picture, but text.
    path.write_text("version https://git-lfs.github.com/spec/v1\n")
    app = App(d, path)
    app.keys("z")
    app.keys("Control_L", "s")
    results.append(check("text named like a picture is edited as text",
                         wait_for(lambda: path.read_text().startswith("zversion")), path.read_text()))
    app.stop()

    # Text that starts as pictures do.
    marked = work / "marked.md"
    marked.write_text("GIF89a is the header used by GIF files.\n")
    app = App(d, marked)
    app.keys("Control_L", "e")
    app.keys("z")
    app.keys("Control_L", "s")
    results.append(check("text that starts like a picture is edited as text",
                         wait_for(lambda: marked.read_text().startswith("zGIF89a")), marked.read_text()))
    app.stop()

    # In tabs: one that changes while it is hidden, and one that moves into a window.
    other = work / "other.png"
    path.write_bytes(first)
    other.write_bytes(png(2000, 1000, GREEN))
    app = App(d, path, other, title=title("other.png"))
    shown = shows(app, left, GREEN)
    path.write_bytes(png(2000, 1000, BLUE))
    time.sleep(0.6)
    app.keys("Control_L", "Tab")
    results.append(check("one that changed while hidden is shown as it is now", shown and shows(app, left, BLUE)))
    app.keys("Control_L", "Shift_L", "n")
    moved = wait_for(lambda: find_window(title("other.png")) and find_window(title("picture.png")))
    window = App.attach(d, None, find_window(title("picture.png")))
    here = moved and shows(window, left, BLUE)
    path.write_bytes(first)
    results.append(check("a picture moves into a window of its own, and is followed there",
                         here and shows(window, left, RED)))
    app.stop()
    results += many_pictures(d, work)
    return results


def many_pictures(d, work):
    """Pictures take about 64 MB each here: not all may stay, and none once it is closed."""
    results = []
    title = lambda name: f"{name} — Neu Edit"
    note = work / "note.txt"
    note.write_text("note\n")
    names = [work / f"large{index}.png" for index in range(8)]
    for index, name in enumerate(names):
        name.write_bytes(png(4000, 3000, 0x100000 * (index + 1)))
    app = App(d, note, title=title("note.txt"))
    taken = lambda: int(re.search(r"RssAnon:\s+(\d+)", Path(f"/proc/{app.proc.pid}/status").read_text())[1]) // 1024
    before = taken()
    run_ne(*names)
    seen = 0
    for index in [7, 0, 1, 2, 3, 4, 5, 6, 7]:
        if index != 7 or seen:
            app.keys("Control_L", "Tab")
            if index == 0:  # the note is between the last picture and the first
                app.keys("Control_L", "Tab")
        seen += wait_for(lambda: app.pixel(300, 420) == 0x100000 * (index + 1))
    settled = wait_for(lambda: taken() - before < 450)
    all_open = taken()
    results.append(check("each of many large pictures is shown when its tab is selected", seen == 9, seen))
    # 8 would take over 500 MB. What the hidden display draws with counts too.
    results.append(check("together they stay within a limit", settled, f"{before} -> {all_open} MB"))
    for _ in names:
        app.keys("Control_L", "w")
    left = wait_for(lambda: app.title_has(title("note.txt")))
    results.append(check("closed ones take no memory", left and wait_for(lambda: taken() - before < 60),
                         f"{before} -> {all_open} -> {taken()} MB"))
    app.stop()
    return results


def closing_long_texts(d, work):
    """Long Markdown files, opened and closed again and again."""
    note, long = work / "note.txt", work / "long.md"
    note.write_text("note\n")
    long.write_text("".join(f"## 見出し {n}\n\n本文の **段落** {n}。\n\n" for n in range(3000)))
    app = App(d, note)
    taken = lambda: int(re.search(r"RssAnon:\s+(\d+)", Path(f"/proc/{app.proc.pid}/status").read_text())[1]) // 1024
    series = [taken()]
    for _ in range(8):
        run_ne(long)
        opened = wait_for(lambda: app.title_has("long.md"))
        time.sleep(0.8)
        app.keys("Control_L", "w")
        closed = wait_for(lambda: app.title_has("note.txt"))
        series.append(taken() if opened and closed else None)
    # A second later it is given back: some 120 MB stay, where it used to be over 300.
    settled = None not in series and wait_for(lambda: taken() < 200, 5)
    series.append(taken())
    app.stop()
    return [check("closed long texts do not add up in memory", settled, series)]


def svg(body, width=600, height=400):
    return f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}">{body}</svg>\n'


def drawings(d, work):
    """SVGs: shown by WebKit, zoomed, edited in their source, and kept from everything else."""
    results = []
    path = work / "drawing.svg"
    plain = lambda color, more="": svg(f'<rect width="600" height="400" fill="#{color:06x}"/>{more}')
    middle, edge = (450, 420), (170, 420)
    shows = lambda app, at, color: wait_for(lambda: app.pixel(*at) == color)

    # The second rule is for no element there is, until its first letter is deleted.
    styled = svg('<rect width="600" height="400"/><style>rect { fill: #ff0000 }\nx rect { fill: #0000ff }</style>')
    edited = styled.replace("\nx rect", "\n rect")
    path.write_text(styled)
    app = App(d, path)
    results.append(check("an SVG is shown", shows(app, middle, RED)))
    room = app.pixel(20, 420)
    results.append(check("with room around it", room != RED, hex(room)))
    for _ in range(4):
        app.keys("Control_L", "plus")
    results.append(check("Ctrl++ makes it larger", shows(app, (20, 420), RED)))

    # Its source, and what was changed there but not saved. The zoom stays.
    app.keys("Control_L", "e")
    source = wait_for(lambda: app.pixel(450, 420) != RED)
    app.keys("Down")
    app.keys("Home")
    app.keys("Delete")
    app.keys("Control_L", "e")
    results.append(check("what is not saved yet is shown", source and shows(app, middle, BLUE)))
    results.append(check("the zoom is kept meanwhile", shows(app, (20, 420), BLUE)))
    results.append(check("and the file is as it was", path.read_text() == styled))
    app.keys("Control_L", "0")
    results.append(check("Ctrl+0 fits it again", shows(app, (20, 420), room)))
    app.keys("Control_L", "e")
    app.keys("Control_L", "z")
    app.keys("Control_L", "e")
    undone = shows(app, middle, RED)
    app.keys("Control_L", "e")
    app.keys("Control_L", "y")
    app.keys("Control_L", "e")
    results.append(check("undoing and redoing an edit show", undone and shows(app, middle, BLUE), undone))
    app.keys("Control_L", "s")
    results.append(check("it is saved from the view", wait_for(lambda: path.read_text() == edited)))

    # Another program writes it.
    path.write_text(plain(GREEN))
    results.append(check("a change by another program is shown", shows(app, middle, GREEN)))
    path.write_text(plain(RED)[:-20])
    time.sleep(1.0)
    results.append(check("with a mistake in it, the one before stays", app.pixel(*middle) == GREEN))
    app.keys("Control_L", "e")
    results.append(check("and its source can be edited", wait_for(lambda: app.pixel(*middle) != GREEN)))
    app.keys("Control_L", "e")
    path.write_text(plain(RED))
    results.append(check("mended, it is shown", shows(app, middle, RED)))
    app.stop()

    # Another program changes it under unsaved edits: they are still shown, and saving asks.
    path.write_text(styled)
    app = App(d, path)
    app.keys("Control_L", "e")
    app.keys("Down")
    app.keys("Home")
    app.keys("Delete")
    path.write_text(plain(GREEN))
    marked = wait_for(lambda: app.title_has("外部で変更"))
    app.keys("Control_L", "e")
    results.append(check("edits under an outside change are kept, shown and marked",
                         marked and shows(app, middle, BLUE)))
    app.keys("Control_L", "s")
    time.sleep(0.5)
    app.keys("Tab")  # from "cancel" to "discard edits"
    app.keys("Return")
    results.append(check("dropping them shows the file", shows(app, middle, GREEN)
                         and wait_for(lambda: not app.title_has("外部")) and path.read_text() == plain(GREEN)))
    app.stop()

    # What nothing is drawn on is white, in both themes.
    path.write_text(svg('<rect width="100" height="400" fill="#ff0000"/>'))
    for theme in ("--light", "--dark"):
        app = App(d, path, theme, title="drawing.svg — Neu Edit")
        results.append(check(f"what can be seen through is white ({theme[2:]})", shows(app, middle, 0xFFFFFF)))
        app.stop()

    # Opened and closed again and again: the processes that drew it end.
    note = work / "stays.txt"
    note.write_text("note\n")
    app = App(d, note)
    processes = lambda: len(subprocess.run(["pgrep", "-P", str(app.proc.pid), "WebKitWebProces"],
                                           capture_output=True, text=True).stdout.split())
    taken = lambda: int(re.search(r"RssAnon:\s+(\d+)", Path(f"/proc/{app.proc.pid}/status").read_text())[1]) // 1024
    series = []
    for _ in range(8):
        run_ne(path)
        shown = shows(app, middle, 0xFFFFFF) and processes() > 0
        app.keys("Control_L", "w")
        ended = wait_for(lambda: processes() == 0)
        series.append((shown and ended, taken()))
    results.append(check("closed ones take no memory", all(fine for fine, _ in series)
                         and series[-1][1] - series[1][1] < 15, series))
    app.stop()

    # The room around it has the app's colors, and in another window it is as large as it was.
    path.write_text(plain(RED))
    note = work / "beside.txt"
    note.write_text("note\n")
    app = App(d, note, path, title="drawing.svg — Neu Edit")
    light = shows(app, middle, RED) and LIGHT(app.pixel(20, 420))
    app.keys("Control_L", "Shift_L", "t")
    results.append(check("the room around it follows the colors of the app",
                         light and wait_for(lambda: DARK(app.pixel(20, 420)))))
    for _ in range(4):
        app.keys("Control_L", "plus")
    large = shows(app, (20, 420), RED)
    app.keys("Control_L", "Shift_L", "n")
    moved = new_window(d, app, "drawing.svg — Neu Edit")
    results.append(check("in another window it is as large as it was",
                         large and moved is not None and shows(moved, (20, 420), RED)))
    if moved:
        moved.keys("Control_L", "0")
    results.append(check("and can be zoomed there",
                         moved is not None and wait_for(lambda: DARK(moved.pixel(20, 420)))))
    app.stop()

    # An image runs nothing and reads nothing. Each of these would turn it red.
    red = work / "red.svg"
    red.write_text(plain(RED))
    (work / "red.css").write_text("rect { fill: #ff0000 !important }")
    everything = 'width="600" height="400"'
    for name, body in {
        "a script": '<script>document.querySelector("rect").setAttribute("fill", "#ff0000")</script>',
        "an event": f'<image href="data:," onerror="document.querySelector(\'rect\').setAttribute(\'fill\', \'#ff0000\')"/>',
        "a file beside it": f'<image href="red.svg" {everything}/>',
        "a file by its path": f'<image href="file://{red}" {everything}/>',
        "a file through the page": f'<image href="neuedit://localhost/red.svg" {everything}/>',
        "a style sheet": '<style>@import url("red.css");</style>',
        "a page inside": f'<foreignObject {everything}><iframe xmlns="http://www.w3.org/1999/xhtml" src="red.svg" {everything}/></foreignObject>',
    }.items():
        path.write_text(plain(GREEN, body))
        app = App(d, path)
        green = shows(app, middle, GREEN)
        time.sleep(0.5)
        results.append(check(f"{name} in an SVG does nothing", green and app.pixel(*middle) == GREEN,
                             hex(app.pixel(*middle))))
        app.stop()

    # Broken from the start.
    path.write_text(plain(RED)[:-20])
    app = App(d, path)
    time.sleep(1.0)
    empty = app.pixel(*edge)
    path.write_text(plain(RED))
    results.append(check("one that was broken when it was opened is shown once it is mended",
                         empty != RED and shows(app, middle, RED)))
    app.stop()
    return results


def pictures_in_markdown(d, work):
    """Pictures in the text: they follow their files, and go when the document is closed."""
    results = []
    title = lambda name: f"{name} — Neu Edit"
    path, page = work / "in-text.png", work / "page.md"
    page.write_text("![one](in-text.png)\n\ntext\n")
    left, right = (300, 200), (800, 200)
    shows = lambda app, at, color: wait_for(lambda: app.pixel(*at) == color)

    # Not there when the document is opened, then made, changed, broken, mended.
    app = App(d, page)
    path.write_bytes(png(2000, 1000, RED))
    results.append(check("a picture made after the text was opened is shown", shows(app, left, RED)
                         and shows(app, right, 0x00FFFF)))
    path.write_bytes(png(2000, 1000, BLUE))
    results.append(check("a picture in the text that changed is shown anew", shows(app, left, BLUE)))
    path.write_bytes(png(2000, 1000, GREEN)[:200])
    time.sleep(1.0)
    results.append(check("while it cannot be read, the one before stays in the text", app.pixel(*left) == BLUE))
    # As large and as old as the one before: a tool that copies may keep the time.
    as_large = max(len(png(2000, 1000, color)) for color in (RED, BLUE))
    path.write_bytes(png(2000, 1000, RED).ljust(as_large, b"\0"))
    shown = shows(app, left, RED)
    held = path.stat()
    path.write_bytes(png(2000, 1000, BLUE).ljust(as_large, b"\0"))
    os.utime(path, ns=(held.st_atime_ns, held.st_mtime_ns))
    same = path.stat().st_size == held.st_size and path.stat().st_ino == held.st_ino
    results.append(check("one written over with the same size and time is shown anew", shown and same
                         and shows(app, left, BLUE), f"{shown} {same} {app.pixel(*left):06x}"))
    replaced = work / "new.png"
    replaced.write_bytes(png(2000, 2000, GREEN))
    replaced.rename(path)
    results.append(check("a mended one of another size takes its room", shows(app, left, GREEN)
                         and shows(app, (300, 700), GREEN)))
    path.unlink()
    time.sleep(1.0)
    results.append(check("a deleted one stays in the text", app.pixel(*left) == GREEN))
    app.stop()

    # Broken from the start, and changed while another tab is selected.
    path.write_bytes(b"no picture")
    note = work / "beside.txt"
    note.write_text("note\n")
    app = App(d, page)
    ground = app.pixel(*left)
    # The sign and "one" alone end before 220.
    reason = lambda: any(color != ground for y in range(50, 90) for color in app.row(y, 260, 300))
    results.append(check("why it is not shown stands in its place", wait_for(reason)))
    path.write_bytes(png(2000, 1000, RED))
    results.append(check("one that was broken at first is shown in the text once it is mended",
                         ground != RED and shows(app, left, RED)))
    run_ne(note)
    wait_for(lambda: app.title_has(title("beside.txt")))
    path.write_bytes(png(2000, 1000, BLUE))
    time.sleep(0.6)
    app.keys("Control_L", "Tab")
    results.append(check("one that changed while its tab was hidden is shown as it is now", shows(app, left, BLUE)))
    app.keys("Control_L", "Shift_L", "n")
    # The old window comes to show the tab that stays.
    moved = wait_for(lambda: find_window(title("page.md")) and find_window(title("beside.txt")))
    window = App.attach(d, None, find_window(title("page.md")))
    path.write_bytes(png(2000, 1000, GREEN))
    results.append(check("in a window of its own, the text still follows its pictures",
                         moved and shows(window, left, GREEN)))
    app.stop()
    results += many_pictures_in_markdown(d, work)
    return results


def many_pictures_in_markdown(d, work):
    """12 pictures of 46 MB each in one text: 550 MB together, and one or two are on the screen."""
    results = []
    title = lambda name: f"{name} — Neu Edit"
    note, page = work / "note-too.txt", work / "many.md"
    note.write_text("note\n")
    colors = [0x140000 * (index + 1) for index in range(12)]
    for index, color in enumerate(colors):
        (work / f"in{index}.png").write_bytes(png(4000, 3000, color))
    page.write_text("".join(f"![](in{index}.png)\n\n" for index in range(12)))
    app = App(d, note, title=title("note-too.txt"))
    taken = lambda: int(re.search(r"RssAnon:\s+(\d+)", Path(f"/proc/{app.proc.pid}/status").read_text())[1]) // 1024
    before = taken()
    run_ne(page)
    first = wait_for(lambda: app.pixel(300, 300) == colors[0])
    time.sleep(3.0)  # all are read once, for their sizes: the end moves until then
    app.keys("End")
    last = wait_for(lambda: app.pixel(300, 500) == colors[-1])
    app.keys("Home")
    again = wait_for(lambda: app.pixel(300, 300) == colors[0])
    results.append(check("of many large pictures in a text, those looked at are shown", first and last and again,
                         f"{first} {last} {again}"))
    # 256 MB, and what the hidden display draws with. Those just passed go within 2 seconds.
    settled = wait_for(lambda: taken() - before < 420)
    shown = taken()
    results.append(check("those in a text stay within the limit together", settled, f"{before} -> {shown} MB"))
    app.keys("Control_L", "w")
    left = wait_for(lambda: app.title_has(title("note-too.txt")))
    results.append(check("a closed text lets go of its pictures", left and wait_for(lambda: taken() - before < 60),
                         f"{before} -> {shown} -> {taken()} MB"))
    app.stop()
    return results


def settings_tab(d, work):
    """The tab with the settings (Ctrl+,) among those with documents."""
    results = []
    settings, title = "設定 — Neu Edit", lambda name: f"{name} — Neu Edit"
    a, page = work / "s.env", work / "s.html"
    a.write_bytes(b"A=1\n")
    page.write_text(COLOR_PAGE)
    comma = lambda app: app.keys("Control_L", "comma")

    app = App(d, a)
    comma(app)
    shown = wait_for(lambda: app.title_has(settings))
    app.keys("Control_L", "Tab")
    back = wait_for(lambda: app.title_has(title("s.env")))
    comma(app)
    again = wait_for(lambda: app.title_has(settings))
    app.keys("Control_L", "w")
    results.append(check("Ctrl+, opens one tab, Ctrl+Tab goes to and fro, Ctrl+W closes it",
                         shown and back and again and wait_for(lambda: app.title_has(title("s.env"))), f"{window_titles()}"))
    app.keys("Control_L", "w")
    results.append(check("there was only one", app.wait(5) == 0))
    app.stop()

    app = App(d, a)
    comma(app)
    app.keys("z")
    app.keys("Control_L", "e")
    app.keys("Control_L", "s")
    app.keys("Control_L", "b")
    app.keys("Control_L", "Shift_L", "n")
    app.keys("Control_L", "Tab")
    results.append(check("typing, Ctrl+E, S, B and Shift+N do nothing there",
                         a.read_bytes() == b"A=1\n" and wait_for(lambda: app.title_has(title("s.env")))
                         and not app.title_has("•") and len(window_titles()) == len(set(window_titles())), f"{window_titles()}"))
    plain = app.pixel(200, 600)
    app.keys("Control_L", "b")
    beside = wait_for(lambda: app.pixel(200, 600) != plain)
    comma(app)
    gone = wait_for(lambda: app.pixel(200, 600) == plain)
    app.keys("Control_L", "Tab")
    results.append(check("the folder pane is hidden there and back afterwards",
                         beside and gone and wait_for(lambda: app.pixel(200, 600) != plain)))
    app.keys("x")
    comma(app)
    app.request_close()
    results.append(check("closing the window asks about the document behind it",
                         app.wait(1.5) is None and app.title_has("• s.env")))
    app.stop()

    app = App(d, page)
    red = wait_for(lambda: app.pixel(550, 500) == 0xff0000)
    app.click(550, 500)
    comma(app)
    hidden = wait_for(lambda: app.title_has(settings)) and wait_for(lambda: app.pixel(550, 500) not in (None, 0xff0000))
    app.keys("Control_L", "Tab")
    results.append(check("from an HTML page with the keyboard, which is hidden and comes back",
                         red and hidden and wait_for(lambda: app.pixel(550, 500) == 0xff0000), f"{red} {hidden}"))
    comma(app)
    app.request_close()
    code = app.wait(5)
    err = app.stop()
    results.append(check("a window with a page and the settings closes cleanly", code == 0, f"{code}: {err[-300:]}"))

    config_home = work / "windows-config"
    (config_home / "neuedit").mkdir(parents=True)
    (config_home / "neuedit" / "config.toml").write_text('window = "windows"\n')
    app = blank_window(d, {"XDG_CONFIG_HOME": str(config_home)})
    comma(app)
    opened = wait_for(lambda: find_window(settings) is not None)
    app.keys("Control_L", "w")
    results.append(check("closed again, a window without a file is one again",
                         opened and wait_for(lambda: find_window(BLANK) is not None) and app.wait(0.5) is None))
    comma(app)
    run_ne(a)
    results.append(check("a file comes into a window with nothing but settings",
                         wait_for(lambda: find_window(title("s.env")) == app.win), f"{window_titles()}"))
    app.stop()
    return results


def settings_and_documents(d, work):
    """Which document is shown when the settings are closed, and what waited meanwhile."""
    results = []
    settings, title = "設定 — Neu Edit", lambda name: f"{name} — Neu Edit"
    root = work / "between"
    root.mkdir()
    files = [root / name for name in ("a.env", "b.env", "c.env")]
    for file in files:
        file.write_bytes(b"A=1\n")

    def to_front(app):
        """The last tab, which is that of the settings."""
        (x, y), (close, _) = app.origin(), app.last_tab_close_button()
        app.drag(close - 40, 17, x + FIRST_TAB - 20, y + 17)

    app = App(d, *files, title=title("c.env"))
    app.keys("Control_L", "Tab")
    app.keys("Control_L", "Tab")
    second = wait_for(lambda: app.title_has(title("b.env")))
    app.keys("Control_L", "comma")
    to_front(app)
    shown = wait_for(lambda: app.title_has(settings))
    app.keys("Control_L", "Tab")
    moved = wait_for(lambda: app.title_has(title("a.env")))
    app.keys("Control_L", "Tab")
    app.keys("Control_L", "comma")
    app.keys("Control_L", "w")
    results.append(check("closed, the settings leave the document seen before, also after they were moved",
                         second and shown and moved and wait_for(lambda: app.title_has(title("b.env"))),
                         f"{second} {shown} {moved} {window_titles()}"))

    app.keys("Control_L", "Tab")
    last = wait_for(lambda: app.title_has(title("c.env")))
    app.keys("Control_L", "comma")
    to_front(app)
    app.click(*app.last_tab_close_button())
    still = app.title_has(settings)
    app.keys("Control_L", "w")
    results.append(check("…and one beside them if that is gone", last and still
                         and wait_for(lambda: app.title_has(title("a.env"))), f"{last} {still} {window_titles()}"))

    # The rows: a.env, b.env, c.env
    app.keys("Control_L", "b")
    app.keys("Control_L", "comma")
    (root / "0.txt").write_text("0\n")
    time.sleep(1.0)
    app.keys("Control_L", "w")
    time.sleep(1.0)
    app.click(120, 78)
    results.append(check("a file made while the settings are shown is in the folder pane afterwards",
                         wait_for(lambda: app.title_has(title("0.txt"))), f"{window_titles()}"))
    app.keys("Control_L", "b")
    app.keys("Control_L", "comma")
    app.click(*FOLDERS_BUTTON)
    app.keys("Control_L", "w")
    time.sleep(0.5)
    plain = app.pixel(200, 600)
    app.click(*FOLDERS_BUTTON)
    results.append(check("the button of the folder pane does nothing in the settings",
                         wait_for(lambda: OTHER(app.pixel(200, 600), plain))))
    app.stop()
    return results


# Where the settings are in a window of 1100 x 820.
THEMES = {"system": (318, 199), "light": (550, 199), "dark": (782, 199)}
SMALLER, LARGER = (793, 308), (872, 308)
IN_TABS, IN_WINDOWS = (729, 461), (834, 461)
AS_MARKDOWN, AS_TEXT = (729, 514), (834, 514)
CHECK_FOR_UPDATES = (871, 601)


def changing_settings(d, work):
    """What is picked in the settings counts at once, in every window, and is kept in the file."""
    results = []
    settings, title = "設定 — Neu Edit", lambda name: f"{name} — Neu Edit"
    note, other = work / "set.md", work / "set-other.env"
    note.write_text("# " + "HHHH " * 4 + "\n\ntext\n")
    other.write_bytes(b"A=1\n")
    config = work / "set-config" / "neuedit" / "config.toml"
    config.parent.mkdir(parents=True)
    config.write_text("# mine\ntheme = \"light\"  # by day\n")
    env = {"XDG_CONFIG_HOME": str(config.parent.parent)}
    has = lambda text: wait_for(lambda: text in config.read_text())
    ground = lambda app: app.pixel(1000, 400)

    app = App(d, note, env=env)
    app.keys("Control_L", "comma")
    wait_for(lambda: app.title_has(settings))
    # Beside the name under the first picture. The pointer stays where it is: moving it would
    # have the window drawn again, and hide that a frame was missing.
    framed = lambda: any(OTHER(color, ground(app)) for color in app.row(255, 200, 16))
    before = framed()
    app.keys("Tab")
    results.append(check("the first Tab key shows where the keyboard is", not before and wait_for(framed), f"{before}"))
    app.click(*THEMES["dark"])
    dark = wait_for(lambda: DARK(ground(app)))
    results.append(check("a theme that is picked counts at once and is kept, with the comments",
                         dark and has("# mine\ntheme = \"dark\"  # by day\n"), f"{dark} {config.read_text()!r}"))
    app.click(*LARGER)
    app.click(*LARGER)
    app.click(*SMALLER)
    larger = has("font_size = 17")
    app.click(*IN_WINDOWS)
    app.click(*AS_TEXT)
    app.click(*CHECK_FOR_UPDATES)
    results.append(check("so do the others", larger and has('window = "windows"') and has('new_file = "text"')
                         and has("check = true"), repr(config.read_text())))
    before = config.read_text()
    app.keys("Control_L", "Shift_L", "t")
    light = wait_for(lambda: LIGHT(ground(app)))
    app.keys("Control_L", "Shift_L", "t")
    results.append(check("Ctrl+Shift+T is not kept",
                         light and wait_for(lambda: DARK(ground(app))) and config.read_text() == before))
    config.write_text(before.replace('"dark"', '"light"'))
    results.append(check("a change by hand is followed", wait_for(lambda: LIGHT(ground(app)))))
    app.click(*IN_TABS)
    has('window = "tabs"')

    app.keys("Control_L", "w")
    wait_for(lambda: app.title_has(title("set.md")))
    # The heading: that of a larger text covers more.
    marks = lambda: (lambda paper: sum(OTHER(color, paper) for y in range(40, 110) for color in app.row(y, 0, 1000)))(ground(app))
    small = marks()
    app.keys("Control_L", "comma")
    for _ in range(5):
        app.click(*LARGER)
    app.keys("Control_L", "w")
    results.append(check("the text of a document is larger", has("font_size = 22") and wait_for(lambda: marks() > small * 1.3),
                         f"{small} -> {marks()}"))

    run_ne(other)
    wait_for(lambda: app.title_has(title("set-other.env")))
    app.keys("Control_L", "Shift_L", "n")
    second = new_window(d, app, title("set-other.env"))
    activate(d, app.win)
    app.keys("Control_L", "comma")
    app.click(*THEMES["dark"])
    results.append(check("every window follows", second is not None and wait_for(lambda: DARK(ground(second)))
                         and wait_for(lambda: DARK(ground(app)))))

    config.chmod(0o444)
    app.click(*THEMES["light"])
    refused = wait_for(lambda: DARK(ground(app))) and has('theme = "dark"')
    config.chmod(0o644)
    app.keys("Control_L", "Tab")
    app.keys("Control_L", "comma")
    time.sleep(0.5)
    app.click(*THEMES["light"])
    results.append(check("what cannot be written is not in use; once it can be, it is",
                         refused and has('theme = "light"') and wait_for(lambda: LIGHT(ground(app))),
                         f"{refused} {config.read_text()!r}"))
    app.click(*SMALLER)
    app.keys("Control_L", "q")
    ended = app.wait(5)
    results.append(check("a change right before the end is kept", ended == 0 and has("font_size = 21"),
                         f"{ended} {config.read_text()!r}"))
    app.stop()
    return results


def following_the_desktop(d, work):
    """Light or dark as the desktop is, unless a theme is set."""
    results = []
    note = work / "as-desktop.md"
    note.write_text("# HELLO\n")
    desktop = work / "desktop"
    dialog = FileDialog(desktop)
    try:
        (desktop / "scheme").write_text("1")
        begun = time.monotonic()
        proc = subprocess.Popen([BINARY, "--foreground", str(note)], env=dict(NE_ENV, **dialog.env),
                                stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
        app = App.attach(d, proc, None)
        seen = []
        while time.monotonic() - begun < 3:
            app.win = app.win or find_window("as-desktop.md — Neu Edit")
            color = app.pixel(900, 500) if app.win else None
            if color is not None and color not in seen:
                seen.append(color)
            time.sleep(0.002)
        results.append(check("on a dark desktop, no light window shows first",
                             bool(seen) and all(map(DARK, seen)), f"{[hex(color) for color in seen]}"))
        activate(d, app.win)
        (desktop / "scheme").write_text("2")
        light = wait_for(lambda: LIGHT(app.pixel(900, 500)))
        (desktop / "scheme").write_text("1")
        results.append(check("it goes from dark to light and back with the desktop",
                             light and wait_for(lambda: DARK(app.pixel(900, 500)))))
        app.keys("Control_L", "Shift_L", "t")
        other = wait_for(lambda: LIGHT(app.pixel(900, 500)))
        app.keys("Control_L", "Shift_L", "t")
        results.append(check("Ctrl+Shift+T shows the other theme for now",
                             other and wait_for(lambda: DARK(app.pixel(900, 500)))))
        app.stop()
    finally:
        dialog.stop()
    return results


def main():
    groups = {group.__name__: group for group in (
        editing, tabs, handing_over, pipes, outside_changes, outside_changes_more,
        links_led_elsewhere, saving_through_moved_links, detaching_tabs, ui_review, choosing_files,
        copying_code, copying_for_others, folder_pane, giving_the_terminal_back, syntax_colors,
        code_block_colors, colors_by_size, quitting, staying, app_menu, pictures, drawings, pictures_in_markdown,
        closing_long_texts, settings_tab, settings_and_documents, changing_settings,
        following_the_desktop, new_files, closing_new_files, saving_as, nothing_is_lost,
        saving_where_a_link_led, saving_where_a_link_led_twice, saving_into_a_folder_that_moved, typing_while_closing, updates, updates_by_themselves,
        updates_not_there, updates_asked_again)}
    if sys.argv[1:] == ["--list"]:
        print(*groups, sep="\n")
        return
    names = sys.argv[2:] or list(groups)
    # `--help` is no folder: taking it for one would run everything on the desktop in use.
    if len(sys.argv) < 2 or sys.argv[1].startswith("-") or not groups.keys() >= set(names):
        sys.exit(f"usage: python3 -I tools/smoke.py WORKDIR [GROUP...]\ngroups: {' '.join(groups)}")
    parent = Path(sys.argv[1]).resolve()
    parent.mkdir(parents=True, exist_ok=True)
    # The checks overwrite and delete files by fixed names: never in a folder someone uses.
    work = Path(tempfile.mkdtemp(prefix="neuedit-smoke-", dir=parent))
    print(f"working in {work}", flush=True)
    d = ctypes.c_void_p(xlib.XOpenDisplay(None))
    results = []
    try:
        for name in names:
            results += groups[name](d, work)
    finally:
        end_serving()
        for app in RUNNING:
            app.stop()
        xlib.XCloseDisplay(d)
        shutil.rmtree(INSTANCE_DIR, ignore_errors=True)
    print(f"{sum(results)}/{len(results)} passed")
    if not all(results):
        sys.exit(f"the files are left in {work}")
    shutil.rmtree(work)


def outside_changes(d, work):
    """Files other programs change while they are open."""
    results = []
    a = work / "a.env"
    settle = 0.6  # the watcher waits 100ms for writes to settle, then reads

    # 25. An unedited file takes what another program wrote, and stays in sync: an edit
    # made after it saves without asking.
    a.write_bytes(b"A=1\n")
    app = App(d, a)
    a.write_bytes(b"A=2\n")
    time.sleep(settle)
    results.append(check("an unedited file changed outside shows no mark", app.title_has("a.env — Neu Edit")
                         and not app.title_has("外部")))
    app.keys("Control_L", "Home")
    app.keys("x")
    app.keys("Control_L", "s")
    time.sleep(0.5)
    results.append(check("an unedited file reloads what another program wrote", a.read_bytes() == b"xA=2\n",
                         repr(a.read_bytes())))
    time.sleep(settle)
    results.append(check("its own save does not mark the file", app.title_has("a.env — Neu Edit")
                         and not app.title_has("外部")))

    # 26. A file replaced by renaming a new one over it (as many programs save).
    temporary = work / ".a.env.tmp"
    temporary.write_bytes(b"A=3\n")
    os.replace(temporary, a)
    time.sleep(settle)
    app.keys("Control_L", "Home")
    app.keys("y")
    app.keys("Control_L", "s")
    time.sleep(0.5)
    results.append(check("a file replaced by rename reloads", a.read_bytes() == b"yA=3\n", repr(a.read_bytes())))

    # 27. Edited, then changed outside: the edits stay, the title says so, and saving
    # asks. The second answer drops the edits and shows the file.
    app.keys("Control_L", "Home")
    app.keys("z")
    a.write_bytes(b"A=4\n")
    time.sleep(settle)
    results.append(check("edits under an outside change are kept and marked",
                         app.title_has("• a.env（外部で変更） — Neu Edit")))
    app.keys("Control_L", "s")
    time.sleep(0.5)
    app.keys("Tab")  # from "cancel", where the prompt opens, to "discard edits"
    app.keys("Return")
    time.sleep(0.5)
    results.append(check("\"discard edits and reload\" leaves the file and clears the marks",
                         a.read_bytes() == b"A=4\n" and app.title_has("a.env — Neu Edit")
                         and not app.title_has("外部"), repr(a.read_bytes())))
    app.keys("Control_L", "Home")
    app.keys("w")
    app.keys("Control_L", "s")
    time.sleep(0.5)
    results.append(check("…and shows what the other program wrote", a.read_bytes() == b"wA=4\n",
                         repr(a.read_bytes())))

    # 28. Overwriting, the first answer. Return alone cancels: the other answers lose something.
    app.keys("Control_L", "Home")
    app.keys("v")
    a.write_bytes(b"A=5\n")
    time.sleep(settle)
    app.keys("Control_L", "s")
    time.sleep(0.5)
    app.keys("Return")
    time.sleep(0.5)
    unchosen = a.read_bytes() == b"A=5\n" and app.title_has("外部")
    app.keys("Control_L", "s")
    time.sleep(0.5)
    app.keys("Left")  # from "cancel" round to "overwrite"
    app.keys("Return")
    time.sleep(0.5)
    results.append(check("Return alone does not overwrite", unchosen))
    results.append(check("overwriting saves the edits over the outside change",
                         a.read_bytes() == b"vwA=4\n" and app.title_has("a.env — Neu Edit")
                         and not app.title_has("外部"), repr(a.read_bytes())))

    # 29. Undoing back to the file as read, after it changed outside: now it reloads.
    app.keys("Control_L", "Home")
    app.keys("u")
    a.write_bytes(b"A=6\n")
    time.sleep(settle)
    app.keys("Control_L", "z")
    time.sleep(settle)
    results.append(check("undoing the edits under an outside change reloads", app.title_has("a.env — Neu Edit")
                         and not app.title_has("外部")))
    app.keys("Control_L", "Home")
    app.keys("t")
    app.keys("Control_L", "s")
    time.sleep(0.5)
    results.append(check("…the file as the other program wrote it", a.read_bytes() == b"tA=6\n",
                         repr(a.read_bytes())))

    # 30. Deleted: the tab stays, marked; the file coming back clears the mark.
    a.unlink()
    time.sleep(settle)
    results.append(check("a deleted file keeps its window, marked", app.proc.poll() is None
                         and app.title_has("a.env（削除済み） — Neu Edit")))
    a.write_bytes(b"A=7\n")
    time.sleep(settle)
    app.keys("Control_L", "Home")
    app.keys("s")
    app.keys("Control_L", "s")
    time.sleep(0.5)
    results.append(check("a file that comes back reloads", a.read_bytes() == b"sA=7\n"
                         and not app.title_has("削除"), repr(a.read_bytes())))

    # 31. Not UTF-8: not taken in, marked.
    a.write_bytes(b"A=\xff\n")
    time.sleep(settle)
    results.append(check("a change that is not UTF-8 is marked, not reloaded", app.proc.poll() is None
                         and app.title_has("a.env（外部で変更） — Neu Edit")))
    app.stop()

    # 32. HTML: the shown page reloads; a hidden one reloads when its tab is selected.
    color = work / "watch.html"
    color.write_text(COLOR_PAGE, encoding="utf-8")
    a.write_bytes(b"A=1\n")
    app = App(d, color, title="watch.html — Neu Edit")
    time.sleep(1.0)
    color.write_text(GREEN_PAGE, encoding="utf-8")
    time.sleep(1.0)
    results.append(check("the shown HTML page reloads", app.pixel(300, 300) == GREEN, repr(app.pixel(300, 300))))
    app.stop()
    color.write_text(COLOR_PAGE, encoding="utf-8")
    app = App(d, a, color, title="watch.html — Neu Edit")
    time.sleep(1.0)
    app.keys("Control_L", "Tab")
    color.write_text(GREEN_PAGE, encoding="utf-8")
    time.sleep(1.0)
    hidden = app.pixel(300, 300)
    app.keys("Control_L", "Tab")
    time.sleep(1.0)
    results.append(check("a hidden HTML page reloads when its tab is selected",
                         hidden is not None and hidden != GREEN and app.pixel(300, 300) == GREEN,
                         f"{hidden!r} -> {app.pixel(300, 300)!r}"))
    app.stop()
    return results


libc = ctypes.CDLL(None, use_errno=True)
IN_CLOSE_NOWRITE = 0x10


def when_read(path, action):
    """Run `action` right after something first reads `path` (closes it unwritten), from
    a thread; returns the thread."""
    fd = libc.inotify_init1(0)
    libc.inotify_add_watch(fd, str(path).encode(), IN_CLOSE_NOWRITE)

    def wait_and_act():
        try:
            if select.select([fd], [], [], 10)[0]:
                os.read(fd, 4096)
                action()
        finally:
            os.close(fd)

    thread = threading.Thread(target=wait_and_act)
    thread.start()
    return thread


def write_when_read(path, data):
    """Write `data` to `path` right after something first reads it; returns the thread."""
    return when_read(path, lambda: path.write_bytes(data))


def replace_link(link, target):
    """Point the symbolic link `link` at `target` in one step, as `ln -sfn` does not."""
    temporary = link.with_name(f".{link.name}.tmp")
    temporary.unlink(missing_ok=True)
    temporary.symlink_to(target)
    os.replace(temporary, link)


def pipes(d, work):
    """Named pipes where files are expected: reading one the ordinary way never ends."""
    results = []
    title = lambda name: f"{name} — Neu Edit"
    text, pipe, page = work / "text.txt", work / "pipe.txt", work / "pipes.html"
    text.write_text("text\n")
    os.mkfifo(pipe)
    app = App(d, text)
    app.keys("x")
    code, _ = run_ne(pipe)
    told = wait_for(lambda: app.title_has(title(pipe.name)))
    app.keys("Control_L", "Tab")
    app.keys("Control_L", "s")
    results.append(check("a pipe is not opened, and the document beside it can still be saved",
                         told and wait_for(lambda: text.read_text() == "xtext\n"),
                         f"{code} {window_titles()} {text.read_text()!r}"))

    app.keys("y")
    text.unlink()
    os.mkfifo(text)
    time.sleep(1.0)
    app.keys("Control_L", "s")
    app.keys("Escape")
    kept = text.is_fifo()
    text.unlink()
    text.write_text("xtext\n")
    time.sleep(1.0)
    app.keys("Control_L", "s")
    results.append(check("a file replaced by a pipe is not saved to; once it is back, the edits are saved",
                         kept and wait_for(lambda: text.read_text() == "xytext\n"),
                         f"{kept} {window_titles()} {text.read_text()!r}"))
    app.stop()
    wait_for(lambda: not window_titles())

    os.mkfifo(work / "pipe.png")
    page.write_text(COLOR_PAGE + '<img src="pipe.png">')
    app = App(d, page)
    shown = wait_for(lambda: app.pixel(550, 400) == RED)
    app.keys("Control_L", "w")
    results.append(check("a page that names a pipe as a picture is shown, and the app still answers",
                         shown and app.wait(5) == 0, f"{shown}"))
    return results


def outside_changes_more(d, work):
    """The gap before watching, folders and links that change."""
    results = []
    settle = 0.6
    a = work / "a.env"

    # 33. An unedited file another program deleted: Ctrl+S makes it again (after asking).
    a.write_bytes(b"A=1\n")
    app = App(d, a)
    a.unlink()
    time.sleep(settle)
    app.keys("Control_L", "s")
    time.sleep(0.5)
    app.keys("Return")
    time.sleep(0.5)
    results.append(check("Ctrl+S makes a deleted, unedited file again", a.exists() and a.read_bytes() == b"A=1\n"
                         and app.title_has("a.env — Neu Edit") and not app.title_has("削除"),
                         repr(a.read_bytes() if a.exists() else None)))
    app.stop()

    # 34. Changed between being read and being watched: still taken in.
    for attempt in range(2):
        a.write_bytes(b"A=1\n")
        writer = write_when_read(a, b"B=22\n")
        app = App(d, a)
        writer.join()
        time.sleep(settle)
        app.keys("Control_L", "Home")
        app.keys("x")
        app.keys("Control_L", "s")
        time.sleep(0.5)
        results.append(check(f"a change made just after opening is taken in ({attempt + 1})",
                             a.read_bytes() == b"xB=22\n", repr(a.read_bytes())))
        app.stop()

    # 35. The folder deleted and made again, then moved away and back: watched again.
    sub = work / "sub"
    shutil.rmtree(sub, ignore_errors=True)
    sub.mkdir()
    b = sub / "b.env"
    b.write_bytes(b"B=1\n")
    app = App(d, b)
    b.unlink()
    sub.rmdir()
    time.sleep(settle)
    results.append(check("a file whose folder was deleted is marked deleted", app.title_has("b.env（削除済み）")))
    sub.mkdir()
    b.write_bytes(b"B=22\n")
    time.sleep(1.6)  # folders without a watch are tried again every second
    results.append(check("…and reloads when the folder and file come back", app.title_has("b.env — Neu Edit")
                         and not app.title_has("削除")))
    b.write_bytes(b"B=333\n")
    time.sleep(settle)
    app.keys("Control_L", "Home")
    app.keys("x")
    app.keys("Control_L", "s")
    time.sleep(0.5)
    results.append(check("…and the folder is watched again", b.read_bytes() == b"xB=333\n", repr(b.read_bytes())))
    away = work / "sub-away"
    shutil.rmtree(away, ignore_errors=True)
    sub.rename(away)
    time.sleep(settle)
    moved = app.title_has("b.env（削除済み）")
    away.rename(sub)
    time.sleep(1.6)
    b.write_bytes(b"B=4444\n")
    time.sleep(settle)
    app.keys("Control_L", "Home")
    app.keys("y")
    app.keys("Control_L", "s")
    time.sleep(0.5)
    results.append(check("a folder moved away and back is watched again", moved and b.read_bytes() == b"yB=4444\n",
                         f"marked {moved}, {b.read_bytes()!r}"))
    app.stop()

    # 36. A symbolic link replaced by another file under unsaved edits: marked.
    real = work / "real.env"
    alias = work / "alias.env"
    real.write_bytes(b"R=1\n")
    alias.unlink(missing_ok=True)
    alias.symlink_to(real)
    app = App(d, alias)
    app.keys("Control_L", "Home")
    app.keys("z")
    alias.unlink()
    alias.write_bytes(b"OTHER=1\n")
    time.sleep(settle)
    results.append(check("a link replaced under edits is marked", app.title_has("• alias.env（外部で変更） — Neu Edit")))
    app.stop()

    # 37. A link pointed at a file in another folder: followed, and that file watched.
    other = work / "other"
    other.mkdir(exist_ok=True)
    real2 = other / "real2.env"
    real2.write_bytes(b"T=1\n")
    alias.unlink()
    alias.symlink_to(real)
    app = App(d, alias)
    replace_link(alias, real2)
    time.sleep(settle)
    real2.write_bytes(b"T=22\n")
    time.sleep(settle)
    app.keys("Control_L", "Home")
    app.keys("x")
    app.keys("Control_L", "s")
    time.sleep(0.5)
    results.append(check("a link pointed elsewhere is followed, and its new file watched",
                         real2.read_bytes() == b"xT=22\n" and real.read_bytes() == b"R=1\n",
                         f"{real2.read_bytes()!r}, {real.read_bytes()!r}"))
    code, _ = run_ne(real2)
    time.sleep(0.5)
    results.append(check("…and naming that file selects its tab", code == 0 and app.title_has("alias.env — Neu Edit")
                         and not app.title_has("real2.env"), f"exit {code}"))
    app.stop()

    # 38. An HTML link pointed at a page in another folder: the preview shows that page.
    (work / "pages1").mkdir(exist_ok=True)
    (work / "pages2").mkdir(exist_ok=True)
    page1 = work / "pages1" / "page.html"
    page2 = work / "pages2" / "page2.html"
    page1.write_text(COLOR_PAGE, encoding="utf-8")
    page2.write_text(GREEN_PAGE, encoding="utf-8")
    link = work / "link.html"
    link.unlink(missing_ok=True)
    link.symlink_to(page1)
    app = App(d, link, title="link.html — Neu Edit")
    time.sleep(1.0)
    before = app.pixel(300, 300)
    replace_link(link, page2)
    time.sleep(1.5)
    after = app.pixel(300, 300)
    results.append(check("an HTML link pointed at another folder shows the new page",
                         before == RED and after == GREEN, f"{before!r} -> {after!r}"))
    app.stop()

    # 39. The same under unsaved edits: the page stays until the edits are dropped.
    replace_link(link, page1)
    app = App(d, link, title="link.html — Neu Edit")
    time.sleep(1.0)
    app.keys("Control_L", "e")
    app.keys("Control_L", "Home")
    app.keys("x")
    app.keys("Control_L", "e")
    time.sleep(0.5)
    replace_link(link, page2)
    time.sleep(1.5)
    kept = app.pixel(300, 300)
    results.append(check("an HTML link moved under edits keeps the page shown, marked",
                         kept == RED and app.title_has("• link.html（外部で変更） — Neu Edit"), repr(kept)))
    app.keys("Control_L", "s")
    time.sleep(0.5)
    app.keys("Tab")  # from "cancel" to "discard edits"
    app.keys("Return")
    time.sleep(1.5)
    after = app.pixel(300, 300)
    results.append(check("…and dropping the edits shows the new page", after == GREEN
                         and app.title_has("link.html — Neu Edit") and not app.title_has("外部"), repr(after)))
    app.stop()
    return results


def links_led_elsewhere(d, work):
    """Links moved to files of another kind, not there yet, or open in another tab."""
    results = []
    settle = 0.6
    a = work / "a.env"

    # 40. A link moved to a page that is not UTF-8: not shown, marked.
    (work / "pages3").mkdir(exist_ok=True)
    (work / "pages1").mkdir(exist_ok=True)
    page1 = work / "pages1" / "page.html"
    page1.write_text(COLOR_PAGE, encoding="utf-8")
    link = work / "link.html"
    page3 = work / "pages3" / "page3.html"
    page3.write_bytes(GREEN_PAGE.encode() + b"\xff")
    replace_link(link, page1)
    app = App(d, link, title="link.html — Neu Edit")
    time.sleep(1.0)
    replace_link(link, page3)
    time.sleep(1.5)
    kept = app.pixel(300, 300)
    results.append(check("an HTML link moved to a page that is not UTF-8 keeps the page shown, marked",
                         kept == RED and app.title_has("link.html（外部で変更） — Neu Edit"), repr(kept)))
    app.stop()

    # 41. A link moved to a file not made yet, in a folder that is there and one that is
    # not: the file is taken in once it is made, and watched from then on.
    old_file = work / "old.env"
    old_file.write_bytes(b"O=1\n")
    entry = work / "entry.env"
    entry.unlink(missing_ok=True)
    entry.symlink_to(old_file)
    later = work / "later"
    shutil.rmtree(later, ignore_errors=True)
    later.mkdir()
    app = App(d, entry)
    replace_link(entry, later / "new.env")
    time.sleep(settle)
    missing = app.title_has("entry.env（削除済み）")
    (later / "new.env").write_bytes(b"N=1\n")
    time.sleep(settle)
    made = app.title_has("entry.env — Neu Edit") and not app.title_has("削除")
    (later / "new.env").write_bytes(b"N=22\n")
    time.sleep(settle)
    app.keys("Control_L", "Home")
    app.keys("x")
    app.keys("Control_L", "s")
    time.sleep(0.5)
    results.append(check("a link moved to a file not made yet takes it in once made",
                         missing and made and (later / "new.env").read_bytes() == b"xN=22\n",
                         f"marked {missing}, then clear {made}, {(later / 'new.env').read_bytes()!r}"))
    later2 = work / "later2"
    shutil.rmtree(later2, ignore_errors=True)
    replace_link(entry, later2 / "new.env")
    time.sleep(settle)
    missing = app.title_has("entry.env（削除済み）")
    later2.mkdir()
    (later2 / "new.env").write_bytes(b"M=1\n")
    time.sleep(1.6)  # the folder is watched on the next try, within a second
    app.keys("Control_L", "Home")
    app.keys("y")
    app.keys("Control_L", "s")
    time.sleep(0.5)
    results.append(check("…and one in a folder not made yet", missing and (later2 / "new.env").read_bytes() == b"yM=1\n",
                         f"marked {missing}, {(later2 / 'new.env').read_bytes()!r}"))
    app.stop()

    # 42. A hidden page taken in, then changed to something not UTF-8: shown again, it
    # shows what the document took, not the file it refused.
    main_page = work / "main.html"
    main_page.write_text(COLOR_PAGE, encoding="utf-8")
    a.write_bytes(b"A=1\n")
    app = App(d, a, main_page, title="main.html — Neu Edit")
    time.sleep(1.0)
    app.keys("Control_L", "Tab")
    main_page.write_text(COLOR_PAGE + "<!-- taken -->", encoding="utf-8")
    time.sleep(1.0)
    main_page.write_bytes(GREEN_PAGE.encode() + b"\xff")
    time.sleep(1.0)
    app.keys("Control_L", "Tab")
    time.sleep(1.0)
    shown = app.pixel(300, 300)
    results.append(check("a hidden page shows what was taken in, not a change refused later",
                         shown == RED and app.title_has("main.html（外部で変更） — Neu Edit"), repr(shown)))
    app.stop()

    # 43. A link that leads nowhere, named again: the open tab is selected, both after
    # the watch told the document and before.
    origin = work / "origin.txt"
    origin.write_bytes(b"origin\n")
    go = work / "go.txt"
    go.unlink(missing_ok=True)
    go.symlink_to(origin)
    app = App(d, go)
    app.keys("Control_L", "Home")
    app.keys("x")
    replace_link(go, work / "missing.txt")
    time.sleep(settle)
    code, _ = run_ne(go)
    time.sleep(0.5)
    results.append(check("a broken link named again selects its tab", code == 0
                         and app.title_has("• go.txt（削除済み） — Neu Edit"), f"exit {code}"))
    replace_link(go, work / "missing2.txt")
    code, _ = run_ne(go)
    time.sleep(0.5)
    results.append(check("…also before the watch tells it the link moved", code == 0
                         and app.title_has("• go.txt"), f"exit {code}"))
    app.stop()

    # 44, 45. A hidden page taken in, then replaced by a link to a page that is not UTF-8,
    # or deleted: shown again, it shows what the document took. The page is known by its
    # URL, not by the file that URL now leads to.
    other_page = work / "other.html"
    other_page.write_bytes(GREEN_PAGE.encode() + b"\xff")
    for name, change, mark in [
        ("replaced by a link", lambda: replace_link(main_page, other_page), "外部で変更"),
        ("deleted", main_page.unlink, "削除済み"),
    ]:
        main_page.unlink(missing_ok=True)
        main_page.write_text(COLOR_PAGE, encoding="utf-8")
        app = App(d, a, main_page, title="main.html — Neu Edit")
        time.sleep(1.0)
        app.keys("Control_L", "Tab")
        main_page.write_text(COLOR_PAGE + "<!-- taken -->", encoding="utf-8")
        time.sleep(1.0)
        change()
        time.sleep(1.0)
        app.keys("Control_L", "Tab")
        time.sleep(1.0)
        shown = app.pixel(300, 300)
        results.append(check(f"a hidden page {name} shows what was taken in",
                             shown == RED and app.title_has(f"main.html（{mark}） — Neu Edit"), repr(shown)))
        app.stop()

    # 46. A link that came to lead to a file open in another tab: naming that file selects
    # its own tab, not the link's.
    new_file = work / "new.txt"
    new_file.write_bytes(b"new\n")
    replace_link(go, origin)
    app = App(d, go, new_file, title="new.txt — Neu Edit")
    app.keys("Control_L", "Home")
    app.keys("x")
    time.sleep(0.3)
    edited = app.title_has("• new.txt — Neu Edit")
    app.keys("Control_L", "Tab")
    time.sleep(0.3)
    replace_link(go, new_file)
    time.sleep(settle)
    on_link = app.title_has("go.txt — Neu Edit")
    code, _ = run_ne(new_file)
    time.sleep(0.5)
    results.append(check("a file that a link came to lead to selects its own tab",
                         edited and on_link and code == 0 and app.title_has("• new.txt — Neu Edit"),
                         f"edited {edited}, on the link {on_link}, exit {code}"))
    app.stop()

    # 47, 48. A link named `.html` that leads to a data file is not shown as a page:
    # neither when opened, nor when it comes to lead there while a page is shown.
    data = work / "data.json"
    data.write_text(COLOR_PAGE, encoding="utf-8")
    shown_page = work / "shown.html"
    shown_page.unlink(missing_ok=True)
    shown_page.symlink_to(data)
    app = App(d, shown_page)
    time.sleep(1.0)
    shown = app.pixel(300, 300)
    results.append(check("a page link that leads to a data file is not shown",
                         shown is not None and shown != RED, repr(shown)))
    # 49. Named on its own, that data file opens in a tab of its own.
    code, _ = run_ne(data)
    time.sleep(0.8)
    results.append(check("…and the data file named on its own opens in its own tab",
                         code == 0 and app.title_has("data.json — Neu Edit"), f"exit {code}"))
    app.stop()
    real_page = work / "real.html"
    real_page.write_text(COLOR_PAGE, encoding="utf-8")
    data.write_text(GREEN_PAGE, encoding="utf-8")
    replace_link(shown_page, real_page)
    app = App(d, shown_page)
    time.sleep(1.0)
    before = app.pixel(300, 300)
    replace_link(shown_page, data)
    time.sleep(1.5)
    after = app.pixel(300, 300)
    results.append(check("…nor once the link comes to lead to one", before == RED and after == RED
                         and app.title_has("shown.html（外部で変更） — Neu Edit"), f"{before!r} → {after!r}"))
    # 50. That data file named on its own opens in a tab of its own too.
    code, _ = run_ne(data)
    time.sleep(0.8)
    results.append(check("…and the data file it came to lead to opens in its own tab",
                         code == 0 and app.title_has("data.json — Neu Edit"), f"exit {code}"))
    app.stop()

    return results


def saving_through_moved_links(d, work):
    """What a page saves to, and what it is made from, when its
    link moves."""
    return saving_to_moved_links(d, work) + making_pages_of_moved_links(d, work)


def edited_page_led_to_data(d, work):
    """Open an HTML link, edit it, and point the link at a data file holding the bytes
    the page was read from. Returns the app and the data file."""
    keep = work / "keep.html"
    same = work / "same.json"
    keep.write_text('"<p>same</p>"', encoding="utf-8")
    same.write_text('"<p>same</p>"', encoding="utf-8")
    edited_page = work / "edited.html"
    edited_page.unlink(missing_ok=True)
    edited_page.symlink_to(keep)
    app = App(d, edited_page)
    time.sleep(1.0)
    app.keys("Control_L", "e")
    app.keys("x")
    replace_link(edited_page, same)
    time.sleep(0.6)
    return app, same


def saving_to_moved_links(d, work):
    """51, 52. Neither Ctrl+S nor "save and close" writes a data file an edited page's
    link came to lead to, holding the same bytes; the edits stay."""
    results = []
    app, same = edited_page_led_to_data(d, work)
    app.keys("Control_L", "s")
    time.sleep(0.5)
    untouched = same.read_bytes() == b'"<p>same</p>"'
    if untouched:
        app.keys("Return")  # the report
        time.sleep(0.5)
    results.append(check("saving a page whose link leads to a data file leaves it alone",
                         untouched and app.title_has("• edited.html"), repr(same.read_bytes())))
    app.stop()

    app, same = edited_page_led_to_data(d, work)
    app.keys("Control_L", "w")
    time.sleep(0.5)
    app.keys("Return")  # save and close
    time.sleep(0.5)
    kept = app.wait(1) is None
    if kept:
        app.keys("Return")  # the report
        time.sleep(0.5)
    results.append(check("…and so does saving it to close, which keeps the tab and its edits",
                         same.read_bytes() == b'"<p>same</p>"' and kept and app.title_has("• edited.html"),
                         f"open {kept}, {same.read_bytes()!r}"))
    app.stop()
    return results


def making_pages_of_moved_links(d, work):
    """53. A link that moves to a data file right after the page is read, then back: the
    page shows what was read, is watched, and takes the next change. The page is large,
    so that the link moves before the page is made."""
    results = []
    big = work / "big.html"
    big.write_text(COLOR_PAGE + "<!--" + "x" * 6_000_000 + "-->", encoding="utf-8")
    moved = work / "moved.json"
    moved.write_text('"x"', encoding="utf-8")
    racing = work / "racing.html"
    racing.unlink(missing_ok=True)
    racing.symlink_to(big)
    mover = when_read(big, lambda: replace_link(racing, moved))
    app = App(d, racing)
    mover.join()
    time.sleep(1.0)
    first = app.pixel(300, 300)
    replace_link(racing, big)
    time.sleep(1.5)
    back = app.pixel(300, 300)
    big.write_text(GREEN_PAGE, encoding="utf-8")
    time.sleep(1.5)
    changed = app.pixel(300, 300)
    results.append(check("a link moved just after the page was read is followed back",
                         first == RED and back == RED and changed == GREEN
                         and app.title_has("racing.html — Neu Edit") and not app.title_has("外部"),
                         f"{first!r}, {back!r}, {changed!r}"))
    app.stop()
    return results


TALL_PAGE = """<!doctype html><meta charset="utf-8"><style>
html, body { margin: 0 } .top { height: 3000px; background: #f00 } .bottom { height: 3000px; background: #0f0 }
</style><div class="top"></div><div class="bottom"></div>"""


def screen_size():
    info = subprocess.run(["xwininfo", "-root"], capture_output=True, text=True).stdout
    return (int(re.search(r"Width:\s+(\d+)", info).group(1)),
            int(re.search(r"Height:\s+(\d+)", info).group(1)))


def new_window(d, app, title):
    """The window titled `title` that a tab of `app` moves into, driven as an App.

    Until the tab has moved, the window it is in has the same title: that one does not count, and
    is waited for to have another."""
    others = lambda: [win for win in windows_titled(title) if win != app.win]
    if not wait_for(others, 5.0):
        return None
    win = others()[0]
    wait_for(lambda: active_window() == win, 2.0)
    wait_for(lambda: app.win not in windows_titled(title), 2.0)
    return App.attach(d, app.proc, win)


class FileDialog:
    """The file dialog of a bus of its own, answered by the test (tools/fake_portal.py), so
    that the desktop's is not used even when the checks run on a desktop."""

    def __init__(self, folder):
        self.folder = folder
        folder.mkdir()
        self.bus = subprocess.Popen(["dbus-daemon", "--session", "--nofork", "--print-address=1"],
                                    stdout=subprocess.PIPE, text=True)
        self.env = {"DBUS_SESSION_BUS_ADDRESS": self.bus.stdout.readline().strip()}
        # The system's Python: another one may not have PyGObject.
        self.portal = subprocess.Popen(["/usr/bin/python3", "-I", str(ROOT / "tools" / "fake_portal.py"), str(folder)],
                                       env=dict(os.environ, **self.env))
        if not wait_for(lambda: (folder / "ready").exists()):
            self.stop()
            raise SystemExit("the stand-in for the file dialog did not start (is python3-gi installed?)")

    def asked(self):
        log = self.folder / "asked"
        return len(log.read_text().splitlines()) if log.exists() else 0

    def offered(self):
        """The name and the folder that the last dialog offered to save with."""
        return tuple((self.folder / "asked").read_text().splitlines()[-1].split("\t")[1:])

    def asked_again(self, before):
        return wait_for(lambda: self.asked() > before, 3.0)

    def answer(self, *paths):
        """Choose `paths`, or cancel without any."""
        part = self.folder / "part"
        part.write_text("".join(f"{path}\n" for path in paths))
        part.rename(self.folder / "answer")
        wait_for(lambda: not (self.folder / "answer").exists())
        time.sleep(0.5)

    def fail_next(self):
        (self.folder / "mode").touch()

    def stop(self):
        for process in (self.portal, self.bus):
            process.terminate()
            process.wait(3)


def blank_window(d, env):
    """`neuedit` started without a file."""
    proc = subprocess.Popen([BINARY, "--foreground"], env=dict(NE_ENV, **env), stdout=subprocess.DEVNULL,
                            stderr=subprocess.PIPE, text=True)
    app = App.attach(d, proc, None)
    if not wait_for(lambda: find_window(BLANK) is not None, 10.0):
        app.stop()
        raise SystemExit("no window without a file")
    app.win = find_window(BLANK)
    time.sleep(1.0)
    activate(d, app.win)
    return app


BLANK = "Neu Edit"


def choosing_files(d, work):
    """`neuedit` without a file, and choosing files in the system's dialog."""
    results = []
    title = lambda name: f"{name} — Neu Edit"
    open_titles = lambda: sorted(window_titles())
    names = ["first.txt", "second.txt", "third.txt", "日本語 と空白.txt"]
    first, second, third, fourth = files = [work / name for name in names]
    for file in files:
        file.write_text(f"{file.name}\n")
    page = work / "choose.html"
    page.write_text(COLOR_PAGE)
    dialog = FileDialog(work / "dialog")
    try:
        app = blank_window(d, dialog.env)
        code, _ = run_ne()
        results.append(check("neuedit without a file opens one window, and shows it again the next time",
                             code == 0 and open_titles() == [BLANK], f"{code} {open_titles()}"))
        light = app.pixel(550, 700)
        # The colors of its letter and its particle, for a light and a dark background.
        logo = lambda colors: wait_for(lambda: colors <= {c for y in range(200, 600, 2) for c in app.row(y)})
        light_logo = logo({0x41325D, 0xAE3D36})
        app.keys("Control_L", "Shift_L", "t")
        results.append(check("the theme can be switched without a file",
                             LIGHT(light) and wait_for(lambda: DARK(app.pixel(550, 700)))))
        results.append(check("the logo is shown, in the colors for the theme",
                             light_logo and logo({0xF9F6E9, 0xFFA38D})))
        app.keys("Control_L", "Shift_L", "t")

        app.keys("Control_L", "o")
        asked = dialog.asked_again(0)
        app.keys("Control_L", "o")
        time.sleep(0.5)
        once = dialog.asked() == 1
        dialog.answer()
        results.append(check("Ctrl+O asks for files once, and cancelling changes nothing",
                             asked and once and open_titles() == [BLANK], f"{dialog.asked()} {open_titles()}"))

        app.keys("Control_L", "o")
        dialog.asked_again(1)
        dialog.answer(first, fourth)
        opened = wait_for(lambda: find_window(title(fourth.name)) == app.win)
        app.keys("Control_L", "Tab")
        results.append(check("the files chosen become tabs of the window that had none",
                             opened and wait_for(lambda: open_titles() == [title(first.name)]), f"{open_titles()}"))

        app.click(*OPEN_BUTTON)
        by_button = dialog.asked_again(2)
        dialog.answer(page)
        shown = wait_for(lambda: app.pixel(550, 400) == RED)
        app.click(550, 400)
        app.keys("Control_L", "o")
        in_page = dialog.asked_again(3)
        dialog.answer(first)
        results.append(check("the button and, in a page, Ctrl+O ask too; a file open already is shown",
                             by_button and shown and in_page and wait_for(lambda: open_titles() == [title(first.name)]),
                             f"{by_button} {shown} {in_page} {open_titles()}"))

        app.keys("End")
        app.keys("x")
        app.keys("Control_L", "w")
        time.sleep(0.5)
        before = dialog.asked()
        app.keys("Control_L", "o")
        time.sleep(0.5)
        results.append(check("Ctrl+O does nothing while a question is open", dialog.asked() == before))
        app.keys("Escape")
        app.keys("Control_L", "s")

        dialog.fail_next()
        app.keys("Control_L", "o")
        dialog.asked_again(before)
        time.sleep(0.5)
        told = app.proc.poll() is None
        app.keys("Control_L", "o")
        again = dialog.asked_again(before + 1)
        dialog.answer(second)
        results.append(check("after a dialog that failed the next one works",
                             told and again and wait_for(lambda: open_titles() == [title(second.name)]),
                             f"{open_titles()}"))

        # The new window is the last one opened; the files go to the one they were chosen in.
        app.keys("Control_L", "Shift_L", "n")
        moved = new_window(d, app, title(second.name))
        wait_for(lambda: len(open_titles()) == 2)
        activate(d, app.win)
        before = dialog.asked()
        app.keys("Control_L", "o")
        dialog.asked_again(before)
        activate(d, moved.win)
        dialog.answer(third)
        results.append(check("files go to the window they were chosen in, not to the last one opened",
                             wait_for(lambda: find_window(title(third.name)) == app.win)
                             and find_window(title(second.name)) == moved.win, f"{open_titles()}"))
        app.stop()
        wait_for(lambda: not open_titles())

        app = blank_window(d, dialog.env)
        code, _ = run_ne(first, second)
        results.append(check("files given to a running neuedit go to its window without one",
                             code == 0 and find_window(title(second.name)) == app.win and len(open_titles()) == 1,
                             f"{code} {open_titles()}"))
        app.stop()
        wait_for(lambda: not open_titles())

        config = work / "config" / "neuedit"
        config.mkdir(parents=True)
        (config / "config.toml").write_text('window = "windows"\n')
        app = blank_window(d, dict(dialog.env, XDG_CONFIG_HOME=str(config.parent)))
        app.keys("Control_L", "o")
        dialog.asked_again(dialog.asked() - 1)
        dialog.answer(first, second)
        both = wait_for(lambda: open_titles() == sorted([title(first.name), title(second.name)]))
        results.append(check("with a window for each file, the one without a file takes the first",
                             both and find_window(title(first.name)) == app.win, f"{open_titles()}"))
        app.stop()
        wait_for(lambda: not open_titles())

        app = blank_window(d, dialog.env)
        app.keys("Control_L", "w")
        results.append(check("Ctrl+W closes a window without a file, and the app ends", app.wait(5) == 0))
    finally:
        dialog.stop()
    return results


def write_text(app, text):
    """Type `text`: small letters, digits, spaces, line ends, and `#` for a heading."""
    names = {" ": ("space",), "\n": ("Return",), "#": ("Shift_L", "3")}
    for character in text:
        app.keys(*names.get(character, (character,)))


def save_with(app, dialog, path, *keys):
    """Press `keys` and choose `path`, or cancel. Returns the name and the folder offered."""
    before = dialog.asked()
    app.keys(*(keys or ("Control_L", "s")))
    offered = dialog.offered() if dialog.asked_again(before) else None
    dialog.answer(*([path] if path else []))
    return offered


def titled(name):
    return f"{name} — Neu Edit"


def usual_mode():
    """What a program gives the files it makes."""
    umask = os.umask(0)
    os.umask(umask)
    return 0o666 & ~umask


def mode_of(path):
    return path.stat().st_mode & 0o7777


def new_files(d, work):
    """Documents without a file (Ctrl+N), and saving them."""
    results = []
    root = work / "new-files"
    root.mkdir()
    note = root / "note.md"
    note.write_text("# Note\n")
    dialog = FileDialog(work / "new-dialog")
    try:
        app = blank_window(d, dialog.env)
        app.keys("Control_L", "n")
        first = wait_for(lambda: app.title_has(titled("無題")))
        app.keys("Control_L", "n")
        second = wait_for(lambda: app.title_has(titled("無題 2")))
        app.keys("Control_L", "w")
        app.keys("Control_L", "n")
        results.append(check("Ctrl+N opens untitled tabs in the window without a file; a number is used again",
                             first and second and app.title_has(titled("無題 2")) and len(window_titles()) == 1, f"{window_titles()}"))
        app.keys("Control_L", "w")
        app.keys("Control_L", "w")
        results.append(check("empty ones close without a question", app.wait(5) == 0))
        app.stop()

        app = blank_window(d, dialog.env)
        app.keys("Tab")
        app.keys("Tab")
        app.keys("Return")
        by_button = wait_for(lambda: app.title_has(titled("無題")))
        write_text(app, "a")
        results.append(check("the button of the window without a file does the same, and the text has the keyboard",
                             by_button and wait_for(lambda: app.title_has("• 無題")), f"{window_titles()}"))
        app.stop()
        wait_for(lambda: not window_titles())

        app = App(d, note, env=dialog.env)
        app.keys("Control_L", "n")
        write_text(app, "# plan b\n")
        offered = save_with(app, dialog, None)
        results.append(check("saving asks where: the name is the heading, the folder that of the last file",
                             offered == ("plan b.md", str(root)), f"{offered}"))
        results.append(check("cancelled, it stays as it was",
                             app.title_has("• 無題") and [file.name for file in root.iterdir()] == ["note.md"], f"{window_titles()}"))
        made = root / "計画 b.md"
        save_with(app, dialog, made)
        saved = wait_for(lambda: app.title_has(titled(made.name)))
        results.append(check("saved, the tab is that file",
                             saved and made.read_text() == "# plan b\n" and not app.title_has("•"), f"{window_titles()}"))
        results.append(check("it can be read by those who can read any new file", mode_of(made) == usual_mode(), oct(mode_of(made))))
        write_text(app, "c")
        asked = dialog.asked()
        app.keys("Control_L", "s")
        time.sleep(0.4)
        results.append(check("from then on it is saved without asking, where the cursor was",
                             made.read_text() == "# plan b\nc" and dialog.asked() == asked, repr(made.read_text())))
        for _ in range(12):
            app.keys("Control_L", "z")
        app.keys("Control_L", "s")
        time.sleep(0.4)
        results.append(check("undo goes back to before it was a file", made.read_text() == "", repr(made.read_text())))
        made.write_text("# other\n")
        time.sleep(1.5)
        app.keys("Control_L", "End")
        write_text(app, "d")
        app.keys("Control_L", "s")
        time.sleep(0.4)
        results.append(check("what others write to it is seen", made.read_text() == "# other\nd", repr(made.read_text())))
        app.stop()
        wait_for(lambda: not window_titles())

        # A picture beside the file is found once there is a place to look for it.
        (root / "red.png").write_bytes(png(300, 200, RED))
        config = work / "new-config" / "neuedit"
        config.mkdir(parents=True)
        shown = lambda: any(RED in app.row(y) for y in range(60, 500, 20))
        app = App(d, note, env=dialog.env)
        app.keys("Control_L", "n")
        write_text(app, "# p\n\n")
        for keys in (("Shift_L", "1"), ("bracketleft",), ("bracketright",), ("Shift_L", "9")):
            app.keys(*keys)
        write_text(app, "red")
        app.keys("period")
        write_text(app, "png")
        app.keys("Shift_L", "0")
        app.keys("Control_L", "e")
        time.sleep(1.0)
        before = shown()
        save_with(app, dialog, root / "p.md")
        results.append(check("a picture named beside it is shown once it is saved",
                             not before and wait_for(shown), f"{before} {(root / 'p.md').read_text()!r}"))
        app.stop()
        wait_for(lambda: not window_titles())

        (config / "config.toml").write_text('window = "windows"\nnew_file = "text"\n')
        app = App(d, note, env=dict(dialog.env, XDG_CONFIG_HOME=str(config.parent)))
        app.keys("Control_L", "n")
        apart = wait_for(lambda: sorted(window_titles()) == sorted([titled("note.md"), titled("無題")]))
        other = App.attach(d, app.proc, find_window(titled("無題")))
        activate(d, other.win)
        write_text(other, "# a")
        offered = save_with(other, dialog, None)
        results.append(check("with a window for each file it opens in one of its own, as text if so set",
                             apart and offered == ("無題.txt", str(root)), f"{offered} {window_titles()}"))
        app.stop()
    finally:
        dialog.stop()
    return results


def closing_new_files(d, work):
    """Closing and quitting with untitled documents."""
    results = []
    root = work / "closing-new"
    root.mkdir()
    note = root / "note.md"
    note.write_text("# Note\n")
    dialog = FileDialog(work / "closing-new-dialog")

    def press(app, *keys):
        """Answer a question. It opens on "save"; Tab goes to "cancel", and then to "do not save"."""
        time.sleep(0.3)
        for key in keys:
            app.keys(key)
        time.sleep(0.3)

    try:
        app = App(d, note, env=dialog.env)
        app.keys("Control_L", "n")
        write_text(app, "one")
        app.keys("Control_L", "w")
        press(app, "Escape")
        kept = app.title_has("• 無題")
        app.keys("Control_L", "w")
        before = dialog.asked()
        press(app, "Return")
        asked = dialog.asked_again(before)
        dialog.answer()
        results.append(check("closing one asks; cancelling the question or the dialog keeps it",
                             kept and asked and app.title_has("• 無題"), f"{kept} {asked} {window_titles()}"))
        app.keys("Control_L", "w")
        before = dialog.asked()
        press(app, "Return")
        dialog.asked_again(before)
        dialog.answer(root / "one.md")
        results.append(check("saved in the dialog, it closes",
                             wait_for(lambda: app.title_has(titled("note.md"))) and (root / "one.md").read_text() == "one", f"{window_titles()}"))
        app.keys("Control_L", "n")
        write_text(app, "x")
        app.keys("Control_L", "w")
        press(app, "Tab", "Tab", "Return")
        results.append(check("not to save it closes it too",
                             wait_for(lambda: app.title_has(titled("note.md"))) and len(list(root.iterdir())) == 2, f"{window_titles()}"))

        app.keys("Control_L", "n")
        write_text(app, "a")
        app.keys("Control_L", "n")
        write_text(app, "b")
        before = dialog.asked()
        app.keys("Control_L", "q")
        press(app, "Return")
        dialog.asked_again(before)
        dialog.answer(root / "a.md")
        again = dialog.asked_again(before + 1)
        dialog.answer()
        time.sleep(0.5)
        results.append(check("cancelling the dialog of the second when quitting keeps the app, and the first is saved",
                             again and app.wait(1) is None and (root / "a.md").exists() and app.title_has("•"), f"{again} {window_titles()}"))
        before = dialog.asked()
        app.keys("Control_L", "q")
        press(app, "Return")
        dialog.asked_again(before)
        dialog.answer(root / "b.md")
        texts = lambda: sorted(file.read_text() for file in (root / "a.md", root / "b.md") if file.exists())
        results.append(check("quitting saves the other where it is told, and ends", app.wait(5) == 0 and texts() == ["a", "b"], f"{texts()}"))
        app.stop()
    finally:
        dialog.stop()
    return results


def saving_as(d, work):
    """Saving a file under another name (Ctrl+Shift+S)."""
    results = []
    root = work / "saving-as"
    (root / "other").mkdir(parents=True)
    dialog = FileDialog(work / "saving-as-dialog")
    save_as = ("Control_L", "Shift_L", "s")
    try:
        usual = usual_mode()
        for mode in (0o600, 0o640, 0o644, 0o664, 0o755):
            source, copy = root / f"from-{mode:o}.txt", root / f"to-{mode:o}.txt"
            source.write_text("s\n")
            source.chmod(mode)
            app = App(d, source, env=dialog.env)
            write_text(app, "x")
            offered = save_with(app, dialog, copy, *save_as)
            saved = wait_for(lambda: app.title_has(titled(copy.name)))
            wanted = usual & mode & 0o666 | 0o600
            results.append(check(f"a copy of a file with mode {mode:o} is open to nobody else",
                                 saved and offered == (source.name, str(root)) and mode_of(copy) == wanted
                                 and (source.read_text(), copy.read_text(), mode_of(source)) == ("s\n", "xs\n", mode),
                                 f"{offered} {oct(mode_of(copy)) if copy.exists() else None} {window_titles()}"))
            app.stop()
            wait_for(lambda: not window_titles())

        one, two = root / "one.txt", root / "two.txt"
        one.write_text("1\n")
        two.write_text("2\n")
        app = App(d, two, one, title=titled(one.name), env=dialog.env)
        write_text(app, "x")
        save_with(app, dialog, two, *save_as)
        app.keys("Return")
        time.sleep(0.4)
        results.append(check("a file open in another tab is not written over",
                             two.read_text() == "2\n" and app.title_has("• one.txt"), f"{window_titles()}"))
        app.keys("Control_L", "Shift_L", "n")
        apart = wait_for(lambda: len(window_titles()) == 2)
        app = App.attach(d, app.proc, find_window("• " + titled("one.txt")) or app.win)
        activate(d, app.win)
        save_with(app, dialog, two, *save_as)
        app.keys("Return")
        time.sleep(0.4)
        results.append(check("nor one open in another window",
                             apart and two.read_text() == "2\n" and app.title_has("• one.txt"), f"{window_titles()}"))
        save_with(app, dialog, one, *save_as)
        results.append(check("its own file is simply saved",
                             one.read_text() == "x1\n" and wait_for(lambda: app.title_has(titled("one.txt"))), f"{window_titles()}"))
        there = root / "there.txt"
        there.write_text("old\n")
        there.chmod(0o600)
        save_with(app, dialog, there, *save_as)
        results.append(check("a file the dialog agreed to replace is, and its mode stays",
                             wait_for(lambda: app.title_has(titled("there.txt"))) and there.read_text() == "x1\n"
                             and mode_of(there) == 0o600, f"{window_titles()} {oct(mode_of(there))}"))
        save_with(app, dialog, root / "no-such-folder" / "a.txt", *save_as)
        app.keys("Return")
        time.sleep(0.4)
        results.append(check("where it cannot be saved it stays the file it was", app.title_has(titled("there.txt")), f"{window_titles()}"))
        app.stop()
        wait_for(lambda: not window_titles())

        page = root / "page.txt"
        page.write_text(COLOR_PAGE)
        app = App(d, page, env=dialog.env)
        save_with(app, dialog, root / "other" / "page.html", *save_as)
        app.keys("Control_L", "e")
        rendered = wait_for(lambda: app.pixel(550, 500) == RED)
        app.click(550, 500)
        save_with(app, dialog, root / "other" / "again.txt", *save_as)
        plain = wait_for(lambda: app.title_has(titled("again.txt"))) and wait_for(lambda: app.pixel(550, 500) != RED)
        results.append(check("text saved as HTML can be shown as a page, and saved as text is text again",
                             rendered and plain and (root / "other" / "again.txt").read_text() == COLOR_PAGE, f"{rendered} {plain} {window_titles()}"))
        app.stop()
        wait_for(lambda: not window_titles())

        shot = root / "shot.png"
        shot.write_bytes(png(30, 20, RED))
        app = App(d, shot, env=dialog.env)
        before = dialog.asked()
        app.keys(*save_as)
        time.sleep(0.5)
        results.append(check("a picture is not offered to be saved", dialog.asked() == before))
        app.stop()
    finally:
        dialog.stop()
    return results


def nothing_is_lost(d, work):
    """Saving while files, links and permissions change, and text is typed, behind the dialog."""
    results = []
    root = work / "nothing-is-lost"
    root.mkdir()
    dialog = FileDialog(work / "nothing-is-lost-dialog")
    save_as = ("Control_L", "Shift_L", "s")

    def stop(app):
        app.stop()
        wait_for(lambda: not window_titles())

    def ask(app, *keys):
        before = dialog.asked()
        app.keys(*keys)
        return dialog.asked_again(before)

    try:
        link, first, second = root / "link.txt", root / "first.txt", root / "second.txt"
        first.write_text("same\n")
        second.write_text("same\n")
        link.symlink_to(first)
        app = App(d, second, link, title=titled(link.name), env=dialog.env)
        write_text(app, "x")
        asked = ask(app, *save_as)
        link.unlink()
        link.symlink_to(second)
        dialog.answer(first)
        saved = wait_for(lambda: first.read_text() == "xsame\n")
        results.append(check("the file chosen is written, though the document's link has moved to another tab's",
                             asked and saved and second.read_text() == "same\n", f"{first.read_text()!r} {second.read_text()!r}"))
        stop(app)

        link.unlink()
        link.symlink_to(first)
        first.write_text("same\n")
        app = App(d, second, link, title=titled(link.name), env=dialog.env)
        write_text(app, "x")
        ask(app, *save_as)
        link.unlink()
        link.symlink_to(second)
        dialog.answer(link)
        time.sleep(0.5)
        results.append(check("its own name is not written to when that is another tab's file by now",
                             (first.read_text(), second.read_text()) == ("same\n", "same\n") and app.title_has("• link.txt"),
                             f"{second.read_text()!r} {window_titles()}"))
        stop(app)

        private, copy = root / "private.txt", root / "copy.txt"
        private.write_text("private\n")
        private.chmod(0o600)
        app = App(d, private, env=dialog.env)
        write_text(app, "x")
        public = root / "public"
        public.write_text("public\n")
        public.chmod(0o644)
        public.replace(private)
        save_with(app, dialog, copy, *save_as)
        saved = wait_for(lambda: app.title_has(titled(copy.name)))
        results.append(check("a private file is not copied for all to read, though its path is a public one by now",
                             saved and mode_of(copy) == 0o600, f"{oct(mode_of(copy)) if copy.exists() else None}"))

        late = root / "late.txt"
        asked = ask(app, *save_as)
        late.write_text("theirs\n")
        dialog.answer(late)
        time.sleep(0.5)
        kept = late.read_text() == "theirs\n"
        app.keys("Return")  # The question opens on "cancel".
        time.sleep(0.3)
        kept = kept and late.read_text() == "theirs\n" and app.title_has(titled(copy.name))
        save_with(app, dialog, late, *save_as)
        results.append(check("a file that came while the dialog was open is asked about",
                             asked and kept and wait_for(lambda: late.read_text() == "xprivate\n"), f"{late.read_text()!r} {window_titles()}"))
        stop(app)

        drawing, narrow = root / "wide.svg", root / "narrow.svg"
        drawing.write_text(svg('<rect width="600" height="400" fill="#ff0000"/>').replace('width="600', 'width="\n600', 1))
        app = App(d, drawing, env=dialog.env)
        wide = wait_for(lambda: app.pixel(250, 420) == RED)
        app.keys("Control_L", "e")
        time.sleep(0.5)
        for key in ("Down", "Home", "Delete", "2"):
            app.keys(key)
        save_with(app, dialog, narrow, *save_as)
        saved = wait_for(lambda: app.title_has(titled(narrow.name)))
        app.keys("Control_L", "e")
        results.append(check("an SVG saved under another name is shown in its new size",
                             wide and saved and wait_for(lambda: app.pixel(450, 420) == RED) and app.pixel(250, 420) != RED,
                             f"{wide} {saved} {[hex(app.pixel(x, 420)) for x in (250, 450)]}"))
        stop(app)
    finally:
        dialog.stop()
    return results


def saving_where_a_link_led(d, work):
    """A document's link comes to lead to another file that holds the same: that is not written unasked."""
    results = []
    root = work / "saving-where-a-link-led"
    root.mkdir()
    dialog = FileDialog(work / "saving-where-a-link-led-dialog")
    link, first, second = root / "link.txt", root / "first.txt", root / "second.txt"
    texts = lambda: (first.read_text(), second.read_text())
    same = ("same\n", "same\n")

    def edited(*others):
        """The link is open and edited, and leads to the second file since."""
        first.write_text("same\n")
        second.write_text("same\n")
        replace_link(link, first)
        app = App(d, *others, link, title=titled(link.name), env=dialog.env)
        write_text(app, "x")
        replace_link(link, second)
        time.sleep(0.7)
        return app

    def stop(app):
        app.stop()
        wait_for(lambda: not window_titles())

    def answer(app, *keys):
        time.sleep(0.5)
        if app.proc.poll() is None:
            for key in keys:
                app.keys(key)
            time.sleep(0.4)

    try:
        app = edited(second)
        app.keys("Control_L", "s")
        answer(app, "Return")
        results.append(check("Ctrl+S does not write another tab's file that the link has come to lead to",
                             texts() == same and app.title_has("• link.txt"), f"{texts()} {window_titles()}"))
        app.keys("Control_L", "w")
        answer(app, "Return")  # save and close
        answer(app, "Return")  # the report
        results.append(check("…nor does saving it to close, which keeps the tab",
                             texts() == same and app.title_has("• link.txt"), f"{texts()} {window_titles()}"))
        stop(app)

        app = edited()
        app.keys("Control_L", "s")
        answer(app, "Return")  # The question opens on "cancel".
        kept = texts() == same and app.title_has("• link.txt")
        app.keys("Control_L", "s")
        answer(app, "Tab", "Tab", "Return")
        results.append(check("one that is not open is asked about, and written if agreed to",
                             kept and texts() == ("same\n", "xsame\n") and app.title_has(titled(link.name)),
                             f"{kept} {texts()} {window_titles()}"))
        stop(app)

        app = edited()
        app.keys("Control_L", "q")
        answer(app, "Return")  # save
        asked = app.proc.poll() is None and texts() == same
        answer(app, "Tab", "Tab", "Return")
        results.append(check("quitting asks about it too, and ends once it is saved",
                             asked and app.wait(5) == 0 and texts() == ("same\n", "xsame\n"), f"{asked} {texts()}"))
        stop(app)

        first.write_text("same\n")
        second.write_text("same\n")
        replace_link(link, first)
        app = App(d, link, env=dialog.env)
        write_text(app, "x")
        save_with(app, dialog, first, "Control_L", "Shift_L", "s")
        named = wait_for(lambda: app.title_has(titled(first.name)))
        replace_link(link, second)
        write_text(app, "y")
        app.keys("Control_L", "s")
        time.sleep(0.5)
        results.append(check("saved as the file its link led to, it is that file and no longer the link",
                             named and texts() == ("xysame\n", "same\n"), f"{named} {texts()} {window_titles()}"))

        late = root / "late.txt"
        before = dialog.asked()
        app.keys("Control_L", "Shift_L", "s")
        dialog.asked_again(before)
        late.symlink_to(second)
        dialog.answer(late)
        answer(app, "Return")
        results.append(check("a link that came while the dialog was open is asked about, though its file is old",
                             texts() == ("xysame\n", "same\n") and app.title_has(first.name), f"{texts()} {window_titles()}"))
        stop(app)
    finally:
        dialog.stop()
    return results


def saving_where_a_link_led_twice(d, work):
    """A link leads to a file that the document takes, and then to one more that holds the same."""
    results = []
    root = work / "saving-where-a-link-led-twice"
    folder = root / "folder"
    folder.mkdir(parents=True)
    link, first, second, third = root / "link.txt", root / "first.txt", root / "second.txt", folder / "third.txt"
    texts = lambda: (first.read_text(), second.read_text(), third.read_text())
    same = ("first\n", "same\n", "same\n")

    def taken(*others):
        """The document has taken the second file and is edited since."""
        for file, text in zip((first, second, third), same):
            file.write_text(text)
        replace_link(link, first)
        app = App(d, *others, link, title=titled(link.name))
        replace_link(link, second)
        time.sleep(1.4)
        write_text(app, "x")
        return app

    def stop(app):
        app.stop()
        wait_for(lambda: not window_titles())

    def keys(app, *pressed):
        for key in pressed:
            if app.proc.poll() is None:
                app.keys(*key.split("+"))
                time.sleep(0.5)

    app = taken()
    keys(app, "Control_L+s")
    results.append(check("what a document has taken from where its link leads is saved there unasked",
                         texts() == ("first\n", "xsame\n", "same\n") and app.title_has(titled(link.name)),
                         f"{texts()} {window_titles()}"))
    stop(app)

    app = taken(second)
    keys(app, "Control_L+s", "Return")
    results.append(check("…unless that is open in another tab",
                         texts() == same and app.title_has("• link.txt"), f"{texts()} {window_titles()}"))
    stop(app)

    app = taken()
    replace_link(link, third)
    time.sleep(1)
    keys(app, "Control_L+s")
    unasked = texts()
    keys(app, "Return")  # The question opens on "cancel".
    results.append(check("a third file is asked about, though it holds the same",
                         unasked == texts() == same and app.title_has("• link.txt"), f"{unasked} {texts()} {window_titles()}"))
    keys(app, "Control_L+w", "Return")  # save and close
    unasked = texts()
    keys(app, "Return")
    results.append(check("…also when it is saved to close it, and the tab stays if that is cancelled",
                         unasked == texts() == same and app.proc.poll() is None and app.title_has("• link.txt"),
                         f"{unasked} {texts()} {window_titles()}"))
    folder.chmod(0o500)
    keys(app, "Control_L+s", "Tab", "Tab", "Return", "Return")  # overwrite; the report
    folder.chmod(0o700)
    failed = texts() == same
    keys(app, "Control_L+s")
    unasked = texts()
    keys(app, "Tab", "Tab", "Return")
    results.append(check("a save that failed is asked about again",
                         failed and unasked == same and texts() == ("first\n", "same\n", "xsame\n"),
                         f"{failed} {unasked} {texts()} {window_titles()}"))
    stop(app)

    app = taken(third)
    replace_link(link, third)
    time.sleep(1)
    keys(app, "Control_L+s", "Return")
    results.append(check("a third file that is open in another tab is not written",
                         texts() == same and app.title_has("• link.txt"), f"{texts()} {window_titles()}"))
    stop(app)
    return results


def saving_into_a_folder_that_moved(d, work):
    """The folder of the file chosen came to its name while the dialog was open, and was changed too."""
    root = work / "saving-into-a-folder-that-moved"
    before, after = root / "before", root / "after"
    before.mkdir(parents=True)
    note, (old, new) = root / "note.txt", (folder / "dest.txt" for folder in (before, after))
    note.write_text("original\n")
    old.write_text("unrelated\n")
    dialog = FileDialog(work / "saving-into-a-folder-that-moved-dialog")
    try:
        app = App(d, note, title=titled(note.name), env=dialog.env)
        write_text(app, "x")
        asked = dialog.asked()
        app.keys("Control_L", "Shift_L", "s")
        dialog.asked_again(asked)
        before.rename(after)
        (after / "another.txt").write_text("")
        dialog.answer(new)
        time.sleep(0.7)
        unasked = new.read_text()
        app.keys("Return")  # The question opens on "cancel".
        time.sleep(0.5)
        results = [check("a file that came with its folder is asked about, though the folder was changed too",
                         unasked == new.read_text() == "unrelated\n" and app.title_has("• note.txt"),
                         f"{unasked!r} {new.read_text()!r} {window_titles()}")]
        app.stop()
        wait_for(lambda: not window_titles())
    finally:
        dialog.stop()
    return results


class Releases:
    """What GitHub answers about the latest release, and what it was asked."""
    PAGE = "https://github.com/Trippy3/neuedit/releases/tag/v"

    def __init__(self, leads_to, after=0.0):
        self.leads_to, self.after, self.asked, self.status = leads_to, after, [], 302
        releases = self

        class Answer(http.server.BaseHTTPRequestHandler):
            def do_HEAD(self):
                releases.asked.append((self.command, self.path, dict(self.headers)))
                time.sleep(releases.after)
                self.send_response(releases.status)
                self.send_header("Location", releases.leads_to)
                self.end_headers()

            do_GET = do_POST = do_HEAD

            def log_message(self, *_):
                pass

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Answer)
        self.server.daemon_threads = True
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{self.server.server_port}/latest"

    def stop(self):
        self.server.shutdown()
        self.server.server_close()


class Updates:
    """Neu Edit with settings and a record of its own, and what is seen of a new version."""

    def __init__(self, d, root, releases):
        self.d, self.root, self.releases = d, root, releases
        root.mkdir()
        self.note = root / "note.md"
        self.note.write_text("text\n")
        # In place of the browser: what it is to open is written down.
        self.opened = root / "opened"
        browser = root / "bin" / "xdg-open"
        browser.parent.mkdir()
        browser.write_text(f"#!/bin/sh\necho \"$1\" >> '{self.opened}'\n")
        browser.chmod(0o700)
        self.path = f"{browser.parent}:{os.environ['PATH']}"

    def start(self, name, check=False, url=None, record=None):
        """Its settings and its record are in folders called `name`: the same name, the same ones."""
        config, state = self.root / name / "config", self.root / name / "state"
        for folder in (config / "neuedit", state / "neuedit"):
            folder.mkdir(parents=True, exist_ok=True)
        (config / "neuedit" / "config.toml").write_text(f'theme = "light"\n[update]\ncheck = {str(check).lower()}\n')
        if record is not None:
            (state / "neuedit" / "update.toml").write_text(record)
        app = App(self.d, self.note, env={"XDG_CONFIG_HOME": str(config), "XDG_STATE_HOME": str(state), "NE_UPDATE_URL": url or self.releases.url, "PATH": self.path})
        app.record = state / "neuedit" / "update.toml"
        return app

    @staticmethod
    def stop(app):
        error = app.stop()
        wait_for(lambda: not window_titles())
        return error

    @staticmethod
    def dot(app):
        """The mark at the corner of the menu's button."""
        x = app.size()[0] - MENU_BUTTON
        return any(color == 0x268bd2 for y in range(2, 14) for color in app.row(y, x, MENU_BUTTON))

    @staticmethod
    def told(app):
        """How much is written under the version. Each answer is told in other words."""
        return sum(1 for y in range(664, 686, 2) for color in app.row(y, 210, 420) if OTHER(color, 0xfdf6e3))

    @staticmethod
    def told_below(app):
        """How much is written under that: a failure, if a newer version is known."""
        return sum(1 for y in range(692, 710, 2) for color in app.row(y, 210, 420) if OTHER(color, 0xfdf6e3))

    @staticmethod
    def settings(app):
        app.keys("Control_L", "comma")
        wait_for(lambda: app.title_has("設定 — Neu Edit"))

    def look(self, app):
        """Go to the button that asks, without pressing it."""
        self.settings(app)
        app.click(*AS_TEXT)
        app.keys("Tab")
        app.keys("Tab")


def updates(d, work):
    """Asking for a new version by hand, and how it is told."""
    results = []
    releases = Releases(Releases.PAGE + "99.0.0", after=1.0)
    updates = Updates(d, work / "updates", releases)
    start, stop, dot, told, look = updates.start, updates.stop, updates.dot, updates.told, updates.look
    kept = lambda app, text: wait_for(lambda: app.record.exists() and text in app.record.read_text())
    shaded = lambda app: wait_for(lambda: OTHER(app.pixel(60, 500), 0xfdf6e3))
    clear = lambda app: wait_for(lambda: app.pixel(60, 500) == 0xfdf6e3)

    app = start("by-hand")
    time.sleep(6)
    results.append(check("nobody is asked as long as that is not switched on", not releases.asked and not app.record.exists(), releases.asked))
    look(app)
    before, marked = told(app), dot(app)
    app.keys("Return")
    app.keys("Return")  # While it is asked, that does nothing.
    results.append(check("asked by hand, a newer version is told there and marked on the menu",
                         before == 0 and not marked and wait_for(lambda: told(app) > 0) and wait_for(lambda: dot(app)), f"{before} {marked} {told(app)}"))
    asked = releases.asked[:]
    names = {name.lower(): value for name, value in asked[0][2].items()} if asked else {}
    results.append(check("it was asked once, for the head alone, and told no more than who asks",
                         len(asked) == 1 and asked[0][0] == "HEAD" and names.pop("user-agent", None) == "neuedit"
                         and names.keys() <= {"host", "connection", "accept-encoding"}, f"{asked}"))
    app.keys("Return")
    guide = shaded(app)
    app.keys("Return")
    page = wait_for(lambda: updates.opened.exists() and updates.opened.read_text() == Releases.PAGE + "99.0.0\n")
    app.keys("Escape")
    results.append(check("the same button then tells how to get it, with a link to the release, and Escape closes that",
                         guide and page and clear(app), f"{guide} {page}"))
    app.keys("Return")
    shaded(app)
    app.keys("Tab")
    app.keys("Return")
    results.append(check("so does its button, by keys alone", clear(app)))
    app.keys("F10")
    unmarked = wait_for(lambda: not dot(app))
    app.keys("Up")
    app.keys("Up")  # Above "quit".
    app.keys("Return")
    results.append(check("the menu has it too, and once that was opened the mark is gone",
                         unmarked and shaded(app) and kept(app, 'seen = "99.0.0"'), f"{unmarked} {app.record.read_text()!r}"))
    app.keys("Escape")
    error = stop(app)
    app = start("by-hand")
    look(app)
    results.append(check("both are remembered, and nobody is asked again",
                         wait_for(lambda: told(app) > 0) and not dot(app) and len(releases.asked) == 1 and not error, f"{len(releases.asked)} {error}"))
    stop(app)

    releases.stop()
    return results


def updates_by_themselves(d, work):
    """Asking once a day, if that is switched on."""
    results = []
    releases = Releases(Releases.PAGE + "99.0.0")
    updates = Updates(d, work / "updates-by-themselves", releases)
    start, stop, dot, told, look = updates.start, updates.stop, updates.dot, updates.told, updates.look
    app = start("daily", check=True)
    marked = wait_for(lambda: dot(app), 10)
    stop(app)
    app = start("daily", check=True)
    time.sleep(6)
    results.append(check("switched on, it is asked soon after the start, and once a day only",
                         marked and dot(app) and len(releases.asked) == 1, f"{marked} {len(releases.asked)}"))
    stop(app)
    app = start("daily", check=True, record=f"asked = {int(time.time()) - 24 * 60 * 60 - 5}\n")
    results.append(check("a day later it is asked again", wait_for(lambda: len(releases.asked) == 2, 10)))
    stop(app)
    app = start("switched-on")
    updates.settings(app)
    app.click(*CHECK_FOR_UPDATES)
    results.append(check("switching it on asks at once", wait_for(lambda: len(releases.asked) == 3)))
    stop(app)

    app = start("silent", check=True, url=NOBODY)
    tried = wait_for(lambda: app.record.exists(), 10)
    time.sleep(1)
    look(app)
    results.append(check("asked without being told to, a failure is not told", tried and told(app) == 0 and not dot(app), f"{tried} {told(app)}"))
    stop(app)
    releases.stop()
    return results


def updates_not_there(d, work):
    """Asked by hand, and there is none or no answer."""
    results = []
    releases = Releases("")
    updates = Updates(d, work / "updates-not-there", releases)
    start, stop, dot, told, look = updates.start, updates.stop, updates.dot, updates.told, updates.look
    # Each is told in words of its own, which differ in length.
    lengths = {}
    for name, leads_to, url in (("latest", Releases.PAGE + "0.0.1", None), ("unclear", "https://example.com/v99.0.0", None),
                                ("unreachable", "", NOBODY)):
        releases.leads_to = leads_to
        app = start(name, url=url)
        look(app)
        app.keys("Return")
        wait_for(lambda: told(app) > 0)
        lengths[name] = told(app)
        marked = dot(app)
        results.append(check(f"{name}: told when asked by hand, and nothing is marked", lengths[name] > 0 and not marked, f"{lengths} {marked}"))
        stop(app)
    results.append(check("…each in words of its own", len(set(lengths.values())) == 3, f"{lengths}"))

    # Only an answer that leads on tells a version, whatever else it names.
    releases.leads_to = Releases.PAGE + "99.0.0"
    wrong = []
    for status in (200, 404, 503):
        releases.status = status
        app = start(f"status-{status}")
        look(app)
        app.keys("Return")
        wait_for(lambda: told(app) > 0)
        record = app.record.read_text()
        if told(app) != lengths["unclear"] or dot(app) or "latest" in record or "asked" not in record:
            wrong.append(f"{status}: {told(app)} {dot(app)} {record!r}")
        stop(app)
    results.append(check("an error that names a release is a failure, and only the time is kept", not wrong, wrong))

    releases.status = 302
    elsewhere = Releases(Releases.PAGE + "99.0.0")
    releases.leads_to = elsewhere.url
    app = start("elsewhere")
    look(app)
    app.keys("Return")
    failed = wait_for(lambda: told(app) == lengths["unclear"])
    results.append(check("led to somewhere else, it does not go there", failed and not elsewhere.asked and not dot(app), f"{failed} {elsewhere.asked}"))
    stop(app)
    app = start("not-this-computer", url=elsewhere.url.replace("127.0.0.1", "localhost"))
    look(app)
    app.keys("Return")
    failed = wait_for(lambda: told(app) == lengths["unreachable"])
    results.append(check("the address for tests is one of this computer, or nobody is asked", failed and not elsewhere.asked, f"{failed} {elsewhere.asked}"))
    stop(app)
    elsewhere.stop()
    releases.stop()
    return results


def updates_asked_again(d, work):
    """A newer version is known but not installed, and then there is another."""
    results = []
    releases = Releases(Releases.PAGE + "99.0.1", after=0.5)
    updates = Updates(d, work / "updates-asked-again", releases)
    start, stop, dot, told, look = updates.start, updates.stop, updates.dot, updates.told, updates.look
    has = lambda app, *texts: wait_for(lambda: app.record.exists() and all(text in app.record.read_text() for text in texts))
    shaded = lambda app: wait_for(lambda: OTHER(app.pixel(60, 500), 0xfdf6e3))
    opened = lambda version: wait_for(lambda: updates.opened.exists() and updates.opened.read_text().split()[-1:] == [Releases.PAGE + version])

    app = start("again")
    look(app)
    app.keys("Return")
    has(app, 'latest = "99.0.1"')
    app.keys("F10")
    first = has(app, 'latest = "99.0.1"', 'seen = "99.0.1"')
    stop(app)

    releases.leads_to = Releases.PAGE + "99.0.2"
    app = start("again")
    look(app)  # "Ask again" comes before "how to get it".
    time.sleep(1)
    quiet = len(releases.asked) == 1 and told(app) > 0 and not dot(app)
    results.append(check("a version found before is told, without asking again", first and quiet, f"{first} {len(releases.asked)} {told(app)}"))
    app.keys("Return")
    app.keys("Return")  # While it is asked, that does nothing.
    found = has(app, 'latest = "99.0.2"')
    results.append(check("asked again, the next one is found and marked anew, with one question",
                         found and wait_for(lambda: dot(app)) and len(releases.asked) == 2, f"{app.record.read_text()!r} {len(releases.asked)}"))
    app.keys("Tab")
    app.keys("Return")
    guide = shaded(app)
    app.keys("Return")
    results.append(check("…and it is the one shown how to get", guide and opened("99.0.2"), f"{guide}"))
    app.keys("Escape")
    wait_for(lambda: app.pixel(60, 500) == 0xfdf6e3)

    releases.status, releases.leads_to = 503, Releases.PAGE + "99.0.3"
    before = updates.told_below(app)
    app.keys("Shift_L", "Tab")
    app.keys("Return")
    failed = wait_for(lambda: len(releases.asked) == 3) and wait_for(lambda: updates.told_below(app) > 0) and before == 0
    record = app.record.read_text()
    results.append(check("a failure is told beside the version known, which stays", failed and 'latest = "99.0.2"' in record, f"{before} {updates.told_below(app)} {record!r}"))
    updates.opened.unlink(missing_ok=True)
    app.keys("Tab")
    app.keys("Return")
    guide = shaded(app)
    app.keys("Return")
    results.append(check("…and can still be got", guide and opened("99.0.2"), f"{guide}"))
    error = stop(app)
    results.append(check("nothing went wrong meanwhile", not error, error))
    releases.stop()
    return results


def typing_while_closing(d, work):
    """Typing into a document that was saved to close it, while the next one's dialog is open."""
    results = []
    root = work / "typing-while-closing"
    root.mkdir()
    note = root / "note.txt"
    note.write_text("note\n")
    dialog = FileDialog(work / "typing-while-closing-dialog")
    try:
        for close in ("quitting", "closing the window"):
            folder = root / close.split()[0]
            folder.mkdir()
            one, two = folder / "one.txt", folder / "two.txt"
            app = App(d, note, env=dialog.env)
            for text in "ab":
                app.keys("Control_L", "n")
                write_text(app, text)
            before = dialog.asked()
            if close == "quitting":
                app.keys("Control_L", "q")
            else:
                app.request_close()
            time.sleep(0.5)
            app.keys("Return")
            dialog.asked_again(before)
            dialog.answer(one)
            again = dialog.asked_again(before + 1)
            app.keys("Control_L", "Shift_L", "Tab")
            wait_for(lambda: app.title_has(titled(one.name)))
            write_text(app, "z")
            typed = wait_for(lambda: app.title_has("• one.txt"))
            dialog.answer(two)
            wait_for(two.exists)
            time.sleep(0.5)
            open_still = app.proc.poll() is None
            if open_still:
                app.keys("Return")  # Asked again, which opens on "save".
            ended = app.wait(5) == 0
            results.append(check(f"what is typed into a saved file while {close} asks about the next is asked about",
                                 again and typed and open_still and ended and sorted(one.read_text()) == ["a", "z"] and two.read_text() == "b",
                                 f"{again} {typed} {open_still} {ended} {one.read_text() if one.exists() else None}"))
            app.stop()
            wait_for(lambda: not window_titles())
    finally:
        dialog.stop()
    return results


def copying_code(d, work):
    """The button on a code block of rendered Markdown: what it copies is pasted into a file."""
    results = []
    long = "echo " + " ".join(["とても長い行"] * 30)
    cases = {
        "a block in a language, with its indents, empty lines and long line":
            ("```python\n", f"def f(x):\n    if x:\n\treturn 1\n\n\n    # {long}\n    return '日本語'\n\n", "```"),
        "a block whose language has another name": ("```Shell\n", "echo \"a\" # b\n", "```"),
        "a block without a language": ("```\n", "cargo run --  --light\n", "```"),
        "a block that ends in empty lines, without those":
            ("```sh\n", "\n  echo abc  \n\n\n", "```"),
        "a block that holds a fence": ("````md\n", "```sh\nls\n```\n", "````"),
    }
    out = work / "pasted.txt"
    for name, (start, code, end) in cases.items():
        document = work / "code.md"
        document.write_text(f"{start}{code}{end}\n")
        out.write_text("")
        app = App(d, out, document, title="code.md — Neu Edit")
        # The block is as wide as the text's column, in the middle of the window.
        width, _ = app.size()
        spot = (width // 2 + 380 - 19, 77)
        before = app.row(spot[1], spot[0] - 8, 16)
        app.click(*spot)
        copied = app.row(spot[1], spot[0] - 8, 16)
        app.keys("Control_L", "Tab")
        app.keys("Control_L", "v")
        app.keys("Control_L", "s")
        wait_for(lambda: out.read_text() != "")
        # Without the line breaks at the end, but with the spaces.
        want = code.rstrip("\n")
        changed = None not in before + copied and copied != before
        results.append(check(f"the button copies {name}", out.read_text() == want and changed,
                             f"{out.read_text()!r}, button changed: {changed}"))
        app.stop()
        wait_for(lambda: not window_titles())
    return results


def theme_colors():
    """The colors of Solarized Light and Dark for syntax, by name."""
    themes = json.loads((Path(__file__).resolve().parent.parent / "crates/neuedit/assets/solarized.json").read_text())
    return [{name: int(style["color"][1:7], 16) for name, style in theme["highlight"]["syntax"].items()}
            for theme in themes["themes"]]


def shows_colors(name, app, theme, wanted):
    """Check which of the theme's colors for syntax the first lines come to show."""
    def shown():
        seen = [color for y in range(36, 130) for color in app.row(y, 50, 600)]
        # Pixels that could not be read, or a window with nothing drawn yet, do not tell
        # that there are no colors.
        if None in seen or len(set(seen)) == 1:
            return None
        # The middle of a stroke has the very color, so some of its pixels do.
        return {name for name in ("comment", "function", "keyword", "number", "property", "string")
                if seen.count(theme[name]) >= 3}

    looks = []
    wait_for(lambda: looks.append(shown()) or looks[-1] == wanted, 3)
    return check(name, looks[-1] == wanted, f"{looks[-1] if looks[-1] is not None else 'not readable'} for {wanted}")


def syntax_colors(d, work):
    """Source files have the theme's colors, which follow typing, other programs and the theme."""
    results = []
    light, dark = theme_colors()

    def expect(*args):
        results.append(shows_colors(*args))

    # Read by ne-core. An apostrophe in a value is no open quote.
    env = work / "colors.env"
    env.write_text("NAME=it's here\n\n\nexport A=1\n# 接続先\n")
    app = App(d, env)
    expect("a .env file has colors", app, light, {"comment", "keyword", "property", "string"})
    app.keys("Control_L", "Shift_L", "t")
    expect("they follow the theme", app, dark, {"comment", "keyword", "property", "string"})
    app.keys("Control_L", "Shift_L", "t")
    app.keys("Control_L", "Home")
    app.keys("Shift_L", "3")
    app.keys("Down"), app.keys("Down"), app.keys("Down"), app.keys("Home")
    app.keys("Shift_L", "3")
    expect("they follow what is typed", app, light, {"comment"})
    app.keys("Control_L", "s")
    results.append(check("a file with colors is saved as typed",
                         wait_for(lambda: env.read_text() == "#NAME=it's here\n\n\n#export A=1\n# 接続先\n"),
                         repr(env.read_text())))
    env.write_text("NAME='two\nlines'\n")
    expect("they follow changes by other programs", app, light, {"property", "string"})
    app.stop()
    wait_for(lambda: not window_titles())

    # Read by a grammar.
    source = work / "colors.py"
    source.write_text("# 集計\ndef total(x):\n    return x + 45\n")
    app = App(d, source)
    expect("a Python file has colors", app, light, {"comment", "function", "keyword", "number"})
    app.stop()
    wait_for(lambda: not window_titles())

    settings = work / "colors.json"
    settings.write_text('{\n  "name": "ここ",\n  "count": 45\n}\n')
    app = App(d, settings)
    expect("the keys of a JSON file have a color of their own", app, light, {"number", "property", "string"})
    app.stop()
    wait_for(lambda: not window_titles())

    # The same text by a name that tells no format.
    plain = work / "colors.conf"
    plain.write_text("# 集計\nNAME=\"here\"\nexport A=1\n")
    app = App(d, plain)
    expect("a file of an unknown format has none", app, light, set())
    app.stop()
    wait_for(lambda: not window_titles())
    return results


def code_block_colors(d, work):
    """Code blocks in Markdown have colors, by the names people write, in the view and in the source."""
    results = []
    light, dark = theme_colors()
    # All in the first two lines: in the view the next ones are below the part that is read.
    code = "# 集計\ndef total(x=45):\n    return x\n"
    python = {"comment", "function", "keyword", "number"}
    document = work / "blocks.md"

    def expect(*args):
        results.append(shows_colors(*args))

    def replace_name(app, old, new):
        """In the source: the name after the fence, in the first line."""
        app.keys("Control_L", "Home")
        app.keys("End")
        for _ in old:
            app.keys("BackSpace")
        for letter in new:
            app.keys(letter)

    text = f"```PYTHON\n{code}```\n"
    document.write_text(text)
    app = App(d, document)
    expect("a code block in PYTHON has colors", app, light, python)
    app.keys("Control_L", "Shift_L", "t")
    expect("they follow the theme", app, dark, python)
    app.keys("Control_L", "e")
    expect("the source has them too", app, dark, python)
    app.keys("Control_L", "Shift_L", "t")
    expect("…and follows the theme", app, light, python)
    replace_name(app, "PYTHON", "nosuch")
    expect("a name nobody knows takes them away", app, light, set())
    app.keys("Control_L", "e")
    expect("…in the view too", app, light, set())
    app.keys("Control_L", "e")
    replace_name(app, "nosuch", "python3")
    expect("another name brings them back", app, light, python)
    app.keys("Control_L", "e")
    expect("…in the view too", app, light, python)
    app.keys("Control_L", "s")
    results.append(check("only the name that was typed is saved",
                         wait_for(lambda: document.read_text() == text.replace("PYTHON", "python3")),
                         repr(document.read_text())))
    app.stop()
    wait_for(lambda: not window_titles())

    for name in ("", "console"):
        document.write_text(f"```{name}\n{code}```\n")
        app = App(d, document)
        expect(f"a code block in {name or 'no language'} has none", app, light, set())
        app.stop()
        wait_for(lambda: not window_titles())
    return results


def colors_by_size(d, work):
    """Files over 2 MiB have no colors, and all else is the same for them."""
    results = []
    light, _ = theme_colors()
    code = {"comment", "function", "keyword", "number"}

    def expect(*args):
        results.append(shows_colors(*args))

    small = "# 集計\ndef total(x):\n    return x + 45\n"
    source = work / "size.py"
    source.write_text(small)
    app = App(d, source)
    expect("a small file has colors", app, light, code)
    source.write_text(small + "# 1 行\n" * (2 * 1024 * 1024 // len("# 1 行\n".encode())))
    expect("a file that grows too large loses its colors", app, light, set())
    app.keys("Control_L", "Home")
    app.keys("x")
    app.keys("Control_L", "s")
    results.append(check("a file too large for colors is edited and saved",
                         wait_for(lambda: source.read_text().startswith("x# 集計\ndef total")),
                         repr(source.read_text()[:20])))
    source.write_text(small)
    expect("a file that is small again has colors again", app, light, code)
    app.stop()
    wait_for(lambda: not window_titles())

    # Over the limit and back by edits: 2 MiB, to the byte, still have colors.
    limit = 2 * 1024 * 1024
    filler = work / "filler.txt"
    line = "# " + "行" * 100 + "\n"
    filler.write_text(line * (limit // len(line.encode()) + 1))
    source.write_text(small)
    app = App(d, source, filler, title="filler.txt — Neu Edit")
    app.keys("Control_L", "a")
    app.keys("Control_L", "c")
    app.keys("Control_L", "Tab")
    app.keys("Control_L", "End")
    app.keys("Control_L", "v")
    app.keys("z")
    app.keys("Control_L", "s")
    pasted = small + filler.read_text() + "z"
    results.append(check("what is pasted over the limit is saved, and typing goes on after it",
                         wait_for(lambda: source.read_text() == pasted), f"{len(source.read_text())} characters"))
    app.keys("Control_L", "Home")
    expect("a paste over the limit takes the colors away", app, light, set())
    app.keys("Control_L", "z")
    app.keys("Control_L", "z")
    expect("undoing it brings them back", app, light, code)
    app.keys("y")
    app.keys("Control_L", "s")
    results.append(check("the cursor is then where the paste was",
                         wait_for(lambda: source.read_text() == small + "y"), repr(source.read_text()[-20:])))
    app.stop()
    wait_for(lambda: not window_titles())

    rest = limit - len((small + "#\n").encode())
    full = small + "#" + "x" * (rest % 100) + "\n" + ("#" + "x" * 98 + "\n") * (rest // 100)
    assert len(full.encode()) == limit
    source.write_text(full)
    app = App(d, source)
    expect("a file as large as the limit has colors", app, light, code)
    app.keys("Control_L", "Home")
    app.keys("Down")
    app.keys("End")
    app.keys("space")
    expect("one more character takes them away", app, light, set())
    app.keys("Control_L", "z")
    expect("undoing that brings them back too", app, light, code)
    app.keys("space")
    app.keys("BackSpace")
    expect("and so does deleting it", app, light, code)
    app.keys("Control_L", "s")
    app.keys("BackSpace")
    app.keys("Control_L", "s")
    results.append(check("the cursor stays through all of this",
                         wait_for(lambda: source.read_text() == full.replace("total(x):", "total(x)", 1)),
                         repr(source.read_text()[:40])))
    app.stop()
    wait_for(lambda: not window_titles())
    return results


def folder_pane(d, work):
    """The files beside the document (Ctrl+B)."""
    results = []
    title = lambda name: f"{name} — Neu Edit"
    row = lambda index: (120, 78 + 26 * index)
    root = work / "project"
    (root / "docs").mkdir(parents=True)
    (root / ".git").mkdir()
    for name, text in {"docs/guide.md": "# guide\n", ".env": "A=1\n", "b.txt": "b\n", "page.html": COLOR_PAGE}.items():
        (root / name).write_text(text)
    (root / "a.bin").write_bytes(b"\xff\xfe\x00\x01")
    (root / "docs" / "up").symlink_to(root)
    # The rows: .git, docs, .env, a.bin, b.txt, page.html
    app = App(d, root / "b.txt")
    beside = lambda: app.pixel(200, 600)
    started = time.monotonic()
    drawn = wait_for(lambda: LIGHT(beside()))
    document = beside()
    results.append(check("the window is drawn before anything is pressed", drawn,
                         f"{document} after {time.monotonic() - started:.1f} s"))
    app.keys("Control_L", "b")
    shown = wait_for(lambda: OTHER(beside(), document))
    app.click(*FOLDERS_BUTTON)
    hidden = wait_for(lambda: beside() == document)
    app.keys("Control_L", "b")
    results.append(check("Ctrl+B and the button show and hide the pane", shown and hidden
                         and wait_for(lambda: OTHER(beside(), document)), f"{shown} {hidden} {document} {beside()}"))

    app.keys("End")
    app.keys("x")
    app.keys("Control_L", "s")
    results.append(check("the document keeps the keyboard when the pane is shown",
                         wait_for(lambda: (root / "b.txt").read_text() == "bx\n"), (root / "b.txt").read_text()))

    app.click(*row(1))
    app.click(*row(3))  # guide.md: `up`, a folder, is before it
    guide = wait_for(lambda: app.title_has(title("guide.md")))
    app.click(*row(4))
    results.append(check("files open from the pane, and it keeps its folder and what is open in it",
                         guide and wait_for(lambda: app.title_has(title(".env"))), f"{window_titles()}"))

    app.click(*row(5))
    time.sleep(0.5)
    app.keys("y")
    app.keys("Control_L", "s")
    time.sleep(0.5)
    results.append(check("a file that is not text does not open; what is typed then goes nowhere",
                         app.title_has(title(".env")) and (root / ".env").read_text() == "A=1\n",
                         f"{window_titles()} {(root / '.env').read_text()!r}"))

    app.click(*row(2))  # a link back up to the project
    app.click(*row(3))
    app.click(*row(2))
    app.click(*row(1))  # closes docs
    app.keys("z")  # not into the document: the pane has the keyboard
    app.keys("Down")
    app.keys("Down")
    app.keys("Down")
    app.keys("Return")
    opened = wait_for(lambda: app.title_has(title("b.txt")))
    results.append(check("a link that leads back up can be opened; arrow keys and Enter open a file",
                         opened and (root / ".env").read_text() == "A=1\n" and app.proc.poll() is None,
                         f"{window_titles()}"))

    (root / "0.txt").write_text("0\n")
    time.sleep(1.0)
    app.click(*row(3))  # .git, docs, .env, 0.txt
    results.append(check("a file another program makes appears", wait_for(lambda: app.title_has(title("0.txt"))),
                         f"{window_titles()}"))

    # docs is closed. What changes in a closed folder is not watched: seen as it opens.
    changing = root / "docs" / "changing.txt"
    changing.write_text("text\n")
    app.click(*row(1))
    for name, change, opens in [
            ("turned into a pipe", lambda: (changing.unlink(), os.mkfifo(changing)), False),
            ("turned into text again", lambda: (changing.unlink(), changing.write_text("# text\n")), True)]:
        app.click(*row(1))
        change()
        app.click(*row(1))
        app.click(*row(3))
        results.append(check(f"a file {name} while its folder is closed is taken as what it is now",
                             wait_for(lambda: app.title_has(title(changing.name))) if opens
                             else run_ne(root / "0.txt")[0] == 0 and app.title_has(title("0.txt")), f"{window_titles()}"))
    app.click(*row(1))
    app.click(*row(3))
    wait_for(lambda: app.title_has(title("0.txt")))

    app.click(*row(1))
    app.keys("End")
    app.click(120, 60)
    app.keys("Control_L", "e")
    app.keys("Control_L", "w")
    results.append(check("shortcuts work while the pane has the keyboard",
                         wait_for(lambda: not app.title_has(title("0.txt"))), f"{window_titles()}"))
    app.stop()
    wait_for(lambda: not window_titles())

    app = App(d, root / "page.html")
    wait_for(lambda: app.pixel(200, 400) == RED)
    app.keys("Control_L", "b")
    page = wait_for(lambda: app.pixel(200, 400) != RED and app.pixel(260, 400) == RED)
    x, y = app.origin()
    app.drag(247, 400, x + 400, y + 400)
    wider = wait_for(lambda: app.pixel(390, 400) != RED and app.pixel(410, 400) == RED)
    app.keys("Control_L", "b")
    results.append(check("an HTML page gives the pane its room, also as its edge is dragged",
                         page and wider and wait_for(lambda: app.pixel(200, 400) == RED), f"{page} {wider}"))
    app.stop()
    wait_for(lambda: not window_titles())

    dialog = FileDialog(work / "folders-dialog")
    try:
        app = blank_window(d, dialog.env)
        app.keys("Control_L", "b")
        app.click(125, 413)  # the button in the middle of the pane
        asked = dialog.asked_again(0)
        dialog.answer(root)
        app.click(*row(4))
        results.append(check("without a file, a folder can be chosen, and a file from it",
                             asked and wait_for(lambda: find_window(title("a.bin")) is None
                                                and app.title_has("Neu Edit")), f"{window_titles()}"))
        app.click(*row(2))
        results.append(check("its file opens in the window that had none",
                             wait_for(lambda: find_window(title(".env")) == app.win), f"{window_titles()}"))
    finally:
        dialog.stop()
    app.stop()
    return results


def detaching_tabs(d, work):
    """Moving a tab into a window of its own, and reordering tabs."""
    results = []
    a, b = work / "a.env", work / "b.env"

    # 54. Ctrl+Shift+N moves the selected tab, unsaved edits and all, into a new window,
    # where it saves; the old window keeps its other tab.
    a.write_bytes(b"A=1\n")
    b.write_bytes(b"B=1\n")
    app = App(d, a, b, title="b.env — Neu Edit")
    app.keys("x")
    app.keys("Control_L", "Shift_L", "n")
    moved = new_window(d, app, "• b.env — Neu Edit")
    left = app.title_has("a.env — Neu Edit")
    saved = False
    if moved:
        moved.keys("Control_L", "s")
        time.sleep(0.5)
        saved = b.read_bytes() == b"xB=1\n"
    results.append(check("Ctrl+Shift+N moves a tab with unsaved edits into a new window, where it saves",
                         moved is not None and left and saved, f"moved {moved is not None}, left {left}, {b.read_bytes()!r}"))

    # 55. That window still follows the file: a change another program makes is taken in.
    taken = False
    if moved:
        b.write_bytes(b"B=9\n")
        time.sleep(0.6)
        moved.keys("Control_L", "Home")
        moved.keys("z")
        moved.keys("Control_L", "s")
        time.sleep(0.5)
        taken = b.read_bytes() == b"zB=9\n"
    results.append(check("…and follows the file there", taken, repr(b.read_bytes())))
    app.stop()

    # 56. The only tab of a window stays where it is.
    app = App(d, a)
    app.keys("Control_L", "Shift_L", "n")
    time.sleep(1.0)
    results.append(check("the only tab of a window is not moved", len(windows_titled("a.env — Neu Edit")) == 1))
    app.stop()

    # 57. A Markdown tab in the editor stays in the editor.
    c = work / "c.md"
    c.write_text("# 見出し\n\n本文\n", encoding="utf-8")
    app = App(d, a, c, title="c.md — Neu Edit")
    app.keys("Control_L", "e")
    app.keys("Control_L", "Shift_L", "n")
    moved = new_window(d, app, "c.md — Neu Edit")
    typed = False
    if moved and wait_for(lambda: active_window() == moved.win, 2.0):
        moved.keys("y")
        typed = moved.title_has("• c.md — Neu Edit")
    results.append(check("a tab moved from the editor stays in the editor", moved is not None and typed,
                         f"moved {moved is not None}"))
    app.stop()

    # 58. A page moved into a new window is scrolled where it was.
    tall = work / "tall.html"
    tall.write_text(TALL_PAGE, encoding="utf-8")
    app = App(d, a, tall, title="tall.html — Neu Edit")
    time.sleep(1.0)
    app.click(500, 400)
    app.keys("End")
    time.sleep(0.5)
    scrolled = app.pixel(300, 300)
    app.keys("Control_L", "Shift_L", "n")
    moved = new_window(d, app, "tall.html — Neu Edit")
    shown = None
    if moved:
        time.sleep(1.5)
        shown = moved.pixel(300, 300)
    results.append(check("a page moved into a new window is scrolled where it was",
                         scrolled == GREEN and shown == GREEN, f"before {scrolled!r}, after {shown!r}"))
    app.stop()

    # 59. Dragging a tab out of the window moves it into a new window. (Where that window
    # opens is up to the window manager: GPUI asks for the place it is dropped, but on
    # X11 without a position hint, which GNOME's mutter then overrides.)
    a.write_bytes(b"A=1\n")
    b.write_bytes(b"B=1\n")
    app = App(d, a, b, title="b.env — Neu Edit")
    x, y = app.origin()
    width, height = app.size()
    screen_width, _ = screen_size()
    to_x = x + width + 150 if x + width + 300 < screen_width else max(x - 150, 10)
    to_y = y + 120
    app.drag(FIRST_TAB, 17, to_x, to_y)
    moved = new_window(d, app, "a.env — Neu Edit")
    placed = moved.origin() if moved else None
    results.append(check("a tab dragged out of the window opens in a new window",
                         moved is not None and app.title_has("b.env — Neu Edit"),
                         f"dropped at {(to_x, to_y)}, window at {placed}, from {(x, y)} {(width, height)}"))
    app.stop()

    # The settings stay in their window, and a notice says so.
    app = App(d, a, title="a.env — Neu Edit")
    app.keys("Control_L", "comma")
    opened = wait_for(lambda: app.title_has("設定 — Neu Edit"))
    x, y = app.origin()
    middle = app.size()[0] // 2
    before = app.pixel(middle, 50)
    app.drag(app.last_tab_close_button()[0] - 40, 17, to_x, to_y)
    told = wait_for(lambda: OTHER(app.pixel(middle, 50), before))
    results.append(check("the settings dragged out of the window stay, and a notice says so",
                         opened and told and app.title_has("設定 — Neu Edit"), f"{opened} {told}"))
    app.stop()

    # 60. Dragging a tab onto another tab puts it there; the selection stays on its tab.
    app = App(d, a, b, title="b.env — Neu Edit")
    selected_color = app.pixel(app.last_tab_close_button()[0] - 40, 8)
    first_before = app.pixel(FIRST_TAB, 8)
    app.drag(FIRST_TAB, 17, *(lambda o: (o[0] + app.last_tab_close_button()[0] - 40, o[1] + 17))(app.origin()))
    first_after = app.pixel(FIRST_TAB, 8)
    results.append(check("a tab dragged onto another tab takes its place",
                         first_before != selected_color and first_after == selected_color
                         and app.title_has("b.env — Neu Edit"),
                         f"{first_before!r} → {first_after!r}, selected {selected_color!r}"))
    app.stop()

    # 61. A page that cannot be made in the new window keeps the tab, unsaved edits and
    # all, where it was, and says so; it still saves there.
    stays = work / "stays.html"
    stays.write_text(COLOR_PAGE, encoding="utf-8")
    app = App(d, a, stays, title="stays.html — Neu Edit", env={"NE_TEST_FAIL_WEBVIEW_AFTER": "1"})
    time.sleep(1.0)
    app.keys("Control_L", "e")
    app.keys("Control_L", "Home")
    app.keys("x")
    app.keys("Control_L", "Shift_L", "n")
    time.sleep(1.5)
    edited = windows_titled("• stays.html — Neu Edit")
    stayed = edited == [app.win] and wait_for(lambda: active_window() == app.win, 2.0)
    saved = False
    if stayed:
        app.keys("Return")  # the report
        time.sleep(0.5)
        app.keys("Control_L", "s")
        time.sleep(0.5)
        saved = stays.read_text(encoding="utf-8") == "x" + COLOR_PAGE
    results.append(check("a tab whose page cannot be made in a new window stays, and still saves",
                         stayed and saved, f"windows {edited} (this {app.win}), saved {saved}"))
    app.stop()
    return results



# A page that holds up its own scripts for 3 s once clicked: what Neu Edit asks the
# page meanwhile is answered that late. Shortcuts still reach Neu Edit (GTK hands them
# over before the page sees them).
SLOW_PAGE = """<!doctype html><meta charset="utf-8"><p>HELLO</p><script>
window.addEventListener('mousedown', () => { const t = Date.now(); while (Date.now() - t < 3000) {} });
</script>"""
# Scrolls on a click, then holds the page for 3 s: the answer about where the reader is
# comes late, and names WORLD.
SCROLLED_SLOW_PAGE = """<!doctype html><meta charset="utf-8"><p>HELLO</p>
<div style="height:3000px"></div><p>WORLD</p><script>
window.addEventListener('mousedown', () => {
  scrollTo(0, 300); const t = Date.now(); while (Date.now() - t < 3000) {}
});
</script>"""


def ui_review(d, work):
    """After the UI review: questions over the right tab, and placing yields to the user."""
    results = []
    settle = 0.6

    # 62, 63. "Save all" asks about a file changed outside over that file's tab, though
    # the watch has not told it yet (the other tab is selected); the question, not the
    # editor behind it, takes the keys, and gives them back to that file's editor.
    a, b = work / "a.env", work / "b.env"
    a.write_bytes(b"A=1\n")
    b.write_bytes(b"B=1\n")
    app = App(d, a, b, title="b.env — Neu Edit")
    app.keys("Control_L", "Tab")
    app.keys("x")
    app.keys("Control_L", "Tab")
    app.keys("y")
    app.request_close()
    time.sleep(0.5)
    a.write_bytes(b"A=2\n")
    app.keys("Return")  # "save all", before the watch reads a.env again
    time.sleep(0.5)
    over_a = app.title_has("• a.env")  # the watch may have marked it by now
    app.keys("z")  # to the question: no button answers z
    app.keys("Escape")
    time.sleep(0.5)
    results.append(check("saving all asks about an outside change over that file's tab",
                         over_a and app.wait(1) is None and a.read_bytes() == b"A=2\n",
                         f"over a.env {over_a}, {a.read_bytes()!r}"))
    app.keys("k")  # back in a.env's editor, after the x
    app.keys("Control_L", "s")
    time.sleep(0.5)
    app.keys("Left")  # from "cancel" round to "overwrite"
    app.keys("Return")
    time.sleep(settle)
    results.append(check("…and the keys typed at the question stay out of the text",
                         a.read_bytes() == b"xkA=1\n", repr(a.read_bytes())))
    app.stop()

    # 64, 65. A place in the source shown late (the page answers late) does not move
    # the cursor once the user has moved it, nor once they have typed.
    slow = work / "slow.html"
    for first, typed, name in [
        ((), "x", "a late answer from the page leaves a cursor the user moved alone"),
        (("x",), "xy", "…and one the user typed at"),
    ]:
        slow.write_text(SLOW_PAGE, encoding="utf-8")
        app = App(d, slow)
        time.sleep(1.0)
        app.click(500, 400)
        app.keys("Control_L", "e")
        app.keys("Control_L", "Home")  # about 1.1 s after the click; the page answers at 3 s
        for key in first:
            app.keys(key)
        time.sleep(2.5)
        for key in typed[len(first):]:
            app.keys(key)
        app.keys("Control_L", "s")
        time.sleep(settle)
        results.append(check(name, slow.read_text(encoding="utf-8") == typed + SLOW_PAGE,
                             repr(slow.read_text(encoding="utf-8")[:40])))
        app.stop()

    # 66. A page answering late, while a question is open, leaves the keys to the
    # question: placing the cursor does not take them back to the editor.
    slow.write_text(SCROLLED_SLOW_PAGE, encoding="utf-8")
    app = App(d, slow)
    time.sleep(1.0)
    app.keys("Control_L", "e")
    app.keys("Control_L", "Home")
    app.keys("x")  # unsaved, so closing asks
    app.keys("Control_L", "e")
    time.sleep(0.5)
    app.click(500, 400)  # the page scrolls, then holds for 3 s
    app.keys("Control_L", "e")  # asks the page where the reader is; it answers late
    app.request_close()
    time.sleep(3.0)  # the answer comes while the question is open
    app.keys("z")  # to the question: no button answers z
    app.keys("Escape")
    time.sleep(0.5)
    app.keys("k")
    app.keys("Control_L", "s")
    time.sleep(settle)
    saved = slow.read_text(encoding="utf-8")
    results.append(check("a late answer from the page leaves the keys to an open question",
                         app.wait(1) is None and "z" not in saved and saved.count("k") == 1
                         and saved.replace("k", "", 1) == "x" + SCROLLED_SLOW_PAGE,
                         repr(saved[:60])))
    app.stop()

    # 67. A page put aside (it stays painted, beside the window) gets neither the keys nor
    # the pointer: both go to the source shown where the page was.
    form = work / "form.html"
    text = "<textarea autofocus style='width: 90%; height: 500px'></textarea>\n"
    form.write_text(text, encoding="utf-8")
    app = App(d, form)
    time.sleep(1.0)
    for key in "ab":
        app.click(500, 300)  # into the page's field
        app.keys("Control_L", "e")
        app.click(500, 300)  # past the text's end, in the source
        app.keys(key)
        app.keys("Control_L", "e")
        time.sleep(settle)
    app.keys("Control_L", "s")
    time.sleep(settle)
    saved = form.read_text(encoding="utf-8")
    results.append(check("a page put aside takes neither keys nor clicks", saved == text + "ab",
                         repr(saved[-40:])))
    app.stop()
    return results


if __name__ == "__main__":
    main()
