//! The command line, driven as a program against the simulated box (`--sim`): every step a
//! window will need, with the JSON event stream parsed line by line.

use serde_json::Value;
use skyctl_imager_core::bundle;
use skyctl_imager_core::sim::SimWorld;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

struct Run {
    code: i32,
    events: Vec<Value>,
}

impl Run {
    fn last(&self) -> &Value {
        self.events.last().expect("at least one event")
    }
    fn of(&self, kind: &str) -> Vec<&Value> {
        self.events.iter().filter(|e| e["event"] == kind).collect()
    }
}

fn run(args: &[&str]) -> Run {
    let o = Command::new(env!("CARGO_BIN_EXE_skyctl-imager"))
        .env("SKYCTL_IMAGER_EXPERT_BOXES", "1")
        .arg("--json")
        .args(args)
        .env(
            "SKYCTL_IMAGER_HOME",
            std::env::temp_dir().join("skyctl-imager-tests-unused"),
        )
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

fn bundle_dir(dir: &Path, system_bytes: usize) -> PathBuf {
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
        "",
        &[
            ("boot", "boot.img", kernel, false),
            ("rootfs", "rootfs.img.zst", system, true),
        ],
    )
    .unwrap();
    d
}

fn disk_of(path: &Path) -> SimWorld {
    let mut w = SimWorld::rk3568_small();
    w.load_disk(path).unwrap();
    w
}

fn read(w: &SimWorld, lba: u64, n: u64) -> Vec<u8> {
    let mut v = vec![0u8; (n * 512) as usize];
    w.disk.read(lba, &mut v);
    v
}

const FLAG: &str = "--i-understand-no-way-back";

#[test]
fn boxes_lists_the_supported_box_and_the_planned_ones() {
    let r = run(&["boxes"]);
    assert_eq!(r.code, 0);
    let boxes = r.last()["boxes"].as_array().unwrap();
    let ids: Vec<_> = boxes.iter().map(|b| b["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        [
            "asiair-plus-rk3568",
            "asiair-plus-cm4",
            "raspberry-pi",
            "touptek-stellavita-cm4",
            "asiair-pro"
        ]
    );
    assert_eq!(boxes[0]["supported"], true);
    assert_eq!(boxes[1]["requires_backup"], true);
    assert_eq!(boxes[1]["write_model"], "whole_disk");
}

#[test]
fn detect_info_and_the_failure_codes() {
    let r = run(&["--sim", "loader", "detect"]);
    assert_eq!((r.code, r.last()["found"].as_bool()), (0, Some(true)));
    let r = run(&["--sim", "none", "detect"]);
    assert_eq!((r.code, r.last()["code"].as_str()), (3, Some("no_box")));
    let r = run(&["--sim", "maskrom", "detect"]);
    assert_eq!((r.code, r.last()["code"].as_str()), (3, Some("maskrom")));
    let r = run(&["--sim", "maskrom", "info"]);
    assert_eq!((r.code, r.last()["code"].as_str()), (3, Some("maskrom")));
    let r = run(&["detect"]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (3, Some("no_backend")),
        "no real USB unless asked"
    );

    let r = run(&["--sim", "loader", "info"]);
    assert_eq!(r.code, 0);
    let l = r.last();
    assert_eq!(l["write_floor_lba"], 0x8000);
    assert_eq!(l["layout_matches"], true);
    let parts = l["partitions"].as_array().unwrap();
    let writable: Vec<_> = parts
        .iter()
        .filter(|p| p["writable"] == true)
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(writable, ["boot", "asiair", "rootfs", "swap"]);
    assert!(
        !l.to_string().contains("identity"),
        "the unit's identity is never shown"
    );
}

#[test]
fn a_late_box_makes_the_cli_ask_the_person_and_then_go_on() {
    let r = run(&["--sim", "late", "info"]);
    assert_eq!(r.code, 0);
    let prompts = r.of("prompt");
    assert_eq!(prompts[0]["code"], "enter_loader_mode");
    assert_eq!(r.last()["event"], "result");
    let r = run(&["--sim", "none", "--wait", "1", "info"]);
    assert_eq!(
        (r.code, r.of("prompt").len(), r.last()["code"].as_str()),
        (3, 1, Some("no_box"))
    );
}

#[test]
fn flash_without_the_acknowledgement_writes_nothing_and_says_what_it_needs() {
    let tmp = tempfile::tempdir().unwrap();
    let b = bundle_dir(tmp.path(), 2 << 20);
    let disk = tmp.path().join("sim.disk");
    let r = run(&[
        "--sim",
        "loader",
        "--sim-disk",
        disk.to_str().unwrap(),
        "flash",
        b.to_str().unwrap(),
        "--out",
        tmp.path().join("fp").to_str().unwrap(),
    ]);
    assert_eq!(r.code, 2);
    let ack = &r.of("ack_required")[0];
    assert_eq!(ack["flag"], FLAG);
    let ids: Vec<_> = ack["acknowledgements"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["no_backup", "revert_via_zwo", "pictures_erased"]);
    let text = ack.to_string();
    assert!(
        text.contains("no way back to the factory system")
            && text.contains("No backup")
            && text.contains("erased")
    );
    assert_eq!(r.last()["code"], "ack_required");
    assert!(
        !tmp.path().join("fp").exists(),
        "not even the fingerprint is taken"
    );
    let w = disk_of(&disk);
    assert!(w.writes.is_empty());
    assert_eq!(
        read(&w, 0x8000, 1)[..8],
        *b"ANDROID!",
        "the stock kernel is still there"
    );
}

#[test]
fn a_dry_run_checks_everything_and_writes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let b = bundle_dir(tmp.path(), 2 << 20);
    let disk = tmp.path().join("sim.disk");
    let r = run(&[
        "--sim",
        "loader",
        "--sim-disk",
        disk.to_str().unwrap(),
        "plan",
        b.to_str().unwrap(),
    ]);
    assert_eq!(r.code, 0);
    assert_eq!(r.last()["nothing_written"], true);
    let items = r.of("plan")[0]["items"].as_array().unwrap();
    let kinds: Vec<_> = items
        .iter()
        .map(|i| {
            (
                i["partition"].as_str().unwrap(),
                i["kind"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [("boot", "image"), ("rootfs", "image"), ("asiair", "erase")]
    );
    let r = run(&[
        "--sim",
        "loader",
        "--sim-disk",
        disk.to_str().unwrap(),
        "flash",
        b.to_str().unwrap(),
        FLAG,
        "--dry-run",
    ]);
    assert_eq!((r.code, r.last()["dry_run"].as_bool()), (0, Some(true)));
    assert!(disk_of(&disk).writes.is_empty());
    // Offline: the bundle only, no box needed.
    let r = run(&["plan", "--offline", b.to_str().unwrap()]);
    assert_eq!(
        (r.code, r.last()["checksums_ok"].as_bool()),
        (0, Some(true))
    );
}

#[test]
fn a_flash_keeps_the_fingerprint_writes_reads_back_and_restarts_the_box() {
    let tmp = tempfile::tempdir().unwrap();
    let b = bundle_dir(tmp.path(), 4 << 20);
    let disk = tmp.path().join("sim.disk");
    let fp = tmp.path().join("fp");
    let before = {
        let mut w = SimWorld::rk3568_small();
        w.read_limit = None;
        read(&w, 0, 0x8000)
    };
    let r = run(&[
        "--sim",
        "loader",
        "--sim-disk",
        disk.to_str().unwrap(),
        "flash",
        b.to_str().unwrap(),
        FLAG,
        "--out",
        fp.to_str().unwrap(),
    ]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    let l = r.last();
    assert_eq!(l["command"], "flash");
    assert!(l["read_back_bytes"].as_u64().unwrap() >= 1 << 20);
    assert!(!r.of("progress").is_empty());
    assert!(r.of("prompt").iter().any(|p| p["code"] == "box_restarting"));
    // The fingerprint folder exists and verifies.
    let folder = PathBuf::from(l["fingerprint"].as_str().unwrap());
    assert!(folder.starts_with(&fp));
    let v = run(&["verify", folder.to_str().unwrap()]);
    assert_eq!(
        (v.code, v.last()["kind"].as_str()),
        (0, Some("fingerprint"))
    );
    assert!(v.last()["note"].as_str().unwrap().contains("not a backup"));
    // The disk: start-up area untouched, kernel and system written, pictures erased.
    let w = disk_of(&disk);
    assert_eq!(read(&w, 0, 0x8000), before);
    assert_eq!(read(&w, 0x8000, 1)[..12], *b"TEST-KERNEL ");
    assert_eq!(read(&w, 0x33000, 1)[..12], *b"TEST-SYSTEM ");
    assert!(read(&w, 0x12000, 2048).iter().all(|b| *b == 0));
}

#[test]
fn a_pulled_cable_says_write_again_and_the_same_command_finishes() {
    let tmp = tempfile::tempdir().unwrap();
    let b = bundle_dir(tmp.path(), 6 << 20);
    let disk = tmp.path().join("sim.disk");
    let fp = tmp.path().join("fp");
    let common = ["--sim", "loader", "--sim-disk", disk.to_str().unwrap()];
    let mut args: Vec<&str> = common.to_vec();
    args.extend([
        "--sim-fail-write-after",
        "2097152",
        "flash",
        b.to_str().unwrap(),
        FLAG,
        "--out",
        fp.to_str().unwrap(),
    ]);
    let r = run(&args);
    assert_eq!(r.code, 1);
    assert_eq!(r.last()["code"], "disconnected");
    assert!(r.last()["next"].as_str().unwrap().contains("Write again"));
    let mut args: Vec<&str> = common.to_vec();
    args.extend([
        "flash",
        b.to_str().unwrap(),
        FLAG,
        "--out",
        fp.to_str().unwrap(),
    ]);
    let r = run(&args);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(read(&disk_of(&disk), 0x33000, 1)[..12], *b"TEST-SYSTEM ");
}

#[test]
fn a_bad_bundle_is_refused_before_the_box_is_touched() {
    let tmp = tempfile::tempdir().unwrap();
    let b = bundle_dir(tmp.path(), 1 << 20);
    let mut k = std::fs::read(b.join("boot.img")).unwrap();
    k[10] ^= 1;
    std::fs::write(b.join("boot.img"), k).unwrap();
    let disk = tmp.path().join("sim.disk");
    let r = run(&[
        "--sim",
        "loader",
        "--sim-disk",
        disk.to_str().unwrap(),
        "flash",
        b.to_str().unwrap(),
        FLAG,
        "--out",
        tmp.path().join("fp").to_str().unwrap(),
    ]);
    assert_eq!((r.code, r.last()["code"].as_str()), (1, Some("image_bad")));
    assert!(r.of("prompt").is_empty(), "the box was never asked for");
    let v = run(&["verify", b.to_str().unwrap()]);
    assert_eq!((v.code, v.last()["code"].as_str()), (1, Some("image_bad")));
    let plain = tmp.path().join("plain.img");
    std::fs::write(&plain, [0u8; 512]).unwrap();
    assert_eq!(
        run(&["verify", plain.to_str().unwrap()]).last()["code"],
        "image_bad"
    );
}

#[test]
fn backup_and_restore_are_not_offered_and_other_boxes_are_not_written() {
    // A backup is never made; a restore needs a backup folder that is there (one that was brought
    // in with `library import`).
    let r = run(&["--sim", "loader", "restore", "nowhere"]);
    assert_ne!(r.code, 0);
    assert_eq!(r.last()["event"], "error");
    let r = run(&["--sim", "loader", "backup"]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (1, Some("unsupported"))
    );
    assert!(r.last()["message"].as_str().unwrap().contains("flash only"));
    for id in ["asiair-plus-cm4", "raspberry-pi"] {
        let r = run(&["--box", id, "--sim", "loader", "info"]);
        assert_eq!(
            (r.code, r.last()["code"].as_str()),
            (1, Some("unsupported")),
            "{id}"
        );
    }
    let r = run(&["--box", "nope", "--sim", "loader", "info"]);
    assert_eq!(r.last()["code"], "unsupported");
}

#[test]
fn the_fingerprint_command_keeps_a_partial_copy_and_never_claims_a_way_back() {
    let tmp = tempfile::tempdir().unwrap();
    let disk = tmp.path().join("sim.disk");
    let r = run(&[
        "--sim",
        "loader",
        "--sim-disk",
        disk.to_str().unwrap(),
        "fingerprint",
        "--out",
        tmp.path().to_str().unwrap(),
    ]);
    assert_eq!(r.code, 0);
    assert!(r.last()["note"].as_str().unwrap().contains("not a backup"));
    assert_eq!(r.last()["nothing_written"], true);
}

#[test]
fn human_output_is_the_default_and_has_no_json() {
    let o = Command::new(env!("CARGO_BIN_EXE_skyctl-imager"))
        .env("SKYCTL_IMAGER_EXPERT_BOXES", "1")
        .args(["boxes"])
        .output()
        .unwrap();
    let s = String::from_utf8(o.stdout).unwrap();
    assert!(s.contains("asiair-plus-rk3568") && !s.trim_start().starts_with('{'));
}

fn run_plain(args: &[&str]) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_skyctl-imager"))
        .env_remove("SKYCTL_IMAGER_EXPERT_BOXES")
        .args(args)
        .output()
        .unwrap();
    (
        o.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr),
    )
}

#[test]
fn the_rk3568_is_hidden_without_the_expert_switch() {
    let (code, s) = run_plain(&["boxes"]);
    assert_eq!(code, 0);
    assert!(
        !s.contains("rk3568") && !s.contains("RK3568"),
        "listed: {s}"
    );
    assert!(s.contains("asiair-plus-cm4"));
    let (code, s) = run_plain(&["--json", "boxes"]);
    assert_eq!(code, 0);
    assert!(!s.contains("rk3568"), "listed: {s}");
    // Naming it is refused with a short message; so is `releases`.
    for args in [
        vec!["--box", "asiair-plus-rk3568", "detect"],
        vec!["--box", "asiair-plus-rk3568", "releases", "--local"],
    ] {
        let (code, s) = run_plain(&args);
        assert_ne!(code, 0, "{args:?}");
        assert!(s.contains("not offered yet"), "{args:?}: {s}");
    }
}

#[test]
fn the_stellavita_is_listed_and_marked_as_not_tried_on_a_real_unit() {
    let r = run(&["boxes"]);
    let boxes = r.last()["boxes"].as_array().unwrap();
    let stella = boxes
        .iter()
        .find(|b| b["id"] == "touptek-stellavita-cm4")
        .unwrap();
    assert_eq!(stella["untested"], true);
    assert!(
        boxes
            .iter()
            .filter(|b| b["id"] != "touptek-stellavita-cm4")
            .all(|b| b["untested"] == false)
    );
    let o = Command::new(env!("CARGO_BIN_EXE_skyctl-imager"))
        .env("SKYCTL_IMAGER_EXPERT_BOXES", "1")
        .arg("boxes")
        .output()
        .unwrap();
    let s = String::from_utf8(o.stdout).unwrap();
    let line = s
        .lines()
        .find(|l| l.contains("touptek-stellavita-cm4"))
        .unwrap();
    assert!(line.contains("not tried on a real unit"), "{line}");
    assert!(
        s.lines()
            .filter(|l| l.contains("not tried on a real unit"))
            .count()
            == 1
    );
}

/// The udev rule of `packaging/linux/` is what the quick guide shows, and names both boot-mode IDs.
#[test]
fn the_linux_udev_rule_file_matches_the_quick_guide() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let rules =
        std::fs::read_to_string(root.join("packaging/linux/99-skyctl-imager.rules")).unwrap();
    let guide = std::fs::read_to_string(root.join("docs/cli-quick-guide.md")).unwrap();
    let lines: Vec<&str> = rules
        .lines()
        .filter(|l| l.starts_with("SUBSYSTEM"))
        .collect();
    assert_eq!(lines.len(), 2);
    for l in &lines {
        assert!(guide.contains(l), "the guide lacks: {l}");
    }
    for id in [("2207", "350a"), ("0a5c", "2711")] {
        assert!(
            lines
                .iter()
                .any(|l| l.contains(id.0) && l.contains(id.1) && l.contains("uaccess")),
            "{id:?}"
        );
    }
}

/// The test setup lets a debug build accept unsigned bundles (`.cargo/config.toml`); with that
/// escape removed, the built-in key refuses an unsigned one, and `--allow-unsigned-local` accepts it
/// with a warning.
#[test]
fn an_unsigned_bundle_is_refused_with_a_keyed_error_unless_allowed_locally() {
    let tmp = tempfile::tempdir().unwrap();
    let b = bundle_dir(tmp.path(), 1 << 20);
    let go = |extra: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_skyctl-imager"))
            .env_remove("SKYCTL_IMAGER_TEST_ALLOW_UNSIGNED")
            .env("SKYCTL_IMAGER_EXPERT_BOXES", "1")
            .env("SKYCTL_IMAGER_HOME", tmp.path().join("home"))
            .arg("--json")
            .args(extra)
            .arg("verify")
            .arg(&b)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let events: Vec<Value> = String::from_utf8(o.stdout)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        (o.status.code().unwrap(), events)
    };
    let (code, ev) = go(&[]);
    assert_eq!(code, 2);
    let last = ev.last().unwrap();
    assert_eq!(last["code"], "signature_missing");
    assert!(
        last["next"]
            .as_str()
            .unwrap()
            .contains("choose a newer release")
    );
    let (code, ev) = go(&["--allow-unsigned-local"]);
    assert_eq!(code, 0, "{ev:?}");
    assert!(
        ev.iter().any(|e| e.to_string().contains("\"skipped\"")
            || e.to_string().contains("signature_skipped")),
        "{ev:?}"
    );
}
