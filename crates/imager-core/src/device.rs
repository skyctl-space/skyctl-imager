//! The box as the app sees it over USB. Two back ends: the simulated box (default, `sim.rs`)
//! and the real Rockchip Loader-mode one (`rockusb.rs`, behind the `rockusb` feature and a
//! runtime switch).
//!
//! A `Device` can only be written through a [`WritePermit`], which only the write guard
//! (`guard.rs`) can make. Nothing else in the app, and no screen, can send a write.

use crate::Result;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UsbMode {
    /// The box's own U-Boot in Rockchip's download ("Loader") mode: entered with the reset button.
    Loader,
    /// The SoC's mask ROM. Our steps cannot cause it and the app never works in it (14.1, item 5).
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

/// What the person is asked to do now. The simulated box plays the person's part from it;
/// the real transport ignores it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersonStep {
    Nothing,
    EnterDownloadMode,
    LeaveDownloadMode,
}

pub trait Transport: Send {
    /// Boxes seen on USB now.
    fn scan(&mut self) -> Result<Vec<Found>>;
    fn open(&mut self, id: &str) -> Result<Box<dyn Device>>;
    fn hint(&mut self, _step: PersonStep) {}
    /// Whether the box answers on the network at `host:port` (the first start check).
    fn probe(&mut self, host: &str, port: u16) -> bool {
        use std::net::ToSocketAddrs;
        let Ok(addrs) = (host, port).to_socket_addrs() else { return false };
        addrs.into_iter().any(|a| std::net::TcpStream::connect_timeout(&a, std::time::Duration::from_millis(800)).is_ok())
    }
    fn is_simulated(&self) -> bool;
}
