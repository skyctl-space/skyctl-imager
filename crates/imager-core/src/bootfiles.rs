//! Raspberry Pi's boot files for the rpiboot step, from a PINNED commit of
//! `raspberrypi/usbboot`, each checked by SHA-256 before it is ever sent to a module.
//!
//! The files are Raspberry Pi's, under the "LICENSE.firmware" of that repository (binary
//! redistribution only, unmodified, with the copyright notice and the disclaimer, only for
//! Raspberry Pi devices; see NOTICE.md). They are NOT in this repository: `skyctl-imager
//! boot-files` downloads them to the person's computer, next to a copy of that licence. A file
//! that does not match its pinned SHA-256 is never used.
//!
//! - `bootfiles.bin` (a tar: the BCM2711's `bootcode4.bin`, DDR set-up, firmware, under `2711/`),
//! - `boot.img` (the mass-storage gadget: a Linux kernel and initramfs that exports the eMMC),
//! - `config.txt` (loads `boot.img` as the RAM disk).

use crate::rpiboot::BootFiles;
use crate::{Error, Result};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const USBBOOT_COMMIT: &str = "7def881b7caade5044528a886d5d7c84b64d9ec3";
pub const USBBOOT_COMMIT_DATE: &str = "2026-12-11";

#[derive(Debug, Clone, Copy)]
pub struct Pinned {
    /// The file's name on this computer.
    pub name: &'static str,
    /// Its path in the usbboot repository at the pinned commit.
    pub repo_path: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

pub const FILES: &[Pinned] = &[
    Pinned {
        name: "bootfiles.bin",
        repo_path: "firmware/bootfiles.bin",
        size: 1_536_000,
        sha256: "77bb80cbd6b11909c32cf8ca7d890a02052c6681e01e3380dbc48997429c3b06",
    },
    Pinned {
        name: "boot.img",
        repo_path: "mass-storage-gadget64/boot.img",
        size: 29_360_640,
        sha256: "e68d4614a0cbdb8404670e350b2ab261f4233dfba5e05e6d7dd691fd33bf254f",
    },
    Pinned {
        name: "config.txt",
        repo_path: "mass-storage-gadget64/config.txt",
        size: 238,
        sha256: "f74a9db07cd32f418e25754134840b138486e39cda2a4e536042b86c5c67b687",
    },
    Pinned {
        name: "LICENSE.firmware",
        repo_path: "LICENSE.firmware",
        size: 1448,
        sha256: "654f7876fd9e4cc1b93b071baf6da58df1f263f7591948c69e1978e2ee43d367",
    },
];

pub fn url_of(p: &Pinned) -> String {
    format!(
        "https://raw.githubusercontent.com/raspberrypi/usbboot/{USBBOOT_COMMIT}/{}",
        p.repo_path
    )
}

/// The folder for this pin under `root`.
pub fn dir_in(root: &Path) -> PathBuf {
    root.join(format!("usbboot-{}", &USBBOOT_COMMIT[..8]))
}

fn sha_of(path: &Path) -> Result<(String, u64)> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; crate::util::CHUNK];
    let mut n = 0u64;
    loop {
        let k = f.read(&mut buf)?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        n += k as u64;
    }
    Ok((hex::encode(h.finalize()), n))
}

/// Whether every pinned file is in `dir` and matches.
pub fn check_dir(dir: &Path) -> Result<()> {
    for p in FILES {
        let path = dir.join(p.name);
        let (sum, n) = sha_of(&path).map_err(|e| match e {
            Error::Io(io) if io.kind() != std::io::ErrorKind::NotFound => {
                Error::unreadable(&format!("the boot file {}", p.name), &path, &io)
            }
            _ => Error::NoBackend(format!(
                "the boot file {} is missing in {}: run `skyctl-imager boot-files`",
                p.name,
                dir.display()
            )),
        })?;
        if n != p.size || sum != p.sha256 {
            return Err(Error::ImageBad(format!(
                "the boot file {} does not match its pinned SHA-256; it is not used",
                p.name
            )));
        }
    }
    Ok(())
}

/// Downloads what is missing or wrong into `dir`, checking each file against its pin before it
/// is put in place. `get` fetches a URL into a writer (the real one is [`http_get`]).
pub fn fetch(
    dir: &Path,
    get: &mut dyn FnMut(&str, u64, &mut dyn Write) -> Result<()>,
    on_file: &mut dyn FnMut(&str),
) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    for p in FILES {
        let path = dir.join(p.name);
        if sha_of(&path).is_ok_and(|(s, n)| s == p.sha256 && n == p.size) {
            continue;
        }
        on_file(p.name);
        let part = dir.join(format!("{}.part", p.name));
        {
            let mut f = std::fs::File::create(&part)?;
            get(&url_of(p), p.size, &mut f)?;
            f.sync_all()?;
        }
        let (sum, n) = sha_of(&part)?;
        if n != p.size || sum != p.sha256 {
            let _ = std::fs::remove_file(&part);
            return Err(Error::ImageBad(format!(
                "{} downloaded from the pinned commit does not match its SHA-256",
                p.name
            )));
        }
        std::fs::rename(&part, &path)?;
    }
    Ok(())
}

/// The real download: HTTPS, at most `limit` bytes.
pub fn http_get(url: &str, limit: u64, out: &mut dyn Write) -> Result<()> {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let resp = ureq::get(url)
        .call()
        .map_err(|e| Error::NoBackend(format!("download failed: {e}")))?;
    let mut r = resp
        .into_body()
        .into_with_config()
        .limit(limit + 1)
        .reader();
    std::io::copy(&mut r, out).map_err(|e| Error::NoBackend(format!("download failed: {e}")))?;
    Ok(())
}

/// The files, as the BCM2711's ROM and gadget ask for them: `bootcode4.bin` and the firmware from
/// inside `bootfiles.bin` (under `2711/`), `boot.img` and `config.txt` from the folder. Only a
/// folder that passed [`check_dir`] can be opened.
pub struct BootFileSet {
    dir: PathBuf,
    bootfiles: Vec<u8>,
}

impl BootFileSet {
    pub fn open(dir: &Path) -> Result<BootFileSet> {
        check_dir(dir)?;
        Ok(BootFileSet {
            dir: dir.to_path_buf(),
            bootfiles: std::fs::read(dir.join("bootfiles.bin"))?,
        })
    }
}

impl BootFiles for BootFileSet {
    fn get(&mut self, name: &str) -> Option<Vec<u8>> {
        // Inside the tar first, as usbboot does, then the two loose files.
        let want = format!("2711/{name}");
        let mut ar = tar::Archive::new(&self.bootfiles[..]);
        for e in ar.entries().ok()? {
            let mut e = e.ok()?;
            if e.path().ok()?.to_string_lossy() == want && e.header().entry_type().is_file() {
                let mut v = Vec::new();
                e.read_to_end(&mut v).ok()?;
                return Some(v);
            }
        }
        match name {
            "boot.img" | "config.txt" => std::fs::read(self.dir.join(name)).ok(),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_does_not_match_its_pin_is_never_used() {
        let d = tempfile::tempdir().unwrap();
        assert!(matches!(check_dir(d.path()), Err(Error::NoBackend(_))));
        for p in FILES {
            std::fs::write(d.path().join(p.name), b"not the real file").unwrap();
        }
        assert!(matches!(
            BootFileSet::open(d.path()),
            Err(Error::ImageBad(_))
        ));
    }

    #[test]
    fn fetch_checks_each_download_against_its_pin() {
        let d = tempfile::tempdir().unwrap();
        let mut asked = vec![];
        let r = fetch(
            d.path(),
            &mut |url, _l, out| {
                asked.push(url.to_string());
                out.write_all(b"tampered").map_err(Error::Io)
            },
            &mut |_| {},
        );
        assert!(matches!(r, Err(Error::ImageBad(_))));
        assert!(
            asked[0].contains(USBBOOT_COMMIT),
            "the URL is pinned to a commit, not a branch"
        );
        assert!(
            !d.path().join("bootfiles.bin").exists(),
            "a bad download is not kept"
        );
    }

    /// Run by hand with the real files: `SKYCTL_TEST_BOOT_FILES=<dir> cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn the_real_boot_files_serve_what_the_rom_asks_for() {
        let dir = std::env::var("SKYCTL_TEST_BOOT_FILES").expect("a folder made by `boot-files`");
        let mut f = BootFileSet::open(Path::new(&dir)).unwrap();
        assert_eq!(f.get("bootcode4.bin").unwrap().len(), 51_418);
        assert_eq!(f.get("config.txt").unwrap().len(), 238);
        assert_eq!(f.get("boot.img").unwrap().len(), 29_360_640);
        assert!(f.get("nothing-like-this").is_none());
    }

    #[test]
    fn the_pins_are_well_formed() {
        for p in FILES {
            assert_eq!(p.sha256.len(), 64);
            assert!(p.sha256.chars().all(|c| c.is_ascii_hexdigit()));
        }
        assert_eq!(USBBOOT_COMMIT.len(), 40);
    }
}
