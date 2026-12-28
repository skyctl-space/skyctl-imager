#![allow(dead_code)]

use skyctl_imager_core::boxdef::{self, BoxDef};
use skyctl_imager_core::sim::{SimTransport, SimWorld};
use skyctl_imager_core::{Device, Transport};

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

/// The person's acknowledgement of everything the RK3568's definition lists.
pub fn ack() -> skyctl_imager_core::guard::Acknowledged {
    let b = rk3568();
    skyctl_imager_core::guard::Acknowledged::new(b, &b.acknowledgements).unwrap()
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
            assert!(
                inside,
                "write at {lba:#x}+{n} is outside the allowed partitions"
            );
        }
    });
}

/// Bytes of sectors [first, first+count) of the simulated disk.
pub fn disk(t: &SimTransport, first: u64, count: u64) -> Vec<u8> {
    let mut v = vec![0u8; (count * 512) as usize];
    t.with(|w| w.disk.read(first, &mut v));
    v
}
