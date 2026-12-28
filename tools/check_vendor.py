#!/usr/bin/env python3
"""Check that the build uses vendor/gpui-fast-linux, and what it is made from.

    python3 tools/check_vendor.py            check
    python3 tools/check_vendor.py --diff     also print our changes to the published crate

- Cargo resolves gpui-fast-linux to the vendored copy, and to nothing else; an update of
  GPUI Fast to another version would leave the patch unused, with only a warning.
- The XIM text decoder is zed-xim-ctext; the older xim-ctext duplicates Japanese text.
- Official GPUI (`--no-default-features`) does not use the vendored crate.
- The published crate has the checksum we started from, and only the files listed here
  differ from it. It comes from Cargo's cache or, failing that, from crates.io; without
  it the check fails.
"""
import hashlib, io, json, os, subprocess, sys, tarfile, tempfile, urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NAME, VERSION = "gpui-fast-linux", "0.1.24"
CHECKSUM = "6cc51a31e5e6ced7a24010af692016d99c3748c5aaa00873e6f9179dd94e24ec"
PUBLISHED = f"https://static.crates.io/crates/{NAME}/{NAME}-{VERSION}.crate"
VENDORED = ROOT / "vendor" / NAME
CHANGED = {
    "src/gpui_platform_linux.rs", "src/fast/mod.rs", "src/fast/xim.rs", "src/linux/x11/client.rs",
    "src/linux/x11/clipboard.rs", "src/linux/x11/window.rs", "src/linux/x11/xim_handler.rs",
}
ADDED = {"src/fast/input_order.rs", "src/fast/left_composition.rs", "src/fast/xim_order.rs"}


def packages():
    command = ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform",
               "x86_64-unknown-linux-gnu"]
    found = json.loads(subprocess.run(command, cwd=ROOT, check=True, capture_output=True, text=True).stdout)
    used = {node["id"] for node in found["resolve"]["nodes"]}
    return [package for package in found["packages"] if package["id"] in used]


def check(what, fine):
    print("ok  " if fine else "FAIL", what)
    return fine


def files(folder):
    return {str(path.relative_to(folder)): path.read_bytes() for path in folder.rglob("*") if path.is_file()}


def published_crate():
    """The crate as published, or None. A copy in the cache that is not it is not used."""
    home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    for archive in home.glob(f"registry/cache/*/{NAME}-{VERSION}.crate"):
        data = archive.read_bytes()
        if hashlib.sha256(data).hexdigest() == CHECKSUM:
            return data
    try:
        with urllib.request.urlopen(PUBLISHED, timeout=60) as response:
            data = response.read()
    except OSError as error:
        print(f"     {PUBLISHED}: {error}")
        return None
    return data if hashlib.sha256(data).hexdigest() == CHECKSUM else None


def main():
    fine = True
    used = packages()
    ours = [package for package in used if package["name"] == NAME]
    fine &= check(f"{NAME} is the vendored copy, once",
                  [Path(package["manifest_path"]) for package in ours] == [VENDORED / "Cargo.toml"])
    fine &= check(f"its version is still {VERSION}", all(package["version"] == VERSION for package in ours))
    decoders = {package["name"] for package in used if package["name"].endswith("xim-ctext")}
    fine &= check("Japanese text is decoded by zed-xim-ctext alone", decoders == {"zed-xim-ctext"})
    # `cargo metadata` lists optional dependencies nothing turns on; `cargo tree` does not.
    tree = ["cargo", "tree", "--locked", "-p", "neuedit", "-e", "normal", "--prefix", "none", "-f", "{p}"]
    listed = [subprocess.run([*tree, *options], cwd=ROOT, check=True, capture_output=True, text=True).stdout
              for options in ([], ["--no-default-features"])]
    fine &= check("official GPUI does not use it", NAME in listed[0] and NAME not in listed[1])
    fine &= check("its license is kept", (VENDORED / "LICENSE").is_file())

    data = published_crate()
    if not check("the published crate is at hand, with its checksum", data is not None):
        sys.exit(1)
    with tempfile.TemporaryDirectory() as folder:
        with tarfile.open(fileobj=io.BytesIO(data)) as crate:
            crate.extractall(folder, filter="data") if hasattr(tarfile, "data_filter") else crate.extractall(folder)
        published = Path(folder) / f"{NAME}-{VERSION}"
        before, after = files(published), files(VENDORED)
        changed = {name for name in before.keys() & after.keys() if before[name] != after[name]}
        fine &= check("only the listed files differ from it",
                      changed == CHANGED and after.keys() - before.keys() == ADDED and before.keys() <= after.keys())
        if "--diff" in sys.argv:
            os.symlink(published, Path(folder) / "a")
            os.symlink(VENDORED, Path(folder) / "b")
            subprocess.run(["diff", "-ruN", "a/src", "b/src"], cwd=folder)
    sys.exit(not fine)


if __name__ == "__main__":
    main()
