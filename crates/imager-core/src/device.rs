//! The box as the tool sees it over USB. Two back ends: the simulated box (default, `sim.rs`)
//! and the real Rockchip Loader-mode one (`rockusb.rs`, behind the `rockusb` feature and a
//! runtime switch). A third back end for the Raspberry Pi CM4 (`rpiboot`) is NOT written: see
//! `backend.rs` for the seam.
//!
//! A `Device` can only be written through a [`WritePermit`], which only the write guard
//! (`guard.rs`) can make. Nothing else in the tool, and no screen, can send a write.

use crate::Result;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UsbMode {
    /// The box's own U-Boot in Rockchip's download ("Loader") mode: entered with the reset button.
    Loader,
    /// The SoC's mask ROM. Our steps cannot cause it. Only `rescue` (see `rescue.rs`) ever works
    /// with a box in it, and only to load Rockchip's loader into RAM.
    Maskrom,
}

#[derive(Debug, Clone, Serialize)]
pub struct Found {
    /// Opaque, per connection; never shown.
    pub id: String,
    pub mode: UsbMode,
    pub vendor_id: u16,
    pub product_id: u16,
}

/// Proof that the write guard checked this write. Its field is private to the crate.
pub struct WritePermit {
    pub(crate) _sealed: (),
}

pub trait Device: Send {
    /// Size of the storage in 512-byte sectors.
    fn capacity_sectors(&mut self) -> Result<u64>;
    /// Reads whole sectors starting at `lba`. `buf.len()` is a multiple of 512.
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<()>;
    /// Writes whole sectors. Only the guard calls this.
    fn write(&mut self, permit: &WritePermit, lba: u64, data: &[u8]) -> Result<()>;
    /// Asks the box to leave download mode and start normally.
    fn reset(&mut self) -> Result<()>;
}

/// A box in the SoC's Maskrom mode. It can do exactly one thing here: take Rockchip's loader
/// into RAM (after which the box shows up in Loader mode again, with its eMMC readable and
/// writable). There is no read, write or reset on this type.
pub trait MaskromDevice: Send {
    fn download_loader(&mut self, loader: &crate::loader::LoaderImage) -> Result<()>;
}

pub trait Transport: Send {
    /// Boxes seen on USB now.
    fn scan(&mut self) -> Result<Vec<Found>>;
    fn open(&mut self, id: &str) -> Result<Box<dyn Device>>;
    /// Opens a box that is in Maskrom mode. Only `rescue` calls it.
    fn open_maskrom(&mut self, _id: &str) -> Result<Box<dyn MaskromDevice>> {
        Err(crate::Error::NoBackend(
            "this back end cannot talk to a box in Maskrom mode".into(),
        ))
    }
    fn is_simulated(&self) -> bool;
}
