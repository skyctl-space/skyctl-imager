# What has run on real hardware

Moved from the README.

Said plainly, so nobody trusts more than was tried (2027-01-01).

| | Result |
|---|---|
| Windows 10 installer (`...-Windows-Installer.exe`, beta.2) | **Ran and installed** (owner's own PC). |
| CM4 (ASIAIR Plus, case open) seen by Windows, pads shorted | Windows listed "BCM2711 Boot" under Other devices with Code 28 (no driver). Beta.2's window kept "Listening" and never offered the driver step: **a bug, fixed in beta.3** (the driver step is now shown within seconds; a faked device list is in the tests). |
| CM4 with WinUSB bound **by hand** (Device Manager, Update driver, Let me pick, Universal Serial Bus devices, WinUSB Device) | **Worked** on Windows 10: the module was detected as BCM2711 Boot and the window found it. |
| Raspberry Pi's driver installer (`rpiboot_setup.exe`) binding the driver | **Did not bind it** on that first Windows 10 try (why is not known: it may have run without the box connected). Beta.3 insists on the box being connected, checks afterwards that WinUSB is bound, and shows the by-hand steps if not. |
| The CM4 written from the window (beta.3, Windows 10) | **Worked twice** (2027-01-01): the driver step, the administrator (UAC) prompt, the write, and the first boot of SkyCtl OS beta.6. The Wi-Fi country chosen by hand (the second time) arrived. Found and fixed in beta.4: the country guessed from the language, the USB 3 firmware left behind, the box name changed, the hotspot not started (that one in SkyCtl). |
| The CM4 backed up from the window | Not checked. |
| macOS app (beta.3) | **Opened** on a Mac. Writing a Raspberry Pi SD card failed with a wrong Full Disk Access message: fixed in beta.4, not yet tried again. |
| Linux `.deb` and AppImage, the udev rule | Not yet tried on a real machine. |
