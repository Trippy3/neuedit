#!/bin/bash
# Install Neu Edit from a disk image, and replace the version before if there is one, on a Mac:
#
#     tools/try-dmg-update.sh DMG [OLDER_DMG]
#
# With RECORDS, a folder, it notes there after each of them which apps macOS offers for files, for
# `tools/default_apps.py compare`: 1.json, and 2.json after an update.
# Leaves the app in Applications. For Macs that are thrown away afterwards: it stops where Neu
# Edit or its settings are already. Written for the bash 3.2 of macOS.
set -euo pipefail
[ $# -ge 1 ] && [ $# -le 2 ] && [ -f "$1" ] && [ -f "${2:-$1}" ] || { echo "usage: $0 DMG [OLDER_DMG]" >&2; exit 2; }
new=$1 older=${2:-}
tools=$(cd "$(dirname "$0")" && pwd)
app="/Applications/Neu Edit.app"
settings=$HOME/.config/neuedit
if [ -e "$app" ] || [ -e "$settings" ]; then
    echo "Neu Edit is on this Mac already: $app, $settings" >&2
    exit 2
fi
work=$(mktemp -d)
at=$work/image
trap 'hdiutil detach -quiet -force "$at" 2> /dev/null || true; rm -rf "$work"' EXIT
fail() { echo "FAIL  $1" >&2; exit 1; }

put() { # DMG: into Applications, as Finder does it: what was there is gone
    local version
    hdiutil attach -quiet -readonly -nobrowse -mountpoint "$at" "$1"
    rm -rf "$app"
    ditto "$at/Neu Edit.app" "$app"
    hdiutil detach -quiet "$at"
    version=$("$app/Contents/MacOS/neuedit" --version | cut -d' ' -f2)
    [ "$(basename "$1")" = "NeuEdit-$version-macos-arm64.dmg" ] || fail "$(basename "$1") holds $version"
    codesign --verify --strict "$app"
    python3 -I "$tools/start_check.py" "$app/Contents/MacOS/neuedit"
    echo "PASS  $version is in Applications, and starts"
}
step=0
note() { # What macOS offers for files now
    step=$((step + 1))
    [ -z "${RECORDS:-}" ] || python3 -I "$tools/default_apps.py" record "$RECORDS/$step.json" "$app"
}
sums() { (cd "$settings" && find . -type f -exec shasum -a 256 {} + | sort); }

mkdir -p "$settings"
printf '# Kept by an update.\n' > "$settings/config.toml"
before=$(sums)
if [ -n "$older" ]; then put "$older"; note; fi
put "$new"
note
[ "$(sums)" = "$before" ] || { sums; fail "the settings are not what they were"; }
echo "PASS  the settings are as before${older:+, after the update}"
rm -r "$settings"
