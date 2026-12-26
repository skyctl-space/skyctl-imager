//! The simulated box: the default back end. A sparse in-memory eMMC with a GPT laid out like
//! the RK3568 ASIAIR Plus's (the fixed start, smaller partitions), the box's own system as a
//! small synthetic ext4 (`tests/fixtures/sim-stock-rootfs.ext4.zst`, every file in it made
//! up), and a "person" who plugs the box in and out when the app asks (or when a test or the
//! simulator panel says so). It records every write, so tests can check what was sent.

use crate::device::{Device, Found, PersonStep, Transport, UsbMode, WritePermit};
use crate::gpt::{self, SECTOR};
use crate::{Error, Result};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CHUNK_SECTORS: u64 = 2048;
const CHUNK_BYTES: usize = CHUNK_SECTORS as usize * SECTOR;

/// The disk GUID of the simulated unit (made up).
pub const SIM_DISK_GUID: [u8; 16] = *b"SIMULATED-BOX-01";

/// The simulated unit's partitions: the RK3568's fixed start (loader area, uboot at 0x4000,
/// misc at 0x6000, boot at 0x8000) with the rest shrunk so a backup takes seconds.
pub const SIM_LAYOUT: &[(&str, u64, u64)] = &[
    ("uboot", 0x4000, 0x2000),
    ("misc", 0x6000, 0x2000),
    ("boot", 0x8000, 0x8000),
    ("recovery", 0x10000, 0x2000),
    ("asiair", 0x12000, 0x20000),
    ("pi", 0x32000, 0x1000),
    ("rootfs", 0x33000, 0x8000),
    ("swap", 0x3B000, 0x4000),
];
pub const SIM_CAPACITY: u64 = 0x3F000 + 34;

/// The RK3568 256 GB unit's layout (upstream's notes): for the guard's tests.
pub const RK3568_256G_LAYOUT: &[(&str, u64, u64)] = &[
    ("uboot", 0x4000, 0x2000),
    ("misc", 0x6000, 0x2000),
    ("boot", 0x8000, 0x20000),
    ("recovery", 0x28000, 0x10000),
    ("asiair", 0x38000, 0x1BC00000),
    ("pi", 0x1BC38000, 0x100000),
    ("rootfs", 0x1BD38000, 0xE00000),
    ("swap", 0x1CB38000, 0x6C0000),
];
pub const RK3568_256G_CAPACITY: u64 = 488_636_416;

/// The RK3568 32 GB unit: the same order, a 20 GiB picture partition.
pub const RK3568_32G_LAYOUT: &[(&str, u64, u64)] = &[
    ("uboot", 0x4000, 0x2000),
    ("misc", 0x6000, 0x2000),
    ("boot", 0x8000, 0x20000),
    ("recovery", 0x28000, 0x10000),
    ("asiair", 0x38000, 0x2800000),
    ("pi", 0x2838000, 0x100000),
    ("rootfs", 0x2938000, 0xE00000),
    ("swap", 0x3738000, 0x200000),
];
pub const RK3568_32G_CAPACITY: u64 = 61_071_360;

#[derive(Default)]
pub struct SparseDisk {
    chunks: HashMap<u64, Vec<u8>>,
    pub capacity: u64,
}

impl SparseDisk {
    pub fn read(&self, lba: u64, buf: &mut [u8]) {
        let mut done = 0;
        let mut sector = lba;
        while done < buf.len() {
            let c = sector / CHUNK_SECTORS;
            let off = ((sector % CHUNK_SECTORS) as usize) * SECTOR;
            let n = (CHUNK_BYTES - off).min(buf.len() - done);
            match self.chunks.get(&c) {
                Some(ch) => buf[done..done + n].copy_from_slice(&ch[off..off + n]),
                None => buf[done..done + n].fill(0),
            }
            done += n;
            sector += (n / SECTOR) as u64;
        }
    }
    pub fn write(&mut self, lba: u64, data: &[u8]) {
        let mut done = 0;
        let mut sector = lba;
        while done < data.len() {
            let c = sector / CHUNK_SECTORS;
            let off = ((sector % CHUNK_SECTORS) as usize) * SECTOR;
            let n = (CHUNK_BYTES - off).min(data.len() - done);
            let ch = self.chunks.entry(c).or_insert_with(|| vec![0u8; CHUNK_BYTES]);
            ch[off..off + n].copy_from_slice(&data[done..done + n]);
            done += n;
            sector += (n / SECTOR) as u64;
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Change {
    PlugLoader,
    LeaveAndBoot,
}

pub struct SimWorld {
    pub disk: SparseDisk,
    /// What is on USB now.
    pub present: Option<UsbMode>,
    /// Bumped at every plug or unplug: an open handle from before fails as disconnected.
    pub connection: u64,
    /// When the box started its own system (left download mode by a power cycle).
    pub booted_at: Option<Instant>,
    /// Play the person's part by itself (the app's demo mode). Tests set it off and plug by hand.
    pub auto: bool,
    pub delay: Duration,
    pending: Option<(Instant, Change)>,
    /// Behave like the RK3568's stock loader: reads at or past `read_limit_lba` return 0xCC.
    pub read_limit: Option<u64>,
    /// Pull the cable after this many more written bytes.
    pub fail_write_after: Option<u64>,
    /// Slow the copy down for the demo (bytes per second); None in tests.
    pub throttle: Option<u64>,
    /// Every write sent to the device: (first sector, sector count).
    pub writes: Vec<(u64, u64)>,
    pub resets: u32,
}

impl SimWorld {
    /// An RK3568-like unit with the small layout and the synthetic stock system.
    pub fn rk3568_small() -> SimWorld {
        let mut w = SimWorld::with_layout(SIM_DISK_GUID, SIM_CAPACITY, SIM_LAYOUT);
        // Start-up area: a recognisable synthetic pattern after the GPT.
        let mut loader = vec![0u8; 64 * SECTOR];
        for (i, b) in loader.iter_mut().enumerate() {
            *b = (i % 251) as u8;
        }
        w.disk.write(64, &loader);
        w.disk.write(0x4000, &pattern(b"SIM-UBOOT ", 2 * CHUNK_BYTES));
        w.disk.write(0x6000, &pattern(b"SIM-MISC ", SECTOR * 8));
        w.disk.write(0x8000, &stock_kernel());
        w.disk.write(0x10000, &pattern(b"SIM-RECOVERY ", CHUNK_BYTES));
        w.disk.write(0x12000, &pattern(b"SIM-PICTURES ", SECTOR * 64));
        w.disk.write(0x32000, &pattern(b"SIM-SETTINGS ", SECTOR * 64));
        w.disk.write(0x33000, &sim_stock_rootfs());
        w
    }

    /// A unit with this GPT and nothing else (for tests on the real layouts: the disk is sparse).
    pub fn with_layout(guid: [u8; 16], capacity: u64, layout: &[(&str, u64, u64)]) -> SimWorld {
        let mut disk = SparseDisk { capacity, ..Default::default() };
        disk.write(0, &gpt::build(guid, capacity, layout));
        SimWorld {
            disk,
            present: None,
            connection: 0,
            booted_at: None,
            auto: false,
            delay: Duration::from_millis(1500),
            pending: None,
            read_limit: None,
            fail_write_after: None,
            throttle: None,
            writes: Vec::new(),
            resets: 0,
        }
    }

    pub fn plug_loader(&mut self) {
        self.present = Some(UsbMode::Loader);
        self.connection += 1;
        self.booted_at = None;
        self.pending = None;
    }
    pub fn plug_maskrom(&mut self) {
        self.present = Some(UsbMode::Maskrom);
        self.connection += 1;
        self.booted_at = None;
        self.pending = None;
    }
    /// The person pulls the USB cable (or the 12 V while in download mode).
    pub fn unplug(&mut self) {
        self.present = None;
        self.connection += 1;
        self.pending = None;
    }
    /// The person power-cycles the box without the reset button: it starts its own system.
    pub fn power_cycle(&mut self) {
        self.unplug();
        self.booted_at = Some(Instant::now());
    }

    fn settle(&mut self) {
        if let Some((at, ch)) = self.pending {
            if Instant::now() >= at {
                self.pending = None;
                match ch {
                    Change::PlugLoader => self.plug_loader(),
                    Change::LeaveAndBoot => self.power_cycle(),
                }
            }
        }
    }
}

fn pattern(tag: &[u8], len: usize) -> Vec<u8> {
    tag.iter().copied().cycle().take(len).collect()
}

fn stock_kernel() -> Vec<u8> {
    let mut v = pattern(b"SIM-STOCK-KERNEL ", 3 * CHUNK_BYTES);
    v[..8].copy_from_slice(b"ANDROID!");
    v
}

/// The synthetic stock system (a 512 KiB ext4 with three made-up firmware files).
pub fn sim_stock_rootfs() -> Vec<u8> {
    zstd::decode_all(&include_bytes!("../tests/fixtures/sim-stock-rootfs.ext4.zst")[..]).expect("fixture decodes")
}

#[derive(Clone)]
pub struct SimTransport {
    pub world: Arc<Mutex<SimWorld>>,
}

impl SimTransport {
    pub fn new(world: SimWorld) -> SimTransport {
        SimTransport { world: Arc::new(Mutex::new(world)) }
    }
    pub fn with<R>(&self, f: impl FnOnce(&mut SimWorld) -> R) -> R {
        f(&mut self.world.lock().unwrap())
    }
}

impl Transport for SimTransport {
    fn scan(&mut self) -> Result<Vec<Found>> {
        let mut w = self.world.lock().unwrap();
        w.settle();
        Ok(w.present
            .map(|mode| Found { id: format!("sim-{}", w.connection), mode, vendor_id: 0x2207, product_id: 0x350a })
            .into_iter()
            .collect())
    }

    fn open(&mut self, id: &str) -> Result<Box<dyn Device>> {
        let w = self.world.lock().unwrap();
        if w.present != Some(UsbMode::Loader) || id != format!("sim-{}", w.connection) {
            return Err(Error::Disconnected("the simulated box is not in download mode".into()));
        }
        Ok(Box::new(SimDevice { world: self.world.clone(), connection: w.connection }))
    }

    fn hint(&mut self, step: PersonStep) {
        let mut w = self.world.lock().unwrap();
        if !w.auto {
            return;
        }
        let at = Instant::now() + w.delay;
        match step {
            PersonStep::EnterDownloadMode if w.present != Some(UsbMode::Loader) && w.pending.is_none() => {
                w.pending = Some((at, Change::PlugLoader))
            }
            PersonStep::LeaveDownloadMode if w.present.is_some() && w.pending.is_none() => {
                w.pending = Some((at, Change::LeaveAndBoot))
            }
            _ => {}
        }
    }

    fn probe(&mut self, _host: &str, _port: u16) -> bool {
        let mut w = self.world.lock().unwrap();
        w.settle();
        w.present.is_none() && w.booted_at.is_some_and(|t| t.elapsed() >= w.delay)
    }

    fn is_simulated(&self) -> bool {
        true
    }
}

pub struct SimDevice {
    world: Arc<Mutex<SimWorld>>,
    connection: u64,
}

impl SimDevice {
    fn check(&self, w: &SimWorld) -> Result<()> {
        if w.connection != self.connection || w.present != Some(UsbMode::Loader) {
            return Err(Error::Disconnected("the simulated box left USB".into()));
        }
        Ok(())
    }
    fn throttle(&self, bytes: usize) {
        let t = self.world.lock().unwrap().throttle;
        if let Some(bps) = t {
            std::thread::sleep(Duration::from_secs_f64(bytes as f64 / bps as f64));
        }
    }
}

impl Device for SimDevice {
    fn capacity_sectors(&mut self) -> Result<u64> {
        let w = self.world.lock().unwrap();
        self.check(&w)?;
        Ok(w.disk.capacity)
    }

    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<()> {
        assert_eq!(buf.len() % SECTOR, 0);
        self.throttle(buf.len());
        let w = self.world.lock().unwrap();
        self.check(&w)?;
        let n = (buf.len() / SECTOR) as u64;
        if lba + n > w.disk.capacity {
            return Err(Error::Usb("read past the end of the disk".into()));
        }
        w.disk.read(lba, buf);
        if let Some(limit) = w.read_limit {
            for s in 0..n {
                if lba + s >= limit {
                    buf[(s as usize) * SECTOR..(s as usize + 1) * SECTOR].fill(0xCC);
                }
            }
        }
        Ok(())
    }

    fn write(&mut self, _permit: &WritePermit, lba: u64, data: &[u8]) -> Result<()> {
        assert_eq!(data.len() % SECTOR, 0);
        self.throttle(data.len());
        let mut w = self.world.lock().unwrap();
        self.check(&w)?;
        let n = (data.len() / SECTOR) as u64;
        if lba + n > w.disk.capacity {
            return Err(Error::Usb("write past the end of the disk".into()));
        }
        if let Some(left) = w.fail_write_after {
            if (data.len() as u64) > left {
                w.fail_write_after = None;
                w.unplug();
                return Err(Error::Disconnected("the simulated cable was pulled".into()));
            }
            w.fail_write_after = Some(left - data.len() as u64);
        }
        w.writes.push((lba, n));
        w.disk.write(lba, data);
        Ok(())
    }

    fn reset(&mut self) -> Result<()> {
        let mut w = self.world.lock().unwrap();
        self.check(&w)?;
        w.resets += 1;
        w.power_cycle();
        Ok(())
    }
}
