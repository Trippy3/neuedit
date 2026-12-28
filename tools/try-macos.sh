#!/bin/bash
# Build Neu Edit on a Mac and open it as "Neu Edit Dev", beside a real Neu Edit:
#
#     tools/try-macos.sh [FILE...]        without FILE, samples
#
# Everything stays in `target/`. It installs nothing and changes no settings: what is missing
# is only named. Written for the bash 3.2 of macOS. With NE_TRY_OFFERED=1, Finder offers it
# for the files Neu Edit is for (tools/try-files.sh). With NE_TRY_BUILD=1, it is not opened.
set -eu
at=$(pwd)
cd "$(dirname "$0")/.."
root=$(pwd)
trial=$root/target/trial
app="$root/target/app/Neu Edit Dev.app"

missing() { printf '%s\n' "$@" >&2; exit 1; }

[ "$(uname -s)" = Darwin ] || missing "macOS で実行してください。"
[ "$(uname -m)" = arm64 ] || missing "Apple シリコンの Mac が必要です（Rosetta のターミナルでは動きません）。"
xcode-select -p > /dev/null 2>&1 ||
    missing "Command Line Tools がありません。次を実行してください。" "    xcode-select --install"
command -v cargo > /dev/null || PATH=$PATH:$HOME/.cargo/bin
command -v cargo > /dev/null ||
    missing "Rust がありません。https://rustup.rs の手順で入れてください。"
rust=$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)
export RUSTUP_AUTO_INSTALL=0 # rustup would fetch a missing Rust by itself.
if command -v rustup > /dev/null; then
    rustup toolchain list | grep -q "^$rust-" ||
        missing "Rust $rust がありません。次を実行してください。" \
            "    rustup toolchain install $rust --profile minimal -c rustfmt -c clippy"
elif [ "$(cargo --version | cut -d' ' -f2)" != "$rust" ]; then
    missing "Rust $rust が必要です（今は $(cargo --version)）。https://rustup.rs の rustup なら並べて入れられます。"
fi

# Files named, from where this was called; else samples, copied so that edits stay out of Git.
mkdir -p "$trial"
files=()
if [ $# -gt 0 ]; then
    for file in "$@"; do
        case $file in /*) ;; *) file=$at/$file ;; esac
        [ -e "$file" ] || missing "ファイルがありません: $file"
        files+=("$file")
    done
else
    for sample in tools/trial-samples/*; do
        [ -e "$trial/${sample##*/}" ] || cp "$sample" "$trial/"
        files+=("$trial/${sample##*/}")
    done
fi

commit=$(git rev-parse --short=9 HEAD)
[ -z "$(git status --porcelain --untracked-files=no)" ] || commit="$commit+"
echo "ビルドしています（コミット ${commit}）。初回は時間がかかります。"
cargo build --release --locked -p neuedit

# The same build again only gets the files, also while it runs.
offered=${NE_TRY_OFFERED:+--offered}
built="$commit $offered $(shasum -a 256 target/release/neuedit packaging/macos/* tools/package-app.py | shasum -a 256)"
if [ ! -d "$app" ] || [ "$(cat "$trial/built" 2> /dev/null)" != "$built" ]; then
    # Never ended from here: it may hold unsaved edits.
    if pgrep -x neuedit-dev > /dev/null; then
        echo "前の Neu Edit Dev が動いています。Cmd+Q で終了してください。終わるまで待ちます。"
        while pgrep -x neuedit-dev > /dev/null; do sleep 1; done
    fi
    rm -f "$trial/built"
    python3 -I tools/package-app.py --dev "$commit" $offered
    echo "$built" > "$trial/built"
fi

[ -z "${NE_TRY_BUILD:-}" ] || exit 0

log=$trial/neuedit.log
if ! pgrep -x neuedit-dev > /dev/null; then
    { echo "commit $commit"; sw_vers; } > "$log"
fi
open -a "$app" --stdout "$log" --stderr "$log" --env RUST_BACKTRACE=1 "${files[@]}"
echo "Neu Edit Dev（コミット ${commit}）で開きました。"
echo "ログ: $log"
