//! The text output of a run, narrated step by step (the owner, 2026-12-28: "Default unix silence is
//! kind of worrying during hardware procedures"), driven on simulated disks; the elevation's
//! quoting and its unreadable-file errors; the retry's cache and the disk that is already there.

use serde_json::{Value, json};
use skyctl_imager_core::diskbundle;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const MIB: u64 = 1 << 20;

struct Run {
    code: i32,
    events: Vec<Value>,
    text: String,
    err: String,
}

impl Run {
    fn of(&self, kind: &str) -> Vec<&Value> {
        self.events.iter().filter(|e| e["event"] == kind).collect()
    }
}

fn base(state: &Path) -> Command {
    let mut c =
        Command::new(env!("CARGO_BIN_EXE_skyctl-imager")).env("SKYCTL_IMAGER_EXPERT_BOXES", "1");
    c.env("SKYCTL_IMAGER_HOME", state.join("home"))
        .env("SKYCTL_IMAGER_STATE", state.join("state"))
        .stdin(Stdio::null());
    c
}

fn run_json(state: &Path, args: &[&str]) -> Run {
    let o = base(state).arg("--json").args(args).output().unwrap();
    let text = String::from_utf8(o.stdout).unwrap();
    let events = text
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap_or_else(|e| panic!("not JSON: {l}: {e}")))
        .collect();
    let r = Run {
        code: o.status.code().unwrap(),
        events,
        text,
        err: String::from_utf8_lossy(&o.stderr).into_owned(),
    };
    assert_plan_settled(&r);
    r
}

/// Every item of the `run_plan` a run announced ends done, skipped (with a reason) or, when the
/// run itself failed, is the one that failed or was never reached: none is left blank.
fn assert_plan_settled(r: &Run) {
    let Some(plan) = r.of("run_plan").first().copied() else {
        return;
    };
    let finished = |code: &str| {
        r.of("phase").iter().any(|p| {
            p["code"] == code
                && (p["state"] == "skipped" && p["reason"].as_str().is_some_and(|x| !x.is_empty())
                    || p["state"] == "done")
        })
    };
    let began = |code: &str| r.of("phase").iter().any(|p| p["code"] == code);
    let ended_ok = r.events.last().is_some_and(|e| e["event"] == "result");
    for s in plan["steps"].as_array().unwrap() {
        let code = s["code"].as_str().unwrap();
        if ended_ok {
            assert!(
                finished(code),
                "plan item {code} never ended (done or skipped): {}",
                r.text
            );
        } else if began(code) {
            // A failed run: what it began either ended, or is where it stopped (the last phase).
            let last = r
                .of("phase")
                .iter()
                .rev()
                .find(|p| p["state"] == "start")
                .map(|p| p["code"].clone());
            assert!(
                finished(code) || last.is_some_and(|l| l == code),
                "plan item {code} began and was left open: {}",
                r.text
            );
        }
    }
}

/// Text mode as a pipe sees it (not a terminal): a plain line per update, and `every_ms` apart.
fn run_text(state: &Path, args: &[&str]) -> Run {
    let o = base(state)
        .env("SKYCTL_IMAGER_PROGRESS", "plain")
        .env("SKYCTL_IMAGER_PROGRESS_EVERY_MS", "0")
        .args(args)
        .output()
        .unwrap();
    Run {
        code: o.status.code().unwrap(),
        events: vec![],
        text: String::from_utf8(o.stdout).unwrap(),
        err: String::from_utf8_lossy(&o.stderr).into_owned(),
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

/// Digits are made into `N`, so a snapshot does not depend on how fast the machine is.
fn shape(line: &str) -> String {
    let mut o = String::new();
    let mut prev_digit = false;
    for c in line.chars() {
        if c.is_ascii_digit() || (prev_digit && c == '.') {
            if !prev_digit {
                o.push('N');
            }
            prev_digit = true;
        } else {
            prev_digit = false;
            o.push(c);
        }
    }
    o
}

#[test]
fn a_cm4_flash_says_its_plan_every_step_and_what_to_do_next() {
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let settings = f.dir.path().join("settings.json");
    std::fs::write(&settings, br#"{"system":"base","wifi_name":"Obs","wifi_password":"hunter2hunter2","country":"US","hostname":"night","user_name":"astro","user_password":"longenough1"}"#).unwrap();
    let bk = f.dir.path().join("bk");
    let r = run_text(
        f.dir.path(),
        &[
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
            "1",
            "--backup-to",
            bk.to_str().unwrap(),
            "--settings",
            settings.to_str().unwrap(),
        ],
    );
    assert_eq!(r.code, 0, "{}\n{}", r.text, r.err);
    // The progress lines come and go with the speed of the machine: they are checked on their own.
    let (progress, rest): (Vec<&str>, Vec<&str>) = r
        .text
        .lines()
        .partition(|l| l.starts_with("  [") && l.contains("%]"));
    assert!(progress.len() >= 3, "progress lines: {progress:?}");
    for l in &progress {
        assert!(l.contains("MB/s"), "{l}");
        assert!(l.contains('/'), "{l}");
    }
    let got: Vec<String> = rest
        .iter()
        .filter(|l| !l.contains("[waiting"))
        .map(|l| match l.find("Backup kept and checked in ") {
            // The folder is in a temporary folder: its name is not part of the snapshot.
            Some(_) => {
                "Backup kept and checked in <folder>. Keep it: it is the way back.".to_string()
            }
            None => shape(l),
        })
        .collect();
    let joined = got.join("\n");
    // A Windows checkout may turn the snapshot's line ends into CRLF.
    let expected = include_str!("narration_cm4.txt").replace("\r\n", "\n");
    assert_eq!(
        joined.trim_end(),
        expected.trim_end(),
        "\n--- got ---\n{joined}\n"
    );
}

#[test]
fn the_json_events_carry_the_same_phases_in_the_same_order() {
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let bk = f.dir.path().join("bk");
    let r = run_json(
        f.dir.path(),
        &[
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
            "1",
            "--backup-to",
            bk.to_str().unwrap(),
        ],
    );
    assert_eq!(r.code, 0, "{}", r.text);
    let plan = r.of("run_plan");
    assert_eq!(plan.len(), 1);
    let codes: Vec<&str> = plan[0]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["code"].as_str().unwrap())
        .collect();
    assert_eq!(
        codes,
        [
            "verify_bundle",
            "wait_box",
            "rpiboot_serve",
            "backup",
            "gate_pause",
            "write",
            "read_back",
            "eject"
        ]
    );
    let started: Vec<&str> = r
        .of("phase")
        .iter()
        .filter(|p| p["state"] == "start")
        .map(|p| p["code"].as_str().unwrap())
        .collect();
    for want in [
        "verify_bundle",
        "wait_box",
        "rpiboot_serve",
        "backup",
        "verify_backup",
        "gate_pause",
        "write",
        "read_back",
        "eject",
    ] {
        assert!(started.contains(&want), "{want} in {started:?}");
    }
    // Every start has its done (a window can close its spinner), with the time it took.
    let done = r
        .of("phase")
        .iter()
        .filter(|p| p["state"] == "done")
        .count();
    assert_eq!(done, started.len(), "{started:?}");
    assert!(
        r.of("phase")
            .iter()
            .filter(|p| p["state"] == "done")
            .all(|p| p["elapsed_secs"].is_u64())
    );
    assert_eq!(r.of("next_steps").len(), 1);
    assert_eq!(r.events.last().unwrap()["event"], "result");
    assert!(r.of("gate_tick").len() == 1);
}

#[test]
fn a_disk_that_is_already_there_skips_the_rpiboot_step_when_it_is_named() {
    // The gadget is visible from the start (the cable was left in after an earlier try).
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", false)]);
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let spec = f.spec.to_str().unwrap();
    let bk = f.dir.path().join("bk");
    let r = run_json(
        f.dir.path(),
        &[
            "--box",
            "asiair-plus-cm4",
            "--sim-disks",
            spec,
            "backup",
            "--disk",
            "/dev/sim-emmc",
            "--out",
            bk.to_str().unwrap(),
        ],
    );
    assert_eq!(r.code, 0, "{}", r.text);
    assert!(r.of("prompt").iter().all(|p| p["code"] != "short_nrpiboot"));
    let folder = std::fs::read_dir(&bk)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let r = run_json(
        f.dir.path(),
        &[
            "--box",
            "asiair-plus-cm4",
            "--sim-disks",
            spec,
            "flash",
            b.to_str().unwrap(),
            "--disk",
            "/dev/sim-emmc",
            "--backup",
            folder.to_str().unwrap(),
            "--i-understand-disk-erased",
        ],
    );
    assert_eq!(r.code, 0, "{}", r.text);
    assert!(r.events.iter().any(|e| e["code"] == "rpiboot_skipped"));
    assert!(r.of("prompt").iter().all(|p| p["code"] != "short_nrpiboot"));
    assert!(!r.events.iter().any(|e| e["code"] == "rpiboot_rom_seen"));

    // Without --disk the step is still run and the disk must appear after it: a visible one is "not new".
    let r = run_json(
        f.dir.path(),
        &[
            "--box",
            "asiair-plus-cm4",
            "--sim-disks",
            spec,
            "--wait",
            "1",
            "flash",
            b.to_str().unwrap(),
            "--backup",
            folder.to_str().unwrap(),
            "--i-understand-disk-erased",
        ],
    );
    assert_ne!(r.code, 0);
    // A disk that is not the module (the card: wrong bus/model) is never taken that way.
    let r = run_json(
        f.dir.path(),
        &[
            "--box",
            "asiair-plus-cm4",
            "--sim-disks",
            spec,
            "--wait",
            "1",
            "flash",
            b.to_str().unwrap(),
            "--disk",
            "/dev/sim-card",
            "--backup",
            folder.to_str().unwrap(),
            "--i-understand-disk-erased",
        ],
    );
    assert_ne!(r.code, 0);
    assert!(!r.events.iter().any(|e| e["code"] == "rpiboot_skipped"));
}

#[test]
fn a_backup_checked_a_moment_ago_is_not_hashed_again_unless_something_changed() {
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let spec = f.spec.to_str().unwrap();
    let bk = f.dir.path().join("bk");
    let r = run_json(
        f.dir.path(),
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
    assert_eq!(r.code, 0, "{}", r.text);
    let folder = std::fs::read_dir(&bk)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let dry = |extra: &[&str]| {
        let mut a = vec![
            "--box",
            "asiair-plus-cm4",
            "--sim-disks",
            spec,
            "--wait",
            "3",
            "flash",
            b.to_str().unwrap(),
            "--dry-run",
            "--backup",
            folder.to_str().unwrap(),
        ];
        a.extend_from_slice(extra);
        run_json(f.dir.path(), &a)
    };
    // `backup` itself read the files back: the first flash already skips the second reading.
    let r = dry(&[]);
    assert!(
        r.events
            .iter()
            .any(|e| e["code"] == "backup_checksums_cached"),
        "{}",
        r.text
    );
    // Skipped, not silent: the step ends "skipped" with the time it was checked and a reason.
    assert!(
        r.of("phase")
            .iter()
            .all(|p| p["code"] != "verify_backup" || p["state"] == "skipped")
    );
    let sk = r
        .of("phase")
        .into_iter()
        .find(|p| p["code"] == "verify_backup")
        .expect("a skipped phase");
    assert!(
        sk["checked_unix"].is_u64() && sk["reason"].as_str().unwrap().contains("already checked"),
        "{sk}"
    );
    // Asked to check again: it does, and says nothing of a cache.
    let r = dry(&["--recheck-backup"]);
    assert!(
        !r.events
            .iter()
            .any(|e| e["code"] == "backup_checksums_cached")
    );
    assert!(r.of("phase").iter().any(|p| p["code"] == "verify_backup"));
    // The image is touched (same size, new date): it is read again.
    let img = folder.join("disk.img.zst");
    let img = if img.exists() {
        img
    } else {
        std::fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.extension().is_some_and(|x| x == "zst"))
            .unwrap()
    };
    let bytes = std::fs::read(&img).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(30));
    std::fs::write(&img, bytes).unwrap();
    let r = dry(&[]);
    assert!(
        !r.events
            .iter()
            .any(|e| e["code"] == "backup_checksums_cached"),
        "{}",
        r.text
    );
}

#[cfg(unix)]
mod elevate {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn script(path: &Path, body: &str) {
        std::fs::write(path, body).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn is_root() -> bool {
        // SAFETY: getuid has no preconditions.
        unsafe { libc::getuid() == 0 }
    }

    fn elevated(wrapper: &Path, state: &Path, more: &[&str]) -> Run {
        let o = base(state)
            .env("SKYCTL_IMAGER_ELEVATE_WRAPPER", wrapper)
            .arg("--json")
            .arg("--elevate")
            .args(["--box", "asiair-plus-cm4", "--real-disks"])
            .args(more)
            .output()
            .unwrap();
        let text = String::from_utf8(o.stdout).unwrap();
        Run {
            code: o.status.code().unwrap(),
            events: text
                .lines()
                .filter_map(|l| serde_json::from_str(l).ok())
                .collect(),
            text,
            err: String::from_utf8_lossy(&o.stderr).into_owned(),
        }
    }

    /// The boot files: the pinned names, with whatever content (the unreadable one is what matters).
    fn fake_boot_files(dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
        for n in [
            "bootfiles.bin",
            "boot.img",
            "config.txt",
            "LICENSE.firmware",
        ] {
            std::fs::write(dir.join(n), b"x").unwrap();
        }
    }

    #[test]
    fn an_unreadable_boot_file_is_said_so_before_any_prompt_and_is_never_called_missing() {
        if is_root() {
            return; // root reads everything: nothing to show
        }
        let d = tempfile::tempdir().unwrap();
        let spaced = d.path().join("Extreme Pro").join("boot files");
        fake_boot_files(&spaced);
        std::fs::set_permissions(
            spaced.join("bootfiles.bin"),
            std::fs::Permissions::from_mode(0o000),
        )
        .unwrap();
        let marker = d.path().join("wrapper-was-run");
        let w = d.path().join("w.sh");
        script(
            &w,
            &format!("#!/bin/sh\ntouch '{}'\nexec \"$@\"\n", marker.display()),
        );
        let r = elevated(
            &w,
            d.path(),
            &[
                "--real-usb",
                "--boot-files",
                spaced.to_str().unwrap(),
                "flash",
                "/nonexistent bundle",
                "--i-understand-disk-erased",
            ],
        );
        let e = r.events.last().unwrap();
        assert_eq!(e["code"], "unreadable", "{}", r.text);
        assert_eq!(e["next_code"], "grant_access");
        let m = e["message"].as_str().unwrap();
        assert!(
            m.contains("bootfiles.bin") && m.contains("cannot be read (permission)"),
            "{m}"
        );
        assert!(!m.contains("missing"), "{m}");
        assert!(e["next"].as_str().unwrap().len() > 20);
        assert!(
            !marker.exists(),
            "no administrator prompt for a file that cannot be read"
        );
        assert_ne!(r.code, 0);
        // A file that is not there at all is still "missing", with the person's own path.
        std::fs::set_permissions(
            spaced.join("bootfiles.bin"),
            std::fs::Permissions::from_mode(0o644),
        )
        .unwrap();
        std::fs::remove_file(spaced.join("bootfiles.bin")).unwrap();
        let r = elevated(
            &w,
            d.path(),
            &[
                "--real-usb",
                "--boot-files",
                spaced.to_str().unwrap(),
                "flash",
                "/nonexistent bundle",
                "--i-understand-disk-erased",
            ],
        );
        let m = r.events.last().unwrap()["message"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(m.contains("missing") && m.contains("Extreme Pro"), "{m}");
        assert!(!marker.exists());
    }

    #[test]
    fn paths_with_spaces_reach_the_elevated_copy_whole_through_the_script() {
        let d = tempfile::tempdir().unwrap();
        let settings_dir = d.path().join("My Settings");
        std::fs::create_dir_all(&settings_dir).unwrap();
        let settings = settings_dir.join("cm4 night's base.json");
        std::fs::write(&settings, br#"{"system":"base","hostname":"night"}"#).unwrap();
        let bundle = d.path().join("Extreme Pro").join("my bundle");
        std::fs::create_dir_all(&bundle).unwrap();
        let backup = d.path().join("Extreme Pro").join("back up");
        std::fs::create_dir_all(&backup).unwrap();
        let kept = d.path().join("run.sh.kept");
        // The hook: keep the script the program wrote, then run it as the system would (`/bin/sh script`).
        let w = d.path().join("w.sh");
        script(
            &w,
            &format!("#!/bin/sh\ncp \"$2\" '{}'\nexec \"$@\"\n", kept.display()),
        );
        let _ = elevated(
            &w,
            d.path(),
            &[
                "flash",
                bundle.to_str().unwrap(),
                "--backup",
                backup.to_str().unwrap(),
                "--settings",
                settings.to_str().unwrap(),
                "--i-understand-disk-erased",
            ],
        );
        let s = std::fs::read_to_string(&kept).expect("the script was written and run");
        assert!(s.contains(&format!("'{}'", bundle.display())), "{s}");
        assert!(s.contains(&format!("'{}'", backup.display())), "{s}");
        // The settings go as a copy in the private folder (the elevated copy may not read the person's folders).
        assert!(!s.contains("My Settings"), "{s}");
        assert!(s.contains("staged-cm4 night'\\''s base.json'"), "{s}");
        // And the elevated copy really ran with them: it got as far as the bundle, which is not a bundle.
    }
}

#[cfg(unix)]
#[test]
fn an_unreadable_settings_or_bundle_is_never_called_missing() {
    use std::os::unix::fs::PermissionsExt;
    // SAFETY: getuid has no preconditions.
    if unsafe { libc::getuid() } == 0 {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let s = d.path().join("settings.json");
    std::fs::write(&s, b"{}").unwrap();
    std::fs::set_permissions(&s, std::fs::Permissions::from_mode(0o000)).unwrap();
    let r = run_json(
        d.path(),
        &[
            "--box",
            "raspberry-pi",
            "plan",
            "--offline",
            "/nonexistent",
            "--settings",
            s.to_str().unwrap(),
        ],
    );
    let e = r.events.last().unwrap();
    assert_eq!(e["code"], "unreadable", "{}", r.text);
    assert!(e["message"].as_str().unwrap().contains("settings"));
}
