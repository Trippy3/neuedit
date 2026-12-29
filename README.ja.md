<h1>
  <img src="docs/images/logo-readme.svg" width="228" height="68" alt="Neu Edit">
</h1>

[English](README.md)

## 読むためのエディター

AIとの協働を進める中でHTMLやMarkdownなどのレポートファイルが増える一方です。Neu Edit はそうしたファイルを簡単に開いて、内容を確認したり編集したりするために作りました。

```bash
neuedit report.html notes.md .env
```

<img src="docs/images/overview-ja.gif" width="1080" alt="エージェントが作った Markdown のレポート、HTML のグラフ、設定画面の画像、SVG の構成図を、ターミナルから Neu Edit で開いて見ていく。レポートと設定画面は 5 回、構成図だけが 3 回になっている。Ctrl+E で構成図のソースを開いて 3 を 5 に直し、もう一度 Ctrl+E を押すと、直した図が表示される。">

## 特徴

- **そのまま読める：** Markdown は表、コードの色分けとコピーボタン、Mermaid の図、手元の画像まで表示します。HTML はページ自身のスタイルとスクリプトで表示します。Python や Rust、TOML、`.env` など、コードと設定ファイルのソースにも色が付きます
- **画像も同じウィンドウで：** PNG、JPEG、WebP、GIF、SVG をタブで開いて拡大できます。SVG はソースを編集し、その場で結果を確かめられます
- **日本語を前提に作成：** 日本語の表示と入力を、IBus と fcitx5 の Mozc で試験しています
- **HTML の通信を制限：** ページの JavaScript を動かしながら、外部への通信を止めます。読み込める手元のファイルは、同じフォルダー以下にある画像やスタイルなど、表示に使う種類だけです。クリックした外部リンクは、既定のブラウザーで開きます
- **エージェントの書き換えに追従：** ファイルが変わると自動で読み直します。未保存の編集があれば残し、上書きする前に確認します

<img src="docs/images/agent-ja.gif" width="1080" alt="Claude Code の中から「!」付きのコマンドで Neu Edit を開き、数字の修正を頼む。開いたままの Neu Edit に、新しい数字が表示される。">

<img src="docs/images/markdown-ja.png" width="1080" alt="Light テーマで表示した Markdown の文書。Mermaid の図、表、コードがあり、左に同じフォルダーのファイルが並ぶ。">

<img src="docs/images/html-ja.png" width="1080" alt="Dark テーマで表示した HTML のレポート。数値と棒グラフがある。">

> **開発の初期段階です。** 1.0 までは仕様が変わることがあります。

## 対応環境

- **Linux：** X11 と、Wayland 上の XWayland で動きます。開発には Ubuntu 22.04 の GNOME を使っています
- **macOS：** Apple シリコンの Mac と、macOS 15 以降が必要です

## インストール

### Ubuntu

Ubuntu 22.04 と 24.04 の amd64 に対応しています。

#### APT で入れる

初めに一度だけ、配布元を登録します。まず、パッケージの署名を確かめる鍵を入れます。フィンガープリントが `A5BAD9F911A44D32EE5D84C693BD8E68CB17D71F` と一致したときだけ、鍵が置かれます。

```bash
key=$(mktemp) &&
  wget -nv -O "$key" https://github.com/Trippy3/neuedit/raw/main/packaging/linux/neuedit-archive-keyring.gpg &&
  [ "$(gpg --show-keys --with-colons "$key" | awk -F: '$1 == "fpr" { print $10 }')" = A5BAD9F911A44D32EE5D84C693BD8E68CB17D71F ] &&
  sudo install -m 644 "$key" /etc/apt/keyrings/neuedit-archive-keyring.gpg &&
  echo "The key is added" || echo "The key is NOT added" >&2
```

次に、配布元の場所と、そこから `neuedit` 以外を誤って取り込まないための設定を加えます。ほかの配布元と同じく、鍵の持ち主を信頼することが前提です。

```bash
sudo tee /etc/apt/sources.list.d/neuedit.sources << 'END'
Types: deb
URIs: https://github.com/Trippy3/neuedit/releases/
Suites: latest/download/
Architectures: amd64
Signed-By: /etc/apt/keyrings/neuedit-archive-keyring.gpg
END

sudo tee /etc/apt/preferences.d/neuedit << 'END'
Package: *
Pin: release o=Neu Edit
Pin-Priority: -1

Package: neuedit
Pin: release o=Neu Edit
Pin-Priority: 500
END
```

続けてインストールします。以前に `.deb` で入れた場合は、そのまま更新されます。

```bash
sudo apt update
sudo apt install neuedit
```

新しい版は、普段の `sudo apt update` と `sudo apt upgrade` で入ります。Neu Edit を削除するコマンドは次のとおりです。

```bash
sudo apt remove neuedit
```

配布元の登録も消すときは、次のコマンドを実行してください。

```bash
sudo rm /etc/apt/sources.list.d/neuedit.sources \
  /etc/apt/preferences.d/neuedit \
  /etc/apt/keyrings/neuedit-archive-keyring.gpg
```

#### ファイルから入れる

各[リリース](https://github.com/Trippy3/neuedit/releases)に `.deb` と、それを確かめて入れるコマンドがあります。更新するときも、新しい `.deb` を同じ手順で入れてください。

#### 自分でビルドしたことがある場合

`~/.cargo/bin/neuedit` が先に見つかり、そちらが起動することがあります。不要なら `cargo uninstall neuedit` で削除してください。

### macOS

#### Homebrew から入れる

```bash
brew install trippy3/tap/neuedit
```

[Homebrew](https://brew.sh/ja) で、アプリと `neuedit` コマンドが入ります。

| 操作 | コマンド |
|---|---|
| 更新 | `brew upgrade --cask neuedit` |
| 削除 | `brew uninstall --cask neuedit` |

どちらも Neu Edit を終了してから実行してください。起動中は途中で止まり、アプリは元のまま残ります。その後に「信頼されていない」と断られたら、`brew trust --cask trippy3/tap/neuedit` を実行してください。

最初に開くときは、[起動の許可](#起動の許可)が必要です。更新後にも、もう一度求められることがあります。

DMG で入れた Neu Edit は、Homebrew が提供している版と同じバージョンなら、そのまま引き継げます。新しい版が出た直後は、Homebrew の版がまだ古いことがあります。Neu Edit を終了してから、次のコマンドを実行してください。

```bash
brew install --cask --adopt trippy3/tap/neuedit
```

以前に自分で `neuedit` へのリンクを作った場合は、そちらが先に見つかることがあります。`which -a neuedit` で確かめ、不要なら消してください。

#### DMG から入れる

[Releases](https://github.com/Trippy3/neuedit/releases) から `NeuEdit-<バージョン>-macos-arm64.dmg` をダウンロードして開き、Neu Edit を Applications へドラッグしてください。

#### 起動の許可

Neu Edit は Apple の公証を受けていないため、最初に開くときに警告が出ます。次の手順で許可してください。

1. Applications の Neu Edit を開きます。警告が出たら「完了」を押します。「ゴミ箱に入れる」は押さないでください
2. システム設定の「プライバシーとセキュリティ」を開き、下のほうにある「このまま開く」を押します
3. もう一度警告が出るので、「このまま開く」か「開く」を押します

DMG を開く前に、GitHub Actions で作られたファイルかどうかを [GitHub CLI](https://cli.github.com) で確かめられます。

```bash
gh attestation verify NeuEdit-<バージョン>-macos-arm64.dmg --repo Trippy3/neuedit
```

#### DMG で入れた場合の設定、更新、削除

ターミナルでも `neuedit` を使うときは、リンクを作ってください。Finder や Dock から開くだけなら不要です。

```bash
sudo mkdir -p /usr/local/bin
sudo ln -s "/Applications/Neu Edit.app/Contents/MacOS/neuedit" /usr/local/bin/neuedit
```

更新するときは、Neu Edit を終了してから、新しい DMG のものを同じようにドラッグして置き換えます。リンクと設定はそのまま使えます。更新後、macOS からもう一度起動の許可を求められることがあります。その場合は、初回と同じ手順で許可してください。

削除するときは、Applications の Neu Edit をゴミ箱に入れます。リンクを作った場合は `/usr/local/bin/neuedit` も消してください。設定は `~/.config/neuedit` にあります。

#### Finder から開くとき

macOS のバージョンや、ほかに入っているアプリによっては、Markdown や一部の設定ファイルで、Finder の「このアプリケーションで開く」に Neu Edit が出ないことがあります。その場合は、Neu Edit の「開く…」（`⌘O`）かターミナルから開いてください。

## ビルド

[Rust](https://rustup.rs) が必要です（合った版は自動で入ります）。macOS では、ほかに Command Line Tools（`xcode-select --install`）だけが要ります。Ubuntu 22.04 と 24.04 では、次のライブラリも入れてください。

```bash
sudo apt install build-essential pkg-config \
  libfontconfig-dev libwebkit2gtk-4.1-dev \
  libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev
```

続けてビルドします。

```bash
git clone https://github.com/Trippy3/neuedit
cd neuedit
cargo install --path crates/neuedit --locked
```

コマンド名は `neuedit` です。短くしたいときは、シェルに別名を設定してください。

```bash
alias ne=neuedit
```

## 使い方

```text
neuedit [--light | --dark] [--foreground] [--] [FILE...]
```

ファイルは 1 つのウィンドウのタブとして開きます。もう一度 `neuedit` を実行すると、開いているウィンドウにタブが増えます。ファイルを指定しなければ空のウィンドウが開き、そこからファイルを選べます。同じフォルダーにあるファイルを、文書の左に並べて表示することもできます。グレーのファイルは、Neu Edit では開けないものです。

`neuedit` はファイルを開くとすぐに終わるので、ターミナルや、そこで動いているエージェントの作業を続けられます。ターミナルを閉じても、Neu Edit と未保存の編集は残ります。

終了コードは、すべて開けたら 0、起動できないか読めないファイルがあれば 1、引数の誤りは 2 です。不具合を調べるときは、ほかの Neu Edit を閉じてから `--foreground` を付けてください。ターミナルに残って動き、メッセージを表示します。この場合の終了コードは、ウィンドウを閉じたときに返ります。

コマンドの終了時に、そこから起動したものをすべて終わらせるサンドボックスでエージェントを動かしている場合は、Neu Edit も一緒に終わります。

### 閲覧と編集

気になるところで `Ctrl+E` を押すと、読んでいた箇所の近くにソースが開きます。書き直したら、同じキーで元の表示に戻れます。

Markdown と SVG の閲覧には、編集中の内容がそのまま出ます。HTML の閲覧に出るのは、最後に読み込んだか保存した内容です。編集を反映するには、`Ctrl+S` で保存してください。

### 画像

画像はウィンドウに合わせて開きます。縦に長い画像は、幅に合わせて上端から表示します。画像の上でマウスを動かすと、拡大や縮小のボタンが出ます。`Ctrl` を押しながらホイールを回しても拡大、縮小でき、はみ出した部分はドラッグやホイールで動かせます。

画像のファイルが変わると、Markdown の中の画像も含めて表示を更新します。PNG、JPEG、WebP、GIF は、64 MiB 以下で、かつ 6,400 万画素以下のものを開けます。Neu Edit がこれらの画像を書き換えることはありません。GIF などの動く画像は再生しますが、大きすぎるものは先頭のフレームだけを表示します。

SVG も画像として開き、`Ctrl+E` でソースを直せます。大きさは、ほかの文書と同じく 10 MiB までです。倍率と位置は、閲覧に戻ってもそのままです。書き間違いがあるときは前の絵を残し、ステータス行に行番号を出します。SVG の中のスクリプトは動かず、SVG が指定するほかのファイルや Web 上のデータも読み込みません。

### シンタックスハイライト

ファイル名や拡張子から形式を判定し、ソースを色分けして表示します。`.conf` など、表にない形式には色が付きません。

| 種類 | 対応形式 |
|---|---|
| プログラム | Rust、Python、JavaScript、TypeScript、JSX、TSX、Go、C、シェル |
| 設定とデータ | JSON、JSONC、TOML、YAML、INI、`.env` |
| その他 | Markdown、HTML、SVG、CSS、Dockerfile、Makefile、diff と patch |

2 MiB（`.env`、INI、Dockerfile は 256 KiB）を超えるファイルでは、色分けを省きます。編集と保存は通常どおりできます。Markdown、HTML、SVG に、この制限はありません。

### キーボードショートカット

macOS では `Ctrl` の代わりに `⌘` を使います。`Ctrl+Tab` は macOS でも同じです。

| キー | 動作 |
|---|---|
| `Ctrl+O` | ファイルを選んで開く |
| `Ctrl+B` | サイドバーを表示する、隠す（文書と同じフォルダーのファイル） |
| `Ctrl+E` | 閲覧とソースを切り替える |
| `Ctrl+S` | 保存する |
| `Ctrl+W` | タブを閉じる |
| `Ctrl+Tab`、`Ctrl+Shift+Tab` | 次のタブ、前のタブ（`Ctrl+PageDown`、`Ctrl+PageUp` でも可） |
| `Ctrl+Shift+N` | タブを新しいウィンドウに移す（ドラッグでも可） |
| `Ctrl+Shift+T` | Solarized の Light と Dark を切り替える |
| `Ctrl++`、`Ctrl+-` | 画像を拡大する、縮小する |
| `Ctrl+0`、`Ctrl+1` | 画像をウィンドウに合わせる、実際のサイズにする |
| `Ctrl+Q` | すべてのウィンドウを閉じて終了する（未保存の編集は先に確認します） |
| `F10` | メニューを開く（Linux のみ） |

macOS では、最後のウィンドウを閉じてもアプリは終わりません。終了するには `⌘Q` を押します。

設定は `~/.config/neuedit/config.toml` に書きます。

```toml
theme = "dark"       # "light"（既定）か "dark"
window = "windows"   # "tabs"（既定）か "windows"（1 ファイル 1 ウィンドウ）
```

## できないこと

- 文字コードは UTF-8 だけです。ほかの文字コードのファイルは、壊さないように開きません。BOM と改行コードは元のまま保ちます
- 10 MiB を超えるファイルは、まだ開けません（PNG、JPEG、WebP、GIF は 64 MiB まで）
- 暗い配色に対応した SVG も、明るい配色で表示します
- Markdown の中の、Web 上の画像は読み込みません
- fcitx5 では、新しいウィンドウに移したタブの日本語入力がオフで始まります
- 入力メソッドの応答が著しく遅れた場合、変換中にクリックすると文字が二重に入力されることがあります

今後は、あいまい検索でのファイル選択、目次、本文の検索を加える予定です。

## 開発に参加する

[CONTRIBUTING.md](CONTRIBUTING.md) を見てください。日本語の Issue と Pull Request も歓迎します。脆弱性の報告方法は [SECURITY.md](SECURITY.md) にあります。

## ライセンス

[Apache-2.0](LICENSE) です。[GPUI](https://github.com/zed-industries/gpui)、[GPUI Fast](https://github.com/longbridge/gpui-fast)、[GPUI Kit](https://github.com/longbridge/gpui-kit) を土台にしています。リポジトリに含まれるほかのプロジェクトの成果物は [THIRD_PARTY.md](THIRD_PARTY.md) にまとめました。
