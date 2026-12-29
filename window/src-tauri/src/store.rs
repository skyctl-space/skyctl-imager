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
        let v = json!({"hostname":"asiair-cm4-7f3a","timezone":"Europe/Madrid","country":"ES","hotspot_name":"Field",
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
}
