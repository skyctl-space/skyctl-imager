//! A short memory of backups whose checksums were just checked, so that a second try of a flash
//! (after a failed unmount, say) does not hash 31 GB again for five minutes.
//!
//! It is kept in the user's state folder (never in the backup folder, which is never touched), and
//! it is only believed when EVERYTHING still matches: the path, the sizes and the modification
//! times of the record and the image, the checksums the record names, and it is not older than
//! `MAX_AGE`. Anything different: the checksums are done again. `--recheck-backup` ignores it.

use serde::{Deserialize, Serialize};
use skyctl_imager_core::wholedisk::{BACKUP_MANIFEST, BackupRecord};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Twelve hours.
pub const MAX_AGE: u64 = 12 * 3600;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
struct Entry {
    path: String,
    record_mtime_ns: u128,
    record_size: u64,
    image_mtime_ns: u128,
    image_size: u64,
    image_sha256: String,
    raw_sha256: String,
    checked_unix: u64,
}

fn file() -> Option<PathBuf> {
    let d = std::env::var_os("SKYCTL_IMAGER_STATE")
        .map(PathBuf::from)
        .or_else(|| {
            dirs::state_dir()
                .or_else(dirs::data_local_dir)
                .map(|d| d.join("skyctl-imager"))
        })?;
    Some(d.join("verified-backups.json"))
}

fn mtime_ns(m: &std::fs::Metadata) -> u128 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn entry_of(folder: &Path, rec: &BackupRecord) -> Option<Entry> {
    let rm = std::fs::metadata(folder.join(BACKUP_MANIFEST)).ok()?;
    // Every file of the backup counts: the newest date and the sum of the sizes.
    let mut image_mtime_ns = 0;
    let mut image_size = 0;
    for f in rec.files() {
        let im = std::fs::metadata(folder.join(f)).ok()?;
        image_mtime_ns = image_mtime_ns.max(mtime_ns(&im));
        image_size += im.len();
    }
    let path = std::fs::canonicalize(folder).ok()?;
    Some(Entry {
        path: path.to_string_lossy().into_owned(),
        record_mtime_ns: mtime_ns(&rm),
        record_size: rm.len(),
        image_mtime_ns,
        image_size,
        image_sha256: rec.sha256.clone(),
        raw_sha256: rec.uncompressed_sha256.clone(),
        checked_unix: skyctl_imager_core::util::now_unix().max(0) as u64,
    })
}

fn load() -> Vec<Entry> {
    file()
        .and_then(|f| std::fs::read(f).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// When (unix seconds) these exact files had their checksums checked, if the memory still holds for them.
pub fn checked_at(folder: &Path, rec: &BackupRecord) -> Option<u64> {
    let now = entry_of(folder, rec)?;
    let found = load().into_iter().find(|e| {
        e.path == now.path
            && e.record_mtime_ns == now.record_mtime_ns
            && e.record_size == now.record_size
            && e.image_mtime_ns == now.image_mtime_ns
            && e.image_size == now.image_size
            && e.image_sha256 == now.image_sha256
            && e.raw_sha256 == now.raw_sha256
    })?;
    (now.checked_unix.saturating_sub(found.checked_unix) <= MAX_AGE).then_some(found.checked_unix)
}

/// Remembers a full, successful check. Best effort: a failure to write only means it is checked again next time.
pub fn store(folder: &Path, rec: &BackupRecord) {
    let (Some(f), Some(e)) = (file(), entry_of(folder, rec)) else {
        return;
    };
    let mut all: Vec<Entry> = load()
        .into_iter()
        .filter(|x| x.path != e.path && e.checked_unix.saturating_sub(x.checked_unix) <= MAX_AGE)
        .collect();
    all.push(e);
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(b) = serde_json::to_vec_pretty(&all) {
        let tmp = f.with_extension("tmp");
        if std::fs::write(&tmp, b).is_ok() {
            let _ = std::fs::rename(&tmp, &f);
        }
    }
}
