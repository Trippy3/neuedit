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

# Compared before it is opened: macOS does not forget an app that runs.
if pgrep -x neuedit-dev > /dev/null; then
    echo "Neu Edit Dev が動いています。Cmd+Q で終了してください。終わるまで待ちます。"
    while pgrep -x neuedit-dev > /dev/null; do sleep 1; done
fi
export NE_TRY_OFFERED=1
NE_TRY_BUILD=1 tools/try-macos.sh
wrong=""
python3 -I tools/default_apps.py "target/app/Neu Edit Dev.app" || wrong=" 上の FAIL の行を見てください。"
tools/try-macos.sh "$files/photo.jpg" "$files/moving.gif" "$files/chart.svg" "$files/pictures.md"

cat << END

自動の確認:${wrong:- OK}（画像などの候補に加わり、既定のアプリが変わらないこと）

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
