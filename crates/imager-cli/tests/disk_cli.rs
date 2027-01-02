//! The whole-disk commands, driven as a program against simulated disks (`--sim-disks`): every
//! disk is a file. Nothing here touches a real disk.

use serde_json::{Value, json};
use skyctl_imager_core::diskbundle;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const MIB: u64 = 1 << 20;

struct Run {
    code: i32,
    events: Vec<Value>,
}

impl Run {
    fn last(&self) -> &Value {
        self.events.last().expect("an event")
    }
    fn of(&self, kind: &str) -> Vec<&Value> {
        self.events.iter().filter(|e| e["event"] == kind).collect()
    }
}

fn run(args: &[&str]) -> Run {
    // A state folder of its own for every run: what one run wrote must not explain a disk to another test.
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let state = std::env::temp_dir().join(format!(
        "skyctl-imager-tests-state-{}-{}",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    run_state(&state, args)
}

fn run_state(state: &Path, args: &[&str]) -> Run {
    let o = Command::new(env!("CARGO_BIN_EXE_skyctl-imager"))
        .env("SKYCTL_IMAGER_EXPERT_BOXES", "1")
        .arg("--json")
        .args(args)
        .env(
            "SKYCTL_IMAGER_HOME",
            std::env::temp_dir().join("skyctl-imager-tests-unused"),
        )
        .env("SKYCTL_IMAGER_STATE", state)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let events = String::from_utf8(o.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap_or_else(|e| panic!("not JSON: {l}: {e}")))
        .collect();
    Run {
        code: o.status.code().unwrap(),
        events,
    }
}

fn bundle(dir: &Path, box_id: &str, method: &str, backup: bool) -> PathBuf {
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
    d
}

struct Fixture {
    dir: tempfile::TempDir,
    spec: PathBuf,
}

/// Disks: a card, the system disk, and (for the CM4) a gadget that appears after the rpiboot step
/// and one that is already there.
fn fixture(extra: Vec<Value>) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let mut disks = vec![
        json!({"id":"/dev/sim-card","path":"card.img","size_bytes": 8*MIB,"model":"Generic card reader","bus":"usb","removable":true}),
        json!({"id":"/dev/sim-system","path":"system.img","size_bytes": 8*MIB,"model":"Internal SSD","bus":"nvme","removable":false,"internal":true,"system":true,
               "mounts":[{"volume":"/dev/sim-system-1","mount_point":"/"}]}),
    ];
    disks.extend(extra);
    for d in &disks {
        let size = d["size_bytes"].as_u64().unwrap();
        // The module's eMMC is a synthetic disk shaped like the stock system (a backup of it is checked
        // against the box's expectations); every other disk is filler.
        let content = if d["model"].as_str().unwrap().contains("RPi-MSD") {
            skyctl_imager_core::synth::stock_cm4(&Default::default())
        } else {
            vec![0xABu8; size as usize]
        };
        std::fs::write(dir.path().join(d["path"].as_str().unwrap()), content).unwrap();
    }
    let spec = dir.path().join("spec.json");
    std::fs::write(
        &spec,
        serde_json::to_vec(&json!({"size_bounds":[6*MIB, 64*MIB],"disks":disks})).unwrap(),
    )
    .unwrap();
    Fixture { dir, spec }
}

fn gadget(id: &str, path: &str, hidden: bool) -> Value {
    json!({"id":id,"path":path,"size_bytes": 8*MIB,"model":"Linux RPi-MSD- 0001","bus":"usb","removable":true,"appears_after_rpiboot":hidden})
}

fn read(dir: &Path, name: &str) -> Vec<u8> {
    std::fs::read(dir.join(name)).unwrap()
}

#[test]
fn disks_says_why_each_disk_is_or_is_not_eligible() {
    let f = fixture(vec![]);
    let r = run(&[
        "--box",
        "raspberry-pi",
        "--sim-disks",
        f.spec.to_str().unwrap(),
        "disks",
    ]);
    assert_eq!(r.code, 0);
    let disks = r.last()["disks"].as_array().unwrap();
    let card = disks.iter().find(|d| d["id"] == "/dev/sim-card").unwrap();
    assert_eq!(card["eligible"], true);
    let sys = disks.iter().find(|d| d["id"] == "/dev/sim-system").unwrap();
    assert_eq!(sys["eligible"], false);
    let codes: Vec<&str> = sys["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["code"].as_str().unwrap())
        .collect();
    assert!(
        codes.contains(&"system_disk")
            && codes.contains(&"system_mount")
            && codes.contains(&"internal"),
        "{codes:?}"
    );
    assert!(
        r.of("warning")
            .iter()
            .any(|w| w["message"].as_str().unwrap().contains("simulated"))
    );
}

#[test]
fn a_card_is_flashed_only_with_the_acknowledgement_and_an_exact_disk() {
    let f = fixture(vec![]);
    let b = bundle(f.dir.path(), "raspberry-pi", "block-device", false);
    let spec = f.spec.to_str().unwrap();
    let bs = b.to_str().unwrap();
    let before = read(f.dir.path(), "card.img");

    let r = run(&[
        "--box",
        "raspberry-pi",
        "--sim-disks",
        spec,
        "plan",
        bs,
        "--offline",
    ]);
    assert_eq!(
        (r.code, r.last()["checksums_ok"].as_bool()),
        (0, Some(true))
    );
    let r = run(&["--box", "raspberry-pi", "--sim-disks", spec, "verify", bs]);
    assert_eq!(
        (r.code, r.last()["kind"].as_str()),
        (0, Some("disk_bundle"))
    );

    // No acknowledgement.
    let r = run(&[
        "--box",
        "raspberry-pi",
        "--sim-disks",
        spec,
        "flash",
        bs,
        "--disk",
        "/dev/sim-card",
    ]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (2, Some("ack_required"))
    );
    assert_eq!(
        r.of("ack_required")[0]["flag"],
        "--i-understand-disk-erased"
    );
    // No --disk: there is no default.
    let r = run(&[
        "--box",
        "raspberry-pi",
        "--sim-disks",
        spec,
        "flash",
        bs,
        "--i-understand-disk-erased",
    ]);
    assert_eq!((r.code, r.last()["code"].as_str()), (1, Some("refused")));
    // Not exactly the id.
    let r = run(&[
        "--box",
        "raspberry-pi",
        "--sim-disks",
        spec,
        "flash",
        bs,
        "--i-understand-disk-erased",
        "--disk",
        "sim-card",
    ]);
    assert_eq!((r.code, r.last()["code"].as_str()), (3, Some("no_disk")));
    // The system disk.
    let r = run(&[
        "--box",
        "raspberry-pi",
        "--sim-disks",
        spec,
        "flash",
        bs,
        "--i-understand-disk-erased",
        "--disk",
        "/dev/sim-system",
    ]);
    assert_eq!((r.code, r.last()["code"].as_str()), (1, Some("refused")));
    assert_eq!(read(f.dir.path(), "card.img"), before);
    assert_eq!(
        read(f.dir.path(), "system.img"),
        vec![0xABu8; 8 * MIB as usize]
    );

    // A dry run writes nothing.
    let r = run(&[
        "--box",
        "raspberry-pi",
        "--sim-disks",
        spec,
        "flash",
        bs,
        "--dry-run",
        "--disk",
        "/dev/sim-card",
    ]);
    assert_eq!((r.code, r.last()["dry_run"].as_bool()), (0, Some(true)));
    assert_eq!(read(f.dir.path(), "card.img"), before);

    // The real thing, with settings for the seed.
    let settings = f.dir.path().join("settings.json");
    std::fs::write(
        &settings,
        br#"{"system":"base","wifi_name":"Obs","wifi_password":"hunter2hunter2","country":"US","hostname":"night","user_name":"ann","user_password":"longenough1","ssh_key":""}"#,
    )
    .unwrap();
    let r = run(&[
        "--box",
        "raspberry-pi",
        "--sim-disks",
        spec,
        "flash",
        bs,
        "--i-understand-disk-erased",
        "--disk",
        "/dev/sim-card",
        "--settings",
        settings.to_str().unwrap(),
    ]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(r.last()["read_back_bytes"], 5 * MIB);
    assert!(r.last()["seed_bytes"].as_u64().unwrap() >= 512);
    assert!(
        r.of("progress").iter().any(|p| p["phase"] == "write")
            && r.of("progress").iter().any(|p| p["phase"] == "read_back")
    );
    let after = read(f.dir.path(), "card.img");
    assert_eq!(
        &after[3 * MIB as usize..3 * MIB as usize + 16],
        b"NIGHTBASE-SEED\0\0"
    );
    let (seed_json, _) =
        skyctl_imager_core::seed::parse_json(&after[3 * MIB as usize..7 * MIB as usize / 2])
            .unwrap();
    assert_eq!(
        seed_json["login"]["password_hash"]
            .as_str()
            .map(|h| h.starts_with("$6$")),
        Some(true)
    );
    assert!(
        !String::from_utf8_lossy(&after).contains("longenough1"),
        "no plain password reaches the disk"
    );
    assert!(after[7 * MIB as usize..].iter().all(|b| *b == 0));
    assert_eq!(
        read(f.dir.path(), "system.img"),
        vec![0xABu8; 8 * MIB as usize]
    );

    // A home Wi-Fi network for an image that does not list `wifi_networks` (this bundle lists nothing):
    // the person is told, and neither the network nor its password reaches the disk.
    std::fs::write(
        &settings,
        br#"{"system":"base","wifi_name":"Obs","wifi_password":"hunter2hunter2","home_wifi_name":"Casa","home_wifi_password":"home-wifi-key-1","country":"US","hostname":"night","user_name":"ann","user_password":"longenough1"}"#,
    )
    .unwrap();
    let r = run(&[
        "--box",
        "raspberry-pi",
        "--sim-disks",
        spec,
        "flash",
        bs,
        "--i-understand-disk-erased",
        "--disk",
        "/dev/sim-card",
        "--settings",
        settings.to_str().unwrap(),
    ]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert!(
        r.of("warning")
            .iter()
            .any(|w| w["code"] == "home_wifi_unsupported"),
        "{:?}",
        r.events
    );
    let after = read(f.dir.path(), "card.img");
    let text = String::from_utf8_lossy(&after);
    assert!(!text.contains("home-wifi-key-1") && !text.contains("Casa"));
}

#[test]
fn the_cm4_needs_its_backup_first_and_the_gadget_to_appear_after_the_step() {
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let spec = f.spec.to_str().unwrap();
    let bs = b.to_str().unwrap();
    let stock = read(f.dir.path(), "emmc.img");
    let base = [
        "--box",
        "asiair-plus-cm4",
        "--sim-disks",
        spec,
        "--wait",
        "3",
    ];
    let with = |more: &[&str]| run(&[&base[..], more].concat());

    // The gadget is not even listed before the rpiboot step; with it, it is.
    let r = with(&["disks"]);
    assert!(
        r.last()["disks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d["id"] != "/dev/sim-emmc")
    );
    let r = with(&["disks", "--rpiboot"]);
    assert!(r.of("prompt").iter().any(|p| p["code"] == "short_nrpiboot"));
    let g = r.last()["disks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == "/dev/sim-emmc")
        .cloned()
        .unwrap();
    assert_eq!(g["eligible"], true);

    // No backup: refused at once, before any hardware step, with exit code 2.
    let r = with(&["flash", bs, "--i-understand-disk-erased"]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (2, Some("backup_required"))
    );
    assert!(
        r.of("prompt").is_empty(),
        "refused before asking for the case to be opened"
    );
    assert_eq!(read(f.dir.path(), "emmc.img"), stock);

    // A backup, checked.
    let bk = f.dir.path().join("backups");
    let r = with(&["backup", "--out", bk.to_str().unwrap()]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(
        (
            r.last()["verified"].as_bool(),
            r.last()["nothing_written"].as_bool()
        ),
        (Some(true), Some(true))
    );
    let folder = PathBuf::from(r.last()["folder"].as_str().unwrap());
    assert_eq!(read(f.dir.path(), "emmc.img"), stock);
    let r = run(&["verify", folder.to_str().unwrap()]);
    assert_eq!((r.code, r.last()["kind"].as_str()), (0, Some("backup")));

    // Flash with it. (Each command runs its own rpiboot step; the unit is power-cycled between.)
    let r = with(&[
        "flash",
        bs,
        "--i-understand-disk-erased",
        "--backup",
        folder.to_str().unwrap(),
    ]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert!(
        r.of("prompt")
            .iter()
            .any(|p| p["code"] == "remove_nrpiboot")
    );
    assert_ne!(read(f.dir.path(), "emmc.img"), stock);
    // Flashing again with the old backup: the unit is no longer the one that was backed up.
    let r = with(&[
        "flash",
        bs,
        "--i-understand-disk-erased",
        "--backup",
        folder.to_str().unwrap(),
    ]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (2, Some("backup_required")),
        "{:?}",
        r.events
    );

    // Restore puts the stock system back.
    let r = with(&["restore", folder.to_str().unwrap()]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (2, Some("ack_required"))
    );
    let r = with(&[
        "restore",
        folder.to_str().unwrap(),
        "--i-understand-disk-erased",
    ]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(read(f.dir.path(), "emmc.img"), stock);
}

#[test]
fn the_cm4_can_back_up_and_flash_in_one_run() {
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let bk = f.dir.path().join("bk");
    let r = run(&[
        "--box",
        "asiair-plus-cm4",
        "--sim-disks",
        f.spec.to_str().unwrap(),
        "--wait",
        "3",
        "flash",
        b.to_str().unwrap(),
        "--i-understand-disk-erased",
        "--gate-pause",
        "0",
        "--backup-to",
        bk.to_str().unwrap(),
    ]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    let folders: Vec<_> = std::fs::read_dir(&bk).unwrap().collect();
    assert_eq!(folders.len(), 1);
    assert!(
        bk.join(folders[0].as_ref().unwrap().file_name())
            .join("backup.json")
            .exists()
    );
}

#[test]
fn a_gadget_that_was_already_there_or_two_gadgets_are_refused_with_no_writes() {
    // Already there before the step.
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", false)]);
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let spec = f.spec.to_str().unwrap();
    let bk = f.dir.path().join("bk");
    let r = run(&[
        "--box",
        "asiair-plus-cm4",
        "--sim-disks",
        spec,
        "--wait",
        "1",
        "flash",
        b.to_str().unwrap(),
        "--i-understand-disk-erased",
        "--gate-pause",
        "0",
        "--backup-to",
        bk.to_str().unwrap(),
    ]);
    assert_ne!(r.code, 0);
    assert!(
        matches!(r.last()["code"].as_str(), Some("no_disk") | Some("refused")),
        "{:?}",
        r.last()
    );
    assert!(!bk.exists(), "no backup was started either");
    assert_eq!(
        read(f.dir.path(), "emmc.img"),
        skyctl_imager_core::synth::stock_cm4(&Default::default())
    );

    // Two new gadgets: --disk is needed.
    let f = fixture(vec![
        gadget("/dev/sim-a", "a.img", true),
        gadget("/dev/sim-b", "b.img", true),
    ]);
    let r = run(&[
        "--box",
        "asiair-plus-cm4",
        "--sim-disks",
        f.spec.to_str().unwrap(),
        "--wait",
        "2",
        "backup",
        "--out",
        f.dir.path().join("bk").to_str().unwrap(),
    ]);
    assert_eq!((r.code, r.last()["code"].as_str()), (1, Some("refused")));
    assert!(r.last()["message"].as_str().unwrap().contains("--disk"));
    let r = run(&[
        "--box",
        "asiair-plus-cm4",
        "--sim-disks",
        f.spec.to_str().unwrap(),
        "--wait",
        "2",
        "backup",
        "--disk",
        "/dev/sim-b",
        "--out",
        f.dir.path().join("bk").to_str().unwrap(),
    ]);
    assert_eq!(r.code, 0, "{:?}", r.events);
}

#[test]
fn without_a_back_end_nothing_runs_and_the_real_ones_need_their_flags() {
    let r = run(&["--box", "raspberry-pi", "disks"]);
    assert_eq!((r.code, r.last()["code"].as_str()), (3, Some("no_backend")));
    let r = run(&["--box", "raspberry-pi", "--sim", "loader", "disks"]);
    assert_eq!(r.last()["code"], "unsupported");
}

#[test]
fn a_backup_that_is_not_the_stock_system_is_kept_but_never_used_for_a_flash() {
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    // The unit is not stock-shaped: junk.
    std::fs::write(
        f.dir.path().join("emmc.img"),
        vec![0x5Au8; 8 * MIB as usize],
    )
    .unwrap();
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let spec = f.spec.to_str().unwrap();
    let bk = f.dir.path().join("bk");
    let base = [
        "--box",
        "asiair-plus-cm4",
        "--sim-disks",
        spec,
        "--wait",
        "3",
    ];
    let with = |more: &[&str]| run(&[&base[..], more].concat());

    // `backup` writes it, reports, and exits 2.
    let r = with(&["backup", "--out", bk.to_str().unwrap()]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (2, Some("backup_unexpected")),
        "{:?}",
        r.events
    );
    assert!(r.last()["next"].as_str().unwrap().contains("backup-info"));
    let res = r.of("result");
    assert_eq!(res[0]["expectations_ok"], false);
    let folder = std::fs::read_dir(&bk)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert!(folder.join("backup.json").exists(), "the backup is kept");

    // `backup-info` says so and exits 2 too.
    let r = run(&["backup-info", folder.to_str().unwrap()]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (2, Some("backup_unexpected"))
    );
    assert_eq!(r.of("result")[0]["command"], "backup_info");

    // A flash with it is refused before any hardware step, and nothing is written.
    let r = with(&[
        "flash",
        b.to_str().unwrap(),
        "--i-understand-disk-erased",
        "--backup",
        folder.to_str().unwrap(),
    ]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (2, Some("backup_unexpected")),
        "{:?}",
        r.events
    );
    assert!(r.of("prompt").is_empty());
    assert_eq!(
        read(f.dir.path(), "emmc.img"),
        vec![0x5Au8; 8 * MIB as usize]
    );
    // So is a flash that makes its own backup first: the disk is not written.
    let r = with(&[
        "flash",
        b.to_str().unwrap(),
        "--i-understand-disk-erased",
        "--gate-pause",
        "0",
        "--backup-to",
        f.dir.path().join("bk2").to_str().unwrap(),
    ]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (2, Some("backup_unexpected")),
        "{:?}",
        r.events
    );
    assert_eq!(
        read(f.dir.path(), "emmc.img"),
        vec![0x5Au8; 8 * MIB as usize]
    );
}

#[test]
fn backup_info_shows_the_layout_the_checks_and_the_firmware_but_no_content() {
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    let bk = f.dir.path().join("bk");
    let r = run(&[
        "--box",
        "asiair-plus-cm4",
        "--sim-disks",
        f.spec.to_str().unwrap(),
        "--wait",
        "3",
        "backup",
        "--out",
        bk.to_str().unwrap(),
    ]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(r.last()["expectations_ok"], true);
    let folder = PathBuf::from(r.last()["folder"].as_str().unwrap());
    let r = run(&["backup-info", folder.to_str().unwrap()]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    let v = r.last();
    assert_eq!(v["table"], "mbr");
    assert_eq!(v["partitions"].as_array().unwrap().len(), 6);
    assert_eq!(v["partitions"][1]["label"], "ROOTFS");
    assert!(
        v["checks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["ok"] == true)
    );
    let fw = &v["firmware"][0];
    assert_eq!(
        (
            fw["seed_name"].as_str(),
            fw["size"].as_u64(),
            fw["found"].as_bool()
        ),
        (Some("renesas_usb_fw.mem"), Some(13_012), Some(true))
    );
    assert_eq!(fw["sha256"].as_str().unwrap().len(), 64);
    assert!(!v.to_string().contains("dtparam"), "no file content");
}

#[test]
fn the_firmware_goes_from_the_backup_into_the_seed_and_a_missing_one_is_a_warning() {
    for with_fw in [true, false] {
        let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
        let fw = skyctl_imager_core::synth::Stock {
            firmware: if with_fw {
                Some(skyctl_imager_core::synth::synthetic_firmware())
            } else {
                None
            },
            ..Default::default()
        };
        std::fs::write(
            f.dir.path().join("emmc.img"),
            skyctl_imager_core::synth::stock_cm4(&fw),
        )
        .unwrap();
        let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
        let settings = f.dir.path().join("settings.json");
        std::fs::write(&settings, br#"{"system":"base","wifi_name":"Obs","wifi_password":"hunter2hunter2","country":"US","hostname":"night","user_name":"ann","user_password":"longenough1"}"#).unwrap();
        let bk = f.dir.path().join("bk");
        let r = run(&[
            "--box",
            "asiair-plus-cm4",
            "--sim-disks",
            f.spec.to_str().unwrap(),
            "--wait",
            "3",
            "flash",
            b.to_str().unwrap(),
            "--i-understand-disk-erased",
            "--gate-pause",
            "0",
            "--backup-to",
            bk.to_str().unwrap(),
            "--settings",
            settings.to_str().unwrap(),
        ]);
        assert_eq!(r.code, 0, "{:?}", r.events);
        let img = read(f.dir.path(), "emmc.img");
        let at = 3 * MIB as usize;
        let (json, files) =
            skyctl_imager_core::seed::parse_json(&img[at..at + MIB as usize / 2]).unwrap();
        assert_eq!(json["boot"]["antenna"], "external");
        let warned = r
            .of("warning")
            .iter()
            .any(|w| w["message"].as_str().unwrap().contains("USB 3 ports"));
        assert_eq!(
            (
                files.contains(&"firmware/renesas_usb_fw.mem".to_string()),
                warned
            ),
            (with_fw, !with_fw),
            "{:?}",
            r.events
        );
    }
}

#[test]
fn a_second_flash_takes_the_firmware_from_the_stock_backup_with_firmware_from() {
    // First module: the stock system. Its backup holds the firmware.
    let stock = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    std::fs::write(
        stock.dir.path().join("emmc.img"),
        skyctl_imager_core::synth::stock_cm4(&Default::default()),
    )
    .unwrap();
    let bk = stock.dir.path().join("stock-bk");
    let r = run(&[
        "--box",
        "asiair-plus-cm4",
        "--sim-disks",
        stock.spec.to_str().unwrap(),
        "--wait",
        "3",
        "backup",
        "--out",
        bk.to_str().unwrap(),
    ]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    let folder = std::fs::read_dir(&bk)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();

    // The same module later: it holds a system without the firmware (as after a first flash).
    // It is the same unit (same disk, same identity), so its own backup's firmware may be used.
    let f = stock;
    let nofw = skyctl_imager_core::synth::Stock {
        firmware: None,
        ..Default::default()
    };
    std::fs::write(
        f.dir.path().join("emmc.img"),
        skyctl_imager_core::synth::stock_cm4(&nofw),
    )
    .unwrap();
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let settings = f.dir.path().join("settings.json");
    std::fs::write(
        &settings,
        br#"{"system":"base","wifi_name":"Obs","wifi_password":"hunter2hunter2","country":"US","hostname":"night","user_password":"longenough1"}"#,
    )
    .unwrap();
    let bk2 = f.dir.path().join("bk2");
    let args = |extra: &[&str]| -> Vec<String> {
        let mut v: Vec<String> = [
            "--box",
            "asiair-plus-cm4",
            "--sim-disks",
            f.spec.to_str().unwrap(),
            "--wait",
            "3",
            "flash",
            b.to_str().unwrap(),
            "--i-understand-disk-erased",
            "--backup-to",
            bk2.to_str().unwrap(),
            "--settings",
            settings.to_str().unwrap(),
        ]
        .iter()
        .map(|x| x.to_string())
        .collect();
        v.extend(extra.iter().map(|x| x.to_string()));
        v
    };
    let go = |extra: &[&str]| {
        let a = args(extra);
        run(&a.iter().map(|x| x.as_str()).collect::<Vec<_>>())
    };
    // A folder with no backup in it is refused before any write.
    let r = go(&["--firmware-from", f.dir.path().to_str().unwrap()]);
    assert_ne!(r.code, 0);
    assert!(
        read(f.dir.path(), "emmc.img")
            .starts_with(&skyctl_imager_core::synth::stock_cm4(&nofw)[..4096])
    );
    // The stock backup gives the firmware.
    let r = go(&["--firmware-from", folder.to_str().unwrap()]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    let img = read(f.dir.path(), "emmc.img");
    let at = 3 * MIB as usize;
    let (_, files) = skyctl_imager_core::seed::parse_json(&img[at..at + MIB as usize / 2]).unwrap();
    assert!(
        files.contains(&"firmware/renesas_usb_fw.mem".to_string()),
        "{files:?}"
    );
}

/// A stock CM4 unit's backup (with the firmware), and a flash setup for a unit that holds a system
/// without it. `model` makes the second unit another unit (another identity).
fn unit_without_firmware(model: &str) -> (Fixture, PathBuf, PathBuf) {
    let f = fixture(vec![
        json!({"id":"/dev/sim-emmc","path":"emmc.img","size_bytes": 8*MIB,"model":model,"bus":"usb","removable":true,"appears_after_rpiboot":true}),
    ]);
    let nofw = skyctl_imager_core::synth::Stock {
        firmware: None,
        ..Default::default()
    };
    std::fs::write(
        f.dir.path().join("emmc.img"),
        skyctl_imager_core::synth::stock_cm4(&nofw),
    )
    .unwrap();
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let settings = f.dir.path().join("settings.json");
    std::fs::write(
        &settings,
        br#"{"system":"base","wifi_name":"Obs","wifi_password":"hunter2hunter2","country":"US","hostname":"night","user_password":"longenough1"}"#,
    )
    .unwrap();
    (f, b, settings)
}

fn stock_backup_folder() -> (Fixture, PathBuf) {
    let stock = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    std::fs::write(
        stock.dir.path().join("emmc.img"),
        skyctl_imager_core::synth::stock_cm4(&Default::default()),
    )
    .unwrap();
    let bk = stock.dir.path().join("stock-bk");
    let r = run(&[
        "--box",
        "asiair-plus-cm4",
        "--sim-disks",
        stock.spec.to_str().unwrap(),
        "--wait",
        "3",
        "backup",
        "--out",
        bk.to_str().unwrap(),
    ]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    let folder = std::fs::read_dir(&bk)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    (stock, folder)
}

fn flash_other(f: &Fixture, b: &Path, settings: &Path, extra: &[&str]) -> Run {
    let bk = f.dir.path().join("bk-run");
    let _ = std::fs::remove_dir_all(&bk);
    let mut v: Vec<&str> = vec![
        "--box",
        "asiair-plus-cm4",
        "--sim-disks",
        f.spec.to_str().unwrap(),
        "--wait",
        "3",
        "flash",
        b.to_str().unwrap(),
        "--i-understand-disk-erased",
        "--gate-pause",
        "0",
        "--backup-to",
        bk.to_str().unwrap(),
        "--settings",
        settings.to_str().unwrap(),
    ];
    v.extend(extra);
    run(&v)
}

fn seed_files(f: &Fixture) -> Vec<String> {
    let img = read(f.dir.path(), "emmc.img");
    let at = 3 * MIB as usize;
    skyctl_imager_core::seed::parse_json(&img[at..at + MIB as usize / 2])
        .map(|(_, files)| files)
        .unwrap_or_default()
}

#[test]
fn a_backup_of_another_unit_never_gives_its_firmware_to_this_one() {
    let (_stock, folder) = stock_backup_folder();
    // Another unit of the same box: another disk identity.
    let (f, b, settings) = unit_without_firmware("Linux RPi-MSD- 0002");
    let before = read(f.dir.path(), "emmc.img");
    let r = flash_other(
        &f,
        &b,
        &settings,
        &["--firmware-from", folder.to_str().unwrap()],
    );
    assert_eq!(r.code, 2, "{:?}", r.events);
    let e = r.events.iter().find(|e| e["event"] == "error").unwrap();
    assert_eq!(e["code"], "firmware_other_unit");
    assert!(e["message"].as_str().unwrap().contains("--firmware-file"));
    assert_eq!(
        read(f.dir.path(), "emmc.img"),
        before,
        "nothing was written"
    );
}

#[test]
fn a_file_supplied_with_firmware_file_is_used_on_any_unit_and_said_so() {
    use sha2::{Digest, Sha256};
    let (f, b, settings) = unit_without_firmware("Linux RPi-MSD- 0002");
    let mine = f.dir.path().join("renesas_usb_fw.mem");
    let data = skyctl_imager_core::synth::synthetic_firmware();
    std::fs::write(&mine, &data).unwrap();
    // Without the flag nothing is borrowed from anywhere: the ports stay dead, and it says so.
    let r = flash_other(&f, &b, &settings, &[]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert!(!seed_files(&f).contains(&"firmware/renesas_usb_fw.mem".to_string()));
    // With the flag the file is used as given, and the run says whose it is.
    let (f, b, settings) = unit_without_firmware("Linux RPi-MSD- 0002");
    let r = flash_other(
        &f,
        &b,
        &settings,
        &["--firmware-file", mine.to_str().unwrap()],
    );
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert!(seed_files(&f).contains(&"firmware/renesas_usb_fw.mem".to_string()));
    let ev = r
        .events
        .iter()
        .find(|e| e["code"] == "firmware_supplied")
        .expect("said");
    assert_eq!(ev["sha256"], hex::encode(Sha256::digest(&data)));
    assert_eq!(ev["supplied_by"], "person");
}

#[test]
fn a_supplied_firmware_file_is_checked_for_what_it_is_not_where_it_is_from() {
    let (f, b, settings) = unit_without_firmware("Linux RPi-MSD- 0002");
    let d = f.dir.path();
    let wrong = d.join("other.bin");
    std::fs::write(&wrong, b"x").unwrap();
    let empty_dir = d.join("e");
    std::fs::create_dir_all(&empty_dir).unwrap();
    let empty = empty_dir.join("renesas_usb_fw.mem");
    std::fs::write(&empty, b"").unwrap();
    let big_dir = d.join("g");
    std::fs::create_dir_all(&big_dir).unwrap();
    let big = big_dir.join("renesas_usb_fw.mem");
    std::fs::write(&big, vec![1u8; 2 << 20]).unwrap();
    for p in [&wrong, &empty, &big] {
        let r = flash_other(&f, &b, &settings, &["--firmware-file", p.to_str().unwrap()]);
        assert_eq!(r.code, 2, "{:?}", r.events);
        let e = r.events.iter().find(|e| e["event"] == "error").unwrap();
        assert_eq!(e["code"], "settings");
    }
}

#[test]
fn hash_password_reads_stdin_and_prints_a_crypt_hash() {
    use std::io::Write;
    let mut c = Command::new(env!("CARGO_BIN_EXE_skyctl-imager"))
        .env("SKYCTL_IMAGER_EXPERT_BOXES", "1")
        .args(["--json", "hash-password"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    c.stdin
        .take()
        .unwrap()
        .write_all(b"correct horse battery\n")
        .unwrap();
    let o = c.wait_with_output().unwrap();
    assert!(o.status.success());
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    let h = v["password_hash"].as_str().unwrap();
    assert!(h.starts_with("$6$") && !h.contains("horse"));
    // The salt is 16 characters, as the system's crypt() writes it back.
    assert_eq!(h.split('$').nth(2).map(str::len), Some(16), "{h}");
    assert!(skyctl_imager_core::seed::is_crypt_hash(h));
}

fn first8_in(msg: &str) -> String {
    let at = msg.find("--confirm-unexpected ").expect(msg) + "--confirm-unexpected ".len();
    msg[at..at + 8].to_string()
}

#[test]
fn a_flash_over_a_failed_looks_like_stock_check_needs_both_flags_and_the_printed_id() {
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    // The unit has no start4.elf: stock-shaped, but it does not look like stock.
    let mut img = skyctl_imager_core::synth::stock_cm4(&Default::default());
    let at = img.windows(11).position(|w| w == b"START4  ELF").unwrap();
    img[at] = b'X';
    std::fs::write(f.dir.path().join("emmc.img"), &img).unwrap();
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let bs = b.to_str().unwrap();
    let spec = f.spec.to_str().unwrap();
    let bk = f.dir.path().join("bk");
    let base = [
        "--box",
        "asiair-plus-cm4",
        "--sim-disks",
        spec,
        "--wait",
        "3",
    ];
    let with = |more: &[&str]| run(&[&base[..], more].concat());

    // `backup` keeps it and exits 2.
    let r = with(&["backup", "--out", bk.to_str().unwrap()]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (2, Some("backup_unexpected"))
    );
    let folder = std::fs::read_dir(&bk)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let fs = folder.to_str().unwrap();

    // Refused, and the refusal prints the id; every incomplete override is refused too.
    let r = with(&["flash", bs, "--i-understand-disk-erased", "--backup", fs]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (2, Some("backup_unexpected"))
    );
    let id = first8_in(r.last()["message"].as_str().unwrap());
    assert!(
        r.last()["message"]
            .as_str()
            .unwrap()
            .contains("--i-understand-backup-unexpected")
    );
    for extra in [
        vec!["--i-understand-backup-unexpected"],
        vec!["--confirm-unexpected", id.as_str()],
        vec![
            "--i-understand-backup-unexpected",
            "--confirm-unexpected",
            "00000000",
        ],
    ] {
        let mut args = vec!["flash", bs, "--i-understand-disk-erased", "--backup", fs];
        args.extend(extra);
        let r = with(&args);
        assert_eq!(
            (r.code, r.last()["code"].as_str()),
            (2, Some("backup_unexpected")),
            "{:?}",
            r.events
        );
        assert!(r.of("prompt").is_empty());
        assert_eq!(read(f.dir.path(), "emmc.img"), img, "nothing written");
    }
    // A dry run with both only shows the warning and writes nothing.
    let r = with(&[
        "flash",
        bs,
        "--dry-run",
        "--backup",
        fs,
        "--i-understand-backup-unexpected",
        "--confirm-unexpected",
        &id,
    ]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(read(f.dir.path(), "emmc.img"), img);
    assert!(
        !folder.join("flash.log").exists(),
        "a dry run records nothing"
    );

    // Both flags and the id, no terminal: it goes on, loudly, and is recorded.
    let r = with(&[
        "flash",
        bs,
        "--i-understand-disk-erased",
        "--backup",
        fs,
        "--i-understand-backup-unexpected",
        "--confirm-unexpected",
        &id,
    ]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert!(r.of("warning").iter().any(|w| {
        w["message"]
            .as_str()
            .unwrap()
            .contains("FLASH OVER IT ANYWAY")
    }));
    let ev = r.of("backup_unexpected_overridden");
    assert_eq!(ev.len(), 1);
    assert!(
        ev[0]["reasons"][0]
            .as_str()
            .unwrap()
            .starts_with("boot_partition")
    );
    assert_eq!(
        r.last()["backup_override"][0]
            .as_str()
            .map(|s| s.starts_with("boot_partition")),
        Some(true)
    );
    assert_ne!(read(f.dir.path(), "emmc.img"), img);
    let rec: Value =
        serde_json::from_slice(&std::fs::read(folder.join("backup.json")).unwrap()).unwrap();
    assert!(
        rec["overrides"][0]["failed_checks"][0]
            .as_str()
            .unwrap()
            .starts_with("boot_partition")
    );
    assert!(
        std::fs::read_to_string(folder.join("flash.log"))
            .unwrap()
            .contains("overridden by the person")
    );
    // The record is not a damage: the backup still verifies, and restore puts the unit back.
    assert_eq!(run(&["verify", fs]).code, 0);
    let r = with(&["restore", fs, "--i-understand-disk-erased"]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(read(f.dir.path(), "emmc.img"), img);
}

#[test]
fn the_override_never_covers_a_bad_table_a_damaged_backup_or_another_unit() {
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let bs = b.to_str().unwrap();
    let spec = f.spec.to_str().unwrap();
    let bk = f.dir.path().join("bk");
    let base = [
        "--box",
        "asiair-plus-cm4",
        "--sim-disks",
        spec,
        "--wait",
        "3",
    ];
    let with = |more: &[&str]| run(&[&base[..], more].concat());
    let flags = ["--i-understand-backup-unexpected", "--confirm-unexpected"];

    // A good backup, then the unit is flashed (its identity changes): the old backup is of another unit.
    let r = with(&["backup", "--out", bk.to_str().unwrap()]);
    assert_eq!(r.code, 0);
    let folder = PathBuf::from(r.last()["folder"].as_str().unwrap());
    let id = {
        let rec: Value =
            serde_json::from_slice(&std::fs::read(folder.join("backup.json")).unwrap()).unwrap();
        rec["identity"].as_str().unwrap()[..8].to_string()
    };
    let fs = folder.to_str().unwrap();
    assert_eq!(
        with(&["flash", bs, "--i-understand-disk-erased", "--backup", fs]).code,
        0
    );
    let r = with(&[
        "flash",
        bs,
        "--i-understand-disk-erased",
        "--backup",
        fs,
        flags[0],
        flags[1],
        &id,
    ]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (2, Some("backup_required")),
        "{:?}",
        r.events
    );

    // A damaged backup file.
    let z = biggest_zst(&folder);
    let mut raw = std::fs::read(&z).unwrap();
    let n = raw.len() / 2;
    raw[n] ^= 1;
    std::fs::write(&z, raw).unwrap();
    let r = with(&[
        "flash",
        bs,
        "--i-understand-disk-erased",
        "--backup",
        fs,
        flags[0],
        flags[1],
        &id,
    ]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (1, Some("image_bad")),
        "{:?}",
        r.events
    );

    // A disk that is not stock-shaped at all (no partition table): never overridable.
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    std::fs::write(
        f.dir.path().join("emmc.img"),
        vec![0x5Au8; 8 * MIB as usize],
    )
    .unwrap();
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let spec = f.spec.to_str().unwrap();
    let r = run(&[
        "--box",
        "asiair-plus-cm4",
        "--sim-disks",
        spec,
        "--wait",
        "3",
        "backup",
        "--out",
        f.dir.path().join("bk").to_str().unwrap(),
    ]);
    let folder = std::fs::read_dir(f.dir.path().join("bk"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let rec: Value =
        serde_json::from_slice(&std::fs::read(folder.join("backup.json")).unwrap()).unwrap();
    let id = rec["identity"].as_str().unwrap()[..8].to_string();
    assert_eq!(r.last()["code"], "backup_unexpected");
    let r = run(&[
        "--box",
        "asiair-plus-cm4",
        "--sim-disks",
        spec,
        "--wait",
        "3",
        "flash",
        b.to_str().unwrap(),
        "--i-understand-disk-erased",
        "--backup",
        folder.to_str().unwrap(),
        flags[0],
        flags[1],
        &id,
    ]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (2, Some("backup_unexpected"))
    );
    assert!(
        r.last()["message"]
            .as_str()
            .unwrap()
            .contains("can never be overridden")
    );
    assert_eq!(
        read(f.dir.path(), "emmc.img"),
        vec![0x5Au8; 8 * MIB as usize]
    );
}

#[test]
fn a_cm4_written_by_this_tool_can_be_flashed_again_over_the_same_stock_backup_verified_and_restored()
 {
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    let stock = skyctl_imager_core::synth::stock_cm4(&Default::default());
    std::fs::write(f.dir.path().join("emmc.img"), &stock).unwrap();
    let state = f.dir.path().join("state");
    let spec = f.spec.to_str().unwrap();
    let bk = f.dir.path().join("bk");
    let r = run_state(
        &state,
        &[
            "--box",
            "asiair-plus-cm4",
            "--sim-disks",
            spec,
            "--wait",
            "3",
            "backup",
            "--out",
            bk.to_str().unwrap(),
        ],
    );
    assert_eq!(r.code, 0, "{:?}", r.events);
    let folder = std::fs::read_dir(&bk)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let settings = f.dir.path().join("settings.json");
    std::fs::write(
        &settings,
        br#"{"system":"base","wifi_name":"Obs","wifi_password":"hunter2hunter2","country":"US","hostname":"night","user_password":"longenough1"}"#,
    )
    .unwrap();
    let flash = |state: &Path| {
        run_state(
            state,
            &[
                "--box",
                "asiair-plus-cm4",
                "--sim-disks",
                spec,
                "--wait",
                "3",
                "flash",
                b.to_str().unwrap(),
                "--i-understand-disk-erased",
                "--backup",
                folder.to_str().unwrap(),
                "--disk",
                "/dev/sim-emmc",
                "--settings",
                settings.to_str().unwrap(),
            ],
        )
    };
    let r = flash(&state);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert!(r.of("info").iter().all(|e| e["code"] != "proof_by_record"));
    // An existing backup says what was checked, as a `gate` event marked `existing` (no pause follows it).
    let g = r.of("gate");
    assert_eq!(g.len(), 1, "{:?}", r.events);
    assert_eq!(g[0]["existing"], true);
    assert_eq!(g[0]["passed"], true);
    assert!(
        g[0]["checks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["ok"] == true)
    );
    // The same stock backup is not of this unit any more, but this tool wrote it: accepted, and said.
    let r = flash(&state);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert!(
        r.of("info").iter().any(|e| e["code"] == "proof_by_record"),
        "{:?}",
        r.events
    );
    // With no record (another state folder) the strict rule holds.
    let r = flash(&f.dir.path().join("other-state"));
    assert_eq!(r.last()["code"], "backup_required", "{:?}", r.events);

    // verify: reads only, compares the image and the seed, needs no backup and no erase flag.
    let vargs = |extra: &[&str]| -> Run {
        let mut a = vec![
            "--box",
            "asiair-plus-cm4",
            "--sim-disks",
            spec,
            "--wait",
            "3",
            "verify",
            b.to_str().unwrap(),
            "--disk",
            "/dev/sim-emmc",
        ];
        a.extend_from_slice(extra);
        run_state(&state, &a)
    };
    let before = read(f.dir.path(), "emmc.img");
    let r = vargs(&["--settings", settings.to_str().unwrap()]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(r.last()["command"], "verify_disk");
    assert_eq!(
        read(f.dir.path(), "emmc.img"),
        before,
        "verify writes nothing"
    );
    // A flipped byte in the image is found.
    let mut bad = before.clone();
    bad[MIB as usize + 5] ^= 1;
    std::fs::write(f.dir.path().join("emmc.img"), &bad).unwrap();
    let r = vargs(&["--settings", settings.to_str().unwrap()]);
    assert_eq!(r.last()["code"], "verify", "{:?}", r.events);
    std::fs::write(f.dir.path().join("emmc.img"), &before).unwrap();

    // restore of the stock backup onto the unit this tool wrote.
    let r = run_state(
        &state,
        &[
            "--box",
            "asiair-plus-cm4",
            "--sim-disks",
            spec,
            "--wait",
            "3",
            "restore",
            folder.to_str().unwrap(),
            "--i-understand-disk-erased",
            "--disk",
            "/dev/sim-emmc",
        ],
    );
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(read(f.dir.path(), "emmc.img"), stock);
}

#[test]
fn check_access_says_which_files_can_be_read_and_which_cannot() {
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("a.bin");
    std::fs::write(&f, vec![7u8; 10_000]).unwrap();
    let r = run(&[
        "check-access",
        f.to_str().unwrap(),
        d.path().to_str().unwrap(),
    ]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(r.last()["command"], "access");
    assert_eq!(r.last()["ok"], true);
    assert_eq!(r.last()["elevated"], false);
    // A path that is not there is a failure here (this command is the question "can you read it").
    let r = run(&["check-access", d.path().join("nope.bin").to_str().unwrap()]);
    assert_eq!(r.last()["ok"], false, "{:?}", r.events);
    assert!(r.last()["fix"].as_str().unwrap().len() > 10);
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
fn a_stellavita_is_not_written_as_an_asiair_nor_the_other_way_round_without_the_expert_flag() {
    use skyctl_imager_core::synth;
    // A StellaVita's eMMC (synthetic, from the documented marks), asked for as an ASIAIR Plus CM4.
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    let img = synth::stock_stellavita();
    std::fs::write(f.dir.path().join("emmc.img"), &img).unwrap();
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let bs = b.to_str().unwrap();
    let spec = f.spec.to_str().unwrap();
    let bk = f.dir.path().join("bk");
    let with = |box_id: &str, more: &[&str]| {
        run(&[
            &["--box", box_id, "--sim-disks", spec, "--wait", "3"][..],
            more,
        ]
        .concat())
    };
    let r = with(
        "asiair-plus-cm4",
        &["backup", "--out", bk.to_str().unwrap()],
    );
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (2, Some("wrong_box")),
        "{:?}",
        r.events
    );
    let msg = r.last()["message"].as_str().unwrap();
    assert!(msg.contains("ToupTek StellaVita"), "{msg}");
    let folder = std::fs::read_dir(&bk)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let fs = folder.to_str().unwrap();
    let flag = "--i-accept-the-wrong-box-image-may-leave-the-usb-hub-dead";
    let r = with(
        "asiair-plus-cm4",
        &["flash", bs, "--i-understand-disk-erased", "--backup", fs],
    );
    assert_eq!((r.code, r.last()["code"].as_str()), (2, Some("wrong_box")));
    let msg = r.last()["message"].as_str().unwrap().to_string();
    assert!(msg.contains(flag), "{msg}");
    let id = first8_in(&msg);
    // The ordinary override never covers it; the expert flag alone or with a wrong id does not either.
    for extra in [
        vec![
            "--i-understand-backup-unexpected",
            "--confirm-unexpected",
            id.as_str(),
        ],
        vec![flag],
        vec![flag, "--confirm-unexpected", "deadbeef"],
        vec!["--confirm-unexpected", id.as_str()],
    ] {
        let mut args = vec!["flash", bs, "--i-understand-disk-erased", "--backup", fs];
        args.extend(extra);
        let r = with("asiair-plus-cm4", &args);
        assert_eq!(
            (r.code, r.last()["code"].as_str()),
            (2, Some("wrong_box")),
            "{:?}",
            r.events
        );
        assert_eq!(read(f.dir.path(), "emmc.img"), img, "nothing written");
    }
    // No serial or MAC is ever printed.
    for e in &r.events {
        assert!(!e.to_string().to_lowercase().contains("serial"), "{e}");
    }
    // The expert flag with the id (a dry run, nothing written) goes on.
    let r = with(
        "asiair-plus-cm4",
        &[
            "flash",
            bs,
            "--dry-run",
            "--backup",
            fs,
            flag,
            "--confirm-unexpected",
            &id,
        ],
    );
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(read(f.dir.path(), "emmc.img"), img);

    // The same unit asked for as a StellaVita: the backup passes.
    let bk2 = f.dir.path().join("bk2");
    let r = with(
        "touptek-stellavita-cm4",
        &["backup", "--out", bk2.to_str().unwrap()],
    );
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(r.last()["expectations_ok"], true);

    // And a stock ASIAIR asked for as a StellaVita is refused the same way.
    let g = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    let spec2 = g.spec.to_str().unwrap();
    let bk3 = g.dir.path().join("bk3");
    let r = run(&[
        "--box",
        "touptek-stellavita-cm4",
        "--sim-disks",
        spec2,
        "--wait",
        "3",
        "backup",
        "--out",
        bk3.to_str().unwrap(),
    ]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (2, Some("wrong_box")),
        "{:?}",
        r.events
    );
    assert!(
        r.last()["message"]
            .as_str()
            .unwrap()
            .contains("ASIAIR Plus")
    );
}
