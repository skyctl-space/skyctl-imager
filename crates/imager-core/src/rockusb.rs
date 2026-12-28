//! The real back end: Rockchip's USB protocol in Loader mode, through the `rockusb` crate
//! (Collabora, MIT/Apache-2.0) on `nusb` (pure Rust USB, Linux, macOS, Windows).
//!
//! Compiled only with the `rockusb` feature, used only when the CLI is started with
//! `--real-usb` (or `SKYCTL_IMAGER_REAL_USB=1`). NEVER RUN AGAINST A REAL BOX BY ITS AUTHORS:
//! written from the crate's API and rkdeveloptool's behaviour, it is untested on hardware.
//!
//! What it sends in Loader mode: read flash info (capacity), read LBA, write LBA (only through
//! a write permit: the guard's, or `rescue`'s), reset. It never sends an erase, a storage switch
//! or a reset to Maskrom: those calls of the crate are simply not used here. The one Maskrom
//! call is [`RockusbMaskrom::download_loader`] (`write_maskrom_area`, areas 0x471 and 0x472, the
//! same steps as Rockchip's `rkdeveloptool db`), reachable only through `Transport::open_maskrom`,
//! which only `rescue` calls.
//!
//! Loader or Maskrom: as rkdeveloptool, by bit 0 of the device descriptor's bcdUSB (1 = Loader).

use crate::device::{Device, Found, MaskromDevice, Transport, UsbMode, WritePermit};
use crate::gpt::SECTOR;
use crate::{Error, Result};
use futures::executor::block_on;
use nusb::MaybeFuture;

/// The crate's largest single transfer (128 sectors).
const MAX_IO: usize = 128 * SECTOR;

pub struct RockusbTransport {
    vendor_id: u16,
    product_ids: Vec<u16>,
}

impl RockusbTransport {
    pub fn new(b: &crate::boxdef::BoxDef) -> RockusbTransport {
        let t = b.transport();
        RockusbTransport {
            vendor_id: t.vendor_id,
            product_ids: t.product_ids.clone(),
        }
    }

    fn list(&self) -> Result<Vec<nusb::DeviceInfo>> {
        let all = nusb::list_devices()
            .wait()
            .map_err(|e| Error::Usb(e.to_string()))?;
        Ok(all
            .filter(|d| {
                d.vendor_id() == self.vendor_id && self.product_ids.contains(&d.product_id())
            })
            .collect())
    }
}

fn id_of(d: &nusb::DeviceInfo) -> String {
    format!("{}:{}", d.bus_id(), d.device_address())
}

impl Transport for RockusbTransport {
    fn scan(&mut self) -> Result<Vec<Found>> {
        Ok(self
            .list()?
            .iter()
            .map(|d| Found {
                id: id_of(d),
                mode: if d.usb_version() & 1 == 1 {
                    UsbMode::Loader
                } else {
                    UsbMode::Maskrom
                },
                vendor_id: d.vendor_id(),
                product_id: d.product_id(),
            })
            .collect())
    }

    fn open(&mut self, id: &str) -> Result<Box<dyn Device>> {
        let info = self
            .list()?
            .into_iter()
            .find(|d| id_of(d) == id)
            .ok_or_else(|| Error::Disconnected("the box is no longer on USB".into()))?;
        if info.usb_version() & 1 != 1 {
            return Err(Error::Usb("the box is not in Loader mode".into()));
        }
        let dev = block_on(::rockusb::nusb::Device::from_usb_device_info(info))
            .map_err(|e| Error::Usb(e.to_string()))?;
        Ok(Box::new(RockusbDevice { dev }))
    }

    fn open_maskrom(&mut self, id: &str) -> Result<Box<dyn MaskromDevice>> {
        let info = self
            .list()?
            .into_iter()
            .find(|d| id_of(d) == id)
            .ok_or_else(|| Error::Disconnected("the box is no longer on USB".into()))?;
        if info.usb_version() & 1 == 1 {
            return Err(Error::Usb("the box is not in Maskrom mode".into()));
        }
        let dev = block_on(::rockusb::nusb::Device::from_usb_device_info(info))
            .map_err(|e| Error::Usb(e.to_string()))?;
        Ok(Box::new(RockusbMaskrom { dev }))
    }

    fn is_simulated(&self) -> bool {
        false
    }
}

pub struct RockusbMaskrom {
    dev: ::rockusb::nusb::Device,
}

impl MaskromDevice for RockusbMaskrom {
    fn download_loader(&mut self, loader: &crate::loader::LoaderImage) -> Result<()> {
        for step in loader.steps() {
            block_on(self.dev.write_maskrom_area(step.area, &step.data)).map_err(usb_err)?;
            std::thread::sleep(std::time::Duration::from_millis(step.delay_ms.max(1) as u64));
        }
        Ok(())
    }
}

pub struct RockusbDevice {
    dev: ::rockusb::nusb::Device,
}

fn usb_err<E: std::fmt::Display>(e: E) -> Error {
    let s = e.to_string();
    let l = s.to_lowercase();
    if l.contains("disconnect") || l.contains("no such device") || l.contains("not found") {
        Error::Disconnected(s)
    } else {
        Error::Usb(s)
    }
}

impl Device for RockusbDevice {
    fn capacity_sectors(&mut self) -> Result<u64> {
        let info = block_on(self.dev.flash_info()).map_err(usb_err)?;
        Ok(info.sectors() as u64)
    }

    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<()> {
        assert_eq!(buf.len() % SECTOR, 0);
        let mut off = 0;
        while off < buf.len() {
            let n = (buf.len() - off).min(MAX_IO);
            let at = lba + (off / SECTOR) as u64;
            let at32 =
                u32::try_from(at).map_err(|_| Error::Usb("sector number too large".into()))?;
            block_on(self.dev.read_lba(at32, &mut buf[off..off + n])).map_err(usb_err)?;
            off += n;
        }
        Ok(())
    }

    fn write(&mut self, _permit: &WritePermit, lba: u64, data: &[u8]) -> Result<()> {
        assert_eq!(data.len() % SECTOR, 0);
        let mut off = 0;
        while off < data.len() {
            let n = (data.len() - off).min(MAX_IO);
            let at = lba + (off / SECTOR) as u64;
            let at32 =
                u32::try_from(at).map_err(|_| Error::Usb("sector number too large".into()))?;
            block_on(self.dev.write_lba(at32, &data[off..off + n])).map_err(usb_err)?;
            off += n;
        }
        Ok(())
    }

    fn reset(&mut self) -> Result<()> {
        block_on(
            self.dev
                .reset_device(::rockusb::protocol::ResetOpcode::Reset),
        )
        .map_err(usb_err)
    }
}
