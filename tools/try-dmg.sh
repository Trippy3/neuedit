#!/bin/bash
# Look at a disk image the way someone who installs from it does, on a Mac:
#
#     tools/try-dmg.sh DMG [PICTURES]
#
# Checks what is in it and copies the app out of it, into a folder of its own and not to
# Applications. The copy is then started and used by tools/app_check.py, whose exit code
# this ends with. Written for the bash 3.2 of macOS.
set -euo pipefail
[ $# -ge 1 ] && [ -f "$1" ] || { echo "usage: $0 DMG [PICTURES]" >&2; exit 2; }
dmg=$1 pictures=${2:-}
tools=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
at=$work/image
trap 'hdiutil detach -quiet -force "$at" 2> /dev/null || true; rm -rf "$work"' EXIT

hdiutil verify -quiet "$dmg"
hdiutil attach -quiet -readonly -nobrowse -mountpoint "$at" "$dmg"
fail() { echo "FAIL  $1" >&2; exit 1; }
# Nothing else is visible, and what is hidden is only the look of the window.
[ "$(ls "$at")" = "$(printf 'Applications\nNeu Edit.app')" ] || { ls -la "$at"; fail "other files in the image"; }
[ "$(readlink "$at/Applications")" = /Applications ] || fail "the link to Applications"
[ -s "$at/.DS_Store" ] && [ -s "$at/.background/dmg.tiff" ] || fail "the look of the window"
app="$at/Neu Edit.app"
codesign --verify --strict --verbose=2 "$app"
codesign --display --verbose=2 "$app" 2>&1 | grep '^Signature=adhoc$' > /dev/null || fail "signed by someone"
[ "$(lipo -archs "$app/Contents/MacOS/neuedit")" = arm64 ] || fail "not for Apple silicon only"
[ -s "$app/Contents/Resources/LICENSES.txt" ] || fail "no licenses"
version=$("$app/Contents/MacOS/neuedit" --version | cut -d' ' -f2)
[ "$(basename "$dmg")" = "NeuEdit-$version-macos-arm64.dmg" ] || fail "named for another version than $version"
told() { plutil -extract "$1" raw "$app/Contents/Info.plist"; }
[ "$(told CFBundleIdentifier)" = io.github.Trippy3.neuedit ] || fail "a copy to try, not what people install"
[ "$(told CFBundleShortVersionString)" = "${version%%-*}" ] || fail "the version in Info.plist"
echo "      $version, build $(told CFBundleVersion), commit $(told NeuEditGitRevision)"
# Only the system's own libraries: nothing that has to be installed first.
if otool -L "$app/Contents/MacOS/neuedit" | tail -n +2 | grep -vE '^[[:space:]]+(/System/Library/|/usr/lib/)'; then
    fail "needs libraries that macOS does not have"
fi
echo "PASS  the image holds what it should"
if [ -n "$pictures" ]; then # How it looks is for someone to see.
    mkdir -p "$pictures"
    open "$at"
    sleep 4
    screencapture -x "$pictures/image.png" || echo "::warning::no picture of the image"
    osascript -e 'tell application "Finder" to close windows' || true
fi
ditto "$app" "$work/Neu Edit.app"
hdiutil detach -quiet "$at"
python3 -I "$tools/app_check.py" "$work/Neu Edit.app" ${pictures:+"$pictures"}
