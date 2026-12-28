#!/bin/bash
# The IME cases on the release build: run.sh [CASE.SPEED|GROUP[.SPEED]...]; without
# arguments, the ones to run after touching vendor/gpui-fast-linux or how tabs are switched.
cd "$(dirname "$0")/../.." || exit 1
[ $# -gt 0 ] || set -- same menu fake stalled tabs held open closing
exec python3 tools/ime/session.py "$@"
