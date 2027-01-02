//! Simulated host disks: every disk is a file. Used by all the tests and by the command line's
//! `--sim-disks <spec.json>`; nothing real is ever touched.
//!
//! A spec file:
//! ```json
//! {"size_bounds": [1000000, 100000000],
//!  "disks": [{"id": "sim-card", "path": "card.img", "size_bytes": 16777216, "model": "SimCard",
//!             "bus": "usb", "removable": true, "mounts": [{"volume": "sim-card-1", "mount_point": "/Volumes/BOOT"}]},
//!            {"id": "sim-emmc", "path": "emmc.img", "model": "RPi-MSD- 0001", "appears_after_rpiboot": true}]}
//! ```
//! Relative paths are relative to the spec file; a missing file is created with `size_bytes`.
//! A disk with `appears_after_rpiboot` is invisible until the simulated rpiboot step ran. A disk
//! that is still mounted cannot be opened for writing (as an operating system would say "busy").

use crate::device::WritePermit;
use crate::hostdisk::{BlockIo, Bus, DiskInfo, FileIo, HostDisks, Mount, SyncOps};
use crate::{Error, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct SimDisk {
    pub info: DiskInfo,
    pub path: PathBuf,
    pub hidden: bool,
}

#[derive(Debug, Default)]
pub struct SimState {
    pub disks: Vec<SimDisk>,
    pub bounds: Option<(u64, u64)>,
    /// Every write sent to any disk: (disk id, offset, length).
    pub writes: Vec<(String, u64, u64)>,
    pub unmounted: Vec<String>,
    pub ejected: Vec<String>,
    /// Opens for writing, by disk id.
    pub write_opens: Vec<String>,
    pub rpiboot_ran: bool,
    /// Writes stop working after this many written bytes (a pulled card).
    pub fail_write_after: Option<u64>,
    /// Reads of this disk return flipped bits at this offset (a card that does not keep what it was given).
    pub corrupt_reads_at: Option<(String, u64)>,
    /// A read of this disk that covers this offset fails with an I/O error (a card that cannot be read to the end).
    pub fail_reads_at: Option<(String, u64)>,
    /// The disk's `fsync` fails with this error number (EIO = 5): the data may not have reached it.
    pub fsync_errno: Option<i32>,
    /// What the simulated rpiboot step reads from the module (`"board"` in the spec).
    pub board_ids: Option<crate::boardid::RawIds>,
    /// How many boxes are in USB boot mode (`"boxes"` in the spec; 0 means one).
    pub boxes: u32,
}

/// How a simulated disk is flushed: like a raw disk on macOS, whose `F_FULLFSYNC` answers ENOTTY
/// (so every simulated flush goes through the "this device does not do that" path), and whose
/// device flush does not exist. `fsync` is the file's, unless a test makes it fail.
struct SimSync {
    f: std::fs::File,
    state: Arc<Mutex<SimState>>,
}

impl SyncOps for SimSync {
    fn fsync(&mut self) -> std::io::Result<()> {
        if let Some(c) = self.state.lock().unwrap().fsync_errno {
            return Err(std::io::Error::from_raw_os_error(c));
        }
        self.f.sync_all()
    }
    fn full_fsync(&mut self) -> std::io::Result<()> {
        #[cfg(unix)]
        {
            Err(std::io::Error::from_raw_os_error(25)) // ENOTTY on macOS and Linux
        }
        #[cfg(not(unix))]
        {
            Err(std::io::ErrorKind::Unsupported.into())
        }
    }
    fn device_flush(&mut self) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

fn sim_file(path: &Path, write: bool, size: u64, state: &Arc<Mutex<SimState>>) -> Result<FileIo> {
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(write)
        .open(path)?;
    FileIo::open_with_sync(
        path,
        write,
        size,
        Box::new(SimSync {
            f,
            state: state.clone(),
        }),
    )
}

#[derive(Clone, Default)]
pub struct SimHosts(Arc<Mutex<SimState>>);

#[derive(Deserialize)]
struct Spec {
    #[serde(default)]
    size_bounds: Option<(u64, u64)>,
    /// The module's ids as the simulated rpiboot step reads them: `{"serial": "7c3e91d2", "mac": "..."}`.
    #[serde(default)]
    board: Option<SpecBoard>,
    /// How many modules are in USB boot mode (default 1); 2 makes the step refuse (`two_boxes`).
    #[serde(default)]
    boxes: Option<u32>,
    disks: Vec<SpecDisk>,
}

#[derive(Deserialize)]
struct SpecBoard {
    #[serde(default)]
    serial: Option<String>,
    #[serde(default)]
    mac: Option<String>,
}

fn t() -> bool {
    true
}

#[derive(Deserialize)]
struct SpecDisk {
    id: String,
    path: String,
    #[serde(default)]
    size_bytes: u64,
    #[serde(default)]
    model: String,
    #[serde(default)]
    serial: String,
    #[serde(default)]
    bus: Option<Bus>,
    #[serde(default = "t")]
    removable: bool,
    #[serde(default)]
    internal: bool,
    #[serde(default)]
    builtin_slot: bool,
    #[serde(default)]
    system: bool,
    #[serde(default)]
    read_only: bool,
    #[serde(default)]
    mounts: Vec<Mount>,
    #[serde(default)]
    appears_after_rpiboot: bool,
    /// A read that covers this byte offset fails (tests of a card that cannot be read).
    #[serde(default)]
    fail_read_at: Option<u64>,
}

impl SimHosts {
    pub fn new() -> SimHosts {
        SimHosts::default()
    }

    pub fn from_spec(spec_path: &Path) -> Result<SimHosts> {
        let raw = std::fs::read(spec_path)
            .map_err(|e| Error::Unsupported(format!("{}: {e}", spec_path.display())))?;
        let spec: Spec = serde_json::from_slice(&raw)
            .map_err(|e| Error::Unsupported(format!("{}: {e}", spec_path.display())))?;
        let base = spec_path.parent().unwrap_or(Path::new("."));
        let hosts = SimHosts::new();
        hosts.with(|s| s.bounds = spec.size_bounds);
        hosts.with(|s| s.boxes = spec.boxes.unwrap_or(1));
        if let Some(b) = spec.board {
            let mut metadata = std::collections::BTreeMap::new();
            if let Some(m) = b.mac {
                metadata.insert("MAC_ADDR".to_string(), m);
            }
            hosts.with(|s| {
                s.board_ids = Some(crate::boardid::RawIds {
                    usb_serial_stage2: b.serial,
                    usb_serial_stage1: None,
                    metadata,
                })
            });
        }
        for d in spec.disks {
            if let Some(at) = d.fail_read_at {
                let id = d.id.clone();
                hosts.with(|s| s.fail_reads_at = Some((id, at)));
            }
            let path = base.join(&d.path);
            if !path.exists() {
                let f = std::fs::File::create(&path)?;
                f.set_len(d.size_bytes)?;
            }
            let size = std::fs::metadata(&path)?.len();
            hosts.add(
                DiskInfo {
                    id: d.id,
                    model: d.model,
                    serial: d.serial,
                    size_bytes: size,
                    bus: d.bus.unwrap_or(Bus::Usb),
                    removable: d.removable,
                    internal: d.internal,
                    builtin_slot: d.builtin_slot,
                    system: d.system,
                    read_only: d.read_only,
                    mounts: d.mounts,
                    layout_risk: None,
                },
                path,
                d.appears_after_rpiboot,
            );
        }
        Ok(hosts)
    }

    pub fn add(&self, info: DiskInfo, path: PathBuf, hidden: bool) {
        self.with(|s| s.disks.push(SimDisk { info, path, hidden }));
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut SimState) -> R) -> R {
        f(&mut self.0.lock().unwrap())
    }

    /// The simulated rpiboot step: the hidden disks appear.
    pub fn reveal(&self) {
        self.with(|s| {
            s.rpiboot_ran = true;
            for d in &mut s.disks {
                d.hidden = false;
            }
        });
    }
}

struct SimIo {
    inner: FileIo,
    id: String,
    state: Arc<Mutex<SimState>>,
}

impl BlockIo for SimIo {
    fn size(&self) -> u64 {
        self.inner.size()
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<()> {
        self.inner.read_at(offset, buf)?;
        let st = self.state.lock().unwrap();
        if let Some((id, at)) = &st.fail_reads_at
            && *id == self.id
            && *at >= offset
            && *at < offset + buf.len() as u64
        {
            return Err(Error::Io(std::io::Error::from_raw_os_error(5)));
        }
        if let Some((id, at)) = &st.corrupt_reads_at
            && *id == self.id
            && *at >= offset
            && *at < offset + buf.len() as u64
        {
            buf[(*at - offset) as usize] ^= 0x01;
        }
        Ok(())
    }
    fn write_at(&mut self, permit: &WritePermit, offset: u64, data: &[u8]) -> Result<()> {
        {
            let mut st = self.state.lock().unwrap();
            if let Some(limit) = st.fail_write_after {
                let done: u64 = st.writes.iter().map(|w| w.2).sum();
                if done + data.len() as u64 > limit {
                    return Err(Error::Disconnected("the simulated disk was pulled".into()));
                }
            }
            st.writes.push((self.id.clone(), offset, data.len() as u64));
        }
        self.inner.write_at(permit, offset, data)
    }
    fn flush(&mut self) -> Result<()> {
        self.inner.flush()
    }
}

impl HostDisks for SimHosts {
    fn list(&mut self) -> Result<Vec<DiskInfo>> {
        Ok(self.with(|s| {
            s.disks
                .iter()
                .filter(|d| !d.hidden)
                .map(|d| d.info.clone())
                .collect()
        }))
    }

    fn unmount(&mut self, id: &str) -> Result<()> {
        self.with(|s| {
            let d = s
                .disks
                .iter_mut()
                .find(|d| d.info.id == id && !d.hidden)
                .ok_or_else(|| Error::NoDisk(id.into()))?;
            d.info.mounts.clear();
            s.unmounted.push(id.to_string());
            Ok(())
        })
    }

    fn open_read(&mut self, id: &str) -> Result<Box<dyn BlockIo>> {
        let (path, size) = self
            .with(|s| {
                s.disks
                    .iter()
                    .find(|d| d.info.id == id && !d.hidden)
                    .map(|d| (d.path.clone(), d.info.size_bytes))
            })
            .ok_or_else(|| Error::NoDisk(id.into()))?;
        let state = self.0.clone();
        Ok(Box::new(SimIo {
            inner: sim_file(&path, false, size, &state)?,
            id: id.into(),
            state,
        }))
    }

    fn open_write(&mut self, _permit: &WritePermit, id: &str) -> Result<Box<dyn BlockIo>> {
        let (path, size) = self.with(|s| {
            let d = s
                .disks
                .iter()
                .find(|d| d.info.id == id && !d.hidden)
                .ok_or_else(|| Error::NoDisk(id.into()))?;
            if !d.info.mounts.is_empty() {
                return Err(Error::Io(std::io::Error::other(
                    "resource busy: a volume of this disk is still mounted",
                )));
            }
            let r = (d.path.clone(), d.info.size_bytes);
            s.write_opens.push(id.to_string());
            Ok(r)
        })?;
        Ok(Box::new(SimIo {
            inner: sim_file(&path, true, size, &self.0)?,
            id: id.into(),
            state: self.0.clone(),
        }))
    }

    fn eject(&mut self, id: &str) -> Result<()> {
        self.with(|s| s.ejected.push(id.to_string()));
        Ok(())
    }

    fn is_simulated(&self) -> bool {
        true
    }

    fn size_bounds_override(&self) -> Option<(u64, u64)> {
        self.with(|s| s.bounds)
    }
}

/// The simulated rpiboot step: the hidden disks appear (or the step fails).
pub struct SimBootStep {
    pub hosts: SimHosts,
    pub fail: Option<Error>,
}

impl crate::rpiboot::BootStep for SimBootStep {
    fn run(&mut self, _cancel: &dyn Fn() -> bool, on_event: &mut dyn FnMut(&str)) -> Result<()> {
        if self.hosts.with(|s| s.boxes) > 1 {
            return Err(Error::TwoBoxes(
                "two Raspberry Pi modules are in USB boot mode. Unplug one.".into(),
            ));
        }
        on_event("sending the boot loader");
        on_event("serving the boot files");
        for (n, len) in [
            ("bootcode4.bin", 52_512),
            ("bootfiles.bin", 1_536_000),
            ("boot.img", 29_360_640),
        ] {
            on_event(&format!("served {n} ({len} bytes)"));
        }
        if let Some(e) = self.fail.take() {
            return Err(e);
        }
        self.hosts.reveal();
        Ok(())
    }

    fn ids(&self) -> Option<crate::boardid::RawIds> {
        self.hosts.with(|s| {
            if s.rpiboot_ran {
                s.board_ids.clone()
            } else {
                None
            }
        })
    }
}
