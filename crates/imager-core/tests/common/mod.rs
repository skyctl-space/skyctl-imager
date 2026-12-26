#![allow(dead_code)]

use skyctl_imager_core::boxdef::{self, BoxDef};
use skyctl_imager_core::sim::{SimTransport, SimWorld};
use skyctl_imager_core::{Device, Transport};
use std::path::Path;

pub fn rk3568() -> &'static BoxDef {
    boxdef::find("asiair-plus-rk3568").unwrap()
}

/// A simulated RK3568 already plugged in in download mode.
pub fn plugged() -> SimTransport {
    let t = SimTransport::new(SimWorld::rk3568_small());
    t.with(|w| w.plug_loader());
    t
}

pub fn open(t: &SimTransport) -> Box<dyn Device> {
    let mut t2 = t.clone();
    let id = t2.scan().unwrap()[0].id.clone();
    t2.open(&id).unwrap()
}

pub fn never() -> impl Fn() -> bool {
    || false
}

/// Takes a backup of the simulated unit into `root`; returns its folder.
pub fn take_backup(t: &SimTransport, root: &Path) -> std::path::PathBuf {
    let mut dev = open(t);
    let cancel = never();
    let mut p = |_: &skyctl_imager_core::Progress| {};
    skyctl_imager_core::backup::run(
        dev.as_mut(),
        skyctl_imager_core::backup::BackupJob { boxdef: rk3568(), root, simulated: true, cancel: &cancel, progress: &mut p },
    )
    .unwrap()
}

/// Every write recorded by the simulator lies in a partition the box definition allows and
/// at or above the write floor.
pub fn assert_writes_in_floor(t: &SimTransport) {
    let b = rk3568();
    t.with(|w| {
        let mut buf = vec![0u8; 34 * 512];
        w.disk.read(0, &mut buf);
        let gpt = skyctl_imager_core::gpt::Gpt::read(&mut |lba, out| {
            let o = lba as usize * 512;
            out.copy_from_slice(&buf[o..o + out.len()]);
            Ok(())
        })
        .unwrap();
        let floor = b.layout().write_floor_lba;
        for (lba, n) in &w.writes {
            assert!(*lba >= floor, "write at {lba:#x} is below the floor");
            let inside = b.write_allow.iter().any(|name| {
                let p = gpt.find(name).unwrap();
                *lba >= p.first_lba && lba + n <= p.last_lba + 1
            });
            assert!(inside, "write at {lba:#x}+{n} is outside the allowed partitions");
        }
    });
}

/// Bytes of sectors [first, first+count) of the simulated disk.
pub fn disk(t: &SimTransport, first: u64, count: u64) -> Vec<u8> {
    let mut v = vec![0u8; (count * 512) as usize];
    t.with(|w| w.disk.read(first, &mut v));
    v
}
