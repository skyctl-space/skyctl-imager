# Which download?

Moved from the README.

**Intel Macs are not supported:** SkyCtl Imager is built and tested for Apple silicon Macs only.

Every [release](https://github.com/skyctl-space/skyctl-imager/releases) (betas and release candidates too) names each file `SkyCtl-Imager-<version>-<System>-<Kind>`. **You want the window app unless you know you want the command line.** The Mac builds are signed with a Developer ID and notarized by Apple: open the .dmg, drag the app to Applications and open it (macOS checks it with Apple the first time, so be online). The Windows builds are **unsigned** (SmartScreen: "More info", then "Run anyway"). Downloaded a Mac window app before 1.0.0-rc1 (beta.5 included)? Right-click, Open once.

| Your computer | Window app (double-click) | Command line only |
|---|---|---|
| Windows 10 or 11 | `...-Windows-Installer.exe` (or `...-Windows-Portable.zip`, no install) | `...-Windows-CommandLine.zip` |
| Mac (Apple silicon) | `...-macOS-App.dmg` | `...-macOS-CommandLine-AppleSilicon.tar.gz` |
| Linux x86-64, Debian or Ubuntu | `...-Linux-App-amd64.deb` (installs the udev rule) | `...-Linux-CommandLine-x86_64.tar.gz` |
| Linux x86-64, any | `...-Linux-App-x86_64.AppImage` (install the udev rule by hand: `packaging/linux`) | same |
| Linux arm64 (a Raspberry Pi) | not built | `...-Linux-CommandLine-arm64.tar.gz` |

The Windows installer also carries Raspberry Pi's own USB driver installer, for the CM4 (ASIAIR Plus, case-open kind); see [docs/windows.md](windows.md) and [NOTICE.md](NOTICE.md).
