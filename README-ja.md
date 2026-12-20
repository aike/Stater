# Stater

*[English](./README.md)*

音楽のジェネラティブなライブコーディングのための、ステート指向言語。Rust で実装されている。
言語設計と意味論は [`docs/language.md`](./docs/language.md) に定義されている。
初めての人は、音を出しながら 1 ステップずつ覚えられる [`docs/tutorial.md`](./docs/tutorial.md) から。

## ビルドと実行

```
cargo build --release
cargo run --release -- examples/demo.stater
```

エンジンはシステムのデフォルトのオーディオ出力デバイスを開き、指定された
`.stater` ファイルをパースして、その `entry` ステート（`entry` が省略されて
いる場合は最初に定義されたステート）から再生を開始する。実行中にファイルを
編集して保存すると、ファイルは監視されており自動的にホットリロードされる。
挙動は `docs/language.md` §7.2 のルールに従う（アクティブなステートへの構造的な変更は
次のループ境界で反映される、`on` 節の変更は次の小節で反映される、壊れた編集
はリロードごと棄却され直前まで有効だったプログラムがそのまま鳴り続ける）。

実行中は、ターミナル最下部のステータス行に現在のステート・ループ回数・
小節・拍が表示される。この行はカーソル制御によってその場で上書き更新
されるため、上のログをスクロールさせることはない。`--no-status` を渡すと
無効化できる：

```
cargo run --release -- examples/demo.stater --no-status
```

## エディタで演奏する

```
./run.sh                       # 前回最後に開いていたファイルを開く（初回は新規の文書）
./run.sh path/to/file.stater
```

Windows では `run.cmd`（PowerShell からは `.\run.ps1`）を同じ引数で使う。

専用エディタ Live Coding Editor が起動し、エディタがエンジン（`stater --serve`）を別プロセスとして起動する。
両者は [`docs/protocol.md`](./docs/protocol.md) の WebSocket プロトコル（lcp）でつながる。

`run.sh` を使わずに起動する場合は、エンジンをビルドしてから、`editor/` でエディタを開発モードで起動する：

```
cargo build --release -p stater    # リポジトリルートで。エディタはこのエンジンを起動する
cd editor
npm install                        # 初回だけ
npm run tauri dev                  # 前回最後に開いていたファイルを開く（初回は新規の文書）
LCEDITOR_OPEN=/abs/path/to/file.stater npm run tauri dev   # ファイルを指定して開く
```

エンジンのコードを変えたら、`cargo build --release -p stater` でビルドし直す。自分で起動したエンジン
（`cargo run --release -- --serve`）につなぐ場合は `LCEDITOR_ENGINE=none` にする。
起動直後は何も鳴らない。`⌘↵` でカーソルのブロック（`state` / `fn` / `bus` / `let` など）を、
`⌘⇧↵` で文書全体を評価すると、`entry` のステートから鳴り始める。

| キー | 動作 |
|---|---|
| `⌘↵` | カーソル（または選択範囲）のブロックを評価 |
| `⇧↵` | カーソル行に重なるブロックを評価 |
| `⌘⇧↵` | 文書全体を評価 |
| `⌘L` | ライブコマンド欄へ（`fadeto(build, 8bars)` など。`↑` `↓` で履歴、`Esc` で戻る） |
| `⌘M` / `⌘⇧M` | カーソルのあるレーンをミュート／ソロ（20ms のフェード）。ステートが切り替わると解除 |
| `⌘1`〜`⌘9` | n 番目のステートへ次の小節で切り替え（ヘッダのステートを ⌘+クリックでも同じ） |
| `⌘.` / `⌘⇧.` | 停止（hush） / 残響も含めて即時停止（panic） |
| `⌘=`（`⌘+` も可）/ `⌘-` / `⌘0` | 文字を大きく／小さく／元に戻す |
| `⌃⌘F` / `⌘⇧F` | フルスクリーン／演奏モード（フルスクリーン、文字を大きく、コンソールを隠し、カーソル行を強調） |

Windows では `⌘` を `Ctrl` と読み替える。ただしフルスクリーンは `F11`（`Ctrl+F` は文字列検索）。

保存していない変更は、3 秒ごとにファイルの隣の `.<名前>.autosave` に自動保存される。保存せずに終了した場合は、次にそのファイルを開いたときに復元するか尋ねる。

ノブ：数値を書く場所に `knob(値, 最小..最大, exp)` と書く（例：`cutoff: knob(800, 100..5000, exp)`）。一度評価すれば、回すとすぐ音が変わり、値はテキストに書き戻される。リズムは `pattern: beat("x.x. x.xX")` と書くと TR-606 のようなボタンの列になる（クリックでオン／オフ、Shift+クリックでアクセント）。`docs/language.md` §6.1・§5.2.1 と `examples/knobs.stater` を参照。ノブ・ボタン・メーター・バス・ステートの遷移をまとめて試すには `examples/showcase.stater`。

上部のヘッダには、ステートの一覧（予約中の遷移とその残り小節数を含む）、テンポ・ループ内の小節・`loop_count`・全体のメーター、再生中のステートのレーンとバスの一覧（レベルメーター付き。M / S でミュート／ソロ）が出る。小節の中の拍の点と、`beat(...)` のボタン列の再生位置は、エンジンの時計に合わせて動く。

メーター：パイプラインの好きな位置に `meter.level()`・`meter.scope()`・`meter.spectrum()` を書くと（例：`osc.saw() |> meter.scope() |> filter.lowpass() |> out`）、エディタがその場所にメーターを描く。レーンのパターンの後ろに `|> meter.keys()` を付けると（`pattern: seq(a4, e5, c5) |> meter.keys()`）、鳴っている音が小さな鍵盤で光る。`docs/language.md` §6.2 を参照。

構文エラーは入力中に波線で示される。左端の帯はブロックの状態（緑：反映済み、黄の点滅：ループの終わりで反映待ち、
赤：エラー、灰：ミュート中のレーン、縞：評価後に変更あり）を表す。

## サンプル（Dirt-Samples）

`sample("bd:3")` と書くと、TidalCycles と同じく `bd` フォルダの 4 番目（0 から、ファイル名の順）のファイルが鳴る。`sample("dirt/sn:1")` のようにサンプル集の名前も書ける。`.wav` で終わるパスは今までどおり使える。TidalCycles の Dirt-Samples（約 230MB。このリポジトリには含めない）は次のコマンドで入れる。

```sh
stater samples install dirt   # または: cargo run --release -p stater -- samples install dirt
stater samples list           # 探すサンプル集の一覧（探す順）
stater samples list dirt      # フォルダとファイル数
```

探す順番は次のとおり：文書の `samples: "./kit", ...`、環境変数 `STATER_SAMPLES`（`:` 区切り）、標準の置き場所（macOS では `~/Library/Application Support/Stater/samples/`。`install` はここに入れる）、SuperCollider に SuperDirt があればその Dirt-Samples。`docs/language.md` §5.3.1 と `examples/dirt.stater` を参照。

## シンセ

`synth.va(...)` はバーチャルアナログのポリシンセの 1 ボイス。オシレーター 2 つ（PolyBLEP。ユニゾン、サブ、ノイズ、シンク、FM、リング）、ZDF のラダー / SVF フィルター、アンプとフィルターのエンベロープ、LFO、それに最初から載っているディレイとリバーブ（非常に長い残響、フリーズ、シマー）。プリセットは音色とエフェクトの組で、`warm_pad` `brass` `pluck` `lead` `bass` `strings` `bell` `sweep` `shimmer_pad` がある。書いた引数がプリセットより優先される。トリガーモードのレーンには `rate:` と `voice` の間に `poly:` `gate:` `mono:` `glide:` を書ける。

`synth.fm(...)` は 4 オペレーターの FM（位相変調）シンセ。アルゴリズム 8 種類、op4 のセルフフィードバック、sine / saw / square のオペレーター、オペレーターごとのエンベロープと強さ、ユニゾン、後段のフィルター、`synth.va` と同じディレイとリバーブ。プリセットは `e_piano` `bell` `fm_bass` `brass` `organ` `marimba` `metal` `kick` `glass_pad` `growl` と、ユニゾンで厚くした `thick_pad` `fat_bass` `wide_lead` `fm_strings`。

```stater
state main {
    lane bass {
        pattern: seq(a1, ~, a1, a2, ~, a1, g1, ~)
        rate: 1/8
        mono: true
        glide: 0.05
        voice { synth.va(preset: bass, cutoff: knob(160, 60..1200, exp)) |> out }
    }
}
```

`docs/language.md` §5.1.3・§8.8・§8.9、`examples/synth.stater`、`examples/fm.stater`（FM の全プリセットめぐり）を参照。

## 短いレーン

レーンの中身はすべて省略できる。`pattern:` の既定は小節の頭で 1 回、`rate:` は `1/16`、`voice` は音名の高さで短く鳴る正弦波（音名のないステップは 440Hz）。`lane ping {}` で小節ごとに 440Hz が 1 回鳴り、`lane arp { pattern: seq(c4, e4, g4) }` で 16 分音符の正弦波のアルペジオになる。項目は順不同で書ける。`docs/language.md` §5.1 を参照。

## 和音とスケール

`c4'm7` のような和音の名前（根音、`'`、和音の種類）は音のリストになる。`seq(c4'm7)` は 1 音ずつ並べて鳴らし、`choice(c4'm7)` はステップごとに 1 音を選ぶ。`<...>` でまとめると同時に鳴らす和音になる（`seq(<a3'm7>, <a2, d3'7>)`）。`scale(a3, minor, octaves: 2)` はスケールの音、`chords("Am7 D7 | Gmaj7")` はコード進行（1 和音で 1 ステップ）。`[e4, g#4]` は音のリスト。`let` で音・リスト・和音に名前を付けてパターンで使える（`let jimihen_code = <[e4, g#4, d5, g5]>` と書いて `seq(jimihen_code, ~)`）。`docs/language.md` §5.2.2 を参照。

リストを作り変える関数：`pick`・`deal`・`shuffle`・`walk`・`rep`・`rev`・`rotate`・`updown`・`stutter`・`interleave`・`transpose`・`oct`・`take`・`drop`（例：`seq(pick(scale(a3, minor), 8))`、`seq(rep(<a3'm7>, 3), rep(~, 5))`）。乱数（これらと `choice`・`prob`）はレーンの `seed:` から作るので、毎回の loop で同じ並びになる。`seed: loop_count` で loop ごとに変わり、`seed: knob(3, 0..99)` でノブを回して並びを聴き比べられる。`docs/language.md` §5.2.3 を参照。

## レーンの再利用（`def lane`）

`def lane 名前(引数 = 既定値, ...) { ... }` でレーン全体（パターン、rate、ボイスの設定、voice）を一度だけ定義し、ステートでは `lane 名前`、`lane 名前(引数: 値)`、`lane レーン名 = 名前(...)` と書いて使う。マクロとして働き、使っているステートを評価したときに、その時点の def の内容で展開される。def を書き換えても、使っているステートを評価するまで音は変わらない（そのステートには「評価後に変更あり」の印が付く）。def の中のノブは全ステートで共有する 1 つのノブ、引数に書いたノブはそのステートだけのもの。パターンも引数で渡せる。`docs/language.md` §4.5 を参照。

## プロジェクト構成

このリポジトリは、言語・サウンドエンジン・エディタをまとめた Cargo workspace である。

```
crates/lcp/           エディタ⇔エンジンのプロトコル（lcp）のメッセージ型。言語に依存しない
crates/stater-core/   言語＋DSP＋ランタイム（ライブラリ。入出力を持たない）
  src/lang/           lexer.rs, parser.rs, ast.rs, outline.rs（トップレベル項目の切り出し）
  src/session.rs      エディタ連携の文書モデル（ブロック単位の解析・部分評価）
  src/dsp/            ユニットジェネレーター群と graph.rs（Pipeline AST → ノードチェーン）
  src/pattern.rs      seq / euclidean / choice / prob のパターンエンジン
  src/transport.rs    ステートインスタンスごとのテンポ／小節／ループの時計
  src/runtime/        Engine 本体（ステート、on 節、遷移、ホットリロードの差分適用）
crates/stater/        `stater` バイナリ（CLI、cpal によるオーディオ出力、notify によるファイル監視、ステータス行、`--serve` の lcp サーバー）
editor/               専用ライブコーディングエディタ lceditor（Tauri + TypeScript）
docs/tutorial.md      チュートリアル（日本語）
docs/language.md      言語仕様書
docs/protocol.md      エディタ⇔エンジンのプロトコル（L1、ライブコマンド、L2〔ノブ、ミュートとソロ〕、L3〔時計、メーター〕を実装済み）
docs/editor.md        エディタの仕様
examples/             .stater のサンプル
```

ルートでの `cargo build` / `cargo run` はエンジンだけが対象。エディタは `./run.sh`、または `editor/` で `npm run tauri dev` を実行する（`editor/README.md` を参照）。

## 仕様書に対する既知の簡略化点（v1）

これはゼロから一気に書き上げた実装であるため、`docs/language.md` の一部の挙動は
意図的に単純化したサブセットとして実装されている：

- **ホットリロードの粒度は3段階ではなく2段階。** 仕様書では、連続的な数値
  パラメータは即座に（約30msで）滑らかに反映され、構造的な変更のみが次の
  ループ境界まで保留される、という3段階のルールを定めている。この実装では、
  アクティブなステートのレーンに対する音声グラフの変更は*すべて*次のループ
  境界まで保留する（クリックノイズは出ないが、単なる数値の微調整であっても
  即座には反映されない）。`on` 節の変更のみ、仕様書どおりのより速い
  小節単位の反映経路を持つ。真にその場でパラメータをランプさせる実装には、
  すべてのユニットジェネレーターが実行中でも書き換え可能なパラメータ
  インターフェースを持つ必要があり、今回のスコープ外とした。なお、編集され
  たステート内でも変更のなかったレーンは構造的な差分検出によって判別され、
  再構築*されない*ため、そのオシレーターの位相・フィルターの状態・発音中の
  ボイスは、隣接する別レーンへの編集の影響を受けずに継続する。
- **`goto` のテール挙動は近似的な実装。** 仕様書によれば、ハードスイッチの
  `goto` は新規トリガーを止めつつ、鳴っている音は自然にリリースして消える
  べきとされる。これは実装済み（トリガー駆動レーンは新しいボイスのスケジュ
  ールを停止し、連続モードのレーンは即座にミュートされ、既存のボイスは
  エンベロープ／サンプルのテールを鳴らし切る）だが、セーフティ上限を設けて
  いる（最低 8 秒。リバーブの残響が鳴っている間は延ばし、最長 5 分）。
- **進行中のクロスフェードへの割り込み**（新たな遷移によって上書きすること）
  は未実装。新しい遷移リクエストはキューに入り、現在進行中のクロスフェード
  が完了した時点で適用される。
- **`fx.reverb` / `fx.chorus`** は、参照実装と厳密にチューニング比較していない、
  コンパクトな自作実装である（4コム+2オールパスのSchroeder型リバーブ、
  単一の変調ディレイラインによるコーラス）。
