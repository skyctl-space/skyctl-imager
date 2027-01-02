//! The whole-disk path against file-backed fake disks: every refusal leaves the disks untouched,
//! and backup, flash and restore round-trip.

use skyctl_imager_core::boxdef::{self, BoxDef, DiskDef};
use skyctl_imager_core::diskbundle::{self, DiskBundle};
use skyctl_imager_core::diskguard::{self, Ctx};
use skyctl_imager_core::guard::Acknowledged;
use skyctl_imager_core::hostdisk::{Bus, DiskInfo, HostDisks, Mount};
use skyctl_imager_core::simdisk::{SimBootStep, SimHosts};
use skyctl_imager_core::wholedisk::{self, FlashJob, RestoreJob};
use skyctl_imager_core::{Error, Progress};
use std::path::{Path, PathBuf};
use std::time::Duration;

const MIB: u64 = 1 << 20;

fn never() -> bool {
    false
}

fn sd() -> &'static BoxDef {
    boxdef::find("raspberry-pi").unwrap()
}

fn cm4() -> &'static BoxDef {
    boxdef::find("asiair-plus-cm4").unwrap()
}

/// The box's policy with the sizes scaled down to the fake disks.
fn policy(b: &BoxDef) -> DiskDef {
    let mut p = b.disk.clone().unwrap();
    p.min_bytes = 6 * MIB;
    p.max_bytes = 64 * MIB;
    p
}

fn disk_info(id: &str, model: &str, size: u64) -> DiskInfo {
    DiskInfo {
        id: id.into(),
        model: model.into(),
        serial: String::new(),
        size_bytes: size,
        bus: Bus::Usb,
        removable: true,
        internal: false,
        system: false,
        read_only: false,
        mounts: vec![],
        layout_risk: None,
        builtin_slot: false,
    }
}

fn add_disk(h: &SimHosts, dir: &Path, info: DiskInfo, fill: u8, hidden: bool) -> PathBuf {
    let path = dir.join(format!("{}.img", info.id.replace('/', "_")));
    std::fs::write(&path, vec![fill; info.size_bytes as usize]).unwrap();
    h.add(info, path.clone(), hidden);
    path
}

/// A 4 MiB image: GPT, boot (1 MiB), rootfs (1 MiB), seed (512 KiB), data (the rest).
fn make_bundle(dir: &Path, box_id: &str, method: &str, backup: bool) -> DiskBundle {
    let d = dir.join(format!("bundle-{box_id}"));
    let parts: Vec<(&str, u64, u64, Vec<u8>)> = vec![
        ("boot", MIB, MIB, vec![0xB1; MIB as usize]),
        (
            "rootfs",
            2 * MIB,
            MIB,
            (0..MIB as usize).map(|i| (i % 251) as u8).collect(),
        ),
        ("seed", 3 * MIB, MIB / 2, vec![]),
        (
            "data",
            3 * MIB + MIB / 2,
            MIB / 2 - 17 * 512,
            vec![0xDA; 1024],
        ),
    ];
    diskbundle::write_dir(&d, box_id, method, backup, "0.1.0", 4 * MIB, &parts, "seed").unwrap();
    DiskBundle::open(&d).unwrap()
}

fn verified(b: &BoxDef, bu: &DiskBundle) -> diskbundle::VerifiedDiskBundle {
    diskbundle::verify(bu, b, &never, |_| {}).unwrap()
}

fn ack(b: &BoxDef) -> Acknowledged {
    Acknowledged::new(b, &b.acknowledgements).unwrap()
}

fn content(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap()
}

fn no_writes(h: &SimHosts) {
    h.with(|s| {
        assert!(s.writes.is_empty(), "writes: {:?}", s.writes);
        assert!(
            s.write_opens.is_empty(),
            "a disk was opened for writing: {:?}",
            s.write_opens
        );
    });
}

fn ctx(image: u64) -> Ctx {
    Ctx {
        baseline: None,
        image_bytes: image,
    }
}

// ----------------------------------------------------------------------------- release tar

/// A release asset is a `.tar` holding `manifest.json` and the image at its top level (what the
/// nightbase and skyctl-os release workflows publish): it opens and verifies like the folder.
#[test]
fn a_release_tar_opens_and_verifies_like_its_folder() {
    let b = sd();
    let dir = tempfile::tempdir().unwrap();
    let folder = make_bundle(dir.path(), &b.id, "block-device", false);
    let src = dir.path().join(format!("bundle-{}", b.id));
    let tar_path = dir.path().join(format!("nightbase-rpi-{}-0.1.0.tar", b.id));
    {
        let mut ar = tar::Builder::new(std::fs::File::create(&tar_path).unwrap());
        ar.append_path_with_name(src.join("manifest.json"), "manifest.json")
            .unwrap();
        let img = folder.manifest.write.file.clone();
        ar.append_path_with_name(src.join(&img), &img).unwrap();
        ar.finish().unwrap();
    }
    assert!(diskbundle::looks_like(&tar_path));
    let bu = DiskBundle::open(&tar_path).unwrap();
    assert_eq!(bu.manifest.write.sha256, folder.manifest.write.sha256);
    verified(b, &bu);
    // a tar without the image is refused
    let bad = dir.path().join("bad.tar");
    {
        let mut ar = tar::Builder::new(std::fs::File::create(&bad).unwrap());
        ar.append_path_with_name(src.join("manifest.json"), "manifest.json")
            .unwrap();
        ar.finish().unwrap();
    }
    assert!(DiskBundle::open(&bad).is_err());
}

// ----------------------------------------------------------------------------- refusals

#[test]
fn a_disk_that_breaks_any_rule_is_refused_and_nothing_is_written() {
    let b = sd();
    let p = policy(b);
    let dir = tempfile::tempdir().unwrap();
    let h = SimHosts::new();
    let mut sys = disk_info("/dev/sim-system", "Internal SSD", 16 * MIB);
    sys.system = true;
    sys.internal = true;
    sys.removable = false;
    sys.bus = Bus::Nvme;
    let mut sysmount = disk_info("/dev/sim-sysvol", "Odd USB", 16 * MIB);
    sysmount.mounts = vec![Mount {
        volume: "v".into(),
        mount_point: "/boot".into(),
    }];
    let mut internal = disk_info("/dev/sim-internal", "Board SD slot", 16 * MIB);
    internal.internal = true;
    internal.removable = false;
    internal.bus = Bus::Sd;
    let mut sata = disk_info("/dev/sim-sata", "Disk", 16 * MIB);
    sata.bus = Bus::Sata;
    let mut ro = disk_info("/dev/sim-ro", "Locked card", 16 * MIB);
    ro.read_only = true;
    let mut fixed = disk_info("/dev/sim-fixed", "USB hard disk", 16 * MIB);
    fixed.removable = false;
    for info in [
        sys,
        sysmount,
        internal,
        sata,
        ro,
        fixed,
        disk_info("/dev/sim-small", "Tiny", 2 * MIB),
        disk_info("/dev/sim-huge", "Huge", 128 * MIB),
    ] {
        add_disk(&h, dir.path(), info, 0xAB, false);
    }
    let good = disk_info("/dev/sim-good", "Good card", 16 * MIB);
    let good_path = add_disk(&h, dir.path(), good, 0xAB, false);
    let before = content(&good_path);

    let mut hh = h.clone();
    let all = hh.list().unwrap();
    for id in [
        "/dev/sim-system",
        "/dev/sim-sysvol",
        "/dev/sim-internal",
        "/dev/sim-sata",
        "/dev/sim-ro",
        "/dev/sim-fixed",
        "/dev/sim-small",
        "/dev/sim-huge",
    ] {
        let e = diskguard::select(&p, &all, &ctx(4 * MIB), Some(id)).unwrap_err();
        assert_eq!(e.code(), "refused", "{id}: {e}");
    }
    // The reasons are said, one by one.
    let c = diskguard::candidates(&p, &all, &ctx(4 * MIB));
    let why = |id: &str| {
        c.iter()
            .find(|(d, _)| d.id == id)
            .unwrap()
            .1
            .iter()
            .map(|r| r.code)
            .collect::<Vec<_>>()
    };
    assert!(
        why("/dev/sim-system").contains(&"system_disk")
            && why("/dev/sim-system").contains(&"internal")
    );
    assert_eq!(why("/dev/sim-sysvol"), ["system_mount"]);
    assert!(
        why("/dev/sim-internal").contains(&"internal")
            && why("/dev/sim-internal").contains(&"not_removable")
    );
    assert!(why("/dev/sim-sata").contains(&"bus"));
    assert_eq!(why("/dev/sim-ro"), ["read_only"]);
    assert_eq!(why("/dev/sim-fixed"), ["not_removable"]);
    assert!(why("/dev/sim-small").contains(&"too_small"));
    assert_eq!(why("/dev/sim-huge"), ["too_large"]);
    assert!(why("/dev/sim-good").is_empty());
    // The image must fit.
    assert!(diskguard::select(&p, &all, &ctx(32 * MIB), Some("/dev/sim-good")).is_err());

    // No default: no --disk is refused; the id must match exactly.
    assert_eq!(
        diskguard::select(&p, &all, &ctx(4 * MIB), None)
            .unwrap_err()
            .code(),
        "refused"
    );
    for near in [
        "/dev/sim-good ",
        "/DEV/SIM-GOOD",
        "sim-good",
        "/dev/sim-goo",
    ] {
        assert_eq!(
            diskguard::select(&p, &all, &ctx(4 * MIB), Some(near))
                .unwrap_err()
                .code(),
            "no_disk",
            "{near}"
        );
    }
    assert!(diskguard::select(&p, &all, &ctx(4 * MIB), Some("/dev/sim-good")).is_ok());
    no_writes(&h);
    assert_eq!(content(&good_path), before);
}

#[test]
fn the_cm4_gadget_must_be_new_the_right_model_and_alone() {
    let b = cm4();
    let p = policy(b);
    let dir = tempfile::tempdir().unwrap();
    let h = SimHosts::new();
    // Already there before the rpiboot step, though it looks like the gadget.
    add_disk(
        &h,
        dir.path(),
        disk_info("/dev/sim-old", "Linux RPi-MSD- 0001", 16 * MIB),
        0xAB,
        false,
    );
    // A removable card that is not the gadget.
    add_disk(
        &h,
        dir.path(),
        disk_info("/dev/sim-card", "Generic card reader", 16 * MIB),
        0xAB,
        false,
    );
    // Two gadgets appear after the step.
    add_disk(
        &h,
        dir.path(),
        disk_info("/dev/sim-new1", "Linux RPi-MSD- 0001", 16 * MIB),
        0xAB,
        true,
    );
    add_disk(
        &h,
        dir.path(),
        disk_info("/dev/sim-new2", "Linux RPi-MSD- 0002", 16 * MIB),
        0xAB,
        true,
    );
    let mut hh = h.clone();

    // Without a step nothing can be told from before.
    let all = hh.list().unwrap();
    let e = diskguard::select(&p, &all, &ctx(4 * MIB), Some("/dev/sim-old")).unwrap_err();
    assert!(e.to_string().contains("rpiboot"), "{e}");

    let mut step = SimBootStep {
        hosts: h.clone(),
        fail: None,
    };
    let (c, all) = wholedisk::after_rpiboot(
        &mut hh,
        &mut step,
        &p,
        4 * MIB,
        Duration::from_secs(2),
        &never,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(
        diskguard::select(&p, &all, &c, Some("/dev/sim-old"))
            .unwrap_err()
            .code(),
        "refused"
    );
    assert_eq!(
        diskguard::select(&p, &all, &c, Some("/dev/sim-card"))
            .unwrap_err()
            .code(),
        "refused"
    );
    let e = diskguard::select(&p, &all, &c, None).unwrap_err();
    assert!(
        e.to_string().contains("2 disks qualify"),
        "two candidates are refused: {e}"
    );
    // Naming one is fine.
    assert!(diskguard::select(&p, &all, &c, Some("/dev/sim-new2")).is_ok());
    no_writes(&h);
}

#[test]
fn on_macos_the_gadget_is_named_after_the_block_device_and_is_still_chosen() {
    // A real CM4 ASIAIR Plus on macOS (2026-12-28): diskutil's media name is "mmcblk0 Media".
    let b = cm4();
    let p = policy(b);
    let dir = tempfile::tempdir().unwrap();
    let h = SimHosts::new();
    add_disk(
        &h,
        dir.path(),
        disk_info("/dev/sim-card", "Generic card reader", 16 * MIB),
        0xAB,
        true,
    );
    add_disk(
        &h,
        dir.path(),
        disk_info("/dev/sim-mac", "mmcblk0 Media", 16 * MIB),
        0xAB,
        true,
    );
    let mut hh = h.clone();
    let mut step = SimBootStep {
        hosts: h.clone(),
        fail: None,
    };
    let (c, all) = wholedisk::after_rpiboot(
        &mut hh,
        &mut step,
        &p,
        4 * MIB,
        Duration::from_secs(2),
        &never,
        &mut |_| {},
    )
    .unwrap();
    // A new disk that is not the gadget is still refused, and the gadget is the one chosen.
    assert_eq!(
        diskguard::select(&p, &all, &c, Some("/dev/sim-card"))
            .unwrap_err()
            .code(),
        "refused"
    );
    assert!(diskguard::select(&p, &all, &c, None).is_ok());
    no_writes(&h);
}

#[test]
fn an_absent_gadget_is_a_no_disk_error_and_a_failed_step_a_usb_error() {
    let b = cm4();
    let p = policy(b);
    let dir = tempfile::tempdir().unwrap();
    let h = SimHosts::new();
    add_disk(
        &h,
        dir.path(),
        disk_info("/dev/sim-card", "Generic card reader", 16 * MIB),
        0,
        false,
    );
    let mut hh = h.clone();
    let mut step = SimBootStep {
        hosts: h.clone(),
        fail: None,
    };
    let e = wholedisk::after_rpiboot(
        &mut hh,
        &mut step,
        &p,
        0,
        Duration::from_millis(300),
        &never,
        &mut |_| {},
    )
    .unwrap_err();
    assert_eq!(e.code(), "no_disk");
    let mut step = SimBootStep {
        hosts: h.clone(),
        fail: Some(Error::NoBox("no module".into())),
    };
    assert_eq!(
        wholedisk::after_rpiboot(
            &mut hh,
            &mut step,
            &p,
            0,
            Duration::from_millis(300),
            &never,
            &mut |_| {}
        )
        .unwrap_err()
        .code(),
        "no_box"
    );
}

#[test]
fn a_disk_that_changes_between_choosing_and_writing_is_refused() {
    let b = sd();
    let p = policy(b);
    let dir = tempfile::tempdir().unwrap();
    let bu = make_bundle(dir.path(), b.id.as_str(), "block-device", false);
    let vb = verified(b, &bu);
    for change in ["swapped", "became_system", "mounted_at_system", "gone"] {
        let h = SimHosts::new();
        let path = add_disk(
            &h,
            dir.path(),
            disk_info("/dev/sim-card", "Card A", 16 * MIB),
            0xAB,
            false,
        );
        let before = content(&path);
        let mut hh = h.clone();
        let all = hh.list().unwrap();
        let chosen =
            diskguard::select(&p, &all, &ctx(bu.image_bytes()), Some("/dev/sim-card")).unwrap();
        h.with(|s| match change {
            "swapped" => s.disks[0].info.model = "Card B".into(),
            "became_system" => s.disks[0].info.system = true,
            "mounted_at_system" => {
                s.disks[0].info.mounts = vec![Mount {
                    volume: "x".into(),
                    mount_point: "/usr".into(),
                }]
            }
            _ => s.disks.clear(),
        });
        let a = ack(b);
        let e = wholedisk::flash(
            &mut hh,
            &chosen,
            FlashJob {
                boxdef: b,
                ack: &a,
                bundle: &vb,
                seed: None,
                proof: None,
                cancel: &never,
                progress: &mut |_: &Progress| {},
            },
        )
        .unwrap_err();
        assert!(matches!(e.code(), "refused" | "no_disk"), "{change}: {e}");
        no_writes(&h);
        assert_eq!(content(&path), before, "{change}");
    }
}

/// A back end whose unmount changes the disk under the guard (what a swapped card does).
struct SwapsOnUnmount {
    inner: SimHosts,
    released: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl HostDisks for SwapsOnUnmount {
    fn list(&mut self) -> skyctl_imager_core::Result<Vec<DiskInfo>> {
        self.inner.list()
    }
    fn unmount(&mut self, id: &str) -> skyctl_imager_core::Result<()> {
        self.inner.unmount(id)?;
        self.inner.with(|s| s.disks[0].info.serial = "OTHER".into());
        Ok(())
    }
    fn release(&mut self, _id: &str) {
        self.released
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    fn open_read(
        &mut self,
        id: &str,
    ) -> skyctl_imager_core::Result<Box<dyn skyctl_imager_core::hostdisk::BlockIo>> {
        self.inner.open_read(id)
    }
    fn open_write(
        &mut self,
        permit: &skyctl_imager_core::device::WritePermit,
        id: &str,
    ) -> skyctl_imager_core::Result<Box<dyn skyctl_imager_core::hostdisk::BlockIo>> {
        self.inner.open_write(permit, id)
    }
    fn is_simulated(&self) -> bool {
        true
    }
}

#[test]
fn a_disk_that_changes_while_it_is_unmounted_is_refused_and_released() {
    let b = sd();
    let p = policy(b);
    let dir = tempfile::tempdir().unwrap();
    let h = SimHosts::new();
    let path = add_disk(
        &h,
        dir.path(),
        disk_info("/dev/sim-card", "Card A", 16 * MIB),
        0xAB,
        false,
    );
    let before = content(&path);
    let mut hh = SwapsOnUnmount {
        inner: h.clone(),
        released: Default::default(),
    };
    let all = hh.list().unwrap();
    let chosen = diskguard::select(&p, &all, &ctx(4 * MIB), Some("/dev/sim-card")).unwrap();
    let e = match diskguard::open_for_backup(&mut hh, &chosen) {
        Err(e) => e,
        Ok(_) => panic!("opened a disk that changed under the guard"),
    };
    assert_eq!(e.code(), "refused", "{e}");
    assert_eq!(hh.released.load(std::sync::atomic::Ordering::SeqCst), 1);
    no_writes(&h);
    assert_eq!(content(&path), before);
}

#[test]
fn an_acknowledgement_for_another_box_or_a_partial_one_is_refused() {
    let b = sd();
    assert!(Acknowledged::new(b, &[]).is_err());
    let a = ack(cm4());
    let p = policy(b);
    let dir = tempfile::tempdir().unwrap();
    let bu = make_bundle(dir.path(), b.id.as_str(), "block-device", false);
    let vb = verified(b, &bu);
    let h = SimHosts::new();
    add_disk(
        &h,
        dir.path(),
        disk_info("/dev/sim-card", "Card", 16 * MIB),
        0xAB,
        false,
    );
    let mut hh = h.clone();
    let all = hh.list().unwrap();
    let chosen = diskguard::select(&p, &all, &ctx(4 * MIB), Some("/dev/sim-card")).unwrap();
    let e = wholedisk::flash(
        &mut hh,
        &chosen,
        FlashJob {
            boxdef: b,
            ack: &a,
            bundle: &vb,
            seed: None,
            proof: None,
            cancel: &never,
            progress: &mut |_: &Progress| {},
        },
    )
    .unwrap_err();
    assert_eq!(e.code(), "ack_required");
    no_writes(&h);
}

// ----------------------------------------------------------------------------- flash

fn expected_image(bu: &DiskBundle, seed: Option<&[u8]>) -> Vec<u8> {
    let mut r = bu.open_image().unwrap();
    let mut img = Vec::new();
    std::io::Read::read_to_end(&mut r, &mut img).unwrap();
    if let Some(s) = seed {
        let o = bu.manifest.seed.offset_bytes as usize;
        img[o..o + s.len()].copy_from_slice(s);
    }
    img
}

#[test]
fn a_card_is_flashed_with_its_seed_unmounted_zeroed_at_the_end_and_read_back() {
    let b = sd();
    let p = policy(b);
    let dir = tempfile::tempdir().unwrap();
    let bu = make_bundle(dir.path(), b.id.as_str(), "block-device", false);
    let vb = verified(b, &bu);
    let h = SimHosts::new();
    let mut card = disk_info("/dev/sim-card", "Card", 8 * MIB);
    card.mounts = vec![Mount {
        volume: "v1".into(),
        mount_point: "/Volumes/OLD".into(),
    }];
    let path = add_disk(&h, dir.path(), card, 0xAB, false);
    let mut hh = h.clone();
    let all = hh.list().unwrap();
    let chosen =
        diskguard::select(&p, &all, &ctx(bu.image_bytes()), Some("/dev/sim-card")).unwrap();
    let seed = b"SKYCTL-SEED-TEST-PAYLOAD".to_vec();
    let a = ack(b);
    let mut phases = vec![];
    let rep = wholedisk::flash(
        &mut hh,
        &chosen,
        FlashJob {
            boxdef: b,
            ack: &a,
            bundle: &vb,
            seed: Some(&seed),
            proof: None,
            cancel: &never,
            progress: &mut |p: &Progress| {
                if phases.last() != Some(&p.phase) {
                    phases.push(p.phase.clone());
                }
            },
        },
    )
    .unwrap();
    assert_eq!(phases, ["write", "read_back", "eject"]);
    assert_eq!(rep.bytes_written, 4 * MIB + MIB);
    assert_eq!(rep.read_back_bytes, 4 * MIB + MIB);
    assert_eq!(rep.seed_bytes, 512);
    h.with(|s| {
        assert_eq!(s.unmounted, ["/dev/sim-card"], "unmounted before the write");
        assert_eq!(s.ejected, ["/dev/sim-card"]);
    });
    let disk = content(&path);
    assert_eq!(
        &disk[..4 * MIB as usize],
        &expected_image(&bu, Some(&seed))[..]
    );
    assert_eq!(
        &disk[3 * MIB as usize..3 * MIB as usize + seed.len()],
        &seed[..]
    );
    assert!(
        disk[4 * MIB as usize..7 * MIB as usize]
            .iter()
            .all(|b| *b == 0xAB),
        "the middle of the card is not touched"
    );
    assert!(
        disk[7 * MIB as usize..].iter().all(|b| *b == 0),
        "the last megabyte is zeroed"
    );
}

#[test]
fn a_seed_that_does_not_fit_is_refused_before_anything_is_written() {
    let b = sd();
    let p = policy(b);
    let dir = tempfile::tempdir().unwrap();
    let bu = make_bundle(dir.path(), b.id.as_str(), "block-device", false);
    let vb = verified(b, &bu);
    let h = SimHosts::new();
    add_disk(
        &h,
        dir.path(),
        disk_info("/dev/sim-card", "Card", 8 * MIB),
        0xAB,
        false,
    );
    let mut hh = h.clone();
    let all = hh.list().unwrap();
    let chosen =
        diskguard::select(&p, &all, &ctx(bu.image_bytes()), Some("/dev/sim-card")).unwrap();
    let a = ack(b);
    let big = vec![1u8; MIB as usize];
    let e = wholedisk::flash(
        &mut hh,
        &chosen,
        FlashJob {
            boxdef: b,
            ack: &a,
            bundle: &vb,
            seed: Some(&big),
            proof: None,
            cancel: &never,
            progress: &mut |_: &Progress| {},
        },
    )
    .unwrap_err();
    assert_eq!(e.code(), "settings");
    no_writes(&h);
}

#[test]
fn a_read_back_mismatch_is_detected() {
    let b = sd();
    let p = policy(b);
    let dir = tempfile::tempdir().unwrap();
    let bu = make_bundle(dir.path(), b.id.as_str(), "block-device", false);
    let vb = verified(b, &bu);
    let h = SimHosts::new();
    add_disk(
        &h,
        dir.path(),
        disk_info("/dev/sim-card", "Bad card", 8 * MIB),
        0xAB,
        false,
    );
    h.with(|s| s.corrupt_reads_at = Some(("/dev/sim-card".into(), 2 * MIB + 1234)));
    let mut hh = h.clone();
    let all = hh.list().unwrap();
    let chosen =
        diskguard::select(&p, &all, &ctx(bu.image_bytes()), Some("/dev/sim-card")).unwrap();
    let a = ack(b);
    let e = wholedisk::flash(
        &mut hh,
        &chosen,
        FlashJob {
            boxdef: b,
            ack: &a,
            bundle: &vb,
            seed: None,
            proof: None,
            cancel: &never,
            progress: &mut |_: &Progress| {},
        },
    )
    .unwrap_err();
    assert_eq!(e.code(), "verify", "{e}");
}

#[test]
fn a_card_pulled_during_the_write_is_an_error_not_a_success() {
    let b = sd();
    let p = policy(b);
    let dir = tempfile::tempdir().unwrap();
    let bu = make_bundle(dir.path(), b.id.as_str(), "block-device", false);
    let vb = verified(b, &bu);
    let h = SimHosts::new();
    add_disk(
        &h,
        dir.path(),
        disk_info("/dev/sim-card", "Card", 8 * MIB),
        0xAB,
        false,
    );
    h.with(|s| s.fail_write_after = Some(2 * MIB));
    let mut hh = h.clone();
    let all = hh.list().unwrap();
    let chosen =
        diskguard::select(&p, &all, &ctx(bu.image_bytes()), Some("/dev/sim-card")).unwrap();
    let a = ack(b);
    let e = wholedisk::flash(
        &mut hh,
        &chosen,
        FlashJob {
            boxdef: b,
            ack: &a,
            bundle: &vb,
            seed: None,
            proof: None,
            cancel: &never,
            progress: &mut |_: &Progress| {},
        },
    )
    .unwrap_err();
    assert_eq!(e.code(), "disconnected");
}

#[test]
fn a_bundle_for_another_box_or_with_a_wrong_checksum_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let bu = make_bundle(dir.path(), "raspberry-pi", "block-device", false);
    // Another box.
    let e = diskbundle::verify(&bu, cm4(), &never, |_| {}).unwrap_err();
    assert_eq!(e.code(), "image_bad");
    // A damaged file.
    let m = &bu.manifest.write;
    let f = dir.path().join("bundle-raspberry-pi").join(&m.file);
    let mut raw = std::fs::read(&f).unwrap();
    let n = raw.len() / 2;
    raw[n] ^= 0xFF;
    std::fs::write(&f, raw).unwrap();
    assert_eq!(
        diskbundle::verify(&bu, sd(), &never, |_| {})
            .unwrap_err()
            .code(),
        "image_bad"
    );
}

#[test]
fn a_manifest_that_lies_about_the_partition_table_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let bu = make_bundle(dir.path(), "raspberry-pi", "block-device", false);
    let mp = dir.path().join("bundle-raspberry-pi/manifest.json");
    let mut v: serde_json::Value = serde_json::from_slice(&std::fs::read(&mp).unwrap()).unwrap();
    v["write"]["partitions"][1]["offset_bytes"] = serde_json::json!(2 * MIB + 512 * 8);
    std::fs::write(&mp, serde_json::to_vec(&v).unwrap()).unwrap();
    let bad = DiskBundle::open(&mp).unwrap();
    let e = diskbundle::verify(&bad, sd(), &never, |_| {}).unwrap_err();
    assert_eq!(e.code(), "image_bad", "{e}");
    let _ = bu;
}

// ------------------------------------------------------------------ the CM4: backup first

#[test]
fn the_cm4_needs_a_verified_backup_of_this_unit_then_flashes_and_restores() {
    let b = cm4();
    let p = policy(b);
    let dir = tempfile::tempdir().unwrap();
    let bu = make_bundle(dir.path(), b.id.as_str(), "rpiboot-usb-disk", true);
    assert!(diskbundle::needs_backup(b, &bu.manifest));
    let vb = verified(b, &bu);
    let h = SimHosts::new();
    // The unit's "stock" eMMC: a synthetic disk shaped like the real one (the backup is checked
    // against the box's expectations before it counts as a proof).
    let stock: Vec<u8> = skyctl_imager_core::synth::stock_cm4(&Default::default());
    let mut info = disk_info("/dev/sim-emmc", "Linux RPi-MSD- 0001", 8 * MIB);
    info.serial = "ABC".into();
    let path = dir.path().join("emmc.img");
    std::fs::write(&path, &stock).unwrap();
    h.add(info, path.clone(), true);
    let mut hh = h.clone();
    let mut step = SimBootStep {
        hosts: h.clone(),
        fail: None,
    };
    let (c, all) = wholedisk::after_rpiboot(
        &mut hh,
        &mut step,
        &p,
        bu.image_bytes(),
        Duration::from_secs(2),
        &never,
        &mut |_| {},
    )
    .unwrap();
    let chosen = diskguard::select(&p, &all, &c, None).unwrap();
    assert_eq!(chosen.info().id, "/dev/sim-emmc");
    let a = ack(b);

    // No backup: refused, nothing written.
    let e = wholedisk::flash(
        &mut hh,
        &chosen,
        FlashJob {
            boxdef: b,
            ack: &a,
            bundle: &vb,
            seed: None,
            proof: None,
            cancel: &never,
            progress: &mut |_: &Progress| {},
        },
    )
    .unwrap_err();
    assert_eq!(e.code(), "backup_required");
    no_writes(&h);

    // The backup.
    let out = dir.path().join("backups");
    let mut phases = vec![];
    let (folder, rec) =
        wholedisk::backup(&mut hh, &chosen, b, &out, &never, &mut |p: &Progress| {
            if phases.last() != Some(&p.phase) {
                phases.push(p.phase.clone());
            }
        })
        .unwrap();
    assert_eq!(phases, ["backup", "verify_backup"]);
    assert_eq!(rec.uncompressed_size, 8 * MIB);
    assert!(folder.starts_with(&out) && folder.join("backup.json").exists());
    no_writes(&h);
    assert_eq!(content(&path), stock, "a backup writes nothing");
    let proof = wholedisk::backup_proof(&folder, b, &never, |_| {}).unwrap();

    // A backup of another unit does not count.
    let other = SimHosts::new();
    let opath = dir.path().join("other.img");
    std::fs::write(&opath, vec![0x55u8; 8 * MIB as usize]).unwrap();
    other.add(
        disk_info("/dev/sim-emmc", "Linux RPi-MSD- 0001", 8 * MIB),
        opath.clone(),
        true,
    );
    let mut oh = other.clone();
    let mut ostep = SimBootStep {
        hosts: other.clone(),
        fail: None,
    };
    let (oc, oall) = wholedisk::after_rpiboot(
        &mut oh,
        &mut ostep,
        &p,
        bu.image_bytes(),
        Duration::from_secs(2),
        &never,
        &mut |_| {},
    )
    .unwrap();
    let ochosen = diskguard::select(&p, &oall, &oc, None).unwrap();
    let e = wholedisk::flash(
        &mut oh,
        &ochosen,
        FlashJob {
            boxdef: b,
            ack: &a,
            bundle: &vb,
            seed: None,
            proof: Some(&proof),
            cancel: &never,
            progress: &mut |_: &Progress| {},
        },
    )
    .unwrap_err();
    assert_eq!(e.code(), "backup_required", "{e}");
    no_writes(&other);

    // The right backup: flashed.
    let rep = wholedisk::flash(
        &mut hh,
        &chosen,
        FlashJob {
            boxdef: b,
            ack: &a,
            bundle: &vb,
            seed: None,
            proof: Some(&proof),
            cancel: &never,
            progress: &mut |_: &Progress| {},
        },
    )
    .unwrap();
    assert_eq!(rep.read_back_bytes, 4 * MIB + MIB);
    assert_eq!(
        &content(&path)[..4 * MIB as usize],
        &expected_image(&bu, None)[..]
    );

    // The same unit again after it was written: its identity changed, so a new backup is needed.
    let e = wholedisk::flash(
        &mut hh,
        &chosen,
        FlashJob {
            boxdef: b,
            ack: &a,
            bundle: &vb,
            seed: None,
            proof: Some(&proof),
            cancel: &never,
            progress: &mut |_: &Progress| {},
        },
    )
    .unwrap_err();
    assert_eq!(e.code(), "backup_required");

    // Restore puts the stock content back, byte for byte.
    let rec = wholedisk::verify_backup(&folder, &never, |_| {}).unwrap();
    let rr = wholedisk::restore(
        &mut hh,
        &chosen,
        RestoreJob {
            boxdef: b,
            ack: &a,
            folder: &folder,
            record: &rec,
            cancel: &never,
            progress: &mut |_: &Progress| {},
        },
    )
    .unwrap();
    assert_eq!(rr.read_back_bytes, 8 * MIB);
    assert_eq!(content(&path), stock);
}

#[test]
fn a_damaged_backup_is_refused_by_verify_and_cannot_be_a_proof() {
    let b = cm4();
    let p = policy(b);
    let dir = tempfile::tempdir().unwrap();
    let h = SimHosts::new();
    add_disk(
        &h,
        dir.path(),
        disk_info("/dev/sim-emmc", "Linux RPi-MSD- 0001", 8 * MIB),
        0x3C,
        true,
    );
    let mut hh = h.clone();
    let mut step = SimBootStep {
        hosts: h.clone(),
        fail: None,
    };
    let (c, all) = wholedisk::after_rpiboot(
        &mut hh,
        &mut step,
        &p,
        0,
        Duration::from_secs(2),
        &never,
        &mut |_| {},
    )
    .unwrap();
    let chosen = diskguard::select(&p, &all, &c, None).unwrap();
    let (folder, _) = wholedisk::backup(
        &mut hh,
        &chosen,
        b,
        &dir.path().join("bk"),
        &never,
        &mut |_: &Progress| {},
    )
    .unwrap();
    let f = biggest_zst(&folder);
    let mut raw = std::fs::read(&f).unwrap();
    let n = raw.len() / 2;
    raw[n] ^= 0x01;
    std::fs::write(&f, raw).unwrap();
    assert_eq!(
        wholedisk::verify_backup(&folder, &never, |_| {})
            .unwrap_err()
            .code(),
        "image_bad"
    );
    assert!(wholedisk::backup_proof(&folder, b, &never, |_| {}).is_err());
    // And a backup of another box is not a proof for this one.
    let pi = sd();
    assert!(wholedisk::backup_proof(&folder, pi, &never, |_| {}).is_err());
}

#[test]
fn restore_refuses_a_disk_of_another_size_for_the_cm4() {
    let b = cm4();
    let p = policy(b);
    let dir = tempfile::tempdir().unwrap();
    let h = SimHosts::new();
    add_disk(
        &h,
        dir.path(),
        disk_info("/dev/sim-emmc", "Linux RPi-MSD- 0001", 8 * MIB),
        0x3C,
        true,
    );
    let mut hh = h.clone();
    let mut step = SimBootStep {
        hosts: h.clone(),
        fail: None,
    };
    let (c, all) = wholedisk::after_rpiboot(
        &mut hh,
        &mut step,
        &p,
        0,
        Duration::from_secs(2),
        &never,
        &mut |_| {},
    )
    .unwrap();
    let chosen = diskguard::select(&p, &all, &c, None).unwrap();
    let (folder, rec) = wholedisk::backup(
        &mut hh,
        &chosen,
        b,
        &dir.path().join("bk"),
        &never,
        &mut |_: &Progress| {},
    )
    .unwrap();
    // A bigger eMMC appears.
    let h2 = SimHosts::new();
    let p2 = add_disk(
        &h2,
        dir.path(),
        disk_info("/dev/sim-big", "Linux RPi-MSD- 0001", 16 * MIB),
        0x11,
        true,
    );
    let mut h2h = h2.clone();
    let mut step2 = SimBootStep {
        hosts: h2.clone(),
        fail: None,
    };
    let (c2, all2) = wholedisk::after_rpiboot(
        &mut h2h,
        &mut step2,
        &p,
        0,
        Duration::from_secs(2),
        &never,
        &mut |_| {},
    )
    .unwrap();
    let big = diskguard::select(&p, &all2, &c2, None).unwrap();
    let a = ack(b);
    let e = wholedisk::restore(
        &mut h2h,
        &big,
        RestoreJob {
            boxdef: b,
            ack: &a,
            folder: &folder,
            record: &rec,
            cancel: &never,
            progress: &mut |_: &Progress| {},
        },
    )
    .unwrap_err();
    assert_eq!(e.code(), "refused");
    no_writes(&h2);
    assert!(content(&p2).iter().all(|b| *b == 0x11));
}

/// The simulated disks answer ENOTTY to the full sync, as a raw disk on macOS does: that is
/// "use the device flush instead", never a failure. A real sync error is one.
#[test]
fn a_full_sync_that_answers_enotty_is_not_a_failure_but_a_real_flush_error_is_written_not_checked()
{
    let b = sd();
    let p = policy(b);
    let dir = tempfile::tempdir().unwrap();
    let bu = make_bundle(dir.path(), b.id.as_str(), "block-device", false);
    let vb = verified(b, &bu);
    let h = SimHosts::new();
    add_disk(
        &h,
        dir.path(),
        disk_info("/dev/sim-card", "Card", 8 * MIB),
        0xAB,
        false,
    );
    let mut hh = h.clone();
    let all = hh.list().unwrap();
    let chosen =
        diskguard::select(&p, &all, &ctx(bu.image_bytes()), Some("/dev/sim-card")).unwrap();
    let a = ack(b);
    let go = |hh: &mut SimHosts| {
        wholedisk::flash(
            hh,
            &chosen,
            FlashJob {
                boxdef: b,
                ack: &a,
                bundle: &vb,
                seed: None,
                proof: None,
                cancel: &never,
                progress: &mut |_: &Progress| {},
            },
        )
    };
    go(&mut hh).expect("ENOTTY from the full sync is not an error");
    h.with(|s| s.fsync_errno = Some(5));
    let e = go(&mut hh).unwrap_err();
    assert_eq!(e.code(), "written_not_checked", "{e}");
    assert!(e.to_string().contains("NOT checked"), "{e}");
}

#[cfg(unix)]
#[test]
fn a_disk_is_flushed_by_whatever_steps_it_supports_and_never_by_none() {
    use skyctl_imager_core::hostdisk::{SyncOps, flush_device};
    use std::io::Error as E;
    struct Ops(Vec<Option<i32>>, Vec<&'static str>);
    impl Ops {
        fn r(&mut self, i: usize, n: &'static str) -> std::io::Result<()> {
            self.1.push(n);
            match self.0[i] {
                None => Ok(()),
                Some(c) => Err(E::from_raw_os_error(c)),
            }
        }
    }
    impl SyncOps for Ops {
        fn fsync(&mut self) -> std::io::Result<()> {
            self.r(0, "fsync")
        }
        fn full_fsync(&mut self) -> std::io::Result<()> {
            self.r(1, "full")
        }
        fn device_flush(&mut self) -> std::io::Result<()> {
            self.r(2, "device")
        }
    }
    // macOS raw disk: F_FULLFSYNC says ENOTTY (25), the others work.
    let mut o = Ops(vec![None, Some(25), None], vec![]);
    flush_device(&mut o).unwrap();
    assert_eq!(o.1, ["fsync", "full", "device"]);
    // A real error (EIO) stops at once and is returned.
    let mut o = Ops(vec![None, Some(5), None], vec![]);
    assert_eq!(flush_device(&mut o).unwrap_err().raw_os_error(), Some(5));
    assert_eq!(o.1, ["fsync", "full"]);
    // Nothing worked: not silently skipped.
    let mut o = Ops(vec![Some(25), Some(25), Some(22)], vec![]);
    assert!(flush_device(&mut o).is_err());
}

#[test]
fn a_cm4_written_by_this_tool_is_accepted_over_its_stock_backup_only_by_its_own_record() {
    use skyctl_imager_core::writeledger::WriteLedger;
    let b = cm4();
    let p = policy(b);
    let dir = tempfile::tempdir().unwrap();
    let bu = make_bundle(dir.path(), b.id.as_str(), "rpiboot-usb-disk", true);
    let vb = verified(b, &bu);
    let h = SimHosts::new();
    let stock: Vec<u8> = skyctl_imager_core::synth::stock_cm4(&Default::default());
    let mut info = disk_info("/dev/sim-emmc", "Linux RPi-MSD- 0001", 8 * MIB);
    info.serial = "ABC".into();
    let path = dir.path().join("emmc.img");
    std::fs::write(&path, &stock).unwrap();
    h.add(info, path.clone(), false);
    let mut hh = h.clone();
    let all = hh.list().unwrap();
    let c = Ctx {
        baseline: Some(vec![]),
        image_bytes: bu.image_bytes(),
    };
    let chosen = diskguard::select(&p, &all, &c, Some("/dev/sim-emmc")).unwrap();
    let a = ack(b);
    let out = dir.path().join("backups");
    let (folder, _) =
        wholedisk::backup(&mut hh, &chosen, b, &out, &never, &mut |_: &Progress| {}).unwrap();
    let proof = wholedisk::backup_proof(&folder, b, &never, |_| {}).unwrap();
    let ledger_dir = dir.path().join("state");
    let ledger = WriteLedger::in_dir(&ledger_dir);
    let mut notes = vec![];
    let go = |hh: &mut SimHosts, l: Option<&WriteLedger>, notes: &mut Vec<String>| {
        wholedisk::flash_recorded(
            hh,
            &chosen,
            FlashJob {
                boxdef: b,
                ack: &a,
                bundle: &vb,
                seed: None,
                proof: Some(&proof),
                cancel: &never,
                progress: &mut |_: &Progress| {},
            },
            l,
            &mut |m: &str| notes.push(m.to_string()),
        )
    };
    go(&mut hh, Some(&ledger), &mut notes).unwrap();
    assert!(notes.is_empty());
    // Written: the disk is no longer the stock unit. Without the record the backup is refused.
    assert_eq!(
        go(&mut hh, None, &mut notes).unwrap_err().code(),
        "backup_required"
    );
    let other = WriteLedger::in_dir(&dir.path().join("elsewhere"));
    assert_eq!(
        go(&mut hh, Some(&other), &mut notes).unwrap_err().code(),
        "backup_required"
    );
    // With the record: accepted, and it says so.
    go(&mut hh, Some(&ledger), &mut notes).unwrap();
    assert_eq!(notes.len(), 1, "{notes:?}");
    // Another unit (another serial) with the same record is still refused.
    let mut other_unit = disk_info("/dev/sim-emmc2", "Linux RPi-MSD- 0001", 8 * MIB);
    other_unit.serial = "XYZ".into();
    let p2 = dir.path().join("emmc2.img");
    std::fs::copy(&path, &p2).unwrap();
    h.add(other_unit, p2, false);
    let all = hh.list().unwrap();
    let chosen2 = diskguard::select(&p, &all, &c, Some("/dev/sim-emmc2")).unwrap();
    let e = wholedisk::flash_recorded(
        &mut hh,
        &chosen2,
        FlashJob {
            boxdef: b,
            ack: &a,
            bundle: &vb,
            seed: None,
            proof: Some(&proof),
            cancel: &never,
            progress: &mut |_: &Progress| {},
        },
        Some(&ledger),
        &mut |_| {},
    )
    .unwrap_err();
    assert_eq!(e.code(), "backup_required");
}

fn biggest_zst(folder: &std::path::Path) -> std::path::PathBuf {
    std::fs::read_dir(folder)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "zst"))
        .max_by_key(|p| std::fs::metadata(p).unwrap().len())
        .unwrap()
}

#[test]
fn a_locked_sd_card_hint_is_only_for_a_real_card_never_for_a_disk_image() {
    let b = boxdef::find("raspberry-pi").unwrap();
    let p = policy(b);
    let ctx = diskguard::Ctx {
        baseline: None,
        image_bytes: 0,
    };
    let say = |bus: Bus| {
        let mut d = disk_info("/dev/x", "X", 16 * MIB);
        d.read_only = true;
        d.bus = bus;
        diskguard::evaluate(&p, &d, &ctx)
            .into_iter()
            .find(|r| r.code == "read_only")
            .unwrap()
            .message
    };
    assert!(say(Bus::Usb).contains("locked SD card"));
    assert!(!say(Bus::Virtual).contains("locked SD card"));
}

/// A Raspberry Pi card or drive must be a real "32 GB" or larger (the system takes 12 GB, the
/// rest is the data partition). A real 32 GB card is about 29.7 GiB (31.9 GB), some 31 GB, so
/// the limit sits under those; a 16 GB card is refused in plain words.
#[test]
fn a_raspberry_pi_card_under_32_gb_is_refused_and_a_real_32_gb_card_is_accepted() {
    let p = sd().disk.clone().unwrap();
    assert_eq!(p.min_label_gb, Some(32));
    let ctx = Ctx {
        baseline: None,
        image_bytes: 7_300_000_000,
    };
    let why = |size: u64| -> Vec<(String, String)> {
        diskguard::evaluate(&p, &disk_info("/dev/x", "card", size), &ctx)
            .into_iter()
            .map(|r| (r.code.to_string(), r.message))
            .collect()
    };
    for ok in [
        31_914_983_424u64,
        31_268_536_320,
        30_436_212_736,
        64_021_856_256,
    ] {
        assert!(
            why(ok).is_empty(),
            "{ok} bytes must be accepted: {:?}",
            why(ok)
        );
    }
    for small in [8_000_000_000u64, 15_931_539_456, 29_000_000_000] {
        let w = why(small);
        assert_eq!(w.len(), 1, "{small}: {w:?}");
        assert_eq!(w[0].0, "too_small");
        assert!(w[0].1.contains("must be at least 32 GB"), "{}", w[0].1);
        assert!(!w[0].1.contains("bytes"), "{}", w[0].1);
    }
}
