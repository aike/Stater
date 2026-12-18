# lceditor 仕様 v1

> **2026-12-18 追記**：Stater リポジトリへの統合に伴い、Strudel は廃止した。本書の Strudel に関する記述（§0 の「エンジン」行、§3 の Strudel の制約、§4.4、§4.5 の StrudelAdapter、§5 の OSC プロトコル）は経緯として残している。§7 の実装フェーズと §8 の留意点は現状に合わせて書き直した。エンジンとの連携は [`protocol.md`](./protocol.md)（lcp）の L1 で行う（`editor/src/engine/lcp-engine.ts`）。§2 の EngineAdapter と §3 の評価キーは、プロトコルに合わせて置き換えた（§3 の表を参照）。

ライブコーディング用の単一ファイルテキストエディタ。
コードをサウンドエンジンへ送り、特殊コメントで書いた箇所にノブ／メーターを埋め込み表示する。

## 0. 決定事項

| 項目 | 決定 |
|---|---|
| エンジン | 当面 **Strudel**（使用感の確認用）。将来は自作エンジンに置き換える |
| 動作形態 | **Tauri v2** デスクトップアプリ |
| ウィジェット記法 | **コメント注釈方式** `/*@knob ...*/` |
| ノブ反映 | **パラメータ直送**（再評価しない） |

## 1. 設計方針

- 単一ファイル専用：タブ・ファイルツリーは持たない
- テキストが唯一の正：ノブの値はテキスト中の数値リテラルが持つ。保存・Undo はテキストの仕組みにそのまま乗る
- エンジン差し替えを前提に、エディタとエンジンの間に **EngineAdapter** を挟む

## 2. 構成

```
┌──────────── Tauri WebView (TypeScript) ────────────┐
│ CodeMirror 6                                       │
│  ├ 注釈パーサ → ウィジェット Decoration            │
│  └ 評価コマンド                                    │
│ EngineAdapter (interface)                          │
│  ├ StrudelAdapter   … WebView 内で @strudel/web 実行 │
│  └ OscAdapter (将来) … Tauri command 経由で UDP     │
└────────────────────────────────────────────────────┘
┌──────────── Tauri Core (Rust) ─────────────────────┐
│ ファイル I/O (plugin-fs / plugin-dialog), 自動保存  │
│ 将来: OSC 送受信 (rosc)                            │
└────────────────────────────────────────────────────┘
```

フロントエンド：Vite + TypeScript + CodeMirror 6（フレームワークなし）。

### EngineAdapter

```ts
interface EngineAdapter {
  init(): Promise<void>;
  evaluate(code: string, range: {from: number; to: number}): Promise<EvalResult>;
  setParam(id: string, value: number): void;   // ノブ直送
  hush(): void;
  onMeter(cb: (id: string, value: number) => void): void;
  onLog(cb: (msg: LogMessage) => void): void;  // log / error(行番号任意)
  readonly evalScope: "block" | "document";    // 評価単位の既定
}
```

## 3. コード評価

| 操作 | キー | 内容 |
|---|---|---|
| 評価 | `Cmd+Enter` | カーソル位置（または選択範囲）のブロック。ブロックの区切りはエンジンが決める |
| 行評価 | `Shift+Enter` | カーソル行に重なるブロック |
| 全体評価 | `Cmd+Shift+Enter` | 文書全体 |
| 停止 | `Cmd+.` | hush（短いフェード） |
| 緊急停止 | `Cmd+Shift+.` | panic（残響も切る） |
| ライブコマンド | `Cmd+L` | 1 行実行フィールドへ（`↑` `↓` で履歴、`Esc` でエディタに戻る） |

- 評価した範囲をフラッシュ表示
- エラーは下部コンソールに出し、行番号が分かればその行に波線を引く

**Strudel の制約**：Strudel は評価のたびに再生中のパターン全体を置き換えるため、ブロック単位で評価すると他のパターンが止まる。そのため StrudelAdapter では常に文書全体を評価する（Strudel 公式 REPL と同じ挙動）。

## 4. 埋め込みウィジェット

### 4.1 記法

```
<数値リテラル> /*@knob <min> <max> [name=<id>] [curve=lin|exp] [step=<n>]*/
/*@meter <id>*/
```

例（Strudel）：
```js
note("c3 e3 g3").s("sawtooth")
  .lpf(800 /*@knob 100 5000 curve=exp name=cutoff*/)
  .gain(0.6 /*@knob 0 1*/)
/*@meter master*/
```

- `@knob` は直前の数値リテラルに束縛する（数値リテラルがなければ無効扱いにして警告表示）
- `name` を省略した場合は、文書内での出現順で ID を振る（`k0`, `k1`, …）。名前なしのノブを途中に追加した場合、再評価するまでそれより後ろのノブの ID がずれて効かなくなる。ずらしたくないノブには `name=` を付ける
- `//` コメントや文字列の中に書いた注釈は無視する

### 4.2 表示

- 注釈コメントをウィジェットに置き換えて描画する。数値リテラルはテキストのまま表示し、直接編集もできる
- カーソルが注釈の内部に入ったときだけ生テキストを表示する

### 4.3 ノブの操作

- 縦ドラッグで値を変更（Shift で微調整）、ホイールでも操作可、ダブルクリックで評価時の値に戻す
- 値の変更はテキストの数値に書き戻す。1 回のドラッグを Undo 1 件にまとめる
- 小数の桁数は min/max/step から決める
- 変更があるたびに `adapter.setParam(id, value)` を呼ぶ（再評価はしない）

### 4.4 Strudel でのパラメータ直送の実現

評価前にコードを変換し、注釈付きの数値リテラルを参照パターンに置き換える。

```js
800 /*@knob ...name=cutoff*/   →   __lcKnob('cutoff')
```

- `__lcKnob(id)` は `ref(() => params[id])` の Strudel パターンを返す（評価時にテキストの値で params を初期化）。スケジューラは問い合わせのたびに現在値を読むため、再評価なしで値が反映される（反映遅延はスケジューラの先読み分。約 0.1 秒以内を想定）
- **制約**：パターン引数の位置（`.lpf(…)` など）にある数値でのみ有効。JS の算術に混ぜた場合（`800 * 2` など）は動作しない。これは Strudel 版に限った制約とする
- 変換は改行を含まないので行番号は変わらない（エラー行はそのまま対応する）

### 4.5 メーター

- StrudelAdapter：WebAudio の AnalyserNode で RMS とピークを計算する。`master` は出力全体を表す。パターン単位のメーター（Strudel の `.analyze(id)` を使う方式）は実装時に API を確認したうえで対応する
- 将来の OscAdapter：エンジンから `/meter <id> <value>` を受信する
- 描画は requestAnimationFrame で行い、ドキュメントには触れずウィジェットの DOM だけを直接更新する
- 表示は縦バーとピークホールド

## 5. 将来の OSC プロトコル（自作エンジン向け）

> **2026-12-18**：この節は [`protocol.md`](./protocol.md)（WebSocket と JSON による汎用プロトコル）に置き換えられた。OSC 版は経緯として残す。

| 向き | アドレス | 引数 |
|---|---|---|
| エディタ → エンジン | `/eval` | code:s, startLine:i |
| エディタ → エンジン | `/param` | id:s, value:f |
| エディタ → エンジン | `/hush` | — |
| エンジン → エディタ | `/meter` | id:s, value:f |
| エンジン → エディタ | `/log` | text:s |
| エンジン → エディタ | `/error` | text:s, line:i（任意） |

## 6. ファイル・その他

- 新規／開く／保存／名前を付けて保存、起動時に前回のファイルを開く
- 自動保存：数秒ごとに退避ファイルへ書き出し、異常終了後の起動時に復帰を提案する
- 演奏向けの表示：フォントの拡大縮小（`Cmd+=` / `Cmd+-`）、フルスクリーン、カーソル行の強調
- 構文ハイライト：現状は JavaScript のものを流用している（Stater 用は未作成）

## 7. 実装フェーズ

2026-12-18 時点の状況。

| # | 内容 | 状況 |
|---|---|---|
| 1 | **MVP**：Tauri の雛形、CodeMirror、全体評価、評価範囲のフラッシュ、エラー表示、ファイルの入出力 | 完了（当初は StrudelAdapter で実装） |
| 2 | 注釈パーサ、ノブウィジェット、テキストへの書き戻し | 完了。ただしパラメータ直送（`control/set`）は L2 で対応する。それまでノブの値は次の評価で反映される。Strudel 用のコード変換（`__lcKnob`）は廃止 |
| 3 | プロトコル L1（[`protocol.md`](./protocol.md) §15）：WebSocket のアダプタ、analyze、ブロック単位の eval、診断、hush と panic、エンジンの起動（sidecar） | 完了（2026-12-18） |
| 4 | 1 行実行フィールド（`command/exec`、protocol.md §7.1） | 完了（2026-12-18） |
| 5 | プロトコル L2：コントロールを言語の構文にし、コメント注釈方式を置き換える。ミュートとソロ | 未着手 |
| 6 | プロトコル L3：時計とメーター | 未着手 |
| 7 | 自動保存と復帰、演奏向けの表示、Stater 用の構文ハイライト | 未着手 |
| 8 | プロトコル L4：イベントハイライト、補完、ホバー、インライン値 | 未着手 |

エンジンの起動：エディタは起動時にエンジン（`stater --serve --exit-with-stdin`）を子プロセスとして起動する。標準入力をパイプにしてあるので、エディタが異常終了してもエンジンは終了する。探し方は `editor/README.md` を参照。

## 8. 留意点

- **ライセンス**：Strudel（AGPL-3.0）の廃止により、AGPL の問題は解消した。リポジトリは MIT
- **音声出力**：エディタの WebView では音を出さない。音は Stater エンジン（別プロセス）が出す
- **開発環境**：Rust ツールチェーンは rustup で導入済み（`~/.cargo/bin`）。シェルで `cargo` が見つからない場合は `source ~/.cargo/env` を実行する
