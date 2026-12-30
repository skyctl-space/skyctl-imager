//! Does a backup of a box's stock system look like that box's stock system?
//!
//! A flash that needs a backup (the CM4) relies on it as the way back, so before it does, the
//! backup is read as a disk: the partition table must be sane, the boot partition must be a FAT
//! volume with the files the box's definition lists, the root partition an ext4 volume with its
//! directories, and nothing may start blank. The expectations are data (`backup_expect` in
//! `boxes.json`), loose on purpose: a different release of the stock system passes when it is
//! plausible. This module reads, never writes, and never reports a file's content: only names,
//! sizes and SHA-256 sums.

use crate::backupfmt::{BackupImage, PartsImage};
use crate::boxdef::{BackupExpect, BoxDef, FirmwareDef};
use crate::image::{Cached, ReadAt, ZstdImage};
use crate::parttab::{self, Part};
use crate::wholedisk::BackupRecord;
use crate::{Error, Result, ext4, fat};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::Path;

const SECTOR: u64 = 512;
const SAMPLE: usize = 4096;

/// The id of the check that says which box a backup is of (`boxident.rs`).
pub const BOX_IDENTITY: &str = "box_identity";

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub id: &'static str,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PartInfo {
    pub number: u32,
    pub kind: String,
    pub first_lba: u64,
    pub sectors: u64,
    pub bytes: u64,
    /// `fat32`, `ext4`, `ext2/3`, `swap`, `extended`, `unknown`.
    pub filesystem: String,
    pub label: String,
    pub blank_start: bool,
    /// `boot` or `root` for the partitions the expectations found.
    pub role: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FirmwareResult {
    pub seed_name: String,
    pub path: String,
    pub found: bool,
    pub required: bool,
    pub size: u64,
    pub sha256: String,
    /// Why it was not taken, or what its absence means.
    pub note: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Inspection {
    pub table: String,
    pub disk_bytes: u64,
    pub partitions: Vec<PartInfo>,
    pub checks: Vec<Check>,
    pub firmware: Vec<FirmwareResult>,
    /// The firmware files found, `(seed_name, bytes)`, for the seed. Never serialised, never printed.
    #[serde(skip)]
    pub firmware_files: Vec<(String, Vec<u8>)>,
}

impl Inspection {
    pub fn ok(&self) -> bool {
        self.checks.iter().all(|c| c.ok)
    }

    /// The failed checks, in one sentence per check.
    pub fn failures(&self) -> Vec<String> {
        self.checks
            .iter()
            .filter(|c| !c.ok)
            .map(|c| format!("{}: {}", c.id, c.detail))
            .collect()
    }

    /// `Err(BackupUnexpected)` unless every check passed.
    pub fn require(&self) -> Result<()> {
        if self.ok() {
            Ok(())
        } else {
            Err(Error::BackupUnexpected(self.failures().join("; ")))
        }
    }
}

fn blank(b: &[u8]) -> bool {
    b.iter().all(|x| *x == 0) || b.iter().all(|x| *x == 0xFF)
}

fn pass(id: &'static str, detail: impl Into<String>) -> Check {
    Check {
        id,
        ok: true,
        detail: detail.into(),
    }
}
fn fail(id: &'static str, detail: impl Into<String>) -> Check {
    Check {
        id,
        ok: false,
        detail: detail.into(),
    }
}

fn list(v: &[String]) -> String {
    v.join(", ")
}

/// Opens a backup folder's image as a readable disk.
pub fn open_backup(folder: &Path, rec: &BackupRecord) -> Result<Cached<BackupImage>> {
    Ok(Cached::new(if rec.format >= 2 {
        BackupImage::Parts(PartsImage::open(folder, &rec.parts, rec.uncompressed_size)?)
    } else {
        BackupImage::One(ZstdImage::open(
            &folder.join(&rec.file),
            rec.uncompressed_size,
        )?)
    }))
}

/// Reads the backup in `folder` as a disk and checks it against `b`'s expectations. The
/// checksums are NOT checked here (`wholedisk::verify_backup` does that).
pub fn inspect_backup(folder: &Path, rec: &BackupRecord, b: &BoxDef) -> Result<Inspection> {
    let mut img = open_backup(folder, rec)?;
    inspect(&mut img, b)
}

/// Checks a disk image against a box's backup expectations.
pub fn inspect(r: &mut dyn ReadAt, b: &BoxDef) -> Result<Inspection> {
    let exp: &BackupExpect = b
        .backup_expect
        .as_ref()
        .ok_or_else(|| Error::Unsupported(format!("{} has no backup expectations", b.name)))?;
    let disk_bytes = r.size();
    let mut ins = Inspection {
        table: String::new(),
        disk_bytes,
        partitions: vec![],
        checks: vec![],
        firmware: vec![],
        firmware_files: vec![],
    };

    // The partition table.
    let table = match parttab::read(r) {
        Ok(t) => t,
        Err(Error::Gpt(m)) => {
            ins.checks.push(fail("partition_table", m));
            return Ok(ins);
        }
        Err(e) => return Err(e),
    };
    ins.table = table.kind.name().into();
    let real: Vec<&Part> = table.parts.iter().filter(|p| !p.container).collect();
    let mut problems = vec![];
    if !exp.partition_tables.iter().any(|t| t == table.kind.name()) {
        problems.push(format!(
            "it is a {} table; expected {}",
            table.kind.name().to_uppercase(),
            exp.partition_tables.join(" or ").to_uppercase()
        ));
    }
    if real.len() < exp.min_partitions {
        problems.push(format!(
            "{} partitions; expected at least {}",
            real.len(),
            exp.min_partitions
        ));
    }
    ins.checks.push(if problems.is_empty() {
        pass(
            "partition_table",
            format!(
                "{}, {} partitions",
                table.kind.name().to_uppercase(),
                real.len()
            ),
        )
    } else {
        fail("partition_table", problems.join("; "))
    });

    // Inside the disk, and not on top of each other.
    let sectors = disk_bytes / SECTOR;
    let outside: Vec<String> = table
        .parts
        .iter()
        .filter(|p| p.sectors == 0 || p.first_lba == 0 || p.end_lba() > sectors)
        .map(|p| format!("partition {}", p.number))
        .collect();
    ins.checks.push(if outside.is_empty() {
        pass(
            "partitions_in_disk",
            format!("all inside the disk's {sectors} sectors"),
        )
    } else {
        fail(
            "partitions_in_disk",
            format!("{} outside the disk or empty", list(&outside)),
        )
    });
    let mut sorted: Vec<&Part> = real.clone();
    sorted.sort_by_key(|p| p.first_lba);
    let mut overlaps: Vec<String> = sorted
        .windows(2)
        .filter(|w| w[1].first_lba < w[0].end_lba())
        .map(|w| format!("{} and {}", w[0].number, w[1].number))
        .collect();
    for p in table.parts.iter().filter(|p| p.logical) {
        if !table
            .parts
            .iter()
            .any(|c| c.container && p.first_lba >= c.first_lba && p.end_lba() <= c.end_lba())
        {
            overlaps.push(format!("{} is not inside the extended partition", p.number));
        }
    }
    ins.checks.push(if overlaps.is_empty() {
        pass("partitions_no_overlap", "none overlap")
    } else {
        fail(
            "partitions_no_overlap",
            format!("overlap: {}", list(&overlaps)),
        )
    });
    if !outside.is_empty() {
        // The content cannot be read where it is not.
        return Ok(describe(ins, &table.parts, vec![]));
    }

    // The first sector of the disk, then each partition's first 4 KiB, in order along the disk.
    let mut head = [0u8; SAMPLE];
    r.read_at(0, &mut head)?;
    let mut infos: Vec<PartInfo> = Vec::new();
    for p in &sorted {
        let mut s = vec![0u8; ((p.sectors * SECTOR) as usize).min(SAMPLE)];
        r.read_at(p.first_lba * SECTOR, &mut s)?;
        let (fs, label) = sniff(&s);
        infos.push(PartInfo {
            number: p.number,
            kind: p.kind.clone(),
            first_lba: p.first_lba,
            sectors: p.sectors,
            bytes: p.sectors * SECTOR,
            filesystem: fs.into(),
            label,
            blank_start: blank(&s),
            role: None,
        });
    }
    let blanks: Vec<String> = infos
        .iter()
        .filter(|i| i.blank_start)
        .map(|i| format!("partition {}", i.number))
        .collect();
    ins.checks.push(if !blank(&head) && blanks.is_empty() {
        pass(
            "not_blank",
            "the start of the disk and of every partition holds data",
        )
    } else if blank(&head) {
        fail(
            "not_blank",
            "the start of the disk is all zeros or all 0xFF",
        )
    } else {
        fail(
            "not_blank",
            format!(
                "{} start{} all zeros or all 0xFF",
                list(&blanks),
                if blanks.len() == 1 { "s" } else { "" }
            ),
        )
    });

    // The boot partition: the first one of the expected file system.
    let boot_fs = exp.boot.filesystem.as_str();
    match infos.iter().position(|i| i.filesystem == boot_fs) {
        None => ins.checks.push(fail(
            "boot_partition",
            format!("no {} partition", boot_fs.to_uppercase()),
        )),
        Some(k) => {
            let first = infos[k].first_lba;
            let fs = fat::Fat32::open(r, first * SECTOR)?;
            let names: Vec<String> = fs
                .list_root(r)?
                .into_iter()
                .map(|e| e.name.to_lowercase())
                .collect();
            let missing: Vec<&str> = exp
                .boot
                .files
                .iter()
                .filter(|f| !names.contains(&f.to_lowercase()))
                .map(|s| s.as_str())
                .collect();
            ins.checks.push(if missing.is_empty() {
                infos[k].role = Some("boot");
                pass(
                    "boot_partition",
                    format!(
                        "partition {} is FAT32 with {}",
                        infos[k].number,
                        list(&exp.boot.files)
                    ),
                )
            } else {
                fail(
                    "boot_partition",
                    format!(
                        "partition {} is FAT32 but has no {}",
                        infos[k].number,
                        missing.join(", ")
                    ),
                )
            });
        }
    }

    // The root partition: the first ext volume that holds the directories.
    let mut root: Option<(usize, ext4::Ext4)> = None;
    let mut why_not = vec![];
    #[allow(clippy::needless_range_loop)]
    for k in 0..infos.len() {
        if !infos[k].filesystem.starts_with("ext") {
            continue;
        }
        let fs = match ext4::Ext4::open(r, infos[k].first_lba * SECTOR) {
            Ok(f) => f,
            Err(Error::ImageBad(m) | Error::Unsupported(m)) => {
                why_not.push(format!("partition {}: {m}", infos[k].number));
                continue;
            }
            Err(e) => return Err(e),
        };
        let mut missing = vec![];
        for d in &exp.root.dirs {
            match fs.lookup(r, d) {
                Ok(Some(n)) if n.is_dir() => {}
                Ok(_) => missing.push(d.as_str()),
                Err(Error::ImageBad(m)) => {
                    why_not.push(format!("partition {}: {m}", infos[k].number));
                    missing.push(d.as_str());
                }
                Err(e) => return Err(e),
            }
        }
        for f in &exp.root.files {
            if !matches!(fs.lookup(r, f), Ok(Some(n)) if n.is_file()) {
                missing.push(f.as_str());
            }
        }
        if missing.is_empty() {
            root = Some((k, fs));
            break;
        }
        why_not.push(format!(
            "partition {} has no {}",
            infos[k].number,
            missing.join(", ")
        ));
    }
    match &root {
        Some((k, fs)) => {
            infos[*k].role = Some("root");
            ins.checks.push(pass(
                "root_partition",
                format!(
                    "partition {} is {} with {}",
                    infos[*k].number,
                    fs.kind(),
                    list(&exp.root.dirs)
                ),
            ));
        }
        None if why_not.is_empty() => ins.checks.push(fail("root_partition", "no ext4 partition")),
        None => ins.checks.push(fail(
            "root_partition",
            format!(
                "no ext4 partition with {}: {}",
                list(&exp.root.dirs),
                why_not.join("; ")
            ),
        )),
    }

    // Which box is it? A box that shares its board and its way in with another (the StellaVita
    // and the ASIAIR Plus CM4) is told from it by the vendor's own files, before anything is
    // written. A failure is never overridable by the "looks like stock" flags.
    if b.identity.is_some() {
        let vols: Vec<crate::boxident::Vol> = infos
            .iter()
            .map(|i| crate::boxident::Vol {
                first_lba: i.first_lba,
                filesystem: i.filesystem.clone(),
                label: i.label.clone(),
            })
            .collect();
        let who = crate::boxident::identify(r, &vols, b)?;
        let ok = who.verdict == crate::boxident::Verdict::This;
        let detail = who.detail(b);
        ins.checks.push(if ok {
            pass(BOX_IDENTITY, detail)
        } else {
            fail(BOX_IDENTITY, detail)
        });
    }

    // The firmware the box lists, if there is a root partition to look in.
    if let Some((_, fs)) = &root {
        for f in &b.firmware {
            let (res, data) = take_firmware(r, fs, f)?;
            ins.firmware.push(res);
            if let Some(d) = data {
                ins.firmware_files.push((f.seed_name.clone(), d));
            }
        }
    } else {
        for f in &b.firmware {
            ins.firmware.push(FirmwareResult {
                seed_name: f.seed_name.clone(),
                path: f.backup_path.clone(),
                found: false,
                required: f.required,
                size: 0,
                sha256: String::new(),
                note: "there is no root partition to look in".into(),
            });
        }
    }
    // Everything the person might need: the partition list in table order.
    let mut by_num = infos;
    by_num.sort_by_key(|i| i.number);
    Ok(describe(ins, &table.parts, by_num))
}

/// Puts the partitions (container included) into the inspection, in table order.
fn describe(mut ins: Inspection, parts: &[Part], infos: Vec<PartInfo>) -> Inspection {
    let mut v: Vec<PartInfo> = Vec::new();
    for p in parts {
        if let Some(i) = infos.iter().find(|i| i.number == p.number) {
            v.push(i.clone());
        } else {
            v.push(PartInfo {
                number: p.number,
                kind: p.kind.clone(),
                first_lba: p.first_lba,
                sectors: p.sectors,
                bytes: p.sectors * SECTOR,
                filesystem: if p.container {
                    "extended".into()
                } else {
                    "unknown".into()
                },
                label: String::new(),
                blank_start: false,
                role: None,
            });
        }
    }
    v.sort_by_key(|i| i.number);
    ins.partitions = v;
    ins
}

fn take_firmware(
    r: &mut dyn ReadAt,
    fs: &ext4::Ext4,
    f: &FirmwareDef,
) -> Result<(FirmwareResult, Option<Vec<u8>>)> {
    let mut res = FirmwareResult {
        seed_name: f.seed_name.clone(),
        path: f.backup_path.clone(),
        found: false,
        required: f.required,
        size: 0,
        sha256: String::new(),
        note: String::new(),
    };
    match fs.lookup(r, &f.backup_path) {
        Ok(Some(n)) if n.is_file() && n.size <= f.max_bytes => {
            let data = fs.read_data(r, &n, f.max_bytes)?;
            res.found = true;
            res.size = data.len() as u64;
            res.sha256 = hex::encode(Sha256::digest(&data));
            Ok((res, Some(data)))
        }
        Ok(Some(n)) if n.is_file() => {
            res.note = format!(
                "the file is {} bytes, more than the {} allowed",
                n.size, f.max_bytes
            );
            Ok((res, None))
        }
        Ok(Some(_)) => {
            res.note = "it is not a regular file".into();
            Ok((res, None))
        }
        Ok(None) => {
            res.note = "not in the backup".into();
            Ok((res, None))
        }
        Err(Error::ImageBad(m)) => {
            res.note = m;
            Ok((res, None))
        }
        Err(e) => Err(e),
    }
}

/// The file system of a partition's first 4 KiB, and its label.
pub(crate) fn sniff(s: &[u8]) -> (&'static str, String) {
    if s.len() >= 4096 && &s[4086..4096] == b"SWAPSPACE2" {
        return ("swap", String::new());
    }
    if s.len() >= 512 && fat::sniff(&s[..512]) {
        return (
            "fat32",
            String::from_utf8_lossy(&s[71..82]).trim_end().to_string(),
        );
    }
    if s.len() >= 2048 && ext4::sniff(&s[1024..2048]) {
        let incompat = u32::from_le_bytes([s[1024 + 96], s[1024 + 97], s[1024 + 98], s[1024 + 99]]);
        let label = String::from_utf8_lossy(&s[1024 + 120..1024 + 136])
            .trim_end_matches('\0')
            .to_string();
        return (
            if incompat & 0x40 != 0 {
                "ext4"
            } else {
                "ext2/3"
            },
            label,
        );
    }
    ("unknown", String::new())
}
