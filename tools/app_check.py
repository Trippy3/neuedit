#!/usr/bin/env python3
"""Whether `Neu Edit.app` is an app to macOS: started by it, given files by it, in front, and
ended by it.

    python3 -I tools/app_check.py APP [PICTURES]

Run it where nobody works: it opens windows and brings apps to the front. The files are opened
the way Finder does it (`open -a`), and the app is asked to end the way the Dock does it. The
screen goes to the folder PICTURES, for someone to look at the menu bar and the Dock.
"""

import json
import os
import plistlib
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

PATIENCE = 60


def run(*command: object, **more) -> subprocess.CompletedProcess:
    return subprocess.run([str(part) for part in command], capture_output=True, text=True, timeout=PATIENCE, **more)


def wait_for(condition, seconds: float = 15) -> bool:
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if condition():
            return True
        time.sleep(0.2)
    return bool(condition())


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
        self.results: list[bool] = []

    def file(self, name: str, text: str = "# 見出し\n\n本文\n") -> Path:
        path = self.folder / name
        path.write_text(text, encoding="utf-8")
        return path

    def told(self, name: str, ok: bool, detail: object = "") -> None:
        print(f"{'PASS' if ok else 'FAIL'}  {name}" + (f"  ({detail})" if detail and not ok else ""), flush=True)
        self.results.append(ok)

    def running(self) -> list[int]:
        """The processes macOS knows as this app."""
        source = f"JSON.stringify($.NSRunningApplication.runningApplicationsWithBundleIdentifier('{self.id}').js.map(a => a.processIdentifier))"
        return json.loads(script(source))

    def in_front(self) -> str:
        return script("$.NSWorkspace.sharedWorkspace.frontmostApplication.bundleIdentifier.js")

    def comes_forward(self) -> bool:
        return wait_for(lambda: self.in_front() == self.id)

    def titles(self) -> list[str]:
        """The titles of its windows, each empty if this process may not see them."""
        source = ("ObjC.import('CoreGraphics'); JSON.stringify(ObjC.deepUnwrap($.CGWindowListCopyWindowInfo(0, 0))"
                  f".filter(w => w.kCGWindowOwnerName == '{self.name}' && w.kCGWindowLayer == 0).map(w => w.kCGWindowName || ''))")
        return json.loads(script(source))

    def open(self, *files: Path) -> None:
        done = run("open", "-a", self.app, "--stdout", self.log, "--env", f"NE_INSTANCE_DIR={self.folder / 'i'}",
                   "--env", "NE_TIMING=1", *files)
        if done.returncode:
            raise RuntimeError(f"open: {done.stderr.strip()}")

    def other_app(self) -> None:
        run("open", "-a", "Finder")
        wait_for(lambda: self.in_front() == "com.apple.finder")

    def quit(self) -> bool:
        """As the Dock and logging out do it. Returns whether the app has ended."""
        script(f"$.NSRunningApplication.runningApplicationsWithBundleIdentifier('{self.id}').js.forEach(a => a.terminate)")
        return wait_for(lambda: not self.running(), 8)

    def tell(self, source: str) -> str | None:
        """Use the app like a person, by keys and menus. None if macOS does not let this
        process do that: it takes a permission that GitHub's Macs have."""
        done = run("osascript", "-e", 'tell application "System Events" to tell (first process whose '
                   f'bundle identifier is "{self.id}")', "-e", source, "-e", "end tell")
        if done.returncode:
            print(f"::warning::not allowed, or not there: {source!r}: {done.stderr.strip()}", flush=True)
            return None
        return done.stdout.strip()

    def picture(self, name: str) -> None:
        if self.pictures:
            time.sleep(1.5)
            done = run("screencapture", "-x", self.pictures / f"{name}.png")
            if done.returncode:
                print(f"::warning::no picture of {name}: {done.stderr.strip()}", flush=True)

    def all(self) -> None:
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
        self.told("and it ends when asked", self.quit(), self.running())

        self.open()
        self.told("without a file, it opens a window", self.comes_forward() and len(self.running()) == 1, self.running())
        self.picture("blank")
        self.told("and ends when asked", self.quit(), self.running())


    def menus(self) -> None:
        """The menu bar, and being asked about unsaved edits."""
        path = self.file("d.toml", "a = 1\n")
        self.open(path)
        self.comes_forward()
        time.sleep(2)
        bar = self.tell("get name of menu bar items of menu bar 1")
        if bar is None:
            return
        apple, own, *others = bar.split(", ")
        self.told("the menu bar is its own", own in ("Neu Edit", self.name)
                  and others == ["ファイル", "編集", "表示", "ウインドウ"], bar)
        saves = 'get enabled of menu item "保存" of menu 1 of menu bar item "ファイル" of menu bar 1'
        self.told("a file can be saved from the menu", self.tell(saves) == "true")
        self.told("the windows are listed", "d.toml" in (self.tell(
            'get name of menu items of menu 1 of menu bar item "ウインドウ" of menu bar 1') or ""))

        self.tell('keystroke "x"')
        time.sleep(1)
        self.told("asked to end with unsaved edits, it stays", not self.quit() and path.read_text() == "a = 1\n",
                  repr(path.read_text()))
        self.picture("asks")
        self.tell("key code 53")  # Escape: cancel.
        time.sleep(1)
        self.tell('keystroke "s" using command down')
        self.told("the edit is still there after cancelling, and is saved",
                  wait_for(lambda: path.read_text() == "xa = 1\n", 5), repr(path.read_text()))
        self.tell('click menu item "Neu Editを終了" of menu 1 of menu bar item 2 of menu bar 1')
        self.told("the menu ends it", wait_for(lambda: not self.running(), 8), self.running())


    def memory(self) -> str:
        """What it uses, and the processes that draw HTML pages, of any app."""
        used = run("ps", "-o", "rss=", "-p", self.running()[0]).stdout.strip()
        pages = run("pgrep", "-f", "com.apple.WebKit.WebContent").stdout.split()
        return f"{int(used) // 1024} MB, {len(pages)} page processes"

    def staying(self) -> None:
        """Without a window, the app stays and opens new ones."""
        first = self.file("first.md")
        big = self.file("big.md", "".join(f"## 見出し {n}\n\n本文の **段落** {n}。\n\n" for n in range(3000)))
        page = self.file("page.html", "<!DOCTYPE html><h1>page</h1>")
        self.open(first)
        self.comes_forward()
        time.sleep(3)
        pid = self.running()
        if self.tell('keystroke "w" using command down') is None:
            return
        gone = wait_for(lambda: not self.titles(), 8)
        self.told("it stays when its last window closes", gone and self.running() == pid, f"{self.titles()} {self.running()}")
        self.picture("no-window")
        for item, menu, ok in (("保存", "ファイル", "false"), ("開く…", "ファイル", "true"), ("Neu Editを終了", 2, "true")):
            place = menu if isinstance(menu, int) else f'"{menu}"'
            got = self.tell(f'get enabled of menu item "{item}" of menu 1 of menu bar item {place} of menu bar 1')
            self.told(f"without a window, {item} can{'' if ok == 'true' else 'not'} be chosen", got == ok, got)
        print(f"      closed after a small file: {self.memory()}")

        self.other_app()
        self.open()  # What a click in the Dock sends.
        self.told("the Dock brings a window", wait_for(lambda: len(self.titles()) == 1) and self.comes_forward()
                  and self.running() == pid, f"{self.titles()} {self.running()}")
        self.tell('keystroke "w" using command down')
        wait_for(lambda: not self.titles(), 8)

        done = run(self.cli, big, page, env=self.env, stdin=subprocess.DEVNULL)
        self.told("the terminal's files get a new window, in front", done.returncode == 0 and self.running() == pid
                  and wait_for(lambda: len(self.titles()) == 1) and self.comes_forward(), f"{done.returncode} {done.stderr}")
        time.sleep(3)
        print(f"      with a big file and a page: {self.memory()}")
        for _ in range(2):
            self.tell('keystroke "w" using command down')
            time.sleep(1)
        wait_for(lambda: not self.titles(), 8)
        time.sleep(5)
        print(f"      closed again: {self.memory()}")

        self.tell('keystroke "q" using command down')
        self.told("Cmd+Q ends it without a window", wait_for(lambda: not self.running(), 8), self.running())


def main() -> None:
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__)
    pictures = Path(sys.argv[2]).resolve() if len(sys.argv) == 3 else None
    if pictures:
        pictures.mkdir(parents=True, exist_ok=True)
    check = Check(Path(sys.argv[1]).resolve(), pictures)
    if check.running():
        sys.exit(f"{check.name} is running: its files are someone's")
    try:
        check.all()
        check.menus()
        check.staying()
    except (RuntimeError, subprocess.TimeoutExpired) as error:
        check.told("goes to the end", False, error)
    finally:
        for pid in check.running():
            os.kill(pid, 9)
        shutil.rmtree(check.folder, ignore_errors=True)
    print(f"{sum(check.results)}/{len(check.results)} passed")
    sys.exit(not all(check.results))


if __name__ == "__main__":
    main()
