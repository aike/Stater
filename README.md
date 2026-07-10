# Stater

*[日本語](./README-ja.md)*

A state-oriented live coding language for generative music, implemented in Rust.
The language design and semantics are specified in [`SPEC.md`](./SPEC.md).

## Build & run

```
cargo build --release
cargo run --release -- examples/demo.stater
```

The engine opens the system's default audio output device, parses the given
`.stater` file, and starts playing from its `entry` state (or the first
defined state if `entry` is omitted). While it's running, edit and save the
file — it is watched and hot-reloaded automatically, following the rules in
`SPEC.md` §7.2 (structural changes to the active state apply at its next loop
boundary; `on`-clause changes apply at the next bar; a broken edit is rejected
and the last valid program keeps playing).

While running, a status line at the bottom of the terminal shows the current
state, loop count, bar, and beat, updated in place (via cursor control, so it
never scrolls the log above it). Pass `--no-status` to turn it off:

```
cargo run --release -- examples/demo.stater --no-status
```

## Project layout

- `src/lexer.rs`, `src/parser.rs`, `src/ast.rs` — tokenizer, recursive-descent
  parser, and AST for the Stater language.
- `src/pattern.rs` — `seq` / `euclidean` / `choice` / `prob` pattern engine.
- `src/engine/` — the DSP unit generators (oscillators, filters, envelope
  generators, effects, LFOs, sample playback) and the `graph.rs` compiler that
  turns a lane/bus/voice `Pipeline` AST into a runnable node chain.
- `src/transport.rs` — per-state-instance tempo/bar/loop clock.
- `src/runtime/state_machine.rs` — the `Engine`: state instances, `on`-clause
  evaluation, `goto`/`fadeto` transition timing and crossfade mixing, and the
  hot-reload diff/apply logic.
- `src/main.rs` — CLI, `cpal` audio output, and the `notify`-based file
  watcher that feeds re-parsed programs to the audio thread.
- `src/status.rs` — the in-place, non-scrolling terminal status line
  (`crossterm`-based), shared between the watcher, audio, and display
  threads so log lines and the status line never garble each other.

## Known simplifications vs. the spec (v1)

This is a from-scratch, single-pass implementation, so a few corners of
`SPEC.md` are implemented as a deliberately simpler subset rather than in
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
  tail), bounded by an 8-second safety cutoff.
- **Interrupting an in-flight crossfade** with a brand new transition isn't
  implemented; a new request is queued and takes effect once the current
  crossfade finishes.
- **`fx.reverb` / `fx.chorus`** are compact from-scratch implementations
  (a 4-comb + 2-allpass Schroeder-style reverb; a single modulated delay line
  for chorus), not tuned against a reference implementation.
- **`let` array literals** (e.g. `let scale = [0, 2, 3, ...]`) parse but
  aren't consumed by anything yet — the spec itself marks this as
  forward-looking (§4.2).
