//! The owner's helper for the manifest signing key (docs/signing.md). The Imager itself never makes
//! or holds a private key; this is run by hand, on the owner's computer.
//!
//!   cargo run -p skyctl-imager-core --example manifest_key -- new > manifest-signing-key.pem
//!   cargo run -p skyctl-imager-core --example manifest_key -- public manifest-signing-key.pem
//!   cargo run -p skyctl-imager-core --example manifest_key -- sign manifest-signing-key.pem manifest.json
//!   cargo run -p skyctl-imager-core --example manifest_key -- check <public-hex> manifest.json manifest.json.sig
//!
//! `new` prints a new private key (PKCS#8 PEM) and nothing else; `public` prints its public key as
//! the 64 hexadecimal characters that go into `crates/imager-core/signing/manifest-public-key.txt`;
//! `sign` writes `<manifest>.sig` next to the manifest; `check` verifies a signature with a public key.
use skyctl_imager_core::manifestsig::{self, Evidence, SigState};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let read = |p: &str| std::fs::read(p).unwrap_or_else(|e| fail(&format!("{p}: {e}")));
    let text =
        |p: &str| String::from_utf8(read(p)).unwrap_or_else(|_| fail(&format!("{p}: not text")));
    match a.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["new"] => print!(
            "{}",
            manifestsig::new_private_pem().unwrap_or_else(|e| fail(&e.to_string()))
        ),
        ["public", pem] => println!(
            "{}",
            manifestsig::public_hex_from_pem(&text(pem)).unwrap_or_else(|e| fail(&e.to_string()))
        ),
        ["sign", pem, manifest] => {
            let sig = manifestsig::sign_hex_with_pem(&text(pem), &read(manifest))
                .unwrap_or_else(|e| fail(&e.to_string()));
            let out = format!("{manifest}.sig");
            std::fs::write(&out, format!("{sig}\n"))
                .unwrap_or_else(|e| fail(&format!("{out}: {e}")));
            println!("wrote {out}");
        }
        ["check", public_hex, manifest, sig] => {
            let key =
                manifestsig::parse_key_file(public_hex).unwrap_or_else(|e| fail(&e.to_string()));
            let ev = Evidence {
                manifest: read(manifest),
                signature: Some(read(sig)),
            };
            match manifestsig::check_with(key.as_ref(), &ev, false) {
                Ok(SigState::Verified) => println!("signature valid"),
                Ok(_) => fail("no key given"),
                Err(e) => fail(&e.to_string()),
            }
        }
        _ => fail(
            "usage: manifest_key new | public <pem> | sign <pem> <manifest.json> | check <public-hex> <manifest.json> <sig>",
        ),
    }
}

fn fail(m: &str) -> ! {
    eprintln!("{m}");
    std::process::exit(1)
}
