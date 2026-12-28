#!/bin/bash
# Neu Edit を Homebrew で配れるかを、この Mac の中だけで確かめる。
#
#     tools/try-homebrew.sh            試験をする
#     tools/try-homebrew.sh restore    途中で止まったとき、始める前の状態へ戻す
#
# 公開の場所には何も送らない。tap はこの Mac の中だけに作り、最後に消す。
# 今の Neu Edit は控えを取り、最後に戻す。~/.local/bin/neuedit と設定には触らない。
# macOS の bash 3.2 で動くように書いてある。
set -u
export HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_INSTALL_CLEANUP=1 HOMEBREW_NO_ANALYTICS=1 HOMEBREW_NO_ENV_HINTS=1
app="/Applications/Neu Edit.app"
tap=trippy3/tap
work=$HOME/neuedit-homebrew-try
result=$work/result.txt
log=$work/log.txt

die() { printf '%s\n' "$@" >&2; exit 1; }
note() { printf '%s\n' "$1" | sed "s|$HOME|~|g" | tee -a "$result"; }
ok() { note "○ $1"; }
bad() { note "× $1"; }
same() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1（$2 / 期待は $3）"; fi; }
ask() { local a; printf '\n>>> %s\n    済んだら Enter: ' "$1"; read -r a < /dev/tty; }
yes_no() { local a; printf '\n>>> %s [y/n]: ' "$1"; read -r a < /dev/tty; if [ "$a" = y ]; then ok "$2"; else bad "$2"; fi; }
run() { echo "\$ $*" >> "$log"; "$@" >> "$log" 2>&1; }
of_app() { /usr/bin/defaults read "$app/Contents/Info" CFBundleShortVersionString 2> /dev/null || echo なし; }
of_brew() { brew list --cask --versions neuedit 2> /dev/null | awk '{ print $2 }'; }
link() { readlink "$(brew --prefix)/bin/neuedit" 2> /dev/null || echo なし; }
settings() { [ -d "$HOME/.config/neuedit" ] && (cd "$HOME/.config/neuedit" && find . -type f -exec shasum -a 256 {} + | sort | shasum -a 256) || echo なし; }
state() { echo "$(of_app) $(of_brew) $(link) $(/usr/bin/codesign -dvvv "$app" 2>&1 | grep '^CDHash=')"; }

restore() {
    [ -d "$work/before.app" ] || die "控えがありません: $work/before.app"
    while pgrep -x neuedit > /dev/null; do ask "Neu Edit を Cmd+Q で終了してください。"; done
    [ -z "$(of_brew)" ] || run brew uninstall --cask neuedit
    [ -z "$(of_brew)" ] || die "Homebrew から削除できませんでした。$log を見せてください。"
    if [ -e "$app" ]; then mv "$app" "$work/replaced-$(date +%H%M%S).app"; fi
    ditto "$work/before.app" "$app" || die "戻せませんでした。控えは $work/before.app にあります。"
    run brew untrust --cask "$tap/neuedit"
    run brew untap "$tap"
    note "始める前の Neu Edit $(of_app) に戻した"
}

[ "$(uname -s)" = Darwin ] || die "macOS で実行してください。"
command -v brew > /dev/null || die "Homebrew がありません。"
if [ "${1:-}" = restore ]; then restore; exit; fi

old=0.3.1 new=0.3.2
[ "$(of_app)" = $old ] || die "/Applications の Neu Edit が $old ではありません（今は $(of_app)）。" "この試験は $old から始めます。"
[ -z "$(of_brew)" ] || die "neuedit はもう Homebrew で入っています。"
brew tap | grep -qx "$tap" && die "$tap はもうあります。"
pgrep -x neuedit > /dev/null && die "Neu Edit が起動中です。保存して Cmd+Q で終了してから、もう一度実行してください。"
[ ! -e "$work" ] || die "$work があります。前の結果です。要らなければ名前を変えてから実行してください。"
mkdir -p "$work"

note "Homebrew の試験 macOS $(sw_vers -productVersion) / $(brew --version | head -1)"
for v in $old $new; do
    curl -fsSL -o "$work/$v.sums" "https://github.com/Trippy3/neuedit/releases/download/v$v/SHA256SUMS" ||
        die "$v の SHA256SUMS を取得できません。"
done
ditto "$app" "$work/before.app" || die "控えを取れませんでした。"
kept=$(settings) hand=$(readlink "$HOME/.local/bin/neuedit" 2> /dev/null || echo なし)
run brew tap-new --no-git "$tap" || die "tap を作れませんでした。$log を見せてください。"
casks=$(brew --repository "$tap")/Casks
mkdir -p "$casks"

running() { # Cask の中の判定。$(...) の中に書くと bash 3.2 が読み違える。
    sed 's/^/      /' << 'CHECK'
# Ends with 0 only if it is certain that Neu Edit is not running, wherever it was started from:
# macOS can run a downloaded app from a place of its own.
# /bin/ps is the one program that Homebrew's sandbox lets see everything; it names the
# candidates. lsof tells which program each of them is.
stop() { echo "$1" >&2; exit 1; }
all=$(/bin/ps -axww -o pid=,comm=) && case "$all" in *launchd*) ;; *) false;; esac ||
  stop "Cannot tell whether Neu Edit is running. Nothing was changed."
for pid in $(printf '%s\n' "$all" | /usr/bin/awk '{ pid = $1; sub(/^ *[0-9]+ +/, ""); n = split($0, part, "/"); if (part[n] == "neuedit") print pid }'); do
  files=$(/usr/sbin/lsof -a -p "$pid" -d txt -Fn 2>/dev/null)
  if printf '%s\n' "$files" | /usr/bin/grep -q '^n/.*/Neu Edit\.app/Contents/MacOS/neuedit$'; then
    stop "Neu Edit is running. Save your work, quit it (Command-Q), and run this again. Nothing was changed."
  elif printf '%s\n' "$files" | /usr/bin/grep -q '^n/.*/neuedit$'; then
    continue # a program of that name that is not the app, such as one just built
  elif /bin/ps -p "$pid" >/dev/null; then
    stop "Cannot tell whether Neu Edit is running (process $pid). Nothing was changed."
  fi
done
CHECK
}

cask() { # cask VERSION: the cask as it would be given out
    local sum
    sum=$(awk -v f="NeuEdit-$1-macos-arm64.dmg" '$2 == f { print $1 }' "$work/$1.sums")
    [ ${#sum} = 64 ] || die "$1 の DMG の SHA-256 が分かりません。"
    cat > "$casks/neuedit.rb" << CASK
cask "neuedit" do
  version "$1"
  sha256 "$sum"

  url "https://github.com/Trippy3/neuedit/releases/download/v#{version}/NeuEdit-#{version}-macos-arm64.dmg"
  name "Neu Edit"
  desc "Text editor for reading Markdown, HTML and code"
  homepage "https://github.com/Trippy3/neuedit"

  depends_on arch: :arm64
  depends_on macos: :sequoia

  app "Neu Edit.app"
  binary "#{appdir}/Neu Edit.app/Contents/MacOS/neuedit"

  uninstall_preflight_steps do
    run "/bin/sh", args: ["-c", <<~'SH']
CASK
    running >> "$casks/neuedit.rb"
    cat >> "$casks/neuedit.rb" << 'CASK'
    SH
  end
end
CASK
}

# stopped NAME COMMAND...: the command must end with an error and change nothing.
stopped() {
    local name=$1 before; shift; before=$(state)
    if run "$@"; then bad "$name: 止まらなかった"; else ok "$name: 止まった"; fi
    same "$name: アプリ、リンク、Homebrew の記録が元のまま" "$(state)" "$before"
    tail -25 "$log" | grep -q "Neu Edit is running" && ok "$name: 起動中と案内した" || bad "$name: 起動中と案内しなかった"
}

echo "1/6 書き方の検査"
cask $old
run brew style "$tap" && ok "brew style" || bad "brew style"
run brew trust --cask "$tap/neuedit"
run brew audit --cask "$tap/neuedit" && ok "brew audit" || bad "brew audit"
run brew untrust --cask "$tap/neuedit"

echo "2/6 DMG 版の引き継ぎ"
cask $new
run brew install --cask --adopt "$tap/neuedit" && bad "違う版の引き継ぎが断られない" || ok "違う版の引き継ぎは断られる"
same "断られた後もアプリは元のまま" "$(of_app)" $old
cask $old
run brew install --cask --adopt "$tap/neuedit" && ok "同じ版の引き継ぎ" || bad "同じ版の引き継ぎ"
if [ "$(of_brew)" != $old ]; then restore; die "引き継げなかったので、ここで終わります。$result と $log を見せてください。"; fi
same "コマンドの版" "$("$(brew --prefix)/bin/neuedit" --version 2>&1)" "neuedit $old"
note "信頼の範囲: $(brew trust 2>&1 | grep -i neuedit | tr '\n' ' ')"
note "neuedit の優先順位: $(type -a neuedit 2>&1 | tr '\n' ' ')"

echo "3/6 起動中の更新"
cask $new
printf '更新の試験\n' > "$work/unsaved.txt"
open -a "$app" "$work/unsaved.txt"
ask "開いた unsaved.txt に何か入力し、保存しないでおいてください。"
stopped "未保存の編集があるとき" brew upgrade --cask neuedit
yes_no "入力した内容は、画面にそのまま残っていますか？" "未保存の編集が残る"
ask "ファイルを保存し、ウィンドウだけを閉じてください（Cmd+Q は押さない。Dock に残った状態）。"
stopped "ウィンドウがないとき" brew upgrade --cask neuedit
stopped "起動中の削除" brew uninstall --cask neuedit
ask "Neu Edit を Cmd+Q で終了してください。"
"$(brew --prefix)/bin/neuedit" --foreground "$work/unsaved.txt" >> "$log" 2>&1 &
sleep 5
stopped "コマンドから起動したとき" brew upgrade --cask neuedit
ask "Neu Edit を Cmd+Q で終了してください。"
while pgrep -x neuedit > /dev/null; do ask "まだ動いています。Cmd+Q で終了してください。"; done

echo "4/6 終了してからの更新"
run brew upgrade --cask neuedit && ok "更新" || bad "更新"
same "アプリの版" "$(of_app)" $new
same "Homebrew の記録" "$(of_brew)" $new
open "$app"
yes_no "Neu Edit は警告なしで開きましたか？（警告が出たら n。システム設定の「このまま開く」で許可してください）" "更新後に許可が要らない（× でも想定内）"
ask "Neu Edit が開くことを確かめ、Cmd+Q で終了してください。"
same "コマンドの版" "$("$(brew --prefix)/bin/neuedit" --version 2>&1)" "neuedit $new"

echo "5/6 入れ直しと削除"
run brew reinstall --cask neuedit && ok "入れ直し" || bad "入れ直し"
run brew uninstall --cask neuedit && ok "削除" || bad "削除"
same "アプリとリンクが消えた" "$(of_app) $(link)" "なし なし"
same "設定が残る" "$(settings)" "$kept"
same "手で作ったリンクが残る" "$(readlink "$HOME/.local/bin/neuedit" 2> /dev/null || echo なし)" "$hand"

echo "6/6 短い形での導入"
run brew untrust --cask "$tap/neuedit"
run brew install "$tap/neuedit" && ok "--cask なしの導入" || bad "--cask なしの導入"
same "入った版" "$(of_app)" $new
note "信頼の範囲: $(brew trust 2>&1 | grep -i neuedit | tr '\n' ' ')"

restore
echo
echo "終わりました。次の内容を、そのまま貼って返してください。"
echo "----------"
cat "$result"
echo "----------"
echo "× があれば、記録も見せてください: $log"
