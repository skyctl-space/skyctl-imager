//! Stopping a run: Ctrl-C / SIGINT / SIGTERM, the line `cancel` on standard input (a window
//! has no signal for a child it cannot reach), or the file named by `SKYCTL_IMAGER_CANCEL_FILE`
//! appearing (how an elevated copy of the program hears the unprivileged one). The core checks
//! [`requested`] at every chunk, so a stop lands between two chunks, never inside a sector.
//! Once the first byte has been written the `cancelled` error says so.

use std::sync::atomic::{AtomicBool, Ordering};

static CANCEL: AtomicBool = AtomicBool::new(false);
static WRITE_STARTED: AtomicBool = AtomicBool::new(false);
static SKIP_BACKUP: AtomicBool = AtomicBool::new(false);

/// The line `skip-backup` on standard input: the person declined an offered backup.
pub fn skip_backup_requested() -> bool {
    SKIP_BACKUP.load(Ordering::Relaxed)
}

pub fn requested() -> bool {
    CANCEL.load(Ordering::Relaxed)
}

pub fn request() {
    CANCEL.store(true, Ordering::Relaxed);
}

pub fn mark_write_started() {
    WRITE_STARTED.store(true, Ordering::Relaxed);
}

pub fn write_started() -> bool {
    WRITE_STARTED.load(Ordering::Relaxed)
}

/// Installs the watchers. `watch_stdin` is false for a command that reads standard input itself.
pub fn install(watch_stdin: bool) {
    let _ = ctrlc::set_handler(request);
    if watch_stdin {
        std::thread::spawn(|| {
            use std::io::BufRead;
            for line in std::io::stdin().lock().lines() {
                match line {
                    Ok(l) if l.trim().eq_ignore_ascii_case("cancel") => request(),
                    Ok(l) if l.trim().eq_ignore_ascii_case("skip-backup") => {
                        SKIP_BACKUP.store(true, Ordering::Relaxed)
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        });
    }
    if let Some(f) = std::env::var_os("SKYCTL_IMAGER_CANCEL_FILE") {
        let f = std::path::PathBuf::from(f);
        std::thread::spawn(move || {
            loop {
                if f.exists() {
                    request();
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        });
    }
}
