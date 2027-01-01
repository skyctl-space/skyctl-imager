# SkyCtl Imager on Windows

Status: written and built in CI; **not verified on a real Windows computer** (a first try on Windows 10 found that the beta.1 zip held only the command line; beta.2 has the window installer). Tell us what happens.

## What works

| | Windows |
|---|---|
| Raspberry Pi 4 / 5 (SD card or USB drive) | yes: the window or `skyctl-imager --real-disks` |
| ASIAIR Plus (CM4), with Raspberry Pi's USB driver installed once | yes, same flow as on a Mac |
| ASIAIR Plus (RK3568) | **no**: it needs a USB driver for `2207:350a` that this version does not set up. Use a Mac or Linux computer. |

## Install the window

1. Download **`SkyCtl-Imager-<version>-Windows-Installer.exe`** from the [releases](https://github.com/skyctl-space/skyctl-imager/releases) (betas included).
2. Run it. **The installer is unsigned**: Windows SmartScreen says "Windows protected your PC": press **More info**, then **Run anyway**. It installs for your user only (no administrator prompt) into `%LOCALAPPDATA%\SkyCtl Imager`, with the command line (`skyctl-imager.exe`) next to the window. If the WebView2 runtime is missing (Windows 10 before the 2022 updates), the installer downloads Microsoft's bootstrapper and installs it: it needs the internet once.
3. No install wanted: `SkyCtl-Imager-<version>-Windows-Portable.zip` holds `skyctl-imager-window.exe` and `skyctl-imager.exe`; unzip it and keep them in the same folder (and with `drivers`), then run the window. `SkyCtl-Imager-<version>-Windows-CommandLine.zip` is the command line alone: double-clicking it only opens a console that closes at once.

Windows 10 or 11 with WebView2 (Windows 11 has it).

## Where things are

- Backups, downloaded systems, fingerprints: `Documents\SkyCtl Imager` (the Documents folder Windows reports, which OneDrive may have moved), or your library folder.
- Logs: `%LOCALAPPDATA%\SkyCtl Imager\Logs` (the window's "Open the logs").
- Remembered settings (never a password): the window's app config folder, `%APPDATA%\app.skyctl.imager`.
- The state of the command line (identify tokens, the record of its disk writes): `%LOCALAPPDATA%\skyctl-imager`.

## Writing a card or a drive

Disks are `\\.\PhysicalDriveN`. Only disks on the USB or SD bus are offered, never the disk Windows runs from (if Windows cannot say which that is, no disk is offered at all). Before the write every volume on the disk is locked and dismounted (never forced): close File Explorer windows and anything else that shows the card, or the run stops with "could not lock", having written nothing. The write is unbuffered and is read back.

Writing a raw disk needs administrator rights: the window and `--elevate` ask Windows (the UAC prompt) once per run. In a terminal opened as administrator no prompt is needed. If you answer **No**, nothing was read or written (`elevation_denied`).

After the write Windows may offer to format the new partitions ("You need to format the disk in drive E:"): **Cancel**; the Linux partition is not readable by Windows and is not damaged.

## The CM4 (ASIAIR Plus, case-open kind): the USB driver

With the module's nRPIBOOT pads shorted and the box powered, Windows shows an unknown "BCM2711 Boot" device. SkyCtl Imager talks to it through WinUSB, which Windows only does after a driver is bound. We build, install and sign no driver. **Raspberry Pi's own installer** (`rpiboot_setup.exe`, usbboot release `windows-v1.1`) does it, once. The Windows installer carries it, unmodified, in `drivers` next to the window:

1. When the box is connected but Windows has no driver for it, the window says so (`usb_driver_missing`) and offers **Download and run the installer** (it is checked against its SHA-256 before it runs; with the command line alone it is downloaded from Raspberry Pi's release first). By hand: `skyctl-imager install-usb-driver`.
2. Accept Windows' own prompt (administrator rights and the driver).
3. Unplug the 12 V with the pads still shorted and plug it in again, then press **Look again**.

**Licence and source.** The installer is Raspberry Pi's, not ours, and Raspberry Pi does not endorse SkyCtl Imager. As a whole it is GPL-3.0 (it holds usbboot, Apache-2.0, libwdi and Cygwin's DLLs, LGPL); the texts are in `drivers\licenses`. We ship it unmodified, so the source is the original one: <https://github.com/raspberrypi/usbboot/tree/windows-v1.1> (commit `61c482663c9b2a61ee86ba491f131ba4ca90e4ea`); the sources of libwdi, Cygwin and libusb and their exact versions are in [NOTICE.md](../NOTICE.md).

(Not verified on a real CM4: that `nusb` opens the device through the driver the installer binds. The installer's script binds it with `wdi-simple -t 0`, which is WinUSB; `nusb` uses the WinUSB API. Also not verified on real Windows: running the installer from the window.)

## The command line only

`skyctl-imager.exe` from the portable folder (or the release archive) runs from `cmd` or PowerShell. `skyctl-imager --real-disks disks` lists disks. A write needs `--elevate` or an administrator terminal.
