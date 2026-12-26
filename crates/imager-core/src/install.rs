//! Install: write the chosen system's kernel and system parts, the seed and a wiped data
//! partition, all through the guard, then read back what the box lets us read.
//!
//! Every write is planned (and so checked by the guard) before the first one is sent: an
//! image too large for its partition, or anything else the guard refuses, stops the install
//! with nothing written.

use crate::backup::VerifiedBackup;
use crate::boxdef::BoxDef;
use crate::bundle::VerifiedBundle;
use crate::device::Device;
use crate::gpt::SECTOR;
use crate::guard::Guard;
use crate::util::CHUNK;
use crate::{Error, PartProgress, Progress, Result};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::time::Instant;

/// How much of the data partition is zeroed at install (its old FAT boot sectors and the start
/// of its FATs). The base formats it as ext4 at first start, as the seed says.
pub const DATA_WIPE: u64 = 1 << 20;

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct WriteReport {
    /// Bytes compared by reading them back from the box.
    pub read_back_bytes: u64,
    /// Bytes written that the box's download mode does not let us read back.
    pub not_readable_bytes: u64,
}

pub struct InstallJob<'a> {
    pub boxdef: &'static BoxDef,
    pub backup: &'a VerifiedBackup,
    pub bundle: &'a VerifiedBundle,
    pub seed: &'a [u8],
    pub cancel: &'a dyn Fn() -> bool,
    pub progress: &'a mut dyn FnMut(&Progress),
}

pub(crate) struct Writer<'g, 'd> {
    pub g: &'g mut Guard<'d>,
    pub pr: Progress,
    pub started: Instant,
    pub limit: u64,
    pub report: WriteReport,
}

impl Writer<'_, '_> {
    pub fn tick(&mut self, row: usize, n: u64, progress: &mut dyn FnMut(&Progress)) {
        self.pr.parts[row].done += n;
        self.pr.done_bytes += n;
        self.pr.bytes_per_sec = self.pr.done_bytes as f64 / self.started.elapsed().as_secs_f64().max(0.001);
        progress(&self.pr);
    }

    /// Streams `size` bytes from `r` into `part`, hashing them; returns the SHA-256.
    pub fn stream(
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

    pub fn write_zeros(&mut self, row: usize, part: &str, offset: u64, len: u64, cancel: &dyn Fn() -> bool, progress: &mut dyn FnMut(&Progress)) -> Result<()> {
        let zeros = vec![0u8; CHUNK];
        let mut off = 0u64;
        while off < len {
            if cancel() {
                return Err(Error::Cancelled);
            }
            let n = ((len - off) as usize).min(CHUNK);
            self.g.write(part, offset + off, &zeros[..n])?;
            off += n as u64;
            self.tick(row, n as u64, progress);
        }
        Ok(())
    }

    /// Reads back the part of `[offset, offset+len)` in `part` that lies below the loader's
    /// read limit and compares it with `expected`.
    pub fn read_back(&mut self, part: &str, offset: u64, len: u64, expected: &mut dyn Read, label: &str) -> Result<()> {
        let first = self.g.unit().part(part)?.first_lba + offset / SECTOR as u64;
        let readable_sectors = self.limit.saturating_sub(first).min(len / SECTOR as u64);
        let readable = readable_sectors * SECTOR as u64;
        let mut want = vec![0u8; CHUNK];
        let mut got = vec![0u8; CHUNK];
        let mut off = 0u64;
        while off < readable {
            let n = ((readable - off) as usize).min(CHUNK);
            read_full(expected, &mut want[..n])?;
            self.g.read(part, offset + off, &mut got[..n])?;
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

pub(crate) fn read_full(r: &mut dyn Read, buf: &mut [u8]) -> Result<()> {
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

pub fn rows(b: &BoxDef, bundle: &VerifiedBundle, seed_len: u64) -> Vec<PartProgress> {
    let inst = b.install();
    let mut rows = Vec::new();
    for name in [&inst.kernel, &inst.system] {
        if let Some(p) = bundle.bundle().manifest.parts.iter().find(|p| &p.partition == name) {
            rows.push(PartProgress { name: name.clone(), label: b.label(name), note: name.clone(), bytes: p.size, done: 0, state: "next".into() });
        }
    }
    rows.push(PartProgress { name: inst.seed.clone(), label: b.label(&inst.seed), note: inst.seed.clone(), bytes: seed_len, done: 0, state: "next".into() });
    rows.push(PartProgress {
        name: inst.data.clone(),
        label: b.label(&inst.data),
        note: format!("{} → ext4", inst.data),
        bytes: DATA_WIPE,
        done: 0,
        state: "next".into(),
    });
    rows
}

pub fn run(dev: &mut dyn Device, job: InstallJob) -> Result<WriteReport> {
    let b = job.boxdef;
    let inst = b.install();
    let mut g = Guard::open(dev, b, job.backup)?;
    let manifest = job.bundle.bundle().manifest.clone();

    // Plan every write first: nothing is sent unless all of them pass the guard.
    let mut parts = Vec::new();
    for name in [&inst.kernel, &inst.system] {
        if let Some(p) = manifest.parts.iter().find(|p| &p.partition == name) {
            g.plan(&p.partition, 0, p.size)?;
            parts.push(p.clone());
        }
    }
    let seed_len = job.seed.len() as u64;
    if seed_len == 0 || seed_len % SECTOR as u64 != 0 {
        return Err(Error::Settings("the seed is not whole sectors".into()));
    }
    g.plan(&inst.seed, 0, seed_len)?;
    g.plan(&inst.data, 0, DATA_WIPE)?;

    let rows = rows(b, job.bundle, seed_len);
    let total = rows.iter().map(|r| r.bytes).sum();
    let limit = b.transport().loader_read_limit_lba;
    let mut w = Writer {
        g: &mut g,
        pr: Progress { phase: "write".into(), parts: rows, done_bytes: 0, total_bytes: total, bytes_per_sec: 0.0 },
        started: Instant::now(),
        limit,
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
            return Err(Error::ImageBad(format!("{} changed while it was written", p.file)));
        }
        w.pr.parts[row].state = "written".into();
        progress(&w.pr);
    }
    let seed_row = parts.len();
    w.pr.parts[seed_row].state = "writing".into();
    w.stream(seed_row, &inst.seed, &mut &job.seed[..], seed_len, job.cancel, progress)?;
    w.pr.parts[seed_row].state = "written".into();
    let data_row = seed_row + 1;
    w.pr.parts[data_row].state = "writing".into();
    w.write_zeros(data_row, &inst.data, 0, DATA_WIPE, job.cancel, progress)?;
    w.pr.parts[data_row].state = "written".into();
    progress(&w.pr);

    // Read back what the box lets us read.
    w.pr.phase = "read_back".into();
    progress(&w.pr);
    for p in &parts {
        let mut r = job.bundle.bundle().open_part(p)?;
        w.read_back(&p.partition, 0, p.size, &mut r, &b.label(&p.partition))?;
    }
    w.read_back(&inst.seed, 0, seed_len, &mut &job.seed[..], &b.label(&inst.seed))?;
    w.read_back(&inst.data, 0, DATA_WIPE, &mut std::io::repeat(0), &b.label(&inst.data))?;
    w.pr.phase = "done".into();
    progress(&w.pr);
    Ok(w.report)
}
