//! The real host disks on Windows: `\\.\PhysicalDriveN` through `DeviceIoControl`.
//!
//! NEVER RUN BY ITS AUTHORS ON A REAL WINDOWS COMPUTER when this was written: what is parsed is
//! tested on fixtures that follow the layouts of winioctl.h (`winfacts.rs`), the aligned reads and
//! writes are tested on a device that refuses anything unaligned (`alignio.rs`); the calls
//! themselves only compile in CI. Nothing here is used unless the person passes `--real-disks`
//! (or `--real-usb` for the CM4).
//!
//! How a disk is found: every `\\.\PhysicalDrive0` to `63` that opens with no access rights is asked
//! `IOCTL_STORAGE_QUERY_PROPERTY` (vendor, product, serial, bus type, removable media),
//! `IOCTL_DISK_GET_DRIVE_GEOMETRY_EX` (size, sector size) and `IOCTL_DISK_IS_WRITABLE`. Every
//! volume of the system (`FindFirstVolumeW`) is asked which disks it lies on
//! (`IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`) and where it is mounted. The disk of the drive Windows
//! runs from (`GetSystemWindowsDirectoryW`) is the system disk; **if that cannot be found out, no
//! disk is listed at all.**
//!
//! How a disk is written: every volume on it is locked (`FSCTL_LOCK_VOLUME`, tried for 10 seconds,
//! never forced) and dismounted (`FSCTL_DISMOUNT_VOLUME`); the locks are kept until
//! [`HostDisks::eject`] or until this object is dropped, so Windows cannot mount a volume again
//! under a write. The disk is then opened with `FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH`
//! and every access goes through [`AlignedIo`](crate::alignio::AlignedIo). After the write,
//! `IOCTL_DISK_UPDATE_PROPERTIES` makes Windows read the new partition table.

use crate::alignio::{AlignedIo, StdDev};
use crate::device::WritePermit;
use crate::hostdisk::{BlockIo, DiskInfo, HostDisks};
use crate::winfacts::{
    WinDiskFacts, WinVolume, disk_id, disk_info, parse_disk_id, parse_geometry_ex,
    parse_storage_descriptor, parse_volume_extents, split_multi_sz,
};
use crate::{Error, Result};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_NO_BUFFERING, FILE_FLAG_WRITE_THROUGH, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FindFirstVolumeW, FindNextVolumeW, FindVolumeClose, GetDriveTypeW,
    GetVolumePathNamesForVolumeNameW,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    FSCTL_ALLOW_EXTENDED_DASD_IO, FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME,
    IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, IOCTL_DISK_IS_WRITABLE, IOCTL_DISK_UPDATE_PROPERTIES,
    IOCTL_STORAGE_QUERY_PROPERTY,
};
use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;

/// `CTL_CODE(IOCTL_VOLUME_BASE 'V', 0, METHOD_BUFFERED, FILE_ANY_ACCESS)`.
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;
const ERROR_ACCESS_DENIED: i32 = 5;
const ERROR_WRITE_PROTECT: i32 = 19;
const ERROR_MORE_DATA: i32 = 234;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;
const DRIVE_RAMDISK: u32 = 6;
/// `\\.\PhysicalDrive0` to `63` are looked at (Windows numbers them from 0, with gaps).
const MAX_DISKS: u32 = 64;
/// A volume is asked to lock this many times, a second apart.
const LOCK_TRIES: u32 = 10;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn open(path: &str, access: u32, flags: u32) -> std::io::Result<File> {
    OpenOptions::new()
        .access_mode(access)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(flags)
        .open(path)
}

/// `DeviceIoControl` with buffers; returns the bytes the system put in `out`.
fn ioctl(h: &File, code: u32, input: &[u8], out: &mut [u8]) -> std::io::Result<usize> {
    let mut returned = 0u32;
    // SAFETY: the handle is open for the life of the call; the pointers and lengths are those of
    // the two slices (null with length 0 when empty).
    let ok = unsafe {
        DeviceIoControl(
            h.as_raw_handle() as HANDLE,
            code,
            if input.is_empty() {
                null()
            } else {
                input.as_ptr() as *const c_void
            },
            input.len() as u32,
            if out.is_empty() {
                null_mut()
            } else {
                out.as_mut_ptr() as *mut c_void
            },
            out.len() as u32,
            &mut returned,
            null_mut(),
        )
    };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(returned as usize)
    }
}

/// The names of every volume of the system (`\\?\Volume{guid}\`).
fn volume_names() -> Vec<String> {
    let mut out = Vec::new();
    let mut buf = [0u16; 260];
    // SAFETY: the buffer and its length are given together.
    let h = unsafe { FindFirstVolumeW(buf.as_mut_ptr(), buf.len() as u32) };
    if h == INVALID_HANDLE_VALUE {
        return out;
    }
    loop {
        let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        out.push(String::from_utf16_lossy(&buf[..n]));
        // SAFETY: as above, with the handle the search returned.
        if unsafe { FindNextVolumeW(h, buf.as_mut_ptr(), buf.len() as u32) } == 0 {
            break;
        }
    }
    // SAFETY: the handle is the search's.
    unsafe { FindVolumeClose(h) };
    out
}

/// Where a volume is reachable (`E:\`, a folder).
fn mount_points(guid_path: &str) -> Vec<String> {
    let name = wide(guid_path);
    let mut buf = vec![0u16; 1024];
    for _ in 0..3 {
        let mut ret = 0u32;
        // SAFETY: the name is NUL terminated; the buffer and its length are given together.
        let ok = unsafe {
            GetVolumePathNamesForVolumeNameW(
                name.as_ptr(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut ret,
            )
        };
        if ok != 0 {
            return split_multi_sz(&buf);
        }
        if std::io::Error::last_os_error().raw_os_error() == Some(ERROR_MORE_DATA) {
            buf = vec![0u16; (ret as usize).max(buf.len() * 2)];
        } else {
            break;
        }
    }
    Vec::new()
}

/// The disks a volume (or a drive letter: `\\.\C:`) lies on.
fn extents_of(path: &str) -> std::io::Result<Vec<u32>> {
    let f = open(path, 0, 0)?;
    let mut size = 8 + 24 * 16;
    loop {
        let mut out = vec![0u8; size];
        match ioctl(&f, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[], &mut out) {
            Ok(_) => {
                return parse_volume_extents(&out)
                    .ok_or_else(|| std::io::Error::other("unreadable disk extents"));
            }
            Err(e) if e.raw_os_error() == Some(ERROR_MORE_DATA) && size < 1 << 20 => size *= 4,
            Err(e) => return Err(e),
        }
    }
}

/// The disks that hold the drive Windows runs from. An error here stops every listing: a program
/// that cannot tell where Windows is does not offer any disk.
fn system_disks() -> std::io::Result<Vec<u32>> {
    let mut buf = [0u16; 260];
    // SAFETY: the buffer and its length are given together.
    let n = unsafe { GetSystemWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n < 2 || n > buf.len() {
        return Err(std::io::Error::other("no Windows directory"));
    }
    let dir = String::from_utf16_lossy(&buf[..n]);
    let b = dir.as_bytes();
    if !(b[0].is_ascii_alphabetic() && b[1] == b':') {
        return Err(std::io::Error::other(format!(
            "the Windows directory {dir} is not on a drive letter"
        )));
    }
    let disks = extents_of(&format!(r"\\.\{}:", b[0] as char))?;
    if disks.is_empty() {
        return Err(std::io::Error::other("the Windows drive is on no disk"));
    }
    Ok(disks)
}

struct Locked {
    guid_path: String,
    _handle: File,
}

#[derive(Default)]
pub struct WinHostDisks {
    /// The volumes this program holds locked and dismounted, by disk id.
    locked: HashMap<String, Vec<Locked>>,
    pub notice: Option<Box<dyn FnMut(&str) + Send>>,
}

impl WinHostDisks {
    pub fn new() -> WinHostDisks {
        WinHostDisks::default()
    }

    fn say(&mut self, m: &str) {
        if let Some(f) = self.notice.as_mut() {
            f(m);
        }
    }

    /// Every volume that can hold files, with the disks it lies on and where it is mounted.
    fn volume_map(&self) -> Vec<(WinVolume, Vec<u32>)> {
        let mut out = Vec::new();
        for guid in volume_names() {
            // SAFETY: the name is NUL terminated.
            let t = unsafe { GetDriveTypeW(wide(&guid).as_ptr()) };
            if matches!(t, DRIVE_REMOTE | DRIVE_CDROM | DRIVE_RAMDISK) {
                continue;
            }
            // A volume with no media (an empty card reader) has no extents: it is on no disk.
            let Ok(disks) = extents_of(guid.trim_end_matches('\\')) else {
                continue;
            };
            out.push((
                WinVolume {
                    mount_points: mount_points(&guid),
                    guid_path: guid,
                },
                disks,
            ));
        }
        out
    }

    fn read_facts(n: u32, volumes: &[(WinVolume, Vec<u32>)]) -> Option<WinDiskFacts> {
        let id = disk_id(n);
        let f = open(&id, 0, 0).ok()?;
        // STORAGE_PROPERTY_QUERY: PropertyId 0 (the device), QueryType 0 (the standard one).
        let q = [0u8; 12];
        let mut d = vec![0u8; 1024];
        let got = ioctl(&f, IOCTL_STORAGE_QUERY_PROPERTY, &q, &mut d).ok()?;
        let descriptor = parse_storage_descriptor(&d[..got])?;
        let mut g = [0u8; 128];
        let got = ioctl(&f, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], &mut g).ok()?;
        let (size_bytes, _) = parse_geometry_ex(&g[..got])?;
        // IS_WRITABLE needs read access; where that is refused the write open will say so.
        let read_only = open(&id, GENERIC_READ, 0)
            .ok()
            .and_then(|h| ioctl(&h, IOCTL_DISK_IS_WRITABLE, &[], &mut []).err())
            .is_some_and(|e| e.raw_os_error() == Some(ERROR_WRITE_PROTECT));
        Some(WinDiskFacts {
            number: n,
            descriptor,
            size_bytes,
            read_only,
            volumes: volumes
                .iter()
                .filter(|(_, disks)| disks.contains(&n))
                .map(|(v, _)| v.clone())
                .collect(),
        })
    }

    fn locked_guids(&self, id: &str) -> HashSet<String> {
        self.locked
            .get(id)
            .map(|v| v.iter().map(|l| l.guid_path.clone()).collect())
            .unwrap_or_default()
    }

    fn access_error(e: std::io::Error) -> Error {
        if e.raw_os_error() == Some(ERROR_ACCESS_DENIED) {
            Error::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "permission denied: raw disk access needs administrator rights (use --elevate, or run from a terminal opened as administrator)",
            ))
        } else {
            Error::Io(e)
        }
    }

    fn open_disk(&mut self, id: &str, write: bool) -> Result<Box<dyn BlockIo>> {
        let n = parse_disk_id(id).ok_or_else(|| Error::NoDisk(id.into()))?;
        let listed = self
            .list()?
            .into_iter()
            .find(|d| d.id == id)
            .ok_or_else(|| Error::NoDisk(id.into()))?;
        if write {
            // Every volume of the disk is locked by us, or the disk is not opened.
            let held = self.locked_guids(id);
            for (v, disks) in self.volume_map() {
                if disks.contains(&n) && !held.contains(&v.guid_path) {
                    return Err(Error::Refused(format!(
                        "{id} still has the volume {} unlocked; nothing was opened or written",
                        v.mount_points.first().unwrap_or(&v.guid_path)
                    )));
                }
            }
        }
        let access = if write {
            GENERIC_READ | GENERIC_WRITE
        } else {
            GENERIC_READ
        };
        let f = open(id, access, FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH)
            .map_err(Self::access_error)?;
        if write {
            // Lets a write reach sectors a file system once owned. Not every disk knows it.
            let _ = ioctl(&f, FSCTL_ALLOW_EXTENDED_DASD_IO, &[], &mut []);
        }
        let mut g = [0u8; 128];
        let got = ioctl(&f, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], &mut g)?;
        let (size, sector) = parse_geometry_ex(&g[..got])
            .ok_or_else(|| Error::Refused(format!("{id} reports a size nobody can use")))?;
        if size != listed.size_bytes {
            return Err(Error::Refused(format!(
                "{id} is not the size that was listed any more"
            )));
        }
        let dev = StdDev {
            file: f,
            // A read-only handle has nothing to flush (and Windows refuses it).
            sync: Box::new(move |f: &mut File| if write { f.sync_all() } else { Ok(()) }),
        };
        Ok(Box::new(AlignedIo::new(dev, size, sector)?))
    }
}

impl HostDisks for WinHostDisks {
    fn list(&mut self) -> Result<Vec<DiskInfo>> {
        let system = system_disks().map_err(|e| {
            Error::Unsupported(format!(
                "could not tell which disk Windows runs from ({e}), so no disk is offered"
            ))
        })?;
        let volumes = self.volume_map();
        let mut out = Vec::new();
        for n in 0..MAX_DISKS {
            if let Some(f) = Self::read_facts(n, &volumes) {
                let locked = self.locked_guids(&disk_id(n));
                out.push(disk_info(&f, &system, &locked));
            }
        }
        Ok(out)
    }

    fn unmount(&mut self, id: &str) -> Result<()> {
        let n = parse_disk_id(id).ok_or_else(|| Error::NoDisk(id.into()))?;
        let system = system_disks().map_err(|e| {
            Error::Refused(format!("could not tell which disk Windows runs from: {e}"))
        })?;
        let volumes = self.volume_map();
        // The disk is the one the guard chose and identified just before this call. Windows itself
        // is never unmounted, whatever was chosen.
        if system.contains(&n)
            || volumes
                .iter()
                .any(|(_, d)| d.contains(&n) && d.iter().any(|x| system.contains(x)))
        {
            return Err(Error::Refused(format!("{id} holds the running Windows")));
        }
        let held = self.locked_guids(id);
        for (v, disks) in volumes {
            if !disks.contains(&n) || held.contains(&v.guid_path) {
                continue;
            }
            let what = v
                .mount_points
                .first()
                .cloned()
                .unwrap_or_else(|| v.guid_path.clone());
            self.say(&format!("Locking and dismounting {what} ({id})."));
            let f = open(
                v.guid_path.trim_end_matches('\\'),
                GENERIC_READ | GENERIC_WRITE,
                0,
            )
            .map_err(Self::access_error)?;
            let mut last = None;
            for attempt in 1..=LOCK_TRIES {
                match ioctl(&f, FSCTL_LOCK_VOLUME, &[], &mut []) {
                    Ok(_) => {
                        last = None;
                        break;
                    }
                    Err(e) => {
                        last = Some(e);
                        if attempt < LOCK_TRIES {
                            self.say(&format!(
                                "{what} is in use (try {attempt} of {LOCK_TRIES}); trying again in 1 s. Close any window or program that shows it."
                            ));
                            std::thread::sleep(std::time::Duration::from_secs(1));
                        }
                    }
                }
            }
            if let Some(e) = last {
                return Err(Error::Refused(format!(
                    "could not lock {what}: {e}. A program is using it: close File Explorer windows and anything that reads the card, then try again. Nothing was written."
                )));
            }
            ioctl(&f, FSCTL_DISMOUNT_VOLUME, &[], &mut []).map_err(|e| {
                Error::Refused(format!(
                    "could not dismount {what}: {e}. Nothing was written."
                ))
            })?;
            self.locked.entry(id.to_string()).or_default().push(Locked {
                guid_path: v.guid_path,
                _handle: f,
            });
        }
        Ok(())
    }

    fn open_read(&mut self, id: &str) -> Result<Box<dyn BlockIo>> {
        self.open_disk(id, false)
    }

    fn open_write(&mut self, _permit: &WritePermit, id: &str) -> Result<Box<dyn BlockIo>> {
        self.open_disk(id, true)
    }

    fn eject(&mut self, id: &str) -> Result<()> {
        // Windows reads the new partition table, then the volumes are let go.
        if parse_disk_id(id).is_some()
            && let Ok(f) = open(id, GENERIC_READ | GENERIC_WRITE, 0)
        {
            let _ = ioctl(&f, IOCTL_DISK_UPDATE_PROPERTIES, &[], &mut []);
        }
        self.locked.remove(id);
        Ok(())
    }

    fn set_notice(&mut self, f: Box<dyn FnMut(&str) + Send>) {
        self.notice = Some(f);
    }

    fn is_simulated(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs on the Windows CI runner only: the real calls, read only. It lists the disks of the
    /// runner and checks the rules about what it must never offer.
    #[test]
    fn the_runners_own_disks_list_and_the_system_disk_is_never_a_candidate() {
        let mut h = WinHostDisks::new();
        let disks = h.list().expect("listing disks");
        assert!(!disks.is_empty(), "a runner has at least its system disk");
        let sys = system_disks().unwrap();
        let policy = crate::boxdef::DiskDef {
            min_bytes: 0,
            max_bytes: u64::MAX,
            model_contains: None,
            fresh_after_rpiboot: false,
            buses: vec!["usb".into(), "sd".into(), "sata".into(), "nvme".into()],
        };
        let mut saw_system = false;
        for d in &disks {
            let n = parse_disk_id(&d.id).unwrap();
            if sys.contains(&n) {
                saw_system = true;
                assert!(d.system, "{} holds Windows", d.id);
                let why = crate::diskguard::evaluate(
                    &policy,
                    d,
                    &crate::diskguard::Ctx {
                        baseline: None,
                        image_bytes: 0,
                    },
                );
                assert!(why.iter().any(|r| r.code == "system_disk"));
            }
        }
        assert!(saw_system, "the disk of the Windows drive is listed");
    }

    #[test]
    fn unmounting_or_opening_the_system_disk_is_refused_before_anything_happens() {
        let mut h = WinHostDisks::new();
        let sys = system_disks().unwrap();
        let e = h.unmount(&disk_id(sys[0])).unwrap_err();
        assert!(e.to_string().contains("running Windows"), "{e}");
        assert!(h.locked.is_empty());
        // Not a physical drive id at all.
        assert!(h.unmount(r"\\.\C:").is_err());
        assert!(h.open_read(r"\\.\C:").is_err());
    }
}
