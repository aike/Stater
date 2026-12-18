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

#[test]
fn idle_engine_starts_entry_on_first_eval() {
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    assert!(e.active_state_name().is_none());
    let out = e.apply_eval(&parse_source(SRC).unwrap(), 1, &["b".into()]).unwrap();
    assert!(out.applied_now);
    assert_eq!(out.started.as_deref(), Some("a"));
    assert_eq!(e.active_state_name(), Some("a"));
    assert!(matches!(e.drain_events().as_slice(), [EngineEvent::ActiveChanged { state: Some(s), .. }] if s == "a"));
}

#[test]
fn structural_change_waits_for_loop_end_and_reports_applied() {
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    e.apply_eval(&parse_source(SRC).unwrap(), 1, &[]).unwrap();
    e.drain_events();
    run(&mut e, 0.5); // 1 小節 = 2 秒（120bpm）のうち 0.5 秒
    let edited = SRC.replace("freq: 220", "freq: 440");
    let out = e.apply_eval(&parse_source(&edited).unwrap(), 7, &[]).unwrap();
    assert!(!out.applied_now);
    assert!((out.at_beat - 4.0).abs() < 0.01, "at_beat = {}", out.at_beat);
    run(&mut e, 1.0);
    assert!(e.drain_events().is_empty());
    run(&mut e, 1.0);
    let ev = e.drain_events();
    assert!(matches!(ev.as_slice(), [EngineEvent::Applied { ticket: 7, .. }]), "{ev:?}");
}

#[test]
fn eval_of_inactive_state_applies_now() {
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    e.apply_eval(&parse_source(SRC).unwrap(), 1, &[]).unwrap();
    let edited = SRC.replace("freq: 330", "freq: 660");
    assert!(e.apply_eval(&parse_source(&edited).unwrap(), 2, &[]).unwrap().applied_now);
}

#[test]
fn invalid_program_is_rejected_without_changes() {
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    e.apply_eval(&parse_source(SRC).unwrap(), 1, &[]).unwrap();
    let bad = SRC.replace("osc.sine(freq: 330)", "osc.nosuch(freq: 330)");
    let err = e.apply_eval(&parse_source(&bad).unwrap(), 2, &[]).unwrap_err();
    assert!(err.starts_with("state 'b'"), "{err}");
}

#[test]
fn command_and_hush() {
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    e.apply_eval(&parse_source(SRC).unwrap(), 1, &[]).unwrap();
    e.drain_events();
    assert!(e.exec_command(parse_command("goto(nope)").unwrap()).is_err());
    e.exec_command(parse_command("goto(b, immediate)").unwrap()).unwrap();
    run(&mut e, 0.01);
    assert_eq!(e.active_state_name(), Some("b"));
    e.hush(0.05);
    run(&mut e, 0.1);
    assert!(e.active_state_name().is_none());
    let ev = e.drain_events();
    assert!(matches!(ev.last(), Some(EngineEvent::ActiveChanged { state: None, .. })), "{ev:?}");
}
