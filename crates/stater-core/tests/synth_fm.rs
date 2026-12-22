//! synth.fm（オフラインで鳴らす。スピーカーには出さない）

use std::path::PathBuf;

use stater_core::lang::parser::parse_source;
use stater_core::runtime::Engine;
use stater_core::session::{analyze, Session};

const SR: f64 = 8000.0;

fn start(src: &str) -> Engine {
    let a = analyze(src);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let ids: Vec<String> = a.blocks.iter().map(|b| b.id.clone()).collect();
    let mut s = Session::new();
    let p = s.prepare(&a, &ids).unwrap();
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    e.apply_eval(&p.program, 1, &p.start_candidates, &p.control_values).unwrap();
    e
}

/// (ピーク, RMS)
fn render(e: &mut Engine, seconds: f64) -> (f32, f32) {
    let mut p = 0.0f32;
    let mut sum = 0.0f64;
    let n = (seconds * SR) as usize;
    for _ in 0..n {
        let (l, r) = e.process_sample();
        assert!(l.is_finite() && r.is_finite());
        p = p.max(l.abs()).max(r.abs());
        sum += (l as f64).powi(2);
    }
    (p, (sum / n as f64).sqrt() as f32)
}

fn lane(voice: &str) -> String {
    format!("tempo: 120\nstate a {{\n loop_bars: 1\n lane l {{\n  pattern: seq(a2, e3, a3, c4)\n  rate: 1/4\n  gate: 3\n  voice {{ {voice} |> out }}\n }}\n}}\n")
}

#[test]
fn every_fm_preset_plays_without_clipping() {
    for name in stater_core::dsp::synth_presets::fm_names() {
        let mut e = start(&lane(&format!("synth.fm(preset: {name})")));
        let (p, rms) = render(&mut e, 4.0);
        assert!(p > 0.02 && rms > 0.003, "{name}: too quiet {p} {rms}");
        assert!(p < 0.95, "{name}: clipping {p}");
    }
}

#[test]
fn every_algorithm_plays() {
    for algo in 1..=8 {
        let voice = format!("synth.fm(algo: {algo}, op2_level: 0.5, op3_level: 0.5, op4_level: 0.5, feedback: 0.3, op1_wave: saw, op3_wave: square)");
        let (p, _) = render(&mut start(&lane(&voice)), 1.0);
        assert!(p > 0.02 && p < 0.95, "algo {algo}: {p}");
    }
}

#[test]
fn knob_and_lfo_drive_dynamic_params() {
    let voice = "synth.fm(op2_level: knob(0.5), index: lfo.sine(rate: 2, min: 0, max: 2), unison: 4, detune: knob(20, 0..50), level: 0.3)";
    let (p, _) = render(&mut start(&lane(voice)), 1.0);
    assert!(p > 0.02 && p < 0.95, "{p}");
}

#[test]
fn bad_fm_arguments_are_errors() {
    for (voice, msg) in [
        ("synth.fm(cutof: 100)", "no parameter 'cutof'"),
        ("synth.fm(op5_ratio: 2)", "no parameter 'op5_ratio'"),
        ("synth.fm(op1_ratoi: 2)", "no parameter 'op1_ratoi'"),
        ("synth.fm(preset: warm_pad)", "unknown synth preset"),
        ("synth.fm(algo: 9)", "algo: must be 1 to 8"),
        ("synth.fm(algo: 1.5)", "algo: must be 1 to 8"),
        ("synth.fm(op1_wave: tri)", "unknown wave"),
        ("synth.fm(filter: zig)", "unknown \"zig\""),
        ("synth.zz()", "unknown synth.zz"),
    ] {
        let src = lane(voice);
        let mut e = Engine::new_idle(PathBuf::from("."), SR);
        let err = e.apply_eval(&parse_source(&src).unwrap(), 1, &[], &[]).unwrap_err();
        assert!(err.contains(msg), "{voice}: {err}");
    }
}

/// a・d・s・r は全オペレーターのエンベロープをまとめて上書きする。書いた opN_x はそれより優先
#[test]
fn global_envelope_overrides_preset_operators() {
    let long = |voice: &str| {
        let src = format!("tempo: 120\nstate a {{\n loop_bars: 4\n lane l {{\n  pattern: seq(a3, ~, ~, ~, ~, ~, ~, ~, ~, ~, ~, ~, ~, ~, ~, ~)\n  rate: 1/4\n  gate: 0.25\n  voice {{ {voice} |> out }}\n }}\n}}\n");
        let mut e = start(&src);
        render(&mut e, 0.5);
        render(&mut e, 1.5).0 // 鳴らしてから 0.5〜2 秒
    };
    // marimba はすぐ消える。r: 3 と s: 1 で全オペレーターを伸ばすと残る。op1_s: 0 を書けば、キャリアはまた消える
    let short = long("synth.fm(preset: marimba)");
    let held = long("synth.fm(preset: marimba, s: 1, d: 3, r: 3)");
    let op_wins = long("synth.fm(preset: marimba, s: 1, d: 3, r: 3, op1_s: 0, op1_d: 0.05, op1_r: 0.05, op3_s: 0, op3_d: 0.05, op3_r: 0.05)");
    assert!(held > 4.0 * short && held > 0.05, "short {short}, held {held}");
    assert!(op_wins < held / 4.0, "op wins {op_wins}, held {held}");
}

/// 連続レーン（ドローン）にも置ける。ディレイとリバーブはノードの中で掛かる
#[test]
fn fm_in_continuous_lane() {
    let src = "state a {\n lane drone {\n  synth.fm(preset: thick_pad, freq: 110) |> out\n }\n}\n";
    let (p, _) = render(&mut start(src), 3.0);
    assert!(p > 0.02 && p < 0.95, "{p}");
}

/// mono のレーンでは 1 音分の大きさ（レガートとグライドを受け取る）
#[test]
fn fm_mono_lane_keeps_one_voice() {
    let src = |mono: bool| format!("tempo: 120\nstate a {{\n loop_bars: 1\n lane l {{\n  pattern: seq(c3, e3, g3, c4)\n  rate: 1/8\n  mono: {mono}\n  glide: 0.05\n  gate: 8\n  voice {{ synth.fm(a: 0.005, s: 1, r: 2, level: 0.4) |> out }}\n }}\n}}\n");
    let (p_mono, _) = render(&mut start(&src(true)), 1.0);
    let (p_poly, _) = render(&mut start(&src(false)), 1.0);
    assert!(p_poly > 1.5 * p_mono, "poly {p_poly} vs mono {p_mono}");
}

/// examples/fm.stater：どのステートも鳴り、音割れしない。遷移先はすべてある
#[test]
fn fm_example_states_play() {
    use stater_core::lang::ast::TransitionCall;
    use stater_core::lang::parser::parse_command;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/fm.stater");
    let src = std::fs::read_to_string(&path).unwrap();
    let program = parse_source(&src).unwrap();
    let names: Vec<&str> = program.states.iter().map(|s| s.name.as_str()).collect();
    for st in &program.states {
        for oc in &st.on_clauses {
            if let TransitionCall::Fadeto { state: Some(t), .. } | TransitionCall::Goto { state: Some(t), .. } = &oc.action {
                assert!(names.contains(&t.as_str()), "{}: unknown target {t}", st.name);
            }
        }
    }
    let mut e = start(&src);
    let mut bad = Vec::new();
    for name in &names {
        e.panic(); // 前のステートの残響を切って、すぐに始める
        e.exec_command(parse_command(&format!("goto({name})")).unwrap()).unwrap();
        render(&mut e, 0.01);
        assert_eq!(e.active_state_name(), Some(*name));
        let (p, rms) = render(&mut e, 8.0);
        eprintln!("{name:8} peak {p:.3} rms {rms:.3}");
        if !(p > 0.02 && rms > 0.005 && p < 0.95) {
            bad.push(format!("{name}: peak {p} rms {rms}"));
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}
