//! The safety rules (proposal 14.1), on the simulated box and on the real units' layouts:
//! no write outside the write floor and allow-list, no write without a verified backup of
//! this unit, no image whose checksum fails.

mod common;

use common::*;
use skyctl_imager_core::backup::{self, VerifiedBackup};
use skyctl_imager_core::bundle::{self, Bundle};
use skyctl_imager_core::guard::{self, Guard, UnitLayout};
use skyctl_imager_core::seed::{self, Settings};
use skyctl_imager_core::sim::{self, SimTransport, SimWorld};
use skyctl_imager_core::{Error, Progress, gpt};

fn unit_of(layout: &[(&str, u64, u64)], capacity: u64) -> UnitLayout {
    let raw = gpt::build([1; 16], capacity, layout);
    let g = gpt::Gpt::read(&mut |lba, out| {
        let o = lba as usize * 512;
        out.copy_from_slice(&raw[o..o + out.len()]);
        Ok(())
    })
    .unwrap();
    guard::check_layout(rk3568(), &g, capacity).unwrap();
    UnitLayout { gpt: g, capacity, identity: String::new() }
}

#[test]
fn the_write_floor_and_allow_list_hold_on_both_real_layouts() {
    let b = rk3568();
    for (layout, cap) in [(sim::RK3568_256G_LAYOUT, sim::RK3568_256G_CAPACITY), (sim::RK3568_32G_LAYOUT, sim::RK3568_32G_CAPACITY)] {
        let unit = unit_of(layout, cap);
        let floor = guard::floor(b, &unit.gpt).unwrap();
        assert_eq!(floor, 0x8000, "the floor is the start of boot (p3)");
        // The four partitions the app may write: p3, p7, p8, p5.
        for name in ["boot", "rootfs", "swap", "asiair"] {
            let p = unit.part(name).unwrap();
            assert_eq!(guard::check_write(b, &unit, floor, name, 0, 512).unwrap(), p.first_lba);
            // The whole partition, exactly, is fine; one sector more is not.
            assert!(guard::check_write(b, &unit, floor, name, 0, p.bytes()).is_ok());
            assert!(matches!(guard::check_write(b, &unit, floor, name, 0, p.bytes() + 512), Err(Error::Refused(_))));
            assert!(matches!(guard::check_write(b, &unit, floor, name, p.bytes(), 512), Err(Error::Refused(_))));
        }
        // Everything else, whatever the offset: refused.
        for name in ["uboot", "misc", "recovery", "pi", "loader", "gpt", ""] {
            assert!(matches!(guard::check_write(b, &unit, floor, name, 0, 512), Err(Error::Refused(_))), "{name}");
        }
        // Not whole sectors, empty, overflowing: refused.
        assert!(guard::check_write(b, &unit, floor, "boot", 1, 512).is_err());
        assert!(guard::check_write(b, &unit, floor, "boot", 0, 100).is_err());
        assert!(guard::check_write(b, &unit, floor, "boot", 0, 0).is_err());
        assert!(guard::check_write(b, &unit, floor, "boot", u64::MAX - 511, 512).is_err());
        // A floor above a partition's start refuses it even if it is in the allow-list.
        assert!(guard::check_write(b, &unit, 0x8001, "boot", 0, 512).is_err());
    }
}

#[test]
fn a_unit_whose_table_moves_the_kernel_below_the_floor_is_refused() {
    let b = rk3568();
    let bad: Vec<(&str, u64, u64)> = sim::RK3568_256G_LAYOUT
        .iter()
        .map(|&(n, s, l)| if n == "boot" { (n, 0x4000, l) } else if n == "uboot" { (n, 0x2000, 0x1000) } else { (n, s, l) })
        .collect();
    let raw = gpt::build([2; 16], sim::RK3568_256G_CAPACITY, &bad);
    let g = gpt::Gpt::read(&mut |lba, out| {
        let o = lba as usize * 512;
        out.copy_from_slice(&raw[o..o + out.len()]);
        Ok(())
    })
    .unwrap();
    assert!(matches!(guard::check_layout(b, &g, sim::RK3568_256G_CAPACITY), Err(Error::Layout(_))));

    // A table where an allowed partition overlaps one below the floor.
    let overlap: Vec<(&str, u64, u64)> =
        sim::RK3568_256G_LAYOUT.iter().map(|&(n, s, l)| if n == "misc" { (n, s, 0x3000) } else { (n, s, l) }).collect();
    let raw = gpt::build([2; 16], sim::RK3568_256G_CAPACITY, &overlap);
    let g = gpt::Gpt::read(&mut |lba, out| {
        let o = lba as usize * 512;
        out.copy_from_slice(&raw[o..o + out.len()]);
        Ok(())
    })
    .unwrap();
    assert!(guard::check_layout(b, &g, sim::RK3568_256G_CAPACITY).is_err());
}

#[test]
fn a_backup_is_copied_read_again_and_checked() {
    let tmp = tempfile::tempdir().unwrap();
    let t = plugged();
    let folder = take_backup(&t, tmp.path());
    let m = backup::read_manifest(&folder).unwrap();
    assert!(m.checked && m.simulated);
    let names: Vec<_> = m.parts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["loader", "uboot", "misc", "boot", "recovery", "pi", "rootfs"]);
    // The backup reads the box only.
    assert!(t.with(|w| w.writes.is_empty()));
    let v = backup::verify(&folder, &never(), |_| {}).unwrap();
    // The start-up area in the backup is the box's.
    let (p, path) = v.part("loader").unwrap();
    assert_eq!(std::fs::read(path).unwrap(), disk(&t, 0, p.sectors));
    assert_eq!(backup::list(tmp.path(), "asiair-plus-rk3568").len(), 1);
}

#[test]
fn a_damaged_or_unfinished_backup_does_not_verify() {
    let tmp = tempfile::tempdir().unwrap();
    let t = plugged();
    let folder = take_backup(&t, tmp.path());
    let f = folder.join("boot.img");
    let mut data = std::fs::read(&f).unwrap();
    data[1000] ^= 0xFF;
    std::fs::write(&f, &data).unwrap();
    assert!(matches!(backup::verify(&folder, &never(), |_| {}), Err(Error::BackupBad(_))));

    let folder = take_backup(&t, tmp.path());
    std::fs::write(folder.join("rootfs.img"), b"short").unwrap();
    assert!(matches!(backup::verify(&folder, &never(), |_| {}), Err(Error::BackupBad(_))));

    let folder = take_backup(&t, tmp.path());
    let mut m = backup::read_manifest(&folder).unwrap();
    m.checked = false;
    std::fs::write(folder.join(backup::MANIFEST), serde_json::to_vec(&m).unwrap()).unwrap();
    assert!(backup::verify(&folder, &never(), |_| {}).is_err());

    let folder = take_backup(&t, tmp.path());
    let mut m = backup::read_manifest(&folder).unwrap();
    m.parts.retain(|p| p.name != "rootfs");
    std::fs::write(folder.join(backup::MANIFEST), serde_json::to_vec(&m).unwrap()).unwrap();
    assert!(backup::verify(&folder, &never(), |_| {}).is_err());
}

#[test]
fn a_loader_that_serves_filler_past_32_mib_stops_the_backup_and_leaves_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let t = plugged();
    t.with(|w| w.read_limit = Some(0x10000));
    let mut dev = open(&t);
    let mut p = |_: &Progress| {};
    let cancel = never();
    let r = backup::run(dev.as_mut(), backup::BackupJob { boxdef: rk3568(), root: tmp.path(), simulated: true, cancel: &cancel, progress: &mut p });
    assert!(matches!(r, Err(Error::ReadLimit(0x10000))), "{r:?}");
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0, "no half backup is left behind");
}

fn verified(folder: &std::path::Path) -> VerifiedBackup {
    backup::verify(folder, &never(), |_| {}).unwrap()
}

fn good_bundle(dir: &std::path::Path, system_bytes: usize) -> std::path::PathBuf {
    let d = dir.join("bundle");
    let kernel: Vec<u8> = b"TEST-KERNEL ".iter().copied().cycle().take(1 << 20).collect();
    let system: Vec<u8> = b"TEST-SYSTEM ".iter().copied().cycle().take(system_bytes).collect();
    bundle::write_dir(&d, "asiair-plus-rk3568", "skyctl", "SkyCtl", "1.0", "2027.01", &[("boot", "boot.img", kernel, false), ("rootfs", "rootfs.img.zst", system, true)]).unwrap();
    d
}

fn settings() -> Settings {
    Settings {
        system: "skyctl".into(),
        wifi_name: "SkyCtl-TEST".into(),
        wifi_password: "a-long-password".into(),
        country: "UY".into(),
        hostname: "skyctl".into(),
        ..Default::default()
    }
}

fn install(t: &SimTransport, backup: &VerifiedBackup, bundle_dir: &std::path::Path) -> skyctl_imager_core::Result<skyctl_imager_core::install::WriteReport> {
    let b = rk3568();
    let bu = Bundle::open(bundle_dir)?;
    let vb = bundle::verify(&bu, b, &never(), |_| {})?;
    let (fw, missing) = seed::firmware_from_backup(b, backup)?;
    assert!(missing.is_empty(), "the synthetic stock system has all three firmware files");
    let seed = seed::build(b, &settings(), &fw)?;
    let mut dev = open(t);
    let cancel = never();
    let mut p = |_: &Progress| {};
    skyctl_imager_core::install::run(
        dev.as_mut(),
        skyctl_imager_core::install::InstallJob { boxdef: b, backup, bundle: &vb, seed: &seed, cancel: &cancel, progress: &mut p },
    )
}

#[test]
fn an_install_writes_only_the_allowed_partitions_and_never_the_start_up_area() {
    let tmp = tempfile::tempdir().unwrap();
    let t = plugged();
    let folder = take_backup(&t, tmp.path());
    let before = disk(&t, 0, 0x8000);
    let report = install(&t, &verified(&folder), &good_bundle(tmp.path(), 4 << 20)).unwrap();
    assert!(!t.with(|w| w.writes.is_empty()));
    assert_writes_in_floor(&t);
    assert_eq!(disk(&t, 0, 0x8000), before, "GPT, loader, uboot and misc are untouched");
    // The kernel lies below the loader's read limit on this layout, so it was read back.
    assert!(report.read_back_bytes >= 1 << 20);
    // The seed is in the swap partition and carries the settings and the firmware.
    let swap = disk(&t, 0x3B000, 0x4000);
    let (s, files) = seed::parse(&swap).expect("a seed in p8");
    assert_eq!(s, settings());
    assert_eq!(files, ["firmware/fw_bcm43456c5_ag.bin", "firmware/nvram_ap6256.txt", "firmware/BCM4345C5.hcd"]);
    // The picture partition's old file system header is gone.
    assert!(disk(&t, 0x12000, 2048).iter().all(|b| *b == 0));
}

#[test]
fn no_write_without_a_verified_backup_of_this_very_unit() {
    let tmp = tempfile::tempdir().unwrap();
    // A backup of another unit (another disk GUID).
    let other = SimTransport::new(SimWorld::with_layout(*b"ANOTHER-UNIT-002", sim::SIM_CAPACITY, sim::SIM_LAYOUT));
    other.with(|w| {
        let fs = sim::sim_stock_rootfs();
        w.disk.write(0x33000, &fs);
        w.plug_loader();
    });
    let folder = take_backup(&other, &tmp.path().join("other"));
    let t = plugged();
    let r = install(&t, &verified(&folder), &good_bundle(tmp.path(), 1 << 20));
    assert!(matches!(r, Err(Error::NoBackup(_))), "{r:?}");
    assert!(t.with(|w| w.writes.is_empty()), "nothing was sent");

    // The guard itself refuses too.
    let mut dev = open(&t);
    assert!(matches!(Guard::open(dev.as_mut(), rk3568(), &verified(&folder)), Err(Error::NoBackup(_))));
}

#[test]
fn an_image_whose_checksum_fails_is_refused_before_anything_is_written() {
    let tmp = tempfile::tempdir().unwrap();
    let t = plugged();
    let folder = take_backup(&t, tmp.path());
    let d = good_bundle(tmp.path(), 1 << 20);
    // One byte of the kernel changed after the manifest was made.
    let mut k = std::fs::read(d.join("boot.img")).unwrap();
    k[4096] ^= 1;
    std::fs::write(d.join("boot.img"), k).unwrap();
    let r = install(&t, &verified(&folder), &d);
    assert!(matches!(r, Err(Error::ImageBad(_))), "{r:?}");
    assert!(t.with(|w| w.writes.is_empty()));

    // A bad checksum in the manifest itself.
    let d = good_bundle(&tmp.path().join("2"), 1 << 20);
    let mut m: bundle::BundleManifest = serde_json::from_slice(&std::fs::read(d.join("manifest.json")).unwrap()).unwrap();
    m.parts[1].sha256 = "00".repeat(32);
    std::fs::write(d.join("manifest.json"), serde_json::to_vec(&m).unwrap()).unwrap();
    assert!(matches!(install(&t, &verified(&folder), &d), Err(Error::ImageBad(_))));

    // A bare image without a manifest.
    std::fs::write(tmp.path().join("plain.img"), vec![0u8; 4096]).unwrap();
    assert!(matches!(Bundle::open(&tmp.path().join("plain.img")), Err(Error::ImageBad(_))));
    assert!(t.with(|w| w.writes.is_empty()));
}

#[test]
fn an_image_that_names_a_partition_outside_the_plan_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let t = plugged();
    let folder = take_backup(&t, tmp.path());
    let d = tmp.path().join("evil");
    bundle::write_dir(&d, "asiair-plus-rk3568", "other", "Evil", "1", "", &[("uboot", "u.img", vec![1u8; 4096], false), ("rootfs", "r.img", vec![2u8; 4096], false)]).unwrap();
    assert!(matches!(install(&t, &verified(&folder), &d), Err(Error::ImageBad(_))));
    let d = tmp.path().join("other-box");
    bundle::write_dir(&d, "asiair-plus-cm4", "other", "CM4", "1", "", &[("rootfs", "r.img", vec![2u8; 4096], false)]).unwrap();
    assert!(matches!(install(&t, &verified(&folder), &d), Err(Error::ImageBad(_))));
    assert!(t.with(|w| w.writes.is_empty()));
}

#[test]
fn an_image_too_large_for_its_partition_is_refused_before_the_first_write() {
    let tmp = tempfile::tempdir().unwrap();
    let t = plugged();
    let folder = take_backup(&t, tmp.path());
    // rootfs in the simulated layout is 16 MiB.
    let r = install(&t, &verified(&folder), &good_bundle(tmp.path(), 17 << 20));
    assert!(matches!(r, Err(Error::Refused(_))), "{r:?}");
    assert!(t.with(|w| w.writes.is_empty()));
}

#[test]
fn a_cable_pulled_while_writing_leaves_the_start_up_area_as_it_was() {
    let tmp = tempfile::tempdir().unwrap();
    let t = plugged();
    let folder = take_backup(&t, tmp.path());
    let before = disk(&t, 0, 0x8000);
    t.with(|w| w.fail_write_after = Some(3 << 20));
    let r = install(&t, &verified(&folder), &good_bundle(tmp.path(), 8 << 20));
    assert!(matches!(r, Err(Error::Disconnected(_))), "{r:?}");
    assert_writes_in_floor(&t);
    assert_eq!(disk(&t, 0, 0x8000), before);
}

#[test]
fn a_restore_puts_the_backup_back_with_an_empty_picture_store() {
    let tmp = tempfile::tempdir().unwrap();
    let t = plugged();
    let folder = take_backup(&t, tmp.path());
    let v = verified(&folder);
    install(&t, &v, &good_bundle(tmp.path(), 4 << 20)).unwrap();
    t.with(|w| w.writes.clear());
    let mut dev = open(&t);
    let cancel = never();
    let mut p = |_: &Progress| {};
    skyctl_imager_core::restore::run(dev.as_mut(), skyctl_imager_core::restore::RestoreJob { boxdef: rk3568(), backup: &v, cancel: &cancel, progress: &mut p }).unwrap();
    assert_writes_in_floor(&t);
    for name in ["boot", "rootfs"] {
        let (bp, path) = v.part(name).unwrap();
        assert_eq!(disk(&t, bp.first_lba, bp.sectors), std::fs::read(path).unwrap(), "{name}");
    }
    let fat = disk(&t, 0x12000, 1);
    assert_eq!(&fat[82..90], b"FAT32   ");
    assert_eq!(&fat[510..512], &[0x55, 0xAA]);
    let swap = disk(&t, 0x3B000, 8);
    assert_eq!(&swap[4086..4096], b"SWAPSPACE2");
    assert!(seed::parse(&disk(&t, 0x3B000, 0x4000)).is_none(), "the seed is gone");
}

#[test]
fn settings_are_checked() {
    let mut s = settings();
    assert!(seed::validate(&s).is_ok());
    s.wifi_password = "short".into();
    assert_eq!(seed::validate(&s).unwrap_err().0, "wifi_password");
    let mut s = settings();
    s.hostname = "Bad Name".into();
    assert_eq!(seed::validate(&s).unwrap_err().0, "hostname");
    let mut s = settings();
    s.system = "base".into();
    s.user_name = "root".into();
    s.user_password = "a-long-password".into();
    assert_eq!(seed::validate(&s).unwrap_err().0, "user_name");
    s.user_name = "astro".into();
    s.ssh_key = "not a key".into();
    assert_eq!(seed::validate(&s).unwrap_err().0, "ssh_key");
    s.ssh_key = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExample user@host".into();
    assert!(seed::validate(&s).is_ok());
}
