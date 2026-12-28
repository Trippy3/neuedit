#!/usr/bin/env python3
"""Make `target/app/Neu Edit.app` of a build of Neu Edit, on macOS.

    python3 -I tools/package-app.py [--dev COMMIT [--offered]] [NEUEDIT]

NEUEDIT is the program, `target/release/neuedit` by default, which has to be built. With
`--dev` it becomes `Neu Edit Dev.app`, to try beside the real one: with an identifier,
settings and a running instance of its own (`ne_core::edition`), and offered for no files
unless `--offered` asks for it.
COMMIT is shown in "About"; without `--dev` it is the one that is checked out. The app is signed for this computer only ("ad hoc", without a
certificate): on another one, macOS refuses it unless the user allows it.
"""

import platform
import plistlib
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def git(*command: str) -> str:
    return subprocess.run(["git", *command], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()


def revision() -> str:
    return git("rev-parse", "--short=9", "HEAD")


def build_number() -> str:
    """How many commits led here. macOS takes only numbers and periods for a build."""
    if git("rev-parse", "--is-shallow-repository") != "false":
        sys.exit("the history is cut short, so its commits cannot be counted: git fetch --unshallow")
    return git("rev-list", "--count", "HEAD")


def licenses() -> str:
    """Neu Edit's license and notices, and those of everything in it, in one text."""
    built_with = ROOT / "target/app/licenses"
    subprocess.run([sys.executable, "-I", ROOT / "tools/licenses.py", built_with, "--target", "aarch64-apple-darwin"],
                   check=True, stdout=subprocess.DEVNULL)
    parts = [ROOT / name for name in ("LICENSE", "NOTICE", "THIRD_PARTY.md", "brand/Sora-OFL.txt")]
    texts = [part.read_text(encoding="utf-8") for part in (*parts, built_with)]
    built_with.unlink()
    first = ("Neu Edit, https://github.com/Trippy3/neuedit\n\nLicensed under the Apache License, Version 2.0, which "
             "follows. After it: the notices,\nthe material from others in Neu Edit's own source, and what it is built with.\n")
    return f"\n{'=' * 80}\n\n".join((first, *texts))


def main() -> None:
    arguments = sys.argv[1:]
    commit, offered = None, False
    if arguments[:1] == ["--dev"] and len(arguments) > 1:
        commit, arguments = arguments[1], arguments[2:]
        if arguments[:1] == ["--offered"]:
            offered, arguments = True, arguments[1:]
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
    info["CFBundleShortVersionString"] = version.split("-")[0]
    # Goes up with each build, also from a candidate to its version: how macOS tells the newer.
    info["CFBundleVersion"] = build_number()
    info["NeuEditGitRevision"] = commit or revision()
    if commit:
        info["CFBundleName"] = info["CFBundleDisplayName"] = "Neu Edit Dev"
        info["CFBundleIdentifier"] += ".dev"
        info["CFBundleExecutable"] = info["CFBundleIconFile"] = "neuedit-dev"
        if not offered:
            del info["CFBundleDocumentTypes"], info["UTImportedTypeDeclarations"]

    app = ROOT / f"target/app/{info['CFBundleName']}.app"
    shutil.rmtree(app, ignore_errors=True)
    contents = app / "Contents"
    (contents / "MacOS").mkdir(parents=True)
    (contents / "Resources").mkdir()
    shutil.copy2(program, contents / "MacOS" / info["CFBundleExecutable"])
    shutil.copy2(ROOT / f"packaging/macos/{info['CFBundleIconFile']}.icns", contents / "Resources")
    (contents / "Resources/LICENSES.txt").write_text(licenses(), encoding="utf-8")
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))

    subprocess.run(["codesign", "--force", "--sign", "-", app], check=True)
    subprocess.run(["codesign", "--verify", "--strict", app], check=True)
    print(app)


if __name__ == "__main__":
    main()
