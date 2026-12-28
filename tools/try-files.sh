#!/bin/bash
# Try on a Mac, in one go, what 0.4.0 does with pictures: opening them, those that move, SVGs,
# and being offered by Finder. What a program can tell is checked here; the rest is listed.
# Builds and opens "Neu Edit Dev" (tools/try-macos.sh). Written for the bash 3.2 of macOS.
set -eu
cd "$(dirname "$0")/.."
trial=$(pwd)/target/trial
files=$trial/files
mkdir -p "$files"
for sample in photo.jpg photo.png photo.webp moving.gif chart.svg pictures.md red.png shadow.svg embedded.svg names-other.svg; do
    [ -e "$files/$sample" ] || cp "tools/fixtures/pictures/$sample" "$files/"
done
sed "s#OTHER#$files/red.png#" tools/fixtures/pictures/names-full.svg.in > "$files/names-full.svg"
for kind in txt html json; do [ -e "$files/note.$kind" ] || echo '{}' > "$files/note.$kind"; done

# Which app opens each kind of file, and whether Neu Edit Dev is among those offered.
kinds="photo.png photo.jpg photo.webp moving.gif chart.svg pictures.md note.txt note.html note.json"
ask() { # default|offered
    for name in $kinds; do
        osascript -l JavaScript - "$1" "$files/$name" << 'END'
ObjC.import("AppKit");
function run([what, path]) {
  const files = $.NSWorkspace.sharedWorkspace, url = $.NSURL.fileURLWithPath(path);
  const name = path.split("/").pop();
  if (what === "default") {
    const app = files.URLForApplicationToOpenURL(url);
    return name + " " + (app.isNil() ? "-" : app.path.js);
  }
  const apps = files.URLsForApplicationsToOpenURL(url).js.map(app => app.path.js);
  return name + " " + (apps.some(app => app.endsWith("/Neu Edit Dev.app")) ? "yes" : "no");
}
END
    done
}

# From before the first time it was offered.
[ -s "$trial/defaults" ] || { ask default > "$trial/defaults.new" && mv "$trial/defaults.new" "$trial/defaults"; }
NE_TRY_OFFERED=1 tools/try-macos.sh "$files/photo.jpg" "$files/moving.gif" "$files/chart.svg" "$files/pictures.md"
sleep 3
ask default > "$trial/defaults.now"
ask offered > "$trial/offered"
# Every kind has to be answered for: a question that failed is no good answer.
count=$(echo $kinds | wc -w)
wrong=""
if ! diff "$trial/defaults" "$trial/defaults.now"; then wrong="${wrong} 既定のアプリが変わった。"; fi
if [ "$(grep -c " yes$" "$trial/offered")" -ne "$count" ]; then
    cat "$trial/offered"
    wrong="${wrong} 候補に出ないものがある。"
fi
if [ "$(wc -l < "$trial/defaults.now")" -ne "$count" ]; then wrong="${wrong} 既定のアプリを調べられなかった。"; fi

cat << END

自動の確認:${wrong:- OK}（既定のアプリが変わらないこと、候補に加わること）

残りは目と手で確かめてください。
 1. 写真      photo.jpg：トラックパッドのピンチか「⌘ + ホイール」で拡大し、ドラッグで動かせる
 2. 動く画像  moving.gif：動いている
 3. SVG       chart.svg：⌘E でソースを開いて文字を 1 か所直し、⌘E で戻ると絵に反映される
 4. Markdown  pictures.md：写真と SVG が表示される
 5. Finder    次のフォルダーで red.png を右クリックし、「このアプリケーションで開く」に
              Neu Edit Dev があり、選ぶと開く
              ${files}

返事の例: 自動 OK、1○ 2○ 3○ 4○ 5○
END
[ -z "$wrong" ] # Fails if something is wrong, for whoever runs this.
