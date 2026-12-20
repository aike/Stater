# lceditor

Stater 用のライブコーディングエディタ（Tauri v2 + CodeMirror 6 + TypeScript。UI フレームワークなし）。

エディタは言語を解析しない。ブロックの範囲、ノブやメーターの位置、診断はすべてエンジンが報告し、エディタはそれを描くだけ。エンジンとは WebSocket のプロトコル lcp（[`../docs/protocol.md`](../docs/protocol.md)）でつながる。音はエンジン（別プロセス）が出し、エディタの WebView は音を出さない。

操作と画面の詳細は [`../docs/editor.md`](../docs/editor.md)、キー操作の一覧はリポジトリの [`README-ja.md`](../README-ja.md) を参照。

## 起動

リポジトリのルートで：

```sh
./run.sh [file.stater]       # macOS / Linux
run.cmd [file.stater]        # Windows（PowerShell からは .\run.ps1 も可）
```

ファイルを指定しなければ、前回最後に開いていたファイルを開く（初回や、そのファイルがなくなっていたときは新規の文書）。スクリプトは、エンジンの release ビルド、`npm install`（初回のみ）、`npm run tauri dev` を順に行う。

スクリプトを使わない場合：

```sh
cargo build --release -p stater   # リポジトリのルートで。エディタが起動するエンジン
cd editor
npm install
npm run tauri dev
```

### エンジンの起動と接続

- エディタは起動時に、エンジンを `stater --serve --exit-with-stdin` として子プロセスで起動し、`ws://127.0.0.1:7770/lcp` につなぐ。エディタを閉じるとエンジンも終わる（標準入力が閉じると終わるので、エディタが異常終了しても残らない）。
- エンジンは次の順で探す：環境変数 `LCEDITOR_ENGINE`（実行ファイルのパス）→ （リリースビルドのみ）エディタと同じフォルダの `stater` → （開発ビルドのみ）`target/release/stater`。
- 別に起動したエンジン（`stater --serve`）につなぐ場合は `LCEDITOR_ENGINE=none` にする。ポートが使用中で子プロセスが起動に失敗した場合も、そのポートで待ち受けているエンジンにつながる。
- 切れたら 0.5 → 1 → 2 → 4 秒（以後 4 秒ごと）で再接続する。エンジンが再起動していたら（`session.id` が変わったら）、自動では評価し直さない。
- 環境変数 `LCEDITOR_OPEN` にパスを入れると、前回のファイルの代わりにそれを開く（`run.sh` が使う）。

配布用のビルド（`npm run tauri build`）は、まだエンジンを同梱しない（Tauri の `externalBin` は未設定）。

## 構成

```
src/
  main.ts            起動、キー割り当て、ファイル操作、各部品の結線
  editor.ts          CodeMirror の設定（拡張の組み立て）
  engine/
    lcp-client.ts    WebSocket。要求と応答の対応付け、再接続
    lcp-engine.ts    プロトコルの本体：hello、analyze、eval、ミュート・ソロ、ノブの送信、時計、メーターの購読、通知の処理
    positions.ts     文書の版と、版の間・UTF-8 と UTF-16 の間の位置変換（protocol.md §4）
    clock.ts         ping によるエンジン時刻の推定と、今の拍の計算（§10）
  blocks.ts          ブロック（範囲・状態・「評価後に変更あり」）とガターの表示
  statebar.ts        ヘッダ：再生用のブロック（ステート）の一覧、遷移の予約、位置、トラック（M / S とレベルメーター）
  widgets/           ノブ（knob.ts）、ステップのボタン（beat.ts）、本文中のメーター（meter.ts）、再生位置（playhead.ts）
  lang/stater.ts     Stater の構文ハイライト（StreamLanguage。字句の色付けだけ）
  commandline.ts     1 行実行フィールド（command/exec）
  menu.ts / file.ts  メニューとファイルダイアログ
  autosave.ts        自動保存と復元
  perform.ts         文字の大きさ、フルスクリーン、演奏モード
src-tauri/src/
  engine.rs          エンジンの子プロセスの起動と終了
  lib.rs             ファイルの読み書き、自動保存、前回のファイルの記録
test/                単体テスト（*.test.ts）と、エンジンとの結合テスト（lcp-ui.html ほか）
```

## テスト

```sh
node --test test/*.test.ts     # 単体テスト（Node 22.18 以上。TypeScript をそのまま実行する）
npx tsc --noEmit               # 型チェック
```

エンジンと実際につなぐ結合テスト（ヘッドレス Chrome。音は出さない）の手順は `test/lcp-ui.html` の先頭にある。

## ほかの言語に流用する場合

エディタの大部分は lcp だけに依存し、言語を知らない。ほかの言語のエンジンでも、lcp を話せばそのまま使える。ただし次の点に注意する。

### エンジン側で実装するもの

- 最低限：`hello`、`doc/analyze`、`eval` と `eval/applied`、`transport/hush`、`transport/panic`（protocol.md §1）。ほかの機能は `capabilities` で知らせ、false の機能はエディタが使わない。
- **位置**：`positionEncoding` は `utf-8` か `utf-16`。返す位置は、**受け取った版のテキスト**での位置にし、`docVersion` を付ける。エディタは版が分からない位置を捨てる。
- **`Origin` の許可**：エディタの WebView の Origin を受け付ける必要がある。macOS と Linux は `tauri://localhost`、Windows は `http://tauri.localhost`、開発中（`tauri dev`）は `http://localhost:1420`。
- **終了**：エディタは子プロセスの標準入力をパイプにして起動する。標準入力が閉じたら終わるようにしておくと、エディタが落ちてもエンジンが残らない。
- **接続は 1 つ**を前提にしている（Stater は新しい接続が来たら古い接続を閉じる）。

### エディタが前提にしていること

プロトコルでは任意の項目でも、エディタの表示がそれに頼っているものがある。

| 表示 | 必要なもの |
|---|---|
| ヘッダのブロック一覧 | `kind: "player"` で `mixer` でないトップレベルのブロック。`⌘1`〜`⌘9` と ⌘+クリックは `capabilities.play`（`block/play`） |
| ヘッダのトラック | 再生中（`live`）の player の子ブロック（`parent`）と、トップレベルの `mixer: true` のブロック。レベルメーターは、ブロックと同じ ID の `level` メーター |
| 拍の点・再生位置・遷移までの残り | `transport` の `state`。**`state` がないと停止中として扱う**ので、時計が動かない。小節の表示には `bar`・`loopBars`・`barStartBeat`、ステップの再生位置には `steps` も要る |
| ミュートとソロ（`⌘M` / `⌘⇧M`） | カーソルのある子ブロック、またはトップレベルの `mixer: true` のブロックが対象。`capabilities.mute` |
| メーターの購読 | `capabilities.meters` に `"level"` がないと、何も購読しない |
| 本文中のメーター | `placement: "replace"` で、`kind` が `level`・`scope`・`spectrum`・`keys` のものだけ描く（`eol` と `value` は未対応） |
| ノブ | `kind` は `knob` と `beat` だけ描き分ける（ほかはノブとして描く）。`curve` は `lin` と `exp`。`precision` がなければ 3 桁 |
| 診断 | 版を付ける。`diagnostics/runtime` を送る場合も、各診断に `docVersion` が要る（ないと捨てる） |
| ログ | `level` が `error` と `warning` は赤、ほかは通常の表示。`print` の `range` による行末の表示は未対応 |

評価は、カーソル・選択範囲・行の評価に `target.range`、全体の評価に `target.all` を使う（`target.blocks` は使わない）。`quantize` と `atomic` は送らないので、エンジンの既定が使われる。protocol.md §12 の機能（ハイライト、補完など）は未実装。

### エディタ側で書き換える Stater 固有の箇所

| 場所 | 内容 |
|---|---|
| `src/lang/stater.ts`、`src/editor.ts` | 構文ハイライト。言語に合わせて作り直し、`editor.ts` の `stater()` を差し替える |
| `src/main.ts` | 新規の文書の内容（`DEFAULT_DOC`）、接続先（`ENGINE_URL`） |
| `src/file.ts` | ファイルダイアログの拡張子（`.stater`）と、既定のファイル名 |
| `src-tauri/src/engine.rs` | エンジンの実行ファイル名（`stater`）、起動引数（`--serve --exit-with-stdin`）、探す場所 |
| `index.html` | ライブコマンド欄の例（`fadeto(...)` など）と、ステータスバーのキーの説明 |
| `src/statebar.ts` ほか | 一部の表示文字列が Stater の用語を使う（`loop_count`、「switch to this state」、ミュートのエラー文の「lane」、メーターの説明の `meter.<kind>` など）。ヘッダの見出しは `capabilities.blockLabels` で変えられる |
| `src-tauri/tauri.conf.json` | アプリ名と識別子（`Live Coding Editor`、`com.lceditor.app`）。実行ファイル名は Cargo のパッケージ名（`lceditor`） |

### キー割り当て

キーは CodeMirror の `Mod`（macOS は `⌘`、ほかは `Ctrl`）で書いている。自前のキーは CodeMirror の標準のキーより優先するので、Windows と Linux で標準のキーとぶつからないか確かめる（例：フルスクリーンは macOS で `⌃⌘F`、ほかは `Ctrl+F` が検索とぶつかるので `F11`）。
