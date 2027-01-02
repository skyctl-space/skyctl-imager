//! What is on a disk now, read only (docs/design/library.md section 2). The class decides whether
//! a backup is made: the factory system is backed up, one of OUR systems never is.
//!
//! | class | how it is recognised |
//! |---|---|
//! | `ours` | a GPT whose partitions are named `boot`, `rootfs`, `seed`, `data` AND `/etc/nightbase/release` on `rootfs` says `NIGHTBASE_BOX` is this box |
//! | `stock` | the box's `backup_expect` passes and it is not `ours` |
//! | `other` | anything else with something on it |
//! | `blank` | all zeros or all 0xFF at the start |
//!
//! `ours` needs both signs (layout and release file) on purpose: a layout with someone else's
//! root file system is `other`, and gets a backup offered. Nothing here writes, and no file's
//! content is read but the one release file.

use crate::boxdef::BoxDef;
use crate::hostdisk::BlockIo;
use crate::image::{Cached, ReadAt};
use crate::{Error, Result, backupcheck, ext4, gpt};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    Stock,
    Ours,
    Other,
    Blank,
}

impl Class {
    pub fn name(self) -> &'static str {
        match self {
            Class::Stock => "stock",
            Class::Ours => "ours",
            Class::Other => "other",
            Class::Blank => "blank",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Classification {
    pub class: Class,
    /// For `ours`: what the release file says ("nightbase 2026.12.1 (abc1234)").
    pub system: Option<String>,
}

/// A disk opened through [`BlockIo`] as something the file-system readers can read: reads are
/// made whole-sector, as raw devices need.
pub struct BlockReader(pub Box<dyn BlockIo>);

impl ReadAt for BlockReader {
    fn size(&self) -> u64 {
        self.0.size()
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> Result<()> {
        let size = self.0.size();
        if off.checked_add(buf.len() as u64).is_none_or(|e| e > size) {
            return Err(Error::ImageBad("a read past the end of the disk".into()));
        }
        if buf.is_empty() {
            return Ok(());
        }
        let start = off / 512 * 512;
        let end = (off + buf.len() as u64).div_ceil(512) * 512;
        let mut tmp = vec![0u8; (end - start) as usize];
        self.0.read_at(start, &mut tmp)?;
        buf.copy_from_slice(&tmp[(off - start) as usize..(off - start) as usize + buf.len()]);
        Ok(())
    }
}

fn blank(b: &[u8]) -> bool {
    b.iter().all(|x| *x == 0) || b.iter().all(|x| *x == 0xFF)
}

const OURS_NAMES: [&str; 4] = ["boot", "rootfs", "seed", "data"];

/// Parses `KEY=VALUE` lines (quotes allowed) of a release file.
pub fn parse_release(text: &str) -> std::collections::BTreeMap<String, String> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            if l.starts_with('#') {
                return None;
            }
            let (k, v) = l.split_once('=')?;
            Some((
                k.trim().to_string(),
                v.trim().trim_matches(|c| c == '"' || c == '\'').to_string(),
            ))
        })
        .collect()
}

/// Is this one of our systems for `b`? Its description when it is.
fn ours(r: &mut dyn ReadAt, b: &BoxDef) -> Option<String> {
    let g = gpt::Gpt::read(&mut |lba, buf| r.read_at(lba * 512, buf)).ok()?;
    if !OURS_NAMES.iter().all(|n| g.find(n).is_some()) {
        return None;
    }
    let root = g.find("rootfs")?;
    let fs = ext4::Ext4::open(r, root.first_lba * 512).ok()?;
    let ino = fs.lookup(r, "/etc/nightbase/release").ok()??;
    let raw = fs.read_data(r, &ino, 8192).ok()?;
    let rel = parse_release(&String::from_utf8_lossy(&raw));
    if rel.get("NIGHTBASE_BOX").map(|s| s.as_str()) != Some(b.id.as_str()) {
        return None;
    }
    let mut s = format!(
        "nightbase {}",
        rel.get("NIGHTBASE_VERSION")
            .map(|s| s.as_str())
            .unwrap_or("?")
    );
    if let Some(c) = rel.get("NIGHTBASE_COMMIT") {
        s.push_str(&format!(" ({})", c.chars().take(7).collect::<String>()));
    }
    Some(s)
}

/// Where an installed Nightbase / SkyCtl OS keeps a firmware file it was given (Nightbase's
/// `seed.install_firmware` writes it to `/usr/lib/firmware/`); `/lib/firmware` is the same place
/// through the usrmerge link.
fn installed_paths(seed_name: &str) -> [String; 2] {
    [
        format!("/usr/lib/firmware/{seed_name}"),
        format!("/lib/firmware/{seed_name}"),
    ]
}

/// The firmware files the box lists, as one of OUR systems (class `ours`, same box) already
/// installed them on its root partition: the file that system was given from this same unit. Read
/// only, and only from the disk handed in (the disk about to be written). Nothing is returned for
/// a disk that is not one of ours, for a file that is empty, not a regular file or over the box's
/// size limit, and a read that fails is "not there". Never logs or prints content.
pub fn installed_firmware(r: &mut dyn ReadAt, b: &BoxDef) -> Vec<(String, Vec<u8>)> {
    if b.firmware.is_empty() {
        return vec![];
    }
    let mut c = Cached::new(DiskView(r));
    if ours(&mut c, b).is_none() {
        return vec![];
    }
    let Some(root) = gpt::Gpt::read(&mut |lba, buf| c.read_at(lba * 512, buf))
        .ok()
        .and_then(|g| g.find("rootfs").cloned())
    else {
        return vec![];
    };
    let Ok(fs) = ext4::Ext4::open(&mut c, root.first_lba * 512) else {
        return vec![];
    };
    let mut out = vec![];
    for f in &b.firmware {
        for path in installed_paths(&f.seed_name) {
            let Ok(Some(ino)) = fs.lookup(&mut c, &path) else {
                continue;
            };
            if !ino.is_file() || ino.size == 0 || ino.size > f.max_bytes {
                continue;
            }
            if let Ok(data) = fs.read_data(&mut c, &ino, f.max_bytes)
                && !data.is_empty()
            {
                out.push((f.seed_name.clone(), data));
                break;
            }
        }
    }
    out
}

/// Classifies a readable disk. A disk that cannot be read is an error, never a class.
pub fn classify(r: &mut dyn ReadAt, b: &BoxDef) -> Result<Classification> {
    let mut head = vec![0u8; (r.size().min(1 << 20)) as usize];
    r.read_at(0, &mut head)
        .map_err(|e| Error::DiskUnreadable(e.to_string()))?;
    if head.is_empty() || blank(&head) {
        return Ok(Classification {
            class: Class::Blank,
            system: None,
        });
    }
    let mut c = Cached::new(DiskView(r));
    if let Some(system) = ours(&mut c, b) {
        return Ok(Classification {
            class: Class::Ours,
            system: Some(system),
        });
    }
    let stock = b.backup_expect.is_some()
        && backupcheck::inspect(&mut c, b)
            .map(|i| i.ok())
            .unwrap_or(false);
    Ok(Classification {
        class: if stock { Class::Stock } else { Class::Other },
        system: None,
    })
}

struct DiskView<'a>(&'a mut dyn ReadAt);
impl ReadAt for DiskView<'_> {
    fn size(&self) -> u64 {
        self.0.size()
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> Result<()> {
        self.0.read_at(off, buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boxdef;
    use crate::image::MemImage;
    use crate::synth;

    fn cm4() -> &'static BoxDef {
        boxdef::find("asiair-plus-cm4").unwrap()
    }

    #[test]
    fn the_factory_disk_is_stock_and_one_of_ours_is_ours() {
        let stock = synth::stock_cm4(&Default::default());
        let c = classify(&mut MemImage(&stock), cm4()).unwrap();
        assert_eq!(c.class, Class::Stock);
        let ours = synth::ours_cm4(
            "NIGHTBASE_BOX=asiair-plus-cm4\nNIGHTBASE_VERSION=2026.12.1\nNIGHTBASE_COMMIT=abcdef1234\n",
        );
        let c = classify(&mut MemImage(&ours), cm4()).unwrap();
        assert_eq!(c.class, Class::Ours);
        assert_eq!(c.system.as_deref(), Some("nightbase 2026.12.1 (abcdef1)"));
    }

    #[test]
    fn our_layout_without_our_release_file_is_other() {
        for rel in ["NIGHTBASE_BOX=raspberry-pi\n", "SOMETHING=else\n"] {
            let d = synth::ours_cm4(rel);
            assert_eq!(
                classify(&mut MemImage(&d), cm4()).unwrap().class,
                Class::Other,
                "{rel}"
            );
        }
    }

    #[test]
    fn blank_and_unknown_disks() {
        assert_eq!(
            classify(&mut MemImage(&vec![0u8; 1 << 20]), cm4())
                .unwrap()
                .class,
            Class::Blank
        );
        assert_eq!(
            classify(&mut MemImage(&vec![0xFFu8; 1 << 20]), cm4())
                .unwrap()
                .class,
            Class::Blank
        );
        assert_eq!(
            classify(&mut MemImage(&vec![0xABu8; 1 << 20]), cm4())
                .unwrap()
                .class,
            Class::Other
        );
    }

    #[test]
    fn a_changed_stock_disk_is_still_stock() {
        let mut stock = synth::stock_cm4(&Default::default());
        // The PI partition (home) changes when the unit is used.
        stock[7168 * 512 + 100_000] ^= 0xFF;
        assert_eq!(
            classify(&mut MemImage(&stock), cm4()).unwrap().class,
            Class::Stock
        );
    }

    const REL: &str = "NIGHTBASE_BOX=asiair-plus-cm4\nNIGHTBASE_VERSION=1\n";

    #[test]
    fn the_installed_firmware_is_read_from_the_root_of_our_system_only() {
        let fw = synth::synthetic_firmware();
        for path in [
            "/usr/lib/firmware/renesas_usb_fw.mem",
            "/lib/firmware/renesas_usb_fw.mem",
        ] {
            let d = synth::ours_cm4_with_files(REL, vec![(path.into(), fw.clone())]);
            let got = installed_firmware(&mut MemImage(&d), cm4());
            assert_eq!(
                got,
                vec![("renesas_usb_fw.mem".to_string(), fw.clone())],
                "{path}"
            );
        }
        // Absent.
        assert!(installed_firmware(&mut MemImage(&synth::ours_cm4(REL)), cm4()).is_empty());
        // Our layout but another box's release file: not ours, not read.
        let d = synth::ours_cm4_with_files(
            "NIGHTBASE_BOX=raspberry-pi\n",
            vec![("/usr/lib/firmware/renesas_usb_fw.mem".into(), fw.clone())],
        );
        assert!(installed_firmware(&mut MemImage(&d), cm4()).is_empty());
        // The factory system is not "ours": its file comes through the backup, not this.
        let stock = synth::stock_cm4(&Default::default());
        assert!(installed_firmware(&mut MemImage(&stock), cm4()).is_empty());
        // Empty and too large files are ignored.
        let d = synth::ours_cm4_with_files(
            REL,
            vec![("/usr/lib/firmware/renesas_usb_fw.mem".into(), vec![])],
        );
        assert!(installed_firmware(&mut MemImage(&d), cm4()).is_empty());
        let big = vec![7u8; cm4().firmware[0].max_bytes as usize + 1];
        let d = synth::ours_cm4_with_files(
            REL,
            vec![("/usr/lib/firmware/renesas_usb_fw.mem".into(), big)],
        );
        assert!(installed_firmware(&mut MemImage(&d), cm4()).is_empty());
    }
}
