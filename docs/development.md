# Development

Moved from the README.

## Running

```sh
cargo run -p skyctl-imager-cli -- --sim loader info
cargo run -p skyctl-imager-cli -- --json --sim loader plan ./bundle
cargo run -p skyctl-imager-cli -- --sim loader --sim-disk /tmp/box.disk flash ./bundle --i-understand-no-way-back
```

`--sim` takes `loader` (plugged in), `late` (appears after 300 ms, to see the prompt),
`maskrom`, `maskrom-corrupt` (the boot chain is gone; for `rescue`), `maskrom-stuck` (the loader does not start) or `none`. `--sim-disk FILE` keeps the simulated disk between runs;
`--sim-fail-write-after BYTES` pulls the simulated cable. Fingerprints go to
`Documents/SkyCtl Imager`; `SKYCTL_IMAGER_HOME=<folder>` moves them.

### The real USB back end (untested on hardware)

```sh
cargo run -p skyctl-imager-cli --features rockusb -- --real-usb info
```

It uses the [`rockusb`](https://crates.io/crates/rockusb) crate (Collabora, MIT/Apache-2.0) on
`nusb`: flash info, read, write (through the guard), reset. It never sends an erase or a reset to
Maskrom; the one loader download is `rescue`'s (Maskrom areas 0x471 and 0x472). Linux needs a udev rule for `2207:350a` (`packaging/linux/99-skyctl-imager.rules`, or root); Windows needs
WinUSB bound to the device (Zadig). The RK3568's stock loader serves reads only below sector
0x10000 (32 MiB) and answers past it with `0xCC` filler: that is why the fingerprint stops there,
and why the read-back after a write covers only what lies below it.

## Layout

| Path | What |
|---|---|
| `crates/imager-core` | `rescue.rs` and `loader.rs` (the Maskrom rescue and Rockchip's pinned loader), box definitions (`boxes/boxes.json`, data), GPT, the write guard, the unit fingerprint, bundles, the seed, flashing, the simulated box, the real Rockchip back end (`--features rockusb`), the transport seam (`backend.rs`); the whole-disk path: `hostdisk*.rs` (the disks of this computer), `diskguard.rs` (the rules and the only writer), `diskbundle.rs` (Nightbase's manifest), `wholedisk.rs` (backup, flash, restore), `rpiboot.rs` + `rpiboot_usb.rs` (`--features rpiboot`), `bootfiles.rs` (pinned boot files), `simdisk.rs` (file-backed fake disks) |
| `crates/imager-cli` | the `skyctl-imager` program and its tests (they run the program against the simulated box) |
| `parked/` | the first version's Tauri window and page, not built; see `parked/README.md` |
| `docs/mockups` | the approved screens, with a note on what no longer applies |

## Tests

```sh
cargo test --workspace   # the safety rules, and every command driven as a program on the simulated box and simulated disks
```
