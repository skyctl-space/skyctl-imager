//! The library: one folder, asked for once, that keeps what is known per board (docs/design/
//! library.md). `<library>/library.json`, `boards/<key>/{board.json, history.jsonl, backups/,
//! firmware/, fingerprints/}`, `legacy/` (adopted backups not yet tied to a board), `releases/`.
//!
//! Backups are format 2 (one file per partition, `backupfmt`), identical files are kept once
//! (`objects`), and a backup somebody else made can be imported (`import`). Format 1 backups
//! stay readable. A file system that cannot hold a file of 4 GB (FAT32) is refused.
//!
//! The library is the person's own private folder: it does hold the factory system, with whatever
//! is in it. What is printed or logged about a board goes through `boardid::last4` / `redact`.

pub mod adopt;
pub mod gate;
pub mod import;
pub mod objects;
pub mod token;

use crate::boardid::{self, BoardId};
use crate::util::utc_stamp;
use crate::wholedisk;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const LIBRARY_FILE: &str = "library.json";
pub const BOARD_FILE: &str = "board.json";
pub const HISTORY_FILE: &str = "history.jsonl";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FsInfo {
    pub kind: String,
    pub hard_links: bool,
    pub max_file_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryInfo {
    pub format: u32,
    pub library_id: String,
    pub created_utc: String,
    pub tool_version: String,
    pub filesystem: FsInfo,
    #[serde(default)]
    pub boot_files_pin: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BackupEntry {
    /// The folder's name under `backups/`: `<stamp>-<kind>`.
    pub id: String,
    /// `stock` (the factory system as it came) or `other` (a disk that was neither stock nor ours).
    pub kind: String,
    pub made_utc: String,
    pub raw_identity: String,
    pub uncompressed_size: u64,
    pub stored_bytes: u64,
    #[serde(default)]
    pub last_checked_utc: Option<String>,
    /// `pass`, `fail` or `unchecked`.
    pub checks: String,
    #[serde(default)]
    pub overrides: Vec<String>,
    /// `made` (by this tool, in a run) or `adopted`.
    #[serde(default)]
    pub origin: String,
    /// How an adopted backup was tied to this board: `identity`, `ledger` or `person`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bound_by: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FirmwareEntry {
    pub seed_name: String,
    pub file: String,
    pub size: u64,
    pub sha256: String,
    pub from_backup: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OnDiskNow {
    pub class: String,
    #[serde(default)]
    pub system: Option<String>,
    pub since_utc: String,
    #[serde(default)]
    pub raw_identity: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BoardRecord {
    pub format: u32,
    pub board_key: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub box_id: String,
    #[serde(default)]
    pub nickname: Option<String>,
    /// `hardware`, `mac` or `disk` (the RK3568's interim key).
    #[serde(default)]
    pub strength: String,
    pub first_seen_utc: String,
    pub last_seen_utc: String,
    #[serde(default)]
    pub ids_seen: Value,
    #[serde(default)]
    pub stock_backup: Option<String>,
    #[serde(default)]
    pub firmware: Vec<FirmwareEntry>,
    #[serde(default)]
    pub backups: Vec<BackupEntry>,
    #[serde(default)]
    pub on_disk_now: Option<OnDiskNow>,
}

impl BoardRecord {
    /// The newest stock backup whose last check passed.
    pub fn best_stock(&self) -> Option<&BackupEntry> {
        self.backups
            .iter()
            .filter(|b| b.kind == "stock" && b.checks == "pass")
            .max_by(|a, b| a.made_utc.cmp(&b.made_utc))
    }

    fn refresh_stock(&mut self) {
        self.stock_backup = self.best_stock().map(|b| b.id.clone());
    }

    pub fn shown_name(&self) -> String {
        self.nickname
            .clone()
            .unwrap_or_else(|| format!("board ...{}", boardid::last4(&self.board_key)))
    }
}

#[derive(Debug, Clone)]
pub struct Library {
    root: PathBuf,
    info: LibraryInfo,
}

// ------------------------------------------------------------------------------ file system

/// The kind of file system holding `path`: `msdos` (any FAT), `exfat`, `apfs`, `ext4`..., or
/// `unknown`. Only used to refuse FAT and to say what the library keeps.
pub fn fs_kind(path: &Path) -> String {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap_or_default();
        let mut s: libc::statfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statfs(c.as_ptr(), &mut s) } == 0 {
            let name: Vec<u8> = s
                .f_fstypename
                .iter()
                .take_while(|c| **c != 0)
                .map(|c| *c as u8)
                .collect();
            return String::from_utf8_lossy(&name).into_owned();
        }
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap_or_default();
        let mut s: libc::statfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statfs(c.as_ptr(), &mut s) } == 0 {
            return match s.f_type as u64 {
                0x4d44 => "msdos",
                0x2011BAB0 => "exfat",
                0xEF53 => "ext4",
                0x9123683E => "btrfs",
                0x58465342 => "xfs",
                0x5346544e => "ntfs",
                _ => "unknown",
            }
            .into();
        }
    }
    #[cfg(windows)]
    {
        if let Some(k) = windows_fs_kind(path) {
            return k;
        }
    }
    let _ = path;
    "unknown".into()
}

/// Windows: the file system of the volume that holds `path`, named as the others are (`msdos` for
/// FAT and FAT32, `exfat`, `ntfs`, `refs`).
#[cfg(windows)]
fn windows_fs_kind(path: &Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{GetVolumeInformationW, GetVolumePathNameW};
    let w: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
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
    let k = String::from_utf16_lossy(&name[..n]).to_ascii_lowercase();
    Some(match k.as_str() {
        "fat" | "fat32" => "msdos".to_string(),
        _ => k,
    })
}

/// Free bytes on the file system holding `path`, when the system says.
pub fn free_bytes(path: &Path) -> Option<u64> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let w: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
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
        if ok != 0 {
            return Some(avail);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c.as_ptr(), &mut s) } == 0 {
            return Some((s.f_bavail as u64).saturating_mul(s.f_frsize as u64));
        }
    }
    let _ = path;
    None
}

/// Tested, not guessed: write a file, link it, read it back through the link, delete both.
fn test_hard_links(dir: &Path) -> bool {
    let a = dir.join(".linktest-a");
    let b = dir.join(".linktest-b");
    let _ = std::fs::remove_file(&a);
    let _ = std::fs::remove_file(&b);
    let ok = (|| -> std::io::Result<bool> {
        std::fs::write(&a, b"skyctl")?;
        std::fs::hard_link(&a, &b)?;
        Ok(std::fs::read(&b)? == b"skyctl")
    })()
    .unwrap_or(false);
    let _ = std::fs::remove_file(&a);
    let _ = std::fs::remove_file(&b);
    ok
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn stamp_of(unix: i64) -> String {
    utc_stamp(unix)
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == 'T')
        .collect()
}

impl Library {
    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn info(&self) -> &LibraryInfo {
        &self.info
    }
    pub fn boards_dir(&self) -> PathBuf {
        self.root.join("boards")
    }
    pub fn legacy_dir(&self) -> PathBuf {
        self.root.join("legacy")
    }
    pub fn releases_dir(&self) -> PathBuf {
        self.root.join("releases")
    }
    pub fn board_dir(&self, key: &str) -> PathBuf {
        self.boards_dir().join(boardid::folder_of(key))
    }

    /// Makes a library in `dir` (an existing folder, or one this creates). Refuses FAT.
    pub fn init(dir: &Path) -> Result<Library> {
        Library::init_on(
            dir,
            &fs_kind(
                dir.parent()
                    .filter(|p| !dir.exists() && p.exists())
                    .unwrap_or(dir),
            ),
        )
    }

    /// [`Library::init`] for a file system of the given kind (the tests say `msdos`).
    pub fn init_on(dir: &Path, kind: &str) -> Result<Library> {
        if kind == "msdos" || kind == "fat32" || kind == "vfat" {
            return Err(Error::LibraryUnfit(
                "this drive is formatted FAT32, which cannot hold a file of 4 GB or more, and a backup is bigger. Choose a folder on a drive formatted exFAT, APFS, NTFS or ext4.".into(),
            ));
        }
        if dir.join(LIBRARY_FILE).exists() {
            return Library::open(dir);
        }
        std::fs::create_dir_all(dir)
            .map_err(|e| Error::unreadable("the library folder", dir, &e))?;
        for d in ["boards", "legacy", "releases", "cache"] {
            std::fs::create_dir_all(dir.join(d))?;
        }
        let hard_links = test_hard_links(dir);
        let now = crate::util::now_unix();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut h = sha2_hex(&format!("{nanos}{}{}", std::process::id(), dir.display()));
        h.truncate(8);
        let info = LibraryInfo {
            format: 1,
            library_id: format!("lib-{h}"),
            created_utc: utc_stamp(now),
            tool_version: env!("CARGO_PKG_VERSION").into(),
            filesystem: FsInfo {
                kind: kind.to_string(),
                hard_links,
                max_file_bytes: None,
            },
            boot_files_pin: None,
        };
        write_atomic(
            &dir.join(LIBRARY_FILE),
            &serde_json::to_vec_pretty(&info).unwrap(),
        )?;
        Ok(Library {
            root: dir.to_path_buf(),
            info,
        })
    }

    /// Opens a library; a folder with no `library.json` is `library_missing`, never made silently.
    pub fn open(dir: &Path) -> Result<Library> {
        let raw = std::fs::read(dir.join(LIBRARY_FILE)).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                Error::LibraryMissing(format!(
                    "{} is not a library (no {LIBRARY_FILE}); if the drive is not connected, connect it. `library init` makes a new one.",
                    dir.display()
                ))
            } else {
                Error::unreadable("the library", &dir.join(LIBRARY_FILE), &e)
            }
        })?;
        let info: LibraryInfo = serde_json::from_slice(&raw)
            .map_err(|e| Error::LibraryUnfit(format!("{LIBRARY_FILE}: {e}")))?;
        if info.format != 1 {
            return Err(Error::LibraryUnfit(format!(
                "this library has format {}, which this version does not know",
                info.format
            )));
        }
        Ok(Library {
            root: dir.to_path_buf(),
            info,
        })
    }

    /// Whether the library is still there: its `library.json` reads and is this library's. A drive
    /// pulled during a run is `library_lost`, never a new empty library at the old path.
    pub fn ensure_reachable(&self) -> Result<()> {
        let lost = |why: String| {
            Error::LibraryLost(format!(
                "the library at {} is not reachable any more ({why}). Connect the drive again; nothing was written to the box.",
                self.root.display()
            ))
        };
        let raw = std::fs::read(self.root.join(LIBRARY_FILE)).map_err(|e| lost(e.to_string()))?;
        let info: LibraryInfo =
            serde_json::from_slice(&raw).map_err(|e| lost(format!("{LIBRARY_FILE}: {e}")))?;
        if info.library_id != self.info.library_id {
            return Err(lost("it is another library now".into()));
        }
        Ok(())
    }

    // -------------------------------------------------------------------------- boards

    pub fn boards(&self) -> Result<Vec<BoardRecord>> {
        let mut v = vec![];
        let Ok(rd) = std::fs::read_dir(self.boards_dir()) else {
            return Ok(v);
        };
        for e in rd.flatten() {
            let p = e.path().join(BOARD_FILE);
            if let Ok(raw) = std::fs::read(&p) {
                let r: BoardRecord = serde_json::from_slice(&raw)
                    .map_err(|e| Error::LibraryUnfit(format!("{}: {e}", p.display())))?;
                v.push(r);
            }
        }
        v.sort_by(|a, b| {
            a.first_seen_utc
                .cmp(&b.first_seen_utc)
                .then(a.board_key.cmp(&b.board_key))
        });
        Ok(v)
    }

    pub fn board(&self, key: &str) -> Result<Option<BoardRecord>> {
        let key = key.to_ascii_lowercase();
        Ok(self
            .boards()?
            .into_iter()
            .find(|b| b.board_key == key || b.aliases.contains(&key)))
    }

    /// Looks a board up by what this run read. Two ids that disagree stop the run
    /// (`identity_conflict`); a fallback id matches only when the primary was not read.
    pub fn lookup(&self, id: &BoardId) -> Result<Option<BoardRecord>> {
        let boards = self.boards()?;
        let mac_of = |keys: &[String]| keys.iter().find(|k| k.starts_with("cm4:mac:")).cloned();
        if let Some(b) = boards.iter().find(|b| b.board_key == id.key()) {
            // Same primary id: its MAC must not have changed.
            if let (Some(a), Some(c)) = (mac_of(&b.aliases), mac_of(id.aliases()))
                && a != c
            {
                return Err(boardid::conflict(&b.board_key, id.key()));
            }
            return Ok(Some(b.clone()));
        }
        let mine: Vec<String> = std::iter::once(id.key().to_string())
            .chain(id.aliases().iter().cloned())
            .collect();
        for b in &boards {
            let theirs: Vec<&String> = std::iter::once(&b.board_key)
                .chain(b.aliases.iter())
                .collect();
            if mine.iter().any(|m| theirs.contains(&m)) {
                // Matched by a fallback alone. Fine when we read no primary (a MAC key), or when
                // the record has none; a different serial with the same MAC is a conflict.
                let both_serial = id.key().contains(":serial:") && b.board_key.contains(":serial:");
                if both_serial {
                    return Err(boardid::conflict(&b.board_key, id.key()));
                }
                return Ok(Some(b.clone()));
            }
        }
        Ok(None)
    }

    pub fn save_board(&self, r: &BoardRecord) -> Result<()> {
        let dir = self.board_dir(&r.board_key);
        std::fs::create_dir_all(&dir)?;
        write_atomic(
            &dir.join(BOARD_FILE),
            &serde_json::to_vec_pretty(r).unwrap(),
        )
    }

    /// Appends one line to the board's history (never rewritten).
    pub fn history(&self, key: &str, mut line: Value) -> Result<()> {
        let dir = self.board_dir(key);
        std::fs::create_dir_all(&dir)?;
        // A line kept while the library was away carries its own time.
        if line.get("utc").is_none() {
            line["utc"] = json!(utc_stamp(crate::util::now_unix()));
        }
        if line.get("tool_version").is_none() {
            line["tool_version"] = json!(env!("CARGO_PKG_VERSION"));
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(HISTORY_FILE))?;
        writeln!(f, "{}", serde_json::to_string(&line).unwrap())?;
        f.sync_all()?;
        Ok(())
    }

    pub fn read_history(&self, key: &str) -> Vec<Value> {
        std::fs::read_to_string(self.board_dir(key).join(HISTORY_FILE))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }

    /// The board's record, made when new, with what this run read. Ids of the library's own
    /// record are never replaced.
    pub fn touch(
        &self,
        id: &BoardId,
        box_id: &str,
        disk: Option<&crate::hostdisk::DiskInfo>,
    ) -> Result<BoardRecord> {
        let now = utc_stamp(crate::util::now_unix());
        let mut ids = json!({
            "usb_serial_stage2": id.ids().usb_serial_stage2,
            "metadata": id.ids().metadata,
        });
        if let Some(d) = disk {
            ids["disk_model"] = json!(d.model);
            ids["disk_serial"] = json!(d.serial);
            ids["disk_bytes"] = json!(d.size_bytes);
        }
        let strength = serde_json::to_value(id.strength())
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_default();
        let mut r = match self.lookup(id)? {
            Some(mut r) => {
                for k in std::iter::once(&id.key().to_string()).chain(id.aliases().iter()) {
                    if *k != r.board_key && !r.aliases.contains(k) {
                        r.aliases.push(k.clone());
                    }
                }
                r
            }
            None => BoardRecord {
                format: 1,
                board_key: id.key().to_string(),
                aliases: id.aliases().to_vec(),
                box_id: box_id.to_string(),
                nickname: None,
                strength,
                first_seen_utc: now.clone(),
                last_seen_utc: now.clone(),
                ids_seen: Value::Null,
                stock_backup: None,
                firmware: vec![],
                backups: vec![],
                on_disk_now: None,
            },
        };
        r.last_seen_utc = now;
        r.ids_seen = ids;
        r.refresh_stock();
        self.save_board(&r)?;
        Ok(r)
    }

    // -------------------------------------------------------------------------- cards

    /// The key of a Raspberry Pi card or drive: `card:` and 8 hex digits of what the disk reports
    /// (model, serial, size). The same card gives the same key; a reader that reports no serial
    /// gives one key to every card of that model and size, and their backups sit together.
    pub fn card_key(model: &str, serial: &str, size: u64) -> String {
        use sha2::{Digest, Sha256};
        let h = Sha256::digest(format!("{model}|{serial}|{size}").as_bytes());
        format!("card:{}", &hex::encode(h)[..8])
    }

    /// The record of a card, made when new (`box_id` `raspberry-pi`, shown under its model and size).
    /// Its backups are kept like a board's: `boards/card-<id>/backups/<stamp>-card/`, kind `card`.
    pub fn touch_card(&self, disk: &crate::hostdisk::DiskInfo) -> Result<BoardRecord> {
        let key = Library::card_key(&disk.model, &disk.serial, disk.size_bytes);
        let now = utc_stamp(crate::util::now_unix());
        let mut r = match self.board(&key)? {
            Some(r) => r,
            None => BoardRecord {
                format: 1,
                board_key: key,
                aliases: vec![],
                box_id: "raspberry-pi".into(),
                nickname: Some(format!(
                    "{} ({:.0} GB)",
                    if disk.model.trim().is_empty() {
                        "Card or drive"
                    } else {
                        disk.model.trim()
                    },
                    disk.size_bytes as f64 / 1e9
                )),
                strength: "card".into(),
                first_seen_utc: now.clone(),
                last_seen_utc: now.clone(),
                ids_seen: Value::Null,
                stock_backup: None,
                firmware: vec![],
                backups: vec![],
                on_disk_now: None,
            },
        };
        r.last_seen_utc = now;
        r.ids_seen = json!({"disk_model": disk.model, "disk_bytes": disk.size_bytes});
        self.save_board(&r)?;
        Ok(r)
    }

    // -------------------------------------------------------------------------- backups

    pub fn backup_folder(&self, key: &str, id: &str) -> PathBuf {
        self.board_dir(key).join("backups").join(id)
    }

    /// Where a backup of a run is made first, on the library's own file system so that the move
    /// into the board's folder is a rename.
    pub fn staging_dir(&self) -> PathBuf {
        self.root.join("cache").join("incoming")
    }

    /// Takes a backup folder made by `wholedisk::backup` (in `staging`), keeps it under the board
    /// as `<stamp>-<kind>` and records it. The checks are those of `verify`: the caller has
    /// verified it and says so.
    #[allow(clippy::too_many_arguments)]
    pub fn keep_backup(
        &self,
        key: &str,
        folder: &Path,
        kind: &str,
        rec: &wholedisk::BackupRecord,
        origin: &str,
        bound_by: Option<&str>,
        checks_ok: bool,
    ) -> Result<BackupEntry> {
        let mut id = format!(
            "{}-{kind}",
            rec.created_utc
                .chars()
                .filter(|c| c.is_ascii_digit() || *c == 'T')
                .collect::<String>()
        );
        let base = self.board_dir(key).join("backups");
        std::fs::create_dir_all(&base)?;
        let mut n = 2;
        while base.join(&id).exists() {
            id = format!("{id}-{n}");
            n += 1;
        }
        std::fs::rename(folder, base.join(&id)).map_err(Error::Io)?;
        // Identical partition files are kept once (a failure here only means plain copies).
        let _ = self.link_objects(&base.join(&id), rec);
        let now = utc_stamp(crate::util::now_unix());
        Ok(BackupEntry {
            id,
            kind: kind.into(),
            made_utc: rec.created_utc.clone(),
            raw_identity: rec.identity.clone(),
            uncompressed_size: rec.uncompressed_size,
            stored_bytes: rec.size,
            last_checked_utc: checks_ok.then_some(now),
            checks: if checks_ok { "pass" } else { "unchecked" }.into(),
            overrides: rec
                .overrides
                .iter()
                .flat_map(|o| o.failed_checks.clone())
                .collect(),
            origin: origin.into(),
            bound_by: bound_by.map(String::from),
        })
    }

    pub fn add_backup(&self, r: &mut BoardRecord, e: BackupEntry) -> Result<()> {
        r.backups.retain(|b| b.id != e.id);
        r.backups.push(e);
        r.refresh_stock();
        self.save_board(r)
    }

    /// Writes the firmware files taken from a stock backup into the board's `firmware/` and
    /// records them.
    pub fn keep_firmware(
        &self,
        r: &mut BoardRecord,
        from_backup: &str,
        files: &[(String, Vec<u8>)],
    ) -> Result<()> {
        use sha2::{Digest, Sha256};
        let dir = self.board_dir(&r.board_key).join("firmware");
        std::fs::create_dir_all(&dir)?;
        for (name, data) in files {
            if name.contains('/') || name.contains('\\') || name.contains("..") {
                continue;
            }
            write_atomic(&dir.join(name), data)?;
            r.firmware.retain(|f| f.seed_name != *name);
            r.firmware.push(FirmwareEntry {
                seed_name: name.clone(),
                file: format!("firmware/{name}"),
                size: data.len() as u64,
                sha256: hex::encode(Sha256::digest(data)),
                from_backup: from_backup.into(),
            });
        }
        write_atomic(
            &dir.join("firmware.json"),
            &serde_json::to_vec_pretty(&r.firmware).unwrap(),
        )?;
        self.save_board(r)
    }

    /// The board's own firmware files, from its own record and nowhere else. Firmware taken from a
    /// unit's factory system is only ever used on the unit it came from (docs/firmware-policy.md):
    /// there is no fallback to another board of the same box, and a file at the library's top
    /// level is never read.
    pub fn firmware_for(&self, r: &BoardRecord) -> Result<Vec<(String, Vec<u8>)>> {
        use sha2::{Digest, Sha256};
        Ok(r.firmware
            .iter()
            .filter_map(|f| {
                if f.file.contains("..") || f.file.starts_with('/') {
                    return None;
                }
                let data = std::fs::read(self.board_dir(&r.board_key).join(&f.file)).ok()?;
                (hex::encode(Sha256::digest(&data)) == f.sha256)
                    .then(|| (f.seed_name.clone(), data))
            })
            .collect())
    }

    /// Verifies every backup of a board (or of all), records the result and returns
    /// `(board key, backup id, ok, message)` per backup.
    pub fn check(
        &self,
        only: Option<&str>,
        cancel: &dyn Fn() -> bool,
        mut on_bytes: impl FnMut(u64),
    ) -> Result<Vec<(String, String, bool, String)>> {
        let mut out = vec![];
        for mut r in self.boards()? {
            if let Some(k) = only
                && r.board_key != k
                && !r.aliases.iter().any(|a| a == k)
            {
                continue;
            }
            let mut changed = false;
            let ids: Vec<String> = r.backups.iter().map(|b| b.id.clone()).collect();
            for id in ids {
                let folder = self.backup_folder(&r.board_key, &id);
                let res = wholedisk::verify_backup(&folder, cancel, &mut on_bytes);
                if matches!(res, Err(Error::Cancelled)) {
                    return Err(Error::Cancelled);
                }
                let ok = res.is_ok();
                if let Some(b) = r.backups.iter_mut().find(|b| b.id == id) {
                    b.checks = if ok { "pass" } else { "fail" }.into();
                    b.last_checked_utc = Some(utc_stamp(crate::util::now_unix()));
                    changed = true;
                }
                out.push((
                    r.board_key.clone(),
                    id.clone(),
                    ok,
                    res.err()
                        .map(|e| e.to_string())
                        .unwrap_or_else(|| "matches its checksums".into()),
                ));
                self.history(
                    &r.board_key,
                    json!({"event":"check","backup":id,"checks":if ok {"pass"} else {"fail"}}),
                )?;
            }
            if changed {
                r.refresh_stock();
                self.save_board(&r)?;
            }
        }
        Ok(out)
    }

    /// Removes one backup (by id; `<board key>/<id>` when the same id is on two boards). The only
    /// stock backup of a board needs `allow_last_stock`.
    pub fn forget(&self, what: &str, allow_last_stock: bool) -> Result<(String, String)> {
        let (bkey, id) = match what.rsplit_once('/') {
            Some((k, i)) => (Some(k), i),
            None => (None, what),
        };
        let mut hits = vec![];
        for r in self.boards()? {
            if bkey.is_some_and(|k| r.board_key != k) {
                continue;
            }
            if r.backups.iter().any(|b| b.id == id) {
                hits.push(r);
            }
        }
        if hits.is_empty() {
            let leg = self.legacy_dir().join(id);
            if leg.join(wholedisk::BACKUP_MANIFEST).exists() {
                std::fs::remove_dir_all(&leg)?;
                let _ = self.prune_objects();
                return Ok(("legacy".into(), id.into()));
            }
            return Err(Error::Settings(format!(
                "no backup {what:?} in this library (`library list`)"
            )));
        }
        if hits.len() > 1 {
            return Err(Error::Settings(format!(
                "{id} is on more than one board; name it as <board key>/{id}"
            )));
        }
        let mut r = hits.pop().unwrap();
        let e = r.backups.iter().find(|b| b.id == id).unwrap().clone();
        let stock_count = r.backups.iter().filter(|b| b.kind == "stock").count();
        if e.kind == "stock" && stock_count == 1 && !allow_last_stock {
            return Err(Error::NoWayBackToFactory(format!(
                "{id} is the only factory system backup of {}: forgetting it leaves no way back to the factory system. Give --i-understand-no-way-back-to-factory to do it.",
                boardid::shown(&r.board_key)
            )));
        }
        std::fs::remove_dir_all(self.backup_folder(&r.board_key, id))?;
        let _ = self.prune_objects();
        r.backups.retain(|b| b.id != id);
        r.refresh_stock();
        self.save_board(&r)?;
        self.history(
            &r.board_key,
            json!({"event":"forget","backup":id,"kind":e.kind}),
        )?;
        Ok((r.board_key, id.into()))
    }
}

fn sha2_hex(s: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(s.as_bytes()))
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_b;
