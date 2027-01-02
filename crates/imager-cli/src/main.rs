//! `skyctl-imager`: every step of writing a box is a subcommand. The window that comes later
//! only spawns this program and renders its `--json` events. See `out.rs` for the events and
//! the exit codes.

mod cancel;
mod disk;
mod elevate;
mod identify;
mod libcmd;
mod libflow;
mod out;
mod preflight;
mod releases;
mod vcache;

use clap::{Args, Parser, Subcommand};
use out::Out;
use serde_json::json;
use skyctl_imager_core::boxdef::{self, BoxDef, WriteModel, ack_text};
use skyctl_imager_core::bundle::{self, Bundle};
use skyctl_imager_core::device::{Device, Transport, UsbMode};
use skyctl_imager_core::guard::{self, Acknowledged, Planner};
use skyctl_imager_core::loader::{self, LoaderImage};
use skyctl_imager_core::rescue::{self, RescueAck};
use skyctl_imager_core::seed::Settings;
use skyctl_imager_core::sim::{SimTransport, SimWorld};
use skyctl_imager_core::{Error, Result, fingerprint, flash};
use std::io::{BufRead, IsTerminal};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const ACK_FLAG: &str = "--i-understand-no-way-back";

#[derive(Parser)]
#[command(
    name = "skyctl-imager",
    version,
    about = "Write SkyCtl or the plain base onto an astronomy box. The ASIAIR Plus (RK3568) is flash only over USB; the CM4 ASIAIR Plus and a plain Raspberry Pi are written as whole disks (the CM4 after a full backup)."
)]
struct Cli {
    /// One JSON object per line on stdout instead of text (progress, prompts, results, errors).
    #[arg(long, global = true)]
    json: bool,
    /// The box (see `boxes`).
    #[arg(long = "box", global = true, default_value_t = boxdef::default_id().to_string())]
    box_id: String,
    /// EXPERT: use a local image bundle that has no signature (`manifest.json.sig`), for a development image you built yourself, when this Imager has a signing key built in. A wrong signature is never accepted. Without a built-in key (an unsigned build) nothing is checked and this changes nothing. See docs/signing.md.
    #[arg(long, global = true, alias = "allow-unsigned-bundle")]
    allow_unsigned_local: bool,
    /// Seconds to wait for the box to show up in download mode (default 120; `detect` does not wait).
    #[arg(long, global = true)]
    wait: Option<u64>,
    /// Use the real USB back end (needs a build with `--features rockusb`). Never used otherwise.
    #[arg(long, global = true, env = "SKYCTL_IMAGER_REAL_USB")]
    real_usb: bool,
    /// Use the simulated box: loader (plugged in), late (appears after 300 ms), maskrom, none;
    /// for `rescue`: maskrom-corrupt (the boot chain is gone) and maskrom-stuck (the loader does not start).
    #[arg(long, global = true, value_name = "SCENARIO")]
    sim: Option<String>,
    /// The simulated box's disk is kept in this file between runs.
    #[arg(long, global = true, value_name = "FILE", requires = "sim")]
    sim_disk: Option<PathBuf>,
    /// Use simulated host disks described by this JSON file (whole-disk boxes): every disk is a file.
    #[arg(long, global = true, value_name = "FILE", conflicts_with = "sim")]
    sim_disks: Option<PathBuf>,
    /// Use the real disks of this computer (whole-disk boxes). Never used otherwise. Needs administrator rights.
    #[arg(long, global = true, env = "SKYCTL_IMAGER_REAL_DISKS")]
    real_disks: bool,
    /// The folder holding Raspberry Pi's checked boot files for the CM4 (default: where `boot-files` puts them).
    #[arg(long, global = true, value_name = "DIR")]
    boot_files: Option<PathBuf>,
    /// The simulated cable is pulled after this many written bytes.
    #[arg(long, global = true, value_name = "BYTES", requires = "sim")]
    sim_fail_write_after: Option<u64>,
    /// Ask for administrator rights yourself (macOS: the system's authorization prompt; Linux: pkexec) for the steps that open a disk, and keep printing the same events. Once per run.
    #[arg(long, global = true)]
    elevate: bool,
    /// The library folder (see `library init`): what is kept per board. Without it every command behaves as before.
    #[arg(long, global = true, value_name = "DIR", env = "SKYCTL_IMAGER_LIBRARY")]
    library: Option<PathBuf>,
    /// Parse the command line and say nothing else: exit 0 when it is a command line this program accepts. For the window's contract test.
    #[arg(long, global = true, hide = true)]
    check_args: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// List the boxes this tool knows and whether it can write them.
    Boxes,
    /// The library: one folder with what is kept per board (its factory system backup, its firmware, what was written when).
    #[command(subcommand)]
    Library(libcmd::LibCmd),
    /// Detect the board first: read what the box says about itself (the CM4 over rpiboot: its serial; the RK3568: its disk key), look it up in the library, write nothing to the box. With --library it leaves a 30-minute token for `flash --identified`.
    Identify,
    /// Say whether a box is on USB and in which mode.
    Detect,
    /// Read the box's partition table and check it against the box's definition (reads only).
    Info,
    /// The dry run: check a bundle and every write it would send, in the box's download mode. Writes nothing.
    Plan(PlanArgs),
    /// Keep the unit fingerprint and partial copy (the first 32 MiB the download mode serves) on this computer. Not a backup.
    Fingerprint(OutArgs),
    /// Write a bundle: fingerprint, write, read back, restart the box.
    Flash(FlashArgs),
    /// Check a bundle, or a fingerprint folder, against its checksums (no box needed). With --disk (whole-disk boxes): read that disk back and compare it with the bundle and the seed, then eject it. Reads only: no backup and no erase flag.
    Verify {
        /// The bundle (a folder or .tar), a backup folder or a fingerprint folder.
        path: PathBuf,
        /// Whole-disk boxes: the disk, exactly as `disks` shows it (`/dev/disk6`): compare it with the bundle.
        #[arg(long, value_name = "ID")]
        disk: Option<String>,
        /// With --disk: the settings the flash was made with, to compare the first-boot seed too.
        #[arg(long, value_name = "FILE")]
        settings: Option<PathBuf>,
        /// Whole-disk boxes: compare a disk, not a folder, without naming it (the CM4: the module's disk after its rpiboot step, when exactly one appears). `--disk` does it too.
        #[arg(long)]
        on_disk: bool,
    },
    /// Whole-disk boxes: a full backup of the unit's disk, checked, tied to the unit. Required before the first flash of a CM4. (Not offered for the RK3568.)
    Backup(BackupArgs),
    /// Hash a password for the seed (SHA-512 crypt, `$6$`, random salt) and print the hash. The password is read from standard input, one line, never from the command line. Nothing is sent anywhere.
    HashPassword,
    /// Read a backup folder (no disk, no box needed): its layout, whether it looks like the box's stock system, and which firmware it holds (names, sizes and SHA-256 sums, never content).
    BackupInfo {
        /// The backup folder (with backup.json).
        folder: PathBuf,
    },
    /// Say whether THIS copy of the program can read the given files and folders (their start, middle and end), with the system's own words when it cannot. With --elevate the elevated copy does the reading: that is the question of a run that reads a bundle or a backup from an external drive with administrator rights. Reads only.
    CheckAccess {
        /// Files or folders (a folder: its files are read, the biggest first).
        paths: Vec<PathBuf>,
    },
    /// Whole-disk boxes: write a backup back to the unit's disk. (Not offered for the RK3568.)
    Restore(RestoreArgs),
    /// The published systems for a box: the releases of skyctl-space/nightbase ("Nightbase only") and skyctl-space/skyctl-os ("SkyCtl OS"). An empty list is normal before the first release.
    Releases {
        /// Only what the library already holds (no network): the bundles in the Releases folder that were downloaded and checked.
        #[arg(long)]
        local: bool,
        /// The Releases folder (default: the library's `releases/` with `--library`, else Documents/SkyCtl Imager/Releases).
        #[arg(long, value_name = "DIR")]
        dir: Option<PathBuf>,
    },
    /// Download a release (`nightbase/v0.1.0`, as `releases` lists it) into the Releases folder (with `--library`: the library's `releases/`; `--dir` wins) and check the SHA-256 the release publishes.
    Download {
        /// `<system>/<tag>`
        id: String,
        /// Where to keep it (default: the library's `releases/` with `--library`, else Documents/SkyCtl Imager/Releases).
        #[arg(long, value_name = "DIR")]
        dir: Option<PathBuf>,
    },
    /// Whole-disk boxes: the disks of this computer and why each is or is not eligible.
    Disks {
        /// Run the rpiboot step first (CM4): only a disk that appears after it can be eligible.
        #[arg(long)]
        rpiboot: bool,
    },
    /// RK3568 only, for a box ALREADY in Maskrom mode (a corrupted eMMC start): load Rockchip's loader into RAM and write back this unit's own loader area, boot loader and boot flags from its fingerprint, read them back, reset. Never puts a box into Maskrom; `flash` never uses it.
    Rescue(RescueArgs),
    /// Download Rockchip's pinned loader for `rescue` and check its SHA-256.
    RescueLoader {
        #[arg(long, value_name = "DIR")]
        dir: Option<PathBuf>,
    },
    /// Windows only: run Raspberry Pi's own USB driver installer for the CM4 (`rpiboot_setup.exe`, pinned by SHA-256: the one that came with the Windows installer, else downloaded from their release); Windows asks you to accept the driver. Installs and signs no driver of our own.
    InstallUsbDriver {
        #[arg(long, value_name = "DIR")]
        dir: Option<PathBuf>,
        /// Only download and check the installer; do not run it.
        #[arg(long)]
        no_run: bool,
    },
    /// Download Raspberry Pi's pinned boot files for the CM4's rpiboot step and check them by SHA-256.
    BootFiles {
        #[arg(long, value_name = "DIR")]
        dir: Option<PathBuf>,
    },
}

#[derive(Args)]
struct RescueArgs {
    /// THIS unit's own fingerprint folder (made by `fingerprint` or by `flash` before its first write). Without it rescue stops: we know of no other way to repair the box.
    #[arg(long, value_name = "DIR")]
    fingerprint: Option<PathBuf>,
    /// Accept what the `ack_required` event lists. Without it a terminal asks you to type "I understand".
    #[arg(long = "i-understand-rescue")]
    understood: bool,
    /// The folder `rescue-loader` filled (default: where it puts it).
    #[arg(long, value_name = "DIR")]
    loader_dir: Option<PathBuf>,
}

#[derive(Args)]
struct BackupArgs {
    /// The disk, exactly as `disks` shows it (the CM4 run may leave it out when exactly one module appears).
    #[arg(long, value_name = "ID")]
    disk: Option<String>,
    #[command(flatten)]
    out: OutArgs,
}

#[derive(Args)]
struct RestoreArgs {
    /// The backup folder (with backup.json). Not needed with --stock.
    backup: Option<PathBuf>,
    /// With --library: put the board's newest checked factory system backup back (`--board` names it). Refused on any other board (`wrong_board`).
    #[arg(long, requires = "board")]
    stock: bool,
    /// With --stock: the board's key (see `library list`).
    #[arg(long, value_name = "KEY")]
    board: Option<String>,
    /// With --library: the token `identify` printed.
    #[arg(long, value_name = "TOKEN")]
    identified: Option<String>,
    #[arg(long, value_name = "ID")]
    disk: Option<String>,
    /// Accept: everything on the disk is erased and replaced by the backup.
    #[arg(long = "i-understand-disk-erased")]
    understood: bool,
}

#[derive(Args)]
struct OutArgs {
    /// Where to keep the fingerprint (default: the Documents/SkyCtl Imager folder).
    #[arg(long, value_name = "DIR")]
    out: Option<PathBuf>,
}

#[derive(Args)]
struct PlanArgs {
    /// The bundle: a folder or a .tar with manifest.json.
    bundle: PathBuf,
    /// The person's settings (JSON), for a bundle that takes them.
    #[arg(long, value_name = "FILE")]
    settings: Option<PathBuf>,
    /// Check the bundle only; do not connect to the box.
    #[arg(long)]
    offline: bool,
    /// Whole-disk boxes: the disk, exactly as `disks` shows it.
    #[arg(long, value_name = "ID")]
    disk: Option<String>,
}

#[derive(Args)]
struct FlashArgs {
    #[command(flatten)]
    plan: PlanArgs2,
    #[command(flatten)]
    out: OutArgs,
    /// Accept: no backup is made, without a backup there is no way back to the factory system, the picture
    /// partition is erased. Without it a terminal asks you to type "I understand".
    #[arg(long = "i-understand-no-way-back")]
    understood: bool,
    /// Do everything up to the first write, then stop.
    #[arg(long)]
    dry_run: bool,
    /// Leave the box in download mode afterwards.
    #[arg(long)]
    no_reset: bool,
    /// Whole-disk boxes: accept that everything on the disk is erased.
    #[arg(long = "i-understand-disk-erased")]
    understood_disk: bool,
    /// Whole-disk boxes: the disk, exactly as `disks` shows it. There is no default.
    #[arg(long, value_name = "ID")]
    disk: Option<String>,
    /// Whole-disk boxes: a backup folder made by `backup` (the CM4 needs one).
    #[arg(long, value_name = "DIR", conflicts_with = "backup_to")]
    backup: Option<PathBuf>,
    /// Whole-disk boxes: flash over a backup that failed the "looks like the stock system" checks (blank partition starts, the boot or root expectations, required firmware missing). NEVER works alone: it also needs --confirm-unexpected <id>. A backup that does not check, is unreadable, has no sane partition table or is of another unit is never accepted.
    #[arg(long = "i-understand-backup-unexpected")]
    understood_unexpected: bool,
    /// EXPERTS ONLY. Whole-disk boxes with a look-alike (the ToupTek StellaVita and the ASIAIR Plus CM4 look the same to rpiboot): write this box's image although the backup is of another box, or of none this tool can name (`wrong_box`). A wrong image can leave the box's USB hub dead until its factory system is put back. NEVER works alone: it also needs --confirm-unexpected <id>.
    #[arg(long = "i-accept-the-wrong-box-image-may-leave-the-usb-hub-dead")]
    accept_wrong_box: bool,
    /// The first 8 hex digits of the backup's identity, which the refusal (`backup_unexpected`) prints. A wrong or missing id refuses.
    #[arg(long, value_name = "ID")]
    confirm_unexpected: Option<String>,
    /// Whole-disk boxes: make the backup in this same run, in this folder, then flash. For a plain Raspberry Pi card or drive the backup is optional (a blank card is not backed up).
    #[arg(long, value_name = "DIR")]
    backup_to: Option<PathBuf>,
    /// With --backup-to: seconds to wait after the backup passes its check and before anything is erased; a stop (Ctrl-C, or the line `cancel` on standard input) in that time writes nothing. 0 does not wait.
    #[arg(long, value_name = "SECONDS", default_value_t = 10)]
    gate_pause: u64,
    /// Whole-disk boxes: take the box's firmware (the CM4's USB 3 firmware) from THIS backup folder of the stock system instead of from the backup of the disk being written. For a second flash of the same module: the disk then holds Nightbase, not ZWO's system, so its own backup has no firmware. The folder is checked (checksums) and must be a backup of THIS unit (the disk being written, or one a write of this tool's own led from); a backup of another unit, even of the same model, is refused (`firmware_other_unit`), because a unit's firmware is used only on that unit (docs/firmware-policy.md). It is used for the firmware only, never as the proof of the disk being written. To use a file you have the right to use on any unit, see --firmware-file.
    #[arg(long, value_name = "DIR")]
    firmware_from: Option<PathBuf>,
    /// Whole-disk boxes: use THIS file as the box's firmware (named as the box expects it, for the CM4 `renesas_usb_fw.mem`), on any board, for this flash only. Repeatable. For a person or an OEM who has the right to use the file under their own agreement: SkyCtl Imager neither ships such a file nor checks where it came from or whether you may use it, and never chooses one for you. It is checked for its name, that it is not empty and its size, and the run says which file was used and its SHA-256. It wins over the board's own file. See docs/firmware-policy.md.
    #[arg(long, value_name = "FILE")]
    firmware_file: Vec<PathBuf>,
    /// With --library: the token `identify` printed. The box is not looked for again; the run refuses (`board_changed`) if the disk or the token is not the one that was identified, or the token is older than 30 minutes.
    #[arg(long, value_name = "TOKEN")]
    identified: Option<String>,
    /// With --library: `auto` (the factory system is backed up the first time, one of our systems never, any other disk is offered a backup), `always` or `never`.
    #[arg(long, value_name = "MODE", default_value = "auto")]
    backup_mode: String,
    /// With --library: write although the library has no factory system backup of this board and the disk is not the factory system (there is then no way back to the factory system).
    #[arg(long = "i-understand-no-way-back-to-factory")]
    no_way_back_to_factory: bool,
    /// Whole-disk boxes: check the backup's checksums again even if they were checked a short while ago (a flash that is tried again does not spend minutes re-reading an unchanged backup: same path, sizes and dates, within 12 hours).
    #[arg(long)]
    recheck_backup: bool,
    /// A plain Raspberry Pi card or drive: back it up first, into the library (`--library`, kept under the card's own entry, restorable with `restore <folder>`). Optional: without it (and without `--backup-to`) there is no backup. A card with no partitions is not backed up; a backup that does not fit or fails stops the run before anything is written.
    #[arg(long)]
    backup_card: bool,
}

#[derive(Args)]
struct PlanArgs2 {
    bundle: PathBuf,
    #[arg(long, value_name = "FILE")]
    settings: Option<PathBuf>,
}

struct Ctx {
    out: Out,
    wait: Duration,
    simulated: bool,
    sim: Option<SimTransport>,
    sim_disk: Option<PathBuf>,
    transport: Box<dyn Transport>,
}

/// Does this run open a disk for writing or backup, as a person who is not an administrator?
fn needs_elevation(cli: &Cli) -> bool {
    // The test wrapper stands in for the system's prompt, so with it the relaunch happens even in a
    // process that already has rights (a CI runner is an administrator; a container runs as root).
    let wrapped = std::env::var_os("SKYCTL_IMAGER_ELEVATE_WRAPPER").is_some();
    if (elevate::is_root() && !wrapped) || std::env::var_os(elevate::ENV_ELEVATED).is_some() {
        return false;
    }
    // macOS runs nothing as administrator: the disk is opened through the system's `authopen`
    // (its own authorization sheet, Touch ID where there is one), and every file is read by the
    // person's own copy. See `authopen.rs` in the core crate.
    #[cfg(target_os = "macos")]
    if !wrapped {
        return false;
    }
    if matches!(cli.cmd, Cmd::CheckAccess { .. }) {
        return true;
    }
    let Some(b) = boxdef::find(&cli.box_id) else {
        return false;
    };
    // With the wrapper the simulated disks go through the same elevated relaunch (the state folder,
    // the token and the ledger are then proven to be shared).
    let real = cli.real_disks
        || (wrapped && cli.sim_disks.is_some())
        || (cli.real_usb && b.transport.as_ref().is_some_and(|t| t.kind == "rpiboot"));
    let opens = match &cli.cmd {
        Cmd::Backup(_) | Cmd::Restore(_) => true,
        Cmd::Flash(a) => !a.dry_run,
        _ => false,
    };
    b.write_model == WriteModel::WholeDisk && (cli.sim_disks.is_none() || wrapped) && real && opens
}

/// Every input is read once, as the person who runs the command (see `preflight.rs`): an unreadable file is said so here, before a prompt, a long check or a hardware step.
fn check_inputs(cli: &Cli) -> Result<()> {
    if let Some(d) = &cli.boot_files {
        preflight::boot_files(d)?;
    }
    match &cli.cmd {
        Cmd::Flash(a) => {
            preflight::bundle(&a.plan.bundle)?;
            if let Some(s) = &a.plan.settings {
                preflight::settings(s)?;
            }
            for b in a.backup.iter().chain(a.firmware_from.iter()) {
                preflight::backup(b)?;
            }
        }
        Cmd::Plan(a) => {
            preflight::bundle(&a.bundle)?;
            if let Some(s) = &a.settings {
                preflight::settings(s)?;
            }
        }
        Cmd::Restore(a) => {
            if let Some(f) = &a.backup {
                preflight::backup(f)?
            }
        }
        Cmd::Verify {
            path,
            disk,
            settings,
            on_disk,
        } if disk.is_some() || *on_disk => {
            preflight::bundle(path)?;
            if let Some(s) = settings {
                preflight::settings(s)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// What the elevated copy gets as copies in the private folder: the small files, read here with the person's own rights.
fn stage_for_elevation(cli: &Cli, b: Option<&BoxDef>) -> Result<Vec<elevate::Stage>> {
    let mut v = vec![];
    let rpiboot = b.is_some_and(|b| b.transport.as_ref().is_some_and(|t| t.kind == "rpiboot"));
    if cli.real_usb && rpiboot {
        let src = match &cli.boot_files {
            Some(d) => d.clone(),
            None => skyctl_imager_core::bootfiles::dir_in(&disk::default_boot_root(
                cli.library.as_deref(),
            )),
        };
        // Checked here, whole, so a wrong or missing file is named with the person's own path. A
        // default folder that is empty is filled first (the first run downloads the files).
        if cli.boot_files.is_none() {
            disk::ensure_boot_files(
                &src,
                &mut skyctl_imager_core::bootfiles::http_get,
                &mut |_| {},
            )?;
        }
        skyctl_imager_core::bootfiles::check_dir(&src)?;
        v.push(elevate::Stage {
            flag: "--boot-files",
            src,
            kind: elevate::StageKind::BootFiles,
        });
    }
    if let Some(s) = match &cli.cmd {
        Cmd::Flash(a) => a.plan.settings.as_ref(),
        Cmd::Verify {
            settings,
            disk,
            on_disk,
            ..
        } if disk.is_some() || *on_disk => settings.as_ref(),
        _ => None,
    } {
        v.push(elevate::Stage {
            flag: "--settings",
            src: s.clone(),
            kind: elevate::StageKind::File,
        });
    }
    Ok(v)
}

fn main() {
    // The elevated helper of Windows' `--elevate` (see elevate.rs): not a command, not in --help.
    {
        let mut a = std::env::args_os().skip(1);
        if a.next().is_some_and(|f| f == elevate::HELPER_FLAG)
            && let Some(spec) = a.next()
            && a.next().is_none()
        {
            std::process::exit(elevate::helper_main(std::path::Path::new(&spec)));
        }
    }
    let cli = Cli::parse();
    if cli.check_args {
        std::process::exit(0);
    }
    skyctl_imager_core::manifestsig::set_allow_unsigned(cli.allow_unsigned_local);
    let mut out = Out::new(cli.json);
    cancel::install(cli.json && !matches!(cli.cmd, Cmd::HashPassword));
    // In the elevated copy this says "granted" first; in the person's copy it does nothing.
    elevate::announce_if_elevated(&out);
    if let Err(e) = check_inputs(&cli) {
        std::process::exit(report(&out, &e, ErrKind::of(&cli)));
    }
    if cli.elevate && needs_elevation(&cli) {
        let args: Vec<String> = std::env::args()
            .skip(1)
            .filter(|a| a != "--elevate")
            .collect();
        let mut give_back: Vec<PathBuf> = cli.library.iter().cloned().collect();
        match &cli.cmd {
            Cmd::Flash(a) => {
                give_back.extend(a.backup_to.clone().into_iter().chain(a.out.out.clone()))
            }
            Cmd::Backup(a) => give_back.extend(a.out.out.clone()),
            _ => {}
        }
        let code = match stage_for_elevation(&cli, boxdef::find(&cli.box_id))
            .and_then(|stage| elevate::relaunch(&out, &args, &give_back, &stage))
        {
            Ok(c) => c,
            Err(e) => report(&out, &e, ErrKind::of(&cli)),
        };
        std::process::exit(code);
    }
    let code = match run(&cli, &mut out) {
        Ok(()) => 0,
        Err(e) => report(&out, &e, ErrKind::of(&cli)),
    };
    std::process::exit(code);
}

/// What kind of run failed: the words of `next` depend on it.
#[derive(Clone, Copy, PartialEq)]
enum ErrKind {
    Rescue,
    Cm4,
    HostDisk,
    Rk,
}

impl ErrKind {
    fn of(cli: &Cli) -> ErrKind {
        let b = boxdef::find(&cli.box_id);
        if matches!(cli.cmd, Cmd::Rescue(_)) {
            ErrKind::Rescue
        } else if b.is_some_and(|b| b.write_model == WriteModel::WholeDisk) {
            if b.and_then(|b| b.transport.as_ref())
                .is_some_and(|t| t.kind == "rpiboot")
            {
                ErrKind::Cm4
            } else {
                ErrKind::HostDisk
            }
        } else {
            ErrKind::Rk
        }
    }
}

/// Prints an error event and returns the exit code.
fn report(out: &Out, e: &Error, kind: ErrKind) -> i32 {
    let (next, next_code): (Option<String>, &str) = match (e, kind) {
        (Error::Disconnected(_) | Error::Usb(_) | Error::Verify(_), ErrKind::Rescue) => (Some(
            "The box is still in Maskrom (its mask ROM cannot be damaged) or can be put back there: with the eMMC still shorted, power it again and run the same `rescue` command again. The writes are the same every time. If it keeps failing, we know of no other way to repair it.".into()), "power_cycle_and_retry"),
        (Error::Disconnected(_) | Error::Usb(_) | Error::Verify(_), ErrKind::Cm4) => (Some(
            "Power the unit off and on again with the two nRPIBOOT pads still shorted (USB boot mode lives in the module's ROM, so it is always there to come back to), then write again with the backup of this run: `flash --backup <the backup folder>`. If it will not start the new system, `restore` puts the backup back.".into()), "power_cycle_and_retry"),
        (Error::Disconnected(_) | Error::Usb(_) | Error::Verify(_), ErrKind::HostDisk) => (Some(
            "Take the card or drive out and put it in again (try another port or reader), then run the same command again. Nothing else on this computer was touched.".into()), "retry"),
        (Error::WrittenNotChecked(_), _) => (Some(
            "The whole image was written, but the disk was not compared. Eject it, then boot it; or run `verify --disk <id> <bundle> [--settings <file>]` to compare it (it reads only).".into()), "eject_then_boot_or_verify"),
        (Error::UsbDriverMissing(_), _) => (Some(
            "Windows has no USB driver for the box in boot mode. Install Raspberry Pi's own driver once: download and run rpiboot_setup.exe from https://github.com/raspberrypi/usbboot/releases/tag/windows-v1.1 (it binds the WinUSB driver to the module), then power the unit off and on again with the two nRPIBOOT pads still shorted and run the command again. Nothing was read or written.".into()), "install_usb_driver"),
        (Error::UsbAccess(_), _) => (Some(
            "Linux does not let this user open the box in boot mode. Install the udev rule once (packaging/linux/99-skyctl-imager.rules, also in docs/cli-quick-guide.md): copy it to /etc/udev/rules.d/, run `sudo udevadm control --reload && sudo udevadm trigger`, then power the unit off and on again with the two nRPIBOOT pads still shorted and run the command again. Or run the command with --elevate. Nothing was read or written.".into()), "install_usb_rule"),
        (Error::NoBox(_), ErrKind::Cm4) => (Some(
            "Check the nRPIBOOT short and that the USB-C cable carries data, then power the unit off and on again and run the command again.".into()), "power_cycle_and_retry"),
        (Error::Disconnected(_) | Error::Usb(_) | Error::Verify(_), ErrKind::Rk) => (Some(
            "Write again: run the same command again. The start-up area and the boot loader are never written, so the reset button still brings the box back to download mode.".into()), "retry"),
        (Error::NoBox(_), _) => (Some(
            "Put the box in download mode with its reset button and plug in the USB-C cable, then run the command again.".into()), "retry"),
        (Error::Maskrom, _) => (Some(
            "This tool does nothing with a box in Maskrom except `rescue`, which needs this unit's own fingerprint (`rescue --fingerprint <folder>`). Without one we know of no other way to repair it. Unplug it otherwise.".into()), "contact_zwo"),
        (Error::NotMaskrom(_), _) => (Some("Nothing to do: write with `flash`.".into()), "none"),
        (Error::ZwoNeeded(_), _) => (Some(
            "This unit's start cannot be rebuilt from anything this tool has, and we know of no other way to repair it. Nothing was written.".into()), "contact_zwo"),
        (Error::WrongUnit(_), _) => (Some("Nothing was written. Use the fingerprint taken from THIS box. We know of no other way to repair it.".into()), "contact_zwo"),
        (Error::FingerprintBad(_), ErrKind::Rescue) => (Some(
            "The fingerprint is damaged or not this box's. Use the copy kept elsewhere: we know of no other way to repair it. Nothing was written.".into()), "contact_zwo"),
        (Error::NoDisk(_), _) => (Some(
            "Run `skyctl-imager disks` to see the disks of this computer and why each is or is not eligible.".into()), "show_disks"),
        (Error::Refused(_), ErrKind::HostDisk | ErrKind::Cm4) => (None, "show_disks"),
        (Error::BackupUnexpected(_), _) => (Some(
            "Nothing was written. This backup does not look like the stock system of this box, so it is not used as the way back. `skyctl-imager backup-info <folder>` shows what was found and what was expected (it prints no file content). If this is really a different release of the stock system, open an issue with that output so the expectations in boxes.json can be widened. Only a failed \"looks like stock\" check can be flashed over anyway: give BOTH --i-understand-backup-unexpected AND --confirm-unexpected <id> (the id is in the message above); a backup that does not check, cannot be read, has no sane partition table or is of another unit is never accepted. Never delete the backup.".into()), "none"),
        (Error::WrongBox(_), _) => (Some(
            "Nothing was written. A StellaVita and an ASIAIR Plus CM4 look the same to rpiboot, so this tool tells them apart from the factory backup, and this backup is not of the box you chose (or cannot be told). Run it again with the right --box, or make the backup again with the right --box. Only an expert who is sure which box this is can go on, with --i-accept-the-wrong-box-image-may-leave-the-usb-hub-dead AND --confirm-unexpected <id>; a wrong image can leave the box's USB hub dead. `skyctl-imager backup-info <folder>` shows which marks were found (names only, never content). Never delete the backup.".into()), "none"),
        (Error::BackupRequired(_), _) => (Some(
            "Make a full backup first: `skyctl-imager --box asiair-plus-cm4 backup`, then flash with --backup <folder>, or give --backup-to <dir> to do both in one run.".into()), "make_backup"),
        (Error::ImageBad(_), _) => (None, "download_again"),
        (Error::Signature { code: "signature_missing", .. }, _) => (Some(
            "Nothing was written. This Imager only writes releases signed by SkyCtl. A release made before signing existed (Nightbase or SkyCtl OS beta.4 and older) has no signature: choose a newer release. Only for a development bundle you built yourself, use --allow-unsigned-local (docs/signing.md).".into()), "download_again"),
        (Error::Signature { .. }, _) => (Some(
            "Nothing was written. The bundle was changed after it was signed, or it was not signed by SkyCtl. Download it again from the release page; if it happens again, do not use it.".into()), "download_again"),
        (Error::Network(_), _) => (Some("Check this computer's internet connection and try again, or use a file you downloaded yourself.".into()), "retry"),
        (Error::LibraryMissing(_), _) => (Some(
            "Connect the drive the library is on, or choose the library folder (`library init <folder>` makes a new one). Nothing was read or written.".into()), "connect_library"),
        (Error::LibraryUnfit(_), _) => (Some("Choose a folder on a drive formatted exFAT, APFS, NTFS or ext4.".into()), "choose_library"),
        (Error::LibraryFull(_), _) => (None, "choose_library"),
        (Error::LibraryLost(_), _) => (Some(
            "Connect the drive the library is on again. Nothing was written to the box; a backup that was only partly made was not kept.".into()), "connect_library"),
        (Error::TwoBoxes(_), _) => (Some("Unplug one of the two boxes and run the command again. Nothing was read or written.".into()), "unplug_one"),
        (Error::BootFilesMissing(_), _) => (Some("Connect to the internet once: the boot files are downloaded the first time and kept in the library.".into()), "connect_internet"),
        (Error::BoardChanged(_), _) => (Some("Connect the box again and run `identify` again. Nothing was written.".into()), "identify_again"),
        (Error::IdentityConflict(_), _) => (Some("Nothing was guessed and nothing was written. `library show` lists what the library knows of each board.".into()), "none"),
        (Error::WrongBoard(_), _) => (Some("Nothing was written. A factory system goes back only to the board it was taken from; there is no way around this.".into()), "none"),
        (Error::NoWayBackToFactory(_), _) => (None, "none"),
        (Error::FirmwareOtherUnit(_), _) => (Some("Nothing was written. Firmware from a unit's factory system is used only on that unit (docs/firmware-policy.md). Give this unit's own factory backup, or supply a file you have the right to use with --firmware-file.".into()), "none"),
        (Error::DiskUnreadable(_), _) => (Some("The disk could not be read, so nothing was decided and nothing was written. Connect the box again.".into()), "identify_again"),
        (Error::Cancelled, _) => (Some(if cancel::write_started() {
            "Stopped during the write: the disk or box is only partly written. Write again (with the backup of this run for a CM4); do not use it as it is."
        } else {
            "Stopped before anything was written to the box or disk. A backup that was only partly made has been removed."
        }.into()), "none"),
        (Error::BackupNoSpace(_) | Error::CardBackupFailed(_), _) => (Some(
            "Nothing was written to the card or drive. Run the same command again (with another --backup-to folder if there was no room), or without --backup-card and --backup-to to write without a backup.".into()), "retry_without_backup"),
        (Error::Elevation(_), _) => (Some("Nothing was read or written. Run the step again and accept the administrator prompt.".into()), "retry"),
        (e, _) if e.is_permission() => (Some(preflight::how_to_fix(std::env::var_os(elevate::ENV_ELEVATED).is_some())), "grant_access"),
        _ => (None, "none"),
    };
    out.error(e.code(), &e.to_string(), next.as_deref(), next_code);
    match e {
        Error::AckRequired(_)
        | Error::NoWayBackToFactory(_)
        | Error::WrongBoard(_)
        | Error::FirmwareOtherUnit(_)
        | Error::Settings(_)
        | Error::BackupRequired(_)
        | Error::TwoBoxes(_)
        | Error::WrongBox(_)
        | Error::Signature { .. }
        | Error::BackupUnexpected(_) => 2,
        Error::NoBox(_)
        | Error::UsbDriverMissing(_)
        | Error::UsbAccess(_)
        | Error::Maskrom
        | Error::NotMaskrom(_)
        | Error::NoBackend(_)
        | Error::NoDisk(_) => 3,
        _ => 1,
    }
}

/// The library of this run, when `--library` was given.
fn lib_opts(
    cli: &Cli,
    identified: Option<&String>,
    mode: &str,
    no_way_back: bool,
) -> Result<Option<libflow::LibOpts>> {
    let Some(p) = &cli.library else {
        if identified.is_some() || no_way_back {
            return Err(Error::Settings(
                "--identified and --i-understand-no-way-back-to-factory need --library".into(),
            ));
        }
        return Ok(None);
    };
    Ok(Some(libflow::LibOpts {
        lib: skyctl_imager_core::library::Library::open(p)?,
        state: disk::state_dir(),
        identified: identified.cloned(),
        mode: libflow::parse_mode(mode)?,
        no_way_back,
    }))
}

/// The RK3568: its interim key is the disk GUID and the capacity; a hardware id is not known yet.
fn identify_rk(ctx: &mut Ctx, b: &'static BoxDef, lo: Option<&libflow::LibOpts>) -> Result<()> {
    let mut dev = connect(ctx, b)?;
    let unit = guard::read_unit(dev.as_mut(), b)?;
    let board = skyctl_imager_core::boardid::BoardId::from_rk3568_disk(
        &skyctl_imager_core::identity(&unit.gpt.disk_guid, unit.capacity),
    );
    let rec = match lo {
        Some(lo) => lo.lib.lookup(&board)?,
        None => None,
    };
    let mut v = json!({"box":b.id,"simulated":ctx.simulated,"board_key":board.key(),"last4":board.last4(),"strength":board.strength(),
        "unidentified":false,"library":lo.is_some(),
        "plan":{"backup":"none: this box is flash only","firmware":"none","way_back":false}});
    for (k, x) in identify::known_json(rec.as_ref()).as_object().unwrap() {
        v[k] = x.clone();
    }
    ctx.out.result(
        "identify",
        v,
        &[format!(
            "{} ({}; the key comes from the disk until a hardware id is known).",
            skyctl_imager_core::boardid::shown(board.key()),
            if rec.is_some() { "known" } else { "new" }
        )],
    );
    Ok(())
}

/// The whole-disk boxes (the CM4 ASIAIR Plus, a plain Raspberry Pi): see `disk.rs`.
fn whole_disk(cli: &Cli, out: &mut Out, b: &'static BoxDef) -> Result<()> {
    if let Cmd::Plan(a) = &cli.cmd
        && a.offline
    {
        return disk::plan_offline(out, b, &a.bundle);
    }
    let be = disk::Backends {
        sim_disks: cli.sim_disks.as_deref(),
        real_disks: cli.real_disks,
        real_usb: cli.real_usb,
        boot_files: cli.boot_files.as_deref(),
        library: cli.library.as_deref(),
    };
    if cli.sim.is_some() {
        return Err(Error::Unsupported(
            "--sim is the RK3568's simulated box; use --sim-disks for the whole-disk boxes".into(),
        ));
    }
    let mut ctx = disk::make_ctx(out, b, cli.wait, &be)?;
    if ctx.simulated {
        ctx.out
            .warning_c("simulated", "simulated disks: nothing real is touched.");
    }
    match &cli.cmd {
        Cmd::Disks { rpiboot } => disk::disks(&mut ctx, b, *rpiboot),
        Cmd::Identify => {
            let lo = lib_opts(cli, None, "auto", false)?;
            if !b.transport.as_ref().is_some_and(|t| t.kind == "rpiboot") {
                return Err(Error::Unsupported(format!(
                    "{} has no board to identify: it is written to a card or drive, and no record is kept per card",
                    b.name
                )));
            }
            identify::cm4(&mut ctx, b, lo.as_ref())
        }
        Cmd::Backup(a) => disk::backup(&mut ctx, b, a.disk.as_deref(), a.out.out.as_deref()),
        Cmd::Restore(a) => {
            let lo = lib_opts(cli, a.identified.as_ref(), "auto", false)?;
            let folder = match (&a.backup, a.stock, &a.board, &lo) {
                (Some(f), false, _, _) => f.clone(),
                (None, true, Some(k), Some(lo)) => {
                    let (rec, f) = libflow::stock_folder(lo, k)?;
                    ctx.out.info_c(
                        "restore_stock",
                        &format!("Putting back the factory system of {}.", rec.shown_name()),
                    );
                    f
                }
                (None, true, _, None) => {
                    return Err(Error::Settings("--stock needs --library".into()));
                }
                _ => {
                    return Err(Error::Settings(
                        "give a backup folder, or --library with --stock --board <key>".into(),
                    ));
                }
            };
            disk::restore(
                &mut ctx,
                b,
                &folder,
                a.disk.as_deref(),
                a.understood,
                lo.as_ref(),
            )
        }
        Cmd::Verify {
            path,
            disk,
            settings,
            ..
        } => {
            let settings = load_settings(settings)?;
            disk::verify_disk(
                &mut ctx,
                b,
                disk::VerifyArgs {
                    bundle: path,
                    settings,
                    disk: disk.as_deref(),
                },
            )
        }
        Cmd::Flash(a) => {
            let settings = load_settings(&a.plan.settings)?;
            let lo = lib_opts(
                cli,
                a.identified.as_ref(),
                &a.backup_mode,
                a.no_way_back_to_factory,
            )?;
            disk::flash(
                &mut ctx,
                b,
                disk::FlashArgs {
                    bundle: &a.plan.bundle,
                    settings,
                    disk: a.disk.as_deref(),
                    backup: a.backup.as_deref(),
                    backup_to: a.backup_to.as_deref(),
                    firmware_from: a.firmware_from.as_deref(),
                    firmware_files: &a.firmware_file,
                    understood: a.understood_disk,
                    override_unexpected: a.understood_unexpected,
                    override_wrong_box: a.accept_wrong_box,
                    confirm_unexpected: a.confirm_unexpected.clone(),
                    dry_run: a.dry_run,
                    gate_pause: a.gate_pause,
                    recheck_backup: a.recheck_backup,
                    backup_card: a.backup_card,
                    lib: lo.as_ref(),
                },
            )
        }
        Cmd::Plan(a) => {
            let settings = load_settings(&a.settings)?;
            disk::flash(
                &mut ctx,
                b,
                disk::FlashArgs {
                    bundle: &a.bundle,
                    settings,
                    disk: a.disk.as_deref(),
                    backup: None,
                    backup_to: None,
                    firmware_from: None,
                    firmware_files: &[],
                    understood: false,
                    dry_run: true,
                    override_unexpected: false,
                    override_wrong_box: false,
                    confirm_unexpected: None,
                    gate_pause: 0,
                    recheck_backup: true,
                    backup_card: false,
                    lib: None,
                },
            )
        }
        Cmd::Detect | Cmd::Info | Cmd::Fingerprint(_) | Cmd::Rescue(_) => {
            Err(Error::Unsupported(format!(
                "this command is for the RK3568's download mode; {} is written as a whole disk: use `disks`, `backup`, `flash`, `restore`",
                b.name
            )))
        }
        _ => unreachable!(),
    }
}

fn run(cli: &Cli, out: &mut Out) -> Result<()> {
    if let Some(b) = boxdef::find(&cli.box_id)
        && !boxdef::offered(b)
    {
        return Err(Error::Unsupported(format!(
            "{} is not offered yet: it has not been tested on a real unit. Choose another box (see `boxes`).",
            b.name
        )));
    }
    let out_json = out.json;
    let take = |o: &mut Out| std::mem::replace(o, Out::new(out_json));
    match &cli.cmd {
        Cmd::Boxes => return boxes(out),
        Cmd::Library(c) => {
            return libcmd::run(
                out,
                c,
                cli.library.as_deref(),
                &cli.box_id,
                cli.sim_disks.as_deref(),
            );
        }
        Cmd::Verify {
            path,
            disk: None,
            on_disk: false,
            ..
        } => return verify(out, path, &cli.box_id),
        Cmd::BackupInfo { folder } => return disk::backup_info(out, folder),
        Cmd::HashPassword => return hash_password(out),
        Cmd::Releases { local, dir } => {
            return releases::list(
                out,
                &cli.box_id,
                dir.as_deref(),
                cli.library.as_deref(),
                *local,
            );
        }
        Cmd::Download { id, dir } => {
            return releases::download(
                out,
                &cli.box_id,
                id,
                dir.as_deref(),
                cli.library.as_deref(),
            );
        }
        Cmd::BootFiles { dir } => {
            return disk::boot_files(out, dir.as_deref(), cli.library.as_deref());
        }
        Cmd::CheckAccess { paths } => return preflight::check_access(out, paths),
        Cmd::RescueLoader { dir } => return rescue_loader(out, dir.as_deref()),
        Cmd::InstallUsbDriver { dir, no_run } => {
            return install_usb_driver(out, dir.as_deref(), *no_run, cli.library.as_deref());
        }
        _ => {}
    }
    let b = boxdef::find(&cli.box_id)
        .ok_or_else(|| Error::Unsupported(format!("unknown box {}", cli.box_id)))?;
    if !b.supported {
        return Err(Error::Unsupported(format!(
            "{} cannot be written by this tool yet: {}",
            b.name, b.detail
        )));
    }
    if b.write_model == WriteModel::WholeDisk {
        if matches!(cli.cmd, Cmd::Rescue(_)) {
            return Err(Error::Unsupported(format!(
                "{} has no Maskrom rescue: `rescue` is for the RK3568 ASIAIR Plus only",
                b.name
            )));
        }
        return whole_disk(cli, out, b);
    }
    if matches!(
        cli.cmd,
        Cmd::Backup(_) | Cmd::Disks { .. } | Cmd::Verify { .. }
    ) {
        return Err(Error::Unsupported(format!(
            "{} makes no backup: it is flash only. `fingerprint` keeps a partial copy of its start, which is not a way back. A backup the person already has can be brought in with `library import`, and put back with `restore`.",
            b.name
        )));
    }
    let offline = matches!(&cli.cmd, Cmd::Plan(a) if a.offline);
    let (transport, sim) = if offline {
        (Box::new(NoTransport) as Box<dyn Transport>, None)
    } else {
        make_transport(cli, b)?
    };
    if sim.is_some() {
        out.warning("simulated box: nothing real is touched.");
    }
    let mut ctx = Ctx {
        out: take(out),
        wait: Duration::from_secs(cli.wait.unwrap_or(if matches!(cli.cmd, Cmd::Detect) {
            0
        } else {
            120
        })),
        simulated: sim.is_some(),
        sim_disk: cli.sim_disk.clone(),
        sim,
        transport,
    };
    let r = match &cli.cmd {
        Cmd::Detect => detect(&mut ctx, b),
        Cmd::Info => info(&mut ctx, b),
        Cmd::Plan(a) => plan(&mut ctx, b, a),
        Cmd::Fingerprint(a) => fingerprint_cmd(&mut ctx, b, a),
        Cmd::Identify => {
            let lo = lib_opts(cli, None, "auto", false);
            lo.and_then(|lo| identify_rk(&mut ctx, b, lo.as_ref()))
        }
        Cmd::Flash(a) => flash_cmd(&mut ctx, b, a),
        Cmd::Restore(a) => {
            let lo = lib_opts(cli, a.identified.as_ref(), "auto", false);
            lo.and_then(|lo| restore_named_cmd(&mut ctx, b, a, lo.as_ref()))
        }
        Cmd::Rescue(a) => rescue_cmd(&mut ctx, b, a),
        _ => unreachable!(),
    };
    if let (Some(sim), Some(path)) = (&ctx.sim, &ctx.sim_disk) {
        let _ = sim.with(|w| w.save_disk(path));
    }
    *out = std::mem::replace(&mut ctx.out, Out::new(out_json));
    r
}

/// For `plan --offline`: no box is looked for.
struct NoTransport;
impl Transport for NoTransport {
    fn scan(&mut self) -> Result<Vec<skyctl_imager_core::Found>> {
        Ok(Vec::new())
    }
    fn open(&mut self, _id: &str) -> Result<Box<dyn Device>> {
        Err(Error::NoBox("offline".into()))
    }
    fn is_simulated(&self) -> bool {
        false
    }
}

fn make_transport(
    cli: &Cli,
    b: &'static BoxDef,
) -> Result<(Box<dyn Transport>, Option<SimTransport>)> {
    if let Some(scenario) = &cli.sim {
        let mut w = SimWorld::rk3568_small();
        w.read_limit = Some(b.transport().loader_read_limit_lba);
        if let Some(p) = cli.sim_disk.as_ref().filter(|p| p.exists()) {
            w.load_disk(p)?;
        }
        w.fail_write_after = cli.sim_fail_write_after;
        match scenario.as_str() {
            "loader" => w.plug_loader(),
            "maskrom" => w.plug_maskrom(),
            "maskrom-corrupt" => {
                w.corrupt_boot_chain();
                w.plug_maskrom();
            }
            "maskrom-stuck" => {
                w.loader_starts = false;
                w.plug_maskrom();
            }
            "none" => {}
            "late" => {
                w.appears = Some((Instant::now() + Duration::from_millis(300), UsbMode::Loader))
            }
            s => {
                return Err(Error::Unsupported(format!(
                    "unknown simulator scenario {s}: loader, late, maskrom, maskrom-corrupt, maskrom-stuck or none"
                )));
            }
        }
        let t = SimTransport::new(w);
        return Ok((Box::new(t.clone()), Some(t)));
    }
    if !cli.real_usb {
        return Err(Error::NoBackend("no USB back end chosen: use --sim for the simulated box, or --real-usb in a build with --features rockusb".into()));
    }
    Ok((skyctl_imager_core::backend::transport_for(b)?, None))
}

fn boxes(out: &Out) -> Result<()> {
    let list: Vec<_> =
        boxdef::offered_all().into_iter().map(|b| json!({"id":b.id,"name":b.name,"supported":b.supported,"untested":b.untested,"write_model":b.write_model,"requires_backup":b.requires_backup,"detail":b.detail,"card_title":b.card_title,"summary":b.summary,"drawing":b.drawing,"acknowledgements":b.acknowledgements})).collect();
    let human: Vec<String> = boxdef::offered_all()
        .into_iter()
        .map(|b| {
            format!(
                "{:<22} {:<10} {}{}",
                b.id,
                if b.supported { "supported" } else { "not yet" },
                b.name,
                if b.untested {
                    "  (not tried on a real unit)"
                } else {
                    ""
                }
            )
        })
        .collect();
    out.result("boxes", json!({"boxes":list,"signing":if skyctl_imager_core::manifestsig::key_configured() {"signed"} else {"unsigned_build"}}), &human);
    Ok(())
}

fn cancel() -> bool {
    cancel::requested()
}

/// Waits for the box in download mode. Maskrom stops at once.
fn connect(ctx: &mut Ctx, b: &BoxDef) -> Result<Box<dyn Device>> {
    let deadline = Instant::now() + ctx.wait;
    let mut prompted = false;
    loop {
        let found = ctx.transport.scan()?;
        if found.iter().any(|f| f.mode == UsbMode::Maskrom) {
            return Err(Error::Maskrom);
        }
        if let Some(f) = found.into_iter().find(|f| f.mode == UsbMode::Loader) {
            return ctx.transport.open(&f.id);
        }
        if !prompted {
            ctx.out.prompt("enter_loader_mode", &format!("Unplug the {} power, hold its reset button, plug in power and the USB-C cable to this computer, then release the button.", b.name));
            prompted = true;
        }
        if Instant::now() >= deadline {
            return Err(Error::NoBox(format!(
                "nothing in download mode after {} s",
                ctx.wait.as_secs()
            )));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn detect(ctx: &mut Ctx, b: &BoxDef) -> Result<()> {
    let deadline = Instant::now() + ctx.wait;
    loop {
        let found = ctx.transport.scan()?;
        if found.iter().any(|f| f.mode == UsbMode::Maskrom) {
            return Err(Error::Maskrom);
        }
        if let Some(f) = found.first() {
            ctx.out.result(
                "detect",
                json!({"found":true,"mode":"loader","simulated":ctx.simulated,"vendor_id":f.vendor_id,"product_id":f.product_id,"box":b.id}),
                &[format!("{} found in download mode.", b.name)],
            );
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(Error::NoBox("no box on USB".into()));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn info(ctx: &mut Ctx, b: &BoxDef) -> Result<()> {
    let mut dev = connect(ctx, b)?;
    let unit = guard::read_unit(dev.as_mut(), b)?;
    let floor = guard::floor(b, &unit.gpt)?;
    let mut parts: Vec<_> = unit.gpt.partitions.iter().collect();
    parts.sort_by_key(|p| p.first_lba);
    let list: Vec<_> = parts.iter().map(|p| json!({"name":p.name,"label":b.label(&p.name),"first_lba":p.first_lba,"sectors":p.sectors(),"writable":b.write_allow.contains(&p.name)})).collect();
    let mut human = vec![
        format!(
            "{}: {} sectors, partition table matches the definition.",
            b.name, unit.capacity
        ),
        format!("Write floor: sector {floor:#x}."),
    ];
    for p in &parts {
        human.push(format!(
            "  {:<9} {:#010x} {:>12} sectors {}",
            p.name,
            p.first_lba,
            p.sectors(),
            if b.write_allow.contains(&p.name) {
                "writable"
            } else {
                "read only"
            }
        ));
    }
    ctx.out.result(
        "info",
        json!({"box":b.id,"simulated":ctx.simulated,"capacity_sectors":unit.capacity,"write_floor_lba":floor,"read_limit_lba":b.transport().loader_read_limit_lba,"layout_matches":true,"partitions":list}),
        &human,
    );
    Ok(())
}

fn hash_password(out: &Out) -> Result<()> {
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    let pw = line.trim_end_matches(['\n', '\r']);
    let h = skyctl_imager_core::seed::hash_password(pw)?;
    out.result(
        "hash_password",
        serde_json::json!({"password_hash": h}),
        std::slice::from_ref(&h),
    );
    Ok(())
}

fn load_settings(path: &Option<PathBuf>) -> Result<Option<Settings>> {
    match path {
        None => Ok(None),
        Some(p) => {
            let raw =
                std::fs::read(p).map_err(|e| Error::Settings(format!("{}: {e}", p.display())))?;
            Ok(Some(serde_json::from_slice(&raw).map_err(|e| {
                Error::Settings(format!("{}: {e}", p.display()))
            })?))
        }
    }
}

fn open_bundle(ctx: &mut Ctx, b: &BoxDef, path: &Path) -> Result<bundle::VerifiedBundle> {
    let bu = Bundle::open(path)?;
    let total = bu.total_bytes();
    let mut done = 0u64;
    let out = &mut ctx.out;
    let v = bundle::verify(&bu, b, &cancel, |n| {
        done += n;
        out.simple_progress("verify_bundle", done, total);
    })?;
    if v.signature == skyctl_imager_core::manifestsig::SigState::Skipped {
        out.warning_c("signature_skipped", v.signature.sentence());
    }
    Ok(v)
}

fn plan(ctx: &mut Ctx, b: &'static BoxDef, a: &PlanArgs) -> Result<()> {
    let vb = open_bundle(ctx, b, &a.bundle)?;
    let settings = load_settings(&a.settings)?;
    let seed = flash::prepare_seed(b, vb.bundle(), settings.as_ref())?;
    if a.offline {
        let parts: Vec<_> = vb
            .bundle()
            .manifest
            .parts
            .iter()
            .map(|p| json!({"partition":p.partition,"bytes":p.size}))
            .collect();
        ctx.out.result(
            "plan",
            json!({"offline":true,"checksums_ok":true,"title":vb.bundle().manifest.title,"parts":parts,"erases":b.erase_on_flash}),
            &["Bundle checksums match. Not checked against a box (--offline).".to_string()],
        );
        return Ok(());
    }
    let mut dev = connect(ctx, b)?;
    let unit = guard::read_unit(dev.as_mut(), b)?;
    let planner = Planner::new(b, unit)?;
    let items = flash::plan(b, &planner, &vb, seed.as_deref())?;
    ctx.out.plan(&items);
    ctx.out.result(
        "plan",
        json!({"offline":false,"checksums_ok":true,"title":vb.bundle().manifest.title,"items":items,"acknowledgements_needed":b.acknowledgements,"nothing_written":true}),
        &["Dry run done: nothing was written.".to_string()],
    );
    Ok(())
}

fn fingerprint_root(ctx: &Ctx, out: &OutArgs) -> PathBuf {
    if let Some(p) = &out.out {
        return p.clone();
    }
    let home = std::env::var_os("SKYCTL_IMAGER_HOME")
        .map(PathBuf::from)
        .or_else(|| dirs::document_dir().map(|d| d.join("SkyCtl Imager")))
        .unwrap_or_else(|| PathBuf::from("SkyCtl Imager"));
    home.join(if ctx.simulated {
        "Simulated fingerprints"
    } else {
        "Fingerprints"
    })
}

fn take_fingerprint(
    ctx: &mut Ctx,
    b: &'static BoxDef,
    dev: &mut dyn Device,
    root: &Path,
) -> Result<PathBuf> {
    let simulated = ctx.simulated;
    let out = &mut ctx.out;
    let mut p = |d: u64, t: u64| out.simple_progress("fingerprint", d, t);
    fingerprint::run(
        dev,
        fingerprint::FingerprintJob {
            boxdef: b,
            root,
            simulated,
            cancel: &cancel,
            progress: &mut p,
        },
    )
}

fn fingerprint_cmd(ctx: &mut Ctx, b: &'static BoxDef, a: &OutArgs) -> Result<()> {
    let mut dev = connect(ctx, b)?;
    let root = fingerprint_root(ctx, a);
    let folder = take_fingerprint(ctx, b, dev.as_mut(), &root)?;
    ctx.out.result(
        "fingerprint",
        json!({"folder":folder,"note":fingerprint::NOTE,"nothing_written":true}),
        &[
            format!("Kept in {}", folder.display()),
            fingerprint::NOTE.to_string(),
        ],
    );
    Ok(())
}

fn acks_of(b: &BoxDef) -> Vec<(String, String)> {
    b.acknowledgements
        .iter()
        .map(|a| (a.clone(), ack_text(a).to_string()))
        .collect()
}

/// The person's acknowledgement: the flag, or the typed words in a terminal. Never implied.
fn acknowledge(ctx: &Ctx, b: &BoxDef, flag: bool) -> Result<Acknowledged> {
    let acks = acks_of(b);
    let ids: Vec<String> = b.acknowledgements.clone();
    if flag {
        return Acknowledged::new(b, &ids);
    }
    ctx.out.ack_required(ACK_FLAG, &acks);
    if ctx.out.json || !std::io::stdin().is_terminal() {
        return Err(Error::AckRequired(format!(
            "give {ACK_FLAG} to accept the above"
        )));
    }
    println!("Type \"I understand\" to go on:");
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    if line.trim().eq_ignore_ascii_case("I understand") {
        Acknowledged::new(b, &ids)
    } else {
        Err(Error::AckRequired("not accepted".into()))
    }
}

/// The acknowledgement for putting a backup back: what the box lists except "there is no way back"
/// (this IS the way back). The flag, or the typed words in a terminal.
fn acknowledge_restore(ctx: &Ctx, b: &BoxDef, flag: bool) -> Result<Acknowledged> {
    let ids: Vec<String> = b
        .acknowledgements
        .iter()
        .filter(|a| !skyctl_imager_core::guard::NO_WAY_BACK_ACKS.contains(&a.as_str()))
        .cloned()
        .collect();
    if flag {
        return Acknowledged::new_for_restore(b, &ids);
    }
    let acks: Vec<(String, String)> = ids
        .iter()
        .map(|a| (a.clone(), ack_text(a).to_string()))
        .collect();
    ctx.out.ack_required("--i-understand-disk-erased", &acks);
    if ctx.out.json || !std::io::stdin().is_terminal() {
        return Err(Error::AckRequired(
            "give --i-understand-disk-erased to accept the above".into(),
        ));
    }
    println!("Type \"I understand\" to go on:");
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    if line.trim().eq_ignore_ascii_case("I understand") {
        Acknowledged::new_for_restore(b, &ids)
    } else {
        Err(Error::AckRequired("not accepted".into()))
    }
}

/// `restore` on an RK3568: a backup the person brought in (`library import`) goes back by
/// partition name, at or above the write floor only; the board's own start-up area stays.
fn restore_named_cmd(
    ctx: &mut Ctx,
    b: &'static BoxDef,
    a: &RestoreArgs,
    lo: Option<&libflow::LibOpts>,
) -> Result<()> {
    let folder = match (&a.backup, a.stock, &a.board, lo) {
        (Some(f), false, _, _) => f.clone(),
        (None, true, Some(k), Some(lo)) => libflow::stock_folder(lo, k)?.1,
        (None, true, _, None) => return Err(Error::Settings("--stock needs --library".into())),
        _ => {
            return Err(Error::Settings(
                "give a backup folder, or --library with --stock --board <key>".into(),
            ));
        }
    };
    let total = skyctl_imager_core::wholedisk::verify_backup_bytes(
        &skyctl_imager_core::wholedisk::read_backup_record(&folder)?,
    );
    let rec = {
        let mut done = 0u64;
        let out = &mut ctx.out;
        skyctl_imager_core::wholedisk::verify_backup(&folder, &cancel, |n| {
            done += n;
            out.simple_progress("verify_backup", done, total);
        })?
    };
    if rec.box_id != b.id {
        return Err(Error::ImageBad(format!(
            "this backup is of another box ({})",
            rec.box_id
        )));
    }
    let ack = acknowledge_restore(ctx, b, a.understood)?;
    let mut dev = connect(ctx, b)?;
    let unit = guard::read_unit(dev.as_mut(), b)?;
    let board = skyctl_imager_core::boardid::BoardId::from_rk3568_disk(&unit.identity);
    // A factory system goes back only to its own board, with no way around it.
    if let Some(lo) = lo {
        libflow::check_restore(lo, &folder, Some(&board))?;
    }
    let planner = Planner::new(b, unit)?;
    let items = flash::restore_plan(b, &planner, &folder, &rec)?;
    ctx.out.plan(&items);
    let report = {
        let out = &mut ctx.out;
        let mut p = |pr: &skyctl_imager_core::Progress| out.progress(pr);
        flash::restore_named(
            dev.as_mut(),
            flash::RestoreNamedJob {
                boxdef: b,
                ack: &ack,
                folder: &folder,
                record: &rec,
                cancel: &cancel,
                progress: &mut p,
            },
        )?
    };
    dev.reset()?;
    if let Some(lo) = lo {
        let name = folder.file_name().map(|n| n.to_string_lossy().into_owned());
        let _ = lo.lib.history(
            board.key(),
            json!({"event":"restore","backup":name,"verified":true,"by_name":true,"imported":rec.is_imported()}),
        );
    }
    ctx.out.prompt(
        "box_restarting",
        "The box restarts by itself. Wait for it to start; it comes up with the restored system.",
    );
    ctx.out.result(
        "restore",
        json!({"by_name":true,"imported":rec.is_imported(),"partitions":items,"read_back_bytes":report.read_back_bytes,"not_readable_bytes":report.not_readable_bytes}),
        &[format!("Written by name and read back ({} bytes compared, {} bytes the download mode cannot read back). Nothing below sector {} was touched.", report.read_back_bytes, report.not_readable_bytes, planner.floor())],
    );
    Ok(())
}

fn flash_cmd(ctx: &mut Ctx, b: &'static BoxDef, a: &FlashArgs) -> Result<()> {
    let vb = open_bundle(ctx, b, &a.plan.bundle)?;
    let settings = load_settings(&a.plan.settings)?;
    let seed = flash::prepare_seed(b, vb.bundle(), settings.as_ref())?;
    let ack = acknowledge(ctx, b, a.understood)?;
    let mut dev = connect(ctx, b)?;

    // The dry run, in download mode: layout, floor, and every write checked before the first.
    let unit = guard::read_unit(dev.as_mut(), b)?;
    let planner = Planner::new(b, unit)?;
    let items = flash::plan(b, &planner, &vb, seed.as_deref())?;
    ctx.out.plan(&items);
    if a.dry_run {
        ctx.out.result(
            "flash",
            json!({"dry_run":true,"nothing_written":true,"items":items}),
            &["Dry run done: nothing was written.".to_string()],
        );
        return Ok(());
    }

    let root = fingerprint_root(ctx, &a.out);
    let folder = take_fingerprint(ctx, b, dev.as_mut(), &root)?;
    ctx.out.info(&format!(
        "Unit fingerprint kept in {} (a partial copy, not a way back).",
        folder.display()
    ));

    let report = {
        let out = &mut ctx.out;
        let mut p = |pr: &skyctl_imager_core::Progress| out.progress(pr);
        flash::run(
            dev.as_mut(),
            flash::FlashJob {
                boxdef: b,
                ack: &ack,
                bundle: &vb,
                seed: seed.as_deref(),
                cancel: &cancel,
                progress: &mut p,
            },
        )?
    };
    if !a.no_reset {
        dev.reset()?;
        ctx.out.prompt(
            "box_restarting",
            "The box restarts by itself. Wait for it to start; it comes up with the new system.",
        );
    }
    ctx.out.result(
        "flash",
        json!({"dry_run":false,"fingerprint":folder,"read_back_bytes":report.read_back_bytes,"not_readable_bytes":report.not_readable_bytes,"reset":!a.no_reset,"items":items}),
        &[format!("Written and read back ({} bytes compared, {} bytes the download mode cannot read back).", report.read_back_bytes, report.not_readable_bytes)],
    );
    Ok(())
}

fn verify(out: &mut Out, path: &Path, box_id: &str) -> Result<()> {
    if disk::verify_path(out, path)? {
        return Ok(());
    }
    if path.join(fingerprint::MANIFEST).exists() {
        let fp = fingerprint::verify(path, &cancel)?;
        out.result(
            "verify",
            json!({"kind":"fingerprint","ok":true,"box":fp.box_id,"complete_regions":fp.regions.iter().filter(|r| r.complete).count(),"note":fp.note}),
            &["The fingerprint file matches its checksum.".to_string(), fp.note.clone()],
        );
        return Ok(());
    }
    let b =
        boxdef::find(box_id).ok_or_else(|| Error::Unsupported(format!("unknown box {box_id}")))?;
    if !b.supported {
        return Err(Error::Unsupported(format!(
            "{} cannot be checked: it has no definition yet",
            b.name
        )));
    }
    let bu = Bundle::open(path)?;
    let v = bundle::verify(&bu, b, &cancel, |_| {})?;
    let m = &v.bundle().manifest;
    out.result(
        "verify",
        json!({"kind":"bundle","ok":true,"title":m.title,"version":m.version,"parts":m.parts.iter().map(|p| json!({"partition":p.partition,"bytes":p.size})).collect::<Vec<_>>(),"signature_checked":v.signature.checked(),"signature":v.signature.code()}),
        &[format!("{} {}: checksums match. {}", m.title, m.version, v.signature.sentence())],
    );
    Ok(())
}

const ENTER_MASKROM: &str = "[Placeholder wording; photos come later] Maskrom mode needs the case opened. With the power and the USB-C cable unplugged, open the case and short the eMMC's clock line to ground (the guide shows where), plug in the USB-C cable to this computer, then the power, and take the short off once this tool sees the box. This tool does none of this for you.";

/// `install-usb-driver`: fetch Raspberry Pi's installer (checked by its pin), then run it where Windows
/// can show its own prompt. Never runs anything that does not match the pin.
fn install_usb_driver(
    out: &mut Out,
    dir: Option<&Path>,
    no_run: bool,
    library: Option<&Path>,
) -> Result<()> {
    use skyctl_imager_core::usbdriver;
    if !cfg!(windows) && !no_run {
        return Err(Error::Unsupported(
            "the USB driver installer is for Windows only; macOS and Linux need no driver (on Linux, see the udev rule)".into(),
        ));
    }
    // The Windows installer carries Raspberry Pi's installer unmodified in `drivers` next to this program; without it (the
    // command line alone), it is downloaded from Raspberry Pi's own release. Either way it is run only when it matches its pin.
    // Installed layout (Tauri's NSIS installer, per user): `%LOCALAPPDATA%\SkyCtl Imager\skyctl-imager.exe` with the resources beside it, so
    // `...\SkyCtl Imager\drivers\rpiboot_setup.exe`; `resources\drivers` is looked at too, in case a Tauri version puts them there.
    let bundled = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.to_path_buf()))
        .filter(|_| dir.is_none())
        .and_then(|d| {
            [d.join("drivers"), d.join("resources").join("drivers")]
                .into_iter()
                .find(|p| usbdriver::check(p).is_ok())
        });
    let (path, downloaded) = if let Some(b) = bundled {
        out.info("Using Raspberry Pi's USB driver installer that came with SkyCtl Imager (checked by SHA-256).");
        (usbdriver::check(&b)?, false)
    } else {
        let d = dir
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| usbdriver::dir_in(&disk::default_boot_root(library)));
        out.info("Downloading Raspberry Pi's USB driver installer from their release windows-v1.1 (checked by SHA-256).");
        usbdriver::fetch(&d, &mut skyctl_imager_core::bootfiles::http_get)?
    };
    let source = if downloaded {
        "downloaded"
    } else if dir.is_some() {
        "folder"
    } else {
        "bundled"
    };
    out.info_c(
        "usb_driver_installer",
        &format!("The driver installer is {} ({source}).", path.display()),
    );
    let mut ran = false;
    let mut bound = false;
    if !no_run {
        // Raspberry Pi's installer binds WinUSB (libwdi, `wdi-simple -t 0`) only to a device that is connected when it runs, and
        // prints the result only in its own window. So: insist on the box being there, run it, then read what Windows says.
        if usb_boot_state() == skyctl_imager_core::rpiboot::Bind::NoDevice {
            return Err(Error::NoBox(
                "no Raspberry Pi module in USB boot mode is connected. Connect the box with the two nRPIBOOT pads shorted and the 12 V on, then run the driver installer: it binds the driver only to a device that is there.".into(),
            ));
        }
        out.info("Starting Raspberry Pi's installer: accept Windows' prompt and press Install (keep the box connected).");
        // Start-Process goes through ShellExecute, which honours the installer's administrator manifest (Windows' own prompt).
        let status = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Start-Process -FilePath $env:SKYCTL_DRIVER_SETUP -Wait",
            ])
            .env("SKYCTL_DRIVER_SETUP", &path)
            .status()
            .map_err(|e| Error::NoBackend(format!("could not start the installer: {e}")))?;
        if !status.success() {
            return Err(Error::NoBackend(
                "the driver installer was not started (the Windows prompt was declined, or it failed)".into(),
            ));
        }
        ran = true;
        // Windows needs a moment to bind the driver and restart the device: look for up to 20 s.
        let t = std::time::Instant::now();
        loop {
            if usb_boot_state() == skyctl_imager_core::rpiboot::Bind::Bound {
                bound = true;
                break;
            }
            if t.elapsed() > std::time::Duration::from_secs(20) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        if !bound {
            return Err(Error::UsbDriverMissing(
                "Raspberry Pi's installer ran, but Windows does not show WinUSB bound to the box (Device Manager: BCM2711 Boot). Was the box connected and powered, with the pads shorted, while it ran? Try again, or bind WinUSB by hand: Device Manager, right-click BCM2711 Boot, Update driver, Browse my computer, Let me pick, Universal Serial Bus devices, WinUSB Device.".into(),
            ));
        }
    }
    out.result(
        "install_usb_driver",
        json!({"file":path,"sha256":usbdriver::SHA256,"size":usbdriver::SIZE,"url":usbdriver::URL,"downloaded":downloaded,"ran":ran,"bound":bound,"source":source,
            "licence":"Raspberry Pi's installer is not redistributed by SkyCtl Imager; see NOTICE.md"}),
        &[format!("Raspberry Pi's USB driver installer {} ({}).", if ran { "was run" } else { "is ready" }, path.display())],
    );
    Ok(())
}

/// What Windows says about the boot ROM right now (Windows only; anywhere else nothing is connected as far as this goes).
fn usb_boot_state() -> skyctl_imager_core::rpiboot::Bind {
    #[cfg(windows)]
    {
        skyctl_imager_core::rpiboot::bind_state(&skyctl_imager_core::winpnp::boot_devices())
    }
    #[cfg(not(windows))]
    skyctl_imager_core::rpiboot::Bind::NoDevice
}

fn rescue_loader(out: &mut Out, dir: Option<&Path>) -> Result<()> {
    let root = dir
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| disk::app_home().join("Rescue loader"));
    let d = if dir.is_some() {
        root.clone()
    } else {
        loader::dir_in(&root)
    };
    let mut names = vec![];
    {
        let o = &*out;
        loader::fetch(&d, &mut skyctl_imager_core::bootfiles::http_get, &mut |n| {
            o.info(&format!("Downloading {n} at the pinned commit."));
            names.push(n.to_string());
        })?;
    }
    LoaderImage::open_pinned(&d)?;
    out.result(
        "rescue_loader",
        json!({"dir":d,"file":loader::FILE_NAME,"sha256":loader::FILE_SHA256,"size":loader::FILE_SIZE,"url":loader::url(),"downloaded":names,
            "licence":"Rockchip's rkbin licence, saved next to the file; see NOTICE.md"}),
        &[format!("Rockchip's loader checked in {} (licence: {}, Rockchip Electronics).", d.display(), loader::LICENCE_NAME)],
    );
    Ok(())
}

fn rescue_acknowledge(ctx: &Ctx, flag: bool) -> Result<RescueAck> {
    if flag {
        return RescueAck::new(true);
    }
    let acks: Vec<(String, String)> = rescue::ACKS
        .iter()
        .map(|(i, t)| (i.to_string(), t.to_string()))
        .collect();
    ctx.out.ack_required(rescue::ACK_FLAG, &acks);
    if ctx.out.json || !std::io::stdin().is_terminal() {
        return Err(Error::AckRequired(format!(
            "give {} to accept the above",
            rescue::ACK_FLAG
        )));
    }
    println!("Type \"I understand\" to go on:");
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    RescueAck::new(line.trim().eq_ignore_ascii_case("I understand"))
}

fn rescue_cmd(ctx: &mut Ctx, b: &'static BoxDef, a: &RescueArgs) -> Result<()> {
    // Everything that needs no box comes first: nothing is sent unless all of it passes.
    let folder = a.fingerprint.as_deref().ok_or_else(|| Error::ZwoNeeded("no fingerprint was given (--fingerprint <folder>). Without this unit's own copy of its start there is nothing to write back.".into()))?;
    let vf = rescue::verify_fingerprint(b, folder, ctx.simulated, &cancel)?;
    let loader = if ctx.simulated {
        LoaderImage::synthetic()
    } else {
        let root = a
            .loader_dir
            .clone()
            .unwrap_or_else(|| loader::dir_in(&disk::app_home().join("Rescue loader")));
        LoaderImage::open_pinned(&root)?
    };
    let ack = rescue_acknowledge(ctx, a.understood)?;

    // The box must already be in Maskrom: this tool never puts it there.
    let out = &ctx.out;
    rescue::wait_for_maskrom(ctx.transport.as_mut(), ctx.wait, &mut || {
        out.prompt("enter_maskrom", ENTER_MASKROM)
    })?;

    let out = &mut ctx.out;
    let mut on_event = |e: rescue::RescueEvent| match e {
        rescue::RescueEvent::Notice(code, msg) => out.info_c(code, msg),
        rescue::RescueEvent::Progress(pr) => out.progress(pr),
    };
    let report = rescue::run(
        ctx.transport.as_mut(),
        rescue::RescueJob {
            boxdef: b,
            fingerprint: &vf,
            ack: &ack,
            loader: &loader,
            loader_wait: Duration::from_secs(if ctx.simulated { 5 } else { 30 }),
            cancel: &cancel,
            on_event: &mut on_event,
        },
    )?;
    ctx.out.prompt("rescue_done", "Written and read back. Take the short off the eMMC, close the case, then power the box and put it in download mode with its reset button: `skyctl-imager flash <bundle>` takes it from there.");
    ctx.out.result(
        "rescue",
        json!({"fingerprint":vf.folder(),"loader_sha256":report.loader_sha256,"gpt_was_readable":report.gpt_was_readable,"written_bytes":report.written_bytes,"read_back_bytes":report.read_back_bytes,"regions":report.regions,"next":"flash"}),
        &[format!("Rescued: {} bytes written back from the fingerprint and read back. Now use download mode and `flash`.", report.written_bytes)],
    );
    Ok(())
}
