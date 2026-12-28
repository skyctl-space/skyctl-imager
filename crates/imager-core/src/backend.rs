//! Which USB back end a run uses: the one seam between the commands and the hardware.
//!
//! - `rockusb` (the RK3568 ASIAIR Plus): Rockchip Loader mode; writes named partitions through
//!   the guard. Compiled with the `rockusb` feature and used only on request.
//! - `sim`: the simulated box.
//! - **Whole-disk boxes are not implemented** (Nightbase's `rpi` flavour): the `asiair-plus-cm4`
//!   (rpiboot only makes the module's eMMC appear as a host disk; a full backup is required
//!   first) and the plain `raspberry-pi` (an SD card or USB SSD the person plugs into the
//!   computer). Both are one case: "write a whole image to a removable host disk, with strict
//!   disk identification and verify-by-read-back". They have `write_model: whole_disk`, no
//!   partition names and no write floor inside the disk. When they come they add a `Transport`
//!   whose devices are host disks (with an identification step that refuses the system disk and
//!   anything not removable or not matching), a backup module for the CM4, and a guard for the
//!   `whole_disk` model; the commands (`detect`, `info`, `plan`, `backup`, `flash`, `restore`,
//!   `verify`) and the event stream stay as they are. Until then [`transport_for`] answers
//!   `Unsupported` for them and `Guard::open` refuses any box that requires a backup.

use crate::boxdef::BoxDef;
use crate::device::Transport;
use crate::{Error, Result};

/// The real transport for a box, or why there is none. The caller decides whether the person
/// asked for the real back end at all (the CLI: `--real-usb` or `SKYCTL_IMAGER_USB=rockusb`).
pub fn transport_for(b: &BoxDef) -> Result<Box<dyn Transport>> {
    let kind = b.transport.as_ref().map(|t| t.kind.as_str()).unwrap_or("");
    match kind {
        "rockusb" => {
            #[cfg(feature = "rockusb")]
            {
                Ok(Box::new(crate::rockusb::RockusbTransport::new(b)))
            }
            #[cfg(not(feature = "rockusb"))]
            {
                Err(Error::NoBackend("this build has no USB back end (build with --features rockusb); use --sim for the simulated box".into()))
            }
        }
        "rpiboot" | "host_disk" => Err(Error::Unsupported("whole-disk boxes (Raspberry Pi CM4, plain Raspberry Pi) are not written yet".into())),
        _ => Err(Error::Unsupported(format!("{} cannot be written by this tool yet", b.name))),
    }
}
