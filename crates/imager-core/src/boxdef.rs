//! Box definitions: data, not code. Read from `boxes/boxes.json`, compiled in.

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// How a box is written. `NamedPartitions` is the RK3568 (by partition name, through
/// `guard.rs`); `WholeDisk` is Nightbase's `rpi` flavour (the CM4 via rpiboot, a plain Raspberry
/// Pi on a card): a whole image on a host disk, through `diskguard.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WriteModel {
    NamedPartitions,
    WholeDisk,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoxDef {
    pub id: String,
    pub name: String,
    pub card_title: String,
    pub supported: bool,
    /// Kept in the code but not offered: no list and no command shows it unless the expert
    /// switch ([`EXPERT_BOXES_ENV`]) is set. Used for a box that has not been tried on a unit.
    #[serde(default)]
    pub hidden: bool,
    /// Not tried on a real unit yet: said in `boxes` and on screen (never hidden). The owner's rule:
    /// the StellaVita is in 1.0 only once a real unit has been tested.
    #[serde(default)]
    pub untested: bool,
    pub drawing: String,
    pub summary: String,
    pub detail: String,
    pub write_model: WriteModel,
    /// A full backup must exist before the first write (the CM4). Not implemented yet: the
    /// guard refuses such a box.
    pub requires_backup: bool,
    /// What the person must acknowledge before the first write (ids, see [`ack_text`]).
    #[serde(default)]
    pub acknowledgements: Vec<String>,
    #[serde(default)]
    pub transport: Option<TransportDef>,
    #[serde(default)]
    pub layout: Option<LayoutDef>,
    #[serde(default)]
    pub labels: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub write_allow: Vec<String>,
    /// Partitions wiped at the start on every flash (the picture partition).
    #[serde(default)]
    pub erase_on_flash: Vec<String>,
    /// Where the first-boot seed (the person's settings) goes, if a bundle asks for one.
    #[serde(default)]
    pub seed_partition: Option<String>,
    #[serde(default)]
    pub data_label: String,
    /// The whole-disk policy (only for `whole_disk` boxes).
    #[serde(default)]
    pub disk: Option<DiskDef>,
    /// What a backup of this box's stock system must look like before a flash may rely on it.
    #[serde(default)]
    pub backup_expect: Option<BackupExpect>,
    /// Files the base needs that cannot be shipped: taken from the person's own backup into the
    /// seed (the same list as Nightbase's `box.json`, plus where the stock system keeps each).
    #[serde(default)]
    pub firmware: Vec<FirmwareDef>,
    /// Boot options the seed can set (Nightbase's `boot_config`).
    #[serde(default)]
    pub boot_config: Option<BootConfigDef>,
    /// How a backup of this box's stock system is told from another box's that looks the same to
    /// the way in (rpiboot): see `boxident.rs`.
    #[serde(default)]
    pub identity: Option<crate::boxident::IdentityDef>,
}

/// Loose rules for a backup of the stock system: what a plausible release of it has, not exact
/// sector numbers. A failed rule refuses the flash (`backup_unexpected`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupExpect {
    /// `mbr`, `gpt`.
    pub partition_tables: Vec<String>,
    /// At least this many partitions (the extended container does not count).
    pub min_partitions: usize,
    /// The boot partition: the first partition that is this file system.
    pub boot: FsExpect,
    /// The root partition: the first partition of this file system that holds all `dirs`.
    pub root: FsExpect,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsExpect {
    /// `fat32` or `ext4`.
    pub filesystem: String,
    /// Files in the root directory (FAT) or at these absolute paths (ext4), compared without case on FAT.
    #[serde(default)]
    pub files: Vec<String>,
    /// Directories at these absolute paths (symbolic links are followed).
    #[serde(default)]
    pub dirs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FirmwareDef {
    /// The name in the seed (`firmware/<seed_name>`), as in Nightbase's `box.json`.
    pub seed_name: String,
    /// Where the stock system keeps it, an absolute path on the backup's root partition.
    pub backup_path: String,
    /// What it is for, in a word (`usb`).
    #[serde(rename = "for", default)]
    pub purpose: String,
    #[serde(default)]
    pub required: bool,
    /// What its absence means, said when it is not found.
    #[serde(default)]
    pub missing_means: String,
    /// A file larger than this is refused.
    #[serde(default = "default_fw_max")]
    pub max_bytes: u64,
}

fn default_fw_max() -> u64 {
    1 << 20
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BootConfigDef {
    #[serde(default)]
    pub antenna: Option<AntennaDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AntennaDef {
    pub default: String,
    pub options: Vec<String>,
}

/// Which host disks a whole-disk box may be written to.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DiskDef {
    pub min_bytes: u64,
    pub max_bytes: u64,
    /// The smallest card or drive as it is sold ("32 GB"), for what the person reads: a real 32 GB card holds
    /// about 29.7 GiB (31.9 GB), some 31 GB, so `min_bytes` is set under that and this says the name.
    #[serde(default)]
    pub min_label_gb: Option<u64>,
    /// The disk's model string must contain this, or one of its `|`-separated names (the CM4: `RPi-MSD|mmcblk0`, the mass-storage gadget on Linux and on macOS).
    #[serde(default)]
    pub model_contains: Option<String>,
    /// The disk must have appeared after the rpiboot step of this very run.
    #[serde(default)]
    pub fresh_after_rpiboot: bool,
    /// Buses allowed: `usb`, `sd`.
    pub buses: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransportDef {
    /// `rockusb`, `rpiboot` or `host_disk`.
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
    /// The area before the first partition (GPT, loader). Never written.
    pub startup_area: AreaDef,
    /// Partitions whose place is fixed on every unit of this box; the unit's own GPT must agree.
    pub fixed: Vec<FixedPart>,
    /// No write may touch a sector below this, whatever the unit's GPT says.
    pub write_floor_lba: u64,
    /// The partition whose start the floor may never lie below.
    pub kernel_partition: String,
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

/// Set to `1` to offer the boxes marked `hidden` (the ASIAIR Plus RK3568 until a unit has been
/// tested). For developers and testers only; a released Imager never sets it.
pub const EXPERT_BOXES_ENV: &str = "SKYCTL_IMAGER_EXPERT_BOXES";

/// Is the expert switch on?
pub fn expert_boxes() -> bool {
    std::env::var(EXPERT_BOXES_ENV).is_ok_and(|v| v == "1")
}

/// Is this box shown and usable now? A `hidden` box only with the expert switch.
pub fn offered(b: &BoxDef) -> bool {
    !b.hidden || expert_boxes()
}

/// The boxes a person sees, in the order they are shown.
pub fn offered_all() -> Vec<&'static BoxDef> {
    all().iter().filter(|b| offered(b)).collect()
}

/// The box a command uses when `--box` is not given: the RK3568 with the expert switch (as before),
/// otherwise the CM4.
pub fn default_id() -> &'static str {
    if expert_boxes() {
        "asiair-plus-rk3568"
    } else {
        "asiair-plus-cm4"
    }
}

pub fn find(id: &str) -> Option<&'static BoxDef> {
    all().iter().find(|b| b.id == id)
}

impl BoxDef {
    pub fn label(&self, part: &str) -> String {
        self.labels
            .get(part)
            .cloned()
            .unwrap_or_else(|| part.to_string())
    }
    pub fn layout(&self) -> &LayoutDef {
        self.layout.as_ref().expect("supported boxes have a layout")
    }
    pub fn transport(&self) -> &TransportDef {
        self.transport
            .as_ref()
            .expect("supported boxes have a transport")
    }
}

/// What the person must acknowledge before the first write, by id.
pub fn ack_text(id: &str) -> &'static str {
    match id {
        "no_backup" => "No backup of the box's own system is made. This tool cannot put it back.",
        "revert_via_zwo" => "Without a backup there is no way back to the factory system.",
        "pictures_erased" => "The picture partition (Data storage) is erased.",
        "disk_erased" => "Everything on the chosen disk is erased and replaced by the new system.",
        "keep_backup" => {
            "Keep the backup of this unit: it is the only way back to the factory system."
        }
        _ => "Unknown acknowledgement.",
    }
}

/// The rules a supported definition must meet. A definition that breaks one is a bug: the
/// program refuses to list it.
pub fn validate(b: &BoxDef) -> Result<(), String> {
    if b.write_model == WriteModel::WholeDisk {
        return validate_whole_disk(b);
    }
    if b.requires_backup {
        return Err("a named_partitions box cannot require a backup: it is flash only".into());
    }
    let layout = b.layout.as_ref().ok_or("no layout")?;
    let t = b.transport.as_ref().ok_or("no transport")?;
    if t.kind != "rockusb" {
        return Err("only the rockusb transport is implemented".into());
    }
    if layout.write_floor_lba < layout.startup_area.start + layout.startup_area.sectors {
        return Err("the write floor is inside the start-up area".into());
    }
    for f in &layout.fixed {
        if f.start < layout.write_floor_lba && b.write_allow.contains(&f.name) {
            return Err(format!(
                "{} lies below the write floor but is in write_allow",
                f.name
            ));
        }
    }
    if b.write_allow.contains(&layout.startup_area.name) {
        return Err("the start-up area may never be written".into());
    }
    for p in b.erase_on_flash.iter().chain(b.seed_partition.iter()) {
        if !b.write_allow.contains(p) {
            return Err(format!("{p} is written by a plan but not in write_allow"));
        }
    }
    for a in ["no_backup", "revert_via_zwo", "pictures_erased"] {
        if !b.acknowledgements.iter().any(|x| x == a) {
            return Err(format!(
                "a box without a backup must have the acknowledgement {a}"
            ));
        }
    }
    if !b.erase_on_flash.is_empty() && b.data_label.is_empty() {
        return Err("no data partition label".into());
    }
    Ok(())
}

/// The rules for a whole-disk definition.
pub fn validate_whole_disk(b: &BoxDef) -> Result<(), String> {
    let d = b.disk.as_ref().ok_or("no disk policy")?;
    let t = b.transport.as_ref().ok_or("no transport")?;
    if d.min_bytes == 0 || d.max_bytes <= d.min_bytes {
        return Err("the disk size bounds are empty".into());
    }
    if d.buses.is_empty() || d.buses.iter().any(|x| x != "usb" && x != "sd") {
        return Err("the allowed buses must be usb and/or sd".into());
    }
    match t.kind.as_str() {
        "rpiboot" => {
            if !d.fresh_after_rpiboot || d.model_contains.is_none() {
                return Err("an rpiboot box must require a disk that appeared after the rpiboot step and identifies by model".into());
            }
            if t.vendor_id == 0 || t.product_ids.is_empty() {
                return Err("an rpiboot box needs the ROM's USB ids".into());
            }
            if !b.requires_backup {
                return Err("an rpiboot box must require a full backup first".into());
            }
            if !b.acknowledgements.iter().any(|a| a == "keep_backup") {
                return Err("an rpiboot box must carry the keep_backup acknowledgement".into());
            }
            if b.backup_expect.is_none() {
                return Err("a box that requires a backup must say what a plausible backup looks like (backup_expect)".into());
            }
        }
        "host_disk" => {
            if d.fresh_after_rpiboot {
                return Err("a plain host-disk box has no rpiboot step".into());
            }
        }
        _ => return Err("a whole-disk box uses the rpiboot or host_disk transport".into()),
    }
    if !b.acknowledgements.iter().any(|a| a == "disk_erased") {
        return Err("a whole-disk box must carry the disk_erased acknowledgement".into());
    }
    if let Some(e) = &b.backup_expect {
        for f in [&e.boot, &e.root] {
            if f.filesystem != "fat32" && f.filesystem != "ext4" {
                return Err(format!(
                    "backup_expect: unknown file system {}",
                    f.filesystem
                ));
            }
            if f.files.iter().chain(f.dirs.iter()).any(|p| p.is_empty()) {
                return Err("backup_expect: an empty path".into());
            }
        }
        if e.partition_tables.is_empty()
            || e.partition_tables.iter().any(|t| t != "mbr" && t != "gpt")
        {
            return Err("backup_expect: partition_tables are mbr and/or gpt".into());
        }
        if e.boot.filesystem != "fat32"
            || e.root.filesystem != "ext4"
            || e.root.dirs.iter().any(|d| !d.starts_with('/'))
        {
            return Err("backup_expect: the boot partition is fat32, the root partition ext4 with absolute directory paths".into());
        }
    }
    for f in &b.firmware {
        if f.seed_name.is_empty()
            || f.seed_name.contains('/')
            || f.seed_name.contains('\\')
            || f.seed_name.starts_with('.')
        {
            return Err(format!(
                "firmware {:?}: the seed name must be a plain file name",
                f.seed_name
            ));
        }
        if !f.backup_path.starts_with('/') || f.max_bytes == 0 {
            return Err(format!(
                "firmware {}: the backup path must be absolute",
                f.seed_name
            ));
        }
        if b.backup_expect.is_none() {
            return Err("firmware is taken from a backup: the box needs backup_expect".into());
        }
    }
    if let Some(a) = b.boot_config.as_ref().and_then(|c| c.antenna.as_ref())
        && !a.options.contains(&a.default)
    {
        return Err("the default antenna is not one of the options".into());
    }
    if !b.write_allow.is_empty() || b.layout.is_some() {
        return Err("a whole-disk box has no partition names or layout".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_definitions_load_and_pass_the_rules() {
        let all = all();
        let b = find("asiair-plus-rk3568").unwrap();
        assert!(b.supported && !b.requires_backup);
        assert_eq!(b.write_allow, ["boot", "rootfs", "swap", "asiair"]);
        assert_eq!(b.layout().write_floor_lba, 0x8000);
        assert_eq!(all.iter().filter(|b| b.supported).count(), 4);
        // The whole-disk boxes: the CM4 with a backup first, the plain Pi on a card.
        let cm4 = find("asiair-plus-cm4").unwrap();
        assert!(cm4.supported && cm4.requires_backup && cm4.write_model == WriteModel::WholeDisk);
        assert_eq!(
            cm4.disk.as_ref().unwrap().model_contains.as_deref(),
            Some("RPi-MSD|mmcblk0")
        );
        let pi = find("raspberry-pi").unwrap();
        assert!(pi.supported && !pi.requires_backup && pi.write_model == WriteModel::WholeDisk);
    }

    #[test]
    fn whole_disk_definitions_must_keep_their_safety_rules() {
        let mut b = find("asiair-plus-cm4").unwrap().clone();
        b.requires_backup = false;
        assert!(validate(&b).is_err());
        let mut b = find("asiair-plus-cm4").unwrap().clone();
        b.disk.as_mut().unwrap().fresh_after_rpiboot = false;
        assert!(validate(&b).is_err());
        let mut b = find("asiair-plus-cm4").unwrap().clone();
        b.disk.as_mut().unwrap().model_contains = None;
        assert!(validate(&b).is_err());
        let mut b = find("raspberry-pi").unwrap().clone();
        b.acknowledgements.clear();
        assert!(validate(&b).is_err());
        let mut b = find("raspberry-pi").unwrap().clone();
        b.disk.as_mut().unwrap().max_bytes = 1;
        assert!(validate(&b).is_err());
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

    #[test]
    fn a_box_without_backup_must_carry_all_three_acknowledgements() {
        let mut b = find("asiair-plus-rk3568").unwrap().clone();
        b.acknowledgements.retain(|a| a != "revert_via_zwo");
        assert!(validate(&b).is_err());
        let mut b = find("asiair-plus-rk3568").unwrap().clone();
        b.requires_backup = true;
        assert!(validate(&b).is_err());
    }
}
