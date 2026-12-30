# ToupTek StellaVita (original model, Raspberry Pi CM4)

**Not verified on hardware.** Everything on this page is built from public hardware notes and
tested on synthetic disks. Nobody has written a StellaVita with this tool yet. The Nightbase box it
writes is `touptek-stellavita-cm4` (see its page, `docs/box-touptek-stellavita-cm4.md` in the
Nightbase repository, and its list of open questions).

Only the **original** StellaVita (a Raspberry Pi Compute Module 4) is covered. The StellaVita Pro
(Rockchip RK3588) is not supported. This tool never talks to ToupTek's software or protocol: it
writes a new system over rpiboot, after a full backup, exactly as for the ASIAIR Plus CM4.
"ToupTek" and "StellaVita" are ToupTek's names, used only to say which hardware this is; this project
is not affiliated with ToupTek. The only way back to the factory system is **your own backup**:
ToupTek's system is not downloadable. Opening the case may affect your warranty (unknown: read your
paperwork).

## Before you start

- Do not accept a software ("Core") update from the app before you have the backup.
- `docs/stellavita-first-capture.md` in the Nightbase repository lists what is worth noting
  down first (all of it only looks). Keep the backup and your notes private: never post a serial
  number, an address or the backup itself.

## 1. Open the case and short the pads

Take off the back cover. Next to the card slot there are two small pads marked nRPIBOOT. Short them
(a pair of tweezers will do) while you connect a USB-C cable from the StellaVita's USB-C port to this
computer, then power the box. This is Raspberry Pi's documented USB boot: no exploit, no unlock.
Remove the short after the write when the tool says so.

## 2. Back up first (it only reads)

```sh
skyctl-imager --box touptek-stellavita-cm4 boot-files
skyctl-imager --box touptek-stellavita-cm4 backup --real-usb --real-disks --elevate --out ~/SkyCtlBackups
```

The backup is read back and checked. Keep it: it is the way back to the factory system, and the
source of this unit's own USB 3 firmware (`renesas_usb_fw.mem`), which is never shipped.

## 3. The guard: which box is this?

A StellaVita and an ASIAIR Plus CM4 look the same in rpiboot mode (the same Raspberry Pi ROM, USB ids
and eMMC size), and the wrong image is not harmless: the ASIAIR image on a StellaVita does not hold
the USB hub's power lines (GPIO 9 and 11) high, so its USB 2 ports and card reader stay dead. So the
tool reads the **factory backup** and refuses to write unless it shows which box it is.

| Box | Strong marks (any one decides) | Why |
|---|---|---|
| ASIAIR Plus CM4 | a FAT volume labelled `ASIAIR`; an ext4 volume labelled `PI`; a `gpio=` line in `config.txt` naming exactly GPIO 12, 13, 18 and 26 | read from a stock ASIAIR Plus backup (Nightbase `docs/box-asiair-plus-cm4.md`): its disk has an `ASIAIR` picture volume, a separate `PI` home volume, and a `config.txt` that drives the four 12 V lines |
| ToupTek StellaVita (CM4) | the folder `/usr/local/astrostation`; the file `/usr/local/astrostation/as_core` | the vendor program is called AstroStation and lives there (open-astro's inventory of a stock unit); ZWO's system has no such folder |

Weak marks (an ext4 label `ROOTFS`, the folder `/home/pi/.as`, a `gpio=` line for the StellaVita's
pins) are listed but never decide. The rules, in `boxes.json` (`identity`):

- exactly one box with a strong mark, and it is the box you chose: the write goes on;
- another box's mark (a StellaVita backup, `--box asiair-plus-cm4`, or the other way round): refused
  with the error `wrong_box`, naming the box it looks like. Make the backup again with the right
  `--box`;
- no mark at all (a different release of the stock system, a damaged backup) or marks of both:
  refused, nothing is guessed;
- the check reads names and a few numbers only. It never prints a serial number, an address or any
  file's content; the output names the marks by id (`vendor_program_dir`).

`backup-info <folder>` shows the check (`box_identity`) with the marks that were found.

### The expert override

If you are sure which box this is (for example a release of the stock system this tool does not
recognise yet), and you accept that a wrong image can leave the box's USB hub dead until the
factory system is put back from your backup:

```sh
skyctl-imager --box touptek-stellavita-cm4 flash <bundle> --backup <folder> --i-understand-disk-erased \
    --i-accept-the-wrong-box-image-may-leave-the-usb-hub-dead --confirm-unexpected <id>
```

`<id>` is the first 8 hex digits of the backup's identity, printed by the refusal. The ordinary
`--i-understand-backup-unexpected` never covers this check. In the window the same override is a red
confirmation that names the risk and asks you to type the code. The override is recorded in the
backup's `backup.json` and `flash.log`. Please open an issue with the output of `backup-info` so the
marks can be widened.

## 4. Write

```sh
skyctl-imager --box touptek-stellavita-cm4 flash <bundle> --real-usb --real-disks --elevate \
    --backup <folder> --i-understand-disk-erased
```

The 12 V ports are **off** at power-on. Which socket is which port is not known yet, and nothing has
measured what the unit's ports do: check with a meter and nothing connected before you plug in a
heater. The USB 3 firmware comes from your own backup (`/lib/firmware/renesas_usb_fw.mem`); if the
backup has no such file (the stock system may keep it elsewhere: unverified), the USB 3 ports stay
dead until you supply one (`docs/firmware-policy.md`).

## Credit

Joey Troy and the open-astro project published the hardware notes this box is based on
(`araos-touptek-stellavita-cm4`, GPL-2.0). No code, file, script or firmware is copied from it.
