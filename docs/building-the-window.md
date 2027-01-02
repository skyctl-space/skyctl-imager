# Building the window

The window (`window/`) is a Tauri 2 shell and a small TypeScript page. It runs
`skyctl-imager --json ...` as a child process and draws its events; it never opens a disk, a USB
device or a bundle itself. Design: [design/window.md](design/window.md), mockups:
[mockups/window-2026-12-28/](mockups/window-2026-12-28/index.html).

```
window/
  src-tauri/   the shell (Rust): runs the CLI, keeps the remembered settings, writes the one-run
               settings.json (0700 folder, 0600 file), finds <name>.local, opens things
  ui/          the page (TypeScript, no framework): src/model.ts (events -> state, pure),
               src/commands.ts (screen -> command line), src/views.ts (the screens),
               src/app.ts (what each click does), app.css (the mockups' stylesheet)
  test-support/fake-cli.mjs   a stand-in for the CLI that speaks the event contract
  scripts/e2e.mjs             flows end to end in Chromium with a stand-in shell
  scripts/shots.mjs           every screen next to its mockup
```

## A local .app for the macOS hand test

```sh
source '/Volumes/Extreme Pro/sunrust/.local/env.sh'       # toolchains on the external disk
export CARGO_TARGET_DIR='/Volumes/Extreme Pro/sunrust/.local/target-imager-window'
scripts/build-window-macos.sh
```

It builds the command line (release, `rockusb` and `rpiboot` back ends), tests and builds the page,
builds the shell with the page embedded, puts both in `SkyCtl Imager.app` (the CLI is
`Contents/MacOS/skyctl-imager`, next to the window's own binary) and copies it to
`/Volumes/Extreme Pro/imager-testkit/window/` (`OUT=<folder>` to change). It is **unsigned**: the
first time, right-click the app and choose Open. The window refuses a command line of another
version (it runs `skyctl-imager --version` at start), so build both from the same commit.

Needs Rust, Node 22 or newer, and Xcode's command line tools. Linux and Windows build the shell
(`cargo build` in `window/src-tauri`), but only the macOS bundle is scripted for now.

## Checks

```sh
cd window
npm ci
npm run check          # tsc
npm test               # the page's state and command logic (node:test)
npm run build          # esbuild -> ui/dist
node scripts/e2e.mjs   # needs Chromium: CHROMIUM_PATH=<chrome binary> (playwright-core)
node scripts/shots.mjs # screens vs mockups -> docs/screens/library-window/ (the library mockups; needs CHROMIUM_PATH)
E2E_ONLY='L07a' node scripts/e2e.mjs   # run the flows whose name contains the text
cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

`.github/workflows/window.yml` runs the page checks, the shell's fmt, clippy and tests (macOS and
Linux), and builds the unsigned .app.

## Test hooks (not for people)

| Variable | Effect |
|---|---|
| `SKYCTL_IMAGER_CLI` | the command line to run (default: `skyctl-imager` next to the window) |
| `SKYCTL_IMAGER_ANY_VERSION` | accept a command line of another version |
| `SKYCTL_IMAGER_SIM_ARGS` | arguments that replace `--real-usb --real-disks --elevate`, for example `--sim-disks /path/spec.json`: the window then runs against simulated disks |
| `SKYCTL_IMAGER_HOME` | where Backups, Releases and Fingerprints live (default `Documents/SkyCtl Imager`) |
| `SKYCTL_IMAGER_TEST_SCREEN` | draw one mockup's screen from fixtures (for example `08c`); no command is run |

## What the window keeps

* `Documents/SkyCtl Imager/{Releases,Backups,Fingerprints,Reports}`: the CLI's and the window's files.
* The app config folder (`app.skyctl.imager`): `remembered.json` with the name, time zone, the country (only one the person chose),
  hotspot name, band, antenna and SSH public keys. A password, a password hash or the hotspot
  password is never written, whatever the page sends (`store.rs` drops every other key, and a test
  pins it).
* A private temporary folder per run with `settings.json`, removed when the command ends; leftovers
  are removed at start.

## The contract with the command line

The window decides by `code` and never parses `message` or `next`. It relies on:

* `verify <bundle> --on-disk|--disk <id> --settings <file>` (reads the disk, compares, ejects; result `verify_disk`), `check-access <paths>` (result `access {ok, elevated, error, fix}`), `flash ... --firmware-from <stock backup folder>`.
* Events `run_plan {steps[{code,message}]}`, `phase {code, state, message, expect, elapsed_secs}`, `wait {code, elapsed_secs, limit_secs}` (the countdown), `next_steps {steps[]}`, `gate {existing}` (a `--backup` folder's checks, no pause), `info disk_selected {disk}`, `warning firmware_missing` (ask for the stock backup), error `written_not_checked` (`next_code` `eject_then_boot_or_verify`: offer Verify) and `unreadable` (the system's privacy controls).
* `releases --box <id> [--dir <folder>] [--local]` (each release carries `downloaded` and `path` when its bundle is in the folder and its SHA-256 was checked; `--local` lists only those, with no network; when GitHub cannot be reached the result has `offline: true`, `errors`, and the library's versions with `local_only: true`) and `download <id> --dir <folder>` (an interrupted download is continued with a Range request; the whole file is checked before it is put in place), `plan --offline <bundle>`,
  `hash-password` (the password on standard input), `disks`, `verify <folder>`, `rescue-loader`.
* Events `info`/`warning` with a `code`, `prompt` (`gate_pause` with `seconds`), `gate_tick
  {remaining}`, `gate {passed, identity8, checks[{id, ok, overridable, message}]}`, `elevate
  {state}`, `progress {phase}` (`backup`, `verify_backup`, `write`, `read_back`, `download`,
  `rescue_write`, `rescue_verify`), `result`, `error {code, message, next, next_code}`.
* An `info` with code `backup_started`, `backup_done` or `backup_checked` carries `folder` (the
  backup's folder, needed for "Write again" and the override); a `backup` result carries `folder`.
* `cancel\n` on standard input stops the run at a safe point (`error cancelled`).

## Reading an external drive with `--elevate` (macOS)

The bundle (8 GB), the backups (31 GB) and the boot files can sit on `/Volumes/...`. The elevated copy
(`osascript ... with administrator privileges`) is not the terminal, and macOS's privacy controls
(Removable Volumes, Full Disk Access) apply to a root process too. The window therefore does not
trust it: before a run whose inputs are on `/Volumes`, it runs `check-access --elevate <those paths>`
once (one administrator prompt, reads the start, middle and end of each file) and shows a screen
with what to switch on (System Settings > Privacy & Security > Full Disk Access > SkyCtl Imager,
then quit and open the app again) and buttons that open the right pane (`open_privacy_pane`:
`full_disk` or `removable`, nothing else). The answer is kept for the session and the same paths.
The small inputs (settings, boot files) are still copied into the private folder by the person's own
copy (`stage_for_elevation`); the big ones are read where they are. Not verified on a real Mac (it
needs the administrator prompt): see the pull request for what is known and the fallbacks (copy the
files to the internal disk, or `sudo skyctl-imager ...` without `--elevate`).

## Where a new backup goes

The window never picks a default folder for a new backup (the internal disk may be full). On Confirm the person chooses "Back up into" a folder; the path (only the path) is remembered as `backup_to` and passed as `--backup-to <folder>` (or `backup --out <folder>`). Before the run starts the shell command `free_space(path)` (`df -Pk` on macOS and Linux; unknown on Windows, where the CLI's own checks apply) is compared with the box's disk size plus 5% (32.9 GB for the CM4); with less room the run does not start and the window says so.

## Boot files and the run logs

- **Boot files.** Before any CM4 run the window itself runs `skyctl-imager --json boot-files [--dir <folder>]` (nothing is downloaded when the files are already there and check by SHA-256), shows what it fetched, and then starts the run that was asked for. Offline, or with the files missing, the failure has its own screen (`no_backend` with a boot-files cause: "The boot files could not be downloaded" / "are missing"), never "This build cannot do that". In Advanced a folder that already has the files can be chosen; its path is remembered (`boot_files`) and passed as `--boot-files <folder>`.
- **Logs.** Every run is written to one file, `<UTC stamp>-<command>.log`: the exact command line, every event of the command line (`out`), its standard error (`err`) and its exit code. Passwords and password hashes are redacted (keys containing `password`, `secret`, `token` or `psk`, and crypt hashes in any text); what is typed on standard input is never logged. The last 50 files are kept. Folder: macOS `~/Library/Logs/SkyCtl Imager`, Windows `%LOCALAPPDATA%\SkyCtl Imager\Logs`, Linux `$XDG_STATE_HOME/skyctl-imager/logs` (default `~/.local/state/skyctl-imager/logs`); `SKYCTL_IMAGER_LOGS` overrides it. "Open the logs folder" is on every error screen and next to Help.

## Every plan item ends

Every item of a `run_plan` ends done, skipped (with a reason) or failed; none stays blank. A step that is not run emits `{"event":"phase","code":...,"state":"skipped","message":...,"reason":"already checked at 19:12 (1 h ago)","checked_unix":...}` (the backup's checksums when they were verified within 12 hours; the two USB boot steps when `--disk` names a module that is already there). Text mode prints "Checking the backup... already checked at 19:12 (1 h ago), skipped". The window ticks the item and shows "Skipped: <reason>"; after a failure the running item shows failed and the later ones "not run". `narration_cli.rs` walks every JSON run it makes and fails if a plan item never ended.
