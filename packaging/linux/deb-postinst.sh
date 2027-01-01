#!/bin/sh
# SkyCtl Imager's .deb: the udev rule was just installed; make the running udev use it.
set -e
if command -v udevadm >/dev/null 2>&1; then
  udevadm control --reload 2>/dev/null || true
  udevadm trigger --subsystem-match=usb 2>/dev/null || true
fi
exit 0
