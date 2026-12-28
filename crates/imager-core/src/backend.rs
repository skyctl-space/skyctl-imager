//! Which USB back end a run uses: the one seam between the commands and the hardware.
//!
//! - `rockusb` (the RK3568 ASIAIR Plus): Rockchip Loader mode; writes named partitions through
//!   the guard. Compiled with the `rockusb` feature and used only on request.
//! - `sim`: the simulated box.
//! - **Whole-disk boxes** (Nightbase's `rpi` flavour: the `asiair-plus-cm4`, the plain
//!   `raspberry-pi`) do not use a [`Transport`]: they write a disk of the host computer. See
//!   `hostdisk.rs`, `diskguard.rs` and `wholedisk.rs`, and `rpiboot.rs` for the step that makes
//!   the CM4's eMMC appear as such a disk. [`transport_for`] answers `Unsupported` for them.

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
        "rpiboot" | "host_disk" => Err(Error::Unsupported("whole-disk boxes are written through host disks, not a USB transport (see wholedisk.rs)".into())),
        _ => Err(Error::Unsupported(format!("{} cannot be written by this tool yet", b.name))),
    }
}
