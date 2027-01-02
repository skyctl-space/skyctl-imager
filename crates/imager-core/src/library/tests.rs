use super::*;
use crate::boardid::{BoardId, RawIds};
use crate::boxdef;
use crate::classify::Class;
use crate::synth;
use crate::wholedisk::{self, BackupRecord};
use crate::writeledger::{WriteLedger, WriteRecord};
use gate::{How, stock_proof};

const CM4: &str = "asiair-plus-cm4";

fn board(serial: &str, mac: Option<&str>) -> BoardId {
    let mut metadata = std::collections::BTreeMap::new();
    if let Some(m) = mac {
        metadata.insert("MAC_ADDR".to_string(), m.to_string());
    }
    BoardId::from_cm4(&RawIds {
        usb_serial_stage2: Some(serial.into()),
        usb_serial_stage1: None,
        metadata,
    })
    .unwrap()
}

/// A backup folder of `image` with the given raw identity and creation time.
fn backup_of(
    dir: &std::path::Path,
    name: &str,
    image: &[u8],
    identity: &str,
    created: &str,
) -> (PathBuf, BackupRecord) {
    let folder = dir.join(name);
    let mut rec = synth::write_backup(&folder, CM4, image);
    rec.identity = identity.into();
    rec.created_utc = created.into();
    std::fs::write(
        folder.join(wholedisk::BACKUP_MANIFEST),
        serde_json::to_vec_pretty(&rec).unwrap(),
    )
    .unwrap();
    (folder, rec)
}

fn lib() -> (tempfile::TempDir, Library) {
    let d = tempfile::tempdir().unwrap();
    let l = Library::init(&d.path().join("lib")).unwrap();
    (d, l)
}

fn ident(c: char) -> String {
    c.to_string().repeat(32)
}

#[test]
fn a_new_library_has_its_layout_and_says_what_its_file_system_can_do() {
    let (d, l) = lib();
    for x in ["library.json", "boards", "legacy", "releases"] {
        assert!(l.root().join(x).exists(), "{x}");
    }
    assert!(l.info().library_id.starts_with("lib-"));
    assert!(!l.root().join(".linktest-a").exists() && !l.root().join(".linktest-b").exists());
    // Opened again: the same library, not a new one.
    let again = Library::init(l.root()).unwrap();
    assert_eq!(again.info().library_id, l.info().library_id);
    // A folder that is not a library is `library_missing`, never made silently.
    let e = Library::open(&d.path().join("nothing")).unwrap_err();
    assert_eq!(e.code(), "library_missing");
}

#[test]
fn a_fat32_drive_is_refused_and_exfat_is_accepted() {
    let d = tempfile::tempdir().unwrap();
    let e = Library::init_on(&d.path().join("a"), "msdos").unwrap_err();
    assert_eq!(e.code(), "library_unfit");
    assert!(e.to_string().contains("FAT32"), "{e}");
    assert!(
        !d.path().join("a").exists(),
        "nothing is made on a refused drive"
    );
    let l = Library::init_on(&d.path().join("b"), "exfat").unwrap();
    assert_eq!(l.info().filesystem.kind, "exfat");
}

#[test]
fn a_board_is_found_by_its_serial_and_two_ids_that_disagree_stop() {
    let (_d, l) = lib();
    let b = board("7c3e91d2", Some("d8:3a:dd:00:11:22"));
    assert!(l.lookup(&b).unwrap().is_none());
    let r = l.touch(&b, CM4, None).unwrap();
    assert_eq!(r.board_key, "cm4:serial:7c3e91d2");
    assert_eq!(r.aliases, ["cm4:mac:d8-3a-dd-00-11-22"]);
    assert!(l.board_dir(&r.board_key).join("board.json").exists());
    assert_eq!(l.lookup(&b).unwrap().unwrap().board_key, r.board_key);
    // Read with no serial: the MAC finds it (a fallback matches only when the primary is absent).
    let only_mac = BoardId::from_cm4(&RawIds {
        usb_serial_stage2: None,
        usb_serial_stage1: None,
        metadata: [("MAC_ADDR".to_string(), "d8:3a:dd:00:11:22".to_string())].into(),
    })
    .unwrap();
    assert_eq!(l.lookup(&only_mac).unwrap().unwrap().board_key, r.board_key);
    // The same serial with another MAC, and another serial with the same MAC, both stop.
    let e = l
        .lookup(&board("7c3e91d2", Some("d8:3a:dd:99:99:99")))
        .unwrap_err();
    assert_eq!(e.code(), "identity_conflict");
    let e = l
        .lookup(&board("11112222", Some("d8:3a:dd:00:11:22")))
        .unwrap_err();
    assert_eq!(e.code(), "identity_conflict");
    assert!(
        !e.to_string().contains("11112222") && !e.to_string().contains("7c3e91d2"),
        "{e}"
    );
    assert!(l.lookup(&board("11112222", None)).unwrap().is_none());
}

#[test]
fn the_gate_needs_this_boards_checked_factory_backup() {
    let (d, l) = lib();
    let b = boxdef::find(CM4).unwrap();
    let me = board("7c3e91d2", None);
    let stock = synth::stock_cm4(&Default::default());
    let (f, rec) = backup_of(
        d.path(),
        "made",
        &stock,
        &ident('a'),
        "2026-12-12T20:15:00Z",
    );
    let mut r = l.touch(&me, CM4, None).unwrap();
    // Nothing in the library yet.
    assert!(r.best_stock().is_none());
    let proof = wholedisk::backup_proof(&f, b, &|| false, |_| {}).unwrap();
    // The backup is kept (a rename into the board's folder) and recorded as checked.
    let e = l
        .keep_backup(&r.board_key, &f, "stock", &rec, "made", None, true)
        .unwrap();
    assert_eq!(e.id, "20261212T201500-stock");
    l.add_backup(&mut r, e.clone()).unwrap();
    assert!(
        !f.exists()
            && l.backup_folder(&r.board_key, &e.id)
                .join("backup.json")
                .exists()
    );
    assert_eq!(r.stock_backup.as_deref(), Some("20261212T201500-stock"));
    // The proof for the first-time backup of this run, then the library's own for the next run.
    let p = stock_proof(
        &l,
        &me,
        b,
        How::MadeNow {
            backup_id: &e.id,
            verified: &proof,
        },
    )
    .unwrap();
    assert_eq!(p.board_key(), "cm4:serial:7c3e91d2");
    let rec_now = l.lookup(&me).unwrap().unwrap();
    stock_proof(
        &l,
        &me,
        b,
        How::Library {
            rec: &rec_now,
            backup_id: &e.id,
            verified: &proof,
        },
    )
    .unwrap();
    // Another board cannot use it.
    let other = board("99998888", None);
    let e2 = stock_proof(
        &l,
        &other,
        b,
        How::Library {
            rec: &rec_now,
            backup_id: &e.id,
            verified: &proof,
        },
    )
    .unwrap_err();
    assert_eq!(e2.code(), "wrong_board");
    // A backup that was not the one verified.
    let (f2, _) = backup_of(d.path(), "x", &stock, &ident('b'), "2026-12-13T00:00:00Z");
    let other_proof = wholedisk::backup_proof(&f2, b, &|| false, |_| {}).unwrap();
    assert!(
        stock_proof(
            &l,
            &me,
            b,
            How::Library {
                rec: &rec_now,
                backup_id: &e.id,
                verified: &other_proof
            }
        )
        .is_err()
    );
    // Without a backup, only the person's flag.
    assert_eq!(
        stock_proof(&l, &me, b, How::Waived { flag: false })
            .unwrap_err()
            .code(),
        "no_way_back_to_factory"
    );
    stock_proof(&l, &me, b, How::Waived { flag: true }).unwrap();
}

#[test]
fn a_factory_backup_is_restored_only_to_its_own_board() {
    let (d, l) = lib();
    let me = board("7c3e91d2", None);
    let stock = synth::stock_cm4(&Default::default());
    let (f, rec) = backup_of(
        d.path(),
        "made",
        &stock,
        &ident('a'),
        "2026-12-12T20:15:00Z",
    );
    let mut r = l.touch(&me, CM4, None).unwrap();
    let e = l
        .keep_backup(&r.board_key, &f, "stock", &rec, "made", None, true)
        .unwrap();
    l.add_backup(&mut r, e.clone()).unwrap();
    let folder = l.backup_folder(&r.board_key, &e.id);
    gate::check_restore(&l, &folder, Some(&me)).unwrap();
    let err = gate::check_restore(&l, &folder, Some(&board("99998888", None))).unwrap_err();
    assert_eq!(err.code(), "wrong_board");
    assert!(err.to_string().contains("...91d2"), "{err}");
    assert!(!err.to_string().contains("7c3e91d2"));
    assert_eq!(
        gate::check_restore(&l, &folder, None).unwrap_err().code(),
        "wrong_board"
    );
    // A backup outside the library is not judged here.
    gate::check_restore(&l, d.path(), None).unwrap();
}

#[test]
fn adopting_leaves_our_own_backups_alone_and_ties_the_rest_by_identity() {
    let (d, l) = lib();
    let home = d.path().join("Documents");
    let b = boxdef::find(CM4).unwrap();
    let stock = synth::stock_cm4(&Default::default());
    let ours = synth::ours_cm4("NIGHTBASE_BOX=asiair-plus-cm4\nNIGHTBASE_VERSION=1\n");
    backup_of(
        &home.join("Backups"),
        "cm4-stock",
        &stock,
        &ident('a'),
        "2026-12-12T20:15:00Z",
    );
    backup_of(
        &home.join("Backups"),
        "cm4-ours",
        &ours,
        &ident('c'),
        "2026-12-28T20:15:00Z",
    );
    std::fs::create_dir_all(home.join("Releases")).unwrap();
    std::fs::write(home.join("Releases/nightbase.tar"), b"x").unwrap();
    let rep = adopt::adopt(&l, &home, &|| false, |_| {}).unwrap();
    assert_eq!(
        rep.backups,
        [("cm4-stock".to_string(), "stock".to_string())]
    );
    assert_eq!(rep.ours_ignored, 1);
    assert_eq!(rep.releases, 1);
    assert!(
        home.join("Backups/cm4-ours/backup.json").exists(),
        "ours stays where it was"
    );
    assert!(
        !home.join("Backups/cm4-stock").exists(),
        "moved on the same file system"
    );
    assert!(l.releases_dir().join("nightbase.tar").exists());
    assert!(
        l.boards().unwrap().is_empty(),
        "nothing is tied to a board yet"
    );
    // Run again: nothing more.
    let again = adopt::adopt(&l, &home, &|| false, |_| {}).unwrap();
    assert!(again.backups.is_empty() && again.ours_ignored == 1);
    // A different identity ties nothing; the disk as it was backed up does.
    let me = board("7c3e91d2", None);
    assert!(
        adopt::try_bind(&l, &me, CM4, &ident('z'), None)
            .unwrap()
            .is_empty()
    );
    let bound = adopt::try_bind(&l, &me, CM4, &ident('a'), None).unwrap();
    assert_eq!(bound.len(), 1);
    assert_eq!(bound[0].1, "identity");
    let r = l.lookup(&me).unwrap().unwrap();
    let best = r.best_stock().unwrap();
    assert_eq!(best.bound_by.as_deref(), Some("identity"));
    assert_eq!(best.origin, "adopted");
    assert!(
        l.backup_folder(&r.board_key, &best.id)
            .join("backup.json")
            .exists()
    );
    assert!(adopt::legacy(&l).is_empty());
    let _ = b;
}

#[test]
fn the_write_ledger_ties_a_backup_through_our_own_writes() {
    let (d, l) = lib();
    let home = d.path().join("Documents");
    let stock = synth::stock_cm4(&Default::default());
    backup_of(
        &home.join("Backups"),
        "cm4-stock",
        &stock,
        &ident('a'),
        "2026-12-12T20:15:00Z",
    );
    adopt::adopt(&l, &home, &|| false, |_| {}).unwrap();
    // stock (a) -> X1 over the stock backup; then a backup of X1 (identity X1) -> X2.
    let led = WriteLedger::in_dir(&d.path().join("state"));
    for (b, w) in [(ident('a'), ident('1')), (ident('1'), ident('2'))] {
        led.record(WriteRecord {
            box_id: CM4.into(),
            backup_identity: b,
            written_identity: w,
            disk_id: "d".into(),
            utc: "u".into(),
            tool_version: "t".into(),
        })
        .unwrap();
    }
    let me = board("7c3e91d2", None);
    assert!(
        adopt::try_bind(&l, &me, CM4, &ident('9'), Some(&led))
            .unwrap()
            .is_empty()
    );
    let bound = adopt::try_bind(&l, &me, CM4, &ident('2'), Some(&led)).unwrap();
    assert_eq!(bound[0].1, "ledger");
}

#[test]
fn binding_by_hand_needs_the_backups_code() {
    let (d, l) = lib();
    let home = d.path().join("Documents");
    let stock = synth::stock_cm4(&Default::default());
    backup_of(
        &home.join("Backups"),
        "cm4-stock",
        &stock,
        &"ab12cd34".repeat(4),
        "2026-12-12T20:15:00Z",
    );
    adopt::adopt(&l, &home, &|| false, |_| {}).unwrap();
    let e = adopt::bind(&l, "cm4-stock", "cm4:serial:7c3e91d2", "00000000", None).unwrap_err();
    assert!(e.to_string().contains("code does not match"), "{e}");
    assert!(
        adopt::bind(&l, "cm4-stock", "7c3e91d2", "ab12cd34", None).is_err(),
        "not a key"
    );
    let (k, id) = adopt::bind(
        &l,
        "cm4-stock",
        "cm4:serial:7c3e91d2",
        "AB12CD34",
        Some(CM4),
    )
    .unwrap();
    assert_eq!(k, "cm4:serial:7c3e91d2");
    let r = l.board(&k).unwrap().unwrap();
    assert_eq!(r.backups[0].bound_by.as_deref(), Some("person"));
    assert_eq!(r.backups[0].id, id);
    assert_eq!(l.read_history(&k).last().unwrap()["bound_by"], "person");
}

#[test]
fn check_and_forget() {
    let (d, l) = lib();
    let me = board("7c3e91d2", None);
    let stock = synth::stock_cm4(&Default::default());
    let mut r = l.touch(&me, CM4, None).unwrap();
    for (n, kind, when) in [
        ("a", "stock", "2026-12-12T20:15:00Z"),
        ("b", "other", "2026-12-20T20:15:00Z"),
    ] {
        let (f, rec) = backup_of(d.path(), n, &stock, &ident(n.chars().next().unwrap()), when);
        let e = l
            .keep_backup(&r.board_key, &f, kind, &rec, "made", None, false)
            .unwrap();
        l.add_backup(&mut r, e).unwrap();
    }
    assert!(r.best_stock().is_none(), "unchecked is not checked");
    let res = l.check(None, &|| false, |_| {}).unwrap();
    assert_eq!(res.len(), 2);
    assert!(res.iter().all(|x| x.2));
    let r = l.lookup(&me).unwrap().unwrap();
    assert_eq!(r.stock_backup.as_deref(), Some("20261212T201500-stock"));
    // Damage the stock backup: the check fails and it is no longer the way back.
    let f = l
        .backup_folder(&r.board_key, "20261212T201500-stock")
        .join("backup.img.zst");
    let mut bytes = std::fs::read(&f).unwrap();
    bytes[40] ^= 1;
    std::fs::write(&f, bytes).unwrap();
    let res = l.check(Some(me.key()), &|| false, |_| {}).unwrap();
    assert!(res.iter().any(|x| !x.2));
    assert!(l.lookup(&me).unwrap().unwrap().stock_backup.is_none());
    // The only stock backup is not forgotten without the flag.
    let e = l.forget("20261212T201500-stock", false).unwrap_err();
    assert_eq!(e.code(), "no_way_back_to_factory");
    l.forget("20261220T201500-other", false).unwrap();
    l.forget("20261212T201500-stock", true).unwrap();
    assert!(l.lookup(&me).unwrap().unwrap().backups.is_empty());
    assert!(l.forget("nope", false).is_err());
}

#[test]
fn firmware_is_kept_with_its_checksum_and_a_damaged_copy_is_not_used() {
    let (_d, l) = lib();
    let me = board("7c3e91d2", None);
    let mut r = l.touch(&me, CM4, None).unwrap();
    let fw = synth::synthetic_firmware();
    l.keep_firmware(
        &mut r,
        "20261212T201500-stock",
        &[
            ("renesas_usb_fw.mem".into(), fw.clone()),
            ("../evil".into(), vec![1]),
        ],
    )
    .unwrap();
    assert_eq!(r.firmware.len(), 1, "a name that climbs out is not kept");
    assert_eq!(
        l.firmware_for(&r).unwrap(),
        [("renesas_usb_fw.mem".to_string(), fw.clone())]
    );
    // Another board of the same box never borrows it (docs/firmware-policy.md).
    let other = l.touch(&board("99998888", None), CM4, None).unwrap();
    assert!(l.firmware_for(&other).unwrap().is_empty());
    std::fs::write(
        l.board_dir(&r.board_key)
            .join("firmware/renesas_usb_fw.mem"),
        b"bad",
    )
    .unwrap();
    let mine = l.firmware_for(&r).unwrap();
    assert!(mine.is_empty(), "a damaged file is never used");
}

#[test]
fn a_boards_firmware_is_its_own_and_a_file_at_the_top_of_the_library_is_never_read() {
    let (_d, l) = lib();
    let a = board("7c3e91d2", None);
    let mut ra = l.touch(&a, CM4, None).unwrap();
    let fa = synth::synthetic_firmware();
    l.keep_firmware(
        &mut ra,
        "20261212T201500-stock",
        &[("renesas_usb_fw.mem".into(), fa.clone())],
    )
    .unwrap();
    // A second board of the same box, with no firmware of its own.
    let mut rb = l.touch(&board("99998888", None), CM4, None).unwrap();
    assert_eq!(
        l.firmware_for(&ra).unwrap(),
        [("renesas_usb_fw.mem".to_string(), fa.clone())]
    );
    assert!(
        l.firmware_for(&rb).unwrap().is_empty(),
        "never another board's file"
    );
    // A file at the top of the library (an older layout, or put there by hand) is ignored.
    let top = l.root().join("firmware");
    std::fs::create_dir_all(&top).unwrap();
    std::fs::write(top.join("renesas_usb_fw.mem"), &fa).unwrap();
    assert!(
        l.firmware_for(&rb).unwrap().is_empty(),
        "a shared top-level file is never used"
    );
    // Its own file, once it has one, is what it gets.
    let mut other = fa.clone();
    other.push(1);
    l.keep_firmware(
        &mut rb,
        "20261220T101500-stock",
        &[("renesas_usb_fw.mem".into(), other.clone())],
    )
    .unwrap();
    assert_eq!(l.firmware_for(&rb).unwrap()[0].1, other);
    assert_eq!(l.firmware_for(&ra).unwrap()[0].1, fa);
}

#[test]
fn the_token_lasts_thirty_minutes_and_ties_the_disk() {
    let d = tempfile::tempdir().unwrap();
    let disk = crate::hostdisk::DiskInfo {
        id: "/dev/x".into(),
        model: "RPi-MSD".into(),
        serial: "".into(),
        size_bytes: 8 << 20,
        bus: crate::hostdisk::Bus::Usb,
        removable: true,
        internal: false,
        system: false,
        read_only: false,
        mounts: vec![],
        layout_risk: None,
        builtin_slot: false,
    };
    let mut t = token::Token::new(CM4, board("7c3e91d2", None), vec!["k".into()], disk.clone());
    t.save(d.path()).unwrap();
    let back = token::Token::load(d.path(), &t.token).unwrap();
    assert_eq!(back.board.key(), "cm4:serial:7c3e91d2");
    back.check_disk(std::slice::from_ref(&disk)).unwrap();
    let mut changed = disk.clone();
    changed.size_bytes += 512;
    assert_eq!(
        back.check_disk(&[changed]).unwrap_err().code(),
        "board_changed"
    );
    assert_eq!(back.check_disk(&[]).unwrap_err().code(), "board_changed");
    // 31 minutes later.
    t.made_unix -= 31 * 60;
    t.save(d.path()).unwrap_or(());
    std::fs::write(
        d.path()
            .join("identified")
            .join(format!("{}.json", t.token)),
        serde_json::to_vec(&t).unwrap(),
    )
    .unwrap();
    assert_eq!(
        token::Token::load(d.path(), &t.token).unwrap_err().code(),
        "board_changed"
    );
    assert!(token::Token::load(d.path(), "../../x").is_err());
    let _ = Class::Stock;
}
