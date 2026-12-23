#!/bin/bash
# The prompts over a page, drawn with OpenGL, in a private Xvfb, D-Bus, HOME and GNOME Shell (GPUI
# Fast draws them in a window above the WebView only under a compositor):
#     tools/prompts/run.sh [CASE...]      NE_BINARY=... for another build
# Screenshots and the app's errors are left in target/prompts/. Vulkan cannot be checked here:
# what a software Vulkan driver draws does not show in Xvfb.
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd)
bin=$(realpath "${NE_BINARY:-$root/target/release/neuedit}") || exit 1
[ $# -gt 0 ] || set -- source-0-save source-1-save source-1-discard source-1-cancel view-1-save view-1-discard view-1-cancel source-4-save
out=$root/target/prompts; rm -rf "$out"; mkdir -p "$out"
H=$(mktemp -d); chmod 700 "$H"; trap 'rm -rf "$H"' EXIT
env -i PATH=/usr/bin:/bin HOME="$H" XDG_RUNTIME_DIR="$H" LC_ALL=C.UTF-8 XDG_SESSION_TYPE=x11 GSETTINGS_BACKEND=memory \
  GNOME_SHELL_SESSION_MODE=ubuntu XDG_CURRENT_DESKTOP=ubuntu:GNOME VK_ICD_FILENAMES=/nonexistent NE_BINARY="$bin" \
  xvfb-run -a -s '-screen 0 1920x1080x24 -nolisten tcp' dbus-run-session -- bash -c '
gnome-shell --x11 --sm-disable >"$1/wm.log" 2>&1 & wm=$!
for i in $(seq 60); do xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null | grep -q window && break; sleep .1; done; sleep 2
python3 -I -u "$2/cases.py" "$1" "${@:3}"; kill $wm; wait $wm 2>/dev/null' _ "$out" "$here" "$@" >"$out/all.log" 2>&1
grep -E '^RESULT|^Traceback' "$out/all.log"
[ "$(grep -c '^RESULT .* OK ' "$out/all.log")" = $# ]
