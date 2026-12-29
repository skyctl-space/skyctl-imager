//! Rescue: bring back the boot chain of a box whose eMMC start is corrupted, through the SoC's
//! Maskrom mode (Rockchip's documented USB recovery mode).
//!
//! **This is the one place in the tool that writes below the write floor.** The rules:
//!
//! - It runs only when the box is **already in Maskrom** ([`wait_for_maskrom`], [`run`]). It never
//!   puts a box into Maskrom (that needs the case opened and the eMMC shorted, which the person
//!   does; the CLI only prints the steps), and `flash` never calls anything here.
//! - It needs **this unit's own fingerprint**: the first 32 MiB saved before its first flash
//!   (`fingerprint.rs`). [`verify_fingerprint`] checks its SHA-256, that its manifest marks the
//!   loader area (sectors 0 to 0x3FFF), `uboot` and `misc` complete and exactly where the box
//!   definition says, and that its GPT parses and matches the definition's fixed layout. A
//!   missing or partial fingerprint stops with [`Error::ZwoNeeded`]: there is nothing else to
//!   write back, and this tool never writes ZWO's files from anywhere but the unit's own copy.
//! - It loads Rockchip's pinned loader into RAM ([`crate::loader`]), waits for the box to come
//!   back in Loader mode, and checks the unit: the same size, and if its GPT is readable, the
//!   very GPT of the fingerprint ([`Error::WrongUnit`] otherwise, before any write).
//! - It writes back **only** those three regions, from the fingerprint's own bytes, reads them
//!   back and compares, then resets. There is no raw LBA, no file and no other partition in
//!   this path: [`RescueRegion`] can only come out of a [`VerifiedFingerprint`], and
//!   [`RescueWriter`] (the only code holding a write permit below the floor) is private.
//!
//! A power cut or a pulled cable during the writes leaves the box in Maskrom (the SoC's mask ROM
//! cannot be damaged): run `rescue` again, the writes are idempotent.

use crate::boxdef::BoxDef;
use crate::device::{Device, Found, Transport, UsbMode, WritePermit};
use crate::fingerprint::{self, DATA_FILE, Fingerprint};
use crate::gpt::{Gpt, SECTOR};
use crate::guard;
use crate::loader::LoaderImage;
use crate::util::CHUNK;
use crate::{Error, PartProgress, Progress, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The acknowledgements `rescue` needs (ids and texts), all of them, every time.
pub const ACKS: &[(&str, &str)] = &[
    (
        "rescue_writes_boot_chain",
        "This writes the start-up area, the boot loader and the boot flags of THIS box (sectors 0 to 0x7FFF) back from the fingerprint you took of it. A wrong or old fingerprint can leave the box in a state that we know of no other way to repair.",
    ),
    (
        "rescue_needs_case_open",
        "Maskrom mode needs the case opened and the eMMC shorted; this tool does not do that for you and cannot check that you did it safely.",
    ),
    (
        "rescue_nothing_else",
        "Nothing else is written: not the system, not your settings, not the pictures. After it, put the box in download mode with its reset button and use `flash`.",
    ),
];
pub const ACK_FLAG: &str = "--i-understand-rescue";

/// Proof that the person accepted [`ACKS`]. Only [`RescueAck::new`] makes one.
#[derive(Debug, Clone)]
pub struct RescueAck(());

impl RescueAck {
    pub fn new(accepted: bool) -> Result<RescueAck> {
        if accepted {
            Ok(RescueAck(()))
        } else {
            Err(Error::AckRequired(format!(
                "give {ACK_FLAG} to accept the above"
            )))
        }
    }
}

/// One of the three regions rescue may write: its place on the unit and the bytes the unit's own
/// fingerprint holds for it. Private fields: only [`verify_fingerprint`] makes them.
#[derive(Debug, Clone)]
pub struct RescueRegion {
    name: String,
    first_lba: u64,
    sectors: u64,
    data: Vec<u8>,
}

impl RescueRegion {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn first_lba(&self) -> u64 {
        self.first_lba
    }
    pub fn sectors(&self) -> u64 {
        self.sectors
    }
    pub fn sha256(&self) -> String {
        hex::encode(Sha256::digest(&self.data))
    }
}

/// A fingerprint that passed every check rescue makes before it connects to anything.
#[derive(Debug, Clone)]
pub struct VerifiedFingerprint {
    folder: PathBuf,
    fp: Fingerprint,
    gpt: Gpt,
    /// In the order they are written: `uboot`, `misc`, then the loader area.
    regions: Vec<RescueRegion>,
}

impl VerifiedFingerprint {
    pub fn folder(&self) -> &Path {
        &self.folder
    }
    pub fn fingerprint(&self) -> &Fingerprint {
        &self.fp
    }
    pub fn regions(&self) -> &[RescueRegion] {
        &self.regions
    }
    pub fn gpt(&self) -> &Gpt {
        &self.gpt
    }
}

/// Checks the fingerprint folder for a rescue of `b`. Reads files only. `simulated` says whether
/// this run is against the simulated box: a simulated fingerprint is never used on a real one,
/// nor a real one on the simulator.
pub fn verify_fingerprint(
    b: &'static BoxDef,
    folder: &Path,
    simulated: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<VerifiedFingerprint> {
    if !folder.join(fingerprint::MANIFEST).exists() {
        return Err(Error::ZwoNeeded(format!(
            "there is no fingerprint in {}. Without this unit's own copy of its start there is nothing to write back.",
            folder.display()
        )));
    }
    let fp = fingerprint::verify(folder, cancel)?;
    if fp.box_id != b.id {
        return Err(Error::FingerprintBad(format!(
            "this fingerprint is for {}, not {}",
            fp.box_name, b.name
        )));
    }
    if fp.simulated != simulated {
        return Err(Error::Refused(
            if fp.simulated {
                "this fingerprint came from the simulated box and is never used on a real one"
            } else {
                "this fingerprint came from a real box and is never used with the simulator"
            }
            .into(),
        ));
    }
    // The three regions, exactly as the definition places them, each whole in the copy.
    let layout = b.layout();
    let mut wanted: Vec<(String, u64, u64)> = layout
        .fixed
        .iter()
        .filter(|f| f.name != layout.kernel_partition)
        .filter_map(|f| f.sectors.map(|s| (f.name.clone(), f.start, s)))
        .collect();
    wanted.push((
        layout.startup_area.name.clone(),
        layout.startup_area.start,
        layout.startup_area.sectors,
    ));
    let floor = layout.write_floor_lba;
    let mut data = std::fs::File::open(folder.join(DATA_FILE))
        .map_err(|e| Error::FingerprintBad(format!("{DATA_FILE}: {e}")))?;
    let mut regions = Vec::new();
    for (name, start, sectors) in wanted {
        let r = fp.regions.iter().find(|r| r.name == name);
        let whole = r.is_some_and(|r| {
            r.complete
                && r.first_lba == start
                && r.sectors == sectors
                && r.copied_sectors == sectors
        });
        if !whole || start + sectors > fp.sectors || start + sectors > floor {
            return Err(Error::ZwoNeeded(format!(
                "the fingerprint does not hold the whole {name} of this unit (it is missing or partial). Nothing can be written back from it."
            )));
        }
        let mut bytes = vec![0u8; sectors as usize * SECTOR];
        data.seek(SeekFrom::Start(start * SECTOR as u64))?;
        data.read_exact(&mut bytes)
            .map_err(|e| Error::FingerprintBad(format!("{DATA_FILE}: {e}")))?;
        regions.push(RescueRegion {
            name,
            first_lba: start,
            sectors,
            data: bytes,
        });
    }
    // The three regions together are everything below the floor, and nothing else: no overlap,
    // none at or above it.
    regions.sort_by_key(|r| r.first_lba);
    if regions.iter().any(|r| r.first_lba + r.sectors > floor)
        || regions
            .windows(2)
            .any(|w| w[0].first_lba + w[0].sectors > w[1].first_lba)
    {
        return Err(Error::Layout(
            "the box definition's regions overlap or reach the write floor".into(),
        ));
    }
    // The order they are written in: boot loader and flags first, the loader area (the very
    // start of the disk, with the partition table) last.
    regions.sort_by_key(|r| {
        if r.first_lba == 0 {
            u64::MAX
        } else {
            r.first_lba
        }
    });

    // The fingerprint's own GPT, from its own bytes, must parse and match the fixed layout.
    let mut gpt_file = std::fs::File::open(folder.join(DATA_FILE))?;
    let gpt = Gpt::read(&mut |lba, buf| {
        gpt_file.seek(SeekFrom::Start(lba * SECTOR as u64))?;
        gpt_file.read_exact(buf).map_err(Error::Io)
    })
    .map_err(|e| {
        Error::FingerprintBad(format!(
            "the partition table in the fingerprint does not parse: {e}"
        ))
    })?;
    guard::check_layout(b, &gpt, u64::MAX).map_err(|e| {
        Error::FingerprintBad(format!(
            "the partition table in the fingerprint does not match the box definition: {e}"
        ))
    })?;
    Ok(VerifiedFingerprint {
        folder: folder.to_path_buf(),
        fp,
        gpt,
        regions,
    })
}

/// Waits for a box in Maskrom mode. `on_absent` is called once if nothing is there at first
/// (the CLI prints the guided steps then). A box in Loader mode stops at once: it needs no rescue.
pub fn wait_for_maskrom(
    t: &mut dyn Transport,
    wait: Duration,
    on_absent: &mut dyn FnMut(),
) -> Result<Found> {
    let deadline = Instant::now() + wait;
    let mut told = false;
    loop {
        let found = t.scan()?;
        if let Some(f) = found.iter().find(|f| f.mode == UsbMode::Maskrom) {
            return Ok(f.clone());
        }
        if found.iter().any(|f| f.mode == UsbMode::Loader) {
            return Err(Error::NotMaskrom("the box is in download mode, so its boot chain works. Nothing to rescue: use `flash`.".into()));
        }
        if !told {
            on_absent();
            told = true;
        }
        if Instant::now() >= deadline {
            return Err(Error::NoBox(format!(
                "nothing in Maskrom mode after {} s",
                wait.as_secs()
            )));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

pub struct RescueJob<'a> {
    pub boxdef: &'static BoxDef,
    pub fingerprint: &'a VerifiedFingerprint,
    pub ack: &'a RescueAck,
    pub loader: &'a LoaderImage,
    /// How long to wait for the box to come back in Loader mode after the loader is sent.
    pub loader_wait: Duration,
    pub cancel: &'a dyn Fn() -> bool,
    pub on_event: &'a mut dyn FnMut(RescueEvent),
}

pub enum RescueEvent<'a> {
    /// A short notice: (code, text).
    Notice(&'a str, &'a str),
    Progress(&'a Progress),
}

#[derive(Debug, Clone, Serialize)]
pub struct RescueReport {
    pub loader_sha256: String,
    /// Whether the box's own GPT could be read after the loader started (and matched).
    pub gpt_was_readable: bool,
    pub written_bytes: u64,
    pub read_back_bytes: u64,
    pub regions: Vec<RegionReport>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RegionReport {
    pub name: String,
    pub first_lba: u64,
    pub sectors: u64,
    pub sha256: String,
}

/// Runs the rescue on a box that is in Maskrom mode now. Nothing is sent to the box before the
/// fingerprint, the acknowledgement and the loader have been checked.
pub fn run(t: &mut dyn Transport, job: RescueJob) -> Result<RescueReport> {
    let b = job.boxdef;
    let _acknowledged: &RescueAck = job.ack;
    if job.fingerprint.fp.box_id != b.id {
        return Err(Error::FingerprintBad(
            "the fingerprint is for another box".into(),
        ));
    }
    if !job.loader.is_pinned() && !t.is_simulated() {
        return Err(Error::Refused(
            "only Rockchip's pinned loader (checked by its SHA-256) is sent to a real box".into(),
        ));
    }
    if job.loader.is_synthetic() && !t.is_simulated() {
        return Err(Error::Refused(
            "the synthetic loader is for the simulator only".into(),
        ));
    }

    // 1. Maskrom only.
    let found = {
        let f = t.scan()?;
        match f.iter().find(|x| x.mode == UsbMode::Maskrom) {
            Some(x) => x.clone(),
            None if f.iter().any(|x| x.mode == UsbMode::Loader) => return Err(Error::NotMaskrom("the box is in download mode, so its boot chain works. Nothing to rescue: use `flash`.".into())),
            None => return Err(Error::NoBox("no box in Maskrom mode".into())),
        }
    };

    // 2. The loader into RAM.
    (job.on_event)(RescueEvent::Notice(
        "loader_download",
        "Sending Rockchip's loader to the box's RAM (nothing is written to the eMMC yet).",
    ));
    {
        let mut m = t.open_maskrom(&found.id)?;
        m.download_loader(job.loader)?;
    }
    let mut dev = wait_for_loader(t, job.loader_wait, job.cancel)?;

    // 3. Is this the unit? Everything below happens before the first write.
    let fp = job.fingerprint;
    let capacity = dev.capacity_sectors()?;
    if crate::identity(&fp.gpt.disk_guid, capacity) != fp.fp.identity {
        return Err(Error::WrongUnit("the box's eMMC has a different size than the unit the fingerprint was taken from. Nothing was written.".into()));
    }
    guard::check_layout(b, &fp.gpt, capacity)
        .map_err(|e| Error::WrongUnit(format!("the fingerprint does not fit this box: {e}")))?;
    let gpt_was_readable = match crate::read_gpt(dev.as_mut()) {
        Ok(g) => {
            if !same_gpt(&g, &fp.gpt) {
                return Err(Error::WrongUnit("the box's own partition table is not the one in the fingerprint: this is another unit. Nothing was written.".into()));
            }
            true
        }
        Err(Error::Gpt(why)) => {
            (job.on_event)(RescueEvent::Notice(
                "gpt_unreadable",
                &format!(
                    "The box's own partition table cannot be read ({why}); it is expected to be part of the damage. Its size matches the fingerprint's."
                ),
            ));
            false
        }
        Err(e) => return Err(e),
    };

    // 4. Write the three regions, read them back, compare.
    let regions = fp.regions();
    let total: u64 = regions.iter().map(|r| r.data.len() as u64).sum();
    let mut pr = Progress {
        phase: "rescue_write".into(),
        parts: regions
            .iter()
            .map(|r| PartProgress {
                name: r.name.clone(),
                label: region_label(b, &r.name),
                note: "rescue".into(),
                bytes: r.data.len() as u64,
                done: 0,
                state: "next".into(),
            })
            .collect(),
        done_bytes: 0,
        total_bytes: total * 2,
        bytes_per_sec: 0.0,
    };
    let started = Instant::now();
    let mut w = RescueWriter {
        dev: dev.as_mut(),
        floor: b.layout().write_floor_lba,
    };
    for (i, r) in regions.iter().enumerate() {
        pr.parts[i].state = "writing".into();
        (job.on_event)(RescueEvent::Progress(&pr));
        w.write_region(r, job.cancel, &mut |n| {
            pr.parts[i].done += n;
            pr.done_bytes += n;
            pr.bytes_per_sec = pr.done_bytes as f64 / started.elapsed().as_secs_f64().max(0.001);
            (job.on_event)(RescueEvent::Progress(&pr));
        })?;
        pr.parts[i].state = "written".into();
    }
    pr.phase = "rescue_verify".into();
    for p in pr.parts.iter_mut() {
        p.done = 0;
        p.state = "checking".into();
    }
    let mut read_back = 0u64;
    for (i, r) in regions.iter().enumerate() {
        let mut off = 0usize;
        let mut buf = vec![0u8; CHUNK];
        while off < r.data.len() {
            if (job.cancel)() {
                return Err(Error::Cancelled);
            }
            let n = (r.data.len() - off).min(CHUNK);
            dev.read(r.first_lba + (off / SECTOR) as u64, &mut buf[..n])?;
            if buf[..n] != r.data[off..off + n] {
                return Err(Error::Verify(format!(
                    "{} ({})",
                    region_label(b, &r.name),
                    r.name
                )));
            }
            off += n;
            read_back += n as u64;
            pr.parts[i].done += n as u64;
            pr.done_bytes += n as u64;
            (job.on_event)(RescueEvent::Progress(&pr));
        }
        pr.parts[i].state = "checked".into();
    }
    // The partition table the box now holds must be the fingerprint's.
    match crate::read_gpt(dev.as_mut()) {
        Ok(g) if same_gpt(&g, &fp.gpt) => {}
        _ => return Err(Error::Verify("the partition table after the write".into())),
    }
    pr.phase = "done".into();
    (job.on_event)(RescueEvent::Progress(&pr));

    // 5. Reset.
    dev.reset()?;
    Ok(RescueReport {
        loader_sha256: job.loader.sha256().to_string(),
        gpt_was_readable,
        written_bytes: total,
        read_back_bytes: read_back,
        regions: regions
            .iter()
            .map(|r| RegionReport {
                name: r.name.clone(),
                first_lba: r.first_lba,
                sectors: r.sectors,
                sha256: r.sha256(),
            })
            .collect(),
    })
}

fn region_label(b: &BoxDef, name: &str) -> String {
    b.label(name)
}

fn same_gpt(a: &Gpt, b: &Gpt) -> bool {
    let key = |g: &Gpt| {
        let mut v: Vec<_> = g
            .partitions
            .iter()
            .map(|p| (p.name.clone(), p.first_lba, p.last_lba))
            .collect();
        v.sort();
        (g.disk_guid, v)
    };
    key(a) == key(b)
}

fn wait_for_loader(
    t: &mut dyn Transport,
    wait: Duration,
    cancel: &dyn Fn() -> bool,
) -> Result<Box<dyn Device>> {
    let deadline = Instant::now() + wait;
    loop {
        if cancel() {
            return Err(Error::Cancelled);
        }
        if let Some(f) = t.scan()?.into_iter().find(|f| f.mode == UsbMode::Loader) {
            return t.open(&f.id);
        }
        if Instant::now() >= deadline {
            return Err(Error::Usb("the box did not come back in Loader mode after the loader was sent. It is still in Maskrom and nothing was written: power it again and run `rescue` again.".into()));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The only code that holds a write permit for sectors below the write floor. Private: nothing
/// outside this file can make one, and it writes only [`RescueRegion`]s, which only a
/// [`VerifiedFingerprint`] holds.
struct RescueWriter<'d> {
    dev: &'d mut dyn Device,
    floor: u64,
}

impl RescueWriter<'_> {
    fn write_region(
        &mut self,
        r: &RescueRegion,
        cancel: &dyn Fn() -> bool,
        tick: &mut dyn FnMut(u64),
    ) -> Result<()> {
        // Belt and braces: the region must be one of the three, inside [0, floor).
        if !matches!(r.name.as_str(), "loader" | "uboot" | "misc")
            || r.first_lba + r.sectors > self.floor
            || r.data.len() as u64 != r.sectors * SECTOR as u64
        {
            return Err(Error::Refused(format!("rescue may not write {}", r.name)));
        }
        let mut off = 0usize;
        while off < r.data.len() {
            if cancel() {
                return Err(Error::Cancelled);
            }
            let n = (r.data.len() - off).min(CHUNK);
            self.dev.write(
                &WritePermit { _sealed: () },
                r.first_lba + (off / SECTOR) as u64,
                &r.data[off..off + n],
            )?;
            off += n;
            tick(n as u64);
        }
        Ok(())
    }
}
