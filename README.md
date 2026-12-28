# skyctl-imager

Write SkyCtl, or the plain base, onto an astronomy box: SkyCtl Imager.

SkyCtl Imager is a disk-imaging tool in the spirit of Raspberry Pi Imager. It is a **command
line first** (one Rust program, `skyctl-imager`): every step is a subcommand, with readable
output by default and `--json` for a stream of events. A window will come later as a thin
wrapper that runs the command line and draws its events.

Three boxes can be written:

- the **ZWO ASIAIR Plus built on a Rockchip RK3568**: over a USB-C cable through the box's own
  download ("Loader") mode, entered with the reset button; the case stays closed; **flash only**
  (below);
- the **ZWO ASIAIR Plus built on a Raspberry Pi CM4**: the case is opened **once** to short the
  two nRPIBOOT pads; this tool's own Rust rpiboot makes the module's eMMC appear as a USB disk,
  and the whole disk is written after a **required full backup** of it (below);
- a **plain Raspberry Pi 4 / 5**: an SD card or USB drive you plug into this computer, written
  as a whole disk and read back.

The systems it writes are Base Linux (Nightbase), a plain Debian for the box, and SkyCtl on top
of it.

> **Early version, simulated boxes and simulated disks only.** Everything runs against a
> simulated box or file-backed simulated disks. The real USB back ends (Rockchip Loader mode,
> rpiboot) and the real disk access (Linux, macOS) are written but have **never been run against
> a real box or a real disk**; they are off unless you build them in and ask for them (see
> below). Nothing is published to write yet.

## The RK3568 ASIAIR Plus is flash only: read this before you use it on a real box

**There is no backup and no way back to ZWO's system with this tool.** Before the first write
the command line makes you accept, in so many words:

1. No backup of the box's own system is made, and this tool cannot put it back.
2. To go back to ZWO's system you must contact ZWO for a recovery.
3. The picture partition (Data storage) is erased.

`flash` refuses without `--i-understand-no-way-back` (or, in a terminal, typing `I understand`).
Nothing is implied by any other flag.

It also never touches anything that needs the case opened, talks to ZWO's update service, or
uses a jailbreak. If a box answers in Maskrom mode the tool detects it and stops.

What the tool does keep is a **unit fingerprint and partial copy**: the first 32 MiB that the
download mode serves (the partition table, the loader area, `uboot`, `misc`, and as much of
the kernel partition as fits), in one checksummed file on this computer, taken before the first
write. It records which unit this was and what its start looked like, for analysis. **It is not
a backup and cannot put the box's own system back.**

## Commands

```
skyctl-imager boxes                      list the boxes and whether they can be written
skyctl-imager detect                     is a box on USB, and in which mode
skyctl-imager info                       read its partition table, check it against the definition (reads only)
skyctl-imager plan <bundle>              the dry run in download mode: every write checked, nothing written
skyctl-imager fingerprint [--out DIR]    keep the unit fingerprint and partial copy (not a backup)
skyctl-imager flash <bundle> --i-understand-no-way-back
                                         fingerprint, write, read back, restart the box
skyctl-imager verify <bundle|folder>     check a bundle or a fingerprint against its checksums (no box)
skyctl-imager backup | restore           not offered for the RK3568 (flash only); see "Whole-disk boxes" below
skyctl-imager disks [--rpiboot]          whole-disk boxes: the disks of this computer, and why each is or is not eligible
skyctl-imager boot-files [--dir DIR]     the CM4: download Raspberry Pi's pinned boot files and check their SHA-256
```

Global flags: `--json`, `--box <id>` (default `asiair-plus-rk3568`; `asiair-plus-cm4` and
`raspberry-pi` are the whole-disk boxes), `--wait <seconds>` for the box to appear (default 120;
`detect` does not wait), `--sim <scenario>`, `--real-usb`, and for whole disks `--sim-disks
<spec.json>`, `--real-disks` and `--boot-files <dir>`.
`flash` also takes `--settings <file>` (a bundle that wants the person's settings),
`--dry-run`, `--no-reset` and `--out <dir>`.

### The JSON event stream

With `--json` every line on stdout is one object with an `event` field: `info`, `warning`,
`prompt` (something the person must do now, with a `code` such as `enter_loader_mode`),
`ack_required` (the flag and the three acknowledgements), `plan`, `progress`, then exactly one
last event: `result` (with `command`) or `error` (with a stable `code`, a `message` and often a
`next`). Exit codes: 0 done, 1 failed, 2 not acknowledged or settings wrong, 3 no box (or Maskrom).
After a failed write (`disconnected`, `usb`, `verify`) the `next` is **Write again**: run the same
command again. The start-up area and boot loader are never written, so the reset button always
brings the box back to download mode.

## Safety rules, enforced in code

- **Write floor and allow-list** (`crates/imager-core/src/guard.rs`): only the partitions `boot`
  (p3), `rootfs` (p7), `swap` (p8) and `asiair` (p5) are ever written, by name, never below the
  start of `boot` (sector 0x8000), never outside the partition, never past the disk. The unit's
  partition table must match the box definition. A write can only be sent with a permit the
  guard alone makes, and the guard only opens with the person's acknowledgement.
- **A dry run before the first write**: `flash` reads the partition table in download mode and
  plans every write through the guard before sending one; `plan` does only that.
- **Bundles are checked**: `manifest.json` plus the images (optionally zstd) must match every
  SHA-256 before the first write; a bundle may fill only partitions the box allows (never the
  erased one or the seed's); the manifest says which, and the tool assumes nothing more (a
  bundle with only a system part, or only a kernel part, is valid). A bare `.img` is refused.
  There is no signing key yet, so nothing is signature-checked.
- **Maskrom** is never used.

## Running

```sh
cargo run -p skyctl-imager-cli -- --sim loader info
cargo run -p skyctl-imager-cli -- --json --sim loader plan ./bundle
cargo run -p skyctl-imager-cli -- --sim loader --sim-disk /tmp/box.disk flash ./bundle --i-understand-no-way-back
```

`--sim` takes `loader` (plugged in), `late` (appears after 300 ms, to see the prompt),
`maskrom` or `none`. `--sim-disk FILE` keeps the simulated disk between runs;
`--sim-fail-write-after BYTES` pulls the simulated cable. Fingerprints go to
`Documents/SkyCtl Imager`; `SKYCTL_IMAGER_HOME=<folder>` moves them.

### The real USB back end (untested on hardware)

```sh
cargo run -p skyctl-imager-cli --features rockusb -- --real-usb info
```

It uses the [`rockusb`](https://crates.io/crates/rockusb) crate (Collabora, MIT/Apache-2.0) on
`nusb`: flash info, read, write (through the guard), reset. It never sends a loader download, an
erase or a reset to Maskrom. Linux needs a udev rule for `2207:350a` (or root); Windows needs
WinUSB bound to the device (Zadig). The RK3568's stock loader serves reads only below sector
0x10000 (32 MiB) and answers past it with `0xCC` filler: that is why the fingerprint stops there,
and why the read-back after a write covers only what lies below it.

## Layout

| Path | What |
|---|---|
| `crates/imager-core` | box definitions (`boxes/boxes.json`, data), GPT, the write guard, the unit fingerprint, bundles, the seed, flashing, the simulated box, the real Rockchip back end (`--features rockusb`), the transport seam (`backend.rs`); the whole-disk path: `hostdisk*.rs` (the disks of this computer), `diskguard.rs` (the rules and the only writer), `diskbundle.rs` (Nightbase's manifest), `wholedisk.rs` (backup, flash, restore), `rpiboot.rs` + `rpiboot_usb.rs` (`--features rpiboot`), `bootfiles.rs` (pinned boot files), `simdisk.rs` (file-backed fake disks) |
| `crates/imager-cli` | the `skyctl-imager` program and its tests (they run the program against the simulated box) |
| `parked/` | the first version's Tauri window and page, not built; see `parked/README.md` |
| `docs/mockups` | the approved screens, with a note on what no longer applies |

## Tests

```sh
cargo test --workspace   # the safety rules, and every command driven as a program on the simulated box and simulated disks
```

## Whole-disk boxes: the CM4 ASIAIR Plus and a plain Raspberry Pi

Nightbase's `rpi` flavour builds a whole-disk GPT image per box (`nightbase-rpi-<box>-<version>.img.zst`
and a `manifest.json` with `manifest_version` 1: the box, `install.method`
(`rpiboot-usb-disk` or `block-device`), `requires_full_backup`, `opens_case`, the image's
SHA-256 (compressed and not), its partitions and the **seed** offset). `plan`, `verify` and
`flash` accept that folder; `verify` also checks that the image's own partition table says what
the manifest says. Nothing is signature-checked (there is no signing key).

```
skyctl-imager --box raspberry-pi disks --real-disks
skyctl-imager --box raspberry-pi flash ./bundle --disk /dev/diskN --i-understand-disk-erased [--settings s.json]

skyctl-imager --box asiair-plus-cm4 boot-files
skyctl-imager --box asiair-plus-cm4 disks --rpiboot --real-usb
skyctl-imager --box asiair-plus-cm4 backup --real-usb [--out DIR]
skyctl-imager --box asiair-plus-cm4 flash ./bundle --real-usb --backup <folder> --i-understand-disk-erased
skyctl-imager --box asiair-plus-cm4 flash ./bundle --real-usb --backup-to <dir> --i-understand-disk-erased   # both in one run
skyctl-imager --box asiair-plus-cm4 restore <folder> --real-usb --i-understand-disk-erased
skyctl-imager verify <bundle | backup folder>                                     # no disk needed
```

(Real disks need `--real-disks`, the CM4 `--real-usb` in a build with `--features rpiboot`, and
raw disk access needs administrator rights. `--sim-disks spec.json` makes every disk a file; see
`crates/imager-core/src/simdisk.rs`.)

**What a flash does**: checks the bundle (both SHA-256 and the partition table), picks the disk by
the rules below, unmounts its volumes, writes the whole image from sector 0 with the person's seed
laid over the seed partition (`--settings`; none means an empty seed), zeroes the last megabyte of
a larger disk (a stale backup partition table there would confuse the kernel; the last partition
grows to the end of the disk at first boot), flushes, **reads everything back and compares by
SHA-256**. A mismatch is the error `verify`. The CM4 then asks you to remove the short and power
cycle it.

**The CM4's way**: open the case once, short the two nRPIBOOT pads, USB-C from the module to this
computer, 12 V. `rpiboot.rs` is Raspberry Pi's USB boot protocol in Rust on `nusb` (no C rpiboot,
nothing is run): it sends `bootcode4.bin`, then serves the files the module asks for (the
mass-storage gadget `boot.img`, firmware) and the module's eMMC appears as a USB disk "RPi-MSD".
The files are Raspberry Pi's: `boot-files` downloads them from a **pinned commit** of
`raspberrypi/usbboot` and checks each SHA-256 (they are not in this repository; see
[NOTICE.md](NOTICE.md)). Each command (`backup`, `flash`, `restore`) runs its own rpiboot step:
power-cycle the unit between commands, or use `flash --backup-to` to do both in one run.

**The backup** (`backup`): the whole disk read once into `backup.img.zst` plus `backup.json`
(SHA-256 of the raw bytes and of the file, the box, a hash of the unit's identity), then the file
is read back and checked. It is **required before the first flash of a CM4**: `flash` refuses
(exit 2, `backup_required`) without `--backup`/`--backup-to`, refuses a backup that does not
check, a backup of another box and a backup of another unit. The unit's identity is a hash of
what the disk reports and of its first two sectors, so after a flash it is a different unit:
**flashing the same module again needs a new backup**, and `restore` is the way back to ZWO's system.

**Which disk** (`diskguard.rs`; `disks` says, for each disk, which rule it breaks):

- never the system or boot disk, never a disk with a volume mounted at a system location
  (`/`, `/boot`, `/usr`, `/home`, `/System`, `C:\`, swap), never an internal disk;
- an allowed bus (USB or an SD reader; the board's own SD slot or any SATA/NVMe disk is
  refused: use a USB card reader), reported removable or external, not read only;
- size within the box's bounds (CM4 28 to 34 GB, a card 8 GB to 2.2 TB) and large enough for the image;
- the CM4: the model string must contain `RPi-MSD` (the gadget) **and** the disk must not have been
  there before the rpiboot step of this very run; two candidates are refused unless `--disk` names one;
- `--disk <id>` must equal the id `disks` printed, character for character, and **there is no
  default**: no `--disk`, no write (only the CM4's run may leave it out, when exactly one module appeared);
- at write time the disk is listed again and must be the same one (id, size, model, serial) and
  still pass every rule; only then its volumes are unmounted and it is opened. A write can only be
  sent through a permit that only this guard makes.

Linux uses `lsblk` and `umount`, macOS `diskutil` (the raw device is `/dev/rdiskN`); **Windows
answers `unsupported`** (raw physical-drive access is not written). Whole-disk acknowledgement:
`--i-understand-disk-erased` (or typing `I understand`); the CM4 also asks you to keep the backup.

## Credits

The ASIAIR Plus work in the SkyCtl projects builds on what **Joey Troy**
([@joeytroy](https://github.com/joeytroy)) and **OpenAstro**
([github.com/open-astro](https://github.com/open-astro),
[openastro.net](https://www.openastro.net/)) published in
[open-astro/araos-zwo-asiair-plus-rk3568](https://github.com/open-astro/araos-zwo-asiair-plus-rk3568):
the hardware inventory, the recovered device tree, the mainline kernel
bring-up, the backup and recovery procedures. He did a great job. His YouTube
channel, [JT Astro](https://www.youtube.com/@JTAstro), is well worth watching.
This project is independent: OpenAstro and Joey Troy do not endorse it and
are not responsible for it.
