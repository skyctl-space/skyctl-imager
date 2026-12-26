//! Box definitions: data, not code (proposal 8.7). Read from `boxes/boxes.json`, compiled in.

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoxDef {
    pub id: String,
    pub name: String,
    pub card_title: String,
    pub supported: bool,
    pub drawing: String,
    pub summary: String,
    pub detail: String,
    #[serde(default)]
    pub transport: Option<TransportDef>,
    #[serde(default)]
    pub layout: Option<LayoutDef>,
    #[serde(default)]
    pub labels: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub backup: Vec<String>,
    #[serde(default)]
    pub write_allow: Vec<String>,
    #[serde(default)]
    pub install: Option<InstallDef>,
    #[serde(default)]
    pub restore: Option<RestoreDef>,
    #[serde(default)]
    pub data_label: String,
    #[serde(default)]
    pub firmware: Vec<FirmwareDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransportDef {
    pub kind: String,
    pub vendor_id: u16,
    pub product_ids: Vec<u16>,
    /// Reads at or past this sector may be served as filler by the box's loader
    /// (the RK3568's stock loader returns 0xCC there). Writes are not limited.
    pub loader_read_limit_lba: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AreaDef {
    pub label: String,
    pub name: String,
    pub start: u64,
    pub sectors: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FixedPart {
    pub name: String,
    pub start: u64,
    #[serde(default)]
    pub sectors: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayoutDef {
    /// The area before the first partition (GPT, loader). Backed up, never written.
    pub startup_area: AreaDef,
    /// Partitions whose place is fixed on every unit of this box; the unit's own GPT must agree.
    pub fixed: Vec<FixedPart>,
    /// No write may touch a sector below this, whatever the unit's GPT says.
    pub write_floor_lba: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallDef {
    pub kernel: String,
    pub system: String,
    pub seed: String,
    pub data: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestoreDef {
    pub from_backup: Vec<String>,
    pub empty_fat32: String,
    pub empty_swap: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FirmwareDef {
    pub name: String,
    pub paths: Vec<String>,
}

#[derive(Deserialize)]
struct BoxFile {
    boxes: Vec<BoxDef>,
}

static BOXES: OnceLock<Vec<BoxDef>> = OnceLock::new();

/// Every box definition, supported or not, in the order they are shown.
pub fn all() -> &'static [BoxDef] {
    BOXES.get_or_init(|| {
        let f: BoxFile = serde_json::from_str(include_str!("../boxes/boxes.json"))
            .expect("boxes/boxes.json is valid (checked by a test)");
        for b in &f.boxes {
            if b.supported {
                validate(b).unwrap_or_else(|e| panic!("box {}: {e}", b.id));
            }
        }
        f.boxes
    })
}

pub fn find(id: &str) -> Option<&'static BoxDef> {
    all().iter().find(|b| b.id == id)
}

impl BoxDef {
    pub fn label(&self, part: &str) -> String {
        self.labels.get(part).cloned().unwrap_or_else(|| part.to_string())
    }
    pub fn layout(&self) -> &LayoutDef {
        self.layout.as_ref().expect("supported boxes have a layout")
    }
    pub fn transport(&self) -> &TransportDef {
        self.transport.as_ref().expect("supported boxes have a transport")
    }
    pub fn install(&self) -> &InstallDef {
        self.install.as_ref().expect("supported boxes have an install plan")
    }
    pub fn restore(&self) -> &RestoreDef {
        self.restore.as_ref().expect("supported boxes have a restore plan")
    }
}

/// The rules a supported definition must meet (14.1, 14.3). A definition that breaks one is
/// a bug: the app refuses to start rather than list it.
pub fn validate(b: &BoxDef) -> Result<(), String> {
    let layout = b.layout.as_ref().ok_or("no layout")?;
    b.transport.as_ref().ok_or("no transport")?;
    let inst = b.install.as_ref().ok_or("no install plan")?;
    let rest = b.restore.as_ref().ok_or("no restore plan")?;
    if layout.write_floor_lba < layout.startup_area.start + layout.startup_area.sectors {
        return Err("the write floor is inside the start-up area".into());
    }
    for f in &layout.fixed {
        let below = f.start < layout.write_floor_lba;
        if below && b.write_allow.contains(&f.name) {
            return Err(format!("{} lies below the write floor but is in write_allow", f.name));
        }
    }
    if b.write_allow.contains(&layout.startup_area.name) {
        return Err("the start-up area may never be written".into());
    }
    for p in [&inst.kernel, &inst.system, &inst.seed, &inst.data, &rest.empty_fat32, &rest.empty_swap]
        .into_iter()
        .chain(rest.from_backup.iter())
    {
        if !b.write_allow.contains(p) {
            return Err(format!("{p} is written by a plan but not in write_allow"));
        }
    }
    for p in &rest.from_backup {
        if !b.backup.contains(p) {
            return Err(format!("restore writes {p} from the backup, but the backup does not contain it"));
        }
    }
    if b.data_label.is_empty() {
        return Err("no data partition label".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_definitions_load_and_pass_the_rules() {
        let all = all();
        assert!(all.iter().any(|b| b.supported));
        let b = find("asiair-plus-rk3568").unwrap();
        assert_eq!(b.write_allow, ["boot", "rootfs", "swap", "asiair"]);
        assert_eq!(b.layout().write_floor_lba, 0x8000);
        assert_eq!(b.data_label, "data");
        // Only the RK3568 is offered: every other box needs the case opened (14.2) or a definition of its own.
        assert_eq!(all.iter().filter(|b| b.supported).count(), 1);
    }

    #[test]
    fn a_definition_that_would_write_below_the_floor_is_rejected() {
        let mut b = find("asiair-plus-rk3568").unwrap().clone();
        b.write_allow.push("uboot".into());
        assert!(validate(&b).unwrap_err().contains("below the write floor"));
        let mut b = find("asiair-plus-rk3568").unwrap().clone();
        b.write_allow.push("loader".into());
        assert!(validate(&b).is_err());
        let mut b = find("asiair-plus-rk3568").unwrap().clone();
        b.layout.as_mut().unwrap().write_floor_lba = 100;
        assert!(validate(&b).is_err());
    }
}
