//! SkyCtl Imager, the desktop app: a Tauri window around the core's session. The page
//! (`ui/`) calls `view` and `act`; everything else here is the operating system's part
//! (folder and file pickers, opening a folder or a link, the Linux device rule).
//!
//! The simulated box is the default. The real Rockchip USB back end is used only when the
//! app was built with `--features rockusb` AND started with `SKYCTL_IMAGER_USB=rockusb` or
//! `--real-usb`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use skyctl_imager_core::flow::{self, Act, Session, View};
use std::sync::Mutex;
use tauri::{Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

struct App(Mutex<Session>);

#[tauri::command(async)]
fn view(app: State<App>) -> View {
    app.0.lock().unwrap().view()
}

#[tauri::command(async)]
fn act(app: State<App>, act: Act) -> Result<View, String> {
    let mut s = app.0.lock().unwrap();
    s.act(act)?;
    Ok(s.view())
}

#[tauri::command(async)]
fn pick_folder(handle: tauri::AppHandle) -> Option<String> {
    handle.dialog().file().blocking_pick_folder().and_then(|p| p.into_path().ok()).map(|p| p.display().to_string())
}

#[tauri::command(async)]
fn pick_file(handle: tauri::AppHandle) -> Option<String> {
    handle
        .dialog()
        .file()
        .add_filter("Image bundle", &["tar", "json"])
        .blocking_pick_file()
        .and_then(|p| p.into_path().ok())
        .map(|p| {
            // A folder bundle is chosen by its manifest.json.
            if p.file_name().is_some_and(|n| n == "manifest.json") { p.parent().unwrap().to_path_buf() } else { p }
        })
        .map(|p| p.display().to_string())
}

/// Reads an SSH public key the person chose (a small `.pub` text file only).
#[tauri::command(async)]
fn read_pub_key(handle: tauri::AppHandle) -> Option<String> {
    let p = handle.dialog().file().add_filter("SSH public key", &["pub"]).blocking_pick_file()?.into_path().ok()?;
    let meta = std::fs::metadata(&p).ok()?;
    if meta.len() > 16 * 1024 {
        return None;
    }
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

#[tauri::command(async)]
fn open_path(handle: tauri::AppHandle, path: String) -> Result<(), String> {
    handle.opener().open_path(path, None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn open_url(handle: tauri::AppHandle, url: String) -> Result<(), String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("not a web address".into());
    }
    handle.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

fn main() {
    let real = flow::real_usb_requested();
    let session = match flow::build_session(real) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("SkyCtl Imager: {e}");
            std::process::exit(2);
        }
    };
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(App(Mutex::new(session)))
        .invoke_handler(tauri::generate_handler![view, act, pick_folder, pick_file, read_pub_key, open_path, open_url])
        .setup(move |app| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.set_title(if real { "SkyCtl Imager" } else { "SkyCtl Imager (simulated box)" });
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("the window");
}
