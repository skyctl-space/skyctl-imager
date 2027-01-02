//! What Windows says about a disk, and how the rules read it.
//!
//! The part of the Windows back end that can be wrong without a Windows computer in reach lives
//! here, as plain functions over bytes and structs, so the tests run on every system: the layout
//! of `STORAGE_DEVICE_DESCRIPTOR`, `DISK_GEOMETRY_EX` and `VOLUME_DISK_EXTENTS`, the bus codes,
//! the disk id (`\\.\PhysicalDriveN`), and the facts-to-[`DiskInfo`] step that decides `system`,
//! `internal` and `removable`. The system calls themselves are in `hostdisk_win.rs`.
//!
//! The rules stay the ones of `diskguard.rs` (not a system or internal disk, USB or SD bus,
//! removable or external, not read only); this module only fills the facts they read, and it fills
//! them to fail closed: a bus it does not know is `internal`, a disk that holds a volume of the
//! Windows drive is `system`.

use crate::hostdisk::{Bus, DiskInfo, Mount};
use std::collections::HashSet;

/// `BusType` codes of `STORAGE_BUS_TYPE` (winioctl.h).
pub mod bus_code {
    pub const SCSI: u32 = 0x01;
    pub const ATAPI: u32 = 0x02;
    pub const ATA: u32 = 0x03;
    pub const IEEE1394: u32 = 0x04;
    pub const SSA: u32 = 0x05;
    pub const FIBRE: u32 = 0x06;
    pub const USB: u32 = 0x07;
    pub const RAID: u32 = 0x08;
    pub const ISCSI: u32 = 0x09;
    pub const SAS: u32 = 0x0A;
    pub const SATA: u32 = 0x0B;
    pub const SD: u32 = 0x0C;
    pub const MMC: u32 = 0x0D;
    pub const VIRTUAL: u32 = 0x0E;
    pub const FILE_BACKED_VIRTUAL: u32 = 0x0F;
    pub const SPACES: u32 = 0x10;
    pub const NVME: u32 = 0x11;
    pub const SCM: u32 = 0x12;
    pub const UFS: u32 = 0x13;
}

/// The bus the rules see. Only USB, and SD or MMC (a card reader that Windows runs as an SD
/// host, see [`disk_info`]: and only when the media is removable), can be eligible; SCSI, ATA,
/// SATA, SAS, RAID, NVMe and every code this list does not know are not.
pub fn bus_from_code(code: u32) -> Bus {
    use bus_code::*;
    match code {
        USB => Bus::Usb,
        SD | MMC => Bus::Sd,
        SATA | ATA | ATAPI => Bus::Sata,
        NVME => Bus::Nvme,
        VIRTUAL | FILE_BACKED_VIRTUAL | SPACES => Bus::Virtual,
        SCSI | IEEE1394 | SSA | FIBRE | RAID | ISCSI | SAS | SCM | UFS => Bus::Internal,
        _ => Bus::Unknown,
    }
}

/// What a person types after `--disk`: `\\.\PhysicalDrive3`.
pub fn disk_id(number: u32) -> String {
    format!(r"\\.\PhysicalDrive{number}")
}

/// The number in a disk id, only for exactly the shape [`disk_id`] makes. Nothing else (`\\.\C:`,
/// `\\.\PhysicalDrive3\x`, `\\.\physicaldrive03`, a volume, a file) is a disk to open.
pub fn parse_disk_id(id: &str) -> Option<u32> {
    let digits = id.strip_prefix(r"\\.\PhysicalDrive")?;
    if digits.is_empty() || digits.len() > 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if digits.len() > 1 && digits.starts_with('0') {
        return None;
    }
    digits.parse().ok()
}

/// The fields of `STORAGE_DEVICE_DESCRIPTOR` the rules need.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Descriptor {
    pub bus_type: u32,
    pub removable_media: bool,
    pub vendor: String,
    pub product: String,
    pub serial: String,
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4)
        .map(|s| u32::from_le_bytes(s.try_into().unwrap()))
}

fn i64_at(b: &[u8], at: usize) -> Option<i64> {
    b.get(at..at + 8)
        .map(|s| i64::from_le_bytes(s.try_into().unwrap()))
}

/// A NUL-terminated ASCII string at an offset of the descriptor (0 = absent).
fn cstr_at(b: &[u8], off: u32) -> String {
    let off = off as usize;
    if off == 0 || off >= b.len() {
        return String::new();
    }
    let end = b[off..]
        .iter()
        .position(|c| *c == 0)
        .map_or(b.len(), |p| off + p);
    String::from_utf8_lossy(&b[off..end]).trim().to_string()
}

/// `STORAGE_DEVICE_DESCRIPTOR` (winioctl.h): Version, Size, DeviceType, DeviceTypeModifier,
/// RemovableMedia (offset 10), CommandQueueing, VendorIdOffset (12), ProductIdOffset (16),
/// ProductRevisionOffset (20), SerialNumberOffset (24), BusType (28), RawPropertiesLength (32).
pub fn parse_storage_descriptor(b: &[u8]) -> Option<Descriptor> {
    if b.len() < 36 {
        return None;
    }
    let size = u32_at(b, 4)? as usize;
    // A descriptor that claims to be longer than what came back is not trusted.
    if size < 36 || size > b.len() {
        return None;
    }
    let b = &b[..size];
    Some(Descriptor {
        removable_media: b[10] != 0,
        vendor: cstr_at(b, u32_at(b, 12)?),
        product: cstr_at(b, u32_at(b, 16)?),
        serial: cstr_at(b, u32_at(b, 24)?),
        bus_type: u32_at(b, 28)?,
    })
}

/// `DISK_GEOMETRY_EX`: `DISK_GEOMETRY` is 24 bytes (Cylinders i64, MediaType u32, TracksPerCylinder
/// u32, SectorsPerTrack u32, BytesPerSector u32), then `DiskSize` i64 at offset 24. Returns
/// (size in bytes, bytes per sector). A size that is not a whole number of sectors, or a sector
/// size that is not a power of two between 512 and 64 KiB, is refused.
pub fn parse_geometry_ex(b: &[u8]) -> Option<(u64, u32)> {
    let sector = u32_at(b, 20)?;
    let size = i64_at(b, 24)?;
    if size <= 0 || !sector.is_power_of_two() || !(512..=65536).contains(&sector) {
        return None;
    }
    let size = size as u64;
    if !size.is_multiple_of(sector as u64) {
        return None;
    }
    Some((size, sector))
}

/// `VOLUME_DISK_EXTENTS`: NumberOfDiskExtents u32, 4 bytes of padding, then that many `DISK_EXTENT`
/// of 24 bytes (DiskNumber u32, padding, StartingOffset i64, ExtentLength i64). Returns the disk
/// numbers (each once).
pub fn parse_volume_extents(b: &[u8]) -> Option<Vec<u32>> {
    let n = u32_at(b, 0)? as usize;
    let mut out = Vec::new();
    for i in 0..n {
        let d = u32_at(b, 8 + i * 24)?;
        if !out.contains(&d) {
            out.push(d);
        }
    }
    Some(out)
}

/// `STORAGE_DEVICE_NUMBER`: DeviceType u32, DeviceNumber u32, PartitionNumber u32. Returns the
/// device number (the disk number, for a disk or for a basic volume).
pub fn parse_device_number(b: &[u8]) -> Option<u32> {
    // FILE_DEVICE_DISK (7): a CD-ROM (2) or a tape also answers this control, with a number of
    // its own that is not a disk's.
    if u32_at(b, 0)? != 7 {
        return None;
    }
    u32_at(b, 8)?;
    u32_at(b, 4)
}

/// A partition of a disk, as far as the rules care.
#[derive(Debug, Clone, PartialEq)]
pub enum PartKind {
    /// MBR partition type byte.
    Mbr(u8),
    /// GPT partition type GUID, in the in-memory (mixed endian) layout Windows returns.
    Gpt([u8; 16]),
}

/// The in-memory form of a GUID written as text.
pub fn guid_bytes(s: &str) -> [u8; 16] {
    let h: Vec<u8> = s
        .replace('-', "")
        .as_bytes()
        .chunks(2)
        .map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap())
        .collect();
    let mut o = [0u8; 16];
    o[0..4].copy_from_slice(&[h[3], h[2], h[1], h[0]]);
    o[4..6].copy_from_slice(&[h[5], h[4]]);
    o[6..8].copy_from_slice(&[h[7], h[6]]);
    o[8..16].copy_from_slice(&h[8..16]);
    o
}

/// Partition types that mean the disk is part of something bigger than itself, or that a
/// Windows volume manager owns: an LDM (dynamic disk) metadata or data partition, a Storage Spaces
/// partition, an MBR dynamic-disk partition (0x42).
const RISKY_GPT: &[(&str, &str)] = &[
    (
        "5808C8AA-7E8F-42E0-85D2-E1E90434CFB3",
        "a Windows dynamic disk (LDM metadata)",
    ),
    (
        "AF9B60A0-1431-4F62-BC68-3311714A69AD",
        "a Windows dynamic disk (LDM data)",
    ),
    (
        "E75CAF8F-F680-4CEE-AFA3-B001E56EFC2D",
        "a Windows Storage Spaces pool",
    ),
];

/// `DRIVE_LAYOUT_INFORMATION_EX`: PartitionStyle u32 (0 MBR, 1 GPT, 2 RAW), PartitionCount u32, a
/// 40-byte union, then `PARTITION_INFORMATION_EX` entries of 144 bytes (style u32 at 0, the
/// partition's type at 32: one byte for MBR, a GUID for GPT).
pub fn parse_drive_layout_ex(b: &[u8]) -> Option<Vec<PartKind>> {
    let style = u32_at(b, 0)?;
    let count = u32_at(b, 4)? as usize;
    if count > 256 {
        return None;
    }
    let mut out = Vec::new();
    for i in 0..count {
        let at = 48 + i * 144;
        let e = b.get(at..at + 144)?;
        match u32_at(e, 0)? {
            0 => {
                if e[32] != 0 {
                    out.push(PartKind::Mbr(e[32]));
                }
            }
            1 => out.push(PartKind::Gpt(e[32..48].try_into().ok()?)),
            _ => return None,
        }
    }
    // A style of 2 (RAW) has no partitions; anything above is not a style.
    (style <= 2).then_some(out)
}

/// What the partitions say against writing the disk, if anything.
pub fn partition_risk(parts: &[PartKind]) -> Option<String> {
    for p in parts {
        match p {
            PartKind::Mbr(0x42) => {
                return Some("it is a Windows dynamic disk (an LDM partition, type 0x42): its volumes may span other disks".into());
            }
            PartKind::Gpt(g) => {
                if let Some((_, what)) = RISKY_GPT.iter().find(|(t, _)| guid_bytes(t) == *g) {
                    return Some(format!(
                        "it is part of {what}: its volumes may span other disks"
                    ));
                }
            }
            _ => {}
        }
    }
    None
}

/// Splits a REG_MULTI_SZ-style UTF-16 buffer (what `GetVolumePathNamesForVolumeNameW` fills) into
/// its strings.
pub fn split_multi_sz(w: &[u16]) -> Vec<String> {
    w.split(|c| *c == 0)
        .filter(|s| !s.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

/// A volume of a disk.
#[derive(Debug, Clone, PartialEq)]
pub struct WinVolume {
    /// `\\?\Volume{guid}\`.
    pub guid_path: String,
    /// Where it is reachable: `E:\`, or a folder. Empty when it has no letter and no folder.
    pub mount_points: Vec<String>,
    /// Every disk the volume lies on (more than one: spanned, striped, mirrored, Storage Spaces).
    pub disks: Vec<u32>,
}

/// Everything read about one physical disk.
#[derive(Debug, Clone, PartialEq)]
pub struct WinDiskFacts {
    pub number: u32,
    pub descriptor: Descriptor,
    pub size_bytes: u64,
    pub read_only: bool,
    pub volumes: Vec<WinVolume>,
    /// Logical sector size in bytes.
    pub sector_size: u32,
    /// The partition table as Windows reads it.
    pub layout: Layout,
}

/// What reading the partition table gave.
#[derive(Debug, Clone, PartialEq)]
pub enum Layout {
    Known(Vec<PartKind>),
    /// Reading it needs administrator rights and this program has none (a listing only; the write
    /// step reads it again with rights, and refuses if it still cannot).
    NeedsRights,
    /// It could not be read: the disk is not offered.
    Unreadable(String),
}

/// The sector size the images are laid out for (a 512-byte-sector GPT): a disk with another
/// logical sector size is refused, not written wrongly and read back as equal.
pub const IMAGE_SECTOR: u32 = 512;

/// Everything against writing this disk that is not in the other rules, as one sentence.
pub fn layout_risk(f: &WinDiskFacts) -> Option<String> {
    if f.sector_size != IMAGE_SECTOR {
        return Some(format!(
            "its logical sector size is {} bytes; the images are laid out for 512-byte sectors, so a write would not boot",
            f.sector_size
        ));
    }
    if let Some(other) = f
        .volumes
        .iter()
        .flat_map(|v| v.disks.iter())
        .find(|d| **d != f.number)
    {
        return Some(format!(
            "a volume on it also lies on disk {other} (a spanned, striped, mirrored or Storage Spaces volume): writing it would damage that volume"
        ));
    }
    match &f.layout {
        Layout::Known(parts) => partition_risk(parts),
        Layout::NeedsRights => None,
        Layout::Unreadable(e) => Some(format!("its partition table could not be read ({e})")),
    }
}

/// "Linux File-Stor Gadget", "Generic- SD/MMC": vendor and product as one string, runs of
/// blanks made one.
pub fn model_of(d: &Descriptor) -> String {
    format!("{} {}", d.vendor, d.product)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The facts as the rules read them.
///
/// - `system_disks`: the numbers of the disks that hold the drive Windows runs from (see
///   `hostdisk_win.rs`). A disk in the list, or one with a volume mounted at a system location
///   (`C:\`, a folder with `\windows` in it), is `system`.
/// - `locked`: the guid paths of the volumes this program has locked and dismounted; they are no
///   longer "mounted" for the rules (the lock is what keeps Windows from mounting them again).
pub fn disk_info(f: &WinDiskFacts, system_disks: &[u32], locked: &HashSet<String>) -> DiskInfo {
    let bus = bus_from_code(f.descriptor.bus_type);
    // An SD or MMC controller is external only when the card can be taken out: soldered eMMC (a
    // laptop's or a tablet's storage) reports the same bus and is not removable.
    let external = match bus {
        Bus::Usb => true,
        Bus::Sd => f.descriptor.removable_media,
        _ => false,
    };
    let mut mounts = Vec::new();
    for v in &f.volumes {
        if locked.contains(&v.guid_path) {
            continue;
        }
        if v.mount_points.is_empty() {
            // A volume with no letter still has to be unmounted before the disk is opened.
            mounts.push(Mount {
                volume: v.guid_path.clone(),
                mount_point: v.guid_path.clone(),
            });
        }
        for m in &v.mount_points {
            mounts.push(Mount {
                volume: v.guid_path.clone(),
                mount_point: m.clone(),
            });
        }
    }
    // The system test looks at every volume, locked or not.
    let system_mount = f
        .volumes
        .iter()
        .flat_map(|v| v.mount_points.iter())
        .any(|m| crate::hostdisk::is_system_mount(m));
    DiskInfo {
        id: disk_id(f.number),
        model: model_of(&f.descriptor),
        serial: f.descriptor.serial.clone(),
        size_bytes: f.size_bytes,
        bus,
        // "removable or external": the media flag, or a bus that hangs off the outside.
        removable: f.descriptor.removable_media || external,
        // Fail closed: anything that is not USB or removable SD is internal, a bus we do not know too.
        internal: !external,
        system: system_disks.contains(&f.number) || system_mount,
        read_only: f.read_only,
        mounts,
        layout_risk: layout_risk(f),
        // An SD or MMC host with a card that can be taken out: this computer's own slot (a USB
        // reader says USB). Soldered eMMC is not removable, so it is not one.
        builtin_slot: bus == Bus::Sd && f.descriptor.removable_media,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boxdef::DiskDef;
    use crate::diskguard::{Ctx, evaluate};

    /// A descriptor as Windows lays it out: header, then the strings.
    fn descriptor_bytes(
        bus: u32,
        removable: bool,
        vendor: &str,
        product: &str,
        serial: &str,
    ) -> Vec<u8> {
        let mut tail = Vec::new();
        let base = 36usize;
        let mut put = |s: &str| -> u32 {
            if s.is_empty() {
                return 0;
            }
            let at = (base + tail.len()) as u32;
            tail.extend_from_slice(s.as_bytes());
            tail.push(0);
            at
        };
        let (vo, po, so) = (put(vendor), put(product), put(serial));
        let mut b = vec![0u8; base];
        b[0..4].copy_from_slice(&1u32.to_le_bytes());
        b[4..8].copy_from_slice(&((base + tail.len()) as u32).to_le_bytes());
        b[10] = removable as u8;
        b[12..16].copy_from_slice(&vo.to_le_bytes());
        b[16..20].copy_from_slice(&po.to_le_bytes());
        b[24..28].copy_from_slice(&so.to_le_bytes());
        b[28..32].copy_from_slice(&bus.to_le_bytes());
        b.extend_from_slice(&tail);
        b
    }

    #[test]
    fn a_descriptor_is_read_by_its_offsets() {
        let b = descriptor_bytes(bus_code::USB, true, "Generic ", "SD/MMC Reader ", "0001 ");
        let d = parse_storage_descriptor(&b).unwrap();
        assert_eq!(d.bus_type, bus_code::USB);
        assert!(d.removable_media);
        assert_eq!(model_of(&d), "Generic SD/MMC Reader");
        assert_eq!(d.serial, "0001");
        // No serial: an empty string, not an error.
        let b = descriptor_bytes(bus_code::NVME, false, "", "Samsung SSD", "");
        let d = parse_storage_descriptor(&b).unwrap();
        assert_eq!((d.serial.as_str(), d.product.as_str()), ("", "Samsung SSD"));
    }

    #[test]
    fn a_short_lying_or_wild_descriptor_is_refused_not_trusted() {
        assert!(parse_storage_descriptor(&[0u8; 10]).is_none());
        let mut b = descriptor_bytes(bus_code::USB, true, "a", "b", "c");
        // It claims to be longer than what came back.
        b[4..8].copy_from_slice(&9999u32.to_le_bytes());
        assert!(parse_storage_descriptor(&b).is_none());
        // An offset past the end gives an empty string, never a panic.
        let mut b = descriptor_bytes(bus_code::USB, true, "a", "b", "c");
        b[12..16].copy_from_slice(&5000u32.to_le_bytes());
        assert_eq!(parse_storage_descriptor(&b).unwrap().vendor, "");
        // A string with no terminator ends at the end of the descriptor.
        let mut b = descriptor_bytes(bus_code::USB, true, "abc", "", "");
        let n = b.len();
        b[n - 1] = b'z';
        assert_eq!(parse_storage_descriptor(&b).unwrap().vendor, "abcz");
    }

    #[test]
    fn geometry_gives_size_and_sector_and_refuses_nonsense() {
        let mk = |sector: u32, size: i64| {
            let mut b = vec![0u8; 32];
            b[20..24].copy_from_slice(&sector.to_le_bytes());
            b[24..32].copy_from_slice(&size.to_le_bytes());
            b
        };
        assert_eq!(
            parse_geometry_ex(&mk(512, 31_268_536_320)),
            Some((31_268_536_320, 512))
        );
        assert_eq!(parse_geometry_ex(&mk(4096, 4096 * 10)), Some((40960, 4096)));
        assert_eq!(parse_geometry_ex(&mk(512, 1000)), None);
        assert_eq!(parse_geometry_ex(&mk(0, 1024)), None);
        assert_eq!(parse_geometry_ex(&mk(520, 5200)), None);
        assert_eq!(parse_geometry_ex(&mk(512, -512)), None);
        assert_eq!(parse_geometry_ex(&[0u8; 8]), None);
    }

    #[test]
    fn volume_extents_list_each_disk_once() {
        let mut b = vec![0u8; 8 + 3 * 24];
        b[0..4].copy_from_slice(&3u32.to_le_bytes());
        for (i, d) in [2u32, 5, 2].iter().enumerate() {
            b[8 + i * 24..12 + i * 24].copy_from_slice(&d.to_le_bytes());
        }
        assert_eq!(parse_volume_extents(&b), Some(vec![2, 5]));
        // A count the buffer cannot hold.
        b[0..4].copy_from_slice(&9u32.to_le_bytes());
        assert_eq!(parse_volume_extents(&b), None);
    }

    #[test]
    fn multi_sz_splits() {
        let w: Vec<u16> = "E:\\\0F:\\Mount\\\0\0".encode_utf16().collect();
        assert_eq!(split_multi_sz(&w), ["E:\\", "F:\\Mount\\"]);
        assert!(split_multi_sz(&[0, 0]).is_empty());
    }

    #[test]
    fn only_the_exact_physical_drive_id_is_a_disk() {
        assert_eq!(disk_id(3), r"\\.\PhysicalDrive3");
        assert_eq!(parse_disk_id(r"\\.\PhysicalDrive3"), Some(3));
        assert_eq!(parse_disk_id(r"\\.\PhysicalDrive12"), Some(12));
        assert_eq!(parse_disk_id(r"\\.\PhysicalDrive0"), Some(0));
        for bad in [
            r"\\.\C:",
            r"\\.\physicaldrive3",
            r"\\.\PhysicalDrive",
            r"\\.\PhysicalDrive03",
            r"\\.\PhysicalDrive3\x",
            r"\\.\PhysicalDrive-1",
            r"\\.\PhysicalDrive99999",
            r"\\?\Volume{1}",
            r"C:\boot.img",
            "/dev/sdb",
            "",
        ] {
            assert_eq!(parse_disk_id(bad), None, "{bad}");
        }
    }

    #[test]
    fn buses_map_and_unknown_ones_are_not_external() {
        assert_eq!(bus_from_code(bus_code::USB), Bus::Usb);
        assert_eq!(bus_from_code(bus_code::SD), Bus::Sd);
        assert_eq!(bus_from_code(bus_code::MMC), Bus::Sd);
        assert_eq!(bus_from_code(bus_code::NVME), Bus::Nvme);
        assert_eq!(bus_from_code(bus_code::SATA), Bus::Sata);
        assert_eq!(bus_from_code(bus_code::RAID), Bus::Internal);
        assert_eq!(bus_from_code(bus_code::SPACES), Bus::Virtual);
        assert_eq!(bus_from_code(0), Bus::Unknown);
        assert_eq!(bus_from_code(0x7777), Bus::Unknown);
    }

    // ------------------------------------------------------- the guard, on a fake list of disks

    fn pi_policy() -> DiskDef {
        DiskDef {
            buses: vec!["usb".into(), "sd".into()],
            min_bytes: 1_000_000_000,
            min_label_gb: None,
            max_bytes: 2_000_000_000_000,
            model_contains: None,
            fresh_after_rpiboot: false,
        }
    }

    fn vol(letter: &str) -> WinVolume {
        WinVolume {
            guid_path: format!(r"\\?\Volume{{{letter}}}\"),
            mount_points: vec![format!(r"{letter}:\")],
            disks: vec![],
        }
    }

    fn facts(
        number: u32,
        bus: u32,
        removable: bool,
        gb: u64,
        volumes: Vec<WinVolume>,
    ) -> WinDiskFacts {
        WinDiskFacts {
            number,
            descriptor: Descriptor {
                bus_type: bus,
                removable_media: removable,
                vendor: "V".into(),
                product: format!("P{number}"),
                serial: format!("S{number}"),
            },
            size_bytes: gb * 1_000_000_000,
            read_only: false,
            // A volume made without a disk number lies on this disk.
            volumes: volumes
                .into_iter()
                .map(|mut v| {
                    if v.disks.is_empty() {
                        v.disks = vec![number];
                    }
                    v
                })
                .collect(),
            sector_size: 512,
            layout: Layout::Known(vec![]),
        }
    }

    /// A typical desktop: the system NVMe (C:), a data SATA disk (D:), a USB stick (E:), an SD
    /// card in a USB reader (F:), a USB hard disk that holds a volume called by a folder of the
    /// system, a USB disk that has no media flag, a RAID member, and a disk of an unknown bus.
    fn fake_pc() -> (Vec<WinDiskFacts>, Vec<u32>) {
        let mut disks = vec![
            facts(0, bus_code::NVME, false, 512, vec![vol("C")]),
            facts(1, bus_code::SATA, false, 2000, vec![vol("D")]),
            facts(2, bus_code::USB, true, 16, vec![vol("E")]),
            facts(3, bus_code::USB, true, 32, vec![vol("F")]),
            facts(4, bus_code::USB, false, 500, vec![]),
            facts(5, bus_code::RAID, false, 100, vec![]),
            facts(6, bus_code::VIRTUAL, false, 100, vec![]),
            facts(7, bus_code::SCSI, false, 100, vec![]),
        ];
        // Disk 8: a USB SSD with Windows to Go: C: is on it according to the extents.
        disks.push(facts(8, bus_code::USB, false, 250, vec![]));
        // Disk 9: unknown bus, removable flag set.
        disks.push(facts(9, 0x7777, true, 16, vec![]));
        (disks, vec![0])
    }

    fn eligible(f: &WinDiskFacts, system: &[u32]) -> Vec<&'static str> {
        let info = disk_info(f, system, &HashSet::new());
        evaluate(
            &pi_policy(),
            &info,
            &Ctx {
                baseline: None,
                image_bytes: 0,
            },
        )
        .into_iter()
        .map(|r| r.code)
        .collect()
    }

    #[test]
    fn the_system_disk_and_every_fixed_internal_disk_are_refused() {
        let (disks, system) = fake_pc();
        let why = |n: usize| eligible(&disks[n], &system);
        assert!(why(0).contains(&"system_disk") && why(0).contains(&"internal"));
        assert!(
            why(0).contains(&"system_mount"),
            "C: is a system mount by itself"
        );
        assert!(why(1).contains(&"internal"), "a data SATA disk");
        assert!(why(1).contains(&"bus"));
        assert!(why(1).contains(&"not_removable"));
        assert!(why(5).contains(&"internal"), "RAID");
        assert!(why(6).contains(&"bus"), "virtual");
        assert!(why(7).contains(&"internal"), "SCSI");
        assert!(
            why(9).contains(&"internal"),
            "a bus nobody knows is internal, whatever it says about removable"
        );
    }

    #[test]
    fn a_usb_stick_an_sd_card_in_a_reader_and_a_usb_disk_are_eligible() {
        let (disks, system) = fake_pc();
        assert_eq!(eligible(&disks[2], &system), Vec::<&str>::new());
        assert_eq!(eligible(&disks[3], &system), Vec::<&str>::new());
        // No removable flag, but on the USB bus: external.
        assert_eq!(eligible(&disks[4], &system), Vec::<&str>::new());
    }

    #[test]
    fn a_usb_disk_that_holds_the_running_windows_is_refused() {
        let (disks, _) = fake_pc();
        // Windows to Go: the system drive's extents say disk 8.
        let why = eligible(&disks[8], &[8]);
        assert!(why.contains(&"system_disk"), "{why:?}");
        // The same disk with a volume at C: and nothing in the list.
        let mut f = disks[8].clone();
        f.volumes = vec![vol("C")];
        assert!(eligible(&f, &[]).contains(&"system_disk"));
        // A volume at a folder of the Windows directory.
        let mut f = disks[2].clone();
        f.volumes = vec![WinVolume {
            guid_path: r"\\?\Volume{x}\".into(),
            mount_points: vec![r"D:\Windows\Mnt\".into()],
            disks: vec![2],
        }];
        assert!(eligible(&f, &[]).contains(&"system_disk"));
    }

    #[test]
    fn a_locked_volume_is_not_mounted_for_the_rules_but_still_counts_for_the_system_test() {
        let (disks, _) = fake_pc();
        let f = &disks[3];
        let info = disk_info(f, &[], &HashSet::new());
        assert_eq!(info.mounts.len(), 1);
        let locked: HashSet<String> = f.volumes.iter().map(|v| v.guid_path.clone()).collect();
        assert!(disk_info(f, &[], &locked).mounts.is_empty());
        // A lock never turns the system disk into an eligible one.
        let c = &disks[0];
        let locked: HashSet<String> = c.volumes.iter().map(|v| v.guid_path.clone()).collect();
        assert!(disk_info(c, &[0], &locked).system);
        assert!(
            disk_info(c, &[], &locked).system,
            "C: is system by its mount point"
        );
    }

    #[test]
    fn a_volume_without_a_letter_is_still_listed_so_it_gets_unmounted() {
        let mut f = facts(2, bus_code::USB, true, 16, vec![]);
        f.volumes = vec![WinVolume {
            guid_path: r"\\?\Volume{abc}\".into(),
            mount_points: vec![],
            disks: vec![2],
        }];
        let info = disk_info(&f, &[], &HashSet::new());
        assert_eq!(info.mounts.len(), 1);
        assert!(!info.system, "the volume's name is not a system location");
        assert_eq!(info.id, r"\\.\PhysicalDrive2");
    }

    #[test]
    fn a_read_only_card_is_reported() {
        let mut f = facts(2, bus_code::USB, true, 16, vec![]);
        f.read_only = true;
        assert!(eligible(&f, &[]).contains(&"read_only"));
    }

    // ---------------------------------------------------------------- review round 1

    fn gpt_layout(types: &[&str]) -> Vec<u8> {
        let mut b = vec![0u8; 48 + 144 * types.len()];
        b[0..4].copy_from_slice(&1u32.to_le_bytes());
        b[4..8].copy_from_slice(&(types.len() as u32).to_le_bytes());
        for (i, t) in types.iter().enumerate() {
            let at = 48 + i * 144;
            b[at..at + 4].copy_from_slice(&1u32.to_le_bytes());
            b[at + 32..at + 48].copy_from_slice(&guid_bytes(t));
        }
        b
    }

    const BASIC: &str = "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7";

    #[test]
    fn the_drive_layout_is_read_and_the_dynamic_disk_types_are_found() {
        let parts = parse_drive_layout_ex(&gpt_layout(&[
            BASIC,
            "5808C8AA-7E8F-42E0-85D2-E1E90434CFB3",
        ]))
        .unwrap();
        assert_eq!(parts.len(), 2);
        assert!(partition_risk(&parts).unwrap().contains("dynamic disk"));
        let ok = parse_drive_layout_ex(&gpt_layout(&[
            BASIC,
            "C12A7328-F81F-11D2-BA4B-00A0C93EC93B",
        ]))
        .unwrap();
        assert_eq!(partition_risk(&ok), None);
        let ss =
            parse_drive_layout_ex(&gpt_layout(&["E75CAF8F-F680-4CEE-AFA3-B001E56EFC2D"])).unwrap();
        assert!(partition_risk(&ss).unwrap().contains("Storage Spaces"));
        // MBR: the dynamic-disk type, and an unused slot (type 0) is nothing.
        let mut m = vec![0u8; 48 + 144 * 2];
        m[4..8].copy_from_slice(&2u32.to_le_bytes());
        m[48 + 32] = 0x0C;
        m[48 + 144 + 32] = 0x42;
        let parts = parse_drive_layout_ex(&m).unwrap();
        assert_eq!(parts, vec![PartKind::Mbr(0x0C), PartKind::Mbr(0x42)]);
        assert!(partition_risk(&parts).is_some());
        // RAW (no table): no partitions. A short or absurd buffer: refused.
        let mut raw = vec![0u8; 48];
        raw[0..4].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(parse_drive_layout_ex(&raw), Some(vec![]));
        assert_eq!(parse_drive_layout_ex(&gpt_layout(&[BASIC])[..100]), None);
        assert_eq!(parse_drive_layout_ex(&[0u8; 4]), None);
    }

    #[test]
    fn a_guid_is_made_in_the_mixed_endian_layout() {
        assert_eq!(
            guid_bytes("C12A7328-F81F-11D2-BA4B-00A0C93EC93B"),
            [
                0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E,
                0xC9, 0x3B
            ]
        );
    }

    #[test]
    fn device_number_is_read() {
        let mut b = vec![0u8; 12];
        b[0..4].copy_from_slice(&7u32.to_le_bytes());
        b[4..8].copy_from_slice(&7u32.to_le_bytes());
        assert_eq!(parse_device_number(&b), Some(7));
        assert_eq!(parse_device_number(&b[..8]), None);
        // A CD-ROM (2) answers the same control with a number that is not a disk's.
        b[0..4].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(parse_device_number(&b), None);
    }

    fn why(f: &WinDiskFacts) -> Vec<&'static str> {
        eligible(f, &[0])
    }

    #[test]
    fn a_usb_disk_with_a_volume_that_also_lies_on_another_disk_is_refused() {
        let mut f = facts(2, bus_code::USB, true, 16, vec![vol("E")]);
        assert!(why(&f).is_empty());
        // A spanned, striped or Storage Spaces volume: its extents name disk 2 and disk 5.
        f.volumes[0].disks = vec![2, 5];
        let info = disk_info(&f, &[0], &HashSet::new());
        assert!(
            info.layout_risk.as_ref().unwrap().contains("disk 5"),
            "{info:?}"
        );
        assert_eq!(why(&f), vec!["layout_risk"]);
        // Even a volume that lies on the SYSTEM disk too, and one that lies on a disk nobody listed.
        f.volumes[0].disks = vec![0, 2];
        assert!(why(&f).contains(&"layout_risk"));
    }

    #[test]
    fn a_disk_with_dynamic_disk_or_storage_spaces_partitions_is_refused() {
        let mut f = facts(2, bus_code::USB, true, 16, vec![]);
        f.layout = Layout::Known(
            parse_drive_layout_ex(&gpt_layout(&[
                BASIC,
                "AF9B60A0-1431-4F62-BC68-3311714A69AD",
            ]))
            .unwrap(),
        );
        assert_eq!(why(&f), vec!["layout_risk"]);
        f.layout = Layout::Known(vec![PartKind::Mbr(0x42)]);
        assert_eq!(why(&f), vec!["layout_risk"]);
        // Unreadable: fail closed. Needs rights (a listing only): not a reason by itself.
        f.layout = Layout::Unreadable("access".into());
        assert_eq!(why(&f), vec!["layout_risk"]);
        f.layout = Layout::NeedsRights;
        assert!(why(&f).is_empty());
    }

    #[test]
    fn soldered_emmc_is_internal_and_a_card_in_a_slot_is_not() {
        // The same bus code: eMMC (not removable) is refused, an SD card (removable) is not.
        let emmc = facts(1, bus_code::MMC, false, 64, vec![vol("D")]);
        let w = eligible(&emmc, &[0]);
        assert!(
            w.contains(&"internal") && w.contains(&"not_removable"),
            "{w:?}"
        );
        let emmc_sd = facts(1, bus_code::SD, false, 64, vec![]);
        assert!(eligible(&emmc_sd, &[0]).contains(&"internal"));
        let card = facts(3, bus_code::SD, true, 32, vec![vol("F")]);
        assert_eq!(eligible(&card, &[0]), Vec::<&str>::new());
        let card = facts(3, bus_code::MMC, true, 32, vec![]);
        assert_eq!(eligible(&card, &[0]), Vec::<&str>::new());
    }

    #[test]
    fn a_disk_with_4096_byte_sectors_is_refused_with_its_reason() {
        let mut f = facts(2, bus_code::USB, true, 16, vec![]);
        f.sector_size = 4096;
        let info = disk_info(&f, &[0], &HashSet::new());
        assert!(info.layout_risk.unwrap().contains("512-byte sectors"));
        assert_eq!(why(&f), vec!["layout_risk"]);
    }
}
