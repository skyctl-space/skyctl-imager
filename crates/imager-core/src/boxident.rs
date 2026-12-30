//! Which box is this a backup of? A StellaVita and an ASIAIR Plus CM4 are both a Raspberry Pi
//! CM4 and look the same in rpiboot mode (same ROM, same USB ids, same eMMC size), so the box is
//! recognised from the files of its factory backup before an image is written. The wrong image
//! is not harmless: the ASIAIR image on a StellaVita does not hold the USB hub's power lines
//! (GPIO 9 and 11) high, so its USB 2 ports and card reader stay dead, and the StellaVita image on
//! an ASIAIR drives two unmapped lines.
//!
//! Each box of a family lists markers in `boxes.json` (`identity`), each with the reason it is
//! believed. A *strong* marker is one the vendor's own system has and no other box's does: one is
//! enough. A *weak* one is listed and reported but never decides. The verdict is exact: one box
//! with a strong marker is that box; no box, or two boxes, is a refusal (an unknown box is never
//! guessed). Only names and numbers are read from the backup; no content is ever reported.

use crate::boxdef::{self, BoxDef};
use crate::image::ReadAt;
use crate::{Result, ext4, fat};
use serde::{Deserialize, Serialize};

const SECTOR: u64 = 512;
const CONFIG_MAX: u64 = 64 * 1024;

/// What a box's identity says about it, in `boxes.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IdentityDef {
    /// Boxes of one family are told apart from each other (they share the board and the way in).
    pub family: String,
    pub markers: Vec<Marker>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Marker {
    pub id: String,
    /// `fat_label`, `ext_label` (the volume's label), `ext_dir`, `ext_file` (an absolute path on
    /// any ext volume), `config_gpio` (a `gpio=` line of the boot partition's config.txt naming
    /// exactly these pins).
    pub kind: String,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub pins: Vec<u32>,
    #[serde(default)]
    pub strong: bool,
    /// Why this marks the box, for the people who review it.
    pub why: String,
}

/// One partition as the backup check read it.
#[derive(Debug, Clone)]
pub struct Vol {
    pub first_lba: u64,
    /// `fat32`, `ext4`, `ext2/3`, ...
    pub filesystem: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub box_id: String,
    pub box_name: String,
    pub strong: Vec<String>,
    pub weak: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Exactly the box asked about has strong markers, and no other box of its family has.
    This,
    /// Another box of the family has strong markers (and this one has none).
    Other(String, String),
    /// Two or more boxes have strong markers: the backup is contradictory.
    Conflict(Vec<String>),
    /// No box has a strong marker: it cannot be told.
    Unknown,
}

#[derive(Debug, Clone)]
pub struct Identified {
    pub verdict: Verdict,
    pub hits: Vec<Hit>,
}

fn pins_of(line: &str) -> Option<Vec<u32>> {
    // gpio=18,12,13,26=op,dh,pu : the pin list is everything between the first and second '='.
    let rest = line.trim().strip_prefix("gpio=")?;
    let list = rest.split('=').next()?;
    let mut v: Vec<u32> = Vec::new();
    for p in list.split(',') {
        v.push(p.trim().parse().ok()?);
    }
    v.sort_unstable();
    v.dedup();
    Some(v)
}

struct Facts {
    fat_labels: Vec<String>,
    ext_labels: Vec<String>,
    gpio_sets: Vec<Vec<u32>>,
}

fn facts(r: &mut dyn ReadAt, vols: &[Vol]) -> Result<Facts> {
    let mut f = Facts {
        fat_labels: vec![],
        ext_labels: vec![],
        gpio_sets: vec![],
    };
    let mut config_read = false;
    for v in vols {
        if v.filesystem == "fat32" {
            f.fat_labels.push(v.label.clone());
            if !config_read
                && let Ok(fs) = fat::Fat32::open(r, v.first_lba * SECTOR)
                && let Ok(Some(data)) = fs.read_file(r, "config.txt", CONFIG_MAX)
            {
                config_read = true;
                for line in String::from_utf8_lossy(&data).lines() {
                    if let Some(p) = pins_of(line) {
                        f.gpio_sets.push(p);
                    }
                }
            }
        } else if v.filesystem.starts_with("ext") {
            f.ext_labels.push(v.label.clone());
        }
    }
    Ok(f)
}

fn ext_has(r: &mut dyn ReadAt, vols: &[Vol], path: &str, dir: bool) -> bool {
    vols.iter()
        .filter(|v| v.filesystem.starts_with("ext"))
        .any(|v| {
            let Ok(fs) = ext4::Ext4::open(r, v.first_lba * SECTOR) else {
                return false;
            };
            match fs.lookup(r, path) {
                Ok(Some(n)) => {
                    if dir {
                        n.is_dir()
                    } else {
                        n.is_file()
                    }
                }
                _ => false,
            }
        })
}

/// Which boxes of `b`'s family does the backup (its partitions `vols`) show the marks of?
pub fn identify(r: &mut dyn ReadAt, vols: &[Vol], b: &BoxDef) -> Result<Identified> {
    let Some(me) = &b.identity else {
        return Ok(Identified {
            verdict: Verdict::This,
            hits: vec![],
        });
    };
    let f = facts(r, vols)?;
    let mut hits: Vec<Hit> = vec![];
    for cand in boxdef::all()
        .iter()
        .filter(|c| c.supported && c.identity.as_ref().is_some_and(|i| i.family == me.family))
    {
        let id = cand.identity.as_ref().unwrap();
        let mut hit = Hit {
            box_id: cand.id.clone(),
            box_name: cand.name.clone(),
            strong: vec![],
            weak: vec![],
        };
        for m in &id.markers {
            let val = m.value.as_deref().unwrap_or("");
            let found = match m.kind.as_str() {
                "fat_label" => f.fat_labels.iter().any(|l| l == val),
                "ext_label" => f.ext_labels.iter().any(|l| l == val),
                "ext_dir" => ext_has(r, vols, val, true),
                "ext_file" => ext_has(r, vols, val, false),
                "config_gpio" => {
                    let mut want = m.pins.clone();
                    want.sort_unstable();
                    want.dedup();
                    !want.is_empty() && f.gpio_sets.contains(&want)
                }
                _ => false,
            };
            if found {
                if m.strong {
                    hit.strong.push(m.id.clone());
                } else {
                    hit.weak.push(m.id.clone());
                }
            }
        }
        hits.push(hit);
    }
    let strong: Vec<&Hit> = hits.iter().filter(|h| !h.strong.is_empty()).collect();
    let verdict = match strong.as_slice() {
        [] => Verdict::Unknown,
        [h] if h.box_id == b.id => Verdict::This,
        [h] => Verdict::Other(h.box_id.clone(), h.box_name.clone()),
        many => Verdict::Conflict(many.iter().map(|h| h.box_name.clone()).collect()),
    };
    Ok(Identified { verdict, hits })
}

impl Identified {
    /// The `box_identity` check's sentence. Markers are named by id, never shown by content.
    pub fn detail(&self, b: &BoxDef) -> String {
        let seen = |h: &Hit| h.strong.join(", ");
        match &self.verdict {
            Verdict::This => {
                let h = self.hits.iter().find(|h| h.box_id == b.id);
                format!(
                    "the backup is of {} ({})",
                    b.name,
                    h.map(seen).unwrap_or_default()
                )
            }
            Verdict::Other(id, name) => format!(
                "this backup is of {name}, not of {}: the two look the same to rpiboot, and the wrong system leaves the USB hub or the ports wrong. Use --box {id}",
                b.name
            ),
            Verdict::Conflict(names) => format!(
                "this backup shows the marks of more than one box ({}), so it cannot be told which it is",
                names.join(" and ")
            ),
            Verdict::Unknown => format!(
                "this backup does not show the marks of {}'s factory system (nor of any box this tool knows), so the box cannot be told: nothing is guessed",
                b.name
            ),
        }
    }
}
