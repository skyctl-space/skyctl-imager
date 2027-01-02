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
//! `IOCTL_DISK_GET_DRIVE_GEOMETRY_EX` (size, sector size), `IOCTL_DISK_IS_WRITABLE` and, with read
//! access, `IOCTL_DISK_GET_DRIVE_LAYOUT_EX` (the partition types). Every volume of the system
//! (`FindFirstVolumeW`) is asked which disks it lies on (`IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`,
//! then `IOCTL_STORAGE_GET_DEVICE_NUMBER`) and where it is mounted. A volume that cannot be placed
//! stops the listing, except for the answers that mean "no media" (an empty card reader).
//!
//! What makes a disk "system": the disks of the drive Windows runs from
//! (`GetSystemWindowsDirectoryW`) and of the firmware system partition (the registry value
//! `HKLM\SYSTEM\Setup\SystemPartition`, matched to a volume by its NT name). **If either cannot be
//! found out, no disk is listed at all.** A disk that shares a volume with another disk, carries a
//! dynamic-disk or Storage Spaces partition, or has sectors of another size than 512 bytes is
//! refused with its reason (`layout_risk`).
//!
//! How a disk is written: every volume on it is locked (`FSCTL_LOCK_VOLUME`, tried for 10 seconds,
//! never forced) and dismounted (`FSCTL_DISMOUNT_VOLUME`); the locks are kept until
//! [`HostDisks::eject`] or until this object is dropped, so Windows cannot mount a volume again
//! under a write. What the guard confirmed (model, serial, bus, size, number) is remembered at the
//! lock; the disk is opened with `FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH` and refused
//! unless the OPENED handle says the same, and every held lock still lies on this one disk only.
//! Every access goes through [`AlignedIo`](crate::alignio::AlignedIo). When the writing handle is
//! let go, `IOCTL_DISK_UPDATE_PROPERTIES` on it makes Windows read the new partition table.

use crate::alignio::{AlignedIo, RawDev};
use crate::device::WritePermit;
use crate::hostdisk::{BlockIo, DiskInfo, HostDisks};
use crate::winfacts::{
    Descriptor, IMAGE_SECTOR, Layout, WinDiskFacts, WinVolume, bus_from_code, disk_id, disk_info,
    model_of, parse_device_number, parse_disk_id, parse_drive_layout_ex, parse_geometry_ex,
    parse_storage_descriptor, parse_volume_extents, partition_risk, split_multi_sz,
};
use crate::{Error, Result};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_NO_BUFFERING, FILE_FLAG_WRITE_THROUGH, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FindFirstVolumeW, FindNextVolumeW, FindVolumeClose, GetDriveTypeW,
    GetVolumePathNamesForVolumeNameW, QueryDosDeviceW,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
    IOCTL_DISK_GET_DRIVE_LAYOUT_EX, IOCTL_DISK_IS_WRITABLE, IOCTL_DISK_UPDATE_PROPERTIES,
    IOCTL_STORAGE_GET_DEVICE_NUMBER, IOCTL_STORAGE_QUERY_PROPERTY,
};
use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows_sys::Win32::System::SystemInformation::{GetFirmwareType, GetSystemWindowsDirectoryW};

/// `CTL_CODE(IOCTL_VOLUME_BASE 'V', 0, METHOD_BUFFERED, FILE_ANY_ACCESS)`.
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;
const ERROR_INVALID_FUNCTION: i32 = 1;
const ERROR_FILE_NOT_FOUND: i32 = 2;
const ERROR_PATH_NOT_FOUND: i32 = 3;
const ERROR_ACCESS_DENIED: i32 = 5;
const ERROR_WRITE_PROTECT: i32 = 19;
const ERROR_NOT_READY: i32 = 21;
const ERROR_NOT_SUPPORTED: i32 = 50;
const ERROR_UNRECOGNIZED_VOLUME: i32 = 1005;
const ERROR_NO_MEDIA_IN_DRIVE: i32 = 1112;
const ERROR_UNRECOGNIZED_MEDIA: i32 = 1785;
const ERROR_MORE_DATA: i32 = 234;
const ERROR_INSUFFICIENT_BUFFER: i32 = 122;
const FIRMWARE_TYPE_UEFI: i32 = 2;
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

/// `ioctl` with an output buffer that grows while the answer is `ERROR_MORE_DATA` or
/// `ERROR_INSUFFICIENT_BUFFER` (what a volume's extents answer).
fn ioctl_grow(h: &File, code: u32, input: &[u8], start: usize) -> std::io::Result<Vec<u8>> {
    let mut size = start;
    loop {
        let mut out = vec![0u8; size];
        match ioctl(h, code, input, &mut out) {
            Ok(n) => {
                out.truncate(n);
                return Ok(out);
            }
            Err(e)
                if matches!(
                    e.raw_os_error(),
                    Some(ERROR_MORE_DATA) | Some(ERROR_INSUFFICIENT_BUFFER)
                ) && size < 1 << 20 =>
            {
                size *= 4
            }
            Err(e) => return Err(e),
        }
    }
}

fn os_error(e: &std::io::Error) -> i32 {
    e.raw_os_error().unwrap_or(-1)
}

/// The answers that mean "there is nothing here": a card reader without a card, a volume that went
/// away between being listed and being asked. Nothing else is skipped (`ERROR_INVALID_FUNCTION`
/// is NOT here: a volume that answers it is placed by its device number, or it fails the listing).
fn means_no_media(e: &std::io::Error) -> bool {
    matches!(
        os_error(e),
        ERROR_NOT_READY | ERROR_NO_MEDIA_IN_DRIVE | ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND
    )
}

/// What a disk handle says about the disk it is open on.
struct Identity {
    descriptor: Descriptor,
    size: u64,
    sector: u32,
    number: u32,
}

fn query_descriptor(f: &File) -> std::io::Result<Descriptor> {
    // STORAGE_PROPERTY_QUERY: PropertyId 0 (the device), QueryType 0 (the standard one). The header
    // alone says how long the whole descriptor is.
    let q = [0u8; 12];
    let mut head = [0u8; 8];
    ioctl(f, IOCTL_STORAGE_QUERY_PROPERTY, &q, &mut head)?;
    let size = (u32::from_le_bytes(head[4..8].try_into().unwrap()) as usize).clamp(36, 1 << 16);
    let mut d = vec![0u8; size];
    let got = ioctl(f, IOCTL_STORAGE_QUERY_PROPERTY, &q, &mut d)?;
    parse_storage_descriptor(&d[..got])
        .ok_or_else(|| std::io::Error::other("an unreadable storage descriptor"))
}

fn query_geometry(f: &File) -> std::io::Result<(u64, u32)> {
    let g = ioctl_grow(f, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], 512)?;
    parse_geometry_ex(&g).ok_or_else(|| std::io::Error::other("an unreadable disk geometry"))
}

fn query_number(f: &File) -> std::io::Result<u32> {
    let mut b = [0u8; 12];
    let got = ioctl(f, IOCTL_STORAGE_GET_DEVICE_NUMBER, &[], &mut b)?;
    parse_device_number(&b[..got])
        .ok_or_else(|| std::io::Error::other("an unreadable device number"))
}

fn identity_of(f: &File) -> std::io::Result<Identity> {
    let descriptor = query_descriptor(f)?;
    let (size, sector) = query_geometry(f)?;
    Ok(Identity {
        descriptor,
        size,
        sector,
        number: query_number(f)?,
    })
}

/// The disks of a volume handle: its extents, or (when a volume has none to give) its device number.
fn handle_disks(f: &File) -> std::io::Result<Vec<u32>> {
    match ioctl_grow(f, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[], 8 + 24 * 16) {
        Ok(b) => {
            parse_volume_extents(&b).ok_or_else(|| std::io::Error::other("unreadable disk extents"))
        }
        Err(e) if means_no_media(&e) => Err(e),
        Err(_) => query_number(f).map(|n| vec![n]),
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

/// Every volume that can hold files, with the disks it lies on and where it is mounted. A volume
/// with no media is left out; a volume that cannot be placed for any other reason is an error:
/// without knowing where every volume lies, no disk can be said to be safe.
fn volume_map(held: &HashMap<String, Vec<Locked>>) -> Result<Vec<WinVolume>> {
    // A volume this program holds locked and dismounted is not opened again (it is busy with us):
    // its disks are what were read before the dismount.
    let known: HashMap<&str, &Vec<u32>> = held
        .values()
        .flatten()
        .map(|l| (l.guid_path.as_str(), &l.disks))
        .collect();
    let mut out = Vec::new();
    for guid in volume_names() {
        // SAFETY: the name is NUL terminated.
        let t = unsafe { GetDriveTypeW(wide(&guid).as_ptr()) };
        if matches!(t, DRIVE_REMOTE | DRIVE_CDROM | DRIVE_RAMDISK) {
            continue;
        }
        let placed = match known.get(guid.as_str()) {
            Some(d) => Ok((*d).clone()),
            None => open(guid.trim_end_matches('\\'), 0, 0).and_then(|f| handle_disks(&f)),
        };
        let disks = match placed {
            Ok(d) => d,
            Err(e) if means_no_media(&e) => continue,
            Err(e) => {
                return Err(Error::Refused(format!(
                    "could not tell which disk the volume {guid} lies on ({e}), so no disk is offered"
                )));
            }
        };
        out.push(WinVolume {
            mount_points: mount_points(&guid),
            disks,
            guid_path: guid,
        });
    }
    Ok(out)
}

/// The NT device name of a volume (`\Device\HarddiskVolume3`).
fn nt_name(guid_path: &str) -> Option<String> {
    let dev = guid_path.trim_end_matches('\\').trim_start_matches(r"\\?\");
    let w = wide(dev);
    let mut buf = [0u16; 1024];
    // SAFETY: a NUL-terminated name; the buffer and its length are given together.
    let n = unsafe { QueryDosDeviceW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
    if n == 0 {
        return None;
    }
    split_multi_sz(&buf[..n as usize]).into_iter().next()
}

/// `HKLM\SYSTEM\Setup\SystemPartition`: the NT name of the firmware's system partition.
fn system_partition_name() -> Option<String> {
    let key = wide(r"SYSTEM\Setup");
    let val = wide("SystemPartition");
    let mut buf = [0u16; 512];
    let mut bytes = (buf.len() * 2) as u32;
    // SAFETY: NUL-terminated names; the buffer and its byte length are given together.
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            val.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr() as *mut c_void,
            &mut bytes,
        )
    };
    if r != 0 {
        return None;
    }
    let n = (bytes as usize / 2).min(buf.len());
    split_multi_sz(&buf[..n]).into_iter().next()
}

fn firmware_is_uefi() -> bool {
    let mut t = 0i32;
    // SAFETY: a local out value.
    unsafe { GetFirmwareType(&mut t) != 0 && t == FIRMWARE_TYPE_UEFI }
}

/// The disks that hold the drive Windows runs from and the firmware's system partition. An error
/// here stops every listing: a program that cannot tell where Windows is does not offer any disk.
fn system_disks(volumes: &[WinVolume]) -> std::io::Result<Vec<u32>> {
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
    let f = open(&format!(r"\\.\{}:", b[0] as char), 0, 0)?;
    let mut disks = handle_disks(&f)?;
    if disks.is_empty() {
        return Err(std::io::Error::other("the Windows drive is on no disk"));
    }
    // The firmware's system partition (the EFI system partition, or the active partition of a
    // BIOS machine) may be on another disk than the Windows drive.
    match system_partition_name() {
        Some(nt) => {
            let hit = volumes
                .iter()
                .find(|v| nt_name(&v.guid_path).is_some_and(|n| n.eq_ignore_ascii_case(&nt)));
            match hit {
                Some(v) => disks.extend(v.disks.iter().copied()),
                None => {
                    return Err(std::io::Error::other(format!(
                        "the system partition {nt} is not one of the volumes"
                    )));
                }
            }
        }
        None if firmware_is_uefi() => {
            return Err(std::io::Error::other(
                "this computer starts from UEFI but its system partition is not named in the registry",
            ));
        }
        None => {}
    }
    disks.sort_unstable();
    disks.dedup();
    Ok(disks)
}

/// The partition table with read access (a listing without rights cannot).
fn read_layout(id: &str) -> Layout {
    let f = match open(id, GENERIC_READ, 0) {
        Ok(f) => f,
        Err(e) if os_error(&e) == ERROR_ACCESS_DENIED => return Layout::NeedsRights,
        Err(e) => return Layout::Unreadable(e.to_string()),
    };
    match ioctl_grow(&f, IOCTL_DISK_GET_DRIVE_LAYOUT_EX, &[], 4096) {
        Ok(b) => parse_drive_layout_ex(&b)
            .map(Layout::Known)
            .unwrap_or_else(|| Layout::Unreadable("an unreadable partition layout".into())),
        Err(e) if os_error(&e) == ERROR_ACCESS_DENIED => Layout::NeedsRights,
        // No usable table at all (a blank or foreign disk): there is nothing in it to be a
        // dynamic disk.
        Err(e)
            if matches!(
                os_error(&e),
                ERROR_INVALID_FUNCTION
                    | ERROR_NOT_SUPPORTED
                    | ERROR_UNRECOGNIZED_VOLUME
                    | ERROR_UNRECOGNIZED_MEDIA
            ) =>
        {
            Layout::Known(vec![])
        }
        Err(e) => Layout::Unreadable(e.to_string()),
    }
}

struct Locked {
    guid_path: String,
    /// Held open: closing it releases the lock.
    _handle: File,
    /// The disks the volume lies on, read BEFORE it was dismounted (a dismounted volume may no
    /// longer answer for its extents).
    disks: Vec<u32>,
}

/// A raw disk opened for the aligned layer. Let go of after a write, it asks Windows to read the
/// new partition table, on the same handle.
struct WinDev {
    file: File,
    write: bool,
}

impl RawDev for WinDev {
    fn read_exact_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.read_exact(buf)
    }
    fn write_all_at(&mut self, offset: u64, buf: &[u8]) -> std::io::Result<()> {
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.write_all(buf)
    }
    fn sync(&mut self) -> std::io::Result<()> {
        // A read-only handle has nothing to flush (and Windows refuses it).
        if self.write {
            self.file.sync_all()
        } else {
            Ok(())
        }
    }
}

impl Drop for WinDev {
    fn drop(&mut self) {
        if self.write {
            let _ = ioctl(&self.file, IOCTL_DISK_UPDATE_PROPERTIES, &[], &mut []);
        }
    }
}

#[derive(Default)]
pub struct WinHostDisks {
    /// The volumes this program holds locked and dismounted, by disk id.
    locked: HashMap<String, Vec<Locked>>,
    /// The disk as the guard saw it when its volumes were locked, by disk id.
    confirmed: HashMap<String, DiskInfo>,
    /// What the guard confirmed right before `unmount` (kept until `release` or `eject`).
    expected: Option<DiskInfo>,
    pub notice: Option<Box<dyn FnMut(&str) + Send>>,
}

fn same_disk(info: &DiskInfo, now: &Identity) -> bool {
    info.size_bytes == now.size
        && info.model == model_of(&now.descriptor)
        && info.serial == now.descriptor.serial
        && info.bus == bus_from_code(now.descriptor.bus_type)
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

    fn read_facts(n: u32, volumes: &[WinVolume]) -> Option<WinDiskFacts> {
        let id = disk_id(n);
        let f = open(&id, 0, 0).ok()?;
        let ident = identity_of(&f).ok()?;
        // The disk the system calls N must be N.
        if ident.number != n {
            return None;
        }
        // IS_WRITABLE needs read access; where that is refused the write open will say so.
        let read_only = open(&id, GENERIC_READ, 0)
            .ok()
            .and_then(|h| ioctl(&h, IOCTL_DISK_IS_WRITABLE, &[], &mut []).err())
            .is_some_and(|e| os_error(&e) == ERROR_WRITE_PROTECT);
        Some(WinDiskFacts {
            number: n,
            descriptor: ident.descriptor,
            size_bytes: ident.size,
            read_only,
            volumes: volumes
                .iter()
                .filter(|v| v.disks.contains(&n))
                .cloned()
                .collect(),
            sector_size: ident.sector,
            layout: read_layout(&id),
        })
    }

    fn locked_guids(&self, id: &str) -> HashSet<String> {
        self.locked
            .get(id)
            .map(|v| v.iter().map(|l| l.guid_path.clone()).collect())
            .unwrap_or_default()
    }

    fn access_error(e: std::io::Error) -> Error {
        if os_error(&e) == ERROR_ACCESS_DENIED {
            Error::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "permission denied: raw disk access needs administrator rights (use --elevate, or run from a terminal opened as administrator)",
            ))
        } else {
            Error::Io(e)
        }
    }

    /// Opens the disk; whatever fails, the locks held for it are let go.
    fn open_disk(&mut self, id: &str, write: bool) -> Result<Box<dyn BlockIo>> {
        let r = self.open_disk_inner(id, write);
        if r.is_err() {
            self.locked.remove(id);
            self.confirmed.remove(id);
        }
        r
    }

    fn open_disk_inner(&mut self, id: &str, write: bool) -> Result<Box<dyn BlockIo>> {
        let n = parse_disk_id(id).ok_or_else(|| Error::NoDisk(id.into()))?;
        let confirmed = self.confirmed.get(id).cloned();
        if write && confirmed.is_none() {
            return Err(Error::Refused(format!(
                "{id} was not checked and locked by this program first; nothing was opened or written"
            )));
        }
        let access = if write {
            GENERIC_READ | GENERIC_WRITE
        } else {
            GENERIC_READ
        };
        let f = open(id, access, FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH)
            .map_err(Self::access_error)?;
        // What is OPEN now must be what was confirmed: a PhysicalDriveN number can go to another
        // disk when the first one is unplugged and another plugged during the lock retries.
        let now = identity_of(&f)?;
        let result = (|| {
            if now.number != n {
                return Err(Error::Refused(format!(
                    "{id} is open on disk {} instead; nothing was written",
                    now.number
                )));
            }
            if now.sector != IMAGE_SECTOR {
                return Err(Error::Refused(format!(
                    "{id} has {}-byte sectors; the images are laid out for 512-byte sectors",
                    now.sector
                )));
            }
            match &confirmed {
                Some(info) if !same_disk(info, &now) => {
                    return Err(Error::Refused(format!(
                        "{id} is not the disk that was chosen and checked any more (its model, serial, bus or size changed); nothing was written"
                    )));
                }
                Some(_) => {}
                None => {
                    let listed = self
                        .list()?
                        .into_iter()
                        .find(|d| d.id == id)
                        .ok_or_else(|| Error::NoDisk(id.into()))?;
                    if !same_disk(&listed, &now) {
                        return Err(Error::Refused(format!(
                            "{id} changed while it was being opened"
                        )));
                    }
                }
            }
            if write {
                // Every lock held still lies on this disk and on no other, and no volume of the
                // disk is without one.
                for l in self.locked.get(id).into_iter().flatten() {
                    if l.disks != [n] {
                        return Err(Error::Refused(format!(
                            "a locked volume of {id} lies on {:?}, not on this disk alone; nothing was written",
                            l.disks
                        )));
                    }
                }
                let held = self.locked_guids(id);
                for v in volume_map(&self.locked)? {
                    if v.disks.contains(&n) && !held.contains(&v.guid_path) {
                        return Err(Error::Refused(format!(
                            "{id} still has the volume {} unlocked; nothing was opened or written",
                            v.mount_points.first().unwrap_or(&v.guid_path)
                        )));
                    }
                }
            }
            Ok(())
        })();
        if let Err(e) = result {
            return Err(e);
        }
        let dev = WinDev { file: f, write };
        Ok(Box::new(AlignedIo::new(dev, now.size, now.sector)?))
    }
}

impl HostDisks for WinHostDisks {
    fn list(&mut self) -> Result<Vec<DiskInfo>> {
        let volumes = volume_map(&self.locked)?;
        let system = system_disks(&volumes).map_err(|e| {
            Error::Unsupported(format!(
                "could not tell which disk Windows runs from ({e}), so no disk is offered"
            ))
        })?;
        let mut out = Vec::new();
        for n in 0..MAX_DISKS {
            if let Some(f) = Self::read_facts(n, &volumes) {
                let locked = self.locked_guids(&disk_id(n));
                out.push(disk_info(&f, &system, &locked));
            }
        }
        Ok(out)
    }

    fn expect(&mut self, confirmed: &DiskInfo) {
        self.expected = Some(confirmed.clone());
    }

    fn release(&mut self, id: &str) {
        self.expected = None;
        self.locked.remove(id);
        self.confirmed.remove(id);
    }

    fn unmount(&mut self, id: &str) -> Result<()> {
        let n = parse_disk_id(id).ok_or_else(|| Error::NoDisk(id.into()))?;
        let expected = self
            .expected
            .clone()
            .filter(|e| e.id == id)
            .ok_or_else(|| {
                Error::Refused(format!(
                    "{id} was not confirmed by the disk guard first; nothing was unmounted"
                ))
            })?;
        let volumes = volume_map(&self.locked)?;
        let system = system_disks(&volumes).map_err(|e| {
            Error::Refused(format!("could not tell which disk Windows runs from: {e}"))
        })?;
        // The disk is the one the guard chose and identified just before this call. Windows
        // itself is never unmounted, nor a disk that shares anything with another disk.
        let facts = Self::read_facts(n, &volumes).ok_or_else(|| Error::NoDisk(id.into()))?;
        let mut info = disk_info(&facts, &system, &HashSet::new());
        // The write step needs the partition table with rights: a listing that could not read it
        // is not enough.
        match read_layout(id) {
            Layout::Known(p) => info.layout_risk = info.layout_risk.or_else(|| partition_risk(&p)),
            Layout::NeedsRights => {
                return Err(Self::access_error(std::io::Error::from_raw_os_error(
                    ERROR_ACCESS_DENIED,
                )));
            }
            Layout::Unreadable(e) => {
                return Err(Error::Refused(format!(
                    "the partition table of {id} could not be read ({e}); nothing was written"
                )));
            }
        }
        // The disk read now is the disk the guard confirmed.
        if info.key() != expected.key() {
            return Err(Error::Refused(format!(
                "{id} is not the disk that was chosen any more; nothing was unmounted"
            )));
        }
        if info.system || system.contains(&n) {
            return Err(Error::Refused(format!("{id} holds the running Windows")));
        }
        if let Some(why) = &info.layout_risk {
            return Err(Error::Refused(format!("{id} is not safe to write: {why}")));
        }
        let held = self.locked_guids(id);
        // Locks made in this call are let go if any step fails (nothing is half locked).
        let mut fresh: Vec<Locked> = Vec::new();
        for v in volumes.iter().filter(|v| v.disks.contains(&n)) {
            if held.contains(&v.guid_path) {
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
            fresh.push(Locked {
                guid_path: v.guid_path.clone(),
                _handle: f,
                disks: v.disks.clone(),
            });
        }
        self.locked.entry(id.to_string()).or_default().extend(fresh);
        self.confirmed.insert(id.to_string(), expected);
        Ok(())
    }

    fn open_read(&mut self, id: &str) -> Result<Box<dyn BlockIo>> {
        self.open_disk(id, false)
    }

    fn open_write(&mut self, _permit: &WritePermit, id: &str) -> Result<Box<dyn BlockIo>> {
        self.open_disk(id, true)
    }

    fn eject(&mut self, id: &str) -> Result<()> {
        // The new partition table was announced when the writing handle was let go; now the
        // volumes are let go too.
        self.expected = None;
        self.locked.remove(id);
        self.confirmed.remove(id);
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
        let volumes = volume_map(&HashMap::new()).unwrap();
        let sys = system_disks(&volumes).unwrap();
        let policy = crate::boxdef::DiskDef {
            min_bytes: 0,
            min_label_gb: None,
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
                assert!(
                    d.system || d.layout_risk.is_some(),
                    "{} holds Windows",
                    d.id
                );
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
        let volumes = volume_map(&HashMap::new()).unwrap();
        let sys = system_disks(&volumes).unwrap();
        // Without the guard's confirmation nothing is unmounted.
        let e = h.unmount(&disk_id(sys[0])).unwrap_err();
        assert!(e.to_string().contains("not confirmed"), "{e}");
        let listed = h.list().unwrap();
        let sysinfo = listed.iter().find(|d| d.id == disk_id(sys[0])).unwrap();
        h.expect(sysinfo);
        let e = h.unmount(&disk_id(sys[0])).unwrap_err();
        assert!(
            e.to_string().contains("running Windows") || e.to_string().contains("not safe"),
            "{e}"
        );
        assert!(h.locked.is_empty());
        // Not a physical drive id at all.
        assert!(h.unmount(r"\\.\C:").is_err());
        assert!(h.open_read(r"\\.\C:").is_err());
        // The same, through the CLI's back end (it must forward `expect`).
        let mut r = crate::hostdisk_real::RealHostDisks::new();
        let e = r.unmount(&disk_id(sys[0])).unwrap_err();
        assert!(e.to_string().contains("not confirmed"), "{e}");
        r.expect(sysinfo);
        let e = r.unmount(&disk_id(sys[0])).unwrap_err();
        assert!(e.to_string().contains("running Windows"), "{e}");
        r.release(&disk_id(sys[0]));
        // A write needs the disk to have been checked and locked first.
        let permit = unsafe { std::mem::transmute::<(), WritePermit>(()) };
        let e = h.open_write(&permit, &disk_id(sys[0])).err().unwrap();
        assert!(
            e.to_string().contains("locked by this program first"),
            "{e}"
        );
    }

    #[test]
    fn the_system_partition_is_found_and_belongs_to_a_listed_volume() {
        // The CI runner starts from UEFI or BIOS: either way the call must not fail, and where the
        // registry names the partition, a volume answers to that name.
        let volumes = volume_map(&HashMap::new()).unwrap();
        if let Some(nt) = system_partition_name() {
            assert!(
                volumes
                    .iter()
                    .any(|v| nt_name(&v.guid_path).is_some_and(|n| n.eq_ignore_ascii_case(&nt))),
                "{nt}"
            );
        }
        assert!(system_disks(&volumes).is_ok());
    }
}
