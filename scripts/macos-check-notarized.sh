#!/usr/bin/env bash
# Gatekeeper's own verdict on what a person would get. Fails unless it says "Notarized Developer ID" and the ticket is stapled.
# Used by window.yml (the app) and release.yml (the disk image and the app inside it), so the two check the same way.
#   scripts/macos-check-notarized.sh --app "SkyCtl Imager.app"
#   scripts/macos-check-notarized.sh --dmg SkyCtl-Imager-<version>-macOS-App.dmg     (also the app inside it)
set -euo pipefail
die() { echo "macos-check-notarized: $*" >&2; exit 1; }
check_app() {
  xcrun stapler validate "$1"
  codesign -dv "$1" 2>&1 | grep -E 'Identifier|Authority|TeamIdentifier|flags' || true
  spctl -a -vv -t exec "$1" 2>&1 | tee /dev/stderr | grep -q 'source=Notarized Developer ID' || die "Gatekeeper does not accept $1 as notarized"
}
case "${1:-}" in
  --app) check_app "${2:?usage}" ;;
  --dmg)
    dmg="${2:?usage}"
    xcrun stapler validate "$dmg"
    codesign -dv "$dmg" 2>&1 | grep -E 'Identifier|Authority|TeamIdentifier' || true
    spctl -a -vv -t open --context context:primary-signature "$dmg" 2>&1 | tee /dev/stderr | grep -q 'source=Notarized Developer ID' || die "Gatekeeper does not accept $dmg as notarized"
    tmp="$(mktemp -d)"; trap 'hdiutil detach "$tmp/disk" >/dev/null 2>&1 || true; rm -rf "$tmp"' EXIT
    mkdir "$tmp/disk"
    hdiutil attach -nobrowse -readonly -mountpoint "$tmp/disk" "$dmg" > /dev/null
    ditto "$tmp/disk/SkyCtl Imager.app" "$tmp/SkyCtl Imager.app"
    hdiutil detach "$tmp/disk" > /dev/null
    check_app "$tmp/SkyCtl Imager.app"
    ;;
  *) die "usage: macos-check-notarized.sh --app <App.app> | --dmg <file.dmg>" ;;
esac
echo "macos-check-notarized: accepted as Notarized Developer ID"
