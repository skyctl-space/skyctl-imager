# SkyCtl Imager: the window (design, 2026-12-28)

Status: **design only, nothing built.** Mockups: [docs/mockups/window-2026-12-28/](../mockups/window-2026-12-28/index.html)
(28 screens at 1100 x 760, HTML + PNG; `node build.mjs` then `node render.mjs` rebuilds them).
They supersede the screens of `docs/mockups/i01`–`i09` where they differ; the look (palette, type,
cards, the left step column, the danger button named for what it does) is kept from those and from
SkyCtl's `DESIGN.md` (night theme).

## 1. What the window is

- **The CLI is the product.** The window is a thin Tauri 2 shell (macOS, Windows, Linux) that
  spawns `skyctl-imager --json ...` as a child process, reads one JSON object per line from its
  stdout and draws it. It has no state machine of its own beyond "which screen, which choices"; it
  never opens a disk, a USB device or a bundle itself.
- **Every screen maps to a command.** Each screen shows, in a thin bar above the buttons, the
  command it runs (or will run next) and the last event: `RUNS skyctl-imager --json --box
  asiair-plus-cm4 backup ...  progress backup 41%`. Someone who knows the CLI can reproduce any
  step in a terminal; someone who does not can ignore the bar.
- **Nothing the CLI cannot do.** Where a screen needs something the CLI does not have yet, it is
  listed under [CLI gaps](#6-cli-gaps-what-the-window-needs-that-the-cli-does-not-have-yet) and
  marked `PROPOSED` in the mockup. The window is not built before those land in the CLI.
- **One decision per screen.** No scrolling walls: the window is 1100 x 760 (minimum 960 x 680)
  and nothing scrolls except a list that is long by nature (disks, fingerprints). A greyed control
  is dashed and says why under it, never only in a tooltip. One ember button per screen; the
  destructive one is the filled danger red and is named for what it does ("Erase the box and write").
- **Plain words.** "Download mode", "Maskrom", "nRPIBOOT", "seed" appear only with a sentence that
  says what they mean.

The bundled CLI is a Tauri sidecar (`externalBin`), the same binary that ships alone; the window
checks `skyctl-imager --version` at start and refuses to run a CLI of another version.

## 2. How the window talks to the CLI

| CLI output | The window |
|---|---|
| `info` | the current step's log line (the newest under the heading); all of them in "Save a report" |
| `warning` | a yellow note with a triangle on the current screen |
| `prompt {code}` | a screen or a state of one, by `code`: `short_nrpiboot` (05a/05b), `enter_loader_mode` (05c), `insert_card` (05d), `enter_maskrom` (15b), `remove_nrpiboot` and `card_ready` (13), `box_restarting`, `rescue_done` |
| `ack_required {flag, acknowledgements}` | never seen in practice: the window collects the same acknowledgements as ticks first and passes the flag. If it ever arrives, the window shows the list as ticks and runs the command again with the flag |
| `plan {items}` | the "Written / Never touched" lines of the confirmation |
| `progress {phase, done_bytes, total_bytes, bytes_per_sec, parts}` | one row per phase, one bar; time left = (total - done) / a 10-second average of `bytes_per_sec`, rounded to "about N min"; a phase not started shows its estimate from section 3 |
| `result {command, ...}` | the end of the step; the fields fill the next screen (backup folder, disk id, SHA-256) |
| `error {code, message, next}` | a failure screen (section 5): the `message` as the red block's title, `code` small under it, `next` verbatim as "What the tool says", plus the window's own checklist for that code and one button |
| exit code | 0 done, 1 failed, 2 not acknowledged / settings / backup required, 3 no box: the window trusts the last event and uses the exit code only when there was none (a crash: "The tool stopped without saying why", with the last 50 lines of stderr in the report) |

The window never parses `message` or `next` to decide anything: decisions use `code` only.

### Where things are kept

| What | Where | Notes |
|---|---|---|
| Backups (CM4) | `Documents/SkyCtl Imager/Backups/<box>-<UTC stamp>-<id>/` (CLI default; `--out` to change) | the window offers "Show in Finder/Explorer" and "keep a second copy elsewhere" |
| Fingerprints (RK3568) | `Documents/SkyCtl Imager/Fingerprints/` | same |
| Boot files (CM4), rescue loader | `Documents/SkyCtl Imager/Boot files`, `.../Rescue loader` | downloaded by `boot-files` / `rescue-loader` the first time they are needed, checked by SHA-256 |
| The person's settings for one write | `settings.json` in a new private temporary folder (0700, file 0600), passed with `--settings`, **deleted when the command ends** (also after a failure; on start the window removes any left by a crash) | holds the password **hash** and the hotspot password |
| Remembered settings | the app's config folder (`~/Library/Application Support/app.skyctl.imager/`, `%APPDATA%\app.skyctl.imager\`, `~/.config/app.skyctl.imager/`), `settings.json` | name, time zone, country, band, channel, antenna, hotspot name, the chosen SSH public keys. **Never** the login password, its hash, or the hotspot password (open question 5) |
| Reports | only when "Save a report" is pressed: the events of the run as JSON lines, with passwords and hashes never in them (the CLI does not print them) | |

## 3. The flows

Left column: the box, the action, the system, then the numbered steps of this flow (done = green
tick, now = ember bar, failed = red "!"). Back always goes one screen back while no command runs.

### 3.1 ASIAIR Plus (CM4): install

| # | Screen | Mockup | Runs | Ends when |
|---|---|---|---|---|
| 1 | Which box | 01 | `boxes` | the person picks |
| 2 | What to do (Install, Back up only, Put a backup back) | 02a | nothing | |
| 3 | Which system | 03 | `plan --offline <bundle>` (verify_bundle progress) | `result plan` with `needs_backup`, `opens_case` |
| 4 | Your settings: General, Login, Wi-Fi hotspot, Advanced (tabs, each with a tick when valid) | 04a–04d | `hash-password` when the password field is left (gap 2) | all four valid |
| 5 | Open the box and connect it | 05a | nothing until "Look for the box" | |
| 5 | (OS asks for administrator rights) | 06 | `backup --real-usb --real-disks --out <Backups>` starts | |
| 5 | Looking for the box: two enumerations | 05b | the same `backup` run: `prompt short_nrpiboot`, `info` lines | `info "Disk ... will be used"` |
| 6 | Backing up | 07 | the same run: `progress backup`, then `verify_backup` | `result backup {folder}` |
| 7 | Is the backup good enough | 08a / 08b | `backup-check <folder>` (gap 4) | every check passes; otherwise 08b and no way forward but another backup |
| 8 | Erase the box and write | 09 | nothing until the danger button; then (OS prompt) `flash <bundle> --backup <folder> --settings <tmp> --i-understand-disk-erased --real-usb --real-disks` | |
| 8 | Writing, reading back | 11, 12 | the same run: `verify_backup`, `verify_bundle`, rpiboot `info`s, `write`, `read_back` | `result flash` |
| 9 | Written and checked; how to find it | 13 | (`prompt remove_nrpiboot`) | Done |

**Why two runs (backup, then flash) and not `flash --backup-to`:** the backup gate (step 7) must be
seen and passed before the person is asked to accept the erase, and `--backup-to` would put the
gate in the middle of one run. The cost is a power cycle between the two (the CM4 needs a fresh
rpiboot step for each command), which the confirmation (09) asks for in one line. Open question 3.

**Honest times** (from the real run of 2026-12-28, macOS, USB 2): backup 31.3 GB in about 15 min
(about 35 MB/s) plus about 3 min to check; checking the backup again before the write about 3 min;
writing 6.5 GB and reading it back about 10 min (write speed is an estimate until measured). The
board is USB 2 only: a USB-C to USB-C cable or a USB 3 port changes nothing, and the prepare
screen says so.

**What the person sees of macOS:** the module's eMMC appears as "mmcblk0 Media" (on Linux
"RPi-MSD"); macOS mounts its BOOT and ASIAIR volumes and may show "The disk you inserted was not
readable by this computer". Screens 05a and 05b tell the person: press **Ignore**, never
Initialize. (The CLI unmounts the volumes itself.)

### 3.2 ASIAIR Plus (RK3568): install (flash only)

| # | Screen | Mockup | Runs |
|---|---|---|---|
| 1–3 | Box, What to do (Install, Fingerprint only, Rescue), System | 01, 02b, 03 | `boxes`, `plan --offline` |
| 4 | Your settings; Advanced has the **pictures erased** tick (sets `data.format`), the antenna greyed ("only the CM4 has one"), and Wi-Fi firmware "Not available" with its reason | 04a–c, 04e | |
| 5 | Download mode (reset button) | 05c | `plan <bundle> --settings <tmp> --real-usb` (`prompt enter_loader_mode`, then `plan`, nothing written) |
| 6 | **No way back**: the three acknowledgements as ticks and typing "I understand" | 10 | nothing |
| 7 | Writing (fingerprint first, then write, read back, reset) | like 11 | `flash <bundle> --settings <tmp> --i-understand-no-way-back --real-usb` |
| 8 | Done: the box restarts by itself; find it over Ethernet | like 13 | `prompt box_restarting` |

The fingerprint is taken by `flash` before its first write; the done screen shows where it is and
asks to keep a copy elsewhere. The partial read-back ("bytes the download mode cannot read back")
is said in one plain line.

### 3.3 Raspberry Pi 4 / 5

Box, What to do (Install only), System, Your settings (Advanced: antenna greyed, data format greyed
"the card is erased anyway", no firmware needed), **Which card or drive** (05d: `disks
--real-disks`, every disk listed, the ineligible greyed with the CLI's `reasons[].message`; no
default), Erase and write (`disk_erased` tick; `flash --disk <id exactly as listed>`), Done (`prompt
card_ready`: eject, put it in the Pi, Ethernet, `nightbase.local`).

### 3.4 Other actions

- **Back up only (CM4):** 05a, 06, 05b, 07, then 08a/08b as a report (no write offered), done.
- **Put a backup back (CM4):** choose the backup folder (the window lists `Backups/` and runs
  `verify <folder>` on the chosen one), 16 (one tick, `disk_erased`), 05a with "power off and on",
  06, then `restore <folder> --i-understand-disk-erased`, progress like 11, done with
  `remove_nrpiboot`.
- **Fingerprint only (RK3568):** 05c, then `fingerprint`; done shows the folder.
- **Rescue (RK3568 only):** 15a (choose this unit's fingerprint: `verify <folder>`; `rescue-loader`
  if the loader is missing), the three rescue acknowledgements (same pattern as 10), 15b
  (`rescue --fingerprint <folder> --i-understand-rescue`: `prompt enter_maskrom` is the left
  picture, a placeholder until there are photos; progress `rescue_write`, `rescue_verify`), then
  "Take the short off, close the case, put the box in download mode" with a button to the
  install flow. No fingerprint: the screen says **ZWO is needed** and offers nothing else
  (`zwo_needed`). The CM4 has no rescue: its "rescue" is Put a backup back (02a says so).

## 4. Your settings (like Raspberry Pi Imager's customisation)

Written into Nightbase's first-boot seed (`nightbase/docs/seed-format.md`, `settings.json`
format 1). Tabs: **General**, **Login**, **Wi-Fi hotspot**, **Advanced**.

| Field | Seed | Default | Rule (as Nightbase checks it) |
|---|---|---|---|
| Name on the network | `hostname` | `nightbase` (remembered value if saved) | lower-case letters, digits, `-`, up to 63; the help says "answers at `<name>.local`" |
| Time zone | `timezone` | **this computer's** zone (badge "From this computer") | a zone name |
| User | (fixed) | `astro`, greyed: "Fixed by Nightbase" | |
| Password | `login.password_hash` | empty | hashed **on this computer** by the CLI (yescrypt `$y$`); the plain password lives only in the window's memory until hashed, never in a file, never remembered |
| SSH public keys | `login.authorized_keys` | `~/.ssh/id_ed25519.pub` (then `id_ecdsa`, `id_rsa`) **offered as a ticked row**, with its file name, so the person sees it; "Add a key file", "Paste a key" | OpenSSH public key lines only |
| (none of the two) | | a yellow note: "the user stays locked; only SkyCtl's web page reaches the box" | |
| Hotspot on | presence of `hotspot` | Yes | |
| Hotspot name | `hotspot.ssid` | empty, placeholder `Nightbase-Field` | 1–32 bytes |
| Hotspot password | `hotspot.psk` | empty | 8–63 printable ASCII; never remembered |
| Country | `hotspot.country` | **this computer's region** | ISO 3166 two letters |
| Band | `hotspot.band` | 5 GHz (`a`) | `a` or `bg` |
| Channel | `hotspot.channel` | Automatic | open question 6 |
| Wi-Fi antenna (CM4 only) | `boot.antenna` | **External** for the ASIAIR Plus (CM4) (owner, 2026-12-28: this board has an external antenna); greyed on the others | takes effect at the box's **second** start: the done screen and the tab say so |
| Format the data partition | `data.format` | RK3568: **off until the person ticks** "I have copied the pictures off" (04e); CM4 and Pi: greyed, "not needed: the whole disk is erased and the image brings an empty data partition" | |
| Firmware from the backup | `firmware/<name>` | CM4: `renesas_usb_fw.mem` (USB 3), found by the backup gate; RK3568: Broadcom Wi-Fi/Bluetooth files, not available (no backup, open question 2); Pi: none | never downloaded, never bundled |

"Remember these settings on this computer" (in the footer of the settings screens, ticked by
default, with "never the passwords" under it) saves the non-secret fields; next time they are
pre-filled and marked "Saved".

## 5. Administrator rights, per platform

Reading or writing a whole disk needs administrator rights everywhere; USB to the RK3568 or to the
CM4's ROM needs it on Linux without a udev rule. Principles: **the OS asks, the window never sees
or stores a password, one prompt per command that needs it**, at the moment that command starts
(06). Cancelling the prompt is not an error screen: the step stays where it was, "Nothing was read
or written".

| Platform | How the elevated command is started | Events back to the window | Notes |
|---|---|---|---|
| macOS | Preferred: the CLI opens the disk through `/usr/libexec/authopen` (the system shows its own password dialog for that one device; Raspberry Pi Imager does this), so the CLI itself is never root; it needs a `--disk-fd`-style hand-over inside the CLI (gap 5). Fallback: run the CLI with `osascript ... with administrator privileges`, events through a named pipe | stdout (authopen) or the pipe | rpiboot over USB needs no rights on macOS |
| Windows | `ShellExecuteEx` with the `runas` verb: the UAC prompt | an elevated process cannot write to the window's stdout: the CLI writes its events to a named pipe the window created (`--events-pipe \\.\pipe\skyctl-imager-<random>`, gap 5) | raw disks are `unsupported` in the CLI today (gap 6). The RK3568 and the CM4's ROM need WinUSB bound (Zadig, or a signed INF later): the window detects "found but no driver" and explains it |
| Linux | `pkexec skyctl-imager ...` with a polkit action shipped in the .deb (`app.skyctl.imager.write`, `auth_admin`, no "keep"); the AppImage falls back to pkexec's generic action | stdout passes through pkexec | for USB only (RK3568), a udev rule (`2207:350a`, `0a5c:2711`) installed by the .deb avoids any prompt |

No `auth_admin_keep`, no sudo timestamp, no helper daemon left running: every write asks again.
Open question 4.

## 6. CLI gaps: what the window needs that the CLI does not have yet

The window is a wrapper; each of these is a CLI change first (with its own tests), then the screen.

1. **The seed is not Nightbase's.** `imager-core/src/seed.rs` writes `SKYCTL-SEED` (512-byte
   header) with `Settings {system, wifi_name, wifi_password, country, hostname, admin_password,
   user_name, user_password, ssh_key}`; Nightbase reads `NIGHTBASE-SEED` (4096-byte header) with
   `settings.json` format 1 (`hostname`, `timezone`, `login.password_hash`,
   `login.authorized_keys`, `hotspot.{ssid,psk,country,band,channel}`, `boot.antenna`,
   `data.format`) and refuses a plain password. `--settings` should take Nightbase's
   `settings.json` as it is (plus the box id) and build Nightbase's seed byte for byte as
   `nightbase-seed make` does.
2. **`hash-password`**: reads a password on stdin, prints `result {hash}` (yescrypt). The window
   never writes a plain password to a file.
3. **Firmware from the backup**: `seed::build_disk(b, s, &[])` passes no firmware. The CLI must
   read the backup (`backup.img.zst`: partition table, the ext4 root) and put the files the box's
   `firmware` list names into the seed, and say which it found.
4. **The backup gate, `backup-check <folder>`** (or `verify --gate`): today `backup_proof` checks
   the checksum and the box id only. Needed, as `result {checks: [{id, ok, severity, message,
   next}]}` and an error `backup_unfit` (exit 2) that `flash --backup` also raises: it reads back
   (checksums); same box and unit; its partition table parses; **it looks like ZWO's stock system**
   (expected partitions and files, and not a Nightbase disk: no `seed` partition); the firmware
   the seed needs is in it (a warning, not a refusal, when not `required`); the stock antenna
   setting (ZWO's `config.txt`) for the default. Exact "stock" signature: open question 1.
5. **Elevation plumbing**: `--events-pipe <name>` (Windows, and the macOS fallback) and the macOS
   `authopen` path for the disk; or an `--elevate` flag that does all of it inside the CLI, so a
   terminal user gets the same single prompt (open question 4).
6. **Windows raw disks**: `disks`, `backup`, `flash`, `restore` answer `unsupported` on Windows.
7. **The `next` of a whole-disk `disconnected`/`usb`/`verify`** talks of the RK3568's reset button.
   It should say, for the CM4: power the box off and on (the short stays) and run the same command;
   the backup is untouched. The mockup 14c shows that wording.
8. **Writing again after a failed write**: the backup is tied to the unit by a hash of what the
   disk reports **and its first two sectors**; after a write that stopped half-way, sector 0 has
   changed, so `flash --backup` refuses ("make a new backup") and a new backup would be of a
   half-written disk. Needed: a unit identity that survives a write (the MSD gadget's serial, the
   eMMC CID if the gadget exposes it), or a record in the backup folder of "a write of this unit
   started at <time>" that lets the same backup be used to write again. Without it 14c's "Write
   again" cannot work.
9. **Cancel**: `cancel()` is always false. The window's Stop needs the CLI to stop cleanly on
   SIGINT / Ctrl-Break (`error cancelled`), deleting a partial backup, never mid-write.
10. **Prompt and progress codes for the rpiboot step**: the two enumerations are `info` lines
    today; the window needs stable codes (`rpiboot_rom_seen`, `rpiboot_files_served`,
    `rpiboot_disk_seen`) to draw 05b without parsing text. A `warning` with code
    `macos_unreadable_dialog` when the volumes are mounted would let the window time the Ignore
    note.
11. **`next` as a code too**: `error {next_code}` (`retry`, `power_cycle_and_retry`,
    `make_backup`, `show_disks`, `contact_zwo`) so the window's one button is chosen by code, not
    by reading `next`.
12. **The CM4's disk model**: `boxes.json` asks for `RPi-MSD`; macOS reports "mmcblk0 Media"
    (the real run of 2026-12-28 had it accepted, so check that main matches the build that ran).

## 7. Failures (each a screen: what happened, "Nothing was written" when true, one button)

| Code | When | Window's button | Mockup |
|---|---|---|---|
| `no_box` / `no_disk` (exit 3) | nothing appeared in time | Look again (same command) | 14a |
| `maskrom` | an RK3568 in Maskrom during install | "This box needs the rescue" (to 15a) | |
| `refused` | disk not eligible, changed, two candidates | Choose the disk again | 14b |
| `backup_required` / `backup_unfit` (proposed) | no backup, or one that fails the gate | Choose another backup / Back up now | 08b |
| `disconnected`, `usb` | cable or power lost | Write again (same command), or Put the backup back (CM4) | 14c |
| `verify` | read-back differs | Write again; after two, "try another cable or port" | like 14c |
| `image_bad` | bundle or backup damaged | Choose another file | |
| `zwo_needed`, `wrong_unit`, `fingerprint_bad` | rescue cannot help | Use another copy of the fingerprint / Contact ZWO | |
| `cancelled` | Stop pressed | back to the step, "Nothing was written" | |
| `no_backend`, `unsupported` | a build or platform without that path | the reason, no retry | |

## 8. Open questions for the owner

1. What exactly makes a backup "look like ZWO's stock system" (partitions, files, versions)? Can we take the signature from your backup of 2026-12-28?
2. RK3568: with no backup, the Broadcom Wi-Fi/Bluetooth firmware cannot come from one, so the box has no hotspot. Accept Ethernet-only, let the person point at a folder with the files, or read them from the box another way?
3. CM4 install as two runs (backup, power cycle, flash) with the gate in between, or one run with `--backup-to` and the gate inside it?
4. Elevation: should the CLI own it (`--elevate`, same for terminal users), or the window (authopen / UAC + pipe / pkexec)?
5. Remembered settings: never store the password hash and the hotspot password (asked every time), or keep the hash (not the plain password) when the person ticks "remember"?
6. Hotspot channel: does Nightbase accept the seed without `channel` (automatic), or must the window pick one per band?
7. Is there a hotspot on/off choice, or is the hotspot always set (Nightbase: no `hotspot` = no hotspot)?
8. "Write another box": should a second unit reuse the settings but force a new name (two boxes called `nightbase` on one network clash on `.local`)?
9. Where do bundles come from in the window: only a file the person picked, or a list of published releases (download, then `verify`)?
10. Day theme for the window (it is used indoors at a desk), the night theme only, or both? The red theme is not planned.
11. Windows: ship a WinUSB driver package for the RK3568 and the CM4's ROM, or send people to Zadig?
12. Keep the RUNS bar visible for everyone, or behind a "Show the commands" toggle?
13. The CM4 antenna default "External": confirm it from ZWO's `config.txt` in your backup (does it have `dtparam=ant2`?).
14. Should the done screen offer to look for the box on the network (mDNS) and say "found at nightbase.local" when it answers?
