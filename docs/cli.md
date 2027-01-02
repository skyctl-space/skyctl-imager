# SkyCtl Imager on the command line

For people who download the command line alone: no window, one program, `skyctl-imager`.
Everything the window does is a command here, with readable output by default and `--json` for
scripts. This page is self-contained: how to install it (sections 1 to 2), the step-by-step flows (3 to 6), then the full reference (every command, the event stream, the safety rules and the Maskrom rescue). The window app is in the [README](../README.md).

## 1. Download and check

Every release has one command-line archive per platform, and a `SHA256SUMS` file (the window app has its own downloads: see the table in the release notes):

| Your computer | Archive |
|---|---|
| Linux, Intel or AMD | `SkyCtl-Imager-<version>-Linux-CommandLine-x86_64.tar.gz` |
| Linux, ARM (a Raspberry Pi) | `SkyCtl-Imager-<version>-Linux-CommandLine-arm64.tar.gz` |
| macOS, Apple silicon (Intel Macs are not supported) | `SkyCtl-Imager-<version>-macOS-CommandLine-AppleSilicon.tar.gz` |
| Windows | `SkyCtl-Imager-<version>-Windows-CommandLine.zip` |

Put the archive and `SHA256SUMS` in one folder and check the archive before you open it:

```sh
sha256sum --ignore-missing -c SHA256SUMS         # Linux
shasum -a 256 --ignore-missing -c SHA256SUMS     # macOS
```

On Windows: `Get-FileHash .\SkyCtl-Imager-<version>-Windows-CommandLine.zip` and compare the
value with the line in `SHA256SUMS`.

Then unpack. The archive holds one folder with the program, the README, the licence and the
notices:

```sh
tar -xzf SkyCtl-Imager-<version>-<System>-CommandLine-<Arch>.tar.gz      # Windows: unzip the .zip
cd skyctl-imager-<version>-<target>     # the folder inside keeps the target name
./skyctl-imager --version
```

## 2. First run on each system

- **macOS:** the program is signed with a Developer ID and notarized by Apple (from 0.1.0-beta.5), but it is a bare program, so it cannot carry Apple's approval with it: the first time you run it, macOS checks it with Apple, so be online once. Nothing to remove or allow. An older download is not signed: remove the quarantine mark once, `xattr -d com.apple.quarantine ./skyctl-imager`.
- **Windows:** the programs are **not signed yet**. SmartScreen may warn: "More info", then "Run anyway".
- **Linux** needs no mark, but USB needs rights. Run the USB commands as root (`sudo`), or add a
  udev rule so your user may open the boxes. The rule is the file `packaging/linux/99-skyctl-imager.rules` of the
  repository (the same two lines as below). Put it in `/etc/udev/rules.d/99-skyctl-imager.rules`,
  then run `sudo udevadm control --reload && sudo udevadm trigger`:

  ```
  SUBSYSTEM=="usb", ATTR{idVendor}=="2207", ATTR{idProduct}=="350a", MODE="0660", TAG+="uaccess"
  SUBSYSTEM=="usb", ATTR{idVendor}=="0a5c", ATTR{idProduct}=="2711", MODE="0660", TAG+="uaccess"
  ```

  The first line is the RK3568 ASIAIR Plus in download mode, the second the CM4 ASIAIR Plus when
  its rpiboot pads are shorted. Writing a whole disk (the CM4, a Raspberry Pi's SD card) needs
  administrator rights anyway: see `--elevate` below.

**Windows today.** The RK3568 box is written over USB (the device needs WinUSB bound to it, for example with Zadig). Whole-disk work (`disks`, `backup`,
`flash` and `restore` for the CM4 and for a Raspberry Pi's SD card) answers `unsupported` on
Windows: raw disk access is not written. Use Linux or macOS for those.

## 3. The flow

Boxes: `skyctl-imager boxes` lists them. `--box` picks one: `asiair-plus-cm4` (the default), `raspberry-pi`.
`asiair-plus-rk3568` is hidden until a unit has been tested; `SKYCTL_IMAGER_EXPERT_BOXES=1` brings it back (and makes it the default again), for testers only.

### Once: a library, and a system to write

```sh
skyctl-imager library init ~/SkyCtlLibrary        # a folder for backups and what was written (not a FAT32 drive)
export SKYCTL_IMAGER_LIBRARY=~/SkyCtlLibrary      # or add --library <folder> to each command

skyctl-imager --box asiair-plus-cm4 releases      # the published systems for a box
skyctl-imager --box asiair-plus-cm4 download nightbase/<tag>   # as `releases` lists it; checks the SHA-256
skyctl-imager verify <the downloaded bundle>      # check it again, no box needed
```

An empty list from `releases` is normal before the first release. A downloaded bundle goes to
`Documents/SkyCtl Imager/Releases` unless you pass `--dir`.

### ASIAIR Plus, RK3568 (flash only, no way back)

**SkyCtl Imager makes no backup of this box and cannot put the factory system back. Without a
backup there is no way back to the factory system.** A backup you made yourself can be imported
into the library (`library import`) and is checked, but without one there is no way back. The
picture partition is erased as well.

```sh
skyctl-imager identify --library ~/SkyCtlLibrary --real-usb      # reset button + USB-C: what box is this?
skyctl-imager plan <bundle> --real-usb                           # dry run, writes nothing
skyctl-imager flash <bundle> --real-usb --i-understand-no-way-back
```

`flash` keeps a fingerprint of the box's start-up area first (not a backup). Keep it, and a copy
off this computer: `rescue` needs it if a write ever leaves the box in Maskrom. If a write fails
half way, the reset button still brings the box to download mode: run the same `flash` again.

### ASIAIR Plus, CM4 (whole disk, backup first)

Open the case once and short the two nRPIBOOT pads; USB-C from the module to this computer.

```sh
skyctl-imager --box asiair-plus-cm4 boot-files                 # Raspberry Pi's boot files, checked
skyctl-imager --box asiair-plus-cm4 identify --real-usb --elevate
skyctl-imager --box asiair-plus-cm4 flash <bundle> --real-usb --real-disks --elevate \
    --backup-to ~/SkyCtlBackups --i-understand-disk-erased
```

The backup is required before the first flash and is read back and checked. It is the only way
back to the factory system. Check what you kept: `skyctl-imager library check`. To go back:

```sh
skyctl-imager --box asiair-plus-cm4 restore --stock --board <key> --library ~/SkyCtlLibrary \
    --real-usb --real-disks --elevate --i-understand-disk-erased     # key: `library list`
skyctl-imager --box asiair-plus-cm4 restore <backup folder> --real-usb --real-disks --elevate \
    --i-understand-disk-erased                                       # or name a backup folder
```

### Raspberry Pi 4 / 5 (an SD card or USB drive): a backup of the card is your choice

Nothing is backed up unless you ask. Two ways, both optional:

```sh
skyctl-imager --box raspberry-pi flash <bundle> --real-disks --elevate --disk /dev/diskN \
    --backup-to ~/SkyCtlCardBackups --i-understand-disk-erased                 # into a folder
skyctl-imager --library ~/SkyCtlLibrary --box raspberry-pi flash <bundle> --real-disks --elevate \
    --disk /dev/diskN --backup-card --i-understand-disk-erased                 # into the library
```

The card is read once, in the same run and before anything is written, into a compressed copy
(about the size of what is on the card), read back and checked. A card with no partitions is not backed
up. If the copy does not fit (`backup_no_space`) or cannot be read (`card_backup_failed`) the run stops with
the card untouched: run it again without the backup flag to write without one. In the library it is kept
under its own entry (`library list`, key `card:...`, kind `card`). To put it back:

```sh
skyctl-imager --box raspberry-pi restore <backup folder> --real-disks --elevate --disk /dev/diskN \
    --i-understand-disk-erased       # the folder is in `<library>/boards/card-.../backups/`, or the one you gave
```

### ToupTek StellaVita, original model (a CM4; not verified on hardware)

The same steps as the CM4 ASIAIR with `--box touptek-stellavita-cm4` (the guide:
`docs/guide-stellavita.md`). The factory backup is read first and the write is refused (`wrong_box`)
unless it shows a StellaVita; a stock ASIAIR backup is refused the same way for this box. The expert
override is `--i-accept-the-wrong-box-image-may-leave-the-usb-hub-dead` with `--confirm-unexpected <id>`.

### Raspberry Pi 4 or 5 (an SD card in a USB reader)

```sh
skyctl-imager --box raspberry-pi disks --real-disks              # says why each disk is or is not eligible
skyctl-imager --box raspberry-pi flash <bundle> --real-disks --elevate \
    --disk <id exactly as `disks` printed it> --i-understand-disk-erased
skyctl-imager --box raspberry-pi verify <bundle> --disk <id> --real-disks --elevate   # check the card later
```

There is no default disk: no `--disk`, no write. The system disk and internal disks are never
offered.

## 4. Administrator rights: `--elevate`

Opening a disk needs them. `--elevate` asks once per run: on macOS with the system's
authorization prompt, on Linux with `pkexec`. The events keep printing in your terminal. Without
it, run the command with `sudo` yourself.

## 5. For scripts: `--json`

`--json` prints one JSON object per line: `info`, `warning`, `prompt` (something you must do now),
`ack_required`, `plan`, `progress`, then exactly one last `result` or `error`. An error has a
stable `code`, a `message` and often a `next` and a `next_code`. Exit codes: 0 done, 1 failed,
2 not acknowledged or settings wrong, 3 no box found (or the box is in the wrong mode).

To test a command line without running it, add the hidden `--check-args`: it exits 0 when the
program accepts the arguments and does nothing else.

## 6. Try it without a box

`--sim loader` plays a simulated RK3568 box and `--sim-disks <spec.json>` simulated disks; nothing
real is touched, and without `--real-usb` and `--real-disks` nothing ever is.

# Reference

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
skyctl-imager rescue-loader              download Rockchip's pinned loader for `rescue` and check its SHA-256
skyctl-imager rescue --fingerprint <folder> --i-understand-rescue
                                         a box ALREADY in Maskrom: load the loader into RAM, write back this unit's own start
                                         from its fingerprint, read it back, reset (see [Rescue](#rescue-a-box-whose-emmc-start-is-corrupted-maskrom))
skyctl-imager backup | restore           not offered for the RK3568 (flash only); see [whole-disk-boxes.md](whole-disk-boxes.md)
skyctl-imager disks [--rpiboot]          whole-disk boxes: the disks of this computer, and why each is or is not eligible
skyctl-imager releases [--local] [--dir DIR]
                                         the published systems for a box, marking those already downloaded (`--local`: only those, no network)
skyctl-imager download <system>/<tag> [--dir DIR]
                                         download a release, checked against its SHA-256; an interrupted download continues, a copy already there is reused
skyctl-imager install-usb-driver         Windows: run Raspberry Pi's USB driver installer for the CM4 (the bundled copy, else downloaded; SHA-256 checked)
skyctl-imager boot-files [--dir DIR]     the CM4: download Raspberry Pi's pinned boot files and check their SHA-256
skyctl-imager backup-info <folder>       read a backup: layout, the checks that it looks like the stock system, the firmware found (no content)
skyctl-imager hash-password              hash a password (read from stdin) for the seed: SHA-512 crypt, never a plain password in a seed
```

How it all works, from the ROM's USB boot to the first boot, and what is binary and what is open: [docs/architecture.md](architecture.md).

Global flags: `--json`, `--box <id>` (default `asiair-plus-cm4`, or `asiair-plus-rk3568` with `SKYCTL_IMAGER_EXPERT_BOXES=1`; `asiair-plus-cm4` and
`raspberry-pi` are the whole-disk boxes), `--wait <seconds>` for the box to appear (default 120;
`detect` does not wait), `--sim <scenario>`, `--real-usb`, and for whole disks `--sim-disks
<spec.json>`, `--real-disks` and `--boot-files <dir>`.
`flash` also takes `--settings <file>` (a bundle that wants the person's settings),
`--dry-run`, `--no-reset` and `--out <dir>`.
The settings file (`settings.json`, kept private, like the hotspot's) can carry the home Wi-Fi network the box joins at
its first start: `"home_wifi_name"` and `"home_wifi_password"` (both or neither; WPA2/WPA3 personal, 8 to 63 characters
or 64 hex; `"country"` is then required). Exactly one home network: a box knows one home network plus its hotspot, never a list (owner's decision 2027-01-02), so there is no flag or key for a second one. Like everything the Imager sends, it is a starting value applied once at first boot: SkyCtl's Settings can change it later and take over. The password is in the file only, never on a command line. An image whose
manifest does not list `wifi_networks` cannot take it: a `home_wifi_unsupported` warning says so and the network is left out.

### The JSON event stream

With `--json` every line on stdout is one object with an `event` field: `info`, `warning`,
`prompt` (something the person must do now, with a `code` such as `enter_loader_mode`),
`ack_required` (the flag and the three acknowledgements), `plan`, `progress`, then exactly one
last event: `result` (with `command`) or `error` (with a stable `code`, a `message` and often a
`next`). Exit codes: 0 done, 1 failed, 2 not acknowledged or settings wrong, 3 no box (or a box that is or is not in Maskrom when it should be).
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
  The manifest's Ed25519 signature is checked against the public keys built into the Imager (`signing_keys.rs`), and a release without a valid signature is refused; a bundle you built yourself needs `--allow-unsigned-local` (docs/signing.md).
- **Vendor firmware is per unit** ([docs/firmware-policy.md](firmware-policy.md)): a firmware file taken from a unit's factory system, or from a SkyCtl OS already installed on that unit's disk (read before anything is written, and kept in the library), is used only on that unit, never borrowed from another board or from a shared folder, and never shipped. Only a file you supply yourself with `--firmware-file` goes to another unit, on your own responsibility.
- **Maskrom** is used by `rescue` and by nothing else; see below.

## Rescue: a box whose eMMC start is corrupted (Maskrom)

If a write went wrong (or the eMMC went bad) and the box no longer enters download mode with the
reset button, the RK3568's mask ROM still answers on USB: **Maskrom**, the SoC's documented
recovery mode. `rescue` brings the box back to the point where the reset button works again.

**When it applies.** Only to a box that is **already in Maskrom** (USB `2207:350a`, bcdUSB bit 0
clear; `detect` says `maskrom`). `rescue` never puts a box there: forcing Maskrom on this box needs
the case opened and the eMMC's lines shorted, which you do by hand. With nothing on USB `rescue`
prints the steps as a `prompt` event (`enter_maskrom`; the wording is a placeholder, photos come
later) and waits; a box in download mode is refused (`not_maskrom`, nothing to rescue). `flash` and
every other command never use it.

**What it needs.** **This unit's own fingerprint** (`--fingerprint <folder>`): the first 32 MiB
saved before its first flash. Rescue checks its SHA-256, that its manifest marks the loader area
(sectors 0 to 0x3FFF), `uboot` (p1) and `misc` (p2) complete and exactly where the box definition
puts them, and that its partition table parses and matches the definition's fixed layout. No
fingerprint, or a partial one: it stops with `zwo_needed` and writes nothing: we know of no other way to repair it
(nothing else holds the start of this unit). A damaged one: `fingerprint_bad`. A fingerprint from
the simulator is never used on a real box. Also Rockchip's loader (`rescue-loader` downloads it).
It needs `--i-understand-rescue` (or typing `I understand` in a terminal).

**Steps.** (1) Load Rockchip's pinned loader (`rk356x_spl_loader_v1.23.114.bin`, its DDR set-up
and USB plug, areas 0x471 and 0x472, as Rockchip's own tool does) into RAM: nothing is written to
the eMMC. (2) Wait for the box to come back in Loader mode and check the unit: the eMMC has the
fingerprint's size, and **if its partition table is readable it must be the fingerprint's**
(otherwise `wrong_unit`, nothing written; an unreadable table is taken as part of the damage).
(3) Write back **only** `uboot`, `misc` and then the loader area (with the partition table), from
the fingerprint's own bytes. (4) Read each region back and compare, and read the partition table
again (`verify` on a difference; the box is not reset). (5) Reset. Then take the short off, close
the case, put the box in download mode with the reset button and use `flash`.

**What can go wrong.** A pulled cable or power cut during the writes leaves the box in Maskrom
(the mask ROM cannot be damaged): run the same `rescue` again, the writes are the same every
time. A loader that does not start leaves the box as it was (`usb`, nothing written).

**Safety in code.** The write permit for sectors below the write floor is made in
`crates/imager-core/src/rescue.rs` and nowhere else on the RK3568's path; it writes only the three
regions of a verified fingerprint (no raw sector number, no file, no other partition) and refuses
anything at or above sector 0x8000. The normal guard is unchanged, and a test (`tests/rescue.rs`,
`the_normal_write_path_cannot_reach_rescue`) fails if `flash`, the guard or any other module
mentions rescue or makes such a permit. A real box only ever gets the pinned loader (a file
that does not match its SHA-256, or the simulator's stand-in, is refused). **Never run against a
real box by its authors.**
