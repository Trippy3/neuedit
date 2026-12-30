#!/usr/bin/env python3
"""Whether Finder offers an app for files, and all of them still open with the app they opened
with before. On a Mac:

    python3 -I tools/default_apps.py APP

macOS picks the default by itself. An app that names a kind of file more exactly than the
others is preferred, also with `LSHandlerRank` set to `Alternate`. So this asks macOS, instead
of reading what the app declares: once without APP, and once after telling macOS about it, as
moving it to Applications does. Where nothing opened a file, another app may do so afterwards,
and Markdown and settings files are offered only where macOS knows them as text; both are told,
and no failure.

Not for an app that has just been put in Applications: macOS takes it in by itself some seconds
later, also after it was told to forget it. There, record what macOS says before anything of Neu
Edit is on the Mac, and after each step, and compare:

    python3 -I tools/default_apps.py record FILE [APP]       with APP, once macOS offers it
    python3 -I tools/default_apps.py compare APP FOLDER STEPS

FOLDER has 0.json from before, and one more for each of the STEPS: 1.json, and 2.json after an
update. A default that an update changes is told, also where nothing opened the file at the start.
"""

import json
import subprocess
import sys
import tempfile
import time
from pathlib import Path

REGISTER = ("/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework"
            "/Support/lsregister")
# macOS knows these as text only where another app says so, and from 26 on Markdown by itself.
UNSURE = ["md", "markdown", "toml", "ini", "cfg", "conf", "lock", "env"]
SETTLE = 10  # Seconds. macOS 15 was seen to take in an app in Applications after 6.
KINDS = ["png", "jpg", "webp", "gif", "svg", "json", "yaml", "xml", "html", "txt", *UNSURE]
TEXT = "TextEdit.app"  # Offered for all that macOS knows as text.
ASK = """
ObjC.import("AppKit");
function run(paths) {
  const files = $.NSWorkspace.sharedWorkspace;
  return JSON.stringify(paths.map(path => {
    const url = $.NSURL.fileURLWithPath(path), app = files.URLForApplicationToOpenURL(url);
    const offered = files.URLsForApplicationsToOpenURL(url).js.map(one => one.path.js);
    return [app.isNil() ? null : app.path.js, offered];
  }));
}"""


def ask(folder):
    """The default app and those offered, for a file of each kind."""
    paths = [folder / f"file.{kind}" for kind in KINDS]
    for path in paths:
        path.write_text("{}\n")
    told = json.loads(subprocess.run(["osascript", "-l", "JavaScript", "-e", ASK, *paths],
                                     capture_output=True, text=True, check=True).stdout)
    if len(told) != len(KINDS):
        sys.exit(f"FAIL  macOS gave {len(told)} answers for {len(KINDS)} files")
    return {kind: (default, offered) for kind, (default, offered) in zip(KINDS, told)}


def name(app):
    return Path(app).name if app else "nothing"


def judge(before, after, app):
    """What is wrong, and what is only told: see above."""
    wrong, told = [], []
    for kind in KINDS:
        (old, offered_before), (now, offered) = before[kind], after[kind]
        if app in offered_before:
            wrong.append(f"offered for .{kind} before macOS was told of it")
        if now != old:
            # By its name: a copy that was started from another place is this app, too.
            only_new = old is None and name(now) != name(app)
            (told if only_new else wrong).append(f".{kind} opens with {name(now)}, before with {name(old)}")
        if app not in offered:
            unknown = kind in UNSURE and TEXT not in map(name, offered)
            (told if unknown else wrong).append(f"not offered for .{kind}")
    return wrong, told


def record(file, app=None):
    """Writes what macOS says now; with `app`, once it offers that for text, or never did in 30 seconds."""
    with tempfile.TemporaryDirectory() as folder:
        files = Path(folder).resolve()
        told = ask(files)
        for _ in range(30 if app else 0):
            if app in told["txt"][1]:
                time.sleep(SETTLE)  # It may be known from being started, and be taken in again.
                told = ask(files)
                break
            time.sleep(1)
            told = ask(files)
    Path(file).write_text(json.dumps(told, indent=1))


def read(file):
    told = json.loads(Path(file).read_text())
    if list(told) != KINDS:
        sys.exit(f"FAIL  {file} is not a record of every kind of file")
    return {kind: (default, offered) for kind, (default, offered) in told.items()}


def read_all(folder, steps):
    """The records from the start and after each step. One may not be missing without notice."""
    expected = [f"{number}.json" for number in range(steps + 1)]
    found = sorted(file.name for file in Path(folder).iterdir())
    if found != expected:
        sys.exit(f"FAIL  {len(expected)} records are needed, {', '.join(expected)}; there: {', '.join(found) or 'none'}")
    return [read(Path(folder, file)) for file in expected]


def compare(records, app):
    """Each step against the first record, in which there must be no copy of the app anywhere."""
    before, *steps = records
    there = [kind for kind in KINDS if name(app) in map(name, [before[kind][0], *before[kind][1]])]
    if there:
        return [f"offered for .{kind} at the start" for kind in there], []
    wrong, told = [], []
    for number, after in enumerate(steps, 1):
        for all_of_them, found in zip((wrong, told), judge(before, after, app)):
            all_of_them += [f"step {number}: {line}" for line in found]
    for number, (older, newer) in enumerate(zip(steps, steps[1:]), 2):
        told += [f"step {number}: .{kind} opens with {name(newer[kind][0])}, "
                 f"after step {number - 1} with {name(older[kind][0])}"
                 for kind in KINDS if newer[kind][0] != older[kind][0]]
    return wrong, told


def tell(after, wrong, told):
    """Prints it, and ends with whether something is wrong."""
    for kind, (default, _) in after.items():
        print(f"      .{kind:9} opens with {name(default)}")
    for line in told:
        print(f"NOTE  {line}")
    for line in wrong:
        print(f"FAIL  {line}")
    if not wrong:
        print("PASS  no file opens with another app than before; not offered at most where noted")
    sys.exit(bool(wrong))


def main():
    match sys.argv[1:]:
        case ["record", file, *app] if len(app) < 2:
            return record(file, *app)
        case ["compare", app, folder, ("1" | "2") as steps]:
            records = read_all(folder, int(steps))
            return tell(records[-1], *compare(records, app))
        case [app] if Path(app, "Contents/Info.plist").is_file():
            return tell_macos_of(str(Path(app).resolve()))
    sys.exit(__doc__)


def tell_macos_of(app):
    with tempfile.TemporaryDirectory() as folder:
        files = Path(folder).resolve()
        # It fails for an app that macOS does not know, which is as good.
        subprocess.run([REGISTER, "-u", app], capture_output=True)
        time.sleep(2)  # macOS takes it in after the command has ended.
        before = ask(files)
        subprocess.run([REGISTER, "-f", app], check=True)
        time.sleep(2)
        after = ask(files)
    tell(after, *judge(before, after, app))


if __name__ == "__main__":
    main()
