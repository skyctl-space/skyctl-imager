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
//!   is "internal", unless it is an `mmcblk` whose `/sys/block/<name>/device/type` says `SD`: that
//!   is this computer's own SD slot and is offered when it is not the system disk (a Raspberry Pi
//!   that boots from its card has `/` on it, so its card is the system disk and stays refused).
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
    /// Says "asking", "granted" or "denied" when the system is asked for the right to open a disk.
    access: Option<Notice>,
    /// macOS: the disks opened through `authopen` in this run. One authorization sheet per disk
    /// for the whole run (backup, write, read-back share the descriptor).
    #[cfg(unix)]
    opened: std::collections::HashMap<String, std::fs::File>,
    #[cfg(windows)]
    win: crate::hostdisk_win::WinHostDisks,
}

impl RealHostDisks {
    pub fn new() -> RealHostDisks {
        RealHostDisks::default()
    }

    /// Where the back end reports the system's authorization sheet (macOS only).
    pub fn set_access_events(&mut self, f: Box<dyn FnMut(&str) + Send>) {
        self.access = Some(f);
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
    // Without sysfs to say SD from eMMC, no disk is a built-in slot.
    parse_lsblk_with(json, &|_| None)
}

/// As [`parse_lsblk`]; `mmc_type` answers `/sys/block/<name>/device/type` (`SD`, `MMC`) for a disk
/// name. Only an `mmcblk` disk whose type is exactly `SD` is this computer's SD card slot: soldered
/// eMMC says `MMC`, and an answer of `None` leaves the disk refused.
pub fn parse_lsblk_with(
    json: &str,
    mmc_type: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<DiskInfo>> {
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
        let slot = name.starts_with("mmcblk")
            && tran.is_empty()
            && mmc_type(&name).is_some_and(|t| t.trim().eq_ignore_ascii_case("SD"));
        let removable = removable || slot;
        out.push(DiskInfo {
            id: text(&d["path"]),
            model: format!("{} {}", text(&d["vendor"]), text(&d["model"]))
                .trim()
                .to_string(),
            serial: text(&d["serial"]),
            size_bytes: num(&d["size"]),
            bus,
            removable,
            internal: !removable || slot,
            system,
            read_only: flag(&d["ro"]),
            mounts,
            layout_risk: None,
            builtin_slot: slot,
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
            return parse_lsblk_with(&String::from_utf8_lossy(&o.stdout), &|name| {
                std::fs::read_to_string(format!("/sys/block/{name}/device/type")).ok()
            });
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
                builtin_slot: false,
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
        // The Mac's own SD card slot: internal, but the media can be taken out, on the "Secure
        // Digital" protocol. (The boot disk and anything with a system volume are ruled out by
        // `is_builtin_sd_slot`.)
        r.info.builtin_slot =
            r.info.internal && r.info.removable && r.info.bus == Bus::Sd && !r.virtual_disk;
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

/// macOS, and not already root: the disk is opened through `authopen` (see `authopen.rs`).
/// `SKYCTL_IMAGER_AUTHOPEN` (a stand-in program) turns it on anywhere on Unix, for the tests.
#[cfg(unix)]
fn uses_authopen() -> bool {
    if std::env::var_os(crate::authopen::ENV_AUTHOPEN).is_some() {
        return true;
    }
    #[cfg(target_os = "macos")]
    {
        // SAFETY: geteuid has no preconditions.
        unsafe { libc::geteuid() != 0 }
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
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
            if uses_authopen() {
                return self.open_via_authopen(id, size);
            }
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
            if uses_authopen() {
                return self.open_via_authopen(id, size);
            }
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

    /// The disk's descriptor from `authopen`, asked for once per run and shared (open for reading
    /// and writing: a backup, the write and the read-back are all this one). Callers only write
    /// with the guard's permit.
    fn open_via_authopen(&mut self, id: &str, size: u64) -> Result<Box<dyn BlockIo>> {
        if !self.opened.contains_key(id) {
            let program = std::env::var_os(crate::authopen::ENV_AUTHOPEN)
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| std::path::PathBuf::from(crate::authopen::AUTHOPEN));
            if let Some(f) = self.access.as_mut() {
                f("asking");
            }
            match crate::authopen::open_fd(&program, &raw_path(id), libc::O_RDWR) {
                Ok(f) => {
                    if let Some(a) = self.access.as_mut() {
                        a("granted");
                    }
                    self.opened.insert(id.to_string(), f);
                }
                Err(e) => {
                    if let Some(a) = self.access.as_mut() {
                        a("denied");
                    }
                    return Err(Error::Elevation(format!(
                        "macOS did not let this app open the disk ({e}). Nothing was read or written."
                    )));
                }
            }
        }
        let f = self.opened[id].try_clone().map_err(Error::Io)?;
        Ok(Box::new(FileIo::from_open_device(f, size)?))
    }

    fn eject_unix(&mut self, id: &str) -> Result<()> {
        // Our own descriptor must not hold the disk back.
        self.opened.remove(id);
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
    #[cfg(unix)]
    #[test]
    fn a_disk_opened_through_authopen_asks_once_and_the_copies_share_it() {
        use std::os::unix::fs::PermissionsExt;
        let py = ["python3", "python"].into_iter().find(|p| {
            std::process::Command::new(p)
                .args(["-c", "import socket; socket.send_fds"])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        });
        let Some(py) = py else { return };
        let d = tempfile::tempdir().unwrap();
        let disk = d.path().join("disk.img");
        std::fs::write(&disk, vec![5u8; 4096]).unwrap();
        let count = d.path().join("asked");
        let prog = d.path().join("fake-authopen");
        std::fs::write(
            &prog,
            format!(
                "#!/usr/bin/env {py}\nimport os, socket, sys, array\nopen({c:?}, 'a').write('x')\nfd = os.open(sys.argv[4], int(sys.argv[3]))\nsocket.socket(fileno=os.dup(1)).sendmsg([b'x'], [(socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array('i', [fd]))])\n",
                c = count.to_str().unwrap()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&prog, std::fs::Permissions::from_mode(0o755)).unwrap();
        // SAFETY (test): this is the only test that sets this variable.
        unsafe { std::env::set_var(crate::authopen::ENV_AUTHOPEN, &prog) };
        let mut h = RealHostDisks::new();
        let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let ev = events.clone();
        h.set_access_events(Box::new(move |s| ev.lock().unwrap().push(s.to_string())));
        let id = disk.to_str().unwrap();
        let mut a = h.open_via_authopen(id, 4096).unwrap();
        let mut b = h.open_via_authopen(id, 4096).unwrap();
        let mut buf = [0u8; 512];
        a.read_at(512, &mut buf).unwrap();
        assert_eq!(buf[0], 5);
        b.read_at(0, &mut buf).unwrap();
        assert_eq!(std::fs::read_to_string(&count).unwrap(), "x", "asked once");
        assert_eq!(*events.lock().unwrap(), vec!["asking", "granted"]);
        // A refusal is an elevation error, said as such, and reported.
        let none = d.path().join("none");
        std::fs::write(&prog, "#!/bin/sh\necho 'authopen: denied' >&2\nexit 1\n").unwrap();
        let e = h
            .open_via_authopen(none.to_str().unwrap(), 4096)
            .err()
            .unwrap();
        assert!(matches!(e, Error::Elevation(_)), "{e}");
        assert_eq!(events.lock().unwrap().last().unwrap(), "denied");
        unsafe { std::env::remove_var(crate::authopen::ENV_AUTHOPEN) };
    }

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

    // ---------------------------------------------- this computer's own SD card slot (2027-01-02)

    use crate::boxdef::DiskDef;
    use crate::diskguard::{Ctx, evaluate};

    fn card_policy() -> DiskDef {
        DiskDef {
            buses: vec!["usb".into(), "sd".into()],
            min_bytes: 8_000_000_000,
            max_bytes: 2_200_000_000_000,
            model_contains: None,
            fresh_after_rpiboot: false,
        }
    }

    fn codes(d: &DiskInfo) -> Vec<&'static str> {
        let ctx = Ctx {
            baseline: None,
            image_bytes: 0,
        };
        evaluate(&card_policy(), d, &ctx)
            .into_iter()
            .map(|r| r.code)
            .collect()
    }

    /// A synthetic Mac: the boot SSD (APFS container mounting /), the built-in SD slot holding a
    /// card, a second "Secure Digital" disk that holds a system volume, an internal SD-protocol
    /// disk that is not removable, and a USB reader.
    fn mac_disks() -> Vec<DiskInfo> {
        let list = plist_of(
            r#"<dict><key>AllDisksAndPartitions</key><array>
            <dict><key>DeviceIdentifier</key><string>disk0</string><key>Size</key><integer>500000000000</integer></dict>
            <dict><key>DeviceIdentifier</key><string>disk1</string><key>Size</key><integer>494000000000</integer>
              <key>APFSVolumes</key><array><dict><key>DeviceIdentifier</key><string>disk1s1</string><key>MountPoint</key><string>/</string></dict></array></dict>
            <dict><key>DeviceIdentifier</key><string>disk2</string><key>Size</key><integer>63864569856</integer>
              <key>Partitions</key><array><dict><key>DeviceIdentifier</key><string>disk2s1</string><key>MountPoint</key><string>/Volumes/CARD</string></dict></array></dict>
            <dict><key>DeviceIdentifier</key><string>disk3</string><key>Size</key><integer>64000000000</integer>
              <key>Partitions</key><array><dict><key>DeviceIdentifier</key><string>disk3s1</string><key>MountPoint</key><string>/System/Volumes/Data</string></dict></array></dict>
            <dict><key>DeviceIdentifier</key><string>disk4</string><key>Size</key><integer>64000000000</integer></dict>
            <dict><key>DeviceIdentifier</key><string>disk5</string><key>Size</key><integer>15931539456</integer></dict>
            </array></dict>"#,
        );
        let mut info = |id: &str| -> Option<Vec<u8>> {
            Some(plist_of(match id {
                "disk0" => r#"<dict><key>Internal</key><true/><key>RemovableMediaOrExternalDevice</key><false/><key>MediaName</key><string>APPLE SSD</string><key>BusProtocol</key><string>Apple Fabric</string><key>TotalSize</key><integer>500000000000</integer><key>WritableMedia</key><true/></dict>"#,
                "disk1" => r#"<dict><key>Internal</key><true/><key>VirtualOrPhysical</key><string>Virtual</string><key>APFSPhysicalStores</key><array><dict><key>APFSPhysicalStore</key><string>disk0s2</string></dict></array></dict>"#,
                "disk2" => r#"<dict><key>Internal</key><true/><key>Removable</key><true/><key>Ejectable</key><true/><key>RemovableMediaOrExternalDevice</key><true/><key>MediaName</key><string>SD Card Reader</string><key>BusProtocol</key><string>Secure Digital</string><key>VirtualOrPhysical</key><string>Physical</string><key>TotalSize</key><integer>63864569856</integer><key>WritableMedia</key><true/></dict>"#,
                "disk3" => r#"<dict><key>Internal</key><true/><key>RemovableMediaOrExternalDevice</key><true/><key>MediaName</key><string>Odd Reader</string><key>BusProtocol</key><string>Secure Digital</string><key>TotalSize</key><integer>64000000000</integer><key>WritableMedia</key><true/></dict>"#,
                "disk4" => r#"<dict><key>Internal</key><true/><key>RemovableMediaOrExternalDevice</key><false/><key>MediaName</key><string>Soldered Flash</string><key>BusProtocol</key><string>Secure Digital</string><key>TotalSize</key><integer>64000000000</integer><key>WritableMedia</key><true/></dict>"#,
                _ => r#"<dict><key>Internal</key><false/><key>RemovableMediaOrExternalDevice</key><true/><key>MediaName</key><string>Generic STORAGE DEVICE</string><key>BusProtocol</key><string>USB</string><key>TotalSize</key><integer>15931539456</integer><key>WritableMedia</key><true/></dict>"#,
            }).to_vec())
        };
        parse_diskutil(&list, &mut info).unwrap()
    }

    #[test]
    fn a_macs_built_in_sd_slot_is_offered_and_every_other_internal_disk_is_not() {
        let d = mac_disks();
        let by = |id: &str| d.iter().find(|x| x.id == id).unwrap();
        let slot = by("/dev/disk2");
        assert!(slot.internal && slot.removable && slot.bus == Bus::Sd && slot.builtin_slot);
        assert_eq!(codes(slot), Vec::<&str>::new(), "the SD slot is eligible");
        assert!(
            codes(by("/dev/disk0")).contains(&"internal"),
            "the internal SSD"
        );
        assert!(codes(by("/dev/disk0")).contains(&"system_disk"));
        assert!(
            codes(by("/dev/disk4")).contains(&"internal"),
            "internal, SD protocol, but not removable media"
        );
        assert_eq!(
            codes(by("/dev/disk5")),
            Vec::<&str>::new(),
            "a USB reader, as before"
        );
        assert!(!by("/dev/disk5").builtin_slot);
    }

    #[test]
    fn the_boot_disk_is_refused_even_when_it_says_secure_digital() {
        let d = mac_disks();
        // disk3 reports SD, removable and internal but holds a system volume.
        let odd = d.iter().find(|x| x.id == "/dev/disk3").unwrap();
        assert!(odd.builtin_slot && odd.system);
        let c = codes(odd);
        assert!(
            c.contains(&"system_disk") && c.contains(&"internal"),
            "{c:?}"
        );
        // and the one the OS booted from, made to claim SD
        let mut boot = d.iter().find(|x| x.id == "/dev/disk0").unwrap().clone();
        boot.bus = Bus::Sd;
        boot.removable = true;
        boot.builtin_slot = true;
        assert!(codes(&boot).contains(&"internal"));
        assert!(codes(&boot).contains(&"system_disk"));
    }

    #[test]
    fn the_size_rules_still_apply_to_the_sd_slot() {
        let d = mac_disks();
        let mut slot = d.iter().find(|x| x.id == "/dev/disk2").unwrap().clone();
        slot.size_bytes = 4_000_000_000_000;
        assert_eq!(codes(&slot), ["too_large"]);
        slot.size_bytes = 2_000_000_000;
        assert_eq!(codes(&slot), ["too_small"]);
    }

    const LSBLK_LAPTOP: &str = r#"{"blockdevices":[
      {"name":"nvme0n1","path":"/dev/nvme0n1","size":512110190592,"rm":false,"hotplug":false,"tran":"nvme","model":"Synthetic NVMe","vendor":null,"serial":"S0","type":"disk","ro":false,
       "children":[{"name":"nvme0n1p2","path":"/dev/nvme0n1p2","type":"part","mountpoints":["/"]}]},
      {"name":"mmcblk0","path":"/dev/mmcblk0","size":63864569856,"rm":false,"hotplug":false,"tran":null,"model":null,"vendor":null,"serial":null,"type":"disk","ro":false,
       "children":[{"name":"mmcblk0p1","path":"/dev/mmcblk0p1","type":"part","mountpoints":["/media/ann/CARD"]}]},
      {"name":"mmcblk1","path":"/dev/mmcblk1","size":64021856256,"rm":false,"hotplug":false,"tran":null,"model":null,"vendor":null,"serial":null,"type":"disk","ro":false,"mountpoints":[null]}]}"#;

    const LSBLK_PI: &str = r#"{"blockdevices":[
      {"name":"mmcblk0","path":"/dev/mmcblk0","size":63864569856,"rm":false,"hotplug":false,"tran":null,"model":null,"vendor":null,"serial":null,"type":"disk","ro":false,
       "children":[{"name":"mmcblk0p1","path":"/dev/mmcblk0p1","type":"part","mountpoints":["/boot/firmware"]},
                   {"name":"mmcblk0p2","path":"/dev/mmcblk0p2","type":"part","mountpoints":["/"]}]},
      {"name":"sda","path":"/dev/sda","size":15931539456,"rm":true,"hotplug":true,"tran":"usb","model":"SD/MMC Reader","vendor":"Generic ","serial":"0001","type":"disk","ro":false,"mountpoints":[null]}]}"#;

    fn sysfs(name: &str) -> Option<String> {
        match name {
            "mmcblk0" => Some("SD\n".into()),
            "mmcblk1" => Some("MMC\n".into()),
            _ => None,
        }
    }

    #[test]
    fn a_linux_laptops_sd_slot_is_offered_and_its_emmc_and_ssd_are_not() {
        let d = parse_lsblk_with(LSBLK_LAPTOP, &sysfs).unwrap();
        let by = |id: &str| d.iter().find(|x| x.id == id).unwrap();
        assert_eq!(
            codes(by("/dev/mmcblk0")),
            Vec::<&str>::new(),
            "type SD, root elsewhere"
        );
        assert!(by("/dev/mmcblk0").builtin_slot);
        assert!(
            codes(by("/dev/mmcblk1")).contains(&"internal"),
            "soldered eMMC says MMC"
        );
        assert!(codes(by("/dev/nvme0n1")).contains(&"internal"));
        // sysfs says nothing (or the plain parser): refused as before
        let plain = parse_lsblk(LSBLK_LAPTOP).unwrap();
        assert!(
            plain
                .iter()
                .find(|x| x.id == "/dev/mmcblk0")
                .map(|x| codes(x).contains(&"internal"))
                .unwrap()
        );
    }

    #[test]
    fn a_pis_own_card_with_the_root_on_it_is_refused_and_its_usb_reader_is_not() {
        let d = parse_lsblk_with(LSBLK_PI, &sysfs).unwrap();
        let by = |id: &str| d.iter().find(|x| x.id == id).unwrap();
        let own = codes(by("/dev/mmcblk0"));
        assert!(
            own.contains(&"system_disk") && own.contains(&"internal"),
            "{own:?}"
        );
        assert_eq!(codes(by("/dev/sda")), Vec::<&str>::new());
        assert!(!by("/dev/sda").builtin_slot);
    }
}
