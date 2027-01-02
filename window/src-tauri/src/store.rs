//! What the window keeps on this computer, and the little files it hands to the command line.
//! Nothing here touches a disk image or a USB device: that is the command line's job.

use serde_json::{Map, Value, json};
use std::fs;
use std::path::{Path, PathBuf};

/// Keys that may be remembered (decision D10). Anything else is dropped, so a password, a hash or
/// the hotspot password can never reach the file, whatever the page sends.
pub const REMEMBERED_KEYS: &[&str] = &[
    "timezone",
    "country",
    // True only when the person picked the country themselves; without it a saved country is ignored.
    "country_chosen",
    "hotspot_name",
    "hotspot_on",
    "band",
    "antenna",
    "ssh_keys",
    "hostname",
    // A folder PATH (the stock backup the CM4's USB 3 firmware is taken from), never its contents.
    "firmware_from",
    "backup_to",
    "boot_files",
];

pub fn sanitize_remembered(v: &Value) -> Value {
    let mut out = Map::new();
    if let Some(o) = v.as_object() {
        for k in REMEMBERED_KEYS {
            if let Some(x) = o.get(*k) {
                // A path is one short string and nothing else.
                if (*k == "firmware_from" || *k == "backup_to" || *k == "boot_files")
                    && !x.as_str().is_some_and(|p| p.len() < 4096)
                {
                    continue;
                }
                out.insert((*k).to_string(), x.clone());
            }
        }
    }
    Value::Object(out)
}

pub fn remembered_path(config_dir: &Path) -> PathBuf {
    config_dir.join("remembered.json")
}

pub fn load_remembered(config_dir: &Path) -> Value {
    fs::read(remembered_path(config_dir))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .map(|v| sanitize_remembered(&v))
        .unwrap_or_else(|| json!({}))
}

pub fn save_remembered(config_dir: &Path, v: &Value) -> std::io::Result<()> {
    fs::create_dir_all(config_dir)?;
    let clean = sanitize_remembered(v);
    fs::write(
        remembered_path(config_dir),
        serde_json::to_vec_pretty(&clean).unwrap(),
    )
}

/// Folder name prefix of the private folders that hold one run's settings.json.
pub const SETTINGS_DIR_PREFIX: &str = "skyctl-imager-settings-";

/// Writes `settings.json` in a new private folder (0700, file 0600) and returns the file's path.
pub fn write_settings(parent: &Path, settings: &Value) -> std::io::Result<PathBuf> {
    fs::create_dir_all(parent)?;
    let mut n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    loop {
        let dir = parent.join(format!("{SETTINGS_DIR_PREFIX}{}-{n:x}", std::process::id()));
        match fs::create_dir(&dir) {
            Ok(()) => {
                set_mode(&dir, 0o700)?;
                let file = dir.join("settings.json");
                fs::write(&file, serde_json::to_vec_pretty(settings).unwrap())?;
                set_mode(&file, 0o600)?;
                return Ok(file);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
        }
    }
}

#[cfg(unix)]
fn set_mode(p: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(p, fs::Permissions::from_mode(mode))
}
#[cfg(not(unix))]
fn set_mode(_p: &Path, _mode: u32) -> std::io::Result<()> {
    Ok(())
}

/// Removes the folder of a settings file written by `write_settings` (and nothing else).
pub fn remove_settings(file: &Path) -> std::io::Result<()> {
    let dir = file
        .parent()
        .ok_or_else(|| std::io::Error::other("no folder"))?;
    let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if !name.starts_with(SETTINGS_DIR_PREFIX)
        || file.file_name().is_none_or(|n| n != "settings.json")
    {
        return Err(std::io::Error::other("not a settings folder of this app"));
    }
    fs::remove_dir_all(dir)
}

/// Deletes settings folders left by a run that did not end cleanly.
pub fn remove_stale_settings(parent: &Path) {
    if let Ok(rd) = fs::read_dir(parent) {
        for e in rd.flatten() {
            if e.file_name()
                .to_string_lossy()
                .starts_with(SETTINGS_DIR_PREFIX)
            {
                let _ = fs::remove_dir_all(e.path());
            }
        }
    }
}

/// Public keys found in `<home>/.ssh` (ed25519 first, then ecdsa, rsa), as (file, key line).
pub fn find_ssh_keys(home: &Path) -> Vec<(String, String)> {
    let mut out = vec![];
    for f in ["id_ed25519.pub", "id_ecdsa.pub", "id_rsa.pub"] {
        let p = home.join(".ssh").join(f);
        if fs::metadata(&p)
            .map(|m| m.len() > 0 && m.len() < 16 * 1024)
            .unwrap_or(false)
            && let Ok(s) = fs::read_to_string(&p)
        {
            let line = s.lines().next().unwrap_or("").trim().to_string();
            if is_public_key(&line) {
                out.push((format!("~/.ssh/{f}"), line));
            }
        }
    }
    out
}

pub fn is_public_key(k: &str) -> bool {
    ["ssh-ed25519 ", "ssh-rsa ", "ecdsa-sha2-", "sk-"]
        .iter()
        .any(|p| k.starts_with(p))
}

/// Folders (with a given marker file) in `root`, newest first: backups (`backup.json`) or fingerprints.
pub fn list_folders(root: &Path, marker: &[&str]) -> Vec<Value> {
    let mut v: Vec<(std::time::SystemTime, Value)> = vec![];
    if let Ok(rd) = fs::read_dir(root) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && marker.iter().any(|m| p.join(m).exists()) {
                let t = e
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::UNIX_EPOCH);
                let secs = t
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                v.push((
                    t,
                    json!({"name": e.file_name().to_string_lossy(), "path": p, "modified": secs}),
                ));
            }
        }
    }
    v.sort_by_key(|a| std::cmp::Reverse(a.0));
    v.into_iter().map(|x| x.1).collect()
}

// ---------------------------------------------------------------- the library (docs/design/library.md 4.2)

/// The window keeps only which folder the library is in and the library's id, so it can tell the
/// same library from another one at the same path. Nothing else about the library lives here.
pub fn library_pointer_path(config_dir: &Path) -> PathBuf {
    config_dir.join("library.json")
}

/// A pointer is `{ "library": "<path>", "library_id": "lib-<hex>" }` and nothing more.
pub fn sanitize_pointer(v: &Value) -> Option<Value> {
    let o = v.as_object()?;
    let path = o.get("library")?.as_str()?;
    let id = o.get("library_id")?.as_str()?;
    let id_ok =
        id.starts_with("lib-") && id.len() <= 40 && id[4..].chars().all(|c| c.is_ascii_hexdigit());
    if path.is_empty() || path.len() >= 4096 || !id_ok {
        return None;
    }
    Some(json!({"library": path, "library_id": id}))
}

pub fn load_library_pointer(config_dir: &Path) -> Option<Value> {
    fs::read(library_pointer_path(config_dir))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| sanitize_pointer(&v))
}

pub fn save_library_pointer(config_dir: &Path, v: &Value) -> std::io::Result<()> {
    let clean =
        sanitize_pointer(v).ok_or_else(|| std::io::Error::other("not a library pointer"))?;
    fs::create_dir_all(config_dir)?;
    fs::write(
        library_pointer_path(config_dir),
        serde_json::to_vec_pretty(&clean).unwrap(),
    )
}

pub fn clear_library_pointer(config_dir: &Path) {
    let _ = fs::remove_file(library_pointer_path(config_dir));
}

// ---------------------------------------------------------------- names the person gave a board

pub fn board_names_path(config_dir: &Path) -> PathBuf {
    config_dir.join("board_names.json")
}

/// The command line has no nickname yet (design 10): the window keeps the optional name of a
/// board here, by board key. A short plain string, no control characters.
pub fn clean_name(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(40)
        .collect()
}

pub fn load_board_names(config_dir: &Path) -> Value {
    let raw: Value = fs::read(board_names_path(config_dir))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_else(|| json!({}));
    let mut out = Map::new();
    if let Some(o) = raw.as_object() {
        for (k, v) in o.iter().take(500) {
            if let Some(n) = v.as_str() {
                let n = clean_name(n);
                if !n.is_empty() && k.len() < 200 {
                    out.insert(k.clone(), Value::String(n));
                }
            }
        }
    }
    Value::Object(out)
}

pub fn save_board_name(config_dir: &Path, key: &str, name: &str) -> std::io::Result<()> {
    let mut all = load_board_names(config_dir);
    let n = clean_name(name);
    let m = all.as_object_mut().unwrap();
    if n.is_empty() {
        m.remove(key);
    } else {
        m.insert(key.to_string(), Value::String(n));
    }
    fs::create_dir_all(config_dir)?;
    fs::write(
        board_names_path(config_dir),
        serde_json::to_vec_pretty(&all).unwrap(),
    )
}

// ---------------------------------------------------------------- the name a board was given on the network

pub fn board_hostnames_path(config_dir: &Path) -> PathBuf {
    config_dir.join("board_hostnames.json")
}

/// A host name as the box takes it: lower-case letters, digits and '-', up to 63, not starting or ending with '-'.
pub fn valid_hostname(h: &str) -> bool {
    !h.is_empty()
        && h.len() <= 63
        && !h.starts_with('-')
        && !h.ends_with('-')
        && h.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The name on the network the person last gave each board (by board key), so writing the same
/// board again suggests the same name and the box keeps its address. Only valid names are read.
pub fn load_board_hostnames(config_dir: &Path) -> Value {
    let raw: Value = fs::read(board_hostnames_path(config_dir))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_else(|| json!({}));
    let mut out = Map::new();
    if let Some(o) = raw.as_object() {
        for (k, v) in o.iter().take(500) {
            if let Some(n) = v.as_str()
                && valid_hostname(n)
                && k.len() < 200
            {
                out.insert(k.clone(), Value::String(n.to_string()));
            }
        }
    }
    Value::Object(out)
}

pub fn save_board_hostname(config_dir: &Path, key: &str, name: &str) -> std::io::Result<()> {
    if key.is_empty() || key.len() >= 200 || !valid_hostname(name) {
        return Ok(());
    }
    let mut all = load_board_hostnames(config_dir);
    all.as_object_mut()
        .unwrap()
        .insert(key.to_string(), Value::String(name.to_string()));
    fs::create_dir_all(config_dir)?;
    fs::write(
        board_hostnames_path(config_dir),
        serde_json::to_vec_pretty(&all).unwrap(),
    )
}

// ---------------------------------------------------------------- what a folder is on

/// The file system kind of the mount that holds `path`, from the text of `mount` (macOS:
/// `/dev/disk5s2 on /Volumes/X (apfs, local)`; Linux: `/dev/sda1 on /mnt/x type ext4 (rw)`).
/// The longest mount point that is a parent of the path wins.
pub fn fs_kind_from_mount(mount_text: &str, path: &Path) -> Option<String> {
    let mut best: Option<(usize, String)> = None;
    for line in mount_text.lines() {
        let Some((_, rest)) = line.split_once(" on ") else {
            continue;
        };
        let (point, kind) = if let Some((p, t)) = rest.split_once(" type ") {
            (p, t.split_whitespace().next().unwrap_or("").to_string())
        } else if let Some((p, t)) = rest.rsplit_once(" (") {
            (
                p,
                t.split([',', ')']).next().unwrap_or("").trim().to_string(),
            )
        } else {
            continue;
        };
        if kind.is_empty() || !path.starts_with(point) {
            continue;
        }
        if best.as_ref().is_none_or(|(n, _)| point.len() > *n) {
            best = Some((point.len(), kind.to_ascii_lowercase()));
        }
    }
    best.map(|b| b.1)
}

/// The nearest folder of `path` that exists (the library folder may not be made yet).
pub fn existing_parent(path: &Path) -> Option<PathBuf> {
    let mut p = path.to_path_buf();
    loop {
        if p.exists() {
            return fs::canonicalize(&p).ok();
        }
        if !p.pop() {
            return None;
        }
    }
}

/// What the old `Documents/SkyCtl Imager` holds: how many backups, fingerprints and releases. The
/// window does not judge them (the command line's `library adopt` leaves out our own systems).
pub fn old_home_summary(home: &Path) -> Value {
    let count = |sub: &str, marker: &[&str]| list_folders(&home.join(sub), marker).len();
    let releases = fs::read_dir(home.join("Releases"))
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    !n.starts_with('.')
                })
                .count()
        })
        .unwrap_or(0);
    json!({
        "path": home,
        "backups": count("Backups", &["backup.json"]),
        "fingerprints": count("Fingerprints", &["fingerprint.json", "manifest.json"]),
        "releases": releases,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_firmware_folder_is_remembered_as_a_path_only() {
        let d = tempfile::tempdir().unwrap();
        save_remembered(
            d.path(),
            &json!({"firmware_from":"/Volumes/X/backup-stock/asiair-plus-cm4-1","hostname":"a"}),
        )
        .unwrap();
        assert_eq!(
            load_remembered(d.path())["firmware_from"],
            "/Volumes/X/backup-stock/asiair-plus-cm4-1"
        );
        let clean = sanitize_remembered(&json!({"firmware_from":{"x":"y"}}));
        assert!(clean.get("firmware_from").is_none());
        assert!(
            sanitize_remembered(&json!({"backup_to":["x"]}))
                .get("backup_to")
                .is_none()
        );
        assert!(
            sanitize_remembered(&json!({"backup_to":"/Volumes/X/b"}))
                .get("backup_to")
                .is_some()
        );
    }

    #[test]
    fn remembered_never_keeps_a_password() {
        let d = tempfile::tempdir().unwrap();
        let v = json!({"hostname":"asiair-cm4-7f3a","timezone":"Europe/Madrid","country":"ES","country_chosen":true,"hotspot_name":"Field",
            "wifi_password":"hunter22","password_hash":"$6$x","admin_password":"p","user_password":"p","hotspot_password":"p","ssh_keys":["ssh-ed25519 AAAA"]});
        save_remembered(d.path(), &v).unwrap();
        let raw = fs::read_to_string(remembered_path(d.path())).unwrap();
        for bad in ["hunter22", "$6$", "password", "psk"] {
            assert!(!raw.contains(bad), "{bad} was kept");
        }
        let back = load_remembered(d.path());
        assert_eq!(back["country"], "ES");
        assert_eq!(back["ssh_keys"][0], "ssh-ed25519 AAAA");
        // A hand-edited file with a password is cleaned on load too.
        fs::write(
            remembered_path(d.path()),
            br#"{"country":"US","wifi_password":"x"}"#,
        )
        .unwrap();
        assert!(load_remembered(d.path()).get("wifi_password").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn settings_file_is_private_and_removed() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let f = write_settings(d.path(), &json!({"hostname":"x"})).unwrap();
        let fm = fs::metadata(&f).unwrap().permissions().mode() & 0o777;
        let dm = fs::metadata(f.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!((fm, dm), (0o600, 0o700));
        remove_settings(&f).unwrap();
        assert!(!f.exists() && !f.parent().unwrap().exists());
        // It refuses to delete anything that is not one of its folders.
        let other = d.path().join("other");
        fs::create_dir(&other).unwrap();
        fs::write(other.join("settings.json"), b"{}").unwrap();
        assert!(remove_settings(&other.join("settings.json")).is_err());
        assert!(other.exists());
    }

    #[test]
    fn stale_settings_are_removed_at_start() {
        let d = tempfile::tempdir().unwrap();
        let f = write_settings(d.path(), &json!({})).unwrap();
        let keep = d.path().join("keep");
        fs::create_dir(&keep).unwrap();
        remove_stale_settings(d.path());
        assert!(!f.exists());
        assert!(keep.exists());
    }

    #[test]
    fn ssh_keys_are_found_in_order_and_junk_is_ignored() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join(".ssh")).unwrap();
        fs::write(d.path().join(".ssh/id_rsa.pub"), "ssh-rsa AAAA me@x\n").unwrap();
        fs::write(
            d.path().join(".ssh/id_ed25519.pub"),
            "ssh-ed25519 BBBB me@x\n",
        )
        .unwrap();
        fs::write(d.path().join(".ssh/id_ecdsa.pub"), "not a key\n").unwrap();
        let k = find_ssh_keys(d.path());
        assert_eq!(k.len(), 2);
        assert!(k[0].1.starts_with("ssh-ed25519"));
        assert!(k[1].1.starts_with("ssh-rsa"));
    }

    #[test]
    fn folders_are_listed_by_marker() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("a")).unwrap();
        fs::write(d.path().join("a/backup.json"), b"{}").unwrap();
        fs::create_dir(d.path().join("b")).unwrap();
        let l = list_folders(d.path(), &["backup.json"]);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0]["name"], "a");
    }

    #[test]
    fn the_library_pointer_holds_a_path_and_an_id_and_nothing_else() {
        let d = tempfile::tempdir().unwrap();
        assert!(load_library_pointer(d.path()).is_none());
        save_library_pointer(
            d.path(),
            &json!({"library":"/Volumes/Astro Backups/SkyCtl Library","library_id":"lib-4f0c2a9e","password":"x"}),
        )
        .unwrap();
        let p = load_library_pointer(d.path()).unwrap();
        assert_eq!(p["library_id"], "lib-4f0c2a9e");
        assert!(p.get("password").is_none());
        for bad in [
            json!({"library":"","library_id":"lib-4f"}),
            json!({"library":"/x","library_id":"evil"}),
            json!({"library":"/x","library_id":"lib-zz"}),
            json!({"library":["x"],"library_id":"lib-4f"}),
        ] {
            assert!(sanitize_pointer(&bad).is_none(), "{bad}");
            assert!(save_library_pointer(d.path(), &bad).is_err());
        }
        clear_library_pointer(d.path());
        assert!(load_library_pointer(d.path()).is_none());
    }

    #[test]
    fn a_boards_host_name_is_kept_by_board_key_and_only_a_valid_one() {
        let d = tempfile::tempdir().unwrap();
        save_board_hostname(d.path(), "cm4:serial:aaaa91d2", "asiair-cm4-a312").unwrap();
        save_board_hostname(d.path(), "cm4:serial:bbbb4a07", "Bad Name").unwrap();
        save_board_hostname(d.path(), "cm4:serial:cccc0001", "-bad").unwrap();
        let n = load_board_hostnames(d.path());
        assert_eq!(n["cm4:serial:aaaa91d2"], "asiair-cm4-a312");
        assert_eq!(n.as_object().unwrap().len(), 1);
        // the same board again: the new name replaces the old
        save_board_hostname(d.path(), "cm4:serial:aaaa91d2", "pier").unwrap();
        assert_eq!(
            load_board_hostnames(d.path())["cm4:serial:aaaa91d2"],
            "pier"
        );
        // a hand-edited file with a bad name is not read
        fs::write(board_hostnames_path(d.path()), br#"{"k":"A b","j":"ok-1"}"#).unwrap();
        let n = load_board_hostnames(d.path());
        assert!(n.get("k").is_none() && n["j"] == "ok-1");
    }

    #[test]
    fn a_board_name_is_short_plain_text_kept_by_board_key() {
        let d = tempfile::tempdir().unwrap();
        save_board_name(d.path(), "cm4:serial:aaaa91d2", "  Pier\u{7}box  ").unwrap();
        save_board_name(d.path(), "cm4:serial:bbbb4a07", &"x".repeat(100)).unwrap();
        let n = load_board_names(d.path());
        assert_eq!(n["cm4:serial:aaaa91d2"], "Pierbox");
        assert_eq!(n["cm4:serial:bbbb4a07"].as_str().unwrap().len(), 40);
        save_board_name(d.path(), "cm4:serial:aaaa91d2", "").unwrap();
        assert!(
            load_board_names(d.path())
                .get("cm4:serial:aaaa91d2")
                .is_none()
        );
    }

    #[test]
    fn the_file_system_is_read_from_the_mount_list_on_macos_and_linux() {
        let mac = "/dev/disk3s1s1 on / (apfs, sealed, local, read-only, journaled)\n\
/dev/disk6s1 on /Volumes/Astro Backups (exfat, local, nodev, nosuid, noowners)\n\
/dev/disk7s1 on /Volumes/Astro Backups/Nested (apfs, local)\n\
/dev/disk8s1 on /Volumes/Stick (msdos, local, nodev)\n";
        assert_eq!(
            fs_kind_from_mount(mac, Path::new("/Volumes/Astro Backups/SkyCtl Library")).as_deref(),
            Some("exfat")
        );
        assert_eq!(
            fs_kind_from_mount(mac, Path::new("/Volumes/Astro Backups/Nested/x")).as_deref(),
            Some("apfs")
        );
        assert_eq!(
            fs_kind_from_mount(mac, Path::new("/Volumes/Stick/lib")).as_deref(),
            Some("msdos")
        );
        assert_eq!(
            fs_kind_from_mount(mac, Path::new("/Users/me/Library")).as_deref(),
            Some("apfs")
        );
        let linux = "/dev/sda1 on / type ext4 (rw,relatime)\n/dev/sdb1 on /media/me/Astro type vfat (rw,nosuid)\n";
        assert_eq!(
            fs_kind_from_mount(linux, Path::new("/media/me/Astro/lib")).as_deref(),
            Some("vfat")
        );
        assert_eq!(
            fs_kind_from_mount(linux, Path::new("/home/me")).as_deref(),
            Some("ext4")
        );
        // /Volumes/Astro must not match /Volumes/Astro Backups.
        let near = "/dev/a on /Volumes/Astro (exfat, local)\n/dev/b on / (apfs, local)\n";
        assert_eq!(
            fs_kind_from_mount(near, Path::new("/Volumes/Astro Backups/x")).as_deref(),
            Some("apfs")
        );
    }

    #[test]
    fn the_old_documents_folder_is_counted_not_judged() {
        let d = tempfile::tempdir().unwrap();
        for (sub, marker) in [
            ("Backups/a", "backup.json"),
            ("Backups/b", "backup.json"),
            ("Fingerprints/f", "fingerprint.json"),
        ] {
            fs::create_dir_all(d.path().join(sub)).unwrap();
            fs::write(d.path().join(sub).join(marker), b"{}").unwrap();
        }
        fs::create_dir_all(d.path().join("Releases")).unwrap();
        fs::write(d.path().join("Releases/x.tar"), b"x").unwrap();
        fs::write(d.path().join("Releases/.DS_Store"), b"x").unwrap();
        let s = old_home_summary(d.path());
        assert_eq!(
            (
                s["backups"].as_u64(),
                s["fingerprints"].as_u64(),
                s["releases"].as_u64()
            ),
            (Some(2), Some(1), Some(1))
        );
        assert_eq!(old_home_summary(&d.path().join("none"))["backups"], 0);
    }
}
