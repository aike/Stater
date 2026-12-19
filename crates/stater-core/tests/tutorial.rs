//! docs/tutorial.md の ```stater のコードが、評価できて音が出ることを確かめる（スピーカーには出さない）

use std::path::PathBuf;

use stater_core::runtime::Engine;
use stater_core::session::{analyze, Session};

const SR: f64 = 8000.0;

fn blocks() -> Vec<(usize, String)> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/tutorial.md");
    let text = std::fs::read_to_string(path).unwrap();
    let mut out = vec![];
    let mut cur: Option<(usize, String)> = None;
    for (i, line) in text.lines().enumerate() {
        match &mut cur {
            None if line.trim() == "```stater" => cur = Some((i + 2, String::new())),
            Some(_) if line.trim() == "```" => out.push(cur.take().unwrap()),
            Some((_, s)) => {
                s.push_str(line);
                s.push('\n');
            }
            None => {}
        }
    }
    out
}

#[test]
fn tutorial_code_evaluates_and_sounds() {
    let all = blocks();
    assert!(all.len() >= 25, "found only {} blocks", all.len());
    for (line, src) in all {
        let a = analyze(&src);
        // サンプル集が入っていない環境では、sample の名前が見つからない警告だけは許す
        let uses_samples = src.contains("sample(");
        let diags: Vec<_> = a.diagnostics.iter().filter(|d| !(uses_samples && d.message.contains("sample"))).collect();
        assert!(diags.is_empty(), "tutorial.md:{line}: {diags:?}");
        let mut session = Session::new();
        let ids: Vec<String> = a.blocks.iter().map(|b| b.id.clone()).collect();
        let p = session.prepare(&a, &ids).unwrap_or_else(|e| panic!("tutorial.md:{line}: {e:?}"));
        let mut e = Engine::new_idle(PathBuf::from("."), SR);
        e.apply_eval(&p.program, 1, &p.start_candidates, &p.control_values).unwrap_or_else(|err| panic!("tutorial.md:{line}: {err}"));
        // 2 小節（120bpm で 4 秒。tempo を変えた例も 2 小節以上）
        let mut peak = 0.0f32;
        for _ in 0..(4.5 * SR) as usize {
            let (l, r) = e.process_sample();
            assert!(l.is_finite() && r.is_finite(), "tutorial.md:{line}: not finite");
            peak = peak.max(l.abs()).max(r.abs());
        }
        if !uses_samples {
            assert!(peak > 0.01, "tutorial.md:{line}: silent ({peak})");
        }
        assert!(peak < 4.0, "tutorial.md:{line}: too loud ({peak})");
    }
}
