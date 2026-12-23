#!/bin/bash
# Run every group of smoke.py at once, each on its own hidden display with its own window
# manager, home and message bus: about as long as the longest group, and the desktop's
# keyboard is left alone. OpenGL is used; Vulkan does not present on Xvfb.
#
#     tools/smoke-parallel.sh WORKDIR [GROUP...]
#
# Needs xvfb-run, dbus-run-session and a window manager: fluxbox, or what NE_TEST_WM says.
# The output of each group is in WORKDIR/GROUP.log.
set -u
here=$(cd "$(dirname "$0")" && pwd)
[ $# -ge 1 ] || { echo "usage: $0 WORKDIR [GROUP...]" >&2; exit 2; }
mkdir -p "$1" && work=$(cd "$1" && pwd) || exit 2
shift
if [ $# -gt 0 ]; then groups=("$@"); else mapfile -t groups < <(python3 -I "$here/smoke.py" --list); fi
wm=${NE_TEST_WM:-fluxbox}
command -v "${wm%% *}" > /dev/null || { echo "no window manager: $wm" >&2; exit 2; }

run_group() {
    local home; home=$(mktemp -d) && chmod 700 "$home" || return 1
    env -i PATH=/usr/bin:/bin HOME="$home" XDG_RUNTIME_DIR="$home" LC_ALL=C.UTF-8 \
        XDG_SESSION_TYPE=x11 GSETTINGS_BACKEND=memory VK_ICD_FILENAMES=/nonexistent \
        ${NE_BINARY:+NE_BINARY="$NE_BINARY"} WM="$wm" \
        xvfb-run -a -s '-screen 0 1920x1200x24 -nolisten tcp' dbus-run-session -- bash -c '
            $WM > /dev/null 2>&1 & wm=$!
            sleep 1
            python3 -I "$0" "$@"; code=$?
            kill $wm; exit $code' "$here/smoke.py" "$work" "$1" > "$work/$1.log" 2>&1
    local code=$?
    rm -rf "$home"
    return $code
}

declare -A jobs
for group in "${groups[@]}"; do
    run_group "$group" & jobs[$group]=$!
    sleep 0.3 # xvfb-run -a looks for a free display number: not two at the same moment
done
failed=0
for group in "${groups[@]}"; do
    wait "${jobs[$group]}"; code=$?
    grep -E '^FAIL|^Traceback|^\w*Error' "$work/$group.log"
    echo "$group: $(grep -E '^[0-9]+/[0-9]+ passed$' "$work/$group.log" || echo stopped) (exit $code)"
    [ $code -eq 0 ] || failed=1
done
exit $failed
