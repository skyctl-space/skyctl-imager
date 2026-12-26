//! SkyCtl Imager's core. Everything here runs without hardware: the default back end is a
//! simulated box ([`sim`]). The real Rockchip Loader-mode back end is in [`rockusb`] behind the
//! `rockusb` feature.
//!
//! The safety rules live here, enforced in code (proposal 14.1):
//! - [`guard`]: writes only to the box definition's allow-list, never below the write floor,
//!   never outside a partition, and only with a verified backup of this very unit.
//! - [`backup`]: every part is copied, read again and compared (SHA-256), and re-hashed from
//!   disk before any write is allowed.
//! - [`bundle`]: an image's parts must match their SHA-256 before anything is written.

pub mod backup;
pub mod boxdef;
pub mod bundle;
pub mod device;
pub mod fat32;
pub mod flow;
pub mod gpt;
pub mod guard;
pub mod install;
pub mod restore;
pub mod seed;
pub mod sim;
pub mod swap;
pub mod util;

#[cfg(feature = "rockusb")]
pub mod rockusb;

pub use device::{Device, Found, PersonStep, Transport, UsbMode};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the box was disconnected: {0}")]
    Disconnected(String),
    #[error("USB error: {0}")]
    Usb(String),
    #[error("partition table: {0}")]
    Gpt(String),
    #[error("this unit's layout does not match the box definition: {0}")]
    Layout(String),
    #[error("refused by the write guard: {0}")]
    Refused(String),
    #[error("no checked backup of this box: {0}")]
    NoBackup(String),
    #[error("the backup does not check: {0}")]
    BackupBad(String),
    #[error("the image does not check: {0}")]
    ImageBad(String),
    #[error("the box's download mode served filler instead of data past sector {0:#x}: it does not allow a full backup over USB")]
    ReadLimit(u64),
    #[error("read back differs from what was written, in {0}")]
    Verify(String),
    #[error("settings: {0}")]
    Settings(String),
    #[error("stopped")]
    Cancelled,
    #[error("file: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// A short code for the screens.
    pub fn code(&self) -> &'static str {
        match self {
            Error::Disconnected(_) => "disconnected",
            Error::Usb(_) => "usb",
            Error::Gpt(_) => "gpt",
            Error::Layout(_) => "layout",
            Error::Refused(_) => "refused",
            Error::NoBackup(_) => "no_backup",
            Error::BackupBad(_) => "backup_bad",
            Error::ImageBad(_) => "image_bad",
            Error::ReadLimit(_) => "read_limit",
            Error::Verify(_) => "verify",
            Error::Settings(_) => "settings",
            Error::Cancelled => "cancelled",
            Error::Io(_) => "io",
        }
    }
}

/// The unit's identity: a hash of its GPT disk GUID and size. Stored with a backup to know it
/// is the same box; never shown and never sent anywhere.
pub fn identity(disk_guid: &[u8; 16], capacity_sectors: u64) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"skyctl-imager identity v1\0");
    h.update(disk_guid);
    h.update(capacity_sectors.to_le_bytes());
    hex::encode(&h.finalize()[..16])
}

/// Reads the unit's GPT through a device.
pub fn read_gpt(dev: &mut dyn Device) -> Result<gpt::Gpt> {
    gpt::Gpt::read(&mut |lba, buf| dev.read(lba, buf))
}

/// Progress of a long job, for the screens.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Progress {
    pub phase: String,
    pub parts: Vec<PartProgress>,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub bytes_per_sec: f64,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct PartProgress {
    pub name: String,
    pub label: String,
    pub note: String,
    pub bytes: u64,
    pub done: u64,
    /// next, copying, checking, checked, writing, written, stopped
    pub state: String,
}
