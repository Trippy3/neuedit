#!/bin/bash
# The unit tests of the modules added to vendor/gpui-fast-linux. The published crate's own
# tests need development dependencies that are not published, so the tests run in a copy of
# the workspace (target/ime-unit) where only these modules keep theirs.
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$PWD copy=$PWD/target/ime-unit
modules='fast/\(xim\|xim_order\|left_composition\|input_order\)\.rs$'
rm -rf "$copy"
mkdir -p "$copy/vendor"
cp Cargo.toml Cargo.lock rust-toolchain.toml "$copy"
cp -r crates "$copy"
cp -r vendor/gpui-fast-linux "$copy/vendor"
grep -rlE 'cfg\((test|all\(test)' "$copy/vendor/gpui-fast-linux/src" | grep -v "$modules" |
    xargs sed -i -E 's/#\[cfg\(test\)\]/#[cfg(any())]/; s/#\[cfg\(all\(test/#[cfg(all(any()/'
cd "$copy"
CARGO_TARGET_DIR=$root/target nice -n 10 cargo test --locked --release -j "${JOBS:-6}" \
    -p gpui-fast-linux --lib -- fast::xim fast::left_composition
