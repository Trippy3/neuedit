# macOS 版の開発と試用

macOS 版は 0.3.0 に向けて `feat/macos` で開発している。`main` にはまとまってから入れるので、Linux 版の修正とリリースは影響を受けない。

## Mac で試す

必要なのは、Apple シリコンの Mac、Command Line Tools、`rust-toolchain.toml` にある版の Rust。足りないものがあれば、スクリプトが入れ方を示して止まる。

```sh
git clone -b feat/macos https://github.com/Trippy3/neuedit.git
cd neuedit
./tools/try-macos.sh
```

2 回目からは次のとおり。

```sh
git pull --ff-only
./tools/try-macos.sh
```

ファイルを渡すと、見本の代わりにそれを開く。前の試用版が動いていれば、終了されるまで待つ。スクリプトから終わらせることはない。

ビルドせずに試すには、GitHub Actions の実行結果からダウンロードする。GitHub へのログインが要る。

- **配布と同じもの：** Release ワークフローの `NeuEdit-*-macos-arm64.dmg`。リリースのときと同じ手順で作った Neu Edit で、macOS 15 と 26 での試験に通ったものだけが残る（14 日間）。名前も設定も正式版と同じなので、入れると正式版と置き換わる
- **正式版と並べて使うもの：** macOS ワークフローの `NeuEdit-Dev-*.zip`（7 日間）

どちらも公証を受けていないので、最初に開くときはシステム設定の「プライバシーとセキュリティ」での許可が要る。

## 試用版と正式版の違い

| | 正式版 | 試用版 |
|---|---|---|
| 名前 | Neu Edit | Neu Edit Dev |
| Bundle Identifier | `io.github.Trippy3.neuedit` | `io.github.Trippy3.neuedit.dev` |
| 実行ファイル | `neuedit` | `neuedit-dev` |
| 設定 | `~/.config/neuedit/config.toml` | `~/.config/neuedit-dev/config.toml` |
| 開けるファイルとしての登録 | テキストなど。既定のアプリにはならない | しない |

起動中のアプリとのやり取りも別なので、両方を同時に使える。コミット番号は、メニューの「Neu Editについて」とスクリプトの出力で分かる。

## Linux と違うところ

最後のウィンドウを閉じても、アプリは終わらない。Dock のアイコンで空のウィンドウが開き、`Cmd+O`、Finder、`neuedit` からのファイルは新しいウィンドウで開く。終了は `Cmd+Q`、メニュー、Dock のどれでもよく、すべてのウィンドウの未保存を先に尋ねる。`neuedit --foreground` は、呼び出し元が待っているので、最後のウィンドウを閉じると終わる。

## 見つけたことを伝える

コミット番号、macOS のバージョン、使った日本語入力、操作の順番、期待した動作と実際の動作を書く。スクリプトから起動したときのログは `target/trial/neuedit.log` に残る。開いたファイルのパスが入ることがあるので、公開する前に確かめる。

## まだできていないこと

- HTML の明暗は macOS の設定に従い、Neu Edit のテーマには合わせない。
- 日本語入力の変換中は、`Cmd+Q` や `Cmd+S` などのキーを入力メソッドが受け取るので、確定するまで働かない。文字は失われない。
