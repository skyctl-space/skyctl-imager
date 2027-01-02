# How SkyCtl Imager works

For someone who knows embedded Linux. The tool is one Rust program, `skyctl-imager`; every step
is a subcommand and `--json` gives the event stream a window will render later. Read the
[command line reference](cli.md) for the commands. This page is the chain, end to end, and what is binary
and what is open.

Two box families are written. The ASIAIR Plus built on a **Raspberry Pi CM4** is written as a
whole disk, over USB, after a full backup. The ASIAIR Plus built on a **Rockchip RK3568** is
written partition by name through its Loader mode, flash only (last section).

## The CM4: from a shorted pad to a USB disk

The CM4 has an eMMC and no SD slot. With the two nRPIBOOT pads shorted, the BCM2711's boot ROM
does not look at the eMMC: it waits on USB as a device (`0a5c:2711`). This tool is the host side
of that protocol, in Rust on `nusb` (`rpiboot.rs`, `rpiboot_usb.rs`), written from the source of
`raspberrypi/usbboot` (Apache-2.0); no code was copied, no `rpiboot` binary is run.

1. **First enumeration** (device descriptor `iSerial` index 3, or 0). The host sends a 24-byte
   boot message (length, 20 zero signature bytes) and then `bootcode4.bin`. Every transfer is a
   vendor control request 0 that carries the length in `wValue`/`wIndex`, followed by the bytes
   on bulk OUT in chunks of at most 16 KiB. After a second the host reads a 4-byte status (0 is
   good). The ROM runs `bootcode4.bin` and the device drops off the bus.
2. **Second enumeration** (`iSerial` 4). Now the device is a file client. Each request is 260
   bytes: a command (0 size, 1 read, 2 done) and a 256-byte NUL-terminated name. The host
   answers from a **fixed set of files** and never from a path the device names (`name_ok`
   refuses `..`, absolute paths and anything outside the set). The set is `bootfiles.bin` (a tar
   with the BCM2711's firmware under `2711/`: the VideoCore firmware and the DDR bring-up blobs,
   the `mcb` and `memsys` files that train the memory controller), `config.txt` and `boot.img`.
   Names that start with `*` are metadata about the unit and are acknowledged and ignored.
3. **`config.txt`** of the mass-storage gadget has `boot_ramdisk=1`: the firmware loads `boot.img`
   as a RAM disk. `boot.img` is Raspberry Pi's mass-storage gadget (Linux kernel and initramfs,
   built from `raspberrypi/buildroot`, branch `mass-storage-gadget64`). It runs from RAM and
   exports `mmcblk0`, the eMMC, as a USB mass-storage device. The host sees a new disk.
   Linux reports it as `RPi-MSD`; macOS reports its media name, `mmcblk0 Media`.

The eMMC is not touched by any of this, and the ROM's USB boot mode is in the SoC: it cannot be
damaged by a bad write, so the way in is always there.

The boot files are Raspberry Pi's, not ours, and are not in this repository: `boot-files`
downloads them from a **pinned commit** of `usbboot` and checks the SHA-256 of each file against
the pin in `bootfiles.rs` before it is ever sent to a module (licence and hashes in
[NOTICE.md](../NOTICE.md)).

## The disk guard

A host disk is opened for writing only by `diskguard.rs`, and only when every rule holds (`disks`
says which rule each disk breaks):

- not the system or boot disk, no volume mounted at a system path, not internal, not read only;
- on an allowed bus (USB, or an SD reader) and reported removable or external;
- the size is within the box's bounds (CM4: 28 to 34 GB; a Raspberry Pi card or drive: at least 32 GB as sold, 30 GB in bytes, at most 2.2 TB) and the image fits;
- the CM4: the model identifies as the gadget (`RPi-MSD` or `mmcblk0`) **and** the disk was not
  there before the rpiboot step of this very run;
- `--disk <id>` equals the id `disks` printed, character for character; there is no default (the
  CM4 run may leave it out only when exactly one new gadget appeared);
- at write time the disk is listed again and must be the same one (id, size, model, serial) and
  pass every rule again; its volumes are then unmounted. A write needs a permit that only the
  guard makes, the person's acknowledgement, and, for the CM4, a verified backup of this unit.

## Backup, verify, and the expectations check

`backup` reads the whole disk once, in 1 MiB chunks, into `backup.img.zst` (zstd) and writes
`backup.json`: the box, the sizes, the SHA-256 of the raw disk and of the compressed file, and a
hash of the unit's identity (what the disk reports plus its first two sectors). It then reads the
file back: the compressed file's size and hash, then the decompressed size and hash, must match.
Nothing is written to the module.

A backup that checksums is not yet a backup that is **the stock system**. A CM4 flash relies on
the backup as the only way back to ZWO's system, so before a flash may use it (`--backup`, or the
backup `--backup-to` makes), and right after `backup` writes one, the image is read as a disk
(`backupcheck.rs`) and must meet the box's `backup_expect` in `boxes.json`:

| Check | Rule |
|---|---|
| `checksums` | the size equals the record's `uncompressed_size`; both SHA-256 match |
| `partition_table` | an MBR or a GPT that parses, of a kind the box allows, with enough partitions |
| `partitions_in_disk` | every partition lies inside the disk |
| `partitions_no_overlap` | none overlap; logical partitions lie inside the extended one |
| `not_blank` | the disk's start and every partition's first 4 KiB are not all `0x00` or all `0xFF` |
| `boot_partition` | the first FAT32 partition has `config.txt` and `start4.elf` in its root |
| `root_partition` | an ext4 partition has the directories listed (`/lib/firmware`; symbolic links are followed) |

The rules are data, and loose on purpose: no sector numbers, no sizes, no labels, so another
release of the stock system passes when it is plausible. A failure is the error
`backup_unexpected` (exit 2) with the reasons and a `next` text; `flash` writes nothing, and
`backup` keeps the backup it made. The refusal prints the first 8 hex digits of the backup's identity. The owner decided that a flash
**may** still go over a backup that fails the "looks like stock" checks (`not_blank`,
`boot_partition`, `root_partition`, a required firmware that is missing), but only very explicitly:
**both** `--i-understand-backup-unexpected` and `--confirm-unexpected <id>` with that id are needed
(neither works alone, a wrong id refuses), `--json` and a script need both too, and in a terminal
the person must also type `I understand` before the erase. It is loud (a warning that lists every
failed check and the event `backup_unexpected_overridden`) and recorded before the first write, in
the backup's `backup.json` (`overrides`) and in `flash.log` next to it. It never covers what makes
the backup unusable: a size or checksum mismatch, a backup that cannot be read, a partition table
that does not parse or is not sane (`partition_table`, `partitions_in_disk`, `partitions_no_overlap`),
a backup of another box, or of a unit other than the one on the bench (its identity changed). A
different release of the stock system should still widen the rules in `boxes.json`. `restore` does not run the check: putting back whatever was on the unit is its job.

The check reads with small, read-only readers written for this tool (`parttab.rs`, `fat.rs`,
`ext4.rs`); the zstd image is read forward and restarted when a read goes back, with a block
cache (`image.rs`). `backup-info <folder>` prints the layout, each check and the firmware found,
and never any file content.

## The seed

What the person chose (hostname, hotspot, home Wi-Fi network, password or key, antenna, time zone) and the firmware
that cannot be shipped travel in the **seed**, written raw into the image's seed partition. The
format is Nightbase's: [docs/seed-format.md](https://github.com/skyctl-space/nightbase/blob/main/docs/seed-format.md).
A 4 KiB header (`NIGHTBASE-SEED`, version 1, payload length, SHA-256 of the payload), then a ustar
tar with `settings.json` and `firmware/<name>`. The password is hashed here (`$6$`, SHA-512 crypt,
random salt; `hash-password` does the same on its own): **a plain password is never in a seed**.
For the CM4 `boot.antenna` defaults to `external`, because the stock `config.txt` has `dtparam=ant2`.
The base reads the seed once at first boot and overwrites it with zeros.

**Firmware from the backup.** The CM4's USB 3 controller (a Renesas) needs `renesas_usb_fw.mem`,
which is not in the open image and cannot be redistributed. It is a regular file at
`/lib/firmware/renesas_usb_fw.mem` on the stock root partition, so `flash` reads it out of the
person's own backup (the box's `firmware` list in `boxes.json`, the same list as Nightbase's
`box.json`) and puts it in the seed as `firmware/renesas_usb_fw.mem`. It is never written
anywhere else and never into a repository. If it is not there the flash goes on (it is not
required) with a warning: the USB 3 ports stay dead until the file is supplied. Without
`--settings` there is no seed, so nothing is installed either.

## Flash

`flash` verifies the bundle first (Nightbase's `manifest.json`: both SHA-256, and the image's own
partition table against the manifest). Then, after the guard: the image is written **from sector 0**
(whole disk, the partition table included), the seed is laid over the seed partition's bytes in
the same stream, and when the disk is larger than the image the **last MiB is zeroed** (a stale
backup partition table there would confuse the kernel). Then everything is **read back and
compared by SHA-256**; a difference is the error `verify`. The CM4 then asks for the short to be
removed and the unit power cycled.

## First boot

The EEPROM bootloader of the CM4 is **not touched**: no tool step writes it. The new system boots
from the eMMC as any CM4 does. It brings Ethernet up with DHCP and answers at `<hostname>.local`
(mDNS); the first boot service reads the seed, applies it, and turns the partition back into what
it was for. The hotspot, the home Wi-Fi network (`wifi.networks`, exactly one entry; all of the seed is a starting value, applied once at first boot, that SkyCtl's Settings may change afterwards; only for an image whose manifest `seed.features` lists `wifi_networks`) and the radio come from the seed too.

## Restore

`restore <backup folder>` writes the backup back to the same kind of disk (the same size, for the
CM4), then reads back and compares by SHA-256. It needs the person's acknowledgement and the same
guard; it needs no other backup. After a flash the unit has a different identity, so **flashing
the same module again needs a new backup**.

## The RK3568 path, briefly

The RK3568 ASIAIR Plus is **flash only**: no backup, no way back to ZWO's system with this tool.
The box is put in **Loader mode** with its reset button (`2207:`, `rockusb`), over a USB-C cable,
case closed. The **write guard** (`guard.rs`) allows only the partitions named in the box
definition, never below a write floor (the GPT, the loader area, `uboot` and `misc` lie below it),
never outside a partition, and only after three acknowledgements. Before the first write a
**fingerprint** (the first 32 MiB the Loader mode serves, checksummed) is kept: not a backup, but
the identity of the unit. **Rescue** is the one exception: for a box already in Maskrom mode it
loads Rockchip's pinned loader into RAM and writes back, from that unit's own fingerprint, only the
loader area, `uboot` and `misc`. Details in [cli.md](cli.md).

## What is binary, and what is open

| Part | Binary or open | Where it comes from | In this repository? |
|---|---|---|---|
| EEPROM bootloader of the CM4 | binary | Raspberry Pi; already on the module | no, **untouched** |
| VideoCore firmware and DDR blobs (`bootfiles.bin`, `bootcode4.bin`) | binary | Raspberry Pi, `usbboot` at a pinned commit, `LICENSE.firmware` | no, downloaded and SHA-256 checked |
| Mass-storage gadget `boot.img` (kernel, initramfs) | open (Linux GPL-2.0, buildroot), shipped as one built file | `usbboot` at the pinned commit | no, downloaded and checked |
| CYW43455 Wi-Fi and Bluetooth firmware | binary | Raspberry Pi OS packages, onto the Nightbase image | no |
| Renesas USB 3 firmware `renesas_usb_fw.mem` | binary, not redistributable | the person's **own backup** | **never**; only into that person's seed |
| Rockchip loader (RK3568 `rescue`) | binary | Rockchip, pinned and checked | no, downloaded |
| Vendor camera SDKs (ZWO, QHY, ToupTek, Player One) | binary | the vendors, bundled in the SkyCtl layer | not here (SkyCtl) |
| Linux kernel, Debian | open | Raspberry Pi and Debian | not here (Nightbase builds it) |
| Nightbase (base system) | open | skyctl-space/nightbase | separate repository |
| SkyCtl Imager (this tool) | open (MIT) | this repository | yes |
| SkyCtl (the application) | open | skyctl-space/skyctl | separate repository |

## Verified on hardware

Run on 2026-12-28, on macOS, with a real ASIAIR Plus (CM4), unit opened once for the pads:

- `rpiboot` over USB-C: both enumerations, the file server, and the module's eMMC appearing as
  the `mmcblk0 Media` disk (the macOS name; the guard accepts it);
- `backup`: the whole 31.3 GB disk read, written and read back; `verify` of that backup passes;
- `backup-info` on that backup (read-only): an MBR with six partitions (BOOT FAT32, ROOTFS ext4,
  PI ext4, an extended partition holding ASIAIR FAT32 and a swap), every expectation passes, and
  `renesas_usb_fw.mem` is found on the root partition (13,012 bytes).

**Untested on hardware**: `flash`, `restore`, and any run from a Linux or a Windows host. The
Nightbase image has not booted on the unit either. Everything else is tested on **synthetic**
images and simulated disks only (small disks generated by the tests; no real image is in the
repository or ever will be).
