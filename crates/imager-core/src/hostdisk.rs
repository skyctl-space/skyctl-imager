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
use std::io::{Read, Seek, SeekFrom, Write};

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
}

impl DiskInfo {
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
    /// Unmounts every volume of the disk. Idempotent.
    fn unmount(&mut self, id: &str) -> Result<()>;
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
}

impl FileIo {
    pub fn open(path: &std::path::Path, write: bool, size: u64) -> Result<FileIo> {
        let f = std::fs::OpenOptions::new()
            .read(true)
            .write(write)
            .open(path)
            .map_err(Error::Io)?;
        Ok(FileIo { f, size })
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
        self.f.seek(SeekFrom::Start(offset))?;
        self.f.read_exact(buf)?;
        Ok(())
    }
    fn write_at(&mut self, _permit: &WritePermit, offset: u64, data: &[u8]) -> Result<()> {
        self.check(offset, data.len())?;
        self.f.seek(SeekFrom::Start(offset))?;
        self.f.write_all(data)?;
        Ok(())
    }
    fn flush(&mut self) -> Result<()> {
        self.f.flush()?;
        self.f.sync_all()?;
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
