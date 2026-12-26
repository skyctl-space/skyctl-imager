//! Restore: put the box's own software back from a verified backup (proposal 8.7, 9.1): the
//! kernel and system parts from the backup, an empty FAT32 picture store, a fresh swap area
//! (which also wipes any seed). The start-up area, boot loader and boot flags were never
//! written, so they are never written back either.

use crate::backup::VerifiedBackup;
use crate::boxdef::BoxDef;
use crate::device::Device;
use crate::fat32::{self, Extent};
use crate::gpt::SECTOR;
use crate::guard::Guard;
use crate::install::{WriteReport, Writer};
use crate::seed::MAX_SEED;
use crate::{Error, PartProgress, Progress, Result};
use std::time::Instant;

pub struct RestoreJob<'a> {
    pub boxdef: &'static BoxDef,
    pub backup: &'a VerifiedBackup,
    pub cancel: &'a dyn Fn() -> bool,
    pub progress: &'a mut dyn FnMut(&Progress),
}

pub fn run(dev: &mut dyn Device, job: RestoreJob) -> Result<WriteReport> {
    let b = job.boxdef;
    let r = b.restore();
    let mut g = Guard::open(dev, b, job.backup)?;

    // Plan every write first.
    let mut from_backup = Vec::new();
    for name in &r.from_backup {
        let (bp, path) = job.backup.part(name)?;
        let unit_part = g.unit().part(name)?.clone();
        if bp.first_lba != unit_part.first_lba || bp.sectors != unit_part.sectors() {
            return Err(Error::Layout(format!("{name} is laid out differently on the box than in the backup")));
        }
        g.plan(name, 0, bp.bytes)?;
        from_backup.push((bp.clone(), path));
    }
    let fat_part = g.unit().part(&r.empty_fat32)?.clone();
    let vol_id = (crate::util::now_unix() as u32) ^ 0x5343_5449;
    let extents = fat32::format(fat_part.sectors(), fat_part.first_lba, vol_id)
        .ok_or_else(|| Error::Layout("the picture partition is too small for FAT32".into()))?;
    let mut fat_bytes = 0u64;
    for e in &extents {
        let (sector, len) = match e {
            Extent::Bytes { sector, data } => (*sector, data.len() as u64),
            Extent::Zeros { sector, sectors } => (*sector, sectors * SECTOR as u64),
        };
        g.plan(&r.empty_fat32, sector * SECTOR as u64, len)?;
        fat_bytes += len;
    }
    let swap_part = g.unit().part(&r.empty_swap)?.clone();
    let swap_len = (MAX_SEED as u64).min(swap_part.bytes());
    g.plan(&r.empty_swap, 0, swap_len)?;

    let mut rows: Vec<PartProgress> = from_backup
        .iter()
        .map(|(bp, _)| PartProgress { name: bp.name.clone(), label: bp.label.clone(), note: bp.name.clone(), bytes: bp.bytes, done: 0, state: "next".into() })
        .collect();
    rows.push(PartProgress {
        name: r.empty_fat32.clone(),
        label: "Picture storage".into(),
        note: format!("{} → empty FAT32", r.empty_fat32),
        bytes: fat_bytes,
        done: 0,
        state: "next".into(),
    });
    rows.push(PartProgress { name: r.empty_swap.clone(), label: "Swap".into(), note: r.empty_swap.clone(), bytes: swap_len, done: 0, state: "next".into() });
    let total = rows.iter().map(|r| r.bytes).sum();
    let mut w = Writer {
        g: &mut g,
        pr: Progress { phase: "write".into(), parts: rows, done_bytes: 0, total_bytes: total, bytes_per_sec: 0.0 },
        started: Instant::now(),
        limit: b.transport().loader_read_limit_lba,
        report: WriteReport::default(),
    };
    let progress = job.progress;

    for (row, (bp, path)) in from_backup.iter().enumerate() {
        w.pr.parts[row].state = "writing".into();
        progress(&w.pr);
        let mut f = std::fs::File::open(path)?;
        let sum = w.stream(row, &bp.name, &mut f, bp.bytes, job.cancel, progress)?;
        if sum != bp.sha256 {
            return Err(Error::BackupBad(format!("{} changed while it was written", bp.file)));
        }
        w.pr.parts[row].state = "written".into();
    }
    let fat_row = from_backup.len();
    w.pr.parts[fat_row].state = "writing".into();
    for e in &extents {
        match e {
            Extent::Bytes { sector, data } => {
                if (job.cancel)() {
                    return Err(Error::Cancelled);
                }
                w.g.write(&r.empty_fat32, sector * SECTOR as u64, data)?;
                w.tick(fat_row, data.len() as u64, progress);
            }
            Extent::Zeros { sector, sectors } => {
                w.write_zeros(fat_row, &r.empty_fat32, sector * SECTOR as u64, sectors * SECTOR as u64, job.cancel, progress)?;
            }
        }
    }
    w.pr.parts[fat_row].state = "written".into();
    let swap_row = fat_row + 1;
    w.pr.parts[swap_row].state = "writing".into();
    let mut uuid = [0u8; 16];
    let _ = getrandom::getrandom(&mut uuid);
    let mut swap = crate::swap::header(swap_part.bytes(), uuid);
    swap.resize(swap_len as usize, 0);
    w.stream(swap_row, &r.empty_swap, &mut &swap[..], swap_len, job.cancel, progress)?;
    w.pr.parts[swap_row].state = "written".into();
    progress(&w.pr);

    w.pr.phase = "read_back".into();
    progress(&w.pr);
    for (bp, path) in &from_backup {
        let mut f = std::fs::File::open(path)?;
        w.read_back(&bp.name, 0, bp.bytes, &mut f, &bp.label)?;
    }
    w.read_back(&r.empty_swap, 0, swap_len, &mut &swap[..], "Swap")?;
    w.pr.phase = "done".into();
    progress(&w.pr);
    Ok(w.report)
}
