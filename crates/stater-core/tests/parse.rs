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
