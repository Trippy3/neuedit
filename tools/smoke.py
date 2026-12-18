#!/usr/bin/env python3
"""Drive `ne` on X11 to check saving and closing. Run it on a desktop you are not typing on.

    python3 -I tools/smoke.py WORKDIR

WORKDIR is a scratch folder; the checks create and edit files there. Keys are sent
with XTest only while Neu Edit's window is the active one, so a focus mix-up stops
the run instead of typing into another application. The app runs without an input
method (XMODIFIERS=@im=none) so keys arrive as typed.
"""
import ctypes, os, re, shutil, subprocess, sys, time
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


def active_window():
    out = subprocess.run(["xprop", "-root", "_NET_ACTIVE_WINDOW"], capture_output=True, text=True).stdout
    match = re.search(r"(0x[0-9a-f]+)", out)
    return int(match.group(1), 16) if match else None


RUNNING = []


class App:
    def __init__(self, display, path, *more, title=None, env=None):
        self.d = display
        self.path = Path(path)
        paths = [str(path), *map(str, more)]
        title = title or f"{self.path.name} — Neu Edit"
        # Keys bypass the input method, whose state (e.g. Mozc in hiragana) would turn
        # them into uncommitted text. Japanese input is checked separately.
        env = dict(os.environ, XMODIFIERS="@im=none", **(env or {}))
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
            raise SystemExit(f"could not read the window's pixels at y={y}")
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
            self.proc.terminate()
            self.proc.wait(3)
        return self.proc.stderr.read()


def check(name, ok, detail=""):
    print(f"{'PASS' if ok else 'FAIL'}  {name}" + (f"  ({detail})" if detail and not ok else ""))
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
        results.append(check("the preview is on screen", app.pixel(300, 300) == RED, hex(app.pixel(300, 300))))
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
                             hex(app.pixel(300, 300))))
        app.stop()
        color.write_text(COLOR_PAGE, encoding="utf-8")

        # 16. Switching the theme from another tab reaches the HTML preview too.
        app = App(d, a, color, title="color.html — Neu Edit")
        time.sleep(1.0)
        app.keys("Control_L", "Tab")
        app.keys("Control_L", "Shift_L", "t")
        app.keys("Control_L", "Tab")
        time.sleep(0.5)
        results.append(check("the preview follows a theme change made in another tab",
                             app.pixel(300, 300) == BLUE, hex(app.pixel(300, 300))))
        app.stop()
    finally:
        for app in RUNNING:
            app.stop()
        xlib.XCloseDisplay(d)
    print(f"{sum(results)}/{len(results)} passed")
    sys.exit(0 if all(results) else 1)


if __name__ == "__main__":
    main()
