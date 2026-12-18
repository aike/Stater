//! リストの関数と、レーンの seed（language.md §5.2.3）
use std::path::PathBuf;

use stater_core::lang::ast::{LaneKind, PatternExpr, PatternToken};
use stater_core::lang::lists::{eval_items, SeedRng};
use stater_core::lang::parser::parse_source;
use stater_core::runtime::{Engine, EngineEvent};
use stater_core::session::{analyze, Session};

fn src(pattern: &str, extra: &str) -> String {
    format!("state a {{\n loop_bars: 2\n lane l {{\n  pattern: {pattern} |> meter.keys(range: c3..c6)\n  rate: 1/4\n  gate: 0.5\n{extra}  voice {{ osc.sine(freq: note.hz) |> eg.adsr(a: 0.001, d: 0.01, s: 1, r: 0.01) |> gain(0.05) |> out }}\n }}\n}}\n")
}

fn show(t: &PatternToken) -> String {
    match t {
        PatternToken::Pitch(p) => p.midi.to_string(),
        PatternToken::Chord(c) => format!("<{}>", c.pitches().map(|p| p.midi.to_string()).collect::<Vec<_>>().join(" ")),
        PatternToken::Rest => "~".into(),
        PatternToken::Hit => "x".into(),
        PatternToken::Num(v) => v.to_string(),
    }
}

/// パターンを種 `seed` で計算した並び
fn list(pattern: &str, seed: u64) -> String {
    let p = parse_source(&src(pattern, "")).unwrap_or_else(|e| panic!("{pattern}: {e}"));
    let LaneKind::Triggered { pattern: pe, .. } = &p.states[0].lanes[0].kind else { panic!() };
    let toks = match pe {
        PatternExpr::Seq(t) | PatternExpr::Choice(t) => t.clone(),
        PatternExpr::Dynamic { items, .. } => eval_items(items, &mut SeedRng::new(seed)).unwrap(),
        other => panic!("{other:?}"),
    };
    toks.iter().map(show).collect::<Vec<_>>().join(" ")
}

fn err(pattern: &str) -> String {
    parse_source(&src(pattern, "")).map(|_| ()).unwrap_err()
}

#[test]
fn fixed_list_functions() {
    assert_eq!(list("seq(rep(c4, 3))", 0), "60 60 60");
    assert_eq!(list("seq(rep([c4, ~], 2))", 0), "60 ~ 60 ~");
    assert_eq!(list("seq(rep(<c4'maj>, 2), rep(~, 2))", 0), "<60 64 67> <60 64 67> ~ ~");
    assert_eq!(list("seq(rev(c4'maj7))", 0), "71 67 64 60");
    assert_eq!(list("seq(rotate([c4, d4, e4, f4], 1))", 0), "62 64 65 60");
    assert_eq!(list("seq(rotate([c4, d4, e4, f4], -1))", 0), "65 60 62 64");
    assert_eq!(list("seq(updown(c4'maj7))", 0), "60 64 67 71 67 64");
    assert_eq!(list("seq(stutter([c4, e4], 2))", 0), "60 60 64 64");
    assert_eq!(list("seq(interleave([c4, e4, g4], [c5]))", 0), "60 72 64 67");
    assert_eq!(list("seq(transpose([c4, <c4'maj>, ~], 2))", 0), "62 <62 66 69> ~");
    assert_eq!(list("seq(oct(c4'm, -1))", 0), "48 51 55");
    assert_eq!(list("seq(take(scale(c4, major), 3), drop([c4, d4, e4], 2))", 0), "60 62 64 64");
    // 結合は [...] の中に並べるだけ。休みや x も入る
    assert_eq!(list("seq([c4'm, ~, x, [e4, g4]])", 0), "60 63 67 ~ x 64 67");
    // 入れ子
    assert_eq!(list("seq(rev(rep(take(c4'maj7, 2), 2)))", 0), "64 60 64 60");
}

#[test]
fn random_list_functions() {
    // pick：被りあり、要素はリストの中から
    let p = list("seq(pick([c4, e4, g4], 16))", 1);
    assert_eq!(p.split(' ').count(), 16);
    assert!(p.split(' ').all(|n| ["60", "64", "67"].contains(&n)), "{p}");
    // deal：被りなし
    let d = list("seq(deal(scale(c4, major), 5))", 2);
    let mut v: Vec<&str> = d.split(' ').collect();
    assert_eq!(v.len(), 5);
    v.sort();
    v.dedup();
    assert_eq!(v.len(), 5, "{d}");
    // shuffle：並べ替えただけ
    let s = list("seq(shuffle(scale(c4, major)))", 3);
    let mut sv: Vec<i32> = s.split(' ').map(|n| n.parse().unwrap()).collect();
    sv.sort();
    assert_eq!(sv, [60, 62, 64, 65, 67, 69, 71]);
    // walk：毎回となりへ
    let w: Vec<i32> = list("seq(walk(scale(c4, major, octaves: 2), 32))", 4).split(' ').map(|n| n.parse().unwrap()).collect();
    let sc = [60, 62, 64, 65, 67, 69, 71, 72, 74, 76, 77, 79, 81, 83];
    for pair in w.windows(2) {
        let (a, b) = (sc.iter().position(|x| *x == pair[0]).unwrap(), sc.iter().position(|x| *x == pair[1]).unwrap());
        assert_eq!(a.abs_diff(b), 1, "{w:?}");
    }
    // 和音にもできる
    assert_eq!(list("seq(<deal(c4'maj7, 3)>)", 5).matches(' ').count(), 2);
    // 同じ種なら同じ、違う種なら（たいてい）違う
    assert_eq!(list("seq(shuffle(scale(c4, chromatic)))", 7), list("seq(shuffle(scale(c4, chromatic)))", 7));
    assert_ne!(list("seq(shuffle(scale(c4, chromatic)))", 7), list("seq(shuffle(scale(c4, chromatic)))", 8));
}

#[test]
fn list_function_errors() {
    assert!(err("seq(deal([c4, e4], 3))").contains("deal: n must be 1 to 2"), "{}", err("seq(deal([c4, e4], 3))"));
    assert!(err("seq(pick([], 3))").contains("the list is empty"));
    assert!(err("seq(rep(c4))").contains("usage: rep(x, n)"));
    assert!(err("seq(interleave(c4'maj))").contains("usage: interleave"));
    assert!(err("seq(<rep(~, 2)>)").contains("a chord <...> holds"), "{}", err("seq(<rep(~, 2)>)"));
    assert!(err("seq(<pick(scale(c2, chromatic, octaves: 3), 20)>)").contains("at most 16"));
}

/// 各ステップ（0.5 秒ごと）に光った鍵盤（MIDI 番号）。`loops` 回の loop（8 ステップずつ）
fn played(src: &str, loops: usize) -> Vec<Vec<i32>> {
    const SR: f64 = 4000.0;
    let a = analyze(src);
    assert!(a.diagnostics.iter().all(|d| d.severity != stater_core::session::Severity::Error), "{:?}", a.diagnostics);
    let ids: Vec<String> = a.blocks.iter().map(|b| b.id.clone()).collect();
    let s = Session::new();
    let p = s.prepare(&a, &ids).unwrap();
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    e.apply_eval(&p.program, 1, &p.start_candidates, &p.control_values).unwrap();
    let mut frames: Vec<(f64, Vec<i32>)> = Vec::new();
    let mut t = 0.0;
    for _ in 0..(loops as f64 * 4.0 * SR) as usize / 32 {
        for _ in 0..32 {
            e.process_sample();
        }
        t += 32.0 / SR;
        for ev in e.drain_events() {
            if let EngineEvent::Meters { levels, .. } = ev {
                for (_, v) in levels.into_iter().filter(|(k, _)| k.ends_with(".keys")) {
                    let (lo, n) = (v[0] as i32, v[1] as usize);
                    frames.push((t, (0..n).filter(|i| v[4 + i] > 0.5).map(|i| lo + i as i32).collect()));
                }
            }
        }
    }
    (0..loops * 8)
        .map(|k| {
            let at = k as f64 * 0.5 + 0.12;
            frames.iter().find(|(ft, _)| *ft >= at).map(|(_, v)| v.clone()).unwrap_or_default()
        })
        .collect()
}

#[test]
fn random_repeats_every_loop_by_default() {
    let notes = "seq(shuffle([c4, d4, e4, f4, g4, a4, b4, c5]))";
    let p = played(&src(notes, ""), 2);
    assert!(p.iter().all(|s| s.len() == 1), "{p:?}");
    assert_eq!(p[..8], p[8..], "same order every loop");
    // choice も seed に従う
    let p = played(&src("choice(c4, e4, g4, b4, d5)", ""), 2);
    assert_eq!(p[..8], p[8..]);
    // seed を変えると別の並び
    let other = played(&src(notes, "  seed: 5\n"), 1);
    assert_ne!(played(&src(notes, ""), 1), other);
}

#[test]
fn seed_loop_count_changes_every_loop() {
    let notes = "seq(shuffle([c4, d4, e4, f4, g4, a4, b4, c5]))";
    let p = played(&src(notes, "  seed: loop_count\n"), 2);
    assert_ne!(p[..8], p[8..]);
    // % 2：2 通りを交互に
    let p = played(&src(notes, "  seed: loop_count % 2\n"), 3);
    assert_ne!(p[..8], p[8..16]);
    assert_eq!(p[..8], p[16..]);
}

#[test]
fn seed_knob_and_let_functions() {
    let a = analyze(&src("seq(pick(c4'm7, 8))", "  seed: knob(3, 0..99)\n"));
    assert!(a.blocks.iter().flat_map(|b| &b.controls).any(|c| c.id == "a.l.seed"), "{:?}", a.blocks.iter().flat_map(|b| &b.controls).map(|c| &c.id).collect::<Vec<_>>());
    // let にリストの関数を書いて、パターンで使う
    // 6 + 2 = 8 ステップ（loop と同じ長さ）
    let s = format!("let mel = take(shuffle(scale(c4, major)), 6)\nlet two = rep(<c4'maj>, 2)\n{}", src("seq(mel, two)", ""));
    let a = analyze(&s);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let p = played(&s, 2);
    assert_eq!(p[..8], p[8..]);
    assert_eq!(p[6], [60, 64, 67]);
    assert_eq!(p[7], [60, 64, 67]);
}
