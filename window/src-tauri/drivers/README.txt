Raspberry Pi's USB driver installer for the CM4 (ASIAIR Plus, case-open kind)

rpiboot_setup.exe in this folder is Raspberry Pi's installer, unmodified, byte for byte
(usbboot release windows-v1.1, SHA-256 4f700ef27909a543051270153ac238f48dee91736ecfa558b6c94f1184d66c15).
It is not made by SkyCtl and Raspberry Pi does not endorse SkyCtl Imager. SkyCtl Imager runs it only when
you ask, the first time a CM4 needs the driver; Windows asks you to accept the driver itself.

The installer as a whole is under the GNU GPL version 3; it holds usbboot (Apache-2.0), libwdi (LGPL),
Cygwin's DLL and libusb 1.0 (LGPL). Their licence texts are in the licenses folder next to this file.
The source code is at the original repository, under GPL-3 section 6(d):
https://github.com/raspberrypi/usbboot/tree/windows-v1.1 (commit 61c482663c9b2a61ee86ba491f131ba4ca90e4ea).
The sources of libwdi, Cygwin and libusb are listed in NOTICE.md of SkyCtl Imager.
