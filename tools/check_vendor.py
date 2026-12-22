#!/usr/bin/env python3
"""Check that the build uses vendor/gpui-fast-linux, and what it is made from.

    python3 tools/check_vendor.py            check
    python3 tools/check_vendor.py --diff     also print our changes to the published crate

- Cargo resolves gpui-fast-linux to the vendored copy, and to nothing else; an update of
  GPUI Fast to another version would leave the patch unused, with only a warning.
- xim-ctext still comes from the xim-rs commit that decodes Japanese text.
- Official GPUI (`--no-default-features`) does not use the vendored crate.
- The published crate, from Cargo's cache, has the checksum we started from, and only the
  files listed here differ from it (skipped if it is not in the cache).
"""
import hashlib, io, json, os, subprocess, sys, tarfile, tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NAME, VERSION = "gpui-fast-linux", "0.1.23"
CHECKSUM = "d70b560ad4935053b3846294c408b65441a04ea501d1a3aaa3a22ae075a09199"
VENDORED = ROOT / "vendor" / NAME
CHANGED = {
    "src/gpui_platform_linux.rs", "src/fast/mod.rs", "src/fast/xim.rs", "src/linux/x11/client.rs",
    "src/linux/x11/window.rs", "src/linux/x11/xim_handler.rs",
}
ADDED = {"src/fast/input_order.rs", "src/fast/left_composition.rs", "src/fast/xim_order.rs"}
XIM_CTEXT = "git+https://github.com/zed-industries/xim-rs.git?rev=16f35a2c881b815a2b6cdfd6687988e84f8447d8"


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


def main():
    fine = True
    used = packages()
    ours = [package for package in used if package["name"] == NAME]
    fine &= check(f"{NAME} is the vendored copy, once",
                  [Path(package["manifest_path"]) for package in ours] == [VENDORED / "Cargo.toml"])
    fine &= check(f"its version is still {VERSION}", all(package["version"] == VERSION for package in ours))
    ctext = [package["source"] or "" for package in used if package["name"] == "xim-ctext"]
    fine &= check("xim-ctext comes from the fixed commit", len(ctext) == 1 and ctext[0].startswith(XIM_CTEXT))
    # `cargo metadata` lists optional dependencies nothing turns on; `cargo tree` does not.
    tree = ["cargo", "tree", "--locked", "-p", "neuedit", "-e", "normal", "--prefix", "none", "-f", "{p}"]
    listed = [subprocess.run([*tree, *options], cwd=ROOT, check=True, capture_output=True, text=True).stdout
              for options in ([], ["--no-default-features"])]
    fine &= check("official GPUI does not use it", NAME in listed[0] and NAME not in listed[1])
    fine &= check("its license is kept", (VENDORED / "LICENSE").is_file())

    home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    archive = next(home.glob(f"registry/cache/*/{NAME}-{VERSION}.crate"), None)
    if archive is None:
        print("skip the published crate is not in Cargo's cache: `cargo fetch` in a project that uses it")
        sys.exit(not fine)
    data = archive.read_bytes()
    if not check("the published crate has its checksum", hashlib.sha256(data).hexdigest() == CHECKSUM):
        sys.exit(1)  # Not what we started from: do not unpack it.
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
