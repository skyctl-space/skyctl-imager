//! The unit fingerprint and partial copy.
//!
//! The RK3568's Loader mode serves reads only below sector 0x10000 (32 MiB) and answers past it
//! with filler. Before the first write the tool copies what it can read there: the GPT, the
//! loader area, `uboot`, `misc`, and as much of `boot` (p3) as fits, into one file on this
//! computer, read twice from the box and compared (SHA-256), then re-read from disk.
//!
//! **This is NOT a backup and NOT a way back to stock.** It is a record of the unit's identity
//! and of what its start looked like, for analysis and for a report to the maker. Nothing ever
//! writes it back to a box.

use crate::boxdef::BoxDef;
use crate::device::Device;
use crate::gpt::SECTOR;
use crate::util::{self, CHUNK};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const MANIFEST: &str = "fingerprint.json";
pub const DATA_FILE: &str = "unit-fingerprint.img";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fingerprint {
    pub format: u32,
    pub kind: String,
    pub note: String,
    pub app: String,
    pub box_id: String,
    pub box_name: String,
    /// The unit's identity hash (see [`crate::identity`]); never shown.
    pub identity: String,
    pub created_utc: String,
    pub simulated: bool,
    /// The file holds sectors `0 .. sectors` of the disk, whole.
    pub sectors: u64,
    pub bytes: u64,
    pub sha256: String,
    /// What lies inside the copy, and whether each region is whole.
    pub regions: Vec<Region>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Region {
    pub name: String,
    pub first_lba: u64,
    /// Sectors of the region that are in the copy.
    pub copied_sectors: u64,
    /// Sectors the region has on the unit.
    pub sectors: u64,
    pub complete: bool,
}

pub struct FingerprintJob<'a> {
    pub boxdef: &'static BoxDef,
    pub root: &'a Path,
    pub simulated: bool,
    pub cancel: &'a dyn Fn() -> bool,
    pub progress: &'a mut dyn FnMut(u64, u64),
}

pub const NOTE: &str = "A partial copy of the start of this unit and its identity. It is not a backup and cannot put the box's own system back.";

/// Reads the copy from the box into a new folder under `root`; returns the folder.
pub fn run(dev: &mut dyn Device, job: FingerprintJob) -> Result<PathBuf> {
    let b = job.boxdef;
    let unit = crate::guard::read_unit(dev, b)?;
    let limit = b.transport().loader_read_limit_lba.min(unit.capacity);
    let startup = &b.layout().startup_area;

    let mut regions = vec![Region {
        name: startup.name.clone(),
        first_lba: startup.start,
        copied_sectors: startup.sectors.min(limit),
        sectors: startup.sectors,
        complete: startup.sectors <= limit,
    }];
    let mut parts: Vec<_> = unit
        .gpt
        .partitions
        .iter()
        .filter(|p| p.first_lba < limit)
        .collect();
    parts.sort_by_key(|p| p.first_lba);
    for p in parts {
        let copied = (limit - p.first_lba).min(p.sectors());
        regions.push(Region {
            name: p.name.clone(),
            first_lba: p.first_lba,
            copied_sectors: copied,
            sectors: p.sectors(),
            complete: copied == p.sectors(),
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

    let result = copy(dev, &work.join(DATA_FILE), limit, job.cancel, job.progress);
    let sha = match result {
        Ok(s) => s,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&work);
            return Err(e);
        }
    };
    let fp = Fingerprint {
        format: 1,
        kind: "unit_fingerprint_partial_copy".into(),
        note: NOTE.into(),
        app: format!("SkyCtl Imager {}", env!("CARGO_PKG_VERSION")),
        box_id: b.id.clone(),
        box_name: b.name.clone(),
        identity: unit.identity.clone(),
        created_utc: util::utc_stamp(util::now_unix()),
        simulated: job.simulated,
        sectors: limit,
        bytes: limit * SECTOR as u64,
        sha256: sha,
        regions,
    };
    let mut f = std::fs::File::create(work.join(MANIFEST))?;
    f.write_all(&serde_json::to_vec_pretty(&fp).unwrap())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&work, &done)?;
    Ok(done)
}

fn read_chunk(dev: &mut dyn Device, lba: u64, buf: &mut [u8]) -> Result<()> {
    dev.read(lba, buf)?;
    // A sector of nothing but 0xCC inside the range the box was said to serve means the loader
    // serves less than believed: stop rather than keep filler as a "copy".
    for (i, s) in buf.chunks(SECTOR).enumerate() {
        if s.iter().all(|b| *b == 0xCC) {
            return Err(Error::ReadLimit(lba + i as u64));
        }
    }
    Ok(())
}

/// Copies sectors `0..limit` to `path`, then reads them again from the box and the file again
/// from disk. Returns the SHA-256.
fn copy(
    dev: &mut dyn Device,
    path: &Path,
    limit: u64,
    cancel: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<String> {
    let total = limit * SECTOR as u64;
    let mut buf = vec![0u8; CHUNK];
    let mut f = std::io::BufWriter::with_capacity(CHUNK, std::fs::File::create(path)?);
    let mut h = Sha256::new();
    let mut lba = 0u64;
    while lba < limit {
        if cancel() {
            return Err(Error::Cancelled);
        }
        let n = ((limit - lba) as usize).min(CHUNK / SECTOR);
        let chunk = &mut buf[..n * SECTOR];
        read_chunk(dev, lba, chunk)?;
        f.write_all(chunk)?;
        h.update(&*chunk);
        lba += n as u64;
        progress(lba * SECTOR as u64, total * 2);
    }
    f.flush()?;
    f.get_ref().sync_all()?;
    drop(f);
    let sha = hex::encode(h.finalize());

    // The box again.
    let mut h2 = Sha256::new();
    let mut lba = 0u64;
    while lba < limit {
        if cancel() {
            return Err(Error::Cancelled);
        }
        let n = ((limit - lba) as usize).min(CHUNK / SECTOR);
        let chunk = &mut buf[..n * SECTOR];
        dev.read(lba, chunk)?;
        h2.update(&*chunk);
        lba += n as u64;
        progress(total + lba * SECTOR as u64, total * 2);
    }
    if hex::encode(h2.finalize()) != sha {
        return Err(Error::Verify(
            "the fingerprint (a second read from the box differs)".into(),
        ));
    }
    // And the file as written on this computer.
    let (sum, len) = util::sha256_file(path, cancel, |_| {})?;
    if sum != sha || len != total {
        return Err(Error::Verify(
            "the fingerprint (the file on this computer differs)".into(),
        ));
    }
    Ok(sha)
}

/// Re-hashes a fingerprint folder.
pub fn verify(folder: &Path, cancel: &dyn Fn() -> bool) -> Result<Fingerprint> {
    let raw = std::fs::read(folder.join(MANIFEST))
        .map_err(|e| Error::FingerprintBad(format!("{MANIFEST}: {e}")))?;
    let fp: Fingerprint = serde_json::from_slice(&raw)
        .map_err(|e| Error::FingerprintBad(format!("{MANIFEST}: {e}")))?;
    if fp.format != 1 || fp.kind != "unit_fingerprint_partial_copy" {
        return Err(Error::FingerprintBad("unknown format".into()));
    }
    let (sum, n) =
        util::sha256_file(&folder.join(DATA_FILE), cancel, |_| {}).map_err(|e| match e {
            Error::Io(e) => Error::FingerprintBad(format!("{DATA_FILE}: {e}")),
            e => e,
        })?;
    if n != fp.bytes || n != fp.sectors * SECTOR as u64 {
        return Err(Error::FingerprintBad(format!(
            "{DATA_FILE} has the wrong size"
        )));
    }
    if sum != fp.sha256 {
        return Err(Error::FingerprintBad(format!(
            "{DATA_FILE} does not match its SHA-256"
        )));
    }
    Ok(fp)
}
