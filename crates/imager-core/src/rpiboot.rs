//! Raspberry Pi's USB boot protocol ("rpiboot"), the host side, in Rust. It makes a Compute
//! Module 4 whose nRPIBOOT pads are shorted appear to this computer as a USB mass-storage disk
//! ("RPi-MSD"): the module's ROM is sent a small second-stage boot loader, asks for files over
//! USB (the firmware's `bootfiles.bin` and the `boot.img` of the mass-storage gadget) and then
//! runs Linux from RAM, exporting its eMMC.
//!
//! The protocol was learned from the source of `raspberrypi/usbboot` (Apache-2.0, Copyright
//! Raspberry Pi Ltd); no code was copied. Summary, for the BCM2711 (USB id 0a5c:2711):
//!
//! - Every transfer to the device is a vendor control request 0 whose `wValue`/`wIndex` carry the
//!   length (low and high 16 bits), followed by that many bytes on the bulk OUT endpoint, in
//!   chunks of at most 16 KiB. Every reply is a vendor control IN request 0 of the length wanted.
//! - First stage: the ROM enumerates with serial-number string index 0 (or 3). Send a 24-byte
//!   boot message (length i32 LE, 20 zero signature bytes) and then `bootcode4.bin`. After a
//!   second, read a 4-byte status (0 = good); the device then drops off the bus and comes back.
//! - Second stage: the device enumerates again with another serial index and acts as a file
//!   client. It sends 260-byte requests (command i32 LE: 0 size, 1 read, 2 done; a 256-byte
//!   NUL-terminated name). Size: answer with a control request carrying the size (0 if there is
//!   no such file). Read: send the file as above. An empty name or command 2 ends it. Names that
//!   start with `*` are metadata (the unit's id): acknowledged and ignored.
//!
//! Safety: the host serves files only from a fixed set (`BootFiles`), and never a name that
//! climbs out of it. The device cannot make this program read anything else.
//!
//! The protocol is generic over [`BootBus`]/[`BootLink`]; the real one (`rpiboot_usb.rs`, feature
//! `rpiboot`) uses `nusb`, the tests use a fake device.

use crate::{Error, Result};
use std::time::{Duration, Instant};

pub const VENDOR_ID: u16 = 0x0a5c;
pub const PRODUCT_BCM2711: u16 = 0x2711;
/// The USB ids a Raspberry Pi boot ROM shows (vendor 0a5c: BCM2835, BCM2836/7, BCM2711, BCM2712), the ones Raspberry Pi's driver
/// installer binds WinUSB to.
pub const BOOT_PRODUCTS: [u16; 4] = [0x2763, 0x2764, 0x2711, 0x2712];

/// One USB device as the operating system lists it, with what it says about its driver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenDevice {
    pub vendor: u16,
    pub product: u16,
    /// The driver (service) bound to it, when the system says (Windows: `WinUSB`, `usbccgp`...); `None`: none.
    pub driver: Option<String>,
    /// Windows' device problem code (28: "the drivers for this device are not installed"), when it says.
    pub problem: Option<u32>,
}

/// Windows: is a Raspberry Pi boot ROM listed that has no WinUSB driver (no driver at all, a problem code such as 28, or another
/// driver)? This is what makes the window show the driver step instead of waiting for a box it can never open.
pub fn boot_device_without_winusb(devices: &[SeenDevice]) -> bool {
    devices
        .iter()
        .filter(|d| d.vendor == VENDOR_ID && BOOT_PRODUCTS.contains(&d.product))
        .any(|d| {
            d.problem.is_some_and(|p| p != 0)
                || !d
                    .driver
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("winusb"))
        })
}

/// What the driver installer left behind, seen in the device list after it ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bind {
    /// No Raspberry Pi boot ROM is connected (the installer binds the driver only to a device that is there).
    NoDevice,
    /// Every connected boot ROM has WinUSB bound and no problem code.
    Bound,
    /// A boot ROM is connected and is not bound to WinUSB (no driver, Code 28, or another driver).
    NotBound,
}

pub fn bind_state(devices: &[SeenDevice]) -> Bind {
    let boots: Vec<_> = devices
        .iter()
        .filter(|d| d.vendor == VENDOR_ID && BOOT_PRODUCTS.contains(&d.product))
        .cloned()
        .collect();
    if boots.is_empty() {
        Bind::NoDevice
    } else if boot_device_without_winusb(&boots) {
        Bind::NotBound
    } else {
        Bind::Bound
    }
}

/// How long a listed module may stay unopenable before the run says why (a module that just left the bus can fail to open for a moment).
pub const OPEN_REFUSED_GRACE: Duration = Duration::from_secs(4);

/// The largest bulk transfer.
pub const MAX_BULK: usize = 16 * 1024;
const REQUEST_LEN: usize = 4 + 256;

/// One enumerated ROM device, opened and claimed.
pub trait BootLink {
    /// The device descriptor's serial-number string index (0 or 3: first stage).
    fn serial_index(&self) -> u8;
    /// The device's serial-number string, when it has one and the back end could read it. At the
    /// second stage this is the board's serial (UNVERIFIED on hardware: see docs/design/library.md 3.1).
    fn serial_string(&self) -> Option<String> {
        None
    }
    /// Vendor control OUT, request 0, no data.
    fn control_out(&mut self, value: u16, index: u16) -> Result<()>;
    /// Vendor control IN, request 0, `len` bytes wanted.
    fn control_in(&mut self, value: u16, index: u16, len: usize) -> Result<Vec<u8>>;
    /// Bulk OUT.
    fn bulk_out(&mut self, data: &[u8]) -> Result<()>;
}

/// Finds ROM devices as they (re-)enumerate. Returns each new enumeration once.
pub trait BootBus {
    fn next_device(&mut self, timeout: Duration) -> Result<Option<Box<dyn BootLink>>>;
    /// How many ROM devices are on the bus right now, when the back end can say. A module shows
    /// up once at a time (first stage, then second), so more than one means two boxes.
    fn present(&mut self) -> Option<usize> {
        None
    }
    /// A module in USB boot mode is on the bus but the system will not let this program open it
    /// (Windows with no WinUSB driver bound to it). Only a back end that can tell says so.
    fn driver_missing(&mut self) -> bool {
        false
    }
}

/// The files the device may ask for.
pub trait BootFiles {
    /// `None` when there is no such file (or the name is not allowed).
    fn get(&mut self, name: &str) -> Option<Vec<u8>>;
}

/// Whether a requested name may be served at all.
pub fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && !name.contains("..")
        && !name.starts_with('/')
        && !name.contains('\\')
        && !name.contains('\0')
}

fn ep_write(link: &mut dyn BootLink, data: &[u8]) -> Result<()> {
    let len = data.len();
    link.control_out((len & 0xffff) as u16, (len >> 16) as u16)?;
    for c in data.chunks(MAX_BULK) {
        link.bulk_out(c)?;
    }
    Ok(())
}

fn ep_read(link: &mut dyn BootLink, len: usize) -> Result<Vec<u8>> {
    link.control_in((len & 0xffff) as u16, (len >> 16) as u16, len)
}

fn second_stage(
    link: &mut dyn BootLink,
    files: &mut dyn BootFiles,
    settle: Duration,
) -> Result<()> {
    let code = files
        .get("bootcode4.bin")
        .ok_or_else(|| Error::Usb("the boot files have no bootcode4.bin".into()))?;
    let mut msg = Vec::with_capacity(24);
    msg.extend_from_slice(&(code.len() as i32).to_le_bytes());
    msg.extend_from_slice(&[0u8; 20]);
    ep_write(link, &msg)?;
    ep_write(link, &code)?;
    std::thread::sleep(settle);
    match ep_read(link, 4) {
        // The ROM may drop off the bus before it answers; the main loop waits for it to return.
        Err(Error::Disconnected(_)) => Ok(()),
        Err(e) => Err(e),
        Ok(r) if r.len() == 4 && r.iter().all(|b| *b == 0) => Ok(()),
        Ok(r) if r.len() == 4 => Err(Error::Usb(format!(
            "the module's ROM refused the boot loader (status {:#x})",
            u32::from_le_bytes(r[..4].try_into().unwrap())
        ))),
        Ok(_) => Err(Error::Usb(
            "the module's ROM gave an incomplete status".into(),
        )),
    }
}

/// Serves the device's file requests until it is done. Returns the names served (for the log).
fn file_server(
    link: &mut dyn BootLink,
    files: &mut dyn BootFiles,
    on_event: &mut dyn FnMut(&str),
    meta: &mut std::collections::BTreeMap<String, String>,
) -> Result<Vec<String>> {
    let mut current: Option<Vec<u8>> = None;
    let mut served = Vec::new();
    loop {
        let msg = match ep_read(link, REQUEST_LEN) {
            Ok(m) => m,
            // The device went away: it booted what it was given.
            Err(Error::Disconnected(_)) => break,
            Err(e) => return Err(e),
        };
        if msg.len() != REQUEST_LEN {
            return Err(Error::Usb(format!(
                "an incomplete file request ({} bytes)",
                msg.len()
            )));
        }
        let cmd = i32::from_le_bytes(msg[..4].try_into().unwrap());
        let end = msg[4..].iter().position(|b| *b == 0).unwrap_or(256);
        let name = String::from_utf8_lossy(&msg[4..4 + end]).into_owned();
        if !(0..=2).contains(&cmd) {
            return Err(Error::Usb(format!(
                "an unknown request {cmd} from the module"
            )));
        }
        if name.is_empty() {
            link.control_out(0, 0)?;
            break;
        }
        if name.starts_with('*') && cmd != 2 {
            if let Some((k, v)) = parse_metadata(&name) {
                meta.insert(k, v);
            }
            link.control_out(0, 0)?;
            continue;
        }
        match cmd {
            0 => match name_ok(&name).then(|| files.get(&name)).flatten() {
                Some(data) => {
                    let n = data.len();
                    link.control_out((n & 0xffff) as u16, (n >> 16) as u16)?;
                    current = Some(data);
                }
                None => {
                    link.control_out(0, 0)?;
                    current = None;
                }
            },
            1 => match current.take() {
                Some(data) => {
                    ep_write(link, &data)?;
                    on_event(&format!("served {name} ({} bytes)", data.len()));
                    served.push(name);
                }
                None => link.control_out(0, 0)?,
            },
            _ => break,
        }
    }
    Ok(served)
}

/// `*KEY*VALUE*` (the trailing star is optional) into `(KEY, VALUE)`; anything else is not metadata.
pub fn parse_metadata(name: &str) -> Option<(String, String)> {
    let inner = name.strip_prefix('*')?;
    let (k, v) = inner.split_once('*')?;
    let v = v.strip_suffix('*').unwrap_or(v);
    (!k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .then(|| (k.to_string(), v.trim().to_string()))
}

fn driver_error() -> Error {
    let m =
        "a Raspberry Pi module in USB boot mode is connected, but it cannot be opened".to_string();
    if cfg!(windows) {
        Error::UsbDriverMissing(m)
    } else {
        Error::UsbAccess(m)
    }
}

/// What a run of the protocol did.
#[derive(Debug, Clone, Default)]
pub struct BootReport {
    pub first_stage_sent: bool,
    pub files_served: Vec<String>,
    /// The second stage's USB serial-number string (the board's serial), if the back end read one.
    pub serial_stage2: Option<String>,
    /// The first stage's, if any (usually none).
    pub serial_stage1: Option<String>,
    /// The metadata the second stage sent (`MAC_ADDR`, `BOARD_ATTR`...).
    pub metadata: std::collections::BTreeMap<String, String>,
}

/// Runs the whole exchange: waits for the ROM, sends the boot loader, serves the files until the
/// module boots. `settle` is the pause the ROM needs after the boot loader (1 s on real hardware).
pub fn run(
    bus: &mut dyn BootBus,
    files: &mut dyn BootFiles,
    deadline: Duration,
    settle: Duration,
    cancel: &dyn Fn() -> bool,
    on_event: &mut dyn FnMut(&str),
) -> Result<BootReport> {
    let start = Instant::now();
    let mut report = BootReport::default();
    let mut refused_since: Option<Instant> = None;
    loop {
        if cancel() {
            return Err(Error::Cancelled);
        }
        // A module that is listed but cannot be opened will not open by waiting (no WinUSB driver, no udev rule): say so after a
        // short grace, not after the whole wait (the window waits 10 minutes for a box).
        if !report.first_stage_sent && bus.driver_missing() {
            let since = *refused_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= OPEN_REFUSED_GRACE {
                return Err(driver_error());
            }
        } else {
            refused_since = None;
        }
        if bus.present().is_some_and(|n| n > 1) {
            return Err(Error::TwoBoxes(
                "two Raspberry Pi modules are in USB boot mode. Unplug one.".into(),
            ));
        }
        if start.elapsed() > deadline {
            if !report.first_stage_sent && bus.driver_missing() {
                return Err(driver_error());
            }
            return Err(Error::NoBox(if report.first_stage_sent {
                "the module took the boot loader but did not come back for its files".into()
            } else {
                "no Raspberry Pi module in USB boot mode appeared".into()
            }));
        }
        let Some(mut link) = bus.next_device(Duration::from_millis(500))? else {
            // Not a step: a heartbeat for whoever shows a countdown ("waiting for the module").
            on_event(if report.first_stage_sent {
                "waiting for the module to come back"
            } else {
                "waiting for the module"
            });
            continue;
        };
        if matches!(link.serial_index(), 0 | 3) {
            on_event("sending the boot loader");
            report.serial_stage1 = link.serial_string();
            second_stage(link.as_mut(), files, settle)?;
            report.first_stage_sent = true;
        } else {
            on_event("serving the boot files");
            report.serial_stage2 = link.serial_string();
            let mut meta = std::collections::BTreeMap::new();
            report.files_served = file_server(link.as_mut(), files, on_event, &mut meta)?;
            report.metadata = meta;
            return Ok(report);
        }
    }
}

/// One rpiboot step, for the commands: the real one or the simulated one.
pub trait BootStep {
    fn run(&mut self, cancel: &dyn Fn() -> bool, on_event: &mut dyn FnMut(&str)) -> Result<()>;
    /// What the last run read from the module (its ids); `None` before a run or when the step
    /// has nothing to say.
    fn ids(&self) -> Option<crate::boardid::RawIds> {
        None
    }
}

/// The step over a bus and a set of files (the real USB bus, or a fake in the tests).
pub struct UsbBootStep<B: BootBus, F: BootFiles> {
    pub bus: B,
    pub files: F,
    pub deadline: Duration,
    pub settle: Duration,
    /// What the last run read.
    pub last: Option<BootReport>,
}

impl<B: BootBus, F: BootFiles> UsbBootStep<B, F> {
    pub fn new(bus: B, files: F, deadline: Duration, settle: Duration) -> Self {
        UsbBootStep {
            bus,
            files,
            deadline,
            settle,
            last: None,
        }
    }
}

impl<B: BootBus, F: BootFiles> BootStep for UsbBootStep<B, F> {
    fn run(&mut self, cancel: &dyn Fn() -> bool, on_event: &mut dyn FnMut(&str)) -> Result<()> {
        let r = run(
            &mut self.bus,
            &mut self.files,
            self.deadline,
            self.settle,
            cancel,
            on_event,
        )?;
        self.last = Some(r);
        Ok(())
    }

    fn ids(&self) -> Option<crate::boardid::RawIds> {
        self.last.as_ref().map(|r| crate::boardid::RawIds {
            usb_serial_stage2: r.serial_stage2.clone(),
            usb_serial_stage1: r.serial_stage1.clone(),
            metadata: r.metadata.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    #[derive(Debug, PartialEq, Clone)]
    enum Ev {
        Out(u16, u16),
        Bulk(Vec<u8>),
        In(usize),
    }

    struct Fake {
        serial: u8,
        script: VecDeque<Vec<u8>>,
        log: Arc<Mutex<Vec<Ev>>>,
        status: Vec<u8>,
    }

    impl BootLink for Fake {
        fn serial_index(&self) -> u8 {
            self.serial
        }
        fn control_out(&mut self, value: u16, index: u16) -> Result<()> {
            self.log.lock().unwrap().push(Ev::Out(value, index));
            Ok(())
        }
        fn control_in(&mut self, _v: u16, _i: u16, len: usize) -> Result<Vec<u8>> {
            self.log.lock().unwrap().push(Ev::In(len));
            if self.serial == 0 {
                return Ok(self.status.clone());
            }
            self.script
                .pop_front()
                .ok_or_else(|| Error::Disconnected("booted".into()))
        }
        fn bulk_out(&mut self, data: &[u8]) -> Result<()> {
            self.log.lock().unwrap().push(Ev::Bulk(data.to_vec()));
            Ok(())
        }
    }

    struct FakeBus(VecDeque<Box<dyn BootLink>>);
    impl BootBus for FakeBus {
        fn next_device(&mut self, _t: Duration) -> Result<Option<Box<dyn BootLink>>> {
            Ok(self.0.pop_front())
        }
    }

    struct Files(Vec<(&'static str, Vec<u8>)>, Vec<String>);
    impl BootFiles for Files {
        fn get(&mut self, name: &str) -> Option<Vec<u8>> {
            self.1.push(name.to_string());
            self.0
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, d)| d.clone())
        }
    }

    fn req(cmd: i32, name: &str) -> Vec<u8> {
        let mut v = cmd.to_le_bytes().to_vec();
        let mut n = name.as_bytes().to_vec();
        n.resize(256, 0);
        v.extend(n);
        v
    }

    fn files() -> Files {
        Files(
            vec![
                ("bootcode4.bin", vec![0xB0; 40_000]),
                ("config.txt", b"boot_ramdisk=1\n".to_vec()),
                ("boot.img", vec![0x42; 100_000]),
                ("secret", b"no".to_vec()),
            ],
            vec![],
        )
    }

    fn bulk_of(log: &[Ev]) -> Vec<u8> {
        log.iter()
            .filter_map(|e| {
                if let Ev::Bulk(b) = e {
                    Some(b.clone())
                } else {
                    None
                }
            })
            .flatten()
            .collect()
    }

    #[test]
    fn the_handshake_sends_the_boot_loader_then_serves_files() {
        let l1 = Arc::new(Mutex::new(vec![]));
        let l2 = Arc::new(Mutex::new(vec![]));
        let first = Fake {
            serial: 0,
            script: VecDeque::new(),
            log: l1.clone(),
            status: vec![0; 4],
        };
        let second = Fake {
            serial: 1,
            script: VecDeque::from(vec![
                req(0, "*duid"),
                req(0, "config.txt"),
                req(1, "config.txt"),
                req(0, "../../etc/passwd"),
                req(1, "../../etc/passwd"),
                req(0, "missing.bin"),
                req(0, "boot.img"),
                req(1, "boot.img"),
                req(0, ""),
            ]),
            log: l2.clone(),
            status: vec![],
        };
        let mut bus = FakeBus(VecDeque::from(vec![
            Box::new(first) as Box<dyn BootLink>,
            Box::new(second),
        ]));
        let mut f = files();
        let mut events = vec![];
        let rep = run(
            &mut bus,
            &mut f,
            Duration::from_secs(5),
            Duration::ZERO,
            &|| false,
            &mut |e| events.push(e.to_string()),
        )
        .unwrap();
        assert!(rep.first_stage_sent);
        assert_eq!(rep.files_served, ["config.txt", "boot.img"]);
        assert_eq!(
            events,
            [
                "sending the boot loader",
                "serving the boot files",
                "served config.txt (15 bytes)",
                "served boot.img (100000 bytes)"
            ]
        );

        // First stage: a 24-byte message, then bootcode4.bin, as length-announced transfers.
        let a = l1.lock().unwrap().clone();
        assert_eq!(a[0], Ev::Out(24, 0));
        assert_eq!(
            a[1],
            Ev::Bulk([40_000i32.to_le_bytes().to_vec(), vec![0; 20]].concat())
        );
        assert_eq!(a[2], Ev::Out(40_000, 0));
        assert_eq!(bulk_of(&a)[24..], vec![0xB0; 40_000][..]);
        assert!(
            a.iter().any(|e| *e == Ev::Bulk(vec![0xB0; MAX_BULK])),
            "chunks are 16 KiB"
        );
        assert_eq!(*a.last().unwrap(), Ev::In(4));

        // Second stage: sizes announced in the control request, data in bulk, never a file
        // outside the set, missing files answer size 0.
        let b = l2.lock().unwrap().clone();
        let outs: Vec<(u16, u16)> = b
            .iter()
            .filter_map(|e| {
                if let Ev::Out(v, i) = e {
                    Some((*v, *i))
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(outs[0], (0, 0), "metadata is acknowledged");
        assert_eq!(outs[1], (15, 0), "size of config.txt");
        assert_eq!(outs[2], (15, 0), "the read announces its length");
        assert_eq!(
            outs[3],
            (0, 0),
            "a path that climbs out is refused as missing"
        );
        assert_eq!(outs[4], (0, 0), "a read with nothing selected is empty");
        assert_eq!(outs[5], (0, 0), "a missing file has size 0");
        assert_eq!(
            outs[6],
            ((100_000u32 & 0xffff) as u16, (100_000u32 >> 16) as u16)
        );
        let sent = bulk_of(&b);
        assert_eq!(sent.len(), 15 + 100_000);
        assert!(
            !f.1.iter()
                .any(|n| n.contains("..") || n == "*duid" || n == "secret"),
            "never even looked up: {:?}",
            f.1
        );
    }

    #[test]
    fn the_second_stage_serial_and_the_metadata_are_kept() {
        struct Ser(Fake, Option<String>);
        impl BootLink for Ser {
            fn serial_index(&self) -> u8 {
                self.0.serial_index()
            }
            fn serial_string(&self) -> Option<String> {
                self.1.clone()
            }
            fn control_out(&mut self, v: u16, i: u16) -> Result<()> {
                self.0.control_out(v, i)
            }
            fn control_in(&mut self, v: u16, i: u16, l: usize) -> Result<Vec<u8>> {
                self.0.control_in(v, i, l)
            }
            fn bulk_out(&mut self, d: &[u8]) -> Result<()> {
                self.0.bulk_out(d)
            }
        }
        let log = Arc::new(Mutex::new(vec![]));
        let first = Fake {
            serial: 0,
            script: VecDeque::new(),
            log: log.clone(),
            status: vec![0; 4],
        };
        let second = Fake {
            serial: 1,
            script: VecDeque::from(vec![
                req(0, "*MAC_ADDR*d8:3a:dd:00:11:22*"),
                req(0, "*BOARD_ATTR*0x0*"),
                req(0, "*duid"),
                req(0, ""),
            ]),
            log,
            status: vec![],
        };
        let mut bus = FakeBus(VecDeque::from(vec![
            Box::new(Ser(first, None)) as Box<dyn BootLink>,
            Box::new(Ser(second, Some("7c3e91d2".into()))),
        ]));
        let rep = run(
            &mut bus,
            &mut files(),
            Duration::from_secs(5),
            Duration::ZERO,
            &|| false,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(rep.serial_stage2.as_deref(), Some("7c3e91d2"));
        assert_eq!(rep.serial_stage1, None);
        assert_eq!(
            rep.metadata.get("MAC_ADDR").map(|s| s.as_str()),
            Some("d8:3a:dd:00:11:22")
        );
        assert_eq!(
            rep.metadata.get("BOARD_ATTR").map(|s| s.as_str()),
            Some("0x0")
        );
        assert_eq!(
            rep.metadata.len(),
            2,
            "a name with no value is not metadata"
        );
        let ids = crate::boardid::RawIds {
            usb_serial_stage2: rep.serial_stage2.clone(),
            usb_serial_stage1: None,
            metadata: rep.metadata.clone(),
        };
        let b = crate::boardid::BoardId::from_cm4(&ids).unwrap();
        assert_eq!(b.key(), "cm4:serial:7c3e91d2");
        assert_eq!(b.aliases(), ["cm4:mac:d8-3a-dd-00-11-22"]);
    }

    #[test]
    fn metadata_names_parse() {
        assert_eq!(
            parse_metadata("*A_B*c d*"),
            Some(("A_B".into(), "c d".into()))
        );
        assert_eq!(parse_metadata("*K*v"), Some(("K".into(), "v".into())));
        assert_eq!(parse_metadata("*duid"), None);
        assert_eq!(parse_metadata("config.txt"), None);
    }

    #[test]
    fn a_refusing_rom_and_an_absent_module_are_errors() {
        let l = Arc::new(Mutex::new(vec![]));
        let bad = Fake {
            serial: 0,
            script: VecDeque::new(),
            log: l,
            status: vec![1, 0, 0, 0],
        };
        let mut bus = FakeBus(VecDeque::from(vec![Box::new(bad) as Box<dyn BootLink>]));
        let e = run(
            &mut bus,
            &mut files(),
            Duration::from_secs(5),
            Duration::ZERO,
            &|| false,
            &mut |_| {},
        )
        .unwrap_err();
        assert!(matches!(e, Error::Usb(_)), "{e}");
        let mut empty = FakeBus(VecDeque::new());
        let e = run(
            &mut empty,
            &mut files(),
            Duration::from_millis(600),
            Duration::ZERO,
            &|| false,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(e.code(), "no_box");
    }

    #[test]
    fn names_are_checked_before_lookup() {
        assert!(name_ok("config.txt") && name_ok("overlays/x.dtbo"));
        for bad in ["", "../x", "a/../b", "/etc/passwd", "a\\b"] {
            assert!(!name_ok(bad), "{bad}");
        }
    }

    struct TwoModules;
    impl BootBus for TwoModules {
        fn next_device(&mut self, _: Duration) -> Result<Option<Box<dyn BootLink>>> {
            Ok(None)
        }
        fn present(&mut self) -> Option<usize> {
            Some(2)
        }
    }
    struct NoFiles;
    impl BootFiles for NoFiles {
        fn get(&mut self, _: &str) -> Option<Vec<u8>> {
            None
        }
    }

    struct NoDriver;
    impl BootBus for NoDriver {
        fn next_device(&mut self, _: Duration) -> Result<Option<Box<dyn BootLink>>> {
            Ok(None)
        }
        fn present(&mut self) -> Option<usize> {
            Some(1)
        }
        fn driver_missing(&mut self) -> bool {
            true
        }
    }

    fn dev(v: u16, p: u16, driver: Option<&str>, problem: Option<u32>) -> SeenDevice {
        SeenDevice {
            vendor: v,
            product: p,
            driver: driver.map(String::from),
            problem,
        }
    }

    #[test]
    fn a_faked_device_list_tells_a_boot_rom_without_winusb() {
        // What the owner's Windows 10 showed: "BCM2711 Boot", Code 28, no driver.
        assert!(boot_device_without_winusb(&[dev(
            0x0a5c,
            0x2711,
            None,
            Some(28)
        )]));
        assert!(boot_device_without_winusb(&[dev(
            0x0a5c, 0x2711, None, None
        )]));
        assert!(boot_device_without_winusb(&[dev(
            0x0a5c,
            0x2711,
            Some("usbccgp"),
            None
        )]));
        // The driver is there: nothing to install.
        assert!(!boot_device_without_winusb(&[dev(
            0x0a5c,
            0x2711,
            Some("WinUSB"),
            None
        )]));
        assert!(!boot_device_without_winusb(&[dev(
            0x0a5c,
            0x2711,
            Some("winusb"),
            Some(0)
        )]));
        // Other devices, and no device at all, are not a missing driver.
        assert!(!boot_device_without_winusb(&[
            dev(0x1234, 0x2711, None, Some(28)),
            dev(0x0a5c, 0x0001, None, None)
        ]));
        assert!(!boot_device_without_winusb(&[]));
        // The siblings the installer binds count too.
        assert!(boot_device_without_winusb(&[dev(
            0x0a5c,
            0x2764,
            None,
            Some(28)
        )]));
    }

    #[test]
    fn the_bind_state_is_read_from_the_service_the_system_reports() {
        assert_eq!(bind_state(&[]), Bind::NoDevice);
        assert_eq!(
            bind_state(&[dev(0x1234, 0x2711, None, None)]),
            Bind::NoDevice
        );
        assert_eq!(
            bind_state(&[dev(0x0a5c, 0x2711, None, Some(28))]),
            Bind::NotBound
        );
        assert_eq!(
            bind_state(&[dev(0x0a5c, 0x2711, Some("WinUSB"), Some(0))]),
            Bind::Bound
        );
        assert_eq!(
            bind_state(&[dev(0x0a5c, 0x2711, Some("WinUSB"), Some(28))]),
            Bind::NotBound
        );
    }

    struct Refused;
    impl BootBus for Refused {
        fn next_device(&mut self, _: Duration) -> Result<Option<Box<dyn BootLink>>> {
            std::thread::sleep(Duration::from_millis(20));
            Ok(None)
        }
        fn driver_missing(&mut self) -> bool {
            true
        }
    }

    #[test]
    fn the_driver_step_is_reported_after_the_grace_not_after_the_whole_wait() {
        let t = Instant::now();
        // a 10 minute wait, as the window asks: it must not be waited out
        let e = run(
            &mut Refused,
            &mut NoFiles,
            Duration::from_secs(600),
            Duration::ZERO,
            &|| false,
            &mut |_| {},
        )
        .unwrap_err();
        assert!(
            t.elapsed() < OPEN_REFUSED_GRACE + Duration::from_secs(3),
            "{:?}",
            t.elapsed()
        );
        assert_eq!(
            e.code(),
            if cfg!(windows) {
                "usb_driver_missing"
            } else {
                "usb_access_denied"
            }
        );
    }

    #[test]
    fn a_module_that_is_listed_but_cannot_be_opened_says_the_driver_is_missing() {
        let e = run(
            &mut NoDriver,
            &mut NoFiles,
            Duration::ZERO,
            Duration::ZERO,
            &|| false,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(
            e.code(),
            if cfg!(windows) {
                "usb_driver_missing"
            } else {
                "usb_access_denied"
            }
        );
        // A bus that cannot tell keeps the old answer.
        let e = run(
            &mut TwoModules,
            &mut NoFiles,
            Duration::ZERO,
            Duration::ZERO,
            &|| false,
            &mut |_| {},
        );
        assert_eq!(e.unwrap_err().code(), "two_boxes");
    }

    #[test]
    fn two_modules_in_boot_mode_stop_the_step_before_anything_is_sent() {
        let e = run(
            &mut TwoModules,
            &mut NoFiles,
            Duration::from_secs(1),
            Duration::ZERO,
            &|| false,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(e.code(), "two_boxes");
    }
}
