//! The whole-disk boxes (`write_model: whole_disk`): the Raspberry Pi CM4 of the ASIAIR Plus and a
//! plain Raspberry Pi. Commands: `disks`, `backup`, `flash`, `restore`, `plan`, `boot-files`.
//! Same events and exit codes as the others (see `out.rs`).

use crate::out::Out;
use crate::vcache;
use serde_json::{Value, json};
use skyctl_imager_core::backupcheck::{self, Check, Inspection};
use skyctl_imager_core::boxdef::{self, BoxDef, DiskDef, ack_text};
use skyctl_imager_core::diskbundle::{self, DiskBundle};
use skyctl_imager_core::diskguard::{self, Ctx, EligibleDisk};
use skyctl_imager_core::guard::Acknowledged;
use skyctl_imager_core::hostdisk::{DiskInfo, HostDisks};
use skyctl_imager_core::rpiboot::BootStep;
use skyctl_imager_core::simdisk::{SimBootStep, SimHosts};
use skyctl_imager_core::wholedisk::{self, FlashJob, RestoreJob, UnexpectedOverride, VerifyJob};
use skyctl_imager_core::writeledger::WriteLedger;
use skyctl_imager_core::{Error, Progress, Result, bootfiles, seed};
use std::io::{BufRead, IsTerminal};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const ACK_FLAG: &str = "--i-understand-disk-erased";

pub struct DiskCtx<'a> {
    pub out: &'a mut Out,
    pub wait: Duration,
    pub hosts: Box<dyn HostDisks>,
    pub step: Option<Box<dyn BootStep>>,
    pub simulated: bool,
    pub home: PathBuf,
}

pub(crate) fn cancel() -> bool {
    crate::cancel::requested()
}

pub(crate) fn is_rpiboot(b: &BoxDef) -> bool {
    b.transport.as_ref().is_some_and(|t| t.kind == "rpiboot")
}

pub fn app_home() -> PathBuf {
    std::env::var_os("SKYCTL_IMAGER_HOME")
        .map(PathBuf::from)
        .or_else(|| dirs::document_dir().map(|d| d.join("SkyCtl Imager")))
        .unwrap_or_else(|| PathBuf::from("SkyCtl Imager"))
}

/// Where this tool keeps what it must remember between runs (the record of its own disk writes).
/// `SKYCTL_IMAGER_STATE`, else a `state` folder in `SKYCTL_IMAGER_HOME` (the tests), else the
/// system's per-user state folder.
pub fn state_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("SKYCTL_IMAGER_STATE") {
        return PathBuf::from(d);
    }
    if let Some(h) = std::env::var_os("SKYCTL_IMAGER_HOME") {
        return PathBuf::from(h).join("state");
    }
    dirs::state_dir()
        .or_else(dirs::data_local_dir)
        .map(|d| d.join("skyctl-imager"))
        .unwrap_or_else(|| PathBuf::from("skyctl-imager-state"))
}

/// What the person typed after `--real-*` and `--sim-disks`.
pub struct Backends<'a> {
    /// `--library`: the boot files are kept in its `cache/boot-files/`.
    pub library: Option<&'a Path>,
    pub sim_disks: Option<&'a Path>,
    pub real_disks: bool,
    pub real_usb: bool,
    pub boot_files: Option<&'a Path>,
}

/// Where the pinned boot files are kept when `--boot-files` is not given: the library's
/// `cache/boot-files/`, else `Documents/SkyCtl Imager/Boot files`.
pub fn default_boot_root(library: Option<&Path>) -> PathBuf {
    match library {
        Some(l) => l.join("cache").join("boot-files"),
        None => app_home().join("Boot files"),
    }
}

/// The boot files are there and match their pins, fetching what is missing (not a failure any
/// more: the first run downloads them). Offline with no copy: `boot_files_missing`. Returns the
/// names fetched.
pub fn ensure_boot_files(
    dir: &Path,
    get: &mut dyn FnMut(&str, u64, &mut dyn std::io::Write) -> Result<()>,
    on_file: &mut dyn FnMut(&str),
) -> Result<Vec<String>> {
    if bootfiles::check_dir(dir).is_ok() {
        return Ok(vec![]);
    }
    let mut names = vec![];
    bootfiles::fetch(dir, get, &mut |n| {
        on_file(n);
        names.push(n.to_string());
    })
    .map_err(|e| match e {
        Error::NoBackend(m) | Error::Network(m) => Error::BootFilesMissing(format!(
            "The boot files for the Raspberry Pi module are not on this computer and could not be downloaded ({m}). Connect to the internet once; they are kept in {} after that.",
            dir.display()
        )),
        e => e,
    })?;
    bootfiles::check_dir(dir)?;
    Ok(names)
}

pub fn make_ctx<'a>(
    out: &'a mut Out,
    b: &BoxDef,
    wait: Option<u64>,
    be: &Backends,
) -> Result<DiskCtx<'a>> {
    let home = app_home();
    let boot_files_root = be
        .boot_files
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| default_boot_root(be.library));
    let (hosts, step, simulated): (Box<dyn HostDisks>, Option<Box<dyn BootStep>>, bool) =
        if let Some(spec) = be.sim_disks {
            let h = SimHosts::from_spec(spec)?;
            let step: Option<Box<dyn BootStep>> = is_rpiboot(b).then(|| {
                Box::new(SimBootStep {
                    hosts: h.clone(),
                    fail: None,
                }) as Box<dyn BootStep>
            });
            (Box::new(h), step, true)
        } else if be.real_disks || (be.real_usb && is_rpiboot(b)) {
            if is_rpiboot(b) && be.real_usb && be.boot_files.is_none() {
                let dir = bootfiles::dir_in(&boot_files_root);
                let o = &*out;
                ensure_boot_files(&dir, &mut bootfiles::http_get, &mut |n| {
                    o.info(&format!(
                        "Downloading {n} from raspberrypi/usbboot at the pinned commit (first run only)."
                    ));
                })?;
            }
            let step = if is_rpiboot(b) {
                Some(real_step(be, &boot_files_root, wait)?)
            } else {
                None
            };
            let mut real = skyctl_imager_core::hostdisk_real::RealHostDisks::new();
            let json = std::env::args().any(|a| a == "--json");
            real.set_notice(Box::new(move |m| {
                if json {
                    println!(
                        "{}",
                        json!({"event":"info","code":"unmount_notice","message":m})
                    );
                } else {
                    println!("  {m}");
                }
            }));
            real.set_access_events(Box::new(move |state| {
                if json {
                    println!("{}", json!({"event":"elevate","state":state}));
                }
            }));
            (Box::new(real), step, false)
        } else {
            return Err(Error::NoBackend("no disk back end chosen: use --sim-disks <spec.json> for simulated disks, or --real-disks (the CM4 also needs --real-usb) to touch real ones".into()));
        };
    Ok(DiskCtx {
        out,
        wait: Duration::from_secs(wait.unwrap_or(120)),
        hosts,
        step,
        simulated,
        home,
    })
}

#[cfg(feature = "rpiboot")]
fn real_step(be: &Backends, root: &Path, wait: Option<u64>) -> Result<Box<dyn BootStep>> {
    if !be.real_usb {
        return Err(Error::NoBackend(
            "the CM4 needs --real-usb (and --real-disks) for the real rpiboot step".into(),
        ));
    }
    let dir = if be.boot_files.is_some() {
        root.to_path_buf()
    } else {
        bootfiles::dir_in(root)
    };
    let files = bootfiles::BootFileSet::open(&dir)?;
    Ok(Box::new(skyctl_imager_core::rpiboot::UsbBootStep::new(
        skyctl_imager_core::rpiboot_usb::NusbBus::new(),
        files,
        Duration::from_secs(wait.unwrap_or(120)),
        Duration::from_secs(1),
    )))
}

#[cfg(not(feature = "rpiboot"))]
fn real_step(_be: &Backends, _root: &Path, _wait: Option<u64>) -> Result<Box<dyn BootStep>> {
    Err(Error::NoBackend("this build has no rpiboot back end (build with --features rpiboot); use --sim-disks for simulated disks".into()))
}

pub(crate) fn gb(n: u64) -> String {
    format!("{:.1} GB", n as f64 / 1e9)
}

pub(crate) fn disk_json(d: &DiskInfo, why: &[diskguard::Reason]) -> Value {
    json!({"id":d.id,"model":d.model,"size_bytes":d.size_bytes,"bus":d.bus,"removable":d.removable,"internal":d.internal,"builtin_slot":d.is_builtin_sd_slot(),"system":d.system,
        "read_only":d.read_only,"mounts":d.mounts.iter().map(|m| m.mount_point.clone()).collect::<Vec<_>>(),
        "eligible":why.is_empty(),"reasons":why})
}

/// What the chosen image cannot take of the person's settings (its manifest's `seed.features`): said once, as a warning.
pub(crate) fn warn_seed_gaps(out: &Out, s: &seed::Settings) {
    if s.country_dropped() {
        out.warning_c(
            "country_needs_hotspot",
            "This image cannot take the Wi-Fi country without a hotspot (it is from before Nightbase 0.1.0-beta.6), so the country is not set. Turn the hotspot on, or choose a newer release (SkyCtl OS beta.6 or later).",
        );
    }
    if s.home_wifi_dropped() {
        out.warning_c(
            "home_wifi_unsupported",
            "This image cannot join a home Wi-Fi network at first start, so it is not set. Use Ethernet or the hotspot, or choose a newer release.",
        );
    }
}

pub(crate) fn policy(ctx: &DiskCtx, b: &BoxDef) -> Result<DiskDef> {
    diskguard::policy_for(ctx.hosts.as_ref(), b)
}

pub(crate) fn prompt_hardware(ctx: &DiskCtx, b: &BoxDef) {
    if is_rpiboot(b) {
        ctx.out.prompt_json_only(
            "short_nrpiboot",
            &format!(
                "Open the {} case once and short the two nRPIBOOT pads, plug a USB-C cable from the module into this computer, then power the unit with its 12 V supply. If it is already powered, power it off and on again so this command can see it appear.",
                b.name
            ),
            None,
        );
        let n = ctx.wait.as_secs();
        ctx.out.phase_begin(
            "wait_box",
            &format!(
                "==> Waiting for the {} in USB boot mode: short nRPIBOOT, plug the USB-C data cable into this computer, then apply 12 V (waiting up to {n} s; if it is already powered, power it off and on again)...",
                b.name
            ),
            None,
            "",
        );
    } else {
        ctx.out.prompt("insert_card", "Plug the SD card or USB drive into this computer (use `disks` to see it) and name it with --disk.");
    }
}

/// What the rpiboot step says, as the person sees it: the wait for the module with a countdown, each stage, each file served.
pub(crate) fn rpiboot_event(out: &mut Out, m: &str, wait: Duration) {
    if m.starts_with("waiting for the module") {
        out.waiting(
            "short nRPIBOOT, USB-C data cable in, then apply 12 V",
            out.phase_elapsed(),
            wait,
        );
    } else if m == "waiting for the disk" {
        if out.phase_code().as_deref() != Some("wait_disk") {
            out.phase_begin(
                "wait_disk",
                "Waiting for the module's disk (its eMMC) to appear on this computer (usually 10-30 s)...",
                None,
                "10-30 s",
            );
        }
        out.waiting("the eMMC is not a disk yet", out.phase_elapsed(), wait);
    } else if m == "sending the boot loader" {
        out.phase_end_with("the module was seen");
        out.phase_begin(
            "rpiboot_serve",
            "The module is in USB boot mode: sending it the boot loader, then the files it asks for (a few seconds)...",
            None,
            "a few seconds",
        );
        out.info_c(
            "rpiboot_rom_seen",
            "  stage 1: the boot loader (bootcode4.bin) is sent",
        );
    } else if m == "serving the boot files" {
        out.info_c(
            "rpiboot_files_served",
            "  stage 2: the module asks for its files, and runs the disk-sharing system from RAM",
        );
    } else if m.starts_with("served ") {
        out.info_c("rpiboot_file_served", &format!("    {m}"));
    } else {
        out.info_c("rpiboot_step", m);
    }
}

/// The disks as the rules see them, with the rpiboot step if asked for and possible.
pub(crate) fn listing(
    ctx: &mut DiskCtx,
    b: &BoxDef,
    image_bytes: u64,
    run_step: bool,
) -> Result<(DiskDef, Ctx, Vec<DiskInfo>, bool)> {
    let p = policy(ctx, b)?;
    if is_rpiboot(b) && run_step {
        prompt_hardware(ctx, b);
        let step = ctx
            .step
            .as_mut()
            .ok_or_else(|| Error::NoBackend("no rpiboot back end".into()))?;
        let out = &mut *ctx.out;
        let wait = ctx.wait;
        let (c, all, found) = wholedisk::after_rpiboot_listing(
            ctx.hosts.as_mut(),
            step.as_mut(),
            &p,
            image_bytes,
            ctx.wait,
            &cancel,
            &mut |m| rpiboot_event(out, m, wait),
        )?;
        out.phase_end();
        if found {
            out.info_c(
                "rpiboot_disk_seen",
                "The module's disk appeared on this computer.",
            );
            if cfg!(target_os = "macos") && !ctx.simulated {
                out.warning_c("macos_unreadable_dialog", "macOS may say the disk is not readable. Click Ignore, never Initialize: Initialize would erase it.");
            }
        }
        return Ok((p, c, all, found));
    }
    let all = ctx.hosts.list()?;
    Ok((
        p,
        Ctx {
            baseline: None,
            image_bytes,
        },
        all,
        true,
    ))
}

/// `--disk <id>` of a CM4 whose disk is ALREADY there (the step ran earlier, the cable is still in): the rpiboot step is skipped
/// when the guard identifies that exact disk as this box's module by its own rules (model `RPi-MSD|mmcblk0`, an external USB disk
/// of the right size, not a system disk). The only rule that cannot hold is "it appeared after the step of this run", which is
/// what the skip replaces; a flash still needs the backup's identity to match this disk before the first write.
fn already_there(
    ctx: &mut DiskCtx,
    b: &BoxDef,
    image_bytes: u64,
    id: &str,
) -> Result<Option<EligibleDisk>> {
    let mut p = policy(ctx, b)?;
    if p.model_contains.is_none() {
        return Ok(None);
    }
    p.fresh_after_rpiboot = false;
    let all = ctx.hosts.list()?;
    let c = Ctx {
        baseline: None,
        image_bytes,
    };
    let Some(d) = all.iter().find(|d| d.id == id) else {
        return Ok(None);
    };
    if !diskguard::evaluate(&p, d, &c).is_empty() {
        return Ok(None);
    }
    let sel = diskguard::select(&p, &all, &c, Some(id))?;
    let i = sel.info();
    ctx.out.info_c(
        "rpiboot_skipped",
        &format!(
            "{} is already there and identifies as this box's module ({}, {}, {}): the rpiboot step is not needed, skipping it. (Nothing is sent to the module.)",
            i.id,
            i.model.trim(),
            gb(i.size_bytes),
            i.bus.name()
        ),
    );
    // The plan's two USB boot steps are not run: say so, so none is left blank.
    let why = format!("{} is already there as a disk", i.id);
    ctx.out
        .phase_skipped("wait_box", "Looking for the module", &why, None);
    ctx.out.phase_skipped(
        "rpiboot_serve",
        "Sending the module its boot files",
        &why,
        None,
    );
    Ok(Some(sel))
}

/// Runs the rpiboot step if the box has one, then picks the disk by the rules.
pub(crate) fn acquire(
    ctx: &mut DiskCtx,
    b: &BoxDef,
    image_bytes: u64,
    requested: Option<&str>,
) -> Result<EligibleDisk> {
    if is_rpiboot(b)
        && let Some(id) = requested
        && let Some(d) = already_there(ctx, b, image_bytes, id)?
    {
        return Ok(d);
    }
    if !is_rpiboot(b) {
        prompt_hardware(ctx, b);
    }
    let (p, c, all, found) = listing(ctx, b, image_bytes, true)?;
    if !found {
        return Err(Error::NoDisk(format!(
            "no disk that identifies as the module appeared after the rpiboot step in {} s",
            ctx.wait.as_secs()
        )));
    }
    let d = diskguard::select(&p, &all, &c, requested)?;
    let i = d.info();
    ctx.out.info_with(
        "disk_selected",
        &format!(
            "Disk {} ({}, {}, {}) will be used.",
            i.id,
            i.model.trim(),
            gb(i.size_bytes),
            i.bus.name()
        ),
        json!({"disk":i.id}),
    );
    Ok(d)
}

pub fn disks(ctx: &mut DiskCtx, b: &BoxDef, rpiboot: bool) -> Result<()> {
    if rpiboot && !is_rpiboot(b) {
        return Err(Error::Unsupported(format!(
            "{} has no rpiboot step",
            b.name
        )));
    }
    let (p, c, all, _) = listing(ctx, b, 0, rpiboot)?;
    let cands = diskguard::candidates(&p, &all, &c);
    let list: Vec<Value> = cands.iter().map(|(d, w)| disk_json(d, w)).collect();
    let mut human = vec![format!(
        "Disks of this computer for {} (size {} to {}):",
        b.name,
        gb(p.min_bytes),
        gb(p.max_bytes)
    )];
    for (d, w) in &cands {
        human.push(format!(
            "  {}  {}  {}  {}",
            d.id,
            gb(d.size_bytes),
            d.bus.name(),
            d.model.trim()
        ));
        if w.is_empty() {
            human.push("      eligible".into());
        } else {
            for r in w {
                human.push(format!("      not eligible: {}", r.message));
            }
        }
    }
    if cands.is_empty() {
        human.push("  (no disks)".into());
    }
    if is_rpiboot(b) && !rpiboot {
        human.push("Run with --rpiboot to run the rpiboot step first: only a disk that appears after it can be eligible.".into());
    }
    ctx.out.result("disks", json!({"box":b.id,"simulated":ctx.simulated,"rpiboot_ran":rpiboot,"min_bytes":p.min_bytes,"max_bytes":p.max_bytes,"disks":list}), &human);
    Ok(())
}

pub struct FlashArgs<'a> {
    pub bundle: &'a Path,
    pub settings: Option<seed::Settings>,
    pub disk: Option<&'a str>,
    pub backup: Option<&'a Path>,
    pub backup_to: Option<&'a Path>,
    /// A backup folder of the stock system to take the firmware from (see `--firmware-from`).
    pub firmware_from: Option<&'a Path>,
    /// `--firmware-file`: files the person supplies themselves (docs/firmware-policy.md).
    pub firmware_files: &'a [PathBuf],
    pub understood: bool,
    pub dry_run: bool,
    /// `--i-understand-backup-unexpected` and `--confirm-unexpected <id>`: both, or neither works.
    pub override_unexpected: bool,
    /// `--i-accept-the-wrong-box-image-may-leave-the-usb-hub-dead` (with `--confirm-unexpected`): the expert override of the box identity check.
    pub override_wrong_box: bool,
    pub confirm_unexpected: Option<String>,
    /// Seconds between a passed backup check and the first write (with `backup_to`).
    pub gate_pause: u64,
    /// Do the checksums again even if the cache says they were checked.
    pub recheck_backup: bool,
    /// `--backup-card`: a plain Raspberry Pi card or drive is backed up first, into the library's `cards/` entry (needs `lib`).
    pub backup_card: bool,
    /// The library, when the run uses one (see `libflow.rs`).
    pub lib: Option<&'a crate::libflow::LibOpts>,
}

pub(crate) fn open_bundle(
    ctx: &mut DiskCtx,
    b: &BoxDef,
    path: &Path,
) -> Result<diskbundle::VerifiedDiskBundle> {
    if !diskbundle::looks_like(path) {
        return Err(Error::ImageBad(format!(
            "{} is not a whole-disk bundle (no manifest.json with manifest_version)",
            path.display()
        )));
    }
    let bu = DiskBundle::open(path)?;
    let total = bu.verify_bytes();
    let mut done = 0u64;
    let out = &mut *ctx.out;
    out.phase_bytes("verify_bundle", total);
    let r = diskbundle::verify(&bu, b, &cancel, |n| {
        done += n;
        out.simple_progress("verify_bundle", done, total);
    });
    if let Ok(v) = &r {
        out.phase_end();
        if v.signature == skyctl_imager_core::manifestsig::SigState::Skipped {
            out.warning_c("signature_skipped", v.signature.sentence());
        }
    }
    r
}

pub(crate) fn acknowledge(ctx: &DiskCtx, b: &BoxDef, flag: bool) -> Result<Acknowledged> {
    let ids = b.acknowledgements.clone();
    if flag {
        return Acknowledged::new(b, &ids);
    }
    let acks: Vec<(String, String)> = ids
        .iter()
        .map(|a| (a.clone(), ack_text(a).to_string()))
        .collect();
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

/// The backup, checked against its checksums and against what the box's stock system looks like
/// (`backup_unexpected` when it does not, unless the person's complete override covers it).
pub(crate) fn verified_backup(
    ctx: &mut DiskCtx,
    b: &BoxDef,
    folder: &Path,
    ov: Option<&UnexpectedOverride>,
    recheck: bool,
) -> Result<wholedisk::ProofResult> {
    let rec = wholedisk::read_backup_record(folder)?;
    let total = wholedisk::verify_backup_bytes(&rec);
    let mut done = 0u64;
    let out = &mut *ctx.out;
    let cached = if recheck {
        None
    } else {
        vcache::checked_at(folder, &rec)
    };
    if let Some(at) = cached {
        let ago = skyctl_imager_core::util::now_unix().max(0) as u64;
        // Just made by this very run: nothing to explain.
        let fresh = ago.saturating_sub(at) < 120;
        if fresh {
            out.event("info", json!({"code":"backup_checksums_cached","message":"The checksums were checked by this very run: not read again.","fresh":true}));
            // A plan with --backup lists the check: it ends "skipped" too (said only in JSON, the text already told).
            out.phase_skipped_say(
                "verify_backup",
                "Checking the backup",
                "already checked a moment ago",
                Some(at),
                false,
            );
        } else {
            out.info_c(
            "backup_checksums_cached",
            &format!(
                "The backup's checksums were checked {} ago and the files have not changed (same path, sizes and dates): not reading {} again. Give --recheck-backup to check them again.",
                crate::out::human_secs(ago.saturating_sub(at)),
                gb(total)
            ),
        );
            out.phase_skipped(
                "verify_backup",
                "Checking the backup",
                &format!(
                    "already checked at {} ({} ago)",
                    crate::out::clock_hhmm(at),
                    crate::out::human_secs(ago.saturating_sub(at))
                ),
                Some(at),
            );
        }
        out.phase_begin(
            "inspect_backup",
            "Checking that the backup looks like this box's stock system and reading its USB 3 firmware (about 1-2 min)...",
            None,
            "1-2 min",
        );
        let r = wholedisk::backup_proof_opts(folder, b, ov, &cancel, |_| {}, true);
        if r.is_ok() {
            out.phase_end();
        }
        return r;
    }
    out.phase_bytes("verify_backup", total);
    let r = wholedisk::backup_proof_opts(
        folder,
        b,
        ov,
        &cancel,
        |n| {
            done += n;
            out.simple_progress("verify_backup", done, total);
            if done >= total && out.phase_code().is_none() {
                // The checksums are done; the rest of the call reads the backup as a disk (partition table, boot and root partitions, the USB 3 firmware).
                out.phase_begin(
                "inspect_backup",
                "Checking that the backup looks like this box's stock system and reading its USB 3 firmware (about 1-2 min)...",
                None,
                "1-2 min",
            );
            }
        },
        false,
    );
    if r.is_ok() {
        out.phase_end();
        vcache::store(folder, &rec);
    }
    r
}

/// Said in capitals, once, when a flash goes on over a backup that failed its checks.
pub(crate) fn warn_overridden(ctx: &DiskCtx, reasons: &[String], folder: &Path) {
    ctx.out.warning_c("backup_unexpected_overridden", "THE BACKUP DOES NOT LOOK LIKE THIS BOX'S STOCK SYSTEM, AND YOU CHOSE TO FLASH OVER IT ANYWAY. If this backup is not what you think, there may be no way back to the factory system. These checks failed:");
    for r in reasons {
        ctx.out.warning(&format!("  - {r}"));
    }
    ctx.out.event("backup_unexpected_overridden", json!({"reasons":reasons,"backup":folder,"note":"recorded in the backup's backup.json and flash.log"}));
}

/// In a terminal the person must also type it. Without one (or with --json) both flags were needed already.
pub(crate) fn confirm_in_terminal(ctx: &DiskCtx) -> Result<()> {
    if ctx.out.json || !std::io::stdin().is_terminal() {
        return Ok(());
    }
    println!(
        "Type \"I understand\" to erase this disk over a backup that does not look like the stock system:"
    );
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    if line.trim().eq_ignore_ascii_case("I understand") {
        Ok(())
    } else {
        Err(Error::AckRequired("the override was not confirmed".into()))
    }
}

fn check_lines(checks: &[Check]) -> Vec<String> {
    checks
        .iter()
        .map(|c| {
            format!(
                "  {}  {}: {}",
                if c.ok { "ok  " } else { "FAIL" },
                c.id,
                c.detail
            )
        })
        .collect()
}

/// What the person is told about the firmware the backup gave, and the files for the seed. A
/// missing file that is not required is a warning (the flash goes on); a required one is refused.
pub(crate) fn firmware_for_seed(
    ctx: &DiskCtx,
    b: &BoxDef,
    ins: &Inspection,
    has_settings: bool,
    ov: Option<&UnexpectedOverride>,
    id: &str,
    overridden: &mut Vec<String>,
) -> Result<Vec<(String, Vec<u8>)>> {
    ctx.out.phase_begin(
        "read_firmware",
        "Taking the USB 3 firmware out of the backup (a few seconds)...",
        None,
        "a few seconds",
    );
    for f in &ins.firmware {
        if f.found {
            ctx.out.info_c("firmware_found", &format!(
                "Firmware {} ({} bytes, SHA-256 {}) found in the backup; it goes into the seed.",
                f.seed_name, f.size, f.sha256
            ));
        } else {
            let means = b
                .firmware
                .iter()
                .find(|d| d.seed_name == f.seed_name)
                .map(|d| d.missing_means.as_str())
                .unwrap_or("");
            let msg = format!(
                "Firmware {} was not taken from the backup ({}): {means}",
                f.seed_name, f.note
            );
            // Said before any refusal: a window asks for the firmware's stock backup on this code.
            ctx.out.warning_c("firmware_missing", &msg);
            if f.required {
                // A required file that is missing is a "looks like stock" failure: overridable the same way.
                let given = ov.is_some_and(|o| {
                    o.understood
                        && o.confirm_id
                            .as_deref()
                            .map(|x| x.trim().to_lowercase())
                            .as_deref()
                            == Some(id)
                });
                if !given {
                    return Err(Error::BackupUnexpected(format!(
                        "{msg} (to flash anyway, give BOTH --i-understand-backup-unexpected AND --confirm-unexpected {id})"
                    )));
                }
                overridden.push(format!("firmware {}: {}", f.seed_name, f.note));
            }
        }
    }
    if !ins.firmware_files.is_empty() && !has_settings {
        ctx.out.warning_c("seed_without_settings", "No --settings, so no seed is written and the firmware found in the backup is not installed: the USB 3 ports stay dead. Give --settings to write a seed.");
    }
    ctx.out.phase_end();
    Ok(ins.firmware_files.clone())
}

pub fn backup(
    ctx: &mut DiskCtx,
    b: &'static BoxDef,
    disk: Option<&str>,
    out_dir: Option<&Path>,
) -> Result<()> {
    let chosen = acquire(ctx, b, 0, disk)?;
    let root = out_dir.map(|p| p.to_path_buf()).unwrap_or_else(|| {
        ctx.home.join(if ctx.simulated {
            "Simulated backups"
        } else {
            "Backups"
        })
    });
    let (folder, rec) = run_backup(ctx, b, &chosen, &root)?;
    // The backup was read back and matches its checksums. Does it look like this box's stock system?
    let ins = if b.backup_expect.is_some() {
        Some(backupcheck::inspect_backup(&folder, &rec, b)?)
    } else {
        None
    };
    let ok = ins.as_ref().is_none_or(|i| i.ok());
    let mut human = vec![
        format!("Backup kept and checked in {}", folder.display()),
        rec.note.clone(),
    ];
    if let Some(i) = &ins {
        human.push(if ok {
            "It looks like the stock system of this box:".into()
        } else {
            "It does NOT look like the stock system of this box:".into()
        });
        human.extend(check_lines(&i.checks));
    }
    ctx.out.result(
        "backup",
        json!({"folder":folder,"box":b.id,"identity":rec.identity,"uncompressed_size":rec.uncompressed_size,"size":rec.size,"sha256":rec.sha256,"verified":true,"nothing_written":true,"note":rec.note,
            "expectations_ok":ok,"checks":ins.as_ref().map(|i| i.checks.clone()),"firmware":ins.as_ref().map(|i| i.firmware.clone())}),
        &human,
    );
    match ins {
        Some(i)
            if i.checks
                .iter()
                .any(|c| c.id == backupcheck::BOX_IDENTITY && !c.ok) =>
        {
            let why = i
                .checks
                .iter()
                .find(|c| c.id == backupcheck::BOX_IDENTITY)
                .map(|c| c.detail.clone())
                .unwrap_or_default();
            Err(Error::WrongBox(format!(
                "{why} (the backup is kept in {}: do not delete it, and make it again with the right --box if this is another box)",
                folder.display()
            )))
        }
        Some(i) if !ok => Err(Error::BackupUnexpected(format!(
            "{} (the backup is kept in {}: do not delete it)",
            i.failures().join("; "),
            folder.display()
        ))),
        _ => Ok(()),
    }
}

pub(crate) fn run_backup(
    ctx: &mut DiskCtx,
    b: &'static BoxDef,
    chosen: &EligibleDisk,
    root: &Path,
) -> Result<(PathBuf, wholedisk::BackupRecord)> {
    let before: Vec<_> = std::fs::read_dir(root)
        .map(|d| d.flatten().map(|e| e.file_name()).collect())
        .unwrap_or_default();
    let out = &mut *ctx.out;
    // The step's own line ("Reading the whole disk into a backup (...") says it in text mode.
    out.event(
        "info",
        json!({"code":"backup_started","message":"Reading the whole disk into a backup."}),
    );
    let mut p = |pr: &Progress| out.progress(pr);
    let r = wholedisk::backup(ctx.hosts.as_mut(), chosen, b, root, &cancel, &mut p);
    if let Ok((folder, rec)) = &r {
        // `backup` has just read the whole backup back and compared its checksums.
        vcache::store(folder, rec);
    }
    if matches!(r, Err(Error::Cancelled)) {
        // A stopped backup is not a backup: the partial folder is removed.
        if let Ok(d) = std::fs::read_dir(root) {
            for e in d.flatten() {
                if !before.contains(&e.file_name()) && e.path().is_dir() {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
    }
    r
}

/// The `gate` event: what the check of the backup found, before anything is erased.
pub(crate) fn emit_gate(ctx: &DiskCtx, b: &BoxDef, folder: &Path, passed_hint: Option<bool>) {
    let Ok(rec) = wholedisk::read_backup_record(folder) else {
        return;
    };
    let Ok(ins) = backupcheck::inspect_backup(folder, &rec, b) else {
        return;
    };
    let passed = passed_hint.unwrap_or_else(|| ins.ok());
    let checks: Vec<Value> = ins
        .checks
        .iter()
        .map(|c| json!({"id":c.id,"ok":c.ok,"overridable":c.ok || c.id != backupcheck::BOX_IDENTITY,"message":c.detail}))
        .collect();
    ctx.out.event(
        "gate",
        json!({"passed":passed,"identity8":wholedisk::confirm_id(&rec),"folder":folder,"checks":checks}),
    );
}

/// The result of the checks of a backup that was NOT made in this run (`--backup`): the same `gate` event, marked `existing`, so a
/// window shows what was checked either way. There is no pause after it.
fn emit_gate_existing(ctx: &DiskCtx, b: &BoxDef, folder: &Path, passed: bool) {
    let Ok(rec) = wholedisk::read_backup_record(folder) else {
        return;
    };
    let Ok(ins) = backupcheck::inspect_backup(folder, &rec, b) else {
        return;
    };
    let checks: Vec<Value> = ins
        .checks
        .iter()
        .map(|c| json!({"id":c.id,"ok":c.ok,"overridable":c.ok || c.id != backupcheck::BOX_IDENTITY,"message":c.detail}))
        .collect();
    ctx.out.event(
        "gate",
        json!({"passed":passed,"existing":true,"identity8":wholedisk::confirm_id(&rec),"folder":folder,"created_utc":rec.created_utc,"checks":checks}),
    );
}

/// The pause after a passed check: one `gate_tick` a second, and a stop in it writes nothing.
pub(crate) fn gate_pause(ctx: &DiskCtx, secs: u64) -> Result<()> {
    if secs == 0 {
        return Ok(());
    }
    let msg = format!(
        "The backup passed its check. Writing starts in {secs} seconds; stop now (Ctrl-C) and nothing is erased."
    );
    ctx.out.prompt_json_only("gate_pause", &msg, Some(secs));
    ctx.out
        .phase_begin("gate_pause", &format!("==> {msg}"), None, "");
    for left in (1..=secs).rev() {
        ctx.out.event("gate_tick", json!({"remaining":left}));
        ctx.out.waiting(
            "press Ctrl-C to stop; nothing is erased yet",
            Duration::from_secs(secs - left),
            Duration::from_secs(secs),
        );
        for _ in 0..10 {
            if cancel() {
                return Err(Error::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    if cancel() {
        return Err(Error::Cancelled);
    }
    ctx.out.phase_end();
    ctx.out.info_c("gate_passed", "No stop: writing starts.");
    Ok(())
}

/// The firmware out of a backup folder (`--firmware-from`), with the identity of the disk that
/// backup was taken from: the files may be used only when that is the unit being written.
pub(crate) struct FirmwareFromBackup {
    pub identity: String,
    pub files: Vec<(String, Vec<u8>)>,
}

/// The box's firmware files out of a backup folder of the stock system (`--firmware-from`). The
/// folder is checked (checksums), must be a backup of this box, and is read for the firmware only.
/// Whether it is a backup of THIS unit is decided by [`require_same_unit`] once the unit is known.
pub(crate) fn firmware_from_folder(
    ctx: &mut DiskCtx,
    b: &'static BoxDef,
    folder: &Path,
) -> Result<FirmwareFromBackup> {
    let out = &mut *ctx.out;
    let rec = wholedisk::verify_backup(folder, &cancel, |_| {})?;
    if rec.box_id != b.id {
        return Err(Error::Settings(format!(
            "--firmware-from: that backup is of another box ({})",
            rec.box_id
        )));
    }
    let ins = backupcheck::inspect_backup(folder, &rec, b)?;
    for f in &ins.firmware {
        out.info(&format!(
            "--firmware-from {}: {} {}",
            folder.display(),
            f.seed_name,
            f.note
        ));
    }
    if ins.firmware_files.is_empty() {
        return Err(Error::Settings(format!(
            "--firmware-from: no firmware of this box was found in {}",
            folder.display()
        )));
    }
    Ok(FirmwareFromBackup {
        identity: rec.identity,
        files: ins.firmware_files,
    })
}

/// `--firmware-from` is the same-unit route: the backup must be of the unit being written, as
/// its own identity, or one of the identities `unit` lists (the disk now, this unit's other
/// backups), or one a write of this tool's own record leads from (the write ledger). Otherwise
/// nothing is used and the run stops before any write.
pub(crate) fn require_same_unit(
    b: &BoxDef,
    src: &FirmwareFromBackup,
    unit: &[&str],
    ledger: &WriteLedger,
) -> Result<()> {
    if unit
        .iter()
        .any(|u| *u == src.identity || ledger.chain_reaches(&b.id, &src.identity, u))
    {
        return Ok(());
    }
    Err(Error::FirmwareOtherUnit(
        "--firmware-from: that backup is not of the unit being written, so its firmware is not used. A unit's firmware is used only on that unit (docs/firmware-policy.md). Give this unit's own factory backup. If you have the right to use a firmware file on this unit under your own agreement, supply it yourself with --firmware-file <FILE>."
            .to_string(),
    ))
}

fn check_firmware_unit(
    b: &BoxDef,
    src: Option<&FirmwareFromBackup>,
    proof: Option<&diskguard::BackupProof>,
) -> Result<()> {
    let Some(src) = src else { return Ok(()) };
    let ids: Vec<&str> = proof.iter().map(|p| p.identity()).collect();
    let ledger = WriteLedger::in_dir(&state_dir());
    require_same_unit(b, src, &ids, &ledger).map_err(|e| match (&e, ids.is_empty()) {
        (Error::FirmwareOtherUnit(m), true) => Error::FirmwareOtherUnit(format!(
            "{m} (There is no backup of the disk being written in this run, so it cannot be told whose the firmware is: add --backup or --backup-to.)"
        )),
        _ => e,
    })
}

/// `--firmware-file`: files the person supplies. Checked for what they are (the name the box
/// expects, not empty, within the box's size limit), never for where they came from. Said plainly
/// in the run: which file, its size and SHA-256, and that the person supplied it.
pub(crate) fn supplied_firmware(
    ctx: &mut DiskCtx,
    b: &BoxDef,
    files: &[PathBuf],
) -> Result<Vec<(String, Vec<u8>)>> {
    use sha2::{Digest, Sha256};
    let mut out: Vec<(String, Vec<u8>)> = vec![];
    for p in files {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let Some(def) = b.firmware.iter().find(|f| f.seed_name == name) else {
            let expected: Vec<&str> = b.firmware.iter().map(|f| f.seed_name.as_str()).collect();
            return Err(Error::Settings(if expected.is_empty() {
                format!(
                    "--firmware-file {}: this box takes no firmware file",
                    p.display()
                )
            } else {
                format!(
                    "--firmware-file {}: this box expects a file named {}",
                    p.display(),
                    expected.join(" or ")
                )
            }));
        };
        if out.iter().any(|(n, _)| *n == name) {
            return Err(Error::Settings(format!(
                "--firmware-file: {name} was given twice"
            )));
        }
        let data = std::fs::read(p).map_err(|e| Error::unreadable("--firmware-file", p, &e))?;
        if data.is_empty() {
            return Err(Error::Settings(format!(
                "--firmware-file {}: the file is empty",
                p.display()
            )));
        }
        if data.len() as u64 > def.max_bytes {
            return Err(Error::Settings(format!(
                "--firmware-file {}: {} bytes is more than the {} bytes this box's {name} can be",
                p.display(),
                data.len(),
                def.max_bytes
            )));
        }
        let sum = hex::encode(Sha256::digest(&data));
        ctx.out.info_with(
            "firmware_supplied",
            &format!(
                "Firmware {name} ({} bytes, SHA-256 {sum}) was supplied by you with --firmware-file and is used as given. SkyCtl Imager did not check where it came from or whether you may use it; it is not kept in the library.",
                data.len()
            ),
            json!({"name":name,"bytes":data.len(),"sha256":sum,"supplied_by":"person"}),
        );
        out.push((name, data));
    }
    Ok(out)
}

/// The firmware that goes into the seed: what the person supplied first (it wins), then the
/// board's own, then what a same-unit `--firmware-from` gave for names still missing.
pub(crate) fn merge_firmware(
    own: &[(String, Vec<u8>)],
    from_unit: &[(String, Vec<u8>)],
    supplied: &[(String, Vec<u8>)],
) -> Vec<(String, Vec<u8>)> {
    let mut all = supplied.to_vec();
    for (n, d) in own.iter().chain(from_unit.iter()) {
        if !all.iter().any(|(m, _)| m == n) {
            all.push((n.clone(), d.clone()));
        }
    }
    all
}

/// The plan of a flash, said before anything starts: what will happen, in order.
fn say_plan(ctx: &DiskCtx, b: &BoxDef, a: &FlashArgs) {
    let mut steps: Vec<(&str, String)> = vec![];
    let size_of = |p: &Path| -> Option<u64> {
        if diskbundle::looks_like(p) {
            DiskBundle::open(p).ok().map(|bu| bu.verify_bytes())
        } else {
            None
        }
    };
    steps.push((
        "verify_bundle",
        match size_of(a.bundle) {
            Some(n) => format!("Check the system bundle: its checksums ({}).", gb(n)),
            None => "Check the system bundle: its checksums.".into(),
        },
    ));
    if let Some(f) = a.backup {
        let n = wholedisk::read_backup_record(f)
            .ok()
            .map(|r| wholedisk::verify_backup_bytes(&r));
        steps.push((
            "verify_backup",
            match n {
                Some(n) => format!(
                    "Check the backup of the stock system ({}: both checksums, then that it looks like this box's stock system and has its USB 3 firmware). This is the slow check.",
                    gb(n)
                ),
                None => "Check the backup of the stock system (its checksums, and that it looks like this box's stock system).".into(),
            },
        ));
    }
    if is_rpiboot(b) {
        steps.push(("wait_box", format!(
            "Look for the {}: you short nRPIBOOT, plug the USB-C data cable in, then apply 12 V (up to {} s). You can do this right now, while the checks above run: in USB boot mode the module just waits to be found.",
            b.name,
            ctx.wait.as_secs()
        )));
        steps.push((
            "rpiboot_serve",
            "Send the module its boot files over USB, so its eMMC appears here as a disk.".into(),
        ));
    } else {
        steps.push((
            "wait_disk",
            "Find the card or drive you named, and check it is not a disk of this computer.".into(),
        ));
    }
    let card = !is_rpiboot(b) && !b.requires_backup;
    if a.backup_to.is_some() || a.backup_card {
        steps.push((
            "backup",
            if card {
                "Back up the card or drive first (skipped when it is blank), then check that backup. Your choice: nothing is written if it fails.".into()
            } else {
                "Read the whole disk into a new backup, then check that backup.".into()
            },
        ));
    }
    if a.backup_to.is_some() && !card && a.gate_pause > 0 {
        steps.push((
            "gate_pause",
            format!(
                "Pause {} s (Ctrl-C then stops everything and nothing is erased).",
                a.gate_pause
            ),
        ));
    }
    steps.push((
        "write",
        format!(
            "Erase and write the disk{}.",
            if a.settings.is_some() {
                ", with the first-boot seed (your settings) merged in"
            } else {
                ""
            }
        ),
    ));
    steps.push((
        "read_back",
        "Read the whole disk back and compare it, byte by byte.".into(),
    ));
    steps.push(("eject", "Eject the disk.".into()));
    ctx.out.run_plan("This run will:", &steps);
}

/// Where the optional backup of a card goes.
pub(crate) enum CardTarget<'a> {
    Folder(&'a Path),
    Library(&'a skyctl_imager_core::library::Library),
}

const CARD_MARGIN: u64 = 256 << 20;

/// The optional backup of a plain Raspberry Pi card or drive: skipped for a blank card, refused
/// (before any read of the card's data) when it will not fit, read and checked with the same code
/// as the CM4's, and kept in the folder or in the library's `cards` entry. Returns the library
/// key and backup id when it went to a library. A failure stops the run: nothing was written.
fn card_backup(
    ctx: &mut DiskCtx,
    chosen: &EligibleDisk,
    target: &CardTarget,
) -> Result<Option<(skyctl_imager_core::library::Library, String, String)>> {
    let b = boxdef::find("raspberry-pi").expect("the Raspberry Pi box");
    let failed = |e: Error| {
        match e {
        Error::Cancelled => Error::Cancelled,
        e @ (Error::BackupNoSpace(_) | Error::LibraryLost(_)) => e,
        Error::Io(io) if io.raw_os_error() == Some(28) || io.kind() == std::io::ErrorKind::StorageFull => {
            Error::BackupNoSpace("The backup ran out of room where it goes. Nothing was written to the card. Choose another folder or drive, or write without a backup.".into())
        }
        e => Error::CardBackupFailed(format!(
            "The card could not be backed up: {e}. Nothing was written to it. Try again, or write without a backup."
        )),
    }
    };
    let sv = wholedisk::survey_card(ctx.hosts.as_mut(), chosen).map_err(failed)?;
    if sv.partitions == 0 {
        ctx.out.info_with(
            "backup_skipped_blank",
            "The card or drive holds no partitions, so there is nothing to back up.",
            json!({"size_bytes":sv.size,"partitions":0}),
        );
        return Ok(None);
    }
    let root = match target {
        CardTarget::Folder(d) => d.to_path_buf(),
        CardTarget::Library(l) => {
            l.ensure_reachable()?;
            l.staging_dir()
        }
    };
    std::fs::create_dir_all(&root).map_err(|e| failed(Error::Io(e)))?;
    if skyctl_imager_core::library::fs_kind(&root) == "msdos" && sv.estimate > (3 << 30) + (1 << 29)
    {
        return Err(Error::BackupNoSpace(format!(
            "The backup would be about {} and the drive it goes to is formatted FAT, where a file cannot be 4 GB. Choose another drive, or write without a backup. Nothing was written.",
            gb(sv.estimate)
        )));
    }
    let need = sv.estimate + CARD_MARGIN;
    // Simulated disks only: a test says how much room there is (the real file system's is not the test's to set).
    let sim_free = ctx
        .simulated
        .then(|| {
            std::env::var("SKYCTL_IMAGER_SIM_FREE_BYTES")
                .ok()?
                .parse::<u64>()
                .ok()
        })
        .flatten();
    if let Some(free) = sim_free.or_else(|| skyctl_imager_core::library::free_bytes(&root))
        && free < need
    {
        return Err(Error::BackupNoSpace(format!(
            "The backup needs about {} and there is {} free where it goes. Choose another folder or drive, or write without a backup. Nothing was written.",
            gb(need),
            gb(free)
        )));
    }
    ctx.out.info_with(
        "backup_estimate",
        &format!(
            "Backing up the card first: {} on the card, about {} once compressed.",
            gb(sv.size),
            gb(sv.estimate)
        ),
        json!({"size_bytes":sv.size,"estimate_bytes":sv.estimate,"partitions":sv.partitions}),
    );
    let before: Vec<_> = std::fs::read_dir(&root)
        .map(|d| d.flatten().map(|e| e.file_name()).collect())
        .unwrap_or_default();
    let made = run_backup(ctx, b, chosen, &root);
    let (folder, rec) = match made {
        Ok(x) => x,
        Err(e) => {
            if let Ok(d) = std::fs::read_dir(&root) {
                for e in d.flatten() {
                    if !before.contains(&e.file_name()) && e.path().is_dir() {
                        let _ = std::fs::remove_dir_all(e.path());
                    }
                }
            }
            return Err(failed(e));
        }
    };
    match target {
        CardTarget::Folder(_) => {
            ctx.out.info_with(
                "backup_done",
                &format!("Backup kept and checked in {}.", folder.display()),
                json!({"folder":folder}),
            );
            Ok(None)
        }
        CardTarget::Library(l) => {
            l.ensure_reachable()?;
            let mut r = l.touch_card(chosen.info())?;
            let e = l.keep_backup(&r.board_key, &folder, "card", &rec, "made", None, true)?;
            let kept = l.backup_folder(&r.board_key, &e.id);
            vcache::store(&kept, &rec);
            let id = e.id.clone();
            let key = r.board_key.clone();
            l.add_backup(&mut r, e)?;
            l.history(
                &key,
                json!({"event":"backup","backup":id,"kind":"card","checks":"pass"}),
            )?;
            ctx.out.info_with(
                "backup_done",
                &format!(
                    "Backup kept and checked in the library: {}.",
                    kept.display()
                ),
                json!({"folder":kept,"library":true}),
            );
            Ok(Some(((*l).clone(), key, id)))
        }
    }
}

pub fn flash(ctx: &mut DiskCtx, b: &'static BoxDef, a: FlashArgs) -> Result<()> {
    if let Some(lo) = a.lib {
        if is_rpiboot(b) {
            return crate::libflow::flash(ctx, b, a, lo);
        }
        if !a.backup_card {
            ctx.out.info_c(
                "library_not_used",
                "This box is written to a card or drive: unless you ask for a backup of the card (--backup-card), nothing is backed up and the library is not used.",
            );
        }
    }
    if !a.dry_run {
        say_plan(ctx, b, &a);
    }
    let vb = open_bundle(ctx, b, a.bundle)?;
    let manifest = vb.bundle().manifest.clone();
    let needs_backup = diskbundle::needs_backup(b, &manifest);
    // What can be refused from the command line is refused before any hardware step.
    if needs_backup && a.backup.is_none() && a.backup_to.is_none() {
        return Err(Error::BackupRequired(format!(
            "{} needs a full backup of this unit before it is written: give --backup <folder> (a backup made by `backup`) or --backup-to <dir> to make one in this same run",
            b.name
        )));
    }
    // A plain Raspberry Pi card or drive: a backup of it is the person's choice, never required.
    let is_card = !is_rpiboot(b) && !needs_backup;
    if a.backup_card && (!is_card || a.lib.is_none()) {
        return Err(Error::Settings(
            "--backup-card is for a card or drive of a plain Raspberry Pi and needs --library <folder>; or give --backup-to <dir> to keep the backup in a folder".into(),
        ));
    }
    if a.backup_card && (a.backup_to.is_some() || a.backup.is_some()) {
        return Err(Error::Settings(
            "give --backup-card (into the library) or --backup-to (into a folder), not both".into(),
        ));
    }
    if a.backup.is_some() && a.backup_to.is_some() {
        return Err(Error::Settings(
            "give --backup or --backup-to, not both".into(),
        ));
    }
    if (a.backup.is_some() || a.backup_to.is_some()) && !needs_backup && !is_card {
        ctx.out.warning_c(
            "backup_not_needed",
            "this box does not need a backup; it is made or checked anyway.",
        );
    }
    // The settings are checked now (a bad one is refused before anything else); the seed is built
    // again once the backup has given its firmware.
    let settings = a
        .settings
        .as_ref()
        .map(|s| s.for_image(&vb.bundle().manifest.seed.features));
    if let Some(s) = &settings {
        warn_seed_gaps(ctx.out, s);
    }
    let build_seed = |firmware: &[(String, Vec<u8>)]| -> Result<Option<Vec<u8>>> {
        match &settings {
            Some(s) => Ok(Some(seed::build_disk(b, s, firmware)?)),
            None => Ok(None),
        }
    };
    // The firmware from `--firmware-from` (the same-unit route; checked against the unit before
    // anything is written) and `--firmware-file` (supplied by the person): read now, before any
    // hardware step.
    let from_backup = match a.firmware_from {
        Some(f) => Some(firmware_from_folder(ctx, b, f)?),
        None => None,
    };
    let supplied = supplied_firmware(ctx, b, a.firmware_files)?;
    let extra_fw: Vec<(String, Vec<u8>)> = from_backup
        .as_ref()
        .map(|f| f.files.clone())
        .unwrap_or_default();
    let with_extra = |fw: &[(String, Vec<u8>)]| -> Vec<(String, Vec<u8>)> {
        merge_firmware(fw, &extra_fw, &supplied)
    };
    let mut seed_bytes = build_seed(&with_extra(&[]))?;
    if seed_bytes.is_none() {
        ctx.out.info_c("seed_empty", "No --settings: the first-boot seed is left empty; the system starts with its defaults.");
    }
    let ovr = (a.override_unexpected || a.override_wrong_box || a.confirm_unexpected.is_some())
        .then(|| UnexpectedOverride {
            understood: a.override_unexpected,
            confirm_id: a.confirm_unexpected.clone(),
            wrong_box: a.override_wrong_box,
        });
    let mut proof = None;
    let mut overridden: Vec<String> = vec![];
    let mut backup_folder: Option<PathBuf> = None;
    if let Some(f) = a.backup {
        // Refused here, before any hardware step, when the backup is not what the box's stock system looks like.
        let r = verified_backup(ctx, b, f, ovr.as_ref(), a.recheck_backup).inspect_err(|e| {
            if matches!(e, Error::BackupUnexpected(_) | Error::WrongBox(_)) {
                emit_gate_existing(ctx, b, f, false);
            }
        })?;
        let id = wholedisk::confirm_id(&r.record);
        emit_gate_existing(ctx, b, f, r.overridden.is_empty());
        proof = Some(r.proof);
        overridden = r.overridden;
        backup_folder = Some(f.to_path_buf());
        if let Some(i) = &r.inspection {
            if overridden.is_empty() {
                ctx.out.info_c(
                    "backup_checked",
                    "The backup looks like the stock system of this box.",
                );
            }
            let fw = firmware_for_seed(
                ctx,
                b,
                i,
                a.settings.is_some(),
                ovr.as_ref(),
                &id,
                &mut overridden,
            )?;
            seed_bytes = build_seed(&with_extra(&fw))?;
        }
        if !overridden.is_empty() {
            warn_overridden(ctx, &overridden, f);
        }
    }
    // `--firmware-from` is for this unit only (docs/firmware-policy.md). With `--backup` the unit
    // is known now; with `--backup-to` it is known once that backup is made (checked again below).
    if a.backup_to.is_none() || is_card {
        check_firmware_unit(b, from_backup.as_ref(), proof.as_ref())?;
    }
    let ack = if a.dry_run {
        None
    } else {
        Some(acknowledge(ctx, b, a.understood)?)
    };
    let chosen = acquire(ctx, b, vb.bundle().image_bytes(), a.disk)?;

    let img = vb.bundle().image_bytes();
    let items = json!([{"kind":"image","bytes":img,"first_lba":0},
        {"kind":"seed","bytes":seed_bytes.as_ref().map(|s| s.len()).unwrap_or(0),"offset_bytes":manifest.seed.offset_bytes},
        {"kind":"zero_tail","bytes":(chosen.info().size_bytes.saturating_sub(img)).min(wholedisk::TAIL_ZERO)}]);
    if a.dry_run {
        ctx.out.result(
            "flash",
            json!({"dry_run":true,"nothing_written":true,"disk":disk_json(chosen.info(), &[]),"items":items,"needs_backup":needs_backup,"backup_override":overridden}),
            &["Dry run done: nothing was written.".to_string()],
        );
        return Ok(());
    }
    let ack = ack.unwrap();
    // The optional backup of a card comes first, in this same (elevated) run, and a failure of it
    // stops the run before anything is written.
    let mut card_kept: Option<(skyctl_imager_core::library::Library, String, String)> = None;
    if is_card && (a.backup_card || a.backup_to.is_some()) {
        let target = match (a.backup_to, a.lib) {
            (Some(dir), _) => CardTarget::Folder(dir),
            (None, Some(lo)) => CardTarget::Library(&lo.lib),
            (None, None) => unreachable!("checked above"),
        };
        card_kept = card_backup(ctx, &chosen, &target)?;
    }
    if let (Some(root), false) = (a.backup_to, is_card) {
        ctx.out
            .info_c("backup_planned", "Making the full backup first.");
        let (folder, _rec) = run_backup(ctx, b, &chosen, root)?;
        ctx.out.info_with(
            "backup_done",
            &format!(
                "Backup kept and checked in {}. Keep it: it is the way back.",
                folder.display()
            ),
            json!({"folder":folder}),
        );
        let r = verified_backup(ctx, b, &folder, ovr.as_ref(), false).map_err(|e| match e {
            Error::BackupUnexpected(m) => {
                emit_gate(ctx, b, &folder, Some(false));
                Error::BackupUnexpected(format!("{m} (the backup is kept in {}: do not delete it, and nothing was written to the disk)", folder.display()))
            }
            Error::WrongBox(m) => {
                emit_gate(ctx, b, &folder, Some(false));
                Error::WrongBox(format!("{m} (the backup is kept in {}: do not delete it, and nothing was written to the disk)", folder.display()))
            }
            Error::Cancelled => Error::Cancelled,
            e => Error::BackupRequired(format!("the backup just made does not check: {e}")),
        })?;
        emit_gate(ctx, b, &folder, Some(r.overridden.is_empty()));
        ctx.out.info_c(
            "backup_checked",
            "The backup was read back and matches its checksums.",
        );
        let id = wholedisk::confirm_id(&r.record);
        proof = Some(r.proof);
        overridden = r.overridden;
        backup_folder = Some(folder.clone());
        if let Some(i) = &r.inspection {
            let fw = firmware_for_seed(
                ctx,
                b,
                i,
                a.settings.is_some(),
                ovr.as_ref(),
                &id,
                &mut overridden,
            )?;
            seed_bytes = build_seed(&with_extra(&fw))?;
        }
        if !overridden.is_empty() {
            warn_overridden(ctx, &overridden, &folder);
        }
    }
    if a.backup_to.is_some() && !is_card {
        check_firmware_unit(b, from_backup.as_ref(), proof.as_ref())?;
    }
    if a.backup_to.is_some() && !is_card && overridden.is_empty() {
        gate_pause(ctx, a.gate_pause)?;
    }
    if !overridden.is_empty() {
        // Before the first write: asked in a terminal, recorded in the backup's sidecar and its flash log.
        confirm_in_terminal(ctx)?;
        wholedisk::record_override(
            backup_folder.as_deref().unwrap(),
            &overridden,
            &chosen.info().id,
        )?;
    }
    if let Some(sb) = &seed_bytes {
        ctx.out.info_c("seed_writing", &format!(
            "Your settings ({} bytes: network, user, SSH key, USB 3 firmware) go into the first-boot seed, written together with the image.",
            sb.len()
        ));
    }
    ctx.out.phase_bytes("write", img);
    let ledger = WriteLedger::in_dir(&state_dir());
    let report = {
        let out = std::cell::RefCell::new(&mut *ctx.out);
        let mut p = |pr: &Progress| out.borrow_mut().progress(pr);
        let mut note = |m: &str| out.borrow().info_c("proof_by_record", m);
        wholedisk::flash_recorded(
            ctx.hosts.as_mut(),
            &chosen,
            FlashJob {
                boxdef: b,
                ack: &ack,
                bundle: &vb,
                seed: seed_bytes.as_deref(),
                proof: proof.as_ref(),
                cancel: &cancel,
                progress: &mut p,
            },
            Some(&ledger),
            &mut note,
        )?
    };
    ctx.out.phase_end();
    if let Some((lib, key, id)) = &card_kept {
        // The library's record of this card: what was written after the backup it holds.
        let _ = lib.history(key, json!({"event":"write","verified":true,"backup":id}));
    }
    if report.seed_bytes > 0 {
        ctx.out.info_c(
            "seed_written",
            &format!(
                "First-boot seed written and read back ({} bytes).",
                report.seed_bytes
            ),
        );
    }
    let host = a.settings.as_ref().map(|s| {
        let user = if s.user_name.is_empty() {
            "astro"
        } else {
            &s.user_name
        };
        format!("{user}@{}.local", s.hostname)
    });
    let mut next: Vec<String> = vec![];
    if is_rpiboot(b) {
        ctx.out.prompt_json_only("remove_nrpiboot", "Written and read back. Remove the nRPIBOOT short, unplug the USB-C cable and power the unit off and on: it starts the new system.", None);
        next.push("Unplug the USB-C cable and take the nRPIBOOT short off.".into());
        next.push(
            "Power the unit off, then on again with its 12 V supply: it starts the new system."
                .into(),
        );
    } else {
        ctx.out.prompt_json_only("card_ready", "Written and read back. Eject the card or drive, put it in the Raspberry Pi and power it on.", None);
        next.push("Take the card or drive out, put it in the Raspberry Pi and power it on.".into());
    }
    next.push(match &host {
        Some(h) => {
            format!("Wait 2-3 minutes for the first start, then from this computer: ssh {h}")
        }
        None => "Wait 2-3 minutes for the first start; it comes up with its defaults.".into(),
    });
    let intro = "Done. Written and checked. What to do now:";
    ctx.out.next_steps("flash_next", intro, &next, false);
    ctx.out.result(
        "flash",
        json!({"dry_run":false,"disk":chosen.info().id,"bytes_written":report.bytes_written,"read_back_bytes":report.read_back_bytes,"written_sha256":report.written_sha256,
            "seed_bytes":report.seed_bytes,"tail_zeroed_bytes":report.tail_zeroed_bytes,"items":items,"backup_override":overridden}),
        &[format!("Written and read back ({} bytes compared).", report.read_back_bytes)],
    );
    ctx.out.next_steps("flash_next", intro, &next, true);
    if manifest.bundle.layer.contains("skyctl") {
        ctx.out.phone_apps_hint();
    }
    Ok(())
}

pub fn restore(
    ctx: &mut DiskCtx,
    b: &'static BoxDef,
    folder: &Path,
    disk: Option<&str>,
    understood: bool,
    lo: Option<&crate::libflow::LibOpts>,
) -> Result<()> {
    let rec = {
        let total = wholedisk::verify_backup_bytes(&wholedisk::read_backup_record(folder)?);
        let mut done = 0u64;
        let out = &mut *ctx.out;
        wholedisk::verify_backup(folder, &cancel, |n| {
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
    let ack = acknowledge(ctx, b, understood)?;
    let (chosen, board) = match lo {
        Some(lo) if is_rpiboot(b) => {
            let (c, board) = crate::libflow::acquire(ctx, b, rec.uncompressed_size, disk, lo)?;
            // A factory system goes back only to its own board; there is no way around it.
            crate::libflow::check_restore(lo, folder, board.as_ref())?;
            (c, board)
        }
        _ => (acquire(ctx, b, rec.uncompressed_size, disk)?, None),
    };
    let report = {
        let out = &mut *ctx.out;
        let mut p = |pr: &Progress| out.progress(pr);
        wholedisk::restore(
            ctx.hosts.as_mut(),
            &chosen,
            RestoreJob {
                boxdef: b,
                ack: &ack,
                folder,
                record: &rec,
                cancel: &cancel,
                progress: &mut p,
            },
        )?
    };
    if let (Some(lo), Some(board)) = (lo, &board) {
        let name = folder.file_name().map(|n| n.to_string_lossy().into_owned());
        lo.lib.history(
            board.key(),
            json!({"event":"restore","backup":name,"verified":true}),
        )?;
    }
    if is_rpiboot(b) {
        ctx.out.prompt("remove_nrpiboot", "Restored and read back. Remove the nRPIBOOT short, unplug the USB-C cable and power the unit off and on.");
    }
    ctx.out.result(
        "restore",
        json!({"disk":chosen.info().id,"bytes_written":report.bytes_written,"read_back_bytes":report.read_back_bytes,"written_sha256":report.written_sha256}),
        &[format!("Restored and read back ({} bytes compared).", report.read_back_bytes)],
    );
    Ok(())
}

pub struct VerifyArgs<'a> {
    pub bundle: &'a Path,
    pub settings: Option<seed::Settings>,
    pub disk: Option<&'a str>,
}

/// `verify --disk`: reads the disk back, compares it with the bundle and the seed, ejects it.
/// Reads only: no backup, no erase flag.
pub fn verify_disk(ctx: &mut DiskCtx, b: &'static BoxDef, a: VerifyArgs) -> Result<()> {
    let mut steps: Vec<(&str, String)> = vec![];
    steps.push((
        "verify_bundle",
        "Check the system bundle: its checksums.".into(),
    ));
    if is_rpiboot(b) {
        steps.push((
            "wait_box",
            format!(
                "Look for the {} (skipped when --disk names a module that is already there as a disk).",
                b.name
            ),
        ));
    } else {
        steps.push((
            "wait_disk",
            "Find the card or drive you named, and check it is not a disk of this computer.".into(),
        ));
    }
    steps.push((
        "verify_expected",
        "Work out what the disk should hold: the image with the first-boot seed (your settings) over it.".into(),
    ));
    steps.push((
        "read_back",
        "Read the whole disk and compare it, byte by byte. Nothing is written.".into(),
    ));
    steps.push(("eject", "Eject the disk.".into()));
    ctx.out
        .run_plan("This run will check the disk (it writes nothing):", &steps);
    let vb = open_bundle(ctx, b, a.bundle)?;
    let chosen = acquire(ctx, b, vb.bundle().image_bytes(), a.disk)?;
    let settings = a
        .settings
        .as_ref()
        .map(|s| s.for_image(&vb.bundle().manifest.seed.features));
    if let Some(s) = &settings {
        warn_seed_gaps(ctx.out, s);
    }
    let has_settings = settings.is_some();
    let build = |held: &seed::SeedOnDisk| -> Result<Vec<u8>> {
        let mut s = settings.clone().expect("settings given");
        if s.password_hash.is_empty()
            && let Some(h) = &held.password_hash
        {
            s.password_hash = h.clone();
        }
        seed::build_disk(b, &s, &held.firmware)
    };
    let report = {
        let out = &mut *ctx.out;
        let mut p = |pr: &Progress| out.progress(pr);
        wholedisk::verify_disk(
            ctx.hosts.as_mut(),
            &chosen,
            VerifyJob {
                boxdef: b,
                bundle: &vb,
                build_seed: has_settings.then_some(&build as &wholedisk::SeedBuilder),
                cancel: &cancel,
                progress: &mut p,
            },
        )?
    };
    ctx.out.phase_end();
    let mut human = vec![format!(
        "Checked: the disk holds exactly the bundle{} ({} bytes compared).",
        if report.seed_bytes > 0 {
            " and your settings' seed"
        } else {
            ""
        },
        report.read_back_bytes
    )];
    if report.seed_bytes == 0 {
        human.push("No --settings were given, so the seed partition was not compared.".into());
    }
    let next = if is_rpiboot(b) {
        "Unplug the USB-C cable, take the nRPIBOOT short off and power the unit off and on: it starts the system."
    } else {
        "Put the card or drive in the Raspberry Pi and power it on."
    };
    ctx.out.next_steps(
        "verify_next",
        "Done. What to do now:",
        &[next.to_string()],
        false,
    );
    ctx.out.result(
        "verify_disk",
        json!({"disk":chosen.info().id,"ok":true,"read_back_bytes":report.read_back_bytes,"expected_sha256":report.written_sha256,"seed_bytes":report.seed_bytes,"nothing_written":true}),
        &human,
    );
    Ok(())
}

/// `verify` of a whole-disk bundle or of a backup folder (no disk needed).
pub fn verify_path(out: &mut Out, path: &Path) -> Result<bool> {
    if path.join(wholedisk::BACKUP_MANIFEST).exists() {
        let rec = wholedisk::read_backup_record(path)?;
        let total = wholedisk::verify_backup_bytes(&rec);
        let mut done = 0u64;
        wholedisk::verify_backup(path, &cancel, |n| {
            done += n;
            out.simple_progress("verify_backup", done, total);
        })?;
        out.result(
            "verify",
            json!({"kind":"backup","ok":true,"box":rec.box_id,"identity":rec.identity,"created_utc":rec.created_utc,"uncompressed_size":rec.uncompressed_size}),
            &[format!("The backup of {} ({}) matches its checksums.", rec.box_id, rec.created_utc)],
        );
        return Ok(true);
    }
    if diskbundle::looks_like(path) {
        let bu = DiskBundle::open(path)?;
        let b = skyctl_imager_core::boxdef::find(&bu.manifest.bundle.box_id)
            .ok_or_else(|| Error::ImageBad(format!("unknown box {}", bu.manifest.bundle.box_id)))?;
        let total = bu.verify_bytes();
        let mut done = 0u64;
        let v = diskbundle::verify(&bu, b, &cancel, |n| {
            done += n;
            out.simple_progress("verify_bundle", done, total);
        })?;
        let m = &v.bundle().manifest;
        out.result(
            "verify",
            json!({"kind":"disk_bundle","ok":true,"box":b.id,"title":v.bundle().title(),"version":m.bundle.version,"uncompressed_size":m.write.uncompressed_size,
                "needs_backup":diskbundle::needs_backup(b, m),"opens_case":m.box_info.install.opens_case,"signature_checked":v.signature.checked(),"signature":v.signature.code(),
                "partitions":m.write.partitions.iter().map(|p| json!({"name":p.name,"offset_bytes":p.offset_bytes,"size_bytes":p.size_bytes})).collect::<Vec<_>>()}),
            &[format!("{}: checksums and partition table match. {}", v.bundle().title(), v.signature.sentence())],
        );
        return Ok(true);
    }
    Ok(false)
}

/// `boot-files`: download Raspberry Pi's pinned boot files and check them.
pub fn boot_files(out: &mut Out, dir: Option<&Path>, library: Option<&Path>) -> Result<()> {
    let root = dir
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| default_boot_root(library));
    let d = if dir.is_some() {
        root.clone()
    } else {
        bootfiles::dir_in(&root)
    };
    let mut names = vec![];
    {
        let o = &*out;
        bootfiles::fetch(&d, &mut bootfiles::http_get, &mut |n| {
            o.info(&format!(
                "Downloading {n} from raspberrypi/usbboot at the pinned commit."
            ));
            names.push(n.to_string());
        })?;
    }
    bootfiles::check_dir(&d)?;
    out.result(
        "boot_files",
        json!({"dir":d,"commit":bootfiles::USBBOOT_COMMIT,"downloaded":names,"files":bootfiles::FILES.iter().map(|f| json!({"name":f.name,"sha256":f.sha256,"size":f.size})).collect::<Vec<_>>(),
            "licence":"LICENSE.firmware (Raspberry Pi Ltd): binary use only for Raspberry Pi devices; see NOTICE.md"}),
        &[format!("Boot files checked in {} (licence: LICENSE.firmware, Raspberry Pi Ltd).", d.display())],
    );
    Ok(())
}

/// `plan --offline` for a whole-disk box: the bundle only.
pub fn plan_offline(out: &mut Out, b: &BoxDef, path: &Path) -> Result<()> {
    if !diskbundle::looks_like(path) {
        return Err(Error::ImageBad(format!(
            "{} is not a whole-disk bundle (no manifest.json with manifest_version)",
            path.display()
        )));
    }
    let bu = DiskBundle::open(path)?;
    let total = bu.verify_bytes();
    let mut done = 0u64;
    let v = diskbundle::verify(&bu, b, &cancel, |n| {
        done += n;
        out.simple_progress("verify_bundle", done, total);
    })?;
    let m = &v.bundle().manifest;
    let m_layer = m.bundle.layer.clone();
    out.result(
        "plan",
        json!({"offline":true,"checksums_ok":true,"title":v.bundle().title(),"kind":if m_layer.contains("skyctl") {"skyctl"} else {"base"},"version":m.bundle.version,"layer":m_layer,"release_name":m.bundle.release_name,"image_bytes":m.write.uncompressed_size,"signature":v.signature.code(),"needs_backup":diskbundle::needs_backup(b, m),"opens_case":m.box_info.install.opens_case,"acknowledgements_needed":b.acknowledgements}),
        &["Bundle checksums and partition table match. Not checked against a disk (--offline).".to_string()],
    );
    Ok(())
}

/// `backup-info`: what is in a backup folder. Reads only; prints names, sizes and sums, never content.
pub fn backup_info(out: &mut Out, folder: &Path) -> Result<()> {
    let rec = wholedisk::read_backup_record(folder)?;
    let b = skyctl_imager_core::boxdef::find(&rec.box_id).ok_or_else(|| {
        Error::ImageBad(format!("the backup is of an unknown box ({})", rec.box_id))
    })?;
    if b.backup_expect.is_none() {
        return Err(Error::Unsupported(format!(
            "{} has no backup expectations to check",
            b.name
        )));
    }
    let total = wholedisk::verify_backup_bytes(&rec);
    let mut done = 0u64;
    wholedisk::verify_backup(folder, &cancel, |n| {
        done += n;
        out.simple_progress("verify_backup", done, total);
    })?;
    let mut ins = backupcheck::inspect_backup(folder, &rec, b)?;
    ins.checks.insert(
        0,
        Check {
            id: "checksums",
            ok: true,
            detail: format!(
                "{} bytes, and the compressed file's and the disk's SHA-256 match the record",
                rec.uncompressed_size
            ),
        },
    );
    let mut human = vec![
        format!(
            "Backup of {}, made {} ({}, {} partition table)",
            b.name,
            rec.created_utc,
            gb(rec.uncompressed_size),
            ins.table.to_uppercase()
        ),
        "  #  type   start LBA    sectors      size        filesystem  label     role".to_string(),
    ];
    for p in &ins.partitions {
        human.push(format!(
            "  {:<2} {:<6} {:<12} {:<12} {:<11} {:<11} {:<9} {}",
            p.number,
            p.kind,
            p.first_lba,
            p.sectors,
            gb(p.bytes),
            p.filesystem,
            p.label,
            p.role.unwrap_or("")
        ));
    }
    human.push("Expectations:".into());
    human.extend(check_lines(&ins.checks));
    human.push("Firmware the box needs from its backup:".into());
    for f in &ins.firmware {
        human.push(if f.found {
            format!(
                "  {}: found at {}, {} bytes, SHA-256 {}",
                f.seed_name, f.path, f.size, f.sha256
            )
        } else {
            format!("  {}: NOT found ({})", f.seed_name, f.note)
        });
    }
    let ok = ins.ok();
    out.result(
        "backup_info",
        json!({"box":b.id,"created_utc":rec.created_utc,"uncompressed_size":rec.uncompressed_size,"size":rec.size,"sha256":rec.sha256,"uncompressed_sha256":rec.uncompressed_sha256,
            "table":ins.table,"partitions":ins.partitions,"checks":ins.checks,"firmware":ins.firmware,"expectations_ok":ok}),
        &human,
    );
    ins.require()
}
