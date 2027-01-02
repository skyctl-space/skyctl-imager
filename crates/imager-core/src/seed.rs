//! The first-boot seed, in Nightbase's format (Nightbase's `docs/seed-format.md`): the person's
//! settings and any firmware, written raw to the box's seed partition when the bundle asks for
//! one. On first start the base reads it once, applies it and overwrites it with zeros.
//!
//! Layout (little endian): a 4096-byte header (`NIGHTBASE-SEED\0\0`, format version 1, flags 0,
//! payload length u64, SHA-256 of the payload, zeros), then the payload: an uncompressed POSIX
//! (ustar) tar of regular files, `settings.json` and `firmware/<seed_name>`. The tar is padded
//! with zeros to whole sectors.
//!
//! **A plain password is never in a seed.** The person's password is hashed here (SHA-512 crypt,
//! `$6$`, with a random salt) into `login.password_hash`; the settings may instead carry a hash
//! made elsewhere (`password_hash`), which is checked to be one. The login user is always
//! `astro` on a Nightbase system.

use crate::boxdef::BoxDef;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub const MAGIC: &[u8; 16] = b"NIGHTBASE-SEED\0\0";
pub const HEADER: usize = 4096;
/// The seed may not be larger than this (Nightbase reads at most 16 MiB of payload, a member at most 4 MiB).
pub const MAX_SEED: usize = 8 << 20;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    /// `skyctl` or `base`.
    pub system: String,
    #[serde(default)]
    pub wifi_name: String,
    #[serde(default)]
    pub wifi_password: String,
    /// The person's home Wi-Fi network (name and key), which the box joins at first start. Both empty: none.
    /// The key is kept nowhere but in the seed written to the box (the window and the settings file
    /// are the only other places, as for the hotspot's).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub home_wifi_name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub home_wifi_password: String,
    /// Set for an image (see [`Settings::for_image`]): its seed reader understands `wifi.networks`. False when unknown.
    #[serde(default, skip_serializing)]
    pub home_wifi_ok: bool,
    #[serde(default)]
    pub country: String,
    /// Set for an image (see [`Settings::for_image`]): its seed reader understands `wifi.country`. False when unknown.
    #[serde(default, skip_serializing)]
    pub wifi_country_ok: bool,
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
    /// Boxes with an antenna choice (the ASIAIR Plus CM4): `internal` or `external`. Empty: the
    /// box's own default (the stock system's setting).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub antenna: String,
    /// A zone name such as `Europe/Madrid`; empty: the base's default (UTC).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub timezone: String,
    /// A crypt(3) hash (`$6$...` or `$y$...`) made elsewhere, used instead of hashing a password.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub password_hash: String,
    /// The hotspot's band (`a` or `bg`) and channel; empty or none: the base's default.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub band: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<u32>,
    /// No hotspot in the seed (the switch of the Wi-Fi tab is off): the Wi-Fi fields are not needed or checked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_hotspot: bool,
}

impl Settings {
    /// The window's switch is off (`no_hotspot`), or no hotspot name and no password were given
    /// (a settings file for the command line): the seed carries no `hotspot` at all.
    /// These settings for one image: its manifest's `seed.features` say whether it reads `wifi.country` (see [`Settings::country_dropped`]).
    pub fn for_image(&self, features: &[String]) -> Settings {
        let mut s = self.clone();
        s.wifi_country_ok = features.iter().any(|f| f == "wifi_country");
        s.home_wifi_ok = features.iter().any(|f| f == "wifi_networks");
        s
    }

    /// No home Wi-Fi network was given.
    pub fn home_wifi_off(&self) -> bool {
        self.home_wifi_name.is_empty() && self.home_wifi_password.is_empty()
    }

    /// A home network is given and the image cannot read `wifi.networks` (its manifest's `seed.features` lacks
    /// `wifi_networks`): it is left out of the seed (an older Nightbase refuses it), and the person must be told.
    pub fn home_wifi_dropped(&self) -> bool {
        !self.home_wifi_off() && !self.home_wifi_ok
    }

    /// The country is given, there is no hotspot to carry it (`hotspot.country`), and the image cannot read `wifi.country`:
    /// it is left out of the seed (an older Nightbase refuses a seed with a `wifi` key), and the person must be told.
    pub fn country_dropped(&self) -> bool {
        !self.country.is_empty() && self.hotspot_off() && !self.wifi_country_ok
    }

    pub fn hotspot_off(&self) -> bool {
        self.no_hotspot || (self.wifi_name.is_empty() && self.wifi_password.is_empty())
    }

    /// The person's own password for the login: the base's user password, or SkyCtl's admin one.
    fn login_password(&self) -> &str {
        if self.system == "base" {
            &self.user_password
        } else {
            &self.admin_password
        }
    }
}

/// The characters SHA-crypt's salt and digest are written in.
const CRYPT_ALPHABET: &[u8; 64] =
    b"./0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// SHA-crypt (glibc, libxcrypt, OpenSSL) uses at most this many salt characters. A longer salt
/// makes `crypt(password, stored)` return the hash with the salt cut, which is not equal to the
/// stored string, so PAM refuses the right password.
pub const CRYPT_SALT_LEN: usize = 16;

/// Hashes a password for `login.password_hash`: SHA-512 crypt (`$6$<16 salt characters>$<hash>`,
/// 5000 rounds, the default, so no `rounds=`), a random salt from the OS, locally.
pub fn hash_password(password: &str) -> Result<String> {
    let mut raw = [0u8; 16];
    getrandom::fill(&mut raw)
        .map_err(|e| Error::Settings(format!("password: no randomness: {e}")))?;
    let salt: String = raw
        .iter()
        .map(|b| CRYPT_ALPHABET[(*b & 63) as usize] as char)
        .collect();
    hash_password_with_salt(password, &salt)
}

/// The hash for a given salt of exactly 16 crypt characters (the known-answer tests use it).
pub fn hash_password_with_salt(password: &str, salt: &str) -> Result<String> {
    use sha_crypt::{CustomizedPasswordHasher, Params, ShaCrypt};
    if password.is_empty() || password.contains('\0') {
        return Err(Error::Settings("password: empty or not text".into()));
    }
    let valid = salt.len() == CRYPT_SALT_LEN && salt.bytes().all(|c| CRYPT_ALPHABET.contains(&c));
    if !valid {
        return Err(Error::Settings(
            "password: the salt must be 16 characters of ./0-9A-Za-z".into(),
        ));
    }
    // The crate writes the bytes it is given as the salt in this alphabet (3 bytes make 4
    // characters, low bits first), so 12 bytes make exactly the 16 characters asked for.
    let mut bytes = Vec::with_capacity(12);
    for g in salt.as_bytes().chunks(4) {
        let v = g.iter().enumerate().fold(0u32, |acc, (i, c)| {
            let x = CRYPT_ALPHABET.iter().position(|a| a == c).unwrap_or(0) as u32;
            acc | (x << (6 * i))
        });
        bytes.extend_from_slice(&[v as u8, (v >> 8) as u8, (v >> 16) as u8]);
    }
    let h = ShaCrypt::SHA512
        .hash_password_customized(password.as_bytes(), &bytes, None, None, Params::RECOMMENDED)
        .map_err(|e| Error::Settings(format!("password: {e}")))?;
    let h = h.as_str().replacen("$rounds=5000$", "$", 1);
    if !h.starts_with(&format!("$6${salt}$")) || !is_crypt_hash(&h) {
        return Err(Error::Settings(
            "password: the hash made is not a SHA-512 crypt hash".into(),
        ));
    }
    Ok(h)
}

/// What Nightbase accepts as `login.password_hash`, and what the system's own crypt gives back
/// unchanged: a `$5$` or `$6$` hash with a salt of at most 16 characters is checked for that
/// (an optional `rounds=N$` first); the other schemes are checked for their shape only.
pub fn is_crypt_hash(h: &str) -> bool {
    crypt_hash_problem(h).is_none()
}

/// Why a hash is not fit to be written as `login.password_hash` (None when it is).
pub fn crypt_hash_problem(h: &str) -> Option<String> {
    let Some(rest) = h.strip_prefix('$') else {
        return Some("not a crypt hash (it must start with $6$)".into());
    };
    let Some((id, body)) = rest.split_once('$') else {
        return Some("not a crypt hash".into());
    };
    if !(["y", "gy", "7", "2b", "6", "5"].contains(&id)
        && (8..=200).contains(&body.len())
        && body
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "./$=,+-".contains(c)))
    {
        return Some("not a crypt hash".into());
    }
    if id == "5" || id == "6" {
        let mut parts: Vec<&str> = body.split('$').collect();
        if parts.first().is_some_and(|p| p.starts_with("rounds=")) {
            parts.remove(0);
        }
        if parts.len() != 2 || parts[1].is_empty() {
            return Some("not a SHA-crypt hash ($6$salt$hash)".into());
        }
        if parts[0].len() > CRYPT_SALT_LEN {
            return Some(format!(
                "the salt is {} characters; SHA-crypt uses 16 at most, so the system would never accept this password (rewrite the hash)",
                parts[0].len()
            ));
        }
    }
    None
}

/// Two-letter country codes the screens offer (a list of the usual ones; the base accepts any ISO 3166 code). Keep it the same as `COUNTRIES` in `window/ui/src/model.ts`.
pub const COUNTRIES: &[(&str, &str)] = &[
    ("AR", "Argentina"),
    ("AT", "Austria"),
    ("AU", "Australia"),
    ("BE", "Belgium"),
    ("BG", "Bulgaria"),
    ("BO", "Bolivia"),
    ("BR", "Brazil"),
    ("CA", "Canada"),
    ("CH", "Switzerland"),
    ("CL", "Chile"),
    ("CN", "China"),
    ("CO", "Colombia"),
    ("CR", "Costa Rica"),
    ("CU", "Cuba"),
    ("CZ", "Czechia"),
    ("DE", "Germany"),
    ("DK", "Denmark"),
    ("DO", "Dominican Republic"),
    ("EC", "Ecuador"),
    ("EE", "Estonia"),
    ("ES", "Spain"),
    ("FI", "Finland"),
    ("FR", "France"),
    ("GB", "United Kingdom"),
    ("GR", "Greece"),
    ("GT", "Guatemala"),
    ("HK", "Hong Kong"),
    ("HN", "Honduras"),
    ("HR", "Croatia"),
    ("HU", "Hungary"),
    ("ID", "Indonesia"),
    ("IE", "Ireland"),
    ("IL", "Israel"),
    ("IN", "India"),
    ("IS", "Iceland"),
    ("IT", "Italy"),
    ("JP", "Japan"),
    ("KR", "South Korea"),
    ("LT", "Lithuania"),
    ("LU", "Luxembourg"),
    ("LV", "Latvia"),
    ("MX", "Mexico"),
    ("MY", "Malaysia"),
    ("NI", "Nicaragua"),
    ("NL", "Netherlands"),
    ("NO", "Norway"),
    ("NZ", "New Zealand"),
    ("PA", "Panama"),
    ("PE", "Peru"),
    ("PH", "Philippines"),
    ("PL", "Poland"),
    ("PR", "Puerto Rico"),
    ("PT", "Portugal"),
    ("PY", "Paraguay"),
    ("RO", "Romania"),
    ("SE", "Sweden"),
    ("SG", "Singapore"),
    ("SI", "Slovenia"),
    ("SK", "Slovakia"),
    ("SV", "El Salvador"),
    ("TH", "Thailand"),
    ("TR", "Turkey"),
    ("TW", "Taiwan"),
    ("UA", "Ukraine"),
    ("US", "United States"),
    ("UY", "Uruguay"),
    ("VE", "Venezuela"),
    ("VN", "Vietnam"),
    ("ZA", "South Africa"),
];

/// Checks the settings; the error names the field the screen should mark.
pub fn validate(s: &Settings) -> std::result::Result<(), (String, String)> {
    let bad = |f: &str, m: &str| Err((f.to_string(), m.to_string()));
    if s.system != "skyctl" && s.system != "base" {
        return bad("system", "Choose a system first.");
    }
    // No hotspot name and no hotspot password: no hotspot in the seed (the application on top
    // of the base, or nobody, runs the radio). One without the other is a mistake.
    // A country is needed by the radio whenever Wi-Fi is used; one that is given must be valid.
    if !s.country.is_empty() && !COUNTRIES.iter().any(|(c, _)| *c == s.country) {
        return bad("country", "Choose your country.");
    }
    validate_home_wifi(s)?;
    if s.hotspot_off() {
        return validate_rest(s);
    }
    if s.wifi_name.is_empty() != s.wifi_password.is_empty() {
        return bad(
            "wifi_name",
            "Give both a hotspot name and a password, or leave both empty for no hotspot.",
        );
    }
    let n = s.wifi_name.trim();
    if n.is_empty() || n.len() > 32 || n.chars().any(|c| c.is_control()) {
        return bad("wifi_name", "1 to 32 characters.");
    }
    if n != s.wifi_name || n.contains('\\') || n.chars().any(|c| c == '\x7f') {
        return bad(
            "wifi_name",
            "1 to 32 characters, no backslash, no space at either end.",
        );
    }
    if s.wifi_password.len() < 8
        || s.wifi_password.len() > 63
        || !s
            .wifi_password
            .bytes()
            .all(|c| (0x20..0x7F).contains(&c) && c != b'\\')
    {
        return bad(
            "wifi_password",
            "8 to 63 characters, letters, digits and signs only.",
        );
    }
    if s.country.is_empty() {
        return bad("country", "Choose your country.");
    }
    validate_rest(s)
}

/// The home Wi-Fi network: both the name and the key, or neither; WPA2/WPA3 personal only. The messages never
/// repeat the key. The rules are Nightbase's (`docs/seed-format.md`, `wifi.networks`).
fn validate_home_wifi(s: &Settings) -> std::result::Result<(), (String, String)> {
    let bad = |f: &str, m: &str| Err((f.to_string(), m.to_string()));
    if s.home_wifi_off() {
        return Ok(());
    }
    if s.home_wifi_name.is_empty() != s.home_wifi_password.is_empty() {
        return bad(
            "home_wifi_name",
            "Give both the name of your Wi-Fi network and its password, or leave both empty.",
        );
    }
    let n = &s.home_wifi_name;
    if n.len() > 32 || n.chars().any(|c| c.is_control() || c == '\\') {
        return bad(
            "home_wifi_name",
            "1 to 32 bytes, no backslash, no control characters.",
        );
    }
    if n.trim() != n {
        return bad(
            "home_wifi_name",
            "No space at either end of the network name.",
        );
    }
    if n.contains(';') && n.chars().all(|c| c.is_ascii_digit() || c == ';') {
        return bad(
            "home_wifi_name",
            "A name of only digits and ';' cannot be stored by the box.",
        );
    }
    let k = &s.home_wifi_password;
    let printable =
        k.len() >= 8 && k.len() <= 63 && k.bytes().all(|c| (0x20..0x7F).contains(&c) && c != b'\\');
    let hex64 = k.len() == 64 && k.bytes().all(|c| c.is_ascii_hexdigit());
    if !(printable || hex64) {
        return bad(
            "home_wifi_password",
            "8 to 63 characters (no backslash), or 64 hexadecimal digits. Open networks are not supported.",
        );
    }
    if s.country.is_empty() {
        return bad("country", "Choose your country.");
    }
    Ok(())
}

/// The checks that do not depend on the hotspot.
fn validate_rest(s: &Settings) -> std::result::Result<(), (String, String)> {
    let bad = |f: &str, m: &str| Err((f.to_string(), m.to_string()));
    let h = &s.hostname;
    if h.is_empty()
        || h.len() > 63
        || h.starts_with('-')
        || h.ends_with('-')
        || !h
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return bad("hostname", "Lower-case letters, digits and '-', up to 63.");
    }
    if !s.password_hash.is_empty() && !is_crypt_hash(&s.password_hash) {
        let why = crypt_hash_problem(&s.password_hash).unwrap_or_default();
        return bad(
            "password_hash",
            &format!(
                "Not a usable crypt hash ($6$ or $y$; {why}): a plain password is never put in a seed."
            ),
        );
    }
    if !s.timezone.is_empty()
        && !(s.timezone.len() <= 64
            && s.timezone.split('/').count() <= 3
            && s.timezone
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_+-/".contains(c)))
    {
        return bad("timezone", "A zone name such as Europe/Madrid.");
    }
    if !s.band.is_empty() && s.band != "a" && s.band != "bg" {
        return bad("band", "a or bg.");
    }
    if s.channel.is_some_and(|c| !(1..=196).contains(&c)) {
        return bad("channel", "A channel number.");
    }
    let pw = s.login_password();
    if s.system == "skyctl" && !pw.is_empty() && pw.len() < 8 {
        return bad(
            "admin_password",
            "At least 8 characters, or leave it empty.",
        );
    }
    if s.system == "base" {
        let u = &s.user_name;
        if !u.is_empty() {
            let ok_first = u
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_lowercase() || c == '_');
            if !ok_first
                || u.len() > 32
                || !u
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
                || u == "root"
            {
                return bad(
                    "user_name",
                    "Lower-case letters, digits, '_' and '-'; not root. (The login user on the box is always astro.)",
                );
            }
        }
        if pw.len() < 8 && s.password_hash.is_empty() && s.ssh_key.trim().is_empty() {
            return bad(
                "user_password",
                "Required, at least 8 characters (or an SSH key): SSH is on.",
            );
        }
        if !pw.is_empty() && pw.len() < 8 {
            return bad("user_password", "At least 8 characters.");
        }
        let k = s.ssh_key.trim();
        if !k.is_empty()
            && !(k.starts_with("ssh-ed25519 ")
                || k.starts_with("ssh-rsa ")
                || k.starts_with("ecdsa-sha2-")
                || k.starts_with("sk-"))
        {
            return bad("ssh_key", "Not an SSH public key (.pub).");
        }
    }
    Ok(())
}

/// The seed for the RK3568: the picture partition is formatted at first start (`data.format`).
/// `firmware` are files for `firmware/<name>`; the RK3568 has none (a bundle ships what it needs).
pub fn build(b: &BoxDef, s: &Settings, firmware: &[(String, Vec<u8>)]) -> Result<Vec<u8>> {
    build_with(b, s, firmware, true)
}

/// The seed for a whole-disk box: the image already carries a formatted `data` partition, so
/// nothing is asked to be formatted. The CM4's firmware comes from the person's own backup
/// (`backupcheck`), never from a bundle.
pub fn build_disk(b: &BoxDef, s: &Settings, firmware: &[(String, Vec<u8>)]) -> Result<Vec<u8>> {
    build_with(b, s, firmware, false)
}

/// `settings.json` as Nightbase reads it: format, box, hostname, timezone, login, wifi, hotspot, boot, data.
fn settings_json(b: &BoxDef, s: &Settings, format_data: bool) -> Result<Value> {
    let mut v = json!({"format": 1, "box": b.id, "hostname": s.hostname});
    if !s.timezone.is_empty() {
        v["timezone"] = json!(s.timezone);
    }
    let mut login = serde_json::Map::new();
    let hash = if !s.password_hash.is_empty() {
        Some(s.password_hash.clone())
    } else if !s.login_password().is_empty() {
        Some(hash_password(s.login_password())?)
    } else {
        None
    };
    if let Some(h) = hash {
        login.insert("password_hash".into(), json!(h));
    }
    if !s.ssh_key.trim().is_empty() {
        login.insert("authorized_keys".into(), json!([s.ssh_key.trim()]));
    }
    if !login.is_empty() {
        v["login"] = Value::Object(login);
    }
    // The country for the Wi-Fi radio (Nightbase keeps Wi-Fi blocked without one). With a hotspot it
    // travels in `hotspot.country`, which every Nightbase reads (one that predates `wifi.country`
    // refuses a seed with a `wifi` key); without one it needs `wifi.country`, sent only to an image that says it reads it
    // (`seed.features` has `wifi_country`); for an older one the country is left out (`country_dropped`).
    // With a home network (an image that reads `wifi.networks`, which also reads `wifi.country`) `wifi` carries both.
    if !s.home_wifi_off() && s.home_wifi_ok && !s.country.is_empty() {
        v["wifi"] = json!({
            "country": s.country,
            "networks": [{"ssid": s.home_wifi_name, "psk": s.home_wifi_password}],
        });
    } else if !s.country.is_empty() && s.hotspot_off() && s.wifi_country_ok {
        v["wifi"] = json!({"country": s.country});
    }
    if !s.hotspot_off() {
        let mut hs = json!({"ssid": s.wifi_name, "psk": s.wifi_password, "country": s.country});
        if !s.band.is_empty() {
            hs["band"] = json!(s.band);
        }
        if let Some(c) = s.channel {
            hs["channel"] = json!(c);
        }
        v["hotspot"] = hs;
    }
    match b.boot_config.as_ref().and_then(|c| c.antenna.as_ref()) {
        Some(a) => {
            let choice = if s.antenna.is_empty() {
                a.default.as_str()
            } else {
                s.antenna.as_str()
            };
            if !a.options.iter().any(|o| o == choice) {
                return Err(Error::Settings(format!(
                    "antenna: {choice} (choose {})",
                    a.options.join(" or ")
                )));
            }
            v["boot"] = json!({"antenna": choice});
        }
        None if !s.antenna.is_empty() => {
            return Err(Error::Settings(format!(
                "antenna: {} has no antenna choice",
                b.name
            )));
        }
        None => {}
    }
    if format_data {
        v["data"] = json!({"format": true});
    }
    Ok(v)
}

fn build_with(
    b: &BoxDef,
    s: &Settings,
    firmware: &[(String, Vec<u8>)],
    format_data: bool,
) -> Result<Vec<u8>> {
    validate(s).map_err(|(f, m)| Error::Settings(format!("{f}: {m}")))?;
    for (name, _) in firmware {
        if name.is_empty() || name.contains('/') || name.contains('\\') || name.starts_with('.') {
            return Err(Error::Settings(format!(
                "firmware name {name:?} is not a plain file name"
            )));
        }
    }
    let json = serde_json::to_vec_pretty(&settings_json(b, s, format_data)?).unwrap();
    let mut members: Vec<(String, &[u8])> = vec![("settings.json".into(), &json)];
    for (name, data) in firmware {
        members.push((format!("firmware/{name}"), data));
    }
    members.sort_by(|a, b| a.0.cmp(&b.0));
    let mut tar = tar::Builder::new(Vec::new());
    for (name, data) in &members {
        let mut h = tar::Header::new_ustar();
        h.set_size(data.len() as u64);
        h.set_mode(0o600);
        h.set_mtime(0);
        h.set_cksum();
        tar.append_data(&mut h, name, *data)?;
    }
    let payload = tar.into_inner()?;
    let mut out = vec![0u8; HEADER];
    out[..16].copy_from_slice(MAGIC);
    out[16..20].copy_from_slice(&1u32.to_le_bytes());
    out[20..24].copy_from_slice(&0u32.to_le_bytes());
    out[24..32].copy_from_slice(&(payload.len() as u64).to_le_bytes());
    out[32..64].copy_from_slice(&Sha256::digest(&payload));
    out.extend_from_slice(&payload);
    out.resize(out.len().div_ceil(512) * 512, 0);
    if out.len() > MAX_SEED {
        return Err(Error::Settings(
            "the settings and firmware are too large for the seed".into(),
        ));
    }
    Ok(out)
}

/// Reads a seed back as Nightbase's reader would (tests): `settings.json` and the member names.
/// `None` for no seed, a bad checksum or a member that is not a regular file.
pub fn parse_json(raw: &[u8]) -> Option<(Value, Vec<String>)> {
    if raw.len() < HEADER
        || &raw[..16] != MAGIC
        || raw[16..20] != 1u32.to_le_bytes()
        || raw[20..24] != [0; 4]
    {
        return None;
    }
    let len = u64::from_le_bytes(raw[24..32].try_into().ok()?) as usize;
    let payload = raw.get(HEADER..HEADER.checked_add(len)?)?;
    if Sha256::digest(payload)[..] != raw[32..64] {
        return None;
    }
    let mut ar = tar::Archive::new(payload);
    let mut settings = None;
    let mut files = Vec::new();
    for e in ar.entries().ok()? {
        let mut e = e.ok()?;
        if !e.header().entry_type().is_file() {
            return None;
        }
        let name = e.path().ok()?.to_string_lossy().into_owned();
        if name == "settings.json" {
            let mut v = Vec::new();
            std::io::Read::read_to_end(&mut e, &mut v).ok()?;
            settings = serde_json::from_slice::<Value>(&v).ok();
        } else {
            files.push(name);
        }
    }
    Some((settings?, files))
}

/// The length of the seed (header and payload) that a seed's first bytes announce: `None` when
/// they are not a seed header.
pub fn seed_len(head: &[u8]) -> Option<usize> {
    if head.len() < HEADER || &head[..16] != MAGIC || head[16..20] != 1u32.to_le_bytes() {
        return None;
    }
    let len = u64::from_le_bytes(head[24..32].try_into().ok()?) as usize;
    let total = HEADER.checked_add(len)?;
    (total <= MAX_SEED).then_some(total)
}

/// What a seed on a disk holds that cannot be rebuilt from the person's settings alone.
#[derive(Debug, Clone, Default)]
pub struct SeedOnDisk {
    /// The firmware files (`firmware/<name>`), as `(name, bytes)`.
    pub firmware: Vec<(String, Vec<u8>)>,
    /// `login.password_hash` of its `settings.json`: a plain password is hashed with a random
    /// salt at every run, so the hash that was written is the only one that can be compared.
    pub password_hash: Option<String>,
}

/// The parts of a seed that a rebuild needs. `None` when the seed does not parse (bad magic,
/// length or checksum, a member that is not a regular file).
pub fn read_on_disk(raw: &[u8]) -> Option<SeedOnDisk> {
    let total = seed_len(raw)?;
    let payload = raw.get(HEADER..total)?;
    if Sha256::digest(payload)[..] != raw[32..64] {
        return None;
    }
    let mut out = SeedOnDisk::default();
    let mut ar = tar::Archive::new(payload);
    for e in ar.entries().ok()? {
        let mut e = e.ok()?;
        if !e.header().entry_type().is_file() {
            return None;
        }
        let name = e.path().ok()?.to_string_lossy().into_owned();
        let mut v = Vec::new();
        if let Some(n) = name.strip_prefix("firmware/") {
            std::io::Read::read_to_end(&mut e, &mut v).ok()?;
            out.firmware.push((n.to_string(), v));
        } else if name == "settings.json" {
            std::io::Read::read_to_end(&mut e, &mut v).ok()?;
            let j: Value = serde_json::from_slice(&v).ok()?;
            out.password_hash = j["login"]["password_hash"].as_str().map(String::from);
        }
    }
    Some(out)
}
