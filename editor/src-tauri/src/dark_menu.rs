//! Windows：メニューのプルダウンを暗い色にする。
//!
//! プルダウン（ポップアップメニュー）の色はウィンドウ単位ではなくアプリ単位で決まる。
//! tao はアプリを「AllowDark」（Windows の設定がダークのときだけ暗くする）にするので、
//! Windows がライトモードだとプルダウンだけ白いまま残る。ウィンドウのテーマを Dark に
//! しているので（tauri.windows.conf.json）、アプリを「ForceDark」にしてそろえる。
//!
//! 使う関数は uxtheme.dll の非公開の関数（序数で呼ぶ）。Windows 10 1903（build 18362）以降。
//! 見つからなければ何もしない。

use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::core::{PCSTR, w};

/// uxtheme の序数
const SET_PREFERRED_APP_MODE: u16 = 135;
const FLUSH_MENU_THEMES: u16 = 136;
/// PreferredAppMode::ForceDark
const FORCE_DARK: i32 = 2;

pub fn force_dark_menus() {
    unsafe {
        let uxtheme = LoadLibraryW(w!("uxtheme.dll"));
        if uxtheme.is_null() {
            return;
        }
        let proc = |ordinal: u16| GetProcAddress(uxtheme, ordinal as usize as PCSTR);
        if let Some(f) = proc(SET_PREFERRED_APP_MODE) {
            let set_preferred_app_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            set_preferred_app_mode(FORCE_DARK);
        }
        if let Some(f) = proc(FLUSH_MENU_THEMES) {
            let flush_menu_themes: unsafe extern "system" fn() = std::mem::transmute(f);
            flush_menu_themes();
        }
    }
}
