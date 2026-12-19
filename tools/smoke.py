#!/usr/bin/env python3
"""Drive `ne` on X11 to check saving and closing. Run it on a desktop you are not typing on.

    python3 -I tools/smoke.py WORKDIR

WORKDIR is a scratch folder; the checks create and edit files there. Keys are sent
with XTest only while Neu Edit's window is the active one, so a focus mix-up stops
the run instead of typing into another application. The app runs without an input
method (XMODIFIERS=@im=none) so keys arrive as typed.
"""
import ctypes, os, re, shutil, signal, subprocess, sys, tempfile, time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BINARY = os.environ.get("NE_BINARY", str(ROOT / "target" / "release" / "ne"))
SPIKE_FIXTURES = ROOT / "spike" / "fixtures"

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
RED, BLUE = 0xFF0000, 0x0000FF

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
# A private instance folder, so `ne` never hands files to the user's Neu Edit.
INSTANCE_DIR = tempfile.mkdtemp(prefix="ne-smoke-")
NE_ENV = dict(os.environ, XMODIFIERS="@im=none", NE_INSTANCE_DIR=INSTANCE_DIR)
DARK = lambda color: color is not None and sum((color >> shift) & 0xFF for shift in (16, 8, 0)) < 3 * 0x60
LIGHT = lambda color: color is not None and not DARK(color)


class App:
    def __init__(self, display, path, *more, title=None, env=None):
        self.d = display
        self.path = Path(path)
        paths = [str(path), *map(str, more)]
        title = title or f"{self.path.name} — Neu Edit"
        # Keys bypass the input method, whose state (e.g. Mozc in hiragana) would turn
        # them into uncommitted text. Japanese input is checked separately.
        env = dict(NE_ENV, **(env or {}))
        self.proc = subprocess.Popen([BINARY, *paths], stdout=subprocess.DEVNULL,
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
        the labels) is its background; the rightmost marks below it are that button.
        Tab borders run the full height, so they are not marks."""
        background = self.row(8)
        marks = [x for y in range(10, 24) for x, color in enumerate(self.row(y)) if color != background[x]]
        right = max(marks)
        button = [x for x in marks if x >= right - 14]
        return (min(button) + max(button)) // 2, 17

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
        if self.proc.poll() is None:
            try:
                os.kill(self.proc.pid, signal.SIGCONT)  # in case a test stopped it
            except ProcessLookupError:
                pass
            self.proc.terminate()
            self.proc.wait(3)
        return self.proc.stderr.read() if self.proc.stderr else ""


def spawn_ne(*args, cwd=None):
    """Start `ne` without waiting; it is stopped at the end of the run."""
    proc = subprocess.Popen([BINARY, *map(str, args)], cwd=cwd, env=NE_ENV,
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
    """Run a short-lived `ne` that should hand its files over; return (exit code, seconds)."""
    started = time.monotonic()
    try:
        proc = subprocess.run([BINARY, *map(str, args)], cwd=cwd, env=NE_ENV, capture_output=True, timeout=10)
        return proc.returncode, time.monotonic() - started
    except subprocess.TimeoutExpired:
        return None, time.monotonic() - started


def check(name, ok, detail=""):
    print(f"{'PASS' if ok else 'FAIL'}  {name}" + (f"  ({detail})" if detail and not ok else ""), flush=True)
    return ok


def main():
    work = Path(sys.argv[1]).resolve()
    work.mkdir(parents=True, exist_ok=True)
    d = ctypes.c_void_p(xlib.XOpenDisplay(None))
    results = []
    try:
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
        env.write_bytes(b"CHANGED=1\n")
        app.keys("z")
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
        shutil.copy(SPIKE_FIXTURES / "block-test.html", page)
        app = App(d, page)
        time.sleep(1.0)
        app.click(500, 400)
        app.keys("Control_L", "e")
        app.keys("q")
        app.keys("Control_L", "s")
        time.sleep(0.5)
        results.append(check("Ctrl+E and Ctrl+S reach the app from the page", page.read_bytes().startswith(b"q")))
        app.stop()

        # 6. An HTML file opened through a symlink still shows after saving.
        (work / "real").mkdir(exist_ok=True)
        real = work / "real" / "report.html"
        shutil.copy(SPIKE_FIXTURES / "block-test.html", real)
        link = work / "link.html"
        link.unlink(missing_ok=True)
        link.symlink_to(real)
        app = App(d, link)
        time.sleep(1.0)
        app.keys("Control_L", "e")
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
        shutil.copy(SPIKE_FIXTURES / "block-test.html", html)
        second = work / "second.html"
        shutil.copy(SPIKE_FIXTURES / "block-test.html", second)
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
        results.append(check("an unselected tab's preview is hidden", app.pixel(300, 300) != RED))
        app.click(*app.last_tab_close_button())
        time.sleep(0.5)
        app.keys("Escape")
        time.sleep(0.5)
        results.append(check("cancelling an unselected tab's close keeps its preview hidden",
                             app.pixel(300, 300) != RED and app.title_has("a.env — Neu Edit"),
                             repr(app.pixel(300, 300))))
        app.stop()
        color.write_text(COLOR_PAGE, encoding="utf-8")

        # 17. A second `ne` hands its file to the running one (relative to its own folder).
        a.write_bytes(b"A=1\n")
        b.write_bytes(b"B=1\n")
        app = App(d, a)
        code, seconds = run_ne("b.env", cwd=work)
        print(f"      handoff took {seconds * 1000:.0f} ms")
        results.append(check("a second ne hands over its file and exits", code == 0 and seconds < 1.0,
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

        # 18. After the serving `ne` dies, the next one starts normally.
        app = App(d, a)
        app.proc.kill()
        app.proc.wait(3)
        app.stop()
        app = App(d, b)
        results.append(check("ne starts after the previous one was killed", app.proc.poll() is None))
        app.stop()

        # 19. Two `ne` started at once share one window: two files, two tabs.
        both = [spawn_ne(path) for path in (a, b)]
        wait_for(lambda: sum(proc.poll() is not None for proc in both) == 1)
        alive = [proc for proc in both if proc.poll() is None]
        exited = [proc.returncode for proc in both if proc.poll() is not None]
        time.sleep(1.0)
        windows = windows_titled("a.env — Neu Edit") + windows_titled("b.env — Neu Edit")
        results.append(check("two ne started at once leave one process and one window",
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
        # of one process. Codex's sequence: stop the app, ask its window to close, start
        # `ne b.env`, resume; with a few timings, as the outcome depends on the order.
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
        results.append(check("an unanswered handover fails instead of starting another ne",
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
                             code == 0 and app.win in windows_titled("• a.env — Neu Edit")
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

        # 24. --light / --dark given to a later `ne` reaches the running one.
        app = App(d, a)
        before = app.pixel(300, 300)
        code, _ = run_ne("--dark", b)
        time.sleep(0.5)
        after = app.pixel(300, 300)
        results.append(check("--dark given to a later ne changes the theme",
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
    finally:
        for app in RUNNING:
            app.stop()
        xlib.XCloseDisplay(d)
        shutil.rmtree(INSTANCE_DIR, ignore_errors=True)
    print(f"{sum(results)}/{len(results)} passed")
    sys.exit(0 if all(results) else 1)


if __name__ == "__main__":
    main()
