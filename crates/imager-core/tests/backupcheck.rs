//! A backup must look like the box's stock system before a flash may rely on it, and the
//! firmware is read out of it. Everything runs on small SYNTHETIC images generated here.

use sha2::{Digest, Sha256};
use skyctl_imager_core::backupcheck::{self, Inspection};
use skyctl_imager_core::boxdef::{self, BoxDef};
use skyctl_imager_core::ext4::Ext4;
use skyctl_imager_core::fat::Fat32;
use skyctl_imager_core::image::{Cached, MemImage, ReadAt};
use skyctl_imager_core::synth::{self, Ext4Build, ExtMap, Stock};
use skyctl_imager_core::{gpt, parttab, seed, wholedisk};

fn cm4() -> &'static BoxDef {
    boxdef::find("asiair-plus-cm4").unwrap()
}

fn inspect(img: &[u8]) -> Inspection {
    backupcheck::inspect(&mut MemImage(img), cm4()).unwrap()
}

fn check<'a>(i: &'a Inspection, id: &str) -> &'a backupcheck::Check {
    i.checks
        .iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("no check {id}: {:?}", i.checks))
}

fn never() -> bool {
    false
}

// ------------------------------------------------------------------------------ the readers

#[test]
fn ext4_reads_a_file_by_extents_a_deep_extent_tree_and_the_old_block_map() {
    let big: Vec<u8> = (0..60_000u32).map(|i| (i * 7 % 251) as u8).collect();
    for map in [ExtMap::Extents, ExtMap::ExtentsIndexed, ExtMap::BlockMap] {
        let img = synth::ext4(
            2 << 20,
            &Ext4Build {
                label: "ROOTFS".into(),
                files: vec![
                    ("/lib/firmware/a.bin".into(), big.clone()),
                    ("/lib/firmware/empty".into(), vec![]),
                    ("/x".into(), b"hi".to_vec()),
                ],
                symlinks: vec![],
                map,
            },
        );
        let mut r = MemImage(&img);
        let fs = Ext4::open(&mut r, 0).unwrap();
        assert_eq!(fs.label(), "ROOTFS");
        let n = fs.lookup(&mut r, "/lib/firmware/a.bin").unwrap().unwrap();
        assert!(n.is_file() && n.size == 60_000);
        assert_eq!(
            fs.read_data(&mut r, &n, 1 << 20).unwrap(),
            big,
            "{}",
            map as u8
        );
        assert!(
            fs.lookup(&mut r, "/lib/firmware")
                .unwrap()
                .unwrap()
                .is_dir()
        );
        let e = fs.lookup(&mut r, "/lib/firmware/empty").unwrap().unwrap();
        assert_eq!(fs.read_data(&mut r, &e, 10).unwrap(), b"");
        assert!(fs.lookup(&mut r, "/lib/firmware/nope").unwrap().is_none());
        assert!(
            fs.lookup(&mut r, "/x/y").unwrap().is_none(),
            "a file is not a directory"
        );
        // A file larger than the allowance is refused, not read.
        let n = fs.lookup(&mut r, "/lib/firmware/a.bin").unwrap().unwrap();
        assert!(fs.read_data(&mut r, &n, 1000).is_err());
    }
}

#[test]
fn ext4_follows_symbolic_links_fast_and_slow_and_stops_at_loops() {
    let long_target = format!("/{}/target.bin", "d".repeat(70));
    let img = synth::ext4(
        2 << 20,
        &Ext4Build {
            label: String::new(),
            files: vec![
                ("/usr/lib/firmware/f.bin".into(), b"payload".to_vec()),
                (long_target.clone(), b"far".to_vec()),
            ],
            symlinks: vec![
                ("/lib".into(), "usr/lib".into()),
                ("/abs".into(), "/usr/lib/firmware".into()),
                ("/slow".into(), long_target.clone()),
                ("/loop-a".into(), "/loop-b".into()),
                ("/loop-b".into(), "/loop-a".into()),
            ],
            map: ExtMap::Extents,
        },
    );
    let mut r = MemImage(&img);
    let fs = Ext4::open(&mut r, 0).unwrap();
    for p in [
        "/lib/firmware/f.bin",
        "/abs/f.bin",
        "/lib/../lib/firmware/f.bin",
    ] {
        let n = fs
            .lookup(&mut r, p)
            .unwrap()
            .unwrap_or_else(|| panic!("{p}"));
        assert_eq!(fs.read_data(&mut r, &n, 100).unwrap(), b"payload", "{p}");
    }
    let n = fs.lookup(&mut r, "/slow").unwrap().unwrap();
    assert_eq!(fs.read_data(&mut r, &n, 100).unwrap(), b"far");
    assert!(fs.lookup(&mut r, "/loop-a").is_err());
}

#[test]
fn ext4_refuses_what_is_not_ext4_and_reads_a_partition_at_an_offset() {
    let mut r = MemImage(&[0u8; 8192]);
    assert!(Ext4::open(&mut r, 0).is_err());
    let vol = synth::ext4(
        1 << 20,
        &Ext4Build {
            label: "X".into(),
            files: vec![("/a".into(), b"abc".to_vec())],
            symlinks: vec![],
            map: ExtMap::Extents,
        },
    );
    let mut disk = vec![0u8; 3 << 20];
    disk[1 << 20..2 << 20].copy_from_slice(&vol);
    let mut r = MemImage(&disk);
    let fs = Ext4::open(&mut r, 1 << 20).unwrap();
    let n = fs.lookup(&mut r, "/a").unwrap().unwrap();
    assert_eq!(fs.read_data(&mut r, &n, 10).unwrap(), b"abc");
}

#[test]
fn fat32_lists_its_root_with_long_names_and_a_label() {
    let img = synth::fat32(
        1 << 20,
        "BOOT",
        &[
            ("config.txt", b"a"),
            ("A long file name.txt", &[7u8; 9000]),
            ("start4.elf", b"b"),
            ("empty", b""),
        ],
    );
    let mut r = MemImage(&img);
    let fs = Fat32::open(&mut r, 0).unwrap();
    assert_eq!(fs.label(), "BOOT");
    let names: Vec<String> = fs
        .list_root(&mut r)
        .unwrap()
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert_eq!(
        names,
        ["CONFIG.TXT", "A long file name.txt", "START4.ELF", "EMPTY"]
    );
    assert!(Fat32::open(&mut MemImage(&[0u8; 4096]), 0).is_err());
}

#[test]
fn a_cache_serves_the_same_bytes_and_refuses_reads_past_the_end() {
    let data: Vec<u8> = (0..20_000u32).map(|i| (i % 253) as u8).collect();
    let mut c = Cached::new(MemImage(&data));
    let mut b = vec![0u8; 9000];
    c.read_at(3000, &mut b).unwrap();
    assert_eq!(b, &data[3000..12000]);
    c.read_at(19_000, &mut b[..1000]).unwrap();
    assert!(c.read_at(19_500, &mut b[..1000]).is_err());
}

// --------------------------------------------------------------------------- partition tables

#[test]
fn the_stock_shape_parses_as_an_mbr_with_an_extended_partition() {
    let img = synth::stock_cm4(&Stock::default());
    let t = parttab::read(&mut MemImage(&img)).unwrap();
    assert_eq!(t.kind, parttab::TableKind::Mbr);
    let v: Vec<(u32, bool, u64, u64)> = t
        .parts
        .iter()
        .map(|p| (p.number, p.container, p.first_lba, p.sectors))
        .collect();
    assert_eq!(
        v,
        [
            (1, false, 2048, 1024),
            (2, false, 3072, 4096),
            (3, false, 7168, 1024),
            (4, true, 8192, 8192),
            (5, false, 10240, 2048),
            (6, false, 14336, 2048)
        ]
    );
    assert!(t.parts[4].logical && t.parts[3].kind == "0x05" && t.parts[0].kind == "0x0c");
    assert!(parttab::read(&mut MemImage(&vec![0u8; 8192])).is_err());
}

// --------------------------------------------------------------------- the expectations hold

#[test]
fn a_stock_shaped_backup_meets_every_expectation_and_gives_up_its_firmware() {
    let img = synth::stock_cm4(&Stock::default());
    let i = inspect(&img);
    assert!(i.ok(), "{:?}", i.failures());
    assert_eq!(i.table, "mbr");
    let fs: Vec<(&str, &str, Option<&str>)> = i
        .partitions
        .iter()
        .map(|p| (p.filesystem.as_str(), p.label.as_str(), p.role))
        .collect();
    assert_eq!(
        fs,
        [
            ("fat32", "BOOT", Some("boot")),
            ("ext4", "ROOTFS", Some("root")),
            ("ext4", "PI", None),
            ("extended", "", None),
            ("fat32", "ASIAIR", None),
            ("swap", "", None)
        ]
    );
    let fw = synth::synthetic_firmware();
    assert_eq!(i.firmware.len(), 1);
    let f = &i.firmware[0];
    assert!(
        f.found && f.size == 13_012 && f.sha256 == hex::encode(Sha256::digest(&fw)),
        "{f:?}"
    );
    assert_eq!(i.firmware_files, [("renesas_usb_fw.mem".to_string(), fw)]);
    // The report carries no file content.
    let json = serde_json::to_string(&i).unwrap();
    assert!(!json.contains("firmware_files") && !json.contains("dtparam"));
}

#[test]
fn a_different_layout_of_the_same_kind_of_system_passes() {
    // /lib is a link into /usr/lib, as on a newer Debian; the old block map.
    for stock in [
        Stock {
            lib_is_link: true,
            ..Stock::default()
        },
        Stock {
            map: ExtMap::BlockMap,
            ..Stock::default()
        },
        Stock {
            map: ExtMap::ExtentsIndexed,
            ..Stock::default()
        },
    ] {
        let i = inspect(&synth::stock_cm4(&stock));
        assert!(i.ok(), "{:?}", i.failures());
        assert!(i.firmware[0].found);
    }
    // A GPT disk with the same three first partitions.
    let mut img = synth::stock_cm4(&Stock::default());
    let table = gpt::build(
        [9; 16],
        (img.len() / 512) as u64,
        &[
            ("boot", 2048, 1024),
            ("rootfs", 3072, 4096),
            ("home", 7168, 1024),
        ],
    );
    img[..table.len()].copy_from_slice(&table);
    let i = inspect(&img);
    assert!(i.ok(), "{:?}", i.failures());
    assert_eq!(i.table, "gpt");
}

#[test]
fn a_missing_firmware_is_said_and_is_not_a_failure() {
    let i = inspect(&synth::stock_cm4(&Stock {
        firmware: None,
        ..Stock::default()
    }));
    assert!(i.ok());
    assert!(
        !i.firmware[0].found
            && i.firmware[0].note.contains("not in the backup")
            && i.firmware_files.is_empty()
    );
}

// ---------------------------------------------------------------------- and when they do not

#[test]
fn each_expectation_fails_on_its_own() {
    let good = synth::stock_cm4(&Stock::default());
    let only = |i: &Inspection, id: &str| {
        let bad: Vec<&str> = i.checks.iter().filter(|c| !c.ok).map(|c| c.id).collect();
        assert!(bad.contains(&id), "expected {id} to fail, failed: {bad:?}");
        assert!(i.require().unwrap_err().code() == "backup_unexpected");
    };

    // No partition table.
    let mut img = good.clone();
    img[510] = 0;
    only(&inspect(&img), "partition_table");

    // A partition that ends past the disk.
    let mut img = good.clone();
    img[446 + 16 + 12..446 + 16 + 16].copy_from_slice(&900_000u32.to_le_bytes());
    let i = inspect(&img);
    only(&i, "partitions_in_disk");
    assert!(i.partitions.len() >= 4, "still describes what it can");

    // Two partitions on top of each other.
    let mut img = good.clone();
    img[446 + 2 * 16 + 8..446 + 2 * 16 + 12].copy_from_slice(&3500u32.to_le_bytes());
    only(&inspect(&img), "partitions_no_overlap");

    // The boot partition lacks start4.elf; or config.txt.
    for (gone, name) in [("start4.elf", "START4  ELF"), ("config.txt", "CONFIG  TXT")] {
        let mut img = good.clone();
        let at = img.windows(11).position(|w| w == name.as_bytes()).unwrap();
        img[at] = b'X';
        let i = inspect(&img);
        only(&i, "boot_partition");
        assert!(
            check(&i, "boot_partition").detail.contains(gone),
            "{}",
            check(&i, "boot_partition").detail
        );
    }

    // The root has no /lib/firmware.
    let img = synth::stock_cm4(&Stock {
        firmware: None,
        ..Stock::default()
    });
    let mut broken = img.clone();
    let at = broken[3072 * 512..7168 * 512]
        .windows(8)
        .position(|w| w == b"firmware")
        .unwrap()
        + 3072 * 512;
    broken[at] = b'F';
    let i = inspect(&broken);
    only(&i, "root_partition");
    assert!(check(&i, "root_partition").detail.contains("/lib/firmware"));

    // Not ext: wipe the root's superblock.
    let mut img = good.clone();
    img[3072 * 512 + 1024 + 56] = 0;
    only(&inspect(&img), "root_partition");

    // A partition that starts blank: zeros, and 0xFF.
    for fill in [0u8, 0xFF] {
        let mut img = good.clone();
        img[7168 * 512..7168 * 512 + 4096].fill(fill);
        let i = inspect(&img);
        only(&i, "not_blank");
        assert!(check(&i, "not_blank").detail.contains("partition 3"));
    }
    // The whole disk blank.
    only(&inspect(&vec![0u8; good.len()]), "partition_table");
    let mut img = vec![0xFFu8; good.len()];
    img[510] = 0x55;
    img[511] = 0xAA;
    only(&inspect(&img), "partitions_in_disk");
}

#[test]
fn the_rules_are_the_boxs_data_and_a_changed_rule_changes_the_verdict() {
    let img = synth::stock_cm4(&Stock::default());
    let mut b = cm4().clone();
    b.backup_expect.as_mut().unwrap().partition_tables = vec!["gpt".into()];
    let i = backupcheck::inspect(&mut MemImage(&img), &b).unwrap();
    assert!(
        !check(&i, "partition_table").ok && check(&i, "partition_table").detail.contains("MBR")
    );
    let mut b = cm4().clone();
    b.backup_expect.as_mut().unwrap().min_partitions = 7;
    assert!(!backupcheck::inspect(&mut MemImage(&img), &b).unwrap().ok());
    let mut b = cm4().clone();
    b.backup_expect
        .as_mut()
        .unwrap()
        .boot
        .files
        .push("kernel8.img".into());
    assert!(!backupcheck::inspect(&mut MemImage(&img), &b).unwrap().ok());
    // A box without expectations has nothing to check.
    assert!(
        backupcheck::inspect(&mut MemImage(&img), boxdef::find("raspberry-pi").unwrap()).is_err()
    );
}

// ---------------------------------------------------------------- the backup folder, as a proof

#[test]
fn a_backup_folder_is_a_proof_only_when_checksummed_and_stock_shaped() {
    let dir = tempfile::tempdir().unwrap();
    let good = synth::stock_cm4(&Stock::default());
    let folder = dir.path().join("good");
    let rec = synth::write_backup(&folder, "asiair-plus-cm4", &good);
    let (proof, ins) = wholedisk::backup_proof_inspected(&folder, cm4(), &never, |_| {}).unwrap();
    let ins = ins.unwrap();
    assert_eq!(proof.identity(), rec.identity);
    assert_eq!(ins.checks[0].id, "checksums");
    assert!(ins.ok() && ins.firmware[0].found);

    // Not stock-shaped: valid checksums, refused with the stable code and the reason.
    let folder = dir.path().join("junk");
    synth::write_backup(&folder, "asiair-plus-cm4", &vec![0xABu8; synth::DISK_BYTES]);
    let e = wholedisk::backup_proof(&folder, cm4(), &never, |_| {}).unwrap_err();
    assert_eq!(e.code(), "backup_unexpected", "{e}");
    assert!(e.to_string().contains("partition_table"));

    // Damaged: the existing check, before the shape is looked at.
    let folder = dir.path().join("damaged");
    synth::write_backup(&folder, "asiair-plus-cm4", &good);
    let mut rec = wholedisk::read_backup_record(&folder).unwrap();
    rec.uncompressed_size -= 512;
    std::fs::write(
        folder.join("backup.json"),
        serde_json::to_vec(&rec).unwrap(),
    )
    .unwrap();
    assert_eq!(
        wholedisk::backup_proof(&folder, cm4(), &never, |_| {})
            .unwrap_err()
            .code(),
        "image_bad"
    );
    let folder = dir.path().join("badhash");
    let mut rec = synth::write_backup(&folder, "asiair-plus-cm4", &good);
    rec.uncompressed_sha256 = "0".repeat(64);
    std::fs::write(
        folder.join("backup.json"),
        serde_json::to_vec(&rec).unwrap(),
    )
    .unwrap();
    assert_eq!(
        wholedisk::backup_proof(&folder, cm4(), &never, |_| {})
            .unwrap_err()
            .code(),
        "image_bad"
    );
}

// --------------------------------------------------------------------- the seed's new content

fn settings() -> seed::Settings {
    seed::Settings {
        system: "base".into(),
        wifi_name: "Obs".into(),
        wifi_password: "longenough1".into(),
        country: "US".into(),
        hostname: "night".into(),
        user_name: "ann".into(),
        user_password: "longenough1".into(),
        ..Default::default()
    }
}

#[test]
fn the_cm4_seed_defaults_to_the_external_antenna_and_carries_the_firmware() {
    let fw = vec![(
        "renesas_usb_fw.mem".to_string(),
        synth::synthetic_firmware(),
    )];
    let raw = seed::build_disk(cm4(), &settings(), &fw).unwrap();
    let (json, files) = seed::parse_json(&raw).unwrap();
    assert_eq!(json["boot"]["antenna"], "external");
    assert_eq!(files, ["firmware/renesas_usb_fw.mem"]);
    // The person's choice wins; a wrong one is refused.
    let mut s = settings();
    s.antenna = "internal".into();
    assert_eq!(
        seed::parse_json(&seed::build_disk(cm4(), &s, &[]).unwrap())
            .unwrap()
            .0["boot"]["antenna"],
        "internal"
    );
    s.antenna = "satellite".into();
    assert_eq!(
        seed::build_disk(cm4(), &s, &[]).unwrap_err().code(),
        "settings"
    );
    // A box without the choice writes no `boot` and refuses one.
    let pi = boxdef::find("raspberry-pi").unwrap();
    assert!(
        seed::parse_json(&seed::build_disk(pi, &settings(), &[]).unwrap())
            .unwrap()
            .0
            .get("boot")
            .is_none()
    );
    let mut s = settings();
    s.antenna = "external".into();
    assert!(seed::build_disk(pi, &s, &[]).is_err());
    // A firmware name that is a path is refused.
    assert!(seed::build_disk(cm4(), &settings(), &[("../x".to_string(), vec![1])]).is_err());
}

// ------------------------------------------------------------------- the explicit override

fn ov(understood: bool, id: Option<&str>) -> wholedisk::UnexpectedOverride {
    wholedisk::UnexpectedOverride {
        understood,
        confirm_id: id.map(|s| s.to_string()),
        wrong_box: false,
    }
}

fn id_in(e: &skyctl_imager_core::Error) -> String {
    let m = e.to_string();
    let at = m.find("--confirm-unexpected ").expect(&m) + "--confirm-unexpected ".len();
    m[at..at + 8].to_string()
}

#[test]
fn only_the_looks_like_stock_checks_can_be_overridden_and_only_with_both_flags_and_the_right_id() {
    let dir = tempfile::tempdir().unwrap();
    let mut img = synth::stock_cm4(&Stock::default());
    img[7168 * 512..7168 * 512 + 4096].fill(0); // partition 3 starts blank: overridable
    let folder = dir.path().join("blank3");
    let rec = synth::write_backup(&folder, "asiair-plus-cm4", &img);
    let want = wholedisk::confirm_id(&rec);
    assert_eq!(want, "00000000");
    let go = |o: Option<&wholedisk::UnexpectedOverride>| {
        wholedisk::backup_proof_with(&folder, cm4(), o, &never, |_| {})
    };

    // The refusal prints the id; nothing alone works; a wrong id does not.
    let e = go(None).err().unwrap();
    assert_eq!(e.code(), "backup_unexpected");
    assert_eq!(id_in(&e), want);
    for o in [
        ov(true, None),
        ov(false, Some(&want)),
        ov(true, Some("deadbeef")),
        ov(true, Some("")),
    ] {
        assert_eq!(
            go(Some(&o)).err().unwrap().code(),
            "backup_unexpected",
            "{:?}",
            o
        );
    }
    // Both, with the id (case and spaces do not matter): the proof, and the reasons.
    let r = go(Some(&ov(true, Some(" 00000000 ")))).unwrap();
    assert_eq!(r.overridden.len(), 1);
    assert!(r.overridden[0].starts_with("not_blank") && r.overridden[0].contains("partition 3"));
    assert_eq!(r.proof.identity(), rec.identity);
    // It is recorded in the backup's sidecar and its flash log.
    wholedisk::record_override(&folder, &r.overridden, "/dev/sim").unwrap();
    let again = wholedisk::read_backup_record(&folder).unwrap();
    assert_eq!(again.overrides.len(), 1);
    assert!(again.overrides[0].failed_checks[0].starts_with("not_blank"));
    let log = std::fs::read_to_string(folder.join("flash.log")).unwrap();
    assert!(log.contains("overridden by the person") && log.contains("not_blank"));
    // The checksums still hold after the sidecar changed.
    assert!(wholedisk::verify_backup(&folder, &never, |_| {}).is_ok());

    // The boot expectation is overridable too.
    let mut img = synth::stock_cm4(&Stock::default());
    let at = img.windows(11).position(|w| w == b"START4  ELF").unwrap();
    img[at] = b'X';
    let folder = dir.path().join("noelf");
    synth::write_backup(&folder, "asiair-plus-cm4", &img);
    assert!(
        wholedisk::backup_proof_with(
            &folder,
            cm4(),
            Some(&ov(true, Some("00000000"))),
            &never,
            |_| {}
        )
        .unwrap()
        .overridden[0]
            .starts_with("boot_partition")
    );
}

#[test]
fn what_makes_the_backup_unusable_is_never_overridable() {
    let dir = tempfile::tempdir().unwrap();
    let flags = ov(true, Some("00000000"));
    let all =
        |f: &std::path::Path| wholedisk::backup_proof_with(f, cm4(), Some(&flags), &never, |_| {});

    // No sane partition table, or a partition outside the disk.
    for (name, edit) in [
        ("notable", (510usize, 0u8)),
        ("outside", (446 + 16 + 15, 0x7F)),
    ] {
        let mut img = synth::stock_cm4(&Stock::default());
        img[edit.0] = edit.1;
        let f = dir.path().join(name);
        synth::write_backup(&f, "asiair-plus-cm4", &img);
        let e = all(&f).err().unwrap();
        assert_eq!(e.code(), "backup_unexpected", "{name}");
        assert!(
            e.to_string().contains("can never be overridden"),
            "{name}: {e}"
        );
    }
    // A checksum or size that does not match; a backup of another box.
    let good = synth::stock_cm4(&Stock::default());
    let f = dir.path().join("badsize");
    let mut rec = synth::write_backup(&f, "asiair-plus-cm4", &good);
    rec.uncompressed_size -= 512;
    std::fs::write(f.join("backup.json"), serde_json::to_vec(&rec).unwrap()).unwrap();
    assert_eq!(all(&f).err().unwrap().code(), "image_bad");
    let f = dir.path().join("badhash");
    let mut rec = synth::write_backup(&f, "asiair-plus-cm4", &good);
    rec.uncompressed_sha256 = "1".repeat(64);
    std::fs::write(f.join("backup.json"), serde_json::to_vec(&rec).unwrap()).unwrap();
    assert_eq!(all(&f).err().unwrap().code(), "image_bad");
    // An unreadable backup (the compressed file cut short).
    let f = dir.path().join("cut");
    synth::write_backup(&f, "asiair-plus-cm4", &good);
    let z = std::fs::read(f.join("backup.img.zst")).unwrap();
    std::fs::write(f.join("backup.img.zst"), &z[..z.len() / 2]).unwrap();
    assert_eq!(all(&f).err().unwrap().code(), "image_bad");
    let f = dir.path().join("other");
    synth::write_backup(&f, "raspberry-pi", &good);
    assert_eq!(all(&f).err().unwrap().code(), "backup_required");
}
