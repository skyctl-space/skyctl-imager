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
   release. A beta (`-betaN`) is **not** marked pre-release, like the main SkyCtl project.

## What a release contains

| File | For |
|---|---|
| `skyctl-imager-<version>-x86_64-unknown-linux-gnu.tar.gz` | Linux, x86-64 |
| `skyctl-imager-<version>-aarch64-unknown-linux-gnu.tar.gz` | Linux, arm64 (a Raspberry Pi 4/5) |
| `skyctl-imager-<version>-aarch64-apple-darwin.tar.gz` | macOS, Apple silicon |
| `skyctl-imager-<version>-x86_64-apple-darwin.tar.gz` | macOS, Intel |
| `skyctl-imager-<version>-universal-apple-darwin.tar.gz` | macOS, both (made with `lipo`) |
| `skyctl-imager-<version>-x86_64-pc-windows-msvc.zip` | Windows |
| `SHA256SUMS` | checksums of all of the above |

Each archive holds one folder with `skyctl-imager` (or `.exe`), `README.md`, `LICENSE` and
`NOTICE.md`. The binaries are built with `--features rockusb,rpiboot` (the real USB back ends,
still off at run time unless `--real-usb` is given). There is no system library to install: the
USB code is pure Rust.

**The binaries are unsigned** (owner's decision): macOS Gatekeeper and Windows SmartScreen will warn.
Signing and notarization of the macOS binaries are built and wait for the Apple secrets ([releasing-macos-signing.md](releasing-macos-signing.md)); without them the macOS binaries stay unsigned.

## Trying the build without a release

Run the **Release** workflow by hand (Actions, Release, Run workflow, or
`gh workflow run release.yml`). It builds everything and uploads the archives and `SHA256SUMS`
as workflow artifacts (`archive-*`, `dry-run-release-files`); it creates no release and needs no tag.

## Later

Windows needs the WinUSB driver bound to the Rockchip loader (`2207:350a`) and the CM4's boot ROM
(`0a5c:2711`): the person installs Raspberry Pi's own signed driver once (`docs/windows.md`); we sign and bundle nothing. Linux's udev rules are `packaging/linux/99-skyctl-imager.rules` (a `.deb` should install them). The window
(Tauri: `.dmg`, `.msi`, `.AppImage`) is not in these releases yet.
