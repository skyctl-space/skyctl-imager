# The boxes SkyCtl Imager writes

Moved from the README.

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
  and the whole disk is written after a **required full backup** of it ([docs/whole-disk-boxes.md](whole-disk-boxes.md));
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
the separate `rescue` command ([cli-reference.md](cli-reference.md#rescue-a-box-whose-emmc-start-is-corrupted-maskrom)), for a box whose boot chain is already corrupted.

**Take a fingerprint before the first flash, and keep it safe** (`flash` makes one for you before
its first write; `fingerprint` makes one on its own). It is the only thing that can bring a
damaged start of the eMMC back, and only for **that** unit: keep a copy off this computer too.

What the tool does keep is a **unit fingerprint and partial copy**: the first 32 MiB that the
download mode serves (the partition table, the loader area, `uboot`, `misc`, and as much of
the kernel partition as fits), in one checksummed file on this computer, taken before the first
write. It records which unit this was and what its start looked like, for analysis. **It is not
a backup and cannot put the box's own system back.**
