# SkyCtl Imager: the library, and detect the board first (design, 2026-12-28)

Status: **design only, not built.** Mockups:
[docs/mockups/library-2026-12-28/](../mockups/library-2026-12-28/index.html) (15 screens at
1100 x 760, HTML + PNG; `node build.mjs` then `node render.mjs` rebuilds them). This design
changes [window.md](window.md) where they differ. The look (palette, cards, the left step column,
the danger button named for what it does) is the approved window's (`mockup.css`), unchanged.

## 0. Why

What the owner saw on a real ASIAIR Plus (CM4) on 2026-12-28:

1. The window asks things a typical person cannot answer: USB 3 firmware, the Wi-Fi hotspot, the
   antenna, which backup to use.
2. The unit's identity is a hash of the eMMC's first two sectors (`diskguard::identity`). Our own
   flash changes those sectors, so a second flash refused the stock backup as "not this unit". The
   only way on was a 15-minute backup of **our own** Nightbase system, which nobody needs.
3. The window did not fetch the Raspberry Pi boot files by itself.
4. A backup is 31 GB.

The owner's direction (binding), in short:

- **One library folder**, asked for once.
- **Per board, keyed by a hardware serial**: its stock backup, the firmware taken from it, a
  history of what was written when, and later backups.
- **Detect the board first** (the CM4 over rpiboot, the RK3568 over Rockchip USB), look it up, and
  skip what is already done. "Back to the factory system" is one button.
- **We back up the factory system, not ours.** Once the library holds a checked stock backup for a
  board, reflashing that board with Nightbase or SkyCtl OS needs **no** new backup. Our images
  are reproducible from releases.
- **Dedup stays simple**: hash each file, hard links where the file system has them, plain copies
  where it does not. No block store.
- **The SD-card path stays as simple as Raspberry Pi Imager**: no library step is needed.
- **Advanced moves out of the main path**, with defaults that need no answer.

### Wording (owner, 2026-12-28)

On screen the maker's system is **"the factory system"**: "Factory system backup", "Back to the
factory system", "no way back to the factory system". Not "factory firmware": "firmware" already
means the USB 3 file. The maker's name appears only in the box's name (ASIAIR Plus) and in the
"Not made by or affiliated with..." line. Codes and flags follow: `no_way_back_to_factory`,
`--i-understand-no-way-back-to-factory`. In this document, "stock" is the same thing (the
`stock` class, the stock backup, `backup_expect`'s checks), and facts about what the maker's
system contains still name the maker.

## 1. The flows

### 1.1 USB boxes (CM4, RK3568): connect, identified, system, name and password, go

| # | Screen | Mockup | Runs |
|---|---|---|---|
| 0 | First launch only: choose the library folder | L01 | `library init <dir>` |
| 1 | **Connect your box.** One screen that listens for both kinds at once (the CM4's ROM `0a5c:2711`, Rockchip's Loader `2207:350a`). Two short how-tos side by side: "the case-open kind (CM4): short the pads" and "the closed kind (RK3568): hold reset". Whichever appears tells the window which box it is, so "Which ASIAIR Plus do I have?" is no longer a question. A link: "It's a Raspberry Pi with an SD card" goes to 1.2. | L02 | `identify --real-usb --library <dir>` |
| 2 | **Identified**: known board (its name, the stock backup's date, what is on it now, the last write) or new board (an optional name; what will happen first) | L03a, L03b | the same `identify` |
| 3 | Which system: the release list, newest first, one pre-selected. "Use a file..." stays as a small link. | L04 | `releases`, `download` |
| 4 | Name and password. One screen, two fields, plus the SSH key row if one is found. "Advanced..." is a link, not a tab. | L05 | `hash-password` |
| 5 | **Go**: the summary in plain words, which steps are skipped and why, the one acknowledgement, the danger button | L06a (known, ours on it), L06b (new, stock on it) | `flash <release> --library <dir> --identified <token> ...` |
| 6 | Writing, reading back, done, found at `<name>.local` | window.md's 11, 12, 13 | the same run |

What the "Go" summary says, by case (the CLI decides; the window shows `plan` items):

| Board in the library | Disk now holds | Backup | Firmware | Mockup |
|---|---|---|---|---|
| new | the factory system | **made first, checked, then the write** (as today's one run, D1) | taken from that new backup | L06b |
| known, checked stock backup | one of our systems | **skipped**: "The factory system backup is already in your library (2026-12-12)" | from the library | L06a |
| known, checked stock backup | the factory system, the same as the backup | skipped | from the library | |
| known, checked stock backup | the factory system, changed since the backup | **offered, on by default**: "The factory system changed since your backup (pictures, settings or an update): keep a new copy?" (open question Q4) | from the library | |
| any | neither the factory system nor ours | **offered, on by default**, with the reason (2.3) | from the library if any | L07a |
| new, or known without a stock backup | not the factory system | nothing of the factory system to back up: **red warning, no way back to the factory system** | none, or from another board (Q8) | L07b |

Tonight's case under this design: the board is known, the library holds its checked stock
backup, Nightbase is on it. The run goes straight to the write: no backup, no 15 minutes.

### 1.2 Raspberry Pi with an SD card or USB SSD (unchanged in spirit, simpler)

Like Raspberry Pi Imager: **one screen with three choices** (system, card, name and password) and
a Write button, then the erase confirmation and the progress. No library step: nothing is kept
per card, nothing is backed up, no folder is asked for, and if no library has been chosen yet
the window does not ask for one on this path (the library is asked for the first time a USB box
is connected). Releases are kept in the library's `releases/` folder when there is one, otherwise
in `Documents/SkyCtl Imager/Releases/` as today. Advanced (hotspot, time zone, SSH keys) is the
same link and the same defaults as for the boxes. Mockup L11. The owner has not tried the SD path
on hardware yet: the flow is the one in window.md 3.3, folded into one screen.

### 1.3 Back to the factory system (CM4)

On a known board with a checked stock backup, the Identified screen has a **"Back to the factory
system"** button. It opens one confirmation (L09): which backup (the stock one, its date, its size,
"matches its checksums" from the library's last check), what is lost (everything written since:
pictures and settings in our system), about 25 minutes. One tick, the danger button "Erase the box
and put the factory system back". It runs `restore --library <dir> --board <key> --stock`. A board with
no stock backup has the button greyed with the reason ("No factory system backup is in your library for
this board"); the RK3568 has it greyed with "Going back to the factory system on this box means
contacting the box's maker" (flash only, unchanged).

### 1.4 Other actions

"Back up only", "Keep the fingerprint only" and "Rescue" move to the Identified screen's small
"More..." menu (they are rare and need no explanation in the main path). "Put a backup back"
becomes the library view's per-backup "Put this back on the box" (any checked backup, not only
stock).

## 2. What is on the disk now (classification, read only)

Before any decision about a backup, the CLI reads the connected disk (CM4: the eMMC over the
mass-storage gadget, as the first step of `flash`, because a raw disk read needs admin rights;
RK3568: the partition table and the named partitions the Loader mode serves, already in `identify`)
with the read-only readers it already has (`parttab.rs`, `gpt.rs`, `fat.rs`, `ext4.rs`). It
reads no file content beyond what is named below, and prints only the class and the release.

| Class | How it is recognised | What the run does |
|---|---|---|
| `stock` | the box's `backup_expect` passes (CM4: an MBR, BOOT FAT32 with `config.txt` and `start4.elf`, ROOTFS ext4 with `/lib/firmware`) **and** it is not `ours` | no stock backup in the library: back up (required). Stock backup present and the disk's raw identity equals it: skip. Present but different: offer a new one (Q4). |
| `ours` | a GPT whose partition names are Nightbase's for that box (`boot`, `rootfs`, `seed`, `data` on the CM4 and the Pi, from Nightbase's `disk.py`), **and** `/etc/nightbase/release` on `rootfs` parses with `NIGHTBASE_BOX` equal to the box. RK3568: the same file on its `rootfs` partition. | **never backed up.** The release found (`NIGHTBASE_VERSION`, `NIGHTBASE_COMMIT`, and SkyCtl's version when the layer's own release file is there) goes into the history line of the new write. |
| `other` | anything that parses as a partition table but is neither: a modified factory system, another OS, our image with its release file removed | **a backup is offered, on by default**: "This is not the factory system as it came, and not one of ours, so it cannot be rebuilt from a release. Keep a copy before erasing it?" The copy is kept as kind `other`, never as the stock backup. |
| `blank` | no partition table, or all zeros or `0xFF` at the start | nothing to back up; the write goes on |
| `unreadable` | the disk cannot be read | the run stops (`disk_unreadable`), nothing is written |

`ours` deliberately needs both signs (the layout and the release file), so a stock system that
happens to have a GPT, or our layout with someone else's root file system, is `other` and is
offered a backup. Nightbase's disk GUID is not used: it depends on the build's
`SOURCE_DATE_EPOCH` (`guid_for` in `disk.py`), so it is not a fixed sign.

### 2.1 The red warning: no way back to the factory system

When the library has **no checked stock backup for this board** and the disk is **not** `stock`,
there is nothing of the factory system left to save. The run stops before writing with the error
`no_way_back_to_factory` (exit 2, nothing written), unless `--i-understand-no-way-back-to-factory` was
given. The window shows it as a red block on the Go screen with one tick and the danger button
renamed "Erase without a way back to the factory system" (L07b). If the disk is `other`, the backup offer of 2
still applies (it saves what is there, not the factory system). The words say what is true: "SkyCtl
Imager cannot put the factory system back on this board. The box's maker may be able to."

## 3. Hardware identity

### 3.1 What is really available

Checked from code and public sources on 2026-12-28 (`raspberrypi/usbboot` `main.c` and
`Readme.md` on master; the `rockusb` 0.4.0 crate; this repository's `rpiboot.rs`,
`rpiboot_usb.rs`, `rockusb.rs`, `lib.rs`, `diskguard.rs`). **None of it has been read on the
owner's unit yet**; the confidence column says how sure the claim is without that.

| Board | Id | How it is read | Survives our flash | Confidence |
|---|---|---|---|---|
| CM4 | **The board serial** (the SoC's OTP serial, the one `/proc/device-tree/serial-number` shows) as the **second-stage USB iSerial string** | after `bootcode4.bin` runs, the device enumerates again with `iSerialNumber` index 4 or more; read the string descriptor. `usbboot`'s `-i <serialno>` compares exactly this string, and `-j` names each unit's metadata file `<that string>.json`, which only makes sense if it is the unit's serial. | yes: it is in the SoC | **medium-high**: the use in `usbboot` is clear, what the string holds is not written down anywhere public. Confirm once on the owner's unit (Q2). The first stage (index 0 or 3) may carry no string at all on the BCM2711. |
| CM4 | **Metadata** sent by the second stage: `*KEY*VALUE*` requests, keys seen in `usbboot`'s README example `MAC_ADDR`, `BOARD_ATTR`, `USER_BOARDREV`, `HARDWARE_INFO`, `BOOT_ROM`, `EEPROM_HASH`, `CUSTOMER_KEY_HASH`, `JTAG_LOCKED`; `FACTORY_UUID` is decoded specially in `main.c` | our file server already **receives** these and drops them (`rpiboot.rs`: names starting with `*` are acknowledged and ignored). Parse them instead. | yes: OTP | **medium**: the README documents it for the `recovery` boot files ("enabled by default; `recovery_metadata=0` disables it"). Whether the mass-storage gadget's `bootcode4.bin` sends it too is unverified: log the keys on the next run. |
| CM4 | **Ethernet MAC** | `MAC_ADDR` from the metadata above | yes: OTP | as the metadata |
| CM4 | The gadget disk's serial as the host reports it (`DiskInfo.serial`, already part of today's sector identity) | `disks` | yes, if the gadget sets it from the board serial | **unknown**: see what macOS reports for "mmcblk0 Media" (Q2) |
| CM4 | eMMC CID | not exposed: USB mass storage carries no CID, and the gadget (`boot.img`, Raspberry Pi's, not ours) does not forward it | | **sure: not available** without building our own gadget |
| RK3568 | `ReadChipInfo` (0x1B) | `rockusb` `chip_info()`: 16 bytes | | **sure: a model code** (e.g. the RK3568's), the same on every unit. Not an id. |
| RK3568 | `ReadFlashId` (0x01), `ReadFlashInfo` (0x1A) | `flash_id()`: 5 ASCII bytes (`EMMC ` style); `flash_info()`: size, block and page size, ECC, a manufacturer code | | **sure: not unique**. No eMMC CID is in any rockusb reply. |
| RK3568 | Loader-mode USB iSerial string | read the string descriptor of the `2207:350a` device | yes | **low**: Rockchip's U-Boot can derive `serial#` from the eFuse CPU id, but whether ZWO's loader puts it in the USB descriptor is unknown (Q3) |
| RK3568 | Vendor storage `SN` / LAN MAC | Rockchip's vendor-storage read (the Loader reports the capability; `rockusb::Capability::vendor_storage()`; the read command is not in the crate) | yes, unless ZWO rewrites it | **low**: whether ZWO writes an SN there is unknown (Q3) |
| RK3568 | GPT disk GUID + capacity (today's `skyctl_imager_core::identity`) | the GPT, sectors 0 to 33 | **yes**: the GPT sits below the write floor (LBA 32768), which this tool never writes; a rescue writes back the unit's own fingerprint, the same bytes | **sure**, but it is disk content: a ZWO reflash could change it |

### 3.2 The key

A board's key is **one hardware id plus a fallback, never the disk contents** (with one labelled
exception for the RK3568 until a hardware id is found):

| Board | Key (`board_key`) | Fallback (`aliases`) |
|---|---|---|
| CM4 | `cm4:serial:<board serial, lower-case hex>` | `cm4:mac:<MAC_ADDR>` when the metadata is sent |
| RK3568 | `rk3568:serial:<Loader iSerial>` or `rk3568:sn:<vendor SN>`, whichever Q3 proves | `rk3568:gpt:<hash of disk GUID + capacity>`, marked `"strength": "disk"` |

Rules:

1. **A key is read in the same run that writes.** `identify` reads it, `flash` and `restore` read
   it again from the device and refuse if it differs from `--identified`'s (`board_changed`).
2. **Two ids that disagree stop the run** (`identity_conflict`): for example a serial that the
   library knows with another MAC. Nothing is guessed. The person can `library show` both.
3. **The fallback matches only when the primary is absent**, never to overrule it.
4. **The sector hash is kept, but only as a fact**: each history entry records the disk's raw
   identity before and after the write (today's `diskguard::identity`). It is used to tell
   "stock and unchanged since the backup" apart from "stock and changed", and to adopt old
   backups (5). It is **no longer a gate**.
5. A board read without any id (an old bootloader, a stage that sends no string) is
   `unidentified`: the run may still back up into the library under a provisional record
   (`unidentified-<stamp>`), but a write that relies on the library (skipping the backup) is
   refused; the person can bind it later by hand (`library bind`).
6. The serial is not secret, but it is a unit's id: the window shows the **last four**
   characters ("board ...91d2"), reports redact it, and nothing in this repository ever holds one
   (the mockups use invented ones).

### 3.3 The gate, replaced (CLI change)

Today (`diskguard::DiskWriter::open`): a CM4 flash needs a `BackupProof` whose `identity` equals
the disk's sector identity now, or a write-ledger record (`writeledger.rs`, `disk-writes.json`)
that explains the difference. That is the rule that forced a backup of our own system.

New: a CM4 flash needs a **`StockProof`**, made only by `library::stock_proof(board_key)`, which
holds when all of these do:

- the board key was read from the device **in this run** (a sealed `BoardId` that only the
  transport makes);
- the disk is the gadget that appeared after this board's rpiboot step (the existing
  `fresh_after_rpiboot` rule, carried across `identify` and `flash` by the `--identified` token,
  4.2) and, when the gadget reports a serial, it is that board's;
- the library holds a stock backup for that key whose checksums pass (the existing
  `verify_backup`, with the existing twelve-hour check cache) and whose stock checks pass
  (`backupcheck.rs`), or one the person overrode explicitly as today (D14, recorded);
- **or** the backup this very run just made and checked (the first time a board is seen).

What is on the disk now no longer matters to the proof. It matters only to the backup decision
(2). `--backup <folder>` keeps working for scripts and for a library-less run: it is then checked
by the old sector rule, and the ledger is read for that case only.

## 4. The library

### 4.1 Layout on disk

```
<library>/
  library.json                 the library's id, format, created, the file system's abilities
  boards/
    cm4-serial-7c3e91d2/       one folder per board (the key, with ":" as "-")
      board.json               the per-board record (4.3)
      backups/
        20261212T201500-stock/
          backup.json          format 2: one entry per part (4.4)
          p0-head.bin.zst      MBR, the gaps and the extended partition's records
          p1-BOOT.img.zst      hard link to objects/ when it matched another file
          p2-ROOTFS.img.zst
          p3-PI.img.zst
          p5-ASIAIR.img.zst
          p6-swap.img.zst
        20261228T214000-other/ a backup of a disk that was neither stock nor ours
      firmware/
        renesas_usb_fw.mem     from the stock backup (13,012 bytes on the owner's unit); hard link
        firmware.json          name, size, sha256, which backup it came from
      fingerprints/            RK3568: the unit fingerprint folders, as today
      history.jsonl            one line per event (4.3)
  objects/
    sha256/ab/abcdef....zst    one stored copy per raw content hash (only where hard links work)
  releases/                    downloaded bundles, checked (was Documents/SkyCtl Imager/Releases)
  cache/
    boot-files/                Raspberry Pi's pinned usbboot files, fetched by itself when missing
    rescue-loader/             Rockchip's pinned loader
  legacy/                      adopted folders that could not be bound to a board yet (5)
```

The library never holds a password, a password hash, a hotspot password or a settings file. It
does hold the factory system, which has the person's own Wi-Fi passwords and ZWO data in it: the window
says so once, on L01 ("Keep it somewhere private").

### 4.2 `library.json`

```json
{
  "format": 1,
  "library_id": "lib-4f0c2a9e",
  "created_utc": "2026-12-28T21:00:00Z",
  "tool_version": "0.4.0",
  "filesystem": { "kind": "apfs", "hard_links": true, "max_file_bytes": null },
  "boot_files_pin": "<usbboot commit>"
}
```

The app's config folder keeps only `{ "library": "<path>", "library_id": "lib-4f0c2a9e" }`. At
start the window checks that `<path>/library.json` exists and has that id; a folder with another
id is never used silently (6).

The file system's abilities are **tested, not guessed**, at `library init`: write a file, try a
hard link next to it, read it back through the link, delete both. The result is stored, and tested
again when the library is opened from another computer (an exFAT drive moved from a Mac to
Linux).

### 4.3 The per-board record: `board.json` and `history.jsonl`

`board.json` (what is true now; rewritten atomically, `board.json.tmp` then rename):

```json
{
  "format": 1,
  "board_key": "cm4:serial:7c3e91d2",
  "aliases": ["cm4:mac:d8-00-00-12-34-56"],
  "box_id": "asiair-plus-cm4",
  "nickname": "Pier box",
  "first_seen_utc": "2026-12-12T20:10:00Z",
  "last_seen_utc": "2026-12-28T21:40:00Z",
  "ids_seen": {
    "usb_serial_stage2": "7c3e91d2",
    "metadata": { "MAC_ADDR": "d8:00:00:12:34:56", "BOARD_ATTR": "0x0", "BOOT_ROM": "0x0000c8b0" },
    "disk_model": "mmcblk0 Media",
    "disk_serial": "",
    "disk_bytes": 31268536320
  },
  "stock_backup": "20261212T201500-stock",
  "firmware": [
    { "seed_name": "renesas_usb_fw.mem", "file": "firmware/renesas_usb_fw.mem",
      "size": 13012, "sha256": "…", "from_backup": "20261212T201500-stock" }
  ],
  "backups": [
    { "id": "20261212T201500-stock", "kind": "stock", "made_utc": "2026-12-12T20:15:00Z",
      "raw_identity": "…", "uncompressed_size": 31268536320, "stored_bytes": 30987001234,
      "last_checked_utc": "2026-12-28T21:31:00Z", "checks": "pass", "overrides": [] }
  ],
  "on_disk_now": { "class": "ours", "system": "SkyCtl OS 1.0 on Nightbase 2027.01",
                   "since_utc": "2026-12-28T22:05:00Z", "raw_identity": "…" }
}
```

`history.jsonl` (append only, one JSON object per line, never rewritten; the record of what
happened, so `board.json` can be rebuilt from it):

```json
{"utc":"2026-12-12T20:10:00Z","event":"seen","ids":{"usb_serial_stage2":"7c3e91d2"},"class":"stock","tool_version":"0.4.0"}
{"utc":"2026-12-12T20:40:00Z","event":"backup","backup":"20261212T201500-stock","kind":"stock","checks":"pass"}
{"utc":"2026-12-12T20:52:00Z","event":"write","system":"nightbase/v2026.12.1","bundle_sha256":"…","before":{"class":"stock","raw_identity":"…"},"after_identity":"…","verified":true,"settings":{"hostname":"asiair-cm4-7f3a","hotspot":false,"antenna":"external"},"firmware":["renesas_usb_fw.mem"]}
{"utc":"2026-12-28T21:55:00Z","event":"write","system":"skyctl-os/v1.0.0","before":{"class":"ours","release":"nightbase 2026.12.1"},"backup_skipped":"ours_and_stock_in_library","verified":true}
{"utc":"2026-12-28T23:10:00Z","event":"restore","backup":"20261212T201500-stock","verified":true}
```

A write that fails part way gets a `write` line with `"verified": false` and the phase it reached,
so "Write again" (window.md 14c, CLI gap 8) works: the proof is the board's stock backup, not the
state of the half-written disk. **Gap 8 is closed by this design.**

The history keeps the hostname and the switches, never a password, hash, hotspot password or key.

### 4.4 Backups: per partition (format 2)

A backup is still **one sequential read of the whole disk** (the same 15 minutes); only the output
is split. As the reader passes a partition's start, the writer closes one file and opens the
next:

- `p0-head.bin.zst`: everything that is not inside a primary or logical partition (the MBR,
  the gaps, the extended partition's own records, the space after the last partition), as a list
  of extents;
- `p<N>-<label>.img.zst`: one file per partition, numbered as the partition table numbers them.

`backup.json` format 2 keeps today's fields (box, created, sizes, the raw SHA-256 of the **whole**
disk, the identity, overrides) and adds `parts: [{file, kind, start_lba, sectors, label, fs,
raw_sha256, size, sha256}]`. `verify` checks every part and the whole-disk SHA-256 by streaming
the parts back in order; `restore` writes them in order and compares the whole disk, as today, so
**a restore is still bit for bit the disk that was read**. Format 1 backups (one
`backup.img.zst`) stay readable, verifiable and restorable forever; they are not converted (5).

Side benefits that do not depend on dedup: `backupcheck.rs` and the firmware extraction open
`p1` and `p2` directly instead of decompressing from sector 0 (`image.rs` restarts on every
backward read today); a part's damage is found and named per part.

### 4.5 Dedup: what it will and will not save

The rule is the owner's: hash each stored file (SHA-256 of its **raw, uncompressed** content, so a
change of zstd version or level never hides a match); if `objects/sha256/<hash>.zst` exists, hard
link to it; if not, write the file and link it into `objects/`. On a file system without hard
links (exFAT, FAT), write a plain copy and skip `objects/`. A file is only ever deleted through
`library forget`, which removes a link and the object when its link count drops to 1.

What that saves, honestly:

| Case | Saves | Why |
|---|---|---|
| A second unit's whole-disk backup (format 1) | **nothing** | every disk differs somewhere (the PI partition's `/home/pi`, the ASIAIR data partition, Wi-Fi settings, logs, ext4 superblock times), so one 31 GB file never hashes the same |
| A second unit, format 2, BOOT | **probably the whole BOOT partition** (a few hundred MB) when both units run the same factory release | FAT boot partitions are rarely written once installed; any update or edited `config.txt` breaks the match |
| A second unit, format 2, ROOTFS | **probably nothing** | ext4 records mount times and counts in its superblock and keeps a journal; logs, host keys and ZWO's updates change files. Two units' root partitions will almost never be byte-identical, even on the same release |
| PI, ASIAIR data, swap | **nothing** | per-unit by nature (the person's home, pictures, swap contents) |
| The same unit backed up twice without booting in between (a retry, a "Back up only" right before an install) | **everything** | the bytes are the same |
| The firmware file across units | 13 KB per unit | the Renesas file is very likely identical on every unit |
| Releases | already kept once | one `releases/` folder for the library |

So file-level dedup will save little on stock backups, and the design does not pretend otherwise.
**What saves the space is the owner's rule**: one stock backup per board, no backups of our own
systems (the 31 GB one made tonight is exactly what this design removes), and backups of `other`
disks only when the person keeps the offer. A board flashed ten times with our releases costs one
31 GB backup, not ten.

**Recommendation: format 2 (per partition) with file-level dedup, as above.** Not because dedup
saves much (the BOOT partition across units, repeated backups of one unit), but because splitting
costs nothing in time (the same single read), makes the checks and the firmware extraction
cheaper, and is what lets the rule "hash each file" find anything at all. Rejected: a block store
(the owner said no; it would also make the library unreadable without this tool); sparse backups
that skip free blocks (they break "a restore is the disk as it was", and a 31 GB file means the
free space is not zeros, so it is not known what is free without trusting the file systems'
bitmaps); converting old format 1 backups (a 31 GB recompress for very little).

**A note on FAT32**: it cannot hold a file of 4 GB or more, and the ROOTFS and ASIAIR parts can
be larger. `library init` refuses a FAT32 folder with that reason. exFAT is accepted, with copies
and no dedup; the library view says "This drive keeps plain copies (exFAT has no hard links)".
Many external drives formatted for both Mac and Windows are exFAT, so that is a common case.

## 5. Migration from today's folders

Today: backups in `Documents/SkyCtl Imager/Backups/<box>-<stamp>-<id>/` (format 1, keyed by the
sector identity), fingerprints in `.../Fingerprints/`, releases in `.../Releases/`, the write ledger
`disk-writes.json` and the check cache in the state folder.

1. **On the first launch of the new version**, after the library is chosen (L01), the window lists
   what it found under `Documents/SkyCtl Imager/` (L01's lower half): "2 backups, 1 fingerprint,
   3 releases. Bring them into the library?" `library adopt "<Documents/SkyCtl Imager>"` does it.
2. **Move or copy.** On the same file system the folders are **moved** (a rename: instant).
   Across file systems they are **copied**, the copy is verified (both SHA-256), and the original
   stays where it was: this tool never deletes the person's only copy. The library view then
   offers "Delete the originals in Documents" as a separate, explicit step.
3. **Classify** each adopted backup: verify the checksums, run `backupcheck` (stock), and read
   whether it is one of ours (2). Tonight's backup of Nightbase becomes kind `ours`, and the
   library view marks it "Not needed: this is one of our systems, it can be written again from a
   release" with a Delete button (Q5). It is never used as a stock backup.
4. **Bind each backup to a board**, in this order, the first that applies:
   1. at the next `identify` of a board, the disk's raw identity equals the backup's `identity`:
      the board is still as it was backed up. Bind, record `"bound_by": "identity"`;
   2. the write ledger (`disk-writes.json`) has a chain from the backup's identity to the
      disk's identity now, through our own writes and through adopted backups of kind `ours` (the
      owner's chain tonight: stock B, written X1, backup of Nightbase X1, written X2): bind,
      `"bound_by": "ledger"`;
   3. otherwise the person binds it by hand: on the Identified screen of a new board, "I have a
      backup of this board..." lists the unbound backups of that box; the person picks one and
      types its 8-character code (the D14 pattern). `"bound_by": "person"`, recorded in the
      history. A backup bound by hand is marked so in the library view.
   Until bound, a backup sits in `legacy/` and is shown under "Not linked to a board yet".
5. The ledger is read for migration (and for `--backup <folder>` without a library) and then
   kept read-only; new writes go to the board's history.
6. Format 1 backups stay format 1 (4.4).

## 6. Failure cases

| Case | What happens | Code | Mockup |
|---|---|---|---|
| **Unknown board** | Not an error: the Identified screen says "New board", offers an optional name, and the run will back up the factory system first if it is there. If the person has an unbound backup of that box, "I have a backup of this board..." (5.4.iii). | `result identify {known:false}` | L03b |
| **Board read without any id** | "This board did not say who it is." The backup can still be made (provisional record), the write needs a fresh backup in this run, as today. | `unidentified` (warning) | |
| **Library on a disconnected drive** | At start and before any run: "Your library is on the drive Astro Backups, which is not connected." Buttons: "Look again" (primary), "Choose the library folder..." (another place, or the same drive mounted elsewhere: checked by `library_id`). The USB box flows wait; the SD-card path works without it. Never: create a new empty library at the old path, or write a backup to a temporary place. A drive unplugged **during** a run: a backup stops (`library_lost`) with nothing written to the box; during a write the backup is not needed any more, so the write goes on and the history line is written at the end, or kept in the state folder and appended at the next open (`history_pending`). | `library_missing`, `library_lost` | L10b |
| **A full drive** | Before a backup, the CLI checks free space against the disk's size plus 1 GB (the compressed size cannot be known in advance; the board's earlier backups give a better estimate when there are any). Not enough: stop before anything is read or written, say how much is needed and free, and offer "Choose another library folder" or "Free some space" (the library view sorts by size). Running out anyway (`ENOSPC`): delete the partial folder, stop before writing to the box. | `library_full` | |
| **Two boards at once** | Two `0a5c:2711` (or two `2207:350a`, or one of each) on USB: refuse to go on, "Two boxes are connected. Unplug one." The window shows both, by kind and the last four of the serial when known. A second gadget disk appearing is refused by the existing guard ("two candidates"). Picking one with `--board <key>` is allowed in the CLI, not offered in the window. | `two_boxes` | |
| **Non-stock disk, no stock backup** | 2.1: the red warning, one tick, the renamed danger button. If the disk is `other`, a backup of it is offered first. | `no_way_back_to_factory` | L07b |
| **Board changed between identify and flash** | The serial read by `flash` differs from the token's, or the token expired (30 minutes) or the gadget disk is not the one `identify` saw: "This is not the box that was identified. Connect it again." Nothing written. | `board_changed` | |
| **Ids disagree** | 3.2 rule 2. | `identity_conflict` | |
| **The stock backup fails its check now** | (damaged drive, a file changed) The write is refused as today (checksum failures never overridable). The window offers "Back up the factory system again" only if the disk is still stock; otherwise it says the library's copy is damaged and suggests the second copy if the person made one. | `backup_unfit`, `image_bad` | |
| **Boot files missing** | Not a failure any more: `flash`, `identify` and `restore` fetch them into `cache/boot-files/` (pinned SHA-256) before looking for the box; offline with no copy: `boot_files_missing` with "Connect to the internet once". | `boot_files_missing` | |

## 7. What changes in the CLI

New commands:

| Command | Does | Writes to a box |
|---|---|---|
| `library init <dir>` | makes a library (`library.json`, the folders), tests hard links and the file size limit, refuses FAT32 | no |
| `library where` | the library in use and whether it is reachable | no |
| `library list` | the boards (key, last four, box, nickname, stock backup yes/no, on the disk now, last write), backups not linked yet, space used and saved | no |
| `library show <board>` | one board: ids, backups, firmware, history | no |
| `library adopt <folder>` | brings today's `Documents/SkyCtl Imager` folders in (5) | no |
| `library add <backup folder> [--board <key> --confirm <8 hex>]` | adds one backup folder; with `--board`, binds it by hand | no |
| `library bind <backup> --board <key> --confirm <8 hex>` | binds a legacy backup by hand | no |
| `library check [<board>]` | verifies every backup's checksums and the links, refreshes `last_checked_utc` | no |
| `library forget <backup>` | removes a backup (a link; the object when it was the last). Refuses the only stock backup of a board unless `--i-understand-no-way-back-to-factory` | no |
| `identify` | **detect the board first**: listens for every box kind of `boxes.json` at once; CM4: the rpiboot step (boot files fetched if missing), reads the second-stage serial and the metadata, waits for the gadget disk to appear (lists it, does not open it); RK3568: Loader mode, the ids of 3.1 (the Loader's reads need no admin rights, so the RK3568's partition table and release file are classified here). Looks the board up. Prints `result identify {box, board_key, last4, known, nickname, stock_backup, on_disk_now, plan:{backup, firmware, way_back}, token}` | no |

Changed:

- **Global `--library <dir>`** (env `SKYCTL_IMAGER_LIBRARY`; default the app's config pointer).
  Without a library every command behaves as today.
- **`flash --library <dir> --identified <token>`**: the gate of 3.3; the backup decision of 2;
  the firmware from the board's record (no `--firmware-from` needed); the history line. New
  flags: `--backup auto|always|never` (`auto` is 1.1's table; `never` is refused when there is no
  stock backup and the disk is stock), `--i-understand-no-way-back-to-factory`.
  `--backup-to`, `--backup` and `--firmware-from` stay for scripts and library-less runs.
- **`--identified <token>`**: `identify` leaves the CM4's gadget running and writes a short record
  in the state folder (board key, the disks seen before the rpiboot step, the gadget disk's id,
  size, model, serial, raw identity, the time). `flash` and `restore` accept that disk as "fresh
  after the rpiboot step" only if all of it still matches and it is less than 30 minutes old; they
  read the serial again from the gadget's USB device where it has one. This keeps the window's
  "one command per screen" model (no long-lived interactive session) and lets terminal users run
  `identify` then `flash`. Admin rights: `identify` touches only USB and the list of disks, so it
  needs none (on Windows the WinUSB binding of D6 covers it); `flash` asks once, as today.
  Because reading the disk needs those rights, **the classification of 2 is `flash`'s first,
  read-only step**, not `identify`'s: the Identified screen shows what the library last recorded
  ("SkyCtl OS 1.0, written 28 Dec"), and the run confirms it before deciding about a backup.
- **The `other` offer inside the run**: with `--backup auto`, a disk classified `other` is backed
  up. Before it starts, the run prints `prompt {code: "other_disk_backup", seconds: 10}` and
  counts down like the gate's pause (D16); the line `skip-backup` on stdin (or `--backup never`
  given up front) skips it and records that in the history. The window draws this as L07a.
- **The red case inside the run**: with no stock backup and a non-stock disk, the run stops
  before writing with `no_way_back_to_factory` unless the flag was given. For a known board without a
  stock backup the window knows this in advance and shows L07b before starting; for a new board it
  learns it from the error and shows L07b then, and runs again with the flag.
- **`restore --library <dir> --board <key> --stock`**: Back to the factory system (the board's factory system backup).
- **`backup`** writes format 2 into the library when `--library` is given, else format 1 as today.
- **Boot files and the rescue loader** are fetched when missing by the commands that need them
  (gap 3 of tonight); `boot-files` and `rescue-loader` stay as explicit commands.
- **`rpiboot.rs`** keeps the metadata it receives (`*KEY*VALUE*`) instead of dropping it, and
  `rpiboot_usb.rs` reads each stage's serial string. Both go out as an `info {code:
  "rpiboot_ids"}` event with the keys (values only in `identify`'s result, redacted in reports).
- **The gate** (`diskguard::DiskWriter::open`): `BackupProof` and `WriteLedger` give way to
  `StockProof` (3.3) when a library is used; the old path stays for `--backup`.
- New error codes: `library_missing`, `library_lost`, `library_full`, `two_boxes`,
  `board_changed`, `identity_conflict`, `no_way_back_to_factory`, `boot_files_missing`; new
  `next_code`s: `connect_library`, `choose_library`, `unplug_other_box`, `identify_again`.

Migration of the gate: a library-less `flash --backup <folder>` keeps the sector rule and the
ledger (so nothing a script does today breaks). The window always passes `--library`. After one
release with both, the window no longer offers a library-less CM4 or RK3568 run.

## 8. What changes in the window

- **First launch** asks for the library folder (L01) and offers to adopt `Documents/SkyCtl
  Imager`. "Choose the library folder..." stays in a small header menu afterwards.
- **"Which box" and "What to do" are gone from the main path.** The first screen is "Connect
  your box" (L02), which listens for both kinds; the box and the action follow from what appears
  and from the library. The left column's steps become: **Connect, Identified, System, Name and
  password, Go, Write, First start** (the Back up step appears only when the run will make one).
- **Settings collapse to one screen** (L05): name on the network (suggested unique, D5),
  password, SSH key row. Everything else is in **Advanced** (L08), a sheet over it with the
  defaults already set:

  | Advanced | Default | Where it comes from |
  |---|---|---|
  | Wi-Fi hotspot | **off**, "You can set it up later in SkyCtl" (the switch, name, password, country, band, channel as in window.md 4 when turned on) | owner, 2026-12-28 |
  | Antenna (CM4) | **External** | `boxes.json` `boot_config.antenna.default` |
  | USB 3 firmware (CM4) | **From your library** (read only: "renesas_usb_fw.mem, from the backup of 2026-12-12"); "Not available" with the reason otherwise | the board's record |
  | Backup | **Automatic**: "The factory system is backed up the first time a board is seen; our own systems are never backed up" (read only); for an `other` disk the offer's switch | 1.1, 2 |
  | Time zone | this computer's | window.md 4 |
  | Data partition (RK3568) | off until the pictures-erased tick | window.md 4 |

  "Remember these settings" (D10) stays and now also remembers "hotspot off".
- **The Go screen** (L06) replaces Confirm: a plain summary ("Write SkyCtl OS 1.0 to Pier box.
  The factory system backup is already in your library, so no backup is needed: about 10 minutes."), the one
  acknowledgement, the danger button.
- **The library view** (L10), from the header: boards (name, last four, box, what is on it, the
  stock backup and its last check), each board's backups and history, backups not linked yet,
  and the space: used, and saved by links ("Saved 412 MB by keeping identical files once"), or
  "This drive keeps plain copies".
- **Back to the factory system** (L09): one button on the Identified screen, one confirmation.
- **The SD-card path** (L11): one screen, three choices, Write.
- window.md's screens 01, 02a, 02b, 04a–04e and 09 are superseded; 05a (the photos for the pads),
  05b, 05c, 06, 07, 08a–08c, 10–16 stay, reached from the new steps.

## 9. Open questions (each with a recommendation)

1. **Does ZWO's stock system store a unit serial or model worth keeping?** For the owner; not
   investigated here (the stock backups hold Wi-Fi secrets and ZWO data and were not opened).
   *Recommendation*: if it does, keep it in `board.json` as `zwo_info` (display only, never a
   key), read by the same read-only readers as the firmware.
2. **What the CM4's ids really are on the owner's unit.** *Recommendation*: one read-only run on
   the unit as it is now (Nightbase on it): `identify --real-usb` that only logs the two stages'
   serial strings, the metadata keys and values, and the gadget disk's serial; then compare with
   `cat /proc/device-tree/serial-number` and the Ethernet MAC over SSH on the running Nightbase.
   If the second-stage string is the board serial, the key is settled. Nothing is written.
3. **The RK3568's hardware id.** *Recommendation*: a read-only probe in Loader mode on a unit:
   the USB iSerial string, `chip_info`, `flash_id`, `flash_info`, `capability`, and (if the
   capability is set) a vendor-storage read of the SN. Until one is proven unique, key RK3568
   boards by the GPT fallback, marked `"strength": "disk"`, and re-key with an alias when a
   hardware id is found.
4. **The factory system changed since its backup** (the person went back to it, used it, maybe
   took an update). *Recommendation*: offer a new stock backup, on by default, skippable; keep
   both (the history says which is newer; "Back to the factory system" uses the newest checked one); BOOT may
   dedup between them.
5. **Backups of our own systems made before this design** (tonight's Nightbase backup).
   *Recommendation*: adopt them as kind `ours`, show "Not needed" with a Delete button, never
   delete them by ourselves.
6. **Library on exFAT and FAT32.** *Recommendation*: refuse FAT32 (4 GB file limit); accept exFAT
   with plain copies and say so; suggest APFS or ext4 or NTFS in L01's help line, not as a
   requirement.
7. **A second copy of the stock backup.** It is the only way back to the factory system. *Recommendation*: the
   library view marks a stock backup "Only copy" until the person exports it
   (`library export <board> <dir>`, a later addition) and says once, on the done screen of the
   first backup, "Keep a second copy somewhere else".
8. **Firmware for a board with no stock backup.** The Renesas file is very likely identical on
   every unit. *Recommendation*: offer it from another board of the same box in the same library
   ("from Pier box's backup"), with a line that says so; or read it from the disk when the disk is
   one of ours and the seed already installed it (`/usr/lib/firmware/renesas_usb_fw.mem`).
   Never from anywhere outside the person's library.
9. **The SD-card path and the library.** *Recommendation*: no record per card (a card has no
   stable id through a USB reader: the serial is the reader's), no backup; the library is only
   where releases are kept when there is one.
10. **Format 2 for the RK3568?** There is no full backup on that box (the Loader serves 32 MiB).
    *Recommendation*: no change; the fingerprints move into the board's folder, with the history.
11. **The `--identified` token's lifetime.** *Recommendation*: 30 minutes, and invalid as soon as
    the gadget disk disappears; long enough to choose a system and type a password, short enough
    that a swapped board is unlikely, and the serial is read again anyway.
12. **Nicknames.** *Recommendation*: optional; the default is the box type and the last four of
    the serial ("ASIAIR Plus (CM4) ...91d2"); the window suggests nothing cleverer.
13. **Showing the serial.** *Recommendation*: the last four on screen, the full value only in
    `library show` and `board.json`; reports redact it; tests and mockups use invented ones.
