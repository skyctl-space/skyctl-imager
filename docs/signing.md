# Signed release manifests (issue #42)

The Imager checks an Ed25519 signature on the manifest of every system image it writes (Nightbase,
SkyCtl OS). Without it, anyone who could change a GitHub release could also change the checksum the
Imager compares with.

## How it works

* A bundle (a folder or the release's `.tar`) holds `manifest.json` and, next to it,
  `manifest.json.sig`: the Ed25519 signature over the exact bytes of `manifest.json`, as 128
  hexadecimal characters. The manifest lists the SHA-256 of every image, so signing it covers them.
* The Imager has the **public** keys built in: `crates/imager-core/src/signing_keys.rs`, a list of base64
  Ed25519 public keys (32 raw bytes). A signature by any of them is good, so there is room for a second
  key for a rotation: add the new key, publish releases signed with it, drop the old one later. The list
  can not be replaced from the environment or the command line.
* **A release without a valid signature is refused**: no `manifest.json.sig` is the error code
  `signature_missing`, a signature that does not match is `signature_bad` (exit status 2, nothing
  written). The window says what it means: choose a newer release (every Nightbase and SkyCtl OS release
  before signing, beta.4 and older, is unsigned and refused), or download it again.
* `--allow-unsigned-local` (expert; the old name `--allow-unsigned-bundle` still works) accepts a bundle
  that has no signature at all, for a development image you built yourself; the result says
  `signature: "skipped"` and a warning is shown. A signature that is present and wrong is never accepted.
* An EMPTY key list would be an "unsigned build" (checksums only, and every result says so). The list now
  holds the owner's manifest key #1 (2027-01-01).

## Where the manifests are made

Not in this repository. `manifest.json` is made by the image repositories (Nightbase's
`build/make-manifest.py`, and the SkyCtl OS release), and the Imager downloads their release `.tar`.
So the signing step belongs in the release workflows of **both** repositories (see "What the image
repositories do").

## What the owner does once (on his own computer)

The Imager's code never makes or keeps a private key. The key is made by hand:

```sh
openssl genpkey -algorithm ed25519 -out manifest-signing-key.pem   # keep it out of git, offline, backed up
# the PUBLIC key, raw 32 bytes in base64: this goes into signing_keys.rs
openssl pkey -in manifest-signing-key.pem -pubout -outform DER | tail -c 32 | base64
# the PRIVATE key, as a secret of each repository that publishes manifests
gh secret set SKYCTL_MANIFEST_SIGNING_KEY -R skyctl-space/nightbase < manifest-signing-key.pem
gh secret set SKYCTL_MANIFEST_SIGNING_KEY -R skyctl-space/skyctl-os < manifest-signing-key.pem
```

Order matters: publish signed image releases BEFORE an Imager with the key is released, or that Imager
refuses the releases that exist.

To try a signature by hand: `manifest_key sign manifest-signing-key.pem manifest.json` writes
`manifest.json.sig`, and `manifest_key check <public-base64> manifest.json manifest.json.sig` checks it
(`cargo run -p skyctl-imager-core --example manifest_key -- ...`).

## What the image repositories do

Their `release.yml` runs `build/sign-manifest.sh` (a copy of `scripts/sign-manifest.sh` here) after
`manifest.json` is final and before the `.tar` is made, with the secret `SKYCTL_MANIFEST_SIGNING_KEY`.
A release without the secret FAILS; only a dry run (or `SKYCTL_ALLOW_UNSIGNED=1`, for local builds) may go
unsigned. Each repository has its own `docs/signing.md`.

## Tested

With keys made at test time (in memory, and a throwaway key on the runner): good, missing, tampered,
wrong key, garbage, and two keys for a rotation. Not tested against a real key until the first signed
release.
