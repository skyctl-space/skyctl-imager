//! Flash: write the bundle's parts, the seed if the bundle asks for one, and a wiped data
//! partition, all through the guard, then read back what the box lets us read.
//!
//! Every write is planned (and so checked by the guard) before the first one is sent: an image
//! too large for its partition, or anything else the guard refuses, stops the flash with
//! nothing written. The bundle's manifest says which partitions it fills; nothing here assumes
//! a kernel or a system part.

use crate::boxdef::BoxDef;
use crate::bundle::{Bundle, BundlePart, VerifiedBundle};
use crate::device::Device;
use crate::gpt::{Gpt, SECTOR};
use crate::guard::{Acknowledged, Guard, Planner};
use crate::seed::{self, Settings};
use crate::util::CHUNK;
use crate::{Error, PartProgress, Progress, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::time::Instant;

/// How much of an erased partition is zeroed (its old FAT boot sectors and the start of its
/// FATs). The base formats it as ext4 at first start, as the seed says.
pub const ERASE_BYTES: u64 = 1 << 20;

#[derive(Debug, Clone, Default, Serialize)]
pub struct WriteReport {
    /// Bytes compared by reading them back from the box.
    pub read_back_bytes: u64,
    /// Bytes written that the box's download mode does not let us read back.
    pub not_readable_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlanItem {
    pub partition: String,
    pub label: String,
    /// `image`, `seed` or `erase`.
    pub kind: String,
    pub bytes: u64,
    pub first_lba: u64,
}

/// Decides whether the person's settings are needed and builds the seed.
pub fn prepare_seed(
    b: &BoxDef,
    bundle: &Bundle,
    settings: Option<&Settings>,
) -> Result<Option<Vec<u8>>> {
    match (bundle.manifest.seed, settings) {
        (true, Some(s)) => Ok(Some(seed::build(b, s, &[])?)),
        (true, None) => Err(Error::Settings(
            "this image needs the person's settings: give --settings".into(),
        )),
        (false, Some(_)) => Err(Error::Settings(
            "this image does not take settings: leave out --settings".into(),
        )),
        (false, None) => Ok(None),
    }
}

/// The dry run: every write the flash would send, each checked by the guard's rules. Nothing is
/// sent to the box.
pub fn plan(
    b: &BoxDef,
    p: &Planner,
    bundle: &VerifiedBundle,
    seed: Option<&[u8]>,
) -> Result<Vec<PlanItem>> {
    let mut items = Vec::new();
    for part in &bundle.bundle().manifest.parts {
        let lba = p.plan(&part.partition, 0, part.size)?;
        items.push(PlanItem {
            partition: part.partition.clone(),
            label: b.label(&part.partition),
            kind: "image".into(),
            bytes: part.size,
            first_lba: lba,
        });
    }
    if let Some(s) = seed {
        let name = b
            .seed_partition
            .as_deref()
            .ok_or_else(|| Error::Settings("this box has no place for a seed".into()))?;
        if s.is_empty() || !(s.len() as u64).is_multiple_of(SECTOR as u64) {
            return Err(Error::Settings("the seed is not whole sectors".into()));
        }
        let lba = p.plan(name, 0, s.len() as u64)?;
        items.push(PlanItem {
            partition: name.into(),
            label: b.label(name),
            kind: "seed".into(),
            bytes: s.len() as u64,
            first_lba: lba,
        });
    }
    for name in &b.erase_on_flash {
        let lba = p.plan(name, 0, ERASE_BYTES)?;
        items.push(PlanItem {
            partition: name.clone(),
            label: b.label(name),
            kind: "erase".into(),
            bytes: ERASE_BYTES,
            first_lba: lba,
        });
    }
    Ok(items)
}

pub struct FlashJob<'a> {
    pub boxdef: &'static BoxDef,
    pub ack: &'a Acknowledged,
    pub bundle: &'a VerifiedBundle,
    pub seed: Option<&'a [u8]>,
    pub cancel: &'a dyn Fn() -> bool,
    pub progress: &'a mut dyn FnMut(&Progress),
}

struct Writer<'g, 'd> {
    g: &'g mut Guard<'d>,
    pr: Progress,
    started: Instant,
    limit: u64,
    report: WriteReport,
}

impl Writer<'_, '_> {
    fn tick(&mut self, row: usize, n: u64, progress: &mut dyn FnMut(&Progress)) {
        self.pr.parts[row].done += n;
        self.pr.done_bytes += n;
        self.pr.bytes_per_sec =
            self.pr.done_bytes as f64 / self.started.elapsed().as_secs_f64().max(0.001);
        progress(&self.pr);
    }

    /// Streams `size` bytes from `r` into `part`, hashing them; returns the SHA-256.
    fn stream(
        &mut self,
        row: usize,
        part: &str,
        r: &mut dyn Read,
        size: u64,
        cancel: &dyn Fn() -> bool,
        progress: &mut dyn FnMut(&Progress),
    ) -> Result<String> {
        let mut h = Sha256::new();
        let mut buf = vec![0u8; CHUNK];
        let mut off = 0u64;
        while off < size {
            if cancel() {
                return Err(Error::Cancelled);
            }
            let want = ((size - off) as usize).min(CHUNK);
            read_full(r, &mut buf[..want])?;
            self.g.write(part, off, &buf[..want])?;
            h.update(&buf[..want]);
            off += want as u64;
            self.tick(row, want as u64, progress);
        }
        Ok(hex::encode(h.finalize()))
    }

    /// Reads back the part of `[0, len)` in `part` that lies below the loader's read limit and
    /// compares it with `expected`.
    fn read_back(
        &mut self,
        part: &str,
        len: u64,
        expected: &mut dyn Read,
        label: &str,
    ) -> Result<()> {
        let first = self.g.unit().part(part)?.first_lba;
        let readable_sectors = self.limit.saturating_sub(first).min(len / SECTOR as u64);
        let readable = readable_sectors * SECTOR as u64;
        let mut want = vec![0u8; CHUNK];
        let mut got = vec![0u8; CHUNK];
        let mut off = 0u64;
        while off < readable {
            let n = ((readable - off) as usize).min(CHUNK);
            read_full(expected, &mut want[..n])?;
            self.g.read(part, off, &mut got[..n])?;
            if want[..n] != got[..n] {
                return Err(Error::Verify(label.to_string()));
            }
            off += n as u64;
        }
        self.report.read_back_bytes += readable;
        self.report.not_readable_bytes += len - readable;
        Ok(())
    }
}

fn read_full(r: &mut dyn Read, buf: &mut [u8]) -> Result<()> {
    let mut got = 0;
    while got < buf.len() {
        let n = r.read(&mut buf[got..])?;
        if n == 0 {
            return Err(Error::ImageBad("an image file ended early".into()));
        }
        got += n;
    }
    Ok(())
}

pub fn run(dev: &mut dyn Device, job: FlashJob) -> Result<WriteReport> {
    let b = job.boxdef;
    let mut g = Guard::open(dev, b, job.ack)?;
    let manifest = job.bundle.bundle().manifest.clone();

    // Plan every write first: nothing is sent unless all of them pass the guard.
    let planner = Planner::new(b, g.unit().clone())?;
    let items = plan(b, &planner, job.bundle, job.seed)?;
    let parts: Vec<BundlePart> = manifest.parts.clone();

    let rows: Vec<PartProgress> = items
        .iter()
        .map(|i| PartProgress {
            name: i.partition.clone(),
            label: i.label.clone(),
            note: i.kind.clone(),
            bytes: i.bytes,
            done: 0,
            state: "next".into(),
        })
        .collect();
    let total = rows.iter().map(|r| r.bytes).sum();
    let mut w = Writer {
        g: &mut g,
        pr: Progress {
            phase: "write".into(),
            parts: rows,
            done_bytes: 0,
            total_bytes: total,
            bytes_per_sec: 0.0,
        },
        started: Instant::now(),
        limit: b.transport().loader_read_limit_lba,
        report: WriteReport::default(),
    };
    let progress = job.progress;

    for (row, p) in parts.iter().enumerate() {
        w.pr.parts[row].state = "writing".into();
        progress(&w.pr);
        let mut r = job.bundle.bundle().open_part(p)?;
        let sum = w.stream(row, &p.partition, &mut r, p.size, job.cancel, progress)?;
        if sum != p.sha256.to_lowercase() {
            w.pr.parts[row].state = "stopped".into();
            progress(&w.pr);
            return Err(Error::ImageBad(format!(
                "{} changed while it was written",
                p.file
            )));
        }
        w.pr.parts[row].state = "written".into();
        progress(&w.pr);
    }
    let mut row = parts.len();
    if let Some(seed) = job.seed {
        let name = b.seed_partition.clone().unwrap();
        w.pr.parts[row].state = "writing".into();
        w.stream(
            row,
            &name,
            &mut &seed[..],
            seed.len() as u64,
            job.cancel,
            progress,
        )?;
        w.pr.parts[row].state = "written".into();
        row += 1;
    }
    for name in &b.erase_on_flash {
        w.pr.parts[row].state = "writing".into();
        w.stream(
            row,
            name,
            &mut std::io::repeat(0),
            ERASE_BYTES,
            job.cancel,
            progress,
        )?;
        w.pr.parts[row].state = "written".into();
        row += 1;
    }
    progress(&w.pr);

    // Read back what the box lets us read.
    w.pr.phase = "read_back".into();
    progress(&w.pr);
    for p in &parts {
        let mut r = job.bundle.bundle().open_part(p)?;
        w.read_back(&p.partition, p.size, &mut r, &b.label(&p.partition))?;
    }
    if let Some(seed) = job.seed {
        let name = b.seed_partition.clone().unwrap();
        w.read_back(&name, seed.len() as u64, &mut &seed[..], &b.label(&name))?;
    }
    for name in &b.erase_on_flash {
        w.read_back(name, ERASE_BYTES, &mut std::io::repeat(0), &b.label(name))?;
    }
    w.pr.phase = "done".into();
    progress(&w.pr);
    Ok(w.report)
}

// ------------------------------------------------------------------------------ restore by name

/// What a restore from a backup writes: the partitions of the box's write list that lie at or
/// above the write floor, by name, from the backup. Everything else (the start-up area, `uboot`,
/// `misc`, and the partitions this tool never writes) stays as it is.
pub fn restore_plan(
    b: &BoxDef,
    planner: &Planner,
    folder: &std::path::Path,
    rec: &crate::wholedisk::BackupRecord,
) -> Result<Vec<PlanItem>> {
    use crate::backupfmt::PartsImage;
    use crate::image::ReadAt;
    if rec.box_id != b.id {
        return Err(Error::ImageBad(format!(
            "this backup is of another box ({})",
            rec.box_id
        )));
    }
    let mut img = crate::backupcheck::open_backup(folder, rec)?;
    let gpt = Gpt::read(&mut |lba, buf| img.read_at(lba * SECTOR as u64, buf))
        .map_err(|e| Error::ImageBad(format!("the backup has no readable GPT: {e}")))?;
    let covers = if rec.format >= 2 {
        Some(PartsImage::open(folder, &rec.parts, rec.uncompressed_size)?)
    } else {
        None
    };
    let mut items = vec![];
    for name in &b.write_allow {
        let Some(bp) = gpt.find(name) else {
            return Err(Error::Layout(format!(
                "the backup has no partition named {name}"
            )));
        };
        if bp.first_lba < planner.floor() {
            continue;
        }
        let up = planner.unit().part(name)?;
        if up.first_lba != bp.first_lba || up.sectors() != bp.sectors() {
            return Err(Error::Layout(format!(
                "{name} is at {:#x} ({:#x} sectors) on the box and {:#x} ({:#x} sectors) in the backup: the layouts differ",
                up.first_lba,
                up.sectors(),
                bp.first_lba,
                bp.sectors()
            )));
        }
        if let Some(c) = &covers
            && !c.covered(bp.first_lba * SECTOR as u64, bp.bytes())
        {
            return Err(Error::Refused(format!(
                "{name} is not in the backup (it holds only some of the disk)"
            )));
        }
        planner.plan(name, 0, bp.bytes())?;
        items.push(PlanItem {
            partition: name.clone(),
            label: b.label(name),
            kind: "restore".into(),
            bytes: bp.bytes(),
            first_lba: bp.first_lba,
        });
    }
    if items.is_empty() {
        return Err(Error::Layout(
            "the backup holds nothing at or above the write floor that this tool may write".into(),
        ));
    }
    Ok(items)
}

pub struct RestoreNamedJob<'a> {
    pub boxdef: &'static BoxDef,
    pub ack: &'a Acknowledged,
    pub folder: &'a std::path::Path,
    pub record: &'a crate::wholedisk::BackupRecord,
    pub cancel: &'a dyn Fn() -> bool,
    pub progress: &'a mut dyn FnMut(&Progress),
}

/// Writes the planned partitions of a backup back by name, then reads back what the box lets us
/// read and compares it with the backup. Nothing below the write floor is ever sent.
pub fn restore_named(dev: &mut dyn Device, job: RestoreNamedJob) -> Result<WriteReport> {
    use crate::image::ReadAt;
    let b = job.boxdef;
    let mut g = Guard::open(dev, b, job.ack)?;
    let planner = Planner::new(b, g.unit().clone())?;
    let items = restore_plan(b, &planner, job.folder, job.record)?;
    let mut img = crate::backupcheck::open_backup(job.folder, job.record)?;
    let rows: Vec<PartProgress> = items
        .iter()
        .map(|i| PartProgress {
            name: i.partition.clone(),
            label: i.label.clone(),
            note: i.kind.clone(),
            bytes: i.bytes,
            done: 0,
            state: "next".into(),
        })
        .collect();
    let total: u64 = rows.iter().map(|r| r.bytes).sum();
    let mut pr = Progress {
        phase: "write".into(),
        parts: rows,
        done_bytes: 0,
        total_bytes: total,
        bytes_per_sec: 0.0,
    };
    let started = Instant::now();
    let limit = b.transport().loader_read_limit_lba;
    let mut report = WriteReport::default();
    let progress = job.progress;
    for (row, it) in items.iter().enumerate() {
        pr.parts[row].state = "writing".into();
        progress(&pr);
        let base = it.first_lba * SECTOR as u64;
        let mut buf = vec![0u8; CHUNK];
        let mut off = 0u64;
        while off < it.bytes {
            if (job.cancel)() {
                return Err(Error::Cancelled);
            }
            let n = ((it.bytes - off) as usize).min(CHUNK);
            img.read_at(base + off, &mut buf[..n])?;
            g.write(&it.partition, off, &buf[..n])?;
            off += n as u64;
            pr.parts[row].done += n as u64;
            pr.done_bytes += n as u64;
            pr.bytes_per_sec = pr.done_bytes as f64 / started.elapsed().as_secs_f64().max(0.001);
            progress(&pr);
        }
        pr.parts[row].state = "written".into();
        progress(&pr);
    }
    pr.phase = "read_back".into();
    progress(&pr);
    for it in &items {
        let base = it.first_lba * SECTOR as u64;
        let readable_sectors = limit
            .saturating_sub(it.first_lba)
            .min(it.bytes / SECTOR as u64);
        let readable = readable_sectors * SECTOR as u64;
        let mut want = vec![0u8; CHUNK];
        let mut got = vec![0u8; CHUNK];
        let mut off = 0u64;
        while off < readable {
            let n = ((readable - off) as usize).min(CHUNK);
            img.read_at(base + off, &mut want[..n])?;
            g.read(&it.partition, off, &mut got[..n])?;
            if want[..n] != got[..n] {
                return Err(Error::Verify(b.label(&it.partition)));
            }
            off += n as u64;
        }
        report.read_back_bytes += readable;
        report.not_readable_bytes += it.bytes - readable;
    }
    pr.phase = "done".into();
    progress(&pr);
    Ok(report)
}
