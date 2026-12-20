# lcp：ライブコーディング用エディタとエンジンのプロトコル（lcp/0.1）

ライブコーディング用のエディタ（クライアント）と、サウンドエンジン（サーバー）をつなぐプロトコル。特定の言語に依存しない。

- 型定義：`crates/lcp`
- エンジン側の実装：`crates/stater/src/server.rs`（`stater --serve`）。文書モデルは `crates/stater-core/src/session.rs`
- エディタ側の実装：`editor/src/engine/`（`lcp-client.ts`・`lcp-engine.ts`・`positions.ts`・`clock.ts`）、`editor/src/blocks.ts`

各節の「**Stater**」は、Stater エンジンでの振る舞いを示す。

---

## 1. 方針

1. **テキストが唯一の正**。ノブを回した結果もテキストに書き戻す。エンジンの状態は、テキストを評価した結果にすぎない。
2. **エディタは言語を解析しない**。構文の解析・ブロックの分割・コントロールの位置決めはエンジンが行い、エディタは報告された範囲を描くだけ。例外は構文ハイライト（色付け）で、これはエディタ側に持つ。
3. **位置は必ず文書の版と組で扱う**（§4）。
4. **音を止めない**。評価が失敗しても、直前まで正しく動いていたものを鳴らし続ける。

エンジンが最低限実装するのは `hello`（§13）、`doc/analyze`（§5）、`eval` と `eval/applied`（§6）、`transport/hush` と `transport/panic`（§7）。ほかは `capabilities`（§13.1）で対応を知らせる。

## 2. 役割分担

| 責務 | エディタ | エンジン |
|---|---|---|
| テキストの編集・Undo・保存 | ● | |
| 構文ハイライト | ● | |
| 構文解析・ブロック分割 | | ● |
| コントロールとメーターの位置・属性の決定 | | ● |
| ウィジェットの描画と操作、値のテキストへの書き戻し | ● | |
| 古い版の位置から現在の位置への変換 | ● | |
| 評価・スケジューリング・発音 | | ● |
| 拍の時計 | | ●（正） |
| 時計の推定と表示の同期 | ● | |

---

## 3. 通信路

### 3.1 接続

- **WebSocket**。エンジンがサーバー、エディタがクライアント。既定の接続先は `ws://127.0.0.1:7770/lcp`。待ち受けは localhost のみ。
- 切断されたら、エディタは 0.5 → 1 → 2 → 4 秒（以後 4 秒間隔）で再接続する。
- **Stater**：`stater --serve [--port N]` で待ち受ける。同時につなげるエディタは 1 つで、新しい接続が来たら古い接続を閉じる。`Origin` ヘッダがあれば、`tauri://localhost`・`http(s)://tauri.localhost`・`http://localhost:*`・`http://127.0.0.1:*` 以外を拒否する。lceditor は起動時に `stater --serve --exit-with-stdin` を子プロセスとして起動する（標準入力が閉じるとエンジンも終わる）。

### 3.2 フレーム

| 種別 | 形式 | 用途 |
|---|---|---|
| テキスト | JSON（UTF-8） | 制御メッセージ全般 |
| バイナリ | ヘッダ＋ Float32 配列（§11.3） | メーターなどの高頻度データ |

### 3.3 メッセージの形

```jsonc
// 要求（応答が必要）
{ "type": "eval", "id": 42, ... }
// 応答
{ "type": "result", "id": 42, "ok": true, ... }
{ "type": "result", "id": 42, "ok": false, "error": { "code": "parse_error", "message": "..." } }
// 通知（応答なし）
{ "type": "control/set", ... }
```

- 要求の `id` は送信側が振る正の整数で、接続ごとに増やしていく。
- 通知は `id` を持たない。ただし `control/set`（§8.2）の `id` はコントロールの ID（文字列）。
- 知らない `type` を受け取ったら、要求なら `ok:false`（`unknown_type`）を返し、通知なら無視する。既知の `type` で形式が正しくなければ `bad_request` を返す。

---

## 4. 位置と文書の版

### 4.1 位置

```jsonc
{ "from": 120, "to": 135 }   // 半開区間 [from, to)
```

- 単位はハンドシェイクで決める（§13.1 の `positionEncoding`）。`"utf-8"`（バイト単位。既定）か `"utf-16"`（コードユニット単位）。単位の変換はエディタが行う。

### 4.2 文書の版（docVersion）

- エディタは文書が変わるたびに `docVersion`（正の整数）を増やす。別の文書を開くと 1 に戻す。
- テキストを送るメッセージ（`doc/analyze`・`eval`）は、`docVersion` と全文 `text` を必ず持つ。
- エンジンが返す位置には、どの版の位置かを示す `docVersion` を必ず付ける（メッセージ全体か、要素ごと）。

### 4.3 版の間の位置変換（エディタ）

エディタは直近の編集履歴（lceditor は 200 版分）と、送った版のテキスト（同 50 版分）を持ち、古い版の位置を現在の位置に写す。範囲が削除で消えた要素や、履歴より古い版の要素は捨てる。これで、遅れて届いた結果も、編集の後の正しい位置に表示できる。

---

## 5. 文書

### 5.1 `doc/analyze`（エディタ → エンジン、要求）

編集が止まってから 150ms 後、ファイルを開いた直後、接続した直後、評価の後に送る。**音や再生の状態には影響しない。**

```jsonc
→ { "type": "doc/analyze", "id": 7, "docVersion": 31, "text": "...", "path": "/path/to/file.stater" }
← { "type": "result", "id": 7, "ok": true, "docVersion": 31,
    "blocks": [ /* Block §6.1 */ ], "controls": [ /* Control §8.1 */ ],
    "meters": [ /* Meter §11.1 */ ], "diagnostics": [ /* Diagnostic §9.1 */ ] }
```

- `path`：文書のファイルパス（未保存なら `null`）。エンジンは相対パス（サンプルなど）の基準にする。
- 構文エラーがあっても、解析できた範囲の `blocks` と `controls` は返す（ウィジェットが消えたり点いたりしないように）。
- エディタは、後から送った解析要求より古い応答を捨てる。
- **Stater**：見つからないサンプルは `warning` の診断で知らせる。

### 5.2 `doc/open`（エディタ → エンジン、要求）

別の文書に切り替えたとき（新規作成・別のファイルを開いた）に、最初の `doc/analyze` より前に送る。エンジンは前の文書で評価した定義を忘れる。**鳴っている音はそのまま**（止めるのは `transport/hush`）。

```jsonc
→ { "type": "doc/open", "id": 8 }
← { "type": "result", "id": 8, "ok": true }
```

- 対応していないエンジンは `unknown_type` を返す。エディタはこのエラーを無視してよい。
- **Stater**：評価済みの定義（`entry`・ステート・`fn` など）を消し、`block/state` を送る。

---

## 6. ブロックと評価

### 6.1 Block

評価・ミュート・状態表示の単位。分割の規則はエンジン（言語）が決める。

```jsonc
{
  "id": "intro",          // 文書内で一意
  "name": "intro",        // 表示用。無名なら null
  "range": { "from": 0, "to": 210 },
  "kind": "player",       // "player"（鳴るもの）| "definition"（関数・定数など）| "setup"（テンポなど）
  "state": "live",        // "idle" | "live" | "muted" | "error" | "pending"
  "parent": "intro",      // 任意：入れ子のブロックの親
  "mixer": true,          // 任意：ミキサーのトラック（ミュートでき、レベルメーターを持つ）
  "uses": ["arp"]         // 任意：このブロックが使う定義のブロック
}
```

- **ID**：名前付きならその名前。無名のブロックは、`#` と本文を正規化した文字列のハッシュ値の先頭 8 桁（例：`#a1b2c3d4`）にする。位置ではなく内容から決まるので、上にブロックを足してもずれない。
- **`parent`**：`parent` を持つブロックはミュートやソロの単位で、評価の単位ではない。評価はトップレベルのブロックで行う。
- **`uses`**：ここに挙がったブロックの本文が評価後に書き換えられたら、エディタはこのブロックも「評価後に変更あり」と表示する。
- **状態の表示**（lceditor）：`live` 緑、`muted` 灰、`error` 赤、`pending` 点滅。評価後に編集したブロックには「変更あり」の印を付ける（エディタが判定する）。
- **Stater**：トップレベルの項目（`state`・`fn`・`let`・`def lane`・`bus`・`tempo`・`entry`・`samples`）がブロック。すべて名前を持つ（`tempo`・`entry`・`samples` はキーワードを ID にする）ので、無名のブロックはない。ステートは `player`。レーンは `ステート名.レーン名` の ID の子ブロック（`mixer: true`）。バスはトップレベルの `mixer: true` のブロック。ステートの `uses` は、使っている `def lane`。

### 6.2 `eval`（エディタ → エンジン、要求）

```jsonc
{
  "type": "eval", "id": 12,
  "docVersion": 33, "text": "...全文...", "path": "/path/to/file.stater",
  "target": { "range": { "from": 40, "to": 40 } },  // または { "blocks": ["intro"] } / { "all": true }
  "quantize": "bar",   // 任意："now" | "beat" | "bar" | { "beats": 8 }。省略時はエンジンの既定
  "atomic": true       // 任意。既定 true：1 つでも失敗したら何も反映しない
}
```

- 全文を送るのは、対象外のブロックの定義も参照できるようにするため。実行するのは `target` のブロックだけ。
- 対象外のブロックは、評価済みならその評価した版を使う。一度も評価していない定義は、文書の内容を使う。
- `range`：選択範囲と重なるトップレベルのブロックが対象。`from == to`（カーソル）なら、その位置を含むブロック。対象がなければ `eval_failed`。
- `blocks` に存在しない ID があれば `unknown_block`。

成功（反映の予約まで。音に反映されるのは §6.3 の通知のとき）：

```jsonc
{ "type": "result", "id": 12, "ok": true, "docVersion": 33,
  "evalId": "e-0012",
  "scheduled": [ { "blockId": "intro", "atBeat": 128.0 } ],
  "diagnostics": [],
  "controls": [ /* 評価した版のコントロール。§8.3 の ID の基準になる */ ] }
```

失敗：

```jsonc
{ "type": "result", "id": 12, "ok": false, "docVersion": 33,
  "error": { "code": "eval_failed", "message": "..." },
  "diagnostics": [ { "severity": "error", "range": {...}, "message": "...", "source": "eval", "blockId": "intro" } ] }
```

- 構文エラーなら `parse_error`、評価のエラーなら `eval_failed`。
- 失敗したブロック（`atomic` なら対象のすべて）は、直前に正しく動いていた版を鳴らし続ける。
- **Stater**：常に `atomic` として扱い、`quantize` は無視する。反映のタイミングは言語の規則で決まる（再生中のステートの構造の変更はループの終わり、`on` 節は小節頭。ノブの値だけの変更はすぐ）。ステートを評価すると、使っている `def lane` も `scheduled` に含める。`def lane` だけを評価したときは構文の確認だけで音は変わらず、すぐに `eval/applied` を送り、使っているステートを `log` で知らせる。

### 6.3 `eval/applied`（エンジン → エディタ、通知）

予約が実行され、実際に音に切り替わったときに送る。

```jsonc
{ "type": "eval/applied", "evalId": "e-0012", "blockIds": ["intro"], "atBeat": 128.0 }
```

lceditor は、このとき対象のブロックを光らせる。

### 6.4 `block/state`（エンジン → エディタ、通知）

ブロックの状態は、評価以外の理由（言語の規則による遷移、ライブコマンド、ミュートなど）でも変わる。変わったら、エンジンは全ブロックの状態を送る。

```jsonc
{ "type": "block/state", "docVersion": 33,
  "blocks": [ { "id": "intro", "state": "idle" }, { "id": "build", "state": "live" } ],
  "solo": "build.pad",                               // 任意：ソロ中のブロック（なければ null）
  "muted": ["build.hat"],                            // 任意：ミュート中のブロック（ソロで聞こえないだけのものは含まない）
  "next": { "blockId": "drop", "atBeat": 64 } }      // 任意：予約中の遷移（なければ null）
```

- 位置を含まないので、エディタは ID で対応付ける。
- `next` は、予約されたとき・実行されたとき・取り消されたときにも送る。
- **Stater**：再生中のステートが `live`、ほかのステートは `idle`。それ以外のトップレベルのブロックは、評価済みなら `live`（ミュート中のバスは `muted`）。レーンは、ミュート中またはソロで聞こえないとき `muted`、ほかは親の状態に従う。`next` は `goto`・`fadeto`・`on` 節・`block/play` による遷移。`fadeto()`（無名のステート＝無音へのフェードアウト）なら `blockId` は `null`（lceditor は `→ silence` と表示する）。

---

## 7. 再生の操作

エディタ → エンジン の要求。応答は `ok` と、任意の `message`。

| type | パラメータ | 説明 |
|---|---|---|
| `transport/hush` | `fade?`（秒。既定 0.05） | 全体を短いフェードで止める |
| `transport/panic` | なし | すぐに全体を止め、残響も切る |
| `block/mute` | `blockId`, `muted`, `quantize?` | ミュート／解除。テキストは変えない |
| `block/solo` | `blockId`（`null` で解除）, `quantize?` | ソロ／解除 |
| `block/play` | `blockId`, `quantize?` | そのブロックを鳴らす。どう切り替えるかは言語が決める |

- ミュートとソロはエンジンのセッションの状態で、テキストには保存しない。`block/mute`・`block/solo`・`block/play` の応答の後、エンジンは `block/state` を送る。
- **Stater**：
  - ミュートの単位はミキサーのトラック（レーンとバス）、ソロの単位はレーン。`quantize` は無視し、すぐに 20ms のフェードで切り替える。ミュートしたレーンは `send` も止まる（バスの残響は鳴り続ける）。再評価の後もミュートは ID で引き継ぐ。
  - ステートが切り替わると、レーンのミュートとソロはすべて解除する（バスのミュートは残す）。出ていくステートは、切り替わったときのミュート・ソロのまま鳴り終わる。
  - `block/play` はステートだけを受け付け、`goto(ステート, bar)`（次の小節で切り替え）として実行する。一度も評価していないステートはエラー。

### 7.1 `command/exec`（エディタ → エンジン、要求）

ソースファイルに書かない、1 回きりの命令。言語の構文で書いた 1 行をそのまま送る。文書の版とは関係がなく、失敗しても動作中の音に影響しない。

```jsonc
→ { "type": "command/exec", "id": 60, "text": "fadeto(build, 8bars)" }
← { "type": "result", "id": 60, "ok": true, "message": "fadeto build (from next bar)" }
← { "type": "result", "id": 60, "ok": false, "error": { "code": "command_failed", "message": "unknown state 'buidl'" } }
```

---

## 8. コントロール（ノブなど）

### 8.1 Control

言語の構文として書かれたコントロールを、エンジンが解析して報告する。

```jsonc
{
  "id": "intro.pad.filter.lowpass.cutoff",
  "blockId": "intro",
  "kind": "knob",                              // "knob" | "beat"（ほかに予約："slider" "toggle" "button" "xy"）
  "range":      { "from": 300, "to": 331 },    // 記法全体。エディタはここをウィジェットに置き換える
  "valueRange": { "from": 305, "to": 308 },    // 値の部分。操作するとここを書き換える
  "value": 800,
  "min": 100, "max": 5000,
  "curve": "exp",                              // "lin" | "exp"
  "step": null,
  "precision": 0,                              // 書き戻すときの小数の桁数
  "unit": "Hz",                                // 任意（表示用）
  "label": "cutoff"                            // 任意（表示用）
}
```

- エディタは `range` をウィジェットに置き換え、選択範囲が `range` に触れている間は生のテキストを見せる。
- 値は `valueRange` に `precision` 桁で書き戻す。エディタは書式を推測しない。
- **`beat`**：オン／オフのボタンが並ぶステップ列。
  - `value` は区切りなしの文字列で、1 文字が 1 ステップ（`x` 打つ、`X` アクセント、`.` 休み）。
  - `valueRange` のテキストは、ほかに `~`（休み）と、区切りの空白・`|`（ステップに数えない）を含みうる。エディタは押されたステップの 1 文字だけを書き換える（区切りは保つ）。
  - `groups`：区切りで分けたグループの長さ（例：`[4, 4]`。表示用）。`min`・`max`・`curve`・`step`・`precision` は使わない。

### 8.2 `control/set`（エディタ → エンジン、通知）

```jsonc
{ "type": "control/set", "id": "intro.pad.filter.lowpass.cutoff", "value": 1450, "gesture": "change" }
```

- 評価は伴わない。値はテキストにも書き戻されるので、次に評価してもその値が使われる。
- 最大 60Hz。エディタが間引き、最新の値を送る。
- `gesture`：ドラッグの開始 `"begin"`、途中 `"change"`、終了 `"end"`。間引いても `begin` と `end` は落とさない。
- `beat` の `value` は区切りなしの文字列。エンジンは長さの違う値を無視する（長さの変更は評価で行う）。

### 8.3 ID の規則

1. **ID はエンジンが決める**。名前が書かれていればそれを使う。なければ構文上の位置から作る（例：`<ブロック>.<呼び出し>.<引数>`）。ブロック内の通し番号は使わない（上にノブを足すとずれるため）。
2. **エディタは、評価が成功した時点の ID を範囲マーカーとして持つ**。`eval` の応答の `controls` を、その時点の位置に結び付ける。マーカーは以後の編集に合わせて動く。
3. ノブを操作したら、エディタは**そのウィジェットを含むマーカーの ID** で `control/set` を送る（`analyze` の ID ではない）。評価の後に上にノブを書き足しても、既存のノブは評価時の ID のまま動く。
4. まだ評価していないノブはマーカーがないので、半透明で表示し、`control/set` を送らない（テキストの書き換えだけ）。

- **Stater**：`<ステート>.<レーン>.<ノード>.<引数名または位置>`（例：`intro.pad.filter.lowpass.cutoff`、`intro.pad.gain.0`）。`fn`・`bus`・`def lane` の中では `<名前>.<ノード>.<引数>`。`knob(..., name: x)` なら `<ブロック>.x`。重なったら 2 つ目以降に `~2` などを付ける。

---

## 9. 診断とログ

### 9.1 Diagnostic

```jsonc
{
  "severity": "error",                    // "error" | "warning" | "info"
  "range": { "from": 410, "to": 418 },
  "docVersion": 33,
  "message": "unknown node 'filter.lowpas'",
  "code": "E0102",                        // 任意
  "source": "parse",                      // "parse" | "eval" | "runtime"
  "blockId": "intro"                      // 任意
}
```

lceditor は範囲に波線を引く。評価の診断は、そのブロックを評価し直したら消す。

### 9.2 `log`（エンジン → エディタ、通知）

```jsonc
{ "type": "log", "level": "info", "message": "started state 'intro'", "range": null, "docVersion": null }
```

- `level`：`"info"` | `"warning"` | `"error"` | `"print"`。`range` と `docVersion` は任意。
- **Stater**：見つからない・読めないサンプルは、評価したときに `error` で知らせる（音は止めず、そのサンプルは無音になる）。

---

## 10. 時計

### 10.1 `transport`（エンジン → エディタ、通知）

```jsonc
{ "type": "transport", "playing": true, "tempo": 124, "beat": 37.02, "beatsPerBar": 4, "engineTime": 18.43,
  "state": "build", "loopCount": 3, "bar": 1, "loopBars": 4, "barStartBeat": 36.0,
  "steps": [ { "id": "build.hat.pattern", "originBeat": 32.0, "stepBeats": 0.25, "length": 16 } ] }
```

| フィールド | 内容 |
|---|---|
| `playing`・`tempo`・`beat`・`beatsPerBar` | 再生中か、テンポ（BPM）、通算拍、1 小節の拍数 |
| `engineTime` | `beat` の時点のエンジンの時刻（秒。単調増加） |
| `state` | 任意：再生中のブロックの ID |
| `loopCount`・`bar`・`loopBars`・`barStartBeat` | 任意：完了したループの回数、ループ内の小節（0 から）、ループの小節数、いまの小節の頭の通算拍 |
| `steps` | 任意：`beat` コントロールごとのステップの位置。再生中のステップは `floor((拍 − originBeat) / stepBeats) mod length` |

- 停止中は `{ "type": "transport", "playing": false }`。
- **Stater**：接続したとき、小節が変わったとき、ステートが変わったとき、および再生中は 1 秒ごとに送る。`engineTime` は出力したサンプル数から数える。

### 10.2 `ping`（エディタ → エンジン、要求）

```jsonc
→ { "type": "ping", "id": 90, "t0": 1234.567 }    // t0：エディタの時刻（秒）
← { "type": "result", "id": 90, "ok": true, "engineTime": 8123.401 }
```

エディタは往復の中間の時刻と `engineTime` から、エンジンとエディタの時刻の差を求め、直近の値の中央値で平滑化する。lceditor は接続直後に 5 回、以後 5 秒ごとに送る。最後の `transport` の拍と時刻、この差、テンポから、毎フレームの拍を計算して描く。

---

## 11. メーター

### 11.1 Meter

コントロールと同じく、言語の構文で書かれたものをエンジンが報告する。

```jsonc
{
  "id": "intro.pad.meter.level",
  "blockId": "intro",
  "kind": "level",          // "level" | "scope" | "spectrum" | "keys" | "value"
  "range": { "from": 200, "to": 214 },
  "placement": "replace",   // "replace"（range を置き換える）| "eol"（行末）| "track"（本文に描かず、トラックの表示に付ける）
  "channels": 2
}
```

- `master` という ID は、エンジン全体の出力として予約する。
- **Stater**：
  - ミキサーのトラック（レーンとバス）ごとに、ブロックと同じ ID の `level` メーター（`placement: "track"`）と、`master` を報告する。
  - 本文中の `meter.level()`・`meter.scope()`・`meter.spectrum()` は呼び出し全体、`pattern: ... |> meter.keys()` は `|> meter.keys(...)` 全体を範囲とする `replace` のメーター。ID は `<ステート>.<レーン>.meter.<種類>`（`bus`・`fn`・`def lane` では `<名前>.meter.<種類>`）、`name: x` なら `<ブロック>.x`。重なったら `~2` などを付ける。

### 11.2 購読

エディタは、画面に見えているメーターだけを購読する。

```jsonc
→ { "type": "stream/subscribe", "id": 21, "meterIds": ["intro.pad", "master"], "rate": 30 }
← { "type": "result", "id": 21, "ok": true, "streams": [ { "meterId": "intro.pad", "streamId": 1 }, { "meterId": "master", "streamId": 2 } ] }
→ { "type": "stream/unsubscribe", "streamIds": [2] }     // 通知
```

- **Stater**：`rate` は無視して約 30Hz で送る。トラックのメーターはフェーダー（ミュート）の後。鳴っていないものは 0 を送る。

### 11.3 バイナリフレーム

リトルエンディアン。

| オフセット | 型 | 内容 |
|---|---|---|
| 0 | u8 | 種別（1 = stream data） |
| 1 | u8 | 予約（0） |
| 2 | u16 | streamId |
| 4 | f64 | engineTime |
| 12 | u32 | 要素数 N |
| 16 | f32 × N | データ |

| kind | データ |
|---|---|
| `level` | `[rms_ch0, peak_ch0, rms_ch1, peak_ch1, …]`（線形の振幅） |
| `scope` | チャンネルごとのサンプル列。Stater は `[L × 256, R × 256]`（立ち上がりのゼロ交差から） |
| `spectrum` | 対数周波数軸の dB 値。Stater は 30Hz〜ナイキストを 64 帯、-90〜0 dBFS（1024 点の FFT、ハン窓、左右の平均） |
| `keys` | `[最低音の MIDI 番号, 鍵盤の数 n, 範囲より下, 範囲より上, 明るさ × n, 印 × n]`。明るさは 0〜1 で、前回送ってからの最大（押している間は 0.55〜1、離すと 0.4 から下がる）。印はパターンに出てくる音なら 1。n が 0 なら音の高さのないパターン |
| `value` | `[値]` |

---

## 12. 予約している機能

次はメッセージの形だけを決めてあり、Stater も lceditor も実装していない。`capabilities` が true のときだけ使う。

| 機能 | メッセージ | 内容 |
|---|---|---|
| イベントハイライト（`highlights`） | `{ "type": "highlight", "docVersion", "events": [ { "range", "time", "duration" } ] }`（通知） | 発音の約 100ms 前に、そのイベントを生んだリテラルの範囲を送る。`time` はエンジン時刻 |
| 補完（`completion`） | `{ "type": "completion", "docVersion", "text", "offset", "context"? }` → `{ "items": [ { "label", "detail", "documentation" } ] }` | `context: "command"` は `command/exec` の入力欄 |
| ホバー（`hover`） | `{ "type": "hover", "docVersion", "text", "offset" }` → `{ "contents", "range" }` | `contents` は Markdown |
| インライン値（`inlineValues`） | `eval` の応答の `"values": [ { "range", "repr" } ]` | 評価した式の値を行末に表示する |
| 値のフィードバック（`controlFeedback`） | `{ "type": "control/value", "id", "value" }`（通知） | 変調されている実際の値。テキストは書き換えない。最大 30Hz |
| 実行時の診断 | `{ "type": "diagnostics/runtime", "diagnostics": [ { ..., "count" } ] }`（通知） | 実行中のエラー。同じエラーは 1 秒ごとにまとめ、回数を `count` で送る |
| ブロックの停止 | `block/stop`（`blockId`, `fade?`） | そのブロックを止めて `idle` にする |
| テンポ・再生 | `transport/set`（`tempo?`, `playing?`） | テンポの変更、再生／停止 |

---

## 13. ハンドシェイク

### 13.1 `hello`（エディタ → エンジン、要求）

```jsonc
→ { "type": "hello", "id": 1, "protocol": "lcp/0.1",
    "client": { "name": "lceditor", "version": "0.1.0" },
    "positionEncodings": ["utf-8", "utf-16"],
    "token": "…" }                                   // 任意：設定で共有した秘密値
← { "type": "result", "id": 1, "ok": true, "protocol": "lcp/0.1",
    "engine": { "name": "stater", "version": "0.1.0", "language": "stater", "fileExtensions": [".stater"] },
    "positionEncoding": "utf-8",
    "capabilities": { ... },
    "session": { "id": "s-9f2c" } }
```

- `lcp/0.x` の間は、x まで一致しなければ `protocol_mismatch` を返す。エンジンが扱える単位が `positionEncodings` になければ、同じく `protocol_mismatch`。
- `token` を求めるエンジンは、一致しなければ `unauthorized` を返す。
- エディタは、`capabilities` で対応していない機能の UI を出さない。

| capability | 値 | 意味 |
|---|---|---|
| `analyze`・`blocks`・`controls` | bool | §5・§6・§8 |
| `meters` | 文字列の配列 | 対応するメーターの `kind`（§11） |
| `quantize` | 文字列の配列 | 受け付ける `quantize`。空なら指定を無視する |
| `commands` | bool | `command/exec`（§7.1） |
| `mute` | bool | `block/mute`・`block/solo` |
| `play` | bool | `block/play` |
| `transport` | bool | `transport` の任意フィールド（§10.1）と、トラックのメーター（§11.1） |
| `blockLabels` | `{ "player": "...", "child": "..." }` | エディタの表示に使う見出し（Stater は `state` と `lane`）。言語の用語をエディタに持ち込まないため |
| `highlights`・`completion`・`hover`・`inlineValues`・`controlFeedback` | bool | §12 |

- **Stater**：`analyze`・`blocks`・`controls`・`commands`・`mute`・`play`・`transport` が true、`meters` は `["level", "scope", "spectrum", "keys"]`、`quantize` は空、§12 の機能は false。扱える単位は `utf-8` だけ。`client` と `token` は見ない。

### 13.2 接続後の流れ

1. `hello` → 応答。Stater は応答の直後に `block/state` と `transport` を送る。
2. エディタが `doc/analyze` を送り、ブロックとウィジェットを描く。
3. エディタが `ping` を始める。
4. エディタが、見えているメーターを `stream/subscribe` する。

### 13.3 エンジンの再起動

`session.id` が前回の接続と違えば、エンジンが再起動したと判断する。エディタは**自動では評価し直さない**（予期しない発音を避けるため）。lceditor は再起動したことをログに出し、ブロックとコントロールの表示を消し、ミュートとソロの記録も消す。

### 13.4 `engine/state`（エディタ → エンジン、要求）

```jsonc
→ { "type": "engine/state", "id": 50 }
← { "type": "result", "id": 50, "ok": true,
    "blocks": [ { "id": "intro", "state": "live" } ],
    "transport": { "playing": true, "beat": 37.0, "state": "intro" } }
```

lceditor は使っていない（状態は通知で受け取る）。

---

## 14. エラーコード

| code | 意味 |
|---|---|
| `unknown_type` | 知らないメッセージ |
| `bad_request` | 既知の type だが、必要なフィールドがないなど形式が正しくない |
| `protocol_mismatch` | プロトコルのバージョンか、位置の単位が合わない |
| `unauthorized` | token が一致しない |
| `stale_version` | 古すぎる docVersion（エンジンが処理を断る） |
| `parse_error` | 構文エラー（詳細は `diagnostics`） |
| `eval_failed` | 評価のエラー（詳細は `diagnostics`） |
| `command_failed` | ライブコマンドなどの実行に失敗した |
| `unknown_block` / `unknown_control` / `unknown_meter` | 存在しない ID |
| `internal` | エンジン内部のエラー |
