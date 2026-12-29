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

/// `check-access`: can THIS copy of the program (elevated or not) read these files? Each file's
/// first, middle and last bytes are read (a privacy control stops the open or the first read, a
/// bad drive stops the later ones); a folder's files are read the same way. One `info` event
/// `access` per path, then a `result` `access` with `ok` and who ran it.
pub fn check_access(out: &mut crate::out::Out, paths: &[std::path::PathBuf]) -> Result<()> {
    use std::io::{Seek, SeekFrom};
    fn files_of(p: &Path, into: &mut Vec<std::path::PathBuf>) -> std::io::Result<()> {
        if p.is_dir() {
            for e in std::fs::read_dir(p)? {
                let e = e?;
                if e.path().is_file() {
                    into.push(e.path());
                }
            }
        } else {
            into.push(p.to_path_buf());
        }
        Ok(())
    }
    let mut all_ok = true;
    let mut first_error = String::new();
    for p in paths {
        let mut files = vec![];
        let listed = files_of(p, &mut files);
        let mut problems: Vec<(std::path::PathBuf, String)> = vec![];
        if let Err(e) = listed {
            problems.push((p.clone(), e.to_string()));
        }
        let mut read_bytes = 0u64;
        for f in &files {
            let r = (|| -> std::io::Result<u64> {
                let mut h = std::fs::File::open(f)?;
                let len = h.metadata()?.len();
                let mut b = [0u8; 4096];
                let mut got = 0u64;
                for at in [0, len / 2, len.saturating_sub(4096)] {
                    h.seek(SeekFrom::Start(at))?;
                    got += h.read(&mut b)? as u64;
                }
                Ok(got)
            })();
            match r {
                Ok(n) => read_bytes += n,
                Err(e) => problems.push((f.clone(), e.to_string())),
            }
        }
        let ok = problems.is_empty();
        all_ok &= ok;
        if let Some((pp, m)) = problems.first()
            && first_error.is_empty()
        {
            first_error = format!("{}: {m}", pp.display());
        }
        out.event(
            "info",
            serde_json::json!({"code":"access","message":if ok {format!("Can read {}.", p.display())} else {format!("CANNOT read {}: {}", p.display(), first_error)},
                "path":p,"ok":ok,"files":files.len(),"sampled_bytes":read_bytes,"error":problems.first().map(|x| x.1.clone())}),
        );
    }
    let elevated = std::env::var_os(crate::elevate::ENV_ELEVATED).is_some();
    let who = if elevated {
        " by the elevated copy"
    } else {
        ""
    };
    let human = if all_ok {
        vec![format!("Every file can be read{who}.")]
    } else {
        vec![
            format!("Some files cannot be read{who}: {first_error}"),
            how_to_fix(elevated),
        ]
    };
    out.result(
        "access",
        serde_json::json!({"ok":all_ok,"elevated":elevated,"root":crate::elevate::is_root(),"error":first_error,"fix":if all_ok {String::new()} else {how_to_fix(elevated)}}),
        &human,
    );
    Ok(())
}
