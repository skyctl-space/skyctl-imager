//! Which box is a backup of? A StellaVita and an ASIAIR Plus CM4 look the same to rpiboot; the
//! backup's files tell them apart before an image is written. Synthetic disks only, built from the
//! marks documented in `boxes.json` (no vendor file, no serial, no address).

use skyctl_imager_core::backupcheck::{self, BOX_IDENTITY};
use skyctl_imager_core::boxdef::{self, BoxDef};
use skyctl_imager_core::fat::Fat32;
use skyctl_imager_core::image::MemImage;
use skyctl_imager_core::synth::{self, Stock};
use skyctl_imager_core::wholedisk::{self, UnexpectedOverride, WRONG_BOX_FLAG};

fn asiair() -> &'static BoxDef {
    boxdef::find("asiair-plus-cm4").unwrap()
}
fn stella() -> &'static BoxDef {
    boxdef::find("touptek-stellavita-cm4").unwrap()
}
fn never() -> bool {
    false
}

fn identity_ok(img: &[u8], b: &BoxDef) -> (bool, String) {
    let i = backupcheck::inspect(&mut MemImage(img), b).unwrap();
    let c = i.checks.iter().find(|c| c.id == BOX_IDENTITY).unwrap();
    (c.ok, c.detail.clone())
}

#[test]
fn a_stock_asiair_is_an_asiair_and_not_a_stellavita() {
    // The fixture every ASIAIR flow uses: labels BOOT, ROOTFS, PI, ASIAIR as on the owner's unit.
    let img = synth::stock_cm4(&Stock::default());
    assert!(identity_ok(&img, asiair()).0);
    let (ok, why) = identity_ok(&img, stella());
    assert!(!ok);
    assert!(
        why.contains("ASIAIR Plus (CM4)") && why.contains("--box asiair-plus-cm4"),
        "{why}"
    );
}

#[test]
fn a_stellavita_is_a_stellavita_and_not_an_asiair() {
    let img = synth::stock_stellavita();
    let (ok, why) = identity_ok(&img, stella());
    assert!(ok, "{why}");
    assert!(why.contains("vendor_program_dir"), "{why}");
    let (ok, why) = identity_ok(&img, asiair());
    assert!(!ok);
    assert!(why.contains("ToupTek StellaVita"), "{why}");
    // The rest of its inspection passes too, and its firmware is found in its own backup.
    let i = backupcheck::inspect(&mut MemImage(&img), stella()).unwrap();
    assert!(i.ok(), "{:?}", i.failures());
    assert!(i.firmware[0].found);
}

#[test]
fn each_strong_mark_alone_names_the_box_and_a_weak_one_never_does() {
    // ASIAIR: the config.txt gpio line alone (any order), with a plain Raspberry Pi OS layout.
    let img = synth::mini_cm4("boot", "gpio=26,13,12,18=op,dh,pu\n", "rootfs", &[]);
    assert!(identity_ok(&img, asiair()).0);
    assert!(!identity_ok(&img, stella()).0);
    // A different gpio set is not it.
    let img = synth::mini_cm4("boot", "gpio=18,12,13=op,dh,pu\n", "rootfs", &[]);
    assert!(!identity_ok(&img, asiair()).0);
    // ASIAIR: the ROOTFS label is weak, alone it decides nothing.
    let img = synth::mini_cm4("boot", "", "ROOTFS", &[]);
    let (ok, why) = identity_ok(&img, asiair());
    assert!(!ok && why.contains("cannot be told"), "{why}");
    // StellaVita: the program alone (without its folder name being the only mark: the file too).
    let img = synth::mini_cm4(
        "boot",
        "",
        "rootfs",
        &[("/usr/local/astrostation/as_core", b"x")],
    );
    assert!(identity_ok(&img, stella()).0);
    let img = synth::mini_cm4(
        "boot",
        "",
        "rootfs",
        &[("/usr/local/astrostation/other", b"x")],
    );
    assert!(
        identity_ok(&img, stella()).0,
        "the vendor's folder is a strong mark"
    );
    // The settings folder is weak: alone it decides nothing.
    let img = synth::mini_cm4("boot", "", "rootfs", &[("/home/pi/.as/config/x", b"x")]);
    assert!(!identity_ok(&img, stella()).0);
}

#[test]
fn a_box_with_no_marks_is_unknown_and_refused_for_both() {
    let img = synth::mini_cm4("boot", "dtparam=audio=on\n", "rootfs", &[]);
    for b in [asiair(), stella()] {
        let (ok, why) = identity_ok(&img, b);
        assert!(!ok, "{}", b.id);
        assert!(why.contains("cannot be told"), "{why}");
    }
}

#[test]
fn contradictory_marks_are_a_refusal_not_a_guess() {
    let img = synth::mini_cm4(
        "boot",
        "gpio=18,12,13,26=op,dh,pu\n",
        "rootfs",
        &[("/usr/local/astrostation/as_core", b"x")],
    );
    for b in [asiair(), stella()] {
        let (ok, why) = identity_ok(&img, b);
        assert!(!ok && why.contains("more than one box"), "{why}");
    }
}

#[test]
fn a_fat_file_is_read_across_clusters() {
    let big: Vec<u8> = (0..9000u32).map(|i| (i % 253) as u8).collect();
    let v = synth::fat32(
        1024 * 512,
        "BOOT",
        &[("a.txt", b"hello"), ("Config.TXT", &big), ("empty", b"")],
    );
    let mut r = MemImage(&v);
    let fs = Fat32::open(&mut r, 0).unwrap();
    assert_eq!(
        fs.read_file(&mut r, "config.txt", 1 << 20)
            .unwrap()
            .unwrap(),
        big
    );
    assert_eq!(
        fs.read_file(&mut r, "a.txt", 1 << 20).unwrap().unwrap(),
        b"hello"
    );
    assert!(
        fs.read_file(&mut r, "empty", 10)
            .unwrap()
            .unwrap()
            .is_empty()
    );
    assert!(
        fs.read_file(&mut r, "config.txt", 100).unwrap().is_none(),
        "larger than max"
    );
    assert!(fs.read_file(&mut r, "nope", 100).unwrap().is_none());
}

fn proof(
    folder: &std::path::Path,
    b: &BoxDef,
    o: Option<&UnexpectedOverride>,
) -> skyctl_imager_core::Result<wholedisk::ProofResult> {
    wholedisk::backup_proof_with(folder, b, o, &never, |_| {})
}

#[test]
fn the_wrong_box_is_refused_by_the_proof_and_only_the_expert_flag_with_the_id_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    // A StellaVita's backup, recorded as the person asked: as an ASIAIR.
    let folder = dir.path().join("sv-as-asiair");
    let rec = synth::write_backup(&folder, "asiair-plus-cm4", &synth::stock_stellavita());
    let id = wholedisk::confirm_id(&rec);
    let ov = |understood, id: Option<&str>, wrong_box| UnexpectedOverride {
        understood,
        confirm_id: id.map(|s| s.to_string()),
        wrong_box,
    };
    let e = proof(&folder, asiair(), None).err().unwrap();
    assert_eq!(e.code(), "wrong_box");
    assert!(e.to_string().contains(WRONG_BOX_FLAG) && e.to_string().contains(&id));
    for o in [
        ov(true, Some(&id), false), // the ordinary override never covers it
        ov(false, Some(&id), false),
        ov(false, None, true),
        ov(true, Some("deadbeef"), true),
    ] {
        assert_eq!(
            proof(&folder, asiair(), Some(&o)).err().unwrap().code(),
            "wrong_box"
        );
    }
    let r = proof(&folder, asiair(), Some(&ov(false, Some(&id), true))).unwrap();
    assert!(r.overridden.iter().any(|x| x.starts_with(BOX_IDENTITY)));

    // The same disk recorded as what it is.
    let folder = dir.path().join("sv");
    synth::write_backup(
        &folder,
        "touptek-stellavita-cm4",
        &synth::stock_stellavita(),
    );
    let r = proof(&folder, stella(), None).unwrap();
    assert!(r.overridden.is_empty());
    // A backup recorded for another box is never used, whatever it holds.
    assert_eq!(
        proof(&folder, asiair(), None).err().unwrap().code(),
        "backup_required"
    );

    // A stock ASIAIR recorded as a StellaVita.
    let folder = dir.path().join("as-as-sv");
    synth::write_backup(
        &folder,
        "touptek-stellavita-cm4",
        &synth::stock_cm4(&Stock::default()),
    );
    assert_eq!(
        proof(&folder, stella(), None).err().unwrap().code(),
        "wrong_box"
    );
    // And an ordinary ASIAIR flow is unchanged.
    let folder = dir.path().join("as");
    synth::write_backup(
        &folder,
        "asiair-plus-cm4",
        &synth::stock_cm4(&Stock::default()),
    );
    assert!(
        proof(&folder, asiair(), None)
            .unwrap()
            .overridden
            .is_empty()
    );

    // The expert flag and another failed check: the ordinary flags are still needed for that one.
    let mut img = synth::stock_stellavita();
    img[3072 * 512..3072 * 512 + 4096].fill(0); // a blank root start: not_blank, and no marks left
    let folder = dir.path().join("blank");
    let rec = synth::write_backup(&folder, "asiair-plus-cm4", &img);
    let id = wholedisk::confirm_id(&rec);
    assert!(proof(&folder, asiair(), Some(&ov(false, Some(&id), true))).is_err());
}

#[test]
fn the_shipped_boxes_carry_their_marks_with_a_reason() {
    for b in [asiair(), stella()] {
        let i = b.identity.as_ref().unwrap();
        assert_eq!(i.family, "cm4-rpiboot");
        assert!(i.markers.iter().any(|m| m.strong));
        for m in &i.markers {
            assert!(!m.why.is_empty(), "{}", m.id);
            // Never a serial, an address or a secret in what is shipped.
            assert!(!m.why.to_lowercase().contains("serial number"));
        }
    }
}
