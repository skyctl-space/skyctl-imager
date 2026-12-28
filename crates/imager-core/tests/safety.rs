//! The safety rules, on the simulated box and on the real units' layouts: no write outside the
//! write floor and allow-list, no write before the acknowledgement, no image whose checksum
//! fails, the fingerprint never reads past the loader's limit.

mod common;

use common::*;
use skyctl_imager_core::bundle::{self, Bundle};
use skyctl_imager_core::fingerprint;
use skyctl_imager_core::flash::{self, FlashJob};
use skyctl_imager_core::guard::Acknowledged;
use skyctl_imager_core::guard::{self, Guard, UnitLayout};
use skyctl_imager_core::seed::{self, Settings};
use skyctl_imager_core::sim::{self, SimTransport};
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
    UnitLayout {
        gpt: g,
        capacity,
        identity: String::new(),
    }
}

#[test]
fn the_write_floor_and_allow_list_hold_on_both_real_layouts() {
    let b = rk3568();
    for (layout, cap) in [
        (sim::RK3568_256G_LAYOUT, sim::RK3568_256G_CAPACITY),
        (sim::RK3568_32G_LAYOUT, sim::RK3568_32G_CAPACITY),
    ] {
        let unit = unit_of(layout, cap);
        let floor = guard::floor(b, &unit.gpt).unwrap();
        assert_eq!(floor, 0x8000, "the floor is the start of boot (p3)");
        // The four partitions the app may write: p3, p7, p8, p5.
        for name in ["boot", "rootfs", "swap", "asiair"] {
            let p = unit.part(name).unwrap();
            assert_eq!(
                guard::check_write(b, &unit, floor, name, 0, 512).unwrap(),
                p.first_lba
            );
            // The whole partition, exactly, is fine; one sector more is not.
            assert!(guard::check_write(b, &unit, floor, name, 0, p.bytes()).is_ok());
            assert!(matches!(
                guard::check_write(b, &unit, floor, name, 0, p.bytes() + 512),
                Err(Error::Refused(_))
            ));
            assert!(matches!(
                guard::check_write(b, &unit, floor, name, p.bytes(), 512),
                Err(Error::Refused(_))
            ));
        }
        // Everything else, whatever the offset: refused.
        for name in ["uboot", "misc", "recovery", "pi", "loader", "gpt", ""] {
            assert!(
                matches!(
                    guard::check_write(b, &unit, floor, name, 0, 512),
                    Err(Error::Refused(_))
                ),
                "{name}"
            );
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
        .map(|&(n, s, l)| {
            if n == "boot" {
                (n, 0x4000, l)
            } else if n == "uboot" {
                (n, 0x2000, 0x1000)
            } else {
                (n, s, l)
            }
        })
        .collect();
    let raw = gpt::build([2; 16], sim::RK3568_256G_CAPACITY, &bad);
    let g = gpt::Gpt::read(&mut |lba, out| {
        let o = lba as usize * 512;
        out.copy_from_slice(&raw[o..o + out.len()]);
        Ok(())
    })
    .unwrap();
    assert!(matches!(
        guard::check_layout(b, &g, sim::RK3568_256G_CAPACITY),
        Err(Error::Layout(_))
    ));

    // A table where an allowed partition overlaps one below the floor.
    let overlap: Vec<(&str, u64, u64)> = sim::RK3568_256G_LAYOUT
        .iter()
        .map(|&(n, s, l)| {
            if n == "misc" {
                (n, s, 0x3000)
            } else {
                (n, s, l)
            }
        })
        .collect();
    let raw = gpt::build([2; 16], sim::RK3568_256G_CAPACITY, &overlap);
    let g = gpt::Gpt::read(&mut |lba, out| {
        let o = lba as usize * 512;
        out.copy_from_slice(&raw[o..o + out.len()]);
        Ok(())
    })
    .unwrap();
    assert!(guard::check_layout(b, &g, sim::RK3568_256G_CAPACITY).is_err());
}

fn good_bundle(dir: &std::path::Path, system_bytes: usize) -> std::path::PathBuf {
    let d = dir.join("bundle");
    let kernel: Vec<u8> = b"TEST-KERNEL "
        .iter()
        .copied()
        .cycle()
        .take(1 << 20)
        .collect();
    let system: Vec<u8> = b"TEST-SYSTEM "
        .iter()
        .copied()
        .cycle()
        .take(system_bytes)
        .collect();
    bundle::write_dir(
        &d,
        "asiair-plus-rk3568",
        "skyctl",
        "SkyCtl",
        "1.0",
        "2027.01",
        &[
            ("boot", "boot.img", kernel, false),
            ("rootfs", "rootfs.img.zst", system, true),
        ],
    )
    .unwrap();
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

fn flash_with(
    t: &SimTransport,
    ack: &Acknowledged,
    bundle_dir: &std::path::Path,
    seed: Option<&[u8]>,
) -> skyctl_imager_core::Result<flash::WriteReport> {
    let b = rk3568();
    let bu = Bundle::open(bundle_dir)?;
    let vb = bundle::verify(&bu, b, &never(), |_| {})?;
    let mut dev = open(t);
    let cancel = never();
    let mut p = |_: &Progress| {};
    flash::run(
        dev.as_mut(),
        FlashJob {
            boxdef: b,
            ack,
            bundle: &vb,
            seed,
            cancel: &cancel,
            progress: &mut p,
        },
    )
}

fn flash_it(
    t: &SimTransport,
    bundle_dir: &std::path::Path,
) -> skyctl_imager_core::Result<flash::WriteReport> {
    flash_with(t, &ack(), bundle_dir, None)
}

#[test]
fn nothing_is_written_without_all_three_acknowledgements() {
    let b = rk3568();
    for drop in &b.acknowledgements {
        let given: Vec<String> = b
            .acknowledgements
            .iter()
            .filter(|a| *a != drop)
            .cloned()
            .collect();
        assert!(
            matches!(Acknowledged::new(b, &given), Err(Error::AckRequired(_))),
            "{drop}"
        );
    }
    assert!(matches!(
        Acknowledged::new(b, &[]),
        Err(Error::AckRequired(_))
    ));
    // An acknowledgement given for another box does not open this one.
    let other = skyctl_imager_core::boxdef::find("asiair-pro").unwrap();
    assert!(Acknowledged::new(other, &[]).is_err());
}

#[test]
fn a_box_that_requires_a_backup_is_refused_by_the_guard() {
    let mut b = rk3568().clone();
    b.requires_backup = true;
    let b: &'static _ = Box::leak(Box::new(b));
    let t = plugged();
    let mut dev = open(&t);
    let r = Guard::open(dev.as_mut(), b, &ack());
    assert!(matches!(r, Err(Error::BackupRequired(_))));
}

#[test]
fn a_flash_writes_only_the_allowed_partitions_and_never_the_start_up_area() {
    let tmp = tempfile::tempdir().unwrap();
    let t = plugged();
    let before = disk(&t, 0, 0x8000);
    let b = rk3568();
    let seed = seed::build(b, &settings(), &[]).unwrap();
    // The seed needs a bundle that asks for it.
    let d = good_bundle(tmp.path(), 4 << 20);
    let mut m: bundle::BundleManifest =
        serde_json::from_slice(&std::fs::read(d.join("manifest.json")).unwrap()).unwrap();
    m.seed = true;
    std::fs::write(d.join("manifest.json"), serde_json::to_vec(&m).unwrap()).unwrap();
    let report = flash_with(&t, &ack(), &d, Some(&seed)).unwrap();
    assert!(!t.with(|w| w.writes.is_empty()));
    assert_writes_in_floor(&t);
    assert_eq!(
        disk(&t, 0, 0x8000),
        before,
        "GPT, loader, uboot and misc are untouched"
    );
    assert!(report.read_back_bytes >= 1 << 20);
    let (s, files) = seed::parse_json(&disk(&t, 0x3B000, 0x4000)).expect("a seed in p8");
    assert_eq!(
        (
            s["box"].as_str(),
            s["hostname"].as_str(),
            s["hotspot"]["ssid"].as_str()
        ),
        (
            Some("asiair-plus-rk3568"),
            Some("skyctl"),
            Some("SkyCtl-TEST")
        )
    );
    assert_eq!(s["data"]["format"], true);
    assert!(
        s.get("login").is_none(),
        "no password given, so none is set"
    );
    assert!(files.is_empty(), "no firmware is taken from the box");
    // The picture partition's old header is gone.
    assert!(disk(&t, 0x12000, 2048).iter().all(|b| *b == 0));
}

#[test]
fn a_bundle_decides_which_partitions_it_fills() {
    let tmp = tempfile::tempdir().unwrap();
    let t = plugged();
    // A bundle with a system part only (no kernel): allowed, and the kernel stays as it was.
    let d = tmp.path().join("system-only");
    bundle::write_dir(
        &d,
        "asiair-plus-rk3568",
        "base",
        "Base",
        "1",
        "",
        &[("rootfs", "r.img", vec![7u8; 1 << 20], false)],
    )
    .unwrap();
    let kernel = disk(&t, 0x8000, 0x8000);
    flash_it(&t, &d).unwrap();
    assert_eq!(disk(&t, 0x8000, 0x8000), kernel);
    assert_eq!(disk(&t, 0x33000, 1)[0], 7);
    // One with a kernel only.
    let d = tmp.path().join("kernel-only");
    bundle::write_dir(
        &d,
        "asiair-plus-rk3568",
        "base",
        "Base",
        "1",
        "",
        &[("boot", "k.img", vec![9u8; 1 << 20], false)],
    )
    .unwrap();
    flash_it(&t, &d).unwrap();
    assert_eq!(disk(&t, 0x8000, 1)[0], 9);
    assert_writes_in_floor(&t);
}

#[test]
fn an_image_whose_checksum_fails_is_refused_before_anything_is_written() {
    let tmp = tempfile::tempdir().unwrap();
    let t = plugged();
    let d = good_bundle(tmp.path(), 1 << 20);
    let mut k = std::fs::read(d.join("boot.img")).unwrap();
    k[4096] ^= 1;
    std::fs::write(d.join("boot.img"), k).unwrap();
    assert!(matches!(flash_it(&t, &d), Err(Error::ImageBad(_))));

    let d = good_bundle(&tmp.path().join("2"), 1 << 20);
    let mut m: bundle::BundleManifest =
        serde_json::from_slice(&std::fs::read(d.join("manifest.json")).unwrap()).unwrap();
    m.parts[1].sha256 = "00".repeat(32);
    std::fs::write(d.join("manifest.json"), serde_json::to_vec(&m).unwrap()).unwrap();
    assert!(matches!(flash_it(&t, &d), Err(Error::ImageBad(_))));

    std::fs::write(tmp.path().join("plain.img"), vec![0u8; 4096]).unwrap();
    assert!(matches!(
        Bundle::open(&tmp.path().join("plain.img")),
        Err(Error::ImageBad(_))
    ));
    assert!(t.with(|w| w.writes.is_empty()));
}

#[test]
fn an_image_that_names_a_partition_outside_the_plan_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let t = plugged();
    for (n, part) in [
        "uboot", "misc", "loader", "recovery", "pi", "asiair", "swap",
    ]
    .iter()
    .enumerate()
    {
        let d = tmp.path().join(format!("evil{n}"));
        bundle::write_dir(
            &d,
            "asiair-plus-rk3568",
            "other",
            "Evil",
            "1",
            "",
            &[
                (part, "u.img", vec![1u8; 4096], false),
                ("rootfs", "r.img", vec![2u8; 4096], false),
            ],
        )
        .unwrap();
        assert!(
            matches!(flash_it(&t, &d), Err(Error::ImageBad(_))),
            "{part}"
        );
    }
    let d = tmp.path().join("other-box");
    bundle::write_dir(
        &d,
        "asiair-plus-cm4",
        "other",
        "CM4",
        "1",
        "",
        &[("rootfs", "r.img", vec![2u8; 4096], false)],
    )
    .unwrap();
    assert!(matches!(flash_it(&t, &d), Err(Error::ImageBad(_))));
    let d = tmp.path().join("empty");
    bundle::write_dir(&d, "asiair-plus-rk3568", "other", "Empty", "1", "", &[]).unwrap();
    assert!(matches!(flash_it(&t, &d), Err(Error::ImageBad(_))));
    assert!(t.with(|w| w.writes.is_empty()));
}

#[test]
fn an_image_too_large_for_its_partition_is_refused_before_the_first_write() {
    let tmp = tempfile::tempdir().unwrap();
    let t = plugged();
    // rootfs in the simulated layout is 16 MiB; the kernel part comes first in the bundle.
    let r = flash_it(&t, &good_bundle(tmp.path(), 17 << 20));
    assert!(matches!(r, Err(Error::Refused(_))), "{r:?}");
    assert!(t.with(|w| w.writes.is_empty()));
}

#[test]
fn a_cable_pulled_while_writing_leaves_the_start_up_area_as_it_was_and_write_again_works() {
    let tmp = tempfile::tempdir().unwrap();
    let t = plugged();
    let before = disk(&t, 0, 0x8000);
    t.with(|w| w.fail_write_after = Some(3 << 20));
    let d = good_bundle(tmp.path(), 8 << 20);
    assert!(matches!(flash_it(&t, &d), Err(Error::Disconnected(_))));
    assert_writes_in_floor(&t);
    assert_eq!(disk(&t, 0, 0x8000), before);
    // Plug it in again and write again from the start.
    t.with(|w| w.plug_loader());
    flash_it(&t, &d).unwrap();
    assert_writes_in_floor(&t);
    assert_eq!(disk(&t, 0x8000, 1)[..12], *b"TEST-KERNEL ");
}

#[test]
fn the_fingerprint_reads_only_what_the_loader_serves_and_is_checked() {
    let tmp = tempfile::tempdir().unwrap();
    let t = plugged();
    t.with(|w| w.read_limit = Some(0x10000));
    let mut dev = open(&t);
    let cancel = never();
    let mut p = |_: u64, _: u64| {};
    let folder = fingerprint::run(
        dev.as_mut(),
        fingerprint::FingerprintJob {
            boxdef: rk3568(),
            root: tmp.path(),
            simulated: true,
            cancel: &cancel,
            progress: &mut p,
        },
    )
    .unwrap();
    assert!(
        t.with(|w| w.max_read_end) <= 0x10000,
        "nothing past 32 MiB was read"
    );
    assert!(t.with(|w| w.writes.is_empty()));
    let fp = fingerprint::verify(&folder, &never()).unwrap();
    assert_eq!(fp.sectors, 0x10000);
    assert!(fp.note.contains("not a backup"));
    let names: Vec<_> = fp
        .regions
        .iter()
        .map(|r| (r.name.as_str(), r.complete))
        .collect();
    assert_eq!(names[0], ("loader", true));
    assert!(
        names.contains(&("boot", true)),
        "boot fits in the small simulated layout"
    );
    assert!(
        !names.iter().any(|(n, _)| *n == "asiair" || *n == "rootfs"),
        "partitions that start past the limit are not in it"
    );
    assert_eq!(
        std::fs::read(folder.join(fingerprint::DATA_FILE)).unwrap(),
        disk(&t, 0, 0x10000)
    );
}

#[test]
fn a_partition_that_does_not_fit_is_copied_partly_and_said_so() {
    let tmp = tempfile::tempdir().unwrap();
    let t = plugged();
    t.with(|w| w.read_limit = Some(0x10000));
    let mut dev = open(&t);
    // A real-sized boot (0x20000 sectors) would be cut at the limit: check with a smaller limit.
    let mut b = rk3568().clone();
    b.transport.as_mut().unwrap().loader_read_limit_lba = 0xC000;
    let b: &'static _ = Box::leak(Box::new(b));
    let cancel = never();
    let mut p = |_: u64, _: u64| {};
    let folder = fingerprint::run(
        dev.as_mut(),
        fingerprint::FingerprintJob {
            boxdef: b,
            root: tmp.path(),
            simulated: true,
            cancel: &cancel,
            progress: &mut p,
        },
    )
    .unwrap();
    let fp = fingerprint::verify(&folder, &never()).unwrap();
    let boot = fp.regions.iter().find(|r| r.name == "boot").unwrap();
    assert!(!boot.complete && boot.copied_sectors == 0xC000 - 0x8000);
}

#[test]
fn a_loader_that_serves_filler_inside_the_range_stops_the_fingerprint_and_leaves_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let t = plugged();
    t.with(|w| w.read_limit = Some(0xA000));
    let mut dev = open(&t);
    let cancel = never();
    let mut p = |_: u64, _: u64| {};
    let r = fingerprint::run(
        dev.as_mut(),
        fingerprint::FingerprintJob {
            boxdef: rk3568(),
            root: tmp.path(),
            simulated: true,
            cancel: &cancel,
            progress: &mut p,
        },
    );
    assert!(matches!(r, Err(Error::ReadLimit(_))), "{r:?}");
    assert_eq!(
        std::fs::read_dir(tmp.path()).unwrap().count(),
        0,
        "no half copy is left behind"
    );
}

#[test]
fn a_damaged_fingerprint_does_not_verify() {
    let tmp = tempfile::tempdir().unwrap();
    let t = plugged();
    let mut dev = open(&t);
    let cancel = never();
    let mut p = |_: u64, _: u64| {};
    let folder = fingerprint::run(
        dev.as_mut(),
        fingerprint::FingerprintJob {
            boxdef: rk3568(),
            root: tmp.path(),
            simulated: true,
            cancel: &cancel,
            progress: &mut p,
        },
    )
    .unwrap();
    let f = folder.join(fingerprint::DATA_FILE);
    let mut data = std::fs::read(&f).unwrap();
    data[100_000] ^= 0xFF;
    std::fs::write(&f, &data).unwrap();
    assert!(matches!(
        fingerprint::verify(&folder, &never()),
        Err(Error::FingerprintBad(_))
    ));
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
