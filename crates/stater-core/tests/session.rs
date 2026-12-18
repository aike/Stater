use stater_core::lang::outline::ItemKind;
use stater_core::session::{analyze, Session, Severity};

const SRC: &str = "tempo: 124\nentry: intro\n\nfn pluck(freq) {\n    osc.triangle(freq: freq) |> eg.perc(decay: 0.1)\n}\n\nstate intro {\n    loop_bars: 4\n    lane pad {\n        osc.saw(freq: 110) |> gain(0.2) |> out\n    }\n}\n\nstate build {\n    loop_bars: 8\n    lane pad {\n        osc.saw(freq: 220) |> out\n    }\n}\n";

#[test]
fn splits_into_named_blocks() {
    let a = analyze(SRC);
    let ids: Vec<_> = a.blocks.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, ["tempo", "entry", "pluck", "intro", "build"]);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let intro = a.block("intro").unwrap();
    assert_eq!(intro.kind, ItemKind::State);
    assert!(SRC[intro.start..intro.end].starts_with("state intro"));
    assert!(SRC[intro.start..intro.end].ends_with('}'));
}

#[test]
fn syntax_error_is_local_to_its_block() {
    let broken = SRC.replace("osc.saw(freq: 110)", "osc.saw(freq: )");
    let a = analyze(&broken);
    assert_eq!(a.blocks.len(), 5);
    assert!(a.block("intro").unwrap().decl.is_none());
    assert!(a.block("build").unwrap().decl.is_some());
    let d = &a.diagnostics[0];
    assert_eq!(d.severity, Severity::Error);
    assert_eq!(d.block_id.as_deref(), Some("intro"));
    // エラー位置は文書全体のバイト位置
    assert_eq!(&broken[d.start..d.end], ")");
}

#[test]
fn bad_character_does_not_hide_later_blocks() {
    let broken = SRC.replace("loop_bars: 4", "loop_bars: 4 @");
    let a = analyze(&broken);
    assert_eq!(a.blocks.len(), 5);
    assert!(a.block("build").unwrap().decl.is_some());
}

#[test]
fn cursor_selects_enclosing_block() {
    let a = analyze(SRC);
    let pos = SRC.find("osc.saw(freq: 220)").unwrap();
    assert_eq!(a.blocks_in_range(pos, pos), ["build"]);
    let between = SRC.find("\n\nstate build").unwrap() + 1;
    assert!(a.blocks_in_range(between, between).is_empty());
}

#[test]
fn partial_eval_uses_committed_versions_of_other_blocks() {
    let mut s = Session::new();
    let a = analyze(SRC);
    // intro だけ評価：未評価の build は含めず、fn / tempo / entry は参照用に含める
    let p = s.prepare(&a, &["intro".into()]).unwrap();
    assert_eq!(p.program.states.len(), 1);
    assert_eq!(p.program.tempo, 124.0);
    assert_eq!(p.program.fns.len(), 1);
    assert_eq!(p.start_candidates, ["intro"]);
    s.commit(p.commits);

    // tempo を書き換えたが、build だけ評価した → tempo は評価済みの 124 のまま
    let edited = SRC.replace("tempo: 124", "tempo: 90");
    let a2 = analyze(&edited);
    let p2 = s.prepare(&a2, &["build".into()]).unwrap();
    assert_eq!(p2.program.tempo, 124.0);
    assert_eq!(p2.program.states.len(), 2);
}

#[test]
fn eval_of_broken_block_fails_atomically() {
    let s = Session::new();
    let broken = SRC.replace("osc.saw(freq: 110)", "osc.saw(freq: )");
    let a = analyze(&broken);
    let errs = s.prepare(&a, &["intro".into(), "build".into()]).unwrap_err();
    assert_eq!(errs.len(), 1);
}

#[test]
fn duplicate_names_get_distinct_ids() {
    let src = "fn pad(x) { osc.sine(freq: x) }\nstate pad {\n loop_bars: 1\n}\n";
    let a = analyze(src);
    let ids: Vec<_> = a.blocks.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, ["pad", "state:pad"]);
}

#[test]
fn live_command_parses() {
    use stater_core::lang::parser::parse_command;
    assert!(parse_command("fadeto(build, 8bars)").is_ok());
    assert!(parse_command("goto(drop, bar)").is_ok());
    assert!(parse_command("goto(drop) extra").is_err());
}
