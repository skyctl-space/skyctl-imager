# Firmware policy

This page says where SkyCtl Imager gets a vendor firmware file from, where it may put it, and why.
It describes what the tool does. It is not legal advice.

## What the file is

A CM4 ASIAIR's (and a StellaVita's) USB 3 controller (a Renesas chip) loads a small firmware file, `renesas_usb_fw.mem`,
when the system starts. Without it the USB 3 ports stay dead. The factory system on the unit's own
disk carries a copy at `/lib/firmware/renesas_usb_fw.mem`. Any future file of this kind is covered by
this page.

## Facts

- Renesas has not licensed this file for redistribution. It is not in the `linux-firmware`
  collection.
- The Linux loader leaves supplying such a file to the owner of the hardware.
- SkyCtl never ships it. No release, system image, bundle, installer or cache of this project
  contains it, and no server of ours offers it.
- Nothing is circumvented: the tool reads the file from a backup of the unit's own factory disk,
  which the person made (or imported) from their own hardware, and puts it back into the same unit.

## What the tool does on its own

Our own automatic steps stay on known ground:

1. **Per unit.** A file taken from a unit's factory system is kept in that board's own folder of
   the person's library (`boards/<board>/firmware/`) and is used only when that same board is
   written. A board with no file of its own gets none: there is no fallback to another board of the
   same box, and a file placed at the top of the library (`<library>/firmware/`) is never read.
2. **From the unit's own factory backup**, or from one of our own systems (Nightbase / SkyCtl OS)
   already on that unit's disk. See "A SkyCtl OS already on the unit" below.
3. **`--firmware-from <backup>`** is the same-unit route for a run without a library, or for a unit
   that no longer holds the factory system. The backup must be of this unit: its disk identity must
   be the identity of the disk being written, one of this board's own backups, or one that a write
   of this tool's own record leads from. A backup of another unit, even of the same model, is
   refused with the error `firmware_other_unit` before anything is written.
4. **Never shipped, never fetched.** The tool does not download the file and does not copy it
   anywhere but into the seed of the unit it came from (and the person's own library).

Using one unit's copy on another unit would make the person's backup a source of redistribution in
effect, so the tool refuses to do it by itself.

## A SkyCtl OS already on the unit

A box flashed earlier with SkyCtl OS holds the file it was given from that same unit: Nightbase's
first boot copies it from the seed to `/usr/lib/firmware/renesas_usb_fw.mem` on the root partition
(and zeroes the seed afterwards, so on a system that has started, the root partition is the only
place). When a flash finds one of our systems on the disk about to be written (the partition names
`boot`, `rootfs`, `seed`, `data` and `/etc/nightbase/release` naming this box), it reads the file
from there, read only, before anything is written:

- **Same unit by definition.** The source is the disk that is about to be written, and nothing
  else: never another disk, a download or a bundled copy. The file never left the unit.
- It looks in `/usr/lib/firmware/` then `/lib/firmware/` of the root partition, then, for a
  system that never started, in the seed it still holds. A disk that is not one of ours is not read.
- **Order of use:** `--firmware-file`, then `--firmware-from`, then the board's copy in the library,
  then this. (The library's copy comes before the disk's because it was taken from the same board
  earlier; the disk's is the fallback.) When this source is used, the file is also kept in the
  board's own library folder, like a backup import does, so the next flash has it.
- The run says so in one line (`firmware_from_disk`), with the file's size and SHA-256 and where it
  was found, and the file's bytes are never printed or logged.

## If the box has no firmware of its own

The flash goes ahead where the bundle does not require the file (the CM4's bundle does not): the
system starts, and the USB 3 ports stay dead. The run says so (`firmware_missing`) and where the
file would come from: this unit's own factory backup or a SkyCtl OS install already on this unit's disk. Where a bundle requires the file, the run
refuses, as before.

## Supplying a file yourself: `--firmware-file`

A person or an OEM with their own agreement with the owner of the file may supply any file they are
entitled to use:

```
skyctl-imager --box asiair-plus-cm4 flash ./bundle ... --firmware-file ./renesas_usb_fw.mem
```

- It is never the default, never chosen automatically, and never filled in by the window.
- It applies to this flash only, on any board, with no same-unit check, and wins over the board's
  own file. It is not kept in the library.
- The run says plainly that you supplied it, with the file name, its size and its SHA-256
  (`firmware_supplied`).
- It is checked for what it is, not where it came from: the name the box expects, not empty, and
  within the box's size limit.
- SkyCtl neither ships such a file nor checks whether you have the right to use it. That is your
  responsibility, or your OEM agreement's.

The window does not offer this yet; it is command-line only.

## Where it is enforced

- `Library::firmware_for` (`crates/imager-core/src/library/mod.rs`): the board's own record only.
- `require_same_unit` and `supplied_firmware` (`crates/imager-cli/src/disk.rs`).
- `classify::installed_firmware` (`crates/imager-core/src/classify.rs`) and its use in
  `crates/imager-cli/src/libflow.rs`: only our own system on the disk being written.
- Tests: `crates/imager-core/src/library/tests.rs`, `crates/imager-cli/tests/disk_cli.rs`,
  `crates/imager-cli/tests/library_cli.rs`.
