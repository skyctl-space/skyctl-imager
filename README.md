# skyctl-imager

Back up, install and restore astronomy boxes: SkyCtl Imager.

SkyCtl Imager is a disk-imaging tool in the spirit of Raspberry Pi Imager: it
backs up, installs and restores the system on the internal storage of a small
astronomy computer you own, over a USB-C cable, through the box's own
download ("Loader") mode, entered with its reset button. The case stays closed.
The first box is the ZWO ASIAIR Plus built on a Rockchip RK3568. The systems it
installs are Base Linux (Nightbase), a plain Debian for the box, and SkyCtl on
top of it; your own backup always puts the box's own software back.

> **Early version, simulated box only.** Every screen and step runs against a
> simulated box. The real USB back end is written but has **never been run
> against a real box**; it is off unless you build it in and switch it on (see
> below). Nothing is published to install yet.

## Safety rules, enforced in code

- **Write floor and allow-list** (`crates/imager-core/src/guard.rs`): only the
  partitions `boot` (p3), `rootfs` (p7), `swap` (p8) and `asiair` (p5) are ever
  written, by name, never below the start of `boot` (sector 0x8000), never
  outside the partition, never past the disk. The GPT, the loader area, `uboot`
  and `misc` are read-only to the app, so the reset button keeps working
  whatever happens. A write can only be sent with a permit the guard alone makes.
- **Backup first**: nothing is written without a backup of this very unit (its
  identity is a hash of its GPT disk GUID and size, never shown or sent). Each
  part is copied, read from the box again and compared (SHA-256), and checked on
  disk; before any write the whole backup is hashed again.
- **Images are checked**: a bundle (`manifest.json` plus `boot.img` and
  `rootfs.img`, optionally zstd) must match every SHA-256 before the first write;
  it may only fill the kernel and system partitions; a bare `.img` is refused.
  There is no signing key yet, so nothing is signature-checked.
- **Maskrom** is never used: if a box answers in it, the app stops.
- Never a step that opens the box. No network access to the box's own software.

## Running

```sh
cargo run -p skyctl-imager                      # the desktop app, simulated box
cargo run -p skyctl-imager-preview -- 8790      # the same screens in a browser, simulated box
```

The simulated box plays the person's part by itself (plugs into download mode
when asked, power-cycles when asked); the yellow panel at the bottom left
plugs, unplugs, sends it to Maskrom, pulls the cable mid-write, or makes its
loader refuse reads past 32 MB like the real one. Backups of the simulated box
go to `Documents/SkyCtl Imager/Simulated backups`, apart from real ones.
`SKYCTL_IMAGER_HOME=<folder>` puts every folder the app writes under one folder.

### The real USB back end (untested on hardware)

```sh
cargo run -p skyctl-imager --features rockusb -- --real-usb   # or SKYCTL_IMAGER_USB=rockusb
```

It uses the [`rockusb`](https://crates.io/crates/rockusb) crate (Collabora,
MIT/Apache-2.0) on `nusb`: flash info, read, write (through the guard), reset.
It never sends a loader download, an erase or a reset to Maskrom. Linux needs
a udev rule for `2207:350a` (or root); Windows needs WinUSB bound to the device
(Zadig), which the app cannot install yet.

**Known limit:** the RK3568's stock loader serves reads only below sector
0x10000 (32 MiB) and answers past it with `0xCC` filler. The app detects that
and stops the backup with nothing kept, so with the stock loader a full backup
over USB is not possible, and without a backup the app installs nothing.

## Layout

| Path | What |
|---|---|
| `crates/imager-core` | box definitions (`boxes/boxes.json`, data), GPT, write guard, backup, bundles, seed, install, restore, FAT32 and swap formatting, the simulated box, the real back end (`--features rockusb`), the walkthrough state machine (`flow.rs`) |
| `crates/imager-preview` | the screens over HTTP on 127.0.0.1 for the browser tests |
| `app` | the Tauri desktop app (Linux, macOS, Windows) |
| `ui` | the window's page (plain JavaScript, no `innerHTML`), from the approved mockups in `docs/mockups` |
| `e2e` | Playwright tests against the preview server |

## Tests

```sh
cargo test                                     # safety rules and the whole walkthrough on the simulated box
cargo build -p skyctl-imager-preview && npm ci && npx playwright test   # the screens in Chromium
```

## If the box shows up in Maskrom

SkyCtl Imager's steps never write the start-up area, U-Boot or the boot
flags, so they cannot put a box into Maskrom. If a box answers in Maskrom
anyway, the app stops: bringing it back needs the case opened, which this app
never asks for. Unplug it and open an issue with the saved log.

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
