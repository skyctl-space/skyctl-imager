//! The public keys that release manifests are checked against (issue #42, docs/signing.md).
//!
//! The list holds the owner's manifest key #1 (2027-01-01). With a key here, a bundle with no signature,
//! or a wrong one, is refused (error codes `signature_missing`, `signature_bad`). An EMPTY list would be
//! an "unsigned build": checksums only, and every result and the window say so.
//!
//! Each entry is the 32 raw bytes of an Ed25519 public key in base64
//! (`openssl pkey -in key.pem -pubout -outform DER | tail -c 32 | base64`). A signature by ANY entry is
//! good, so a rotation is: add the new key as a second entry, publish releases signed with the new
//! key, and drop the old entry when no release that is still wanted was signed with it.
//! These are PUBLIC keys; never put a private key in this repository.
pub const PUBLIC_KEYS: &[&str] = &[
    // Owner's manifest key #1 (2027-01-01).
    "A+hg8XINYUa/S+cUhY6v5lRPvs+tLIpwYtML+yjch0M=",
    // A second entry goes here for a rotation.
];
