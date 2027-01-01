#!/usr/bin/env bash
# CI check: scripts/sign-manifest.sh (OpenSSL) and the Imager's check (ed25519-dalek) agree.
# The key is made here, in a temporary folder that is removed on exit; it is not a real key.
set -euo pipefail
cd "$(dirname "$0")/.."
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/m"
printf '{"manifest_version":1}\n' > "$tmp/m/manifest.json"
openssl genpkey -algorithm ed25519 -out "$tmp/k.pem"
ex() { cargo run -q -p skyctl-imager-core --example manifest_key -- "$@"; }
pub="$(ex public "$tmp/k.pem")"
SKYCTL_MANIFEST_SIGNING_KEY="$(cat "$tmp/k.pem")" scripts/sign-manifest.sh "$tmp/m"
ex check "$pub" "$tmp/m/manifest.json" "$tmp/m/manifest.json.sig"
# The Rust signer and the OpenSSL signer give the same signature (Ed25519 is deterministic).
cp "$tmp/m/manifest.json.sig" "$tmp/openssl.sig"
ex sign "$tmp/k.pem" "$tmp/m/manifest.json" >/dev/null
cmp "$tmp/openssl.sig" "$tmp/m/manifest.json.sig"
# A changed manifest is refused.
printf '{"manifest_version":2}\n' > "$tmp/m/manifest.json"
if ex check "$pub" "$tmp/m/manifest.json" "$tmp/m/manifest.json.sig"; then echo "a changed manifest was accepted" >&2; exit 1; fi
# No secret: it FAILS; with SKYCTL_ALLOW_UNSIGNED=1 it warns and writes no signature.
rm -f "$tmp/m/manifest.json.sig"
if env -u SKYCTL_MANIFEST_SIGNING_KEY -u SKYCTL_ALLOW_UNSIGNED scripts/sign-manifest.sh "$tmp/m" 2>/dev/null; then echo "no key did not fail" >&2; exit 1; fi
env -u SKYCTL_MANIFEST_SIGNING_KEY SKYCTL_ALLOW_UNSIGNED=1 scripts/sign-manifest.sh "$tmp/m"
[ ! -e "$tmp/m/manifest.json.sig" ]
echo "ok"
