#!/bin/bash
# Open the pictures of tools/fixtures/pictures in a trial build on a Mac (tools/try-macos.sh).
# One of them names another file by its full path, which is only known here.
set -eu
cd "$(dirname "$0")/.."
to=$(pwd)/target/trial/pictures
mkdir -p "$to"
cp tools/fixtures/pictures/* "$to/"
sed "s#OTHER#$to/red.png#" "$to/names-full.svg.in" > "$to/names-full.svg"
exec tools/try-macos.sh "$to/pictures.md"
