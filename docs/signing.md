# Signed release manifests (issue #42)

The Imager checks an Ed25519 signature on the manifest of every system image it writes (Nightbase,
SkyCtl OS). Without it, anyone who could change a GitHub release could also change the checksum the
Imager compares with.

## How it works

* A bundle (a folder or the release's `.tar`) holds `manifest.json` and, next to it,
  `manifest.json.sig`: the Ed25519 signature over the exact bytes of `manifest.json`, as 128
  hexadecimal characters. The manifest lists the SHA-256 of every image, so signing it covers them.
* The Imager has the **public** key built in: `crates/imager-core/signing/manifest-public-key.txt`.
  It can not be replaced from the environment or the command line.
* **No key in that file yet (today): an "unsigned build".** Nothing is refused for a missing
  signature. `verify`, `plan --offline` and the window say so (`signature: "unsigned_build"`; the
  window's "Which system?" screen says this build has no signing key).
* **A key in that file: signed only.** A bundle with no `manifest.json.sig` is refused with the error
  code `signature_missing`; a signature that does not match is refused with `signature_bad`
  (exit status 2, nothing written). `--allow-unsigned-bundle` (expert) accepts a bundle that has no
  signature at all, for an image you made yourself; the result says `signature: "skipped"` and a
  warning is shown. A signature that is present and wrong is never accepted.

## Where the manifests are made

Not in this repository. `manifest.json` is made by the image repositories (Nightbase's
`build/make-manifest.py`, and the SkyCtl OS release), and the Imager downloads their release `.tar`.
So the signing step belongs in the release workflows of **both** repositories (see "What the image
repositories do").

## What the owner does once (on his own computer)

The Imager's code never makes or keeps a private key. The key is made here, by hand:

```sh
# 1. Make the key pair. The private key (a PEM file) is printed to the file; keep it out of git.
cargo run -p skyctl-imager-core --example manifest_key -- new > manifest-signing-key.pem
chmod 600 manifest-signing-key.pem
#    (or, with OpenSSL 3:  openssl genpkey -algorithm ed25519 -out manifest-signing-key.pem )

# 2. Print the PUBLIC key (64 hexadecimal characters).
cargo run -p skyctl-imager-core --example manifest_key -- public manifest-signing-key.pem
#    (it is the only thing that goes into the repository)

# 3. Put that line into crates/imager-core/signing/manifest-public-key.txt (below the comments),
#    commit it in a pull request to skyctl-imager. From the next Imager release on, signing is required.

# 4. Store the PRIVATE key as a secret in each repository that publishes manifests.
gh secret set IMAGER_MANIFEST_SIGNING_KEY -R skyctl-space/skyctl-imager < manifest-signing-key.pem
gh secret set IMAGER_MANIFEST_SIGNING_KEY -R skyctl-space/nightbase     < manifest-signing-key.pem
gh secret set IMAGER_MANIFEST_SIGNING_KEY -R skyctl-space/skyctl-os     < manifest-signing-key.pem

# 5. Keep the PEM file somewhere safe and offline (a password manager), then delete the working copy.
```

Order matters: put the secret in the image repositories and publish signed releases BEFORE a new
Imager with the public key is released, or that Imager refuses the releases that exist. Old releases
that were never signed can be re-signed (the signature is a separate file) or written with
`--allow-unsigned-bundle`.

To try a signature by hand: `manifest_key sign manifest-signing-key.pem manifest.json` writes
`manifest.json.sig`, and `manifest_key check <public-hex> manifest.json manifest.json.sig` checks it.

## What the image repositories do

In the release workflow, after `manifest.json` is final and before the `.tar` is made:

```yaml
- name: Sign the manifest
  env:
    IMAGER_MANIFEST_SIGNING_KEY: ${{ secrets.IMAGER_MANIFEST_SIGNING_KEY }}
  run: |
    curl -fsSL https://raw.githubusercontent.com/skyctl-space/skyctl-imager/main/scripts/sign-manifest.sh -o sign-manifest.sh
    bash sign-manifest.sh path/to/the/bundle/folder   # writes manifest.json.sig; warns and skips if no secret
```

(or copy `scripts/sign-manifest.sh` into the repository; it needs only OpenSSL 3). Then put
`manifest.json.sig` into the `.tar` next to `manifest.json`. Without the secret the step warns and
the release is unsigned.

## Not tested

Tested here with keys made in memory and, in CI, with a throwaway key made on the runner. Not tested
with a real key or against a real release: neither exists yet.
