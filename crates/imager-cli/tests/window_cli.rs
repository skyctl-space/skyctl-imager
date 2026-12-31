//! What the window needs of the command line: the backup gate and its pause, stopping, the elevation relay, the release list and the download.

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

use std::io::{BufRead, BufReader, Write};

fn cm4_args<'a>(f: &'a Fixture, b: &'a Path, bk: &'a Path, pause: &'a str) -> Vec<String> {
    [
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
        pause,
        "--backup-to",
        bk.to_str().unwrap(),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

fn names(r: &Run) -> Vec<String> {
    r.events
        .iter()
        .map(|e| {
            format!(
                "{}:{}",
                e["event"].as_str().unwrap(),
                e["code"].as_str().unwrap_or("")
            )
        })
        .collect()
}

#[test]
fn a_passed_backup_check_says_so_pauses_and_then_writes() {
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let bk = f.dir.path().join("bk");
    let a = cm4_args(&f, &b, &bk, "2");
    let r = run(&a.iter().map(|s| s.as_str()).collect::<Vec<_>>());
    assert_eq!(r.code, 0, "{:?}", r.events);
    let n = names(&r);
    let pos = |s: &str| {
        n.iter()
            .position(|x| x == s)
            .unwrap_or_else(|| panic!("{s} in {n:?}"))
    };
    // In order: rpiboot, the disk, the backup, the gate, the pause, the write.
    // (The simulated step has no ROM and file server to report; a real one sends rpiboot_rom_seen and rpiboot_files_served first.)
    assert!(pos("prompt:short_nrpiboot") < pos("info:rpiboot_disk_seen"));
    assert!(pos("info:rpiboot_disk_seen") < pos("info:disk_selected"));
    assert!(pos("info:disk_selected") < pos("info:backup_started"));
    assert!(pos("info:backup_started") < pos("gate:"));
    assert!(pos("gate:") < pos("prompt:gate_pause"));
    assert!(pos("prompt:gate_pause") < pos("info:gate_passed"));
    let first_write = r
        .events
        .iter()
        .position(|e| e["event"] == "progress" && e["phase"] == "write")
        .expect("a write");
    assert!(pos("info:gate_passed") < first_write);
    let gate = r.of("gate")[0];
    assert_eq!(gate["passed"], true);
    assert_eq!(gate["identity8"].as_str().unwrap().len(), 8);
    let checks = gate["checks"].as_array().unwrap();
    assert!(!checks.is_empty());
    assert!(
        checks
            .iter()
            .all(|c| c["ok"] == true && c["overridable"] == true && c["message"].is_string())
    );
    assert_eq!(
        r.of("prompt")
            .iter()
            .find(|p| p["code"] == "gate_pause")
            .unwrap()["seconds"],
        2
    );
    let ticks: Vec<_> = r
        .of("gate_tick")
        .iter()
        .map(|t| t["remaining"].as_u64().unwrap())
        .collect();
    assert_eq!(ticks, vec![2, 1]);
    assert_eq!(r.last()["command"], "flash");
    // The folder of the backup is in the events, so a window can offer "write again" with it.
    let done = r
        .events
        .iter()
        .find(|e| e["code"] == "backup_done")
        .unwrap();
    assert!(
        Path::new(done["folder"].as_str().unwrap())
            .join("backup.json")
            .exists()
    );
    assert_eq!(gate["folder"], done["folder"]);
}

#[test]
fn plan_offline_says_what_kind_of_system_a_file_is_and_a_seed_can_leave_the_hotspot_out() {
    let f = fixture(vec![]);
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let r = run(&[
        "--box",
        "asiair-plus-cm4",
        "plan",
        "--offline",
        b.to_str().unwrap(),
    ]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(r.last()["kind"], "base");
    assert_eq!(r.last()["version"], "0.1.0");
    // Settings with no_hotspot: no Wi-Fi fields needed, no hotspot in the seed.
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let settings = f.dir.path().join("settings.json");
    std::fs::write(
        &settings,
        br#"{"system":"base","hostname":"asiair-cm4-7f3a","user_name":"astro","user_password":"longenough1","no_hotspot":true}"#,
    )
    .unwrap();
    let bk = f.dir.path().join("bk");
    let mut a = cm4_args(&f, &b, &bk, "0");
    a.push("--settings".into());
    a.push(settings.to_str().unwrap().into());
    let r = run(&a.iter().map(|s| s.as_str()).collect::<Vec<_>>());
    assert_eq!(r.code, 0, "{:?}", r.events);
    let img = read(f.dir.path(), "emmc.img");
    let at = 3 * MIB as usize;
    let (json, _) = skyctl_imager_core::seed::parse_json(&img[at..at + MIB as usize / 2]).unwrap();
    assert!(json.get("hotspot").is_none(), "{json}");
    assert_eq!(json["hostname"], "asiair-cm4-7f3a");
}

#[test]
fn stopping_in_the_pause_writes_nothing_and_keeps_the_backup() {
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let bk = f.dir.path().join("bk");
    let a = cm4_args(&f, &b, &bk, "30");
    let mut child = Command::new(env!("CARGO_BIN_EXE_skyctl-imager"))
        .env("SKYCTL_IMAGER_EXPERT_BOXES", "1")
        .arg("--json")
        .args(&a)
        .env("SKYCTL_IMAGER_HOME", f.dir.path().join("home"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut events: Vec<Value> = vec![];
    for l in lines.by_ref() {
        let v: Value = serde_json::from_str(&l.unwrap()).unwrap();
        let hit = v["code"] == "gate_pause";
        events.push(v);
        if hit {
            break;
        }
    }
    stdin.write_all(b"cancel\n").unwrap();
    stdin.flush().unwrap();
    for l in lines {
        events.push(serde_json::from_str(&l.unwrap()).unwrap());
    }
    let status = child.wait().unwrap();
    let last = events.last().unwrap();
    assert_eq!(last["event"], "error", "{events:?}");
    assert_eq!(last["code"], "cancelled");
    assert_eq!(last["next_code"], "none");
    assert!(
        last["next"]
            .as_str()
            .unwrap()
            .contains("before anything was written")
    );
    assert_eq!(status.code(), Some(1));
    // The disk is as it was, the passed backup is kept, and no write was reported.
    assert_eq!(
        read(f.dir.path(), "emmc.img"),
        skyctl_imager_core::synth::stock_cm4(&Default::default())
    );
    assert!(
        std::fs::read_dir(&bk).unwrap().next().is_some(),
        "the backup stays"
    );
    assert!(
        !events
            .iter()
            .any(|e| e["event"] == "progress" && e["phase"] == "write")
    );
}

#[test]
fn a_stop_before_anything_is_a_clean_cancelled_error_and_no_partial_backup() {
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let bk = f.dir.path().join("bk");
    let flag = f.dir.path().join("cancel-now");
    std::fs::write(&flag, b"x").unwrap();
    let a = cm4_args(&f, &b, &bk, "0");
    let o = Command::new(env!("CARGO_BIN_EXE_skyctl-imager"))
        .env("SKYCTL_IMAGER_EXPERT_BOXES", "1")
        .arg("--json")
        .args(&a)
        .env("SKYCTL_IMAGER_HOME", f.dir.path().join("home"))
        .env("SKYCTL_IMAGER_CANCEL_FILE", &flag)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let last: Value =
        serde_json::from_str(String::from_utf8(o.stdout).unwrap().lines().last().unwrap()).unwrap();
    assert_eq!(
        (last["event"].as_str(), last["code"].as_str()),
        (Some("error"), Some("cancelled"))
    );
    assert_eq!(
        read(f.dir.path(), "emmc.img"),
        skyctl_imager_core::synth::stock_cm4(&Default::default())
    );
    let partial = std::fs::read_dir(&bk).map(|d| d.count()).unwrap_or(0);
    assert_eq!(partial, 0, "a stopped backup leaves no folder");
}

#[test]
fn a_backup_that_fails_its_check_sends_a_failed_gate_and_writes_nothing() {
    let f = fixture(vec![gadget("/dev/sim-emmc", "emmc.img", true)]);
    std::fs::write(
        f.dir.path().join("emmc.img"),
        vec![0x5Au8; 8 * MIB as usize],
    )
    .unwrap();
    let b = bundle(f.dir.path(), "asiair-plus-cm4", "rpiboot-usb-disk", true);
    let bk = f.dir.path().join("bk");
    let a = cm4_args(&f, &b, &bk, "10");
    let r = run(&a.iter().map(|s| s.as_str()).collect::<Vec<_>>());
    assert_eq!(
        (r.code, r.last()["code"].as_str()),
        (2, Some("backup_unexpected")),
        "{:?}",
        r.events
    );
    let gate = r.of("gate")[0];
    assert_eq!(gate["passed"], false);
    assert!(
        gate["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["ok"] == false)
    );
    assert!(
        r.of("prompt").iter().all(|p| p["code"] != "gate_pause"),
        "no pause on a failed check"
    );
    assert_eq!(r.last()["next_code"], "none");
    assert_eq!(
        read(f.dir.path(), "emmc.img"),
        vec![0x5Au8; 8 * MIB as usize]
    );
}

#[test]
fn every_error_has_a_next_code() {
    let r = run(&[
        "--box",
        "asiair-plus-cm4",
        "--sim-disks",
        "/nonexistent.json",
        "disks",
    ]);
    assert_eq!(r.last()["event"], "error");
    assert!(r.last()["next_code"].is_string());
    let r = run(&["--box", "raspberry-pi", "verify", "/nonexistent"]);
    assert!(r.last()["next_code"].is_string());
}

#[cfg(unix)]
mod elevate {
    use super::*;

    fn elevated(wrapper: &Path, home: &Path) -> Run {
        let o = Command::new(env!("CARGO_BIN_EXE_skyctl-imager"))
            .env("SKYCTL_IMAGER_EXPERT_BOXES", "1")
            .args([
                "--json",
                "--elevate",
                "--real-disks",
                "--box",
                "raspberry-pi",
                "backup",
                "--disk",
                "/dev/skyctl-test-no-such-disk",
            ])
            .env("SKYCTL_IMAGER_HOME", home)
            .env("SKYCTL_IMAGER_ELEVATE_WRAPPER", wrapper)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let events = String::from_utf8(o.stdout)
            .unwrap()
            .lines()
            .map(|l| {
                serde_json::from_str::<Value>(l).unwrap_or_else(|e| panic!("not JSON: {l}: {e}"))
            })
            .collect();
        Run {
            code: o.status.code().unwrap(),
            events,
        }
    }

    #[test]
    fn the_elevated_copy_streams_its_events_back_and_its_exit_code_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        // `env` runs `/bin/sh script` as this person: the relay, the exit code and the events are the same as with a real prompt.
        let r = elevated(Path::new("/usr/bin/env"), dir.path());
        let n = names(&r);
        assert_eq!(n[0], "elevate:", "{:?}", r.events);
        assert_eq!(r.events[0]["state"], "asking");
        assert_eq!(r.events[1]["event"], "elevate");
        assert_eq!(r.events[1]["state"], "granted");
        assert_eq!(r.last()["event"], "error", "{:?}", r.events);
        assert_ne!(r.code, 0);
        assert_eq!(r.last()["code"], "no_disk");
    }

    #[test]
    fn a_refused_prompt_is_elevation_denied_with_nothing_run() {
        let dir = tempfile::tempdir().unwrap();
        let deny = dir.path().join("deny.sh");
        std::fs::write(
            &deny,
            "#!/bin/sh\necho 'execution error: User canceled. (-128)' >&2\nexit 1\n",
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&deny, std::fs::Permissions::from_mode(0o755)).unwrap();
        let r = elevated(&deny, dir.path());
        assert_eq!(r.events[0]["state"], "asking");
        assert_eq!(r.events[1]["state"], "denied");
        assert_eq!(r.last()["code"], "elevation_denied");
        assert_eq!(r.last()["next_code"], "retry");
        assert_eq!(r.code, 1);
        assert!(
            r.last()["message"]
                .as_str()
                .unwrap()
                .contains("Nothing was read or written")
        );
    }
}

// ---------------------------------------------------------------- releases

struct Server {
    port: u16,
    /// The Range header of every request that had one.
    ranges: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = std::net::TcpStream::connect(("127.0.0.1", self.port));
    }
}

fn sha(b: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(b))
}

fn release(tag: &str, assets: Vec<Value>, draft: bool) -> Value {
    json!({"tag_name":tag,"name":format!("Release {tag}"),"draft":draft,"prerelease":false,"published_at":"2026-12-30T10:00:00Z","assets":assets})
}

fn asset(port: u16, name: &str, body: &[u8], digest: bool) -> Value {
    let mut a = json!({"name":name,"size":body.len(),"browser_download_url":format!("http://127.0.0.1:{port}/dl/{name}")});
    if digest {
        a["digest"] = json!(format!("sha256:{}", sha(body)));
    }
    a
}

fn imager(server: Option<&Server>, home: &Path, args: &[&str]) -> Run {
    let mut c = Command::new(env!("CARGO_BIN_EXE_skyctl-imager"));
    c.env("SKYCTL_IMAGER_EXPERT_BOXES", "1");
    c.arg("--json")
        .args(args)
        .env("SKYCTL_IMAGER_HOME", home)
        .stdin(Stdio::null());
    if let Some(s) = server {
        c.env(
            "SKYCTL_IMAGER_GITHUB_API",
            format!("http://127.0.0.1:{}", s.port),
        );
    } else {
        c.env("SKYCTL_IMAGER_GITHUB_API", "http://127.0.0.1:9");
    }
    let o = c.output().unwrap();
    let mut s = String::new();
    s.push_str(&String::from_utf8(o.stdout).unwrap());
    let events = s
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap_or_else(|e| panic!("not JSON: {l}: {e}")))
        .collect();
    Run {
        code: o.status.code().unwrap(),
        events,
    }
}

/// Two repositories, each with a release for the CM4, a draft, a release for another box, and a checksum from a sibling file.
fn two_repos(nb_body: &[u8], os_body: &[u8]) -> Server {
    // The port is not known until bound: bind first with a placeholder, then serve with the real port in the URLs.
    let (listener, port) = bound();
    let mut routes = std::collections::HashMap::new();
    let nb = json!([
        release(
            "v0.2.0",
            vec![
                asset(port, "nightbase-0.2.0-asiair-plus-cm4.tar", nb_body, true),
                asset(port, "nightbase-0.2.0-raspberry-pi.tar", b"pi", true)
            ],
            false
        ),
        release(
            "v0.3.0-draft",
            vec![asset(
                port,
                "nightbase-0.3.0-asiair-plus-cm4.tar",
                nb_body,
                true
            )],
            true
        ),
    ]);
    let os_asset = asset(port, "skyctl-os-0.1.0-asiair-plus-cm4.tar", os_body, false);
    let os = json!([release(
        "v0.1.0",
        vec![
            os_asset,
            json!({"name":"skyctl-os-0.1.0-asiair-plus-cm4.tar.sha256","size":80,"browser_download_url":format!("http://127.0.0.1:{port}/dl/os.sha256")})
        ],
        false
    )]);
    routes.insert(
        "/repos/skyctl-space/nightbase/releases?per_page=30".into(),
        nb.to_string().into_bytes(),
    );
    routes.insert(
        "/repos/skyctl-space/skyctl-os/releases?per_page=30".into(),
        os.to_string().into_bytes(),
    );
    routes.insert(
        "/dl/nightbase-0.2.0-asiair-plus-cm4.tar".into(),
        nb_body.to_vec(),
    );
    routes.insert(
        "/dl/skyctl-os-0.1.0-asiair-plus-cm4.tar".into(),
        os_body.to_vec(),
    );
    routes.insert(
        "/dl/os.sha256".into(),
        format!("{}  skyctl-os-0.1.0-asiair-plus-cm4.tar\n", sha(os_body)).into_bytes(),
    );
    serve_on(listener, routes)
}

fn bound() -> (std::net::TcpListener, u16) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let p = l.local_addr().unwrap().port();
    (l, p)
}

fn serve_on(
    l: std::net::TcpListener,
    routes: std::collections::HashMap<String, Vec<u8>>,
) -> Server {
    serve_opts(l, routes, true)
}

fn serve_opts(
    l: std::net::TcpListener,
    routes: std::collections::HashMap<String, Vec<u8>>,
    honour_range: bool,
) -> Server {
    let ranges = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let r2 = ranges.clone();
    let port = l.local_addr().unwrap().port();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let s2 = stop.clone();
    std::thread::spawn(move || {
        for c in l.incoming() {
            if s2.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            let Ok(mut c) = c else { continue };
            let mut r = BufReader::new(c.try_clone().unwrap());
            let mut line = String::new();
            let mut path = String::from("/");
            let mut first = true;
            let mut range: Option<u64> = None;
            while r.read_line(&mut line).unwrap_or(0) > 2 {
                if first {
                    path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
                    first = false;
                } else if let Some(v) = line.to_lowercase().strip_prefix("range: bytes=") {
                    r2.lock().unwrap().push(v.trim().to_string());
                    range = v.trim().trim_end_matches('-').parse().ok();
                }
                line.clear();
            }
            let (mut code, mut body) = match routes.get(&path) {
                Some(b) => ("200 OK".to_string(), b.clone()),
                None => ("404 Not Found".to_string(), b"{}".to_vec()),
            };
            let mut extra = String::new();
            if let (Some(from), true, true) = (range, honour_range, code.starts_with("200")) {
                let total = body.len() as u64;
                if from >= total {
                    code = "416 Range Not Satisfiable".into();
                    body = vec![];
                } else {
                    extra = format!("Content-Range: bytes {from}-{}/{total}\r\n", total - 1);
                    code = "206 Partial Content".into();
                    body = body[from as usize..].to_vec();
                }
            }
            let _ = write!(
                c,
                "HTTP/1.1 {code}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = c.write_all(&body);
        }
    });
    Server { port, ranges, stop }
}

#[test]
fn the_release_list_offers_both_systems_for_the_box_and_nothing_else() {
    let (nb, os) = (
        b"nightbase bundle".to_vec(),
        b"skyctl os bundle, a little longer".to_vec(),
    );
    let s = two_repos(&nb, &os);
    let home = tempfile::tempdir().unwrap();
    let r = imager(
        Some(&s),
        home.path(),
        &["--box", "asiair-plus-cm4", "releases"],
    );
    assert_eq!(r.code, 0, "{:?}", r.events);
    let list = r.last()["releases"].as_array().unwrap();
    let ids: Vec<_> = list.iter().map(|x| x["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        vec!["nightbase/v0.2.0", "skyctl-os/v0.1.0"],
        "no draft, no other box"
    );
    assert_eq!(list[0]["sha256"], sha(&nb));
    assert_eq!(list[1]["sha256"], sha(&os), "from the .sha256 asset");
    assert_eq!(list[0]["system"], "nightbase");
    assert_eq!(list[1]["system"], "skyctl-os");
    assert_eq!(list[0]["version"], "0.2.0");
    assert_eq!(r.last()["errors"].as_array().unwrap().len(), 0);
    // Another box finds its own asset.
    let r = imager(
        Some(&s),
        home.path(),
        &["--box", "raspberry-pi", "releases"],
    );
    let ids: Vec<_> = r.last()["releases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids, vec!["nightbase/v0.2.0"]);
}

#[test]
fn no_release_or_no_network_is_an_empty_list_not_a_failure() {
    let home = tempfile::tempdir().unwrap();
    let r = imager(None, home.path(), &["--box", "asiair-plus-cm4", "releases"]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(r.last()["releases"].as_array().unwrap().len(), 0);
    let errs = r.last()["errors"].as_array().unwrap();
    assert_eq!(errs.len(), 2);
    assert_eq!(errs[0]["code"], "network");
    // A server with no releases at all: empty, no errors.
    let s = serve_on(
        bound().0,
        [
            (
                "/repos/skyctl-space/nightbase/releases?per_page=30".to_string(),
                b"[]".to_vec(),
            ),
            (
                "/repos/skyctl-space/skyctl-os/releases?per_page=30".to_string(),
                b"[]".to_vec(),
            ),
        ]
        .into_iter()
        .collect(),
    );
    let r = imager(
        Some(&s),
        home.path(),
        &["--box", "asiair-plus-cm4", "releases"],
    );
    assert_eq!(
        (
            r.code,
            r.last()["releases"].as_array().unwrap().len(),
            r.last()["errors"].as_array().unwrap().len()
        ),
        (0, 0, 0)
    );
}

#[test]
fn a_download_is_checked_against_the_published_sha256_kept_and_reused() {
    let (nb, os) = (
        b"nightbase bundle".to_vec(),
        b"skyctl os bundle, a little longer".to_vec(),
    );
    let s = two_repos(&nb, &os);
    let home = tempfile::tempdir().unwrap();
    for (id, body) in [("nightbase/v0.2.0", &nb), ("skyctl-os/v0.1.0", &os)] {
        let r = imager(
            Some(&s),
            home.path(),
            &["--box", "asiair-plus-cm4", "download", id],
        );
        assert_eq!(r.code, 0, "{:?}", r.events);
        let res = r.last();
        assert_eq!(res["command"], "download");
        assert_eq!(res["sha256"], sha(body));
        assert_eq!(res["reused"], false);
        let p = PathBuf::from(res["path"].as_str().unwrap());
        assert_eq!(std::fs::read(&p).unwrap(), *body);
        assert!(p.starts_with(home.path().join("Releases")));
        assert!(r.of("progress").iter().all(|e| e["phase"] == "download"));
        assert!(!r.of("progress").is_empty());
        // Again: no second download.
        let r = imager(
            Some(&s),
            home.path(),
            &["--box", "asiair-plus-cm4", "download", id],
        );
        assert_eq!(r.last()["reused"], true, "{:?}", r.events);
    }
}

#[test]
fn with_a_library_a_download_and_the_list_use_its_releases_folder() {
    let (nb, os) = (
        b"nightbase bundle".to_vec(),
        b"skyctl os bundle, longer".to_vec(),
    );
    let s = two_repos(&nb, &os);
    let home = tempfile::tempdir().unwrap();
    let lib = tempfile::tempdir().unwrap();
    let lp = lib.path().join("lib");
    let lps = lp.to_str().unwrap();
    let r = imager(Some(&s), home.path(), &["library", "init", lps]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    let r = imager(
        Some(&s),
        home.path(),
        &[
            "--library",
            lps,
            "--box",
            "asiair-plus-cm4",
            "download",
            "nightbase/v0.2.0",
        ],
    );
    assert_eq!(r.code, 0, "{:?}", r.events);
    let p = PathBuf::from(r.last()["path"].as_str().unwrap());
    assert!(p.starts_with(lp.join("releases")), "{p:?}");
    assert!(
        !home.path().join("Releases").exists(),
        "nothing in the app home"
    );
    // The list, offline, sees it as in the library.
    let r = imager(
        None,
        home.path(),
        &[
            "--library",
            lps,
            "--box",
            "asiair-plus-cm4",
            "releases",
            "--local",
        ],
    );
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(r.last()["releases"][0]["id"], "nightbase/v0.2.0");
    // --dir still wins; a folder that is no library is refused before any download.
    let other = lib.path().join("other");
    let r = imager(
        Some(&s),
        home.path(),
        &[
            "--library",
            lps,
            "--box",
            "asiair-plus-cm4",
            "download",
            "nightbase/v0.2.0",
            "--dir",
            other.to_str().unwrap(),
        ],
    );
    assert!(
        PathBuf::from(r.last()["path"].as_str().unwrap()).starts_with(&other),
        "{:?}",
        r.events
    );
    let r = imager(
        Some(&s),
        home.path(),
        &[
            "--library",
            lib.path().join("none").to_str().unwrap(),
            "--box",
            "asiair-plus-cm4",
            "download",
            "nightbase/v0.2.0",
        ],
    );
    assert_ne!(r.code, 0);
    assert_eq!(r.last()["code"], "library_missing");
}

#[test]
fn a_download_that_does_not_match_leaves_nothing_and_says_download_again() {
    let (nb, os) = (
        b"nightbase bundle".to_vec(),
        b"skyctl os bundle, a little longer".to_vec(),
    );
    let (listener, port) = bound();
    let nb_rel = json!([release(
        "v0.2.0",
        vec![asset(
            port,
            "nightbase-0.2.0-asiair-plus-cm4.tar",
            &nb,
            true
        )],
        false
    )]);
    let mut routes = std::collections::HashMap::new();
    routes.insert(
        "/repos/skyctl-space/nightbase/releases?per_page=30".to_string(),
        nb_rel.to_string().into_bytes(),
    );
    routes.insert(
        "/repos/skyctl-space/skyctl-os/releases?per_page=30".to_string(),
        b"[]".to_vec(),
    );
    routes.insert("/dl/nightbase-0.2.0-asiair-plus-cm4.tar".to_string(), os); // wrong bytes
    let s = serve_on(listener, routes);
    let home = tempfile::tempdir().unwrap();
    let r = imager(
        Some(&s),
        home.path(),
        &["--box", "asiair-plus-cm4", "download", "nightbase/v0.2.0"],
    );
    assert_eq!(
        (
            r.code,
            r.last()["code"].as_str(),
            r.last()["next_code"].as_str()
        ),
        (1, Some("image_bad"), Some("download_again")),
        "{:?}",
        r.events
    );
    let left = std::fs::read_dir(home.path().join("Releases"))
        .map(|d| d.count())
        .unwrap_or(0);
    assert_eq!(left, 0);
    // An unknown id.
    let r = imager(
        Some(&s),
        home.path(),
        &["--box", "asiair-plus-cm4", "download", "skyctl-os/v9"],
    );
    assert_eq!(r.last()["code"], "image_bad");
}

#[test]
fn a_release_with_no_published_checksum_is_listed_but_never_downloaded() {
    let (listener, port) = bound();
    let rel = json!([release(
        "v0.1.0",
        vec![asset(
            port,
            "nightbase-0.1.0-asiair-plus-cm4.tar",
            b"abc",
            false
        )],
        false
    )]);
    let mut routes = std::collections::HashMap::new();
    routes.insert(
        "/repos/skyctl-space/nightbase/releases?per_page=30".to_string(),
        rel.to_string().into_bytes(),
    );
    routes.insert(
        "/repos/skyctl-space/skyctl-os/releases?per_page=30".to_string(),
        b"[]".to_vec(),
    );
    let s = serve_on(listener, routes);
    let home = tempfile::tempdir().unwrap();
    let r = imager(
        Some(&s),
        home.path(),
        &["--box", "asiair-plus-cm4", "releases"],
    );
    assert_eq!(r.last()["releases"][0]["sha256"], "");
    let r = imager(
        Some(&s),
        home.path(),
        &["--box", "asiair-plus-cm4", "download", "nightbase/v0.1.0"],
    );
    assert_eq!(r.last()["code"], "image_bad");
    assert!(
        r.last()["message"]
            .as_str()
            .unwrap()
            .contains("publishes no SHA-256")
    );
}

fn part_of(home: &Path, name: &str) -> PathBuf {
    home.join("Releases").join(name)
}

const NB_PART: &str = "nightbase-v0.2.0-nightbase-0.2.0-asiair-plus-cm4.part";

#[test]
fn an_interrupted_download_is_continued_with_a_range_request() {
    let nb = (0..5000u32)
        .flat_map(|i| i.to_le_bytes())
        .collect::<Vec<u8>>();
    let s = two_repos(&nb, b"os");
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join("Releases")).unwrap();
    std::fs::write(part_of(home.path(), NB_PART), &nb[..7000]).unwrap();
    let r = imager(
        Some(&s),
        home.path(),
        &["--box", "asiair-plus-cm4", "download", "nightbase/v0.2.0"],
    );
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(*s.ranges.lock().unwrap(), vec!["7000-".to_string()]);
    let p = PathBuf::from(r.last()["path"].as_str().unwrap());
    assert_eq!(std::fs::read(&p).unwrap(), nb);
    assert!(!part_of(home.path(), NB_PART).exists());
}

#[test]
fn a_server_that_ignores_range_restarts_the_download() {
    let nb = (0..5000u32)
        .flat_map(|i| i.to_le_bytes())
        .collect::<Vec<u8>>();
    let (listener, port) = bound();
    let mut routes = std::collections::HashMap::new();
    routes.insert(
        "/repos/skyctl-space/nightbase/releases?per_page=30".to_string(),
        json!([release(
            "v0.2.0",
            vec![asset(
                port,
                "nightbase-0.2.0-asiair-plus-cm4.tar",
                &nb,
                true
            )],
            false
        )])
        .to_string()
        .into_bytes(),
    );
    routes.insert(
        "/repos/skyctl-space/skyctl-os/releases?per_page=30".to_string(),
        b"[]".to_vec(),
    );
    routes.insert(
        "/dl/nightbase-0.2.0-asiair-plus-cm4.tar".to_string(),
        nb.clone(),
    );
    let s = serve_opts(listener, routes, false);
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join("Releases")).unwrap();
    // A part that is not even the start of this file.
    std::fs::write(part_of(home.path(), NB_PART), vec![7u8; 7000]).unwrap();
    let r = imager(
        Some(&s),
        home.path(),
        &["--box", "asiair-plus-cm4", "download", "nightbase/v0.2.0"],
    );
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(
        std::fs::read(r.last()["path"].as_str().unwrap()).unwrap(),
        nb
    );
}

#[test]
fn a_wrong_part_continued_is_dropped_and_the_file_comes_whole() {
    let nb = (0..5000u32)
        .flat_map(|i| i.to_le_bytes())
        .collect::<Vec<u8>>();
    let s = two_repos(&nb, b"os");
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join("Releases")).unwrap();
    std::fs::write(part_of(home.path(), NB_PART), vec![7u8; 7000]).unwrap();
    let r = imager(
        Some(&s),
        home.path(),
        &["--box", "asiair-plus-cm4", "download", "nightbase/v0.2.0"],
    );
    assert_eq!(r.code, 0, "{:?}", r.events);
    assert_eq!(
        std::fs::read(r.last()["path"].as_str().unwrap()).unwrap(),
        nb
    );
    // The continued attempt, then the whole file.
    assert_eq!(s.ranges.lock().unwrap().len(), 1);
}

#[test]
fn the_list_marks_what_the_library_holds_and_lists_it_offline() {
    let (nb, os) = (
        b"nightbase bundle".to_vec(),
        b"skyctl os bundle, a little longer".to_vec(),
    );
    let s = two_repos(&nb, &os);
    let home = tempfile::tempdir().unwrap();
    let down = imager(
        Some(&s),
        home.path(),
        &["--box", "asiair-plus-cm4", "download", "nightbase/v0.2.0"],
    );
    assert_eq!(down.code, 0, "{:?}", down.events);
    // Online: marked.
    let r = imager(
        Some(&s),
        home.path(),
        &["--box", "asiair-plus-cm4", "releases"],
    );
    let list = r.last()["releases"].as_array().unwrap();
    let nbr = list.iter().find(|x| x["id"] == "nightbase/v0.2.0").unwrap();
    let osr = list.iter().find(|x| x["id"] == "skyctl-os/v0.1.0").unwrap();
    assert_eq!(
        (nbr["downloaded"].as_bool(), osr["downloaded"].as_bool()),
        (Some(true), Some(false))
    );
    assert_eq!(nbr["path"], down.last()["path"]);
    // Offline (nothing listens): the library's copy is still listed, and the errors say why.
    let r = imager(None, home.path(), &["--box", "asiair-plus-cm4", "releases"]);
    assert_eq!(r.code, 0, "{:?}", r.events);
    let list = r.last()["releases"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{:?}", r.events);
    assert_eq!(
        (
            list[0]["id"].as_str(),
            list[0]["local_only"].as_bool(),
            list[0]["downloaded"].as_bool()
        ),
        (Some("nightbase/v0.2.0"), Some(true), Some(true))
    );
    assert_eq!(r.last()["offline"], true);
    // --local never touches the network.
    let r = imager(
        None,
        home.path(),
        &["--box", "asiair-plus-cm4", "releases", "--local"],
    );
    assert_eq!(r.last()["errors"].as_array().unwrap().len(), 0);
    assert_eq!(r.last()["releases"].as_array().unwrap().len(), 1);
    // Another box does not see it.
    let r = imager(
        None,
        home.path(),
        &["--box", "raspberry-pi", "releases", "--local"],
    );
    assert_eq!(r.last()["releases"].as_array().unwrap().len(), 0);
    // A file changed after its check is no longer offered.
    let p = down.last()["path"].as_str().unwrap().to_string();
    let mut b = std::fs::read(&p).unwrap();
    b[0] ^= 1;
    std::fs::write(&p, b).unwrap();
    let r = imager(
        None,
        home.path(),
        &["--box", "asiair-plus-cm4", "releases", "--local"],
    );
    assert_eq!(r.last()["releases"].as_array().unwrap().len(), 0);
}
