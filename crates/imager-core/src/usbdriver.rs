//! Raspberry Pi's Windows USB driver installer for the CM4 (`rpiboot_setup.exe`).
//!
//! Windows needs a WinUSB driver bound to the CM4's boot device before any program can talk to it.
//! Raspberry Pi publishes an installer that does it (it uses libwdi). It is **Raspberry Pi's, it is
//! not in this repository and it is not part of our downloads**: `skyctl-imager install-usb-driver`
//! fetches it from Raspberry Pi's own release, checks its size and SHA-256 against the pin below and
//! only then runs it. Windows asks the person to accept the driver itself; this program installs and
//! signs no driver of its own. The licence notes are in NOTICE.md.

use crate::{Error, Result};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const RELEASE_TAG: &str = "windows-v1.1";
pub const RELEASE_PAGE: &str = "https://github.com/raspberrypi/usbboot/releases/tag/windows-v1.1";
pub const URL: &str =
    "https://github.com/raspberrypi/usbboot/releases/download/windows-v1.1/rpiboot_setup.exe";
pub const FILE_NAME: &str = "rpiboot_setup.exe";
pub const SIZE: u64 = 34_282_704;
pub const SHA256: &str = "4f700ef27909a543051270153ac238f48dee91736ecfa558b6c94f1184d66c15";

/// Where the installer is kept: next to the boot files' folder, in the person's own space.
pub fn dir_in(root: &Path) -> PathBuf {
    root.join("Raspberry Pi USB driver")
}

fn sha_of(path: &Path) -> Result<(String, u64)> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut n = 0u64;
    loop {
        let k = f.read(&mut buf)?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        n += k as u64;
    }
    Ok((format!("{:x}", h.finalize()), n))
}

/// The installer's path in `dir` when it is there and matches its pin.
pub fn check(dir: &Path) -> Result<PathBuf> {
    let path = dir.join(FILE_NAME);
    let (sum, n) = sha_of(&path)?;
    if n != SIZE || sum != SHA256 {
        return Err(Error::ImageBad(format!(
            "{FILE_NAME} does not match its pinned SHA-256; it is not run"
        )));
    }
    Ok(path)
}

/// Downloads the installer into `dir` unless a checked copy is there; a download that does not
/// match the pin is deleted and never run. Returns the path and whether it was downloaded.
pub fn fetch(
    dir: &Path,
    get: &mut dyn FnMut(&str, u64, &mut dyn Write) -> Result<()>,
) -> Result<(PathBuf, bool)> {
    std::fs::create_dir_all(dir)?;
    if let Ok(p) = check(dir) {
        return Ok((p, false));
    }
    let part = dir.join(format!("{FILE_NAME}.part"));
    {
        let mut f = std::fs::File::create(&part)?;
        get(URL, SIZE, &mut f)?;
        f.sync_all()?;
    }
    let (sum, n) = sha_of(&part)?;
    if n != SIZE || sum != SHA256 {
        let _ = std::fs::remove_file(&part);
        return Err(Error::ImageBad(format!(
            "{FILE_NAME} downloaded from Raspberry Pi's release does not match its SHA-256; it is not run"
        )));
    }
    let path = dir.join(FILE_NAME);
    let _ = std::fs::remove_file(&path);
    std::fs::rename(&part, &path)?;
    Ok((path, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_download_that_does_not_match_the_pin_is_deleted_and_never_run() {
        let d = tempfile::tempdir().unwrap();
        let mut asked = vec![];
        let r = fetch(d.path(), &mut |url, _l, out| {
            asked.push(url.to_string());
            out.write_all(b"tampered").map_err(Error::Io)
        });
        assert!(matches!(r, Err(Error::ImageBad(_))));
        assert_eq!(asked, [URL]);
        assert!(!d.path().join(FILE_NAME).exists());
        assert!(!d.path().join(format!("{FILE_NAME}.part")).exists());
    }

    #[test]
    fn a_copy_that_is_there_but_wrong_is_not_trusted() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(FILE_NAME), b"something else").unwrap();
        assert!(check(d.path()).is_err());
    }

    #[test]
    fn the_pin_is_well_formed_and_from_the_official_release() {
        assert_eq!(SHA256.len(), 64);
        assert!(SHA256.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(
            URL.starts_with(
                "https://github.com/raspberrypi/usbboot/releases/download/windows-v1.1/"
            )
        );
    }
}
