#!/usr/bin/env python3
"""The rules for versions and tags, in one place for the scripts and the Release workflow.

    python3 -I tools/release.py deb-version 0.1.0-rc.1    0.1.0~rc.1, as Debian orders it
    python3 -I tools/release.py check v0.1.0              fails unless the tag fits this commit
    python3 -I tools/release.py notes v0.1.0              what the release says
    python3 -I tools/release.py older v0.1.0 FOLDER       fetches the package it has to update, if any
    python3 -I tools/release.py older-image FOLDER        fetches the disk image people have now, if any
    python3 -I tools/release.py systems [BASE]            the versions of macOS to try, as JSON
    python3 -I tools/release.py introduce v0.1.0 FILE     puts FILE at the top of the draft's text
    python3 -I tools/release.py sign-apt v0.1.0           signs the index for apt, and adds it to the draft
    python3 -I tools/release.py publish v0.1.0            publishes the draft, if it is still in order

Every version of macOS is tried before a release: without BASE, and when the version in
Cargo.toml is another than in the commit BASE. Any other change is tried on EVERYDAY alone.

The last three are for a maintainer, with a `gh` that is logged in. Drafts are changed by them
alone: GitHub can give a draft another tag, `untagged-...`, when something else in it is edited.

A version is X.Y.Z, or X.Y.Z-rc.N for a candidate. Nothing else is released.
"""

import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))  # `python3 -I` leaves it out
import apt_index  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
REPOSITORY = "repos/Trippy3/neuedit"
# Between what is written by hand and what `notes` made.
RULE = "\n---\n\n"
NUMBER = r"(0|[1-9][0-9]*)"
# The versions of macOS, and what GitHub calls its Macs with them.
SYSTEMS = {"15": "macos-15", "26": "macos-26", "27": "xcode-27"}
EVERYDAY = "26"
OWN_VERSION = re.compile(r'^version = "(.*)"$', re.MULTILINE)
VERSION = re.compile(rf"{NUMBER}\.{NUMBER}\.{NUMBER}(?:-rc\.([1-9][0-9]*))?", re.ASCII)


def parse(version):
    """What versions are ordered by. A candidate comes before its version."""
    match = VERSION.fullmatch(version)
    if not match:
        raise SystemExit(f"not a version to release: {version!r} (X.Y.Z or X.Y.Z-rc.N)")
    major, minor, patch, candidate = match.groups()
    return int(major), int(minor), int(patch), float("inf") if candidate is None else int(candidate)


def is_candidate(version):
    return parse(version)[3] != float("inf")


def from_tag(tag):
    if not tag.startswith("v"):
        raise SystemExit(f"not a tag of a version: {tag!r} (vX.Y.Z or vX.Y.Z-rc.N)")
    parse(tag[1:])
    return tag[1:]


def deb_version(version):
    """Debian sorts 0.1.0-rc.1 after 0.1.0, and 0.1.0~rc.1 before it."""
    parse(version)
    return version.replace("-", "~")


def deb_file(version):
    """The name package-deb.sh gives its first revision, the only one that is released."""
    return f"neuedit_{deb_version(version).replace('~', '.')}-1_amd64.deb"


def dmg_file(version):
    """The name package-dmg.sh gives the disk image for macOS."""
    parse(version)
    return f"NeuEdit-{version}-macos-arm64.dmg"


def changes(changelog, version):
    """The part of the changelog for `version`. A candidate has what is not released yet,
    which is left there for the version itself."""
    heading = r"Unreleased" if is_candidate(version) else rf"{re.escape(version)} - [0-9]{{4}}-[0-9]{{2}}-[0-9]{{2}}"
    match = re.search(rf"^## {heading}\n(.*?)(?=^## |\Z)", changelog, re.MULTILINE | re.DOTALL)
    if not match or not match[1].strip():
        wanted = "Unreleased" if is_candidate(version) else f"{version} - YYYY-MM-DD"
        raise SystemExit(f"CHANGELOG.md says nothing under '## {wanted}'")
    return match[1].strip()


def notes(changelog, version):
    text = changes(changelog, version)
    *others, newest = SYSTEMS
    if is_candidate(version):
        text = f"This is a candidate to try, not the release itself.\n\n{text}"
    else:  # `introduce` puts a text above that says the main ones already.
        text = f"<details>\n<summary>All changes</summary>\n\n{text}\n\n</details>"
    return f"""{text}

## Install

### Ubuntu

Tested on Ubuntu 22.04 and 24.04, amd64. To install it with apt and get updates with those of the system, follow the [README](https://github.com/Trippy3/neuedit/blob/v{version}/README.md#ubuntu).

To install the file by itself, download `{deb_file(version)}` and `SHA256SUMS`. In their folder, run this. It installs that file, and only if its checksum is right:

```bash
deb={deb_file(version)}
awk -v deb="$deb" '$2 == deb' SHA256SUMS | sha256sum --check --strict - &&
  sudo apt install "./$deb"
```

### macOS

For Macs with Apple silicon, tested on macOS {', '.join(others)} and {newest}. Download `{dmg_file(version)}`, open it, and drag Neu Edit to Applications.

It is not notarized by Apple, so macOS warns you the first time. Click Done, not Move to Trash. Then open Privacy & Security in System Settings, scroll down, and click Open Anyway. After an update macOS may ask for this again. The [README](https://github.com/Trippy3/neuedit/blob/v{version}/README.md#macos) has the steps, and how to update and remove it.

To check the file before you open it, download `SHA256SUMS` too and run this in their folder:

```sh
dmg={dmg_file(version)}
awk -v dmg="$dmg" '$2 == dmg' SHA256SUMS | shasum -a 256 --check --strict -
```

### Sources

The files ending in `sources.tar` have the sources of the parts under the MPL and the EPL.
"""


def updates_from(tags, published, version):
    """The tag of the one version whose package has to update to `version`, or None.

    For a version, its newest candidate: the one that was tried. Without candidates, and for
    a candidate, the newest version before it that was published, as that is what people have.
    """
    versions = [tag[1:] for tag in tags if tag.startswith("v") and VERSION.fullmatch(tag[1:])]
    older = sorted((other for other in versions if parse(other) < parse(version)), key=parse)
    own = [other for other in older if is_candidate(other) and parse(other)[:3] == parse(version)[:3]]
    if own and not is_candidate(version):
        return f"v{own[-1]}"
    released = [f"v{other}" for other in older if not is_candidate(other) and f"v{other}" in published]
    return released[-1] if released else None


def output(*command):
    return subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, check=True, text=True).stdout


def fetch_older(version, folder):
    """Puts the package that has to update to `version` in `folder`. Whatever keeps it from
    being the right one ends this: only where there is none to update may that be left out."""
    repository = f"repos/{os.environ['GITHUB_REPOSITORY']}"
    # Without the drafts: they cannot be read with the rights this has.
    published = output("gh", "api", "--paginate", f"{repository}/releases",
                       "--jq", ".[] | select(.draft | not) | .tag_name").split()
    tag = updates_from(output("git", "tag", "--list").split(), published, version)
    if tag is None:
        return None
    if tag in published:
        output("gh", "release", "download", tag, "--pattern", "*.deb", "--pattern", "SHA256SUMS", "--dir", str(folder))
    else:
        commit = output("git", "rev-parse", "--verify", f"refs/tags/{tag}^{{commit}}").strip()
        run = output("gh", "api", "--method", "GET", f"{repository}/actions/workflows/release.yml/runs",
                     "-f", "event=push", "-f", f"branch={tag}", "-f", f"head_sha={commit}", "-f", "status=success",
                     "--jq", ".workflow_runs[0].id // empty").strip()
        if not run:
            raise SystemExit(f"{tag} has to update to {version}, but no run made its package")
        output("gh", "run", "download", run, "--name", "deb", "--dir", str(folder))
    check_package(folder, tag[1:])
    return tag


def newest_published(published, version):
    """The tag of the newest version before `version` that people have, or None. No candidate."""
    known = [tag[1:] for tag in published if tag.startswith("v") and VERSION.fullmatch(tag[1:]) and not is_candidate(tag[1:])]
    return max((f"v{one}" for one in known if parse(one) < parse(version)), key=lambda tag: parse(tag[1:]), default=None)


def fetch_older_image(version, folder):
    """Puts the disk image that `version` will replace on Macs in `folder`, as its SHA256SUMS has it."""
    published = output("gh", "api", "--paginate", f"repos/{os.environ['GITHUB_REPOSITORY']}/releases",
                       "--jq", ".[] | select(.draft | not) | .tag_name").split()
    tag = newest_published(published, version)
    if tag is None:
        return None
    name = dmg_file(tag[1:])
    output("gh", "release", "download", tag, "--pattern", name, "--pattern", "SHA256SUMS", "--dir", str(folder))
    lines = [line.split() for line in (folder / "SHA256SUMS").read_text(encoding="utf-8").splitlines()]
    if [hashlib.sha256((folder / name).read_bytes()).hexdigest(), name] not in lines:
        raise SystemExit(f"{name} is not what its SHA256SUMS says")
    return tag


def check_package(folder, version):
    """Fails unless the one package in `folder` is that of `version`, as its SHA256SUMS has it."""
    name = deb_file(version)
    found = sorted(path.name for path in folder.glob("*.deb"))
    if found != [name]:
        raise SystemExit(f"wanted {name} alone, got {found}")
    lines = [line.split() for line in (folder / "SHA256SUMS").read_text(encoding="utf-8").splitlines()]
    if [hashlib.sha256((folder / name).read_bytes()).hexdigest(), name] not in lines:
        raise SystemExit(f"{name} is not what its SHA256SUMS says")
    wanted = ["neuedit", f"{deb_version(version)}-1"]
    own = [output("dpkg-deb", "-f", str(folder / name), field).strip() for field in ("Package", "Version")]
    if own != wanted:
        raise SystemExit(f"{name} holds {own}, not {wanted}")


def systems(manifest, before=None):
    """What to try the state with this Cargo.toml on, if it was the text `before`."""
    own, former = (OWN_VERSION.findall(text) if text is not None else None for text in (manifest, before))
    if len(own) != 1 or former is not None and len(former) != 1:
        raise SystemExit("cannot tell the version in Cargo.toml")
    names = [EVERYDAY] if own == former else SYSTEMS
    return [{"macos": name, "runner": SYSTEMS[name], "everyday": name == EVERYDAY} for name in names]


def crate_versions():
    metadata = json.loads(output("cargo", "metadata", "--format-version", "1", "--locked", "--no-deps"))
    return {package["name"]: package["version"] for package in metadata["packages"]}


def check(version):
    for name, own in crate_versions().items():
        if own != version:
            raise SystemExit(f"the tag says {version}, and Cargo.toml {own} for {name}")
    changes((ROOT / "CHANGELOG.md").read_text(encoding="utf-8"), version)


def github(path, change=None):
    """Asks GitHub, or changes what is there."""
    options = [] if change is None else ["--method", "PATCH", "--input", "-"]
    answer = subprocess.run(["gh", "api", f"{REPOSITORY}/{path}", *options], stdout=subprocess.PIPE, check=True,
                            text=True, input=None if change is None else json.dumps(change))
    return json.loads(answer.stdout)


def find_draft(version):
    """The draft, by its title: its tag may be the very thing that is wrong."""
    title = f"Neu Edit {version}"
    found = [release for release in github("releases?per_page=100") if release["draft"] and release["name"] == title]
    if len(found) != 1:
        raise SystemExit(f"wanted one draft called {title!r}, got {len(found)}")
    return found[0]


def files_of(release):
    return sorted((file["name"], file["digest"]) for file in release["assets"])


def change_release(before, tag, **change):
    """Changes the release, always with its tag. Fails unless it then has that tag, the change
    and the same files."""
    github(f"releases/{before['id']}", {"tag_name": tag, **change})
    after = github(f"releases/{before['id']}")
    wanted = {"tag_name": tag, **change}
    wrong = [f"{name} is {after[name]!r}" for name in wanted if after[name] != wanted[name]]
    if files_of(after) != files_of(before):
        wrong.append("the files are others")
    if wrong:
        raise SystemExit(f"release {before['id']} is not as it should be: {'; '.join(wrong)}")
    return after


def introduce(tag, text):
    """Puts `text` above what `notes` made, in place of what was put there before."""
    text = text.strip()
    if not text or RULE in f"\n{text}\n\n":
        raise SystemExit("the text is empty, or has a line '---' of its own")
    draft = find_draft(from_tag(tag))
    # GitHub may give the lines back with the ends of Windows.
    made = draft["body"].replace("\r\n", "\n").split(RULE)[-1].strip()
    return change_release(draft, tag, body=f"{text}\n{RULE}{made}")


def download(tag, folder, names):
    patterns = [word for name in names for word in ("--pattern", name)]
    subprocess.run(["gh", "release", "download", tag, "--repo", REPOSITORY.removeprefix("repos/"), "--dir", folder,
                    *patterns], check=True)


def attested(deb, tag):
    """Fails unless the workflow made `deb` for this tag."""
    if subprocess.run(["gh", "attestation", "--help"], capture_output=True).returncode:
        raise SystemExit("this gh cannot verify attestations: RELEASING.md says how to use a newer one")
    subprocess.run(["gh", "attestation", "verify", deb, "--repo", REPOSITORY.removeprefix("repos/"),
                    "--signer-workflow", f"{REPOSITORY.removeprefix('repos/')}/.github/workflows/release.yml",
                    "--source-ref", f"refs/tags/{tag}"], check=True)


def digest(path):
    return f"sha256:{hashlib.sha256(path.read_bytes()).hexdigest()}"


def fetch_draft(draft, tag, folder, more=()):
    """The package in the draft, if the workflow made it and it is as SHA256SUMS says; and the files in `more`."""
    version = from_tag(tag)
    names = [deb_file(version), "SHA256SUMS", *more]
    download(tag, folder, names)
    if not {(name, digest(folder / name)) for name in names} <= set(files_of(draft)):
        raise SystemExit("the files fetched are not the ones that the draft lists")
    check_package(folder, version)
    deb = folder / deb_file(version)
    attested(deb, tag)
    return deb


def key_of(tag):
    """The public key in the tagged commit: what users have."""
    path = apt_index.KEY.relative_to(ROOT).as_posix()
    return subprocess.run(["git", "show", f"{tag}:{path}"], cwd=ROOT, stdout=subprocess.PIPE, check=True).stdout


def check_index(draft, tag):
    """Fails unless apt can install the version from what the draft holds, which is fetched anew."""
    if not apt_index.KEY.is_file():
        raise SystemExit(f"there is no key to check the index for apt with: {apt_index.KEY}")
    if key_of(tag) != apt_index.KEY.read_bytes():
        raise SystemExit(f"{tag} has another key for apt than {apt_index.KEY}")
    if not set(apt_index.FILES) <= {file["name"] for file in draft["assets"]}:
        raise SystemExit(f"the draft has no index for apt: `sign-apt {tag}` adds it")
    with tempfile.TemporaryDirectory() as folder:
        deb = fetch_draft(draft, tag, Path(folder), apt_index.FILES)
        apt_index.check(Path(folder), deb, from_tag(tag), apt_index.KEY)


def upload(tag, paths):
    subprocess.run(["gh", "release", "upload", tag, "--repo", REPOSITORY.removeprefix("repos/"), "--clobber", *paths],
                   check=True)


def sign_apt(tag):
    """Adds the signed index to the draft. It may be done again until the draft is published."""
    version = from_tag(tag)
    if is_candidate(version):
        raise SystemExit("apt is not offered candidates")
    draft = find_draft(version)
    if draft["tag_name"] != tag:
        raise SystemExit(f"the draft's tag is {draft['tag_name']!r}, not {tag!r}: `introduce` puts it right")
    with tempfile.TemporaryDirectory() as folder:
        made = apt_index.write(fetch_draft(draft, tag, Path(folder)), version, Path(folder), apt_index.KEY)
        own = [(path.name, digest(path)) for path in made]
        upload(tag, made)
    after = github(f"releases/{draft['id']}")
    others = [file for file in files_of(draft) if file[0] not in apt_index.FILES]
    if after["tag_name"] != tag or not after["draft"] or files_of(after) != sorted(others + own):
        raise SystemExit(f"release {draft['id']} is not as it should be: look at its tag and its files")
    return after


def publish(tag):
    """Publishes the draft. It cannot be taken back, so whatever is not in order ends this before."""
    version = from_tag(tag)
    draft = find_draft(version)
    if draft["tag_name"] != tag:
        raise SystemExit(f"the draft's tag is {draft['tag_name']!r}, not {tag!r}: `introduce` puts it right")
    if draft["prerelease"] != is_candidate(version):
        raise SystemExit("only a candidate is a prerelease")
    # apt looks into the newest version: without a good index there, updates fail for everyone.
    if not is_candidate(version):
        check_index(draft, tag)
    # Without the tag, GitHub would make one, of whatever `main` is by now.
    github(f"git/ref/tags/{tag}")
    return change_release(draft, tag, draft=False)


def main(arguments):
    match arguments:
        case ["deb-version", version]:
            print(deb_version(version))
        case ["check", tag]:
            check(from_tag(tag))
        case ["notes", tag]:
            print(notes((ROOT / "CHANGELOG.md").read_text(encoding="utf-8"), from_tag(tag)), end="")
        case ["older", tag, folder]:
            older = fetch_older(from_tag(tag), Path(folder).absolute())
            print(f"to update: {older}" if older else "::notice::no version was published before: no update to try")
        case ["older-image", folder]:
            version, = OWN_VERSION.findall((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
            older = fetch_older_image(version, Path(folder).absolute())
            print(f"to update: {older}" if older else "::notice::no version was published before: no update to try")
        case ["systems"] | ["systems", _]:
            before = output("git", "show", f"{arguments[1]}:Cargo.toml") if arguments[1:] else None
            print(json.dumps(systems((ROOT / "Cargo.toml").read_text(encoding="utf-8"), before)))
        case ["introduce", tag, file]:
            print("still a draft:", introduce(tag, Path(file).read_text(encoding="utf-8"))["html_url"])
        case ["sign-apt", tag]:
            print("still a draft:", sign_apt(tag)["html_url"])
        case ["publish", tag]:
            print("published:", publish(tag)["html_url"])
        case _:
            raise SystemExit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
