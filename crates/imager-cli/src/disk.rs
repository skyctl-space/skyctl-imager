//! The whole-disk boxes (`write_model: whole_disk`): the Raspberry Pi CM4 of the ASIAIR Plus and a
//! plain Raspberry Pi. Commands: `disks`, `backup`, `flash`, `restore`, `plan`, `boot-files`.
//! Same events and exit codes as the others (see `out.rs`).

use crate::out::Out;
use serde_json::{Value, json};
use skyctl_imager_core::backupcheck::{self, Check, Inspection};
use skyctl_imager_core::boxdef::{BoxDef, DiskDef, ack_text};
use skyctl_imager_core::diskbundle::{self, DiskBundle};
use skyctl_imager_core::diskguard::{self, Ctx, EligibleDisk};
use skyctl_imager_core::guard::Acknowledged;
use skyctl_imager_core::hostdisk::{DiskInfo, HostDisks};
use skyctl_imager_core::rpiboot::BootStep;
use skyctl_imager_core::simdisk::{SimBootStep, SimHosts};
use skyctl_imager_core::wholedisk::{self, FlashJob, RestoreJob, UnexpectedOverride};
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

fn cancel() -> bool {
    crate::cancel::requested()
}

fn is_rpiboot(b: &BoxDef) -> bool {
    b.transport.as_ref().is_some_and(|t| t.kind == "rpiboot")
}

pub fn app_home() -> PathBuf {
    std::env::var_os("SKYCTL_IMAGER_HOME")
        .map(PathBuf::from)
        .or_else(|| dirs::document_dir().map(|d| d.join("SkyCtl Imager")))
        .unwrap_or_else(|| PathBuf::from("SkyCtl Imager"))
}

/// What the person typed after `--real-*` and `--sim-disks`.
pub struct Backends<'a> {
    pub sim_disks: Option<&'a Path>,
    pub real_disks: bool,
    pub real_usb: bool,
    pub boot_files: Option<&'a Path>,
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
        .unwrap_or_else(|| home.join("Boot files"));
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
            let step = if is_rpiboot(b) {
                Some(real_step(be, &boot_files_root, wait)?)
            } else {
                None
            };
            (
                Box::new(skyctl_imager_core::hostdisk_real::RealHostDisks::new()),
                step,
                false,
            )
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
    Ok(Box::new(skyctl_imager_core::rpiboot::UsbBootStep {
        bus: skyctl_imager_core::rpiboot_usb::NusbBus::new(),
        files,
        deadline: Duration::from_secs(wait.unwrap_or(120)),
        settle: Duration::from_secs(1),
    }))
}

#[cfg(not(feature = "rpiboot"))]
fn real_step(_be: &Backends, _root: &Path, _wait: Option<u64>) -> Result<Box<dyn BootStep>> {
    Err(Error::NoBackend("this build has no rpiboot back end (build with --features rpiboot); use --sim-disks for simulated disks".into()))
}

fn gb(n: u64) -> String {
    format!("{:.1} GB", n as f64 / 1e9)
}

fn disk_json(d: &DiskInfo, why: &[diskguard::Reason]) -> Value {
    json!({"id":d.id,"model":d.model,"size_bytes":d.size_bytes,"bus":d.bus,"removable":d.removable,"internal":d.internal,"system":d.system,
        "read_only":d.read_only,"mounts":d.mounts.iter().map(|m| m.mount_point.clone()).collect::<Vec<_>>(),
        "eligible":why.is_empty(),"reasons":why})
}

fn policy(ctx: &DiskCtx, b: &BoxDef) -> Result<DiskDef> {
    diskguard::policy_for(ctx.hosts.as_ref(), b)
}

fn prompt_hardware(ctx: &DiskCtx, b: &BoxDef) {
    if is_rpiboot(b) {
        ctx.out.prompt(
            "short_nrpiboot",
            &format!(
                "Open the {} case once and short the two nRPIBOOT pads, plug a USB-C cable from the module into this computer, then power the unit with its 12 V supply. If it is already powered, power it off and on again so this command can see it appear.",
                b.name
            ),
        );
    } else {
        ctx.out.prompt("insert_card", "Plug the SD card or USB drive into this computer (use `disks` to see it) and name it with --disk.");
    }
}

/// The disks as the rules see them, with the rpiboot step if asked for and possible.
fn listing(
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
        let (c, all, found) = wholedisk::after_rpiboot_listing(
            ctx.hosts.as_mut(),
            step.as_mut(),
            &p,
            image_bytes,
            ctx.wait,
            &cancel,
            &mut |m| {
                let code = match m {
                    "sending the boot loader" => "rpiboot_rom_seen",
                    "serving the boot files" => "rpiboot_files_served",
                    _ => "rpiboot_step",
                };
                out.info_c(code, m)
            },
        )?;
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

/// Runs the rpiboot step if the box has one, then picks the disk by the rules.
fn acquire(
    ctx: &mut DiskCtx,
    b: &BoxDef,
    image_bytes: u64,
    requested: Option<&str>,
) -> Result<EligibleDisk> {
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
    ctx.out.info_c(
        "disk_selected",
        &format!(
            "Disk {} ({}, {}, {}) will be used.",
            i.id,
            i.model.trim(),
            gb(i.size_bytes),
            i.bus.name()
        ),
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
    if rpiboot {
        prompt_hardware(ctx, b);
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
    pub understood: bool,
    pub dry_run: bool,
    /// `--i-understand-backup-unexpected` and `--confirm-unexpected <id>`: both, or neither works.
    pub override_unexpected: bool,
    pub confirm_unexpected: Option<String>,
    /// Seconds between a passed backup check and the first write (with `backup_to`).
    pub gate_pause: u64,
}

fn open_bundle(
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
    diskbundle::verify(&bu, b, &cancel, |n| {
        done += n;
        out.simple_progress("verify_bundle", done, total);
    })
}

fn acknowledge(ctx: &DiskCtx, b: &BoxDef, flag: bool) -> Result<Acknowledged> {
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
fn verified_backup(
    ctx: &mut DiskCtx,
    b: &BoxDef,
    folder: &Path,
    ov: Option<&UnexpectedOverride>,
) -> Result<wholedisk::ProofResult> {
    let rec = wholedisk::read_backup_record(folder)?;
    let total = wholedisk::verify_backup_bytes(&rec);
    let mut done = 0u64;
    let out = &mut *ctx.out;
    wholedisk::backup_proof_with(folder, b, ov, &cancel, |n| {
        done += n;
        out.simple_progress("verify_backup", done, total);
    })
}

/// Said in capitals, once, when a flash goes on over a backup that failed its checks.
fn warn_overridden(ctx: &DiskCtx, reasons: &[String], folder: &Path) {
    ctx.out.warning_c("backup_unexpected_overridden", "THE BACKUP DOES NOT LOOK LIKE THIS BOX'S STOCK SYSTEM, AND YOU CHOSE TO FLASH OVER IT ANYWAY. If this backup is not what you think, there may be no way back to ZWO's system. These checks failed:");
    for r in reasons {
        ctx.out.warning(&format!("  - {r}"));
    }
    ctx.out.event("backup_unexpected_overridden", json!({"reasons":reasons,"backup":folder,"note":"recorded in the backup's backup.json and flash.log"}));
}

/// In a terminal the person must also type it. Without one (or with --json) both flags were needed already.
fn confirm_in_terminal(ctx: &DiskCtx) -> Result<()> {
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
fn firmware_for_seed(
    ctx: &DiskCtx,
    b: &BoxDef,
    ins: &Inspection,
    has_settings: bool,
    ov: Option<&UnexpectedOverride>,
    id: &str,
    overridden: &mut Vec<String>,
) -> Result<Vec<(String, Vec<u8>)>> {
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
            ctx.out.warning_c("firmware_missing", &msg);
        }
    }
    if !ins.firmware_files.is_empty() && !has_settings {
        ctx.out.warning_c("seed_without_settings", "No --settings, so no seed is written and the firmware found in the backup is not installed: the USB 3 ports stay dead. Give --settings to write a seed.");
    }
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
        Some(i) if !ok => Err(Error::BackupUnexpected(format!(
            "{} (the backup is kept in {}: do not delete it)",
            i.failures().join("; "),
            folder.display()
        ))),
        _ => Ok(()),
    }
}

fn run_backup(
    ctx: &mut DiskCtx,
    b: &'static BoxDef,
    chosen: &EligibleDisk,
    root: &Path,
) -> Result<(PathBuf, wholedisk::BackupRecord)> {
    let before: Vec<_> = std::fs::read_dir(root)
        .map(|d| d.flatten().map(|e| e.file_name()).collect())
        .unwrap_or_default();
    let out = &mut *ctx.out;
    out.info_c("backup_started", "Reading the whole disk into a backup.");
    let mut p = |pr: &Progress| out.progress(pr);
    let r = wholedisk::backup(ctx.hosts.as_mut(), chosen, b, root, &cancel, &mut p);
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
fn emit_gate(ctx: &DiskCtx, b: &BoxDef, folder: &Path, passed_hint: Option<bool>) {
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
        .map(|c| json!({"id":c.id,"ok":c.ok,"overridable":true,"message":c.detail}))
        .collect();
    ctx.out.event(
        "gate",
        json!({"passed":passed,"identity8":wholedisk::confirm_id(&rec),"folder":folder,"checks":checks}),
    );
}

/// The pause after a passed check: one `gate_tick` a second, and a stop in it writes nothing.
fn gate_pause(ctx: &DiskCtx, secs: u64) -> Result<()> {
    if secs == 0 {
        return Ok(());
    }
    ctx.out.prompt_seconds(
        "gate_pause",
        &format!("The backup passed its check. Writing starts in {secs} seconds; stop now and nothing is erased."),
        secs,
    );
    for left in (1..=secs).rev() {
        ctx.out.event("gate_tick", json!({"remaining":left}));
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
    ctx.out.info_c("gate_passed", "No stop: writing starts.");
    Ok(())
}

/// The box's firmware files out of a backup folder of the stock system (`--firmware-from`). The
/// folder is checked (checksums), must be a backup of this box, and is read for the firmware only.
fn firmware_from_folder(
    ctx: &mut DiskCtx,
    b: &'static BoxDef,
    folder: &Path,
) -> Result<Vec<(String, Vec<u8>)>> {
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
    Ok(ins.firmware_files)
}

pub fn flash(ctx: &mut DiskCtx, b: &'static BoxDef, a: FlashArgs) -> Result<()> {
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
    if a.backup.is_some() && a.backup_to.is_some() {
        return Err(Error::Settings(
            "give --backup or --backup-to, not both".into(),
        ));
    }
    if (a.backup.is_some() || a.backup_to.is_some()) && !needs_backup {
        ctx.out.warning_c(
            "backup_not_needed",
            "this box does not need a backup; it is made or checked anyway.",
        );
    }
    // The settings are checked now (a bad one is refused before anything else); the seed is built
    // again once the backup has given its firmware.
    let build_seed = |firmware: &[(String, Vec<u8>)]| -> Result<Option<Vec<u8>>> {
        match &a.settings {
            Some(s) => Ok(Some(seed::build_disk(b, s, firmware)?)),
            None => Ok(None),
        }
    };
    // The firmware from `--firmware-from`: checked now, before any hardware step.
    let extra_fw: Vec<(String, Vec<u8>)> = match a.firmware_from {
        Some(f) => firmware_from_folder(ctx, b, f)?,
        None => vec![],
    };
    let with_extra = |fw: &[(String, Vec<u8>)]| -> Vec<(String, Vec<u8>)> {
        let mut all = fw.to_vec();
        for (n, d) in &extra_fw {
            if !all.iter().any(|(m, _)| m == n) {
                all.push((n.clone(), d.clone()));
            }
        }
        all
    };
    let mut seed_bytes = build_seed(&with_extra(&[]))?;
    if seed_bytes.is_none() {
        ctx.out.info_c("seed_empty", "No --settings: the first-boot seed is left empty; the system starts with its defaults.");
    }
    let ovr =
        (a.override_unexpected || a.confirm_unexpected.is_some()).then(|| UnexpectedOverride {
            understood: a.override_unexpected,
            confirm_id: a.confirm_unexpected.clone(),
        });
    let mut proof = None;
    let mut overridden: Vec<String> = vec![];
    let mut backup_folder: Option<PathBuf> = None;
    if let Some(f) = a.backup {
        // Refused here, before any hardware step, when the backup is not what the box's stock system looks like.
        let r = verified_backup(ctx, b, f, ovr.as_ref())?;
        let id = wholedisk::confirm_id(&r.record);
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
    if let Some(root) = a.backup_to {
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
        let r = wholedisk::backup_proof_with(&folder, b, ovr.as_ref(), &cancel, |_| {}).map_err(|e| match e {
            Error::BackupUnexpected(m) => {
                emit_gate(ctx, b, &folder, Some(false));
                Error::BackupUnexpected(format!("{m} (the backup is kept in {}: do not delete it, and nothing was written to the disk)", folder.display()))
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
    if a.backup_to.is_some() && overridden.is_empty() {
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
    let report = {
        let out = &mut *ctx.out;
        let mut p = |pr: &Progress| out.progress(pr);
        wholedisk::flash(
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
        )?
    };
    if is_rpiboot(b) {
        ctx.out.prompt("remove_nrpiboot", "Written and read back. Remove the nRPIBOOT short, unplug the USB-C cable and power the unit off and on: it starts the new system.");
    } else {
        ctx.out.prompt("card_ready", "Written and read back. Eject the card or drive, put it in the Raspberry Pi and power it on.");
    }
    ctx.out.result(
        "flash",
        json!({"dry_run":false,"disk":chosen.info().id,"bytes_written":report.bytes_written,"read_back_bytes":report.read_back_bytes,"written_sha256":report.written_sha256,
            "seed_bytes":report.seed_bytes,"tail_zeroed_bytes":report.tail_zeroed_bytes,"items":items,"backup_override":overridden}),
        &[format!("Written and read back ({} bytes compared).", report.read_back_bytes)],
    );
    Ok(())
}

pub fn restore(
    ctx: &mut DiskCtx,
    b: &'static BoxDef,
    folder: &Path,
    disk: Option<&str>,
    understood: bool,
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
    let chosen = acquire(ctx, b, rec.uncompressed_size, disk)?;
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
                "needs_backup":diskbundle::needs_backup(b, m),"opens_case":m.box_info.install.opens_case,"signature_checked":false,
                "partitions":m.write.partitions.iter().map(|p| json!({"name":p.name,"offset_bytes":p.offset_bytes,"size_bytes":p.size_bytes})).collect::<Vec<_>>()}),
            &[format!("{}: checksums and partition table match (not signature-checked: there is no signing key yet).", v.bundle().title())],
        );
        return Ok(true);
    }
    Ok(false)
}

/// `boot-files`: download Raspberry Pi's pinned boot files and check them.
pub fn boot_files(out: &mut Out, dir: Option<&Path>) -> Result<()> {
    let root = dir
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| app_home().join("Boot files"));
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
        json!({"offline":true,"checksums_ok":true,"title":v.bundle().title(),"kind":if m_layer.contains("skyctl") {"skyctl"} else {"base"},"version":m.bundle.version,"layer":m_layer,"release_name":m.bundle.release_name,"image_bytes":m.write.uncompressed_size,"needs_backup":diskbundle::needs_backup(b, m),"opens_case":m.box_info.install.opens_case,"acknowledgements_needed":b.acknowledgements}),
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
