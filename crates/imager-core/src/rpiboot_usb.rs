//! The real USB side of rpiboot, on `nusb` (pure Rust USB, Linux, macOS, Windows). Compiled only
//! with the `rpiboot` feature, used only when the command line is given `--real-usb`.
//!
//! NEVER RUN BY ITS AUTHORS AGAINST A REAL MODULE: written from the protocol in `rpiboot.rs`
//! (itself learned from Raspberry Pi's `usbboot`) and the `nusb` API; untested on hardware.
//! On Windows the ROM device needs a WinUSB driver: Raspberry Pi's own rpiboot installer
//! (`rpiboot_setup.exe` of github.com/raspberrypi/usbboot) binds WinUSB (libwdi, `-t 0`) to
//! 0a5c:2711 and its siblings, which is what `nusb` opens. This program does not install drivers;
//! when the module is listed but cannot be opened it says `usb_driver_missing`.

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

/// A module that could not be opened is looked for again until the deadline of `rpiboot::run`;
/// if it never opens, that deadline's error names the stage. Said on stderr so the reason is seen.
fn trace(what: &str) {
    if std::env::var_os("SKYCTL_IMAGER_DEBUG").is_some() {
        eprintln!("rpiboot: {what}");
    }
}

fn log_skip(e: &nusb::Error) {
    eprintln!("rpiboot: a module in USB boot mode could not be opened yet ({e}); looking again");
}

struct Link {
    serial: u8,
    serial_str: Option<String>,
    iface: nusb::Interface,
    out: nusb::io::EndpointWrite<Bulk>,
}

impl BootLink for Link {
    fn serial_index(&self) -> u8 {
        self.serial
    }

    fn serial_string(&self) -> Option<String> {
        self.serial_str.clone()
    }

    fn control_out(&mut self, value: u16, index: u16) -> Result<()> {
        trace(&format!(
            "control_out value={value:#06x} index={index:#06x}"
        ));
        self.iface
            .control_out(
                ControlOut {
                    control_type: ControlType::Vendor,
                    recipient: Recipient::Device,
                    request: 0,
                    value,
                    index,
                    data: &[],
                },
                Duration::from_millis(1000),
            )
            .wait()
            .map_err(terr)
            .inspect_err(|e| trace(&format!("control_out failed: {e:?}")))
    }

    fn control_in(&mut self, value: u16, index: u16, len: usize) -> Result<Vec<u8>> {
        trace(&format!(
            "control_in value={value:#06x} index={index:#06x} len={len}"
        ));
        self.iface
            .control_in(
                ControlIn {
                    control_type: ControlType::Vendor,
                    recipient: Recipient::Device,
                    request: 0,
                    value,
                    index,
                    length: len as u16,
                },
                Duration::from_millis(20_000),
            )
            .wait()
            .map_err(terr)
            .inspect(|r| {
                trace(&format!(
                    "control_in got {} bytes {:02x?}",
                    r.len(),
                    &r[..r.len().min(8)]
                ))
            })
            .inspect_err(|e| trace(&format!("control_in failed: {e:?}")))
    }

    fn bulk_out(&mut self, data: &[u8]) -> Result<()> {
        trace(&format!("bulk_out {} bytes", data.len()));
        self.out.write_all(data).map_err(|e| {
            trace(&format!("bulk write failed: {e:?}"));
            Error::Usb(format!("bulk write: {e}"))
        })?;
        self.out.flush().map_err(|e| {
            trace(&format!("bulk flush failed: {e:?}"));
            Error::Usb(format!("bulk flush: {e}"))
        })
    }
}

/// Finds the BCM2711's ROM as it enumerates (first stage and second stage are two enumerations).
#[derive(Default)]
pub struct NusbBus {
    last: Option<(String, u8, u8)>,
    /// A module was listed and `open` was refused, and nothing has opened since: on Windows that
    /// is a missing WinUSB driver (Raspberry Pi's rpiboot installer binds it); on Linux it is a missing
    /// udev rule (`packaging/linux/99-skyctl-imager.rules`).
    open_refused: bool,
}

impl NusbBus {
    pub fn new() -> NusbBus {
        NusbBus::default()
    }

    fn try_open(&mut self) -> Result<Option<Box<dyn BootLink>>> {
        let devices = nusb::list_devices().wait().map_err(uerr)?;
        for d in devices.filter(|d| d.vendor_id() == VENDOR_ID && d.product_id() == PRODUCT_BCM2711)
        {
            // The ROM drops off the bus after taking the boot loader, and macOS can still list the
            // leaving device for a moment: opening it then fails ("not found by registry id"). That
            // is not an error, only a device that is not there any more: skip it and look again.
            let dev = match d.open().wait() {
                Ok(dev) => dev,
                Err(e) => {
                    log_skip(&e);
                    self.open_refused = true;
                    continue;
                }
            };
            self.open_refused = false;
            let serial = dev
                .device_descriptor()
                .serial_number_string_index()
                .map(|n| n.get())
                .unwrap_or(0);
            let serial_str = d.serial_number().map(|s| s.to_string());
            let key = (d.bus_id().to_string(), d.device_address(), serial);
            // A new enumeration only: the same device at the same address and stage is not served twice.
            if self.last.as_ref() == Some(&key) {
                continue;
            }
            trace(&format!(
                "opened {:04x}:{:04x} bus {} address {} serial index {serial}",
                d.vendor_id(),
                d.product_id(),
                d.bus_id(),
                d.device_address()
            ));
            let interfaces = dev
                .active_configuration()
                .map(|c| c.num_interfaces())
                .unwrap_or(1);
            let (iface_no, out_ep) = if interfaces == 1 {
                (0u8, 0x01u8)
            } else {
                (1u8, 0x03u8)
            };
            let iface = match dev.claim_interface(iface_no).wait() {
                Ok(i) => i,
                Err(e) => {
                    log_skip(&e);
                    continue;
                }
            };
            trace(&format!(
                "{interfaces} interface(s): claimed {iface_no}, bulk out endpoint {out_ep:#04x}"
            ));
            let ep = iface.endpoint::<Bulk, Out>(out_ep).map_err(|e| {
                trace(&format!("endpoint failed: {e:?}"));
                uerr(e)
            })?;
            let out = ep.writer(crate::rpiboot::MAX_BULK);
            self.last = Some(key);
            return Ok(Some(Box::new(Link {
                serial,
                serial_str,
                iface,
                out,
            })));
        }
        Ok(None)
    }
}

impl BootBus for NusbBus {
    fn present(&mut self) -> Option<usize> {
        let devices = nusb::list_devices().wait().ok()?;
        Some(
            devices
                .filter(|d| d.vendor_id() == VENDOR_ID && d.product_id() == PRODUCT_BCM2711)
                .count(),
        )
    }

    fn driver_missing(&mut self) -> bool {
        if !cfg!(any(windows, target_os = "linux")) {
            return false;
        }
        if self.open_refused {
            return true;
        }
        // Windows: the module may be listed (or only known to Plug and Play, "BCM2711 Boot", Code 28) without ever being opened
        // once a driver is missing, so ask the system what it says about the module's driver.
        #[cfg(windows)]
        {
            let mut seen: Vec<crate::rpiboot::SeenDevice> = match nusb::list_devices().wait() {
                Ok(l) => l
                    .map(|d| crate::rpiboot::SeenDevice {
                        vendor: d.vendor_id(),
                        product: d.product_id(),
                        driver: d.driver().map(String::from),
                        problem: None,
                    })
                    .collect(),
                Err(_) => vec![],
            };
            seen.extend(crate::winpnp::boot_devices());
            return crate::rpiboot::boot_device_without_winusb(&seen);
        }
        #[cfg(not(windows))]
        false
    }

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
