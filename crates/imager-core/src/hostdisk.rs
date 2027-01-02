//! Disks of THIS computer, for the whole-disk boxes (an SD card or USB drive for a plain
//! Raspberry Pi, the CM4's eMMC once rpiboot made it appear as a USB disk).
//!
//! Three things live here: what a disk looks like to the rules ([`DiskInfo`]), the one seam
//! between the rules and the operating system ([`HostDisks`]: list, unmount, open) and byte
//! access to an opened disk ([`BlockIo`]). The rules are in `diskguard.rs`: nothing outside it
//! can open a disk for writing, because [`HostDisks::open_write`] needs a [`WritePermit`].
//!
//! There are three implementations of [`HostDisks`]: the real one for Linux and macOS
//! (`hostdisk_real.rs`; Windows answers `unsupported`), the file-backed simulated one
//! (`simdisk.rs`, used by every test and by `--sim-disks`).

use crate::device::WritePermit;
use crate::gpt::SECTOR;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::io::Write;
#[cfg(not(unix))]
use std::io::{Read, Seek, SeekFrom};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Bus {
    Usb,
    Sd,
    Sata,
    Nvme,
    Internal,
    Virtual,
    Unknown,
}

impl Bus {
    pub fn name(&self) -> &'static str {
        match self {
            Bus::Usb => "usb",
            Bus::Sd => "sd",
            Bus::Sata => "sata",
            Bus::Nvme => "nvme",
            Bus::Internal => "internal",
            Bus::Virtual => "virtual",
            Bus::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Mount {
    /// The volume's device (`/dev/disk4s1`).
    pub volume: String,
    pub mount_point: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DiskInfo {
    /// Exactly what the person types after `--disk` and what every prompt shows
    /// (`/dev/disk4`, `/dev/sdb`).
    pub id: String,
    /// Vendor and model as the disk reports them.
    pub model: String,
    pub serial: String,
    pub size_bytes: u64,
    pub bus: Bus,
    /// The operating system says the media is removable, or the disk hangs off an external bus.
    pub removable: bool,
    /// The operating system calls it an internal disk.
    pub internal: bool,
    /// It holds the running system (the root, the boot volume, the system volumes).
    pub system: bool,
    pub read_only: bool,
    pub mounts: Vec<Mount>,
    /// Why this disk is not safe to write although it looks removable: it shares a volume with
    /// another disk (spanned, striped, mirrored, Storage Spaces), carries Windows dynamic-disk or
    /// Storage Spaces metadata, or has a sector size the images are not laid out for. `None`: nothing
    /// known against it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout_risk: Option<String>,
    /// The back end recognised this disk as THIS computer's own SD card slot (a Mac's built-in
    /// reader, a Linux `mmcblk` whose sysfs type is `SD`, a Windows SD or MMC bus with removable
    /// media). Only a claim: [`DiskInfo::is_builtin_sd_slot`] is what the rules trust.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub builtin_slot: bool,
}

impl DiskInfo {
    /// The one exception to "never an internal disk" (owner's decision, 2027-01-02): a computer's
    /// built-in SD card slot. It needs every one of: the back end's claim, the SD bus, removable
    /// media, not the system disk, no volume mounted at a system location, not a disk image.
    pub fn is_builtin_sd_slot(&self) -> bool {
        self.builtin_slot
            && self.bus == Bus::Sd
            && self.removable
            && !self.system
            && !self.has_system_mount()
    }

    /// What identifies this appearance of the disk: used to tell a disk that appeared after the
    /// rpiboot step from one that was there before, and to notice a swapped disk between the
    /// listing and the write.
    pub fn key(&self) -> String {
        format!(
            "{}|{}|{}|{}",
            self.id, self.size_bytes, self.model, self.serial
        )
    }

    pub fn has_system_mount(&self) -> bool {
        self.mounts.iter().any(|m| is_system_mount(&m.mount_point))
    }
}

/// Mount points that belong to a running system. A disk with a volume mounted at one of these
/// is never a target. (`/Volumes/NAME`, `/media/...` and `/run/media/...` are not.)
pub fn is_system_mount(mp: &str) -> bool {
    let m = mp.trim_end_matches(['/', '\\']);
    if m.is_empty() {
        return true;
    }
    let lower = m.to_ascii_lowercase();
    // Windows: any drive letter that is C: or holds Windows.
    if lower.len() >= 2 && lower.as_bytes()[1] == b':' {
        return lower.starts_with("c:") || lower.contains("\\windows");
    }
    const ROOTS: &[&str] = &[
        "/boot",
        "/efi",
        "/usr",
        "/var",
        "/etc",
        "/home",
        "/opt",
        "/root",
        "/bin",
        "/sbin",
        "/lib",
        "/lib64",
        "/srv",
        "/system",
        "/library",
        "/applications",
        "/private",
        "/users",
        "/sysroot",
    ];
    ROOTS
        .iter()
        .any(|r| lower == *r || lower.starts_with(&format!("{r}/")))
}

/// Byte access to an opened disk. Offsets and lengths are whole sectors (raw devices need it).
pub trait BlockIo: Send {
    fn size(&self) -> u64;
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<()>;
    /// Only the disk guard has a permit.
    fn write_at(&mut self, permit: &WritePermit, offset: u64, data: &[u8]) -> Result<()>;
    /// Everything written reaches the disk.
    fn flush(&mut self) -> Result<()>;
}

/// The seam to the operating system.
pub trait HostDisks: Send {
    /// Every whole disk the system knows, eligible or not (the rules decide).
    fn list(&mut self) -> Result<Vec<DiskInfo>>;
    /// The guard tells the back end which disk it has just checked and confirmed, right before
    /// `unmount`. A back end that keeps volumes locked (Windows) holds its own reading of the disk
    /// to this one. Default: nothing to do.
    fn expect(&mut self, _confirmed: &DiskInfo) {}
    /// Unmounts every volume of the disk. Idempotent.
    fn unmount(&mut self, id: &str) -> Result<()>;
    /// The guard gives the disk up after an unmount (a later check failed): whatever was held for
    /// it (locks) is let go. Default: nothing to do.
    fn release(&mut self, _id: &str) {}
    fn open_read(&mut self, id: &str) -> Result<Box<dyn BlockIo>>;
    /// Opens for writing. Only the disk guard calls this.
    fn open_write(&mut self, permit: &WritePermit, id: &str) -> Result<Box<dyn BlockIo>>;
    /// Asks the system to eject the disk after writing. Best effort.
    fn eject(&mut self, _id: &str) -> Result<()> {
        Ok(())
    }
    /// Where the back end says what it is doing (a retry, a forced unmount). Default: silent.
    fn set_notice(&mut self, _f: Box<dyn FnMut(&str) + Send>) {}
    fn is_simulated(&self) -> bool;
    /// The simulator may use small disks: (min, max) bytes replacing the box's bounds. The real
    /// back ends never do.
    fn size_bounds_override(&self) -> Option<(u64, u64)> {
        None
    }
}

/// A disk (or a file standing in for one) opened through the standard library. The size is
/// given, because a raw device reports none through its metadata.
pub struct FileIo {
    f: std::fs::File,
    size: u64,
    /// How "everything written reaches the disk" is done for this file.
    sync: Box<dyn SyncOps + Send>,
}

/// The ways to push written data to the medium. A raw disk is not a file on a filesystem:
/// macOS refuses `F_FULLFSYNC` on `/dev/rdiskN` with ENOTTY (what `File::sync_all` uses there),
/// so a device is flushed by [`flush_device`], which tries each step the system offers and treats
/// "this device does not do that" as a reason to use the next one, never as a failure.
pub trait SyncOps {
    /// `fsync(2)` (Windows: `FlushFileBuffers`).
    fn fsync(&mut self) -> std::io::Result<()>;
    /// macOS `fcntl(F_FULLFSYNC)`: the drive's own cache too. Raw disks answer ENOTTY.
    fn full_fsync(&mut self) -> std::io::Result<()>;
    /// The device's own flush: macOS `ioctl(DKIOCSYNCHRONIZE)`, Linux `ioctl(BLKFLSBUF)`.
    fn device_flush(&mut self) -> std::io::Result<()>;
}

/// "This device or system does not support that request": the next step is tried.
pub fn is_unsupported(e: &std::io::Error) -> bool {
    if e.kind() == std::io::ErrorKind::Unsupported {
        return true;
    }
    #[cfg(unix)]
    {
        matches!(
            e.raw_os_error(),
            Some(c) if c == libc::ENOTTY || c == libc::EINVAL || c == libc::ENOTSUP
                || c == libc::EOPNOTSUPP || c == libc::ENOSYS
        )
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// Flushes a raw device with every step the system has. A step that says "not supported" is
/// skipped; any other error is an error (the data may not have reached the disk). If no step
/// worked at all, that is an error too: nothing is silently skipped.
pub fn flush_device(ops: &mut dyn SyncOps) -> std::io::Result<()> {
    let mut worked = false;
    let mut last_unsupported = None;
    for i in 0..3 {
        let r = match i {
            0 => ops.fsync(),
            1 => ops.full_fsync(),
            _ => ops.device_flush(),
        };
        match r {
            Ok(()) => worked = true,
            Err(e) if is_unsupported(&e) => last_unsupported = Some(e),
            Err(e) => return Err(e),
        }
    }
    if worked {
        Ok(())
    } else {
        Err(last_unsupported.unwrap_or_else(|| std::io::Error::other("no way to flush the device")))
    }
}

/// The real flush of an open raw device.
struct RawDeviceSync(std::fs::File);

#[cfg(unix)]
fn cvt(r: libc::c_int) -> std::io::Result<()> {
    if r == -1 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(unix)]
impl SyncOps for RawDeviceSync {
    fn fsync(&mut self) -> std::io::Result<()> {
        use std::os::fd::AsRawFd;
        cvt(unsafe { libc::fsync(self.0.as_raw_fd()) })
    }
    fn full_fsync(&mut self) -> std::io::Result<()> {
        #[cfg(target_os = "macos")]
        {
            use std::os::fd::AsRawFd;
            cvt(unsafe { libc::fcntl(self.0.as_raw_fd(), libc::F_FULLFSYNC) })
        }
        #[cfg(not(target_os = "macos"))]
        {
            Err(std::io::Error::from_raw_os_error(libc::ENOTSUP))
        }
    }
    fn device_flush(&mut self) -> std::io::Result<()> {
        use std::os::fd::AsRawFd;
        #[cfg(target_os = "macos")]
        {
            // `_IOW('d', 22, dk_synchronize_t)`: 24 bytes (offset, length, options); length 0 is
            // the whole device. The value was taken from <sys/disk.h> on macOS.
            const DKIOCSYNCHRONIZE: libc::c_ulong = 0x8018_6416;
            #[repr(C)]
            struct DkSynchronize {
                offset: u64,
                length: u64,
                options: u32,
            }
            let arg = DkSynchronize {
                offset: 0,
                length: 0,
                options: 0,
            };
            cvt(unsafe { libc::ioctl(self.0.as_raw_fd(), DKIOCSYNCHRONIZE, &arg) })
        }
        #[cfg(target_os = "linux")]
        {
            const BLKFLSBUF: libc::c_ulong = 0x1261; // _IO(0x12, 97)
            cvt(unsafe { libc::ioctl(self.0.as_raw_fd(), BLKFLSBUF, 0) })
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            Err(std::io::Error::from_raw_os_error(libc::ENOTSUP))
        }
    }
}

#[cfg(not(unix))]
impl SyncOps for RawDeviceSync {
    fn fsync(&mut self) -> std::io::Result<()> {
        // Windows: FlushFileBuffers.
        self.0.sync_all()
    }
    fn full_fsync(&mut self) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    fn device_flush(&mut self) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

/// A file on a filesystem: `sync_all` is right.
struct FileSync(std::fs::File);

impl SyncOps for FileSync {
    fn fsync(&mut self) -> std::io::Result<()> {
        self.0.sync_all()
    }
    fn full_fsync(&mut self) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    fn device_flush(&mut self) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

impl FileIo {
    /// A file standing in for a disk (simulated disks): flushed like a file.
    pub fn open(path: &std::path::Path, write: bool, size: u64) -> Result<FileIo> {
        let f = Self::open_file(path, write)?;
        let sync = Box::new(FileSync(f.try_clone().map_err(Error::Io)?));
        Ok(FileIo { f, size, sync })
    }
    /// A raw device (`/dev/rdiskN`, `/dev/sdb`): flushed by [`flush_device`].
    pub fn open_raw(path: &std::path::Path, write: bool, size: u64) -> Result<FileIo> {
        let f = Self::open_file(path, write)?;
        let sync = Box::new(RawDeviceSync(f.try_clone().map_err(Error::Io)?));
        Ok(FileIo { f, size, sync })
    }
    /// A raw device that something else opened for us (macOS: the descriptor `authopen` sends back).
    #[cfg(unix)]
    pub fn from_open_device(f: std::fs::File, size: u64) -> Result<FileIo> {
        let sync = Box::new(RawDeviceSync(f.try_clone().map_err(Error::Io)?));
        Ok(FileIo { f, size, sync })
    }
    /// A device whose flush steps are given (tests: a device whose full sync answers ENOTTY).
    pub fn open_with_sync(
        path: &std::path::Path,
        write: bool,
        size: u64,
        sync: Box<dyn SyncOps + Send>,
    ) -> Result<FileIo> {
        let f = Self::open_file(path, write)?;
        Ok(FileIo { f, size, sync })
    }
    fn open_file(path: &std::path::Path, write: bool) -> Result<std::fs::File> {
        std::fs::OpenOptions::new()
            .read(true)
            .write(write)
            .open(path)
            .map_err(Error::Io)
    }
    fn check(&self, offset: u64, len: usize) -> Result<()> {
        if !offset.is_multiple_of(SECTOR as u64) || !len.is_multiple_of(SECTOR) {
            return Err(Error::Refused("a disk access must be whole sectors".into()));
        }
        if offset.checked_add(len as u64).is_none_or(|e| e > self.size) {
            return Err(Error::Refused(
                "the access would run past the end of the disk".into(),
            ));
        }
        Ok(())
    }
}

impl BlockIo for FileIo {
    fn size(&self) -> u64 {
        self.size
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<()> {
        self.check(offset, buf.len())?;
        // pread: the position is not shared with the other copies of one descriptor (macOS hands
        // the same opened device to the backup, the write and the read-back).
        #[cfg(unix)]
        std::os::unix::fs::FileExt::read_exact_at(&self.f, buf, offset)?;
        #[cfg(not(unix))]
        {
            self.f.seek(SeekFrom::Start(offset))?;
            self.f.read_exact(buf)?;
        }
        Ok(())
    }
    fn write_at(&mut self, _permit: &WritePermit, offset: u64, data: &[u8]) -> Result<()> {
        self.check(offset, data.len())?;
        #[cfg(unix)]
        std::os::unix::fs::FileExt::write_all_at(&self.f, data, offset)?;
        #[cfg(not(unix))]
        {
            self.f.seek(SeekFrom::Start(offset))?;
            self.f.write_all(data)?;
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<()> {
        self.f.flush()?;
        // A file stands in for a disk: `sync_all`; a raw device: every step it supports.
        flush_device(self.sync.as_mut())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_mounts_are_recognised_and_media_mounts_are_not() {
        for m in [
            "/",
            "/boot",
            "/boot/efi",
            "/usr",
            "/home/ann",
            "/System/Volumes/Data",
            "/Users/ann",
            "/private/var",
            "C:\\",
            "c:\\Windows",
        ] {
            assert!(is_system_mount(m), "{m}");
        }
        for m in [
            "/Volumes/BOOT",
            "/media/ann/rootfs",
            "/run/media/ann/bootfs",
            "/mnt/usb",
            "D:\\",
            "E:\\",
        ] {
            assert!(!is_system_mount(m), "{m}");
        }
    }
}
