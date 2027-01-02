# Releasing SkyCtl Imager

**Tagging is done only on the owner's word.** An agent or contributor prepares the pull request
(steps 1 and 2); the owner says when to tag.

## Cutting a release

1. **Bump the version** in `[workspace.package]` of `Cargo.toml` (for example `1.0.0-beta4`), run
   `cargo build` so `Cargo.lock` follows, and merge that through a pull request. The release
   refuses a tag that does not match this version.
2. **Write the notes** in `docs/release-notes/v<version>.md` (for example
   `docs/release-notes/v1.0.0-beta4.md`) in the same pull request. If the file is missing, GitHub's
   generated notes are used.
3. **Check main is green** (the `CI passed` job).
4. **Tag** (owner only): `git tag v1.0.0-beta4 && git push origin v1.0.0-beta4`.
5. `release.yml` builds every target, makes the archives and `SHA256SUMS`, and creates the GitHub
   release. A tag with a hyphen (`v0.1.0-beta.1`) is marked **pre-release**.

## What a release contains

| File | For |
|---|---|
| `SkyCtl-Imager-<version>-Windows-Installer.exe` | **Windows window app**, installs for your user (unsigned; carries Raspberry Pi's USB driver installer for the CM4) |
| `SkyCtl-Imager-<version>-Windows-Portable.zip` | Windows window app, no install |
| `SkyCtl-Imager-<version>-Windows-CommandLine.zip` | Windows, command line only |
| `SkyCtl-Imager-<version>-macOS-App.dmg` | **macOS window app** (Apple silicon only; signed and notarized) |
| `SkyCtl-Imager-<version>-macOS-CommandLine-AppleSilicon.tar.gz` | macOS, command line only, Apple silicon only |
| `SkyCtl-Imager-<version>-Linux-App-amd64.deb` | **Linux window app** (Debian, Ubuntu; installs the udev rule) |
| `SkyCtl-Imager-<version>-Linux-App-x86_64.AppImage` | Linux window app, no install (the udev rule by hand) |
| `SkyCtl-Imager-<version>-Linux-CommandLine-x86_64.tar.gz` | Linux x86-64, command line only |
| `SkyCtl-Imager-<version>-Linux-CommandLine-arm64.tar.gz` | Linux arm64 (a Raspberry Pi 4/5), command line only |
| `SHA256SUMS` | checksums of all of the above |

The release notes (`docs/release-notes/v<version>.md`) start with `## In short`, which holds the same
table as "which download to pick", then `## Before you update`. The Linux window app is x86-64 only. **Intel Macs are not supported**: nothing is built or tested for them, and the table says "Apple silicon" (the macOS command line archive is `...-macOS-CommandLine-AppleSilicon.tar.gz`).

Each command-line archive holds one folder (named with the target) with `skyctl-imager` (or `.exe`), `README.md`, `LICENSE` and
`NOTICE.md`. The binaries are built with `--features rockusb,rpiboot` (the real USB back ends,
still off at run time unless `--real-usb` is given). There is no system library to install: the
USB code is pure Rust.

**The Windows binaries are unsigned** (SmartScreen warns). The macOS binaries are signed with the Developer ID and notarized ([releasing-macos-signing.md](releasing-macos-signing.md)); the bare command line is not stapled, so it needs the internet once on its first run; without the Apple secrets a macOS build stays unsigned.

## Trying the build without a release

Run the **Release** workflow by hand (Actions, Release, Run workflow, or
`gh workflow run release.yml`). It builds everything and uploads the archives and `SHA256SUMS`
as workflow artifacts (`archive-*`, `dry-run-release-files`); it creates no release and needs no tag.

## Later

Windows needs the WinUSB driver bound to the Rockchip loader (`2207:350a`) and the CM4's boot ROM
(`0a5c:2711`): the person installs Raspberry Pi's own signed driver installer once (it is bundled unmodified in the Windows installer, `docs/windows.md`); we build and sign no driver. A `.dmg` and an arm64 Linux window app are not built.
