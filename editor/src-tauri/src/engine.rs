//! サウンドエンジンを別プロセス（sidecar）として起動・管理する（protocol.md §0.2 #6）。
//!
//! オーディオスレッドの障害がエディタに波及しないよう、エンジンは別プロセスで動かし、
//! WebSocket（lcp）でつなぐ。エンジンのパスは次の順で探す。
//!   1. 環境変数 LCEDITOR_ENGINE（`none` なら起動しない。別に起動したエンジンにつなぐ場合）
//!   2. エディタの実行ファイルと同じフォルダの `stater`
//!   3. 開発ビルドのみ：ワークスペースの target/release/stater
//!
//! すでにポートを使っているエンジンがあれば、新しいエンジンは起動に失敗して終わり、
//! エディタは既存のエンジンにつながる。

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

pub struct EngineProcess {
    child: Mutex<Option<Child>>,
    detail: String,
}

#[derive(serde::Serialize)]
pub struct EngineInfo {
    spawned: bool,
    detail: String,
}

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "stater.exe"
    } else {
        "stater"
    }
}

fn find_engine() -> Result<Option<PathBuf>, String> {
    if let Ok(p) = std::env::var("LCEDITOR_ENGINE") {
        if p.trim().eq_ignore_ascii_case("none") {
            return Ok(None);
        }
        let path = PathBuf::from(p);
        return if path.is_file() { Ok(Some(path)) } else { Err(format!("LCEDITOR_ENGINE not found: {}", path.display())) };
    }
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        let candidate = dir.join(exe_name());
        // 開発時は target/debug/stater（最適化なし）より release を優先する
        if candidate.is_file() && !cfg!(debug_assertions) {
            return Ok(Some(candidate));
        }
    }
    if cfg!(debug_assertions) {
        let release = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/release").join(exe_name());
        if release.is_file() {
            return Ok(Some(release));
        }
        return Err("Engine not found. Run `cargo build --release -p stater` at the repository root".into());
    }
    Err("Engine (stater) not found".into())
}

impl EngineProcess {
    pub fn spawn() -> EngineProcess {
        match find_engine() {
            Ok(None) => EngineProcess { child: Mutex::new(None), detail: "LCEDITOR_ENGINE=none: connecting to an engine started separately".into() },
            Ok(Some(path)) => match Command::new(&path).args(["--serve", "--exit-with-stdin"]).stdin(Stdio::piped()).spawn() {
                Ok(child) => EngineProcess {
                    child: Mutex::new(Some(child)),
                    detail: format!("Started the engine: {}", path.display()),
                },
                Err(e) => EngineProcess { child: Mutex::new(None), detail: format!("Cannot start the engine ({}): {}", path.display(), e) },
            },
            Err(msg) => EngineProcess { child: Mutex::new(None), detail: msg },
        }
    }

    pub fn info(&self) -> EngineInfo {
        let mut guard = self.child.lock().unwrap();
        let spawned = match guard.as_mut() {
            Some(c) => match c.try_wait() {
                Ok(Some(status)) => {
                    // ポートが使用中なら既存のエンジンにつながるので、エラーにはしない
                    return EngineInfo { spawned: true, detail: format!("The engine we started has exited ({}). Connecting to an existing engine if there is one", status) };
                }
                _ => true,
            },
            None => false,
        };
        EngineInfo { spawned, detail: self.detail.clone() }
    }

    pub fn kill(&self) {
        if let Some(mut c) = self.child.lock().unwrap().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Drop for EngineProcess {
    fn drop(&mut self) {
        self.kill();
    }
}
