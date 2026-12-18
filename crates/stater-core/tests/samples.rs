//! サンプル集の確認（手で実行する）：
//!   STATER_SAMPLES_HOME=<フォルダ> cargo test -p stater-core --test samples -- --ignored --nocapture
use stater_core::samples::{folder_names, wav_files, SampleLocator};

#[test]
#[ignore]
fn every_installed_sample_loads() {
    let loc = SampleLocator::new(std::env::current_dir().unwrap(), Vec::new());
    let mut total = 0;
    let mut failed = Vec::new();
    for c in loc.collections() {
        for f in folder_names(&c.path) {
            for w in wav_files(&c.path.join(&f)) {
                total += 1;
                if let Err(e) = stater_core::wav::load_wav(&w.to_string_lossy()) {
                    failed.push(format!("{}: {e}", w.display()));
                }
            }
        }
    }
    eprintln!("{total} files, {} failed", failed.len());
    for f in failed.iter().take(100) {
        eprintln!("  {f}");
    }
    assert!(total > 0, "no samples installed");
    assert!(failed.is_empty());
}

/// examples/dirt.stater を、入っている Dirt-Samples でオフラインで鳴らす（スピーカーには出さない）
#[test]
#[ignore]
fn dirt_example_plays_offline() {
    use stater_core::runtime::Engine;
    use stater_core::session::{analyze, Session};
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/dirt.stater");
    let src = std::fs::read_to_string(&path).unwrap();
    let a = analyze(&src);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let loc = SampleLocator::new(path.parent().unwrap().to_path_buf(), Vec::new());
    for b in &a.blocks {
        for s in &b.samples {
            loc.resolve(&s.path).unwrap_or_else(|e| panic!("{}: {e}", s.path));
        }
    }
    let ids: Vec<String> = a.blocks.iter().map(|b| b.id.clone()).collect();
    let mut s = Session::new();
    let p = s.prepare(&a, &ids).unwrap();
    let sr = 22050.0;
    let mut e = Engine::new_idle(path.parent().unwrap().to_path_buf(), sr);
    e.apply_eval(&p.program, 1, &p.start_candidates, &p.control_values).unwrap();
    let (mut states, mut max) = (Vec::new(), 0.0f32);
    for _ in 0..40 {
        let mut peak = 0.0f32;
        for _ in 0..sr as usize {
            let (l, r) = e.process_sample();
            peak = peak.max(l.abs()).max(r.abs());
        }
        assert!(peak.is_finite() && peak > 0.05, "silent: {peak}");
        max = max.max(peak);
        if let Some(pos) = e.position_now() {
            if states.last() != Some(&pos.state) {
                states.push(pos.state.clone());
            }
        }
    }
    eprintln!("states {states:?}, max peak {max}");
    assert!(states.starts_with(&["beat".to_string(), "melody".to_string(), "beat".to_string()]), "{states:?}");
    assert!(max < 0.99, "clipping: {max}");
}
