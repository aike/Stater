use stater_core::lang::parser::parse_source;

fn example(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn all_examples_parse() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "stater") {
            let src = std::fs::read_to_string(&path).unwrap();
            if let Err(e) = parse_source(&src) {
                panic!("{}: {e}", path.display());
            }
        }
    }
}

#[test]
fn demo_example_parses() {
    let program = parse_source(&example("demo.stater")).expect("demo.stater should parse");
    assert!(!program.states.is_empty());
}

/// `!` ライブコマンドは言語仕様から削除された（エディタの 1 行実行フィールドに移行）
#[test]
fn bang_live_command_is_rejected() {
    let src = "state a {\n    loop_bars: 1\n}\n! goto(a)\n";
    assert!(parse_source(src).is_err());
}

#[test]
fn lane_contents_are_optional() {
    use stater_core::lang::ast::{LaneKind, PatternExpr};
    let lane = |body: &str| parse_source(&format!("state a {{\n lane l {{{}}}\n}}\n", body)).unwrap().states[0].lanes[0].kind.clone();
    match lane("") {
        LaneKind::Triggered { pattern: PatternExpr::Downbeat, rate: (1, 16), opts, voice, .. } => {
            assert_eq!(opts.hit_note, Some(69));
            assert_eq!(voice.0.len(), 4);
        }
        k => panic!("{k:?}"),
    }
    match lane(" rate: 1/8 pattern: seq(c4) ") {
        LaneKind::Triggered { pattern: PatternExpr::Seq(_), rate: (1, 8), .. } => {}
        k => panic!("{k:?}"),
    }
    // パイプラインは連続モードのまま
    assert!(matches!(lane(" osc.sine(freq: 55) |> out "), LaneKind::Continuous(_)));
    // 同じ設定を 2 回は書けない
    assert!(parse_source("state a {\n lane l { rate: 1/8 rate: 1/4 }\n}\n").is_err());
}

#[test]
fn not_equal_operator_parses() {
    use stater_core::lang::ast::{BinOp, Expr};
    let src = "state a {\n    loop_bars: 1\n    on loop_count != 0 => goto(b)\n}\nstate b {}\n";
    let p = parse_source(src).unwrap();
    assert!(matches!(&p.states[0].on_clauses[0].condition, Expr::BinOp(_, BinOp::Neq, _)));
}
