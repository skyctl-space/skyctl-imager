#!/usr/bin/env bash
# Signs a release's manifest.json for the Imager (issue #42, docs/signing.md).
#
#   IMAGER_MANIFEST_SIGNING_KEY="$(cat key.pem)" scripts/sign-manifest.sh <folder-with-manifest.json>
#
# Writes <folder>/manifest.json.sig: the Ed25519 signature over the exact bytes of manifest.json, as
# hexadecimal text. It must run AFTER the manifest is final and BEFORE the folder is put into the .tar
# that the release publishes. The key is the PKCS#8 PEM private key held as the repository secret
# IMAGER_MANIFEST_SIGNING_KEY. With no such secret it prints a warning and succeeds without a
# signature (the release then carries an unsigned manifest, which an Imager with a key refuses).
# Needs OpenSSL 3 (the runners have it). The key is only ever written to a private temporary file
# that is removed on exit, and is never printed.
set -euo pipefail

dir="${1:?usage: sign-manifest.sh <folder-with-manifest.json>}"
manifest="$dir/manifest.json"
[ -f "$manifest" ] || { echo "no $manifest" >&2; exit 1; }

if [ -z "${IMAGER_MANIFEST_SIGNING_KEY:-}" ]; then
  echo "::warning::IMAGER_MANIFEST_SIGNING_KEY is not set: $manifest is NOT signed."
  rm -f "$manifest.sig"
  exit 0
fi

umask 077
keyfile="$(mktemp)"
sigbin="$(mktemp)"
trap 'rm -f "$keyfile" "$sigbin"' EXIT
printf '%s\n' "$IMAGER_MANIFEST_SIGNING_KEY" > "$keyfile"
openssl pkeyutl -sign -inkey "$keyfile" -rawin -in "$manifest" -out "$sigbin"
[ "$(wc -c < "$sigbin" | tr -d ' ')" = 64 ] || { echo "the signature is not 64 bytes: is the key an Ed25519 key?" >&2; exit 1; }
od -An -v -tx1 "$sigbin" | tr -d ' \n' > "$manifest.sig"
echo >> "$manifest.sig"
echo "signed $manifest"
