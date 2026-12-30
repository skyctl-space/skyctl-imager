//! `rescue` as a program, against the simulated box: the JSON events, the exit codes, and that a
//! refusal leaves the simulated disk byte for byte as it was.

use serde_json::Value;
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
    fn prompts(&self) -> Vec<&str> {
        self.events
            .iter()
            .filter(|e| e["event"] == "prompt")
            .map(|e| e["code"].as_str().unwrap())
            .collect()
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

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

fn read(path: &Path, lba: u64, n: u64) -> Vec<u8> {
    let mut w = SimWorld::rk3568_small();
    w.load_disk(path).unwrap();
    let mut v = vec![0u8; (n * 512) as usize];
    w.disk.read(lba, &mut v);
    v
}

/// A healthy simulated unit with its fingerprint kept: (the disk file, the fingerprint folder).
fn unit(dir: &Path) -> (PathBuf, PathBuf) {
    let disk = dir.join("box.disk");
    let r = run(&[
        "--sim",
        "loader",
        "--sim-disk",
        s(&disk),
        "fingerprint",
        "--out",
        s(&dir.join("fp")),
    ]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    let folder = PathBuf::from(r.last()["folder"].as_str().unwrap());
    (disk, folder)
}

#[test]
fn rescue_brings_back_a_corrupted_boot_chain_and_points_to_flash() {
    let d = tempfile::tempdir().unwrap();
    let (disk, fp) = unit(d.path());
    let healthy = read(&disk, 0, 0x8000);
    let r = run(&[
        "--sim",
        "maskrom-corrupt",
        "--sim-disk",
        s(&disk),
        "rescue",
        "--fingerprint",
        s(&fp),
        "--i-understand-rescue",
    ]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    let last = r.last();
    assert_eq!(
        (last["event"].as_str(), last["command"].as_str()),
        (Some("result"), Some("rescue"))
    );
    assert_eq!(last["written_bytes"], 0x8000 * 512);
    assert_eq!(last["read_back_bytes"], 0x8000 * 512);
    assert_eq!(last["next"], "flash");
    assert!(r.prompts().contains(&"rescue_done"));
    assert_eq!(read(&disk, 0, 0x8000), healthy, "the boot chain is back");
    assert!(
        r.events
            .iter()
            .any(|e| e["event"] == "progress" && e["phase"] == "rescue_verify")
    );
}

#[test]
fn without_the_flag_nothing_is_written_and_exit_is_2() {
    let d = tempfile::tempdir().unwrap();
    let (disk, fp) = unit(d.path());
    let r = run(&[
        "--sim",
        "maskrom-corrupt",
        "--sim-disk",
        s(&disk),
        "rescue",
        "--fingerprint",
        s(&fp),
    ]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (2, Some("ack_required"))
    );
    let ack = r
        .events
        .iter()
        .find(|e| e["event"] == "ack_required")
        .unwrap();
    assert_eq!(ack["flag"], "--i-understand-rescue");
    assert_eq!(ack["acknowledgements"].as_array().unwrap().len(), 3);
    // No write was started.
    assert!(
        !r.events
            .iter()
            .any(|e| e["event"] == "progress" || e["event"] == "result")
    );
}

#[test]
fn no_fingerprint_says_zwo_is_needed() {
    let r = run(&["--sim", "maskrom", "rescue", "--i-understand-rescue"]);
    assert_eq!((r.code, r.last()["code"].as_str()), (1, Some("zwo_needed")));
    assert!(
        r.last()["message"]
            .as_str()
            .unwrap()
            .contains("no other way to repair")
    );
    let d = tempfile::tempdir().unwrap();
    let r = run(&[
        "--sim",
        "maskrom",
        "rescue",
        "--fingerprint",
        s(&d.path().join("missing")),
        "--i-understand-rescue",
    ]);
    assert_eq!((r.code, r.last()["code"].as_str()), (1, Some("zwo_needed")));
}

#[test]
fn a_box_in_download_mode_or_absent_is_not_rescued() {
    let d = tempfile::tempdir().unwrap();
    let (disk, fp) = unit(d.path());
    let before = std::fs::read(&disk).unwrap();
    let r = run(&[
        "--sim",
        "loader",
        "--sim-disk",
        s(&disk),
        "rescue",
        "--fingerprint",
        s(&fp),
        "--i-understand-rescue",
    ]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (3, Some("not_maskrom"))
    );
    let r = run(&[
        "--sim",
        "none",
        "--wait",
        "0",
        "rescue",
        "--fingerprint",
        s(&fp),
        "--i-understand-rescue",
    ]);
    assert_eq!((r.code, r.last()["code"].as_str()), (3, Some("no_box")));
    assert!(
        r.prompts().contains(&"enter_maskrom"),
        "the guided step is shown, not automated"
    );
    assert_eq!(std::fs::read(&disk).unwrap(), before);
}

#[test]
fn a_damaged_fingerprint_stops_with_its_own_code() {
    let d = tempfile::tempdir().unwrap();
    let (disk, fp) = unit(d.path());
    let data = fp.join("unit-fingerprint.img");
    let mut raw = std::fs::read(&data).unwrap();
    raw[0x4000 * 512 + 3] ^= 0xFF;
    std::fs::write(&data, raw).unwrap();
    let r = run(&[
        "--sim",
        "maskrom-corrupt",
        "--sim-disk",
        s(&disk),
        "rescue",
        "--fingerprint",
        s(&fp),
        "--i-understand-rescue",
    ]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (1, Some("fingerprint_bad"))
    );
}

#[test]
fn detect_in_maskrom_points_to_rescue_and_flash_still_refuses() {
    let r = run(&["--sim", "maskrom", "detect"]);
    assert_eq!((r.code, r.last()["code"].as_str()), (3, Some("maskrom")));
    assert!(r.last()["next"].as_str().unwrap().contains("rescue"));
    let r = run(&[
        "--sim",
        "maskrom",
        "flash",
        "/nonexistent",
        "--i-understand-no-way-back",
    ]);
    assert_ne!(r.code, 0);
    let r = run(&["--sim", "maskrom", "info"]);
    assert_eq!((r.code, r.last()["code"].as_str()), (3, Some("maskrom")));
}

#[test]
fn rescue_is_only_for_the_rk3568() {
    let r = run(&["--box", "raspberry-pi", "rescue", "--i-understand-rescue"]);
    assert_eq!(r.last()["code"], "unsupported");
}
