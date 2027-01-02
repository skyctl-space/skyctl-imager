# skyctl-imager

Write SkyCtl, or the plain base, onto an astronomy box: SkyCtl Imager.

**CLI only? Read the [quick guide](docs/cli-quick-guide.md).**

## Which download?

**Intel Macs are not supported:** SkyCtl Imager is built and tested for Apple silicon Macs only.

Every [release](https://github.com/skyctl-space/skyctl-imager/releases) (betas and release candidates too) names each file `SkyCtl-Imager-<version>-<System>-<Kind>`. **You want the window app unless you know you want the command line.** The Mac builds are signed with a Developer ID and notarized by Apple: open the .dmg, drag the app to Applications and open it (macOS checks it with Apple the first time, so be online). The Windows builds are **unsigned** (SmartScreen: "More info", then "Run anyway"). Downloaded a Mac window app before 1.0.0-rc1 (beta.5 included)? Right-click, Open once.

| Your computer | Window app (double-click) | Command line only |
|---|---|---|
| Windows 10 or 11 | `...-Windows-Installer.exe` (or `...-Windows-Portable.zip`, no install) | `...-Windows-CommandLine.zip` |
| Mac (Apple silicon) | `...-macOS-App.dmg` | `...-macOS-CommandLine-AppleSilicon.tar.gz` |
| Linux x86-64, Debian or Ubuntu | `...-Linux-App-amd64.deb` (installs the udev rule) | `...-Linux-CommandLine-x86_64.tar.gz` |
| Linux x86-64, any | `...-Linux-App-x86_64.AppImage` (install the udev rule by hand: `packaging/linux`) | same |
| Linux arm64 (a Raspberry Pi) | not built | `...-Linux-CommandLine-arm64.tar.gz` |

The Windows installer also carries Raspberry Pi's own USB driver installer, for the CM4 (ASIAIR Plus, case-open kind); see [docs/windows.md](docs/windows.md) and [NOTICE.md](NOTICE.md).

## What has run on real hardware

Said plainly, so nobody trusts more than was tried (2027-01-01).

| | Result |
|---|---|
| Windows 10 installer (`...-Windows-Installer.exe`, beta.2) | **Ran and installed** (owner's own PC). |
| CM4 (ASIAIR Plus, case open) seen by Windows, pads shorted | Windows listed "BCM2711 Boot" under Other devices with Code 28 (no driver). Beta.2's window kept "Listening" and never offered the driver step: **a bug, fixed in beta.3** (the driver step is now shown within seconds; a faked device list is in the tests). |
| CM4 with WinUSB bound **by hand** (Device Manager, Update driver, Let me pick, Universal Serial Bus devices, WinUSB Device) | **Worked** on Windows 10: the module was detected as BCM2711 Boot and the window found it. |
| Raspberry Pi's driver installer (`rpiboot_setup.exe`) binding the driver | **Did not bind it** on that first Windows 10 try (why is not known: it may have run without the box connected). Beta.3 insists on the box being connected, checks afterwards that WinUSB is bound, and shows the by-hand steps if not. |
| The CM4 written from the window (beta.3, Windows 10) | **Worked twice** (2027-01-01): the driver step, the administrator (UAC) prompt, the write, and the first boot of SkyCtl OS beta.6. The Wi-Fi country chosen by hand (the second time) arrived. Found and fixed in beta.4: the country guessed from the language, the USB 3 firmware left behind, the box name changed, the hotspot not started (that one in SkyCtl). |
| The CM4 backed up from the window | Not checked. |
| macOS app (beta.3) | **Opened** on a Mac. Writing a Raspberry Pi SD card failed with a wrong Full Disk Access message: fixed in beta.4, not yet tried again. |
| Linux `.deb` and AppImage, the udev rule | Not yet tried on a real machine. |

SkyCtl Imager is a disk-imaging tool in the spirit of Raspberry Pi Imager. It is a **command
line first** (one Rust program, `skyctl-imager`): every step is a subcommand, with readable
output by default and `--json` for a stream of events. A window will come later as a thin
wrapper that runs the command line and draws its events.

> **The RK3568 ASIAIR Plus is hidden for now.** It has never been tried on a real unit, so the
> command line (`boxes`, `releases`, every `--box`) and the window do not offer it, and a command
> that names it is refused ("not offered yet"). The code, the simulator and the tests stay. Testers
> and developers can switch it back on with the environment variable `SKYCTL_IMAGER_EXPERT_BOXES=1`
> (then it is also the default `--box` again). A released Imager never sets it.

Four boxes can be written (the first only with that switch, see above):

- the **ZWO ASIAIR Plus built on a Rockchip RK3568**: over a USB-C cable through the box's own
  download ("Loader") mode, entered with the reset button; the case stays closed; **flash only**
  (below);
- the **ZWO ASIAIR Plus built on a Raspberry Pi CM4**: the case is opened **once** to short the
  two nRPIBOOT pads; this tool's own Rust rpiboot makes the module's eMMC appear as a USB disk,
  and the whole disk is written after a **required full backup** of it (below);
- the **ToupTek StellaVita** (original model, a Raspberry Pi CM4): the same way as the CM4 ASIAIR,
  **not tried on a real unit** (marked so in `boxes` and in the window; in 1.0 only if a real unit is tested); because both look the same to rpiboot, the factory backup is read
  and the write is refused unless it shows which box it is (`docs/guide-stellavita.md`);
- a **plain Raspberry Pi 4 / 5**: an SD card or USB drive of **at least 32 GB** you plug into this computer, written
  as a whole disk and read back (a smaller one is refused: the system needs 12 GB and your data the rest).

The systems it writes are Base Linux (Nightbase), a plain Debian for the box, and SkyCtl on top
of it.

> **Early version, simulated boxes and simulated disks only.** Everything runs against a
> simulated box or file-backed simulated disks. The real USB back ends (Rockchip Loader mode,
> rpiboot) and the real disk access (Linux, macOS) are written but have **never been run against
> a real box or a real disk**; they are off unless you build them in and ask for them (see
> below). Nothing is published to write yet.

## The RK3568 ASIAIR Plus is flash only: read this before you use it on a real box

**There is no backup and no way back to the factory system with this tool.** SkyCtl Imager makes no backup of this box; a backup you made yourself can be imported into the library and is checked; without one there is no way back. Before the first write
the command line makes you accept, in so many words:

1. No backup of the box's own system is made, and this tool cannot put it back.
2. Without a backup there is no way back to the factory system.
3. The picture partition (Data storage) is erased.

`flash` refuses without `--i-understand-no-way-back` (or, in a terminal, typing `I understand`).
Nothing is implied by any other flag.

`flash` never touches anything that needs the case opened, talks to ZWO's update service, or
uses a jailbreak, and it never works with a box in Maskrom mode: it stops. The one exception is
the separate `rescue` command (next section), for a box whose boot chain is already corrupted.

**Take a fingerprint before the first flash, and keep it safe** (`flash` makes one for you before
its first write; `fingerprint` makes one on its own). It is the only thing that can bring a
damaged start of the eMMC back, and only for **that** unit: keep a copy off this computer too.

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
skyctl-imager rescue-loader              download Rockchip's pinned loader for `rescue` and check its SHA-256
skyctl-imager rescue --fingerprint <folder> --i-understand-rescue
                                         a box ALREADY in Maskrom: load the loader into RAM, write back this unit's own start
                                         from its fingerprint, read it back, reset (see "Rescue" below)
skyctl-imager backup | restore           not offered for the RK3568 (flash only); see "Whole-disk boxes" below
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

How it all works, from the ROM's USB boot to the first boot, and what is binary and what is open: [docs/architecture.md](docs/architecture.md).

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
- **Vendor firmware is per unit** ([docs/firmware-policy.md](docs/firmware-policy.md)): a firmware file taken from a unit's factory system, or from a SkyCtl OS already installed on that unit's disk (read before anything is written, and kept in the library), is used only on that unit, never borrowed from another board or from a shared folder, and never shipped. Only a file you supply yourself with `--firmware-file` goes to another unit, on your own responsibility.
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

## Running

```sh
cargo run -p skyctl-imager-cli -- --sim loader info
cargo run -p skyctl-imager-cli -- --json --sim loader plan ./bundle
cargo run -p skyctl-imager-cli -- --sim loader --sim-disk /tmp/box.disk flash ./bundle --i-understand-no-way-back
```

`--sim` takes `loader` (plugged in), `late` (appears after 300 ms, to see the prompt),
`maskrom`, `maskrom-corrupt` (the boot chain is gone; for `rescue`), `maskrom-stuck` (the loader does not start) or `none`. `--sim-disk FILE` keeps the simulated disk between runs;
`--sim-fail-write-after BYTES` pulls the simulated cable. Fingerprints go to
`Documents/SkyCtl Imager`; `SKYCTL_IMAGER_HOME=<folder>` moves them.

### The real USB back end (untested on hardware)

```sh
cargo run -p skyctl-imager-cli --features rockusb -- --real-usb info
```

It uses the [`rockusb`](https://crates.io/crates/rockusb) crate (Collabora, MIT/Apache-2.0) on
`nusb`: flash info, read, write (through the guard), reset. It never sends an erase or a reset to
Maskrom; the one loader download is `rescue`'s (Maskrom areas 0x471 and 0x472). Linux needs a udev rule for `2207:350a` (`packaging/linux/99-skyctl-imager.rules`, or root); Windows needs
WinUSB bound to the device (Zadig). The RK3568's stock loader serves reads only below sector
0x10000 (32 MiB) and answers past it with `0xCC` filler: that is why the fingerprint stops there,
and why the read-back after a write covers only what lies below it.

## Layout

| Path | What |
|---|---|
| `crates/imager-core` | `rescue.rs` and `loader.rs` (the Maskrom rescue and Rockchip's pinned loader), box definitions (`boxes/boxes.json`, data), GPT, the write guard, the unit fingerprint, bundles, the seed, flashing, the simulated box, the real Rockchip back end (`--features rockusb`), the transport seam (`backend.rs`); the whole-disk path: `hostdisk*.rs` (the disks of this computer), `diskguard.rs` (the rules and the only writer), `diskbundle.rs` (Nightbase's manifest), `wholedisk.rs` (backup, flash, restore), `rpiboot.rs` + `rpiboot_usb.rs` (`--features rpiboot`), `bootfiles.rs` (pinned boot files), `simdisk.rs` (file-backed fake disks) |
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
the manifest says. The manifest's Ed25519 signature is checked too (docs/signing.md): Nightbase and SkyCtl OS releases from the first signed beta on are signed with the owner's key, and an unsigned or wrongly signed release (every release before signing, beta.4 and older) is refused; choose a newer one.

```
skyctl-imager --box raspberry-pi disks --real-disks
skyctl-imager --box raspberry-pi flash ./bundle --disk /dev/diskN --i-understand-disk-erased [--settings s.json]
skyctl-imager --box raspberry-pi flash ./bundle --disk /dev/diskN --i-understand-disk-erased --backup-to <dir>          # optional: copy the card into <dir> first
skyctl-imager --library <lib> --box raspberry-pi flash ./bundle --disk /dev/diskN --i-understand-disk-erased --backup-card   # optional: copy it into the library first
skyctl-imager --box raspberry-pi restore <backup folder> --disk /dev/diskN --i-understand-disk-erased                  # put a card's backup back

skyctl-imager --box asiair-plus-cm4 boot-files
skyctl-imager --box asiair-plus-cm4 disks --rpiboot --real-usb
skyctl-imager --box asiair-plus-cm4 backup --real-usb [--out DIR]
skyctl-imager --box asiair-plus-cm4 flash ./bundle --real-usb --backup <folder> --i-understand-disk-erased
skyctl-imager --box asiair-plus-cm4 flash ./bundle --real-usb --backup-to <dir> --i-understand-disk-erased   # both in one run
skyctl-imager --box asiair-plus-cm4 flash ./bundle --real-usb --backup-to <dir> --firmware-from <stock backup folder> --i-understand-disk-erased   # a later flash of the same module: the USB 3 firmware comes from this unit's own stock backup (another unit's is refused)
skyctl-imager --box asiair-plus-cm4 flash ./bundle --real-usb --backup-to <dir> --firmware-file <file> --i-understand-disk-erased   # a firmware file you supply yourself and have the right to use, on any unit (see docs/firmware-policy.md)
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
**flashing the same module again needs a new backup**, and `restore` is the way back to the factory system.
One exception, so that a write that failed halfway is not a trap: before its first write, `flash` records in the state folder
(`SKYCTL_IMAGER_STATE`, else the system's per-user state folder; file `disk-writes.json`) "this run writes a disk whose identity
becomes X over the stock backup B". A later `flash --backup B` on a disk whose identity is exactly X accepts B as the proof for
that unit, and says so (`proof_by_record`). Any other unit, or a disk with no such record, is refused as before.

**Checking a disk later** (`verify <bundle> --disk <id> [--settings <file>]`): reads the disk back and compares it with the
bundle and the seed, exactly as the flash's read-back does, then ejects it. It writes nothing and needs no backup and no erase
flag. (The seed's password hash and firmware are taken from the disk's own seed, because a plain password is salted at random.)
If a flash fails after the last byte was written (for example the final flush), the error is `written_not_checked` with
`next_code` `eject_then_boot_or_verify`: eject and boot it, or run `verify`.

**Known fault, fixed: a password set by an older Imager never worked.** The hash was written with a 22-character salt, but the
system's crypt (glibc, libxcrypt, OpenSSL) uses 16 at most and returns a different string, so login and `sudo` refused the right
password. The hash is now `$6$<16 salt characters>$<hash>`, checked against known answers from OpenSSL, and the Imager refuses
any `$5$` or `$6$` hash with a longer salt. A box written before this fix needs its seed written again (flash it again, or run
`verify` after rewriting the seed); the old password cannot be made to work.

**Flushing**: a raw disk is not a file. macOS refuses `F_FULLFSYNC` on `/dev/rdiskN` (ENOTTY), so a device is flushed with
`fsync`, then `F_FULLFSYNC`, then `ioctl(DKIOCSYNCHRONIZE)` on macOS (`ioctl(BLKFLSBUF)` after `fsync` on Linux, `FlushFileBuffers`
on Windows); a step the device does not support is skipped, any other error fails, and at least one step must work.

**Which disk** (`diskguard.rs`; `disks` says, for each disk, which rule it breaks):

- never the system or boot disk, never a disk with a volume mounted at a system location
  (`/`, `/boot`, `/usr`, `/home`, `/System`, `C:\`, swap), never an internal disk, with one
  exception (owner's decision, 2027-01-02): this computer's own SD card slot, offered as
  "this computer's SD card slot" when it is on the SD bus with removable media and is not the
  system disk (a Mac: internal, removable, protocol "Secure Digital"; Linux: an `mmcblk` whose
  `/sys/block/<name>/device/type` is `SD`, so soldered eMMC and a Raspberry Pi's own boot card
  stay refused; Windows: an SD or MMC bus with removable media);
- an allowed bus (USB or SD; any SATA/NVMe disk is refused), reported removable or external,
  not read only;
- size within the box's bounds (CM4 28 to 34 GB; a Raspberry Pi card or drive at least 32 GB, up to 2.2 TB: the limit is 30 GB so that a real "32 GB" card, about 29.7 GiB or 31.9 GB, is accepted, and a 16 GB one is refused with "this card or drive holds only 15.9 GB: it must be at least 32 GB") and large enough for the image;
- the CM4: the model string must contain `RPi-MSD` (the gadget) **and** the disk must not have been
  there before the rpiboot step of this very run; two candidates are refused unless `--disk` names one;
- `--disk <id>` must equal the id `disks` printed, character for character, and **there is no
  default**: no `--disk`, no write (only the CM4's run may leave it out, when exactly one module appeared);
- at write time the disk is listed again and must be the same one (id, size, model, serial) and
  still pass every rule; only then its volumes are unmounted and it is opened. A write can only be
  sent through a permit that only this guard makes.

Linux uses `lsblk` and `umount`, macOS `diskutil` (the raw device is `/dev/rdiskN`); Windows
uses `\\.\PhysicalDriveN` (`--disk` takes exactly that id): a disk is offered only on the USB or SD bus,
never the one that holds the running Windows (if that cannot be found out, no disk is listed); every volume
on it is locked and dismounted (never forced) before it is opened unbuffered, and a volume in use stops the
run with nothing written. It needs administrator rights. Whole-disk acknowledgement:
`--i-understand-disk-erased` (or typing `I understand`); the CM4 also asks you to keep the backup.

**Windows:** see [docs/windows.md](docs/windows.md) (the installer, administrator rights, the Raspberry Pi card path, and the USB driver the CM4 needs).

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
