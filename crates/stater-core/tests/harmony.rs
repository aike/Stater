//! 和音とスケール：`c4'm7`、`<...>`、`scale()`、`chords()`
use std::path::PathBuf;

use stater_core::lang::ast::{LaneKind, PatternExpr, PatternToken, Program};
use stater_core::lang::parser::parse_source;
use stater_core::runtime::{Engine, EngineEvent};
use stater_core::session::{analyze, Session};

fn lane_src(pattern: &str) -> String {
    format!("state a {{\n lane l {{\n  pattern: {pattern}\n  rate: 1/4\n  voice {{ osc.sine(freq: note.hz) |> eg.perc() |> out }}\n }}\n}}\n")
}

fn tokens(p: &Program) -> Vec<PatternToken> {
    match &p.states[0].lanes[0].kind {
        LaneKind::Triggered { pattern: PatternExpr::Seq(t) | PatternExpr::Choice(t), .. } => t.clone(),
        other => panic!("{other:?}"),
    }
}

/// 各ステップの音（Pitch は 1 音、Chord は全部、休みは空）
fn steps(pattern: &str) -> Vec<Vec<i32>> {
    let p = parse_source(&lane_src(pattern)).unwrap_or_else(|e| panic!("{pattern}: {e:?}"));
    tokens(&p)
        .iter()
        .map(|t| match t {
            PatternToken::Pitch(p) => vec![p.midi],
            PatternToken::Chord(c) => c.pitches().map(|p| p.midi).collect(),
            _ => vec![],
        })
        .collect()
}

fn err(pattern: &str) -> String {
    parse_source(&lane_src(pattern)).map(|_| ()).unwrap_err()
}

#[test]
fn chord_names_spread_into_patterns() {
    // c4'm7 はリスト：1 音ずつ並ぶ
    assert_eq!(steps("seq(c4'm7)"), [[60], [63], [67], [70]]);
    assert_eq!(steps("seq(a3'maj, ~, c5)"), vec![vec![57], vec![61], vec![64], vec![], vec![72]]);
    assert_eq!(steps("choice(c4'7#9)").len(), 5);
    assert_eq!(steps("seq(eb3'm7b5)"), [[51], [54], [57], [61]]);
}

#[test]
fn angle_brackets_pack_a_chord() {
    assert_eq!(steps("seq(<c4'm7>, ~)"), vec![vec![60, 63, 67, 70], vec![]]);
    // ベースを足す・音を並べる・重なりは 1 つに・低い順
    assert_eq!(steps("seq(<a2, a3'm7>)"), [vec![45, 57, 60, 64, 67]]);
    assert_eq!(steps("seq(<g4, c4, e4, c4>)"), [vec![60, 64, 67]]);
    assert_eq!(steps("choice(<a3'm7>, <d3'7>)").len(), 2);
    assert_eq!(steps("seq(<scale(c4, major)>)"), [vec![60, 62, 64, 65, 67, 69, 71]]);
}

#[test]
fn scales_are_lists() {
    assert_eq!(steps("seq(scale(a3, minor))").concat(), [57, 59, 60, 62, 64, 65, 67]);
    assert_eq!(steps("seq(scale(c4, minor_pentatonic, octaves: 2))").concat(), [60, 63, 65, 67, 70, 72, 75, 77, 79, 82]);
    assert_eq!(steps("choice(scale(d3, dorian), d4)").len(), 8);
}

#[test]
fn chord_charts() {
    assert_eq!(
        steps("chords(\"Am7 D7 | Gmaj7 ~\")"),
        vec![vec![57, 60, 64, 67], vec![50, 54, 57, 60], vec![55, 59, 62, 66], vec![]]
    );
    // 種類なしはメジャー、# と b、オクターブ
    assert_eq!(steps("chords(\"C F#m Bbmaj7\", octave: 4)"), vec![vec![60, 64, 67], vec![66, 69, 73], vec![70, 74, 77, 81]]);
}

#[test]
fn harmony_errors() {
    assert!(err("seq(c4'min7)").contains("unknown chord 'min7'"), "{}", err("seq(c4'min7)"));
    assert!(err("seq(c4'mj7)").contains("did you mean 'maj7'"));
    assert!(err("seq(c4')").contains("write the chord after '"));
    assert!(err("seq(scale(a3, minr))").contains("did you mean 'minor'"));
    assert!(err("seq(<x>)").contains("a chord <...> holds notes"));
    assert!(err("seq(<scale(c2, chromatic, octaves: 2)>)").contains("at most 16 notes"));
    assert!(err("chords(\"Am7 Dzz\")").contains("'Dzz'"));
    assert!(err("chords(\"am7\")").contains("capital"));
    assert!(err("chords(\"C/E\")").contains("slash chords"));
}

fn eval(e: &mut Engine, src: &str) {
    let a = analyze(src);
    assert!(a.diagnostics.iter().all(|d| d.severity != stater_core::session::Severity::Error), "{:?}", a.diagnostics);
    let ids: Vec<String> = a.blocks.iter().map(|b| b.id.clone()).collect();
    let s = Session::new();
    let p = s.prepare(&a, &ids).unwrap();
    e.apply_eval(&p.program, 1, &p.start_candidates, &p.control_values).unwrap();
}

/// 鍵盤メーターから、光った音（MIDI 番号）
fn lit_keys(e: &mut Engine, seconds: f64, sr: f64) -> Vec<i32> {
    let mut lit = std::collections::BTreeSet::new();
    for _ in 0..(seconds * sr) as usize / 64 {
        for _ in 0..64 {
            e.process_sample();
        }
        for ev in e.drain_events() {
            if let EngineEvent::Meters { levels, .. } = ev {
                for (_, v) in levels.into_iter().filter(|(k, _)| k.ends_with(".keys")) {
                    let (lo, n) = (v[0] as i32, v[1] as usize);
                    for i in 0..n {
                        if v[4 + i] > 0.5 {
                            lit.insert(lo + i as i32);
                        }
                    }
                }
            }
        }
    }
    lit.into_iter().collect()
}

#[test]
fn chords_sound_together_and_mono_takes_the_top() {
    const SR: f64 = 8000.0;
    let voice = "voice { osc.sine(freq: note.hz) |> eg.adsr(a: 0.001, d: 0.01, s: 1, r: 0.01) |> gain(0.05) |> out }";
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    eval(&mut e, &format!("state a {{\n loop_bars: 1\n lane l {{\n  pattern: seq(<c4'm7>, ~, ~, ~) |> meter.keys()\n  rate: 1/4\n  gate: 0.5\n  {voice}\n }}\n}}\n"));
    // 4 音すべてが同時に鳴る（最初の拍の、押している間）
    assert_eq!(lit_keys(&mut e, 0.2, SR), [60, 63, 67, 70]);

    let src = format!("state a {{\n loop_bars: 1\n lane l {{\n  pattern: seq(<c4'm7>) |> meter.keys()\n  rate: 1/4\n  mono: true\n  {voice}\n }}\n}}\n");
    let a = analyze(&src);
    let w: Vec<_> = a.diagnostics.iter().filter(|d| d.message.contains("only the highest note")).collect();
    assert_eq!(w.len(), 1, "{:?}", a.diagnostics);
    assert_eq!(&src[w[0].start..w[0].end], "lane l");
    let mut e = Engine::new_idle(PathBuf::from("."), SR);
    eval(&mut e, &src);
    assert_eq!(lit_keys(&mut e, 0.2, SR), [70]);
}

fn with_lets(lets: &str, pattern: &str) -> String {
    format!("{lets}\n{}", lane_src(pattern))
}

/// let を含むファイルを読み、パターンの各ステップの音
fn let_steps(lets: &str, pattern: &str) -> Vec<Vec<i32>> {
    let p = parse_source(&with_lets(lets, pattern)).unwrap_or_else(|e| panic!("{pattern}: {e}"));
    tokens(&p)
        .iter()
        .map(|t| match t {
            PatternToken::Pitch(p) => vec![p.midi],
            PatternToken::Chord(c) => c.pitches().map(|p| p.midi).collect(),
            _ => vec![],
        })
        .collect()
}

#[test]
fn sharp_sign_in_note_names() {
    assert_eq!(steps("seq(g#4, c#3, fs2)"), [[68], [49], [42]]);
    assert_eq!(steps("seq(<[e4, g#4, d5, g5]>)"), [vec![64, 68, 74, 79]]);
    assert_eq!(steps("seq([e4, g#4], c4'maj)"), [[64], [68], [60], [64], [67]]);
}

#[test]
fn let_names_in_patterns() {
    let lets = "let jimihen_code = <[e4, g#4, d5, g5]>\nlet riff = [e4, g4, a4]\nlet am = a3'm7\nlet blues = scale(e3, blues)\nlet root = e2";
    assert_eq!(let_steps(lets, "seq(jimihen_code, ~)"), vec![vec![64, 68, 74, 79], vec![]]);
    // リストは並ぶ、<> でまとめれば和音
    assert_eq!(let_steps(lets, "seq(riff, ~)"), vec![vec![64], vec![67], vec![69], vec![]]);
    assert_eq!(let_steps(lets, "seq(<root, am>)"), [vec![40, 57, 60, 64, 67]]);
    assert_eq!(let_steps(lets, "seq(<[root], jimihen_code>)"), [vec![40, 64, 68, 74, 79]]);
    assert_eq!(let_steps(lets, "choice(blues)").len(), 6);
    assert_eq!(let_steps(lets, "choice(jimihen_code, <am>)").len(), 2);
    // prob の中でも
    assert!(parse_source(&with_lets(lets, "prob(0.5, seq(riff))")).is_ok());
}

#[test]
fn let_name_errors() {
    let e = parse_source(&with_lets("", "seq(nothing)")).unwrap_err();
    assert!(e.contains("unknown name 'nothing'"), "{e}");
    let e = parse_source(&with_lets("let s = \"foo\"", "seq(s)")).unwrap_err();
    assert!(e.contains("'s' is not notes or a chord"), "{e}");
    let e = parse_source(&with_lets("let l = [\"foo\", \"bar\"]", "seq(<l>)")).unwrap_err();
    assert!(e.contains("invalid pattern item Str(\"foo\")"), "{e}");
    // 休みの入ったリストを和音にはできない
    let e = parse_source(&with_lets("let l = [c4, ~]", "seq(<l>)")).unwrap_err();
    assert!(e.contains("holds only notes"), "{e}");
    assert!(err("seq(<[\"foo\"]>)").contains("a chord <...> holds notes"), "{}", err("seq(<[\"foo\"]>)"));
    assert!(err("seq(<<c4'maj>>)").contains("cannot hold another"));
}

#[test]
fn editor_session_tracks_let_uses() {
    let src = with_lets("let jimihen_code = <[e4, g#4, d5, g5]>", "seq(jimihen_code, ~)");
    let a = analyze(&src);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let state = a.blocks.iter().find(|b| b.id == "a").unwrap();
    let let_id = a.blocks.iter().find(|b| b.name.as_deref() == Some("jimihen_code")).unwrap().id.clone();
    assert_eq!(state.uses, [let_id]);
    // 知らない名前は、その名前の位置にエラー
    let src = with_lets("let x = 1", "seq(jimihen, ~)");
    let a = analyze(&src);
    let d = a.diagnostics.iter().find(|d| d.message.contains("unknown name")).expect("error");
    assert_eq!(&src[d.start..d.end], "jimihen");
    // 評価すると、let の和音で鳴る
    let src = with_lets("let jimihen_code = <[e4, g#4, d5, g5]>", "seq(jimihen_code) |> meter.keys()").replace("eg.perc()", "eg.adsr(a: 0.001, d: 0.01, s: 1, r: 0.01) |> gain(0.05)");
    let mut e = Engine::new_idle(PathBuf::from("."), 8000.0);
    eval(&mut e, &src);
    assert_eq!(lit_keys(&mut e, 0.2, 8000.0), [64, 68, 74, 79]);
}
