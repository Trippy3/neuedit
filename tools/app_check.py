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
        self.id = self.info["CFBundleIdentifier"]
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
        """The titles of its windows, if this process may see them; else none."""
        source = ("ObjC.import('CoreGraphics'); JSON.stringify(ObjC.deepUnwrap($.CGWindowListCopyWindowInfo(0, 0))"
                  ".filter(w => w.kCGWindowOwnerName == 'Neu Edit' && w.kCGWindowLayer == 0).map(w => w.kCGWindowName || ''))")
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


def main() -> None:
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__)
    pictures = Path(sys.argv[2]).resolve() if len(sys.argv) == 3 else None
    if pictures:
        pictures.mkdir(parents=True, exist_ok=True)
    check = Check(Path(sys.argv[1]).resolve(), pictures)
    if check.running():
        sys.exit("Neu Edit is running: its files are someone's")
    try:
        check.all()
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
