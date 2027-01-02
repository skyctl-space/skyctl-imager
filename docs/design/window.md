# SkyCtl Imager: the window (design, 2026-12-28)

Status: **the CLI side is built (gaps 5, 9, 10, 11, 13 and the 10-second pause, see section 6); the window is built in `window/`.** Mockups: [docs/mockups/window-2026-12-28/](../mockups/window-2026-12-28/index.html)
(31 screens at 1100 x 760, HTML + PNG; `node build.mjs` then `node render.mjs` rebuilds them).
**Proposed change (2026-12-28, not built):** [library.md](library.md) puts a library and "detect the board first" in front of this flow and simplifies the settings; where it is approved it supersedes screens 01, 02a, 02b, 04a–04e and 09.
They supersede the screens of `docs/mockups/i01`–`i09` where they differ; the look (palette, type,
cards, the left step column, the danger button named for what it does) is kept from those and from
SkyCtl's `DESIGN.md`.

## Decisions (owner, 2026-12-28)

| # | Question | Decision | Where |
|---|---|---|---|
| D1 | CM4 install: two runs or one? | **One run with the gate inside**: back up, check the backup meets expectations, and only then erase and write. No power cycle in between; a failed check stops the run before anything is written. | 3.1; screens 09, 05a–08c, 11–13 |
| D2 | Who asks for administrator rights? | **The CLI**, with `--elevate`: the macOS authorization prompt, Windows UAC, Linux pkexec. It asks only for the disk step, once per run, and keeps streaming JSON to the window. Terminal users get the same behaviour. | 5; screen 06 |
| D3 | RK3568 Wi-Fi without a backup | Nightbase ships Rockchip's public rkwifibt firmware (AP6256), so the hotspot needs no backup. | 04e |
| D4 | Where systems come from | **A list of releases plus a file.** The window lists the published releases for the chosen box, downloads one and checks the release's SHA-256. "Use a file..." stays. | 3, gap 13; screen 03 |
| D5 | Two boxes named the same | **Suggest a unique name**: the box type plus a short suffix (`asiair-cm4-7f3a`). "Write another box" never reuses the last name silently. | 4; 04a, 13 |
| D6 | Windows USB driver | **Raspberry Pi's own driver, installed once by the person** (owner, 2026-12-29). `rpiboot_setup.exe` from github.com/raspberrypi/usbboot (release `windows-v1.1`) binds WinUSB to `0a5c:2711` (and the other Raspberry Pi boot IDs) through libwdi (`wdi-simple -t 0`), which is what our `nusb` back end opens. SkyCtl Imager bundles, signs and installs nothing. When the box is listed but cannot be opened, the CLI answers `usb_driver_missing` and the window shows the steps and a button to Raspberry Pi's installer page. **Rockchip `2207:350a` on Windows is out of scope**: no driver, no support; the RK3568 is written from a Mac or Linux computer. | 5; `docs/windows.md` |
| D7 | Theme | Follow the computer's light or dark setting, with SkyCtl's palette in both. | 01-day, 04a-day |
| D8 | RUNS bar | **Off by default**; "Show the commands" in the left column turns it on. | every screen (06, 07, 08b, 08c, 11 show it on) |
| D9 | After the write | The Done screen looks for `<name>.local` for a few minutes and says "found at ...", with an "Open SkyCtl" button. | 13 |
| D10 | Remembered settings, hotspot on/off | "Remember these settings" keeps the name, time zone, country, hotspot name, home network name and SSH keys. It never keeps the password hash, the hotspot password or the home network password. Hotspot on/off is a switch on the Wi-Fi tab. | 4; 04a–04d |
| D11 | CM4 antenna | **External**, confirmed (`dtparam=ant2` in the stock `config.txt`). | 04d |
| D12 | What "meets expectations" means | It is being built in the CLI: Imager [PR #7](https://github.com/skyctl-space/skyctl-imager/pull/7) (in progress). | 6 gap 4; 08a, 08b |
| D13 | Hotspot channel | `channel` is optional in Nightbase's seed (`seed.py` on main). Without it, Nightbase uses 36 on 5 GHz and 6 on 2.4 GHz. The window leaves it out unless the person picks one. `band` must be one of the box's `hotspot_bands`. | 4; 04c |
| D14 | A backup that fails its expectations | It **can** still be used, but very explicitly. The CLI takes `--i-understand-backup-unexpected` plus `--confirm-unexpected <first 8 hex of the backup identity>` (PR #7). On screen: "Stop" stays the primary action, and a small "Use it anyway..." link opens a red confirmation (08c). It has one tick per failed check and a field to type the 8-character code; "Erase with this backup" is greyed until all are done. **Checksum, size and identity failures are never overridable**, and for them the link is absent. | 08b, 08c |
| D15 | Where to short nRPIBOOT | Photos of the owner's own unit (serial sticker blurred, no metadata) show the spot: the board's corner, next to the corner screw and beside the microSD slot (J2), on the side away from the 12 V sockets. **A bent paper clip does the job**; a jumper lead is the hands-free option. Unplug the 12 V before touching the board, and touch no other pads. | 05a; `ui-assets/cm4/` |
| D16 | Pause between a passed check and the write | **Keep the 10-second pause, with Stop**, after the backup passes its check and before anything is erased. The erase was already confirmed before the run started. | 08a; gap 9 |

The seed mismatch (gap 1) and local password hashing (gap 2) are being fixed in the Imager failsafe PR (#7): the CLI will write Nightbase's exact seed format.

## 1. What the window is

- **The CLI is the product.** The window is a thin Tauri 2 shell (macOS, Windows, Linux) that
  spawns `skyctl-imager --json ...` as a child process, reads one JSON object per line from its
  stdout and draws it. It has no state machine of its own beyond "which screen, which choices";
  it never opens a disk, a USB device or a bundle itself.
- **Every screen maps to a command.** With "Show the commands" on, a thin bar above the buttons
  shows the command the screen runs (or will run next) and the last event. The mockup index lists
  that command under every screen.
- **Nothing the CLI cannot do.** Where a screen needs something the CLI does not have yet, it is
  listed under [CLI gaps](#6-cli-gaps) and marked `PROPOSED` in the mockup.
- **One decision per screen.** No scrolling walls: the window is 1100 x 760 (minimum 960 x 680).
  A greyed control is dashed and says why. There is one ember button per screen, and the
  destructive one is the filled danger red, named for what it does.
- **Plain words.** "Download mode", "Maskrom", "nRPIBOOT" and "seed" always come with a sentence
  that says what they mean.

The bundled CLI is a Tauri sidecar (`externalBin`), the same binary that ships alone. The window
checks `skyctl-imager --version` at start and refuses a CLI of another version.

## 2. How the window talks to the CLI

| CLI output | The window |
|---|---|
| `info` | the current step's log line; all of them in "Save a report" |
| `warning` | a yellow note with a triangle |
| `prompt {code}` | a screen or state, by `code`: `short_nrpiboot` (05a/05b), `enter_loader_mode` (05c), `insert_card` (05d), `enter_maskrom` (15b), `remove_nrpiboot` / `card_ready` (13), `box_restarting`, `rescue_done` |
| `ack_required` | not expected: the window collects the acknowledgements as ticks first and passes the flag; if it arrives anyway, it shows them as ticks and runs again |
| `plan {items}` | the lines of the confirmation |
| `progress {phase, ...}` | one row per phase and one bar. Time left = remaining bytes / a 10-second average of `bytes_per_sec`, shown as "about N min" |
| `result {command, ...}` | the end of the step; its fields fill the next screen |
| `error {code, message, next}` | a failure screen: `message` as the title, `code` under it, `next` verbatim, the window's checklist for that code, and one button |
| exit code | used only when no last event came (a crash): "The tool stopped without saying why", with stderr in the report |

Decisions use `code` only; the window never parses `message` or `next`.

### Where things are kept

| What | Where | Notes |
|---|---|---|
| Releases | `Documents/SkyCtl Imager/Releases/` | checked against the release's SHA-256 |
| Backups (CM4) | `Documents/SkyCtl Imager/Backups/<box>-<stamp>-<id>/` | "Show in Finder/Explorer"; advise a second copy |
| Fingerprints (RK3568) | `Documents/SkyCtl Imager/Fingerprints/` | same |
| Boot files, rescue loader | `Documents/SkyCtl Imager/Boot files`, `.../Rescue loader` | downloaded when needed, pinned SHA-256 |
| Settings for one write | `settings.json` in a new private temporary folder (0700, file 0600), deleted when the command ends; stale ones removed at start | holds the password **hash**, the hotspot password and the home network password |
| Remembered settings | the app's config folder (`app.skyctl.imager`) | name, time zone, country (only one the person chose), hotspot name, SSH public keys; **never** a password or a hash (D10) |
| Reports | only on "Save a report" | events as JSON lines; no secrets (the CLI never prints them) |

## 3. The flows

The left column shows the box, the action, the system, then the numbered steps (done = green
tick, now = ember bar, failed = red "!"), then the "Show the commands" switch.

### 3.1 ASIAIR Plus (CM4): install, one run (D1)

| # | Screen | Mockup | Runs |
|---|---|---|---|
| 1 | Which box | 01 | `boxes` |
| 2 | What to do (Install, Back up only, Put a backup back) | 02a | |
| 3 | Which system: releases or a file | 03 | `releases`, `download`, `plan --offline` (gap 13) |
| 4 | Your settings: General, Login, Wi-Fi hotspot, Advanced | 04a–04d | `hash-password` (gap 2) |
| 5 | Confirm: the summary and the two acknowledgements; nothing is erased unless the backup passes | 09 | |
| 6 | Open the box, short the pads (photos, paper clip) | 05a | the run starts on "Look for the box": `flash <release> --backup-to <Backups> --settings <tmp> --i-understand-disk-erased --elevate --real-usb --real-disks` |
| 6 | Looking for the box (two enumerations) | 05b | the same run |
| 6 | Permission for the disk (the CLI's own `--elevate`) | 06 | the same run |
| 7 | Backing up and reading back | 07 | the same run: `backup`, `verify_backup` |
| 8 | The backup gate | 08a (passes: writing starts after a 10 s pause that can be stopped) / 08b (stops: `backup_unfit`, nothing written) / 08c (use it anyway, D14) | the same run; 08c starts `flash --backup <folder> --i-understand-backup-unexpected --confirm-unexpected <code>` |
| 9 | Writing, reading back | 11, 12 | the same run: `write`, `read_back` |
| 10 | Written; found at `<name>.local` | 13 | `prompt remove_nrpiboot`, then an mDNS lookup by the window (D9) |

**Honest times** (real run of 2026-12-28, macOS, USB 2): the backup takes about 15 min for
31.3 GB (about 35 MB/s), plus about 3 min to read it back. The check takes under a minute.
Writing 6.5 GB and reading it back takes about 10 min (an estimate until measured). In all, about
35 minutes. The board is USB 2 only, so a faster cable or port changes nothing.

**macOS:** the eMMC appears as "mmcblk0 Media" ("RPi-MSD" on Linux). macOS mounts BOOT and
ASIAIR and may say the disk is not readable: **Ignore**, never Initialize (05a, 05b).

### 3.2 ASIAIR Plus (RK3568): install (flash only)

| # | Screen | Mockup | Runs |
|---|---|---|---|
| 1–3 | Box, What to do (Install, Fingerprint only, Rescue), System | 01, 02b, 03 | |
| 4 | Your settings. Advanced has the pictures-erased tick (`data.format`). The antenna is greyed. Wi-Fi firmware is "in the system" (D3). | 04a–c, 04e | |
| 5 | Download mode | 05c | `plan <release> --settings <tmp> --real-usb` |
| 6 | No way back: three ticks plus typing "I understand" | 10 | |
| 7 | Writing (fingerprint first) | like 11 | `flash <release> --settings <tmp> --i-understand-no-way-back --real-usb` |
| 8 | Done; find it | like 13 | `prompt box_restarting` |

### 3.3 Raspberry Pi 4 / 5

Box, What to do, System, Your settings (antenna and data format greyed with reasons), then
**Which card or drive** (05d: `disks --real-disks`, ineligible disks greyed with the CLI's reasons,
no default). Then Erase and write (`disk_erased`; `flash --disk <id> --elevate`), and Done
(`card_ready`, then the lookup).

### 3.4 Other actions

- **Back up only (CM4):** 05a, 05b, 06, 07, then the gate's result as a report. No write.
- **Put a backup back (CM4):** choose the folder (`verify <folder>`), then 16 (one tick), then
  05a, 05b and 06, then `restore <folder> --i-understand-disk-erased --elevate`.
- **Fingerprint only (RK3568):** 05c, then `fingerprint`.
- **Rescue (RK3568 only):** 15a (this unit's fingerprint, `verify`, `rescue-loader`), then the
  three rescue acknowledgements, then 15b (`rescue --fingerprint <folder> --i-understand-rescue`).
  It ends with "Take the short off, close the case, use download mode". With no fingerprint:
  the rescue cannot help (`zwo_needed`; we know of no other way to repair the box).

## 4. Your settings (like Raspberry Pi Imager's customisation)

Written into Nightbase's first-boot seed (`settings.json` format 1, `docs/seed-format.md`).

| Field | Seed | Default | Remembered |
|---|---|---|---|
| Name on the network | `hostname` | **suggested unique**: box type plus four letters (`asiair-cm4-7f3a`, `asiair-rk-…`, `pi-…`); a new suggestion for "Write another box" (D5). A board written before gets **the name it was last given** instead (the window keeps it by board key in `board_hostnames.json`, only valid names are read), so a reflashed box keeps its address; still editable | yes, by board |
| Time zone | `timezone` | this computer's | yes |
| User | (fixed `astro`) | greyed | |
| Password | `login.password_hash` | empty; hashed by the CLI on this computer (yescrypt) | **never** |
| SSH public keys | `login.authorized_keys` | `~/.ssh/id_ed25519.pub` (then ecdsa, rsa) offered as a ticked row | yes |
| Hotspot on | presence of `hotspot` | a switch, on (D10) | yes |
| Hotspot name | `hotspot.ssid` | placeholder `Nightbase-Field` | yes |
| Hotspot password | `hotspot.psk` | empty; 8–63 printable ASCII, no backslash | **never** |
| Home Wi-Fi on | presence of `wifi.networks` (one entry, never more: a box knows one home network plus its hotspot; a starting value the person can change later in SkyCtl's Settings) | a switch in Advanced, off. Sent only to an image whose manifest lists `wifi_networks`; otherwise the run warns once (`home_wifi_unsupported`) and the network is left out | yes (on/off) |
| Home network name | `wifi.networks[0].ssid` | empty; 1–32 bytes | yes |
| Home network password | `wifi.networks[0].psk` | empty; 8–63 printable ASCII or 64 hex, shown or hidden on request; WPA2/WPA3 personal only (no open network) | **never** |
| Country | `hotspot.country`, and `wifi.country` with a home network | **empty**: the person chooses (a legal radio setting; the language says nothing about where the box will be used). A country chosen on an earlier run is pre-filled (remembered with `country_chosen`; one saved without it is ignored). The computer's time zone may be shown as a one-tap suggestion, never filled in | yes, once chosen |
| Band | `hotspot.band` | 5 GHz (`a`) when the box's `hotspot_bands` has it; otherwise greyed with the reason | yes |
| Channel | `hotspot.channel` | **left out** ("Nightbase's default": 36 on 5 GHz, 6 on 2.4 GHz) unless chosen (D13) | yes |
| Antenna (CM4 only) | `boot.antenna` | **External** (D11); takes effect from the second start | yes |
| Format data partition | `data.format` | RK3568: off until the pictures-erased tick; CM4 and Pi: greyed, not needed | |
| Firmware from the backup | `firmware/<name>` | CM4: `renesas_usb_fw.mem` from the backup of the same run; RK3568: none needed (D3); Pi: none | |

## 5. Administrator rights, per platform (D2, D6)

The CLI asks, with `--elevate`, and only for the disk step: one prompt per run, at the moment the
disk is opened (06), after the box is found. Events keep flowing to the window on the same stdout.
The window never sees a password, and nothing stays elevated after the run.

| Platform | `--elevate` does | USB |
|---|---|---|
| macOS | The system authorization prompt for the one device: `/usr/libexec/authopen` hands the opened disk to the CLI, so the CLI itself is not root. | rpiboot needs no rights |
| Windows | UAC for a small elevated helper (the same binary: `--elevated-helper`, which runs only itself) that runs the whole disk command and passes its events back through a private file, as on macOS and Linux (the whole run is elevated, not only the open; no pipe). | The person installs Raspberry Pi's `rpiboot_setup.exe` once (WinUSB for the CM4 ROM `0a5c:2711`, D6); the window says so, with a link, when the box cannot be opened (`usb_driver_missing`). Rockchip `2207:350a`: not supported on Windows. |
| Linux | `pkexec` for the disk-only helper, under a polkit action shipped in the .deb (`auth_admin`, no keep). The AppImage uses pkexec's generic action. | The .deb installs udev rules for both IDs, so USB needs no prompt |

Cancel at the prompt: "Nothing was read or written", and the step can be tried again.

## 6. CLI gaps

1. **Seed format.** Nightbase's exact seed: **in progress in PR #7**.
2. **`hash-password`** (stdin to `result {hash}`, yescrypt): local hashing, **in progress in PR #7**.
3. **Firmware from the backup** into the seed: **in progress in PR #7**.
4. **The backup gate** with `checks: [{id, ok, overridable, message, next}]`, the error
   `backup_unfit`, and the override flags `--i-understand-backup-unexpected` and
   `--confirm-unexpected <8 hex>` (D14): **in progress in PR #7**. The window also needs, per
   failed check, whether it is overridable (checksum, size and identity never are).
5. **`--elevate`** on every command that opens a disk, as in section 5 (D2). **Done on macOS (osascript prompt) and Linux (pkexec)**: the CLI relaunches itself with rights and relays the events (`elevate {asking|granted|denied}`; `elevation_denied`). Differences from section 5: the whole disk run is elevated (the prompt comes first, before the box is looked for), not only the open, and not through `authopen`; the files it makes are given back to the person. **Windows (done, never run on a real Windows computer when written):** the program asks UAC (`ShellExecuteExW`, verb `runas`) to run itself as a hidden helper (`--elevated-helper <spec>`); the helper runs the real command as its child and the events come back through the output file as on the other systems. "No" at the prompt is `elevation_denied`. No files are given back by hand (the folders' own permissions apply), and an elevated terminal needs no prompt.
6. **Windows raw disks** (done in the core: `hostdisk_win.rs`, `winfacts.rs`, `alignio.rs`; never run on a real Windows computer when written): `disks`, `backup`, `flash` and `restore` use `\\.\PhysicalDriveN`.
7. **The `next` of a whole-disk `disconnected`/`usb`/`verify`** speaks of the RK3568's reset
   button. For the CM4 it should say: power off and on with the pads shorted, then write again
   with the backup of the run (14c).
8. **Writing again after a failed write**: the unit identity hashes the first two sectors, so after
   a half-finished write `flash --backup` refuses. It needs an identity that survives a write, or
   a "write started" record in the backup folder. Without it, 14c's "Write again" cannot work.
9. **Cancel** (done): SIGINT/SIGTERM, the line `cancel` on stdin, or the file named by `SKYCTL_IMAGER_CANCEL_FILE` give `error cancelled` at the next chunk (never inside a sector), delete a partial backup, and say in `next` whether any byte was written. The gate's pause (`--gate-pause`, default 10) is a cancel point; `gate_tick` events count it down.
10. **Stable codes** (done: `info`/`warning` carry `code`) **for the rpiboot stages** (`rpiboot_rom_seen`, `rpiboot_files_served`,
    `rpiboot_disk_seen`) and a `macos_unreadable_dialog` warning.
11. **`next_code`** (done) on errors (`retry`, `power_cycle_and_retry`, `make_backup`, `show_disks`,
    `contact_zwo`) so the button is chosen by code.
12. **The CM4's disk model**: `boxes.json` asks for `RPi-MSD`; macOS reports "mmcblk0 Media" (see
    PR #5).
13. **Releases** (D4, done): `releases` (the list for a box from the releases of `skyctl-space/nightbase` and `skyctl-space/skyctl-os`, a bundle being an asset `*<box id>*.tar` whose SHA-256 is the asset's `digest` or a sibling `.sha256` asset; none published = an empty list) and `download <system>/<tag>` (with progress events and a SHA-256 check), into `Releases/`.

## 7. Failures

| Code | When | Window's button | Mockup |
|---|---|---|---|
| `no_box` / `no_disk` (exit 3) | nothing appeared in time | Look again | 14a |
| `maskrom` | an RK3568 in Maskrom during install | "This box needs the rescue" | |
| `refused` | disk not eligible, changed, two candidates | Choose the disk again | 14b |
| `backup_unfit` (PR #7) | the backup fails its expectations; nothing written | **Stop** (primary), Install with an earlier backup, small link "Use it anyway..." when every failed check is overridable | 08b, 08c |
| `backup_required` | no backup | back to the install | |
| `disconnected`, `usb` | cable or power lost | Write again with the run's backup (gap 8), or Put the backup back | 14c |
| `verify` | read-back differs | Write again; after two, "try another cable or port" | like 14c |
| `image_bad` | release, bundle or backup damaged | Download again / choose another file | |
| `zwo_needed`, `wrong_unit`, `fingerprint_bad` | rescue cannot help | Use another copy | |
| `cancelled` | Stop pressed | back to the step, "Nothing was written" | |
| `no_backend`, `unsupported` | a build or platform without that path | the reason, no retry | |

## 8. Open questions

All of the first round are decided (above). Left:

1. Write speed on the CM4 over USB 2 is an estimate: measure it on the next run.
2. The RK3568 and Maskrom pictures are still drawings; photos like the CM4's would help.
