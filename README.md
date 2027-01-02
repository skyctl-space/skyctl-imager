# SkyCtl Imager

SkyCtl Imager puts SkyCtl OS (or the plain Nightbase system) on a Raspberry Pi card, or on a ZWO ASIAIR Plus box's CM4, so the box is ready to use at your telescope.

## What you need

- A Mac (Apple silicon), a Windows 10 or 11 computer, or a Linux computer.
- For a Raspberry Pi 4 or 5: a card of 32 GB or more and a card reader (or a USB drive).
- For an ASIAIR Plus box: the box, its power supply and a USB cable to this computer. The CM4 kind of ASIAIR Plus needs its case opened once: the window tells you.

## Get it

Open the [releases page](https://github.com/skyctl-space/skyctl-imager/releases) and pick the newest entry (betas and release candidates are listed too). Under "Assets", download the window app for your computer:

- **Windows:** `SkyCtl-Imager-<version>-Windows-Installer.exe`. It is not signed, so Windows says "Windows protected your PC": press "More info", then "Run anyway".
- **Mac (Apple silicon):** `SkyCtl-Imager-<version>-macOS-App.dmg`. Open it and drag the app to Applications. Be online the first time you open it: macOS checks it with Apple. Intel Macs are not supported.
- **Linux:** `SkyCtl-Imager-<version>-Linux-App-amd64.deb` (Debian, Ubuntu) or `...-Linux-App-x86_64.AppImage`.

Other files (a portable Windows zip, command-line-only downloads) are explained in [docs/downloads.md](docs/downloads.md).

## Use it

1. Open SkyCtl Imager.
2. Choose your box: a Raspberry Pi, or the ASIAIR Plus.
3. Choose the system to write: SkyCtl OS (ready to use) or Nightbase (the plain base).
4. Give the box a name and, if you want, your home Wi-Fi. The window shows what it will erase: check it is the right card.
5. Press write and wait until it says it is done and has read everything back. Put the card or the box back in place and power it on.
6. The first start takes a few minutes. Then open `http://<name>.local` in a browser on the same network.

This is an early version and only part of it has run on real hardware: see [what was tried](docs/tested-on-hardware.md). The RK3568 ASIAIR Plus has never been tried and is hidden; [read this before using it](docs/boxes.md).

## If something goes wrong

- **The card or drive is not listed:** unplug it and plug it in again, try another reader, and check it is big enough for the image. The computer's own disk is never offered.
- **The box does not answer on the network after the first start:** join its own Wi-Fi hotspot and open `http://10.42.0.1`.
- **Anything else:** in the window press "Save a report"; it is saved in the `Reports` folder inside `SkyCtl Imager` in your Documents folder. Attach it to an [issue](https://github.com/skyctl-space/skyctl-imager/issues).

## More

- SkyCtl: [skyctl.app](https://skyctl.app) and [how to install](https://skyctl.app/install/); the [manual](https://skyctl.app/skyctl/manual/). SkyCtl OS: [skyctl-os](https://github.com/skyctl-space/skyctl-os). The base system: [Nightbase](https://github.com/skyctl-space/nightbase).
- [Which download](docs/downloads.md), [what has run on real hardware](docs/tested-on-hardware.md), [the boxes and the RK3568 warning](docs/boxes.md), [Windows details](docs/windows.md), [the StellaVita](docs/guide-stellavita.md).
- The command line: [quick guide](docs/cli-quick-guide.md), [full reference, safety rules and rescue](docs/cli-reference.md), [whole-disk boxes](docs/whole-disk-boxes.md).
- How it works and how to build it: [architecture](docs/architecture.md), [firmware policy](docs/firmware-policy.md), [development](docs/development.md), [releasing](docs/releasing.md), [signing](docs/signing.md).

## Contributing

Issues and pull requests are welcome; start with [docs/development.md](docs/development.md). Never commit a recording, a fingerprint or anything private.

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
