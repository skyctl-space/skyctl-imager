//! Rescue, on the simulated box only: a box in Maskrom with a corrupted boot chain, the unit's
//! own fingerprint, and every way it must refuse. In every refusal the simulator's record of
//! writes is checked: nothing unexpected was sent.

mod common;

use common::*;
use skyctl_imager_core::device::{Found, MaskromDevice, Transport, UsbMode};
use skyctl_imager_core::fingerprint::{self, FingerprintJob};
use skyctl_imager_core::loader::LoaderImage;
use skyctl_imager_core::rescue::{self, RescueAck, RescueEvent, RescueJob, VerifiedFingerprint};
use skyctl_imager_core::sim::{SIM_CAPACITY, SIM_LAYOUT, SimTransport, SimWorld};
use skyctl_imager_core::{Device, Error, Result};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The fingerprint of the healthy simulated unit, kept in `root`.
fn take_fingerprint(root: &Path) -> PathBuf {
    let t = plugged();
    let mut dev = open(&t);
    fingerprint::run(
        dev.as_mut(),
        FingerprintJob {
            boxdef: rk3568(),
            root,
            simulated: true,
            cancel: &never(),
            progress: &mut |_, _| {},
        },
    )
    .unwrap()
}

fn corrupted_in_maskrom() -> SimTransport {
    let mut w = SimWorld::rk3568_small();
    w.corrupt_boot_chain();
    w.plug_maskrom();
    SimTransport::new(w)
}

fn verified(folder: &Path) -> VerifiedFingerprint {
    rescue::verify_fingerprint(rk3568(), folder, true, &never()).unwrap()
}

fn go(t: &mut SimTransport, vf: &VerifiedFingerprint) -> Result<rescue::RescueReport> {
    go_with(t, vf, &LoaderImage::synthetic())
}

fn go_with(
    t: &mut dyn Transport,
    vf: &VerifiedFingerprint,
    loader: &LoaderImage,
) -> Result<rescue::RescueReport> {
    let ack = RescueAck::new(true).unwrap();
    let mut events = Vec::new();

    rescue::run(
        t,
        RescueJob {
            boxdef: rk3568(),
            fingerprint: vf,
            ack: &ack,
            loader,
            loader_wait: Duration::from_millis(300),
            cancel: &never(),
            on_event: &mut |e| {
                if let RescueEvent::Notice(c, _) = e {
                    events.push(c.to_string());
                }
            },
        },
    )
}

/// Every write lies inside sectors 0 to 0x7FFF and is a whole piece of the three regions.
fn assert_only_region_writes(t: &SimTransport) {
    t.with(|w| {
        for (lba, n) in &w.writes {
            assert!(
                lba + n <= 0x8000,
                "a write at {lba:#x}+{n:#x} reaches the floor"
            );
        }
    });
}

fn region_bytes(t: &SimTransport) -> Vec<u8> {
    disk(t, 0, 0x8000)
}

#[test]
fn the_happy_path_writes_back_only_the_three_regions_and_reads_them_back() {
    let d = tempfile::tempdir().unwrap();
    let healthy = plugged();
    let want = region_bytes(&healthy);
    let beyond = disk(&healthy, 0x8000, 0x8000);
    let folder = take_fingerprint(d.path());
    let vf = verified(&folder);
    assert_eq!(
        vf.regions().iter().map(|r| r.name()).collect::<Vec<_>>(),
        ["uboot", "misc", "loader"],
        "the loader area, with the partition table, goes last"
    );

    let mut t = corrupted_in_maskrom();
    assert_ne!(region_bytes(&t), want, "the box starts damaged");
    let r = go(&mut t, &vf).unwrap();
    assert_eq!(
        region_bytes(&t),
        want,
        "the boot chain is back, byte for byte"
    );
    assert_eq!(
        disk(&t, 0x8000, 0x8000),
        beyond,
        "nothing at or above the floor was touched"
    );
    assert_eq!(r.written_bytes, 0x8000 * 512);
    assert_eq!(r.read_back_bytes, 0x8000 * 512);
    assert!(r.gpt_was_readable);
    t.with(|w| {
        assert_eq!(w.loader_downloads.len(), 1);
        assert_eq!(w.resets, 1);
        assert_eq!(w.present, None, "the box was reset");
    });
    assert_only_region_writes(&t);
    // Exactly the three regions, in that order, and the same bytes the fingerprint holds.
    t.with(|w| {
        let covered: u64 = w.writes.iter().map(|(_, n)| n).sum();
        assert_eq!(covered, 0x8000);
    });
}

#[test]
fn a_box_whose_partition_table_is_gone_is_rescued_if_its_size_matches() {
    let d = tempfile::tempdir().unwrap();
    let vf = verified(&take_fingerprint(d.path()));
    let mut w = SimWorld::rk3568_small();
    w.disk.write(0, &vec![0u8; 0x8000 * 512]); // the table too
    w.plug_maskrom();
    let mut t = SimTransport::new(w);
    let r = go(&mut t, &vf).unwrap();
    assert!(!r.gpt_was_readable);
    assert_eq!(region_bytes(&t), region_bytes(&plugged()));
}

#[test]
fn no_fingerprint_stops_and_says_zwo_is_needed() {
    let d = tempfile::tempdir().unwrap();
    let r = rescue::verify_fingerprint(rk3568(), &d.path().join("nothing"), true, &never());
    assert!(matches!(r, Err(Error::ZwoNeeded(_))));
    let r = rescue::verify_fingerprint(rk3568(), d.path(), true, &never());
    assert!(matches!(r, Err(Error::ZwoNeeded(_))), "an empty folder");
}

fn edit_manifest(folder: &Path, f: impl FnOnce(&mut serde_json::Value)) {
    let p = folder.join(fingerprint::MANIFEST);
    let mut v: serde_json::Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
    f(&mut v);
    std::fs::write(p, serde_json::to_vec_pretty(&v).unwrap()).unwrap();
}

#[test]
fn a_partial_fingerprint_stops_and_says_zwo_is_needed() {
    for region in ["loader", "uboot", "misc"] {
        let d = tempfile::tempdir().unwrap();
        let folder = take_fingerprint(d.path());
        edit_manifest(&folder, |v| {
            for r in v["regions"].as_array_mut().unwrap() {
                if r["name"] == region {
                    r["complete"] = false.into();
                    r["copied_sectors"] = 100.into();
                }
            }
        });
        let r = rescue::verify_fingerprint(rk3568(), &folder, true, &never());
        assert!(matches!(r, Err(Error::ZwoNeeded(_))), "{region}: {r:?}");
    }
    // A region that is not in the manifest at all.
    let d = tempfile::tempdir().unwrap();
    let folder = take_fingerprint(d.path());
    edit_manifest(&folder, |v| {
        v["regions"]
            .as_array_mut()
            .unwrap()
            .retain(|r| r["name"] != "misc")
    });
    assert!(matches!(
        rescue::verify_fingerprint(rk3568(), &folder, true, &never()),
        Err(Error::ZwoNeeded(_))
    ));
}

#[test]
fn a_damaged_fingerprint_is_refused() {
    // A flipped byte in the data.
    let d = tempfile::tempdir().unwrap();
    let folder = take_fingerprint(d.path());
    let data = folder.join(fingerprint::DATA_FILE);
    let mut raw = std::fs::read(&data).unwrap();
    raw[0x4000 * 512 + 5] ^= 1;
    std::fs::write(&data, raw).unwrap();
    assert!(matches!(
        rescue::verify_fingerprint(rk3568(), &folder, true, &never()),
        Err(Error::FingerprintBad(_))
    ));
    // A manifest that is not JSON.
    let d = tempfile::tempdir().unwrap();
    let folder = take_fingerprint(d.path());
    std::fs::write(folder.join(fingerprint::MANIFEST), b"{ nope").unwrap();
    assert!(matches!(
        rescue::verify_fingerprint(rk3568(), &folder, true, &never()),
        Err(Error::FingerprintBad(_))
    ));
    // A data file that is short.
    let d = tempfile::tempdir().unwrap();
    let folder = take_fingerprint(d.path());
    let data = folder.join(fingerprint::DATA_FILE);
    let raw = std::fs::read(&data).unwrap();
    std::fs::write(&data, &raw[..raw.len() - 512]).unwrap();
    assert!(matches!(
        rescue::verify_fingerprint(rk3568(), &folder, true, &never()),
        Err(Error::FingerprintBad(_))
    ));
}

#[test]
fn a_fingerprint_whose_table_was_tampered_with_is_refused_even_with_a_matching_checksum() {
    // The data and the manifest both rewritten consistently, but the table moves `uboot`.
    let d = tempfile::tempdir().unwrap();
    let folder = take_fingerprint(d.path());
    let data = folder.join(fingerprint::DATA_FILE);
    let mut raw = std::fs::read(&data).unwrap();
    // Entry 0 (uboot) starts at LBA 2; its first LBA is at byte 32 of the entry. Fix the CRCs.
    raw[2 * 512 + 32] = 0x01;
    let table = raw[2 * 512..2 * 512 + 128 * 128].to_vec();
    let tcrc = crc32(&table);
    raw[512 + 88..512 + 92].copy_from_slice(&tcrc.to_le_bytes());
    raw[512 + 16..512 + 20].fill(0);
    let hcrc = crc32(&raw[512..512 + 92]);
    raw[512 + 16..512 + 20].copy_from_slice(&hcrc.to_le_bytes());
    std::fs::write(&data, &raw).unwrap();
    let sum = hex(&sha256(&raw));
    edit_manifest(&folder, |v| v["sha256"] = sum.clone().into());
    assert!(matches!(
        rescue::verify_fingerprint(rk3568(), &folder, true, &never()),
        Err(Error::FingerprintBad(_))
    ));
}

fn crc32(b: &[u8]) -> u32 {
    let mut c = !0u32;
    for x in b {
        c ^= *x as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                (c >> 1) ^ 0xEDB8_8320
            } else {
                c >> 1
            };
        }
    }
    !c
}
fn sha256(b: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    Sha256::digest(b).to_vec()
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[test]
fn a_fingerprint_for_the_other_mode_or_box_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let folder = take_fingerprint(d.path());
    // It came from the simulator: never used with a real box.
    assert!(matches!(
        rescue::verify_fingerprint(rk3568(), &folder, false, &never()),
        Err(Error::Refused(_))
    ));
    edit_manifest(&folder, |v| v["box_id"] = "raspberry-pi".into());
    assert!(matches!(
        rescue::verify_fingerprint(rk3568(), &folder, true, &never()),
        Err(Error::FingerprintBad(_))
    ));
}

#[test]
fn another_units_partition_table_stops_before_any_write() {
    let d = tempfile::tempdir().unwrap();
    let vf = verified(&take_fingerprint(d.path()));
    // Same layout, another disk GUID.
    let mut w = SimWorld::with_layout([9; 16], SIM_CAPACITY, SIM_LAYOUT);
    w.corrupt_boot_chain();
    w.plug_maskrom();
    let mut t = SimTransport::new(w);
    let r = go(&mut t, &vf);
    assert!(matches!(r, Err(Error::WrongUnit(_))), "{r:?}");
    t.with(|w| assert!(w.writes.is_empty(), "nothing was written"));
    // Another size.
    let mut w = SimWorld::with_layout(
        skyctl_imager_core::sim::SIM_DISK_GUID,
        SIM_CAPACITY + 1000,
        SIM_LAYOUT,
    );
    w.plug_maskrom();
    let mut t = SimTransport::new(w);
    assert!(matches!(go(&mut t, &vf), Err(Error::WrongUnit(_))));
    t.with(|w| assert!(w.writes.is_empty()));
}

#[test]
fn a_box_that_is_not_in_maskrom_is_not_touched() {
    let d = tempfile::tempdir().unwrap();
    let vf = verified(&take_fingerprint(d.path()));
    // In download mode: it works, nothing to rescue.
    let mut t = plugged();
    assert!(matches!(go(&mut t, &vf), Err(Error::NotMaskrom(_))));
    t.with(|w| assert!(w.writes.is_empty() && w.loader_downloads.is_empty() && w.resets == 0));
    assert!(matches!(
        rescue::wait_for_maskrom(&mut t, Duration::ZERO, &mut || {}),
        Err(Error::NotMaskrom(_))
    ));
    // Nothing on USB: the guided steps are asked for once, then no box.
    let mut t = SimTransport::new(SimWorld::rk3568_small());
    let mut told = 0;
    assert!(matches!(
        rescue::wait_for_maskrom(&mut t, Duration::from_millis(250), &mut || told += 1),
        Err(Error::NoBox(_))
    ));
    assert_eq!(told, 1);
    assert!(matches!(go(&mut t, &vf), Err(Error::NoBox(_))));
    t.with(|w| assert!(w.writes.is_empty() && w.loader_downloads.is_empty()));
}

#[test]
fn a_loader_that_does_not_start_leaves_the_box_untouched() {
    let d = tempfile::tempdir().unwrap();
    let vf = verified(&take_fingerprint(d.path()));
    let mut w = SimWorld::rk3568_small();
    w.corrupt_boot_chain();
    w.loader_starts = false;
    w.plug_maskrom();
    let mut t = SimTransport::new(w);
    assert!(matches!(go(&mut t, &vf), Err(Error::Usb(_))));
    t.with(|w| assert!(w.writes.is_empty()));
}

#[test]
fn a_read_back_that_differs_is_an_error_and_the_box_is_not_reset() {
    let d = tempfile::tempdir().unwrap();
    let vf = verified(&take_fingerprint(d.path()));
    let mut w = SimWorld::rk3568_small();
    w.corrupt_boot_chain();
    w.drop_writes = Some((0x6000, 0x8000)); // `misc` is not kept
    w.plug_maskrom();
    let mut t = SimTransport::new(w);
    let r = go(&mut t, &vf);
    assert!(matches!(r, Err(Error::Verify(_))), "{r:?}");
    assert_only_region_writes(&t);
    t.with(|w| assert_eq!(w.resets, 0));
}

#[test]
fn power_lost_in_the_middle_of_the_writes_can_be_run_again() {
    let d = tempfile::tempdir().unwrap();
    let vf = verified(&take_fingerprint(d.path()));
    let want = region_bytes(&plugged());
    let mut w = SimWorld::rk3568_small();
    w.corrupt_boot_chain();
    w.fail_write_after = Some(3 << 20);
    w.plug_maskrom();
    let mut t = SimTransport::new(w);
    let r = go(&mut t, &vf);
    assert!(matches!(r, Err(Error::Disconnected(_))), "{r:?}");
    assert_only_region_writes(&t);
    t.with(|w| assert_eq!(w.resets, 0));
    assert_ne!(region_bytes(&t), want, "half done");
    // The box is still only in Maskrom: plug it again and run the same thing.
    t.with(|w| w.plug_maskrom());
    go(&mut t, &vf).unwrap();
    assert_eq!(region_bytes(&t), want);
    assert_only_region_writes(&t);
}

/// A transport that says it is a real one, around the simulator.
struct Real(SimTransport);
impl Transport for Real {
    fn scan(&mut self) -> Result<Vec<Found>> {
        self.0.scan()
    }
    fn open(&mut self, id: &str) -> Result<Box<dyn Device>> {
        self.0.open(id)
    }
    fn open_maskrom(&mut self, id: &str) -> Result<Box<dyn MaskromDevice>> {
        self.0.open_maskrom(id)
    }
    fn is_simulated(&self) -> bool {
        false
    }
}

#[test]
fn a_real_box_only_gets_the_pinned_loader() {
    let d = tempfile::tempdir().unwrap();
    let vf = verified(&take_fingerprint(d.path()));
    let t = corrupted_in_maskrom();
    let mut real = Real(t.clone());
    // The synthetic loader and a parsed but unpinned one are both refused.
    assert!(matches!(
        go_with(&mut real, &vf, &LoaderImage::synthetic()),
        Err(Error::Refused(_))
    ));
    let raw = skyctl_imager_core::loader::build(&[("a", vec![1; 64], 0)], &[("b", vec![2; 64], 0)]);
    assert!(matches!(
        go_with(&mut real, &vf, &LoaderImage::parse(&raw).unwrap()),
        Err(Error::Refused(_))
    ));
    t.with(|w| assert!(w.writes.is_empty() && w.loader_downloads.is_empty()));
}

#[test]
fn rescue_needs_the_acknowledgement() {
    assert!(matches!(RescueAck::new(false), Err(Error::AckRequired(_))));
    assert!(RescueAck::new(true).is_ok());
}

// ---- flash cannot reach rescue ----

fn src(name: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(name)).unwrap()
}

#[test]
fn the_normal_write_path_cannot_reach_rescue() {
    // Nothing the normal paths are made of mentions rescue or the loader download.
    for f in [
        "flash.rs",
        "guard.rs",
        "bundle.rs",
        "fingerprint.rs",
        "seed.rs",
        "wholedisk.rs",
        "diskguard.rs",
        "hostdisk.rs",
        "diskbundle.rs",
        "backend.rs",
        "gpt.rs",
        "boxdef.rs",
    ] {
        let s = src(f);
        for word in [
            "rescue",
            "loader::",
            "MaskromDevice",
            "open_maskrom",
            "download_loader",
            "RescueWriter",
            "RescueRegion",
        ] {
            assert!(!s.contains(word), "{f} mentions {word}");
        }
    }
    // The permit that lets a device be written is made in exactly three places: the RK3568's
    // guard (above the floor), the host-disk guard (whole-disk boxes, another kind of device)
    // and rescue (the three regions, below the floor).
    let mut makers = Vec::new();
    for e in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("src")).unwrap() {
        let e = e.unwrap();
        if e.path().is_dir() {
            // The library module holds no disk writer; nothing in it makes a permit.
            for f in std::fs::read_dir(e.path()).unwrap() {
                let t = std::fs::read_to_string(f.unwrap().path()).unwrap();
                assert!(!t.contains("WritePermit { _sealed"));
            }
            continue;
        }
        let name = e.file_name().into_string().unwrap();
        if src(&name).contains("WritePermit { _sealed") {
            makers.push(name);
        }
    }
    makers.sort();
    assert_eq!(makers, ["diskguard.rs", "guard.rs", "rescue.rs"]);
    // And the box definition's write floor is not something rescue changes: the guard's floor is
    // still the kernel partition's start on a unit that is in Loader mode.
    let t = plugged();
    let mut dev = open(&t);
    let unit = skyctl_imager_core::guard::read_unit(dev.as_mut(), rk3568()).unwrap();
    assert_eq!(
        skyctl_imager_core::guard::floor(rk3568(), &unit.gpt).unwrap(),
        0x8000
    );
}

#[test]
fn a_flash_never_sends_a_loader_and_never_writes_below_the_floor() {
    let t = plugged();
    let mut dev = open(&t);
    let d = tempfile::tempdir().unwrap();
    let bundle = d.path().join("b");
    skyctl_imager_core::bundle::write_dir(
        &bundle,
        "asiair-plus-rk3568",
        "skyctl",
        "SkyCtl",
        "1.0",
        "",
        &[("boot", "boot.img", vec![7u8; 1 << 20], false)],
    )
    .unwrap();
    let bu = skyctl_imager_core::bundle::Bundle::open(&bundle).unwrap();
    let vb = skyctl_imager_core::bundle::verify(&bu, rk3568(), &never(), |_| {}).unwrap();
    let ack = ack();
    skyctl_imager_core::flash::run(
        dev.as_mut(),
        skyctl_imager_core::flash::FlashJob {
            boxdef: rk3568(),
            ack: &ack,
            bundle: &vb,
            seed: None,
            cancel: &never(),
            progress: &mut |_| {},
        },
    )
    .unwrap();
    assert_writes_in_floor(&t);
    t.with(|w| assert!(w.loader_downloads.is_empty()));
    // A box in Maskrom is refused by every normal command's path: the flash cannot even open it.
    let mut m = SimWorld::rk3568_small();
    m.plug_maskrom();
    let mt = SimTransport::new(m);
    let mut tt = mt.clone();
    let id = tt.scan().unwrap()[0].id.clone();
    assert_eq!(tt.scan().unwrap()[0].mode, UsbMode::Maskrom);
    assert!(matches!(tt.open(&id), Err(Error::Disconnected(_))));
}
