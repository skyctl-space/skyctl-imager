//! Reading every input once, as the person who runs the command, before anything else happens.
//!
//! Why: on macOS a program started with administrator rights through `osascript ... with
//! administrator privileges` (`--elevate`) is NOT the terminal any more, and the system's privacy
//! controls (TCC: Removable Volumes, Full Disk Access) apply to it by itself; root does not get
//! around them. The first real CM4 flash (2026-12-28) ran from an external drive: `--elevate`
//! failed at once with "bootfiles.bin is missing" for a file that was there, because an error of
//! any kind while reading it was reported as "missing". Two rules follow:
//!
//! - an input that cannot be read is said so, with the system's words and what to do
//!   (`unreadable`, never "missing"); only a file that is not there is "missing";
//! - the person's own copy of the program reads and checks every input FIRST (the terminal has
//!   the rights), and gives the elevated copy only what it needs: the small files (boot files,
//!   settings) as copies in the private folder; the big ones (bundle, backup) stay where they are.
//!
//! A path that is not there is left alone here (`Ok`): the step that uses it says so in its own words.

use skyctl_imager_core::{Error, Result, bootfiles};
use std::io::Read;
use std::path::Path;

/// One file: opened and one byte read. `NotFound` is not an error here.
pub fn file(what: &str, path: &Path) -> Result<()> {
    match std::fs::File::open(path) {
        Ok(mut f) => {
            let mut b = [0u8; 1];
            match f.read(&mut b) {
                Ok(_) => Ok(()),
                // A directory opens on Unix and fails to read: it is a folder, not our business here.
                Err(e) if e.raw_os_error() == Some(21) => Ok(()),
                Err(e) => Err(Error::unreadable(what, path, &e)),
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Error::unreadable(what, path, &e)),
    }
}

/// A folder: listed.
pub fn folder(what: &str, path: &Path) -> Result<()> {
    match std::fs::read_dir(path) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Error::unreadable(what, path, &e)),
    }
}

/// A bundle folder: its manifest, and the image file it names.
pub fn bundle(path: &Path) -> Result<()> {
    if path.is_dir() || !path.exists() {
        folder("the bundle folder", path)?;
        let m = path.join("manifest.json");
        file("the bundle's manifest.json", &m)?;
        if let Ok(bytes) = std::fs::read(&m)
            && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes)
            && let Some(img) = v["write"]["file"].as_str()
            && !img.contains("..")
        {
            file("the bundle's image", &path.join(img))?;
        }
        Ok(())
    } else {
        file("the bundle", path)
    }
}

/// A backup folder: its record and its image.
pub fn backup(path: &Path) -> Result<()> {
    folder("the backup folder", path)?;
    let m = path.join(skyctl_imager_core::wholedisk::BACKUP_MANIFEST);
    file("the backup's record", &m)?;
    if let Ok(bytes) = std::fs::read(&m)
        && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes)
        && let Some(img) = v["file"].as_str()
        && !img.contains("..")
    {
        file("the backup's image", &path.join(img))?;
    }
    Ok(())
}

/// The boot files: every pinned file.
pub fn boot_files(dir: &Path) -> Result<()> {
    folder("the boot files folder", dir)?;
    for p in bootfiles::FILES {
        file(&format!("the boot file {}", p.name), &dir.join(p.name))?;
    }
    Ok(())
}

pub fn settings(path: &Path) -> Result<()> {
    file("the settings file", path)
}

/// What to do about an unreadable input, said once, in the words of the system it happens on.
pub fn how_to_fix(elevated: bool) -> String {
    if cfg!(target_os = "macos") {
        let who = if elevated {
            "The elevated copy of this program is not the terminal, so it does not get the terminal's access to external and removable drives."
        } else {
            "macOS keeps programs out of some folders (external and removable drives, Documents, Downloads, Desktop) until you allow them."
        };
        format!(
            "{who} Fix: open System Settings > Privacy & Security > Full Disk Access (or Files & Folders > Removable Volumes), switch on the app that runs this command (Terminal, iTerm, or SkyCtl Imager), quit it and open it again. Or run the same command as `sudo skyctl-imager ...` without --elevate (it uses the terminal's access), or copy the files to the internal disk."
        )
    } else {
        "Check the file's permissions (`ls -l`) and that this user may read it, or run the command as an administrator.".into()
    }
}
