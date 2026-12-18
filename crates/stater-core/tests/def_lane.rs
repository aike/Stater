//! `def lane`（レーンのマクロ。language.md §4.5）

use std::path::PathBuf;

use stater_core::lang::ast::{LaneKind, PatternExpr};
use stater_core::lang::outline::ItemKind;
use stater_core::lang::parser::parse_source;
use stater_core::runtime::Engine;
use stater_core::session::{analyze, ItemDecl, Session};

const SRC: &str = r#"tempo: 120
entry: a

def lane bassline(notes = seq(a1, ~, a1, a2), cutoff = 400, step = 1/8, g = 0.9) {
    pattern: notes
    rate: step
    mono: true
    gate: g
    voice { synth.va(preset: bass, cutoff: cutoff, level: knob(0.5)) |> out }
}

def lane drone(f) {
    osc.sine(freq: f) |> gain(0.1) |> out
}

state a {
    loop_bars: 1
    lane bassline
    lane hum = drone(f: 110)
}

state b {
    loop_bars: 1
    lane bass = bassline(notes: seq(e1, e2), cutoff: knob(900, 100..2000, exp), step: 1/16, g: 0.5)
    lane sub = bassline(cutoff: 120)
}
"#;

fn state<'a>(a: &'a stater_core::session::Analysis, id: &str) -> &'a stater_core::lang::ast::StateDecl {
    match a.block(id).unwrap().decl.as_ref().unwrap() {
        ItemDecl::State(s) => s,
        _ => panic!(),
    }
}

#[test]
fn def_blocks_are_definitions_and_states_expand() {
    let a = analyze(SRC);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    assert_eq!(a.block("bassline").unwrap().kind, ItemKind::Def);
    assert_eq!(a.block("a").unwrap().uses, ["bassline", "drone"]);

    let b = state(&a, "b");
    let bass = &b.lanes[0];
    assert_eq!(bass.name, "bass");
    assert_eq!(bass.from_def.as_deref(), Some("bassline"));
    match &bass.kind {
        LaneKind::Triggered { pattern: PatternExpr::Seq(steps), rate, opts, voice, .. } => {
            assert_eq!(steps.len(), 2);
            assert_eq!(*rate, (1, 16));
            assert!(opts.mono);
            assert_eq!(opts.gate, 0.5);
            let dbg = format!("{voice:?}");
            assert!(!dbg.contains("Ident(\"cutoff\")"), "parameter substituted: {dbg}");
        }
        other => panic!("{other:?}"),
    }
    // 既定値のまま
    match &state(&a, "a").lanes[0].kind {
        LaneKind::Triggered { pattern: PatternExpr::Seq(steps), rate, .. } => {
            assert_eq!(steps.len(), 4);
            assert_eq!(*rate, (1, 8));
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(state(&a, "a").lanes[1].kind, LaneKind::Continuous(_)));
}

#[test]
fn knobs_in_def_are_shared_and_knobs_in_arguments_belong_to_the_state() {
    let a = analyze(SRC);
    let ids: Vec<&str> = a.blocks.iter().flat_map(|b| b.controls.iter().map(|c| c.id.as_str())).collect();
    // def の中のノブは 1 つ（def のブロックに出る）、呼ぶ側の引数のノブはステートのもの
    assert!(ids.contains(&"bassline.synth.va.level"), "{ids:?}");
    assert!(ids.contains(&"b.bass.cutoff"), "{ids:?}");
    assert_eq!(ids.iter().filter(|i| i.contains("level")).count(), 1, "{ids:?}");
    assert_eq!(a.block("bassline").unwrap().controls.len(), 1);
    // 展開したレーンは def のノブ ID を使う
    let dbg = format!("{:?}", state(&a, "b").lanes[1].kind);
    assert!(dbg.contains("bassline.synth.va.level"), "{dbg}");
}

#[test]
fn editing_the_def_changes_the_expanded_state() {
    let a = analyze(SRC);
    let mut s = Session::new();
    let p = s.prepare(&a, &["a".to_string()]).unwrap();
    s.commit(p.commits);
    assert!(s.committed_matches(a.block("a").unwrap()));
    let edited = analyze(&SRC.replace("preset: bass,", "preset: lead,"));
    // def を書き換えると、それを使うステートは「評価後に変更あり」
    assert!(!s.committed_matches(edited.block("a").unwrap()));
    // ノブの値だけの変更は「変更あり」にならない
    let knob_only = analyze(&SRC.replace("knob(0.5)", "knob(0.7)"));
    assert!(s.committed_matches(knob_only.block("a").unwrap()));
}

#[test]
fn errors_point_at_the_call_site() {
    let cases = [
        ("lane bassline\n", "lane nope\n", "no 'def lane nope'"),
        ("cutoff: 120)", "cutof: 120)", "has no parameter 'cutof'"),
        ("lane hum = drone(f: 110)", "lane hum = drone()", "needs 'f:'"),
        ("step: 1/16", "step: 3", "used as rate"),
        ("notes: seq(e1, e2)", "notes: 7", "used as pattern"),
    ];
    for (from, to, msg) in cases {
        let src = SRC.replacen(from, to, 1);
        let a = analyze(&src);
        let d = a.diagnostics.iter().find(|d| d.message.contains(msg)).unwrap_or_else(|| panic!("{msg}: {:?}", a.diagnostics));
        assert!(src[d.start..d.end].starts_with("lane"), "{:?}", &src[d.start..d.end]);
    }
    // def に構文エラーがあれば、使っているステートもそう知らせる
    let a = analyze(&SRC.replace("rate: step", "rate: "));
    assert!(a.diagnostics.iter().any(|d| d.message.contains("def lane 'bassline' has errors")), "{:?}", a.diagnostics);
}

#[test]
fn pattern_parameter_cannot_be_used_in_an_expression() {
    let src = "def lane x(p = seq(c3)) {\n osc.sine(freq: p) |> out\n}\nstate s {\n lane x\n}\n";
    let a = analyze(src);
    assert!(a.diagnostics.iter().any(|d| d.message.contains("'p' is a pattern")), "{:?}", a.diagnostics);
}

#[test]
fn whole_file_parse_expands_and_plays_offline() {
    let program = parse_source(SRC).unwrap();
    assert!(program.states.iter().all(|s| s.lanes.iter().all(|l| !matches!(l.kind, LaneKind::Use(_)))));
    // エディタと同じ流れで評価して、オフラインで鳴らす（スピーカーには出さない）
    let a = analyze(SRC);
    let s = Session::new();
    let ids: Vec<String> = a.blocks.iter().map(|b| b.id.clone()).collect();
    let p = s.prepare(&a, &ids).unwrap();
    assert!(p.program.def_lanes.is_empty());
    let mut e = Engine::new_idle(PathBuf::from("."), 8000.0);
    e.apply_eval(&p.program, 1, &p.start_candidates, &p.control_values).unwrap();
    let mut peak = 0.0f32;
    for _ in 0..8000 {
        let (l, r) = e.process_sample();
        peak = peak.max(l.abs()).max(r.abs());
    }
    assert!(peak > 0.01 && peak < 1.0, "{peak}");
}
