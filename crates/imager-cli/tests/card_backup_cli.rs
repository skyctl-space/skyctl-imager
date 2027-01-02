//! The optional backup of a plain Raspberry Pi card or drive, driven as a program against
//! simulated disks. Nothing here touches a real disk.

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
    fixture_with(extra, |_| {})
}

fn fixture_with(extra: Vec<Value>, tweak: impl Fn(&mut Value)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let mut disks = vec![
        json!({"id":"/dev/sim-card","path":"card.img","size_bytes": 8*MIB,"model":"Generic card reader","bus":"usb","removable":true}),
        json!({"id":"/dev/sim-system","path":"system.img","size_bytes": 8*MIB,"model":"Internal SSD","bus":"nvme","removable":false,"internal":true,"system":true,
               "mounts":[{"volume":"/dev/sim-system-1","mount_point":"/"}]}),
    ];
    disks.extend(extra);
    for d in disks.iter_mut() {
        tweak(d);
    }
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

fn read(dir: &Path, name: &str) -> Vec<u8> {
    std::fs::read(dir.join(name)).unwrap()
}

/// The card holds something: an MBR with one partition over filler.
fn give_card_a_partition(dir: &Path) {
    let mut img = std::fs::read(dir.join("card.img")).unwrap();
    img[..512].fill(0);
    let e = 446;
    img[e + 4] = 0x0c;
    img[e + 8..e + 12].copy_from_slice(&2048u32.to_le_bytes());
    img[e + 12..e + 16].copy_from_slice(&8192u32.to_le_bytes());
    img[510] = 0x55;
    img[511] = 0xAA;
    std::fs::write(dir.join("card.img"), img).unwrap();
}

fn flash_args<'a>(spec: &'a str, bs: &'a str, more: &[&'a str]) -> Vec<&'a str> {
    let mut v = vec![
        "--box",
        "raspberry-pi",
        "--sim-disks",
        spec,
        "flash",
        bs,
        "--i-understand-disk-erased",
        "--disk",
        "/dev/sim-card",
    ];
    v.extend_from_slice(more);
    v
}

fn written(f: &Fixture) -> bool {
    read(f.dir.path(), "card.img")[MIB as usize..2 * MIB as usize] == vec![0xB1u8; MIB as usize][..]
}

fn kept_folders(root: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(root)
        .map(|d| {
            d.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn without_the_flag_there_is_no_backup_as_before() {
    let f = fixture(vec![]);
    give_card_a_partition(f.dir.path());
    let b = bundle(f.dir.path(), "raspberry-pi", "block-device", false);
    let r = run(&flash_args(
        f.spec.to_str().unwrap(),
        b.to_str().unwrap(),
        &[],
    ));
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert!(written(&f));
    assert!(r.of("info").iter().all(|e| e["code"] != "backup_done"));
}

#[test]
fn a_card_with_something_on_it_is_backed_up_into_a_folder_before_it_is_written() {
    let f = fixture(vec![]);
    give_card_a_partition(f.dir.path());
    let before = read(f.dir.path(), "card.img");
    let b = bundle(f.dir.path(), "raspberry-pi", "block-device", false);
    let to = f.dir.path().join("backups");
    let r = run(&flash_args(
        f.spec.to_str().unwrap(),
        b.to_str().unwrap(),
        &["--backup-to", to.to_str().unwrap()],
    ));
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert!(written(&f));
    // The backup came before the write and keeps the card as it was.
    let codes: Vec<&str> = r.events.iter().filter_map(|e| e["code"].as_str()).collect();
    let pos = |c: &str| codes.iter().position(|x| *x == c);
    assert!(pos("backup_estimate").unwrap() < pos("backup_done").unwrap());
    let folders = kept_folders(&to);
    assert_eq!(folders.len(), 1, "{folders:?}");
    let rec = skyctl_imager_core::wholedisk::read_backup_record(&folders[0]).unwrap();
    assert_eq!(rec.box_id, "raspberry-pi");
    assert_eq!(rec.uncompressed_size, before.len() as u64);
    assert!(skyctl_imager_core::wholedisk::verify_backup(&folders[0], &|| false, |_| {}).is_ok());
    // The only gate the person met was the erase acknowledgement: no backup pause, no override.
    assert!(r.of("gate").is_empty());
}

#[test]
fn a_blank_card_is_not_offered_a_backup() {
    let f = fixture(vec![]);
    // No partition table: the filler card of the fixture, with a blank first sector.
    let mut img = read(f.dir.path(), "card.img");
    img[..512].fill(0);
    std::fs::write(f.dir.path().join("card.img"), img).unwrap();
    let b = bundle(f.dir.path(), "raspberry-pi", "block-device", false);
    let to = f.dir.path().join("backups");
    let r = run(&flash_args(
        f.spec.to_str().unwrap(),
        b.to_str().unwrap(),
        &["--backup-to", to.to_str().unwrap()],
    ));
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert!(written(&f));
    assert!(
        r.of("info")
            .iter()
            .any(|e| e["code"] == "backup_skipped_blank")
    );
    assert!(kept_folders(&to).is_empty());
}

#[test]
fn not_enough_room_refuses_the_backup_and_writes_nothing() {
    let f = fixture(vec![]);
    give_card_a_partition(f.dir.path());
    let before = read(f.dir.path(), "card.img");
    let b = bundle(f.dir.path(), "raspberry-pi", "block-device", false);
    let to = f.dir.path().join("backups");
    let args = flash_args(
        f.spec.to_str().unwrap(),
        b.to_str().unwrap(),
        &["--backup-to", to.to_str().unwrap()],
    );
    let o = Command::new(env!("CARGO_BIN_EXE_skyctl-imager"))
        .env("SKYCTL_IMAGER_EXPERT_BOXES", "1")
        .env("SKYCTL_IMAGER_SIM_FREE_BYTES", "1000")
        .env("SKYCTL_IMAGER_STATE", f.dir.path().join("state"))
        .arg("--json")
        .args(&args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let last: Value =
        serde_json::from_str(String::from_utf8(o.stdout).unwrap().lines().last().unwrap()).unwrap();
    assert_eq!(last["code"], "backup_no_space", "{last}");
    assert_ne!(o.status.code(), Some(0));
    assert_eq!(read(f.dir.path(), "card.img"), before);
    // The same run without the backup goes on ("continue without it").
    let r = run(&flash_args(
        f.spec.to_str().unwrap(),
        b.to_str().unwrap(),
        &[],
    ));
    assert_eq!(r.code, 0);
    assert!(written(&f));
}

#[test]
fn a_backup_that_cannot_read_the_card_stops_before_any_write() {
    let f = fixture_with(vec![], |d| {
        if d["id"] == "/dev/sim-card" {
            d["fail_read_at"] = json!(4 * MIB);
        }
    });
    give_card_a_partition(f.dir.path());
    let before = read(f.dir.path(), "card.img");
    let b = bundle(f.dir.path(), "raspberry-pi", "block-device", false);
    let to = f.dir.path().join("backups");
    let r = run(&flash_args(
        f.spec.to_str().unwrap(),
        b.to_str().unwrap(),
        &["--backup-to", to.to_str().unwrap()],
    ));
    assert_ne!(r.code, 0);
    assert_eq!(r.last()["code"], "card_backup_failed", "{:?}", r.last());
    assert_eq!(
        read(f.dir.path(), "card.img"),
        before,
        "the card was touched"
    );
    assert!(kept_folders(&to).is_empty(), "a partial backup was left");
}

#[test]
fn the_backup_goes_into_the_library_as_a_card_entry_and_restores() {
    let f = fixture(vec![]);
    give_card_a_partition(f.dir.path());
    let before = read(f.dir.path(), "card.img");
    let b = bundle(f.dir.path(), "raspberry-pi", "block-device", false);
    let lib = f.dir.path().join("library");
    let l = lib.to_str().unwrap();
    assert_eq!(run(&["library", "init", l]).code, 0);
    let spec = f.spec.to_str().unwrap();
    let bs = b.to_str().unwrap();
    let mut args = vec!["--library", l];
    args.extend(flash_args(spec, bs, &["--backup-card"]));
    let r = run(&args);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert!(written(&f));
    let library = skyctl_imager_core::library::Library::open(&lib).unwrap();
    let cards = library.boards().unwrap();
    assert_eq!(cards.len(), 1);
    let c = &cards[0];
    assert!(c.board_key.starts_with("card:"));
    assert_eq!(c.box_id, "raspberry-pi");
    assert_eq!(c.backups.len(), 1);
    assert_eq!(
        (c.backups[0].kind.as_str(), c.backups[0].checks.as_str()),
        ("card", "pass")
    );
    let history = library.read_history(&c.board_key);
    assert!(history.iter().any(|h| h["event"] == "backup"));
    assert!(history.iter().any(|h| h["event"] == "write"));
    // `library list` shows it with the boards, and the existing restore puts it back.
    let listed = run(&["--library", l, "library", "list"]);
    assert_eq!(listed.code, 0);
    assert!(listed.last().to_string().contains(&c.board_key));
    let folder = library.backup_folder(&c.board_key, &c.backups[0].id);
    let r = run(&[
        "--box",
        "raspberry-pi",
        "--sim-disks",
        spec,
        "restore",
        folder.to_str().unwrap(),
        "--i-understand-disk-erased",
        "--disk",
        "/dev/sim-card",
    ]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(read(f.dir.path(), "card.img"), before);
}

#[test]
fn the_flags_are_checked_before_anything_happens() {
    let f = fixture(vec![]);
    give_card_a_partition(f.dir.path());
    let before = read(f.dir.path(), "card.img");
    let b = bundle(f.dir.path(), "raspberry-pi", "block-device", false);
    let spec = f.spec.to_str().unwrap();
    let bs = b.to_str().unwrap();
    // --backup-card needs the library.
    let r = run(&flash_args(spec, bs, &["--backup-card"]));
    assert_eq!((r.code, r.last()["code"].as_str()), (2, Some("settings")));
    // --backup-card and --backup-to are two answers to one question.
    let lib = f.dir.path().join("library");
    assert_eq!(run(&["library", "init", lib.to_str().unwrap()]).code, 0);
    let mut args = vec!["--library", lib.to_str().unwrap()];
    args.extend(flash_args(
        spec,
        bs,
        &["--backup-card", "--backup-to", "/nonexistent-x"],
    ));
    let r = run(&args);
    assert_eq!((r.code, r.last()["code"].as_str()), (2, Some("settings")));
    assert_eq!(read(f.dir.path(), "card.img"), before);
}
