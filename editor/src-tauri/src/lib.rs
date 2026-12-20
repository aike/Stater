#[cfg(windows)]
mod dark_menu;
mod engine;

use std::fs;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager, State};

use engine::{EngineInfo, EngineProcess};

#[tauri::command]
fn engine_info(engine: State<EngineProcess>) -> EngineInfo {
    engine.info()
}

#[tauri::command]
fn read_text_file(path: String) -> Result<String, String> {
    fs::read_to_string(&path).map_err(|e| e.to_string())
}

/// 一時ファイルに書いてから rename する（書き込み途中で落ちても元ファイルが壊れない）
#[tauri::command]
fn write_text_file(path: String, contents: String) -> Result<(), String> {
    let target = Path::new(&path);
    let file_name = target
        .file_name()
        .ok_or_else(|| "invalid path".to_string())?
        .to_string_lossy();
    let tmp = target.with_file_name(format!(".{file_name}.lceditor-tmp"));
    fs::write(&tmp, contents).map_err(|e| e.to_string())?;
    fs::rename(&tmp, target).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })
}

// ---- 自動保存（開いているファイルの隣の `.<名前>.autosave`。無題はアプリの設定フォルダ） ----

fn autosave_path(app: &AppHandle, path: Option<&str>) -> Result<PathBuf, String> {
    match path {
        Some(p) => {
            let target = Path::new(p);
            let name = target.file_name().ok_or_else(|| "invalid path".to_string())?.to_string_lossy();
            Ok(target.with_file_name(format!(".{name}.autosave")))
        }
        None => {
            let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            Ok(dir.join("untitled.autosave"))
        }
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Autosave {
    autosave_path: String,
    text: String,
    /// 自動保存した時刻（UNIX 秒）
    saved_at: f64,
    /// 元のファイルより新しい（元のファイルがなければ true）
    newer: bool,
}

fn mtime(p: &Path) -> Option<std::time::SystemTime> {
    fs::metadata(p).and_then(|m| m.modified()).ok()
}

#[tauri::command]
fn read_autosave(app: AppHandle, path: Option<String>) -> Result<Option<Autosave>, String> {
    let a = autosave_path(&app, path.as_deref())?;
    let Ok(text) = fs::read_to_string(&a) else { return Ok(None) };
    let saved = mtime(&a);
    let newer = match (saved, path.as_deref().and_then(|p| mtime(Path::new(p)))) {
        (Some(s), Some(o)) => s > o,
        _ => true,
    };
    let saved_at = saved
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    Ok(Some(Autosave { autosave_path: a.to_string_lossy().into_owned(), text, saved_at, newer }))
}

#[tauri::command]
fn write_autosave(app: AppHandle, path: Option<String>, contents: String) -> Result<(), String> {
    let a = autosave_path(&app, path.as_deref())?;
    write_text_file(a.to_string_lossy().into_owned(), contents)
}

#[tauri::command]
fn remove_autosave(app: AppHandle, path: Option<String>) -> Result<(), String> {
    let a = autosave_path(&app, path.as_deref())?;
    match fs::remove_file(a) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

fn last_file_store(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("last_file"))
}

#[tauri::command]
fn get_last_file(app: AppHandle) -> Result<Option<String>, String> {
    // run.sh などから開くファイルを指定された場合は、前回のファイルより優先する
    if let Ok(p) = std::env::var("LCEDITOR_OPEN")
        && !p.trim().is_empty()
    {
        return Ok(Some(p));
    }
    let store = last_file_store(&app)?;
    match fs::read_to_string(store) {
        Ok(s) if !s.trim().is_empty() => Ok(Some(s.trim().to_string())),
        _ => Ok(None),
    }
}

#[tauri::command]
fn set_last_file(app: AppHandle, path: Option<String>) -> Result<(), String> {
    let store = last_file_store(&app)?;
    fs::write(store, path.unwrap_or_default()).map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|_app| {
            // tao がアプリを AllowDark にした後（イベントループを作った後）で上書きする
            #[cfg(windows)]
            dark_menu::force_dark_menus();
            Ok(())
        })
        .manage(EngineProcess::spawn())
        .invoke_handler(tauri::generate_handler![
            read_text_file,
            write_text_file,
            get_last_file,
            set_last_file,
            read_autosave,
            write_autosave,
            remove_autosave,
            engine_info
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");
    app.run(|handle, event| {
        if let tauri::RunEvent::Exit = event {
            handle.state::<EngineProcess>().kill();
        }
    });
}
