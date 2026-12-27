#!/usr/bin/env python3
"""Write the licenses of the crates in a build of Neu Edit, for its packages.

    python3 -I tools/licenses.py OUT_FILE [--target TARGET] [--sources OUT_DIR]

Lists every crate the build depends on, also the few that only run at build time: too many
rather than too few. Fails if a crate has neither a license text nor one in
packaging/licenses, so that a new dependency is not shipped without its own.

--sources copies the published source of the crates under the MPL and the EPL, which must be
offered along with a binary.
"""

import argparse
import json
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# The systems there are packages for, and what of them is not in the package.
TARGETS = {
    "x86_64-unknown-linux-gnu": "WebKitGTK, GTK and the other",
    "aarch64-apple-darwin": "WebKit, AppKit and the other",
}
NAMES = ("licen", "copying", "notice", "unlicense", "copyright")
NOT_TEXTS = {".rs", ".py", ".js", ".json", ".toml", ".sh", ".c", ".h", ".html"}
# Crates whose repository has the text, by the name of the file in packaging/licenses.
KEPT = {"rust-i18n-macro": "rust-i18n", "rust-i18n-support": "rust-i18n",
        "zed-xim-ctext": "xim-rs", "zed-xim-parser": "xim-rs",
        # One repository, whose text is the same for all.
        **dict.fromkeys(("block2", "objc-sys", "objc2-app-kit", "objc2-core-data", "objc2-core-image", "objc2-encode",
                         "objc2-foundation", "objc2-metal", "objc2-quartz-core"), "objc2")}
SOURCE_OFFERED = ("MPL-", "EPL-")


def crates(target):
    """The packages the binary is built from, without this repository's own."""
    command = ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target]
    metadata = json.loads(subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, check=True).stdout)
    packages = {package["id"]: package for package in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    waiting = [id for id, package in packages.items() if package["name"] == "neuedit"]
    found = set()
    while waiting:
        id = waiting.pop()
        if id not in found:
            found.add(id)
            waiting += [dep["pkg"] for dep in nodes[id]["deps"]
                        if any(kind["kind"] is None for kind in dep["dep_kinds"])]
    own = set(metadata["workspace_members"])
    return sorted((packages[id] for id in found - own), key=lambda package: (package["name"], package["version"]))


def texts(package):
    folder = Path(package["manifest_path"]).parent
    paths = sorted(path for path in folder.rglob("*")
                   if path.is_file() and path.suffix not in NOT_TEXTS
                   # Or in a folder named so.
                   and any(part.lower().startswith(NAMES) for part in path.relative_to(folder).parts))
    kept = ROOT / "packaging" / "licenses" / f"{KEPT.get(package['name'], package['name'])}.txt"
    if not paths and kept.exists():
        paths = [kept]
    if not paths and "Apache-2.0" in package["license"]:
        paths = [ROOT / "LICENSE"]  # The Apache License, chosen where there is a choice.
    return [path.read_text(errors="replace").strip() for path in paths]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("out", type=Path)
    parser.add_argument("--target", choices=TARGETS, default=next(iter(TARGETS)))
    parser.add_argument("--sources", type=Path)
    args = parser.parse_args()

    packages = crates(args.target)
    without = [f"{package['name']} {package['version']} ({package['license']})"
               for package in packages if not texts(package)]
    if without:
        sys.exit("no license text, add one to packaging/licenses: " + ", ".join(without))

    users = {}  # Each text once, with the crates it is for.
    for package in packages:
        for text in dict.fromkeys(texts(package)):
            users.setdefault(text, []).append(f"{package['name']} {package['version']}")
    offered = [package for package in packages if any(name in package["license"] for name in SOURCE_OFFERED)]

    lines = ["Neu Edit is built with the software below, and with the Rust standard library",
             f"(MIT OR Apache-2.0, https://github.com/rust-lang/rust). {TARGETS[args.target]}",
             "system libraries are not part of this package.", ""]
    for package in packages:
        where = package["repository"] or f"https://crates.io/crates/{package['name']}"
        lines.append(f"{package['name']} {package['version']}: {package['license']}, {where}")
    lines += ["", "The source of these is offered under their licenses. It is used unmodified, and is at the",
              "address given and beside this package where it was published:", ""]
    lines += [f"{package['name']} {package['version']}: {package['license']}, "
              f"https://static.crates.io/crates/{package['name']}/{package['name']}-{package['version']}.crate"
              for package in offered]
    for text, names in users.items():
        lines += ["", "=" * 80, "For " + ", ".join(names), "=" * 80, "", text]
    args.out.write_text("\n".join(lines) + "\n")

    if args.sources:
        args.sources.mkdir(parents=True, exist_ok=True)
        for package in offered:
            # registry/src/INDEX/NAME-VERSION/Cargo.toml, from registry/cache/INDEX/NAME-VERSION.crate
            folder = Path(package["manifest_path"]).parent
            archive = folder.parent.parent.parent / "cache" / folder.parent.name / f"{folder.name}.crate"
            shutil.copyfile(archive, args.sources / archive.name)
    print(f"{len(packages)} crates, {len(users)} license texts, source offered for {len(offered)}")


if __name__ == "__main__":
    main()
