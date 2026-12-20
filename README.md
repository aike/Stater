# Stater

*[日本語](./README-ja.md)*

A state-oriented live coding language for generative music, implemented in Rust.
The language design and semantics are specified in [`docs/language.md`](./docs/language.md).
A step-by-step tutorial (in Japanese) is in [`docs/tutorial.md`](./docs/tutorial.md).

## Build & run

```
cargo build --release
cargo run --release -- examples/demo.stater
```

The engine opens the system's default audio output device, parses the given
`.stater` file, and starts playing from its `entry` state (or the first
defined state if `entry` is omitted). While it's running, edit and save the
file — it is watched and hot-reloaded automatically, following the rules in
`docs/language.md` §7.2 (structural changes to the active state apply at its next loop
boundary; `on`-clause changes apply at the next bar; a broken edit is rejected
and the last valid program keeps playing).

While running, a status line at the bottom of the terminal shows the current
state, loop count, bar, and beat, updated in place (via cursor control, so it
never scrolls the log above it). Pass `--no-status` to turn it off:

```
cargo run --release -- examples/demo.stater --no-status
```

## Playing from the editor

```
./run.sh                       # reopens the last file (a new document the first time)
./run.sh path/to/file.stater
```

On Windows, use `run.cmd` (or `.\run.ps1` from PowerShell) with the same arguments.

This starts Live Coding Editor, the dedicated editor, which in turn starts the engine (`stater --serve`) as a separate process.
They talk over the WebSocket protocol (lcp) defined in [`docs/protocol.md`](./docs/protocol.md).

To start the editor without `run.sh`, build the engine once, then run the editor in dev mode from `editor/`:

```
cargo build --release -p stater    # at the repository root; the editor starts this engine
cd editor
npm install                        # first time only
npm run tauri dev                  # reopens the last file (a new document the first time)
LCEDITOR_OPEN=/abs/path/to/file.stater npm run tauri dev   # open a given file
```

Rebuild the engine (`cargo build --release -p stater`) after changing its code. To use an engine you started yourself
(`cargo run --release -- --serve`), set `LCEDITOR_ENGINE=none`.
Nothing plays at first. `⌘↵` evaluates the block under the cursor (a `state`, `fn`, `bus`, `let`, …) and
`⌘⇧↵` evaluates the whole document; playback starts from the `entry` state.

| Key | Action |
|---|---|
| `⌘↵` | evaluate the block(s) under the cursor or selection |
| `⇧↵` | evaluate the block(s) touching the current line |
| `⌘⇧↵` | evaluate the whole document |
| `⌘L` | live command field (`fadeto(build, 8bars)` etc.; `↑` `↓` history, `Esc` back) |
| `⌘M` / `⌘⇧M` | mute / solo the lane at the cursor (20 ms fade); cleared when the state changes |
| `⌘1`–`⌘9` | switch to the n-th state at the next bar (same as ⌘-clicking it in the header) |
| `⌘.` / `⌘⇧.` | hush / panic (also cuts reverb tails) |
| `⌘=` (or `⌘+`) / `⌘-` / `⌘0` | font size up / down / reset |
| `⌃⌘F` / `⌘⇧F` | fullscreen / performance mode (fullscreen, larger text, console hidden, cursor line emphasized) |

On Windows, read `⌘` as `Ctrl`, except fullscreen, which is `F11` (`Ctrl+F` is find).

Unsaved changes are autosaved every 3 seconds to `.<name>.autosave` next to the file; if the editor quits without saving, it offers to restore them the next time the file is opened.

Knobs: write `knob(value, min..max, exp)` wherever a number goes (e.g. `cutoff: knob(800, 100..5000, exp)`). Evaluate once, then turning the knob changes the sound immediately and writes the value back into the text. For rhythms, `pattern: beat("x.x. x.xX")` shows a TR-606-style row of step buttons (click: on/off, Shift+click: accent). See `docs/language.md` §6.1 and §5.2.1, and `examples/knobs.stater`. `examples/showcase.stater` puts knobs, step buttons, meters, buses and state transitions together.

The header lists the states (with any pending transition and the bars left until it), tempo, bar within the loop, `loop_count` and a master meter, plus the lanes of the playing state and the buses, each with a level meter (M / S buttons mute / solo). Beat dots and the playing step of each `beat(...)` row follow the engine's clock.

Meters: put `meter.level()`, `meter.scope()` or `meter.spectrum()` anywhere in a pipeline (e.g. `osc.saw() |> meter.scope() |> filter.lowpass() |> out`); the editor draws a live meter in its place. Put `|> meter.keys()` after a lane's pattern (`pattern: seq(a4, e5, c5) |> meter.keys()`) to see the notes it plays light up on a small keyboard. See `docs/language.md` §6.2.

Syntax errors are underlined while you type. The bar on the left shows each block's state (green: applied,
blinking yellow: waiting for the loop end, red: error, grey: muted lane, striped: edited since it was evaluated).

## Samples (Dirt-Samples)

`sample("bd:3")` plays the 4th file (counting from 0, in name order) of the `bd` folder, as in TidalCycles; `sample("dirt/sn:1")` names the collection too, and a path ending in `.wav` still works as before. To get TidalCycles' Dirt-Samples (about 230 MB, not part of this repo):

```sh
stater samples install dirt   # or: cargo run --release -p stater -- samples install dirt
stater samples list           # collections Stater searches, in order
stater samples list dirt      # folders and file counts
```

Stater searches, in order: the document's `samples: "./kit", ...` folders, `$STATER_SAMPLES` (`:`-separated), the standard folder (`~/Library/Application Support/Stater/samples/` on macOS, where `install` puts them), and SuperDirt's Dirt-Samples if SuperCollider has it. See `docs/language.md` §5.3.1 and `examples/dirt.stater`.

## Synth

`synth.va(...)` is a polyphonic virtual-analog synth voice: two PolyBLEP oscillators (unison, sub, noise, sync, FM, ring), a ZDF ladder / SVF filter, amp and filter envelopes, an LFO, and a built-in delay and reverb (very long decays, freeze, and shimmer). Presets bundle the sound and its effects: `warm_pad`, `brass`, `pluck`, `lead`, `bass`, `strings`, `bell`, `sweep`, `shimmer_pad`; any argument overrides the preset. Triggered lanes take `poly:`, `gate:`, `mono:` and `glide:` between `rate:` and `voice`.

`synth.fm(...)` is a 4-operator FM (phase modulation) synth with 8 algorithms, op4 self-feedback, sine/saw/square operators, per-operator envelopes and velocity, unison, an optional filter, and the same delay and reverb. Presets: `e_piano`, `bell`, `fm_bass`, `brass`, `organ`, `marimba`, `metal`, `kick`, `glass_pad`, `growl`, plus thick unison sounds `thick_pad`, `fat_bass`, `wide_lead`, `fm_strings`.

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

See `docs/language.md` §5.1.3, §8.8 and §8.9, `examples/synth.stater`, and `examples/fm.stater` (a tour of every FM preset).

## Short lanes

Everything inside a lane is optional. `pattern:` defaults to one hit at the start of each bar, `rate:` to `1/16`, and `voice` to a short sine blip at the note's pitch (440 Hz for steps without a note). So `lane ping {}` plays 440 Hz once a bar and `lane arp { pattern: seq(c4, e4, g4) }` plays a sine arpeggio in sixteenths. The settings may come in any order. See `docs/language.md` §5.1.

## Chords and scales

A chord name such as `c4'm7` (root note, `'`, chord type) is a list of notes: `seq(c4'm7)` plays them one by one, `choice(c4'm7)` picks one each step. `<...>` packs notes into one chord played together: `seq(<a3'm7>, <a2, d3'7>)`. `scale(a3, minor, octaves: 2)` is the notes of a scale, and `chords("Am7 D7 | Gmaj7")` writes a chord progression, one chord per step. `[e4, g#4]` is a list of notes, and `let` can name notes, lists and chords for use in patterns: `let jimihen_code = <[e4, g#4, d5, g5]>` then `seq(jimihen_code, ~)`. See `docs/language.md` §5.2.2.

List functions reshape lists: `pick`, `deal`, `shuffle`, `walk`, `rep`, `rev`, `rotate`, `updown`, `stutter`, `interleave`, `transpose`, `oct`, `take`, `drop` (e.g. `seq(pick(scale(a3, minor), 8))`, `seq(rep(<a3'm7>, 3), rep(~, 5))`). Randomness (these and `choice`/`prob`) comes from the lane's `seed:`, so every loop plays the same order; `seed: loop_count` changes it every loop and `seed: knob(3, 0..99)` lets you audition variations. See `docs/language.md` §5.2.3.

## Reusable lanes (`def lane`)

`def lane name(param = default, ...) { ... }` defines a whole lane (pattern, rate, voice settings and voice) once; a state uses it with `lane name`, `lane name(param: value)` or `lane mylane = name(...)`. It is a macro: a state picks up the def's current text when that state is evaluated, so editing a def changes nothing until you evaluate the states that use them (they get the "edited" mark). Knobs inside the def are one shared knob; knobs passed as arguments belong to that state. Patterns can be passed as arguments. See `docs/language.md` §4.5.

## Project layout

This repository is a Cargo workspace containing the language, the sound engine and the editor.

```
crates/lcp/           editor <-> engine protocol (lcp) message types, language-neutral
crates/stater-core/   language + DSP + runtime (library, no I/O)
  src/lang/           lexer.rs, parser.rs, ast.rs, outline.rs (top-level item splitting)
  src/session.rs      document model for the editor (per-block analysis, partial evaluation)
  src/dsp/            unit generators and graph.rs (Pipeline AST -> node chains)
  src/pattern.rs      seq / euclidean / choice / prob pattern engine
  src/transport.rs    per-state-instance tempo/bar/loop clock
  src/runtime/        the Engine: state instances, on-clauses, transitions, hot-reload diffing
crates/stater/        the `stater` binary: CLI, cpal audio output, notify file watching, status line, `--serve` lcp server
editor/               lceditor, the dedicated live-coding editor (Tauri + TypeScript)
docs/tutorial.md      step-by-step tutorial (Japanese)
docs/language.md      language specification
docs/protocol.md      editor <-> engine protocol (L1, live commands, L2 — knobs, mute/solo — and L3 — clock, meters — implemented)
docs/editor.md        editor specification
examples/             .stater examples
```

`cargo build` / `cargo run` at the root target the engine only; run the editor with `./run.sh`, or `npm run tauri dev` in `editor/` (see `editor/README.md`).

## Known simplifications vs. the spec (v1)

This is a from-scratch, single-pass implementation, so a few corners of
`docs/language.md` are implemented as a deliberately simpler subset rather than in
full:

- **Hot-reload granularity is two-tier, not three-tier.** The spec describes
  continuous numeric parameters ramping in immediately (~30ms) while only
  structural changes wait for the next loop boundary. This implementation
  defers *all* audio-graph edits to the active state's lanes to the next loop
  boundary (still glitch-free, just less immediate for a lone number tweak);
  only `on`-clause edits get the faster, bar-quantized path described in the
  spec. Implementing true in-place parameter ramping would require every unit
  generator to expose a live-patchable parameter interface, which was out of
  scope for this pass. Unchanged lanes within an edited state are detected via
  a structural diff and are *not* rebuilt, so their oscillator phase/filter
  state/voices survive an edit to a sibling lane.
- **`goto`'s tail behavior is approximate.** Per spec, a hard `goto` should let
  already-sounding notes ring out naturally while suppressing new triggers.
  This is implemented (triggered lanes stop scheduling new voices, continuous
  lanes mute immediately, existing voices play out their envelope/sample
  tail), bounded by a safety cutoff (at least 8 seconds, longer while a
  reverb tail is still ringing, up to 5 minutes).
- **Interrupting an in-flight crossfade** with a brand new transition isn't
  implemented; a new request is queued and takes effect once the current
  crossfade finishes.
- **`fx.reverb` / `fx.chorus`** are compact from-scratch implementations
  (a 4-comb + 2-allpass Schroeder-style reverb; a single modulated delay line
  for chorus), not tuned against a reference implementation.
