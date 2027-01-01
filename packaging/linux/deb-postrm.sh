#!/bin/sh
# SkyCtl Imager's .deb: the udev rule is gone; make the running udev forget it.
set -e
if command -v udevadm >/dev/null 2>&1; then
  udevadm control --reload 2>/dev/null || true
fi
exit 0
