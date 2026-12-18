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

#[test]
fn knobs_get_path_ids_and_document_positions() {
    let src = "// 日本語\nstate intro {\n  lane pad {\n    osc.saw(freq: 110)\n      |> filter.lowpass(cutoff: knob(800, 100..5000, exp))\n      |> gain(knob(0.25, step: 0.05))\n      |> out\n  }\n}\n";
    let a = analyze(src);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let b = a.block("intro").unwrap();
    assert_eq!(b.lanes[0].id, "intro.pad");
    assert!(src[b.lanes[0].start..b.lanes[0].end].starts_with("lane pad"));
    let ids: Vec<_> = b.controls.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["intro.pad.filter.lowpass.cutoff", "intro.pad.gain.0"]);
    let c = &b.controls[0];
    assert_eq!(&src[c.start..c.end], "knob(800, 100..5000, exp)");
    assert_eq!(&src[c.value_start..c.value_end], "800");
    assert_eq!((c.min, c.max, c.precision, c.label.as_str()), (100.0, 5000.0, 0, "cutoff"));
    assert_eq!(b.controls[1].precision, 2);
    assert_eq!(b.controls[1].label, "gain");
}

#[test]
fn knob_ids_do_not_shift_when_another_knob_is_added() {
    let before = "state s {\n lane l {\n  osc.saw(freq: 110) |> gain(knob(0.5)) |> out\n }\n}\n";
    let after = before.replace("osc.saw(freq: 110)", "osc.saw(freq: knob(110, 50..500))");
    let ids = |src: &str| analyze(src).block("s").unwrap().controls.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(before), ["s.l.gain.0"]);
    assert_eq!(ids(&after), ["s.l.osc.saw.freq", "s.l.gain.0"]);
}

#[test]
fn knob_errors() {
    let bad = |src: &str| {
        let a = analyze(src);
        a.diagnostics.first().map(|d| d.message.clone()).unwrap_or_default()
    };
    assert!(bad("let x = knob(0.5)\n").contains("let"));
    assert!(bad("state s {\n lane l { osc.saw(freq: knob(800)) |> out }\n}\n").contains("range"));
    assert!(bad("state s {\n lane l { osc.saw(freq: knob(9000, 100..5000)) |> out }\n}\n").contains("outside"));
    assert!(bad("state s {\n lane l { osc.saw(freq: knob(x)) |> out }\n}\n").contains("number literal"));
}

#[test]
fn examples_analyze_without_diagnostics() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "stater") {
            let a = analyze(&std::fs::read_to_string(&path).unwrap());
            assert!(a.diagnostics.is_empty(), "{}: {:?}", path.display(), a.diagnostics);
        }
    }
}

#[test]
fn sample_paths_are_reported_with_positions() {
    let src = "// サンプル\nfn clap {\n  sample(\"samples/claps/clap01.wav\", mode: oneshot, gain: 0.8) |> out\n}\n";
    let a = analyze(src);
    let s = &a.block("clap").unwrap().samples;
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].path, "samples/claps/clap01.wav");
    assert_eq!(&src[s[0].start..s[0].end], "\"samples/claps/clap01.wav\"");
}

#[test]
fn beat_is_reported_as_a_control() {
    let src = "state s {\n lane hat {\n  pattern: beat(\"x.x. x.xX\")\n  rate: 1/16\n  voice { osc.noise() |> out }\n }\n lane kick {\n  pattern: prob(0.9, beat(\"x~~~|x...\", name: k))\n  rate: 1/16\n  voice { osc.sine(freq: 50) |> out }\n }\n}\n";
    let a = analyze(src);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let c = &a.block("s").unwrap().controls;
    assert_eq!(c.len(), 2);
    assert_eq!(c[0].id, "s.hat.pattern");
    let b = c[0].beat.as_ref().unwrap();
    assert_eq!((b.steps.as_str(), b.groups.clone()), ("x.x.x.xX", vec![4, 4]));
    assert_eq!(&src[c[0].start..c[0].end], "beat(\"x.x. x.xX\")");
    assert_eq!(&src[c[0].value_start..c[0].value_end], "x.x. x.xX");
    assert_eq!(c[1].id, "s.k");
    assert_eq!(c[1].beat.as_ref().unwrap().steps, "x...x...");
}

#[test]
fn beat_errors() {
    let err = |p: &str| {
        let src = format!("state s {{\n lane l {{\n  pattern: {}\n  rate: 1/16\n  voice {{ osc.noise() |> out }}\n }}\n}}\n", p);
        analyze(&src).diagnostics.first().map(|d| d.message.clone()).unwrap_or_default()
    };
    assert!(err("beat(\"x.o.\")").contains("invalid beat step"));
    assert!(err("beat(\"  \")").contains("at least one step"));
    assert!(err("beat(x)").contains("string"));
}

#[test]
fn inline_meters_get_ids_and_positions() {
    let src = "state s {\n lane pad {\n  osc.saw(freq: 110) |> meter.scope() |> filter.lowpass(cutoff: 800) |> meter.level(name: post) |> out\n }\n}\nbus verb {\n meter.spectrum() |> out\n}\n";
    let a = analyze(src);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let m = &a.block("s").unwrap().meters;
    assert_eq!(m.iter().map(|x| (x.id.as_str(), x.kind.as_str())).collect::<Vec<_>>(), [("s.pad.meter.scope", "scope"), ("s.post", "level")]);
    assert_eq!(&src[m[0].start..m[0].end], "meter.scope()");
    assert_eq!(&src[m[1].start..m[1].end], "meter.level(name: post)");
    assert_eq!(a.block("verb").unwrap().meters[0].id, "verb.meter.spectrum");
}
