//! SkyCtl Imager's core. Everything here runs without hardware: the tests use a simulated box
//! ([`sim`]). The real Rockchip Loader-mode back end is in [`rockusb`] behind the `rockusb`
//! feature. The command line (`crates/imager-cli`) is the only front end.
//!
//! The safety rules live here, enforced in code:
//! - [`guard`]: writes only to the box definition's allow-list, never below the write floor,
//!   never outside a partition, only after the person acknowledged what the box's definition
//!   says (no backup, no way back but ZWO, the picture partition erased).
//! - [`fingerprint`]: the first 32 MiB the Loader mode serves, kept on this computer before the
//!   first write. A partial copy and an identity: NOT a way back to stock.
//! - [`rescue`] (+ [`loader`]): the one exception, for a box already in Maskrom mode: it loads
//!   Rockchip's published loader into RAM and writes back, from THAT unit's own verified
//!   fingerprint, only the loader area, `uboot` and `misc`. The below-floor writes exist only in
//!   `rescue.rs`; `flash` and the guard cannot reach them.
//! - [`bundle`]: an image's parts must match their SHA-256 before anything is written.
//!
//! The whole-disk boxes (the Raspberry Pi CM4 of the ASIAIR Plus, a plain Raspberry Pi) are
//! written to a disk of THIS computer:
//! - [`hostdisk`] and [`diskguard`]: which disks are candidates and why each is or is not
//!   eligible; the one place that can open a disk for writing.
//! - [`rpiboot`] (+ `rpiboot_usb`, feature `rpiboot`): Raspberry Pi's USB boot protocol, in
//!   Rust, to make the CM4's eMMC appear as a disk. [`bootfiles`]: Raspberry Pi's boot files,
//!   fetched from a pinned commit and checked by SHA-256.
//! - [`diskbundle`]: Nightbase's whole-disk bundle. [`wholedisk`]: backup, flash, restore, verify.
//! - [`backupcheck`] (+ [`parttab`], [`fat`], [`ext4`], [`image`]): reads a backup as a disk to check
//!   it looks like the box's stock system, and takes a firmware file out of it. Read-only.

pub mod alignio;
#[cfg(unix)]
pub mod authopen;
pub mod backend;
pub mod backupcheck;
pub mod backupfmt;
pub mod boardid;
pub mod bootfiles;
pub mod boxdef;
pub mod boxident;
pub mod bundle;
pub mod classify;
pub mod device;
pub mod diskbundle;
pub mod diskguard;
pub mod ext4;
pub mod fat;
pub mod fingerprint;
pub mod flash;
pub mod gpt;
pub mod guard;
pub mod hostdisk;
pub mod hostdisk_real;
pub mod image;
pub mod library;
pub mod loader;
pub mod manifestsig;
pub mod parttab;
pub mod releases;
pub mod rescue;
pub mod rpiboot;
pub mod seed;
pub mod signing_keys;
pub mod sim;
pub mod simdisk;
pub mod synth;
pub mod usbdriver;
pub mod util;
pub mod wholedisk;
pub mod winfacts;
#[cfg(windows)]
pub mod winpnp;
pub mod writeledger;

#[cfg(windows)]
pub mod hostdisk_win;

#[cfg(feature = "rockusb")]
pub mod rockusb;
#[cfg(feature = "rpiboot")]
pub mod rpiboot_usb;

pub use device::{Device, Found, MaskromDevice, Transport, UsbMode};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the box was disconnected: {0}")]
    Disconnected(String),
    /// Windows only: the box is in USB boot mode and Windows lists it, but it cannot be opened
    /// because no WinUSB driver is bound to it. Raspberry Pi's own installer does that.
    #[error("the box is there, but Windows has no USB driver for it: {0}")]
    UsbDriverMissing(String),
    /// Linux: the box is in USB boot mode and listed, but this user may not open it (no udev rule).
    #[error("the box is there, but this user may not open its USB device: {0}")]
    UsbAccess(String),
    #[error("USB error: {0}")]
    Usb(String),
    #[error("partition table: {0}")]
    Gpt(String),
    #[error("this unit's layout does not match the box definition: {0}")]
    Layout(String),
    #[error("refused by the write guard: {0}")]
    Refused(String),
    #[error("not acknowledged: {0}")]
    AckRequired(String),
    #[error("this box requires a full backup first, and this version cannot make one: {0}")]
    BackupRequired(String),
    #[error("this backup does not look like the stock system of this box: {0}")]
    BackupUnexpected(String),
    /// The backup is of another box than the one asked for, or of none this tool knows: nothing is written.
    #[error("{0}")]
    WrongBox(String),
    #[error("the fingerprint file does not check: {0}")]
    FingerprintBad(String),
    #[error("no box found: {0}")]
    NoBox(String),
    #[error(
        "the box is in Maskrom mode, which only `rescue` uses (with this unit's own fingerprint); nothing else is done with it"
    )]
    Maskrom,
    #[error("rescue only works on a box that is already in Maskrom mode: {0}")]
    NotMaskrom(String),
    #[error(
        "rescue needs this unit's own fingerprint, and it is not there: {0} We know of no other way to repair it."
    )]
    ZwoNeeded(String),
    #[error("this is not the unit the fingerprint was taken from: {0}")]
    WrongUnit(String),
    #[error("no disk: {0}")]
    NoDisk(String),
    #[error("no USB back end: {0}")]
    NoBackend(String),
    #[error("not supported: {0}")]
    Unsupported(String),
    #[error("the image does not check: {0}")]
    ImageBad(String),
    /// The manifest's signature is missing (`signature_missing`) or wrong (`signature_bad`), and a
    /// public key is built in. Nothing was written.
    #[error("the manifest's signature does not check: {message}")]
    Signature { code: &'static str, message: String },
    #[error(
        "the box's download mode served filler instead of data at sector {0:#x}: it does not serve what it was expected to"
    )]
    ReadLimit(u64),
    #[error("read back differs from what was written, in {0}")]
    Verify(String),
    /// The last byte was written, but the check that follows did not finish (or the final flush
    /// failed): the disk is probably fine, and was not compared.
    #[error("the disk was written completely, but it was NOT checked: {0}")]
    WrittenNotChecked(String),
    #[error("settings: {0}")]
    Settings(String),
    #[error("stopped")]
    Cancelled,
    #[error("network: {0}")]
    Network(String),
    #[error("administrator rights: {0}")]
    Elevation(String),
    #[error("{0}")]
    Unreadable(String),
    /// A file that was there is not any more (ours: a temporary file removed too early): not a privacy problem.
    #[error("{0}")]
    Missing(String),
    #[error("the library: {0}")]
    LibraryMissing(String),
    #[error("the library cannot be used: {0}")]
    LibraryUnfit(String),
    #[error("the library has no room: {0}")]
    LibraryFull(String),
    #[error("this is not the box that was identified: {0}")]
    BoardChanged(String),
    #[error("{0}")]
    IdentityConflict(String),
    #[error("{0}")]
    WrongBoard(String),
    #[error("{0}")]
    NoWayBackToFactory(String),
    /// `--firmware-from` named a backup that is not of the unit being written.
    #[error("{0}")]
    FirmwareOtherUnit(String),
    #[error("the disk cannot be read: {0}")]
    DiskUnreadable(String),
    /// The optional backup of a plain Raspberry Pi card or drive has no room where it goes. Nothing was written.
    #[error("{0}")]
    BackupNoSpace(String),
    /// The optional backup of a plain Raspberry Pi card or drive did not finish. Nothing was written.
    #[error("{0}")]
    CardBackupFailed(String),
    #[error("two boxes are connected: {0}")]
    TwoBoxes(String),
    #[error("the library was lost: {0}")]
    LibraryLost(String),
    #[error("{0}")]
    BootFilesMissing(String),
    #[error("file: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// A stable short code (the `code` of an error event). Never renamed.
    pub fn code(&self) -> &'static str {
        match self {
            Error::Disconnected(_) => "disconnected",
            Error::Usb(_) => "usb",
            Error::UsbDriverMissing(_) => "usb_driver_missing",
            Error::UsbAccess(_) => "usb_access_denied",
            Error::Gpt(_) => "gpt",
            Error::Layout(_) => "layout",
            Error::Refused(_) => "refused",
            Error::AckRequired(_) => "ack_required",
            Error::BackupRequired(_) => "backup_required",
            Error::BackupUnexpected(_) => "backup_unexpected",
            Error::WrongBox(_) => "wrong_box",
            Error::FingerprintBad(_) => "fingerprint_bad",
            Error::NoBox(_) => "no_box",
            Error::Maskrom => "maskrom",
            Error::NotMaskrom(_) => "not_maskrom",
            Error::ZwoNeeded(_) => "zwo_needed",
            Error::WrongUnit(_) => "wrong_unit",
            Error::NoBackend(_) => "no_backend",
            Error::NoDisk(_) => "no_disk",
            Error::Unsupported(_) => "unsupported",
            Error::ImageBad(_) => "image_bad",
            Error::Signature { code, .. } => code,
            Error::ReadLimit(_) => "read_limit",
            Error::Verify(_) => "verify",
            Error::WrittenNotChecked(_) => "written_not_checked",
            Error::Settings(_) => "settings",
            Error::Cancelled => "cancelled",
            Error::Network(_) => "network",
            Error::Elevation(_) => "elevation_denied",
            Error::Unreadable(_) => "unreadable",
            Error::Missing(_) => "missing",
            Error::LibraryMissing(_) => "library_missing",
            Error::LibraryUnfit(_) => "library_unfit",
            Error::LibraryFull(_) => "library_full",
            Error::BoardChanged(_) => "board_changed",
            Error::IdentityConflict(_) => "identity_conflict",
            Error::WrongBoard(_) => "wrong_board",
            Error::NoWayBackToFactory(_) => "no_way_back_to_factory",
            Error::FirmwareOtherUnit(_) => "firmware_other_unit",
            Error::DiskUnreadable(_) => "disk_unreadable",
            Error::BackupNoSpace(_) => "backup_no_space",
            Error::CardBackupFailed(_) => "card_backup_failed",
            Error::TwoBoxes(_) => "two_boxes",
            Error::LibraryLost(_) => "library_lost",
            Error::BootFilesMissing(_) => "boot_files_missing",
            Error::Io(_) => "io",
        }
    }

    /// A file or folder that exists (or may exist) but this process is not allowed to read. Never
    /// reported as "missing": the reason is the system's own words.
    pub fn unreadable(what: &str, path: &std::path::Path, e: &std::io::Error) -> Error {
        // A file that is not there is not a permission problem: never send the person to the privacy settings for it.
        if e.kind() == std::io::ErrorKind::NotFound {
            return Error::Missing(format!(
                "{what} {} is not there any more. Nothing was written. It was removed before the tool could read it, which is a fault of this program, not of your computer's settings: try again.",
                path.display()
            ));
        }
        Error::Unreadable(format!(
            "{what} {} cannot be read ({}): {e}",
            path.display(),
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                "permission"
            } else {
                "i/o error"
            }
        ))
    }

    /// Whether this is the system saying "not allowed" (on macOS: a privacy control such as
    /// Removable Volumes or Full Disk Access, even for the administrator).
    pub fn is_permission(&self) -> bool {
        match self {
            Error::Unreadable(m) => m.contains("(permission)"),
            Error::Io(e) => e.kind() == std::io::ErrorKind::PermissionDenied,
            _ => false,
        }
    }
}

/// The unit's identity: a hash of its GPT disk GUID and size. Stored in the fingerprint file;
/// never shown and never sent anywhere.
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

/// Progress of a long job; the CLI turns it into `progress` events.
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
