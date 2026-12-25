#!/bin/bash
# Install a package on a clean Ubuntu, start it, install it again, remove it:
#
#     docker run --rm -v DEBS:/debs:ro -v "$PWD/tools:/tools:ro" ubuntu:24.04 /tools/try-deb.sh DEB [OLDER_DEB]
#
# With the package of an older version, that one is installed first and updated.
# Changes the system: only in a container, as root. Needs nothing installed.
set -euo pipefail
[ -e /.dockerenv ] || [ -n "${NE_CONTAINER:-}" ] || { echo "only in a container" >&2; exit 2; }
deb=$1 older=${2:-}
export DEBIAN_FRONTEND=noninteractive LC_ALL=C.UTF-8
# The container images drop most of /usr/share/doc; an ordinary Ubuntu does not.
rm -f /etc/dpkg/dpkg.cfg.d/excludes
apt-get update -qq
installed() { dpkg-query -W -f '${Version}' neuedit; }
install() { # DEB: as a user would. An older version than the one there is refused.
    apt-get install -y -qq "$1" > /tmp/install.log 2>&1 || { tail -30 /tmp/install.log; exit 1; }
}
if [ -n "$older" ]; then
    install "$older"
    before=$(installed)
    [ "$before" = "$(dpkg-deb -f "$older" Version)" ] || { echo "the older version is not installed" >&2; exit 1; }
fi
install "$deb"
version=$(dpkg-deb -f "$deb" Version)
# Only to try it: a display, and no part of Neu Edit's own needs.
apt-get install -y -qq --no-install-recommends xvfb xauth dbus-daemon desktop-file-utils x11-utils > /tmp/tools.log 2>&1 ||
    { tail -30 /tmp/tools.log; exit 1; }

check() { if "${@:2}"; then echo "PASS  $1"; else echo "FAIL  $1"; failed=1; fi; }
failed=0
starts() { # MARK FILE: whether Neu Edit gets as far as MARK with FILE, and runs until told to end
    local home; home=$(mktemp -d)
    HOME=$home XDG_RUNTIME_DIR=$home NE_TIMING=1 timeout 40 \
        xvfb-run -a -s '-screen 0 1280x900x24 -nolisten tcp' dbus-run-session -- \
        bash -c 'neuedit --foreground "$1" & ne=$!; sleep 8; xwininfo -root -tree; kill $ne; wait $ne; echo "ended: $?"' _ "$2" \
        > /tmp/start.log 2>&1 || true
    # 143: by the signal sent here, not by one of its own before.
    grep -q "NE_MARK $1 " /tmp/start.log && grep -qx "ended: 143" /tmp/start.log ||
        { tail -15 /tmp/start.log; return 1; }
}
mkdir -p "/tmp/日本語 の場所"
printf '# 見出し\n\n本文\n' > "/tmp/日本語 の場所/メモ.md"
echo '<!doctype html><h1>報告</h1>' > "/tmp/日本語 の場所/報告.html"

check "the command is the package's" [ "$(command -v neuedit)" = /usr/bin/neuedit ]
check "the version installed is the package's, $version" [ "$(installed)" = "$version" ]
[ -z "$older" ] || check "it has replaced $before, an older one" dpkg --compare-versions "$before" lt "$version"
app=${version%-*}
check "the command tells the same version" [ "$(neuedit --version)" = "neuedit ${app/\~/-}" ]
check "the desktop entry is valid" desktop-file-validate /usr/share/applications/io.github.Trippy3.neuedit.desktop
icon=$(sed -n 's/^Icon=//p' /usr/share/applications/io.github.Trippy3.neuedit.desktop)
check "the entry's icon is there, drawn and in nine sizes" \
    [ "$(dpkg -L neuedit | grep -c "^/usr/share/icons/hicolor/[^/]*/apps/$icon\.\(svg\|png\)$")" = 10 ]
check "Markdown opens" starts first_frame "/tmp/日本語 の場所/メモ.md"
check "its window belongs to the desktop entry" grep -q '("io.github.Trippy3.neuedit"' /tmp/start.log
check "HTML opens" starts html_loaded "/tmp/日本語 の場所/報告.html"
returns() { # FILE: whether `neuedit FILE` ends by itself, and leaves a window
    local home; home=$(mktemp -d)
    HOME=$home XDG_RUNTIME_DIR=$home timeout 60 \
        xvfb-run -a -s '-screen 0 1280x900x24 -nolisten tcp' dbus-run-session -- \
        bash -c 'said=$(timeout 40 neuedit "$1" 2>&1); echo "ended: $? $said"; sleep 2; xwininfo -root -tree; pkill -x neuedit' _ "$1" \
        > /tmp/start.log 2>&1 || true
    grep -qx "ended: 0 " /tmp/start.log && grep -q '("io.github.Trippy3.neuedit"' /tmp/start.log ||
        { tail -15 /tmp/start.log; return 1; }
}
check "it gives the terminal back, and stays" returns "/tmp/日本語 の場所/報告.html"
check "the licenses are there" grep -q "Eclipse Public License" /usr/share/doc/neuedit/copyright
owners=$(dpkg -L neuedit | grep neuedit | xargs -d '\n' stat -c %U:%G | sort -u)
check "all of it is root's" [ "$owners" = root:root ]
check "it installs over itself" bash -c 'apt-get install -y -qq --reinstall "$0" > /tmp/again.log 2>&1' "$deb"
# It succeeds, but tells, when files are missing.
check "all its files are there and unchanged" [ -z "$(dpkg --verify neuedit 2>&1)" ]
mapfile -t files < <(dpkg -L neuedit | grep neuedit)
apt-get remove -y -qq neuedit > /tmp/remove.log 2>&1 || { tail -30 /tmp/remove.log; exit 1; }
check "it has files to remove" [ ${#files[@]} -ge 4 ]
gone() { # Whether each of `files` is; the ones left are told
    local file code=0
    for file in "${files[@]}"; do
        [ ! -e "$file" ] || { echo "left: $file"; code=1; }
    done
    return $code
}
check "removing it leaves nothing" gone
exit $failed
