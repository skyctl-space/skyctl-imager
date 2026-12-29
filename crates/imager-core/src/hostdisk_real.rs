//! The real host disks: Linux (through `lsblk`, `umount`), macOS (through `diskutil`) and Windows
//! (`hostdisk_win.rs`, `\\.\PhysicalDriveN` through `DeviceIoControl`).
#![cfg_attr(windows, allow(unused_imports, dead_code))]
//!
//! NEVER RUN BY ITS AUTHORS AGAINST A REAL DISK: the listing parsers are tested on fixtures; the
//! raw reads and writes are plain file access to `/dev/...` and are untested on real media.
//! Nothing here is used unless the person passes `--real-disks` (or `--real-usb` for the CM4).
//!
//! What is read, and how the rules get their facts:
//! - Linux `lsblk -J -b`: type, size, removable, hotplug, transport (`tran`), vendor, model,
//!   serial, read-only and every mount point of the disk and its partitions (and of anything
//!   stacked on them: LVM, crypt). A disk with a mount at a system path, or swap, is the system.
//!   A disk with no transport and no removable/hotplug flag (an SD slot on the board, `mmcblk`)
//!   is "internal": use a USB card reader.
//! - macOS `diskutil list -plist` and `diskutil info -plist`: `Internal`,
//!   `RemovableMediaOrExternalDevice`, `BusProtocol`, mounts of partitions and APFS volumes. An
//!   APFS container's mounts are attributed to its physical store's whole disk, so a Mac running
//!   from an external SSD sees that SSD as the system disk.

use crate::device::WritePermit;
use crate::hostdisk::{BlockIo, Bus, DiskInfo, FileIo, HostDisks, Mount, is_system_mount};
use crate::{Error, Result};
use serde_json::Value;

type Notice = Box<dyn FnMut(&str) + Send>;

#[derive(Default)]
pub struct RealHostDisks {
    notice: Option<Notice>,
    #[cfg(windows)]
    win: crate::hostdisk_win::WinHostDisks,
}

impl RealHostDisks {
    pub fn new() -> RealHostDisks {
        RealHostDisks::default()
    }

    #[allow(dead_code)]
    fn say(&mut self, m: &str) {
        if let Some(f) = self.notice.as_mut() {
            f(m);
        }
    }
}

/// How many times `diskutil unmountDisk` is tried (2 s apart) before the forced unmount.
#[allow(dead_code)]
const UNMOUNT_TRIES: u32 = 5;

// ------------------------------------------------------------------------------------ Linux

fn flag(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_u64().unwrap_or(0) != 0,
        Value::String(s) => s == "1" || s.eq_ignore_ascii_case("true"),
        _ => false,
    }
}

fn num(v: &Value) -> u64 {
    match v {
        Value::Number(n) => n.as_u64().unwrap_or(0),
        Value::String(s) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").trim().to_string()
}

fn collect_mounts(node: &Value, out: &mut Vec<Mount>, swap: &mut bool) {
    let path = text(&node["path"]);
    let mps: Vec<String> = match node.get("mountpoints") {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|x| x.as_str().map(|s| s.to_string()))
            .collect(),
        _ => node
            .get("mountpoint")
            .and_then(|x| x.as_str())
            .map(|s| vec![s.to_string()])
            .unwrap_or_default(),
    };
    for mp in mps {
        if mp == "[SWAP]" {
            *swap = true;
        } else {
            out.push(Mount {
                volume: path.clone(),
                mount_point: mp,
            });
        }
    }
    if let Some(Value::Array(ch)) = node.get("children") {
        for c in ch {
            collect_mounts(c, out, swap);
        }
    }
}

/// Parses `lsblk -J -b -o NAME,PATH,SIZE,RM,HOTPLUG,TRAN,MODEL,VENDOR,SERIAL,TYPE,RO,MOUNTPOINTS`.
pub fn parse_lsblk(json: &str) -> Result<Vec<DiskInfo>> {
    let v: Value =
        serde_json::from_str(json).map_err(|e| Error::Unsupported(format!("lsblk: {e}")))?;
    let devs = v["blockdevices"]
        .as_array()
        .ok_or_else(|| Error::Unsupported("lsblk: no blockdevices".into()))?;
    let mut out = Vec::new();
    for d in devs {
        if text(&d["type"]) != "disk" {
            continue;
        }
        let name = text(&d["name"]);
        if name.contains("boot") && name.starts_with("mmcblk") || name.ends_with("rpmb") {
            continue;
        }
        let mut mounts = Vec::new();
        let mut swap = false;
        collect_mounts(d, &mut mounts, &mut swap);
        let tran = text(&d["tran"]);
        let bus = match tran.as_str() {
            "usb" => Bus::Usb,
            "sata" | "ata" | "sas" => Bus::Sata,
            "nvme" => Bus::Nvme,
            _ if name.starts_with("mmcblk") => Bus::Sd,
            _ if name.starts_with("vd") || name.starts_with("xvd") => Bus::Virtual,
            _ => Bus::Unknown,
        };
        let removable = flag(&d["rm"]) || flag(&d["hotplug"]) || bus == Bus::Usb;
        let system = swap || mounts.iter().any(|m| is_system_mount(&m.mount_point));
        out.push(DiskInfo {
            id: text(&d["path"]),
            model: format!("{} {}", text(&d["vendor"]), text(&d["model"]))
                .trim()
                .to_string(),
            serial: text(&d["serial"]),
            size_bytes: num(&d["size"]),
            bus,
            removable,
            internal: !removable,
            system,
            read_only: flag(&d["ro"]),
            mounts,
            layout_risk: None,
        });
    }
    out.retain(|d| !d.id.is_empty());
    Ok(out)
}

#[cfg(target_os = "linux")]
fn list_linux() -> Result<Vec<DiskInfo>> {
    use std::process::Command;
    for cols in [
        "NAME,PATH,SIZE,RM,HOTPLUG,TRAN,MODEL,VENDOR,SERIAL,TYPE,RO,MOUNTPOINTS",
        "NAME,PATH,SIZE,RM,HOTPLUG,TRAN,MODEL,VENDOR,SERIAL,TYPE,RO,MOUNTPOINT",
    ] {
        let o = Command::new("lsblk")
            .args(["-J", "-b", "-o", cols])
            .output()
            .map_err(|e| Error::Unsupported(format!("lsblk is needed to list disks: {e}")))?;
        if o.status.success() {
            return parse_lsblk(&String::from_utf8_lossy(&o.stdout));
        }
    }
    Err(Error::Unsupported("lsblk failed".into()))
}

// ------------------------------------------------------------------------------------ macOS

fn pdict(v: &plist::Value) -> Option<&plist::Dictionary> {
    v.as_dictionary()
}

fn pstr(d: &plist::Dictionary, k: &str) -> String {
    d.get(k)
        .and_then(|v| v.as_string())
        .unwrap_or("")
        .trim()
        .to_string()
}

fn pbool(d: &plist::Dictionary, k: &str) -> bool {
    d.get(k).and_then(|v| v.as_boolean()).unwrap_or(false)
}

fn pnum(d: &plist::Dictionary, k: &str) -> u64 {
    d.get(k)
        .and_then(|v| {
            v.as_unsigned_integer()
                .or_else(|| v.as_signed_integer().map(|i| i.max(0) as u64))
        })
        .unwrap_or(0)
}

/// `disk3s1` to `disk3`.
fn whole_of(id: &str) -> String {
    let rest = id.trim_start_matches("disk");
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    format!("disk{digits}")
}

/// Parses `diskutil list -plist`; `info` answers `diskutil info -plist <ident>` for one identifier.
pub fn parse_diskutil(
    list: &[u8],
    info: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<Vec<DiskInfo>> {
    let l = plist::Value::from_reader(std::io::Cursor::new(list))
        .map_err(|e| Error::Unsupported(format!("diskutil: {e}")))?;
    let all = l
        .as_dictionary()
        .and_then(|d| d.get("AllDisksAndPartitions"))
        .and_then(|v| v.as_array())
        .ok_or_else(|| Error::Unsupported("diskutil: no disk list".into()))?;
    struct Raw {
        ident: String,
        info: DiskInfo,
        stores: Vec<String>,
        virtual_disk: bool,
    }
    let mut raws: Vec<Raw> = Vec::new();
    for e in all {
        let Some(d) = pdict(e) else { continue };
        let ident = pstr(d, "DeviceIdentifier");
        if ident.is_empty() {
            continue;
        }
        let mut mounts = Vec::new();
        for key in ["Partitions", "APFSVolumes"] {
            if let Some(a) = d.get(key).and_then(|v| v.as_array()) {
                for p in a {
                    if let Some(pd) = pdict(p) {
                        let mp = pstr(pd, "MountPoint");
                        if !mp.is_empty() {
                            mounts.push(Mount {
                                volume: format!("/dev/{}", pstr(pd, "DeviceIdentifier")),
                                mount_point: mp,
                            });
                        }
                    }
                }
            }
        }
        let mut stores = Vec::new();
        let (mut model, mut bus, mut internal, mut removable, mut ro, mut size, mut virt) = (
            String::new(),
            Bus::Unknown,
            true,
            false,
            false,
            pnum(d, "Size"),
            false,
        );
        if let Some(raw) = info(&ident)
            && let Ok(iv) = plist::Value::from_reader(std::io::Cursor::new(raw))
            && let Some(i) = iv.as_dictionary()
        {
            model = pstr(i, "MediaName");
            if model.is_empty() {
                model = pstr(i, "IORegistryEntryName");
            }
            internal = pbool(i, "Internal");
            removable = pbool(i, "RemovableMediaOrExternalDevice")
                || pbool(i, "RemovableMedia")
                || pbool(i, "Removable");
            ro = !i
                .get("WritableMedia")
                .and_then(|v| v.as_boolean())
                .unwrap_or(true);
            size = match pnum(i, "TotalSize") {
                0 => pnum(i, "Size").max(size),
                n => n,
            };
            virt = pstr(i, "VirtualOrPhysical") == "Virtual";
            bus = match pstr(i, "BusProtocol").as_str() {
                "USB" => Bus::Usb,
                "Secure Digital" => Bus::Sd,
                "SATA" => Bus::Sata,
                "PCI-Express" | "Apple Fabric" => Bus::Nvme,
                "Disk Image" => Bus::Virtual,
                _ if virt => Bus::Virtual,
                _ => Bus::Unknown,
            };
            if let Some(a) = i.get("APFSPhysicalStores").and_then(|v| v.as_array()) {
                for s in a {
                    if let Some(sd) = pdict(s) {
                        stores.push(whole_of(&pstr(sd, "APFSPhysicalStore")));
                    }
                }
            }
        }
        raws.push(Raw {
            ident: ident.clone(),
            info: DiskInfo {
                id: format!("/dev/{ident}"),
                model,
                serial: String::new(),
                size_bytes: size,
                bus,
                removable,
                internal,
                system: false,
                read_only: ro,
                mounts,
                layout_risk: None,
            },
            stores,
            virtual_disk: virt,
        });
    }
    // A synthesized APFS disk's mounts belong to its physical store's whole disk.
    let moves: Vec<(String, Vec<Mount>)> = raws
        .iter()
        .filter(|r| !r.stores.is_empty())
        .flat_map(|r| {
            r.stores
                .iter()
                .map(|s| (s.clone(), r.info.mounts.clone()))
                .collect::<Vec<_>>()
        })
        .collect();
    for (store, mounts) in moves {
        if let Some(t) = raws.iter_mut().find(|r| r.ident == store) {
            t.info.mounts.extend(mounts);
        }
    }
    let mut out = Vec::new();
    for mut r in raws {
        r.info.system = r
            .info
            .mounts
            .iter()
            .any(|m| is_system_mount(&m.mount_point));
        // A disk image or a synthesized container is not a physical disk to write to.
        if r.virtual_disk && r.info.bus != Bus::Virtual {
            r.info.bus = Bus::Virtual;
        }
        out.push(r.info);
    }
    Ok(out)
}

#[cfg(target_os = "macos")]
fn list_macos() -> Result<Vec<DiskInfo>> {
    use std::process::Command;
    let run = |args: &[&str]| -> Option<Vec<u8>> {
        Command::new("diskutil")
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| o.stdout)
    };
    let list = run(&["list", "-plist"])
        .ok_or_else(|| Error::Unsupported("diskutil list failed".into()))?;
    parse_diskutil(&list, &mut |ident| {
        run(&["info", "-plist", &format!("/dev/{ident}")])
    })
}

// ---------------------------------------------------------------------------------- the trait

#[allow(unused_variables)]
fn raw_path(id: &str) -> String {
    #[cfg(target_os = "macos")]
    {
        if let Some(rest) = id.strip_prefix("/dev/disk") {
            return format!("/dev/rdisk{rest}");
        }
    }
    id.to_string()
}

#[allow(dead_code)]
fn unsupported_here() -> Error {
    Error::Unsupported(
        "writing to a disk of this computer is supported on Linux, macOS and Windows only".into(),
    )
}

fn io_hint(e: std::io::Error) -> Error {
    if e.kind() == std::io::ErrorKind::PermissionDenied {
        Error::Io(std::io::Error::new(
            e.kind(),
            "permission denied: raw disk access needs administrator rights (run with sudo)",
        ))
    } else {
        Error::Io(e)
    }
}

impl HostDisks for RealHostDisks {
    fn expect(&mut self, _confirmed: &DiskInfo) {
        #[cfg(windows)]
        self.win.expect(_confirmed);
    }

    fn release(&mut self, _id: &str) {
        #[cfg(windows)]
        self.win.release(_id);
    }

    fn list(&mut self) -> Result<Vec<DiskInfo>> {
        #[cfg(windows)]
        {
            self.win.list()
        }
        #[cfg(target_os = "linux")]
        {
            list_linux()
        }
        #[cfg(target_os = "macos")]
        {
            list_macos()
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
        {
            Err(unsupported_here())
        }
    }

    fn unmount(&mut self, id: &str) -> Result<()> {
        #[cfg(windows)]
        {
            self.win.unmount(id)
        }
        #[cfg(target_os = "macos")]
        {
            // The disk is the one the guard chose and identified (rules, model, size, serial) just
            // before this call; a program such as Spotlight (mdsync) may hold a volume for a
            // moment, so try again, then force it: for THIS disk only.
            let mut last = String::new();
            for attempt in 1..=UNMOUNT_TRIES {
                let o = std::process::Command::new("diskutil")
                    .args(["unmountDisk", id])
                    .output()
                    .map_err(Error::Io)?;
                if o.status.success() {
                    return Ok(());
                }
                last = String::from_utf8_lossy(&o.stderr).trim().to_string();
                let first = last.lines().next().unwrap_or("").to_string();
                let by = last
                    .lines()
                    .find(|l| l.contains("dissented by"))
                    .unwrap_or("")
                    .to_string();
                self.say(&format!(
                    "Unmounting {id} did not work (try {attempt} of {UNMOUNT_TRIES}): {first} {by}"
                ));
                if attempt < UNMOUNT_TRIES {
                    self.say("Trying again in 2 s (Spotlight or another program may be holding the volume)...");
                    std::thread::sleep(std::time::Duration::from_secs(2));
                }
            }
            let what = self
                .list()?
                .into_iter()
                .find(|d| d.id == id)
                .map(|d| format!("{}, {:.1} GB", d.model.trim(), d.size_bytes as f64 / 1e9))
                .unwrap_or_default();
            self.say(&format!(
                "Forcing the unmount of {id} ({what}): it is the disk chosen and checked above, and nothing on it is needed any more."
            ));
            let o = std::process::Command::new("diskutil")
                .args(["unmountDisk", "force", id])
                .output()
                .map_err(Error::Io)?;
            if !o.status.success() {
                return Err(Error::Refused(format!(
                    "could not unmount {id}, not even forced: {} (first try: {last})",
                    String::from_utf8_lossy(&o.stderr).trim()
                )));
            }
            Ok(())
        }
        #[cfg(target_os = "linux")]
        {
            let me = self.list()?;
            let d = me
                .iter()
                .find(|d| d.id == id)
                .ok_or_else(|| Error::NoDisk(id.into()))?;
            for m in &d.mounts {
                let o = std::process::Command::new("umount")
                    .arg(&m.mount_point)
                    .output()
                    .map_err(Error::Io)?;
                if !o.status.success() {
                    return Err(Error::Refused(format!(
                        "could not unmount {}: {}",
                        m.mount_point,
                        String::from_utf8_lossy(&o.stderr).trim()
                    )));
                }
            }
            Ok(())
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
        {
            let _ = id;
            Err(unsupported_here())
        }
    }

    fn open_read(&mut self, id: &str) -> Result<Box<dyn BlockIo>> {
        #[cfg(windows)]
        {
            self.win.open_read(id)
        }
        #[cfg(not(windows))]
        self.open_read_unix(id)
    }

    fn open_write(&mut self, permit: &WritePermit, id: &str) -> Result<Box<dyn BlockIo>> {
        #[cfg(windows)]
        {
            self.win.open_write(permit, id)
        }
        #[cfg(not(windows))]
        self.open_write_unix(permit, id)
    }

    fn eject(&mut self, id: &str) -> Result<()> {
        #[cfg(windows)]
        {
            self.win.eject(id)
        }
        #[cfg(not(windows))]
        self.eject_unix(id)
    }

    fn set_notice(&mut self, f: Box<dyn FnMut(&str) + Send>) {
        #[cfg(windows)]
        self.win.set_notice(f);
        #[cfg(not(windows))]
        {
            self.notice = Some(f);
        }
    }

    fn is_simulated(&self) -> bool {
        false
    }
}

#[cfg(not(windows))]
impl RealHostDisks {
    fn open_read_unix(&mut self, id: &str) -> Result<Box<dyn BlockIo>> {
        let size = self
            .list()?
            .into_iter()
            .find(|d| d.id == id)
            .ok_or_else(|| Error::NoDisk(id.into()))?
            .size_bytes;
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            Ok(Box::new(
                FileIo::open_raw(std::path::Path::new(&raw_path(id)), false, size).map_err(
                    |e| match e {
                        Error::Io(e) => io_hint(e),
                        e => e,
                    },
                )?,
            ))
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            let _ = size;
            Err(unsupported_here())
        }
    }

    fn open_write_unix(&mut self, _permit: &WritePermit, id: &str) -> Result<Box<dyn BlockIo>> {
        let size = self
            .list()?
            .into_iter()
            .find(|d| d.id == id)
            .ok_or_else(|| Error::NoDisk(id.into()))?
            .size_bytes;
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            Ok(Box::new(
                FileIo::open_raw(std::path::Path::new(&raw_path(id)), true, size).map_err(|e| {
                    match e {
                        Error::Io(e) => io_hint(e),
                        e => e,
                    }
                })?,
            ))
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            let _ = size;
            Err(unsupported_here())
        }
    }

    fn eject_unix(&mut self, id: &str) -> Result<()> {
        #[cfg(target_os = "macos")]
        {
            let _ = std::process::Command::new("diskutil")
                .args(["eject", id])
                .output();
        }
        let _ = id;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LSBLK: &str = r#"{"blockdevices":[
      {"name":"nvme0n1","path":"/dev/nvme0n1","size":512110190592,"rm":false,"hotplug":false,"tran":"nvme","model":"Samsung SSD","vendor":null,"serial":"S1","type":"disk","ro":false,
       "mountpoints":[null],"children":[
         {"name":"nvme0n1p1","path":"/dev/nvme0n1p1","type":"part","mountpoints":["/boot/efi"]},
         {"name":"nvme0n1p2","path":"/dev/nvme0n1p2","type":"part","mountpoints":["/"]}]},
      {"name":"sda","path":"/dev/sda","size":15931539456,"rm":true,"hotplug":true,"tran":"usb","model":"SD/MMC Reader","vendor":"Generic ","serial":"0001","type":"disk","ro":false,
       "mountpoints":[null],"children":[{"name":"sda1","path":"/dev/sda1","type":"part","mountpoints":["/media/ann/bootfs"]}]},
      {"name":"sdb","path":"/dev/sdb","size":"31268536320","rm":"1","hotplug":"1","tran":"usb","model":"RPi-MSD- 0001","vendor":"Linux","serial":null,"type":"disk","ro":"0","mountpoints":[null]},
      {"name":"mmcblk0","path":"/dev/mmcblk0","size":31914983424,"rm":false,"hotplug":false,"tran":null,"model":null,"vendor":null,"serial":null,"type":"disk","ro":false,"mountpoints":[null],
       "children":[{"name":"mmcblk0p2","path":"/dev/mmcblk0p2","type":"part","mountpoints":["/"]}]},
      {"name":"mmcblk0boot0","path":"/dev/mmcblk0boot0","size":4194304,"type":"disk","ro":true,"mountpoints":[null]},
      {"name":"loop0","path":"/dev/loop0","size":1,"type":"loop","mountpoints":["/snap/x"]}]}"#;

    #[test]
    fn lsblk_gives_system_removable_and_gadget_disks_their_facts() {
        let d = parse_lsblk(LSBLK).unwrap();
        let ids: Vec<&str> = d.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(
            ids,
            ["/dev/nvme0n1", "/dev/sda", "/dev/sdb", "/dev/mmcblk0"]
        );
        assert!(d[0].system && d[0].internal && d[0].bus == Bus::Nvme);
        assert!(!d[1].system && d[1].removable && !d[1].internal && d[1].bus == Bus::Usb);
        assert_eq!(d[1].mounts[0].mount_point, "/media/ann/bootfs");
        assert_eq!(d[1].model, "Generic  SD/MMC Reader".replace("  ", " "));
        assert!(
            d[2].model.contains("RPi-MSD") && d[2].size_bytes == 31_268_536_320 && d[2].removable
        );
        assert!(
            d[3].system && d[3].internal && d[3].bus == Bus::Sd,
            "the board's own SD slot holding / is the system disk"
        );
    }

    fn plist_of(body: &str) -> Vec<u8> {
        format!(r#"<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0">{body}</plist>"#)
            .into_bytes()
    }

    #[test]
    fn diskutil_marks_the_disk_behind_the_system_volume_and_the_external_card() {
        let list = plist_of(
            r#"<dict><key>AllDisksAndPartitions</key><array>
            <dict><key>DeviceIdentifier</key><string>disk0</string><key>Size</key><integer>500000000000</integer>
              <key>Partitions</key><array><dict><key>DeviceIdentifier</key><string>disk0s2</string></dict></array></dict>
            <dict><key>DeviceIdentifier</key><string>disk3</string><key>Size</key><integer>494000000000</integer>
              <key>APFSVolumes</key><array><dict><key>DeviceIdentifier</key><string>disk3s1</string><key>MountPoint</key><string>/</string></dict></array></dict>
            <dict><key>DeviceIdentifier</key><string>disk4</string><key>Size</key><integer>15931539456</integer>
              <key>Partitions</key><array><dict><key>DeviceIdentifier</key><string>disk4s1</string><key>MountPoint</key><string>/Volumes/bootfs</string></dict></array></dict>
            </array></dict>"#,
        );
        let mut info = |id: &str| -> Option<Vec<u8>> {
            Some(plist_of(match id {
                "disk0" => r#"<dict><key>Internal</key><true/><key>MediaName</key><string>APPLE SSD</string><key>BusProtocol</key><string>Apple Fabric</string><key>TotalSize</key><integer>500000000000</integer></dict>"#,
                "disk3" => r#"<dict><key>Internal</key><true/><key>VirtualOrPhysical</key><string>Virtual</string><key>APFSPhysicalStores</key><array><dict><key>APFSPhysicalStore</key><string>disk0s2</string></dict></array></dict>"#,
                _ => r#"<dict><key>Internal</key><false/><key>RemovableMediaOrExternalDevice</key><true/><key>MediaName</key><string>Generic STORAGE DEVICE</string><key>BusProtocol</key><string>USB</string><key>TotalSize</key><integer>15931539456</integer><key>WritableMedia</key><true/></dict>"#,
            }).to_vec())
        };
        let d = parse_diskutil(&list, &mut info).unwrap();
        let by = |id: &str| d.iter().find(|x| x.id == id).unwrap();
        assert!(
            by("/dev/disk0").system,
            "the physical disk behind the APFS container that mounts /"
        );
        assert!(by("/dev/disk3").system && by("/dev/disk3").bus == Bus::Virtual);
        let card = by("/dev/disk4");
        assert!(
            !card.system
                && !card.internal
                && card.removable
                && card.bus == Bus::Usb
                && card.size_bytes == 15_931_539_456
        );
        assert_eq!(card.mounts[0].mount_point, "/Volumes/bootfs");
    }
}
