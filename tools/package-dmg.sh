#!/bin/bash
# Make the disk image that people install Neu Edit from, on a Mac with Apple silicon, in
# target/dmg. Beside it go the sources its licenses ask to offer, and SHA256SUMS:
#
#     tools/package-dmg.sh
#
# In it is `Neu Edit.app`, signed ad hoc, beside a link to Applications. Only macOS's own
# tools are used. Finder lays out the window, so this needs a session with a desktop, and
# leave to control Finder. Written for the bash 3.2 of macOS.
set -euo pipefail
cd "$(dirname "$0")/.."
[ "$(uname -s) $(uname -m)" = "Darwin arm64" ] || { echo "needs a Mac with Apple silicon" >&2; exit 1; }
out=target/dmg
volume="Neu Edit"
[ ! -e "/Volumes/$volume" ] || { echo "/Volumes/$volume is in use: eject it first" >&2; exit 1; }

# The compilers write the paths of the sources into the program: without the ones of whoever
# builds it. Of several that match, the last counts.
cargo_home=${CARGO_HOME:-$HOME/.cargo}
flags= c_flags=
for map in "$HOME=/home" "$cargo_home=/cargo" "$(rustc --print sysroot)=/rust" "$PWD=/neuedit"; do
    case $map in *[[:space:]]*) echo "a path with a space: $map" >&2; exit 2 ;; esac
    flags=$flags${flags:+$'\x1f'}--remap-path-prefix=$map
    c_flags="$c_flags -ffile-prefix-map=$map"
done
CARGO_ENCODED_RUSTFLAGS=$flags CFLAGS="${CFLAGS:-}$c_flags" CXXFLAGS="${CXXFLAGS:-}$c_flags" \
    cargo build --release --locked -p neuedit
app="target/app/Neu Edit.app"
python3 -I tools/package-app.py
version=$(target/release/neuedit --version | cut -d' ' -f2)

rm -rf target/dmg
mkdir -p "$out/root/.background"
# Whatever still names a home folder stops here.
if grep -raoE '/(home|Users)/[[:alnum:]._-]+/[[:graph:]]{0,80}' "$app" > "$out/paths" ||
    grep -raoF -e "$HOME/" -e "$PWD/" "$app" >> "$out/paths"; then
    echo "the app names folders of whoever builds it:" >&2
    sort "$out/paths" | uniq -c | sort -rn | head -20 >&2
    exit 1
fi
rm "$out/paths"

ditto "$app" "$out/root/Neu Edit.app"
ln -s /Applications "$out/root/Applications"
# Both sizes in one file, for screens with either.
tiffutil -cathidpicheck packaging/macos/dmg.png "packaging/macos/dmg@2x.png" -out "$out/root/.background/dmg.tiff"

# macOS itself may look at a disk that was just made or changed, and then hdiutil is refused.
# Says why, each time.
patiently() {
    local attempt said
    for attempt in 1 2 3 4 5; do
        if said=$("$@" 2>&1); then return 0; fi
        echo "attempt $attempt of 5: $1 $2: $said" >&2
        sleep 3
    done
    return 1
}
patiently hdiutil create -ov -srcfolder "$out/root" -volname "$volume" -fs HFS+ -format UDRW "$out/draft.dmg"
trap 'hdiutil detach -quiet -force "/Volumes/$volume" 2> /dev/null || true' EXIT
patiently hdiutil attach -readwrite -noverify -noautoopen "$out/draft.dmg"
osascript <<END
tell application "Finder"
    tell disk "$volume"
        open
        tell container window
            set current view to icon view
            set toolbar visible to false
            set statusbar visible to false
            set bounds to {200, 120, 840, 548}
        end tell
        set look to icon view options of container window
        tell look
            set arrangement to not arranged
            set icon size to 128
            set text size to 13
        end tell
        -- Not in there: the file is the disk's.
        set background picture of look to file ".background:dmg.tiff"
        set position of item "Neu Edit.app" to {170, 190}
        set position of item "Applications" to {470, 190}
        update without registering applications
        delay 2
        close
    end tell
end tell
END
sync
patiently hdiutil detach "/Volumes/$volume"
trap - EXIT
dmg=NeuEdit-$version-macos-arm64.dmg
patiently hdiutil convert "$out/draft.dmg" -ov -format UDZO -imagekey zlib-level=9 -o "$out/$dmg"
python3 -I tools/licenses.py "$out/licenses" --target aarch64-apple-darwin --sources "$out/sources"
sources=NeuEdit-$version-macos-arm64-sources.tar
COPYFILE_DISABLE=1 tar -C "$out/sources" -cf "$out/$sources" .
rm -rf target/dmg/root target/dmg/draft.dmg target/dmg/sources target/dmg/licenses
(cd "$out" && shasum -a 256 "$dmg" "$sources" > SHA256SUMS)
ls -l "$out"
