//! The write guard for whole-disk boxes: the only code that can open a host disk for writing.
//!
//! A disk is eligible only if ALL of these hold (each failing rule is reported by `disks`):
//! - it is not the system or boot disk, and no volume of it is mounted at a system path;
//! - it is not an internal disk (the one exception: this computer's own SD card slot, see
//!   [`DiskInfo::is_builtin_sd_slot`]: SD bus, removable media, not the system disk); it is on an allowed external bus (USB, or an SD card reader)
//!   and the system reports it as removable or external; it is not read only;
//! - its size is within the box's bounds and the image fits;
//! - when the box says so (the CM4): its model string contains the mass-storage gadget's name
//!   (`RPi-MSD`) AND it was not there before the rpiboot step of this very run.
//!
//! Choosing: `--disk <id>` must equal the id the prompt showed, character for character. There is
//! no "first disk" default. Only the CM4's own run, which saw exactly one new gadget disk appear,
//! may leave `--disk` out; two candidates are refused.
//!
//! Writing: [`DiskWriter::open`] lists the disks again, requires the very same disk (id, size,
//! model, serial) and the rules again, unmounts its volumes, and for a box that requires a backup
//! requires a verified backup of THIS unit ([`BackupProof`]). Only then does it open the disk,
//! and every write checks its range. The person's acknowledgement is required too.

use crate::boxdef::{BoxDef, DiskDef};
use crate::device::WritePermit;
use crate::guard::Acknowledged;
use crate::hostdisk::{BlockIo, DiskInfo, HostDisks};
use crate::library::gate::StockProof;
use crate::writeledger::{WriteLedger, WriteRecord};
use crate::{Error, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Reason {
    /// Stable.
    pub code: &'static str,
    pub message: String,
}

fn r(code: &'static str, message: impl Into<String>) -> Reason {
    Reason {
        code,
        message: message.into(),
    }
}

/// What the rules need to know besides the disk itself.
#[derive(Debug, Clone)]
pub struct Ctx {
    /// The keys of the disks seen before the rpiboot step; `None` when no step ran.
    pub baseline: Option<Vec<String>>,
    /// The uncompressed size of the image to be written (0 when none is known yet).
    pub image_bytes: u64,
}

/// Why this disk is not eligible; an empty list means eligible.
pub fn evaluate(policy: &DiskDef, d: &DiskInfo, ctx: &Ctx) -> Vec<Reason> {
    let mut out = Vec::new();
    if d.system {
        out.push(r("system_disk", "this disk holds the running system"));
    }
    if d.has_system_mount() {
        out.push(r(
            "system_mount",
            "a volume of this disk is mounted at a system location",
        ));
    }
    if d.internal && !d.is_builtin_sd_slot() {
        out.push(r("internal", "the system calls this an internal disk"));
    }
    if !policy.buses.iter().any(|b| b == d.bus.name()) {
        out.push(r(
            "bus",
            format!(
                "it is on the {} bus; this box takes only {}",
                d.bus.name(),
                policy.buses.join(" or ")
            ),
        ));
    }
    if !d.removable {
        out.push(r(
            "not_removable",
            "the system does not report it as removable or external",
        ));
    }
    if d.read_only {
        // "A locked SD card?" is a hint for a real card; a mounted disk image is read only by nature.
        out.push(r(
            "read_only",
            if d.bus == crate::hostdisk::Bus::Virtual {
                "the disk is read only"
            } else {
                "the disk is read only (a locked SD card?)"
            },
        ));
    }
    if let Some(why) = &d.layout_risk {
        out.push(r("layout_risk", why.clone()));
    }
    if d.size_bytes < policy.min_bytes {
        out.push(r(
            "too_small",
            match policy.min_label_gb {
                // What a person reads: the size they have, the size that is needed, in the words of the box they bought it as.
                Some(label) => format!(
                    "this card or drive holds only {:.1} GB: it must be at least {label} GB",
                    d.size_bytes as f64 / 1e9
                ),
                None => format!(
                    "{} bytes is under this box's minimum of {}",
                    d.size_bytes, policy.min_bytes
                ),
            },
        ));
    }
    if d.size_bytes > policy.max_bytes {
        out.push(r(
            "too_large",
            format!(
                "{} bytes is over this box's maximum of {}",
                d.size_bytes, policy.max_bytes
            ),
        ));
    }
    if ctx.image_bytes > d.size_bytes {
        out.push(r(
            "image_too_big",
            format!("the image needs {} bytes", ctx.image_bytes),
        ));
    }
    if let Some(m) = &policy.model_contains {
        // `|` separates the names one gadget may report: Raspberry Pi's mass-storage gadget says
        // "RPi-MSD" on Linux, and on macOS its media name is the module's block device ("mmcblk0 Media",
        // seen on a real CM4 ASIAIR Plus, 2026-12-28).
        let model = d.model.to_ascii_lowercase();
        if !m
            .split('|')
            .any(|alt| !alt.is_empty() && model.contains(&alt.to_ascii_lowercase()))
        {
            out.push(r(
                "wrong_model",
                format!("it does not identify as {}", m.replace('|', " or ")),
            ));
        }
    }
    if policy.fresh_after_rpiboot {
        match &ctx.baseline {
            None => out.push(r("no_rpiboot_step", "no rpiboot step ran in this command, so this disk cannot be told from one that was already there")),
            Some(before) => {
                let same_key = before.iter().any(|k| *k == d.key());
                let same_unit = !d.serial.is_empty() && before.iter().any(|k| k.ends_with(&format!("|{}|{}|{}", d.size_bytes, d.model, d.serial)));
                if same_key || same_unit {
                    out.push(r("not_new", "this disk was already there before the rpiboot step of this run"));
                }
            }
        }
    }
    out
}

/// A disk that passed every rule for one box, one policy and one run. Only [`select`] makes one.
#[derive(Debug, Clone)]
pub struct EligibleDisk {
    info: DiskInfo,
    policy: DiskDef,
    ctx: Ctx,
}

impl EligibleDisk {
    pub fn info(&self) -> &DiskInfo {
        &self.info
    }
}

/// The policy in force: the box's, unless a simulated disk set asks for smaller sizes.
pub fn policy_for(hosts: &dyn HostDisks, b: &BoxDef) -> Result<DiskDef> {
    let mut p = b
        .disk
        .clone()
        .ok_or_else(|| Error::Unsupported(format!("{} has no disk policy", b.name)))?;
    if let Some((min, max)) = hosts.size_bounds_override() {
        p.min_bytes = min;
        p.max_bytes = max;
    }
    Ok(p)
}

/// Every disk with the reasons it is refused (an empty list: eligible).
pub fn candidates(policy: &DiskDef, disks: &[DiskInfo], ctx: &Ctx) -> Vec<(DiskInfo, Vec<Reason>)> {
    disks
        .iter()
        .map(|d| (d.clone(), evaluate(policy, d, ctx)))
        .collect()
}

/// Chooses the disk. `requested` is the person's `--disk`, compared exactly.
pub fn select(
    policy: &DiskDef,
    disks: &[DiskInfo],
    ctx: &Ctx,
    requested: Option<&str>,
) -> Result<EligibleDisk> {
    let make = |d: &DiskInfo| EligibleDisk {
        info: d.clone(),
        policy: policy.clone(),
        ctx: ctx.clone(),
    };
    match requested {
        Some(id) => {
            let d = disks.iter().find(|d| d.id == id).ok_or_else(|| {
                Error::NoDisk(format!(
                    "there is no disk with exactly the id {id:?}; `disks` lists them"
                ))
            })?;
            let why = evaluate(policy, d, ctx);
            if !why.is_empty() {
                return Err(Error::Refused(format!(
                    "{id} is not eligible: {}",
                    why.iter()
                        .map(|x| x.message.as_str())
                        .collect::<Vec<_>>()
                        .join("; ")
                )));
            }
            Ok(make(d))
        }
        None if policy.fresh_after_rpiboot => {
            let ok: Vec<&DiskInfo> = disks
                .iter()
                .filter(|d| evaluate(policy, d, ctx).is_empty())
                .collect();
            match ok.len() {
                0 => Err(Error::NoDisk(
                    "no disk appeared that identifies as the module after the rpiboot step".into(),
                )),
                1 => Ok(make(ok[0])),
                _ => Err(Error::Refused(format!(
                    "{} disks qualify ({}); name the right one with --disk",
                    ok.len(),
                    ok.iter()
                        .map(|d| d.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ))),
            }
        }
        None => Err(Error::Refused(
            "--disk <id> is required: this tool never picks a disk for you (see `disks`)".into(),
        )),
    }
}

/// The unit's identity for backups: a hash of what a disk reports and of its first two sectors
/// (the MBR or protective MBR and the GPT header). It changes when the disk is written, which is
/// why a backup is of "the unit as it was before this flash".
pub fn identity(info: &DiskInfo, first_sectors: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(b"skyctl-imager disk identity v1\0");
    h.update(info.size_bytes.to_le_bytes());
    h.update(info.model.as_bytes());
    h.update([0]);
    h.update(info.serial.as_bytes());
    h.update([0]);
    h.update(first_sectors);
    hex::encode(&h.finalize()[..16])
}

/// Reads a disk's identity.
pub fn read_identity(io: &mut dyn BlockIo, info: &DiskInfo) -> Result<String> {
    let mut head = vec![0u8; 1024];
    io.read_at(0, &mut head)?;
    Ok(identity(info, &head))
}

/// Proof that a full backup was made, verified against its checksums, and is of the unit that
/// will be written. Only `wholedisk::verify_backup` makes one.
#[derive(Debug, Clone)]
pub struct BackupProof {
    pub(crate) identity: String,
    pub(crate) box_id: String,
}

/// What lets a CM4 flash through: the old sector rule (a backup of this unit as it is now, or one
/// this tool's own earlier write explains), or a [`StockProof`] from the library.
pub enum Gate<'a> {
    None,
    Sector {
        proof: Option<&'a BackupProof>,
        ledger: Option<&'a WriteLedger>,
    },
    Stock(&'a StockProof),
}

impl BackupProof {
    pub fn identity(&self) -> &str {
        &self.identity
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// Write a new system. For a box that requires a backup: a verified backup of this unit.
    Flash,
    /// Write a backup back: the backup is the source, nothing more is required.
    Restore,
}

/// Opens an eligible disk for READING (a backup): the same disk, the same rules, again, then its
/// volumes are unmounted so what is read does not change under us.
pub fn open_for_backup(
    hosts: &mut dyn HostDisks,
    disk: &EligibleDisk,
) -> Result<(DiskInfo, Box<dyn BlockIo>)> {
    let cur = recheck(hosts, disk)?;
    hosts.expect(&cur);
    let opened = (|| {
        hosts.unmount(&cur.id)?;
        ensure_unmounted(hosts, &cur)?;
        let io = hosts.open_read(&cur.id)?;
        if io.size() != cur.size_bytes {
            return Err(Error::Refused(
                "the opened disk is not the size that was listed".into(),
            ));
        }
        Ok(io)
    })();
    match opened {
        Ok(io) => Ok((cur, io)),
        Err(e) => {
            hosts.release(&cur.id);
            Err(e)
        }
    }
}

/// Opens an eligible disk for READING to compare it with a bundle (`verify`): the same checks as
/// for a backup. Nothing is written and no acknowledgement is needed.
pub fn open_for_verify(
    hosts: &mut dyn HostDisks,
    disk: &EligibleDisk,
) -> Result<(DiskInfo, Box<dyn BlockIo>)> {
    open_for_backup(hosts, disk)
}

/// Right before the raw device is opened: nothing of the disk may be mounted (a program such as
/// Spotlight can mount a volume again between the unmount and now).
fn ensure_unmounted(hosts: &mut dyn HostDisks, confirmed: &DiskInfo) -> Result<()> {
    let id = confirmed.id.as_str();
    let now = hosts.list()?;
    match now.iter().find(|d| d.id == id) {
        // The listing after the unmount must be of the very disk the guard confirmed.
        Some(d) if d.key() != confirmed.key() => Err(Error::Refused(format!(
            "{id} is not the disk that was chosen any more (its size, model or serial changed while its volumes were being unmounted); nothing was opened or written"
        ))),
        Some(d) if !d.mounts.is_empty() => Err(Error::Refused(format!(
            "{id} still has a volume mounted ({}); nothing was opened or written",
            d.mounts
                .iter()
                .map(|m| m.mount_point.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))),
        Some(_) => Ok(()),
        None => Err(Error::NoDisk(format!("{id} is no longer there"))),
    }
}

fn recheck(hosts: &mut dyn HostDisks, disk: &EligibleDisk) -> Result<DiskInfo> {
    let now = hosts.list()?;
    let cur = now
        .iter()
        .find(|d| d.id == disk.info.id)
        .ok_or_else(|| Error::NoDisk(format!("{} is no longer there", disk.info.id)))?;
    if cur.key() != disk.info.key() {
        return Err(Error::Refused(format!(
            "{} is not the disk that was chosen any more (its size, model or serial changed)",
            disk.info.id
        )));
    }
    let why = evaluate(&disk.policy, cur, &disk.ctx);
    if !why.is_empty() {
        return Err(Error::Refused(format!(
            "{} is no longer eligible: {}",
            cur.id, why[0].message
        )));
    }
    Ok(cur.clone())
}

pub struct DiskWriter {
    io: Box<dyn BlockIo>,
    info: DiskInfo,
    written: u64,
    /// The backup's proof was accepted because this tool's own earlier write explains why the
    /// disk's identity is not the backup's any more.
    via_record: Option<WriteRecord>,
}

impl DiskWriter {
    pub fn open(
        hosts: &mut dyn HostDisks,
        disk: &EligibleDisk,
        b: &BoxDef,
        ack: &Acknowledged,
        purpose: Purpose,
        proof: Option<&BackupProof>,
        ledger: Option<&WriteLedger>,
    ) -> Result<DiskWriter> {
        DiskWriter::open_gated(hosts, disk, b, ack, purpose, Gate::Sector { proof, ledger })
    }

    pub fn open_gated(
        hosts: &mut dyn HostDisks,
        disk: &EligibleDisk,
        b: &BoxDef,
        ack: &Acknowledged,
        purpose: Purpose,
        gate: Gate,
    ) -> Result<DiskWriter> {
        let (proof, ledger, stock) = match gate {
            Gate::None => (None, None, None),
            Gate::Sector { proof, ledger } => (proof, ledger, None),
            Gate::Stock(s) => (None, None, Some(s)),
        };
        if !ack.is_for(b) {
            return Err(Error::AckRequired(
                "the acknowledgement was given for another box".into(),
            ));
        }
        // The same disk, again, and the rules again, as the system sees it now.
        let cur = &recheck(hosts, disk)?;
        let mut via_record = None;
        // A backup of THIS unit, for the boxes that need one.
        if let Some(s) = stock {
            // The library's gate: the board's factory system is safe (or the person waived it).
            // What the disk holds now is not part of it.
            if s.box_id != b.id {
                return Err(Error::BackupRequired("the proof is for another box".into()));
            }
        } else if b.requires_backup && purpose == Purpose::Flash {
            let p = proof.ok_or_else(|| Error::BackupRequired(format!("{} needs a full, verified backup of this unit before it is written: run `backup` first and give it with --backup", b.name)))?;
            if p.box_id != b.id {
                return Err(Error::BackupRequired("the backup is of another box".into()));
            }
            let mut rd = hosts.open_read(&cur.id)?;
            let id = read_identity(rd.as_mut(), cur)?;
            if id != p.identity {
                // Our own earlier write changed the first sectors: the record says this very
                // identity was written by us over this very backup.
                via_record = ledger.and_then(|l| l.covers(&b.id, &p.identity, &id));
                if via_record.is_none() {
                    return Err(Error::BackupRequired("the backup is not of this unit as it is now (another unit, or this one was written since): make a new backup".into()));
                }
            }
        }
        hosts.expect(cur);
        let opened = (|| {
            hosts.unmount(&cur.id)?;
            ensure_unmounted(hosts, cur)?;
            let io = hosts.open_write(&WritePermit { _sealed: () }, &cur.id)?;
            if io.size() != cur.size_bytes {
                return Err(Error::Refused(
                    "the opened disk is not the size that was listed".into(),
                ));
            }
            Ok(io)
        })();
        let io = match opened {
            Ok(io) => io,
            Err(e) => {
                hosts.release(&cur.id);
                return Err(e);
            }
        };
        Ok(DiskWriter {
            io,
            info: cur.clone(),
            written: 0,
            via_record,
        })
    }

    pub fn info(&self) -> &DiskInfo {
        &self.info
    }

    /// Set when the proof was accepted through the record of this tool's own earlier write.
    pub fn accepted_by_record(&self) -> Option<&WriteRecord> {
        self.via_record.as_ref()
    }

    pub fn size(&self) -> u64 {
        self.io.size()
    }

    pub fn bytes_written(&self) -> u64 {
        self.written
    }

    pub fn write(&mut self, offset: u64, data: &[u8]) -> Result<()> {
        if data.is_empty()
            || offset
                .checked_add(data.len() as u64)
                .is_none_or(|e| e > self.io.size())
        {
            return Err(Error::Refused(
                "the write would run past the end of the disk".into(),
            ));
        }
        self.io
            .write_at(&WritePermit { _sealed: () }, offset, data)?;
        self.written += data.len() as u64;
        Ok(())
    }

    pub fn read(&mut self, offset: u64, buf: &mut [u8]) -> Result<()> {
        self.io.read_at(offset, buf)
    }

    pub fn flush(&mut self) -> Result<()> {
        self.io.flush()
    }
}
