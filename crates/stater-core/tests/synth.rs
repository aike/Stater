//! synth.va とレーンのボイス管理（オフラインで鳴らす。スピーカーには出さない）

use std::path::PathBuf;

use stater_core::lang::parser::parse_source;
use stater_core::runtime::Engine;
use stater_core::session::{analyze, Session};

const SR: f64 = 8000.0;

fn eval_all(engine: &mut Engine, session: &mut Session, src: &str) {
    let a = analyze(src);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let ids: Vec<String> = a.blocks.iter().map(|b| b.id.clone()).collect();
    let p = session.prepare(&a, &ids).unwrap();
    engine.apply_eval(&p.program, 1, &p.start_candidates, &p.control_values).unwrap();
    session.commit(p.commits);
}

fn start(src: &str) -> Engine {
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, src);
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

#[test]
fn lane_voice_settings_parse() {
    let ok = "state a {\n lane l {\n  pattern: seq(c3)\n  rate: 1/8\n  poly: 4\n  mono: true\n  glide: 80ms\n  gate: 0.5\n  voice { synth.va(preset: pluck) |> out }\n }\n}\n";
    let p = parse_source(ok).unwrap();
    let dbg = format!("{:?}", p.states[0].lanes[0].kind);
    assert!(dbg.contains("poly: 4") && dbg.contains("mono: true") && dbg.contains("glide: 0.08") && dbg.contains("gate: 0.5"), "{dbg}");
    for bad in ["poly: 0", "mono: 1", "gate: 0", "glide: -1"] {
        let src = ok.replace("poly: 4", bad);
        assert!(parse_source(&src).is_err(), "{bad} should be rejected");
    }
}

#[test]
fn unknown_synth_params_and_presets_are_errors() {
    for (voice, msg) in [("synth.va(cutof: 100)", "no parameter 'cutof'"), ("synth.va(preset: nope)", "unknown synth preset"), ("synth.va(osc1: \"zig\")", "unknown wave")] {
        let src = format!("state a {{\n lane l {{\n  pattern: seq(c3)\n  rate: 1/8\n  voice {{ {voice} |> out }}\n }}\n}}\n");
        let mut e = Engine::new_idle(PathBuf::from("."), SR);
        let err = e.apply_eval(&parse_source(&src).unwrap(), 1, &[], &[]).unwrap_err();
        assert!(err.contains(msg), "{err}");
    }
}

#[test]
fn every_preset_plays_without_clipping() {
    for name in stater_core::dsp::synth_presets::names() {
        let src = format!(
            "tempo: 120\nstate a {{\n loop_bars: 1\n lane l {{\n  pattern: seq(a2, e3, a3, c4)\n  rate: 1/4\n  gate: 3\n  voice {{ synth.va(preset: {name}) |> out }}\n }}\n}}\n"
        );
        let mut e = start(&src);
        let (p, rms) = render(&mut e, 4.0);
        assert!(p > 0.02 && rms > 0.003, "{name}: too quiet {p} {rms}");
        assert!(p < 0.95, "{name}: clipping {p}");
    }
}

#[test]
fn poly_limits_overlapping_voices() {
    let src = |poly: u32| format!("tempo: 120\nstate a {{\n loop_bars: 1\n lane l {{\n  pattern: seq(c3, e3, g3, b3, d4, f4, a4, c5)\n  rate: 1/8\n  poly: {poly}\n  gate: 16\n  voice {{ synth.va(osc1: sine, filter: off, a: 0.01, s: 1, r: 4, level: 0.2) |> out }}\n }}\n}}\n");
    let (_, rms1) = render(&mut start(&src(1)), 2.0);
    let (_, rms8) = render(&mut start(&src(8)), 2.0);
    // 1 音だけ残すと、最大 8 音重ねたときよりずっと小さい
    assert!(rms8 > 1.6 * rms1, "poly 1: {rms1}, poly 8: {rms8}");
}

#[test]
fn reverb_tail_survives_goto() {
    let src = "tempo: 120\nentry: a\nstate a {\n loop_bars: 1\n lane l {\n  pattern: seq(c4, ~, ~, ~)\n  rate: 1/4\n  gate: 0.5\n  voice { synth.va(osc1: saw, a: 0.001, d: 0.1, s: 0, r: 0.05, reverb_mix: 1, reverb_decay: 20) |> out }\n }\n on loop_count >= 1 => goto(b)\n}\nstate b {\n loop_bars: 1\n lane q {\n  pattern: seq(~)\n  rate: 1/4\n  voice { osc.sine(freq: 100) |> eg.perc(decay: 0.1) |> out }\n }\n}\n";
    let mut e = start(src);
    render(&mut e, 2.2); // a の 1 ループ（2 秒）のあと b へ
    assert_eq!(e.position_now().unwrap().state, "b");
    let (_, rms) = render(&mut e, 2.0);
    assert!(rms > 0.002, "20 秒の残響は goto のあとも鳴っている: {rms}");
}

#[test]
fn mono_lane_keeps_one_voice() {
    // mono では重なりが出ないので、gate を長くしても 1 音分の大きさ
    let src = |mono: bool| format!("tempo: 120\nstate a {{\n loop_bars: 1\n lane l {{\n  pattern: seq(c3, e3, g3, c4)\n  rate: 1/8\n  mono: {mono}\n  glide: 0.05\n  gate: 8\n  voice {{ synth.va(osc1: sine, filter: off, a: 0.005, s: 1, r: 2, level: 0.2) |> out }}\n }}\n}}\n");
    let (p_mono, _) = render(&mut start(&src(true)), 1.0);
    let (p_poly, _) = render(&mut start(&src(false)), 1.0);
    assert!(p_mono < 0.15, "mono peak {p_mono}");
    assert!(p_poly > 1.5 * p_mono, "poly {p_poly} vs mono {p_mono}");
}

#[test]
fn synth_example_plays_through_all_states() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/synth.stater");
    let src = std::fs::read_to_string(&path).unwrap();
    let mut e = Engine::new_idle(path.parent().unwrap().to_path_buf(), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, &src);
    let mut states: Vec<String> = Vec::new();
    let mut max_peak = 0.0f32;
    for sec in 0..130 {
        let (p, _) = render(&mut e, 1.0);
        assert!(p > 0.005, "silent at {sec}s");
        max_peak = max_peak.max(p);
        let st = e.position_now().unwrap().state;
        if states.last() != Some(&st) {
            states.push(st);
        }
    }
    eprintln!("synth example peak {max_peak}, states {states:?}");
    assert!(max_peak < 0.95, "clipping: {max_peak}");
    assert!(states.starts_with(&["dawn".to_string(), "pulse".to_string(), "bloom".to_string(), "dawn".to_string()]), "{states:?}");
}

#[test]
fn synth_example_keys_meters_light_up() {
    // dawn のパッドと、pulse で展開した def lane bassline の鍵盤（オフライン）
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/synth.stater");
    let src = std::fs::read_to_string(&path).unwrap();
    let a = analyze(&src);
    let ids: Vec<&str> = a.blocks.iter().flat_map(|b| b.meters.iter()).filter(|m| m.kind == "keys").map(|m| m.id.as_str()).collect();
    assert!(ids.contains(&"dawn.pad.meter.keys") && ids.contains(&"bassline.meter.keys"), "{ids:?}");
    let mut e = Engine::new_idle(path.parent().unwrap().to_path_buf(), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, &src);
    let mut lit: std::collections::HashMap<String, f32> = Default::default();
    for _ in 0..(50.0 * SR) as usize / 256 {
        for _ in 0..256 {
            e.process_sample();
        }
        for ev in e.drain_events() {
            if let stater_core::runtime::EngineEvent::Meters { levels, .. } = ev {
                for (id, v) in levels {
                    if id.ends_with(".keys") && v.len() > 4 {
                        let n = v[1] as usize;
                        let m = v[4..4 + n].iter().cloned().fold(0.0f32, f32::max);
                        let e = lit.entry(id).or_default();
                        *e = e.max(m);
                    }
                }
            }
        }
    }
    assert!(lit.get("dawn.pad.meter.keys").is_some_and(|v| *v > 0.9), "{lit:?}");
    assert!(lit.get("bassline.meter.keys").is_some_and(|v| *v > 0.9), "{lit:?}");
}
