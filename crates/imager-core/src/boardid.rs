//! Which board is this? A board's key is one hardware id read from the device in THIS run, with
//! a fallback, never the contents of its disk (one labelled exception: the RK3568's interim
//! disk key, until a hardware id is proven). See docs/design/library.md section 3.
//!
//! UNVERIFIED ON HARDWARE: that the CM4's second-stage USB serial string is the board serial, and
//! that the metadata is sent at all, is read from Raspberry Pi's `usbboot` and has not been
//! checked on a unit. The RK3568's key is the disk GUID plus capacity (`strength: disk`).
//!
//! A serial is a unit's id: screens show [`last4`], and anything written to a log or a report goes
//! through [`redact`].

use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What the transport read from the module, as it came.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RawIds {
    pub usb_serial_stage2: Option<String>,
    pub usb_serial_stage1: Option<String>,
    pub metadata: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Strength {
    /// A hardware id (the SoC's serial).
    Hardware,
    /// The Ethernet MAC from the OTP, used only when there is no serial.
    Mac,
    /// Taken from the disk's contents (the RK3568's interim key).
    Disk,
}

/// A board as this run read it. Only the functions of this module make one (the library's gate
/// takes it as the proof that the key was read from the device in this run).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardId {
    key: String,
    aliases: Vec<String>,
    strength: Strength,
    ids: RawIds,
}

fn norm_serial(s: &str) -> Option<String> {
    let t = s.trim().trim_start_matches("0x").to_ascii_lowercase();
    let ok = !t.is_empty()
        && t.len() <= 32
        && t.chars().all(|c| c.is_ascii_alphanumeric())
        && t.chars().any(|c| c != '0');
    ok.then_some(t)
}

fn norm_mac(s: &str) -> Option<String> {
    let t: String = s
        .trim()
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect::<String>()
        .to_ascii_lowercase();
    (t.len() == 12 && t.chars().any(|c| c != '0')).then(|| {
        t.as_bytes()
            .chunks(2)
            .map(|c| std::str::from_utf8(c).unwrap())
            .collect::<Vec<_>>()
            .join("-")
    })
}

impl BoardId {
    /// The CM4: `cm4:serial:<hex>` from the second stage's string, `cm4:mac:<MAC>` as its alias
    /// (or as the key when no serial was read). `None`: the board did not say who it is.
    pub fn from_cm4(ids: &RawIds) -> Option<BoardId> {
        let serial = ids.usb_serial_stage2.as_deref().and_then(norm_serial);
        let mac = ids.metadata.get("MAC_ADDR").and_then(|m| norm_mac(m));
        let (key, aliases, strength) = match (&serial, &mac) {
            (Some(s), m) => (
                format!("cm4:serial:{s}"),
                m.iter().map(|m| format!("cm4:mac:{m}")).collect(),
                Strength::Hardware,
            ),
            (None, Some(m)) => (format!("cm4:mac:{m}"), vec![], Strength::Mac),
            (None, None) => return None,
        };
        Some(BoardId {
            key,
            aliases,
            strength,
            ids: ids.clone(),
        })
    }

    /// The RK3568's interim key: the GPT disk GUID and the capacity (`crate::identity`).
    pub fn from_rk3568_disk(identity: &str) -> BoardId {
        BoardId {
            key: format!("rk3568:gpt:{identity}"),
            aliases: vec![],
            strength: Strength::Disk,
            ids: RawIds::default(),
        }
    }

    pub fn key(&self) -> &str {
        &self.key
    }
    pub fn aliases(&self) -> &[String] {
        &self.aliases
    }
    pub fn strength(&self) -> Strength {
        self.strength
    }
    pub fn ids(&self) -> &RawIds {
        &self.ids
    }
    pub fn last4(&self) -> String {
        last4(&self.key)
    }
    /// The folder name of this board in a library.
    pub fn folder(&self) -> String {
        folder_of(&self.key)
    }
}

pub fn folder_of(key: &str) -> String {
    key.replace(':', "-")
}

/// The last four characters of the id inside a key (`cm4:serial:7c3e91d2` gives `91d2`).
pub fn last4(key: &str) -> String {
    let id: Vec<char> = key
        .rsplit(':')
        .next()
        .unwrap_or(key)
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    id[id.len().saturating_sub(4)..].iter().collect()
}

/// "board ...91d2": how a screen names a board.
pub fn shown(key: &str) -> String {
    format!("board ...{}", last4(key))
}

/// Replaces every board key and every long hex id (a serial, a MAC, an identity) in `text` by its
/// last four characters, for logs and reports.
pub fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, tok) in text
        .split_inclusive(|c: char| c.is_whitespace() || c == '"' || c == ',')
        .enumerate()
    {
        let _ = i;
        out.push_str(&redact_token(tok));
    }
    out
}

fn redact_token(tok: &str) -> String {
    let core = tok.trim_end_matches(|c: char| {
        c.is_whitespace() || c == '"' || c == ',' || c == '.' || c == ')' || c == ';'
    });
    let tail = &tok[core.len()..];
    let lead_len = core.len() - core.trim_start_matches(['"', '(']).len();
    let (lead, core) = core.split_at(lead_len);
    let is_key = [
        "cm4:serial:",
        "cm4:mac:",
        "rk3568:gpt:",
        "rk3568:serial:",
        "rk3568:sn:",
    ]
    .iter()
    .any(|p| core.starts_with(p));
    let is_hex = core.len() >= 12
        && core
            .chars()
            .all(|c| c.is_ascii_hexdigit() || c == '-' || c == ':')
        && core.chars().filter(|c| c.is_ascii_hexdigit()).count() >= 10;
    if is_key {
        let kind = core.rsplit_once(':').map(|x| x.0).unwrap_or("");
        format!("{lead}{kind}:...{}{tail}", last4(core))
    } else if is_hex {
        format!("{lead}...{}{tail}", last4(core))
    } else {
        tok.to_string()
    }
}

/// The error for two ids that disagree.
pub fn conflict(a: &str, b: &str) -> Error {
    Error::IdentityConflict(format!(
        "two ids of one board disagree ({} and {}): nothing is guessed, nothing was written. `library show` lists both.",
        shown(a),
        shown(b)
    ))
}

/// Rejects a key that is not made by this module's functions (a typed `--board`).
pub fn parse_key(s: &str) -> Result<String> {
    let k = s.trim().to_ascii_lowercase();
    let ok = [
        "cm4:serial:",
        "cm4:mac:",
        "rk3568:gpt:",
        "rk3568:serial:",
        "rk3568:sn:",
    ]
    .iter()
    .any(|p| k.starts_with(p) && k.len() > p.len())
        && k.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == ':' || c == '-');
    if ok {
        Ok(k)
    } else {
        Err(Error::Settings(format!(
            "{s:?} is not a board key (like cm4:serial:...)"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(serial: Option<&str>, mac: Option<&str>) -> RawIds {
        let mut m = BTreeMap::new();
        if let Some(x) = mac {
            m.insert("MAC_ADDR".to_string(), x.to_string());
        }
        RawIds {
            usb_serial_stage2: serial.map(|s| s.into()),
            usb_serial_stage1: None,
            metadata: m,
        }
    }

    #[test]
    fn a_cm4_key_is_its_serial_with_the_mac_as_alias() {
        let b = BoardId::from_cm4(&ids(Some("7C3E91D2"), Some("AA:BB:CC:00:11:22"))).unwrap();
        assert_eq!(b.key(), "cm4:serial:7c3e91d2");
        assert_eq!(b.aliases(), ["cm4:mac:aa-bb-cc-00-11-22"]);
        assert_eq!(b.last4(), "91d2");
        assert_eq!(b.folder(), "cm4-serial-7c3e91d2");
        assert_eq!(b.strength(), Strength::Hardware);
    }

    #[test]
    fn without_a_serial_the_mac_keys_and_without_both_there_is_no_board() {
        let b = BoardId::from_cm4(&ids(None, Some("aa:bb:cc:00:11:22"))).unwrap();
        assert_eq!(b.key(), "cm4:mac:aa-bb-cc-00-11-22");
        assert_eq!(b.strength(), Strength::Mac);
        assert!(BoardId::from_cm4(&ids(None, None)).is_none());
        assert!(
            BoardId::from_cm4(&ids(Some("00000000"), None)).is_none(),
            "all zeros is no id"
        );
        assert!(BoardId::from_cm4(&ids(Some("  "), None)).is_none());
    }

    #[test]
    fn redaction_keeps_only_the_last_four() {
        let s =
            redact("board cm4:serial:7c3e91d2 mac aa-bb-cc-00-11-22, ok \"d800001234567890\" done");
        assert!(!s.contains("7c3e91d2"), "{s}");
        assert!(!s.contains("aa-bb-cc"), "{s}");
        assert!(!s.contains("d80000123456"), "{s}");
        assert!(
            s.contains("cm4:serial:...91d2") && s.contains("...1122") && s.contains("...7890"),
            "{s}"
        );
        assert_eq!(redact("nothing to hide here"), "nothing to hide here");
    }

    #[test]
    fn keys_typed_by_hand_are_checked() {
        assert!(parse_key("CM4:serial:7c3e91d2").is_ok());
        assert!(parse_key("serial:7c3e91d2").is_err());
        assert!(parse_key("cm4:serial:").is_err());
        assert!(parse_key("cm4:serial:../x").is_err());
    }
}
