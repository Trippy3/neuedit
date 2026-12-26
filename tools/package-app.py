#!/usr/bin/env python3
"""Make `target/app/Neu Edit.app` of a build of Neu Edit, on macOS.

    python3 -I tools/package-app.py [NEUEDIT]

NEUEDIT is the program, `target/release/neuedit` by default, which has to be built. The app
is signed for this computer only ("ad hoc", without a certificate): on another one, macOS
refuses it unless the user allows it.
"""

import platform
import plistlib
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def main() -> None:
    if len(sys.argv) > 2:
        sys.exit(__doc__)
    if platform.system() != "Darwin":
        sys.exit("an app can only be made and signed on macOS")
    program = Path(sys.argv[1]) if len(sys.argv) == 2 else ROOT / "target/release/neuedit"
    if not program.is_file():
        sys.exit(f"{program} is not there: cargo build --release --locked -p neuedit")
    version = subprocess.run([program, "--version"], capture_output=True, text=True, check=True).stdout.split()[1]

    app = ROOT / "target/app/Neu Edit.app"
    shutil.rmtree(app, ignore_errors=True)
    contents = app / "Contents"
    (contents / "MacOS").mkdir(parents=True)
    (contents / "Resources").mkdir()
    shutil.copy2(program, contents / "MacOS/neuedit")
    shutil.copy2(ROOT / "packaging/macos/neuedit.icns", contents / "Resources")
    for name in ("LICENSE", "NOTICE", "THIRD_PARTY.md"):
        shutil.copy2(ROOT / name, contents / "Resources")

    info = plistlib.loads((ROOT / "packaging/macos/Info.plist").read_bytes())
    # macOS takes only numbers here; `0.3.0-rc.1` keeps its number.
    info["CFBundleShortVersionString"] = info["CFBundleVersion"] = version.split("-")[0]
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))

    subprocess.run(["codesign", "--force", "--sign", "-", app], check=True)
    subprocess.run(["codesign", "--verify", "--strict", app], check=True)
    print(app)


if __name__ == "__main__":
    main()
