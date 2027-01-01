#!/usr/bin/env bash
# Fetches Raspberry Pi's Windows USB driver installer (rpiboot_setup.exe, usbboot release windows-v1.1)
# byte for byte, checks its SHA-256 and puts it in <dir>:
#   scripts/fetch-rpiboot-driver.sh window/src-tauri/drivers
# The installer is Raspberry Pi's, unmodified; this repository never holds it (it is in .gitignore).
# Its source is not ours to host: NOTICE.md points to the upstream sources (GPL-3 section 6(d)).
set -euo pipefail
dir="$1"
exe_url="https://github.com/raspberrypi/usbboot/releases/download/windows-v1.1/rpiboot_setup.exe"
exe_sha="4f700ef27909a543051270153ac238f48dee91736ecfa558b6c94f1184d66c15"
sha() { if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }
mkdir -p "$dir"
if [ ! -f "$dir/rpiboot_setup.exe" ] || [ "$(sha "$dir/rpiboot_setup.exe")" != "$exe_sha" ]; then
  curl -fsSL --retry 3 -o "$dir/rpiboot_setup.exe.part" "$exe_url"
  got="$(sha "$dir/rpiboot_setup.exe.part")"
  if [ "$got" != "$exe_sha" ]; then
    rm -f "$dir/rpiboot_setup.exe.part"
    echo "rpiboot_setup.exe does not match its pinned SHA-256 (got $got): not used." >&2; exit 1
  fi
  mv "$dir/rpiboot_setup.exe.part" "$dir/rpiboot_setup.exe"
fi
echo "rpiboot_setup.exe ok: $exe_sha"
