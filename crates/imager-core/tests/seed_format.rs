//! The seed follows Nightbase's `docs/seed-format.md` exactly: checked byte by byte against the
//! documented layout, and (when Nightbase's own reader is at hand) by that reader.
//!
//! To run the reference reader: `NIGHTBASE_SEED_PKG=<nightbase checkout>/packages/nightbase/root/usr/lib/nightbase`
//! and `NIGHTBASE_BOX_JSON=<nightbase checkout>/flavours/rpi/boxes/asiair-plus-cm4/box.json`
//! (python3.11 or later on the path as `python3.11`). Without them that test says so and passes.

use sha2::{Digest, Sha256};
use skyctl_imager_core::boxdef;
use skyctl_imager_core::seed::{self, Settings};

fn settings() -> Settings {
    Settings {
        system: "base".into(),
        wifi_name: "Obs hotspot".into(),
        wifi_password: "longenough1".into(),
        country: "ES".into(),
        hostname: "night".into(),
        user_password: "correct horse battery".into(),
        ssh_key: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExampleExampleExample me@laptop".into(),
        timezone: "Europe/Madrid".into(),
        band: "a".into(),
        channel: Some(36),
        ..Default::default()
    }
}

fn cm4_seed() -> Vec<u8> {
    seed::build_disk(
        boxdef::find("asiair-plus-cm4").unwrap(),
        &settings(),
        &[("renesas_usb_fw.mem".into(), vec![1, 2, 3, 4, 5])],
    )
    .unwrap()
}

#[test]
fn the_header_is_the_documented_one() {
    let raw = cm4_seed();
    assert_eq!(&raw[0..16], b"NIGHTBASE-SEED\0\0");
    assert_eq!(
        u32::from_le_bytes(raw[16..20].try_into().unwrap()),
        1,
        "format version"
    );
    assert_eq!(
        u32::from_le_bytes(raw[20..24].try_into().unwrap()),
        0,
        "flags"
    );
    let len = u64::from_le_bytes(raw[24..32].try_into().unwrap()) as usize;
    assert_eq!(raw[32..64], Sha256::digest(&raw[4096..4096 + len])[..]);
    assert!(raw[64..4096].iter().all(|b| *b == 0), "zeros up to 4096");
    assert!(raw[4096 + len..].iter().all(|b| *b == 0) && raw.len().is_multiple_of(512));
}

#[test]
fn the_payload_is_a_ustar_tar_of_the_two_kinds_of_member_and_the_fields_are_nightbases() {
    let raw = cm4_seed();
    let len = u64::from_le_bytes(raw[24..32].try_into().unwrap()) as usize;
    let payload = &raw[4096..4096 + len];
    let mut ar = tar::Archive::new(payload);
    let mut names = vec![];
    let mut settings = None;
    for e in ar.entries().unwrap() {
        let mut e = e.unwrap();
        assert!(e.header().entry_type().is_file());
        assert_eq!(&e.header().as_bytes()[257..262], b"ustar");
        let name = e.path().unwrap().to_string_lossy().into_owned();
        let mut v = vec![];
        std::io::Read::read_to_end(&mut e, &mut v).unwrap();
        if name == "settings.json" {
            settings = Some(serde_json::from_slice::<serde_json::Value>(&v).unwrap());
        } else {
            assert_eq!(
                (name.as_str(), v.as_slice()),
                ("firmware/renesas_usb_fw.mem", &[1u8, 2, 3, 4, 5][..])
            );
        }
        names.push(name);
    }
    assert_eq!(names, ["firmware/renesas_usb_fw.mem", "settings.json"]);
    let s = settings.unwrap();
    // Only Nightbase's keys.
    let keys: Vec<&str> = s.as_object().unwrap().keys().map(|k| k.as_str()).collect();
    assert_eq!(
        keys.iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>(),
        [
            "boot", "format", "hostname", "hotspot", "box", "login", "timezone"
        ]
        .into_iter()
        .collect()
    );
    assert_eq!(
        (
            s["format"].clone(),
            s["box"].as_str(),
            s["hostname"].as_str(),
            s["timezone"].as_str()
        ),
        (
            1.into(),
            Some("asiair-plus-cm4"),
            Some("night"),
            Some("Europe/Madrid")
        )
    );
    assert_eq!(
        s["hotspot"],
        serde_json::json!({"ssid":"Obs hotspot","psk":"longenough1","country":"ES","band":"a","channel":36})
    );
    assert_eq!(s["boot"]["antenna"], "external");
    assert_eq!(
        s["login"]["authorized_keys"][0]
            .as_str()
            .map(|k| k.starts_with("ssh-ed25519 ")),
        Some(true)
    );
    let hash = s["login"]["password_hash"].as_str().unwrap();
    assert!(hash.starts_with("$6$") && seed::is_crypt_hash(hash));
    // No plain password anywhere in the seed.
    assert!(!String::from_utf8_lossy(&raw).contains("correct horse battery"));
}

#[test]
fn passwords_are_hashed_with_a_salt_each_time_and_a_hash_given_is_kept_but_a_plain_password_is_not_taken_for_one()
 {
    let a = seed::hash_password("pleaseletmein").unwrap();
    let b = seed::hash_password("pleaseletmein").unwrap();
    assert_ne!(a, b);
    assert!(a.starts_with("$6$") && !a.contains("pleaseletmein"));
    let mut s = settings();
    s.user_password.clear();
    s.password_hash = a.clone();
    let (j, _) = seed::parse_json(
        &seed::build_disk(boxdef::find("asiair-plus-cm4").unwrap(), &s, &[]).unwrap(),
    )
    .unwrap();
    assert_eq!(j["login"]["password_hash"], a.as_str());
    s.password_hash = "hunter2hunter2".into();
    assert_eq!(
        seed::build_disk(boxdef::find("asiair-plus-cm4").unwrap(), &s, &[])
            .unwrap_err()
            .code(),
        "settings"
    );
    assert!(seed::hash_password("").is_err());
}

#[test]
fn the_rk3568_seed_asks_for_the_data_partition_to_be_formatted_and_has_no_boot_options() {
    let mut s = settings();
    s.system = "skyctl".into();
    s.user_password.clear();
    s.ssh_key.clear();
    let raw = seed::build(boxdef::find("asiair-plus-rk3568").unwrap(), &s, &[]).unwrap();
    let (j, files) = seed::parse_json(&raw).unwrap();
    assert!(files.is_empty() && j.get("boot").is_none());
    assert_eq!(j["data"]["format"], true);
    assert!(j.get("login").is_none());
}

#[test]
fn nightbases_own_reader_accepts_what_this_writes() {
    let (Some(pkg), Some(box_json)) = (
        std::env::var_os("NIGHTBASE_SEED_PKG"),
        std::env::var_os("NIGHTBASE_BOX_JSON"),
    ) else {
        eprintln!(
            "NIGHTBASE_SEED_PKG and NIGHTBASE_BOX_JSON are not set: the reference reader is not run"
        );
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("seed.bin");
    std::fs::write(&f, cm4_seed()).unwrap();
    let script = r#"
import io, json, sys
sys.path.insert(0, sys.argv[1])
from nightbase import seed
box = json.load(open(sys.argv[2]))
with open(sys.argv[3], "rb") as fh:
    version, length, digest = seed.read_header(fh)
    fh.seek(seed.HEADER_SIZE)
    payload = seed.read_payload(fh, length, digest)
got = seed.unpack_members(payload, box)
assert got["firmware"] == {"renesas_usb_fw.mem": bytes([1, 2, 3, 4, 5])}, got["firmware"]
assert got["settings"]["boot"] == {"antenna": "external"}
assert got["settings"]["login"]["password_hash"].startswith("$6$")
print("accepted")
"#;
    let o = std::process::Command::new("python3.11")
        .arg("-I")
        .arg("-c")
        .arg(script)
        .arg(&pkg)
        .arg(&box_json)
        .arg(&f)
        .output()
        .expect("python3.11 runs");
    assert!(
        o.status.success() && String::from_utf8_lossy(&o.stdout).contains("accepted"),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
}

fn payload_settings(raw: &[u8]) -> serde_json::Value {
    let len = u64::from_le_bytes(raw[24..32].try_into().unwrap()) as usize;
    let tar = &raw[4096..4096 + len];
    // The first member is settings.json: a 512-byte header, then the content.
    let size = usize::from_str_radix(
        std::str::from_utf8(&tar[124..135])
            .unwrap()
            .trim_matches(['\0', ' ']),
        8,
    )
    .unwrap();
    serde_json::from_slice(&tar[512..512 + size]).unwrap()
}

#[test]
fn no_hotspot_name_and_no_password_means_no_hotspot_in_the_seed() {
    let mut s = settings();
    s.wifi_name.clear();
    s.wifi_password.clear();
    s.country.clear();
    assert!(seed::validate(&s).is_ok());
    let raw = seed::build_disk(boxdef::find("asiair-plus-cm4").unwrap(), &s, &[]).unwrap();
    let v = payload_settings(&raw);
    assert!(v.get("hotspot").is_none(), "{v}");
    assert_eq!(v["hostname"], "night");
}

#[test]
fn a_hotspot_name_without_a_password_or_the_reverse_is_refused() {
    let mut s = settings();
    s.wifi_password.clear();
    assert_eq!(seed::validate(&s).unwrap_err().0, "wifi_name");
    let mut s = settings();
    s.wifi_name.clear();
    assert_eq!(seed::validate(&s).unwrap_err().0, "wifi_name");
}

#[test]
fn the_other_checks_still_apply_without_a_hotspot() {
    let mut s = settings();
    s.wifi_name.clear();
    s.wifi_password.clear();
    s.hostname = "Bad_Name".into();
    assert_eq!(seed::validate(&s).unwrap_err().0, "hostname");
}

// ---- SHA-crypt: the hash must be what the system's crypt() gives back for it ----

const CRYPT_ALPHA: &str = "./0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

#[test]
fn a_known_answer_from_openssl_and_glibc_with_a_16_character_salt() {
    let h = seed::hash_password_with_salt("Test-pass word9", "0PKxwt450QCVAd2l").unwrap();
    assert_eq!(
        h,
        "$6$0PKxwt450QCVAd2l$f85ET8KHteS75TZBSXr3xpWeii5SbiigfQRoeIPlDVI6S86GC1Qvom53irdMWk9B9eUianJSFUZ4sE75lHe63."
    );
}

#[test]
fn drepper_vectors_verify_and_a_long_salt_is_cut_to_16_by_the_system() {
    use sha_crypt::{PasswordVerifier, ShaCrypt};
    // From Drepper's SHA-crypt specification (the two with 'Hello world!': the short salt, and rounds=10000
    // with a 20-character salt that the system cuts to 16).
    let v: &[(&str, &str)] = &[
        (
            "Hello world!",
            "$6$saltstring$svn8UoSVapNtMuq1ukKS4tPQd8iKwSMHWjl/O817G3uBnIFNjnQJuesI68u4OTLiBFdcbYEdFCoEOfaS35inz1",
        ),
        (
            "Hello world!",
            "$6$rounds=10000$saltstringsaltstring$OW1/O6BYHV6BcXZu8QVeXbDWra3Oeqh0sbHbbMCVNSnCM/UrjmM0Dp8vOuZeHBy/YTBmSK6H9qs/y3RnOaw5v.",
        ),
    ];
    for (pw, hash) in v {
        assert!(
            ShaCrypt::default()
                .verify_password(pw.as_bytes(), *hash)
                .is_ok(),
            "{hash}"
        );
    }
    // A 22-character salt is what the old code wrote: it never round-trips.
    let old = "$6$rounds=5000$0PKxwt450QCVAd2lA./Xn.$f85ET8KHteS75TZBSXr3xpWeii5SbiigfQRoeIPlDVI6S86GC1Qvom53irdMWk9B9eUianJSFUZ4sE75lHe63.";
    assert!(
        ShaCrypt::default()
            .verify_password(b"Test-pass word9", old)
            .is_ok()
    );
    assert!(!seed::is_crypt_hash(old));
    assert!(seed::crypt_hash_problem(old).unwrap().contains("22"));
}

#[test]
fn the_hash_made_has_a_16_character_salt_from_the_crypt_alphabet_and_round_trips() {
    use sha_crypt::{PasswordVerifier, ShaCrypt};
    for _ in 0..20 {
        let h = seed::hash_password("Test-pass word9").unwrap();
        let parts: Vec<&str> = h.split('$').collect();
        assert_eq!(parts.len(), 4, "{h}");
        assert_eq!(parts[1], "6");
        assert_eq!(parts[2].len(), 16);
        assert!(parts[2].chars().all(|c| CRYPT_ALPHA.contains(c)));
        assert_eq!(parts[3].len(), 86);
        assert!(seed::is_crypt_hash(&h));
        assert!(
            ShaCrypt::default()
                .verify_password(b"Test-pass word9", h.as_str())
                .is_ok()
        );
        // What PAM does: hash again with the stored string as the setting.
        let salt = parts[2];
        assert_eq!(
            seed::hash_password_with_salt("Test-pass word9", salt).unwrap(),
            h
        );
    }
}

#[test]
fn a_bad_salt_or_a_long_salted_hash_is_refused_with_a_reason() {
    assert!(seed::hash_password_with_salt("x", "short").is_err());
    assert!(seed::hash_password_with_salt("x", "0PKxwt450QCVAd2lA").is_err());
    assert!(seed::hash_password_with_salt("x", "0PKxwt450QCVAd2!").is_err());
    let mut s = settings();
    s.user_password.clear();
    s.password_hash = "$6$rounds=5000$0PKxwt450QCVAd2lA./Xn.$f85ET8KHteS75TZBSXr3xpWeii5SbiigfQRoeIPlDVI6S86GC1Qvom53irdMWk9B9eUianJSFUZ4sE75lHe63.".into();
    let e = seed::build_disk(boxdef::find("asiair-plus-cm4").unwrap(), &s, &[]).unwrap_err();
    assert_eq!(e.code(), "settings");
    assert!(e.to_string().contains("22 characters"), "{e}");
    // A $y$ hash is still accepted by shape.
    assert!(seed::is_crypt_hash(
        "$y$j9T$abcdefghijklmnop$abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstu"
    ));
}

#[cfg(target_os = "linux")]
#[test]
fn the_systems_own_openssl_gives_the_same_hash() {
    let h = seed::hash_password("Test-pass word9").unwrap();
    let salt = h.split('$').nth(2).unwrap();
    let out = std::process::Command::new("openssl")
        .args(["passwd", "-6", "-salt", salt, "Test-pass word9"])
        .output();
    let Ok(o) = out else { return };
    if o.status.success() {
        assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), h);
    }
}

#[test]
fn costa_rica_can_be_chosen_and_the_seed_says_cr() {
    let mut s = settings();
    s.country = "CR".into();
    assert!(seed::validate(&s).is_ok());
    let raw = seed::build_disk(boxdef::find("asiair-plus-cm4").unwrap(), &s, &[]).unwrap();
    let v = payload_settings(&raw);
    assert_eq!(v["hotspot"]["country"], "CR", "{v}");
}

#[test]
fn the_country_is_sent_as_wifi_country_when_there_is_no_hotspot_and_is_required_with_one() {
    let mut s = settings();
    s.wifi_name.clear();
    s.wifi_password.clear();
    s.country = "CR".into();
    // an image whose manifest says `seed.features: ["wifi_country"]` (Nightbase beta.6 and later)
    let new_image = s.for_image(&["wifi_country".to_string()]);
    assert!(!new_image.country_dropped());
    let raw = seed::build_disk(boxdef::find("asiair-plus-cm4").unwrap(), &new_image, &[]).unwrap();
    let v = payload_settings(&raw);
    assert_eq!(v["wifi"]["country"], "CR", "{v}");
    assert!(v.get("hotspot").is_none(), "{v}");

    let mut h = settings();
    h.country = "CR".into();
    let v = payload_settings(
        &seed::build_disk(boxdef::find("asiair-plus-cm4").unwrap(), &h, &[]).unwrap(),
    );
    assert!(
        v.get("wifi").is_none(),
        "an older Nightbase refuses a wifi key: {v}"
    );
    assert_eq!(
        v["hotspot"]["country"], "CR",
        "every Nightbase reads this one"
    );

    h.country.clear();
    assert_eq!(seed::validate(&h).unwrap_err().0, "country");
    s.country = "ZZ".into();
    assert_eq!(seed::validate(&s).unwrap_err().0, "country");
}

#[test]
fn an_older_image_gets_no_wifi_key_and_the_person_is_told_the_country_is_dropped() {
    // No hotspot, an image that lists no `wifi_country` (Nightbase beta.5 and older refuse a `wifi` key): the country is left out.
    let mut s = settings();
    s.wifi_name.clear();
    s.wifi_password.clear();
    s.country = "CR".into();
    let old = s.for_image(&[]);
    assert!(old.country_dropped(), "the window must warn");
    let v = payload_settings(
        &seed::build_disk(boxdef::find("asiair-plus-cm4").unwrap(), &old, &[]).unwrap(),
    );
    assert!(
        v.get("wifi").is_none(),
        "an older Nightbase refuses a wifi key: {v}"
    );
    assert!(v.get("hotspot").is_none(), "{v}");
    // An unknown image (settings not made for one) is treated as an old one.
    assert!(s.country_dropped());
}

#[test]
fn an_older_image_with_a_hotspot_still_gets_the_country_in_the_hotspot() {
    let mut h = settings();
    h.country = "CR".into();
    let old = h.for_image(&[]);
    assert!(!old.country_dropped(), "the hotspot carries it");
    let v = payload_settings(
        &seed::build_disk(boxdef::find("asiair-plus-cm4").unwrap(), &old, &[]).unwrap(),
    );
    assert!(v.get("wifi").is_none(), "{v}");
    assert_eq!(v["hotspot"]["country"], "CR", "{v}");
    // and a new image does not change a hotspot seed
    let new = h.for_image(&["wifi_country".to_string()]);
    let v = payload_settings(
        &seed::build_disk(boxdef::find("asiair-plus-cm4").unwrap(), &new, &[]).unwrap(),
    );
    assert!(v.get("wifi").is_none(), "{v}");
    assert_eq!(v["hotspot"]["country"], "CR", "{v}");
}

#[test]
fn the_seed_features_of_a_manifest_are_read_and_default_to_none() {
    use skyctl_imager_core::diskbundle::SeedInfo;
    let with: SeedInfo = serde_json::from_str(
        r#"{"partition":"seed","offset_bytes":1,"size_bytes":2,"features":["wifi_country"]}"#,
    )
    .unwrap();
    assert_eq!(with.features, ["wifi_country"]);
    let old: SeedInfo =
        serde_json::from_str(r#"{"partition":"seed","offset_bytes":1,"size_bytes":2}"#).unwrap();
    assert!(
        old.features.is_empty(),
        "Nightbase beta.5 and older list none"
    );
}

fn home_settings() -> Settings {
    Settings {
        home_wifi_name: "Casa 5G".into(),
        home_wifi_password: "home-wifi-key-1".into(),
        country: "CR".into(),
        ..settings()
    }
}

#[test]
fn a_home_network_is_sent_in_wifi_networks_only_to_an_image_that_lists_the_feature() {
    let cm4 = boxdef::find("asiair-plus-cm4").unwrap();
    let new = home_settings().for_image(&["wifi_country".into(), "wifi_networks".into()]);
    assert!(!new.home_wifi_dropped());
    let v = payload_settings(&seed::build_disk(cm4, &new, &[]).unwrap());
    assert_eq!(v["wifi"]["country"], "CR", "{v}");
    assert_eq!(
        v["wifi"]["networks"],
        serde_json::json!([{"ssid": "Casa 5G", "psk": "home-wifi-key-1"}]),
        "{v}"
    );
    assert_eq!(
        v["wifi"]["networks"].as_array().unwrap().len(),
        1,
        "a box knows one home network, never a list: {v}"
    );
    assert_eq!(
        v["hotspot"]["ssid"], "Obs hotspot",
        "the hotspot stays: {v}"
    );

    // An image with the country but not the networks (beta.6): the network is left out, the person is told.
    let mid = home_settings().for_image(&["wifi_country".into()]);
    assert!(mid.home_wifi_dropped());
    let v = payload_settings(&seed::build_disk(cm4, &mid, &[]).unwrap());
    assert!(v.get("wifi").is_none(), "{v}");
    assert!(!v.to_string().contains("home-wifi-key-1"), "{v}");

    // Settings not made for an image are treated as for an old one.
    assert!(home_settings().home_wifi_dropped());
    let v = payload_settings(&seed::build_disk(cm4, &home_settings(), &[]).unwrap());
    assert!(!v.to_string().contains("home-wifi-key-1"), "{v}");

    // No home network: nothing changes for a hotspot seed.
    let v = payload_settings(
        &seed::build_disk(cm4, &settings().for_image(&["wifi_networks".into()]), &[]).unwrap(),
    );
    assert!(v.get("wifi").is_none(), "{v}");
}

#[test]
fn a_home_network_alone_needs_no_hotspot() {
    let cm4 = boxdef::find("asiair-plus-cm4").unwrap();
    let mut s = home_settings();
    s.wifi_name.clear();
    s.wifi_password.clear();
    seed::validate(&s).unwrap();
    let s = s.for_image(&["wifi_country".into(), "wifi_networks".into()]);
    let v = payload_settings(&seed::build_disk(cm4, &s, &[]).unwrap());
    assert!(v.get("hotspot").is_none(), "{v}");
    assert_eq!(v["wifi"]["networks"][0]["ssid"], "Casa 5G", "{v}");
}

#[test]
fn the_home_network_is_checked_like_nightbase_checks_it() {
    let field = |f: &dyn Fn(&mut Settings)| {
        let mut s = home_settings();
        f(&mut s);
        seed::validate(&s).err().map(|e| e.0)
    };
    assert_eq!(field(&|_| {}), None);
    assert_eq!(
        field(&|s| s.home_wifi_password.clear()),
        Some("home_wifi_name".into())
    );
    assert_eq!(
        field(&|s| s.home_wifi_name.clear()),
        Some("home_wifi_name".into())
    );
    assert_eq!(
        field(&|s| s.home_wifi_name = "x".repeat(33)),
        Some("home_wifi_name".into())
    );
    assert_eq!(
        field(&|s| s.home_wifi_name = "a\\b".into()),
        Some("home_wifi_name".into())
    );
    assert_eq!(
        field(&|s| s.home_wifi_name = " Casa".into()),
        Some("home_wifi_name".into())
    );
    assert_eq!(
        field(&|s| s.home_wifi_name = "1;2;3".into()),
        Some("home_wifi_name".into())
    );
    assert_eq!(field(&|s| s.home_wifi_name = "Café \u{1F52D}".into()), None);
    assert_eq!(
        field(&|s| s.home_wifi_password = "short".into()),
        Some("home_wifi_password".into())
    );
    assert_eq!(
        field(&|s| s.home_wifi_password = "a".repeat(64)),
        None,
        "64 hex digits"
    );
    assert_eq!(
        field(&|s| s.home_wifi_password = "z".repeat(64)),
        Some("home_wifi_password".into())
    );
    assert_eq!(field(&|s| s.home_wifi_password = "a".repeat(63)), None);
    assert_eq!(
        field(&|s| s.home_wifi_password = "bad\\key-1".into()),
        Some("home_wifi_password".into())
    );
    assert_eq!(
        field(&|s| s.country.clear()),
        Some("country".into()),
        "the radio needs a country"
    );
    // the message never repeats the key
    let mut s = home_settings();
    s.home_wifi_password = "bad\\key-1".into();
    assert!(!seed::validate(&s).unwrap_err().1.contains("bad"));
}

#[test]
fn nightbases_own_reader_accepts_a_home_network() {
    let (Some(pkg), Some(box_json)) = (
        std::env::var_os("NIGHTBASE_SEED_PKG"),
        std::env::var_os("NIGHTBASE_BOX_JSON"),
    ) else {
        eprintln!(
            "NIGHTBASE_SEED_PKG and NIGHTBASE_BOX_JSON are not set: the reference reader is not run"
        );
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("seed.bin");
    let s = home_settings().for_image(&["wifi_country".into(), "wifi_networks".into()]);
    std::fs::write(
        &f,
        seed::build_disk(boxdef::find("asiair-plus-cm4").unwrap(), &s, &[]).unwrap(),
    )
    .unwrap();
    let script = r#"
import json, sys
sys.path.insert(0, sys.argv[1])
from nightbase import seed
box = json.load(open(sys.argv[2]))
with open(sys.argv[3], "rb") as fh:
    version, length, digest = seed.read_header(fh)
    fh.seek(seed.HEADER_SIZE)
    payload = seed.read_payload(fh, length, digest)
got = seed.unpack_members(payload, box)
seed.validate_settings(got["settings"], box)
assert got["settings"]["wifi"]["networks"][0]["ssid"] == "Casa 5G"
print("accepted")
"#;
    let o = std::process::Command::new("python3")
        .arg("-I")
        .arg("-c")
        .arg(script)
        .arg(&pkg)
        .arg(&box_json)
        .arg(&f)
        .output()
        .expect("python3 runs");
    assert!(
        o.status.success() && String::from_utf8_lossy(&o.stdout).contains("accepted"),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
}
