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

## The Rockchip back end

`rockusb` (Collabora, MIT/Apache-2.0) and `nusb` (MIT/Apache-2.0).

## The ASIAIR Plus hardware notes

Credit to Joey Troy and OpenAstro, see the README.
