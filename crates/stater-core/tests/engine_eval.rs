use std::path::PathBuf;

use stater_core::lang::parser::{parse_command, parse_source};
use stater_core::runtime::{Engine, EngineEvent};

const SR: f64 = 2000.0;
const SRC: &str = "tempo: 120\nentry: a\nstate a {\n loop_bars: 1\n lane p {\n  osc.sine(freq: 220) |> gain(0.1) |> out\n }\n}\nstate b {\n loop_bars: 1\n lane p {\n  osc.sine(freq: 330) |> out\n }\n}\n";

fn run(engine: &mut Engine, seconds: f64) {
    for _ in 0..(seconds * SR) as usize {
        engine.process_sample();
    }
}


/// 位置とメーター以外のイベント
fn events(e: &mut Engine) -> Vec<EngineEvent> {
    e.drain_events().into_iter().filter(|ev| !matches!(ev, EngineEvent::Position(_) | EngineEvent::Meters { .. })).collect()
}

#[test]
fn idle_engine_starts_entry_on_first_eval() {
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    assert!(e.active_state_name().is_none());
    let out = e.apply_eval(&parse_source(SRC).unwrap(), 1, &["b".into()], &[]).unwrap();
    assert!(out.applied_now);
    assert_eq!(out.started.as_deref(), Some("a"));
    assert_eq!(e.active_state_name(), Some("a"));
    assert!(matches!(events(&mut e).as_slice(), [EngineEvent::ActiveChanged { state: Some(s), .. }] if s == "a"));
}

#[test]
fn structural_change_waits_for_loop_end_and_reports_applied() {
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    e.apply_eval(&parse_source(SRC).unwrap(), 1, &[], &[]).unwrap();
    events(&mut e);
    run(&mut e, 0.5); // 1 小節 = 2 秒（120bpm）のうち 0.5 秒
    let edited = SRC.replace("freq: 220", "freq: 440");
    let out = e.apply_eval(&parse_source(&edited).unwrap(), 7, &[], &[]).unwrap();
    assert!(!out.applied_now);
    assert!((out.at_beat - 4.0).abs() < 0.01, "at_beat = {}", out.at_beat);
    run(&mut e, 1.0);
    assert!(events(&mut e).is_empty());
    run(&mut e, 1.0);
    let ev = events(&mut e);
    assert!(matches!(ev.as_slice(), [EngineEvent::Applied { ticket: 7, .. }]), "{ev:?}");
}

#[test]
fn eval_of_inactive_state_applies_now() {
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    e.apply_eval(&parse_source(SRC).unwrap(), 1, &[], &[]).unwrap();
    let edited = SRC.replace("freq: 330", "freq: 660");
    assert!(e.apply_eval(&parse_source(&edited).unwrap(), 2, &[], &[]).unwrap().applied_now);
}

#[test]
fn invalid_program_is_rejected_without_changes() {
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    e.apply_eval(&parse_source(SRC).unwrap(), 1, &[], &[]).unwrap();
    let bad = SRC.replace("osc.sine(freq: 330)", "osc.nosuch(freq: 330)");
    let err = e.apply_eval(&parse_source(&bad).unwrap(), 2, &[], &[]).unwrap_err();
    assert!(err.starts_with("state 'b'"), "{err}");
}

#[test]
fn command_and_hush() {
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    e.apply_eval(&parse_source(SRC).unwrap(), 1, &[], &[]).unwrap();
    events(&mut e);
    assert!(e.exec_command(parse_command("goto(nope)").unwrap()).is_err());
    e.exec_command(parse_command("goto(b, immediate)").unwrap()).unwrap();
    run(&mut e, 0.01);
    assert_eq!(e.active_state_name(), Some("b"));
    e.hush(0.05);
    run(&mut e, 0.1);
    assert!(e.active_state_name().is_none());
    let ev = events(&mut e);
    assert!(matches!(ev.last(), Some(EngineEvent::ActiveChanged { state: None, .. })), "{ev:?}");
}

use stater_core::dsp::util_nodes::ControlValue;
use stater_core::session::{analyze, Session};

/// 1 拍あたりのピーク振幅を測る
fn peak(engine: &mut Engine, seconds: f64) -> f32 {
    let mut p = 0.0f32;
    for _ in 0..(seconds * SR) as usize {
        let (l, r) = engine.process_sample();
        p = p.max(l.abs()).max(r.abs());
    }
    p
}

const KNOB_SRC: &str = "tempo: 120\nstate a {\n loop_bars: 1\n lane p {\n  osc.sine(freq: 220) |> gain(knob(0.5)) |> out\n }\n lane q {\n  osc.sine(freq: 330) |> gain(0.0) |> out\n }\n}\n";

fn eval_all(engine: &mut Engine, session: &mut Session, src: &str, ticket: u64) {
    let a = analyze(src);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let ids: Vec<String> = a.blocks.iter().map(|b| b.id.clone()).collect();
    let p = session.prepare(&a, &ids).unwrap();
    engine.apply_eval(&p.program, ticket, &p.start_candidates, &p.control_values).unwrap();
    session.commit(p.commits);
}

#[test]
fn knob_changes_sound_without_eval() {
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, KNOB_SRC, 1);
    let loud = peak(&mut e, 0.2);
    assert!((loud - 0.5).abs() < 0.05, "peak {loud}");
    assert!(e.set_control("a.p.gain.0", &ControlValue::Num(0.1)));
    let _ = peak(&mut e, 0.1); // ならし
    let quiet = peak(&mut e, 0.2);
    assert!((quiet - 0.1).abs() < 0.02, "peak {quiet}");
    assert!(!e.set_control("nope", &ControlValue::Num(1.0)));
}

#[test]
fn knob_literal_edit_is_not_a_structural_change() {
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, KNOB_SRC, 1);
    // ノブの値だけ書き換えて評価：ループの終わりを待たずに反映される
    let edited = KNOB_SRC.replace("knob(0.5)", "knob(0.2)");
    let a = analyze(&edited);
    let p = s.prepare(&a, &["a".into()]).unwrap();
    let out = e.apply_eval(&p.program, 2, &p.start_candidates, &p.control_values).unwrap();
    assert!(out.applied_now);
    let _ = peak(&mut e, 0.1);
    let v = peak(&mut e, 0.2);
    assert!((v - 0.2).abs() < 0.03, "peak {v}");
}

#[test]
fn mute_and_solo_lanes() {
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, &KNOB_SRC.replace("gain(0.0)", "gain(0.3)"), 1);
    e.set_mute("a.p", true);
    let _ = peak(&mut e, 0.05);
    let v = peak(&mut e, 0.2);
    assert!((v - 0.3).abs() < 0.03, "only q should sound: {v}");
    e.set_mute("a.p", false);
    e.set_solo(Some("a.p".into()));
    let _ = peak(&mut e, 0.05);
    let v = peak(&mut e, 0.2);
    assert!((v - 0.5).abs() < 0.05, "only p should sound: {v}");
    e.set_solo(None);
    let _ = peak(&mut e, 0.05);
    assert!(peak(&mut e, 0.2) > 0.6);
}

#[test]
fn lane_solo_and_mute_do_not_carry_over_to_the_next_state() {
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    e.apply_eval(&parse_source(SRC).unwrap(), 1, &[], &[]).unwrap();
    e.set_solo(Some("a.p".into()));
    e.set_mute("a.p", true);
    e.set_mute(&stater_core::runtime::bus_mute_id("verb"), true);
    events(&mut e);
    e.exec_command(parse_command("goto(b, immediate)").unwrap()).unwrap();
    run(&mut e, 0.01);
    assert_eq!(e.active_state_name(), Some("b"));
    assert_eq!(e.solo(), None);
    assert!(!e.is_muted("a.p"));
    // バスのミュートは残す
    assert!(e.is_muted(&stater_core::runtime::bus_mute_id("verb")));
    let ev: Vec<_> = events(&mut e).into_iter().filter(|ev| !matches!(ev, EngineEvent::NextChanged { .. })).collect();
    assert!(matches!(ev.as_slice(), [EngineEvent::LaneMixCleared, EngineEvent::ActiveChanged { state: Some(s), .. }] if s == "b"), "{ev:?}");
    // 新しいステートのレーンが鳴る
    let _ = peak(&mut e, 0.05);
    assert!(peak(&mut e, 0.2) > 0.5);
    // ソロもミュートもないときは通知しない
    e.exec_command(parse_command("goto(a, immediate)").unwrap()).unwrap();
    run(&mut e, 0.01);
    assert!(!events(&mut e).iter().any(|ev| matches!(ev, EngineEvent::LaneMixCleared)));
}

#[test]
fn outgoing_state_keeps_its_mute_while_fading_out() {
    // b は無音なので、聞こえるのは出ていく a だけ
    let src = SRC.replace("freq: 330) |> out", "freq: 330) |> gain(0.0) |> out");
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    e.apply_eval(&parse_source(&src).unwrap(), 1, &[], &[]).unwrap();
    e.set_mute("a.p", true);
    e.exec_command(parse_command("fadeto(b, 4bars)").unwrap()).unwrap();
    run(&mut e, 2.1); // 次の小節で切り替わる
    assert_eq!(e.active_state_name(), Some("b"));
    assert!(!e.is_muted("a.p"));
    // フェードアウト中の a はミュートのまま
    assert!(peak(&mut e, 1.0) < 0.001);
    // 次に a に入るときは元の音量（フェードが終わってから）
    run(&mut e, 9.0);
    e.exec_command(parse_command("goto(a, immediate)").unwrap()).unwrap();
    let _ = peak(&mut e, 0.05);
    let v = peak(&mut e, 0.2);
    assert!((v - 0.1).abs() < 0.02, "a should sound again: {v}");
}

const BEAT_SRC: &str = "tempo: 120\nstate a {\n loop_bars: 1\n lane h {\n  pattern: beat(\"X...\")\n  rate: 1/4\n  voice { osc.sine(freq: 220) |> eg.perc(decay: 0.1) |> out }\n }\n}\n";

/// 4 分音符（0.5 秒）ごとのピーク
fn step_peaks(e: &mut Engine, n: usize) -> Vec<f32> {
    (0..n).map(|_| peak(e, 0.5)).collect()
}

#[test]
fn beat_buttons_change_steps_without_eval() {
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, BEAT_SRC, 1);
    let p = step_peaks(&mut e, 4);
    assert!(p[0] > 0.5 && p[1] < 0.05 && p[2] < 0.05 && p[3] < 0.05, "{p:?}");
    // ボタン操作：2 拍目を x、4 拍目を X に（評価しない）
    assert!(e.set_control("a.h.pattern", &ControlValue::Steps(vec![2, 1, 0, 2])));
    let p = step_peaks(&mut e, 4);
    assert!(p[1] > 0.3 && p[2] < 0.05, "{p:?}");
    // x は X の 0.7 倍（ボイスが vel を使っていないので自動で掛かる）
    assert!((p[1] / p[0] - 0.7).abs() < 0.05, "{p:?}");
    // 長さの違うステップ列は受け付けない
    assert!(!e.set_control("a.h.pattern", &ControlValue::Steps(vec![1, 1])));
}

#[test]
fn beat_text_edit_same_length_is_immediate_length_change_waits_for_loop() {
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, BEAT_SRC, 1);
    let _ = peak(&mut e, 0.25);
    let a = analyze(&BEAT_SRC.replace("X...", "XXXX"));
    let p = s.prepare(&a, &["a".into()]).unwrap();
    assert!(e.apply_eval(&p.program, 2, &p.start_candidates, &p.control_values).unwrap().applied_now);
    s.commit(p.commits);
    let _ = peak(&mut e, 0.25);
    let peaks = step_peaks(&mut e, 2);
    assert!(peaks.iter().all(|v| *v > 0.5), "{peaks:?}");
    // 長さを変えると構造の変更（ループの終わりで反映）
    let a = analyze(&BEAT_SRC.replace("X...", "X.......").replace("rate: 1/4", "rate: 1/8"));
    let p = s.prepare(&a, &["a".into()]).unwrap();
    assert!(!e.apply_eval(&p.program, 3, &p.start_candidates, &p.control_values).unwrap().applied_now);
}

#[test]
fn pending_transition_is_reported_until_it_fires() {
    use stater_core::lang::ast::{Timing, TransitionCall};
    use stater_core::runtime::EngineEvent;
    let src = "tempo: 120\nstate a {\n loop_bars: 4\n lane p { osc.sine(freq: 220) |> gain(0) |> out }\n}\nstate b {\n loop_bars: 4\n lane p { osc.sine(freq: 220) |> gain(0) |> out }\n}\n";
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, src, 1);
    let _ = peak(&mut e, 0.5); // 1 拍目の途中
    e.drain_events();
    e.exec_command(TransitionCall::Goto { state: Some("b".into()), timing: Timing::Bar }).unwrap();
    let next = e.drain_events().into_iter().find_map(|ev| match ev {
        EngineEvent::NextChanged { next } => Some(next),
        _ => None,
    });
    let (state, at) = next.flatten().expect("NextChanged with a target");
    assert_eq!(state.as_deref(), Some("b"));
    assert!((at - 4.0).abs() < 0.01, "next bar starts at beat 4, got {at}");
    let _ = peak(&mut e, 2.0); // 次の小節を過ぎる
    let evs = e.drain_events();
    assert!(evs.iter().any(|ev| matches!(ev, EngineEvent::NextChanged { next: None })));
    assert!(evs.iter().any(|ev| matches!(ev, EngineEvent::ActiveChanged { state: Some(s), .. } if s == "b")));
}

const BUS_SRC: &str = "tempo: 120\nbus verb {\n gain(1.0) |> out\n}\nstate a {\n loop_bars: 2\n lane p { osc.sine(freq: 220) |> gain(0.5) |> send(verb, 0.4) |> out }\n}\n";

fn meters(e: &mut Engine) -> std::collections::HashMap<String, Vec<f32>> {
    let mut out = std::collections::HashMap::new();
    for ev in e.drain_events() {
        if let stater_core::runtime::EngineEvent::Meters { levels, .. } = ev {
            out.extend(levels);
        }
    }
    out
}

/// drain_events をバッファごとに呼ぶホストのまねをして、最後のメーター値を返す
fn run_host(e: &mut Engine, seconds: f64) -> std::collections::HashMap<String, Vec<f32>> {
    let mut last = std::collections::HashMap::new();
    for _ in 0..((seconds * SR) as usize / 64) {
        for _ in 0..64 {
            e.process_sample();
        }
        last.extend(meters(e));
    }
    last
}

#[test]
fn meters_report_lanes_buses_and_master() {
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, BUS_SRC, 1);
    let m = run_host(&mut e, 0.3);
    let lane = &m["a.p"];
    assert!((lane[1] - 0.5).abs() < 0.05, "lane peak {lane:?}");
    assert!((lane[0] - 0.5 / 2f32.sqrt()).abs() < 0.05, "lane rms {lane:?}");
    assert!((m["bus:verb"][1] - 0.2).abs() < 0.05, "bus {:?}", m["bus:verb"]);
    assert!(m["master"][1] > 0.6, "master {:?}", m["master"]);
    // バスのミュート
    e.set_mute(&stater_core::runtime::bus_mute_id("verb"), true);
    let m = run_host(&mut e, 0.2);
    assert!(m["bus:verb"][1] < 0.01, "muted bus {:?}", m["bus:verb"]);
    assert!((m["a.p"][1] - 0.5).abs() < 0.05);
}

#[test]
fn position_reports_loop_count_and_bar() {
    use stater_core::runtime::EngineEvent;
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, BUS_SRC, 1);
    let mut positions = Vec::new();
    // 1 小節 = 2 秒、1 ループ = 2 小節。5 秒で loop 1 の 1 小節目（0 から数えて bar 0）まで進む
    for _ in 0..(5.0 * SR) as usize / 64 {
        for _ in 0..64 {
            e.process_sample();
        }
        for ev in e.drain_events() {
            if let EngineEvent::Position(Some(p)) = ev {
                // 1 秒ごとの送信もあるので、変わったときだけ数える
                if positions.last() != Some(&(p.loop_count, p.bar)) {
                    positions.push((p.loop_count, p.bar));
                }
            }
        }
    }
    assert_eq!(positions, vec![(0, 0), (0, 1), (1, 0)]);
}

#[test]
fn step_clock_predicts_the_playing_step() {
    // 1/4 の 4 ステップ、1 ステップ = 1 拍
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, BEAT_SRC, 1);
    let _ = peak(&mut e, 1.3); // 2.6 拍
    let p = e.position_now().unwrap();
    let sc = &p.steps[0];
    assert_eq!((sc.id.as_str(), sc.len), ("a.h.pattern", 4));
    assert!((sc.step_beats - 1.0).abs() < 1e-6, "{sc:?}");
    let step = ((p.beat - sc.origin_beat) / sc.step_beats).floor() as i64 % sc.len as i64;
    assert_eq!(step, 2, "beat {} origin {}", p.beat, sc.origin_beat);
    assert!((p.bar_start_beat - 0.0).abs() < 0.01, "{}", p.bar_start_beat);
    assert!((p.engine_time - 1.3).abs() < 0.01);
}

#[test]
fn lane_added_at_loop_end_starts_from_there() {
    // 1 小節のループ。2 ループ目の途中でレーンを足すと、ループの頭から鳴り始める（過ぎたステップをまとめて鳴らさない）
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    let mut s = Session::new();
    let base = "tempo: 120\nstate a {\n loop_bars: 1\n lane p { osc.sine(freq: 220) |> gain(0) |> out }\n}\n";
    eval_all(&mut e, &mut s, base, 1);
    let _ = peak(&mut e, 3.0); // 1.5 ループ
    let added = base.replace(" lane p {", " lane h {\n  pattern: beat(\"x...\")\n  rate: 1/4\n  voice { osc.sine(freq: 220) |> eg.perc(decay: 0.1) |> out }\n }\n lane p {");
    let a = analyze(&added);
    let p = s.prepare(&a, &["a".into()]).unwrap();
    e.apply_eval(&p.program, 2, &p.start_candidates, &p.control_values).unwrap();
    // ループの終わり（4.0 秒）まで無音、そこで 1 回（0.7 倍）
    let before = peak(&mut e, 0.99);
    assert!(before < 0.01, "before loop end: {before}");
    let at = peak(&mut e, 0.3);
    assert!(at > 0.5 && at < 0.8, "single hit at loop start: {at}");
}

#[test]
fn inline_meters_measure_at_their_position() {
    let src = "tempo: 120\nstate a {\n loop_bars: 1\n lane p { osc.sine(freq: 250) |> meter.level() |> gain(0.25) |> meter.scope() |> meter.spectrum() |> out }\n lane h {\n  pattern: beat(\"xxxx\")\n  rate: 1/4\n  voice { osc.sine(freq: 220) |> gain(0.0) |> meter.level(name: v) |> out }\n }\n}\n";
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, src, 1);
    let m = run_host(&mut e, 0.6);
    let pre = &m["a.p.meter.level"];
    assert!((pre[1] - 1.0).abs() < 0.02, "level before gain: {pre:?}");
    assert_eq!(m["a.p.meter.scope"].len(), 512);
    let sc = &m["a.p.meter.scope"];
    assert!(sc.iter().take(256).cloned().fold(0.0f32, f32::max) > 0.2, "scope after gain");
    let sp = &m["a.p.meter.spectrum"];
    assert_eq!(sp.len(), 64);
    // 250Hz の 0.25 倍（≈ -12dB）
    let max = sp.iter().cloned().fold(-999.0f32, f32::max);
    assert!(max > -20.0 && max < -6.0, "spectrum peak {max}");
    assert!(m["a.v"][1] < 1e-6, "silent voice meter");
}

#[test]
fn showcase_example_evaluates_and_plays_offline() {
    // examples/showcase.stater：全体を評価して、オフラインで各ステートを鳴らす（スピーカーには出さない）
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/showcase.stater");
    let src = std::fs::read_to_string(&path).unwrap();
    let a = analyze(&src);
    let meters: Vec<String> = a.blocks.iter().flat_map(|b| b.meters.iter().map(|m| m.id.clone())).collect();
    assert_eq!(meters.len(), 10, "{meters:?}");
    let mut e = Engine::new_idle(path.parent().unwrap().to_path_buf(), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, &src, 1);
    let mut states = Vec::new();
    let mut max_peak = 0.0f32;
    for _ in 0..90 {
        let p = peak(&mut e, 1.0);
        assert!(p.is_finite() && p > 0.01, "silent or NaN: {p}");
        max_peak = max_peak.max(p);
        if let Some(pos) = e.position_now() {
            if states.last() != Some(&pos.state) {
                states.push(pos.state.clone());
            }
        }
    }
    assert!(max_peak < 0.99, "clipping: {max_peak}");
    assert!(states.starts_with(&["intro".to_string(), "groove".to_string(), "breakdown".to_string(), "groove".to_string()]), "{states:?}");
}


#[test]
fn named_samples_resolve_through_samples_setting() {
    // kit/bd/{a,b}.wav を作り、`samples: "kit"` と `sample("bd:1")` で b.wav（振幅 0.5）が鳴ることを確かめる（オフライン）
    let dir = std::env::temp_dir().join(format!("stater-kit-{}", std::process::id()));
    let bd = dir.join("kit/bd");
    std::fs::create_dir_all(&bd).unwrap();
    for (name, amp) in [("a.wav", 0.1f32), ("b.wav", 0.5)] {
        let spec = hound::WavSpec { channels: 1, sample_rate: 2000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(bd.join(name), spec).unwrap();
        for _ in 0..400 {
            w.write_sample((amp * 32767.0) as i16).unwrap();
        }
        w.finalize().unwrap();
    }
    let src = "tempo: 120\nsamples: \"kit\"\nstate a {\n loop_bars: 1\n lane d {\n  pattern: beat(\"x...\")\n  rate: 1/4\n  voice { sample(\"bd:1\") |> gain(1.0) |> out }\n }\n}\n";
    let mut e = Engine::new_idle(dir.clone(), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, src, 1);
    let p = peak(&mut e, 0.1);
    let _ = std::fs::remove_dir_all(&dir);
    // beat の x は 0.7 倍
    assert!((p - 0.35).abs() < 0.03, "peak {p}");
}

/// (時刻, 値) の列
fn meter_frames(e: &mut Engine, id: &str, seconds: f64) -> Vec<(f64, Vec<f32>)> {
    let mut out = Vec::new();
    for _ in 0..((seconds * SR) as usize / 64) {
        for _ in 0..64 {
            e.process_sample();
        }
        for ev in e.drain_events() {
            if let EngineEvent::Meters { time, levels } = ev {
                for (k, v) in levels {
                    if k == id {
                        out.push((time, v));
                    }
                }
            }
        }
    }
    out
}

#[test]
fn keys_meter_shows_held_and_released_notes() {
    // 1 拍ごとに c4, e4, 休み, g4。gate 0.5 なので、押しているのは各拍の前半だけ
    let src = "tempo: 120\nstate a {\n loop_bars: 1\n lane l {\n  pattern: seq(c4, e4, ~, g4) |> meter.keys()\n  rate: 1/4\n  gate: 0.5\n  voice { osc.sine(freq: note.hz) |> eg.adsr(a: 0.001, d: 0.01, s: 1, r: 0.05) |> gain(0.1) |> out }\n }\n}\n";
    let a = analyze(src);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    assert_eq!(a.blocks.iter().flat_map(|b| b.meters.iter()).map(|m| (m.id.as_str(), m.kind.as_str())).collect::<Vec<_>>(), [("a.l.meter.keys", "keys")]);
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, src, 1);
    let frames = meter_frames(&mut e, "a.l.meter.keys", 2.0);
    assert!(!frames.is_empty());
    let (_, v) = &frames[0];
    // [最低音, 数, 下, 上, 明るさ×12, 印×12]：c4..b4
    assert_eq!((v[0], v[1]), (60.0, 12.0));
    assert_eq!(v.len(), 4 + 24);
    let dots: Vec<usize> = (0..12).filter(|i| v[16 + i] > 0.5).collect();
    assert_eq!(dots, [0, 4, 7]);
    let key = |t: f64, k: usize| frames.iter().filter(|(ft, _)| (*ft - t).abs() < 0.06).map(|(_, v)| v[4 + k]).fold(0.0f32, f32::max);
    assert!(key(0.15, 0) > 0.9, "c4 held");
    assert!(key(0.65, 4) > 0.9, "e4 held");
    assert!(key(0.65, 0) < 0.01, "c4 gone");
    assert!(key(1.25, 4) < 0.01 && key(1.25, 7) < 0.01, "rest");
    assert!(key(1.65, 7) > 0.9, "g4 held");
}

#[test]
fn keys_meter_only_after_a_pattern() {
    let a = analyze("state a {\n lane l {\n  pattern: beat(\"x...\") |> meter.keys()\n  rate: 1/4\n  voice { osc.sine() |> eg.perc() |> out }\n }\n}\n");
    assert!(a.diagnostics.iter().any(|d| d.message.contains("has no notes")), "{:?}", a.diagnostics);
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    let src = "state a {\n lane l {\n  pattern: seq(c4)\n  rate: 1/4\n  voice { osc.sine() |> meter.keys() |> out }\n }\n}\n";
    let err = e.apply_eval(&parse_source(src).unwrap(), 1, &[], &[]).unwrap_err();
    assert!(err.contains("goes after the pattern"), "{err}");
    assert!(parse_source("state a {\n lane l {\n  pattern: seq(c4) |> meter.level()\n  rate: 1/4\n  voice { osc.sine() |> out }\n }\n}\n").is_err());
    // range: で範囲を決める
    let src = "state a {\n loop_bars: 1\n lane l {\n  pattern: seq(c4, c6) |> meter.keys(range: a3..c5)\n  rate: 1/4\n  voice { osc.sine(freq: note.hz) |> eg.perc(decay: 0.3) |> gain(0.1) |> out }\n }\n}\n";
    let mut s = Session::new();
    eval_all(&mut e, &mut s, src, 2);
    let frames = meter_frames(&mut e, "a.l.meter.keys", 1.0);
    let v = &frames.last().unwrap().1;
    assert_eq!((v[0], v[1]), (57.0, 16.0));
    // c6 は範囲の上に出る
    assert!(frames.iter().any(|(_, v)| v[3] > 0.5), "above");
}

// ---- レーンの中身の省略 ----

/// 1 秒あたりのゼロ交差から周波数を見積もる（モノラルの左だけ）
fn freq_estimate(e: &mut Engine, seconds: f64) -> f64 {
    let mut prev = 0.0f32;
    let mut crossings = 0;
    for _ in 0..(seconds * SR) as usize {
        let (l, _) = e.process_sample();
        if prev <= 0.0 && l > 0.0 {
            crossings += 1;
        }
        prev = l;
    }
    crossings as f64 / seconds
}

fn start(src: &str) -> Engine {
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    e.apply_eval(&parse_source(src).unwrap(), 1, &[], &[]).unwrap();
    e
}

#[test]
fn empty_lane_plays_a_sine_at_440_once_a_bar() {
    let mut e = start("tempo: 120\nentry: a\nstate a {\n loop_bars: 2\n lane l {}\n}\n");
    // 小節（2 秒）の頭で鳴り、短く消える
    assert!(peak(&mut e, 0.02) > 0.2);
    let f = freq_estimate(&mut e, 0.05);
    assert!((f - 440.0).abs() < 25.0, "freq {f}");
    run(&mut e, 0.6);
    assert!(peak(&mut e, 1.2) < 0.01, "should be quiet until the next bar");
    assert!(peak(&mut e, 0.2) > 0.1, "next bar");
}

#[test]
fn omitted_voice_follows_note_names_and_rate_defaults_to_sixteenths() {
    // a3 = 220Hz、16 分音符 = 0.125 秒（120bpm）
    let mut e = start("tempo: 120\nentry: a\nstate a {\n loop_bars: 1\n lane l { pattern: seq(a3, ~) }\n}\n");
    let f = freq_estimate(&mut e, 0.1);
    assert!((f - 220.0).abs() < 25.0, "freq {f}");
    run(&mut e, 0.08);
    // 2 ステップ目（休符）の後、3 ステップ目（0.25 秒）でまた鳴る
    run(&mut e, 0.07);
    assert!(peak(&mut e, 0.05) > 0.1);
}

#[test]
fn lane_settings_in_any_order() {
    let src = "tempo: 120\nentry: a\nstate a {\n loop_bars: 1\n lane l {\n  voice { osc.sine(freq: 110) |> eg.perc(decay: 0.1) |> out }\n  gate: 0.5\n  rate: 1/4\n }\n}\n";
    let mut e = start(src);
    let f = freq_estimate(&mut e, 0.05);
    assert!((f - 110.0).abs() < 25.0, "freq {f}");
}

/// 別の文書に切り替えたら（doc/open でセッションを作り直す）、前の文書の entry から鳴り始めない
#[test]
fn new_document_does_not_start_previous_entry() {
    let old = "entry: intro\nstate intro {\n loop_bars: 1\n lane p {}\n}\n";
    let new = "state main {\n loop_bars: 1\n lane p {}\n}\n";
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, old, 1);
    assert_eq!(e.active_state_name(), Some("intro"));
    e.hush(0.0);
    assert!(e.active_state_name().is_none());

    // 新しい文書：セッションは作り直す
    let mut s = Session::new();
    eval_all(&mut e, &mut s, new, 2);
    assert_eq!(e.active_state_name(), Some("main"));
}

/// entry を消して評価し直したら、前の entry は使わない
#[test]
fn removed_entry_is_forgotten() {
    let with_entry = "entry: b\nstate a {\n lane p {}\n}\nstate b {\n lane p {}\n}\n";
    let without = "state a {\n lane p {}\n}\nstate b {\n lane p {}\n}\n";
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, with_entry, 1);
    assert_eq!(e.active_state_name(), Some("b"));
    e.hush(0.0);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, without, 2);
    assert_eq!(e.active_state_name(), Some("a"));
}

/// `on` の条件の時間（`5s`、`2bars`）は秒として `elapsed` と比べる
#[test]
fn elapsed_compares_with_time_literals() {
    // 120bpm、1 小節 = 2 秒。条件は小節の頭で調べるので、5 秒を越えた最初の小節の頭（6 秒）で切り替わる
    for (cond, at) in [("elapsed >= 5s", 6.0), ("elapsed >= 2bars", 4.0), ("elapsed >= 5000ms", 6.0), ("elapsed >= 5", 6.0)] {
        let src = format!("tempo: 120\nstate a {{\n loop_bars: 1\n lane p {{}}\n on {cond} => goto(b, bar)\n}}\nstate b {{\n lane p {{}}\n}}\n");
        let mut e = Engine::new_idle(PathBuf::from("."), SR);
        let mut s = Session::new();
        eval_all(&mut e, &mut s, &src, 1);
        let mut switched = None;
        for i in 0..(8.0 * SR) as usize {
            e.process_sample();
            if switched.is_none() && e.active_state_name() == Some("b") {
                switched = Some(i as f64 / SR);
            }
        }
        let t = switched.unwrap_or_else(|| panic!("{cond}: never switched"));
        assert!((t - at).abs() < 0.01, "{cond}: switched at {t}s, expected {at}s");
    }
}

/// gain(amount) は振幅倍率。後段につないで音量を変える
#[test]
fn gain_scales_level() {
    let src = |g: &str| format!("tempo: 120\nstate a {{\n loop_bars: 1\n lane p {{\n  osc.sine(freq: 220) |> gain(0.8) |> gain({g}) |> out\n }}\n}}\n");
    let level = |g: &str| {
        let mut e = Engine::new_idle(PathBuf::from("."), SR);
        let mut s = Session::new();
        eval_all(&mut e, &mut s, &src(g), 1);
        peak(&mut e, 0.2)
    };
    assert!((level("amount: 0.5") - 0.4).abs() < 0.02, "{}", level("amount: 0.5"));
    assert!((level("0.25") - 0.2).abs() < 0.02, "positional");
    assert!((level("") - 0.8).abs() < 0.02, "default 1.0");
    assert!((level("amount: knob(0.5)") - 0.4).abs() < 0.02, "knob");
}

/// パラメータ位置の osc.* は毎サンプル読まれるので、freq に入れると FM、gain に入れるとリングモジュレーションになる
#[test]
fn oscillator_in_a_parameter_modulates_at_audio_rate() {
    let render = |chain: &str| {
        let src = format!("tempo: 120\nstate a {{\n loop_bars: 1\n lane p {{\n  {chain} |> out\n }}\n}}\n");
        let mut e = Engine::new_idle(PathBuf::from("."), SR);
        let mut s = Session::new();
        eval_all(&mut e, &mut s, &src, 1);
        (0..(0.1 * SR) as usize).map(|_| e.process_sample().0).collect::<Vec<f32>>()
    };
    let max_diff = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
    let plain = render("osc.sine(440)");
    // 振れ幅 0 なら元のサイン波と同じ
    assert!(max_diff(&plain, &render("osc.sine(440 + osc.sine(440) * 0)")) < 1e-4);
    // 振れ幅をつけると波形が変わる（順番でも名前付きでも書ける）
    assert!(max_diff(&plain, &render("osc.sine(440 + osc.sine(440) * 300)")) > 0.5);
    assert!(max_diff(&plain, &render("osc.sine(freq: 440 + osc.sine(freq: 440) * 300)")) > 0.5);
    // 振れ幅がキャリアを超えても（瞬間の周波数が負でも）振幅は崩れない
    let deep = render("osc.sine(220 + osc.sine(110) * 1000)");
    assert!(deep.iter().all(|v| v.is_finite() && v.abs() <= 1.0 + 1e-6));
    // gain に入れるとリングモジュレーション：2 つのサイン波の積
    let ring = render("osc.sine(440) |> gain(osc.sine(30))");
    let product: Vec<f32> = (0..ring.len())
        .map(|i| {
            let t = i as f64 / SR;
            ((2.0 * std::f64::consts::PI * 440.0 * t).sin() * (2.0 * std::f64::consts::PI * 30.0 * t).sin()) as f32
        })
        .collect();
    assert!(max_diff(&ring, &product) < 1e-3, "{}", max_diff(&ring, &product));
}

/// gain は amount 以外の引数をエラーにする
#[test]
fn gain_rejects_other_parameters() {
    for args in ["gain: 0.5", "0.5, 0.2", "amount: 0.5, mix: 1"] {
        let src = format!("state a {{\n lane p {{\n  osc.sine(freq: 220) |> gain({args}) |> out\n }}\n}}\n");
        let mut e = Engine::new_idle(PathBuf::from("."), SR);
        let err = e.apply_eval(&parse_source(&src).unwrap(), 1, &[], &[]).unwrap_err();
        assert!(err.contains("gain"), "{args}: {err}");
    }
}

/// fadeto() / fadeto(8bars) は無名のステート（無音）へのフェード
#[test]
fn fadeto_without_state_parses() {
    use stater_core::lang::ast::TransitionCall;
    use stater_core::lang::lexer::TimeUnit;
    let fade = |src: &str| match parse_command(src).unwrap() {
        TransitionCall::Fadeto { state, time } => (state, time.value, time.unit),
        other => panic!("{other:?}"),
    };
    assert_eq!(fade("fadeto()"), (None, 4.0, TimeUnit::Bars));
    assert_eq!(fade("fadeto(8bars)"), (None, 8.0, TimeUnit::Bars));
    assert_eq!(fade("fadeto(2s)"), (None, 2.0, TimeUnit::Seconds));
    assert_eq!(fade("fadeto(a)"), (Some("a".to_string()), 4.0, TimeUnit::Bars));
    assert_eq!(fade("fadeto(a, 2bars)"), (Some("a".to_string()), 2.0, TimeUnit::Bars));
    assert!(parse_command("fadeto(, 2bars)").is_err());
    // on 節にも書ける
    assert!(parse_source("state a {\n on loop_count >= 2 => fadeto()\n}\n").is_ok());
}

const FADE_SRC: &str = "tempo: 120\nstate a {\n loop_bars: 1\n lane p {\n  osc.sine(freq: 220) |> gain(0.5) |> out\n }\n on loop_count >= 1 => fadeto(2bars)\n}\n";

/// on 節の fadeto() で、次の小節の頭からフェードアウトして止まる
#[test]
fn fadeto_silence_fades_out_and_stops() {
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, FADE_SRC, 1);
    // 1 小節 = 2 秒。2 秒（ループ 1 の頭）からフェードアウト、2 小節（4 秒）かけて 6 秒で止まる
    assert!((peak(&mut e, 2.0) - 0.5).abs() < 0.02);
    assert!(e.active_state_name().is_none(), "the state is left at the start of the fade");
    let early = peak(&mut e, 0.5);
    let _ = peak(&mut e, 2.5);
    let late = peak(&mut e, 0.5);
    assert!(early > 0.4 && late < 0.2 && late > 0.0, "early {early}, late {late}");
    let _ = peak(&mut e, 0.6);
    assert!(peak(&mut e, 0.5) < 1e-6, "silent after the fade");
    assert!(e.position_now().is_none());
}

/// 無名のステート（停止中）から fadeto(a) で、すぐにフェードインで始まる
#[test]
fn fadeto_state_fades_in_from_silence() {
    let src = FADE_SRC.replace(" on loop_count >= 1 => fadeto(2bars)\n", "");
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    e.apply_reload(&parse_source(&src).unwrap()).unwrap();
    assert!(e.active_state_name().is_none());
    assert_eq!(e.exec_command(parse_command("fadeto()").unwrap()).unwrap(), "already silent");
    e.exec_command(parse_command("fadeto(a, 1bar)").unwrap()).unwrap();
    assert_eq!(e.active_state_name(), Some("a"));
    let start = peak(&mut e, 0.2);
    let _ = peak(&mut e, 1.8);
    let full = peak(&mut e, 0.5);
    assert!(start < 0.2, "fades in: {start}");
    assert!((full - 0.5).abs() < 0.02, "full level after the fade: {full}");
}

/// void は無名のステートの別名：fadeto(void) は fadeto() と同じ
#[test]
fn void_names_the_nameless_state() {
    use stater_core::lang::ast::{Timing, TransitionCall};
    use stater_core::lang::lexer::TimeUnit;
    let fade = |src: &str| match parse_command(src).unwrap() {
        TransitionCall::Fadeto { state, time } => (state, time.value, time.unit),
        other => panic!("{other:?}"),
    };
    assert_eq!(fade("fadeto(void)"), (None, 4.0, TimeUnit::Bars));
    assert_eq!(fade("fadeto(void, 8bars)"), (None, 8.0, TimeUnit::Bars));
    assert!(parse_source("state a {\n on loop_count >= 2 => fadeto(void, 2bars)\n}\n").is_ok());
    // goto() / goto(void) / goto(void, timing) も無名のステートへ
    let goto = |src: &str| match parse_command(src).unwrap() {
        TransitionCall::Goto { state, timing } => (state, timing),
        other => panic!("{other:?}"),
    };
    assert_eq!(goto("goto()"), (None, Timing::LoopEnd));
    assert_eq!(goto("goto(void)"), (None, Timing::LoopEnd));
    assert_eq!(goto("goto(void, bar)"), (None, Timing::Bar));
    assert_eq!(goto("goto(a, immediate)"), (Some("a".to_string()), Timing::Immediate));
    assert!(parse_source("state a {\n on loop_count >= 2 => goto()\n}\n").is_ok());
    // ステートの名前には使えない
    let err = parse_source("state void {\n}\n").unwrap_err().to_string();
    assert!(err.contains("void"), "{err}");
    // 名前の一部なら普通のステート名
    assert!(parse_source("state void2 {\n}\n").is_ok());
}

/// goto(void, bar) で、次の小節の頭に新しい音を止め、止まった状態になる
#[test]
fn goto_void_stops_at_the_timing() {
    let src = "tempo: 120\nstate a {\n loop_bars: 1\n lane p {\n  osc.sine(freq: 220) |> gain(0.5) |> out\n }\n lane h {\n  pattern: beat(\"x...\")\n  rate: 1/4\n  voice { osc.sine(freq: 440) |> eg.perc(decay: 0.5) |> gain(0.3) |> out }\n }\n}\n";
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, src, 1);
    let _ = peak(&mut e, 0.5);
    assert_eq!(e.exec_command(parse_command("goto(void, bar)").unwrap()).unwrap(), "goto void (at next bar)");
    assert_eq!(e.next_transition().map(|(s, _)| s), Some(None));
    // 1 小節 = 2 秒。2 秒までは鳴っている
    assert!(peak(&mut e, 1.4) > 0.4);
    assert_eq!(e.active_state_name(), Some("a"));
    let _ = peak(&mut e, 0.2);
    assert!(e.active_state_name().is_none());
    assert!(e.position_now().is_none());
    // 鳴り終わったあとは無音
    let _ = peak(&mut e, 3.0);
    assert!(peak(&mut e, 0.5) < 1e-6);
    assert_eq!(e.exec_command(parse_command("goto()").unwrap()).unwrap(), "already silent");
    // 止まっているところから goto(a) なら、フェードなしですぐに始まる
    e.exec_command(parse_command("goto(a)").unwrap()).unwrap();
    assert_eq!(e.active_state_name(), Some("a"));
}

/// entry: void なら、評価しても何も鳴らさず、fadeto(a) でフェードインから始まる
#[test]
fn entry_void_starts_nothing_until_fadeto() {
    let src = format!("entry: void\n{}", FADE_SRC.replace(" on loop_count >= 1 => fadeto(2bars)\n", ""));
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, &src, 1);
    assert!(e.active_state_name().is_none());
    assert!(peak(&mut e, 0.5) < 1e-6);
    // もう一度評価しても始まらない
    eval_all(&mut e, &mut s, &src, 2);
    assert!(e.active_state_name().is_none());
    e.exec_command(parse_command("fadeto(a, 1bar)").unwrap()).unwrap();
    assert_eq!(e.active_state_name(), Some("a"));
    let start = peak(&mut e, 0.2);
    let _ = peak(&mut e, 1.8);
    let full = peak(&mut e, 0.5);
    assert!(start < 0.2, "fades in: {start}");
    assert!((full - 0.5).abs() < 0.02, "full level after the fade: {full}");
    // ファイルから直接鳴らす（Engine::new）ときも何も始めない
    let e = Engine::new(&parse_source(&src).unwrap(), PathBuf::from("."), SR).unwrap();
    assert!(e.active_state_name().is_none());
}

/// 連続モードのレーン 1 本を鳴らし、指定した時刻（秒）の出力（左）を返す
fn values_at(chain: &str, times: &[f64]) -> Vec<f32> {
    let src = format!("tempo: 120\nstate a {{\n loop_bars: 8\n lane p {{\n  {chain} |> out\n }}\n}}\n");
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    let mut s = Session::new();
    eval_all(&mut e, &mut s, &src, 1);
    let mut out = vec![];
    let mut i = 0usize;
    for &t in times {
        let target = (t * SR) as usize;
        let mut v = 0.0;
        while i <= target {
            v = e.process_sample().0;
            i += 1;
        }
        out.push(v);
    }
    out
}

/// ramp.* は作られたときから time かけて一度だけ動き、最後の値で止まる
#[test]
fn ramps_move_once_and_hold() {
    let t = [0.0, 0.5, 0.999, 1.5, 3.0];
    let near = |got: &[f32], want: &[f32]| got.iter().zip(want).all(|(g, w)| (g - w).abs() < 0.01);
    // min / max は省略できる（0〜1）
    let up = values_at("ramp.up(1s)", &t);
    assert!(near(&up, &[0.0, 0.5, 1.0, 1.0, 1.0]), "{up:?}");
    let down = values_at("ramp.down(2beats)", &t); // 120bpm で 2 拍 = 1 秒
    assert!(near(&down, &[1.0, 0.5, 0.0, 0.0, 0.0]), "{down:?}");
    let ranged = values_at("ramp.up(1s, min: 0.2, max: 0.6)", &t);
    assert!(near(&ranged, &[0.2, 0.4, 0.6, 0.6, 0.6]), "{ranged:?}");
    let positional = values_at("ramp.down(1s, 0.2, 0.6)", &t);
    assert!(near(&positional, &[0.6, 0.4, 0.2, 0.2, 0.2]), "{positional:?}");
    // エクスポネンシャル：上がるときはゆっくり始まり、下がるときはすぐ大きく下がる。端はちょうど min / max
    let eu = values_at("ramp.exp_up(1s)", &t);
    assert!(eu[0].abs() < 1e-4 && eu[1] < 0.05 && (eu[3] - 1.0).abs() < 1e-4, "{eu:?}");
    let ed = values_at("ramp.exp_down(1s)", &t);
    assert!((ed[0] - 1.0).abs() < 1e-4 && ed[1] < 0.05 && ed[3].abs() < 1e-4, "{ed:?}");
    // どちらも正なら等比：0.1→1 の真ん中は √0.1
    let geo = values_at("ramp.exp_up(1s, min: 0.1, max: 1)", &t);
    assert!((geo[1] - 0.1f32.sqrt()).abs() < 0.01, "{geo:?}");
}

#[test]
fn ramp_argument_errors() {
    for (args, want) in [("ramp.up()", "needs a time"), ("ramp.up(1s, mix: 1)", "unknown parameter"), ("ramp.sideways(1s)", "unknown ramp"), ("ramp.up(lfo.sine(1))", "constant")] {
        let src = format!("state a {{\n lane p {{\n  osc.sine(220) |> gain({args}) |> out\n }}\n}}\n");
        let mut e = Engine::new_idle(PathBuf::from("."), SR);
        let err = e.apply_eval(&parse_source(&src).unwrap(), 1, &[], &[]).unwrap_err();
        assert!(err.contains(want), "{args}: {err}");
    }
}

/// パラメータ位置の eg.* はエンベロープの値（0〜1）を出す
#[test]
fn envelope_in_a_parameter_gives_its_value() {
    // 周波数がとても低い矩形波は、しばらく 1 のまま
    let v = values_at("osc.square(freq: 0.001) |> gain(eg.ar(a: 0, r: 1s))", &[0.0, 0.5, 1.5]);
    assert!((v[0] - 1.0).abs() < 0.01 && (v[1] - 0.5).abs() < 0.01 && v[2].abs() < 1e-4, "{v:?}");
    let v = values_at("osc.square(freq: 0.001) |> gain(eg.ar(a: 1s, r: 1s) * 0.5)", &[0.5]);
    assert!((v[0] - 0.25).abs() < 0.01, "{v:?}");
}
