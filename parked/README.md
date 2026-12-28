# Parked

`app/` (the Tauri window) and `ui/` (its page) come from the first version of SkyCtl Imager,
which had its own walkthrough state machine around a mandatory backup. That state machine is
gone: **the command line is now the product** (`crates/imager-cli`) and the window will be a
thin wrapper that spawns it and renders its `--json` events.

This folder is **not part of the workspace, is not built and does not compile** against the
current core. It stays only as the reference for the screens (with `docs/mockups`) until the
wrapper is written; do not extend it.
