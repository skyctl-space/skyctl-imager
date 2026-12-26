#!/bin/sh
# Rebuilds crates/imager-core/tests/fixtures/sim-stock-rootfs.ext4.zst: a 512 KiB ext4
# file system standing in for the box's own system partition in the simulator.
# Every file in it is SYNTHETIC (a line of text); nothing comes from a real box.
# Needs mke2fs (e2fsprogs; on a Mac: brew install e2fsprogs) and zstd.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
mke2fs=${MKE2FS:-mke2fs}
command -v "$mke2fs" >/dev/null 2>&1 || mke2fs=/opt/homebrew/opt/e2fsprogs/sbin/mke2fs
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/root/lib/firmware" "$work/root/etc"
printf 'SIMULATED Wi-Fi firmware for SkyCtl Imager tests. Not a real file.\n' > "$work/root/lib/firmware/fw_bcm43456c5_ag.bin"
printf 'SIMULATED nvram for SkyCtl Imager tests.\nccode=XX\n' > "$work/root/lib/firmware/nvram_ap6256.txt"
printf 'SIMULATED Bluetooth patch for SkyCtl Imager tests.\n' > "$work/root/lib/firmware/BCM4345C5.hcd"
echo simulated-stock > "$work/root/etc/hostname"
E2FSPROGS_FAKE_TIME=1767225600 "$mke2fs" -q -t ext4 -b 1024 -O ^has_journal \
  -U 00000000-0000-4000-8000-000000000001 -E hash_seed=00000000-0000-4000-8000-000000000002 \
  -L rootfs -d "$work/root" "$work/fx.ext4" 512
zstd -q -19 -f "$work/fx.ext4" -o "$here/crates/imager-core/tests/fixtures/sim-stock-rootfs.ext4.zst"
