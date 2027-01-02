# CLI quick guide

For people who download the command line alone: no window, one program, `skyctl-imager`.
Everything the window does is a command here, with readable output by default and `--json` for
scripts. [cli-reference.md](cli-reference.md) has the full reference; this page is the short path.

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
