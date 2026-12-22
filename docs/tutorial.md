# Stater チュートリアル

Stater は「ステート（場面）」を切り替えながら演奏するライブコーディング言語です。このチュートリアルでは、専用エディタ Live Coding Editor で実際に音を出しながら、1 ステップずつ構文と機能を覚えていきます。

各ステップのコードは、そのままエディタに貼り付けて鳴らせます。書いてある数値を変えて、音がどう変わるかを試しながら進めてください。細かい仕様は [`language.md`](./language.md) にあります。

**目次**

1. [準備：エディタを起動する](#1-準備エディタを起動する)
2. [最初の音](#2-最初の音)
3. [パターンで音を並べる](#3-パターンで音を並べる)
4. [速さを変える `rate`](#4-速さを変える-rate)
5. [レーンを重ねる](#5-レーンを重ねる)
6. [ステートを切り替えてみる](#6-ステートを切り替えてみる)
7. [音色を作る `voice`](#7-音色を作る-voice)
8. [鳴り続ける音（連続モード）](#8-鳴り続ける音連続モード)
9. [ノブで音を動かす `knob`](#9-ノブで音を動かす-knob)
10. [ボタンでリズムを打つ `beat`](#10-ボタンでリズムを打つ-beat)
11. [サンプルを鳴らす `sample`](#11-サンプルを鳴らす-sample)
12. [シンセ `synth.va` と `synth.fm`](#12-シンセ-synthva-と-synthfm)
13. [和音とスケール](#13-和音とスケール)
14. [名前を付ける `let` と `fn`](#14-名前を付ける-let-と-fn)
15. [残響を共有する `bus` と `send`](#15-残響を共有する-bus-と-send)
16. [ステートの切り替えを使いこなす](#16-ステートの切り替えを使いこなす)
17. [演奏中に書き換える](#17-演奏中に書き換える)
18. [ランダムと `seed`](#18-ランダムと-seed)
19. [レーンのひな形 `def lane`](#19-レーンのひな形-def-lane)
20. [メーターで音を見る](#20-メーターで音を見る)
21. [次に読むもの](#21-次に読むもの)

---

## 1. 準備：エディタを起動する

リポジトリのルートで次を実行します。

```sh
./run.sh
```

エディタ（Live Coding Editor）が開き、エディタが音を鳴らすエンジンを起動します。初めての起動では新しい文書が開きます。2 回目からは、前回最後に開いていたファイルが開きます。

まず覚えるキーは 3 つだけです。

| キー | 動作 |
|---|---|
| `⌘⇧↵` | 文書全体を評価する（鳴らし始める） |
| `⌘↵` | カーソルのあるブロックだけを評価する |
| `⌘.` | 止める |

「評価」とは、書いたコードをエンジンに送って音に反映することです。書き換えただけでは音は変わりません。評価したときに初めて変わります。

File メニューの New で新しい文書にし、中身を全部消してから次へ進みましょう。

---

## 2. 最初の音

次の 3 行を書いて `⌘⇧↵` を押してください。

```stater
state main {
    lane ping {}
}
```

1 小節に 1 回、「ポーン」と 440Hz（ラの音）が鳴ります。`⌘.` で止まります。

- `state main { ... }` は**ステート**です。曲の 1 つの場面で、中に同時に鳴る音を並べます。名前（`main`）は自由に付けられます。
- `lane ping {}` は**レーン**です。ステートの中の 1 つのパート（楽器）です。
- レーンの中身を何も書かないと、「小節の頭で 1 回、正弦波で 440Hz」が鳴ります。ここに少しずつ書き足していきます。

テンポは何も書かなければ 120 BPM です。文書の先頭に `tempo: 90` のように書くと変わります。

```stater
tempo: 90

state main {
    lane ping {}
}
```

> `//` から行の終わりまではコメントです。コードの中にメモを書けます。

---

## 3. パターンで音を並べる

レーンに `pattern:` を書くと、鳴らす音の並びを決められます。

```stater
state main {
    lane melody {
        pattern: seq(c4, e4, g4, e4)
    }
}
```

ド・ミ・ソ・ミが速く繰り返されます。

- `seq(...)` は、中の音を順番に 1 ステップずつ鳴らすパターンです。最後まで行くと最初に戻ります。
- 音は**音名＋オクターブ**で書きます。`c4` が真ん中のド、`a4` が 440Hz のラです。
  - シャープは `#` か `s`（`f#4`、`fs4`）、フラットは `b`（`eb4`、`bb3`）
- `~` は**休符**です。何も鳴らしません。

```stater
state main {
    lane melody {
        pattern: seq(c4, ~, e4, ~, g4, g4, ~, c5)
    }
}
```

音の高さを決めない「ただ叩くだけ」のステップは `x` と書きます。中身を省略したレーンでは、`x` は 440Hz で鳴ります。

```stater
state main {
    lane tick {
        pattern: seq(x, ~, x, x)
    }
}
```

---

## 4. 速さを変える `rate`

`rate:` は 1 ステップの長さです。何も書かなければ `1/16`（16 分音符）です。

```stater
state main {
    lane melody {
        pattern: seq(c4, e4, g4, e4)
        rate: 1/8
    }
}
```

| `rate` | 1 ステップの長さ |
|---|---|
| `1/16` | 16 分音符（既定） |
| `1/8` | 8 分音符 |
| `1/4` | 4 分音符（1 拍） |
| `1/2` | 2 分音符 |
| `1/1` | 全音符（1 小節） |

`rate: 1/4` にすると、4 つの音で 1 小節になります。

---

## 5. レーンを重ねる

1 つのステートにレーンをいくつでも並べられます。並べたレーンは同時に鳴ります。

```stater
state main {
    lane kick {
        pattern: euclidean(4, 16)
    }

    lane melody {
        pattern: seq(c4, e4, g4, e4)
        rate: 1/8
    }
}
```

- `euclidean(4, 16)` は、16 ステップの中に 4 回の打音をなるべく均等に散らすパターンです（ユークリッドリズム）。`euclidean(3, 8)` や `euclidean(5, 16)` にすると、民族音楽のようなリズムになります。
- 3 つ目の数で開始位置をずらせます：`euclidean(3, 8, 2)`。

ほかにも次のパターンがあります。

| パターン | 意味 |
|---|---|
| `seq(a, b, c)` | 順番に鳴らす |
| `choice(a, b, c)` | 毎ステップ、ランダムに 1 つ選ぶ |
| `euclidean(打つ数, ステップ数)` | 均等に散らしたリズム |
| `prob(0.5, パターン)` | パターンの各音を 50% の確率で鳴らす（残りは間引く） |

```stater
state main {
    lane notes {
        pattern: choice(c4, d4, e4, g4, a4, ~)
        rate: 1/8
    }
    lane shaker {
        pattern: prob(0.6, seq(x, x, x, x))
    }
}
```

---

## 6. ステートを切り替えてみる

Stater のいちばんの特徴は、**ステートを切り替えながら演奏する**ことです。曲を「場面」に分けて書いておき、場面から場面へ移っていきます。ここまでに覚えたことだけで試せます。

```stater
state a {
    loop_bars: 2
    lane melody {
        pattern: seq(c4, e4, g4, e4)
        rate: 1/8
    }
    on loop_count >= 2 => goto(b)
}

state b {
    loop_bars: 2
    lane melody {
        pattern: seq(a3, c4, e4, c4)
        rate: 1/8
    }
    lane tick {
        pattern: euclidean(4, 16)
    }
    on loop_count >= 2 => goto(a)
}
```

ステート `a`（ド・ミ・ソ・ミ）を 4 小節鳴らすと、ステート `b`（ラ・ド・ミ・ド＋リズム）に切り替わり、また 4 小節後に `a` に戻ります。これがずっと繰り返されます。

- `loop_bars: 2`：このステートの 1 ループを 2 小節にします（書かなければ 4 小節）。
- `on loop_count >= 2 => goto(b)`：ループを 2 回終えたら、ステート `b` へ移ります。`loop_count` は、そのステートで終えたループの回数です。ステートに入るたびに 0 から数え直します。
- 最初に鳴るのは、最初に書いたステート（ここでは `a`）です。

**手で切り替える**：`on` の行を消して評価し直すと、自動では切り替わらなくなります。その状態で `⌘1` を押すと `a` に、`⌘2` を押すと `b` に、次の小節の頭で切り替わります。

切り替え方はほかにもあります。[16 章](#16-ステートの切り替えを使いこなす)で詳しく扱います。

---

## 7. 音色を作る `voice`

ここまでの音は、すべて既定の正弦波でした。`voice { ... }` を書くと、音色を自分で作れます。

```stater
state main {
    lane bass {
        pattern: seq(c2, c2, eb2, ~, f2, ~, g2, ~)
        rate: 1/8
        voice {
            osc.saw(freq: note.hz)
                |> filter.lowpass(cutoff: 800, q: 0.6)
                |> eg.adsr(a: 0.005, d: 0.08, s: 0.4, r: 0.1)
                |> gain(0.5)
                |> out
        }
    }
}
```

`voice` の中は、音の通り道（**パイプライン**）です。左から右へ、`|>` でつないだ順に音が流れます。

1. `osc.saw(freq: note.hz)`：のこぎり波を作る。`note.hz` は、そのステップの音名の周波数
2. `filter.lowpass(cutoff: 800, q: 0.6)`：800Hz より上を削って丸い音にする
3. `eg.adsr(...)`：音量の時間変化（エンベロープ）。立ち上がり `a`、減衰 `d`、持続の音量 `s`、離してからの余韻 `r`（秒）
4. `gain(0.5)`：音量を半分にする
5. `out`：スピーカーへ出す。**パイプラインの最後には必ず `out` を書きます**

パターンの 1 ステップごとに、この `voice` が 1 回鳴ります。

**使える部品**（一部）：

| 種類 | 部品 |
|---|---|
| 発振器 | `osc.sine` `osc.saw` `osc.square` `osc.triangle` `osc.noise()` |
| フィルター | `filter.lowpass` `filter.highpass` `filter.bandpass` `filter.notch` |
| エンベロープ | `eg.perc(decay: 秒)`（叩く音） `eg.adsr(a, d, s, r)` `eg.ar(a, r)` |
| エフェクト | `fx.reverb` `fx.delay` `fx.distortion` `fx.chorus` `fx.bitcrush` |
| 値を動かす | `lfo.sine(rate, min, max)`（揺らす） `ramp.up(8bars)` `ramp.down` `ramp.exp_up` `ramp.exp_down`（一度だけ動かす） |
| その他 | `gain(量)` `pan(-1〜1)` `out` |

キックとハイハットを作ってみます。

```stater
state main {
    lane kick {
        pattern: euclidean(4, 16)
        voice {
            osc.sine(freq: 55)
                |> eg.perc(decay: 0.2)
                |> gain(0.8)
                |> out
        }
    }

    lane hat {
        pattern: seq(~, x)
        rate: 1/8
        voice {
            osc.noise()
                |> filter.highpass(cutoff: 7000)
                |> eg.perc(decay: 0.04)
                |> gain(0.3)
                |> out
        }
    }
}
```

`freq:` に数字を書けば、パターンの音名に関係なくその周波数で鳴ります（キックの `55`）。`x` だけのパターンには音名がないので、`note.hz` ではなく数字で高さを決めます。

---

## 8. 鳴り続ける音（連続モード）

レーンの中に `pattern:` や `voice` を書かず、いきなりパイプラインを書くと、パターンなしで**ずっと鳴り続ける**音になります。ドローンやパッドに使います。

```stater
state main {
    lane drone {
        osc.saw(freq: 55, detune: 0.1)
            |> filter.lowpass(cutoff: lfo.sine(rate: 2/1, min: 200, max: 1200))
            |> gain(0.25)
            |> out
    }
}
```

- `lfo.sine(rate: 2/1, min: 200, max: 1200)` は、ゆっくり揺れる値です。ここでは `cutoff` を 200〜1200Hz の間で動かし、音が開いたり閉じたりします。
- `rate` は 1 往復の長さです。`2/1` なら 2 小節で 1 往復します。`1/8` にすると 8 分音符ごとに往復する速い揺れになります（`rate: 2` のように数だけ書くと Hz）。
- `lfo.tri`（三角）や `lfo.square`（矩形）もあります。

---

## 9. ノブで音を動かす `knob`

数値を書く場所に `knob(...)` と書くと、エディタのその場所に**ノブ**が出ます。

```stater
state main {
    lane drone {
        osc.saw(freq: knob(110, 55..440, exp), detune: 0.08)
            |> filter.lowpass(cutoff: knob(800, 100..5000, exp), q: knob(0.7, 0.5..8))
            |> gain(knob(0.25))
            |> out
    }
}
```

一度評価したら、ノブをドラッグしてみてください。

- **評価しなくても、回すとすぐに音が変わります**。値はテキストにも書き戻されます。
- 書き方は `knob(今の値, 最小..最大, exp)` です。範囲を省くと `0..1` になります。
- `exp` を付けると、周波数のように「倍々で変わる」ものが回しやすくなります。

---

## 10. ボタンでリズムを打つ `beat`

`beat("...")` は、1 文字が 1 ステップのパターンです。エディタではボタンの列になります。

```stater
state main {
    lane hat {
        pattern: beat("x.x. x.xX x.x. xxxX")
        voice {
            osc.noise() |> filter.highpass(cutoff: 7000) |> eg.perc(decay: 0.04) |> gain(0.4) |> out
        }
    }
}
```

| 文字 | 意味 |
|---|---|
| `x` | 打つ |
| `X` | 強く打つ（アクセント） |
| `.` | 休み |
| 空白 | 見やすくするための区切り（ステップに数えない） |

- ボタンをクリックするとオン／オフ、Shift+クリックでアクセント、ドラッグでまとめて塗れます。
- ボタンも**評価せずに**、次のステップから鳴り方が変わります。

---

## 11. サンプルを鳴らす `sample`

録音された音（サンプル）を鳴らすには `sample(...)` を使います。最初に TidalCycles の標準サンプル集 Dirt-Samples を入れておきます（約 230MB）。

```sh
./target/release/stater samples install dirt
```

```stater
state main {
    lane kick {
        pattern: euclidean(4, 16)
        voice { sample("bd") |> out }
    }
    lane snare {
        pattern: seq(~, x)
        rate: 1/4
        voice { sample("sn:1") |> gain(0.8) |> out }
    }
    lane hat {
        pattern: beat("x.x. x.xx x.x. x.xX")
        voice { sample("hh:3", gain: 0.5) |> out }
    }
}
```

- `"bd"` はフォルダの名前です。`"sn:1"` のように `:番号` を付けると、そのフォルダの何番目のファイルかを選べます（0 から数えます）。
- ファイルを直接指定することもできます：`sample("samples/kick.wav")`（文書のフォルダからの相対パス）。
- 名前を間違えると波線が出て、近い名前を教えてくれます。
- どんな名前があるかは `./target/release/stater samples list dirt` で見られます。

---

## 12. シンセ `synth.va` と `synth.fm`

`synth.va` は、それだけで本格的な音色になるシンセです。**プリセット**を選ぶだけで、ディレイやリバーブまで付いた音になります。

```stater
state main {
    lane pad {
        pattern: seq(<a3, c4, e4>, <f3, a3, c4>, <c4, e4, g4>, <g3, b3, d4>)
        rate: 1/1
        voice { synth.va(preset: warm_pad) |> out }
    }
    lane arp {
        pattern: seq(a4, e5, c5, e5)
        voice { synth.va(preset: pluck) |> gain(0.6) |> out }
    }
}
```

プリセット：`warm_pad` `brass` `pluck` `lead` `bass` `strings` `bell` `sweep` `shimmer_pad`

`<a3, c4, e4>` は 3 つの音を同時に鳴らす**和音**です（次のステップで詳しく扱います）。

**ボイスの設定**：レーンには、音の鳴らし方の設定も書けます。

```stater
state main {
    lane bass {
        pattern: seq(a1, ~, a1, a2, ~, a1, g1, ~)
        rate: 1/8
        mono: true
        glide: 0.05
        gate: 0.9
        voice { synth.va(preset: bass) |> out }
    }
}
```

| 設定 | 意味 |
|---|---|
| `mono: true` | 1 音ずつ鳴らす（前の音を押したまま次の音へ） |
| `glide: 秒` | `mono` のとき、前の音の高さから滑らかに移る |
| `gate: 0.9` | 1 ステップのうち鍵盤を押している長さの割合 |
| `poly: 8` | 同時に鳴らせる音の数（既定 16） |

`synth.va` の引数は、プリセットの値を上書きできます：`synth.va(preset: warm_pad, cutoff: knob(700, 200..4000, exp))`。

**FM シンセ `synth.fm`**：もう 1 つのシンセです。4 つのオペレーター（発振器）が互いに周波数を揺らし合って、エレピやベルのような倍音の多い音を作ります。使い方は `synth.va` と同じです。

```stater
state main {
    lane keys {
        pattern: seq(<a3, c4, e4>, ~, <g3, b3, d4>, ~)
        rate: 1/4
        voice { synth.fm(preset: e_piano) |> out }
    }
    lane bass {
        pattern: seq(a1, ~, a1, ~, g1, ~, g1, a1)
        rate: 1/8
        voice { synth.fm(preset: fat_bass) |> out }
    }
}
```

プリセット：`e_piano` `bell` `fm_bass` `brass` `organ` `marimba` `metal` `kick` `glass_pad` `growl`、ユニゾンで厚くした `thick_pad` `fat_bass` `wide_lead` `fm_strings`

`op2_level`（2 つ目のオペレーターがどれだけ揺らすか）を変えると、音の明るさが変わります：`synth.fm(preset: e_piano, op2_level: knob(0.3))`。アルゴリズム（つなぎ方）などの詳しい引数は [`language.md`](./language.md) §8.9 にあります。

---

## 13. 和音とスケール

**和音の名前**：`音名'種類` と書くと、その和音の音の**リスト**になります。

```stater
state main {
    lane arp {
        pattern: seq(a3'm7)
        voice { synth.va(preset: pluck) |> out }
    }
}
```

`seq(a3'm7)` は `seq(a3, c4, e4, g4)` と同じで、アルペジオになります。種類は `maj` `m` `7` `m7` `maj7` `dim` `sus4` `9` など 30 種類あります（メジャーは `c4'maj`）。

**同時に鳴らす `<...>`**：リストを `<...>` で囲むと、1 ステップで全部を同時に鳴らす和音になります。

```stater
state main {
    lane chords {
        pattern: seq(<a3'm7>, ~, <d3'7>, ~, <g3'maj7>, ~, ~, ~)
        rate: 1/4
        voice { synth.va(preset: strings) |> gain(0.6) |> out }
    }
}
```

**コード進行 `chords(...)`**：コードネームを並べて書けます。1 つのコードが 1 ステップです。

```stater
state main {
    lane pad {
        pattern: chords("Am F C G")
        rate: 1/1
        voice { synth.va(preset: warm_pad) |> out }
    }
}
```

**スケール `scale(...)`**：スケールの音のリストです。`choice` と組み合わせると、スケールから外れないランダムなメロディになります。

```stater
state main {
    lane lead {
        pattern: choice(scale(a3, minor_pentatonic, octaves: 2))
        rate: 1/8
        voice { synth.va(preset: pluck) |> out }
    }
}
```

スケール：`major` `minor` `dorian` `phrygian` `lydian` `mixolydian` `harmonic_minor` `major_pentatonic` `minor_pentatonic` `blues` など。

---

## 14. 名前を付ける `let` と `fn`

**`let`**：値に名前を付けます。音・リスト・和音に名前を付けると、パターンの中で使えます。

```stater
let riff = [e4, g4, a4, g4]
let hendrix = <[e3, g#3, d4, g4]>
let base = 55

state main {
    lane lead {
        pattern: seq(riff, hendrix, ~, ~)
        rate: 1/8
        voice { synth.va(preset: lead) |> gain(0.5) |> out }
    }
    lane sub {
        osc.sine(freq: base) |> gain(0.2) |> out
    }
}
```

- `[...]` は音のリストです。パターンの中では 1 音ずつ並びます。
- `<[...]>` は和音です。`let` は文書のどこに書いてもかまいません（ステートの外に書きます）。

**`fn`**：パイプラインの一部に名前を付けて、何度でも使えるようにします。

```stater
fn pluck(freq, decay) {
    osc.triangle(freq: freq)
        |> eg.perc(decay: decay)
}

state main {
    lane a {
        pattern: seq(c4, e4, g4, c5)
        voice { pluck(freq: note.hz, decay: 0.1) |> gain(0.5) |> out }
    }
    lane b {
        pattern: seq(c3, ~, g2, ~)
        rate: 1/8
        voice { pluck(freq: note.hz, decay: 0.4) |> gain(0.6) |> out }
    }
}
```

呼ぶときは引数に名前を付けて渡します（`freq: note.hz`）。

---

## 15. 残響を共有する `bus` と `send`

リバーブなどのエフェクトを、いくつものレーンで共有できます。**バス**を作り、レーンから `send` で音を送ります。

```stater
bus room {
    fx.reverb(size: 0.85, damp: 0.5, mix: 1.0) |> out
}

state main {
    lane arp {
        pattern: seq(c4, e4, g4, e4)
        voice {
            osc.triangle(freq: note.hz)
                |> eg.perc(decay: 0.1)
                |> gain(0.4)
                |> send(room, 0.5)
                |> out
        }
    }
    lane kick {
        pattern: euclidean(4, 16)
        voice { osc.sine(freq: 55) |> eg.perc(decay: 0.2) |> gain(0.7) |> send(room, 0.1) |> out }
    }
}
```

- `send(room, 0.5)` は、音の 50% をバス `room` に送ります。元の音はそのまま `out` へも流れます。
- バスはステートの外に書き、どのステートからでも使えます。ステートを切り替えても、残響は途切れずに鳴り続けます。

---

## 16. ステートの切り替えを使いこなす

[6 章](#6-ステートを切り替えてみる)で試したステートの切り替えを、ここまでに覚えた音色と組み合わせて、もう少し詳しく見ていきます。

```stater
tempo: 124
entry: intro

state intro {
    loop_bars: 2
    lane pad {
        osc.saw(freq: 110, detune: 0.08)
            |> filter.lowpass(cutoff: 600)
            |> gain(0.2)
            |> out
    }
    on loop_count >= 4 => goto(beat)
}

state beat {
    loop_bars: 4
    lane kick {
        pattern: euclidean(4, 16)
        voice { osc.sine(freq: 55) |> eg.perc(decay: 0.2) |> gain(0.8) |> out }
    }
    lane bass {
        pattern: seq(e2, e2, g2, ~, a2, ~, b2, ~)
        rate: 1/8
        voice { synth.va(preset: bass) |> out }
    }
    on loop_count >= 2 => fadeto(intro, 4bars)
}
```

- `entry: intro`：最初に鳴らすステートです。省略すると、最初に書いたステートから始まります。
- `loop_bars: 2`：このステートの 1 ループの小節数です（既定 4）。
- `on 条件 => 遷移`：条件が成り立ったら、自動で別のステートへ移ります。条件は小節の頭ごとに調べます。
  - `loop_count`：このステートで何回ループを終えたか（0 から）
  - `bar`：ループの中の何小節目か（0 から）
  - `random()`：0〜1 の乱数。`on loop_count >= 2 and random() < 0.5 => ...` のように使います

**遷移の 2 つの方法**：

| 書き方 | 動き |
|---|---|
| `goto(beat)` | ループの終わりでパッと切り替える |
| `goto(beat, bar)` | 次の小節の頭で切り替える |
| `goto(beat, immediate)` | すぐに切り替える |
| `fadeto(beat)` | 次の小節の頭から 4 小節かけて、なめらかに入れ替える |
| `fadeto(beat, 8bars)` | 8 小節かけて入れ替える（`2s` のように秒でも書ける） |
| `fadeto()` | 次の小節の頭から 4 小節かけてフェードアウトし、止まる（`fadeto(8bars)` で 8 小節） |
| `goto()` | ループの終わりで止まる。鳴っている音は自然に消える |

`fadeto()` や `goto()` のように行き先を書かないと、名前のない「無音のステート」へ移ります。曲の終わりに `on loop_count >= 4 => fadeto(8bars)` と書けば、フェードアウトして終わります。止まっているときに `fadeto(intro)` を実行すると、`intro` がすぐにフェードインで始まります。

この無音のステートは `void` という名前でも書けます。`fadeto(void)` は `fadeto()` と、`goto(void)` は `goto()` と同じです。タイミングや時間を付けるときは `goto(void, bar)` や `fadeto(void, 8bars)` と書きます。ファイルの先頭に `entry: void` と書くと、評価しても音は鳴り始めません。そこで `fadeto(intro, 8bars)` を実行すれば、曲がフェードインから始まります。

**手で切り替える**：

- `⌘L` でライブコマンド欄に移り、`fadeto(beat, 8bars)` などと打って Enter を押すと、コードを書き換えずにその遷移を実行できます（切り替わるタイミングは上の表のとおりです）。`Esc` でエディタに戻ります。
- `⌘1`〜`⌘9` で、n 番目のステートに次の小節で切り替わります。
- 上のヘッダには、ステートの一覧、今の小節、次に切り替わる予定が出ます。

---

## 17. 演奏中に書き換える

ライブコーディングでは、鳴らしたまま書き換えて評価していきます。

- **`⌘↵`** は、カーソルのあるブロック（`state`、`fn`、`bus`、`let` など）だけを評価します。演奏中はこれをよく使います。
- 鳴っているステートを書き換えて評価すると、**ループの終わり**で切り替わります（レーンの追加、パターン、`rate`、数値の変更など）。それまでは前の音のまま鳴り続けるので、拍がずれません。
- **すぐに変えたい数値は `knob(...)` にしておきます**。ノブは回せばすぐ変わり、ノブの値を書き換えて評価したときも、ループの終わりを待たずに反映されます。
- 書いたコードに間違いがあると、評価は取り消され、前の音が鳴り続けます。間違えた場所には波線が付きます。

左端の帯の色で、ブロックの状態がわかります。

| 色 | 意味 |
|---|---|
| 緑 | 反映済み |
| 黄の点滅 | ループの終わりで反映待ち |
| 赤 | エラー |
| 縞 | 評価した後に書き換えた（まだ評価していない） |
| 灰 | ミュート中のレーン |

**ミュートとソロ**：

- `⌘M`：カーソルのあるレーンを消音（ミュート）／解除
- `⌘⇧M`：そのレーンだけを鳴らす（ソロ）／解除
- ヘッダのレーン一覧の `M` `S` でも同じです。ステートが切り替わると解除されます。

**止める**：`⌘.` で止まります（残響は残ります）。`⌘⇧.` は残響も含めてすぐに止めます。

---

## 18. ランダムと `seed`

リストを作り変える関数を使うと、パターンに変化を付けられます。

```stater
state main {
    lane lead {
        pattern: seq(pick(scale(a3, minor), 8))
        rate: 1/8
        voice { synth.va(preset: pluck) |> out }
    }
}
```

`pick(リスト, 8)` は、リストからランダムに 8 個選びます。主な関数：

| 関数 | 結果 |
|---|---|
| `pick(list, n)` | ランダムに n 個（同じものが出てもよい） |
| `deal(list, n)` | ランダムに n 個（同じものは出ない） |
| `shuffle(list)` | 並べ替え |
| `walk(list, n)` | となりへ動きながら n 個（旋律らしくなる） |
| `rep(x, n)` | x を n 回並べる |
| `rev(list)` | 逆順 |
| `updown(list)` | 上がって下がる |
| `transpose(list, n)` | n 半音ずらす |
| `oct(list, n)` | n オクターブずらす |

```stater
state main {
    lane arp {
        pattern: seq(updown(c4'maj7))
        voice { synth.va(preset: pluck) |> out }
    }
    lane stabs {
        pattern: seq(rep(<a3'm7>, 3), rep(~, 5))
        rate: 1/8
        voice { synth.va(preset: brass) |> gain(0.5) |> out }
    }
}
```

**`seed`**：ランダムは「毎回同じ並び」になります。何度ループしても、評価し直しても、同じメロディが繰り返されます。並びを変えたいときは `seed:` を書きます。

```stater
state main {
    lane lead {
        pattern: seq(pick(scale(a3, minor), 8))
        rate: 1/8
        seed: 3
        voice { synth.va(preset: pluck) |> out }
    }
}
```

| `seed:` | 動き |
|---|---|
| `seed: 3` | 数を変えると別の並び（省略すると 0） |
| `seed: loop_count` | ループごとに違う並び |
| `seed: loop_count % 4` | 4 通りの並びを順に繰り返す |
| `seed: knob(3, 0..99)` | ノブを回して並びを聴き比べる |

気に入った並びが出たら、その数を `seed:` に書いておけば、いつでも同じメロディを呼び出せます。

---

## 19. レーンのひな形 `def lane`

同じようなレーンを、いくつものステートで使いたいことがあります。`def lane` でひな形を作っておくと、`lane 名前` の 1 行で使えます。

```stater
def lane bassline(notes = seq(a1, ~, a1, a2, ~, a1, g1, ~), cutoff = 160) {
    pattern: notes
    rate: 1/8
    mono: true
    voice { synth.va(preset: bass, cutoff: cutoff) |> out }
}

state verse {
    lane bassline
    on loop_count >= 2 => goto(chorus)
}

state chorus {
    lane bass = bassline(notes: seq(e1, ~, e1, e2), cutoff: 400)
    on loop_count >= 2 => goto(verse)
}
```

- `def lane 名前(引数 = 既定値, ...) { ... }` で定義します。中身は普通のレーンと同じです。
- `lane bassline` のように書くと、引数は既定値になります。
- `lane bass = bassline(notes: ..., cutoff: 400)` のように書くと、レーン名を付け、引数を変えて使えます。
- `def` を書き換えても、すぐには音は変わりません。**それを使うステートを評価したとき**に反映されます。演奏中に、ステートごとに試しながら変えていけます。

---

## 20. メーターで音を見る

パイプラインの途中に**メーター**を置くと、その地点の音がエディタに表示されます。音は変わりません。

```stater
state main {
    lane pad {
        osc.saw(freq: 110)
            |> meter.scope()
            |> filter.lowpass(cutoff: knob(800, 100..5000, exp))
            |> meter.spectrum()
            |> gain(0.25)
            |> meter.level()
            |> out
    }
    lane arp {
        pattern: seq(a4, e5, c5, e5) |> meter.keys()
        voice { synth.va(preset: pluck) |> out }
    }
}
```

| メーター | 表示 |
|---|---|
| `meter.level()` | 音量 |
| `meter.scope()` | 波形 |
| `meter.spectrum()` | 周波数ごとの強さ |
| `meter.keys()` | 鳴った音を鍵盤で光らせる（パターンの後ろに置く） |

ノブを回しながら `meter.spectrum()` を見ると、フィルターが何をしているかがよくわかります。

---

## 21. 次に読むもの

- [`examples/`](../examples/) のサンプル曲
  - `demo.stater`：ステートの自動遷移
  - `knobs.stater`：ノブとボタン
  - `showcase.stater`：ノブ・ボタン・メーター・バス・遷移のまとめ
  - `synth.stater`：`synth.va` の機能
  - `fm.stater`：`synth.fm` の全プリセットめぐりと、ノブで FM を作る実験室
  - `dirt.stater`：Dirt-Samples を使った例
- [`language.md`](./language.md)：言語仕様の全体（部品の引数の一覧、`synth.va`・`synth.fm` のすべての引数など）
- [`editor.md`](./editor.md)：エディタの機能

楽しい演奏を！
