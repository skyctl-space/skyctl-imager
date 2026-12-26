//! The first-boot seed (proposal 2.6): the person's settings and the box's own Wi-Fi and
//! Bluetooth firmware, read from their backup on this computer, packed into a small tar with a
//! header and written raw into the box's swap partition. On first start the base system reads
//! it, applies it, and makes the partition swap again (which erases the seed).
//!
//! Layout: `SKYCTL-SEED\0` (12 bytes), format u32 LE, payload length u64 LE, SHA-256 of the
//! payload (32 bytes), zero padding to 512 bytes, then the payload (a tar with
//! `settings.json` and `firmware/<name>`), padded with zeros to whole sectors.
//!
//! Passwords travel in plain text inside the seed (the base hashes them on first start and
//! the seed is then overwritten); the seed lives only on the box and is never sent anywhere.

use crate::backup::VerifiedBackup;
use crate::boxdef::BoxDef;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MAGIC: &[u8; 12] = b"SKYCTL-SEED\0";
pub const HEADER: usize = 512;
/// The seed may not be larger than this (the restore overwrites this much of the swap partition).
pub const MAX_SEED: usize = 8 << 20;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    /// `skyctl` or `base`.
    pub system: String,
    pub wifi_name: String,
    pub wifi_password: String,
    pub country: String,
    pub hostname: String,
    /// SkyCtl only, optional.
    #[serde(default)]
    pub admin_password: String,
    /// Base only.
    #[serde(default)]
    pub user_name: String,
    #[serde(default)]
    pub user_password: String,
    #[serde(default)]
    pub ssh_key: String,
}

/// Two-letter country codes the screens offer (a short list; the base accepts any ISO 3166 code).
pub const COUNTRIES: &[(&str, &str)] = &[
    ("AR", "Argentina"), ("AT", "Austria"), ("AU", "Australia"), ("BE", "Belgium"), ("BR", "Brazil"),
    ("CA", "Canada"), ("CH", "Switzerland"), ("CL", "Chile"), ("CZ", "Czechia"), ("DE", "Germany"),
    ("DK", "Denmark"), ("ES", "Spain"), ("FI", "Finland"), ("FR", "France"), ("GB", "United Kingdom"),
    ("GR", "Greece"), ("HU", "Hungary"), ("IE", "Ireland"), ("IL", "Israel"), ("IN", "India"),
    ("IT", "Italy"), ("JP", "Japan"), ("KR", "South Korea"), ("MX", "Mexico"), ("NL", "Netherlands"),
    ("NO", "Norway"), ("NZ", "New Zealand"), ("PL", "Poland"), ("PT", "Portugal"), ("SE", "Sweden"),
    ("SG", "Singapore"), ("TW", "Taiwan"), ("US", "United States"), ("UY", "Uruguay"), ("ZA", "South Africa"),
];

/// Checks the settings; the error names the field the screen should mark.
pub fn validate(s: &Settings) -> std::result::Result<(), (String, String)> {
    let bad = |f: &str, m: &str| Err((f.to_string(), m.to_string()));
    if s.system != "skyctl" && s.system != "base" {
        return bad("system", "Choose a system first.");
    }
    let n = s.wifi_name.trim();
    if n.is_empty() || n.len() > 32 || n.chars().any(|c| c.is_control()) {
        return bad("wifi_name", "1 to 32 characters.");
    }
    if s.wifi_password.len() < 8 || s.wifi_password.len() > 63 || !s.wifi_password.is_ascii() {
        return bad("wifi_password", "8 to 63 characters, letters, digits and signs only.");
    }
    if !COUNTRIES.iter().any(|(c, _)| *c == s.country) {
        return bad("country", "Choose your country.");
    }
    let h = &s.hostname;
    if h.is_empty()
        || h.len() > 63
        || h.starts_with('-')
        || h.ends_with('-')
        || !h.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return bad("hostname", "Lower-case letters, digits and '-', up to 63.");
    }
    if s.system == "skyctl" && !s.admin_password.is_empty() && s.admin_password.len() < 8 {
        return bad("admin_password", "At least 8 characters, or leave it empty.");
    }
    if s.system == "base" {
        let u = &s.user_name;
        let ok_first = u.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c == '_');
        if !ok_first
            || u.len() > 32
            || !u.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
            || u == "root"
        {
            return bad("user_name", "Lower-case letters, digits, '_' and '-'; not root.");
        }
        if s.user_password.len() < 8 {
            return bad("user_password", "Required, at least 8 characters: SSH is on.");
        }
        let k = s.ssh_key.trim();
        if !k.is_empty()
            && !(k.starts_with("ssh-ed25519 ") || k.starts_with("ssh-rsa ") || k.starts_with("ecdsa-sha2-"))
        {
            return bad("ssh_key", "Not an SSH public key (.pub).");
        }
    }
    Ok(())
}

/// The box's own firmware files found in the backup's system partition (an ext4 image read
/// on this computer, read-only). Returns the files found and the names not found.
pub fn firmware_from_backup(b: &BoxDef, backup: &VerifiedBackup) -> Result<(Vec<(String, Vec<u8>)>, Vec<String>)> {
    let (_, path) = backup.part(&b.install().system)?;
    let fs = ext4_view::Ext4::load_from_path(&path).map_err(|e| Error::BackupBad(format!("the system part is not readable as ext4: {e}")))?;
    let mut found = Vec::new();
    let mut missing = Vec::new();
    for fw in &b.firmware {
        let mut got = None;
        for p in &fw.paths {
            if let Ok(data) = fs.read(p.as_str()) {
                got = Some(data);
                break;
            }
        }
        match got {
            Some(d) => found.push((fw.name.clone(), d)),
            None => missing.push(fw.name.clone()),
        }
    }
    Ok((found, missing))
}

#[derive(Serialize)]
struct SeedSettings<'a> {
    format: u32,
    box_id: &'a str,
    #[serde(flatten)]
    settings: &'a Settings,
    data_partition: DataPart<'a>,
}

#[derive(Serialize)]
struct DataPart<'a> {
    partlabel: &'a str,
    filesystem: &'a str,
    label: &'a str,
    format_on_first_start: bool,
}

pub fn build(b: &BoxDef, s: &Settings, firmware: &[(String, Vec<u8>)]) -> Result<Vec<u8>> {
    validate(s).map_err(|(f, m)| Error::Settings(format!("{f}: {m}")))?;
    let settings = SeedSettings {
        format: 1,
        box_id: &b.id,
        settings: s,
        data_partition: DataPart { partlabel: &b.install().data, filesystem: "ext4", label: &b.data_label, format_on_first_start: true },
    };
    let json = serde_json::to_vec_pretty(&settings).unwrap();
    let mut tar = tar::Builder::new(Vec::new());
    let mut add = |name: &str, data: &[u8], mode: u32| -> Result<()> {
        let mut h = tar::Header::new_ustar();
        h.set_size(data.len() as u64);
        h.set_mode(mode);
        h.set_mtime(0);
        h.set_cksum();
        tar.append_data(&mut h, name, data)?;
        Ok(())
    };
    add("settings.json", &json, 0o600)?;
    for (name, data) in firmware {
        add(&format!("firmware/{name}"), data, 0o644)?;
    }
    let payload = tar.into_inner()?;
    let mut out = vec![0u8; HEADER];
    out[..12].copy_from_slice(MAGIC);
    out[12..16].copy_from_slice(&1u32.to_le_bytes());
    out[16..24].copy_from_slice(&(payload.len() as u64).to_le_bytes());
    out[24..56].copy_from_slice(&Sha256::digest(&payload));
    out.extend_from_slice(&payload);
    out.resize(out.len().div_ceil(512) * 512, 0);
    if out.len() > MAX_SEED {
        return Err(Error::Settings("the settings and firmware are too large for the seed".into()));
    }
    Ok(out)
}

/// Reads a seed back (tests, and the base's reader follows the same rules).
pub fn parse(raw: &[u8]) -> Option<(Settings, Vec<String>)> {
    if raw.len() < HEADER || &raw[..12] != MAGIC {
        return None;
    }
    let len = u64::from_le_bytes(raw[16..24].try_into().ok()?) as usize;
    let payload = raw.get(HEADER..HEADER + len)?;
    if Sha256::digest(payload)[..] != raw[24..56] {
        return None;
    }
    let mut ar = tar::Archive::new(payload);
    let mut settings = None;
    let mut files = Vec::new();
    for e in ar.entries().ok()? {
        let mut e = e.ok()?;
        let name = e.path().ok()?.to_string_lossy().into_owned();
        if name == "settings.json" {
            let mut v = Vec::new();
            std::io::Read::read_to_end(&mut e, &mut v).ok()?;
            settings = serde_json::from_slice::<Settings>(&v).ok();
        } else {
            files.push(name);
        }
    }
    Some((settings?, files))
}
