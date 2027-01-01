//! The signature on a release's manifest (issue #42).
//!
//! A bundle is a folder or a `.tar` with `manifest.json` (the checksums of the images) and, next
//! to it, `manifest.json.sig`: the Ed25519 signature over the exact bytes of `manifest.json`,
//! written as hexadecimal text. The Imager checks it against the public keys that are built in
//! (`signing_keys.rs`: a list, so a second key can be added for a rotation; a signature by ANY of them
//! is good).
//!
//! * No key is built in yet (the PLACEHOLDER list is empty): an **unsigned build**. The bundle is checked by its checksums only and
//!   every result says so (`signature: "unsigned_build"`). Nothing is refused for a missing
//!   signature, because there is nothing to check it against.
//! * A key is built in: a missing signature is refused (`signature_missing`) and a wrong one is
//!   refused (`signature_bad`). A bundle you made yourself and never signed can be used with the
//!   expert flag `--allow-unsigned-local`, which skips only a MISSING signature (the result says
//!   `skipped`); a signature that is there and wrong is never accepted.
//!
//! The key can not be replaced from the environment or the command line: that would let anyone who
//! can change a variable switch the check off. Only the private key can sign; this program never
//! holds one (the helpers below read a PEM the owner passes in, for the release's signing step).

use crate::{Error, Result};
use ed25519_dalek::pkcs8::{DecodePrivateKey, EncodePrivateKey};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use std::sync::atomic::{AtomicBool, Ordering};

/// The file next to `manifest.json` that holds the signature.
pub const SIG_NAME: &str = "manifest.json.sig";

use crate::signing_keys::PUBLIC_KEYS;
use base64::Engine;

/// What the check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SigState {
    /// No public key is built in: nothing could be checked.
    UnsignedBuild,
    /// The signature matches the built-in key.
    Verified,
    /// A key is built in, the signature is missing, and the person allowed that.
    Skipped,
}

impl SigState {
    /// The word in JSON results (`signature`).
    pub fn code(self) -> &'static str {
        match self {
            SigState::UnsignedBuild => "unsigned_build",
            SigState::Verified => "verified",
            SigState::Skipped => "skipped",
        }
    }
    pub fn checked(self) -> bool {
        self == SigState::Verified
    }
    /// What the person reads after the checksums line.
    pub fn sentence(self) -> &'static str {
        match self {
            SigState::UnsignedBuild => {
                "Not signature-checked: this build of the Imager has no signing key yet."
            }
            SigState::Verified => "The manifest's signature is valid.",
            SigState::Skipped => {
                "NOT signature-checked: the bundle has no signature and you allowed that."
            }
        }
    }
}

/// What a bundle brings to be checked: the manifest's bytes and its signature file, if any.
#[derive(Debug, Clone, Default)]
pub struct Evidence {
    pub manifest: Vec<u8>,
    pub signature: Option<Vec<u8>>,
}

static ALLOW_UNSIGNED: AtomicBool = AtomicBool::new(false);

/// DEBUG BUILDS ONLY (`cargo test`): the tests write bundles they never sign, so `.cargo/config.toml` sets
/// `SKYCTL_IMAGER_TEST_ALLOW_UNSIGNED`. A release build has no such escape (`debug_assertions` is off).
fn test_escape() -> bool {
    cfg!(debug_assertions) && std::env::var_os("SKYCTL_IMAGER_TEST_ALLOW_UNSIGNED").is_some()
}

/// `--allow-unsigned-local`: accept a bundle that has NO signature (never a wrong one).
pub fn set_allow_unsigned(on: bool) {
    ALLOW_UNSIGNED.store(on, Ordering::SeqCst);
}

fn sig_err(code: &'static str, message: impl Into<String>) -> Error {
    Error::Signature {
        code,
        message: message.into(),
    }
}

/// Reads one public key: the 32 raw bytes as base64 (what `openssl pkey -pubout -outform DER | tail -c 32
/// | base64` prints), or as 64 hexadecimal characters.
pub fn parse_public_key(text: &str) -> Result<VerifyingKey> {
    let t = text.trim();
    let bytes: [u8; 32] = base64::engine::general_purpose::STANDARD
        .decode(t)
        .ok()
        .and_then(|v| v.try_into().ok())
        .or_else(|| hex::decode(t).ok().and_then(|v| v.try_into().ok()))
        .ok_or_else(|| {
            sig_err(
                "signature_key_invalid",
                "a built-in public key is not 32 bytes in base64 or hexadecimal",
            )
        })?;
    VerifyingKey::from_bytes(&bytes).map_err(|_| {
        sig_err(
            "signature_key_invalid",
            "a built-in public key is not valid",
        )
    })
}

/// The keys built into this program (an error if one is malformed: it never falls back to "no check").
pub fn built_in_keys() -> Result<Vec<VerifyingKey>> {
    PUBLIC_KEYS.iter().map(|k| parse_public_key(k)).collect()
}

/// Is a key built in? (`boxes` tells the window, which says "unsigned build" otherwise.)
pub fn key_configured() -> bool {
    !PUBLIC_KEYS.is_empty()
}

/// The check, with the built-in key and the person's flag.
pub fn check(ev: &Evidence) -> Result<SigState> {
    check_with(
        &built_in_keys()?,
        ev,
        ALLOW_UNSIGNED.load(Ordering::SeqCst) || test_escape(),
    )
}

/// The check with an explicit key (the tests use a key made in memory).
pub fn check_with(keys: &[VerifyingKey], ev: &Evidence, allow_unsigned: bool) -> Result<SigState> {
    if keys.is_empty() {
        return Ok(SigState::UnsignedBuild);
    }
    let Some(raw) = &ev.signature else {
        return if allow_unsigned {
            Ok(SigState::Skipped)
        } else {
            Err(sig_err(
                "signature_missing",
                format!(
                    "the bundle has no {SIG_NAME}, and this Imager only writes signed releases (a release made before signing existed is not accepted: choose a newer one)"
                ),
            ))
        };
    };
    let bad = |why: &str| sig_err("signature_bad", format!("{SIG_NAME} {why}"));
    let text = std::str::from_utf8(raw).map_err(|_| bad("is not text"))?;
    let bytes: [u8; 64] = hex::decode(text.trim())
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or_else(|| bad("is not 128 hexadecimal characters"))?;
    let sig = Signature::from_bytes(&bytes);
    if keys
        .iter()
        .any(|k| k.verify_strict(&ev.manifest, &sig).is_ok())
    {
        Ok(SigState::Verified)
    } else {
        Err(bad(
            "does not match the manifest: it was changed, or signed with another key",
        ))
    }
}

/// Signing side, for the release step (the key is passed in; nothing here makes or keeps one).
/// The public key of a PKCS#8 PEM private key, as base64 of its 32 raw bytes (the form `signing_keys.rs` takes).
pub fn public_b64_from_pem(pem: &str) -> Result<String> {
    let k = SigningKey::from_pkcs8_pem(pem).map_err(|e| {
        sig_err(
            "signature_key_invalid",
            format!("not an Ed25519 PEM key: {e}"),
        )
    })?;
    Ok(base64::engine::general_purpose::STANDARD.encode(k.verifying_key().to_bytes()))
}

/// Signs `manifest` with a PKCS#8 PEM private key; the text to put in `manifest.json.sig`.
pub fn sign_hex_with_pem(pem: &str, manifest: &[u8]) -> Result<String> {
    let k = SigningKey::from_pkcs8_pem(pem).map_err(|e| {
        sig_err(
            "signature_key_invalid",
            format!("not an Ed25519 PEM key: {e}"),
        )
    })?;
    Ok(hex::encode(k.sign(manifest).to_bytes()))
}

/// A new private key as PEM, for the owner's one-time setup (`examples/manifest_key.rs`). It is
/// printed to the owner's terminal or file and kept nowhere by this program.
pub fn new_private_pem() -> Result<String> {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed)
        .map_err(|e| sig_err("signature_key_invalid", format!("no randomness: {e}")))?;
    let pem = SigningKey::from_bytes(&seed)
        .to_pkcs8_pem(ed25519_dalek::pkcs8::spki::der::pem::LineEnding::LF)
        .map_err(|e| sig_err("signature_key_invalid", e.to_string()))?;
    Ok(pem.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Keys here are made in memory for the test and never written anywhere.
    fn key() -> SigningKey {
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).unwrap();
        SigningKey::from_bytes(&seed)
    }
    fn signed(k: &SigningKey, m: &[u8]) -> Evidence {
        Evidence {
            manifest: m.to_vec(),
            signature: Some(hex::encode(k.sign(m).to_bytes()).into_bytes()),
        }
    }
    fn code(r: Result<SigState>) -> &'static str {
        match r {
            Err(e) => e.code(),
            Ok(s) => s.code(),
        }
    }

    #[test]
    fn the_shipped_keys_parse() {
        // Empty now (the placeholder: an unsigned build), or valid keys once the owner has set them.
        assert!(built_in_keys().is_ok());
    }

    #[test]
    fn no_key_is_an_unsigned_build_and_refuses_nothing() {
        let ev = Evidence {
            manifest: b"{}".to_vec(),
            signature: None,
        };
        assert_eq!(code(check_with(&[], &ev, false)), "unsigned_build");
    }

    #[test]
    fn a_good_signature_verifies() {
        let k = key();
        let ev = signed(&k, b"{\"a\":1}");
        let s = check_with(&[k.verifying_key()], &ev, false).unwrap();
        assert_eq!(s, SigState::Verified);
        assert!(s.checked());
    }

    #[test]
    fn a_missing_signature_is_refused_unless_allowed() {
        let k = key();
        let ev = Evidence {
            manifest: b"{}".to_vec(),
            signature: None,
        };
        assert_eq!(
            code(check_with(&[k.verifying_key()], &ev, false)),
            "signature_missing"
        );
        assert_eq!(
            check_with(&[k.verifying_key()], &ev, true).unwrap(),
            SigState::Skipped
        );
    }

    #[test]
    fn a_changed_manifest_another_key_and_garbage_are_refused_even_when_unsigned_is_allowed() {
        let (k, other) = (key(), key());
        let vk = k.verifying_key();
        let mut ev = signed(&k, b"{\"a\":1}");
        ev.manifest = b"{\"a\":2}".to_vec();
        assert_eq!(code(check_with(&[vk], &ev, true)), "signature_bad");
        assert_eq!(
            code(check_with(&[vk], &signed(&other, b"x"), true)),
            "signature_bad"
        );
        for junk in [&b"zz"[..], b"", b"abcd", &[0xff, 0xfe][..]] {
            let ev = Evidence {
                manifest: b"x".to_vec(),
                signature: Some(junk.to_vec()),
            };
            assert_eq!(code(check_with(&[vk], &ev, true)), "signature_bad");
        }
    }

    #[test]
    fn a_public_key_is_base64_or_hex_and_nothing_else() {
        let k = key().verifying_key();
        let b64 = base64::engine::general_purpose::STANDARD.encode(k.to_bytes());
        assert_eq!(
            parse_public_key(&format!("  {b64}\n")).unwrap().to_bytes(),
            k.to_bytes()
        );
        assert_eq!(
            parse_public_key(&hex::encode(k.to_bytes()))
                .unwrap()
                .to_bytes(),
            k.to_bytes()
        );
        for bad in ["not a key", "", &b64[..40]] {
            assert_eq!(
                code(parse_public_key(bad).map(|_| SigState::Verified)),
                "signature_key_invalid"
            );
        }
    }

    #[test]
    fn a_second_key_for_a_rotation_also_verifies() {
        let (old, new) = (key(), key());
        let keys = [old.verifying_key(), new.verifying_key()];
        assert_eq!(
            check_with(&keys, &signed(&old, b"m"), false).unwrap(),
            SigState::Verified
        );
        assert_eq!(
            check_with(&keys, &signed(&new, b"m"), false).unwrap(),
            SigState::Verified
        );
        assert_eq!(
            code(check_with(&keys, &signed(&key(), b"m"), false)),
            "signature_bad"
        );
    }

    #[test]
    fn the_pem_helpers_agree_with_the_check() {
        let pem = new_private_pem().unwrap();
        let vk = parse_public_key(&public_b64_from_pem(&pem).unwrap()).unwrap();
        let sig = sign_hex_with_pem(&pem, b"manifest bytes").unwrap();
        let ev = Evidence {
            manifest: b"manifest bytes".to_vec(),
            signature: Some(sig.into_bytes()),
        };
        assert_eq!(check_with(&[vk], &ev, false).unwrap(), SigState::Verified);
        assert!(public_b64_from_pem("nope").is_err());
    }
}
