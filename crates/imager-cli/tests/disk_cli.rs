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
    let o = Command::new(env!("CARGO_BIN_EXE_skyctl-imager"))
        .arg("--json")
        .args(args)
        .env("SKYCTL_IMAGER_HOME", std::env::temp_dir().join("skyctl-imager-tests-unused"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let events = String::from_utf8(o.stdout).unwrap().lines().map(|l| serde_json::from_str::<Value>(l).unwrap_or_else(|e| panic!("not JSON: {l}: {e}"))).collect();
    Run { code: o.status.code().unwrap(), events }
}

fn bundle(dir: &Path, box_id: &str, method: &str, backup: bool) -> PathBuf {
    let d = dir.join(format!("bundle-{box_id}"));
    let parts: Vec<(&str, u64, u64, Vec<u8>)> = vec![
        ("boot", MIB, MIB, vec![0xB1; MIB as usize]),
        ("rootfs", 2 * MIB, MIB, (0..MIB as usize).map(|i| (i % 251) as u8).collect()),
        ("seed", 3 * MIB, MIB / 2, vec![]),
        ("data", 3 * MIB + MIB / 2, MIB / 2 - 17 * 512, vec![0xDA; 1024]),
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
        std::fs::write(dir.path().join(d["path"].as_str().unwrap()), vec![0xABu8; size as usize]).unwrap();
    }
    let spec = dir.path().join("spec.json");
    std::fs::write(&spec, serde_json::to_vec(&json!({"size_bounds":[6*MIB, 64*MIB],"disks":disks})).unwrap()).unwrap();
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
    let r = run(&["--box", "raspberry-pi", "--sim-disks", f.spec.to_str().unwrap(), "disks"]);
    assert_eq!(r.code, 0);
    let disks = r.last()["disks"].as_array().unwrap();
    let card = disks.iter().find(|d| d["id"] == "/dev/sim-card").unwrap();
    assert_eq!(card["eligible"], true);
    let sys = disks.iter().find(|d| d["id"] == "/dev/sim-system").unwrap();
    assert_eq!(sys["eligible"], false);
    let codes: Vec<&str> = sys["reasons"].as_array().unwrap().iter().map(|r| r["code"].as_str().unwrap()).collect();
    assert!(codes.contains(&"system_disk") && codes.contains(&"system_mount") && codes.contains(&"internal"), "{codes:?}");
    assert!(r.of("warning").iter().any(|w| w["message"].as_str().unwrap().contains("simulated")));
}

#[test]
fn a_card_is_flashed_only_with_the_acknowledgement_and_an_exact_disk() {
    let f = fixture(vec![]);
    let b = bundle(f.dir.path(), "raspberry-pi", "block-device", false);
    let spec = f.spec.to_str().unwrap();
    let bs = b.to_str().unwrap();
    let before = read(f.dir.path(), "card.img");

    let r = run(&["--box", "raspberry-pi", "--sim-disks", spec, "plan", bs, "--offline"]);
    assert_eq!((r.code, r.last()["checksums_ok"].as_bool()), (0, Some(true)));
    let r = run(&["--box", "raspberry-pi", "--sim-disks", spec, "verify", bs]);
    assert_eq!((r.code, r.last()["kind"].as_str()), (0, Some("disk_bundle")));

    // No acknowledgement.
    let r = run(&["--box", "raspberry-pi", "--sim-disks", spec, "flash", bs, "--disk", "/dev/sim-card"]);
    assert_eq!((r.code, r.last()["code"].as_str()), (2, Some("ack_required")));
    assert_eq!(r.of("ack_required")[0]["flag"], "--i-understand-disk-erased");
    // No --disk: there is no default.
    let r = run(&["--box", "raspberry-pi", "--sim-disks", spec, "flash", bs, "--i-understand-disk-erased"]);
    assert_eq!((r.code, r.last()["code"].as_str()), (1, Some("refused")));
    // Not exactly the id.
    let r = run(&["--box", "raspberry-pi", "--sim-disks", spec, "flash", bs, "--i-understand-disk-erased", "--disk", "sim-card"]);
    assert_eq!((r.code, r.last()["code"].as_str()), (3, Some("no_disk")));
    // The system disk.
    let r = run(&["--box", "raspberry-pi", "--sim-disks", spec, "flash", bs, "--i-understand-disk-erased", "--disk", "/dev/sim-system"]);
    assert_eq!((r.code, r.last()["code"].as_str()), (1, Some("refused")));
    assert_eq!(read(f.dir.path(), "card.img"), before);
    assert_eq!(read(f.dir.path(), "system.img"), vec![0xABu8; 8 * MIB as usize]);

    // A dry run writes nothing.
    let r = run(&["--box", "raspberry-pi", "--sim-disks", spec, "flash", bs, "--dry-run", "--disk", "/dev/sim-card"]);
    assert_eq!((r.code, r.last()["dry_run"].as_bool()), (0, Some(true)));
    assert_eq!(read(f.dir.path(), "card.img"), before);

    // The real thing, with settings for the seed.
    let settings = f.dir.path().join("settings.json");
    std::fs::write(
        &settings,
        br#"{"system":"base","wifi_name":"Obs","wifi_password":"hunter2hunter2","country":"US","hostname":"night","user_name":"ann","user_password":"longenough1","ssh_key":""}"#,
    )
    .unwrap();
    let r = run(&["--box", "raspberry-pi", "--sim-disks", spec, "flash", bs, "--i-understand-disk-erased", "--disk", "/dev/sim-card", "--settings", settings.to_str().unwrap()]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(r.last()["read_back_bytes"], 5 * MIB);
    assert!(r.last()["seed_bytes"].as_u64().unwrap() >= 512);
    assert!(r.of("progress").iter().any(|p| p["phase"] == "write") && r.of("progress").iter().any(|p| p["phase"] == "read_back"));
    let after = read(f.dir.path(), "card.img");
    assert_eq!(&after[3 * MIB as usize..3 * MIB as usize + 12], b"SKYCTL-SEED\0");
    assert!(after[7 * MIB as usize..].iter().all(|b| *b == 0));
    assert_eq!(read(f.dir.path(), "system.img"), vec![0xABu8; 8 * MIB as usize]);
}

#[test]
fn the_cm4_needs_its_backup_first_and_the_gadget_to_appear_after_the_step() {
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let spec = f.spec.to_str().unwrap();
    let bs = b.to_str().unwrap();
    let stock = read(f.dir.path(), "emmc.img");
    let base = ["--box", "asiair-plus-cm4", "--sim-disks", spec, "--wait", "3"];
    let with = |more: &[&str]| run(&[&base[..], more].concat());

    // The gadget is not even listed before the rpiboot step; with it, it is.
    let r = with(&["disks"]);
    assert!(r.last()["disks"].as_array().unwrap().iter().all(|d| d["id"] != "/dev/sim-emmc"));
    let r = with(&["disks", "--rpiboot"]);
    assert!(r.of("prompt").iter().any(|p| p["code"] == "short_nrpiboot"));
    let g = r.last()["disks"].as_array().unwrap().iter().find(|d| d["id"] == "/dev/sim-emmc").cloned().unwrap();
    assert_eq!(g["eligible"], true);

    // No backup: refused at once, before any hardware step, with exit code 2.
    let r = with(&["flash", bs, "--i-understand-disk-erased"]);
    assert_eq!((r.code, r.last()["code"].as_str()), (2, Some("backup_required")));
    assert!(r.of("prompt").is_empty(), "refused before asking for the case to be opened");
    assert_eq!(read(f.dir.path(), "emmc.img"), stock);

    // A backup, checked.
    let bk = f.dir.path().join("backups");
    let r = with(&["backup", "--out", bk.to_str().unwrap()]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!((r.last()["verified"].as_bool(), r.last()["nothing_written"].as_bool()), (Some(true), Some(true)));
    let folder = PathBuf::from(r.last()["folder"].as_str().unwrap());
    assert_eq!(read(f.dir.path(), "emmc.img"), stock);
    let r = run(&["verify", folder.to_str().unwrap()]);
    assert_eq!((r.code, r.last()["kind"].as_str()), (0, Some("backup")));

    // Flash with it. (Each command runs its own rpiboot step; the unit is power-cycled between.)
    let r = with(&["flash", bs, "--i-understand-disk-erased", "--backup", folder.to_str().unwrap()]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert!(r.of("prompt").iter().any(|p| p["code"] == "remove_nrpiboot"));
    assert_ne!(read(f.dir.path(), "emmc.img"), stock);
    // Flashing again with the old backup: the unit is no longer the one that was backed up.
    let r = with(&["flash", bs, "--i-understand-disk-erased", "--backup", folder.to_str().unwrap()]);
    assert_eq!((r.code, r.last()["code"].as_str()), (2, Some("backup_required")), "{:?}", r.events);

    // Restore puts the stock system back.
    let r = with(&["restore", folder.to_str().unwrap()]);
    assert_eq!((r.code, r.last()["code"].as_str()), (2, Some("ack_required")));
    let r = with(&["restore", folder.to_str().unwrap(), "--i-understand-disk-erased"]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(read(f.dir.path(), "emmc.img"), stock);
}

#[test]
fn the_cm4_can_back_up_and_flash_in_one_run() {
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let bk = f.dir.path().join("bk");
    let r = run(&["--box", "asiair-plus-cm4", "--sim-disks", f.spec.to_str().unwrap(), "--wait", "3", "flash", b.to_str().unwrap(), "--i-understand-disk-erased", "--backup-to", bk.to_str().unwrap()]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    let folders: Vec<_> = std::fs::read_dir(&bk).unwrap().collect();
    assert_eq!(folders.len(), 1);
    assert!(bk.join(folders[0].as_ref().unwrap().file_name()).join("backup.json").exists());
}

#[test]
fn a_gadget_that_was_already_there_or_two_gadgets_are_refused_with_no_writes() {
    // Already there before the step.
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", false)]);
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let spec = f.spec.to_str().unwrap();
    let bk = f.dir.path().join("bk");
    let r = run(&["--box", "asiair-plus-cm4", "--sim-disks", spec, "--wait", "1", "flash", b.to_str().unwrap(), "--i-understand-disk-erased", "--backup-to", bk.to_str().unwrap()]);
    assert_ne!(r.code, 0);
    assert!(matches!(r.last()["code"].as_str(), Some("no_disk") | Some("refused")), "{:?}", r.last());
    assert!(!bk.exists(), "no backup was started either");
    assert_eq!(read(f.dir.path(), "emmc.img"), vec![0xABu8; 8 * MIB as usize]);

    // Two new gadgets: --disk is needed.
    let f = fixture(vec![gadget("/dev/sim-a", "a.img", true), gadget("/dev/sim-b", "b.img", true)]);
    let r = run(&["--box", "asiair-plus-cm4", "--sim-disks", f.spec.to_str().unwrap(), "--wait", "2", "backup", "--out", f.dir.path().join("bk").to_str().unwrap()]);
    assert_eq!((r.code, r.last()["code"].as_str()), (1, Some("refused")));
    assert!(r.last()["message"].as_str().unwrap().contains("--disk"));
    let r = run(&["--box", "asiair-plus-cm4", "--sim-disks", f.spec.to_str().unwrap(), "--wait", "2", "backup", "--disk", "/dev/sim-b", "--out", f.dir.path().join("bk").to_str().unwrap()]);
    assert_eq!(r.code, 0, "{:?}", r.events);
}

#[test]
fn without_a_back_end_nothing_runs_and_the_real_ones_need_their_flags() {
    let r = run(&["--box", "raspberry-pi", "disks"]);
    assert_eq!((r.code, r.last()["code"].as_str()), (3, Some("no_backend")));
    let r = run(&["--box", "raspberry-pi", "--sim", "loader", "disks"]);
    assert_eq!(r.last()["code"], "unsupported");
}
