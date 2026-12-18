# lceditor

Stater 用のライブコーディングエディタ（Tauri + CodeMirror 6）。仕様は [`../docs/editor.md`](../docs/editor.md)、エンジンとのプロトコルは [`../docs/protocol.md`](../docs/protocol.md)。

## 開発

リポジトリルートの `./run.sh [file.stater]` で、エンジンとエディタをまとめて起動できる（既定は `examples/demo.stater`）。個別に起動する場合：

```sh
cd editor
npm install
npm run tauri dev
```

現在はプロトコル未実装の暫定連携で、`⌘↵` でファイルを保存し、別のターミナルで起動した stater エンジンがホットリロードする。

```sh
cargo run --release -- path/to/file.stater   # リポジトリルートで
```

## テスト

```sh
node --test test/annotations.test.ts
```
