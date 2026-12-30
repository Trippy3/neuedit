#!/bin/bash
# Run the groups of smoke.py side by side, each on its own hidden display with its own window
# manager, home and message bus: about as long as the longest group, and the desktop's
# keyboard is left alone. OpenGL is used; Vulkan does not present on Xvfb.
#
#     tools/smoke-parallel.sh WORKDIR [GROUP...]
#
# Needs xvfb-run, dbus-run-session, python3-gi and a window manager: fluxbox, or what NE_TEST_WM says.
# The output of each group is in WORKDIR/GROUP.log.
set -u
# Each group takes about six of the file watchers (inotify instances) a user may have, often
# 128 with the desktop's own. Without one, the app cannot see changes by other programs.
AT_ONCE=8
here=$(cd "$(dirname "$0")" && pwd)
[ $# -ge 1 ] || { echo "usage: $0 WORKDIR [GROUP...]" >&2; exit 2; }
mkdir -p "$1" && work=$(cd "$1" && pwd) || exit 2
shift
if [ $# -gt 0 ]; then
    groups=("$@")
else
    # Not in a process substitution, which would hide a failure: no groups, and so no failures.
    listing=$(python3 -I "$here/smoke.py" --list) && [ -n "$listing" ] ||
        { echo "cannot list the groups of smoke.py" >&2; exit 1; }
    mapfile -t groups <<< "$listing"
fi
python3 -I "$here/built_from_here.py" "${NE_BINARY:-$here/../target/release/neuedit}" || exit 1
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
    while [ "$(jobs -rp | wc -l)" -ge $AT_ONCE ]; do sleep 0.2; done
    run_group "$group" & jobs[$group]=$!
    sleep 0.3 # xvfb-run -a looks for a free display number: not two at the same moment
done
failed=0 passed=0 checks=0
for group in "${groups[@]}"; do
    wait "${jobs[$group]}"; code=$?
    grep -E '^FAIL|^Traceback|^\w*Error' "$work/$group.log"
    result=$(grep -oE '^[0-9]+/[0-9]+ passed$' "$work/$group.log" || echo stopped)
    echo "$group: $result (exit $code)"
    # A group that stopped, or checked nothing, has failed too.
    if [[ $result =~ ^([0-9]+)/([0-9]+) ]] && [ "${BASH_REMATCH[2]}" -gt 0 ]; then
        passed=$((passed + BASH_REMATCH[1])) checks=$((checks + BASH_REMATCH[2]))
    else
        failed=1
    fi
    [ $code -eq 0 ] || failed=1
done
echo "all: $passed/$checks passed in ${#groups[@]} groups"
exit $failed
