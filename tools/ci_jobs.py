#!/usr/bin/env python3
"""What GitHub has to run for a change, so that the few Macs it has are asked for no more than that:

    python3 -I tools/ci_jobs.py [BASE]

Compares HEAD with the commit BASE, and prints lines for $GITHUB_OUTPUT:

    systems=[...]        the versions of macOS to build and try the app on
    deb=true|false       whether to make and try the package
    dmg=true|false       whether to make the disk image, and try it where it was made
    dmg_systems=[...]    the versions of macOS to try the disk image on besides

A file that no rule names counts as code of the app. Without BASE, for a new version, and
whenever it cannot be told what has changed, the answer is everything. Only if the same app was
tried on every macOS not long ago (tools/ci_earlier.py), a new version is not tried on all of
them again before its tag: then the disk image is made, and tried where it was made.
"""

import json
import re
import subprocess
import sys
import tempfile
from fnmatch import fnmatchcase
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ci_earlier  # noqa: E402
import release  # noqa: E402

ROOT = release.ROOT
MAC, DMG, DEB = "mac", "dmg", "deb"
MAC_TARGET = "aarch64-apple-darwin"
# The first that fits counts; `*` also takes a `/`.
RULES = [
    ("crates/*", {MAC}),
    # Packed into both.
    ("LICENSE", {DMG, DEB}),
    ("NOTICE", {DMG, DEB}),
    ("THIRD_PARTY.md", {DMG, DEB}),
    ("packaging/licenses/*", {DMG, DEB}),
    ("tools/licenses.py", {DMG, DEB}),
    (".github/workflows/release.yml", {DMG, DEB}),
    ("*.md", set()),
    ("docs/*", set()),
    (".gitignore", set()),
    ("deny.toml", set()),
    (".github/dependabot.yml", set()),
    (".github/workflows/ci.yml", set()),
    (".github/workflows/advisories.yml", set()),
    (".github/workflows/macs-again.yml", set()),
    # Of no use on GitHub's Macs.
    ("codemagic.yaml", set()),
    ("tools/codemagic_allow.py", set()),
    # For Linux alone. On a Mac, nothing depends on the vendored crate.
    ("packaging/linux/*", {DEB}),
    ("tools/package-deb.sh", {DEB}),
    ("tools/try-deb.sh", {DEB}),
    ("tools/release.py", {DEB}),
    ("tools/apt_index.py", {DEB}),
    ("tools/try_apt.py", set()),
    ("tools/smoke.py", set()),
    ("tools/smoke-parallel.sh", set()),
    ("tools/built_from_here.py", set()),
    ("tools/fake_portal.py", set()),
    ("tools/check_vendor.py", set()),
    ("tools/measure.py", set()),
    ("tools/ime/*", set()),
    ("tools/prompts/*", set()),
    ("vendor/gpui-fast-linux/*", set()),
    # The CI workflow runs them, and every pull request this.
    ("tools/test_*.py", set()),
    ("tools/ci_*.py", set()),
    ("tools/package-dmg.sh", {DMG}),
    ("tools/try-dmg.sh", {DMG}),
    ("tools/try-dmg-update.sh", {DMG}),
    ("tools/package-app.py", {MAC, DMG}),
    ("packaging/macos/*", {MAC, DMG}),
    ("packaging/*", {MAC, DMG, DEB}),
    # The app shows it, too.
    ("brand/*", {MAC, DMG, DEB}),
    ("*", {MAC}),
]
MANIFESTS = ("Cargo.toml", "crates/*/Cargo.toml")
LOCK = "Cargo.lock"
SECTION = re.compile(r"^\s*\[+(.*?)\]+\s*(?:#.*)?$")
DEPENDENCIES = re.compile(r"(?:^|\.)(?:dev-|build-)?dependencies(?:\.[^.]+)?$")


OWN_LOCKED = re.compile(r'^(name = "(?:ne-core|neuedit)"\nversion = )".*"$', re.MULTILINE)


class Unknown(Exception):
    """It cannot be told what has changed."""


def git(*command):
    return subprocess.run(["git", *command], cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True).stdout


def needs(files):
    """What the change of these files asks for, whatever has changed in them."""
    return set().union(*(next(needed for pattern, needed in RULES if fnmatchcase(name, pattern)) for name in files))


def is_manifest(name):
    return any(fnmatchcase(name, pattern) for pattern in MANIFESTS)


def beside_dependencies(manifest):
    """The text of a Cargo.toml without its lists of dependencies."""
    kept, keep = [], True
    for line in manifest.splitlines():
        if section := SECTION.match(line):
            keep = not DEPENDENCIES.search(section[1])
        if keep:
            kept.append(line)
    return kept


def mac_dependencies(folder):
    """All that is built on a Mac for the workspace in `folder`, tests included, and with which features."""
    # Also with the official GPUI.
    return [resolved(folder, *options) for options in ((), ("--no-default-features",))]


def resolved(folder, *options):
    told = subprocess.run(["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", MAC_TARGET, *options],
                          cwd=folder, check=True, stdout=subprocess.PIPE, text=True).stdout
    metadata = json.loads(told.replace(str(Path(folder).resolve()), ""))
    return {node["id"]: (sorted(node["features"]), sorted(json.dumps(one, sort_keys=True) for one in node["deps"]))
            for node in metadata["resolve"]["nodes"]}


def mac_dependencies_differ(base):
    """Also true if cargo cannot tell."""
    with tempfile.TemporaryDirectory(prefix="neuedit-base-") as folder:
        before = Path(folder).resolve() / "base"
        try:
            git("worktree", "add", "--quiet", "--detach", str(before), base)
            return mac_dependencies(before) != mac_dependencies(ROOT)
        except (OSError, subprocess.CalledProcessError, ValueError, KeyError, TypeError) as error:
            warn(f"cannot compare the dependencies on a Mac: {error!r}")
            return True
        finally:
            subprocess.run(["git", "worktree", "remove", "--force", str(before)], cwd=ROOT, capture_output=True)


def changed_files(base):
    # Without --no-renames, a file that moved would be told by its new name alone.
    files = [name for name in git("diff", "--name-only", "--no-renames", "-z", base, "HEAD").split("\0") if name]
    if not files:
        raise Unknown(f"nothing differs from {base}")
    return files


def of_manifests(base, files):
    """What the changed manifests ask for: less than other files, if only dependencies have changed."""
    texts = [[git("show", f"{commit}:{name}") for commit in (base, "HEAD")] for name in files if is_manifest(name)]
    if any(beside_dependencies(before) != beside_dependencies(after) for before, after in texts):
        return {MAC, DMG, DEB}
    return {MAC} if mac_dependencies_differ(base) else set()


def without_version(name, text):
    """The text of Cargo.toml or Cargo.lock, whatever the version of Neu Edit."""
    return OWN_LOCKED.sub(r"\1", text) if name == LOCK else release.OWN_VERSION.sub("", text)


def same_app(tried):
    """Whether HEAD comes after the commit `tried`, and is no other app on a Mac but for its version."""
    if subprocess.run(["git", "merge-base", "--is-ancestor", tried, "HEAD"], cwd=ROOT, capture_output=True).returncode:
        if git("rev-parse", "--is-shallow-repository").strip() == "true":
            raise Unknown("the history is cut off")
        return False
    files = changed_files(tried)
    versions = [name for name in files if name in ("Cargo.toml", LOCK)]
    if needs([name for name in files if name not in versions]) & {MAC, DMG}:
        return False
    return all(without_version(name, git("show", f"{tried}:{name}")) == without_version(name, git("show", f"HEAD:{name}"))
               for name in versions)


def tried_before():
    """The run that tried this app on every macOS, or None."""
    try:
        return next((run for run, commit in ci_earlier.passed() if same_app(commit)), None)
    except (Unknown, OSError, subprocess.CalledProcessError, ValueError, KeyError, TypeError) as error:
        warn(f"cannot tell what was tried before: {error!r}")
        return None


def everything():
    return {"systems": release.systems(own_manifest()), "deb": True, "dmg": True, "dmg_systems": release.systems(own_manifest())}


def own_manifest():
    return (ROOT / "Cargo.toml").read_text(encoding="utf-8")


def compared(base):
    files = changed_files(base)
    everyday = release.systems(own_manifest(), git("show", f"{base}:Cargo.toml"))
    if len(everyday) != 1:  # Another version: a release is prepared.
        run = tried_before()
        if run is None:
            return everything()
        print(f"::notice::tried on every macOS before, but for the version: run {run}", file=sys.stderr)
        return {"systems": [], "deb": True, "dmg": True, "dmg_systems": []}
    manifests = [name for name in files if name == LOCK or is_manifest(name)]
    needed = needs([name for name in files if name not in manifests])
    if manifests:
        needed |= of_manifests(base, manifests)
    return {"systems": everyday if MAC in needed else [], "deb": DEB in needed, "dmg": DMG in needed, "dmg_systems": []}


def jobs(base=None):
    if base is None:
        return everything()
    try:
        return compared(base)
    except (Unknown, OSError, subprocess.CalledProcessError, ValueError, SystemExit) as error:
        warn(f"cannot tell what has changed, so everything is tried: {error}")
        return everything()


def lines(told):
    return [f"{name}={json.dumps(value)}" for name, value in told.items()]


def warn(text):
    print(f"::warning::{text}", file=sys.stderr)


if __name__ == "__main__":
    if len(sys.argv) > 2 or sys.argv[1:2] in (["-h"], ["--help"]):
        raise SystemExit(__doc__)
    print("\n".join(lines(jobs(*sys.argv[1:]))))
