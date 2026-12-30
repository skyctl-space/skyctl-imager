//! A bundle's manifest signature, end to end through `bundle::verify_keyed`. Keys are made in
//! memory for each test and written nowhere.

use ed25519_dalek::{Signer, SigningKey};
use skyctl_imager_core::boxdef;
use skyctl_imager_core::bundle::{self, Bundle};
use skyctl_imager_core::manifestsig::{SIG_NAME, SigState};
use std::path::Path;

fn key() -> SigningKey {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).unwrap();
    SigningKey::from_bytes(&seed)
}

fn folder(dir: &Path) {
    bundle::write_dir(
        dir,
        "asiair-plus-rk3568",
        "base",
        "Base",
        "1",
        "",
        &[("rootfs", "r.img", vec![7u8; 1 << 20], false)],
    )
    .unwrap();
}

fn sign(dir: &Path, k: &SigningKey) {
    let m = std::fs::read(dir.join("manifest.json")).unwrap();
    std::fs::write(dir.join(SIG_NAME), hex::encode(k.sign(&m).to_bytes())).unwrap();
}

fn tar_of(dir: &Path, out: &Path) {
    let mut b = tar::Builder::new(std::fs::File::create(out).unwrap());
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        b.append_path_with_name(&p, p.file_name().unwrap()).unwrap();
    }
    b.finish().unwrap();
}

fn run(
    p: &Path,
    key: Option<&ed25519_dalek::VerifyingKey>,
    allow: bool,
) -> Result<SigState, String> {
    let b = boxdef::find("asiair-plus-rk3568").unwrap();
    let bu = Bundle::open(p).map_err(|e| e.to_string())?;
    bundle::verify_keyed(&bu, b, &|| false, |_| {}, key, allow)
        .map(|v| v.signature)
        .map_err(|e| e.code().to_string())
}

#[test]
fn a_signed_folder_and_a_signed_tar_verify() {
    let t = tempfile::tempdir().unwrap();
    let (d, k) = (t.path().join("b"), key());
    folder(&d);
    sign(&d, &k);
    assert_eq!(
        run(&d, Some(&k.verifying_key()), false),
        Ok(SigState::Verified)
    );
    let tar = t.path().join("b.tar");
    tar_of(&d, &tar);
    assert_eq!(
        run(&tar, Some(&k.verifying_key()), false),
        Ok(SigState::Verified)
    );
}

#[test]
fn no_key_built_in_is_an_unsigned_build_even_with_a_signature_or_without() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path().join("b");
    folder(&d);
    assert_eq!(run(&d, None, false), Ok(SigState::UnsignedBuild));
    sign(&d, &key());
    assert_eq!(run(&d, None, false), Ok(SigState::UnsignedBuild));
}

#[test]
fn with_a_key_a_missing_or_wrong_signature_is_refused() {
    let t = tempfile::tempdir().unwrap();
    let (d, k) = (t.path().join("b"), key());
    folder(&d);
    let vk = k.verifying_key();
    assert_eq!(run(&d, Some(&vk), false), Err("signature_missing".into()));
    assert_eq!(run(&d, Some(&vk), true), Ok(SigState::Skipped));
    // Signed by somebody else: refused, and the flag does not help.
    sign(&d, &key());
    assert_eq!(run(&d, Some(&vk), false), Err("signature_bad".into()));
    assert_eq!(run(&d, Some(&vk), true), Err("signature_bad".into()));
    // Signed, then the manifest changed.
    sign(&d, &k);
    let m = std::fs::read_to_string(d.join("manifest.json")).unwrap();
    std::fs::write(d.join("manifest.json"), m.replace("\"Base\"", "\"Bas3\"")).unwrap();
    assert_eq!(run(&d, Some(&vk), false), Err("signature_bad".into()));
}
