# Notices

SkyCtl Imager is MIT-licensed (see LICENSE). It depends on open-source crates under their own
licences (see `Cargo.lock`). This file records what else it uses.

## Raspberry Pi USB boot ("rpiboot") and the CM4's boot files

The CM4 path (`crates/imager-core/src/rpiboot.rs`) implements Raspberry Pi's USB boot protocol.
It was learned from the source of **raspberrypi/usbboot**
(<https://github.com/raspberrypi/usbboot>, **Apache-2.0**, Copyright Raspberry Pi Ltd): the
vendor control requests, the boot message, the file-server exchange. **No code was copied**; the
implementation is written from scratch in Rust on `nusb`.

The files the module is sent are **Raspberry Pi's**, not ours, and are **not in this repository**.
`skyctl-imager boot-files` downloads them to the person's computer from a **pinned commit** of
that repository (`7def881b7caade5044528a886d5d7c84b64d9ec3`, 2026-12-11) and checks each file's
SHA-256 against the pin in `crates/imager-core/src/bootfiles.rs` before it is ever used:

| File | From | SHA-256 |
|---|---|---|
| `bootfiles.bin` (`bootcode4.bin`, DDR set-up, firmware for the BCM2711) | `firmware/bootfiles.bin` | `77bb80cbd6b11909c32cf8ca7d890a02052c6681e01e3380dbc48997429c3b06` |
| `boot.img` (the mass-storage gadget: Linux kernel and initramfs) | `mass-storage-gadget64/boot.img` | `e68d4614a0cbdb8404670e350b2ab261f4233dfba5e05e6d7dd691fd33bf254f` |
| `config.txt` | `mass-storage-gadget64/config.txt` | `f74a9db07cd32f418e25754134840b138486e39cda2a4e536042b86c5c67b687` |
| `LICENSE.firmware` | `LICENSE.firmware` | `654f7876fd9e4cc1b93b071baf6da58df1f263f7591948c69e1978e2ee43d367` |

They are under Raspberry Pi's **`LICENSE.firmware`** (downloaded next to them). In short:
redistribution and use in **binary form, without modification**, are allowed provided that the
copyright notice and the disclaimer are reproduced, that the software is used only for developing
for, running or using a Raspberry Pi device, and that Raspberry Pi's name is not used to endorse
derived products. This tool sends the files unmodified to a Raspberry Pi module, from the
person's own computer; it does not bundle or redistribute them. The `boot.img` gadget is built
from Raspberry Pi's buildroot (`raspberrypi/buildroot`, branch `mass-storage-gadget64`), whose
components carry their own licences (Linux: GPL-2.0).

Copyright (c) 2019-2026, Raspberry Pi Ltd. All rights reserved. This project is independent:
Raspberry Pi Ltd does not endorse it.

## Raspberry Pi's Windows USB driver installer (`rpiboot_setup.exe`), bundled in the Windows installer

The Windows installer and the portable folder carry **Raspberry Pi's own `rpiboot_setup.exe`, byte for
byte, unmodified** (release `windows-v1.1` of <https://github.com/raspberrypi/usbboot>, 34,282,704
bytes, SHA-256 `4f700ef27909a543051270153ac238f48dee91736ecfa558b6c94f1184d66c15`, fetched and
checked by `scripts/fetch-rpiboot-driver.sh` at build time; it is not in this repository). SkyCtl
Imager runs it only when the person presses the button, the first time a CM4 needs the driver; Windows
asks the person to accept the driver itself. We install, build and sign no driver of our own. This
project is independent: **Raspberry Pi Ltd does not endorse it.** The command line alone
(`...-Windows-CommandLine.zip`) does not carry the installer: `skyctl-imager install-usb-driver`
downloads it from Raspberry Pi's release and checks the same SHA-256 before running it.

What it is made of, and its licences (the texts are installed next to it, in `drivers\licenses`, and are
in `window/src-tauri/drivers/licenses/`):

| Part | Licence |
|---|---|
| The installer as a whole (`win32/LICENSE.txt` of usbboot) | **GPL-3.0** |
| usbboot / rpiboot, Copyright Raspberry Pi Ltd | Apache-2.0 |
| `wdi-simple.exe`, built on **libwdi** (Pete Batard) | LGPL-3.0 (libwdi's `COPYING-LGPL`) |
| `cygwin1.dll` (Cygwin 3.5.4) | LGPL-3.0-or-later with a linking exception |
| `cygusb-1.0.dll` (libusb 1.0.21, as built by Cygwin's `libusb1.0-1.0.21-1` package) | LGPL-2.1 |
| Raspberry Pi's boot firmware it carries | `LICENSE.firmware`: unmodified redistribution for Raspberry Pi devices, with the notice |

**Where the source is** (GPL-3 section 6(d): offered from the original servers; we have not modified
anything, so there is no source of ours to add). The program and the sources are separate: the
installer does not link with SkyCtl Imager, which only starts it as its own program.

- usbboot, including `win32/install_script.nsi`, at the commit `windows-v1.1` points to:
  <https://github.com/raspberrypi/usbboot/tree/windows-v1.1>, commit `61c482663c9b2a61ee86ba491f131ba4ca90e4ea`.
- The sources of the binaries inside it are **not** in that tree; the exact upstream versions:
  - libwdi: <https://github.com/pbatard/libwdi>. The binary does not say its version; its copyright years (2023) fit
    **v1.5.0** (commit `90278c538a8fb5fd82aab25ae7f5a9887ca468ce`) and **v1.5.1** (`9b23b82a2dd1cbffc16d46c212f92c6bf8c0c602`);
    we could not tell which one.
  - Cygwin 3.5.4: <https://github.com/cygwin/cygwin/tree/cygwin-3.5.4> (commit `0bc1222b78ed4edd6453e86aeb2ba28782c199a3`).
  - libusb 1.0.21: <https://github.com/libusb/libusb/tree/v1.0.21> (commit `09e75e98b4d9ea7909e8837b7a3f00dda4589dc3`);
    Cygwin's own packaging patches are in the Cygwin project's package sources.

If the upstream source ever disappears, we will host it ourselves.

## Rockchip's loader, for `rescue` (Maskrom mode)

`skyctl-imager rescue` loads Rockchip's loader into the RK3568's RAM through the mask ROM's USB
download, as Rockchip's own `rkdeveloptool db` does. The file is **Rockchip's, unmodified, and is
not in this repository**: `skyctl-imager rescue-loader` downloads it and checks its SHA-256
before it is ever used (`crates/imager-core/src/loader.rs`).

| File | From | SHA-256 |
|---|---|---|
| `rk356x_spl_loader_v1.23.114.bin` (481,728 bytes: Rockchip's RKBOOT container, DDR set-up `rk3568_ddr_1560MHz_v1.23`, USB plug, flash-side parts) | commit `b05666340138aff273e8a2539c0433a25ddecd0d` of `open-astro/araos-zwo-asiair-plus-rk3568`, `blobs/rk356x_spl_loader_v1.23.114.bin` | `0f01e18021077c11c2210d88f6ff45e9bd6e54d762e1d26bee5c93a3a43a982d` |
| `LICENSE.rkbin` (rkbin's `LICENSE`) | commit `3e288fe814e059dd06833495f845cab04ac20a5c` of `rockchip-linux/rkbin` | `1b3cfbd212ef0e645b34aa6beee07343ce954a4f512338f12317ab297a9c9829` |

**Provenance, said plainly:** Rockchip's own repository (`rockchip-linux/rkbin`) publishes only the
parts, not this merged file (it is made with Rockchip's `boot_merger`). The merged file is taken
from the project that documents this very box and uses it for the same recovery, pinned by commit
and SHA-256. Its DDR part is byte-identical to `bin/rk35/rk3568_ddr_1560MHz_v1.23.bin` of rkbin
(commit `bd7f055`, 2024-09-09); its USB-plug part was **not** found among rkbin's published
`rk356x_usbplug_v1.xx.bin` files, so it cannot be checked against Rockchip's tree.

Licence: rkbin's `LICENSE` (Copyright 2017-2023 Rockchip Electronics Co., Ltd.; downloaded next
to the file and to be kept with it). In short it grants a non-exclusive licence to use, copy and
distribute the software, provided its notices are kept, and forbids decompiling or reverse
engineering it; it is provided "as is". This tool sends the file unmodified, from the person's own
computer, to the person's own box. It is **not committed here** and the licence is read from rkbin's
page only: not legal advice. Rockchip does not endorse this project.

## The Rockchip back end

`rockusb` (Collabora, MIT/Apache-2.0) and `nusb` (MIT/Apache-2.0).

## The ASIAIR Plus hardware notes

Credit to Joey Troy and OpenAstro, see the README.

## The ToupTek StellaVita hardware notes

The `touptek-stellavita-cm4` box and the marks that tell its factory backup from an ASIAIR Plus CM4's
use facts from [open-astro/araos-touptek-stellavita-cm4](https://github.com/open-astro/araos-touptek-stellavita-cm4)
(GPL-2.0; Joey Troy, OpenAstro, JT Astro): that the box is a Raspberry Pi CM4, that the vendor
program is called AstroStation and lives in `/usr/local/astrostation` (`as_core`, `as_daemon`),
and that the settings are in `/home/pi/.as`. Only these names are used, as facts. Nothing is copied
from that repository or from AlpacaBridge (AGPL-3.0), nothing from its `hardware/` folder (ToupTek's
files, published without a licence) and not its copy of the Renesas firmware. "ToupTek",
"StellaVita" and "AstroStation" are ToupTek's names, used only to say which hardware this is; this
project is not affiliated with or endorsed by ToupTek, and OpenAstro does not endorse it.

## Password hashing and the CM4's firmware

The seed carries a SHA-512 crypt hash, never a plain password, made with the RustCrypto
`sha-crypt` crate (Apache-2.0 or MIT). The CM4's Renesas USB 3 firmware is **not** distributed
by this project: the tool copies it from the person's own backup into that person's own seed, and
nowhere else (see docs/firmware-policy.md).
