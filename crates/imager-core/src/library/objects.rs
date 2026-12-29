//! One stored copy per file content (docs/design/library.md 4.5).
//!
//! A format 2 backup's partition files are keyed by the SHA-256 of their RAW content (so a change
//! of zstd version or level never hides a match). The first file with a given hash is also linked
//! into `objects/sha256/<ab>/<hash>.zst`; a later file with the same hash becomes a hard link to
//! it (when its compressed bytes are the same too, so the record stays true). Where the library's
//! file system has no hard links (exFAT) nothing is linked: plain copies, no `objects/`.
//!
//! Nothing is deleted except by `library forget`, which also drops the objects no backup uses.

use super::Library;
use crate::wholedisk::{self, BackupRecord};
use crate::{Error, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize)]
pub struct Space {
    /// What the backups would take as plain copies.
    pub logical_bytes: u64,
    /// What they take with identical files kept once.
    pub stored_bytes: u64,
    /// `logical - stored`: real, counted from the files (two names for one inode count once).
    pub saved_bytes: u64,
    pub linked_files: u64,
}

fn sha_of(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; crate::util::CHUNK];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(hex::encode(h.finalize()))
}

/// Whether two paths are one file on the disk (a hard link). Where the system cannot say, two
/// files of the same size count as one only if `assume` (the library linked them itself).
pub fn same_file(a: &Path, b: &Path, assume: bool) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let _ = assume;
        match (std::fs::metadata(a), std::fs::metadata(b)) {
            (Ok(x), Ok(y)) => x.dev() == y.dev() && x.ino() == y.ino(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        match (std::fs::metadata(a), std::fs::metadata(b)) {
            (Ok(x), Ok(y)) => assume && x.len() == y.len(),
            _ => false,
        }
    }
}

impl Library {
    pub fn objects_dir(&self) -> PathBuf {
        self.root().join("objects").join("sha256")
    }

    pub fn object_path(&self, raw_sha256: &str) -> PathBuf {
        let h = raw_sha256.to_lowercase();
        self.objects_dir()
            .join(&h[..2.min(h.len())])
            .join(format!("{h}.zst"))
    }

    /// Keeps each partition file of a format 2 backup once. Returns how many files became links
    /// to an object that was already there.
    pub fn link_objects(&self, folder: &Path, rec: &BackupRecord) -> Result<u64> {
        if !self.info().filesystem.hard_links || rec.format < 2 {
            return Ok(0);
        }
        let mut shared = 0;
        for p in rec.parts.iter().filter(|p| !p.is_head()) {
            if p.raw_sha256.len() < 8 || !p.raw_sha256.chars().all(|c| c.is_ascii_hexdigit()) {
                continue;
            }
            let f = folder.join(&p.file);
            let obj = self.object_path(&p.raw_sha256);
            if same_file(&f, &obj, false) {
                continue;
            }
            if !obj.exists() {
                if let Some(d) = obj.parent() {
                    std::fs::create_dir_all(d)?;
                }
                // A file system that cannot link after all: leave the copy as it is.
                if std::fs::hard_link(&f, &obj).is_err() {
                    return Ok(shared);
                }
                continue;
            }
            // Same raw content; link only when the compressed file is the same too, so the
            // part's recorded size and checksum stay true.
            let same = std::fs::metadata(&obj).is_ok_and(|m| m.len() == p.size)
                && sha_of(&obj).is_some_and(|s| s == p.sha256.to_lowercase());
            if !same {
                continue;
            }
            let tmp = folder.join(format!("{}.lnk", p.file));
            let _ = std::fs::remove_file(&tmp);
            if std::fs::hard_link(&obj, &tmp).is_err() {
                continue;
            }
            std::fs::rename(&tmp, &f).map_err(Error::Io)?;
            shared += 1;
        }
        Ok(shared)
    }

    /// Every backup folder of the library (boards and not yet linked).
    fn all_backup_folders(&self) -> Vec<PathBuf> {
        let mut v = vec![];
        if let Ok(boards) = self.boards() {
            for b in boards {
                for e in &b.backups {
                    v.push(self.backup_folder(&b.board_key, &e.id));
                }
            }
        }
        if let Ok(rd) = std::fs::read_dir(self.legacy_dir()) {
            v.extend(rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
        }
        v
    }

    /// What the backups take, and what keeping identical files once saves, counted from the files.
    pub fn space(&self) -> Space {
        let mut sp = Space::default();
        // raw hash -> (size of one copy, linked files)
        let mut groups: HashMap<String, (u64, u64)> = HashMap::new();
        for folder in self.all_backup_folders() {
            let Ok(rec) = wholedisk::read_backup_record(&folder) else {
                continue;
            };
            if rec.format < 2 {
                sp.logical_bytes += rec.size;
                continue;
            }
            for p in &rec.parts {
                sp.logical_bytes += p.size;
                if p.is_head() {
                    continue;
                }
                let obj = self.object_path(&p.raw_sha256);
                if obj.exists()
                    && same_file(
                        &folder.join(&p.file),
                        &obj,
                        self.info().filesystem.hard_links,
                    )
                {
                    let g = groups.entry(p.raw_sha256.clone()).or_insert((p.size, 0));
                    g.1 += 1;
                    sp.linked_files += 1;
                }
            }
        }
        sp.saved_bytes = groups
            .values()
            .map(|(size, n)| size * n.saturating_sub(1))
            .sum();
        sp.stored_bytes = sp.logical_bytes - sp.saved_bytes;
        sp
    }

    /// Deletes the objects no backup refers to any more (after `forget`).
    pub fn prune_objects(&self) -> Result<u64> {
        let mut used: HashSet<String> = HashSet::new();
        for folder in self.all_backup_folders() {
            if let Ok(rec) = wholedisk::read_backup_record(&folder) {
                used.extend(rec.parts.iter().map(|p| p.raw_sha256.to_lowercase()));
            }
        }
        let mut removed = 0;
        let Ok(top) = std::fs::read_dir(self.objects_dir()) else {
            return Ok(0);
        };
        for d in top.flatten() {
            let Ok(rd) = std::fs::read_dir(d.path()) else {
                continue;
            };
            for f in rd.flatten() {
                let name = f.file_name().to_string_lossy().into_owned();
                let hash = name.trim_end_matches(".zst").to_lowercase();
                if !used.contains(&hash) && std::fs::remove_file(f.path()).is_ok() {
                    removed += 1;
                }
            }
            let _ = std::fs::remove_dir(d.path()); // only if empty
        }
        Ok(removed)
    }

    /// The library's bytes on the disk, counting a file with several names once.
    pub fn used_bytes(&self) -> u64 {
        fn walk(p: &Path, seen: &mut HashSet<(u64, u64)>) -> u64 {
            let Ok(md) = std::fs::symlink_metadata(p) else {
                return 0;
            };
            if md.is_dir() {
                return std::fs::read_dir(p)
                    .map(|d| d.flatten().map(|e| walk(&e.path(), seen)).sum())
                    .unwrap_or(0);
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if md.nlink() > 1 && !seen.insert((md.dev(), md.ino())) {
                    return 0;
                }
            }
            #[cfg(not(unix))]
            let _ = seen;
            md.len()
        }
        walk(self.root(), &mut HashSet::new())
    }
}
