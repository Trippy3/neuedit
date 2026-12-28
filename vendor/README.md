# vendor

配布版のままでは使えない依存だけを置く。`Cargo.toml` の `[patch.crates-io]` で差し替える。

## gpui-fast-linux

- **元の版:** crates.io の `gpui-fast-linux 0.1.24`（<https://github.com/longbridge/gpui-fast>、Longbridge による GPUI のフォーク）。配布ファイルの SHA-256 は `6cc51a31e5e6ced7a24010af692016d99c3748c5aaa00873e6f9179dd94e24ec`
- **ライセンス:** Apache-2.0。`gpui-fast-linux/LICENSE` の著作権表示（Zed Industries, Inc. と Longbridge）を残し、変更したファイルの先頭にその旨を書いている
- **範囲:** Linux の X11 だけ。公式 GPUI でのビルド（`--no-default-features`）では使わない

### 変更した理由

IBus、fcitx5 と Mozc で、日本語入力の途中にクリックやタブの切り替えをすると、次のことが起きた。

- 変換中の文字がクリックした位置に重ねて入る。別のタブやウィンドウに入る。または消える
- 入力メソッドの応答を待っているキー（Delete など）が、後から選んだタブの本文を変える
- 打った直後に別のウィンドウへ移ると、入力メソッドが処理中のキーが失われる

設計は [docs/ime.md](../docs/ime.md) にまとめた。

また、コピーした文章をブラウザーなどに貼れなかった。`text/plain;charset=utf-8` で渡せると知らせながら、その名前で求められると断っていたため（[公式の GPUI への報告](https://github.com/zed-industries/gpui/issues/1061)）。

### 変更したところ

| ファイル（`src/`） | 内容 |
|---|---|
| `fast/xim.rs` | 入力コンテキストとウィンドウの対応、変換中に離れたときの処理 |
| `fast/xim_order.rs`（追加） | キー、クリック、フォーカスの移動、閉じる要求、アプリの処理を、入力した順に進める |
| `fast/left_composition.rs`（追加） | 離れた後に届く確定を、元の文書に残した文字と照合する |
| `fast/input_order.rs`（追加） | アプリ向けの関数 `after_input` と `leave_composition` |
| `linux/x11/{client,window,xim_handler}.rs`、`fast/mod.rs`、`gpui_platform_linux.rs` | 上の処理を呼び出す行 |
| `linux/x11/clipboard.rs` | 知らせた名前のどれで求められても、コピーした文章を渡す |

配布版との差分は `python3 tools/check_vendor.py --diff` で表示できる。

### 確かめ方

- **差し替えが効いているか:** `python3 tools/check_vendor.py`。外れたときは `crates/neuedit/src/input_order.rs` もコンパイルできなくなる
- **単体試験:** `tools/ime/unit.sh`
- **日本語入力の動作:** `tools/ime/run.sh`（`tools/ime/README.md`）
- **コピーした文章を渡せるか:** `tools/smoke-parallel.sh` の `copying_for_others`

### 外す条件

次のすべてを満たす GPUI Fast の版に上げるときに外す。

1. `tools/ime/run.sh` の場面が、その版で通る
2. `after_input` と `leave_composition` に当たる機能がある。なければ、その部分の差分だけを残すか、`input_order.rs` を書き直す
3. `copying_for_others` が、その版で通る

GPUI Fast の版だけを上げると、Cargo は使われない差し替えを警告するだけなので、必ず `check_vendor.py` を動かす。
