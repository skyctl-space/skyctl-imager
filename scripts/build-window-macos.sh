#!/usr/bin/env bash
# Builds "SkyCtl Imager.app" (signed ad hoc, or with a Developer ID, hardened runtime and notarization when SKYCTL_SIGN_IDENTITY and the
# SKYCTL_NOTARY_* variables are set: scripts/macos-ci-signing.sh, docs/releasing-macos-signing.md) (the window plus the command line inside it) for the
# machine you run it on (Apple silicon only: there is no Intel Mac build), and copies it to $OUT (default /Volumes/Extreme Pro/imager-testkit/window).
#   scripts/build-window-macos.sh            # release build
# Needs: Rust, Node 22+, and on macOS the Xcode command line tools (sips, iconutil, codesign).
# Set CARGO_TARGET_DIR to keep the build off the internal disk; the CLI is built in $CARGO_TARGET_DIR/cli.
set -euo pipefail
repo="$(cd "$(dirname "$0")/.." && pwd)"
out="${OUT:-/Volumes/Extreme Pro/imager-testkit/window}"
tdir="${CARGO_TARGET_DIR:-$repo/target}"
version="$(grep -m1 '^version' "$repo/Cargo.toml" | sed 's/.*"\(.*\)".*/\1/')"
wver="$(grep -m1 '^version' "$repo/window/src-tauri/Cargo.toml" | sed 's/.*"\(.*\)".*/\1/')"
if [ "$version" != "$wver" ]; then echo "The CLI is $version, the window $wver: they must be the same version." >&2; exit 1; fi

echo "== the command line (release, the real USB back ends)"
( cd "$repo" && CARGO_TARGET_DIR="$tdir/cli" cargo build --release -p skyctl-imager-cli --features rockusb,rpiboot )
cli="$tdir/cli/release/skyctl-imager"
native="$cli"

echo "== the page"
( cd "$repo/window" && npm ci --no-audit --no-fund && npm run --silent build && SKYCTL_IMAGER_CLI="$native" npm test --silent && npm run --silent check )

echo "== the window (release, page embedded)"
( cd "$repo/window/src-tauri" && CARGO_TARGET_DIR="$tdir/window" cargo build --release --features custom-protocol )
win="$tdir/window/release/skyctl-imager-window"

echo "== the app"
app="$tdir/SkyCtl Imager.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$win" "$app/Contents/MacOS/skyctl-imager-window"
cp "$cli" "$app/Contents/MacOS/skyctl-imager"
iconset="$(mktemp -d)/icon.iconset"; mkdir -p "$iconset"
for s in 16 32 64 128 256 512; do sips -z $s $s "$repo/window/src-tauri/icons/icon.png" --out "$iconset/icon_${s}x${s}.png" >/dev/null; done
cp "$iconset/icon_32x32.png" "$iconset/icon_16x16@2x.png"; cp "$iconset/icon_64x64.png" "$iconset/icon_32x32@2x.png"
cp "$iconset/icon_256x256.png" "$iconset/icon_128x128@2x.png"; cp "$iconset/icon_512x512.png" "$iconset/icon_256x256@2x.png"
cp "$iconset/icon_512x512.png" "$iconset/icon_512x512@2x.png"; rm -f "$iconset/icon_64x64.png"
iconutil -c icns "$iconset" -o "$app/Contents/Resources/icon.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>SkyCtl Imager</string>
<key>CFBundleDisplayName</key><string>SkyCtl Imager</string>
<key>CFBundleIdentifier</key><string>app.skyctl.imager</string>
<key>CFBundleExecutable</key><string>skyctl-imager-window</string>
<key>CFBundleIconFile</key><string>icon</string>
<key>CFBundleVersion</key><string>$version</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>LSMinimumSystemVersion</key><string>12.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSRemovableVolumesUsageDescription</key><string>SkyCtl Imager writes the system to the card or box you choose.</string>
<key>NSDocumentsFolderUsageDescription</key><string>SkyCtl Imager keeps backups and downloaded systems in Documents/SkyCtl Imager.</string>
</dict></plist>
PLIST
# Every Mach-O inside (the window, the command line) is signed inside out, then the app. Ad hoc without an identity: Apple silicon needs a
# seal to run the code at all. With SKYCTL_SIGN_IDENTITY: the hardened runtime and a timestamp, then notarized and stapled.
sign="${SKYCTL_SIGN_IDENTITY:--}"
"$repo/scripts/macos-sign.sh" sign "$app" "$sign" --entitlements "$repo/window/src-tauri/entitlements.plist"
"$repo/scripts/macos-sign.sh" verify "$app" $([ "$sign" = - ] || echo --signed)
if [ "$sign" != - ] && [ -n "${SKYCTL_NOTARY_KEY_PATH:-}" ]; then "$repo/scripts/macos-notarize.sh" "$app"; fi

echo "== copy to $out"
mkdir -p "$out"
rm -rf "$out/SkyCtl Imager.app"
cp -R "$app" "$out/"
"$out/SkyCtl Imager.app/Contents/MacOS/skyctl-imager" --version
[ "$(lipo -archs "$out/SkyCtl Imager.app/Contents/MacOS/skyctl-imager-window")" = arm64 ] || { echo "The window is not arm64 (Apple silicon only)." >&2; exit 1; }
echo "Built: $out/SkyCtl Imager.app (version $version$([ "$sign" = - ] && echo ', signed ad hoc: right-click, Open the first time'))"
