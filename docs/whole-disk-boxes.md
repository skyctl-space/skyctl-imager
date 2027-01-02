# Whole-disk boxes: the CM4 ASIAIR Plus and a plain Raspberry Pi

Moved from the README.


Nightbase's `rpi` flavour builds a whole-disk GPT image per box (`nightbase-rpi-<box>-<version>.img.zst`
and a `manifest.json` with `manifest_version` 1: the box, `install.method`
(`rpiboot-usb-disk` or `block-device`), `requires_full_backup`, `opens_case`, the image's
SHA-256 (compressed and not), its partitions and the **seed** offset). `plan`, `verify` and
`flash` accept that folder; `verify` also checks that the image's own partition table says what
the manifest says. The manifest's Ed25519 signature is checked too (signing.md): Nightbase and SkyCtl OS releases from the first signed beta on are signed with the owner's key, and an unsigned or wrongly signed release (every release before signing, beta.4 and older) is refused; choose a newer one.

```
skyctl-imager --box raspberry-pi disks --real-disks
skyctl-imager --box raspberry-pi flash ./bundle --disk /dev/diskN --i-understand-disk-erased [--settings s.json]
skyctl-imager --box raspberry-pi flash ./bundle --disk /dev/diskN --i-understand-disk-erased --backup-to <dir>          # optional: copy the card into <dir> first
skyctl-imager --library <lib> --box raspberry-pi flash ./bundle --disk /dev/diskN --i-understand-disk-erased --backup-card   # optional: copy it into the library first
skyctl-imager --box raspberry-pi restore <backup folder> --disk /dev/diskN --i-understand-disk-erased                  # put a card's backup back

skyctl-imager --box asiair-plus-cm4 boot-files
skyctl-imager --box asiair-plus-cm4 disks --rpiboot --real-usb
skyctl-imager --box asiair-plus-cm4 backup --real-usb [--out DIR]
skyctl-imager --box asiair-plus-cm4 flash ./bundle --real-usb --backup <folder> --i-understand-disk-erased
skyctl-imager --box asiair-plus-cm4 flash ./bundle --real-usb --backup-to <dir> --i-understand-disk-erased   # both in one run
skyctl-imager --box asiair-plus-cm4 flash ./bundle --real-usb --backup-to <dir> --firmware-from <stock backup folder> --i-understand-disk-erased   # a later flash of the same module: the USB 3 firmware comes from this unit's own stock backup (another unit's is refused)
skyctl-imager --box asiair-plus-cm4 flash ./bundle --real-usb --backup-to <dir> --firmware-file <file> --i-understand-disk-erased   # a firmware file you supply yourself and have the right to use, on any unit (see docs/firmware-policy.md)
skyctl-imager --box asiair-plus-cm4 restore <folder> --real-usb --i-understand-disk-erased
skyctl-imager verify <bundle | backup folder>                                     # no disk needed
```

(Real disks need `--real-disks`, the CM4 `--real-usb` in a build with `--features rpiboot`, and
raw disk access needs administrator rights. `--sim-disks spec.json` makes every disk a file; see
`crates/imager-core/src/simdisk.rs`.)

**What a flash does**: checks the bundle (both SHA-256 and the partition table), picks the disk by
the rules below, unmounts its volumes, writes the whole image from sector 0 with the person's seed
laid over the seed partition (`--settings`; none means an empty seed), zeroes the last megabyte of
a larger disk (a stale backup partition table there would confuse the kernel; the last partition
grows to the end of the disk at first boot), flushes, **reads everything back and compares by
SHA-256**. A mismatch is the error `verify`. The CM4 then asks you to remove the short and power
cycle it.

**The CM4's way**: open the case once, short the two nRPIBOOT pads, USB-C from the module to this
computer, 12 V. `rpiboot.rs` is Raspberry Pi's USB boot protocol in Rust on `nusb` (no C rpiboot,
nothing is run): it sends `bootcode4.bin`, then serves the files the module asks for (the
mass-storage gadget `boot.img`, firmware) and the module's eMMC appears as a USB disk "RPi-MSD".
The files are Raspberry Pi's: `boot-files` downloads them from a **pinned commit** of
`raspberrypi/usbboot` and checks each SHA-256 (they are not in this repository; see
[NOTICE.md](NOTICE.md)). Each command (`backup`, `flash`, `restore`) runs its own rpiboot step:
power-cycle the unit between commands, or use `flash --backup-to` to do both in one run.

**The backup** (`backup`): the whole disk read once into `backup.img.zst` plus `backup.json`
(SHA-256 of the raw bytes and of the file, the box, a hash of the unit's identity), then the file
is read back and checked. It is **required before the first flash of a CM4**: `flash` refuses
(exit 2, `backup_required`) without `--backup`/`--backup-to`, refuses a backup that does not
check, a backup of another box and a backup of another unit. The unit's identity is a hash of
what the disk reports and of its first two sectors, so after a flash it is a different unit:
**flashing the same module again needs a new backup**, and `restore` is the way back to the factory system.
One exception, so that a write that failed halfway is not a trap: before its first write, `flash` records in the state folder
(`SKYCTL_IMAGER_STATE`, else the system's per-user state folder; file `disk-writes.json`) "this run writes a disk whose identity
becomes X over the stock backup B". A later `flash --backup B` on a disk whose identity is exactly X accepts B as the proof for
that unit, and says so (`proof_by_record`). Any other unit, or a disk with no such record, is refused as before.

**Checking a disk later** (`verify <bundle> --disk <id> [--settings <file>]`): reads the disk back and compares it with the
bundle and the seed, exactly as the flash's read-back does, then ejects it. It writes nothing and needs no backup and no erase
flag. (The seed's password hash and firmware are taken from the disk's own seed, because a plain password is salted at random.)
If a flash fails after the last byte was written (for example the final flush), the error is `written_not_checked` with
`next_code` `eject_then_boot_or_verify`: eject and boot it, or run `verify`.

**Known fault, fixed: a password set by an older Imager never worked.** The hash was written with a 22-character salt, but the
system's crypt (glibc, libxcrypt, OpenSSL) uses 16 at most and returns a different string, so login and `sudo` refused the right
password. The hash is now `$6$<16 salt characters>$<hash>`, checked against known answers from OpenSSL, and the Imager refuses
any `$5$` or `$6$` hash with a longer salt. A box written before this fix needs its seed written again (flash it again, or run
`verify` after rewriting the seed); the old password cannot be made to work.

**Flushing**: a raw disk is not a file. macOS refuses `F_FULLFSYNC` on `/dev/rdiskN` (ENOTTY), so a device is flushed with
`fsync`, then `F_FULLFSYNC`, then `ioctl(DKIOCSYNCHRONIZE)` on macOS (`ioctl(BLKFLSBUF)` after `fsync` on Linux, `FlushFileBuffers`
on Windows); a step the device does not support is skipped, any other error fails, and at least one step must work.

**Which disk** (`diskguard.rs`; `disks` says, for each disk, which rule it breaks):

- never the system or boot disk, never a disk with a volume mounted at a system location
  (`/`, `/boot`, `/usr`, `/home`, `/System`, `C:\`, swap), never an internal disk, with one
  exception (owner's decision, 2027-01-02): this computer's own SD card slot, offered as
  "this computer's SD card slot" when it is on the SD bus with removable media and is not the
  system disk (a Mac: internal, removable, protocol "Secure Digital"; Linux: an `mmcblk` whose
  `/sys/block/<name>/device/type` is `SD`, so soldered eMMC and a Raspberry Pi's own boot card
  stay refused; Windows: an SD or MMC bus with removable media);
- an allowed bus (USB or SD; any SATA/NVMe disk is refused), reported removable or external,
  not read only;
- size within the box's bounds (CM4 28 to 34 GB, a card 8 GB to 2.2 TB) and large enough for the image;
- the CM4: the model string must contain `RPi-MSD` (the gadget) **and** the disk must not have been
  there before the rpiboot step of this very run; two candidates are refused unless `--disk` names one;
- `--disk <id>` must equal the id `disks` printed, character for character, and **there is no
  default**: no `--disk`, no write (only the CM4's run may leave it out, when exactly one module appeared);
- at write time the disk is listed again and must be the same one (id, size, model, serial) and
  still pass every rule; only then its volumes are unmounted and it is opened. A write can only be
  sent through a permit that only this guard makes.

Linux uses `lsblk` and `umount`, macOS `diskutil` (the raw device is `/dev/rdiskN`); Windows
uses `\\.\PhysicalDriveN` (`--disk` takes exactly that id): a disk is offered only on the USB or SD bus,
never the one that holds the running Windows (if that cannot be found out, no disk is listed); every volume
on it is locked and dismounted (never forced) before it is opened unbuffered, and a volume in use stops the
run with nothing written. It needs administrator rights. Whole-disk acknowledgement:
`--i-understand-disk-erased` (or typing `I understand`); the CM4 also asks you to keep the backup.

**Windows:** see [docs/windows.md](windows.md) (the installer, administrator rights, the Raspberry Pi card path, and the USB driver the CM4 needs).
