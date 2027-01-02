//! SkyCtl Imager's window: a Tauri shell. The page (`ui/`) renders the command line's `--json`
//! events; this side only runs the command line, keeps the remembered settings, writes the
//! one-run settings file, finds `<name>.local` and opens things. It never opens a disk.

pub mod cli;
pub mod runlog;
pub mod store;

use serde_json::{Value, json};
use std::net::ToSocketAddrs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

struct Emit(AppHandle);
impl cli::Sink for Emit {
    fn line(&self, id: &str, line: &str) {
        let _ = self.0.emit("cli-line", json!({"id": id, "line": line}));
    }
    fn exit(&self, id: &str, code: Option<i32>, stderr: &str) {
        let _ = self.0.emit(
            "cli-exit",
            json!({"id": id, "code": code, "stderr": stderr}),
        );
    }
}

fn app_home() -> PathBuf {
    std::env::var_os("SKYCTL_IMAGER_HOME")
        .map(PathBuf::from)
        // The same folder the command line uses (`dirs`: on Windows the Documents known folder,
        // which OneDrive may have moved).
        .or_else(|| dirs::document_dir().map(|d| d.join("SkyCtl Imager")))
        .unwrap_or_else(|| PathBuf::from("SkyCtl Imager"))
}

fn config_dir(app: &AppHandle) -> PathBuf {
    app.path()
        .app_config_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
}

#[tauri::command(async)]
fn home_info(app: AppHandle) -> Value {
    let exe = std::env::current_exe().unwrap_or_default();
    let cli_path = cli::cli_path(&exe);
    let (version, error) = match cli::check_version(&cli_path, env!("CARGO_PKG_VERSION")) {
        Ok(v) => (Some(v), None),
        Err(e) => (None, Some(e)),
    };
    let home = dirs::home_dir().unwrap_or_default();
    let ssh: Vec<Value> = store::find_ssh_keys(&home)
        .into_iter()
        .map(|(f, k)| json!({"file": f, "key": k}))
        .collect();
    let ah = app_home();
    json!({
        "app_home": ah, "backups": ah.join("Backups"), "fingerprints": ah.join("Fingerprints"), "releases": ah.join("Releases"),
        "ssh_keys": ssh, "cli_path": cli_path, "cli_version": version, "cli_error": error,
        "window_version": env!("CARGO_PKG_VERSION"), "logs": runlog::log_dir(), "os": std::env::consts::OS,
        // Test mode: draw a mockup's screen from fixtures (the page has no command line behind it).
        "test_screen": std::env::var("SKYCTL_IMAGER_TEST_SCREEN").ok(),
        // Extra command line arguments for testing against the simulators (replace --real-usb/--real-disks/--elevate).
        "sim_args": std::env::var("SKYCTL_IMAGER_SIM_ARGS").ok(),
        "remembered": store::load_remembered(&config_dir(&app)),
        // The library (docs/design/library.md): where it was last, the names given to boards, and
        // what the old Documents folder holds (counted, never judged).
        "library": store::load_library_pointer(&config_dir(&app)),
        "board_names": store::load_board_names(&config_dir(&app)),
        "board_hostnames": store::load_board_hostnames(&config_dir(&app)),
        "old_home": store::old_home_summary(&ah),
    })
}

/// Remembers which folder the library is in (and its id); anything else in `value` is dropped.
#[tauri::command(async)]
fn set_library(app: AppHandle, value: Value) -> Result<(), String> {
    store::save_library_pointer(&config_dir(&app), &value).map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn clear_library(app: AppHandle) {
    store::clear_library_pointer(&config_dir(&app));
}

/// The optional name of a board, kept here because the command line has no nickname yet.
#[tauri::command(async)]
fn save_board_name(app: AppHandle, key: String, name: String) -> Result<(), String> {
    store::save_board_name(&config_dir(&app), &key, &name).map_err(|e| e.to_string())
}

/// The name on the network a board was given, so the same board is suggested the same name next time.
#[tauri::command(async)]
fn save_board_hostname(app: AppHandle, key: String, name: String) -> Result<(), String> {
    store::save_board_hostname(&config_dir(&app), &key, &name).map_err(|e| e.to_string())
}

/// What a folder for the library is on, before anything is made in it: the free space, the file
/// system kind (as `mount` names it) and whether the folder is there. Reads only.
#[tauri::command(async)]
fn folder_facts(path: String) -> Value {
    let p = PathBuf::from(&path);
    let near = store::existing_parent(&p);
    let fs_kind = near.as_ref().and_then(|n| fs_kind_of(n));
    json!({
        "path": path,
        "exists": p.is_dir(),
        "is_library": p.join("library.json").is_file(),
        "free": near.as_deref().and_then(free_bytes),
        "fs": fs_kind,
    })
}

/// The file system a folder is on, named as the page expects (`apfs`, `exfat`, `ntfs`, `fat32`...).
fn fs_kind_of(n: &std::path::Path) -> Option<String> {
    #[cfg(windows)]
    {
        winfs::fs_kind(n)
    }
    #[cfg(not(windows))]
    {
        mount_text().and_then(|m| store::fs_kind_from_mount(&m, n))
    }
}

#[cfg(unix)]
fn mount_text() -> Option<String> {
    let out = std::process::Command::new("mount").output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(not(any(unix, windows)))]
fn mount_text() -> Option<String> {
    None
}

#[tauri::command(async)]
fn save_remembered(app: AppHandle, value: Value) -> Result<(), String> {
    store::save_remembered(&config_dir(&app), &value).map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn write_settings(value: Value) -> Result<String, String> {
    store::write_settings(&std::env::temp_dir(), &value)
        .map(|p| p.display().to_string())
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn remove_settings(path: String) -> Result<(), String> {
    store::remove_settings(&PathBuf::from(path)).map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn cli_start(
    app: AppHandle,
    runs: State<cli::Runs>,
    id: String,
    args: Vec<String>,
    env: Option<Vec<(String, String)>>,
) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let path = cli::cli_path(&exe);
    // Every run is logged (command line, events, stderr, exit); a log that cannot be made never stops a run.
    let emit: Arc<dyn cli::Sink> = Arc::new(Emit(app));
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let sink = runlog::Logged::start(
        emit.clone(),
        &runlog::log_dir(),
        &path,
        &args,
        env!("CARGO_PKG_VERSION"),
        secs,
    )
    .unwrap_or(emit);
    runs.start(sink, &path, &id, &args, &env.unwrap_or_default())
}

#[tauri::command(async)]
fn cli_stdin(runs: State<cli::Runs>, id: String, text: String, close: bool) -> Result<(), String> {
    runs.write_stdin(&id, &text, close)
}

#[tauri::command(async)]
fn cli_kill(runs: State<cli::Runs>, id: String) {
    runs.kill(&id)
}

#[tauri::command(async)]
fn pick_file(app: AppHandle) -> Option<String> {
    app.dialog()
        .file()
        .add_filter("Image bundle", &["tar"])
        .blocking_pick_file()
        .and_then(|p| p.into_path().ok())
        .map(|p| p.display().to_string())
}

#[tauri::command(async)]
fn pick_folder(app: AppHandle, start: Option<String>) -> Option<String> {
    let mut d = app.dialog().file();
    if let Some(s) = start {
        d = d.set_directory(s);
    }
    d.blocking_pick_folder()
        .and_then(|p| p.into_path().ok())
        .map(|p| p.display().to_string())
}

/// Free bytes on the volume that holds `path`, or None when it cannot be told.
#[tauri::command(async)]
fn free_space(path: String) -> Option<u64> {
    free_bytes(std::path::Path::new(&path))
}

#[cfg(unix)]
fn free_bytes(p: &std::path::Path) -> Option<u64> {
    // `df -Pk` prints the free 1 KiB blocks in the fourth column: no extra dependency.
    let out = std::process::Command::new("df")
        .arg("-Pk")
        .arg(p)
        .output()
        .ok()?;
    free_from_df(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(windows)]
fn free_bytes(p: &std::path::Path) -> Option<u64> {
    winfs::free_bytes(p)
}

#[cfg(not(any(unix, windows)))]
fn free_bytes(_p: &std::path::Path) -> Option<u64> {
    None
}

/// Windows: free space (`GetDiskFreeSpaceExW`) and the file system name of the volume that holds a
/// folder (`GetVolumePathNameW`, `GetVolumeInformationW`).
#[cfg(windows)]
mod winfs {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetVolumeInformationW, GetVolumePathNameW,
    };

    fn wide(p: &Path) -> Vec<u16> {
        p.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    pub fn free_bytes(p: &Path) -> Option<u64> {
        let w = wide(p);
        let mut avail = 0u64;
        // SAFETY: a NUL-terminated path and a local out value; the other two are optional.
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                w.as_ptr(),
                &mut avail,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        (ok != 0).then_some(avail)
    }

    pub fn fs_kind(p: &Path) -> Option<String> {
        let w = wide(p);
        let mut root = [0u16; 260];
        // SAFETY: a NUL-terminated path; the buffer and its length are given together.
        if unsafe { GetVolumePathNameW(w.as_ptr(), root.as_mut_ptr(), root.len() as u32) } == 0 {
            return None;
        }
        let mut name = [0u16; 64];
        // SAFETY: `root` is NUL terminated; every other pointer is null or a local buffer with its length.
        let ok = unsafe {
            GetVolumeInformationW(
                root.as_ptr(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                name.as_mut_ptr(),
                name.len() as u32,
            )
        };
        if ok == 0 {
            return None;
        }
        let n = name.iter().position(|c| *c == 0).unwrap_or(name.len());
        Some(String::from_utf16_lossy(&name[..n]).to_ascii_lowercase())
    }
}

#[cfg_attr(not(unix), allow(dead_code))]
fn free_from_df(text: &str) -> Option<u64> {
    let line = text.lines().nth(1)?;
    // The mount point may hold spaces: the column before the one ending in % is the free space.
    let cols: Vec<&str> = line.split_whitespace().collect();
    let i = cols.iter().position(|c| c.ends_with('%'))?;
    cols.get(i.checked_sub(1)?)?
        .parse::<u64>()
        .ok()
        .map(|k| k * 1024)
}

#[tauri::command(async)]
fn pick_key_file(app: AppHandle) -> Option<String> {
    let p = app
        .dialog()
        .file()
        .add_filter("SSH public key", &["pub"])
        .blocking_pick_file()?
        .into_path()
        .ok()?;
    if std::fs::metadata(&p).ok()?.len() > 16 * 1024 {
        return None;
    }
    let s = std::fs::read_to_string(p).ok()?;
    let line = s.lines().next()?.trim().to_string();
    store::is_public_key(&line).then_some(line)
}

#[tauri::command(async)]
fn list_folders(kind: String) -> Vec<Value> {
    let ah = app_home();
    match kind.as_str() {
        "backups" => store::list_folders(&ah.join("Backups"), &["backup.json"]),
        "fingerprints" => store::list_folders(
            &ah.join("Fingerprints"),
            &["fingerprint.json", "manifest.json"],
        ),
        _ => vec![],
    }
}

#[tauri::command(async)]
fn reveal(app: AppHandle, path: String) -> Result<(), String> {
    app.opener()
        .reveal_item_in_dir(path)
        .map_err(|e| e.to_string())
}

/// The folder of the run logs (made if it is not there yet), shown in the file manager.
#[tauri::command(async)]
fn open_logs(app: AppHandle) -> Result<String, String> {
    let d = runlog::log_dir();
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(d.display().to_string(), None::<&str>)
        .map_err(|e| e.to_string())?;
    Ok(d.display().to_string())
}

#[tauri::command(async)]
fn open_url(app: AppHandle, url: String) -> Result<(), String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("not a web address".into());
    }
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

/// Opens the macOS Settings pane the person must use to let this app read their drives. Only the
/// panes of the table, never an address from the page.
#[tauri::command(async)]
fn open_privacy_pane(app: AppHandle, which: String) -> Result<(), String> {
    let url = privacy_pane_url(&which).ok_or("no such pane")?;
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

pub fn privacy_pane_url(which: &str) -> Option<&'static str> {
    match which {
        "full_disk" => {
            Some("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")
        }
        "removable" => {
            Some("x-apple.systempreferences:com.apple.preference.security?Privacy_RemovableVolumes")
        }
        _ => None,
    }
}

/// Looks for `<name>.local` once (the page asks again every few seconds). Names are checked so
/// nothing but a host label reaches the resolver.
#[tauri::command(async)]
fn resolve_local(name: String) -> Option<String> {
    if !valid_host(&name) {
        return None;
    }
    format!("{name}.local:80")
        .to_socket_addrs()
        .ok()?
        .map(|a| a.ip())
        .find(|ip| ip.is_ipv4())
        .map(|ip| ip.to_string())
}

pub fn valid_host(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 63
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Debug aid: with SKYCTL_IMAGER_DEBUG set, the page says on standard error what it drew.
#[tauri::command(async)]
fn ui_ready(note: String) {
    if std::env::var_os("SKYCTL_IMAGER_DEBUG").is_some() {
        eprintln!("ui: {note}");
    }
}

#[tauri::command(async)]
fn save_report(text: String) -> Result<String, String> {
    let dir = app_home().join("Reports");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let p = dir.join(format!("report-{secs}.jsonl"));
    std::fs::write(&p, text).map_err(|e| e.to_string())?;
    Ok(p.display().to_string())
}

pub fn run() {
    store::remove_stale_settings(&std::env::temp_dir());
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(cli::Runs::default())
        .invoke_handler(tauri::generate_handler![
            home_info,
            save_remembered,
            write_settings,
            remove_settings,
            cli_start,
            cli_stdin,
            cli_kill,
            pick_file,
            pick_folder,
            free_space,
            open_logs,
            pick_key_file,
            list_folders,
            reveal,
            open_url,
            open_privacy_pane,
            resolve_local,
            ui_ready,
            save_report,
            set_library,
            clear_library,
            save_board_name,
            save_board_hostname,
            folder_facts
        ])
        .build(tauri::generate_context!())
        .expect("the window")
        .run(|app, event| match event {
            // Closing the window and quitting are the same: no child of ours outlives the app.
            tauri::RunEvent::WindowEvent {
                event: tauri::WindowEvent::CloseRequested { api, .. },
                ..
            } => {
                if !QUITTING.load(Ordering::SeqCst) {
                    api.prevent_close();
                    quit(app);
                }
            }
            tauri::RunEvent::ExitRequested { api, code, .. } => {
                if code.is_none() && !QUITTING.load(Ordering::SeqCst) {
                    api.prevent_exit();
                    quit(app);
                }
            }
            // Whatever way out was taken, nothing stays behind.
            tauri::RunEvent::Exit => {
                app.state::<cli::Runs>()
                    .stop_all(Duration::from_millis(500));
            }
            _ => {}
        });
}

static QUITTING: AtomicBool = AtomicBool::new(false);

/// What the person is asked when a disk write is running and the app is quit.
pub const QUIT_WHILE_WRITING: &str =
    "A write is running: quitting stops it and the box will need writing again.";

/// Quit: ask first when a disk write is running; then every child is cancelled (an elevated one
/// through its cancel file) and the app exits. Never blocks the event loop.
fn quit(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let runs = app.state::<cli::Runs>().inner().clone();
        if runs.status().1 {
            let go = app
                .dialog()
                .message(QUIT_WHILE_WRITING)
                .title("SkyCtl Imager")
                .kind(tauri_plugin_dialog::MessageDialogKind::Warning)
                .buttons(tauri_plugin_dialog::MessageDialogButtons::OkCancelCustom(
                    "Quit and stop the write".into(),
                    "Keep writing".into(),
                ))
                .blocking_show();
            if !go {
                return;
            }
        }
        QUITTING.store(true, Ordering::SeqCst);
        runs.stop_all(Duration::from_secs(10));
        app.exit(0);
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn free_space_is_read_from_df_output() {
        let t = "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/disk6s1 976490576 100 2000 1% /Volumes/Extreme Pro\n";
        assert_eq!(super::free_from_df(t), Some(2000 * 1024));
        assert_eq!(super::free_from_df("nothing"), None);
    }

    use super::{privacy_pane_url, valid_host};

    #[test]
    fn only_the_two_privacy_panes_can_be_opened() {
        assert!(
            privacy_pane_url("full_disk")
                .unwrap()
                .ends_with("Privacy_AllFiles")
        );
        assert!(
            privacy_pane_url("removable")
                .unwrap()
                .ends_with("Privacy_RemovableVolumes")
        );
        assert!(privacy_pane_url("https://evil.example").is_none());
    }

    #[test]
    fn host_names_are_labels_only() {
        assert!(valid_host("asiair-cm4-7f3a"));
        for bad in ["", "a b", "x.local", "-a", "a-", "A", "a/../b", "a:8080"] {
            assert!(!valid_host(bad), "{bad}");
        }
    }
}
