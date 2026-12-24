#!/bin/bash
# Install a package on a clean Ubuntu, start it, install it again as an update, remove it:
#
#     docker run --rm -v DEBS:/debs:ro -v "$PWD/tools:/tools:ro" ubuntu:24.04 /tools/try-deb.sh /debs/*.deb
#
# Changes the system: only in a container, as root. Needs nothing installed.
set -euo pipefail
[ -e /.dockerenv ] || [ -n "${NE_CONTAINER:-}" ] || { echo "only in a container" >&2; exit 2; }
deb=$1
export DEBIAN_FRONTEND=noninteractive LC_ALL=C.UTF-8
# The container images drop most of /usr/share/doc; an ordinary Ubuntu does not.
rm -f /etc/dpkg/dpkg.cfg.d/excludes
apt-get update -qq
apt-get install -y -qq "$deb" > /tmp/install.log 2>&1 || { tail -30 /tmp/install.log; exit 1; }
# Only to try it: a display, and no part of Neu Edit's own needs.
apt-get install -y -qq --no-install-recommends xvfb xauth dbus-daemon desktop-file-utils x11-utils > /tmp/tools.log 2>&1 ||
    { tail -30 /tmp/tools.log; exit 1; }

check() { if "${@:2}"; then echo "PASS  $1"; else echo "FAIL  $1"; failed=1; fi; }
failed=0
starts() { # MARK FILE: whether Neu Edit gets as far as MARK with FILE
    local home; home=$(mktemp -d)
    HOME=$home XDG_RUNTIME_DIR=$home NE_TIMING=1 timeout 40 \
        xvfb-run -a -s '-screen 0 1280x900x24 -nolisten tcp' dbus-run-session -- \
        bash -c 'neuedit "$1" & ne=$!; sleep 8; xwininfo -root -tree; kill $ne' _ "$2" > /tmp/start.log 2>&1 || true
    grep -q "NE_MARK $1 " /tmp/start.log || { tail -15 /tmp/start.log; return 1; }
}
mkdir -p "/tmp/日本語 の場所"
printf '# 見出し\n\n本文\n' > "/tmp/日本語 の場所/メモ.md"
echo '<!doctype html><h1>報告</h1>' > "/tmp/日本語 の場所/報告.html"

check "the command is the package's" [ "$(command -v neuedit)" = /usr/bin/neuedit ]
check "it tells its version" bash -c 'neuedit --version | grep -q "^neuedit [0-9]"'
check "the desktop entry is valid" desktop-file-validate /usr/share/applications/io.github.Trippy3.neuedit.desktop
check "Markdown opens" starts first_frame "/tmp/日本語 の場所/メモ.md"
check "its window belongs to the desktop entry" grep -q '("io.github.Trippy3.neuedit"' /tmp/start.log
check "HTML opens" starts html_loaded "/tmp/日本語 の場所/報告.html"
check "the licenses are there" grep -q "Eclipse Public License" /usr/share/doc/neuedit/copyright
owners=$(dpkg -L neuedit | grep neuedit | xargs -d '\n' stat -c %U:%G | sort -u)
check "all of it is root's" [ "$owners" = root:root ]
check "it installs over itself" bash -c 'apt-get install -y -qq --reinstall "$0" > /tmp/again.log 2>&1' "$deb"
# It succeeds, but tells, when files are missing.
check "all its files are there and unchanged" [ -z "$(dpkg --verify neuedit 2>&1)" ]
apt-get remove -y -qq neuedit > /dev/null 2>&1
check "removing it leaves nothing" bash -c '! ls -d /usr/bin/neuedit /usr/share/doc/neuedit /usr/share/applications/*neuedit* 2>/dev/null'
exit $failed
