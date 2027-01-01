#!/usr/bin/env bash
# Builds the unsigned Windows installer of the window (NSIS, per user: no administrator rights to
# install) and a portable folder, for the machine you run it on. Run it in Git Bash on Windows
# (CI does too).
#   OUT=/c/temp/imager scripts/build-window-windows.sh
# Needs: Rust (MSVC), Node 22+. The installer puts the window and the command line (skyctl-imager.exe)
# side by side; the window runs the command line next to it.
set -euo pipefail
repo="$(cd "$(dirname "$0")/.." && pwd)"
out="${OUT:-$repo/out-windows}"
version="$(grep -m1 '^version' "$repo/Cargo.toml" | sed 's/.*"\(.*\)".*/\1/')"
wver="$(grep -m1 '^version' "$repo/window/src-tauri/Cargo.toml" | sed 's/.*"\(.*\)".*/\1/')"
if [ "$version" != "$wver" ]; then echo "The CLI is $version, the window $wver: they must be the same version." >&2; exit 1; fi
triple="$(rustc -vV | sed -n 's/^host: //p')"

echo "== the command line (release, the real USB back ends)"
( cd "$repo" && cargo build --release -p skyctl-imager-cli --features rockusb,rpiboot )
cli="$repo/target/release/skyctl-imager.exe"
"$cli" --version

echo "== the page"
( cd "$repo/window" && npm ci --no-audit --no-fund && npm run --silent build && SKYCTL_IMAGER_CLI="$cli" npm test --silent && npm run --silent check )

echo "== Raspberry Pi's USB driver installer (unmodified, pinned; bundled beside the window, see NOTICE.md)"
"$repo/scripts/fetch-rpiboot-driver.sh" "$repo/window/src-tauri/drivers"

echo "== the installer (the command line goes in as a sidecar)"
mkdir -p "$repo/window/src-tauri/binaries"
cp "$cli" "$repo/window/src-tauri/binaries/skyctl-imager-$triple.exe"
( cd "$repo/window" && npx tauri build --ci --config src-tauri/tauri.bundle.windows.json --bundles nsis )

echo "== copy to $out"
rm -rf "$out"; mkdir -p "$out/portable"
cp "$repo"/window/src-tauri/target/release/bundle/nsis/*-setup.exe "$out/"
cp "$repo/window/src-tauri/target/release/skyctl-imager-window.exe" "$out/portable/"
cp "$cli" "$out/portable/skyctl-imager.exe"
cp -R "$repo/window/src-tauri/drivers" "$out/portable/drivers"
# the installer must carry the driver installer and its licences (NSIS installers list with 7z)
if command -v 7z >/dev/null; then
  list="$(7z l "$out"/*-setup.exe)"
  for f in rpiboot_setup.exe GPL-3.0-rpiboot-installer.txt LICENSE.firmware.txt; do
    echo "$list" | grep -q "$f" || { echo "The installer does not contain $f." >&2; exit 1; }
  done
fi
ls -l "$out" "$out/portable"
echo "Built: $out (version $version, unsigned: Windows SmartScreen says 'Windows protected your PC': More info, Run anyway)"
