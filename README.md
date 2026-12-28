# skyctl-imager

Write SkyCtl, or the plain base, onto an astronomy box: SkyCtl Imager.

SkyCtl Imager is a disk-imaging tool in the spirit of Raspberry Pi Imager. It is a **command
line first** (one Rust program, `skyctl-imager`): every step is a subcommand, with readable
output by default and `--json` for a stream of events. A window will come later as a thin
wrapper that runs the command line and draws its events.

The first box is the ZWO ASIAIR Plus built on a Rockchip RK3568. It is written over a USB-C
cable through the box's own download ("Loader") mode, entered with the reset button; the case
stays closed. The systems it writes are Base Linux (Nightbase), a plain Debian for the box, and
SkyCtl on top of it.

> **Early version, simulated box only.** Everything runs against a simulated box. The real USB
> back end is written but has **never been run against a real box**; it is off unless you build
> it in and ask for it (see below). Nothing is published to write yet.

## Flash only: read this before you use it on a real box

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
skyctl-imager backup | restore           not offered for the RK3568 (flash only); reserved for boxes that can be backed up
```

Global flags: `--json`, `--box <id>` (default `asiair-plus-rk3568`), `--wait <seconds>` for the
box to appear (default 120; `detect` does not wait), `--sim <scenario>` and `--real-usb`.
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
| `crates/imager-core` | box definitions (`boxes/boxes.json`, data), GPT, the write guard, the unit fingerprint, bundles, the seed, flashing, the simulated box, the real back end (`--features rockusb`), the transport seam (`backend.rs`) |
| `crates/imager-cli` | the `skyctl-imager` program and its tests (they run the program against the simulated box) |
| `parked/` | the first version's Tauri window and page, not built; see `parked/README.md` |
| `docs/mockups` | the approved screens, with a note on what no longer applies |

## Tests

```sh
cargo test --workspace   # the safety rules, and every command driven as a program on the simulated box
```

## The seam for the other boxes

Nightbase becomes one repository with two flavours: `rockchip` (partition images through
download mode, this tool's first box) and `rpi` (whole-disk images). The `rpi` flavour has two
boxes: the **ASIAIR Plus CM4** (rpiboot makes the module's eMMC appear as a host disk; a **full
backup is required before the first write**) and a plain **Raspberry Pi 4/5** (an SD card or USB
SSD you plug into the computer). Both are the same case, "write a whole image to a removable host
disk, with strict disk identification and verify-by-read-back", and rpiboot is only the step that
makes the CM4's disk appear. **Neither is implemented.** They are listed in `boxes.json` with
`write_model: whole_disk` and `requires_backup`; `backend.rs` says what they will add (a host-disk
transport, a backup module, a guard for the whole-disk model) and the commands and events stay
as they are. Until then the guard refuses any box that requires a backup, and `backup`/`restore`
answer `unsupported`.

The RK3568's kernel is not decided yet: nothing here assumes which partitions a bundle fills
beyond the allow-list; the bundle's manifest says.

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
