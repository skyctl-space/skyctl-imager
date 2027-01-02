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
use crate::backupfmt::{PartRecord, PartsReader, Plan, Splitter};
use crate::boxdef::BoxDef;
use crate::diskbundle::VerifiedDiskBundle;
use crate::diskguard::{self, BackupProof, DiskWriter, EligibleDisk, Purpose};
use crate::gpt::SECTOR;
use crate::guard::Acknowledged;
use crate::hostdisk::HostDisks;
use crate::util::{CHUNK, sha256_file, utc_stamp};
use crate::writeledger::{WriteLedger, WriteRecord};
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
    /// Format 1: the one compressed file. Format 2: empty (see `parts`).
    #[serde(default)]
    pub file: String,
    /// The compressed file (format 2: all the parts' files together).
    pub size: u64,
    /// The compressed file's SHA-256 (format 2: of the parts' SHA-256 texts, joined by newlines).
    pub sha256: String,
    pub uncompressed_size: u64,
    pub uncompressed_sha256: String,
    pub note: String,
    /// Format 2: one entry per file, head first (docs/design/library.md 4.4).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<PartRecord>,
    /// `disk` (every byte of the disk is in the backup) or `partitions` (an import of
    /// partitions only: the bytes between them are not).
    #[serde(default = "covers_disk", skip_serializing_if = "is_covers_disk")]
    pub covers: String,
    /// `imported` for a backup somebody else made and the person brought in; empty otherwise.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub origin: String,
    /// Imports: the original file's (or folder's) name and SHA-256 as given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<ImportSource>,
    /// Each time a flash went on over a backup that failed the "looks like stock" checks, with
    /// the person's explicit override: when, and which checks failed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overrides: Vec<OverrideRecord>,
}

fn covers_disk() -> String {
    "disk".into()
}

fn is_covers_disk(s: &String) -> bool {
    s == "disk"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportSource {
    pub name: String,
    pub sha256: String,
    pub bytes: u64,
}

impl BackupRecord {
    pub fn is_imported(&self) -> bool {
        self.origin == "imported"
    }

    /// The compressed files of a backup, whatever its format.
    pub fn files(&self) -> Vec<String> {
        if self.format < 2 {
            vec![self.file.clone()]
        } else {
            self.parts.iter().map(|p| p.file.clone()).collect()
        }
    }
}

/// The manifest hash of a format 2 backup: its parts' compressed SHA-256 texts.
pub fn parts_digest(parts: &[PartRecord]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.sha256.as_bytes());
        h.update(b"\n");
    }
    hex::encode(h.finalize())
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
    let (info, io) = diskguard::open_for_backup(hosts, disk)?;
    let mut io = io;
    let id = diskguard::read_identity(io.as_mut(), &info)?;
    let now = crate::util::now_unix();
    let stamp: String = utc_stamp(now)
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == 'T')
        .collect();
    let folder = out_root.join(format!("{}-{stamp}-{}", b.id, &id[..8]));
    std::fs::create_dir_all(&folder)?;
    let total = io.size();
    // The table is read first (a few sectors); the disk itself is still read once, in order.
    let mut br = crate::classify::BlockReader(io);
    let plan = Plan::of_disk(&mut br);
    let mut io = br.0;
    let mut pr = progress_of("backup", &b.label("disk"), total);
    let started = Instant::now();
    let mut split = Splitter::create(&folder, plan)?;
    let mut buf = vec![0u8; CHUNK];
    let mut off = 0u64;
    while off < total {
        if cancel() {
            return Err(Error::Cancelled);
        }
        let n = ((total - off) as usize).min(CHUNK);
        io.read_at(off, &mut buf[..n])?;
        split.feed(&buf[..n])?;
        off += n as u64;
        tick(&mut pr, &started, n as u64, progress);
    }
    let (parts, whole) = split.finish()?;
    let rec = BackupRecord {
        format: 2,
        box_id: b.id.clone(),
        created_utc: utc_stamp(now),
        tool_version: env!("CARGO_PKG_VERSION").into(),
        identity: id,
        disk_model: info.model.clone(),
        file: String::new(),
        size: parts.iter().map(|p| p.size).sum(),
        sha256: parts_digest(&parts),
        uncompressed_size: total,
        uncompressed_sha256: whole,
        note: BACKUP_NOTE.into(),
        parts,
        covers: "disk".into(),
        origin: String::new(),
        source: None,
        overrides: vec![],
    };
    write_record(&folder, &rec)?;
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

/// What a first, read-only look at a card or drive found (the optional backup of a plain
/// Raspberry Pi card, see `docs/design/library.md` section 13).
#[derive(Debug, Clone, PartialEq)]
pub struct CardSurvey {
    pub size: u64,
    /// Partitions in its table (0: a blank or new card, nothing to keep).
    pub partitions: usize,
    /// A guess of the compressed backup's size, from samples spread over the disk.
    pub estimate: u64,
}

/// Opens the disk for reading only, counts its partitions and samples it to estimate how big a
/// compressed backup would be. Writes nothing.
pub fn survey_card(hosts: &mut dyn HostDisks, disk: &EligibleDisk) -> Result<CardSurvey> {
    let (_info, io) = diskguard::open_for_backup(hosts, disk)?;
    let size = io.size();
    let mut br = crate::classify::BlockReader(io);
    let partitions = crate::parttab::read(&mut br)
        .map(|t| {
            t.parts
                .iter()
                .filter(|p| !p.container && p.sectors > 0)
                .count()
        })
        .unwrap_or(0);
    let mut io = br.0;
    const SAMPLES: u64 = 16;
    const SAMPLE: u64 = 1 << 20;
    let (mut raw, mut packed) = (0u64, 0u64);
    if size >= SAMPLE * SAMPLES {
        let mut buf = vec![0u8; SAMPLE as usize];
        for i in 0..SAMPLES {
            let off = (size - SAMPLE) / (SAMPLES - 1) * i / SAMPLE * SAMPLE;
            if io.read_at(off, &mut buf).is_err() {
                continue;
            }
            if let Ok(c) = zstd::bulk::compress(&buf, 3) {
                raw += SAMPLE;
                packed += c.len() as u64;
            }
        }
    }
    let estimate = if raw == 0 {
        size
    } else {
        ((size as f64 * packed as f64 / raw as f64 * 1.1) as u64 + (16 << 20))
            .min(size + (16 << 20))
    };
    Ok(CardSurvey {
        size,
        partitions,
        estimate,
    })
}

/// Writes the record (`backup.json`) and makes sure it reached the medium.
pub fn write_record(folder: &Path, rec: &BackupRecord) -> Result<()> {
    let path = folder.join(BACKUP_MANIFEST);
    let mut f = std::fs::File::create(&path)?;
    f.write_all(&serde_json::to_vec_pretty(rec).unwrap())?;
    f.sync_all()?;
    Ok(())
}

/// Reads a backup folder's record.
pub fn read_backup_record(folder: &Path) -> Result<BackupRecord> {
    let raw = std::fs::read(folder.join(BACKUP_MANIFEST))
        .map_err(|_| Error::ImageBad(format!("no {BACKUP_MANIFEST} in {}", folder.display())))?;
    let rec: BackupRecord = serde_json::from_slice(&raw)
        .map_err(|e| Error::ImageBad(format!("{BACKUP_MANIFEST}: {e}")))?;
    let bad = || Error::ImageBad("the backup record is not valid".into());
    match rec.format {
        1 => {
            if rec.file.contains('/') || rec.file.contains('\\') || rec.file.is_empty() {
                return Err(bad());
            }
        }
        2 => {
            if rec.parts.is_empty() || !rec.file.is_empty() {
                return Err(bad());
            }
            crate::backupfmt::check_parts(&rec.parts, rec.uncompressed_size, rec.covers == "disk")?;
        }
        _ => return Err(bad()),
    }
    Ok(rec)
}

fn verify_backup_files(
    folder: &Path,
    rec: &BackupRecord,
    cancel: &dyn Fn() -> bool,
    mut on_bytes: impl FnMut(u64),
) -> Result<()> {
    if rec.format >= 2 {
        return verify_parts(folder, rec, cancel, on_bytes);
    }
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

/// Format 2: every part's file against its checksum, then the disk streamed back in order: each
/// part's raw SHA-256 and the whole disk's.
fn verify_parts(
    folder: &Path,
    rec: &BackupRecord,
    cancel: &dyn Fn() -> bool,
    mut on_bytes: impl FnMut(u64),
) -> Result<()> {
    for p in &rec.parts {
        let (sum, n) =
            sha256_file(&folder.join(&p.file), cancel, &mut on_bytes).map_err(|e| match e {
                Error::Io(e) => Error::ImageBad(format!("{}: {e}", p.file)),
                e => e,
            })?;
        if n != p.size || sum != p.sha256.to_lowercase() {
            return Err(Error::ImageBad(format!(
                "{} does not match its checksum: the backup is damaged (part {})",
                p.file, p.number
            )));
        }
    }
    if parts_digest(&rec.parts) != rec.sha256.to_lowercase()
        || rec.parts.iter().map(|p| p.size).sum::<u64>() != rec.size
    {
        return Err(Error::ImageBad(
            "the backup's list of parts does not match its record: the backup is damaged".into(),
        ));
    }
    let mut r = PartsReader::open(
        folder,
        &rec.parts,
        rec.uncompressed_size,
        rec.covers == "disk",
    )?;
    let mut hashes: Vec<(Sha256, u64)> = rec.parts.iter().map(|_| (Sha256::new(), 0)).collect();
    let mut whole = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut total = 0u64;
    loop {
        if cancel() {
            return Err(Error::Cancelled);
        }
        let (k, part) = r
            .read_tagged(&mut buf)
            .map_err(|e| Error::ImageBad(format!("the backup: {e}")))?;
        if k == 0 {
            break;
        }
        hashes[part].0.update(&buf[..k]);
        hashes[part].1 += k as u64;
        whole.update(&buf[..k]);
        total += k as u64;
        on_bytes(k as u64);
    }
    for (p, (h, n)) in rec.parts.iter().zip(hashes) {
        if n != p.raw_size || hex::encode(h.finalize()) != p.raw_sha256.to_lowercase() {
            return Err(Error::ImageBad(format!(
                "{} does not hold what its record says: the backup is damaged (part {})",
                p.file, p.number
            )));
        }
    }
    if rec.covers == "disk"
        && (total != rec.uncompressed_size
            || hex::encode(whole.finalize()) != rec.uncompressed_sha256.to_lowercase())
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
    /// [`WRONG_BOX_FLAG`] was given: the person writes this box's image over a backup that is of
    /// another box, or of none the tool can name. Never implied by `understood`.
    pub wrong_box: bool,
}

/// The expert flag that lets a flash go on although the backup is not of the box being written
/// (or cannot be told). Long on purpose: nobody types it by accident, and the error says why.
pub const WRONG_BOX_FLAG: &str = "--i-accept-the-wrong-box-image-may-leave-the-usb-hub-dead";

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
            // A failed check that is not a "looks like stock" one is never overridden, and
            // which box this is has its own, separate override below: the "looks like stock"
            // flags never cover it.
            if let Some(c) = failed.iter().find(|c| {
                c.id != crate::backupcheck::BOX_IDENTITY && !OVERRIDABLE_CHECKS.contains(&c.id)
            }) {
                return Err(Error::BackupUnexpected(format!(
                    "{all} ({} can never be overridden: the backup must be readable and sane)",
                    c.id
                )));
            }
            let id = confirm_id(&rec);
            let id_given = ov.is_some_and(|o| {
                o.confirm_id.as_deref().map(|x| x.trim().to_lowercase()) == Some(id.clone())
            });
            if let Some(c) = failed
                .iter()
                .find(|c| c.id == crate::backupcheck::BOX_IDENTITY)
                && !(ov.is_some_and(|o| o.wrong_box) && id_given)
            {
                return Err(Error::WrongBox(format!(
                    "{}. Nothing was written. Only an expert who knows the box can go on: give {WRONG_BOX_FLAG} AND --confirm-unexpected {id}. A wrong image can leave the box's USB ports dead until its factory system is put back.",
                    c.detail
                )));
            }
            if failed
                .iter()
                .any(|c| c.id != crate::backupcheck::BOX_IDENTITY)
            {
                let how = format!(
                    "to flash over it anyway, give BOTH --i-understand-backup-unexpected AND --confirm-unexpected {id}"
                );
                match ov {
                    Some(o) if o.understood && id_given => {}
                    Some(o) if o.understood || o.confirm_id.is_some() => {
                        return Err(Error::BackupUnexpected(format!(
                            "{all} (the override is not complete or the id is wrong; {how})"
                        )));
                    }
                    _ => return Err(Error::BackupUnexpected(format!("{all} ({how})"))),
                }
            }
            overridden = ins.failures();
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

/// Puts the seed over the part of the image in `buf`, which starts at disk offset `off`.
fn apply_overlay(buf: &mut [u8], off: u64, overlay: Option<&Overlay>) {
    if let Some(o) = overlay {
        let n = buf.len() as u64;
        let (s, e) = (
            o.offset.max(off),
            (o.offset + o.data.len() as u64).min(off + n),
        );
        if s < e {
            buf[(s - off) as usize..(e - off) as usize]
                .copy_from_slice(&o.data[(s - o.offset) as usize..(e - o.offset) as usize]);
        }
    }
}

/// An error after the last byte of the image was written: the disk was not checked.
fn after_write(e: Error) -> Error {
    match e {
        Error::Verify(_) | Error::Cancelled | Error::WrittenNotChecked(_) => e,
        e => Error::WrittenNotChecked(e.to_string()),
    }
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
        apply_overlay(&mut buf[..n], off, overlay);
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
    // Every byte is written: from here on an error is "written, not checked".
    w.flush().map_err(after_write)?;
    Ok((hex::encode(h.finalize()), tail))
}

fn read_back(
    w: &mut dyn DiskRead,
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

/// What the read-back needs from a disk: its size and its bytes.
trait DiskRead {
    fn size(&self) -> u64;
    fn read(&mut self, offset: u64, buf: &mut [u8]) -> Result<()>;
}

impl DiskRead for DiskWriter {
    fn size(&self) -> u64 {
        DiskWriter::size(self)
    }
    fn read(&mut self, offset: u64, buf: &mut [u8]) -> Result<()> {
        DiskWriter::read(self, offset, buf)
    }
}

impl DiskRead for Box<dyn crate::hostdisk::BlockIo> {
    fn size(&self) -> u64 {
        (**self).size()
    }
    fn read(&mut self, offset: u64, buf: &mut [u8]) -> Result<()> {
        (**self).read_at(offset, buf)
    }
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
    flash_recorded(hosts, disk, job, None, &mut |_| {})
}

/// [`flash`] that keeps the record of what it is about to write in `ledger` (before the first
/// write), and accepts, as the proof for a unit it wrote itself earlier, the backup that record
/// names. `note` hears about that, before anything is written.
pub fn flash_recorded(
    hosts: &mut dyn HostDisks,
    disk: &EligibleDisk,
    job: FlashJob,
    ledger: Option<&WriteLedger>,
    note: &mut dyn FnMut(&str),
) -> Result<DiskReport> {
    let gate = diskguard::Gate::Sector {
        proof: job.proof,
        ledger,
    };
    flash_gated(hosts, disk, job, gate, note)
}

/// [`flash`] through the library's gate: the board's factory system is safe in the library (or
/// the person waived it). `job.proof` is not used. Nothing is recorded in the write ledger.
pub fn flash_stock(
    hosts: &mut dyn HostDisks,
    disk: &EligibleDisk,
    job: FlashJob,
    stock: &crate::library::gate::StockProof,
    note: &mut dyn FnMut(&str),
) -> Result<DiskReport> {
    flash_gated(hosts, disk, job, diskguard::Gate::Stock(stock), note)
}

fn flash_gated(
    hosts: &mut dyn HostDisks,
    disk: &EligibleDisk,
    job: FlashJob,
    gate: diskguard::Gate,
    note: &mut dyn FnMut(&str),
) -> Result<DiskReport> {
    let (ledger, sector_proof) = match &gate {
        diskguard::Gate::Sector { proof, ledger } => (*ledger, *proof),
        _ => (None, None),
    };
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
    let mut w = DiskWriter::open_gated(hosts, disk, b, job.ack, Purpose::Flash, gate)?;
    if let Some(rec) = w.accepted_by_record() {
        note(&format!(
            "This disk is not as the stock backup left it: this tool wrote it on {} (disk {}), over that very backup. The backup is accepted as the proof for this unit.",
            rec.utc, rec.disk_id
        ));
    }
    if let (Some(l), Some(p)) = (ledger, sector_proof) {
        // Before the first write: what the disk's identity will be once our first sectors are on it.
        let mut head = vec![0u8; 2 * SECTOR];
        let mut r0 = job.bundle.bundle().open_image()?;
        r0.read_exact(&mut head)
            .map_err(|_| Error::ImageBad("the image is shorter than two sectors".into()))?;
        l.record(WriteRecord {
            box_id: b.id.clone(),
            backup_identity: p.identity.clone(),
            written_identity: diskguard::identity(w.info(), &head),
            disk_id: w.info().id.clone(),
            utc: utc_stamp(crate::util::now_unix()),
            tool_version: env!("CARGO_PKG_VERSION").into(),
        })?;
    }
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
    let rb = read_back(&mut w, total, tail, &sum, &label, job.cancel, job.progress)
        .map_err(after_write)?;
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

/// The backup's whole disk as one stream, whatever its format.
pub fn backup_stream(folder: &Path, rec: &BackupRecord) -> Result<Box<dyn Read>> {
    if rec.format >= 2 {
        Ok(Box::new(PartsReader::open(
            folder,
            &rec.parts,
            rec.uncompressed_size,
            true,
        )?))
    } else {
        Ok(Box::new(zstd::stream::read::Decoder::new(
            std::fs::File::open(folder.join(&rec.file))?,
        )?))
    }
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
    let mut w = DiskWriter::open(hosts, disk, b, job.ack, Purpose::Restore, None, None)?;
    if rec.covers != "disk" {
        return Err(Error::Refused(
            "this backup holds only some partitions of the disk: it cannot be written back as a whole disk".into(),
        ));
    }
    let mut r = backup_stream(job.folder, rec)?;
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
    )
    .map_err(after_write)?;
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

// ---------------------------------------------------------------------------------- verify

/// Builds the seed a flash wrote, from what the disk's own seed holds.
pub type SeedBuilder<'a> = dyn Fn(&crate::seed::SeedOnDisk) -> Result<Vec<u8>> + 'a;

pub struct VerifyJob<'a> {
    pub boxdef: &'static BoxDef,
    pub bundle: &'a VerifiedDiskBundle,
    /// Builds the seed the flash wrote, from the firmware files it held. The firmware is taken
    /// from the seed on the disk itself (the backup it came from is not needed), so what is
    /// compared is the whole seed: the settings and the structure, with the firmware as found.
    pub build_seed: Option<&'a SeedBuilder<'a>>,
    pub cancel: &'a dyn Fn() -> bool,
    pub progress: &'a mut dyn FnMut(&Progress),
}

/// Reads the disk back and compares it with the bundle's image and the seed, exactly as the
/// flash's read-back does, then ejects it. Reads only: nothing is written, no backup and no
/// acknowledgement are needed.
pub fn verify_disk(
    hosts: &mut dyn HostDisks,
    disk: &EligibleDisk,
    job: VerifyJob,
) -> Result<DiskReport> {
    let m = &job.bundle.bundle().manifest;
    let total = m.write.uncompressed_size;
    if total > disk.info().size_bytes {
        return Err(Error::Refused("the image does not fit the disk".into()));
    }
    let (_info, mut io) = diskguard::open_for_verify(hosts, disk)?;
    let label = job.boxdef.name.clone();
    // The seed the disk holds, to rebuild the one that was written.
    let overlay_data = match job.build_seed {
        Some(build) => {
            let on_disk = read_seed_on_disk(&mut io, m.seed.offset_bytes, m.seed.size_bytes)?;
            let held = crate::seed::read_on_disk(&on_disk).ok_or_else(|| {
                Error::Verify("the seed on the disk (it is missing or does not parse)".into())
            })?;
            Some(prepare_overlay(&build(&held)?, m.seed.size_bytes)?)
        }
        None => None,
    };
    let overlay = overlay_data.as_ref().map(|d| Overlay {
        offset: m.seed.offset_bytes,
        data: d,
    });
    // What the disk should hold: the image with the seed over it.
    let tail = if io.size() > total {
        TAIL_ZERO.min(io.size() - total)
    } else {
        0
    };
    let mut pr = progress_of("verify_expected", &label, total);
    let started = Instant::now();
    let mut r = job.bundle.bundle().open_image()?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut off = 0u64;
    while off < total {
        if (job.cancel)() {
            return Err(Error::Cancelled);
        }
        let n = ((total - off) as usize).min(CHUNK);
        if read_full(&mut r, &mut buf[..n])? != n {
            return Err(Error::ImageBad("the image ended early".into()));
        }
        apply_overlay(&mut buf[..n], off, overlay.as_ref());
        h.update(&buf[..n]);
        off += n as u64;
        tick(&mut pr, &started, n as u64, job.progress);
    }
    let sum = hex::encode(h.finalize());
    let rb = read_back(&mut io, total, tail, &sum, &label, job.cancel, job.progress)?;
    drop(io);
    announce_eject(job.progress);
    let _ = hosts.eject(&disk.info().id);
    Ok(DiskReport {
        bytes_written: 0,
        read_back_bytes: rb,
        written_sha256: sum,
        seed_bytes: overlay_data.as_ref().map(|d| d.len() as u64).unwrap_or(0),
        tail_zeroed_bytes: tail,
    })
}

/// The seed as it is on the disk: its header says how long it is.
/// The seed a disk holds at `offset` (the first-boot seed partition), whole, when its header is a
/// seed's.
pub fn read_seed_on_disk(
    io: &mut Box<dyn crate::hostdisk::BlockIo>,
    offset: u64,
    part_size: u64,
) -> Result<Vec<u8>> {
    let mut head = vec![0u8; crate::seed::HEADER];
    io.read_at(offset, &mut head)?;
    let n = crate::seed::seed_len(&head)
        .filter(|n| *n as u64 <= part_size)
        .ok_or_else(|| {
            Error::Verify(
                "the seed on the disk (there is none, or its header is not a seed's)".into(),
            )
        })?;
    let padded = n.div_ceil(SECTOR) * SECTOR;
    let mut all = vec![0u8; padded.max(crate::seed::HEADER)];
    io.read_at(offset, &mut all)?;
    all.truncate(n);
    Ok(all)
}
