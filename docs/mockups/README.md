# Mockups

The approved mockups of SkyCtl Imager (2026-12-26). **They predate the decisions of 2026-12-27**
and are kept as the look the window will have once it is a thin wrapper over the command line.
What no longer applies:

- The mockups of a backup over the network (i03, i04) are not built and never will be: nothing
  in this project talks to ZWO's update service or relies on a jailbreak.
- i08 and i09 show a backup step and "restore the box's own software". The ASIAIR Plus (RK3568)
  is flash only: no backup is made, and without a backup there is no way back to the factory system. The
  window will show the three acknowledgements the CLI lists (`ack_required`) instead.

The window of 2026-12-28 (a thin Tauri wrapper over the command line, all three boxes, the backup
gate, failures and rescue) is in [window-2026-12-28/](window-2026-12-28/index.html), with its design in
[docs/design/window.md](../design/window.md). Where it differs from i01 to i09, it wins.

The library and detect-first flow of 2026-12-28 (one library folder, boards keyed by a hardware
serial, no backups of our own systems, the short path to "Go", the SD-card path on one screen) is
in [library-2026-12-28/](library-2026-12-28/index.html), with its design in
[docs/design/library.md](../design/library.md). It is a proposal, not built; where it differs
from window-2026-12-28, it says so.
