//! The library, `identify` and the library's gate, driven as a program against simulated disks.
//! Serials here are invented. Nothing real is touched.

use serde_json::{Value, json};
use skyctl_imager_core::{diskbundle, synth};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const MIB: u64 = 1 << 20;
const SERIAL: &str = "7c3e91d2";

struct Run {
    code: i32,
    events: Vec<Value>,
    text: String,
}

impl Run {
    fn last(&self) -> &Value {
        self.events.last().expect("an event")
    }
    fn of(&self, kind: &str) -> Vec<&Value> {
        self.events.iter().filter(|e| e["event"] == kind).collect()
    }
    fn has_info(&self, code: &str) -> bool {
        self.events.iter().any(|e| e["code"] == code)
    }
}

struct Env {
    dir: tempfile::TempDir,
}

impl Env {
    fn new() -> Env {
        Env {
            dir: tempfile::tempdir().unwrap(),
        }
    }
    fn p(&self, n: &str) -> PathBuf {
        self.dir.path().join(n)
    }
    fn state(&self) -> PathBuf {
        self.p("state")
    }
    fn lib(&self) -> PathBuf {
        self.p("lib")
    }
    fn run(&self, args: &[&str]) -> Run {
        let o = Command::new(env!("CARGO_BIN_EXE_skyctl-imager"))
            .env("SKYCTL_IMAGER_EXPERT_BOXES", "1")
            .arg("--json")
            .args(args)
            .env("SKYCTL_IMAGER_HOME", self.p("home"))
            .env("SKYCTL_IMAGER_STATE", self.state())
            .env_remove("SKYCTL_IMAGER_LIBRARY")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let text = String::from_utf8(o.stdout).unwrap();
        let events = text
            .lines()
            .map(|l| {
                serde_json::from_str::<Value>(l).unwrap_or_else(|e| panic!("not JSON: {l}: {e}"))
            })
            .collect();
        let r = Run {
            code: o.status.code().unwrap(),
            events,
            text,
        };
        assert_plan_settled(&r);
        r
    }
    fn libcmd(&self, args: &[&str]) -> Run {
        let lib = self.lib();
        self.run(&[&["--library", lib.to_str().unwrap()][..], args].concat())
    }
}

/// Every item of a `run_plan` ends done or skipped with a reason; a failed run may leave open only
/// the step it stopped in.
fn assert_plan_settled(r: &Run) {
    let Some(plan) = r.of("run_plan").first().copied() else {
        return;
    };
    let phases = r.of("phase");
    let finished = |code: &str| {
        phases.iter().any(|p| {
            p["code"] == code
                && (p["state"] == "skipped" && p["reason"].as_str().is_some_and(|x| !x.is_empty())
                    || p["state"] == "done")
        })
    };
    let began = |code: &str| phases.iter().any(|p| p["code"] == code);
    let ended_ok = r.events.last().is_some_and(|e| e["event"] == "result");
    for s in plan["steps"].as_array().unwrap() {
        let code = s["code"].as_str().unwrap();
        if ended_ok {
            assert!(finished(code), "plan item {code} never ended: {}", r.text);
        } else if began(code) {
            let last = phases
                .iter()
                .rev()
                .find(|p| p["state"] == "start")
                .map(|p| p["code"].clone());
            assert!(
                finished(code) || last.is_some_and(|l| l == code),
                "plan item {code} left open: {}",
                r.text
            );
        }
    }
}

fn bundle(dir: &Path) -> PathBuf {
    let d = dir.join("bundle");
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
    diskbundle::write_dir(
        &d,
        "asiair-plus-cm4",
        "rpiboot-usb-disk",
        true,
        "0.1.0",
        4 * MIB,
        &parts,
        "seed",
    )
    .unwrap();
    d
}

/// A spec: the module's disk (hidden until the step, unless `visible`), the module's ids.
fn spec(e: &Env, serial: Option<&str>, visible: bool) -> PathBuf {
    let path = e.p("spec.json");
    let mut v = json!({"size_bounds":[6*MIB, 64*MIB],"disks":[
        {"id":"/dev/sim-system","path":"system.img","size_bytes":8*MIB,"model":"Internal SSD","bus":"nvme","removable":false,"internal":true,"system":true,
         "mounts":[{"volume":"/dev/sim-system-1","mount_point":"/"}]},
        {"id":"/dev/sim-emmc","path":"emmc.img","size_bytes":8*MIB,"model":"Linux RPi-MSD- 0001","bus":"usb","removable":true,"appears_after_rpiboot":!visible}]});
    if let Some(s) = serial {
        v["board"] = json!({"serial": s, "mac": "d8:3a:dd:00:11:22"});
    }
    std::fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
    if !e.p("system.img").exists() {
        std::fs::write(e.p("system.img"), vec![0xABu8; 8 * MIB as usize]).unwrap();
    }
    path
}

fn set_disk(e: &Env, bytes: &[u8]) {
    std::fs::write(e.p("emmc.img"), bytes).unwrap();
}
fn disk(e: &Env) -> Vec<u8> {
    std::fs::read(e.p("emmc.img")).unwrap()
}
fn stock() -> Vec<u8> {
    synth::stock_cm4(&Default::default())
}
fn ours() -> Vec<u8> {
    synth::ours_cm4(
        "NIGHTBASE_BOX=asiair-plus-cm4\nNIGHTBASE_VERSION=2026.12.1\nNIGHTBASE_COMMIT=abcdef1234\n",
    )
}

fn flash(e: &Env, extra: &[&str]) -> Run {
    let sp = e.p("spec.json");
    let b = bundle(e.dir.path());
    let lib = e.lib();
    let mut args = vec![
        "--box",
        "asiair-plus-cm4",
        "--sim-disks",
        sp.to_str().unwrap(),
        "--wait",
        "3",
        "--library",
        lib.to_str().unwrap(),
        "flash",
        b.to_str().unwrap(),
        "--i-understand-disk-erased",
        "--gate-pause",
        "0",
    ];
    args.extend_from_slice(extra);
    e.run(&args)
}

fn identify(e: &Env) -> Run {
    let sp = e.p("spec.json");
    let lib = e.lib();
    e.run(&[
        "--box",
        "asiair-plus-cm4",
        "--sim-disks",
        sp.to_str().unwrap(),
        "--wait",
        "3",
        "--library",
        lib.to_str().unwrap(),
        "identify",
    ])
}

fn written(e: &Env) -> bool {
    disk(e)[MIB as usize..MIB as usize + 16] == vec![0xB1u8; 16]
}

fn board_key() -> String {
    format!("cm4:serial:{SERIAL}")
}

fn board(e: &Env) -> Value {
    let r = e.libcmd(&["library", "show", &board_key()]);
    assert_eq!(r.code, 0, "{}", r.text);
    r.last().clone()
}

#[test]
fn a_library_is_made_listed_and_a_missing_one_is_never_made_silently() {
    let e = Env::new();
    let r = e.run(&["library", "init", e.lib().to_str().unwrap()]);
    assert_eq!(r.code, 0, "{}", r.text);
    assert!(r.last()["library_id"].as_str().unwrap().starts_with("lib-"));
    let r = e.libcmd(&["library", "list"]);
    assert_eq!(r.code, 0);
    assert_eq!(r.last()["boards"].as_array().unwrap().len(), 0);
    let r = e.run(&[
        "--library",
        e.p("nowhere").to_str().unwrap(),
        "library",
        "list",
    ]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (1, Some("library_missing"))
    );
    assert!(!e.p("nowhere").exists());
    let r = e.run(&["library", "list"]);
    assert_eq!(r.last()["code"], "library_missing");
}

#[test]
fn identify_reads_the_serial_and_shows_only_its_last_four() {
    let e = Env::new();
    spec(&e, Some(SERIAL), false);
    set_disk(&e, &stock());
    e.run(&["library", "init", e.lib().to_str().unwrap()]);
    let r = identify(&e);
    assert_eq!(r.code, 0, "{}", r.text);
    let v = r.last();
    assert_eq!(v["known"], false);
    assert_eq!(v["last4"], "91d2");
    assert_eq!(v["board_key"], board_key());
    assert_eq!(v["plan"]["way_back"], false);
    assert!(v["token"].as_str().is_some_and(|t| t.len() == 24));
    // Nothing but the result carries the serial.
    for ev in &r.events[..r.events.len() - 1] {
        assert!(!ev.to_string().contains(SERIAL), "{ev}");
    }
    assert!(r.has_info("rpiboot_ids"));
    // It wrote nothing to the box, and made no record.
    assert_eq!(disk(&e), stock());
    assert!(
        e.libcmd(&["library", "list"]).last()["boards"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_factory_system_is_backed_up_the_first_time_and_our_own_never() {
    let e = Env::new();
    spec(&e, Some(SERIAL), false);
    set_disk(&e, &stock());
    e.run(&["library", "init", e.lib().to_str().unwrap()]);

    // First time: the factory system is backed up (and checked), its firmware kept, then the write.
    let r = flash(&e, &[]);
    assert_eq!(r.code, 0, "{}", r.text);
    assert!(written(&e));
    assert_eq!(r.last()["library"]["backup"]["kind"], "stock");
    assert_eq!(r.last()["library"]["class_before"], "stock");
    let b = board(&e);
    assert_eq!(b["board_key"], board_key());
    assert_eq!(b["backups"].as_array().unwrap().len(), 1);
    assert_eq!(b["backups"][0]["kind"], "stock");
    assert_eq!(b["backups"][0]["checks"], "pass");
    assert_eq!(b["firmware"][0]["seed_name"], "renesas_usb_fw.mem");
    let events: Vec<&str> = b["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["event"].as_str().unwrap())
        .collect();
    assert_eq!(events, ["seen", "backup", "write"]);
    assert!(b["history"][2]["verified"] == true);
    assert!(b["history"][2]["system"].as_str().is_some());
    // The library's own folder holds it; nothing is left in the staging folder.
    assert!(
        std::fs::read_dir(e.lib().join("cache/incoming"))
            .unwrap()
            .next()
            .is_none()
    );

    // Later our own system is on it: no new backup, straight to the write.
    set_disk(&e, &ours());
    let r = flash(&e, &[]);
    assert_eq!(r.code, 0, "{}", r.text);
    assert!(written(&e));
    assert_eq!(r.last()["library"]["backup"]["skipped"], "ours");
    assert_eq!(r.last()["library"]["class_before"], "ours");
    assert!(
        r.of("phase")
            .iter()
            .any(|p| p["code"] == "backup" && p["state"] == "skipped")
    );
    let b = board(&e);
    assert_eq!(
        b["backups"].as_array().unwrap().len(),
        1,
        "a system of ours is never backed up"
    );
    let last = b["history"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["event"], "write");
    assert_eq!(last["before"]["class"], "ours");
    assert!(
        last["before"]["system"]
            .as_str()
            .unwrap()
            .contains("2026.12.1")
    );
    // The password-free history keeps no secret.
    assert!(!b["history"].to_string().contains("password"));
}

#[test]
fn no_factory_backup_and_a_disk_that_is_not_the_factory_system_stops() {
    let e = Env::new();
    spec(&e, Some(SERIAL), false);
    e.run(&["library", "init", e.lib().to_str().unwrap()]);
    for (name, bytes) in [
        ("ours", ours()),
        ("other", vec![0xABu8; 8 * MIB as usize]),
        ("blank", vec![0u8; 8 * MIB as usize]),
    ] {
        set_disk(&e, &bytes);
        let r = flash(&e, &[]);
        assert_eq!(
            (r.code, r.last()["code"].as_str()),
            (2, Some("no_way_back_to_factory")),
            "{name}: {}",
            r.text
        );
        assert_eq!(disk(&e), bytes, "{name}: nothing was written");
    }
    // With the person's flag it goes on, says so, and records it.
    set_disk(&e, &ours());
    let r = flash(&e, &["--i-understand-no-way-back-to-factory"]);
    assert_eq!(r.code, 0, "{}", r.text);
    assert!(written(&e));
    assert_eq!(r.last()["library"]["no_way_back"], true);
    assert!(r.has_info("no_way_back_to_factory"));
    assert!(board(&e)["backups"].as_array().unwrap().is_empty());
}

#[test]
fn any_other_disk_is_offered_a_backup_that_can_be_declined() {
    let e = Env::new();
    spec(&e, Some(SERIAL), false);
    set_disk(&e, &stock());
    e.run(&["library", "init", e.lib().to_str().unwrap()]);
    assert_eq!(flash(&e, &[]).code, 0);
    // Something that is neither the factory system nor ours: a backup of it is made (kind other).
    let other = vec![0xABu8; 8 * MIB as usize];
    set_disk(&e, &other);
    let r = flash(&e, &[]);
    assert_eq!(r.code, 0, "{}", r.text);
    assert_eq!(r.last()["library"]["backup"]["kind"], "other");
    let b = board(&e);
    assert_eq!(b["backups"].as_array().unwrap().len(), 2);
    assert_eq!(
        b["stock_backup"], b["backups"][0]["id"],
        "the factory system backup stays the way back"
    );
    // Declined with --backup-mode never.
    set_disk(&e, &other);
    let r = flash(&e, &["--backup-mode", "never"]);
    assert_eq!(r.code, 0, "{}", r.text);
    assert_eq!(r.last()["library"]["backup"]["skipped"], "declined");
    assert_eq!(board(&e)["backups"].as_array().unwrap().len(), 2);
    // `never` cannot skip the only chance to save the factory system (a new board).
    let e2 = Env::new();
    spec(&e2, Some("55556666"), false);
    set_disk(&e2, &stock());
    e2.run(&["library", "init", e2.lib().to_str().unwrap()]);
    let r = flash(&e2, &["--backup-mode", "never"]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (2, Some("backup_required"))
    );
    assert_eq!(disk(&e2), stock());
}

#[test]
fn a_changed_factory_system_is_offered_a_new_backup_and_the_old_one_is_kept() {
    let e = Env::new();
    spec(&e, Some(SERIAL), false);
    set_disk(&e, &stock());
    e.run(&["library", "init", e.lib().to_str().unwrap()]);
    assert_eq!(flash(&e, &[]).code, 0);
    let mut changed = stock();
    changed[440] ^= 0xFF; // the first sectors change (the disk was repartitioned by an update)
    set_disk(&e, &changed);
    let r = flash(&e, &[]);
    assert_eq!(r.code, 0, "{}", r.text);
    assert_eq!(r.last()["library"]["backup"]["kind"], "stock");
    assert_eq!(board(&e)["backups"].as_array().unwrap().len(), 2);
}

#[test]
fn a_factory_backup_goes_back_only_to_its_own_board() {
    let e = Env::new();
    spec(&e, Some(SERIAL), false);
    set_disk(&e, &stock());
    e.run(&["library", "init", e.lib().to_str().unwrap()]);
    assert_eq!(flash(&e, &[]).code, 0);
    let id = board(&e)["backups"][0]["id"].as_str().unwrap().to_string();
    let folder = e
        .lib()
        .join("boards")
        .join(format!("cm4-serial-{SERIAL}"))
        .join("backups")
        .join(&id);
    let sp = e.p("spec.json");
    let lib = e.lib();
    let base = |s: &str| -> Vec<String> {
        [
            "--box",
            "asiair-plus-cm4",
            "--sim-disks",
            sp.to_str().unwrap(),
            "--wait",
            "3",
            "--library",
            lib.to_str().unwrap(),
            "restore",
        ]
        .iter()
        .map(|x| x.to_string())
        .chain([s.to_string()])
        .collect()
    };
    // Another board's module is connected: refused, no override, nothing written.
    spec(&e, Some("99998888"), false);
    set_disk(&e, &ours());
    let mut args = base(folder.to_str().unwrap());
    args.push("--i-understand-disk-erased".into());
    let a: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let r = e.run(&a);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (2, Some("wrong_board")),
        "{}",
        r.text
    );
    assert_eq!(disk(&e), ours());
    assert!(
        !r.text.contains("99998888") && !r.text.contains(SERIAL),
        "serials are not printed"
    );
    // The right board: put back, byte for byte, with --stock.
    spec(&e, Some(SERIAL), false);
    let r = e.run(&[
        "--box",
        "asiair-plus-cm4",
        "--sim-disks",
        sp.to_str().unwrap(),
        "--wait",
        "3",
        "--library",
        lib.to_str().unwrap(),
        "restore",
        "--stock",
        "--board",
        &board_key(),
        "--i-understand-disk-erased",
    ]);
    assert_eq!(r.code, 0, "{}", r.text);
    assert_eq!(disk(&e), stock());
    assert_eq!(
        board(&e)["history"].as_array().unwrap().last().unwrap()["event"],
        "restore"
    );
    // --stock for a board with no backup says so.
    let r = e.run(&[
        "--box",
        "asiair-plus-cm4",
        "--sim-disks",
        sp.to_str().unwrap(),
        "--library",
        lib.to_str().unwrap(),
        "restore",
        "--stock",
        "--board",
        "cm4:serial:00001111",
        "--i-understand-disk-erased",
    ]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (2, Some("settings")),
        "{}",
        r.text
    );
}

#[test]
fn the_identify_token_skips_the_step_and_a_changed_box_is_refused() {
    let e = Env::new();
    spec(&e, Some(SERIAL), false);
    set_disk(&e, &stock());
    e.run(&["library", "init", e.lib().to_str().unwrap()]);
    let id = identify(&e);
    let tok = id.last()["token"].as_str().unwrap().to_string();
    // The gadget is running now: the next command sees the disk already there, with no step.
    spec(&e, None, true);
    let r = flash(&e, &["--identified", &tok]);
    assert_eq!(r.code, 0, "{}", r.text);
    assert!(written(&e));
    assert!(r.has_info("identified_token"));
    assert!(
        r.of("phase")
            .iter()
            .any(|p| p["code"] == "wait_box" && p["state"] == "skipped")
    );
    assert_eq!(
        board(&e)["backups"].as_array().unwrap().len(),
        1,
        "the new board's factory system was backed up"
    );
    // A token nobody made, and one whose disk is not there any more.
    set_disk(&e, &stock());
    let r = flash(&e, &["--identified", "00112233445566778899aabb"]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (1, Some("board_changed"))
    );
    assert!(!written(&e));
    spec(&e, Some(SERIAL), false); // hidden again: the gadget is gone
    let r = flash(&e, &["--identified", &tok]);
    assert_eq!(r.last()["code"], "board_changed");
}

#[test]
fn a_board_that_does_not_say_who_it_is_is_backed_up_in_the_run() {
    let e = Env::new();
    spec(&e, None, false);
    set_disk(&e, &stock());
    e.run(&["library", "init", e.lib().to_str().unwrap()]);
    let r = flash(&e, &[]);
    assert_eq!(r.code, 0, "{}", r.text);
    assert!(r.has_info("unidentified"));
    assert!(written(&e));
    assert_eq!(r.last()["library"]["unidentified"], true);
    let l = e.libcmd(&["library", "list"]);
    assert!(l.last()["boards"].as_array().unwrap().is_empty());
    assert_eq!(l.last()["not_linked"].as_array().unwrap().len(), 1);
    // Tied by hand: the board's key and the backup's code.
    let name = l.last()["not_linked"][0]["name"]
        .as_str()
        .unwrap()
        .to_string();
    let r = e.libcmd(&[
        "library",
        "bind",
        &name,
        "--board",
        &board_key(),
        "--confirm",
        "00000000",
    ]);
    assert_eq!(r.code, 2, "a wrong code is refused: {}", r.text);
}

#[test]
fn check_and_forget_guard_the_only_way_back() {
    let e = Env::new();
    spec(&e, Some(SERIAL), false);
    set_disk(&e, &stock());
    e.run(&["library", "init", e.lib().to_str().unwrap()]);
    assert_eq!(flash(&e, &[]).code, 0);
    let r = e.libcmd(&["library", "check"]);
    assert_eq!(r.code, 0, "{}", r.text);
    assert_eq!(r.last()["all_ok"], true);
    let id = board(&e)["backups"][0]["id"].as_str().unwrap().to_string();
    let r = e.libcmd(&["library", "forget", &id]);
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (2, Some("no_way_back_to_factory"))
    );
    let r = e.libcmd(&["library", "list"]);
    assert_eq!(r.last()["boards"][0]["last4"], "91d2");
    let r = e.libcmd(&[
        "library",
        "forget",
        &id,
        "--i-understand-no-way-back-to-factory",
    ]);
    assert_eq!(r.code, 0, "{}", r.text);
}

#[test]
fn adopt_brings_in_the_factory_backup_and_ignores_ours() {
    let e = Env::new();
    e.run(&["library", "init", e.lib().to_str().unwrap()]);
    let home = e.p("Documents");
    for (n, img, id) in [
        ("cm4-stock", stock(), "ab12cd34"),
        ("cm4-ours", ours(), "ffff0000"),
    ] {
        let f = home.join("Backups").join(n);
        let mut rec = synth::write_backup(&f, "asiair-plus-cm4", &img);
        rec.identity = id.repeat(4);
        std::fs::write(f.join("backup.json"), serde_json::to_vec(&rec).unwrap()).unwrap();
    }
    let r = e.libcmd(&["library", "adopt", home.to_str().unwrap()]);
    assert_eq!(r.code, 0, "{}", r.text);
    assert_eq!(r.last()["report"]["backups"].as_array().unwrap().len(), 1);
    assert_eq!(r.last()["report"]["ours_ignored"], 1);
    assert!(home.join("Backups/cm4-ours/backup.json").exists());
    let l = e.libcmd(&["library", "list"]);
    assert_eq!(l.last()["not_linked"].as_array().unwrap().len(), 1);
    assert!(
        !l.text.contains("cm4-ours"),
        "our own backups are never shown"
    );
    // Tied by hand.
    let r = e.libcmd(&[
        "library",
        "bind",
        "cm4-stock",
        "--board",
        &board_key(),
        "--confirm",
        "ab12cd34",
    ]);
    assert_eq!(r.code, 0, "{}", r.text);
    let b = board(&e);
    assert_eq!(b["backups"][0]["bound_by"], "person");
    assert_eq!(b["stock_backup"], b["backups"][0]["id"]);
}

#[test]
fn the_old_way_still_works_without_a_library() {
    let e = Env::new();
    spec(&e, Some(SERIAL), false);
    set_disk(&e, &stock());
    let sp = e.p("spec.json");
    let b = bundle(e.dir.path());
    let out = e.p("backups");
    let r = e.run(&[
        "--box",
        "asiair-plus-cm4",
        "--sim-disks",
        sp.to_str().unwrap(),
        "--wait",
        "3",
        "flash",
        b.to_str().unwrap(),
        "--i-understand-disk-erased",
        "--gate-pause",
        "0",
        "--backup-to",
        out.to_str().unwrap(),
    ]);
    assert_eq!(r.code, 0, "{}", r.text);
    assert!(written(&e));
    assert!(r.last().get("library").is_none());
}

fn import_args<'a>(e: &'a Env, file: &'a str, extra: &'a [&'a str]) -> Vec<String> {
    let sp = e.p("spec.json");
    let lib = e.lib();
    let mut v: Vec<String> = [
        "--box",
        "asiair-plus-cm4",
        "--sim-disks",
        sp.to_str().unwrap(),
        "--library",
        lib.to_str().unwrap(),
        "library",
        "import",
        file,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    v.extend(extra.iter().map(|s| s.to_string()));
    v
}

fn run_owned(e: &Env, args: &[String]) -> Run {
    let a: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    e.run(&a)
}

#[test]
fn an_imported_backup_is_marked_and_stands_in_for_the_factory_backup() {
    let e = Env::new();
    spec(&e, Some(SERIAL), false);
    e.run(&["library", "init", e.lib().to_str().unwrap()]);
    let img = e.p("mine.img");
    std::fs::write(&img, stock()).unwrap();
    let f = img.to_str().unwrap();
    // A wrong board key is not a board key.
    let r = run_owned(&e, &import_args(&e, f, &["--board", "nonsense"]));
    assert_eq!(r.code, 2, "{}", r.text);
    let key = board_key();
    let r = run_owned(&e, &import_args(&e, f, &["--board", &key]));
    assert_eq!(r.code, 0, "{}", r.text);
    let last = r.last();
    assert_eq!(last["event"], "result");
    assert_eq!(last["imported"], true);
    assert_eq!(last["label"], "Imported: not made by SkyCtl Imager");
    assert!(r.text.contains("Imported: not made by SkyCtl Imager"));
    let checks = last["report"]["checks"].as_array().unwrap();
    for id in [
        "size",
        "partition_table",
        "layout",
        "looks_stock",
        "checksums",
    ] {
        assert!(
            checks.iter().any(|c| c["id"] == id && c["ok"] == true),
            "{id}"
        );
    }
    let b = board(&e);
    assert_eq!(b["backups"][0]["origin"], "imported");
    assert_eq!(b["backups"][0]["kind"], "stock");
    assert_eq!(b["firmware"][0]["seed_name"], "renesas_usb_fw.mem");
    assert!(img.exists(), "the person's file stays where it was");
    // With it in the library, our own system on the disk is written with no warning and no new backup.
    set_disk(&e, &ours());
    let r = flash(&e, &[]);
    assert_eq!(r.code, 0, "{}", r.text);
    assert_eq!(r.last()["library"]["backup"]["skipped"], "ours");
    assert!(!r.has_info("no_way_back_to_factory"));
    assert!(r.last()["library"]["firmware"][0] == "renesas_usb_fw.mem");
}

#[test]
fn an_import_that_is_not_the_factory_system_is_refused_naming_the_check() {
    let e = Env::new();
    spec(&e, Some(SERIAL), false);
    e.run(&["library", "init", e.lib().to_str().unwrap()]);
    let img = e.p("ours.img");
    std::fs::write(&img, ours()).unwrap();
    let r = run_owned(
        &e,
        &import_args(&e, img.to_str().unwrap(), &["--board", &board_key()]),
    );
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (1, Some("image_bad")),
        "{}",
        r.text
    );
    assert!(
        r.last()["message"]
            .as_str()
            .unwrap()
            .contains("looks_stock")
    );
    assert!(
        r.last()["message"]
            .as_str()
            .unwrap()
            .contains("our systems")
    );
    let l = e.libcmd(&["library", "list"]);
    assert!(l.last()["boards"].as_array().unwrap().is_empty());
    assert!(l.last()["not_linked"].as_array().unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn the_list_says_what_keeping_identical_files_once_saved() {
    let e = Env::new();
    spec(&e, Some(SERIAL), false);
    e.run(&["library", "init", e.lib().to_str().unwrap()]);
    let img = e.p("mine.img");
    std::fs::write(&img, stock()).unwrap();
    for k in ["cm4:serial:aa000001", "cm4:serial:bb000002"] {
        let r = run_owned(&e, &import_args(&e, img.to_str().unwrap(), &["--board", k]));
        assert_eq!(r.code, 0, "{}", r.text);
    }
    let l = e.libcmd(&["library", "list"]);
    let saved = l.last()["space_saved_bytes"].as_u64().unwrap();
    let logical = l.last()["space_logical_bytes"].as_u64().unwrap();
    assert!(saved > 0 && saved < logical, "{saved} of {logical}");
}

#[test]
fn two_boxes_in_boot_mode_are_refused_before_anything_is_read() {
    let e = Env::new();
    let sp = spec(&e, Some(SERIAL), false);
    let mut v: Value = serde_json::from_slice(&std::fs::read(&sp).unwrap()).unwrap();
    v["boxes"] = json!(2);
    std::fs::write(&sp, serde_json::to_vec(&v).unwrap()).unwrap();
    set_disk(&e, &stock());
    e.run(&["library", "init", e.lib().to_str().unwrap()]);
    let r = identify(&e);
    assert_eq!((r.code, r.last()["code"].as_str()), (2, Some("two_boxes")));
    let b = bundle(e.dir.path());
    let _ = b;
    let r = flash(&e, &[]);
    assert_eq!((r.code, r.last()["code"].as_str()), (2, Some("two_boxes")));
    assert!(!written(&e));
    let l = e.libcmd(&["library", "list"]);
    assert!(
        l.last()["boards"].as_array().unwrap().is_empty(),
        "nothing was recorded"
    );
}

#[test]
fn the_firmware_is_taken_from_our_own_system_on_the_disk_when_the_library_has_none() {
    let e = Env::new();
    spec(&e, Some(SERIAL), false);
    e.run(&["library", "init", e.lib().to_str().unwrap()]);
    // One of our systems whose seed already holds the firmware.
    let b = skyctl_imager_core::boxdef::find("asiair-plus-cm4").unwrap();
    let s = skyctl_imager_core::seed::Settings {
        system: "base".into(),
        hostname: "box".into(),
        user_name: "astro".into(),
        user_password: "correct horse battery".into(),
        ..Default::default()
    };
    let seed = skyctl_imager_core::seed::build_disk(
        b,
        &s,
        &[(
            "renesas_usb_fw.mem".to_string(),
            synth::synthetic_firmware(),
        )],
    )
    .unwrap();
    let mut d = ours();
    d[3 * MIB as usize..3 * MIB as usize + seed.len()].copy_from_slice(&seed);
    set_disk(&e, &d);
    let r = flash(&e, &["--i-understand-no-way-back-to-factory"]);
    assert_eq!(r.code, 0, "{}", r.text);
    assert!(r.has_info("firmware_from_disk"), "{}", r.text);
    let b = board(&e);
    assert_eq!(b["firmware"][0]["seed_name"], "renesas_usb_fw.mem");
    assert_eq!(b["firmware"][0]["from_backup"], "our system on the disk");
}

/// The firmware bytes the seed on the emulated disk holds, by name.
fn seed_firmware(e: &Env) -> Vec<(String, Vec<u8>)> {
    let d = disk(e);
    let at = 3 * MIB as usize;
    skyctl_imager_core::seed::read_on_disk(&d[at..at + MIB as usize / 2])
        .map(|s| s.firmware)
        .unwrap_or_default()
}

fn other_firmware() -> Vec<u8> {
    let mut v = synth::synthetic_firmware();
    v[0] ^= 0xFF;
    v
}

fn ours_with(path: &str, bytes: Vec<u8>) -> Vec<u8> {
    synth::ours_cm4_with_files(
        "NIGHTBASE_BOX=asiair-plus-cm4\nNIGHTBASE_VERSION=2026.12.1\nNIGHTBASE_COMMIT=abcdef1234\n",
        vec![(path.to_string(), bytes)],
    )
}

fn fw_settings(e: &Env) -> String {
    let settings = e.p("settings.json");
    std::fs::write(
        &settings,
        br#"{"system":"base","wifi_name":"Obs","wifi_password":"hunter2hunter2","country":"US","hostname":"night","user_password":"longenough1"}"#,
    )
    .unwrap();
    settings.to_str().unwrap().to_string()
}

const NO_WAY: &str = "--i-understand-no-way-back-to-factory";

#[test]
fn the_firmware_is_taken_from_the_root_of_our_system_on_the_disk() {
    for path in [
        "/usr/lib/firmware/renesas_usb_fw.mem",
        "/lib/firmware/renesas_usb_fw.mem",
    ] {
        let e = Env::new();
        spec(&e, Some(SERIAL), false);
        e.run(&["library", "init", e.lib().to_str().unwrap()]);
        set_disk(&e, &ours_with(path, synth::synthetic_firmware()));
        let st = fw_settings(&e);
        let r = flash(&e, &["--settings", &st, NO_WAY]);
        assert_eq!(r.code, 0, "{path}: {}", r.text);
        assert!(r.has_info("firmware_from_disk"), "{}", r.text);
        assert!(!r.text.contains("firmware_missing"), "{}", r.text);
        // Said in one line, with the hash and where it came from, never the bytes.
        assert!(
            r.text
                .contains("already on this unit's disk (its root partition)"),
            "{}",
            r.text
        );
        assert!(r.text.contains("13012 bytes, SHA-256 "), "{}", r.text);
        assert_eq!(
            seed_firmware(&e),
            vec![(
                "renesas_usb_fw.mem".to_string(),
                synth::synthetic_firmware()
            )]
        );
        assert_eq!(board(&e)["firmware"][0]["seed_name"], "renesas_usb_fw.mem");
        assert_eq!(
            board(&e)["firmware"][0]["from_backup"],
            "our system on the disk"
        );
        assert!(
            e.lib()
                .join("boards")
                .join(format!("cm4-serial-{SERIAL}"))
                .join("firmware")
                .join("renesas_usb_fw.mem")
                .is_file()
        );
    }
}

#[test]
fn our_system_with_no_firmware_on_it_is_firmware_missing_as_before() {
    let e = Env::new();
    spec(&e, Some(SERIAL), false);
    e.run(&["library", "init", e.lib().to_str().unwrap()]);
    set_disk(&e, &ours());
    let st = fw_settings(&e);
    let r = flash(&e, &["--settings", &st, NO_WAY]);
    assert_eq!(r.code, 0, "{}", r.text);
    assert!(r.text.contains("firmware_missing"), "{}", r.text);
    assert!(
        r.text
            .contains("SkyCtl OS install already on this unit's disk"),
        "{}",
        r.text
    );
    assert!(!r.has_info("firmware_from_disk"), "{}", r.text);
    assert!(seed_firmware(&e).is_empty());
}

#[test]
fn a_disk_that_is_not_our_system_is_never_read_for_firmware() {
    let e = Env::new();
    spec(&e, Some(SERIAL), false);
    e.run(&["library", "init", e.lib().to_str().unwrap()]);
    // Our layout and a firmware file, but the release file names another box: not ours.
    let d = synth::ours_cm4_with_files(
        "NIGHTBASE_BOX=raspberry-pi\n",
        vec![(
            "/usr/lib/firmware/renesas_usb_fw.mem".into(),
            synth::synthetic_firmware(),
        )],
    );
    set_disk(&e, &d);
    let st = fw_settings(&e);
    let r = flash(&e, &["--settings", &st, NO_WAY]);
    assert!(!r.has_info("firmware_from_disk"), "{}", r.text);
    assert!(seed_firmware(&e).is_empty(), "{}", r.text);
    assert!(board_firmware_is_empty(&e));
}

fn board_firmware_is_empty(e: &Env) -> bool {
    let r = e.libcmd(&["library", "show", &board_key()]);
    r.code != 0 || r.last()["firmware"].as_array().is_none_or(|a| a.is_empty())
}

#[test]
fn a_supplied_file_and_the_librarys_copy_come_before_the_one_on_the_disk() {
    let e = Env::new();
    spec(&e, Some(SERIAL), false);
    e.run(&["library", "init", e.lib().to_str().unwrap()]);
    let st = fw_settings(&e);
    let path = "/usr/lib/firmware/renesas_usb_fw.mem";
    // --firmware-file wins, and the disk's copy is not even taken.
    set_disk(&e, &ours_with(path, other_firmware()));
    let mine = e.p("renesas_usb_fw.mem");
    std::fs::write(&mine, synth::synthetic_firmware()).unwrap();
    let r = flash(
        &e,
        &[
            "--settings",
            &st,
            NO_WAY,
            "--firmware-file",
            mine.to_str().unwrap(),
        ],
    );
    assert_eq!(r.code, 0, "{}", r.text);
    assert!(r.text.contains("firmware_supplied"), "{}", r.text);
    assert!(!r.has_info("firmware_from_disk"), "{}", r.text);
    assert_eq!(seed_firmware(&e)[0].1, synth::synthetic_firmware());
    assert!(board_firmware_is_empty(&e));
    // The disk's copy is taken once and kept; a later flash with another copy on the disk uses
    // the library's.
    set_disk(&e, &ours_with(path, synth::synthetic_firmware()));
    let r = flash(&e, &["--settings", &st, NO_WAY]);
    assert!(r.has_info("firmware_from_disk"), "{}", r.text);
    set_disk(&e, &ours_with(path, other_firmware()));
    let r = flash(&e, &["--settings", &st, NO_WAY]);
    assert_eq!(r.code, 0, "{}", r.text);
    assert!(!r.has_info("firmware_from_disk"), "{}", r.text);
    assert_eq!(seed_firmware(&e)[0].1, synth::synthetic_firmware());
}

fn seed_names(e: &Env) -> Vec<String> {
    let d = disk(e);
    let at = 3 * MIB as usize;
    synth_seed_files(&d[at..at + MIB as usize / 2])
}

fn synth_seed_files(raw: &[u8]) -> Vec<String> {
    skyctl_imager_core::seed::parse_json(raw)
        .map(|(_, f)| f)
        .unwrap_or_default()
}

#[test]
fn a_boards_firmware_never_goes_to_another_board_but_a_supplied_file_can() {
    let e = Env::new();
    spec(&e, Some(SERIAL), false);
    set_disk(&e, &stock());
    e.run(&["library", "init", e.lib().to_str().unwrap()]);
    let settings = e.p("settings.json");
    std::fs::write(
        &settings,
        br#"{"system":"base","wifi_name":"Obs","wifi_password":"hunter2hunter2","country":"US","hostname":"night","user_password":"longenough1"}"#,
    )
    .unwrap();
    let st = settings.to_str().unwrap();
    // Board A: the factory system. Its own firmware is kept and used.
    let r = flash(&e, &["--settings", st]);
    assert_eq!(r.code, 0, "{}", r.text);
    assert!(seed_names(&e).contains(&"firmware/renesas_usb_fw.mem".to_string()));
    assert_eq!(board(&e)["firmware"][0]["seed_name"], "renesas_usb_fw.mem");
    let id = board(&e)["backups"][0]["id"].as_str().unwrap().to_string();
    let a_backup = e
        .lib()
        .join("boards")
        .join(format!("cm4-serial-{SERIAL}"))
        .join("backups")
        .join(&id);
    // A file at the top of the library (as an older layout had) is never read.
    std::fs::create_dir_all(e.lib().join("firmware")).unwrap();
    std::fs::write(
        e.lib().join("firmware").join("renesas_usb_fw.mem"),
        synth::synthetic_firmware(),
    )
    .unwrap();
    // Board B, the same box, a system of ours with no firmware in it.
    let sp = spec(&e, Some("99998888"), false);
    let mut v: Value = serde_json::from_slice(&std::fs::read(&sp).unwrap()).unwrap();
    v["board"]["mac"] = json!("d8:3a:dd:00:33:44");
    std::fs::write(&sp, serde_json::to_vec(&v).unwrap()).unwrap();
    set_disk(&e, &ours());
    let no_way = "--i-understand-no-way-back-to-factory";
    let r = flash(&e, &["--settings", st, no_way]);
    assert_eq!(r.code, 0, "{}", r.text);
    assert!(!seed_names(&e).contains(&"firmware/renesas_usb_fw.mem".to_string()));
    assert!(r.text.contains("firmware_missing"), "{}", r.text);
    // A's backup is of another unit: refused, nothing written.
    set_disk(&e, &ours());
    let before = disk(&e);
    let r = flash(
        &e,
        &[
            "--settings",
            st,
            no_way,
            "--firmware-from",
            a_backup.to_str().unwrap(),
        ],
    );
    assert_eq!(r.code, 2, "{}", r.text);
    assert!(r.text.contains("firmware_other_unit"), "{}", r.text);
    assert_eq!(disk(&e), before);
    // A file the person supplies is used as given, on this board, and not kept in the library.
    let mine = e.p("renesas_usb_fw.mem");
    std::fs::write(&mine, synth::synthetic_firmware()).unwrap();
    let r = flash(
        &e,
        &[
            "--settings",
            st,
            no_way,
            "--firmware-file",
            mine.to_str().unwrap(),
        ],
    );
    assert_eq!(r.code, 0, "{}", r.text);
    assert!(seed_names(&e).contains(&"firmware/renesas_usb_fw.mem".to_string()));
    assert!(r.text.contains("firmware_supplied"), "{}", r.text);
    let lb = e.libcmd(&["library", "show", "cm4:serial:99998888"]);
    assert!(lb.last()["firmware"].as_array().unwrap().is_empty());
}

/// The window runs `identify` as the person and `flash` through the administrator prompt: the token,
/// the write ledger and the checked-backups cache must be the same files for both. (On Windows the
/// wrapper is a batch file that runs what it is given: the helper, as UAC would run it.)
#[cfg(any(unix, windows))]
#[test]
fn an_elevated_flash_finds_the_token_an_unelevated_identify_left() {
    let e = Env::new();
    spec(&e, Some(SERIAL), false);
    set_disk(&e, &stock());
    e.run(&["library", "init", e.lib().to_str().unwrap()]);
    let id = identify(&e);
    let tok = id.last()["token"].as_str().unwrap().to_string();
    assert!(
        e.state().join("identified").is_dir(),
        "the token is kept in the state folder"
    );
    spec(&e, None, true);
    let sp = e.p("spec.json");
    let b = bundle(e.dir.path());
    let lib = e.lib();
    // `env` runs `/bin/sh script` as this person: the same relaunch as with the system's prompt.
    #[cfg(unix)]
    let wrapper = std::path::PathBuf::from("/usr/bin/env");
    #[cfg(windows)]
    let wrapper = {
        let w = e.p("wrap.cmd");
        std::fs::write(&w, "@%*\r\n").unwrap();
        w
    };
    let o = Command::new(env!("CARGO_BIN_EXE_skyctl-imager"))
        .env("SKYCTL_IMAGER_EXPERT_BOXES", "1")
        .args([
            "--json",
            "--elevate",
            "--box",
            "asiair-plus-cm4",
            "--sim-disks",
            sp.to_str().unwrap(),
            "--wait",
            "3",
            "--library",
            lib.to_str().unwrap(),
            "flash",
            b.to_str().unwrap(),
            "--identified",
            &tok,
            "--i-understand-disk-erased",
            "--gate-pause",
            "0",
        ])
        .env("SKYCTL_IMAGER_HOME", e.p("home"))
        .env("SKYCTL_IMAGER_STATE", e.state())
        .env("SKYCTL_IMAGER_ELEVATE_WRAPPER", &wrapper)
        .env_remove("SKYCTL_IMAGER_LIBRARY")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&o.stdout).to_string();
    assert!(
        text.contains(r#""state":"granted""#),
        "it ran elevated: {text}"
    );
    assert!(o.status.success(), "{text}");
    assert!(!text.contains("board_changed"), "{text}");
    assert!(text.contains("identified_token"), "{text}");
    assert!(written(&e));
    // Every file of the state folder (the token, the write ledger, the checked-backups cache, the pending history) is found by `disk::state_dir`: the elevated copy gets the person's folder, never one of its own.
    assert!(
        !e.p("home").join("state").exists(),
        "no second state folder"
    );
}
