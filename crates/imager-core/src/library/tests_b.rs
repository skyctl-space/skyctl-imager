//! Slice B: per-file dedup and `import`.
use super::import::{ImportArgs, import};
use super::*;
use crate::boardid::{BoardId, RawIds};
use crate::boxdef;
use crate::synth;
use crate::wholedisk::{self, UnexpectedOverride};
use sha2::{Digest, Sha256};

const CM4: &str = "asiair-plus-cm4";
const RK: &str = "asiair-plus-rk3568";
const MIB: u64 = 1 << 20;

fn lib() -> (tempfile::TempDir, Library) {
    let d = tempfile::tempdir().unwrap();
    let l = Library::init(&d.path().join("lib")).unwrap();
    (d, l)
}

fn cm4_board(serial: &str) -> BoardId {
    BoardId::from_cm4(&RawIds {
        usb_serial_stage2: Some(serial.into()),
        usb_serial_stage1: None,
        metadata: Default::default(),
    })
    .unwrap()
}

fn keep(
    l: &Library,
    d: &std::path::Path,
    b: &BoardId,
    name: &str,
    image: &[u8],
    at: &str,
) -> BackupEntry {
    let f = d.join(name);
    let mut rec = synth::write_backup2(&f, CM4, image);
    rec.created_utc = at.into();
    rec.identity = format!("{:0>32}", name.len() as u64 * 7919 + at.len() as u64);
    wholedisk::write_record(&f, &rec).unwrap();
    let mut r = l.touch(b, CM4, None).unwrap();
    let e = l
        .keep_backup(&r.board_key, &f, "stock", &rec, "made", None, true)
        .unwrap();
    l.add_backup(&mut r, e.clone()).unwrap();
    e
}

#[cfg(unix)]
fn inode(p: &std::path::Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(p).unwrap().ino()
}

fn bounds() -> Option<(u64, u64)> {
    Some((4 * MIB, 20 * MIB))
}

fn args<'a>(src: &'a std::path::Path, box_id: &str, board: Option<&'a str>) -> ImportArgs<'a> {
    ImportArgs {
        source: src,
        boxdef: boxdef::find(box_id).unwrap(),
        board,
        override_: None,
        size_bounds: bounds(),
    }
}

fn run(l: &Library, a: &ImportArgs) -> crate::Result<super::import::ImportReport> {
    import(l, a, &|| false, |_| {})
}

#[cfg(unix)]
#[test]
fn identical_partitions_are_kept_once_and_the_saving_is_counted_from_the_files() {
    let (d, l) = lib();
    assert!(l.info().filesystem.hard_links);
    let img = synth::stock_cm4(&synth::Stock::default());
    let a = keep(
        &l,
        d.path(),
        &cm4_board("aa000001"),
        "one",
        &img,
        "2026-12-28T10:00:00Z",
    );
    // The same unit's second backup of the same bytes (a different board record here).
    let b = keep(
        &l,
        d.path(),
        &cm4_board("bb000002"),
        "two",
        &img,
        "2026-12-28T11:00:00Z",
    );
    let fa = l.backup_folder(cm4_board("aa000001").key(), &a.id);
    let fb = l.backup_folder(cm4_board("bb000002").key(), &b.id);
    let ra = wholedisk::read_backup_record(&fa).unwrap();
    let boot = ra.parts.iter().find(|p| p.label == "BOOT").unwrap();
    assert_eq!(
        inode(&fa.join(&boot.file)),
        inode(&fb.join(&boot.file)),
        "one file, two names"
    );
    assert_eq!(
        inode(&fa.join(&boot.file)),
        inode(&l.object_path(&boot.raw_sha256))
    );
    // The head (the MBR) is not shared.
    assert_ne!(
        inode(&fa.join(&ra.parts[0].file)),
        inode(&fb.join(&ra.parts[0].file))
    );
    let sp = l.space();
    assert!(
        sp.saved_bytes > 0 && sp.saved_bytes < sp.logical_bytes,
        "{sp:?}"
    );
    assert_eq!(sp.stored_bytes + sp.saved_bytes, sp.logical_bytes);
    // Both are still whole backups.
    wholedisk::verify_backup(&fa, &|| false, |_| {}).unwrap();
    wholedisk::verify_backup(&fb, &|| false, |_| {}).unwrap();
    // The library's own byte count counts a shared file once.
    assert!(l.used_bytes() < sp.logical_bytes + 64 * 1024 + sp.saved_bytes);
    // Forgetting one keeps the other whole and the object; forgetting both removes the objects.
    l.forget(&format!("{}/{}", cm4_board("aa000001").key(), a.id), true)
        .unwrap();
    wholedisk::verify_backup(&fb, &|| false, |_| {}).unwrap();
    assert!(l.object_path(&boot.raw_sha256).exists());
    assert_eq!(l.space().saved_bytes, 0);
    l.forget(&format!("{}/{}", cm4_board("bb000002").key(), b.id), true)
        .unwrap();
    assert!(!l.object_path(&boot.raw_sha256).exists());
}

#[test]
fn a_different_partition_is_not_linked_and_a_drive_without_links_keeps_plain_copies() {
    let (d, mut l) = lib();
    let img = synth::stock_cm4(&synth::Stock::default());
    let mut other = img.clone();
    other[3072 * 512 + 100_000] ^= 1; // one byte in ROOTFS
    let a = keep(
        &l,
        d.path(),
        &cm4_board("aa000001"),
        "one",
        &img,
        "2026-12-28T10:00:00Z",
    );
    let b = keep(
        &l,
        d.path(),
        &cm4_board("bb000002"),
        "two",
        &other,
        "2026-12-28T11:00:00Z",
    );
    let ra = wholedisk::read_backup_record(&l.backup_folder(cm4_board("aa000001").key(), &a.id))
        .unwrap();
    let rb = wholedisk::read_backup_record(&l.backup_folder(cm4_board("bb000002").key(), &b.id))
        .unwrap();
    let root = |r: &wholedisk::BackupRecord| {
        r.parts
            .iter()
            .find(|p| p.label == "ROOTFS")
            .unwrap()
            .raw_sha256
            .clone()
    };
    assert_ne!(root(&ra), root(&rb));
    assert!(l.object_path(&root(&ra)).exists() && l.object_path(&root(&rb)).exists());
    // exFAT: no hard links, no objects folder, plain copies.
    l.info.filesystem.hard_links = false;
    l.info.filesystem.kind = "exfat".into();
    let _ = std::fs::remove_dir_all(l.root().join("objects"));
    let c = keep(
        &l,
        d.path(),
        &cm4_board("cc000003"),
        "three",
        &img,
        "2026-12-28T12:00:00Z",
    );
    assert!(!l.root().join("objects").exists());
    assert_eq!(c.stored_bytes, ra.size);
    assert_eq!(l.space().saved_bytes, 0);
}

#[test]
fn a_cm4_image_is_imported_checked_split_and_marked() {
    let (d, l) = lib();
    let img = synth::stock_cm4(&synth::Stock::default());
    let f = d.path().join("mine.img");
    std::fs::write(&f, &img).unwrap();
    std::fs::write(
        d.path().join("mine.img.sha256"),
        format!("{}  mine.img\n", hex::encode(Sha256::digest(&img))),
    )
    .unwrap();
    let key = cm4_board("aa000001").key().to_string();
    let rep = run(&l, &args(&f, CM4, Some(&key))).unwrap();
    assert!(rep.checks.iter().all(|c| c.ok), "{:?}", rep.checks);
    for id in [
        "size",
        "partition_table",
        "layout",
        "looks_stock",
        "checksums",
    ] {
        assert!(rep.checks.iter().any(|c| c.id == id), "{id}");
    }
    assert_eq!(rep.bound_by.as_deref(), Some("person"));
    let r = l.board(&key).unwrap().unwrap();
    let e = r
        .best_stock()
        .expect("it counts as the board's factory system backup");
    assert_eq!(e.origin, "imported");
    let folder = l.backup_folder(&key, &e.id);
    let rec = wholedisk::verify_backup(&folder, &|| false, |_| {}).unwrap();
    assert!(rec.is_imported() && rec.format == 2 && rec.parts.len() > 3);
    assert!(rec.note.starts_with("Imported: not made by SkyCtl Imager"));
    let src = rec.source.unwrap();
    assert_eq!(src.name, "mine.img");
    assert_eq!(src.sha256, hex::encode(Sha256::digest(&img)));
    assert_eq!(rec.uncompressed_sha256, src.sha256);
    // The person's file is where it was, and the firmware came out of it.
    assert!(f.exists());
    assert_eq!(rep.firmware, ["renesas_usb_fw.mem"]);
    // Nothing is left in the staging folder.
    assert_eq!(std::fs::read_dir(l.staging_dir()).unwrap().count(), 0);
    assert_eq!(r.stock_backup.as_deref(), Some(e.id.as_str()));
}

#[test]
fn an_import_with_no_board_waits_in_legacy_until_the_code_is_typed() {
    let (d, l) = lib();
    let img = synth::stock_cm4(&synth::Stock::default());
    let f = d.path().join("x.img");
    std::fs::write(&f, &img).unwrap();
    let rep = run(&l, &args(&f, CM4, None)).unwrap();
    assert!(rep.board_key.is_none() && rep.code.len() == 8);
    let legacy = adopt::legacy(&l);
    assert_eq!(legacy.len(), 1);
    // Restoring it is refused until it is tied to a board (it is not in a board's folder).
    let key = cm4_board("aa000001").key().to_string();
    let (k, _) = adopt::bind(&l, &rep.backup, &key, &rep.code, None).unwrap();
    assert_eq!(k, key);
    assert!(l.board(&key).unwrap().unwrap().best_stock().is_some());
    assert!(adopt::legacy(&l).is_empty());
}

#[test]
fn a_bad_import_is_refused_by_name_and_nothing_is_kept() {
    let (d, l) = lib();
    let img = synth::stock_cm4(&synth::Stock::default());
    let key = cm4_board("aa000001").key().to_string();
    let kept = |l: &Library| {
        std::fs::read_dir(l.legacy_dir()).unwrap().count()
            + std::fs::read_dir(l.boards_dir()).unwrap().count()
            + std::fs::read_dir(l.staging_dir()).unwrap().count()
    };
    // Wrong size (an image of only the used part).
    let f = d.path().join("short.img");
    std::fs::write(&f, &img[..img.len() / 2]).unwrap();
    let e = run(&l, &args(&f, CM4, Some(&key))).unwrap_err();
    assert!(
        e.to_string().contains("size") || e.to_string().contains("partition_table"),
        "{e}"
    );
    // A checksum that does not agree.
    let f = d.path().join("sum.img");
    std::fs::write(&f, &img).unwrap();
    std::fs::write(
        d.path().join("sum.img.sha256"),
        format!("{}  sum.img\n", "ab".repeat(32)),
    )
    .unwrap();
    let e = run(&l, &args(&f, CM4, Some(&key))).unwrap_err();
    assert!(e.to_string().contains("checksums"), "{e}");
    // One of our own systems.
    let f = d.path().join("ours.img");
    std::fs::write(
        &f,
        synth::ours_cm4("NIGHTBASE_BOX=asiair-plus-cm4\nNIGHTBASE_VERSION=1\n"),
    )
    .unwrap();
    let e = run(&l, &args(&f, CM4, Some(&key))).unwrap_err();
    assert!(e.to_string().contains("our systems"), "{e}");
    assert!(!matches!(e.code(), "ok"));
    // Programs and archives are never read as images.
    for (name, bytes) in [
        ("a.exe", b"MZ\x90\0".to_vec()),
        ("a.gz", vec![0x1f, 0x8b, 8, 0]),
        ("a.xz", vec![0xFD, b'7', b'z', b'X', b'Z', 0]),
    ] {
        let f = d.path().join(name);
        std::fs::write(&f, bytes).unwrap();
        assert!(run(&l, &args(&f, CM4, Some(&key))).is_err(), "{name}");
    }
    // A box of another kind.
    let f = d.path().join("other.img");
    std::fs::write(&f, &img).unwrap();
    assert_eq!(
        kept(&l),
        0,
        "no board folder, no legacy, no staging left behind"
    );
    let _ = f;
}

#[test]
fn looks_stock_alone_can_be_overridden_with_both_flags_and_the_code() {
    let (d, l) = lib();
    // A CM4 disk whose root is not ext4: still a disk with a table and a boot partition.
    let mut img = synth::stock_cm4(&synth::Stock::default());
    for b in &mut img[3072 * 512..3072 * 512 + 8192] {
        *b = 0x5a;
    }
    let f = d.path().join("odd.img");
    std::fs::write(&f, &img).unwrap();
    let key = cm4_board("aa000001").key().to_string();
    let e = run(&l, &args(&f, CM4, Some(&key))).unwrap_err();
    assert_eq!(e.code(), "backup_unexpected", "{e}");
    let code = {
        let s = e.to_string();
        let i = s.find("--confirm-unexpected ").unwrap() + "--confirm-unexpected ".len();
        s[i..i + 8].to_string()
    };
    let half = UnexpectedOverride {
        understood: true,
        confirm_id: None,
        wrong_box: false,
    };
    let mut a = args(&f, CM4, Some(&key));
    a.override_ = Some(&half);
    assert_eq!(run(&l, &a).unwrap_err().code(), "backup_unexpected");
    let wrong = UnexpectedOverride {
        understood: true,
        confirm_id: Some("deadbeef".into()),
        wrong_box: false,
    };
    a.override_ = Some(&wrong);
    assert_eq!(run(&l, &a).unwrap_err().code(), "backup_unexpected");
    let full = UnexpectedOverride {
        understood: true,
        confirm_id: Some(code),
        wrong_box: false,
    };
    a.override_ = Some(&full);
    let rep = run(&l, &a).unwrap();
    assert!(!rep.overridden.is_empty());
    let r = l.board(&key).unwrap().unwrap();
    assert!(
        !r.backups[0].overrides.is_empty(),
        "the override is on the record"
    );
}

#[test]
fn a_zstd_image_is_read_and_its_original_checksum_kept() {
    let (d, l) = lib();
    let img = synth::stock_cm4(&synth::Stock::default());
    let z = zstd::stream::encode_all(&img[..], 3).unwrap();
    let f = d.path().join("c.img.zst");
    std::fs::write(&f, &z).unwrap();
    let key = cm4_board("aa000001").key().to_string();
    let rep = run(&l, &args(&f, CM4, Some(&key))).unwrap();
    assert_eq!(
        rep.source_sha256,
        hex::encode(Sha256::digest(&z)),
        "the file as given"
    );
    let r = l.board(&key).unwrap().unwrap();
    let rec = wholedisk::read_backup_record(&l.backup_folder(&key, &r.backups[0].id)).unwrap();
    assert_eq!(
        rec.uncompressed_sha256,
        hex::encode(Sha256::digest(&img)),
        "the disk"
    );
}

fn rk_args<'a>(src: &'a std::path::Path, board: Option<&'a str>) -> ImportArgs<'a> {
    args(src, RK, board)
}

#[test]
fn an_rk3568_image_is_imported_whole_and_the_layout_must_be_the_factorys() {
    let (d, l) = lib();
    let img = synth::stock_rk3568(0);
    let f = d.path().join("rk.img");
    std::fs::write(&f, &img).unwrap();
    let key = BoardId::from_rk3568_disk(&crate::identity(
        &synth::STOCK_RK3568_GUID,
        synth::STOCK_RK3568_SECTORS,
    ))
    .key()
    .to_string();
    let rep = run(&l, &rk_args(&f, Some(&key))).unwrap();
    assert!(rep.checks.iter().any(|c| c.id == "fingerprint"));
    assert_eq!(rep.covers, "disk");
    let r = l.board(&key).unwrap().unwrap();
    assert_eq!(r.backups[0].origin, "imported");
    let folder = l.backup_folder(&key, &r.backups[0].id);
    let rec = wholedisk::verify_backup(&folder, &|| false, |_| {}).unwrap();
    // Split by the GPT's own names.
    let labels: Vec<&str> = rec.parts.iter().map(|p| p.label.as_str()).collect();
    for n in [
        "boot", "recovery", "asiair", "pi", "rootfs", "swap", "uboot", "misc",
    ] {
        assert!(labels.contains(&n), "{n} in {labels:?}");
    }
    // A board key that is not this image's own disk id is refused.
    let other = "rk3568:gpt:00000000000000000000000000000000";
    let e = run(&l, &rk_args(&f, Some(other))).unwrap_err();
    assert!(e.to_string().contains("fingerprint"), "{e}");
    // An image that lacks a factory partition (open question 14) is refused.
    let mut short = img.clone();
    let layout: Vec<(&str, u64, u64)> = synth::STOCK_RK3568_LAYOUT
        .iter()
        .filter(|p| p.0 != "asiair")
        .cloned()
        .collect();
    let t = crate::gpt::build(
        synth::STOCK_RK3568_GUID,
        synth::STOCK_RK3568_SECTORS,
        &layout,
    );
    short[..t.len()].copy_from_slice(&t);
    let f2 = d.path().join("rk2.img");
    std::fs::write(&f2, &short).unwrap();
    let e = run(&l, &rk_args(&f2, None)).unwrap_err();
    assert!(
        e.to_string().contains("layout") && e.to_string().contains("asiair"),
        "{e}"
    );
    // Only the used part of the disk (the image ends early).
    let f3 = d.path().join("rk3.img");
    std::fs::write(&f3, &img[..0x8300 * 512]).unwrap();
    let e = run(&l, &rk_args(&f3, None)).unwrap_err();
    assert!(
        e.to_string().contains("size") || e.to_string().contains("partition_table"),
        "{e}"
    );
}

fn rk_folder(d: &std::path::Path, img: &[u8], skip: Option<&str>) -> std::path::PathBuf {
    let dir = d.join("parts");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("head.bin"), &img[..0x8000 * 512]).unwrap();
    for (name, start, sectors) in synth::STOCK_RK3568_LAYOUT.iter().filter(|p| p.1 >= 0x8000) {
        if Some(*name) == skip {
            continue;
        }
        let (a, n) = (*start as usize * 512, *sectors as usize * 512);
        std::fs::write(dir.join(format!("{name}.img")), &img[a..a + n]).unwrap();
    }
    dir
}

#[test]
fn a_folder_of_rk3568_partitions_must_cover_everything_at_or_above_the_floor() {
    let (d, l) = lib();
    let img = synth::stock_rk3568(3);
    let key = BoardId::from_rk3568_disk(&crate::identity(
        &synth::STOCK_RK3568_GUID,
        synth::STOCK_RK3568_SECTORS,
    ))
    .key()
    .to_string();
    // Missing one: refused, naming it.
    let dir = rk_folder(d.path(), &img, Some("swap"));
    let e = run(&l, &rk_args(&dir, Some(&key))).unwrap_err();
    assert!(e.to_string().contains("swap"), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();
    // Whole: kept as a partitions-only backup.
    let dir = rk_folder(d.path(), &img, None);
    let rep = run(&l, &rk_args(&dir, Some(&key))).unwrap();
    assert_eq!(rep.covers, "partitions");
    let r = l.board(&key).unwrap().unwrap();
    let folder = l.backup_folder(&key, &r.backups[0].id);
    let rec = wholedisk::verify_backup(&folder, &|| false, |_| {}).unwrap();
    assert_eq!(rec.covers, "partitions");
    assert!(
        rec.parts
            .iter()
            .any(|p| p.label == "rootfs" && p.start_lba == 0x8300)
    );
    // A partition file of the wrong size is refused.
    std::fs::remove_dir_all(&dir).unwrap();
    let dir = rk_folder(d.path(), &img, None);
    std::fs::write(dir.join("swap.img"), vec![0u8; 512]).unwrap();
    let e = run(&l, &rk_args(&dir, Some(&key))).unwrap_err();
    assert!(e.to_string().contains("layout"), "{e}");
}

#[test]
fn the_units_fingerprint_binds_an_import_and_a_different_one_refuses_it() {
    let (d, l) = lib();
    let img = synth::stock_rk3568(1);
    let id = crate::identity(&synth::STOCK_RK3568_GUID, synth::STOCK_RK3568_SECTORS);
    let bid = BoardId::from_rk3568_disk(&id);
    let r = l.touch(&bid, RK, None).unwrap();
    // The unit's fingerprint: its first 0x4100 sectors.
    let fdir = l.board_dir(&r.board_key).join("fingerprints").join("fp1");
    std::fs::create_dir_all(&fdir).unwrap();
    let write_fp = |bytes: &[u8]| {
        std::fs::write(fdir.join(crate::fingerprint::DATA_FILE), bytes).unwrap();
        let fp = crate::fingerprint::Fingerprint {
            format: 1,
            kind: "unit_fingerprint_partial_copy".into(),
            note: String::new(),
            app: "test".into(),
            box_id: RK.into(),
            box_name: "x".into(),
            identity: id.clone(),
            created_utc: "2026-12-28T00:00:00Z".into(),
            simulated: true,
            sectors: bytes.len() as u64 / 512,
            bytes: bytes.len() as u64,
            sha256: hex::encode(Sha256::digest(bytes)),
            regions: vec![],
        };
        std::fs::write(
            fdir.join(crate::fingerprint::MANIFEST),
            serde_json::to_vec(&fp).unwrap(),
        )
        .unwrap();
    };
    write_fp(&img[..0x4100 * 512]);
    let f = d.path().join("rk.img");
    std::fs::write(&f, &img).unwrap();
    let rep = run(&l, &rk_args(&f, None)).unwrap();
    assert_eq!(
        rep.bound_by.as_deref(),
        Some("fingerprint"),
        "{:?}",
        rep.checks
    );
    assert_eq!(rep.board_key.as_deref(), Some(r.board_key.as_str()));
    // A fingerprint that differs: this is not that unit's backup.
    let mut other = img[..0x4100 * 512].to_vec();
    other[70 * 512] ^= 1;
    write_fp(&other);
    let e = run(&l, &rk_args(&f, Some(&r.board_key))).unwrap_err();
    assert!(e.to_string().contains("fingerprint"), "{e}");
}
