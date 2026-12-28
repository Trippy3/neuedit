# 日本語入力の試験

クリック、タブの切り替え、別の `neuedit` からのファイル指定などを変換中に行い、保存されたファイルを照合する。`tools/smoke.py` は入力メソッドを使わないので、それとは別に動かす。

```bash
cargo build --release
tools/ime/run.sh                   # ふだんの一式（110 場面、10 分ほど）
tools/ime/run.sh open o-delqL.s    # グループや場面を選ぶ
tools/ime/unit.sh                  # vendor/gpui-fast-linux に加えた部品の単体試験
```

`vendor/gpui-fast-linux`、`crates/neuedit/src/input_order.rs`、タブを切り替える処理を変えたときに動かす。

## 常用の環境との分離

場面ごとに、専用の Xvfb、D-Bus、HOME、XDG の各フォルダー、`NE_INSTANCE_DIR` を作る。常用のデスクトップにキーは送らず、IBus と Mozc の設定も変えない。同時には 1 つしか動かず、負荷が 8 を超えるか空きメモリが 2 GiB を切ると待つ。

作業フォルダーは `target/ime-runs/` にでき、失敗した場面の分だけが残る（`NE_KEEP=1` で全部残る）。

## 場面

`cases.py` にある。名前の後ろは間隔で、`.s` は 130 ms（省略時）、`.m` は 40 ms、`.b` は間隔なし。

| グループ | 内容 |
|---|---|
| `same` | 1 つの文書の中 |
| `menu` | `F10` とメニュー。変換中の `F10` は入力メソッドのもので、変換していないときはメニューが開く |
| `fake` | リセットで何も確定しない、違う文字を確定する、遅れて確定する入力メソッド（`fakeim.py`） |
| `stalled` | 入力メソッドの停止と終了 |
| `tabs` | 別のタブのクリック、キーでの切り替え、タブを閉じる |
| `held` | 応答待ちのキーがあるときに、別のタブをクリックする |
| `open` | 同じ場面で、別の `neuedit` がファイルを渡してタブが切り替わる。変換中の場面も含む |
| `closing` | ウィンドウの閉じるボタン |
| `windows` | 2 つのウィンドウ（ウィンドウマネージャーが要る。`run.sh` の既定には入らない） |
| `detach` | タブを新しいウィンドウに移す（Ctrl+Shift+N）。応答待ちのキーがある場合、移している間に打つ場合（同上） |
| `gap` | 移し始めてから 0〜150 ms 後に 1 キー、移し終えてからもう 1 キー。途中の Ctrl+S で保存された内容と、閉じる要求が来た場合も。`gap.b` で動かす（同上） |
| `nofocus` | 新しいウィンドウがフォーカスを得ない、遅れて得る、別のアプリに移る場合。移している間にアプリが固まる場合と、確認画面が出る場合も。`nofocus.b` で動かす（同上） |

結果は `OK`、`OK-CARET`（文字は正しいが、カーソルがクリックした位置と違う。`.b` だけ）、`KNOWN`（`cases.KNOWN` に書いた既知の結果になった）、`NG`。既知の場面でも、違う結果、タイムアウト、異常終了、ファイルを開けなかった場合は失敗として扱う。

## 必要なもの

- `xvfb`、`dbus-run-session`、`ibus`、`ibus-mozc`、`x11-utils`、`x11-xserver-utils`、Python の `psutil`
- `windows`、`detach`、`gap`、`nofocus` には `fluxbox`。インストールしていなければ `NE_TEST_WM` に起動コマンドを書く
- fcitx5 で試すときは、`fcitx5` と `fcitx5-mozc` を展開した `usr` フォルダーを `NE_FCITX_ROOT` に書く。`fake` は IBus だけで動く

候補の文字は Mozc の辞書による（IBus 1.5.26、Mozc 2.26.4220 で確認）。辞書が違うと、`tab3` と `shifttab` の期待値が合わないことがある。
