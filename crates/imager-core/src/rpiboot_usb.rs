//! The real USB side of rpiboot, on `nusb` (pure Rust USB, Linux, macOS, Windows). Compiled only
//! with the `rpiboot` feature, used only when the command line is given `--real-usb`.
//!
//! NEVER RUN BY ITS AUTHORS AGAINST A REAL MODULE: written from the protocol in `rpiboot.rs`
//! (itself learned from Raspberry Pi's `usbboot`) and the `nusb` API; untested on hardware.
//! On Windows the ROM device needs a WinUSB driver (Raspberry Pi's own rpiboot installer sets it
//! up); this program does not install drivers.

use crate::rpiboot::{BootBus, BootLink, PRODUCT_BCM2711, VENDOR_ID};
use crate::{Error, Result};
use nusb::MaybeFuture;
use nusb::transfer::{Bulk, ControlIn, ControlOut, ControlType, Out, Recipient, TransferError};
use std::io::Write;
use std::time::{Duration, Instant};

fn terr(e: TransferError) -> Error {
    match e {
        TransferError::Disconnected => Error::Disconnected("the module left the bus".into()),
        e => Error::Usb(e.to_string()),
    }
}

fn uerr(e: nusb::Error) -> Error {
    Error::Usb(e.to_string())
}

struct Link {
    serial: u8,
    iface: nusb::Interface,
    out: nusb::io::EndpointWrite<Bulk>,
}

impl BootLink for Link {
    fn serial_index(&self) -> u8 {
        self.serial
    }

    fn control_out(&mut self, value: u16, index: u16) -> Result<()> {
        self.iface.control_out(ControlOut { control_type: ControlType::Vendor, recipient: Recipient::Device, request: 0, value, index, data: &[] }, Duration::from_millis(1000)).wait().map_err(terr)
    }

    fn control_in(&mut self, value: u16, index: u16, len: usize) -> Result<Vec<u8>> {
        self.iface
            .control_in(ControlIn { control_type: ControlType::Vendor, recipient: Recipient::Device, request: 0, value, index, length: len as u16 }, Duration::from_millis(20_000))
            .wait()
            .map_err(terr)
    }

    fn bulk_out(&mut self, data: &[u8]) -> Result<()> {
        self.out.write_all(data).map_err(|e| Error::Usb(e.to_string()))?;
        self.out.flush().map_err(|e| Error::Usb(e.to_string()))
    }
}

/// Finds the BCM2711's ROM as it enumerates (first stage and second stage are two enumerations).
#[derive(Default)]
pub struct NusbBus {
    last: Option<(String, u8, u8)>,
}

impl NusbBus {
    pub fn new() -> NusbBus {
        NusbBus::default()
    }

    fn try_open(&mut self) -> Result<Option<Box<dyn BootLink>>> {
        let devices = nusb::list_devices().wait().map_err(uerr)?;
        for d in devices.filter(|d| d.vendor_id() == VENDOR_ID && d.product_id() == PRODUCT_BCM2711) {
            let dev = d.open().wait().map_err(uerr)?;
            let serial = dev.device_descriptor().serial_number_string_index().map(|n| n.get()).unwrap_or(0);
            let key = (d.bus_id().to_string(), d.device_address(), serial);
            // A new enumeration only: the same device at the same address and stage is not served twice.
            if self.last.as_ref() == Some(&key) {
                continue;
            }
            let interfaces = dev.active_configuration().map(|c| c.num_interfaces()).unwrap_or(1);
            let (iface_no, out_ep) = if interfaces == 1 { (0u8, 0x01u8) } else { (1u8, 0x03u8) };
            let iface = dev.claim_interface(iface_no).wait().map_err(uerr)?;
            let ep = iface.endpoint::<Bulk, Out>(out_ep).map_err(uerr)?;
            let out = ep.writer(crate::rpiboot::MAX_BULK);
            self.last = Some(key);
            return Ok(Some(Box::new(Link { serial, iface, out })));
        }
        Ok(None)
    }
}

impl BootBus for NusbBus {
    fn next_device(&mut self, timeout: Duration) -> Result<Option<Box<dyn BootLink>>> {
        let start = Instant::now();
        loop {
            if let Some(l) = self.try_open()? {
                return Ok(Some(l));
            }
            if start.elapsed() >= timeout {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
