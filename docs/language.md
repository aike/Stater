# Stater 言語仕様書 (v0.1 Draft)

## 0. 概要

Stater は、ジェネラティブ音楽のライブコーディングのために設計されたステート指向プログラミング言語である。

- **ライブコーディング**: プログラムを実行し音楽を鳴らしたまま、ソースコードを編集・保存すると、コンパイルやプロセス再起動なしに変更が反映される。
- **ステート指向**: プログラムの中心概念は「ステート (state)」である。ステートとは、ある音の組み合わせ（複数の音源・パターン）が繰り返し鳴り続ける状態を指す。ステートには一意な名前を付ける。
- **単一のグローバル状態機械**: 曲全体が 1 つの有限状態機械としてモデル化される。ある時点でアクティブなステートは（クロスフェード中を除き）常に 1 つであり、そのステートが持つドラム・ベース・リードなどの「レーン (lane)」が同時に鳴ることで 1 つの音楽的テクスチャを構成する。ステートは条件を満たすと他のステートへ遷移する。
- **遷移の柔軟性**: 遷移はステート内に宣言的条件として記述するのがデフォルトの挙動だが、ライブコーディング中に明示的なコマンド（ライブコマンド）を実行して上書き・強制発火することもできる。ライブコマンドはソースファイルには書かず、エディタなどのホストから 1 行ずつ実行する。
- **サウンドエンジン内蔵**: オシレーター・フィルター・EG (エンベロープジェネレーター)・FX・WAV サンプル再生 (ワンショット / ループ) を標準搭載する。

本書は Stater 言語の構文・意味論・標準ライブラリを定義する。実装 (Rust) はこの仕様に基づいて別途行う。

---

## 1. 設計思想

1. **状態こそが音楽の単位である。** 「今どんな音が鳴っているか」を、命令の履歴ではなく「現在どのステートにいるか」として捉える。これにより、ライブコーディング中の再入や巻き戻し（＝あるステートへの回帰）が自然にモデル化できる。
2. **宣言的な遷移条件と、演奏者によるリアルタイム介入の両立。** 通常は各ステートに書かれた条件（ループ回数・経過時間・確率など）に従って音楽が自律的に展開していく。しかし演奏者はライブコーディング中いつでもライブコマンドを実行して遷移を強制できる。
3. **クリックノイズのない編集。** ライブコーディングの本質は「聞きながら書き換える」ことにある。数値パラメータの微調整は即座に（かつ滑らかに）反映され、構造的な変更（レーンの追加削除、パターンの変更など）はループの境界で切り替わることで、リズムの破綻やノイズを避ける。
4. **宣言と実行の分離。** ソースファイルは基本的に「今この瞬間どうなっているべきか」を記述する宣言の集合である。「今すぐこれを実行せよ」という一度きりの指示（ライブコマンド）はソースファイルに書かず、ホスト（エディタの 1 行実行フィールドなど）から送る。ファイルを保存・リロードしても指示が再発火することはなく、ファイルは常に宣言だけを表す。
5. **小さく組み合わせ可能な信号グラフ。** オシレーター・フィルター・EG・FX はすべて「ユニットジェネレーター」であり、パイプ演算子 `|>` で自由に接続してシグナルグラフを構築する。

---

## 2. コアコンセプト

### 2.1 State (ステート)

ステートは一意な名前を持つ音楽的な「状態」であり、以下を含む：

- `tempo`（省略可、グローバル既定値を上書き）
- `loop_bars`（このステートの 1 ループが何小節か。遷移の量子化やループ回数のカウントに使う）
- 1 つ以上の `lane`（同時に鳴る音のパート）
- 0 個以上の `on` 節（自動遷移の宣言的条件）

```stater
state intro {
    tempo: 120
    loop_bars: 4

    lane pad {
        osc.saw(freq: 220, detune: 0.1)
            |> filter.lowpass(cutoff: 900, q: 0.3)
            |> gain(0.3)
            |> out
    }

    on loop_count >= 4 => goto(build)
}
```

### 2.2 Lane (レーン)

レーンはステート内の 1 つの音のパートである。2 種類のレーンがある：

- **連続モード**: 常時鳴り続ける信号グラフ（ドローン、パッドなど）。レーン本体が直接シグナルグラフのパイプラインになる。
- **トリガーモード**: `pattern` によって駆動されるステップシーケンス。各アクティブなステップごとに `voice` ブロックの信号グラフが 1 回トリガーされる（パーカッション、ベースラインなど）。

```stater
lane kick {
    pattern: euclidean(4, 16)
    rate: 1/16
    voice {
        osc.sine(freq: 60)
            |> eg.perc(decay: 0.15)
            |> gain(0.9)
            |> out
    }
}
```

### 2.3 Transition (遷移)

遷移は Stater の中核機能であり、できるだけシンプルに書けることを最優先する。遷移を起こす方法は次の 2 つの関数のみである。第 2 引数は省略可能で、省略時は言語が定めるデフォルト値が使われる。

| 関数 | 意味 | 第2引数 | デフォルト |
|---|---|---|---|
| `goto(state)` / `goto(state, timing)` | ハードスイッチ | `timing`: `loop_end` \| `bar` \| `immediate` | `loop_end` |
| `fadeto(state)` / `fadeto(state, time)` | クロスフェード | `time`: 時間リテラル（例: `4bars`, `2s`） | `4bars` |

```stater
goto(drop)                 // 次のループの終わりでハードスイッチ（デフォルト）
goto(drop, bar)             // 次の小節の頭でハードスイッチ
goto(drop, immediate)       // 即座にハードスイッチ
fadeto(drop)                 // 次の小節の頭から4小節かけてクロスフェード（デフォルト）
fadeto(drop, 8bars)          // 次の小節の頭から8小節かけてクロスフェード
```

- **`goto`（ハードスイッチ）**: `timing` で指定したタイミングで、旧ステートは新しいノートのトリガーを止め、鳴っている音は自然にリリースして消える（ハードカットしない）。新ステートは同タイミングでフレッシュなインスタンスとして開始する。
- **`fadeto`（クロスフェード）**: 次の小節の頭で自動的にクロスフェードを開始し（開始タイミングは固定で調整不可）、`time` で指定した時間をかけて旧ステートの音量が下がり、新ステートの音量が上がる（等パワークロスフェード）。フェード中は両方のステートが独立したトランスポート（テンポ・ループ位置）で並行して鳴る。フェード完了後、旧ステートのインスタンスは破棄される。

### 2.4 タイムモデル

- グローバル既定 `tempo`（BPM）をファイル冒頭で宣言できる。各ステートは `tempo` を上書きできる。
- 拍子は 4/4 固定とする（v1 スコープ、将来拡張で可変拍子を検討）。
- `loop_bars` がそのステートの 1 ループの長さを小節数で定義する。`loop_count` はステートに入ってから何回ループを完了したかを表す（0-indexed）。
- レーン内の `pattern` はそれ自体の長さ（ステップ数 × `rate`）を持ち、`loop_bars` に対して短ければ繰り返され、長ければループ境界で打ち切られる。

### 2.5 ライブコマンド

宣言（`state` 定義など）とは別に、「今すぐ実行する一度きりの指示」をライブコマンドと呼ぶ。ライブコマンドはソースファイルには書かず、エディタの 1 行実行フィールドなどのホストから、ソースとは独立に 1 行ずつ実行する。

```text
fadeto(build, 8bars)
```

セマンティクスは §7.3 で定義する。

---

## 3. 字句構造

### 3.1 コメント

```stater
// 行コメント
/* ブロック
   コメント */
```

### 3.2 識別子・キーワード

識別子: `[a-zA-Z_][a-zA-Z0-9_]*`

予約語:

```
state lane pattern voice bus fn def let entry tempo loop_bars
poly mono glide gate
on goto fadeto loop_end bar immediate
send out master true false and or not import
```

### 3.3 リテラル

| 種類 | 例 | 説明 |
|---|---|---|
| 整数 | `4`, `16` | |
| 浮動小数 | `0.3`, `120.0` | |
| 時間 | `4bars`, `2beats`, `500ms`, `1.5s`, `8steps` | 数値 + 単位。遷移の量子化やタイミング指定に使う |
| 分数（レート） | `1/16`, `1/8`, `1/4` | `pattern` の `rate` に使う。1小節に対する比率 |
| ピッチ | `c4`, `eb3`, `fs2`, `g#4` | 音名 + オクターブ。`#`/`s`=シャープ、`b`=フラット |
| MIDI ノート | `n60`, `n67` | MIDI ノート番号直接指定 |
| 和音の名前 | `c4'm7`, `f3'maj`, `bb2'7#9` | 根音（ピッチ）`'` 和音の種類。音のリストになる（§5.2.2） |
| 文字列 | `"samples/kick.wav"` | サンプルファイルパスなどに使用 |
| 真偽値 | `true`, `false` | |
| レスト / ミュート | `~` | パターン中の休符 |
| ヒット | `x` | パターン中の（ピッチを持たない）トリガー |

### 3.4 演算子

| 演算子 | 意味 |
|---|---|
| `\|>` | パイプ接続（信号グラフ / パターン変換） |
| `=>` | 遷移アクション（`on 条件 => goto(...)`） |
| `:` | キー: 値 |
| `==` `!=` `>` `<` `>=` `<=` | 比較 |
| `and` `or` `not` | 論理演算 |
| `+` `-` `*` `/` | 算術演算（パラメータ式に使用可） |
| `%` | 余り（負にならない）。`seed: loop_count % 4` など。信号のパラメータには使えない |
| `.` | メンバアクセス（例: `note.hz`） |

---

## 4. プログラム構造

Stater ファイルはトップレベル宣言の並びである。

```ebnf
program        := top_level_item*

top_level_item := tempo_decl
                 | entry_decl
                 | samples_decl
                 | state_decl
                 | bus_decl
                 | fn_decl
                 | let_decl
                 | live_command

tempo_decl     := "tempo" ":" number
entry_decl     := "entry" ":" identifier
samples_decl   := "samples" ":" string ("," string)*
let_decl       := "let" identifier "=" expr
live_command   := "!" statement
```

### 4.1 `entry` 宣言

エンジン起動時に最初にアクティブになるステートを指定する。省略時はファイル中最初に定義された `state` が使われる。`entry` はライブリロード時には「初回起動時のみ」有効で、リロードのたびに再度そのステートへ強制的に戻すものではない（それをしたい場合は §7.3 のライブコマンド `goto(...)` を実行する）。

```stater
entry: intro
```

### 4.1.1 `samples` 宣言（サンプルを探すフォルダ）

`sample("bd:3")` のような名前で書いたサンプルを探すフォルダを足す（§5.3.1）。文書のフォルダからの相対パスか絶対パス、`~/` も使える。複数書いてよく、上に書いたものが先に探される。

```stater
samples: "./kit", "~/Music/my-samples"
```

書いたフォルダは「サンプル集」として扱う（中に `bd/` `sn/` などのフォルダが並ぶ。サンプル集の名前はフォルダ名）。変えて評価すると、サンプルを使うレーンをループの終わりに作り直す。

### 4.2 `let` 宣言（グローバル定数）

```stater
let base_freq = 55
let jimihen_code = <[e4, g#4, d5, g5]>   // 和音（パターンで使える。§5.2.2）
let riff = [e4, g4, a4]                  // 音のリスト（同上）
```

音・音のリスト（`[...]`、`c4'm7`、`scale(...)`）・和音（`<...>`）の `let` は、パターンの中で名前で使える（§5.2.2）。それ以外の `let` はノードの引数などの式で使う。

### 4.3 `fn` 宣言（再利用可能な信号グラフ / パターン断片）

信号グラフの一部やパターンをパラメータ化した関数として定義し、複数のレーンから再利用できる。

```stater
fn pluck(freq, decay) {
    osc.triangle(freq: freq)
        |> eg.perc(decay: decay)
}

lane arp {
    pattern: seq(c4, e4, g4, c5)
    rate: 1/16
    voice {
        pluck(freq: note.hz, decay: 0.1)
            |> gain(0.5)
            |> out
    }
}
```

`fn` はステートメントの並びを持つ純粋な信号グラフ断片であり、副作用（外部状態の変更）は持たない。

### 4.4 `bus` 宣言（共有 FX センド）

複数のレーンから送り込める共有エフェクトバスを定義する。

```stater
bus reverb {
    fx.reverb(size: 0.8, damp: 0.4, mix: 1.0)
        |> out
}

lane pad {
    osc.saw(freq: 220)
        |> gain(0.3)
        |> send(reverb, 0.4)
        |> out
}
```

`bus` はグローバルに定義され、どのステートのどのレーンからでも `send(バス名, 送り量)` で参照できる。ステートが切り替わってもバス自体（とその中の FX の内部状態、例えばリバーブのテール）は破棄されない。

### 4.5 `def lane` 宣言（レーンのひな形）

レーン全体（`pattern`・`rate`・ボイスの設定・`voice`、または連続モードのパイプライン）をステートの外で定義し、複数のステートで使う。マクロとして働き、**それを使うステートを評価したときに、その時点の文書の `def` で展開される**。

```ebnf
def_decl   := "def" "lane" identifier ("(" def_param ("," def_param)* ")")? "{" lane_body "}"
def_param  := identifier ("=" def_value)?
def_args   := "(" identifier ":" def_value ("," identifier ":" def_value)* ")"
def_value  := pattern_expr | expr        // seq(...) などで始まればパターン、それ以外は式
```

```stater
def lane bassline(notes = seq(a1, ~, a1, a2, ~, a1, g1, ~), step = 1/8, cutoff = 160) {
    pattern: notes
    rate: step
    mono: true
    voice { synth.va(preset: bass, cutoff: cutoff, res: knob(0.35)) |> out }
}

state groove {
    lane bassline                                   // レーン名は bassline。引数は既定値
}
state drop {
    lane bass = bassline(notes: seq(e1, ~, e1, e2), cutoff: knob(400, 60..1200, exp))
    lane sub  = bassline(cutoff: 90)                // 同じ def を別の名前でもう 1 つ
}
```

- ステートでの書き方は 2 通り。`lane 名前` / `lane 名前(...)` ならレーン名は def の名前、`lane レーン名 = 名前(...)` なら自分で付けた名前になる。`{ }` を書いたレーンは、今までどおりそのステートだけのレーン。
- 引数は名前付きで渡し、渡さなかったものは既定値になる。既定値のない引数は必ず渡す。
- 引数は、本体の式の中（`cutoff: cutoff`、`note.hz * ratio` など）と、レーンの設定（`pattern:` `rate:` `poly:` `mono:` `glide:` `gate:`）に書ける。`pattern:` には `seq(...)` などのパターンを、`rate:` には `1/16` などを渡す。パターンを渡した引数は式の中では使えない。
- 展開は構文を読んだ後に行う（文字の置き換えではない）ので、引数の中の `,` や括弧で書き方が壊れることはない。

**評価と反映のタイミング**

- `def` を書き換えても、それだけでは音は変わらない。使っているステートを評価したときに、そのステートだけが新しい内容になる（鳴っているステートなら、ループの終わりで切り替わる。§7.2）。本番中に `def` を直し、ステートごとに試しながら広げられる。
- `def` だけを評価（⌘↵）したときは、構文の確認だけで音は変わらない。エディタのログに、それを使っているステートが出る。
- `def` を書き換えると、それを使っていて評価し直していないステートに「評価後に変更あり」の印が付く。

**ノブ**

- `def` の中に書いた `knob(...)` は、展開した全部のステートで共有する 1 つのノブ（ID は `def名.…`）。回すとすぐ、どのステートの音にも効く。
- 呼ぶ側の引数に書いた `knob(...)` は、そのステートだけのノブ（ID は `ステート.レーン.引数名`）。
- `beat(...)` とメーターも同じ。

**`fn` との違い**

| | 変更が届く範囲 | 使いどころ |
|---|---|---|
| `fn` | 評価すると、使っている全ステートにループの終わりで反映 | 音色の部品（パイプラインの一部） |
| `def lane` | それを使うステートを評価したときだけ反映 | レーン全体のひな形 |

**エラー**：存在しない `def`、知らない引数名、足りない引数、型の合わない引数（`rate:` に数値を渡すなど）は、呼び出し側の `lane ...` に波線が付く。`def` 自体に構文エラーがあれば、それを使うステートは評価できない。展開した後のエラー（エンジンの検証）は「state 'x' lane 'y' (def lane 'z')」のように def の名前を添えて知らせる。

同じ def を同じ引数で使うレーンをステートをまたいで鳴らし続ける（作り直さない）最適化は、将来検討する（§10）。

---

## 5. State 定義

```ebnf
state_decl   := "state" identifier "{" state_body "}"
state_body   := (tempo_stmt | loop_bars_stmt | lane_decl | on_clause)*

tempo_stmt      := "tempo" ":" number
loop_bars_stmt  := "loop_bars" ":" integer
```

### 5.1 レーン宣言

```ebnf
lane_decl     := "lane" identifier "{" lane_body "}"
               | "lane" identifier ("=" identifier)? def_args?     // def lane の呼び出し（§4.5）
lane_body     := continuous_graph | triggered_body

continuous_graph := pipeline

triggered_body := (pattern_stmt | rate_stmt | voice_opt | voice_block)*   // 順不同、それぞれ 1 回まで、すべて省略可
pattern_stmt    := "pattern" ":" pattern_expr
rate_stmt       := "rate" ":" rate_literal
voice_opt       := "poly" ":" integer | "mono" ":" ("true" | "false")
                 | "glide" ":" (number | time_literal) | "gate" ":" number
voice_block     := "voice" "{" pipeline "}"

pipeline        := node_expr ("|>" node_expr)*
node_expr       := identifier ("." identifier)? "(" arg_list? ")"
arg_list        := arg ("," arg)*
arg             := identifier ":" expr
```

レーンの本体が `pattern:` `rate:` `voice { ... }` かボイスの設定（§5.1.3）だけでできていれば（空でもよい）トリガーモード、それ以外はパイプライン（連続モード）。トリガーモードの項目は順不同で、すべて省略できる。省略したときの既定：

| 項目 | 既定 |
|---|---|
| `pattern:` | 小節の頭で 1 回（`rate` から 1 小節のステップ数を決め、`euclidean(1, ステップ数)` にする） |
| `rate:` | `1/16` |
| `voice` | 正弦波：`osc.sine(freq: note.hz) \|> eg.perc(decay: 0.2) \|> gain(0.3) \|> out`。音名のあるステップはその高さ、`x` など音名のないステップは A4（440Hz） |

```stater
lane ping {}                               // 小節の頭で 440Hz を 1 回
lane arp { pattern: seq(c4, e4, g4, e4) }  // 16 分音符で正弦波のアルペジオ
```

#### 5.1.1 連続モードの例

```stater
lane drone {
    osc.sine(freq: 55)
        |> filter.lowpass(cutoff: lfo.sine(rate: 1/8, min: 200, max: 1200))
        |> gain(0.25)
        |> out
}
```

#### 5.1.2 トリガーモードの例

```stater
lane bass {
    pattern: seq(c2, c2, eb2, ~, f2, ~, g2, ~)
    rate: 1/8
    voice {
        osc.saw(freq: note.hz)
            |> filter.lowpass(cutoff: 800, q: 0.6)
            |> eg.adsr(a: 0.005, d: 0.08, s: 0.4, r: 0.1)
            |> gain(0.6)
            |> out
    }
}
```

#### 5.1.3 ボイスの管理（`poly` / `mono` / `glide` / `gate` / `seed`）

トリガーモードのレーンには、ボイスの鳴らし方を書ける（順不同、すべて省略可）。

| 設定 | 既定 | 説明 |
|---|---|---|
| `poly: N` | 16 | 同時に鳴らすボイスの数（1〜64）。超えたら一番古いボイスを短いフェード（6ms）で止める |
| `gate: x` | 1.0 | 1 ステップのうち鍵盤を押している割合。`eg.adsr` と `synth.va` は、ここでリリースに入る。1 より大きくすると次のステップの音と重なる（最大 16） |
| `mono: true` | false | 1 音ずつ鳴らす。前の音を押している間に次の音が来たら、同じボイスに音の高さだけ渡す（レガート。エンベロープは最初からやり直さない）。前の音を離した後なら新しいボイスで鳴らし、前のボイスは止める |
| `glide: 秒` | 0 | `mono` のとき、前の音の高さから滑らかに移る時間。`0.08` や `80ms` |
| `seed: 式` | 0 | パターンの乱数の種（`choice`・`prob`・`pick` など）。§5.2.3 |

レガートとグライドを受け取るのは `synth.va`（§8.8）だけ。ほかのノードだけのボイスでは、`mono` は「新しい音で前の音を止める」だけになる。

```stater
lane bass {
    pattern: seq(a1, ~, a1, a2, ~, a1, g1, ~)
    rate: 1/8
    mono: true
    glide: 0.05
    gate: 0.9
    voice { synth.va(preset: bass) |> out }
}
```

和音は `<c4'm7>` のように書く（§5.2.2）。`gate` を 1 より大きくしてステップの音を重ねても和音になる。

`voice` ブロック内では、暗黙変数 `note`（ピッチが乗ったステップの場合。`note.hz`, `note.midi` でアクセス）および `vel`（ヒット/確率パターンで振幅を持つ場合。0.0〜1.0）が参照できる。休符 (`~`) のステップでは `voice` はトリガーされない。

### 5.2 パターン式

```ebnf
pattern_expr := "seq" "(" pattern_item ("," pattern_item)* ")"
              | "euclidean" "(" int "," int ("," int)? ")"   // hits, steps, rotate
              | "choice" "(" pattern_item ("," pattern_item)* ")"
              | "chords" "(" string ("," "octave" ":" int)? ")"
              | "prob" "(" number "," pattern_expr ")"
              | "beat" "(" string ("," "name" ":" ident)? ")"

pattern_token := pitch | midi_note | "x" | "~" | number
pattern_item  := pattern_token | note_list | chord
note_list     := chord_name | "scale" "(" pitch "," ident ("," "octaves" ":" int)? ")"   // 1 音ずつ並ぶ
chord         := "<" (pitch | midi_note | note_list) ("," (pitch | midi_note | note_list))* ">"  // 同時に鳴らす
chord_name    := pitch "'" quality                                                    // c4'm7
```

| 関数 | 説明 |
|---|---|
| `seq(a, b, c, ...)` | トークンを順番に並べたパターン |
| `euclidean(hits, steps, rotate?)` | ビェルシュコフ／euclidean リズム。`hits` 個のヒットを `steps` ステップに均等分散する（`x`/`~` の 2 値パターンを生成）。 |
| `choice(a, b, c, ...)` | 各ステップでランダムに 1 つ選択（レーンの `seed` に従う。§5.2.3） |
| `prob(p, pattern)` | 内側のパターンの各ヒットを確率 `p` で間引く |
| `beat("x.x. x.xX")` | ステップを 1 文字ずつ書いたパターン。エディタではボタンの列として表示される（§5.2.1） |
| `chords("Am7 D7 Gmaj7")` | コード進行。1 和音で 1 ステップ（§5.2.2） |

#### 5.2.1 `beat`：ボタンで編集するステップ列

```stater
lane hat {
    pattern: beat("x.x. x.xX x.x. xxxX")
    rate: 1/16
    voice { osc.noise() |> eg.perc(decay: 0.04) |> out }
}
```

| 文字 | 意味 |
|---|---|
| `x` | 打つ（強さ 0.7） |
| `X` | アクセント（強さ 1.0） |
| `.` `~` | 休み（エディタが書き戻すときは `.`） |
| 空白、`|` | 区切り（見やすくするため。ステップには数えない） |

- ステップ数は、区切りを除いた文字数。長さと `loop_bars` の関係は、ほかのパターンと同じ。
- **強さは自動で掛かる**：`voice` が `vel` を使っていなければ、ボイスの出力（`send` を含む）に強さを掛ける。`vel` を使っていれば、掛けずに `vel` で渡す（使い方は `voice` に任せる）。
- エディタ（lceditor）では TR-606 のようなボタンの列になる。クリックでオン／オフ、Shift+クリックでアクセント、ドラッグでまとめて塗る。押すとテキストの 1 文字が書き換わる。
- **ボタンの操作は、評価しなくても次のステップから鳴り方が変わる**。テキストで同じ長さのまま書き換えて評価した場合も、構造の変更にはならず、すぐ反映する。ステップ数を変えたときは構造の変更（ループの終わりで反映。§7.2）。
- ID は `<ステート>.<レーン>.pattern`。`name:` を付けると `<ステート>.<名前>`。`prob(0.8, beat("..."))` のように組み合わせてもよい。
- `seq` との違い：`seq` は音程や数値も並べられるが、ボタンにはならない。オン／オフだけのリズムは `beat` で書く。

#### 5.2.2 和音とスケール

和音の名前とスケールは**音のリスト**になる。パターンの中では 1 音ずつ並ぶ。同時に鳴らすときは `<...>` でまとめる。

```stater
pattern: seq(c4'm7)                         // = seq(c4, eb4, g4, bb4)：アルペジオ
pattern: choice(a3'm7, c5)                  // a3'm7 の 4 音と c5 から毎回 1 つ
pattern: choice(scale(a3, minor))           // A ナチュラルマイナーの 7 音から毎回 1 つ
pattern: seq(<a3'm7>, ~, <d3'7>, ~)          // 1 ステップで 4 音を同時に
pattern: seq(<a2, a3'm7>, <c4, e4, g4>)     // ベースを足す・音を並べて和音にする
pattern: choice(<a3'm7>, <d3'7>, <e3'7>)    // 和音ごとランダム
pattern: chords("Am7 D7 | Gmaj7 ~", octave: 3)
```

| 書き方 | 意味 |
|---|---|
| `c4'm7` | 根音 `c4` からの和音の音（低い順）。根音はピッチの書き方（`eb3`、`fs2`） |
| `scale(a3, minor)` | `a3` から 1 オクターブ分のスケールの音（上の根音は含まない）。`octaves: 2` で 2 オクターブ（1〜8） |
| `<...>` | 中の音・和音の名前・`scale()` をまとめた 1 つの和音。低い順に並べ、同じ音は 1 つにする。16 音まで |
| `chords("...")` | 空白で区切ったコードネームの列。1 和音で 1 ステップ（それぞれ `<...>` と同じ）。`~` は休み、`|` は読み飛ばす |

**和音の種類**（`'` の後ろ）：

| 名前 | 音（根音からの半音） | 名前 | 音 |
|---|---|---|---|
| `maj` | 0 4 7 | `m` | 0 3 7 |
| `dim` | 0 3 6 | `aug` | 0 4 8 |
| `sus2` | 0 2 7 | `sus4` | 0 5 7 |
| `5` | 0 7 | `6` | 0 4 7 9 |
| `m6` | 0 3 7 9 | `69` | 0 4 7 9 14 |
| `7` | 0 4 7 10 | `maj7` | 0 4 7 11 |
| `m7` | 0 3 7 10 | `mmaj7` | 0 3 7 11 |
| `dim7` | 0 3 6 9 | `m7b5` | 0 3 6 10 |
| `aug7` | 0 4 8 10 | `7sus4` | 0 5 7 10 |
| `add9` | 0 4 7 14 | `madd9` | 0 3 7 14 |
| `9` | 0 4 7 10 14 | `maj9` | 0 4 7 11 14 |
| `m9` | 0 3 7 10 14 | `7b9` | 0 4 7 10 13 |
| `7#9` | 0 4 7 10 15 | `11` | 0 4 7 10 14 17 |
| `m11` | 0 3 7 10 14 17 | `13` | 0 4 7 10 14 21 |
| `maj13` | 0 4 7 11 14 21 | `m13` | 0 3 7 10 14 21 |

- メジャーは `c4'maj`（`c4'` だけでは書けない）。知らない名前はエラーになり、近い名前があれば示す。
- **スケール**：`major`（`ionian`）、`minor`（`natural_minor`、`aeolian`）、`harmonic_minor`、`melodic_minor`、`dorian`、`phrygian`、`lydian`、`mixolydian`、`locrian`、`major_pentatonic`、`minor_pentatonic`、`blues`、`whole_tone`、`chromatic`。
- **`chords()` の文字列**：根音は大文字（`C` 〜 `B`）、シャープは `#`、フラットは `b`（`F#m7`、`Bbmaj7`）。種類を書かなければメジャー（`C`）。根音は `octave:`（省略すると 3）のオクターブに置く。分数コード（`C/E`）はまだ書けない。
- **鳴らし方**：和音の音ごとにボイスを 1 つずつ同時に鳴らす（`note` はそれぞれの音）。`poly` を超えたら古いボイスから止める。`mono` のレーンでは一番高い音だけを鳴らす（警告が出る）。
- `meter.keys()` は、和音の音すべてに点を付け、すべて光らせる。
- `def lane` のパターンの引数にも使える（`chords(...)` もパターンとして渡せる）。

**リストと `let`**：`[...]` は音のリストで、和音の名前と同じく 1 音ずつ並ぶ。`<...>` でまとめると和音になる。`let` で名前を付ければ、パターンの中で名前で使える。

```stater
let jimihen_code = <[e4, g#4, d5, g5]>    // 和音
let riff = [e4, g4, a4]                   // リスト
let am = a3'm7                            // リスト（和音の名前）

pattern: seq(jimihen_code, ~, ~, ~)       // 和音で鳴る
pattern: seq(riff, ~)                     // e4 g4 a4 ~
pattern: seq(<e2, am>, <[e2], jimihen_code>)   // 名前を <...> に入れると、全部まとめて 1 つの和音
pattern: choice(riff, jimihen_code)       // riff の 3 音と、和音 1 つから選ぶ
```

- `[...]` と `<...>` の中に書けるのは、音（`e4`、`g#4`、`n60`）、和音の名前、`scale()`、`[...]`、`let` の名前だけ。`<...>` の中に `<...>` は書けない（音を並べる）。
- 音でない値（`"foo"` や数値）の `let` をパターンで使うとエラー。知らない名前もエラー（その名前の位置に出る）。
- **`let` を書き換えたとき**：`def lane` と同じく、使っているステートを評価したときに、その時点の値で鳴る。`let` を使っているステートには、`let` を書き換えると「評価後に変更あり」の印が付き、ステートを評価すると `let` も一緒に評価する。

#### 5.2.3 リストの関数と乱数の種 `seed`

`seq(...)`・`choice(...)`・`[...]`・`<...>`・`let` の中では、リストを作り変える関数が使える。関数の結果もリストなので、入れ子にできる。

```stater
pattern: seq(pick(scale(a3, minor), 8))          // スケールから 8 音（被りあり）
pattern: seq(deal(a3'm9, 3), ~)                  // 和音の音から 3 音（被りなし）
pattern: seq(shuffle([c4, e4, g4, ~]))           // 並べ替え（休みも入る）
pattern: seq(rep(<a3'm7>, 3), rep(~, 5))         // 和音を 3 回、休みを 5 回
pattern: seq(updown(c4'maj7))                    // c4 e4 g4 b4 g4 e4
pattern: seq(<deal(scale(d3, dorian), 3)>)       // スケールから選んだ 3 音の和音
let mel = take(walk(scale(e3, blues, octaves: 2), 16), 12)
```

| 関数 | 結果 |
|---|---|
| `pick(list, n)` | ランダムに n 個（被りあり） |
| `deal(list, n)` | ランダムに n 個（被りなし。n はリストの長さまで） |
| `shuffle(list)` | 並べ替え |
| `walk(list, n)` | リストの中を、毎回となりへ動きながら n 個（端では折り返す）。スケールを渡すと旋律らしくなる |
| `rep(x, n)` | x（音・和音・休み・リスト）を n 回並べる |
| `rev(list)` | 逆順 |
| `rotate(list, n)` | 左へ n 個ずらす（負なら右へ） |
| `updown(list)` | 上がって下がる（端の音は繰り返さない） |
| `stutter(list, n)` | 各要素を n 回ずつ |
| `interleave(a, b)` | 交互に並べる（長い方の残りは後ろに） |
| `transpose(list, n)` | n 半音移す（和音も。休みはそのまま） |
| `oct(list, n)` | n オクターブ移す |
| `take(list, n)` / `drop(list, n)` | 先頭の n 個 / 先頭の n 個を除いたもの |

- **結合**は関数を使わず `[a, b]` と並べるだけ（`[...]` の中のリストは展開される）。
- **リストに入るもの**：音、和音 `<...>`、休み `~`、ヒット `x`、数（強さ）、リスト、関数。`<...>` の中には音になるものだけ（休みなどはエラー）。
- `n` は整数の数字で書く（`rep(c4, 3)`、`transpose(riff, -12)`）。

**乱数の種 `seed`**：レーンの乱数（`pick`・`deal`・`shuffle`・`walk`、それに `choice`・`prob`）は、レーンの名前と `seed:` の値から作る。loop の頭ごとに作り直すので、`seed` が同じなら毎回の loop で同じ並びになる。評価し直しても、起動し直しても同じ。

```stater
lane lead {
    pattern: seq(pick(scale(a3, minor), 8))
    rate: 1/8
    seed: 3                  // 省略すると 0。数を変えると別の並び
    // seed: loop_count      // loop ごとに違う並び
    // seed: loop_count % 4  // 4 通りの並びを順に繰り返す
    // seed: knob(3, 0..99)  // ノブを回して並びを聴き比べる（次の loop から）
    voice { synth.va(preset: pluck) |> out }
}
```

- `seed` の式では `loop_count`（そのステートで完了した loop の数）と `knob()` が使える。値は loop の頭で読む（整数に丸める）。
- ステートに入り直すと `loop_count` は 0 に戻るので、`seed: loop_count` でも 1 回目の loop はいつも同じ並び。
- パターンの長さが loop のステップ数で割り切れないときは、パターンは loop をまたいで続く（今までどおり）。乱数は loop の頭で作り直す。
- `voice` の中の乱数（ノードの引数など）は `seed` に従わない。

### 5.3 サンプル再生

`sample(...)` はユニットジェネレーターの一種で、`voice` 内でも連続モードのレーン内でも使える。

```ebnf
sample_node := "sample" "(" string ("," sample_arg)* ")"
sample_arg  := "mode" ":" ("oneshot" | "loop")
             | "sync" ":" bool
             | "gain" ":" expr
             | "rate" ":" expr
```

```stater
// ワンショット（パーカッション用）
lane clap {
    pattern: seq(~, ~, x, ~, ~, ~, x, ~)
    rate: 1/8
    voice {
        sample("samples/claps/clap01.wav", mode: oneshot, gain: 0.8)
            |> out
    }
}

// ループ再生（テンポ同期）
lane texture {
    sample("samples/loops/pad_texture.wav", mode: loop, sync: true, gain: 0.5)
        |> filter.lowpass(cutoff: 3000)
        |> out
}
```

- `mode: oneshot` はトリガーされるたびにサンプルを最初から 1 回再生する（発音中に再トリガーされた場合は多重発音、ポリフォニー数の上限はエンジン実装依存）。
- `mode: loop` はサンプルをループ再生する。`sync: true` の場合、サンプルの長さを現在のステートの `loop_bars` の長さに合わせて再生速度を補正し、ループの先頭をステートのループ境界に同期させる。`sync: false`（既定）の場合、サンプル本来の速度で自由に（トランスポートと非同期に）ループする。

#### 5.3.1 サンプルの指定：パスと名前

`sample(...)` の文字列は 2 通りに読む。

- **パス**：`.wav` で終わるか、`/` `./` `../` `~` で始まるもの。文書のフォルダからの相対パス（例：`"samples/claps/clap01.wav"`）。
- **名前**：`フォルダ[:番号]` か `サンプル集/フォルダ[:番号]`（TidalCycles と同じ書き方）。

```stater
voice { sample("bd:3") |> out }        // 探索パスの bd フォルダの 4 番目（0 から数える）
voice { sample("dirt/sn:1") |> out }   // サンプル集 dirt の sn フォルダ
voice { sample("hh") |> out }          // 番号を省略すると 0
```

- フォルダの中の `.wav` をファイル名の順に並べて、0 から番号を付ける。番号がファイル数以上なら、ファイル数で割った余りを使う（`bd:24` は 24 個なら `bd:0`）。
- **探索パス**（上が優先。同じ名前のフォルダは先に見つかったものを使う）：
  1. 文書の `samples:`（§4.1.1）
  2. 環境変数 `STATER_SAMPLES`（`:` 区切り。Windows は `;`）。マシンごとの置き場所（外付けドライブなど）に使う
  3. 標準の置き場所の下の各フォルダ：macOS は `~/Library/Application Support/Stater/samples/`、Linux は `~/.local/share/stater/samples/`、Windows は `%APPDATA%\Stater\samples\`（環境変数 `STATER_SAMPLES_HOME` で変えられる）。`stater samples install` はここに入れる
  4. SuperDirt の Dirt-Samples（SuperCollider で SuperDirt を入れてあれば。サンプル集の名前は `dirt`）
- 見つからないとき、エディタは文字列に波線を引いて理由を出す（例：`no sample folder 'bdd' (did you mean 'bd'?)`）。その音は無音になる。

**Dirt-Samples を入れる**（TidalCycles の標準のサンプル集。約 220 フォルダ、約 230MB。リポジトリには含めない）：

```sh
stater samples install dirt    # git clone で標準の置き場所の dirt/ へ
stater samples list            # 探索パスのサンプル集の一覧
stater samples list dirt       # dirt の中のフォルダとファイル数
```

`stater samples install <名前> <git の URL>` で、ほかのサンプル集も入れられる。

### 5.4 `on` 節（宣言的な自動遷移）

```ebnf
on_clause      := "on" condition "=>" transition_call
transition_call := "goto" "(" identifier ("," timing_literal)? ")"
                  | "fadeto" "(" identifier ("," time_literal)? ")"
timing_literal := "loop_end" | "bar" | "immediate"

condition  := expr  // loop_count, elapsed, bar, beat, random() などを含む論理式
```

利用可能な組み込み変数・関数（`on` 条件内でのみ有効）:

| 名前 | 型 | 説明 |
|---|---|---|
| `loop_count` | int | このステートに入ってから完了したループ回数 |
| `elapsed` | time | このステートがアクティブになってからの経過時間 |
| `bar` | int | 現在のループ内の小節番号（0-indexed） |
| `random()` | float | 0.0〜1.0 の一様乱数（評価のたびに新しい値） |

**評価タイミング**: `on` 節の条件は、各小節の先頭（bar boundary）で 1 回ずつ評価される。1 小節内で複数の `on` 節が真になった場合はソースコード上で先に書かれたものが優先される。一度遷移が発火すると、そのステートの残りの `on` 節はそのループでは再評価されない。

```stater
state build {
    tempo: 120
    loop_bars: 8

    lane arp {
        pattern: euclidean(11, 16)
        rate: 1/16
        voice {
            osc.square(freq: c4.hz)
                |> eg.perc(decay: 0.08)
                |> out
        }
    }

    on loop_count >= 2 and random() < 0.5 => goto(drop)
    on elapsed >= 60s => fadeto(drop, 4bars)
}
```

---

## 6. 式とパラメータ

信号グラフのノード引数 (`arg`) には、リテラルだけでなく他のユニットジェネレーター呼び出し（モジュレーションソース）や算術式を渡せる。

```stater
osc.saw(freq: 220 * 1.5)
filter.lowpass(cutoff: lfo.sine(rate: 1/4, min: 400, max: 2000))
gain(base_gain * 0.5)
```

`lfo.*` はオーディオレートではなくコントロールレートで動作する組み込みモジュレーションソースで、他のノードのパラメータ位置にインラインで渡せる。

### 6.1 ノブ `knob(...)`

数値を書ける場所に `knob(...)` を書くと、エディタ（lceditor）がその場所にノブを表示する。ノブを回すと、評価しなくても音がすぐに変わり（約 30ms でなめらかに追従）、値はテキストに書き戻される。

```stater
filter.lowpass(cutoff: knob(800, 100..5000, exp))
gain(knob(0.25))
osc.sine(freq: knob(440, 110..1760, exp, name: lead))
eg.perc(decay: knob(0.1, 0.01..1, step: 0.01))
```

```
knob(値, 最小..最大?, lin|exp?, curve: lin|exp?, step: 数?, name: 名前?)
```

- **値**：数値リテラル（符号付き可）。式や変数は書けない（エディタが書き換えるため）。
- **範囲**：`最小..最大`。省略すると `0..1`（このとき値は 0〜1 の中でなければならない）。最小 < 最大、値は範囲の中。
- **カーブ**：`lin`（既定）か `exp`。`exp` は周波数などに使い、最小 > 0 が必要。
- **step**：値の刻み（正の数）。書き戻す桁数もこれで決まる。
- **name**：ノブの ID を `<ブロック>.<名前>` に固定する。省略すると、置かれた位置から `<ステート>.<レーン>.<ノード>.<引数>` の ID が付く（例：`intro.pad.filter.lowpass.cutoff`）。
- 書けるのはノードの引数の中（`state` のレーン、`fn`、`bus`）。`let` と `on` の条件には書けない。
- ノブの値だけを変えて評価しても構造の変更にはならず、ループの終わりを待たずに反映される。
- 定数しか受け付けない引数に書いた場合は、評価した時点の値が使われる（回しても次の評価まで変わらない）。

### 6.2 メーター `meter.*()`

パイプラインの途中に置く素通しのノード。音は変えず、その地点の信号をエディタ（lceditor）に見せる。エディタは `meter.level()` などの文字をメーターの絵に置き換えて描く（カーソルが触れると元の文字に戻る）。

```stater
lane pad {
    osc.saw(freq: 110) |> meter.scope() |> filter.lowpass(cutoff: 800) |> meter.level() |> out
}
bus room {
    fx.reverb(size: 0.8) |> meter.spectrum(name: verb) |> out
}
```

| ノード | 表示 |
|---|---|
| `meter.level()` | 音量の帯（RMS）とピーク。-48〜0 dBFS。左右 2 段 |
| `meter.scope()` | 波形（約 256 サンプル。立ち上がりのゼロ交差に合わせて止まって見える） |
| `meter.spectrum()` | 周波数ごとの帯（30Hz〜ナイキストを対数で 64 帯） |
| `meter.keys()` | 鳴らした音を鍵盤で光らせる（パターンの後ろにだけ置ける。下を参照） |

- **name**：ID を `<ブロック>.<名前>` に固定する。省略すると `<ステート>.<レーン>.meter.<種類>`（例：`intro.pad.meter.level`）。
- `voice { ... }` の中に置くと、鳴っているボイスの合計を測る。`fn` の中に置くと、その `fn` を使った場所ごとの合計になる。
- メーターの追加や削除は構造の変更（ループの終わりに反映）。
- エディタは画面に見えているメーターだけを購読する。

#### 6.2.1 鍵盤 `meter.keys()`

トリガーモードのレーンで、パターンの後ろに `|> meter.keys()` と書くと、そのレーンが鳴らした音を行の中の小さな鍵盤で光らせる。

```stater
lane arp {
    pattern: seq(a4, e5, c5, e5) |> meter.keys()
    rate: 1/16
    voice { synth.va(preset: pluck) |> out }
}
lane bass {
    pattern: seq(a1, ~, a1, a2) |> meter.keys(range: c1..c3, name: bass_keys)
    ...
}
```

- 光り方は、パターンの見た目ではなく実際に鳴った長さで決まる。鍵盤を押している間（`gate`）は強さ（`vel`）に応じて明るく光り、離した後はリリースで音が消えるまで薄く光る。`poly` を超えて止めた音はすぐ消え、`mono` のレガートでは押したまま次の鍵盤へ移る。
- パターンに出てくる音には、小さな点の印が付く。
- 範囲は、パターンに出てくる一番低い音から一番高い音までを含むオクターブ（C〜B。1〜4 オクターブ）。`range: c2..c5` で決めることもできる。範囲の外で鳴った音は、両端の矢印が光る。
- `name:` は他のメーターと同じ。`def lane` の中に書けば、使っている全ステートで 1 つの鍵盤を共有する。
- 音の高さのないパターン（`beat(...)` や `euclidean(...)`）に付けると警告になり、鍵盤には「no notes」と出る。
- パイプライン（`voice` の中など）には置けない。パターンの後ろに置く。
- 鳴った音を左へ流して見せる表示（ピアノロール）は将来検討する。

---

## 7. 遷移とライブコーディングの意味論

### 7.1 `goto` / `fadeto` の解決

- **`goto(state)` / `goto(state, timing)`**: `timing`（既定 `loop_end`。他に `bar`, `immediate`）で指定したタイミングで、旧ステートは新規ノート・サンプルのトリガーを止める。すでに鳴っている音は EG のリリースやサンプルの自然な終端まで鳴り続けてよい（ハードカットしない）。同タイミングで新ステートのフレッシュなインスタンス（`loop_count = 0` から開始）が始まる。`timing: immediate` は待たずに、条件が真になった次のオーディオブロックで即座に遷移する。
- **`fadeto(state)` / `fadeto(state, time)`**: 次の小節の頭で自動的にクロスフェードを開始し（開始タイミングは常に固定で、`goto` のような `timing` 引数は存在しない）、`time`（既定 `4bars`）の時間をかけてクロスフェードする。旧インスタンスは等パワーカーブでゲインが 1→0、新インスタンス（`loop_count = 0` から開始）はゲインが 0→1 になる。`time` が経過すると旧インスタンスは完全に停止・破棄される。

### 7.2 ホットリロード時の差分適用ルール

ファイルが保存され再パースされたとき、エンジンは新しい AST と現在動作中の状態を比較し、以下のルールで反映する：

1. **非アクティブなステートの再定義**: 即座に定義を置き換える。次にそのステートへ遷移したときから新しい定義が使われる。
2. **アクティブなステートの再定義**:
   - **連続パラメータの変更**（信号グラフの構造は変わらず、数値リテラル引数のみが変化した場合。例: `cutoff: 800` → `cutoff: 1200`）は即座に反映され、クリックノイズを避けるため既定 30ms の自動ランプで補間される。
   - **構造的な変更**（レーンの追加・削除、ノード種別の変更、`pattern` の変更、`rate` の変更、`tempo` / `loop_bars` の変更）は、そのステートの現在のループが終わる境界 (`loop_end`) まで保留され、そこでアトミックに切り替わる。それまでは編集前のグラフが変更なく鳴り続ける。
   - **`on` 節の追加・削除・条件変更**は、次の小節境界 (`bar`) で反映される（音声そのものには影響しないため、遷移判定のみ新しいロジックに切り替わる）。
   - トリガーモードのレーンを作り直すとき、前のレーンで鳴っているボイス（リリース中の音）と `synth.va` の残響は切らずに引き継ぐ。ディレイ・リバーブの設定が同じなら、同じディレイ・リバーブを使い続ける。
3. **パースエラー・型エラー**: リロード全体を棄却し、直前まで有効だった動作中のプログラムをそのまま鳴らし続ける。エラー内容はログ / 標準エラー出力に通知される。エディタ（lceditor）から評価した場合は、エラーの位置に波線が付く（`docs/protocol.md` §9）。

### 7.3 ライブコマンド

ライブコマンドは「今すぐ 1 回だけ実行される指示」であり、宣言ではない。**ソースファイルには書かない**（v0.1 Draft の `!` 文は廃止した）。ホスト（エディタの 1 行実行フィールド、将来は MIDI/OSC など）から 1 行ずつ送り、受け取った時点で 1 回だけ実行する。

```text
fadeto(build, 8bars)
goto(drop, bar)
```

- 構文は `on` 節の右辺と同じ遷移呼び出し（`goto(...)` / `fadeto(...)`）である。
- 実行はソースのリロードとは独立している。ファイルを保存しても再実行されず、ファイルから消して「取り消す」こともない。
- 未知のステート名や構文エラーのコマンドは実行せず、エラーをホストに返す。動作中の音には影響しない。

> 廃止の理由：ファイル中の `!` 文は、汎用エディタからでもコマンドを送れるようにするための仕組みで、「位置＋内容のハッシュで再実行を抑制する」といった複雑な規則が必要だった。専用エディタ（lceditor）では、コマンドをソースと別の経路で送れるので、ファイルを純粋な宣言に保てる。

ライブコマンドは `goto(...)` / `fadeto(...)` の他、将来的にステートのパラメータを一時的に上書きする用途にも拡張できる（v1 スコープ外、§10 参照）。

`on` 節による自律遷移とライブコマンドが競合した場合、ライブコマンドが常に優先される（直近に発火した遷移が有効になる。既に遷移処理／クロスフェードが進行中の場合、新しい `goto`/`fadeto` はその処理を打ち切って上書きする）。

---

## 8. 標準ライブラリ

### 8.1 オシレーター

| ノード | パラメータ | 説明 |
|---|---|---|
| `osc.sine(freq, phase?, detune?)` | freq: Hz\|Pitch | サイン波 |
| `osc.saw(freq, detune?)` | | ノコギリ波 |
| `osc.square(freq, pulse_width?, detune?)` | pulse_width: 0.0-1.0 既定0.5 | 矩形波 |
| `osc.triangle(freq, detune?)` | | 三角波 |
| `osc.noise(kind?)` | kind: "white" \| "pink" 既定"white" | ノイズ |

### 8.2 フィルター

| ノード | パラメータ |
|---|---|
| `filter.lowpass(cutoff, q?)` | q 既定 0.707 |
| `filter.highpass(cutoff, q?)` | |
| `filter.bandpass(cutoff, q?)` | |
| `filter.notch(cutoff, q?)` | |

### 8.3 エンベロープジェネレーター (EG)

| ノード | パラメータ | 説明 |
|---|---|---|
| `eg.adsr(a, d, s, r)` | a/d/r: 秒, s: 0.0-1.0 | 標準 ADSR |
| `eg.ar(a, r)` | 秒 | アタック・リリースのみ |
| `eg.perc(decay)` | 秒 | パーカッシブ（インスタントアタック＋減衰のみ） |

### 8.4 エフェクト (FX)

| ノード | パラメータ |
|---|---|
| `fx.reverb(size, damp, mix)` | size/damp/mix: 0.0-1.0 |
| `fx.delay(time, feedback, mix)` | time: 秒 or `1/8` 等の拍単位, feedback/mix: 0.0-1.0 |
| `fx.distortion(drive)` | drive: 0.0-1.0 |
| `fx.chorus(rate, depth, mix)` | rate: Hz, depth/mix: 0.0-1.0 |
| `fx.bitcrush(bits, downsample)` | bits: 1-16, downsample: 整数間引き率 |

### 8.5 モジュレーションソース

| ノード | パラメータ |
|---|---|
| `lfo.sine(rate, min, max)` | rate: Hz or `1/4` 等 |
| `lfo.tri(rate, min, max)` | |
| `lfo.square(rate, min, max)` | |

### 8.6 ユーティリティ

| ノード | 説明 |
|---|---|
| `gain(amount)` | 振幅倍率 |
| `pan(position)` | -1.0(左) 〜 1.0(右) |
| `send(bus_name, amount)` | 指定バスへ並行して送出（信号は `out` にもそのまま流れ続ける） |
| `out` | マスターバスへの終端。レーン/パイプラインの終点として必須 |
| `meter.level()` / `meter.scope()` / `meter.spectrum()` | 素通し。エディタにメーターを表示する（§6.2） |

### 8.7 サンプル

| ノード | 説明 |
|---|---|
| `sample(path, mode, sync?, gain?, rate?)` | §5.3 参照。`path` はファイルのパスか `"bd:3"` のような名前（§5.3.1） |

### 8.8 シンセ `synth.va`

バーチャルアナログ（減算方式）のポリシンセ。1 つのノードで 1 ボイス分の音を作るので、トリガーモードのレーンの `voice` の先頭に置く（同時発音数などは §5.1.3）。ディレイとリバーブ（シマー付き）を最初から持ち、プリセットで音色と一緒に選べる。

```stater
voice { synth.va(preset: warm_pad, cutoff: knob(700, 200..4000, exp), reverb_decay: 12) |> out }
```

- 音の高さは、そのステップの `note`。`freq:`（または 1 つ目の引数）で決めることもできる（`freq: note.hz * 2` など）
- 強さは `vel`（beat の `x` / `X` や確率パターンの値）
- 名前を選ぶ引数（`preset` `osc1` `filter` など）は `"saw"` でも `saw` でもよい
- 引数の名前を間違えるとエラー（評価は棄却される）
- 数値の引数のうち、下の表で「動」と書いたものは `knob(...)` や `lfo.*()` で動かせる（ボイスが鳴っている間も変わる）。それ以外は音を鳴らし始めるときに決まる（ノブなら次の音から）
- 連続モードのレーンにも置ける。そのときは鍵盤を押したまま（ドローン）で、ディレイとリバーブはそのノードの中で掛かる

#### 8.8.1 オシレーター

| 引数 | 既定 | 説明 |
|---|---|---|
| `osc1` / `osc2` | saw | `saw` `square` `pulse` `tri` `sine`。saw・square・pulse は PolyBLEP で折り返しノイズを抑える |
| `osc2_oct` / `osc2_semi` / `osc2_fine` | 0 | osc2 の高さ（オクターブ、半音、セント） |
| `osc_mix` 動 | 0 | 0 = osc1 だけ、1 = osc2 だけ |
| `pw` 動 | 0.5 | `pulse` の幅（0.05〜0.95） |
| `unison` | 1 | 1 つのボイスで重ねる数（1〜8） |
| `detune` 動 | 10 | ユニゾンの広がり（セント。両端の差） |
| `spread` | 0.5 | ユニゾンを左右に広げる量（0〜1） |
| `sub` 動 | 0 | 1 オクターブ下の矩形波の量 |
| `noise` 動 | 0 | ホワイトノイズの量 |
| `sync` | false | osc2 を osc1 にハードシンクする |
| `fm` 動 | 0 | osc2 で osc1 の周波数を揺らす深さ（線形 FM） |
| `ring` 動 | 0 | リングモジュレーション（osc1×osc2）の量 |

#### 8.8.2 フィルターとエンベロープ

| 引数 | 既定 | 説明 |
|---|---|---|
| `filter` | lp24 | `lp24`（ラダー 24dB/oct）`lp12` `hp` `bp` `notch`（SVF 12dB/oct）`off` |
| `cutoff` 動 | 2000 | カットオフ（Hz） |
| `res` 動 | 0.1 | レゾナンス（0〜1。lp24 は 1 近くで自己発振） |
| `drive` 動 | 0 | フィルターの前で歪ませる量 |
| `env_amt` 動 | 2 | フィルターエンベロープでカットオフを動かす量（オクターブ。負でもよい） |
| `keytrack` | 0 | 音の高さにカットオフを追従させる量（1 = 1 オクターブ上がると 1 オクターブ上がる） |
| `vel_amt` | 0 | 弱い音ほどカットオフを下げる量（1 で最大 3 オクターブ） |
| `a` `d` `s` `r` | 0.005, 0.3, 0.8, 0.3 | アンプのエンベロープ（秒、s は 0〜1） |
| `fa` `fd` `fs` `fr` | 0.005, 0.3, 0, 0.3 | フィルターのエンベロープ |
| `vel_sens` | 0.3 | 強さで音量を変える量（0 = 変えない） |
| `level` 動 | 0.6 | 音量 |

#### 8.8.3 LFO

ボイスごとに 1 つ。

| 引数 | 既定 | 説明 |
|---|---|---|
| `lfo_rate` | 5 | Hz か `1/4` などの拍 |
| `lfo_shape` | sine | `sine` `tri` `square` `saw` `random` |
| `vib` 動 | 0 | ビブラートの深さ（半音） |
| `lfo_cutoff` 動 | 0 | カットオフを揺らす深さ（オクターブ） |
| `lfo_pw` 動 | 0 | パルス幅を揺らす深さ |
| `lfo_amp` 動 | 0 | トレモロの深さ（0〜1） |

#### 8.8.4 ディレイとリバーブ

トリガーモードのレーンでは、ディレイとリバーブはレーンに 1 つで、鳴っているボイスの合計に掛かる（ボイスごとには作らない）。`voice` の中で `synth.va` の後ろに置いたノード（`gain` など）の後に掛かる。`send` で送る音は、ディレイとリバーブの前の音。ステートを `goto` で離れても、残響が消えるまで鳴り続ける（最大 5 分。最後の 2 秒でフェードアウト）。

| 引数 | 既定 | 説明 |
|---|---|---|
| `delay_mix` 動 | 0 | ディレイの音の量（0 ならディレイなし） |
| `delay_time` | 3/16 | 秒か `3/16` などの拍 |
| `delay_fb` 動 | 0.4 | フィードバック（〜0.98） |
| `delay_tone` | 4000 | 繰り返しごとに掛けるローパス（Hz） |
| `delay_pingpong` | false | 左右に交互に跳ねる |
| `reverb_mix` 動 | 0 | リバーブの音の量（0 ならリバーブなし。1 より大きくしてもよい） |
| `reverb_decay` 動 | 3 | 残響時間（秒。-60dB まで）。数十秒〜数分の非常に長い残響も作れる |
| `reverb_size` | 0.7 | 部屋の大きさ（0〜1） |
| `reverb_damp` 動 | 0.4 | 高い音を早く減衰させる量（0〜1） |
| `reverb_predelay` | 0.02 | 残響が始まるまでの時間（秒） |
| `shimmer` 動 | 0 | シマー：残響のピッチを上げてリバーブに戻す量（0〜1）。響きが上へ上へと積み重なる |
| `shimmer_pitch` | 12 | シマーで上げる半音数 |
| `freeze` | false | 残響を減衰させない（鳴らした音がずっと残る） |
| `dry` 動 | 1 | 元の音の量（0 で残響だけ） |

リバーブは 8 本のディレイ線のフィードバック・ディレイ・ネットワーク。ディレイ線の長さを少しずつ揺らして、長い残響でも金属的な響きを抑える。

#### 8.8.5 プリセット

`preset:` で選ぶ。プリセットは上の引数の既定値の組（音色とディレイ・リバーブ）で、書いた引数がプリセットの値より優先される。

| プリセット | 音 |
|---|---|
| `warm_pad` | のこぎり波 2 つ＋ユニゾンのやわらかいパッド。ゆっくりしたフィルターの動きとリバーブ |
| `brass` | フィルターエンベロープで開くブラス。少し歪ませる |
| `pluck` | 短く弾く音。ピンポンディレイ |
| `lead` | ユニゾンのリード。ビブラートとディレイ |
| `bass` | サブ付きのベース。フィルターを少し歪ませる。エフェクトなし |
| `strings` | 6 つ重ねたユニゾンのストリングス |
| `bell` | FM のベル。長い残響とシマー |
| `sweep` | 1 小節で開閉するフィルターのスイープ |
| `shimmer_pad` | 30 秒の残響とシマーのアンビエントパッド |

`examples/synth.stater` に、すべての機能を使った例がある。

---

## 9. 完全な例

```stater
tempo: 124
entry: intro

bus reverb {
    fx.reverb(size: 0.85, damp: 0.5, mix: 1.0)
        |> out
}

fn pluck(freq, decay) {
    osc.triangle(freq: freq)
        |> eg.perc(decay: decay)
}

state intro {
    loop_bars: 4

    lane pad {
        osc.saw(freq: 110, detune: 0.08)
            |> filter.lowpass(cutoff: lfo.sine(rate: 1/8, min: 300, max: 900))
            |> gain(0.25)
            |> send(reverb, 0.4)
            |> out
    }

    on loop_count >= 4 => goto(build)
}

state build {
    loop_bars: 8

    lane pad {
        osc.saw(freq: 110, detune: 0.08)
            |> filter.lowpass(cutoff: lfo.sine(rate: 1/8, min: 300, max: 900))
            |> gain(0.25)
            |> send(reverb, 0.4)
            |> out
    }

    lane arp {
        pattern: euclidean(11, 16)
        rate: 1/16
        voice {
            pluck(freq: e4.hz, decay: 0.08)
                |> gain(0.4)
                |> send(reverb, 0.2)
                |> out
        }
    }

    on loop_count >= 2 => fadeto(drop, 2bars)
}

state drop {
    loop_bars: 8

    lane kick {
        pattern: euclidean(4, 16)
        rate: 1/16
        voice {
            osc.sine(freq: 55)
                |> eg.perc(decay: 0.2)
                |> gain(0.45)
                |> out
        }
    }

    lane bass {
        pattern: seq(e2, e2, g2, ~, a2, ~, b2, ~)
        rate: 1/8
        voice {
            osc.saw(freq: note.hz)
                |> filter.lowpass(cutoff: 700, q: 0.6)
                |> eg.adsr(a: 0.005, d: 0.08, s: 0.4, r: 0.1)
                |> gain(0.3)
                |> out
        }
    }

    lane clap {
        pattern: seq(~, ~, x, ~, ~, ~, x, ~)
        rate: 1/8
        voice {
            sample("cp:0", mode: oneshot, gain: 0.35)  // Dirt-Samples（§5.3.1）
                |> out
        }
    }

    on loop_count >= 8 and random() < 0.3 => fadeto(intro, 8bars)
}
```

演奏中に、エディタの 1 行実行フィールドから次のように実行すると、`build` へ強制的に遷移する。

```text
fadeto(build, 4bars)
```

---

## 10. 将来検討事項（v1 スコープ外）

以下は v1 では扱わず、将来のバージョンで検討する：

- MIDI / OSC 入力によるライブコマンドやパラメータ変調のトリガー（MIDI キーボードで synth.va を弾くことも含む）
- タイ。和音の転回形（`inv(c4'maj7, 1)`）、分数コード（`C/E`）。度数で書くパターン（`seq(1, 3, 5) |> in(a3, minor)`）。`let` の中で別の `let` の名前を使う（`let v = <[g2], ii>`）
- シンセの部品化（`env.adsr` を変調源として任意の引数に使う、`filter.ladder` / `filter.svf`、`osc` のユニゾン）
- 可変拍子（4/4 固定からの拡張）
- サンプルスライシング（`sample(... , start:, end:)`）、タイムストレッチ／ピッチシフトの詳細制御
- 複数ファイルへの分割と `import`
- 同名レーンをまたいだクロスフェード時の「同一レーンは継続、差分のみフェード」という最適化（現状はステート全体を並行実行して等パワーミックスする単純なモデル）。同じ `def lane` を同じ引数で展開したレーンは、この「同一レーン」の候補になる
- ライブコマンドによるステートパラメータの一時的上書き（例: `set(build.tempo, 130)`）
- エディタ連携の拡張（コントロール、ミュート、メーター、イベントハイライトなど。`docs/protocol.md` の L2 以降。構文エラーの表示とアクティブなステートの表示は実装済み）

---

## 11. 用語集

| 用語 | 説明 |
|---|---|
| ステート (state) | 一意な名前を持つ、繰り返し鳴り続ける音の組み合わせ |
| レーン (lane) | ステート内の 1 つの音のパート（連続 or トリガー駆動） |
| ボイス (voice) | トリガーモードのレーンで、パターンの各ヒットごとにインスタンス化される信号グラフ |
| バス (bus) | 複数レーンから送出できる共有 FX 経路 |
| 遷移 (transition) | あるステートから別のステートへ切り替わること |
| `goto` | ハードスイッチによる遷移。第2引数 `timing`（既定 `loop_end`）で切り替えタイミングを指定 |
| `fadeto` | クロスフェードによる遷移。第2引数 `time`（既定 `4bars`）でフェード時間を指定 |
| クロスフェード | `fadeto` により、新旧ステートを一定時間並行して鳴らし、音量を入れ替える遷移方式 |
| ライブコマンド | ソースファイルとは別に、ホスト（エディタの 1 行実行フィールドなど）から送られて一度だけ実行される命令（`goto` / `fadeto`） |
| 量子化 | 遷移やホットリロードの反映タイミングをループ・小節などの境界に合わせること |
