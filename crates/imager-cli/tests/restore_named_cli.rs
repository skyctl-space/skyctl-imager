//! An RK3568 backup the person brought in (`library import`) goes back by partition name, at or
//! above the write floor only, on the simulated box. Nothing real is touched.

use serde_json::Value;
use skyctl_imager_core::boardid::BoardId;
use skyctl_imager_core::sim::{SIM_CAPACITY, SIM_DISK_GUID, SimWorld};
use skyctl_imager_core::synth;
use std::path::Path;
use std::process::{Command, Stdio};

const BOX: &str = "asiair-plus-rk3568";

struct Run {
    code: i32,
    events: Vec<Value>,
}

impl Run {
    fn last(&self) -> &Value {
        self.events.last().unwrap()
    }
    fn of(&self, kind: &str) -> Vec<&Value> {
        self.events.iter().filter(|e| e["event"] == kind).collect()
    }
}

fn run(home: &Path, args: &[&str]) -> Run {
    let o = Command::new(env!("CARGO_BIN_EXE_skyctl-imager"))
        .env("SKYCTL_IMAGER_EXPERT_BOXES", "1")
        .arg("--json")
        .args(["--box", BOX])
        .args(args)
        .env("SKYCTL_IMAGER_HOME", home)
        .env("SKYCTL_IMAGER_STATE", home.join("state"))
        .env_remove("SKYCTL_IMAGER_LIBRARY")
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

fn read(w: &SimWorld, lba: u64, sectors: u64) -> Vec<u8> {
    let mut v = vec![0u8; sectors as usize * 512];
    w.disk.read(lba, &mut v);
    v
}

#[test]
fn an_imported_backup_goes_back_by_name_and_nothing_below_the_floor_is_touched() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let lib = home.join("lib");
    let disk = home.join("sim.disk");
    let before = SimWorld::rk3568_small();
    before.save_disk(&disk).unwrap();
    let img = synth::stock_rk3568_sim(5);
    let imgf = home.join("mine.img");
    std::fs::write(&imgf, &img).unwrap();
    let key =
        BoardId::from_rk3568_disk(&skyctl_imager_core::identity(&SIM_DISK_GUID, SIM_CAPACITY))
            .key()
            .to_string();
    let l = lib.to_str().unwrap();
    assert_eq!(run(home, &["library", "init", l]).code, 0);

    // The import: every check, then it counts as the board's factory backup.
    let r = run(
        home,
        &[
            "--library",
            l,
            "library",
            "import",
            imgf.to_str().unwrap(),
            "--board",
            &key,
        ],
    );
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(r.last()["imported"], true);
    let checks = r.last()["report"]["checks"].as_array().unwrap();
    for id in [
        "size",
        "partition_table",
        "layout",
        "looks_stock",
        "fingerprint",
        "checksums",
    ] {
        assert!(
            checks.iter().any(|c| c["id"] == id && c["ok"] == true),
            "{id}"
        );
    }

    // Without the acknowledgement nothing is written; "no way back" is not among the things asked.
    let common = [
        "--library",
        l,
        "--sim",
        "loader",
        "--sim-disk",
        disk.to_str().unwrap(),
    ];
    let r = run(
        home,
        &[&common[..], &["restore", "--stock", "--board", &key]].concat(),
    );
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (2, Some("ack_required"))
    );
    let ids: Vec<&str> = r.of("ack_required")[0]["acknowledgements"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["pictures_erased"]);
    let w = {
        let mut w = SimWorld::rk3568_small();
        w.load_disk(&disk).unwrap();
        w
    };
    assert!(w.writes.is_empty());

    // With it: the partitions at or above the floor that the box lets us write, by name.
    let r = run(
        home,
        &[
            &common[..],
            &[
                "restore",
                "--stock",
                "--board",
                &key,
                "--i-understand-disk-erased",
            ],
        ]
        .concat(),
    );
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(r.last()["by_name"], true);
    let named: Vec<&str> = r.last()["partitions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["partition"].as_str().unwrap())
        .collect();
    assert_eq!(named, ["boot", "rootfs", "swap", "asiair"]);
    let mut w = SimWorld::rk3568_small();
    w.load_disk(&disk).unwrap();
    for (name, start, sectors) in synth::STOCK_RK3568_LAYOUT_SIM {
        let now = read(&w, *start, *sectors);
        if ["boot", "rootfs", "swap", "asiair"].contains(name) {
            let a = *start as usize * 512;
            assert!(now == img[a..a + now.len()], "{name} is the backup's");
        } else {
            assert_eq!(now, read(&before, *start, *sectors), "{name} is as it was");
        }
    }
    // The start-up area, the GPT, uboot and misc: untouched.
    assert_eq!(
        read(&w, 0, 0x6000 + 0x2000),
        read(&before, 0, 0x6000 + 0x2000)
    );

    // A backup of another board is refused, whatever else is right.
    let other = "rk3568:gpt:00000000000000000000000000000001";
    let r = run(
        home,
        &[
            "--library",
            l,
            "library",
            "import",
            imgf.to_str().unwrap(),
            "--board",
            other,
        ],
    );
    assert_ne!(r.code, 0, "the image's own disk id is not that board's");
}
