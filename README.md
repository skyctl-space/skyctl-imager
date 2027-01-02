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
output by default and `--json` for a stream of events. The window app is a thin wrapper that runs the command line and draws its events.

> **The RK3568 ASIAIR Plus is hidden for now.** It has never been tried on a real unit, so the
> command line (`boxes`, `releases`, every `--box`) and the window do not offer it, and a command
> that names it is refused ("not offered yet"). The code, the simulator and the tests stay. Testers
> and developers can switch it back on with the environment variable `SKYCTL_IMAGER_EXPERT_BOXES=1`
> (then it is also the default `--box` again). A released Imager never sets it.

Four boxes can be written (the first only with that switch, see above):

- the **ZWO ASIAIR Plus built on a Rockchip RK3568**: over a USB-C cable through the box's own
  download ("Loader") mode, entered with the reset button; the case stays closed; **flash only**
  (see the next section);
- the **ZWO ASIAIR Plus built on a Raspberry Pi CM4**: the case is opened **once** to short the
  two nRPIBOOT pads; this tool's own Rust rpiboot makes the module's eMMC appear as a USB disk,
  and the whole disk is written after a **required full backup** of it ([docs/whole-disk-boxes.md](docs/whole-disk-boxes.md));
- the **ToupTek StellaVita** (original model, a Raspberry Pi CM4): the same way as the CM4 ASIAIR,
  **not tried on a real unit** (marked so in `boxes` and in the window; in 1.0 only if a real unit is tested); because both look the same to rpiboot, the factory backup is read
  and the write is refused unless it shows which box it is (`docs/guide-stellavita.md`);
- a **plain Raspberry Pi 4 / 5**: an SD card or USB drive you plug into this computer, written
  as a whole disk and read back.

The systems it writes are Base Linux (Nightbase), a plain Debian for the box, and SkyCtl on top
of it.

> **Early version.** What has run on a real box or disk is the table above; everything else has
> only run against simulated boxes and simulated disks. The real Rockchip USB back end is built in
> only with `--features rockusb` and has never been run on a real RK3568.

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
the separate `rescue` command ([docs/cli-reference.md](docs/cli-reference.md#rescue-a-box-whose-emmc-start-is-corrupted-maskrom)), for a box whose boot chain is already corrupted.

**Take a fingerprint before the first flash, and keep it safe** (`flash` makes one for you before
its first write; `fingerprint` makes one on its own). It is the only thing that can bring a
damaged start of the eMMC back, and only for **that** unit: keep a copy off this computer too.

What the tool does keep is a **unit fingerprint and partial copy**: the first 32 MiB that the
download mode serves (the partition table, the loader area, `uboot`, `misc`, and as much of
the kernel partition as fits), in one checksummed file on this computer, taken before the first
write. It records which unit this was and what its start looked like, for analysis. **It is not
a backup and cannot put the box's own system back.**

## More

- [docs/cli-reference.md](docs/cli-reference.md): every command, the JSON event stream, the safety rules enforced in code, and the Maskrom rescue.
- [docs/whole-disk-boxes.md](docs/whole-disk-boxes.md): the CM4 ASIAIR Plus and a plain Raspberry Pi.
- [docs/cli-quick-guide.md](docs/cli-quick-guide.md), [docs/windows.md](docs/windows.md), [docs/architecture.md](docs/architecture.md), [docs/firmware-policy.md](docs/firmware-policy.md).
- [SkyCtl](https://skyctl.app) and its [manual](https://skyctl.app/skyctl/manual/), and the [releases](https://github.com/skyctl-space/skyctl-imager/releases).

## Build from source

`cargo build --release`, then `cargo test --workspace`. The simulators, the layout of the code and the tests: [docs/development.md](docs/development.md). Releases and signing (for the maintainer): [docs/releasing.md](docs/releasing.md).

## Contributing

Issues and pull requests are welcome; start with [docs/development.md](docs/development.md). Say what you tested: "simulated box only" is a normal statement. Never commit a recording, a fingerprint or anything private.

## Licence

MIT: see [LICENSE](LICENSE).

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
