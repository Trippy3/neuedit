#!/usr/bin/env python3
"""Make `target/app/Neu Edit.app` of a build of Neu Edit, on macOS.

    python3 -I tools/package-app.py [--dev COMMIT] [NEUEDIT]

NEUEDIT is the program, `target/release/neuedit` by default, which has to be built. With
`--dev` it becomes `Neu Edit Dev.app`, to try beside the real one: with an identifier,
settings and a running instance of its own (`ne_core::edition`), and offered for no files.
COMMIT is shown in "About". The app is signed for this computer only ("ad hoc", without a
certificate): on another one, macOS refuses it unless the user allows it.
"""

import platform
import plistlib
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def build_number() -> str:
    """How many commits led here. macOS takes only numbers and periods for a build."""
    def git(*command: str) -> str:
        return subprocess.run(["git", *command], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()

    if git("rev-parse", "--is-shallow-repository") != "false":
        sys.exit("the history is cut short, so its commits cannot be counted: git fetch --unshallow")
    return git("rev-list", "--count", "HEAD")


def main() -> None:
    arguments = sys.argv[1:]
    commit = None
    if arguments[:1] == ["--dev"] and len(arguments) > 1:
        commit, arguments = arguments[1], arguments[2:]
    if len(arguments) > 1 or any(argument.startswith("-") for argument in arguments):
        sys.exit(__doc__)
    if platform.system() != "Darwin":
        sys.exit("an app can only be made and signed on macOS")
    program = Path(arguments[0]) if arguments else ROOT / "target/release/neuedit"
    if not program.is_file():
        sys.exit(f"{program} is not there: cargo build --release --locked -p neuedit")
    version = subprocess.run([program, "--version"], capture_output=True, text=True, check=True).stdout.split()[1]

    info = plistlib.loads((ROOT / "packaging/macos/Info.plist").read_bytes())
    # macOS takes only numbers here; `0.3.0-rc.1` keeps its number.
    info["CFBundleShortVersionString"] = info["CFBundleVersion"] = version.split("-")[0]
    if commit:
        info["CFBundleName"] = info["CFBundleDisplayName"] = "Neu Edit Dev"
        info["CFBundleIdentifier"] += ".dev"
        info["CFBundleExecutable"] = info["CFBundleIconFile"] = "neuedit-dev"
        info["CFBundleVersion"] = build_number()
        info["NeuEditGitRevision"] = commit
        del info["CFBundleDocumentTypes"]

    app = ROOT / f"target/app/{info['CFBundleName']}.app"
    shutil.rmtree(app, ignore_errors=True)
    contents = app / "Contents"
    (contents / "MacOS").mkdir(parents=True)
    (contents / "Resources").mkdir()
    shutil.copy2(program, contents / "MacOS" / info["CFBundleExecutable"])
    shutil.copy2(ROOT / f"packaging/macos/{info['CFBundleIconFile']}.icns", contents / "Resources")
    for name in ("LICENSE", "NOTICE", "THIRD_PARTY.md"):
        shutil.copy2(ROOT / name, contents / "Resources")

    (contents / "Info.plist").write_bytes(plistlib.dumps(info))

    subprocess.run(["codesign", "--force", "--sign", "-", app], check=True)
    subprocess.run(["codesign", "--verify", "--strict", app], check=True)
    print(app)


if __name__ == "__main__":
    main()
