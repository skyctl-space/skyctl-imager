#!/usr/bin/env bash
# Makes the disk image of the window app: the .app (ditto keeps the signature and the symlinks) and a link to Applications.
# With SKYCTL_SIGN_IDENTITY set (scripts/macos-ci-signing.sh) the image is signed with the Developer ID, notarized and stapled.
# Used by release.yml; scripts/macos-check-notarized.sh checks the result.
#   scripts/macos-make-dmg.sh "SkyCtl Imager.app" dist/SkyCtl-Imager-<version>-macOS-App.dmg
set -euo pipefail
app="${1:?usage: macos-make-dmg.sh <App.app> <out.dmg>}"; dmg="${2:?usage: macos-make-dmg.sh <App.app> <out.dmg>}"
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"; trap 'rm -rf "$work"' EXIT
mkdir -p "$work/dmg" "$(dirname "$dmg")"
ditto "$app" "$work/dmg/$(basename "$app")"
ln -s /Applications "$work/dmg/Applications"
rm -f "$dmg"
hdiutil create -volname "SkyCtl Imager" -srcfolder "$work/dmg" -ov -format UDZO "$dmg"
if [ -n "${SKYCTL_SIGN_IDENTITY:-}" ]; then
  codesign --force --sign "$SKYCTL_SIGN_IDENTITY" --timestamp ${SKYCTL_KEYCHAIN:+--keychain "$SKYCTL_KEYCHAIN"} "$dmg"
  "$here/macos-notarize.sh" "$dmg"
fi
ls -l "$dmg"
