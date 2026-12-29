//! Whole-disk work: backup, flash, restore and the checks of a backup.
//!
//! - **backup**: the whole disk, read once, into one zstd file with the SHA-256 of the raw bytes,
//!   and a `backup.json` that ties it to the unit (a hash of what the disk reports and of its
//!   first two sectors). The file is then read back and checked. Required before the first flash
//!   of a box whose definition says `requires_backup` (the CM4).
//! - **flash**: the bundle's image from sector 0, the person's seed over the seed partition,
//!   the last megabyte of the disk zeroed when the disk is larger (a stale backup partition
//!   table there would confuse the kernel), then everything read back and compared by SHA-256.
//! - **restore**: a verified backup written back, read back and compared the same way.
//!
//! Every write goes through [`DiskWriter`]; this file never opens a disk itself.

use crate::backupcheck::{Check, Inspection, inspect_backup};
use crate::boxdef::BoxDef;
use crate::diskbundle::VerifiedDiskBundle;
use crate::diskguard::{self, BackupProof, DiskWriter, EligibleDisk, Purpose};
use crate::gpt::SECTOR;
use crate::guard::Acknowledged;
use crate::hostdisk::HostDisks;
use crate::util::{CHUNK, sha256_file, utc_stamp};
use crate::{Error, PartProgress, Progress, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

pub const BACKUP_MANIFEST: &str = "backup.json";
pub const BACKUP_IMAGE: &str = "backup.img.zst";
/// Appended to in the backup folder when a flash goes on over an overridden backup.
pub const FLASH_LOG: &str = "flash.log";
/// The last bytes of a larger disk that a flash zeroes.
pub const TAIL_ZERO: u64 = 1 << 20;

pub const BACKUP_NOTE: &str = "A full copy of the unit's disk. Keep it: it is the only way back to the system the unit came with.";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupRecord {
    pub format: u32,
    pub box_id: String,
    pub created_utc: String,
    pub tool_version: String,
    /// See [`diskguard::identity`].
    pub identity: String,
    pub disk_model: String,
    pub file: String,
    /// The compressed file.
    pub size: u64,
    pub sha256: String,
    pub uncompressed_size: u64,
    pub uncompressed_sha256: String,
    pub note: String,
    /// Each time a flash went on over a backup that failed the "looks like stock" checks, with
    /// the person's explicit override: when, and which checks failed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overrides: Vec<OverrideRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OverrideRecord {
    pub utc: String,
    pub tool_version: String,
    pub failed_checks: Vec<String>,
}

fn read_full(r: &mut dyn Read, buf: &mut [u8]) -> Result<usize> {
    let mut got = 0;
    while got < buf.len() {
        let n = r.read(&mut buf[got..])?;
        if n == 0 {
            break;
        }
        got += n;
    }
    Ok(got)
}

struct HashWrite<W: Write> {
    inner: W,
    h: Sha256,
    n: u64,
}

impl<W: Write> Write for HashWrite<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let k = self.inner.write(buf)?;
        self.h.update(&buf[..k]);
        self.n += k as u64;
        Ok(k)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

fn progress_of(phase: &str, label: &str, total: u64) -> Progress {
    Progress {
        phase: phase.into(),
        parts: vec![PartProgress {
            name: "disk".into(),
            label: label.into(),
            note: phase.into(),
            bytes: total,
            done: 0,
            state: "writing".into(),
        }],
        done_bytes: 0,
        total_bytes: total,
        bytes_per_sec: 0.0,
    }
}

/// The eject is a phase of its own (no bytes): a text front end says "Ejecting the disk".
fn announce_eject(progress: &mut dyn FnMut(&Progress)) {
    progress(&Progress {
        phase: "eject".into(),
        ..Progress::default()
    });
}

fn tick(pr: &mut Progress, started: &Instant, n: u64, cb: &mut dyn FnMut(&Progress)) {
    pr.done_bytes += n;
    pr.parts[0].done += n;
    pr.bytes_per_sec = pr.done_bytes as f64 / started.elapsed().as_secs_f64().max(0.001);
    cb(pr);
}

// ----------------------------------------------------------------------------- find the disk

/// The CM4's way to a disk: remember the disks that exist now, run the rpiboot step, then wait
/// until a disk appears that passes every rule. Returns the context the rules need (the
/// baseline) and the disks seen. Nothing is chosen here: see `diskguard::select`.
pub fn after_rpiboot(
    hosts: &mut dyn HostDisks,
    step: &mut dyn crate::rpiboot::BootStep,
    policy: &crate::boxdef::DiskDef,
    image_bytes: u64,
    wait: std::time::Duration,
    cancel: &dyn Fn() -> bool,
    on_event: &mut dyn FnMut(&str),
) -> Result<(diskguard::Ctx, Vec<crate::hostdisk::DiskInfo>)> {
    let (ctx, disks, found) =
        after_rpiboot_listing(hosts, step, policy, image_bytes, wait, cancel, on_event)?;
    if !found {
        return Err(Error::NoDisk(format!(
            "no disk that identifies as the module appeared after the rpiboot step in {} s (the module's eMMC shows up as \"RPi-MSD\")",
            wait.as_secs()
        )));
    }
    Ok((ctx, disks))
}

/// Like [`after_rpiboot`], but a timeout is not an error: the last listing is returned with
/// `false` (for the `disks` command, which says why nothing qualifies).
pub fn after_rpiboot_listing(
    hosts: &mut dyn HostDisks,
    step: &mut dyn crate::rpiboot::BootStep,
    policy: &crate::boxdef::DiskDef,
    image_bytes: u64,
    wait: std::time::Duration,
    cancel: &dyn Fn() -> bool,
    on_event: &mut dyn FnMut(&str),
) -> Result<(diskguard::Ctx, Vec<crate::hostdisk::DiskInfo>, bool)> {
    let baseline: Vec<String> = hosts.list()?.iter().map(|d| d.key()).collect();
    step.run(cancel, on_event)?;
    let ctx = diskguard::Ctx {
        baseline: Some(baseline),
        image_bytes,
    };
    let deadline = Instant::now() + wait;
    loop {
        let now = hosts.list()?;
        if now
            .iter()
            .any(|d| diskguard::evaluate(policy, d, &ctx).is_empty())
        {
            return Ok((ctx, now, true));
        }
        if cancel() {
            return Err(Error::Cancelled);
        }
        if Instant::now() >= deadline {
            return Ok((ctx, now, false));
        }
        // A heartbeat for whoever shows a countdown (the disk of the module is not there yet).
        on_event("waiting for the disk");
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

// ---------------------------------------------------------------------------------- backup

/// Reads the whole disk into `<out_root>/<box>-<stamp>-<identity>/` and checks what was written.
pub fn backup(
    hosts: &mut dyn HostDisks,
    disk: &EligibleDisk,
    b: &BoxDef,
    out_root: &Path,
    cancel: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(&Progress),
) -> Result<(PathBuf, BackupRecord)> {
    let (info, mut io) = diskguard::open_for_backup(hosts, disk)?;
    let id = diskguard::read_identity(io.as_mut(), &info)?;
    let now = crate::util::now_unix();
    let stamp: String = utc_stamp(now)
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == 'T')
        .collect();
    let folder = out_root.join(format!("{}-{stamp}-{}", b.id, &id[..8]));
    std::fs::create_dir_all(&folder)?;
    let file = folder.join(BACKUP_IMAGE);
    let total = io.size();
    let mut pr = progress_of("backup", &b.label("disk"), total);
    let started = Instant::now();
    let out = HashWrite {
        inner: std::fs::File::create(&file)?,
        h: Sha256::new(),
        n: 0,
    };
    let mut enc = zstd::stream::write::Encoder::new(out, 3)?;
    let mut raw = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut off = 0u64;
    while off < total {
        if cancel() {
            return Err(Error::Cancelled);
        }
        let n = ((total - off) as usize).min(CHUNK);
        io.read_at(off, &mut buf[..n])?;
        raw.update(&buf[..n]);
        enc.write_all(&buf[..n])?;
        off += n as u64;
        tick(&mut pr, &started, n as u64, progress);
    }
    let mut out = enc.finish()?;
    out.flush()?;
    out.inner.sync_all()?;
    let rec = BackupRecord {
        format: 1,
        box_id: b.id.clone(),
        created_utc: utc_stamp(now),
        tool_version: env!("CARGO_PKG_VERSION").into(),
        identity: id,
        disk_model: info.model.clone(),
        file: BACKUP_IMAGE.into(),
        size: out.n,
        sha256: hex::encode(out.h.finalize()),
        uncompressed_size: total,
        uncompressed_sha256: hex::encode(raw.finalize()),
        note: BACKUP_NOTE.into(),
        overrides: vec![],
    };
    std::fs::write(
        folder.join(BACKUP_MANIFEST),
        serde_json::to_vec_pretty(&rec).unwrap(),
    )?;
    // Check what reached the backup medium.
    let mut p2 = progress_of(
        "verify_backup",
        &b.label("disk"),
        rec.size + rec.uncompressed_size,
    );
    let started = Instant::now();
    verify_backup_files(&folder, &rec, cancel, |n| {
        tick(&mut p2, &started, n, progress)
    })?;
    Ok((folder, rec))
}

/// Reads a backup folder's record.
pub fn read_backup_record(folder: &Path) -> Result<BackupRecord> {
    let raw = std::fs::read(folder.join(BACKUP_MANIFEST))
        .map_err(|_| Error::ImageBad(format!("no {BACKUP_MANIFEST} in {}", folder.display())))?;
    let rec: BackupRecord = serde_json::from_slice(&raw)
        .map_err(|e| Error::ImageBad(format!("{BACKUP_MANIFEST}: {e}")))?;
    if rec.format != 1 || rec.file.contains('/') || rec.file.contains('\\') || rec.file.is_empty() {
        return Err(Error::ImageBad("the backup record is not valid".into()));
    }
    Ok(rec)
}

fn verify_backup_files(
    folder: &Path,
    rec: &BackupRecord,
    cancel: &dyn Fn() -> bool,
    mut on_bytes: impl FnMut(u64),
) -> Result<()> {
    let path = folder.join(&rec.file);
    let (sum, n) = sha256_file(&path, cancel, &mut on_bytes).map_err(|e| match e {
        Error::Io(e) => Error::ImageBad(format!("{}: {e}", rec.file)),
        e => e,
    })?;
    if n != rec.size || sum != rec.sha256.to_lowercase() {
        return Err(Error::ImageBad(format!(
            "{} does not match its checksum: the backup is damaged",
            rec.file
        )));
    }
    let mut r = zstd::stream::read::Decoder::new(std::fs::File::open(&path)?)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut total = 0u64;
    loop {
        if cancel() {
            return Err(Error::Cancelled);
        }
        let k = read_full(&mut r, &mut buf)
            .map_err(|e| Error::ImageBad(format!("{}: {e}", rec.file)))?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        total += k as u64;
        on_bytes(k as u64);
    }
    if total != rec.uncompressed_size
        || hex::encode(h.finalize()) != rec.uncompressed_sha256.to_lowercase()
    {
        return Err(Error::ImageBad(
            "the backup's content does not match its checksum: the backup is damaged".into(),
        ));
    }
    Ok(())
}

/// Checks a backup folder against its checksums.
pub fn verify_backup(
    folder: &Path,
    cancel: &dyn Fn() -> bool,
    on_bytes: impl FnMut(u64),
) -> Result<BackupRecord> {
    let rec = read_backup_record(folder)?;
    verify_backup_files(folder, &rec, cancel, on_bytes)?;
    Ok(rec)
}

/// Bytes `verify_backup` reads (its progress total).
pub fn verify_backup_bytes(rec: &BackupRecord) -> u64 {
    rec.size + rec.uncompressed_size
}

/// The checks that say "this looks like the stock system". Only these may be overridden, and
/// only by the person's explicit, id-confirmed flags. Everything else (checksums, size, an
/// unreadable backup, a table that does not parse or is not sane, another unit) never is.
pub const OVERRIDABLE_CHECKS: &[&str] = &["not_blank", "boot_partition", "root_partition"];

/// The first 8 hex digits of a backup's identity: what the person must type back to override.
pub fn confirm_id(rec: &BackupRecord) -> String {
    rec.identity
        .chars()
        .take(8)
        .collect::<String>()
        .to_lowercase()
}

/// The person's explicit override of the "looks like stock" checks.
#[derive(Debug, Clone)]
pub struct UnexpectedOverride {
    /// `--i-understand-backup-unexpected` was given.
    pub understood: bool,
    /// `--confirm-unexpected <id>`.
    pub confirm_id: Option<String>,
}

pub struct ProofResult {
    pub proof: BackupProof,
    pub inspection: Option<Inspection>,
    /// The failed checks the person overrode (empty when the backup met every expectation).
    pub overridden: Vec<String>,
    pub record: BackupRecord,
}

/// A verified backup of the unit a flash of box `b` is about to overwrite. For a box with
/// `backup_expect` the backup must also look like that box's stock system (`backup_unexpected`
/// otherwise); the inspection (with the firmware the box lists) is returned with the proof.
pub fn backup_proof_inspected(
    folder: &Path,
    b: &BoxDef,
    cancel: &dyn Fn() -> bool,
    on_bytes: impl FnMut(u64),
) -> Result<(BackupProof, Option<Inspection>)> {
    let r = backup_proof_with(folder, b, None, cancel, on_bytes)?;
    Ok((r.proof, r.inspection))
}

/// [`backup_proof_inspected`], where a failed "looks like stock" check may be overridden with
/// both of the person's flags and the right id. A failed check that is not in
/// [`OVERRIDABLE_CHECKS`] is refused whatever is given, and so is a backup that does not check
/// (checksums, size) or is of another box; the proof is still only for the unit it was taken from.
pub fn backup_proof_with(
    folder: &Path,
    b: &BoxDef,
    ov: Option<&UnexpectedOverride>,
    cancel: &dyn Fn() -> bool,
    on_bytes: impl FnMut(u64),
) -> Result<ProofResult> {
    backup_proof_opts(folder, b, ov, cancel, on_bytes, false)
}

/// [`backup_proof_with`]; with `checksums_already_ok` the caller knows the checksums were checked
/// for exactly these files a short while ago (the CLI's cache: same path, sizes and dates), so the
/// slow pass is skipped. Everything else (the record, the box, the "looks like stock" checks) is
/// still done.
pub fn backup_proof_opts(
    folder: &Path,
    b: &BoxDef,
    ov: Option<&UnexpectedOverride>,
    cancel: &dyn Fn() -> bool,
    on_bytes: impl FnMut(u64),
    checksums_already_ok: bool,
) -> Result<ProofResult> {
    let rec = if checksums_already_ok {
        read_backup_record(folder)?
    } else {
        verify_backup(folder, cancel, on_bytes)?
    };
    if rec.box_id != b.id {
        return Err(Error::BackupRequired(format!(
            "that backup is of another box ({})",
            rec.box_id
        )));
    }
    let mut overridden = vec![];
    let ins = if b.backup_expect.is_some() {
        let mut ins = inspect_backup(folder, &rec, b)?;
        ins.checks.insert(
            0,
            Check {
                id: "checksums",
                ok: true,
                detail: format!(
                    "{} bytes, and the compressed file's and the disk's SHA-256 match the record",
                    rec.uncompressed_size
                ),
            },
        );
        if !ins.ok() {
            let failed: Vec<&Check> = ins.checks.iter().filter(|c| !c.ok).collect();
            let all = ins.failures().join("; ");
            if let Some(c) = failed.iter().find(|c| !OVERRIDABLE_CHECKS.contains(&c.id)) {
                return Err(Error::BackupUnexpected(format!(
                    "{all} ({} can never be overridden: the backup must be readable and sane)",
                    c.id
                )));
            }
            let id = confirm_id(&rec);
            let how = format!(
                "to flash over it anyway, give BOTH --i-understand-backup-unexpected AND --confirm-unexpected {id}"
            );
            match ov {
                Some(o)
                    if o.understood
                        && o.confirm_id.as_deref().map(|x| x.trim().to_lowercase())
                            == Some(id.clone()) =>
                {
                    overridden = ins.failures()
                }
                Some(o) if o.understood || o.confirm_id.is_some() => {
                    return Err(Error::BackupUnexpected(format!(
                        "{all} (the override is not complete or the id is wrong; {how})"
                    )));
                }
                _ => return Err(Error::BackupUnexpected(format!("{all} ({how})"))),
            }
        }
        Some(ins)
    } else {
        None
    };
    Ok(ProofResult {
        proof: BackupProof {
            identity: rec.identity.clone(),
            box_id: rec.box_id.clone(),
        },
        inspection: ins,
        overridden,
        record: rec,
    })
}

/// Writes the override into the backup's `backup.json` and appends a line to `flash.log` in the
/// same folder, before anything is written to the disk.
pub fn record_override(folder: &Path, failed: &[String], disk_id: &str) -> Result<()> {
    let mut rec = read_backup_record(folder)?;
    let utc = utc_stamp(crate::util::now_unix());
    rec.overrides.push(OverrideRecord {
        utc: utc.clone(),
        tool_version: env!("CARGO_PKG_VERSION").into(),
        failed_checks: failed.to_vec(),
    });
    std::fs::write(
        folder.join(BACKUP_MANIFEST),
        serde_json::to_vec_pretty(&rec).unwrap(),
    )?;
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join(FLASH_LOG))?;
    writeln!(
        log,
        "{utc} flash over a backup that failed its expectations, overridden by the person; disk {disk_id}; failed: {}",
        failed.join(" | ")
    )?;
    log.sync_all()?;
    Ok(())
}

/// [`backup_proof_inspected`] without the inspection.
pub fn backup_proof(
    folder: &Path,
    b: &BoxDef,
    cancel: &dyn Fn() -> bool,
    on_bytes: impl FnMut(u64),
) -> Result<BackupProof> {
    Ok(backup_proof_inspected(folder, b, cancel, on_bytes)?.0)
}

// ----------------------------------------------------------------------------------- write

#[derive(Debug, Clone, Default, Serialize)]
pub struct DiskReport {
    pub bytes_written: u64,
    pub read_back_bytes: u64,
    /// SHA-256 of the image as written (the seed included).
    pub written_sha256: String,
    pub seed_bytes: u64,
    pub tail_zeroed_bytes: u64,
}

struct Overlay<'a> {
    offset: u64,
    data: &'a [u8],
}

/// The seed, padded to whole sectors and checked against the seed partition.
pub fn prepare_overlay(seed: &[u8], part_size: u64) -> Result<Vec<u8>> {
    if seed.is_empty() {
        return Err(Error::Settings("the seed is empty".into()));
    }
    let mut v = seed.to_vec();
    v.resize(v.len().div_ceil(SECTOR) * SECTOR, 0);
    if v.len() as u64 > part_size {
        return Err(Error::Settings(
            "the seed does not fit the seed partition".into(),
        ));
    }
    Ok(v)
}

/// Streams `total` bytes of `r` to the disk from sector 0 (with an overlay), then zeroes the tail.
#[allow(clippy::too_many_arguments)]
fn write_stream(
    w: &mut DiskWriter,
    r: &mut dyn Read,
    total: u64,
    overlay: Option<&Overlay>,
    label: &str,
    cancel: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(&Progress),
) -> Result<(String, u64)> {
    let tail = if w.size() > total {
        TAIL_ZERO.min(w.size() - total)
    } else {
        0
    };
    let mut pr = progress_of("write", label, total + tail);
    let started = Instant::now();
    let mut h = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut off = 0u64;
    while off < total {
        if cancel() {
            return Err(Error::Cancelled);
        }
        let n = ((total - off) as usize).min(CHUNK);
        let got = read_full(r, &mut buf[..n])?;
        if got != n {
            return Err(Error::ImageBad("the image ended early".into()));
        }
        if let Some(o) = overlay {
            let (s, e) = (
                o.offset.max(off),
                (o.offset + o.data.len() as u64).min(off + n as u64),
            );
            if s < e {
                buf[(s - off) as usize..(e - off) as usize]
                    .copy_from_slice(&o.data[(s - o.offset) as usize..(e - o.offset) as usize]);
            }
        }
        h.update(&buf[..n]);
        w.write(off, &buf[..n])?;
        off += n as u64;
        tick(&mut pr, &started, n as u64, progress);
    }
    if tail > 0 {
        let zeros = vec![0u8; tail as usize];
        w.write(w.size() - tail, &zeros)?;
        tick(&mut pr, &started, tail, progress);
    }
    w.flush()?;
    Ok((hex::encode(h.finalize()), tail))
}

fn read_back(
    w: &mut DiskWriter,
    total: u64,
    tail: u64,
    expected: &str,
    label: &str,
    cancel: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(&Progress),
) -> Result<u64> {
    let mut pr = progress_of("read_back", label, total + tail);
    let started = Instant::now();
    let mut h = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut off = 0u64;
    while off < total {
        if cancel() {
            return Err(Error::Cancelled);
        }
        let n = ((total - off) as usize).min(CHUNK);
        w.read(off, &mut buf[..n])?;
        h.update(&buf[..n]);
        off += n as u64;
        tick(&mut pr, &started, n as u64, progress);
    }
    if hex::encode(h.finalize()) != expected {
        return Err(Error::Verify("the image as read back from the disk".into()));
    }
    if tail > 0 {
        let mut z = vec![0u8; tail as usize];
        w.read(w.size() - tail, &mut z)?;
        if z.iter().any(|b| *b != 0) {
            return Err(Error::Verify("the end of the disk".into()));
        }
        tick(&mut pr, &started, tail, progress);
    }
    Ok(total + tail)
}

pub struct FlashJob<'a> {
    pub boxdef: &'static BoxDef,
    pub ack: &'a Acknowledged,
    pub bundle: &'a VerifiedDiskBundle,
    /// The seed, as `seed::build_disk` made it.
    pub seed: Option<&'a [u8]>,
    /// For a box that requires a backup.
    pub proof: Option<&'a BackupProof>,
    pub cancel: &'a dyn Fn() -> bool,
    pub progress: &'a mut dyn FnMut(&Progress),
}

pub fn flash(hosts: &mut dyn HostDisks, disk: &EligibleDisk, job: FlashJob) -> Result<DiskReport> {
    let b = job.boxdef;
    let m = &job.bundle.bundle().manifest;
    let total = m.write.uncompressed_size;
    if total > disk.info().size_bytes {
        return Err(Error::Refused("the image does not fit the disk".into()));
    }
    let overlay_data = match job.seed {
        Some(s) => Some(prepare_overlay(s, m.seed.size_bytes)?),
        None => None,
    };
    let overlay = overlay_data.as_ref().map(|d| Overlay {
        offset: m.seed.offset_bytes,
        data: d,
    });
    let label = b.name.clone();
    let mut w = DiskWriter::open(hosts, disk, b, job.ack, Purpose::Flash, job.proof)?;
    let mut r = job.bundle.bundle().open_image()?;
    let (sum, tail) = write_stream(
        &mut w,
        &mut r,
        total,
        overlay.as_ref(),
        &label,
        job.cancel,
        job.progress,
    )?;
    if overlay.is_none() && sum != m.write.uncompressed_sha256.to_lowercase() {
        return Err(Error::ImageBad(
            "the image changed while it was written".into(),
        ));
    }
    let rb = read_back(&mut w, total, tail, &sum, &label, job.cancel, job.progress)?;
    let report = DiskReport {
        bytes_written: w.bytes_written(),
        read_back_bytes: rb,
        written_sha256: sum,
        seed_bytes: overlay_data.as_ref().map(|d| d.len() as u64).unwrap_or(0),
        tail_zeroed_bytes: tail,
    };
    drop(w);
    announce_eject(job.progress);
    let _ = hosts.eject(&disk.info().id);
    Ok(report)
}

// --------------------------------------------------------------------------------- restore

pub struct RestoreJob<'a> {
    pub boxdef: &'static BoxDef,
    pub ack: &'a Acknowledged,
    pub folder: &'a Path,
    pub record: &'a BackupRecord,
    pub cancel: &'a dyn Fn() -> bool,
    pub progress: &'a mut dyn FnMut(&Progress),
}

pub fn restore(
    hosts: &mut dyn HostDisks,
    disk: &EligibleDisk,
    job: RestoreJob,
) -> Result<DiskReport> {
    let b = job.boxdef;
    let rec = job.record;
    if rec.box_id != b.id {
        return Err(Error::ImageBad(format!(
            "this backup is of another box ({})",
            rec.box_id
        )));
    }
    let size = disk.info().size_bytes;
    if rec.uncompressed_size > size || (b.requires_backup && rec.uncompressed_size != size) {
        return Err(Error::Refused(format!(
            "the backup is {} bytes and this disk {size}: they must match",
            rec.uncompressed_size
        )));
    }
    let label = b.name.clone();
    let mut w = DiskWriter::open(hosts, disk, b, job.ack, Purpose::Restore, None)?;
    let mut r = zstd::stream::read::Decoder::new(std::fs::File::open(job.folder.join(&rec.file))?)?;
    let (sum, tail) = write_stream(
        &mut w,
        &mut r,
        rec.uncompressed_size,
        None,
        &label,
        job.cancel,
        job.progress,
    )?;
    if sum != rec.uncompressed_sha256.to_lowercase() {
        return Err(Error::ImageBad(
            "the backup changed while it was restored".into(),
        ));
    }
    let rb = read_back(
        &mut w,
        rec.uncompressed_size,
        tail,
        &sum,
        &label,
        job.cancel,
        job.progress,
    )?;
    let report = DiskReport {
        bytes_written: w.bytes_written(),
        read_back_bytes: rb,
        written_sha256: sum,
        seed_bytes: 0,
        tail_zeroed_bytes: tail,
    };
    drop(w);
    announce_eject(job.progress);
    let _ = hosts.eject(&disk.info().id);
    Ok(report)
}
