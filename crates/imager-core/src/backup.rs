//! The backup: the only way back to the box's own software (its maker publishes none).
//!
//! Every part is copied from the box in download mode, then read from the box again and
//! compared (SHA-256), then the file is read back from this computer's disk and compared
//! again. Only then is the manifest written with `checked: true`. Before any write, the
//! backup is checked from disk once more ([`verify`]), which is the only way to get a
//! [`VerifiedBackup`], which the write guard requires.

use crate::boxdef::BoxDef;
use crate::device::Device;
use crate::gpt::SECTOR;
use crate::util::{self, CHUNK};
use crate::{Error, PartProgress, Progress, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub const MANIFEST: &str = "backup.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupManifest {
    pub format: u32,
    pub app: String,
    pub box_id: String,
    pub box_name: String,
    /// The unit's identity hash (see [`crate::identity`]); never shown.
    pub identity: String,
    pub created_utc: String,
    pub checked: bool,
    #[serde(default)]
    pub simulated: bool,
    pub parts: Vec<BackupPart>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupPart {
    pub name: String,
    pub label: String,
    pub first_lba: u64,
    pub sectors: u64,
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
}

impl BackupManifest {
    pub fn total_bytes(&self) -> u64 {
        self.parts.iter().map(|p| p.bytes).sum()
    }
}

/// A backup whose every file was just re-hashed and matched. Only [`verify`] makes one.
#[derive(Debug, Clone)]
pub struct VerifiedBackup {
    folder: PathBuf,
    manifest: BackupManifest,
}

impl VerifiedBackup {
    pub fn identity(&self) -> &str {
        &self.manifest.identity
    }
    pub fn box_id(&self) -> &str {
        &self.manifest.box_id
    }
    pub fn folder(&self) -> &Path {
        &self.folder
    }
    pub fn manifest(&self) -> &BackupManifest {
        &self.manifest
    }
    pub fn part(&self, name: &str) -> Result<(&BackupPart, PathBuf)> {
        let p = self
            .manifest
            .parts
            .iter()
            .find(|p| p.name == name)
            .ok_or_else(|| Error::BackupBad(format!("the backup has no {name}")))?;
        Ok((p, self.folder.join(&p.file)))
    }
}

/// A backup found on this computer (from its manifest only; not re-hashed).
#[derive(Debug, Clone, Serialize)]
pub struct BackupInfo {
    pub folder: PathBuf,
    pub folder_name: String,
    pub created_utc: String,
    pub bytes: u64,
    pub checked: bool,
    pub simulated: bool,
    #[serde(skip)]
    pub identity: String,
}

pub fn read_manifest(folder: &Path) -> Result<BackupManifest> {
    let raw = std::fs::read(folder.join(MANIFEST))?;
    serde_json::from_slice(&raw).map_err(|e| Error::BackupBad(format!("{MANIFEST}: {e}")))
}

/// Backups of this kind of box in `root`, newest first.
pub fn list(root: &Path, box_id: &str) -> Vec<BackupInfo> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(root) else { return out };
    for e in rd.flatten() {
        let folder = e.path();
        if let Ok(m) = read_manifest(&folder) {
            if m.box_id == box_id {
                out.push(BackupInfo {
                    folder_name: e.file_name().to_string_lossy().into_owned(),
                    folder,
                    created_utc: m.created_utc.clone(),
                    bytes: m.total_bytes(),
                    checked: m.checked,
                    simulated: m.simulated,
                    identity: m.identity.clone(),
                });
            }
        }
    }
    out.sort_by(|a, b| b.created_utc.cmp(&a.created_utc));
    out
}

/// Re-hashes every file of a backup. The only way to get a [`VerifiedBackup`].
pub fn verify(folder: &Path, cancel: &dyn Fn() -> bool, mut on_bytes: impl FnMut(u64)) -> Result<VerifiedBackup> {
    let manifest = read_manifest(folder)?;
    if manifest.format != 1 {
        return Err(Error::BackupBad("unknown backup format".into()));
    }
    if !manifest.checked {
        return Err(Error::BackupBad("this backup was never completed and checked".into()));
    }
    let b = crate::boxdef::find(&manifest.box_id).ok_or_else(|| Error::BackupBad("unknown box".into()))?;
    for name in &b.backup {
        if !manifest.parts.iter().any(|p| &p.name == name) {
            return Err(Error::BackupBad(format!("the backup has no {name}")));
        }
    }
    for p in &manifest.parts {
        if p.file.contains('/') || p.file.contains('\\') || p.file.starts_with('.') {
            return Err(Error::BackupBad("a file name in the manifest is not plain".into()));
        }
        let path = folder.join(&p.file);
        let (sum, n) = util::sha256_file(&path, cancel, &mut on_bytes).map_err(|e| match e {
            Error::Io(e) => Error::BackupBad(format!("{}: {e}", p.file)),
            e => e,
        })?;
        if n != p.bytes || n != p.sectors * SECTOR as u64 {
            return Err(Error::BackupBad(format!("{} has the wrong size", p.file)));
        }
        if sum != p.sha256 {
            return Err(Error::BackupBad(format!("{} does not match its SHA-256", p.file)));
        }
    }
    Ok(VerifiedBackup { folder: folder.to_path_buf(), manifest })
}

pub struct BackupJob<'a> {
    pub boxdef: &'static BoxDef,
    pub root: &'a Path,
    pub simulated: bool,
    pub cancel: &'a dyn Fn() -> bool,
    pub progress: &'a mut dyn FnMut(&Progress),
}

/// Copies and checks a backup of the unit on `dev` into a new folder under `root`.
pub fn run(dev: &mut dyn Device, job: BackupJob) -> Result<PathBuf> {
    let b = job.boxdef;
    let unit = crate::guard::read_unit(dev, b)?;
    let limit = b.transport().loader_read_limit_lba;
    let startup = &b.layout().startup_area;
    let mut parts = Vec::new();
    for name in &b.backup {
        let (first, sectors) = if *name == startup.name {
            (startup.start, startup.sectors)
        } else {
            let p = unit.part(name)?;
            (p.first_lba, p.sectors())
        };
        parts.push(BackupPart {
            name: name.clone(),
            label: b.label(name),
            first_lba: first,
            sectors,
            file: format!("{name}.img"),
            bytes: sectors * SECTOR as u64,
            sha256: String::new(),
        });
    }

    std::fs::create_dir_all(job.root)?;
    let base = format!("{} {}", b.name, util::utc_day(util::now_unix()));
    let mut name = base.clone();
    let mut n = 2;
    while job.root.join(&name).exists() || job.root.join(format!("{name}.incomplete")).exists() {
        name = format!("{base} {n}");
        n += 1;
    }
    let work = job.root.join(format!("{name}.incomplete"));
    let done = job.root.join(&name);
    std::fs::create_dir_all(&work)?;

    let result = copy_all(dev, &mut parts, &work, limit, job.cancel, job.progress);
    if let Err(e) = result {
        let _ = std::fs::remove_dir_all(&work);
        return Err(e);
    }
    let manifest = BackupManifest {
        format: 1,
        app: format!("SkyCtl Imager {}", env!("CARGO_PKG_VERSION")),
        box_id: b.id.clone(),
        box_name: b.name.clone(),
        identity: unit.identity.clone(),
        created_utc: util::utc_stamp(util::now_unix()),
        checked: true,
        simulated: job.simulated,
        parts,
    };
    let mut f = std::fs::File::create(work.join(MANIFEST))?;
    f.write_all(&serde_json::to_vec_pretty(&manifest).unwrap())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&work, &done)?;
    Ok(done)
}

fn copy_all(
    dev: &mut dyn Device,
    parts: &mut [BackupPart],
    work: &Path,
    limit: u64,
    cancel: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(&Progress),
) -> Result<()> {
    let mut pr = Progress {
        phase: "copy".into(),
        parts: parts
            .iter()
            .map(|p| PartProgress { name: p.name.clone(), label: p.label.clone(), note: String::new(), bytes: p.bytes, done: 0, state: "next".into() })
            .collect(),
        done_bytes: 0,
        total_bytes: parts.iter().map(|p| p.bytes).sum(),
        bytes_per_sec: 0.0,
    };
    let started = Instant::now();
    let mut buf = vec![0u8; CHUNK];
    for (i, p) in parts.iter_mut().enumerate() {
        pr.parts[i].state = "copying".into();
        progress(&pr);
        let path = work.join(&p.file);
        let mut f = std::io::BufWriter::with_capacity(CHUNK, std::fs::File::create(&path)?);
        let mut h = Sha256::new();
        let mut lba = p.first_lba;
        let end = p.first_lba + p.sectors;
        while lba < end {
            if cancel() {
                return Err(Error::Cancelled);
            }
            let n = ((end - lba) as usize).min(CHUNK / SECTOR);
            let chunk = &mut buf[..n * SECTOR];
            dev.read(lba, chunk)?;
            check_filler(lba, chunk, limit)?;
            f.write_all(chunk)?;
            h.update(&*chunk);
            lba += n as u64;
            pr.parts[i].done += chunk.len() as u64;
            pr.done_bytes += chunk.len() as u64;
            pr.bytes_per_sec = pr.done_bytes as f64 / started.elapsed().as_secs_f64().max(0.001);
            progress(&pr);
        }
        f.flush()?;
        f.get_ref().sync_all()?;
        drop(f);
        p.sha256 = hex::encode(h.finalize());

        // Read the part from the box again and compare.
        pr.parts[i].state = "checking".into();
        progress(&pr);
        let mut h2 = Sha256::new();
        let mut lba = p.first_lba;
        while lba < end {
            if cancel() {
                return Err(Error::Cancelled);
            }
            let n = ((end - lba) as usize).min(CHUNK / SECTOR);
            let chunk = &mut buf[..n * SECTOR];
            dev.read(lba, chunk)?;
            h2.update(&*chunk);
            lba += n as u64;
        }
        if hex::encode(h2.finalize()) != p.sha256 {
            return Err(Error::Verify(format!("{} (a second read from the box differs)", p.label)));
        }
        // And the file as written on this computer.
        let (sum, len) = util::sha256_file(&path, cancel, |_| {})?;
        if sum != p.sha256 || len != p.bytes {
            return Err(Error::Verify(format!("{} (the file on this computer differs)", p.label)));
        }
        pr.parts[i].state = "checked".into();
        progress(&pr);
    }
    Ok(())
}

/// The RK3568's stock loader answers reads at or past its limit with 0xCC in every byte. A
/// chunk whose every sector past the limit is all 0xCC is filler, not data: stop rather than
/// save a backup that could never bring the box back.
fn check_filler(lba: u64, chunk: &[u8], limit: u64) -> Result<()> {
    let n = chunk.len() / SECTOR;
    let first_past = if lba >= limit { 0 } else { (limit - lba) as usize };
    if first_past >= n {
        return Ok(());
    }
    if chunk[first_past * SECTOR..].iter().all(|b| *b == 0xCC) {
        return Err(Error::ReadLimit(limit));
    }
    Ok(())
}
