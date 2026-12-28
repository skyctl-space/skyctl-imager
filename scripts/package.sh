#!/usr/bin/env bash
# Package one build: scripts/package.sh <target-name> <version> <folder with the binary>
# Writes dist/skyctl-imager-<version>-<target-name>.tar.gz (.zip for Windows) holding one folder
# of the same name with the binary, README.md, LICENSE and NOTICE.md.
set -euo pipefail
target="$1"; version="$2"; bindir="$3"
name="skyctl-imager-${version}-${target}"
rm -rf "stage/$name"; mkdir -p "stage/$name" dist
case "$target" in
  *windows*) cp "$bindir/skyctl-imager.exe" "stage/$name/" ;;
  *) cp "$bindir/skyctl-imager" "stage/$name/"; chmod +x "stage/$name/skyctl-imager" ;;
esac
cp README.md LICENSE NOTICE.md "stage/$name/"
case "$target" in
  *windows*)
    (cd stage && 7z a -tzip "../dist/$name.zip" "$name" >/dev/null) ;;
  *)
    tar -czf "dist/$name.tar.gz" -C stage "$name" ;;
esac
ls -l dist
