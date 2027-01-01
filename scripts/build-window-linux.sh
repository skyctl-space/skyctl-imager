#!/usr/bin/env bash
# Builds the unsigned Linux window app for x86-64: a .deb (installs the udev rule for the boxes' USB boot modes and reloads udev)
# and an AppImage (no install; the udev rule is installed by hand, the window says how).
#   OUT=/tmp/imager scripts/build-window-linux.sh
# Needs: Rust, Node 22+, and the Tauri libraries (libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev patchelf).
# The command line goes in as a sidecar and sits next to the window, which runs it.
set -euo pipefail
repo="$(cd "$(dirname "$0")/.." && pwd)"
out="${OUT:-$repo/out-linux}"
version="$(grep -m1 '^version' "$repo/Cargo.toml" | sed 's/.*"\(.*\)".*/\1/')"
wver="$(grep -m1 '^version' "$repo/window/src-tauri/Cargo.toml" | sed 's/.*"\(.*\)".*/\1/')"
if [ "$version" != "$wver" ]; then echo "The CLI is $version, the window $wver: they must be the same version." >&2; exit 1; fi
triple="$(rustc -vV | sed -n 's/^host: //p')"
[ "$triple" = x86_64-unknown-linux-gnu ] || { echo "Only x86-64 Linux is built (this host is $triple)." >&2; exit 1; }

echo "== the command line (release, the real USB back ends)"
( cd "$repo" && cargo build --release -p skyctl-imager-cli --features rockusb,rpiboot )
cli="$repo/target/release/skyctl-imager"
"$cli" --version

echo "== the page"
( cd "$repo/window" && npm ci --no-audit --no-fund && npm run --silent build && SKYCTL_IMAGER_CLI="$cli" npm test --silent && npm run --silent check )

echo "== the .deb and the AppImage"
mkdir -p "$repo/window/src-tauri/binaries"
cp "$cli" "$repo/window/src-tauri/binaries/skyctl-imager-$triple"
( cd "$repo/window" && APPIMAGE_EXTRACT_AND_RUN=1 NO_STRIP=true npx tauri build --ci --config src-tauri/tauri.bundle.linux.json --bundles deb,appimage )

echo "== check and copy to $out"
b="$repo/window/src-tauri/target/release/bundle"
deb="$(ls "$b"/deb/*.deb)"
files="$(dpkg-deb -c "$deb")"   # a variable, not a pipe into grep -q: pipefail would turn its early exit into a failure
case "$files" in *usr/lib/udev/rules.d/99-skyctl-imager.rules*) ;; *) echo "The .deb lacks the udev rule." >&2; exit 1 ;; esac
case "$files" in *usr/bin/skyctl-imager*) ;; *) echo "The .deb lacks the command line next to the window." >&2; exit 1 ;; esac
rm -rf "$out.ctl"; mkdir -p "$out.ctl"; dpkg-deb -e "$deb" "$out.ctl"
grep -q udevadm "$out.ctl/postinst" || { echo "The .deb's postinst does not reload udev." >&2; exit 1; }
rm -rf "$out.ctl"
rm -rf "$out"; mkdir -p "$out"
cp "$deb" "$out/"
cp "$b"/appimage/*.AppImage "$out/"
ls -l "$out"
echo "Built: $out (version $version, unsigned)"
