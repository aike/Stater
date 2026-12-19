# lceditor

Stater 用のライブコーディングエディタ（Tauri + CodeMirror 6）。仕様は [`../docs/editor.md`](../docs/editor.md)、エンジンとのプロトコルは [`../docs/protocol.md`](../docs/protocol.md)。

## 開発

リポジトリルートの `./run.sh [file.stater]` で起動する（ファイルを指定しなければ前回最後に開いていたファイル。初回や、そのファイルがなくなっていたときは新規の文書）。エディタは起動時にエンジン（`stater --serve`）を別プロセスとして起動し、`ws://127.0.0.1:7770/lcp` でつなぐ（[`../docs/protocol.md`](../docs/protocol.md)）。エディタを閉じるとエンジンも終了する。

エンジンは次の順で探す：環境変数 `LCEDITOR_ENGINE` → エディタと同じフォルダの `stater` → （開発ビルドのみ）`target/release/stater`。別に起動したエンジンにつなぐ場合は `LCEDITOR_ENGINE=none` にする。

個別に起動する場合：

```sh
cargo build --release -p stater   # リポジトリルートで。エディタが起動するエンジン
cd editor
npm install
npm run tauri dev
```

## テスト

```sh
node --test test/annotations.test.ts test/positions.test.ts
```

エンジンと実際につなぐ結合テスト（ヘッドレス Chrome。音は出さない）の手順は `test/lcp-ui.html` の先頭にある。
