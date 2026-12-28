#!/usr/bin/env python3
"""Whether Finder offers an app for files without making it the default for any, on a Mac:

    python3 -I tools/default_apps.py APP

macOS picks the default by itself. An app that names a kind of file more exactly than the
others is preferred, also with `LSHandlerRank` set to `Alternate`. So this asks macOS, instead
of reading what the app declares. Tells macOS about the app, as moving it to Applications does.
"""

import json
import subprocess
import sys
import tempfile
import time
from pathlib import Path

REGISTER = ("/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework"
            "/Support/lsregister")
KINDS = ["png", "jpg", "webp", "gif", "svg", "md", "markdown", "json", "yaml", "xml", "html", "txt",
         "toml", "ini", "cfg", "conf", "lock", "env"]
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
    told = subprocess.run(["osascript", "-l", "JavaScript", "-e", ASK, *paths],
                          capture_output=True, text=True, check=True).stdout
    return dict(zip(KINDS, json.loads(told)))


def main():
    if len(sys.argv) != 2 or not Path(sys.argv[1], "Contents/Info.plist").is_file():
        sys.exit(__doc__)
    app = Path(sys.argv[1]).resolve()
    subprocess.run([REGISTER, "-f", app], check=True)
    time.sleep(2)  # macOS takes it in after the command has ended.
    with tempfile.TemporaryDirectory() as folder:
        answers = ask(Path(folder).resolve())
    wrong = []
    for kind, (default, offered) in answers.items():
        print(f"      {kind:9} opens with {Path(default).name if default else 'nothing'}")
        if default and Path(default).resolve() == app:
            wrong.append(f"the default for .{kind}")
        if app not in [Path(one).resolve() for one in offered]:
            wrong.append(f"not offered for .{kind}")
    print(f"FAIL  {', '.join(wrong)}" if wrong else "PASS  offered for every kind, the default for none")
    sys.exit(bool(wrong))


if __name__ == "__main__":
    main()
