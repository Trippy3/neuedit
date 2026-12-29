#!/usr/bin/env python3
"""Whether `Neu Edit.app` is an app to macOS: started by it, given files by it, in front, and
ended by it.

    python3 -I tools/app_check.py APP [PICTURES [--japanese]]

Run it where nobody works: it opens windows and brings apps to the front. The files are opened
the way Finder does it (`open -a`), and the app is asked to end the way the Dock does it. The
screen goes to the folder PICTURES, for someone to look at the menu bar and the Dock.

With --japanese it only looks at what Japanese input shows and leaves, with macOS's own input
method, which has to be in use (`japanese_input.swift`).

Keys and menus need a permission of macOS. What could not be tried without it is told as SKIP
and is not a success. GitHub's Macs with macOS 27 do not show what WebKit draws. Only there, and only
if a page without Neu Edit is not shown either (`page_probe.py`), an SVG that is not seen is told
as UNSEEN: neither right nor wrong. Someone has to look at it on a real Mac (`drawings.py`).

Ends with 0 if everything was tried and nothing is wrong, 1 if something is wrong, and 3 if nothing
is wrong but not everything was tried.
"""

import ctypes
import json
import os
import plistlib
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import time
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import drawings  # noqa: E402
import page_probe  # noqa: E402

PATIENCE = 60
# How often to open and close files, to see whether memory keeps growing.
ROUNDS = int(os.environ.get("NE_ROUNDS", "8"))

# All there is to try. What is not told in the end was not tried, whatever the reason.
STARTING = [
    "macOS starts it with two files, in front",
    "it is one process",
    "the files are read",
    "a file from Finder comes to it, in front",
    "a file from the terminal, by a link, comes to it, in front",
    "asked to end without unsaved edits, it ends",
    "the terminal starts the same app",
    "Finder's files go to the one the terminal started",
    "that one ends when asked",
    "without a file, it opens a window",
    "with a blank window, it ends when asked",
]
REFUSING = [
    "from the terminal, it does not start if it could not ask about unsaved edits",
    "from Finder, it opens no file if it could not ask about unsaved edits",
]
MENUS = [
    "the menu bar is its own",
    "a file can be saved from the menu",
    "the windows are listed",
    "asked to end with unsaved edits, it stays",
    "asked again and again, it stays",
    "the edit is still there after cancelling, and is saved",
    "the menu ends it",
]
VIEWING = [
    "the menu offers the source, the sidebar and dark colors",
    "it says how to go back from the source",
    "it says how to hide the sidebar",
    "dark colors have a check mark",
    "a picture can be zoomed, and has no source",
    "a file with a source only has nothing to switch to",
    "back at the first tab, it says what that one shows",
    "another window has its own",
    "back in the first window, it says what that one shows",
    "with a blank window, there is nothing to switch",
    "without a window, only the check mark is left",
    "the windows are listed after all that",
]
# The names in the menu for the view, between two lines.
ZOOMING = ["拡大", "縮小", "実際のサイズ", "ウインドウに合わせる"]
# The macOS of GitHub's Macs that may not show what WebKit draws.
NOT_SHOWING = "27"
# Told instead of a color if the window could not be looked at, which says nothing about what is in it.
NO_PICTURE = "no picture"
DRAWINGS = [
    "an SVG is shown",
    "what an SVG runs and names does nothing",
    "its source shows before it is saved, and the file is left alone",
]
QUITTING = [
    "with two windows, cancelling at the last keeps both",
    "the edit that was to be dropped is still there",
    "saving on the way out saves, and ends it",
]
STAYING = [
    "it stays when its last window closes",
    "without a window, nothing can be saved",
    "without a window, a file can be opened",
    "without a window, it can be ended",
    "the Dock brings a window",
    "the terminal's files get a new window, in front",
    "Cmd+Q ends it without a window",
]
# With --japanese. The pictures are for someone to look at: whether text was being composed at
# all, and whether the clause can be told apart.
JAPANESE = [
    "what was committed as usual is there once",
    "Cmd+S saves what was committed",
    "Cmd+Q and Cmd+W lose nothing of the text being composed",
    "ending it asks about text being composed, and cancelling keeps it",
    "closing the tab from the menu asks about text being composed, and saves it once",
    "the close button asks about text being composed, and saves it once",
    "saving from the menu keeps text being composed out of an edited file",
]
PLANNED = JAPANESE if "--japanese" in sys.argv else STARTING + REFUSING + MENUS + VIEWING + DRAWINGS + QUITTING + STAYING
# What macOS answers to a process without the permission: for keys, for looking into another
# app, and for telling System Events anything.
REFUSED = ("not allowed assistive access", "(1002)", "(-25211)", "(-1743)")

RETURN, TAB, CANCEL = "key code 36", "key code 48", "key code 53"
OTHER_WINDOW = "key code 50 using command down"  # The key above Tab: Cmd+`.


class NotAllowed(Exception):
    """macOS does not let this process use keys and menus."""


def run(*command: object, **more) -> subprocess.CompletedProcess:
    return subprocess.run([str(part) for part in command], capture_output=True, text=True, timeout=PATIENCE, **more)


def wait_for(condition, seconds: float = 15) -> bool:
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if condition():
            return True
        time.sleep(0.2)
    return bool(condition())


def png(width: int, height: int) -> bytes:
    """A picture in stripes."""
    chunk = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    rows = b"".join(b"\0" + (b"\x20\x80\xc0" if y // 40 % 2 else b"\xf0\xc0\x40") * width for y in range(height))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def footprint(pid: int) -> int:
    """The memory that macOS counts as the process's own, in bytes. What `ps` tells also has
    what was given back and not taken yet. From `rusage_info_v0` of <sys/resource.h>."""
    told = (ctypes.c_uint64 * 32)()
    if ctypes.CDLL("/usr/lib/libproc.dylib").proc_pid_rusage(pid, 0, told):
        raise OSError(f"no footprint of {pid}")
    return told[9]


def script(source: str) -> str:
    """Ask AppKit something. Needs no permission, unlike telling an app what to do."""
    done = run("osascript", "-l", "JavaScript", "-e", f"ObjC.import('AppKit'); {source}")
    if done.returncode:
        raise RuntimeError(done.stderr.strip())
    return done.stdout.strip()


class Check:
    def __init__(self, app: Path, pictures: Path | None):
        self.app, self.pictures = app, pictures
        self.info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
        self.id, self.name = self.info["CFBundleIdentifier"], self.info["CFBundleName"]
        self.cli = app / "Contents/MacOS" / self.info["CFBundleExecutable"]
        self.folder = Path(tempfile.mkdtemp(prefix="ne-", dir="/tmp")).resolve()
        self.log = self.folder / "marks.log"
        self.env = dict(os.environ, NE_INSTANCE_DIR=str(self.folder / "i"), NE_TIMING="1")
        self.results: dict[str, bool] = {}
        self.unseen: tuple[str, ...] = ()

    def file(self, name: str, text: str = "# 見出し\n\n本文\n") -> Path:
        path = self.folder / name
        path.write_text(text, encoding="utf-8")
        return path

    def told(self, name: str, ok: bool, detail: object = "") -> None:
        print(f"{'PASS' if ok else 'FAIL'}  {name}" + (f"  ({detail})" if detail and not ok else ""), flush=True)
        if name not in PLANNED or name in self.results:
            raise RuntimeError(f"not planned, or told twice: {name}")
        self.results[name] = ok

    def running(self) -> list[int]:
        """The processes macOS knows as this app."""
        source = f"JSON.stringify($.NSRunningApplication.runningApplicationsWithBundleIdentifier('{self.id}').js.map(a => a.processIdentifier))"
        return json.loads(script(source))

    def in_front(self) -> str:
        return script("$.NSWorkspace.sharedWorkspace.frontmostApplication.bundleIdentifier.js")

    def comes_forward(self) -> bool:
        return wait_for(lambda: self.in_front() == self.id)

    def titles(self, seen: bool = True) -> list[str]:
        """The titles of its windows on the screen, or of all that macOS lists: version 26 may
        list a closed one for long after. Those without one are AppKit's own, not seen by anybody.
        Without the permission to read titles there are none: see `needs_titles`."""
        source = (f"ObjC.import('CoreGraphics'); JSON.stringify(ObjC.deepUnwrap(ObjC.castRefToObject($.CGWindowListCopyWindowInfo({int(seen)}, 0)))"
                  f".filter(w => w.kCGWindowOwnerName == '{self.name}' && w.kCGWindowLayer == 0).map(w => w.kCGWindowName).filter(name => name))")
        return json.loads(script(source))

    def needs_titles(self) -> None:
        """Call this with a window open, before counting on there being none."""
        if not wait_for(self.titles):
            raise NotAllowed("the titles of windows cannot be read")

    def open(self, *files: Path, more: tuple[str, ...] = ()) -> None:
        done = run("open", "-a", self.app, "--stdout", self.log, "--env", f"NE_INSTANCE_DIR={self.folder / 'i'}",
                   "--env", "NE_TIMING=1", *more, *files)
        if done.returncode:
            raise RuntimeError(f"open: {done.stderr.strip()}")

    def other_app(self) -> None:
        run("open", "-a", "Finder")
        wait_for(lambda: self.in_front() == "com.apple.finder")

    def quit(self, seconds: float = 8) -> bool:
        """As the Dock and logging out do it. Returns whether the app has ended."""
        script(f"$.NSRunningApplication.runningApplicationsWithBundleIdentifier('{self.id}').js.forEach(a => a.terminate)")
        return wait_for(lambda: not self.running(), seconds)

    def kill(self) -> None:
        """Whatever is left of it, so that the next check starts anew."""
        for pid in self.running():
            os.kill(pid, 9)
        wait_for(lambda: not self.running(), 8)

    def tell(self, source: str) -> str | None:
        """Use the app like a person, by keys and menus. None if that did not work, such as
        for a menu that is not there."""
        done = run("osascript", "-e", 'tell application "System Events" to tell (first process whose '
                   f'bundle identifier is "{self.id}")', "-e", source, "-e", "end tell")
        if done.returncode:
            wrong = done.stderr.strip()
            if any(sign in wrong for sign in REFUSED):
                raise NotAllowed(wrong)
            print(f"      did not work: {source!r}: {wrong}", flush=True)
            return None
        return done.stdout.strip()

    def picture(self, name: str) -> None:
        if self.pictures:
            time.sleep(1.5)
            done = run("screencapture", "-x", self.pictures / f"{name}.png")
            if done.returncode:
                print(f"::warning::no picture of {name}: {done.stderr.strip()}", flush=True)

    def starting(self) -> None:
        a, b, c = self.file("見本 (1).md"), self.file("b.toml", "a = 1\n"), self.file("c.md")
        self.open(a, b)
        self.told("macOS starts it with two files, in front", self.comes_forward(), self.in_front())
        first = self.running()
        self.told("it is one process", len(first) == 1, first)
        self.told("the files are read", wait_for(lambda: self.log.exists() and self.log.read_text().count("file_read") >= 2),
                  self.log.read_text() if self.log.exists() else "nothing told")
        self.picture("app")
        print(f"      windows: {self.titles()}")

        self.other_app()
        self.open(c)
        self.told("a file from Finder comes to it, in front", self.comes_forward() and self.running() == first, self.in_front())

        self.other_app()
        link = self.folder / "neuedit"
        link.symlink_to(self.cli)
        done = run(link, a, env=self.env, stdin=subprocess.DEVNULL)
        self.told("a file from the terminal, by a link, comes to it, in front",
                  done.returncode == 0 and self.comes_forward() and self.running() == first,
                  f"{done.returncode} {done.stderr} {self.in_front()} {self.running()}")

        self.told("asked to end without unsaved edits, it ends", self.quit(), self.running())

        done = run(link, b, env=self.env, stdin=subprocess.DEVNULL)
        self.told("the terminal starts the same app", done.returncode == 0 and wait_for(lambda: len(self.running()) == 1)
                  and self.comes_forward(), f"{done.returncode} {done.stderr} {self.running()} {self.in_front()}")
        self.picture("from-terminal")
        second = self.running()
        self.other_app()
        self.open(c)
        self.told("Finder's files go to the one the terminal started", self.comes_forward() and self.running() == second,
                  f"{second} {self.running()}")
        self.told("that one ends when asked", self.quit(), self.running())

        self.open()
        self.told("without a file, it opens a window", self.comes_forward() and len(self.running()) == 1, self.running())
        self.picture("blank")
        self.told("with a blank window, it ends when asked", self.quit(), self.running())

    def refusing(self) -> None:
        """An app that macOS could end without a word about unsaved edits must not start."""
        path = self.file("refused.md")
        done = run(self.cli, path, env=dict(self.env, NE_TEST_FAIL_QUIT="1"), stdin=subprocess.DEVNULL)
        self.told("from the terminal, it does not start if it could not ask about unsaved edits",
                  done.returncode == 1 and "未保存" in done.stderr and not self.running(),
                  f"{done.returncode} {done.stderr} {self.running()}")
        self.log.unlink(missing_ok=True)
        # It stays only to say why.
        self.open(path, more=("--env", "NE_TEST_FAIL_QUIT=1"))
        time.sleep(5)
        self.picture("refuses")
        marks = self.log.read_text() if self.log.exists() else ""
        self.told("from Finder, it opens no file if it could not ask about unsaved edits",
                  len(self.running()) == 1 and "app_ready" not in marks, f"{self.running()} {marks}")

    def menus(self) -> None:
        """The menu bar, and being asked about unsaved edits."""
        path = self.file("d.toml", "a = 1\n")
        self.open(path)
        self.comes_forward()
        time.sleep(2)
        bar = (self.tell("get name of menu bar items of menu bar 1") or "").split(", ")
        self.told("the menu bar is its own", bar[1:2] in (["Neu Edit"], [self.name])
                  and bar[2:] == ["ファイル", "編集", "表示", "ウインドウ"], bar)
        saves = 'get enabled of menu item "保存" of menu 1 of menu bar item "ファイル" of menu bar 1'
        self.told("a file can be saved from the menu", self.tell(saves) == "true")
        self.told("the windows are listed", "d.toml" in (self.tell(
            'get name of menu items of menu 1 of menu bar item "ウインドウ" of menu bar 1') or ""))

        self.tell('keystroke "x"')
        time.sleep(1)
        self.told("asked to end with unsaved edits, it stays", not self.quit() and path.read_text() == "a = 1\n",
                  repr(path.read_text()))
        self.picture("asks")
        for _ in range(3):
            self.quit(0.5)
        self.told("asked again and again, it stays", bool(self.running()) and path.read_text() == "a = 1\n")
        self.tell(CANCEL)
        time.sleep(1)
        self.tell('keystroke "s" using command down')
        self.told("the edit is still there after cancelling, and is saved",
                  wait_for(lambda: path.read_text() == "xa = 1\n", 5), repr(path.read_text()))
        self.tell('click menu item "Neu Editを終了" of menu 1 of menu bar item 2 of menu bar 1')
        self.told("the menu ends it", wait_for(lambda: not self.running(), 8), self.running())

    def view(self) -> tuple[list[str], list[str], bool]:
        """What the menu for the view says, what of it can be used, and whether dark colors
        have a check mark. Read without opening it, so it has to be right at any time."""
        items = 'of menu items of menu 1 of menu bar item "表示" of menu bar 1'
        # What macOS adds of its own comes after these.
        names = (self.tell(f"get name {items}") or "").split(", ")[:len(ZOOMING) + 5]
        enabled = (self.tell(f"get enabled {items}") or "").split(", ")
        marks = (self.tell(f'get value of attribute "AXMenuItemMarkChar" {items}') or "").split(", ")
        dark = [mark for name, mark in zip(names, marks) if name == "ダークモード"]
        return names, [name for name, can in zip(names, enabled) if can == "true"], dark == ["✓"]

    def shows(self, name: str, mode: str, sidebar: str, dark: bool, can: tuple[str, ...]) -> None:
        wanted = [mode, sidebar, "missing value", *ZOOMING, "missing value", "ダークモード"], list(can), dark
        self.told(name, wait_for(lambda: self.view() == wanted, 5), self.view())

    def viewing(self) -> None:
        """The menu for the view, which follows the window in use."""
        source, back = "ソースを表示", "閲覧に戻る"
        show, hide, colors = "サイドバーを表示", "サイドバーを非表示", "ダークモード"
        self.open(self.file("e.md"))
        self.comes_forward()
        self.needs_titles()
        time.sleep(2)
        self.shows("the menu offers the source, the sidebar and dark colors", source, show, False, (source, show, colors))
        self.tell('keystroke "e" using command down')
        self.shows("it says how to go back from the source", back, show, False, (back, show, colors))
        self.tell('keystroke "b" using command down')
        self.shows("it says how to hide the sidebar", back, hide, False, (back, hide, colors))
        self.tell('keystroke "t" using {command down, shift down}')
        self.shows("dark colors have a check mark", back, hide, True, (back, hide, colors))
        self.picture("dark")
        self.tell('click menu bar item "表示" of menu bar 1')
        self.picture("view-menu")
        self.tell(CANCEL)

        shown = self.folder / "g.png"
        shown.write_bytes(png(1200, 800))
        self.open(shown)
        self.shows("a picture can be zoomed, and has no source", source, hide, True, (hide, *ZOOMING, colors))
        self.tell('click menu item "拡大" of menu 1 of menu bar item "表示" of menu bar 1')
        self.picture("zoomed")
        self.tell('keystroke "w" using command down')

        self.open(self.file("f.toml", "a = 1\n"))
        self.shows("a file with a source only has nothing to switch to", source, hide, True, (hide, colors))
        self.tell('click menu item "前のタブ" of menu 1 of menu bar item "ウインドウ" of menu bar 1')
        self.shows("back at the first tab, it says what that one shows", back, hide, True, (back, hide, colors))
        self.tell('click menu item "次のタブ" of menu 1 of menu bar item "ウインドウ" of menu bar 1')
        self.tell('click menu item "タブを新規ウインドウに移動" of menu 1 of menu bar item "ウインドウ" of menu bar 1')
        wait_for(lambda: len(self.titles()) == 2)
        self.shows("another window has its own", source, show, True, (show, colors))
        self.tell(OTHER_WINDOW)
        self.shows("back in the first window, it says what that one shows", back, hide, True, (back, hide, colors))
        listed = self.tell('get name of menu items of menu 1 of menu bar item "ウインドウ" of menu bar 1') or ""
        self.told("the windows are listed after all that", "e.md" in listed and "f.toml" in listed, listed)

        for _ in range(2):
            self.tell('keystroke "w" using command down')
            time.sleep(1)
        wait_for(lambda: not self.titles())
        self.shows("without a window, only the check mark is left", source, show, True, ())
        self.other_app()
        self.open()
        wait_for(self.titles)
        self.comes_forward()
        self.shows("with a blank window, there is nothing to switch", source, show, True, (show, colors))
        self.quit()

    def middle(self) -> str | None:
        """The color in the middle of the window, None if it has none of ours, or NO_PICTURE."""
        place = [self.tell(f"get {what} of window 1") or "" for what in ("position", "size")]
        shot = self.folder / "middle.png"
        shot.unlink(missing_ok=True)  # Never the one before.
        if not all(place) or run("screencapture", "-x", "-R", ",".join(place).replace(" ", ""), shot).returncode:
            return NO_PICTURE
        return page_probe.color_in(shot) if shot.is_file() else NO_PICTURE

    def drawings(self) -> None:
        """SVGs, which WebKit draws: they run and load nothing."""
        seen = set()

        def shows(color: str, seconds: float = 15) -> bool:
            def now() -> bool:
                latest = self.middle()
                seen.add(latest)
                return color == latest
            return wait_for(now, seconds)

        files = drawings.write(self.folder)
        self.open(files["red.svg"])
        self.comes_forward()
        self.needs_titles()
        first = shows("red")

        self.open(files["tries.svg"])
        green = shows("green")
        time.sleep(2)
        still = green and shows("green", 0)

        path = files["edited.svg"]
        text = path.read_text(encoding="utf-8")
        self.open(path)
        before = shows("red")
        self.tell('keystroke "e" using command down')
        time.sleep(1)
        # To the empty last line, however the first one is wrapped; up to that letter; delete.
        for key in (*["key code 125"] * 8, "key code 126", "key code 117"):
            self.tell(key)
            time.sleep(0.2)
        self.tell('keystroke "e" using command down')
        after = shows("blue")
        same = path.read_text(encoding="utf-8") == text
        self.picture("svg")
        if NO_PICTURE in seen:
            print("      the window could not always be looked at", flush=True)
        self.tell_drawings((first, still, before and after and same), seen == {None} and same)

    def tell_drawings(self, found: tuple[bool, ...], blank: bool) -> None:
        """`blank`: every look at the window worked, there was never any color, and nothing else is wrong."""
        if blank and self.may_not_show_pages() and page_probe.probe(self.folder) == page_probe.NOT_SHOWN:
            for name in DRAWINGS:
                print(f"UNSEEN  {name}", flush=True)
            self.unseen = tuple(DRAWINGS)
            return
        for name, ok in zip(DRAWINGS, found, strict=True):
            self.told(name, ok)

    @staticmethod
    def may_not_show_pages() -> bool:
        """Everywhere else, an SVG that is not seen is an error."""
        version = run("sw_vers", "-productVersion").stdout.split(".")[0]
        return os.environ.get("GITHUB_ACTIONS") == "true" and version == NOT_SHOWING

    def quitting(self) -> None:
        """Asked by the Dock, with unsaved edits in two windows."""
        first, second = self.file("first.toml", "a = 1\n"), self.file("second.toml", "b = 1\n")
        self.open(first, second)
        self.comes_forward()
        self.needs_titles()
        time.sleep(2)
        self.tell('keystroke "y"')
        self.tell('click menu item "タブを新規ウインドウに移動" of menu 1 of menu bar item "ウインドウ" of menu bar 1')
        wait_for(lambda: len(self.titles()) == 2, 5)
        time.sleep(1)
        self.tell(OTHER_WINDOW)
        time.sleep(1)
        self.tell('keystroke "x"')
        time.sleep(1)
        # The one in use is asked about first. "Save" is chosen, then "cancel", then "do not".
        stays = not self.quit(3)
        self.picture("asks-first")
        for key in (TAB, TAB, RETURN):
            self.tell(key)
            time.sleep(0.3)
        time.sleep(2)
        self.picture("asks-last")
        self.tell(CANCEL)
        time.sleep(2)
        self.told("with two windows, cancelling at the last keeps both",
                  stays and len(self.titles()) == 2 and (first.read_text(), second.read_text()) == ("a = 1\n", "b = 1\n"),
                  f"{stays} {self.titles()} {first.read_text()!r} {second.read_text()!r}")
        self.tell(OTHER_WINDOW)
        time.sleep(1)
        self.tell('keystroke "s" using command down')
        self.told("the edit that was to be dropped is still there", wait_for(lambda: first.read_text() == "xa = 1\n", 5),
                  repr(first.read_text()))
        self.quit(3)
        self.tell(RETURN)
        self.told("saving on the way out saves, and ends it", wait_for(lambda: not self.running(), 8)
                  and second.read_text() == "yb = 1\n", f"{self.running()} {second.read_text()!r}")

    def memory(self) -> str:
        """What it uses, and the processes that draw HTML pages, of any app."""
        pid = self.running()[0]
        used = run("ps", "-o", "rss=", "-p", pid).stdout.strip()
        pages = run("pgrep", "-f", "com.apple.WebKit.WebContent").stdout.split()
        return f"{footprint(int(pid)) >> 20} MB ({int(used) >> 10} resident), {len(pages)} page processes"

    def staying(self) -> None:
        """Without a window, the app stays and opens new ones."""
        first = self.file("first.md")
        big = self.file("big.md", "".join(f"## 見出し {n}\n\n本文の **段落** {n}。\n\n" for n in range(3000)))
        page = self.file("page.html", "<!DOCTYPE html><h1>page</h1>")
        self.open(first)
        self.comes_forward()
        self.needs_titles()
        time.sleep(3)
        pid = self.running()
        self.tell('keystroke "w" using command down')
        gone = wait_for(lambda: not self.titles(), 8)
        self.told("it stays when its last window closes", gone and self.running() == pid, f"{self.titles()} {self.running()}")
        self.picture("no-window")
        for name, item, menu, right in (
                ("without a window, nothing can be saved", "保存", '"ファイル"', "false"),
                ("without a window, a file can be opened", "開く…", '"ファイル"', "true"),
                ("without a window, it can be ended", "Neu Editを終了", "2", "true")):
            got = self.tell(f'get enabled of menu item "{item}" of menu 1 of menu bar item {menu} of menu bar 1')
            self.told(name, got == right, got)
        print(f"      closed after a small file: {self.memory()}, still listed: {self.titles(seen=False)}")

        self.other_app()
        self.open()  # What a click in the Dock sends.
        self.told("the Dock brings a window", wait_for(lambda: len(self.titles()) == 1) and self.comes_forward()
                  and self.running() == pid, f"{self.titles()} {self.running()}")
        self.tell('keystroke "w" using command down')
        wait_for(lambda: not self.titles(), 8)

        done = run(self.cli, big, page, env=self.env, stdin=subprocess.DEVNULL)
        self.told("the terminal's files get a new window, in front", done.returncode == 0 and self.running() == pid
                  and wait_for(lambda: len(self.titles()) == 1) and self.comes_forward(), f"{done.returncode} {done.stderr}")
        # What closed windows leave behind would grow with each round.
        for turn in range(1, ROUNDS + 1):
            if turn > 1:
                run(self.cli, big, page, env=self.env, stdin=subprocess.DEVNULL)
                wait_for(self.titles)
            time.sleep(3)
            opened = self.memory()
            for _ in range(2):
                self.tell('keystroke "w" using command down')
                time.sleep(1)
            wait_for(lambda: not self.titles(), 8)
            time.sleep(4)
            print(f"      round {turn}, a big file and a page: {opened}; closed: {self.memory()}")

        self.tell('keystroke "q" using command down')
        self.told("Cmd+Q ends it without a window", wait_for(lambda: not self.running(), 8), self.running())

    def compose(self, name: str, text: str = "") -> Path:
        """Open a file, which has to be one that opens as its source, and type a sentence up to
        its conversion. If the file holds text, edit it before."""
        path = self.file(name, text)
        self.open(path)
        self.comes_forward()
        self.needs_titles()
        time.sleep(3)
        if text:
            self.tell(RETURN)
            time.sleep(1)
        self.type_japanese()
        self.picture(f"{path.stem}-converted")
        return path

    def type_japanese(self) -> None:
        """By the places on the keyboard: watashinonamaeha, and the space bar to convert it."""
        for code in (13, 0, 17, 0, 1, 4, 34, 45, 31, 45, 0, 46, 0, 14, 4, 0):
            self.tell(f"key code {code}")
        time.sleep(1.5)
        self.tell("key code 49")
        time.sleep(1.5)

    def saved_once(self, path: Path) -> bool:
        """Whether the sentence gets into the file, and not twice. Its kanji are left to the
        input method: it learns, and to cancel may take them back."""
        wait_for(lambda: path.read_text(encoding="utf-8"), 5)
        text = path.read_text(encoding="utf-8")
        print(f"      {path.name}: {text!r}", flush=True)
        return re.fullmatch("(私|わたし)の(名前|なまえ)は\n?", text) is not None

    def commit(self, path: Path) -> None:
        """Return only takes the candidate as long as the list is shown, and the next one
        commits. Had the first done so, it is a new line."""
        self.tell(RETURN)
        time.sleep(1)
        self.tell(RETURN)
        time.sleep(1)
        self.picture(f"{path.stem}-committed")

    def save(self, path: Path) -> bool:
        """With the key. If that does nothing, from the menu, to see what the document holds."""
        self.tell('keystroke "s" using command down')
        if wait_for(lambda: path.read_text(encoding="utf-8"), 5):
            return True
        self.picture(f"{path.stem}-not-saved")
        self.tell('click menu item "保存" of menu 1 of menu bar item "ファイル" of menu bar 1')
        return False

    def japanese(self) -> None:
        """Ending the app, a tab and a window while text is being composed. Each starts the app
        anew: a question that stays open would be in the way of the next."""
        path = self.compose("usual.txt")
        self.commit(path)
        by_key = self.save(path)
        self.told("what was committed as usual is there once", self.saved_once(path))
        self.told("Cmd+S saves what was committed", by_key)
        self.kill()

        # The input method gets these keys first, and may keep them. Return commits then; had
        # they come through, it would answer "Save".
        path = self.compose("keys.txt")
        for key in "qw":
            self.tell(f'keystroke "{key}" using command down')
            time.sleep(1.5)
            self.picture(f"keys-{key}")
        self.commit(path)
        if self.running() and not path.read_text(encoding="utf-8"):
            self.save(path)
        self.told("Cmd+Q and Cmd+W lose nothing of the text being composed", self.saved_once(path))
        self.kill()

        path = self.compose("quit.txt")
        stays = not self.quit(3)
        self.picture("quit-asks")
        self.tell(CANCEL)
        time.sleep(1)
        unsaved = not path.read_text(encoding="utf-8")
        self.save(path)
        self.told("ending it asks about text being composed, and cancelling keeps it",
                  stays and unsaved and self.saved_once(path))
        self.kill()

        path = self.compose("tab.txt")
        self.tell('click menu item "タブを閉じる" of menu 1 of menu bar item "ファイル" of menu bar 1')
        time.sleep(2)
        self.picture("tab-asks")
        unsaved = not path.read_text(encoding="utf-8")
        self.tell(RETURN)
        self.told("closing the tab from the menu asks about text being composed, and saves it once",
                  unsaved and self.saved_once(path))
        self.kill()

        path = self.compose("window.txt")
        self.tell('perform action "AXPress" of (value of attribute "AXCloseButton" of '
                  '(first window whose name contains "window.txt"))')
        time.sleep(2)
        self.picture("window-asks")
        unsaved = not path.read_text(encoding="utf-8")
        self.tell(RETURN)
        self.told("the close button asks about text being composed, and saves it once",
                  unsaved and self.saved_once(path))
        self.kill()

        # Text that is cancelled is no change to the editor. Had it been saved, it would stay in
        # the file, and the second time there would be nothing to save.
        path = self.compose("edited.txt", "ABCDE\n")
        saves = 'click menu item "保存" of menu 1 of menu bar item "ファイル" of menu bar 1'
        self.tell(saves)
        time.sleep(2)
        first = path.read_text(encoding="utf-8")
        self.picture("edited-saving")
        for _ in range(4):
            self.tell(CANCEL)
            time.sleep(0.5)
        self.picture("edited-cancelled")
        self.tell(saves)
        saved = wait_for(lambda: path.read_text(encoding="utf-8") == "\nABCDE\n", 5)
        self.told("saving from the menu keeps text being composed out of an edited file",
                  first == "ABCDE\n" and saved, (first, path.read_text(encoding="utf-8")))

    def all(self) -> bool:
        """Try everything. Returns whether nothing went wrong on the way."""
        fine = True
        groups = (self.starting, self.refusing, self.menus, self.viewing, self.drawings, self.quitting, self.staying)
        for group in (self.japanese,) if PLANNED is JAPANESE else groups:
            try:
                group()
            except NotAllowed as error:
                print(f"      not allowed: {error}", flush=True)
            except (RuntimeError, OSError, ValueError, IndexError, struct.error, subprocess.SubprocessError) as error:
                print(f"FAIL  {group.__name__} did not get to its end  ({error!r})", flush=True)
                fine = False
            self.kill()
        return fine

    def sum_up(self, fine: bool) -> int:
        """Tell what was not tried, and how it all went. Returns the exit code."""
        skipped = [name for name in PLANNED if name not in self.results and name not in self.unseen]
        for name in skipped:
            print(f"SKIP  {name}")
        passed = sum(self.results.values())
        failed = len(self.results) - passed
        total = f"{passed} passed, {failed} failed, {len(skipped)} not tried, of {len(PLANNED)}"
        if self.unseen:
            total = f"{total}; {len(self.unseen)} UNSEEN here"
        print(total)
        if skipped and os.environ.get("GITHUB_ACTIONS"):
            print(f"::warning::{self.name}: {len(skipped)} checks were not tried")
        if self.unseen:
            print(f"::warning::{self.name}: this Mac does not show what WebKit draws. To be looked at on a real Mac "
                  f"with macOS {NOT_SHOWING} before a release: {'; '.join(self.unseen)}")
        if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
            told = {True: "passed", False: "**failed**", None: "**not tried**"}
            rows = "".join(f"| {name} | {'**unseen**' if name in self.unseen else told[self.results.get(name)]} |\n"
                           for name in PLANNED)
            with open(summary, "a", encoding="utf-8") as file:
                file.write(f"### {self.name}: {total}\n\n| Check | |\n|---|---|\n{rows}\n")
        if failed or not fine:
            return 1
        return 3 if skipped else 0


def main() -> None:
    arguments = [argument for argument in sys.argv[1:] if argument != "--japanese"]
    if len(arguments) not in (1, 2) or any(argument.startswith("-") for argument in arguments):
        sys.exit(__doc__)
    pictures = Path(arguments[1]).resolve() if len(arguments) == 2 else None
    if pictures:
        pictures.mkdir(parents=True, exist_ok=True)
    check = Check(Path(arguments[0]).resolve(), pictures)
    if check.running():
        sys.exit(f"{check.name} is running: its files are someone's")
    try:
        fine = check.all()
    finally:
        shutil.rmtree(check.folder, ignore_errors=True)
    sys.exit(check.sum_up(fine))


if __name__ == "__main__":
    main()
