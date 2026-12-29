//! Bringing today's folders (`Documents/SkyCtl Imager/{Backups,Fingerprints,Releases}`) into a
//! library, and tying a backup to a board (docs/design/library.md 5).
//!
//! - Backups of OUR systems are left where they are and ignored: not counted, not copied.
//! - A factory system backup (and a backup of any `other` disk) goes to `legacy/` until it is tied
//!   to a board: by the disk's raw identity at the next flash ([`try_bind`]), by the write
//!   ledger's chain, or by the person typing the backup's 8-character code ([`bind`]).
//! - On one file system a folder is moved (a rename). Across file systems it is copied, the copy
//!   is checked (SHA-256 of every file) and the original stays where it was: this tool never
//!   deletes the person's only copy.

use super::{BoardRecord, Library, write_atomic};
use crate::boardid::{self, BoardId};
use crate::classify::{self, Class};
use crate::util::{sha256_file, utc_stamp};
use crate::writeledger::WriteLedger;
use crate::{Error, Result, backupcheck, boxdef, fingerprint, wholedisk};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LegacyInfo {
    pub kind: String,
    pub box_id: String,
    pub identity: String,
    pub adopted_utc: String,
    pub copied: bool,
    pub checksums_verified_utc: String,
}

#[derive(Debug, Default, Serialize)]
pub struct AdoptReport {
    /// `(folder name in legacy/, kind)`.
    pub backups: Vec<(String, String)>,
    /// Backups of our own systems: left alone, only counted.
    pub ours_ignored: usize,
    /// `(folder name, why)` for what was left out (damaged, blank, unknown box, already there).
    pub skipped: Vec<(String, String)>,
    pub fingerprints: usize,
    pub releases: usize,
    /// At least one folder was copied, not moved: the originals are still where they were.
    pub copied: bool,
}

fn dir_entries(p: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(p)
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let (s, d) = (e.path(), dst.join(e.file_name()));
        if e.file_type()?.is_dir() {
            copy_tree(&s, &d)?;
        } else {
            std::fs::copy(&s, &d)?;
            let a = sha256_file(&s, &|| false, |_| {})?;
            let b = sha256_file(&d, &|| false, |_| {})?;
            if a != b {
                return Err(Error::ImageBad(format!(
                    "the copy of {} does not match the original; nothing was kept",
                    s.display()
                )));
            }
        }
    }
    Ok(())
}

/// Moves `src` to `dst` (a rename), or copies and checks it when a rename cannot be done (another
/// file system). Returns whether it was copied. The original is never deleted after a copy.
pub fn move_or_copy(src: &Path, dst: &Path) -> Result<bool> {
    if let Some(p) = dst.parent() {
        std::fs::create_dir_all(p)?;
    }
    if std::fs::rename(src, dst).is_ok() {
        return Ok(false);
    }
    if dst.exists() {
        std::fs::remove_dir_all(dst).or_else(|_| std::fs::remove_file(dst))?;
    }
    let r = if src.is_dir() {
        copy_tree(src, dst)
    } else {
        std::fs::copy(src, dst).map(|_| ()).map_err(Error::Io)
    };
    if let Err(e) = r {
        let _ = std::fs::remove_dir_all(dst);
        let _ = std::fs::remove_file(dst);
        return Err(e);
    }
    Ok(true)
}

fn identity_in_library(lib: &Library, identity: &str) -> bool {
    let legacy = dir_entries(&lib.legacy_dir()).iter().any(|d| {
        std::fs::read(d.join("legacy.json"))
            .ok()
            .and_then(|r| serde_json::from_slice::<LegacyInfo>(&r).ok())
            .is_some_and(|l| l.identity == identity)
    });
    legacy
        || lib
            .boards()
            .map(|bs| {
                bs.iter()
                    .any(|b| b.backups.iter().any(|e| e.raw_identity == identity))
            })
            .unwrap_or(false)
}

pub fn adopt(
    lib: &Library,
    home: &Path,
    cancel: &dyn Fn() -> bool,
    mut on_bytes: impl FnMut(u64),
) -> Result<AdoptReport> {
    let mut rep = AdoptReport::default();
    for folder in dir_entries(&home.join("Backups"))
        .into_iter()
        .filter(|p| p.is_dir())
    {
        let name = folder.file_name().unwrap().to_string_lossy().into_owned();
        let mut skip = |why: &str| rep.skipped.push((name.clone(), why.to_string()));
        let rec = match wholedisk::read_backup_record(&folder) {
            Ok(r) => r,
            Err(_) => {
                skip("not a backup this version reads");
                continue;
            }
        };
        let Some(b) = boxdef::find(&rec.box_id) else {
            skip("a box this version does not know");
            continue;
        };
        if let Err(e) = wholedisk::verify_backup(&folder, cancel, &mut on_bytes) {
            if matches!(e, Error::Cancelled) {
                return Err(e);
            }
            skip("does not match its checksums");
            continue;
        }
        let class = if b.backup_expect.is_some() {
            let mut img = backupcheck::open_backup(&folder, &rec)?;
            classify::classify(&mut img, b)?.class
        } else {
            Class::Other
        };
        let kind = match class {
            Class::Ours => {
                rep.ours_ignored += 1;
                continue;
            }
            Class::Blank => {
                skip("holds nothing");
                continue;
            }
            Class::Stock => "stock",
            Class::Other => "other",
        };
        if identity_in_library(lib, &rec.identity) {
            skip("already in the library");
            continue;
        }
        let dst = lib.legacy_dir().join(&name);
        if dst.exists() {
            skip("a folder of that name is already in legacy/");
            continue;
        }
        let copied = move_or_copy(&folder, &dst)?;
        rep.copied |= copied;
        let info = LegacyInfo {
            kind: kind.into(),
            box_id: rec.box_id.clone(),
            identity: rec.identity.clone(),
            adopted_utc: utc_stamp(crate::util::now_unix()),
            copied,
            checksums_verified_utc: utc_stamp(crate::util::now_unix()),
        };
        write_atomic(
            &dst.join("legacy.json"),
            &serde_json::to_vec_pretty(&info).unwrap(),
        )?;
        rep.backups.push((name, kind.into()));
    }
    for folder in dir_entries(&home.join("Fingerprints"))
        .into_iter()
        .filter(|p| p.is_dir())
    {
        let Ok(fp) = fingerprint::verify(&folder, cancel) else {
            rep.skipped.push((
                folder.file_name().unwrap().to_string_lossy().into_owned(),
                "the fingerprint does not check".into(),
            ));
            continue;
        };
        let id = BoardId::from_rk3568_disk(&fp.identity);
        let mut r = lib.touch(&id, &fp.box_id, None)?;
        let dst = lib
            .board_dir(&r.board_key)
            .join("fingerprints")
            .join(folder.file_name().unwrap());
        if dst.exists() {
            continue;
        }
        rep.copied |= move_or_copy(&folder, &dst)?;
        rep.fingerprints += 1;
        r.on_disk_now = r.on_disk_now.take();
        lib.save_board(&r)?;
        lib.history(&r.board_key, json!({"event":"fingerprint_adopted","folder":folder.file_name().unwrap().to_string_lossy()}))?;
    }
    for f in dir_entries(&home.join("Releases")) {
        let dst = lib.releases_dir().join(f.file_name().unwrap());
        if dst.exists() {
            continue;
        }
        rep.copied |= move_or_copy(&f, &dst)?;
        rep.releases += 1;
    }
    Ok(rep)
}

fn legacy_list(lib: &Library) -> Vec<(PathBuf, LegacyInfo)> {
    dir_entries(&lib.legacy_dir())
        .into_iter()
        .filter_map(|d| {
            let info: LegacyInfo =
                serde_json::from_slice(&std::fs::read(d.join("legacy.json")).ok()?).ok()?;
            Some((d, info))
        })
        .collect()
}

/// The backups of `legacy/` (name, info) for listing.
pub fn legacy(lib: &Library) -> Vec<(String, LegacyInfo)> {
    legacy_list(lib)
        .into_iter()
        .map(|(d, i)| (d.file_name().unwrap().to_string_lossy().into_owned(), i))
        .collect()
}

fn attach(
    lib: &Library,
    rec: &mut BoardRecord,
    dir: &Path,
    info: &LegacyInfo,
    bound_by: &str,
) -> Result<String> {
    let brec = wholedisk::read_backup_record(dir)?;
    let tmp = lib.staging_dir().join(dir.file_name().unwrap());
    std::fs::create_dir_all(lib.staging_dir())?;
    std::fs::rename(dir, &tmp)?;
    let _ = std::fs::remove_file(tmp.join("legacy.json"));
    let mut e = lib.keep_backup(
        &rec.board_key,
        &tmp,
        &info.kind,
        &brec,
        if brec.is_imported() {
            "imported"
        } else {
            "adopted"
        },
        Some(bound_by),
        true,
    )?;
    e.last_checked_utc = Some(info.checksums_verified_utc.clone());
    let id = e.id.clone();
    lib.add_backup(rec, e)?;
    lib.history(
        &rec.board_key,
        json!({"event":"backup","backup":id,"kind":info.kind,"checks":"pass","adopted":true,"bound_by":bound_by}),
    )?;
    // The firmware the factory system holds (the CM4's USB controller file), for this board.
    if info.kind == "stock"
        && let Some(b) = boxdef::find(&rec.box_id)
        && !b.firmware.is_empty()
        && b.backup_expect.is_some()
        && let Ok(ins) =
            backupcheck::inspect_backup(&lib.backup_folder(&rec.board_key, &id), &brec, b)
        && !ins.firmware_files.is_empty()
    {
        lib.keep_firmware(rec, &id, &ins.firmware_files)?;
    }
    Ok(id)
}

/// At a flash, with the disk's raw identity read: ties adopted backups of this box to this board
/// when the disk is still as they were taken (`identity`) or when the write ledger chains from
/// them to it (`ledger`). Returns the backups bound, as `(id, bound_by)`.
pub fn try_bind(
    lib: &Library,
    board: &BoardId,
    box_id: &str,
    raw_identity: &str,
    ledger: Option<&WriteLedger>,
) -> Result<Vec<(String, String)>> {
    let mut bound = vec![];
    let mut rec: Option<BoardRecord> = None;
    for (dir, info) in legacy_list(lib) {
        if info.box_id != box_id {
            continue;
        }
        let how = if info.identity == raw_identity {
            "identity"
        } else if ledger.is_some_and(|l| l.chain_reaches(box_id, &info.identity, raw_identity)) {
            "ledger"
        } else {
            continue;
        };
        let r = match rec.take() {
            Some(r) => r,
            None => lib.touch(board, box_id, None)?,
        };
        let mut r = r;
        let id = attach(lib, &mut r, &dir, &info, how)?;
        bound.push((id, how.to_string()));
        rec = Some(r);
    }
    Ok(bound)
}

/// Ties one adopted backup to a board by hand: the person names the board and types the
/// backup's 8-character code (the first 8 hex digits of its identity).
pub fn bind(
    lib: &Library,
    backup: &str,
    board_key: &str,
    confirm: &str,
    box_hint: Option<&str>,
) -> Result<(String, String)> {
    let key = boardid::parse_key(board_key)?;
    let (dir, info) = legacy_list(lib)
        .into_iter()
        .find(|(d, _)| d.file_name().is_some_and(|n| n.to_string_lossy() == backup))
        .ok_or_else(|| {
            Error::Settings(format!(
                "no adopted backup {backup:?} under \"Not linked to a board yet\" (`library list`)"
            ))
        })?;
    let code: String = info
        .identity
        .chars()
        .take(8)
        .collect::<String>()
        .to_lowercase();
    if confirm.trim().to_lowercase() != code {
        return Err(Error::Settings(format!(
            "the code does not match: type the first 8 characters of the backup's identity ({code}) with --confirm"
        )));
    }
    if let Some(h) = box_hint
        && h != info.box_id
    {
        return Err(Error::Settings(format!(
            "that backup is of {}, not of {h}",
            info.box_id
        )));
    }
    bind_inner(lib, &dir, &info, &key, "person")
}

/// Ties an adopted or imported backup to a board without a typed code: the caller has a reason
/// (`fingerprint`: the unit's own fingerprint equals the image; `person`: `--board` was given).
pub fn bind_by(
    lib: &Library,
    backup: &str,
    board_key: &str,
    how: &str,
) -> Result<(String, String)> {
    let key = boardid::parse_key(board_key)?;
    let (dir, info) = legacy_list(lib)
        .into_iter()
        .find(|(d, _)| d.file_name().is_some_and(|n| n.to_string_lossy() == backup))
        .ok_or_else(|| {
            Error::Settings(format!(
                "no backup {backup:?} under \"Not linked to a board yet\""
            ))
        })?;
    bind_inner(lib, &dir, &info, &key, how)
}

fn bind_inner(
    lib: &Library,
    dir: &Path,
    info: &LegacyInfo,
    key: &str,
    how: &str,
) -> Result<(String, String)> {
    let key = key.to_string();
    let mut rec = match lib.board(&key)? {
        Some(r) => r,
        None => {
            let now = utc_stamp(crate::util::now_unix());
            let strength = if key.starts_with("rk3568:gpt") {
                "disk"
            } else if key.contains(":mac:") {
                "mac"
            } else {
                "hardware"
            };
            let r = BoardRecord {
                format: 1,
                board_key: key.clone(),
                aliases: vec![],
                box_id: info.box_id.clone(),
                nickname: None,
                strength: strength.into(),
                first_seen_utc: now.clone(),
                last_seen_utc: now,
                ids_seen: serde_json::Value::Null,
                stock_backup: None,
                firmware: vec![],
                backups: vec![],
                on_disk_now: None,
            };
            lib.save_board(&r)?;
            r
        }
    };
    if rec.box_id != info.box_id {
        return Err(Error::WrongBoard(format!(
            "that backup is of {} and {} is a {}",
            info.box_id,
            boardid::shown(&rec.board_key),
            rec.box_id
        )));
    }
    let id = attach(lib, &mut rec, dir, info, how)?;
    Ok((rec.board_key, id))
}
