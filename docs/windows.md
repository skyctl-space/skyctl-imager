# SkyCtl Imager on Windows

Status: written and built in CI; **never run on a real Windows computer when this was written.** Tell us what happens.

## What works

| | Windows |
|---|---|
| Raspberry Pi 4 / 5 (SD card or USB drive) | yes: the window or `skyctl-imager --real-disks` |
| ASIAIR Plus (CM4), with Raspberry Pi's USB driver installed once | yes, same flow as on a Mac |
| ASIAIR Plus (RK3568) | **no**: it needs a USB driver for `2207:350a` that this version does not set up. Use a Mac or Linux computer. |

## Install the window

1. Download `skyctl-imager-window-windows-installer` (an artifact of the Window workflow run, or a release) and unzip it: it holds `SkyCtl Imager_0.1.0-beta.1_x64-setup.exe`.
2. Run it. The installer is **unsigned**: Windows SmartScreen says "Windows protected your PC": press **More info**, then **Run anyway**. It installs for your user only (no administrator prompt) into `%LOCALAPPDATA%\SkyCtl Imager`, with the command line (`skyctl-imager.exe`) next to the window.
3. If the installer does not run, the `portable` artifact holds `skyctl-imager-window.exe` and `skyctl-imager.exe`; keep them in the same folder and run the window.

Windows 10 or 11 with WebView2 (Windows 11 has it; the installer fetches it if missing: it needs the internet once).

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

With the module's nRPIBOOT pads shorted and the box powered, Windows shows an unknown "BCM2711 Boot" device. SkyCtl Imager talks to it through WinUSB, which Windows only does after a driver is bound. We install and sign no driver. Raspberry Pi's own installer does it, once:

1. Download `rpiboot_setup.exe` from <https://github.com/raspberrypi/usbboot/releases/tag/windows-v1.1> (Raspberry Pi's usbboot project, `win32/`).
2. Run it and accept Windows' prompt. It binds WinUSB (libwdi) to the boot IDs of the compute modules, including `0a5c:2711`.
3. Unplug the 12 V with the pads still shorted and plug it in again, then look again in the window.

When the box is connected but Windows has no driver for it, the window says so (`usb_driver_missing`) and shows these steps with a button to that page. The command line prints the same.

(Not verified on a real CM4: that `nusb` opens the device through the driver the installer binds. The installer's script binds it with `wdi-simple -t 0`, which is WinUSB; `nusb` uses the WinUSB API.)

## The command line only

`skyctl-imager.exe` from the portable folder (or the release archive) runs from `cmd` or PowerShell. `skyctl-imager --real-disks disks` lists disks. A write needs `--elevate` or an administrator terminal.
