#!/usr/bin/env python3
"""Whether Homebrew installs, updates and removes Neu Edit, and never while it runs.

    python3 -I tools/try_homebrew.py LOGS [--with-old-homebrew]

Only for a throw-away machine of GitHub Actions: it changes Homebrew, its packages, the
applications and the settings of the user. The tap exists on that machine only.

What each command of Homebrew said goes to a file of its own in the folder LOGS. Ends with 0
only if everything that is planned was tried and is right.
"""

import json
import os
import re
import shutil
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import app_check  # noqa: E402

OLD, NEW = "0.3.1", "0.3.2"
TAP, CASK = "trippy3/tap", "trippy3/tap/neuedit"
APP = Path("/Applications/Neu Edit.app")
RUNNING = "Neu Edit is running. Save your work, quit it (Command-Q), and run this again. Nothing was changed."
CANNOT_TELL = "Cannot tell whether Neu Edit is running"
# The first Homebrew seen to fail after updating Neu Edit, on a Mac with an old pkgconf.
OLD_HOMEBREW = "7.0.11"
PATIENCE = 600

STOPS = [
    f"{what}: {told}"
    for what in ("update with unsaved edits", "removal with unsaved edits", "update without a window",
                 "update when started by the command", "update when it cannot tell")
    for told in ("stopped for this reason only", "nothing has changed", "the message is short")
]
PLANNED = [
    "another version is not adopted", "the app is then as it was", "the same version is adopted",
    "the command starts the adopted one",
    *STOPS,
    "after a stopped removal, trusting the cask again is enough",
    "the unsaved edit is still there, and can be saved",
    "a program of the same name does not stop the update",
    "the update says that it worked", "pkgconf was looked at in it", "the new version is there",
    "the command starts the new one", "the update keeps the settings",
    "it is installed anew", "that keeps the settings",
    "it is removed", "the app and the link are gone", "that keeps the settings, and the user's own link",
    "the short command installs it", "only this cask is trusted",
    "brew style", "brew audit",
]
WITH_OLD = ["an old Homebrew stops for a running app too", "then nothing has changed",
            "an old Homebrew updates the app too, and then fails for pkgconf"]


class Trial:
    def __init__(self, logs: Path, planned: list[str]):
        self.logs, self.planned = logs, planned
        self.results: dict[str, bool] = {}
        self.count = 0
        self.env = dict(os.environ, HOMEBREW_NO_AUTO_UPDATE="1", HOMEBREW_NO_INSTALL_CLEANUP="1",
                        HOMEBREW_NO_AUTOREMOVE="1", HOMEBREW_NO_ANALYTICS="1", HOMEBREW_NO_ENV_HINTS="1",
                        HOMEBREW_NO_COLOR="1", HOMEBREW_NO_EMOJI="1")
        # With this, Homebrew writes its errors for GitHub and not as a user sees them.
        self.env.pop("GITHUB_ACTIONS", None)
        self.token = self.env.pop("GITHUB_TOKEN", "")
        self.prefix = Path(self.brew("--prefix")[1].strip())
        self.link = self.prefix / "bin/neuedit"
        self.cask = Path(self.brew("--repository")[1].strip()) / "Library/Taps/trippy3/homebrew-tap/Casks/neuedit.rb"

    def told(self, name: str, ok: bool, detail: object = "") -> None:
        print(f"{'PASS' if ok else 'FAIL'}  {name}" + (f"  ({detail})" if detail and not ok else ""), flush=True)
        if name not in self.planned or name in self.results:
            raise RuntimeError(f"not planned, or told twice: {name}")
        self.results[name] = bool(ok)

    def brew(self, *args: str, **more: str) -> tuple[int, str]:
        """Runs Homebrew. What it says is in a file of its own, never beside another's."""
        self.count += 1
        done = subprocess.run(["brew", *args], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                              text=True, env=dict(self.env, **more), timeout=PATIENCE)
        name = re.sub(r"[^a-z0-9.]+", "-", " ".join(args).lower()).strip("-")
        (self.logs / f"{self.count:02}-{name}.log").write_text(f"$ brew {' '.join(args)}\n{done.stdout}\nexit {done.returncode}\n")
        return done.returncode, done.stdout

    def must(self, *args: str) -> str:
        """For what is no check of its own, but has to work before the next one."""
        code, said = self.brew(*args)
        if code:
            raise RuntimeError(f"brew {' '.join(args)} ended with {code}:\n{said}")
        return said

    def offer(self, version: str) -> None:
        """Puts the cask of `version` into the tap."""
        text = (Path(__file__).resolve().parent.parent / "packaging/homebrew/neuedit.rb.in").read_text()
        self.cask.parent.mkdir(parents=True, exist_ok=True)
        self.cask.write_text(text.replace("@VERSION@", version).replace("@SHA256@", checksum(version)))

    def recorded(self) -> str:
        return self.brew("list", "--cask", "--versions", "neuedit")[1].strip()

    def kept_versions(self) -> list[str]:
        """What Homebrew has on the disk about it. Unlike `recorded`, this needs no trust."""
        return sorted(path.name for path in (self.prefix / "Caskroom/neuedit").glob("[0-9]*"))

    def state(self) -> dict[str, object]:
        """What stopping must leave alone."""
        signed = subprocess.run(["codesign", "-dvvv", APP], capture_output=True, text=True).stderr
        return {
            "version": installed(), "signature": re.findall("^CDHash=.*", signed, re.M),
            "link": os.readlink(self.link) if self.link.is_symlink() else None,
            "recorded": self.kept_versions(), "settings": settings(),
            "processes": sorted(subprocess.run(["pgrep", "-x", "neuedit"], capture_output=True, text=True).stdout.split()),
        }

    def stops(self, what: str, *args: str, reason: str = RUNNING) -> None:
        """The command must fail, for `reason` and for nothing else, and change nothing."""
        before = self.state()
        code, said = self.brew(*args)
        after = self.state()
        errors = [line for line in said.splitlines() if line.startswith("Error:")]
        other = [sign for sign in ("undefined method", "pkgconf", "Removing App", "Unlinking Binary") if sign in said]
        self.told(f"{what}: stopped for this reason only",
                  code != 0 and reason in said and len(errors) == 1 and "/bin/sh" in errors[0] and not other,
                  f"exit {code}, errors {errors}, also {other}")
        self.told(f"{what}: nothing has changed", before == after and bool(before["processes"]), f"{before} {after}")
        lines = said.strip().splitlines()
        self.told(f"{what}: the message is short", len(lines) <= 12 and "launchd" not in said and said.count(reason) == 1,
                  f"{len(lines)} lines:\n{said}")


def fetch(url: str) -> bytes:
    with urllib.request.urlopen(url, timeout=PATIENCE) as answer:
        return answer.read()


def release(version: str, name: str) -> str:
    return f"https://github.com/Trippy3/neuedit/releases/download/v{version}/{name}"


def checksum(version: str, known: dict[str, str] = {}) -> str:
    if version not in known:
        found = re.findall(rf"^([0-9a-f]{{64}})  NeuEdit-{re.escape(version)}-macos-arm64\.dmg$",
                           fetch(release(version, "SHA256SUMS")).decode(), re.M)
        if len(found) != 1:
            raise RuntimeError(f"no checksum of {version}")
        known[version] = found[0]
    return known[version]


def install_by_hand(version: str, work: Path) -> None:
    """As from the disk image, which is checked first."""
    image, at = work / "app.dmg", work / "image"
    image.write_bytes(fetch(release(version, f"NeuEdit-{version}-macos-arm64.dmg")))
    subprocess.run(["shasum", "-a", "256", "--check", "-"], input=f"{checksum(version)}  {image}\n", text=True, check=True)
    subprocess.run(["hdiutil", "attach", "-quiet", "-readonly", "-nobrowse", "-mountpoint", at, image], check=True)
    subprocess.run(["ditto", at / APP.name, APP], check=True)
    subprocess.run(["hdiutil", "detach", "-quiet", "-force", at], check=True)


def installed() -> str | None:
    if not APP.exists():
        return None
    return subprocess.run(["defaults", "read", APP / "Contents/Info", "CFBundleShortVersionString"],
                          capture_output=True, text=True).stdout.strip()


SETTINGS = Path.home() / ".config/neuedit"
OWN_LINK = Path.home() / ".local/bin/neuedit"


def settings() -> dict[str, tuple[int, bytes]]:
    """Every file of the settings, with its permissions."""
    return {str(path.relative_to(SETTINGS)): (path.stat().st_mode, path.read_bytes())
            for path in sorted(SETTINGS.rglob("*")) if path.is_file()}


def version_of(command: Path) -> str:
    return subprocess.run([command, "--version"], capture_output=True, text=True, timeout=60).stdout.strip()


def make_pkgconf_old(trial: Trial) -> None:
    """As on a Mac whose macOS was updated since: only then does `brew upgrade` look at pkgconf."""
    trial.must("install", "--formula", "pkgconf")
    receipts = list((trial.prefix / "Cellar/pkgconf").glob("*/INSTALL_RECEIPT.json"))
    if len(receipts) != 1:
        raise RuntimeError(f"receipts of pkgconf: {receipts}")
    receipt = json.loads(receipts[0].read_text())
    receipt["built_on"] = dict(receipt.get("built_on") or {}, os_version="macOS 14")
    receipts[0].write_text(json.dumps(receipt))


def trust_again(trial: Trial) -> None:
    """Homebrew forgets that a single cask is trusted even if removing it was stopped
    (`cmd/uninstall.rb` of 7.0.22), and then refuses to update it. It has to say what to do."""
    code, said = trial.brew("upgrade", "--cask", "--dry-run", "neuedit")
    told = code == 0 or f"brew trust --cask {CASK}" in said
    trial.must("trust", "--cask", CASK)
    again, more = trial.brew("upgrade", "--cask", "--dry-run", "neuedit")
    trial.told("after a stopped removal, trusting the cask again is enough", told and again == 0 and NEW in more,
               f"exit {code}\n{said}\nexit {again}\n{more}")


def while_it_runs(trial: Trial, work: Path) -> None:
    update, remove = ("upgrade", "--cask", "neuedit"), ("uninstall", "--cask", "neuedit")
    app = app_check.Check(APP, None)
    document = app.file("unsaved.toml", "a = 1\n")
    app.open(document)
    app.comes_forward()
    app.needs_titles()
    time.sleep(2)
    app.tell('keystroke "x"')
    if not app_check.wait_for(lambda: any("•" in title for title in app.titles())):
        raise RuntimeError(f"no unsaved edit: {app.titles()}")
    trial.stops("update with unsaved edits", *update)
    trial.stops("removal with unsaved edits", *remove)
    trust_again(trial)
    unsaved = document.read_text() == "a = 1\n" and any("•" in title for title in app.titles())
    app.open()
    app.comes_forward()
    app.tell('keystroke "s" using command down')
    trial.told("the unsaved edit is still there, and can be saved",
               unsaved and app_check.wait_for(lambda: document.read_text() == "xa = 1\n"), repr(document.read_text()))

    app.tell('keystroke "w" using command down')
    if not app_check.wait_for(lambda: not app.titles()):
        raise RuntimeError(f"still a window: {app.titles()}")
    trial.stops("update without a window", *update)
    if not app.quit():
        raise RuntimeError("it did not end")

    started = subprocess.run([trial.link, document], env=app.env, stdin=subprocess.DEVNULL, timeout=60)
    if started.returncode or not app_check.wait_for(app.titles):
        raise RuntimeError(f"the command opened no window: exit {started.returncode}")
    trial.stops("update when started by the command", *update)
    if not app.quit():
        raise RuntimeError("the one started by the command did not end")

    # A program of another user: which one it is cannot be seen.
    other = work / "other/neuedit"
    other.parent.mkdir()
    subprocess.run(["cc", "-x", "c", "-", "-o", other], input="#include <unistd.h>\nint main(void) { for (;;) pause(); }\n",
                   text=True, check=True)
    foreign = subprocess.Popen(["sudo", "-n", other], stdin=subprocess.DEVNULL)
    app_check.wait_for(lambda: subprocess.run(["pgrep", "-x", "neuedit"], capture_output=True).returncode == 0)
    trial.stops("update when it cannot tell", *update, reason=CANNOT_TELL)
    subprocess.run(["sudo", "-n", "pkill", "-x", "neuedit"], check=True)
    foreign.wait(30)

    # One of the user's own is seen to be something else.
    own = subprocess.Popen([other], stdin=subprocess.DEVNULL)
    make_pkgconf_old(trial)
    code, said = trial.brew(*update)
    trial.told("a program of the same name does not stop the update", installed() == NEW and own.poll() is None, said)
    own.kill()
    own.wait()
    trial.told("the update says that it worked", code == 0, f"exit {code}\n{said}")
    trial.told("pkgconf was looked at in it", "Reinstalled pkgconf due to macOS version mismatch" in said, said)


def everything(trial: Trial, work: Path) -> None:
    trial.must("update")
    print(f"      {trial.must('--version').splitlines()[0]}, macOS {os.popen('sw_vers -productVersion').read().strip()}")
    if APP.exists() or trial.recorded():
        raise RuntimeError("Neu Edit is here already")
    SETTINGS.mkdir(parents=True)
    (SETTINGS / "config.toml").write_text('# my own\ntheme = "dark"\n')
    (SETTINGS / "config.toml").chmod(0o600)
    OWN_LINK.parent.mkdir(parents=True, exist_ok=True)
    OWN_LINK.symlink_to(APP / "Contents/MacOS/neuedit")
    kept, target = settings(), os.readlink(OWN_LINK)

    install_by_hand(OLD, work)
    before = trial.state()
    trial.offer(NEW)
    code, said = trial.brew("install", "--cask", "--adopt", CASK)
    trial.told("another version is not adopted", code != 0 and "is different from the one being installed" in said, f"exit {code}\n{said}")
    trial.told("the app is then as it was", trial.state() == before, f"{before} {trial.state()}")
    trial.offer(OLD)
    code, said = trial.brew("install", "--cask", "--adopt", CASK)
    trial.told("the same version is adopted", code == 0 and trial.recorded() == f"neuedit {OLD}", f"exit {code}\n{said}")
    trial.told("the command starts the adopted one", version_of(trial.link) == f"neuedit {OLD}", version_of(trial.link))

    trial.offer(NEW)
    while_it_runs(trial, work)
    trial.told("the new version is there", installed() == NEW and trial.recorded() == f"neuedit {NEW}", trial.state())
    trial.told("the command starts the new one", version_of(trial.link) == f"neuedit {NEW}", version_of(trial.link))
    trial.told("the update keeps the settings", settings() == kept, settings())

    code, said = trial.brew("reinstall", "--cask", "neuedit")
    trial.told("it is installed anew", code == 0 and installed() == NEW, f"exit {code}\n{said}")
    trial.told("that keeps the settings", settings() == kept, settings())
    code, said = trial.brew("uninstall", "--cask", "neuedit")
    trial.told("it is removed", code == 0 and not trial.recorded(), f"exit {code}\n{said}")
    trial.told("the app and the link are gone", not APP.exists() and not trial.link.is_symlink())
    trial.told("that keeps the settings, and the user's own link", settings() == kept and os.readlink(OWN_LINK) == target, settings())

    trial.brew("untrust", "--cask", CASK)
    code, said = trial.brew("install", CASK)
    trial.told("the short command installs it", code == 0 and installed() == NEW, f"exit {code}\n{said}")
    trusted = [line.strip() for line in trial.must("trust").splitlines() if "trippy3" in line]
    trial.told("only this cask is trusted", trusted == [CASK], trusted)

    # These two are for developers of Homebrew, and switch its mode for them on.
    code, said = trial.brew("style", TAP)
    trial.told("brew style", code == 0, said)
    # It asks GitHub, which answers only so often to all of its machines together.
    code, said = trial.brew("audit", "--cask", "--online", CASK, HOMEBREW_GITHUB_API_TOKEN=trial.token)
    trial.told("brew audit", code == 0, said)
    trial.must("developer", "off")
    if WITH_OLD[0] in trial.planned:
        with_old_homebrew(trial, work / "old-homebrew")


def with_old_homebrew(trial: Trial, work: Path) -> None:
    """What a user's Mac showed: the app was updated, and yet the command failed."""
    work.mkdir()
    trial.must("uninstall", "--cask", "neuedit")
    # By hand first: macOS asks a person before it opens one that Homebrew has downloaded.
    install_by_hand(OLD, work)
    trial.offer(OLD)
    trial.must("install", "--cask", "--adopt", CASK)
    make_pkgconf_old(trial)
    repository = Path(trial.must("--repository").strip())
    for command in (["fetch", "--quiet", "--depth", "1", "origin", "tag", OLD_HOMEBREW], ["checkout", "--quiet", "--force", OLD_HOMEBREW]):
        subprocess.run(["git", "-C", repository, *command], check=True)
    if OLD_HOMEBREW not in (version := trial.must("--version")):
        raise RuntimeError(f"not {OLD_HOMEBREW}: {version}")
    trial.offer(NEW)
    app = app_check.Check(APP, None)
    app.open(app.file("old.toml", "a = 1\n"))
    app.needs_titles()
    before = trial.state()
    code, said = trial.brew("upgrade", "--cask", "neuedit")
    # What it says is longer there: it shows the environment, too.
    trial.told(WITH_OLD[0], code != 0 and f"output:\n{RUNNING}" in said, f"exit {code}\n{said}")
    trial.told(WITH_OLD[1], trial.state() == before and bool(before["processes"]), f"{before} {trial.state()}")
    if not app.quit():
        raise RuntimeError("it did not end")
    code, said = trial.brew("upgrade", "--cask", "neuedit")
    trial.told(WITH_OLD[2], code != 0 and "manifest_sha256" in said and installed() == NEW, f"exit {code}\n{said}")


def main() -> int:
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        sys.exit("only for a throw-away machine of GitHub Actions: this changes Homebrew, its packages and your settings")
    if len(sys.argv) < 2 or sys.argv[2:] not in ([], ["--with-old-homebrew"]):
        sys.exit(__doc__)
    logs = Path(sys.argv[1])
    logs.mkdir(parents=True)
    work = Path(os.environ["RUNNER_TEMP"]) / "try-homebrew"
    work.mkdir()
    trial = Trial(logs, PLANNED + (WITH_OLD if sys.argv[2:] else []))
    ended = False
    try:
        everything(trial, work)
        ended = True
    except Exception as error:  # What is left untried counts as failed, below.
        print(f"FAIL  stopped: {type(error).__name__}: {error}", flush=True)
        subprocess.run(["screencapture", "-x", logs / "stopped.png"])
    untried = [name for name in trial.planned if name not in trial.results]
    for name in untried:
        print(f"FAIL  not tried: {name}")
    right = sum(trial.results.values())
    print(f"{right} of {len(trial.planned)} right")
    return 0 if ended and right == len(trial.planned) and not untried else 1


if __name__ == "__main__":
    sys.exit(main())
