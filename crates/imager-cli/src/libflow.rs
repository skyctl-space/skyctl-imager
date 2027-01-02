//! A run that uses the library (docs/design/library.md): detect the board, read what is on its
//! disk, decide about a backup, and write when the board's factory system is safe in the library.
//!
//! - The factory system is backed up the first time a board is seen. One of OUR systems is never
//!   backed up (it is in the history only). Any other disk is offered a backup.
//! - No factory backup and a disk that is not the factory system: `no_way_back_to_factory` unless
//!   the person gave `--i-understand-no-way-back-to-factory`.
//! - A board that did not say who it is (`unidentified`) cannot rely on the library: the disk is
//!   backed up in this run, into `legacy/`, and the old sector rule is the gate.

use crate::disk::{self, DiskCtx, FlashArgs};
use crate::vcache;
use serde_json::json;
use skyctl_imager_core::boardid::{self, BoardId};
use skyctl_imager_core::boxdef::BoxDef;
use skyctl_imager_core::classify::{self, BlockReader, Class};
use skyctl_imager_core::diskbundle::{self};
use skyctl_imager_core::diskguard::{self, Ctx, EligibleDisk};
use skyctl_imager_core::library::gate::{self, Action, BackupMode, Facts, How};
use skyctl_imager_core::library::token::Token;
use skyctl_imager_core::library::{self, BoardRecord, Library};
use skyctl_imager_core::wholedisk::{self, FlashJob, UnexpectedOverride};
use skyctl_imager_core::writeledger::WriteLedger;
use skyctl_imager_core::{Error, Progress, Result};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What `--library` and its companions say.
pub struct LibOpts {
    pub lib: Library,
    pub state: PathBuf,
    /// `--identified <token>`.
    pub identified: Option<String>,
    pub mode: BackupMode,
    /// `--i-understand-no-way-back-to-factory`.
    pub no_way_back: bool,
}

pub fn parse_mode(s: &str) -> Result<BackupMode> {
    match s {
        "auto" => Ok(BackupMode::Auto),
        "always" => Ok(BackupMode::Always),
        "never" => Ok(BackupMode::Never),
        o => Err(Error::Settings(format!(
            "--backup-mode is auto, always or never, not {o:?}"
        ))),
    }
}

fn cancel() -> bool {
    crate::cancel::requested()
}

/// Finds the disk: from the `--identified` token (no rpiboot step: the box was identified a
/// moment ago and its disk is still there), or by running the step now. Returns the board as THIS
/// run read it (`None`: it did not say who it is).
pub fn acquire(
    ctx: &mut DiskCtx,
    b: &'static BoxDef,
    image_bytes: u64,
    requested: Option<&str>,
    lo: &LibOpts,
) -> Result<(EligibleDisk, Option<BoardId>)> {
    if let Some(t) = &lo.identified {
        let tok = Token::load(&lo.state, t)?;
        if tok.box_id != b.id {
            return Err(Error::BoardChanged(format!(
                "that identification was of another box ({})",
                tok.box_id
            )));
        }
        if requested.is_some_and(|r| r != tok.disk.id) {
            return Err(Error::Settings(
                "--disk is not the disk that was identified; leave it out".into(),
            ));
        }
        let p = disk::policy(ctx, b)?;
        let all = ctx.hosts.list()?;
        tok.check_disk(&all)?;
        let c = Ctx {
            baseline: Some(tok.baseline.clone()),
            image_bytes,
        };
        let sel = diskguard::select(&p, &all, &c, Some(&tok.disk.id)).map_err(|e| {
            Error::BoardChanged(format!("the identified disk is not eligible any more: {e}"))
        })?;
        let why = "this box was identified a moment ago and its disk is still there";
        ctx.out
            .phase_skipped("wait_box", "Looking for the module", why, None);
        ctx.out.phase_skipped(
            "rpiboot_serve",
            "Sending the module its boot files",
            why,
            None,
        );
        ctx.out.info_c(
            "identified_token",
            &format!(
                "Using the box identified earlier ({}).",
                boardid::shown(tok.board.key())
            ),
        );
        return Ok((sel, Some(tok.board)));
    }
    let sel = disk::acquire(ctx, b, image_bytes, requested)?;
    let ids = ctx.step.as_ref().and_then(|s| s.ids());
    let board = ids.as_ref().and_then(BoardId::from_cm4);
    if let Some(i) = &ids {
        // Names only: the values are ids of a unit and are never printed here.
        ctx.out.event(
            "info",
            json!({"code":"rpiboot_ids","message":"The module's ids were read.",
                "has_serial": i.usb_serial_stage2.is_some(), "metadata_keys": i.metadata.keys().collect::<Vec<_>>(),
                "board": board.as_ref().map(|b| b.last4())}),
        );
    }
    Ok((sel, board))
}

fn say_plan(ctx: &DiskCtx, b: &BoxDef, a: &FlashArgs, lo: &LibOpts) {
    let mut steps: Vec<(&str, String)> = vec![];
    steps.push((
        "verify_bundle",
        "Check the system bundle: its checksums.".into(),
    ));
    steps.push((
        "wait_box",
        format!(
            "Look for the {}: you short nRPIBOOT, plug the USB-C data cable in, then apply 12 V (up to {} s).",
            b.name,
            ctx.wait.as_secs()
        ),
    ));
    steps.push((
        "rpiboot_serve",
        "Send the module its boot files over USB, so its eMMC appears here as a disk.".into(),
    ));
    steps.push((
        "read_disk",
        "Read what is on the disk now (read only), to decide about a backup of the factory system."
            .into(),
    ));
    steps.push((
        "verify_backup",
        "Check the factory system backup in the library (or the backup made in this run).".into(),
    ));
    steps.push(("backup", "Back up the factory system, if it is not in the library yet (a system of ours is never backed up).".into()));
    steps.push((
        "gate_pause",
        format!(
            "Pause {} s after a backup (Ctrl-C then stops everything and nothing is erased).",
            a.gate_pause
        ),
    ));
    steps.push(("write", "Erase and write the disk.".into()));
    steps.push((
        "read_back",
        "Read the whole disk back and compare it, byte by byte.".into(),
    ));
    steps.push(("eject", "Eject the disk.".into()));
    let _ = lo;
    ctx.out.run_plan("This run will:", &steps);
}

fn head_identity(
    vb: &diskbundle::VerifiedDiskBundle,
    info: &skyctl_imager_core::hostdisk::DiskInfo,
) -> Option<String> {
    use std::io::Read;
    let mut head = vec![0u8; 1024];
    vb.bundle().open_image().ok()?.read_exact(&mut head).ok()?;
    Some(diskguard::identity(info, &head))
}

fn offer(ctx: &DiskCtx, code: &str, text: &str, secs: u64) -> Result<bool> {
    // Returns true when the person declined.
    if secs == 0 {
        return Ok(crate::cancel::skip_backup_requested());
    }
    ctx.out.prompt_json_only(code, text, Some(secs));
    ctx.out.phase_begin(code, &format!("==> {text}"), None, "");
    for left in (1..=secs).rev() {
        ctx.out.event("gate_tick", json!({"remaining": left}));
        ctx.out.waiting(
            "type skip-backup to decline; nothing is erased yet",
            Duration::from_secs(secs - left),
            Duration::from_secs(secs),
        );
        for _ in 0..10 {
            if cancel() {
                return Err(Error::Cancelled);
            }
            if crate::cancel::skip_backup_requested() {
                ctx.out.phase_end_with("declined");
                return Ok(true);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    ctx.out.phase_end();
    Ok(false)
}

/// A failure while the library is gone is `library_lost`, whatever the system said about it.
fn lost<T>(lib: &Library, r: Result<T>) -> Result<T> {
    match r {
        Err(e)
            if !matches!(e, Error::Cancelled | Error::LibraryLost(_))
                && lib.ensure_reachable().is_err() =>
        {
            Err(lib.ensure_reachable().unwrap_err())
        }
        r => r,
    }
}

const PENDING: &str = "history-pending.jsonl";

/// A history line that could not be written (the drive went away during the write) is kept in the
/// state folder and appended at the next run.
fn history_or_pending(ctx: &mut DiskCtx, lo: &LibOpts, key: &str, mut line: serde_json::Value) {
    line["utc"] = json!(skyctl_imager_core::util::utc_stamp(
        skyctl_imager_core::util::now_unix()
    ));
    line["tool_version"] = json!(env!("CARGO_PKG_VERSION"));
    if lo.lib.history(key, line.clone()).is_ok() {
        return;
    }
    let _ = std::fs::create_dir_all(&lo.state);
    let rec = json!({"board_key": key, "line": line});
    let kept = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(lo.state.join(PENDING))
        .and_then(|mut f| {
            use std::io::Write;
            writeln!(f, "{rec}")
        })
        .is_ok();
    ctx.out.warning_c(
        "history_pending",
        if kept {
            "The library is not reachable: this run's history line is kept on this computer and is added to the library the next time it is connected."
        } else {
            "The library is not reachable and this run's history line could not be kept."
        },
    );
}

/// Appends the lines kept by [`history_or_pending`] when the library is back. Returns how many.
pub fn flush_pending(lo: &LibOpts) -> usize {
    let path = lo.state.join(PENDING);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return 0;
    };
    if lo.lib.ensure_reachable().is_err() {
        return 0;
    }
    let mut left = vec![];
    let mut n = 0;
    for l in text.lines() {
        let ok = serde_json::from_str::<serde_json::Value>(l)
            .ok()
            .and_then(|v| {
                let k = v.get("board_key")?.as_str()?.to_string();
                lo.lib.history(&k, v.get("line")?.clone()).ok()
            })
            .is_some();
        if ok {
            n += 1;
        } else {
            left.push(l.to_string());
        }
    }
    if left.is_empty() {
        let _ = std::fs::remove_file(&path);
    } else {
        let _ = std::fs::write(&path, left.join("\n") + "\n");
    }
    n
}

fn check_room(lib: &Library, disk_bytes: u64) -> Result<()> {
    if let Some(free) = library::free_bytes(lib.root()) {
        let need = disk_bytes + (1 << 30);
        if free < need {
            return Err(Error::LibraryFull(format!(
                "a backup needs about {:.1} GB and the library's drive has {:.1} GB free. Choose another library folder or free some space. Nothing was read or written.",
                need as f64 / 1e9,
                free as f64 / 1e9
            )));
        }
    }
    Ok(())
}

struct Made {
    id: Option<String>,
    result: Option<wholedisk::ProofResult>,
    folder: PathBuf,
}

pub fn flash(ctx: &mut DiskCtx, b: &'static BoxDef, a: FlashArgs, lo: &LibOpts) -> Result<()> {
    let lib = &lo.lib;
    let n = flush_pending(lo);
    if n > 0 {
        ctx.out.info_c(
            "history_added",
            &format!("{n} history line(s) kept while the library was away were added to it."),
        );
    }
    if a.backup.is_some() || a.backup_to.is_some() {
        return Err(Error::Settings(
            "--backup and --backup-to are for runs without --library: with a library the backup is decided by what is on the disk".into(),
        ));
    }
    if !a.dry_run {
        say_plan(ctx, b, &a, lo);
    }
    let vb = disk::open_bundle(ctx, b, a.bundle)?;
    let manifest = vb.bundle().manifest.clone();
    let img = vb.bundle().image_bytes();
    let settings = a
        .settings
        .as_ref()
        .map(|s| s.for_image(&manifest.seed.features));
    if let Some(s) = &settings
        && s.country_dropped()
    {
        ctx.out.warning_c(
            "country_needs_hotspot",
            "This image cannot take the Wi-Fi country without a hotspot (it is from before Nightbase 0.1.0-beta.6), so the country is not set. Turn the hotspot on, or choose a newer release (SkyCtl OS beta.6 or later).",
        );
    }
    let build_seed = |firmware: &[(String, Vec<u8>)]| -> Result<Option<Vec<u8>>> {
        match &settings {
            Some(s) => Ok(Some(skyctl_imager_core::seed::build_disk(b, s, firmware)?)),
            None => Ok(None),
        }
    };
    let from_backup = match a.firmware_from {
        Some(f) => Some(disk::firmware_from_folder(ctx, b, f)?),
        None => None,
    };
    let supplied = disk::supplied_firmware(ctx, b, a.firmware_files)?;
    let extra_fw: Vec<(String, Vec<u8>)> = from_backup
        .as_ref()
        .map(|f| f.files.clone())
        .unwrap_or_default();
    let with_extra = |fw: &[(String, Vec<u8>)]| -> Vec<(String, Vec<u8>)> {
        disk::merge_firmware(fw, &extra_fw, &supplied)
    };
    build_seed(&with_extra(&[]))?;
    let ovr = (a.override_unexpected || a.override_wrong_box || a.confirm_unexpected.is_some())
        .then(|| UnexpectedOverride {
            understood: a.override_unexpected,
            confirm_id: a.confirm_unexpected.clone(),
            wrong_box: a.override_wrong_box,
        });
    let ack = if a.dry_run {
        None
    } else {
        Some(disk::acknowledge(ctx, b, a.understood)?)
    };

    // The disk, and the board as THIS run reads it.
    let (chosen, board) = acquire(ctx, b, img, a.disk, lo)?;

    // What is on the disk now (read only).
    ctx.out.phase_begin(
        "read_disk",
        "Reading what is on the disk now (read only, about a minute)...",
        None,
        "about a minute",
    );
    let (info, io) = diskguard::open_for_backup(ctx.hosts.as_mut(), &chosen)?;
    let mut reader = BlockReader(io);
    let raw_identity = {
        use skyctl_imager_core::image::ReadAt;
        let mut head = vec![0u8; 1024.min(reader.size() as usize)];
        reader
            .read_at(0, &mut head)
            .map_err(|e| Error::DiskUnreadable(e.to_string()))?;
        diskguard::identity(&info, &head)
    };
    let cls = classify::classify(&mut reader, b)?;
    // One of our systems already on the disk (same unit, read only, before anything is written,
    // docs/firmware-policy.md): the file it installed on its root partition, or, when it never
    // started, the one in its seed. Used only when nothing above it in the order supplies the
    // file: `--firmware-file`, then `--firmware-from`, then the library's copy (checked below).
    let wanted = |n: &str| !supplied.iter().any(|(m, _)| m == n);
    let mut fw_on_disk: Vec<(String, Vec<u8>)> = vec![];
    let mut fw_where = "";
    if matches!(cls.class, Class::Ours) && !b.firmware.is_empty() && from_backup.is_none() {
        fw_on_disk = classify::installed_firmware(&mut reader, b);
        fw_on_disk.retain(|(n, _)| wanted(n));
        if !fw_on_disk.is_empty() {
            fw_where = "its root partition";
        }
        let from_seed = wholedisk::read_seed_on_disk(
            &mut reader.0,
            manifest.seed.offset_bytes,
            manifest.seed.size_bytes,
        )
        .ok()
        .and_then(|raw| skyctl_imager_core::seed::read_on_disk(&raw))
        .map(|s| s.firmware)
        .unwrap_or_default();
        for (n, d) in from_seed {
            if wanted(&n)
                && b.firmware
                    .iter()
                    .any(|f| f.seed_name == n && d.len() as u64 <= f.max_bytes)
                && !d.is_empty()
                && !fw_on_disk.iter().any(|(m, _)| *m == n)
            {
                if fw_on_disk.is_empty() {
                    fw_where = "its first-boot seed";
                }
                fw_on_disk.push((n, d));
            }
        }
    }
    drop(reader);
    ctx.out.phase_end();
    let class = cls.class;
    ctx.out.info_with(
        "disk_class",
        &match (&class, &cls.system) {
            (Class::Stock, _) => "The disk holds the factory system.".to_string(),
            (Class::Ours, Some(s)) => format!("The disk holds one of our systems ({s})."),
            (Class::Ours, None) => "The disk holds one of our systems.".to_string(),
            (Class::Other, _) => {
                "The disk holds something that is neither the factory system nor one of ours."
                    .to_string()
            }
            (Class::Blank, _) => "The disk is blank.".to_string(),
        },
        json!({"class": class.name(), "system": cls.system}),
    );

    let ledger = WriteLedger::in_dir(&lo.state);
    let Some(board) = board else {
        return unidentified(
            ctx,
            b,
            a,
            lo,
            vb,
            ack,
            chosen,
            &info,
            raw_identity,
            class,
            &ledger,
        );
    };

    // The board's record: made when new, adopted backups tied when the disk is as they were.
    let mut rec = lib.touch(&board, &b.id, Some(&info))?;
    if !fw_on_disk.is_empty() && lib.firmware_for(&rec)?.is_empty() {
        lib.keep_firmware(&mut rec, "our system on the disk", &fw_on_disk)?;
        use sha2::{Digest, Sha256};
        let names: Vec<String> = fw_on_disk.iter().map(|(n, _)| n.clone()).collect();
        let list: Vec<String> = fw_on_disk
            .iter()
            .map(|(n, d)| {
                format!(
                    "{n}, {} bytes, SHA-256 {}",
                    d.len(),
                    hex::encode(Sha256::digest(d))
                )
            })
            .collect();
        ctx.out.info_with(
            "firmware_from_disk",
            &format!(
                "The USB 3 firmware ({}) was taken from the SkyCtl OS already on this unit's disk ({fw_where}) and kept in the library. It is used only on this unit.",
                list.join("; ")
            ),
            json!({"names":names,"where":fw_where}),
        );
    }
    // `--firmware-from` is for this unit only: the disk as it is now, or one of this board's own
    // backups, or a write of ours between them.
    if let Some(src) = &from_backup {
        let mut ids: Vec<&str> = vec![raw_identity.as_str()];
        ids.extend(rec.backups.iter().map(|x| x.raw_identity.as_str()));
        disk::require_same_unit(b, src, &ids, &ledger)?;
    }
    let bound = library::adopt::try_bind(lib, &board, &b.id, &raw_identity, Some(&ledger))?;
    for (id, how) in &bound {
        ctx.out.info_c(
            "backup_bound",
            &format!("An earlier backup ({id}) is of this board (matched by {how}); it is now in the library."),
        );
    }
    if !bound.is_empty() {
        rec = lib.lookup(&board)?.unwrap_or(rec);
    }
    lib.history(
        &rec.board_key,
        json!({"event":"seen","board":board.last4(),"class":class.name(),"system":cls.system}),
    )?;

    let stock = rec.best_stock().cloned();
    let decision = gate::decide(&Facts {
        class,
        has_stock: stock.is_some(),
        raw_identity: &raw_identity,
        stock_identity: stock.as_ref().map(|s| s.raw_identity.as_str()),
        mode: lo.mode,
        no_way_back_flag: lo.no_way_back,
    })?;
    let plan_json = match &decision.backup {
        Action::Skip(w) => json!({"backup":"skipped","why":w}),
        Action::Make {
            kind,
            offered,
            reason,
        } => json!({"backup":"made","kind":kind,"offered":offered,"why":reason}),
    };
    if a.dry_run {
        ctx.out.result(
            "flash",
            json!({"dry_run":true,"nothing_written":true,"disk":disk::disk_json(chosen.info(), &[]),"library":{"board":board.last4(),"known_stock_backup":stock.is_some(),"class":class.name(),"plan":plan_json,"no_way_back":decision.waived}}),
            &["Dry run done: nothing was written.".to_string()],
        );
        return Ok(());
    }
    let ack = ack.unwrap();

    let mut verified_any = false;
    let mut overridden: Vec<String> = vec![];
    let mut inspection: Option<skyctl_imager_core::backupcheck::Inspection> = None;
    let mut backup_made = false;
    let mut backup_note = json!(null);
    let mut made: Option<Made> = None;

    // A backup, when the decision says so.
    if let Action::Make {
        kind,
        offered,
        reason,
    } = decision.backup.clone()
    {
        let declined = if offered {
            let text = match reason {
                "factory_changed" => {
                    "The factory system changed since your backup (pictures, settings or an update): a new copy is made, and the old one is kept. Type skip-backup to decline."
                }
                _ => {
                    "This is not the factory system as it came, and not one of ours, so it cannot be rebuilt from a release: a copy is made before it is erased. Type skip-backup to decline."
                }
            };
            offer(
                ctx,
                if reason == "factory_changed" {
                    "factory_changed_backup"
                } else {
                    "other_disk_backup"
                },
                text,
                a.gate_pause,
            )?
        } else {
            false
        };
        if declined {
            lib.history(
                &rec.board_key,
                json!({"event":"backup_declined","why":reason}),
            )?;
            backup_note = json!({"declined": reason});
            ctx.out
                .phase_skipped("backup", "Backing up the factory system", "declined", None);
        } else {
            check_room(lib, info.size_bytes)?;
            lib.ensure_reachable()?;
            std::fs::create_dir_all(lib.staging_dir())?;
            let made_backup = disk::run_backup(ctx, b, &chosen, &lib.staging_dir());
            let (folder, brec) = lost(lib, made_backup)?;
            ctx.out.info_c(
                "backup_done",
                "The backup was read back and matches its checksums.",
            );
            verified_any = true;
            backup_made = true;
            let mut result = None;
            if kind == "stock" {
                let r = disk::verified_backup(ctx, b, &folder, ovr.as_ref(), false).map_err(
                    |e| match e {
                        Error::BackupUnexpected(m) => {
                            disk::emit_gate(ctx, b, &folder, Some(false));
                            Error::BackupUnexpected(format!(
                                "{m} (the backup is kept in {}; nothing was written to the disk)",
                                folder.display()
                            ))
                        }
                        Error::WrongBox(m) => {
                            disk::emit_gate(ctx, b, &folder, Some(false));
                            Error::WrongBox(format!(
                                "{m} (the backup is kept in {}; nothing was written to the disk)",
                                folder.display()
                            ))
                        }
                        Error::Cancelled => Error::Cancelled,
                        e => Error::BackupRequired(format!(
                            "the backup just made does not check: {e}"
                        )),
                    },
                )?;
                disk::emit_gate(ctx, b, &folder, Some(r.overridden.is_empty()));
                overridden = r.overridden.clone();
                result = Some(r);
            }
            lib.ensure_reachable()?;
            let e = lib.keep_backup(&rec.board_key, &folder, kind, &brec, "made", None, true)?;
            let kept = lib.backup_folder(&rec.board_key, &e.id);
            vcache::store(&kept, &brec);
            let id = e.id.clone();
            lib.add_backup(&mut rec, e)?;
            lib.history(
                &rec.board_key,
                json!({"event":"backup","backup":id,"kind":kind,"checks":"pass","why":reason}),
            )?;
            if let Some(r) = &result
                && let Some(i) = &r.inspection
            {
                let id2 = wholedisk::confirm_id(&r.record);
                let fw = disk::firmware_for_seed(
                    ctx,
                    b,
                    i,
                    a.settings.is_some(),
                    ovr.as_ref(),
                    &id2,
                    &mut overridden,
                )?;
                if !fw.is_empty() {
                    lib.keep_firmware(&mut rec, &id, &fw)?;
                }
                inspection = Some(i.clone());
            }
            backup_note = json!({"made": id, "kind": kind});
            made = Some(Made {
                id: Some(id),
                result,
                folder: kept,
            });
        }
    } else if let Action::Skip(why) = &decision.backup {
        let text = match *why {
            "ours" => "one of our systems is on the disk: it is never backed up",
            "same_as_backup" => "the factory system backup is already in your library",
            "blank" => "the disk is blank",
            _ => "declined",
        };
        ctx.out
            .phase_skipped("backup", "Backing up the factory system", text, None);
        backup_note = json!({"skipped": why});
    }

    // The proof.
    let proof = if let Some(m) = made.as_ref().filter(|m| m.result.is_some()) {
        let r = m.result.as_ref().unwrap();
        let id = m.id.clone().unwrap();
        gate::stock_proof(
            lib,
            &board,
            b,
            How::MadeNow {
                backup_id: &id,
                verified: &r.proof,
            },
        )?
    } else if let Some(s) = rec.best_stock().cloned() {
        let folder = lib.backup_folder(&rec.board_key, &s.id);
        let r = disk::verified_backup(ctx, b, &folder, ovr.as_ref(), a.recheck_backup)?;
        verified_any = true;
        overridden.extend(r.overridden.clone());
        if let Some(i) = &r.inspection {
            let id2 = wholedisk::confirm_id(&r.record);
            let fw = disk::firmware_for_seed(
                ctx,
                b,
                i,
                a.settings.is_some(),
                ovr.as_ref(),
                &id2,
                &mut overridden,
            )?;
            if rec.firmware.is_empty() && !fw.is_empty() {
                lib.keep_firmware(&mut rec, &s.id, &fw)?;
            }
            inspection = Some(i.clone());
        }
        if !overridden.is_empty() {
            made.get_or_insert(Made {
                id: None,
                result: None,
                folder: folder.clone(),
            });
        }
        gate::stock_proof(
            lib,
            &board,
            b,
            How::Library {
                rec: &rec,
                backup_id: &s.id,
                verified: &r.proof,
            },
        )?
    } else {
        ctx.out.warning_c(
            "no_way_back_to_factory",
            "WRITING WITH NO WAY BACK TO THE FACTORY SYSTEM: you asked for it. SkyCtl Imager cannot put the factory system back on this board.",
        );
        gate::stock_proof(
            lib,
            &board,
            b,
            How::Waived {
                flag: lo.no_way_back,
            },
        )?
    };
    if !verified_any {
        let why = if decision.waived {
            "there is no factory system backup to check"
        } else {
            "no backup is needed"
        };
        ctx.out
            .phase_skipped("verify_backup", "Checking the backup", why, None);
    }

    // The firmware: the board's own file only, never another board's. What the person supplied
    // with --firmware-file wins and is said as theirs.
    let _ = &inspection;
    let fw = lib.firmware_for(&rec)?;
    let fw_used: Vec<String> = merge_names(&fw, &supplied);
    if fw_used.is_empty() && !b.firmware.is_empty() {
        ctx.out.warning_c(
            "firmware_missing",
            "No USB 3 firmware is available for this board: the USB 3 ports will stay dead until it is added. It can come only from this unit's own factory system backup or from a SkyCtl OS install already on this unit's disk (neither was found); a file from another board or unit is never used. If you have the right to use a file, supply it with --firmware-file.",
        );
    } else if fw
        .iter()
        .any(|(n, _)| !supplied.iter().any(|(m, _)| m == n))
    {
        ctx.out.info_c(
            "firmware_from_library",
            &format!(
                "The USB 3 firmware ({}) comes from this board's own record in the library.",
                fw.iter()
                    .map(|(n, _)| n.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        );
    }
    let seed_bytes = build_seed(&with_extra(&fw))?;
    if seed_bytes.is_none() {
        ctx.out.info_c("seed_empty", "No --settings: the first-boot seed is left empty; the system starts with its defaults.");
    }
    if backup_made && overridden.is_empty() && a.gate_pause > 0 {
        disk::gate_pause(ctx, a.gate_pause)?;
    } else if backup_made && overridden.is_empty() {
        ctx.out.phase_skipped(
            "gate_pause",
            "Pausing before the write",
            "the pause was set to 0 seconds",
            None,
        );
    } else {
        ctx.out.phase_skipped(
            "gate_pause",
            "Pausing before the write",
            "no backup was made in this run",
            None,
        );
    }
    if !overridden.is_empty() {
        disk::warn_overridden(
            ctx,
            &overridden,
            made.as_ref()
                .map(|m| m.folder.as_path())
                .unwrap_or(Path::new("")),
        );
        disk::confirm_in_terminal(ctx)?;
        if let Some(m) = &made {
            wholedisk::record_override(&m.folder, &overridden, &chosen.info().id)?;
        }
    }
    if let Some(sb) = &seed_bytes {
        ctx.out.info_c("seed_writing", &format!(
            "Your settings ({} bytes: network, user, SSH key, USB 3 firmware) go into the first-boot seed, written together with the image.",
            sb.len()
        ));
    }

    // The proof lives in the library: if the drive is gone, nothing is written to the box.
    lib.ensure_reachable()?;
    ctx.out.phase_bytes("write", img);
    let after_identity = head_identity(&vb, &info);
    let report = {
        let out = std::cell::RefCell::new(&mut *ctx.out);
        let mut p = |pr: &Progress| out.borrow_mut().progress(pr);
        wholedisk::flash_stock(
            ctx.hosts.as_mut(),
            &chosen,
            FlashJob {
                boxdef: b,
                ack: &ack,
                bundle: &vb,
                seed: seed_bytes.as_deref(),
                proof: None,
                cancel: &cancel,
                progress: &mut p,
            },
            &proof,
            &mut |_| {},
        )
    };
    let system = format!("{}/{}", manifest.bundle.name, manifest.bundle.version);
    let settings_json = a.settings.as_ref().map(|s| {
        json!({"hostname": s.hostname, "hotspot": !s.no_hotspot, "antenna": s.antenna, "timezone": s.timezone})
    });
    let before = json!({"class": class.name(), "system": cls.system, "raw_identity": raw_identity});
    let report = match report {
        Ok(r) => r,
        Err(e) => {
            // The proof for "Write again" is the board's factory backup, not this half-written disk.
            history_or_pending(
                ctx,
                lo,
                &rec.board_key,
                json!({"event":"write","system":system,"before":before,"verified":false,"error":e.code(),"settings":settings_json}),
            );
            return Err(e);
        }
    };
    ctx.out.phase_end();
    history_or_pending(
        ctx,
        lo,
        &rec.board_key,
        json!({"event":"write","system":system,"bundle_sha256":manifest.write.uncompressed_sha256,"before":before,"after_identity":after_identity,
            "verified":true,"backup":backup_note,"settings":settings_json,"firmware":fw_used,"no_way_back":decision.waived}),
    );
    let mut rec = lib.lookup(&board).ok().flatten().unwrap_or(rec);
    rec.on_disk_now = Some(library::OnDiskNow {
        class: "ours".into(),
        system: Some(system.clone()),
        since_utc: skyctl_imager_core::util::utc_stamp(skyctl_imager_core::util::now_unix()),
        raw_identity: after_identity,
    });
    let _ = lib.save_board(&rec);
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
    ctx.out.prompt_json_only("remove_nrpiboot", "Written and read back. Remove the nRPIBOOT short, unplug the USB-C cable and power the unit off and on: it starts the new system.", None);
    let mut next = vec![
        "Unplug the USB-C cable and take the nRPIBOOT short off.".to_string(),
        "Power the unit off, then on again with its 12 V supply: it starts the new system."
            .to_string(),
    ];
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
            "seed_bytes":report.seed_bytes,"tail_zeroed_bytes":report.tail_zeroed_bytes,"backup_override":overridden,
            "library":{"board":board.last4(),"class_before":class.name(),"backup":backup_note,"no_way_back":decision.waived,"firmware":fw_used}}),
        &[format!("Written and read back ({} bytes compared).", report.read_back_bytes)],
    );
    ctx.out.next_steps("flash_next", intro, &next, true);
    Ok(())
}

/// The board did not say who it is: no record, no library gate. The disk is backed up in this run
/// (into `legacy/`, where `library bind` can tie it later) and the old sector rule is the gate.
#[allow(clippy::too_many_arguments)]
fn unidentified(
    ctx: &mut DiskCtx,
    b: &'static BoxDef,
    a: FlashArgs,
    lo: &LibOpts,
    vb: diskbundle::VerifiedDiskBundle,
    ack: Option<skyctl_imager_core::guard::Acknowledged>,
    chosen: EligibleDisk,
    info: &skyctl_imager_core::hostdisk::DiskInfo,
    raw_identity: String,
    class: Class,
    ledger: &WriteLedger,
) -> Result<()> {
    let lib = &lo.lib;
    ctx.out.warning_c("unidentified", "This board did not say who it is, so the library cannot be relied on: the disk is backed up in this run, as a copy that is not linked to a board yet.");
    let Some(ack) = ack else {
        ctx.out.result("flash", json!({"dry_run":true,"nothing_written":true,"library":{"unidentified":true,"class":class.name()}}), &["Dry run done: nothing was written.".to_string()]);
        return Ok(());
    };
    if class == Class::Ours || class == Class::Blank {
        return Err(Error::BackupRequired(
            "this board did not say who it is, and the disk is not the factory system: there is no backup of it to rely on. Connect it again (its ids could not be read)".into(),
        ));
    }
    check_room(lib, info.size_bytes)?;
    let root = lib.legacy_dir();
    let (folder, _brec) = disk::run_backup(ctx, b, &chosen, &root)?;
    let kind = if class == Class::Stock {
        "stock"
    } else {
        "other"
    };
    let li = library::adopt::LegacyInfo {
        kind: kind.into(),
        box_id: b.id.clone(),
        identity: raw_identity,
        adopted_utc: skyctl_imager_core::util::utc_stamp(skyctl_imager_core::util::now_unix()),
        copied: false,
        checksums_verified_utc: skyctl_imager_core::util::utc_stamp(
            skyctl_imager_core::util::now_unix(),
        ),
    };
    library::write_atomic(
        &folder.join("legacy.json"),
        &serde_json::to_vec_pretty(&li).unwrap(),
    )?;
    let r = disk::verified_backup(ctx, b, &folder, None, false)?;
    let settings = a
        .settings
        .as_ref()
        .map(|s| s.for_image(&vb.bundle().manifest.seed.features));
    if let Some(s) = &settings
        && s.country_dropped()
    {
        ctx.out.warning_c(
            "country_needs_hotspot",
            "This image cannot take the Wi-Fi country without a hotspot (it is from before Nightbase 0.1.0-beta.6), so the country is not set. Turn the hotspot on, or choose a newer release (SkyCtl OS beta.6 or later).",
        );
    }
    let seed_bytes = match &settings {
        Some(s) => {
            let fw = r
                .inspection
                .as_ref()
                .map(|i| i.firmware_files.clone())
                .unwrap_or_default();
            Some(skyctl_imager_core::seed::build_disk(b, s, &fw)?)
        }
        None => None,
    };
    if a.gate_pause > 0 {
        disk::gate_pause(ctx, a.gate_pause)?;
    } else {
        ctx.out.phase_skipped(
            "gate_pause",
            "Pausing before the write",
            "the pause was set to 0 seconds",
            None,
        );
    }
    ctx.out.phase_bytes("write", vb.bundle().image_bytes());
    let report = {
        let out = std::cell::RefCell::new(&mut *ctx.out);
        let mut p = |pr: &Progress| out.borrow_mut().progress(pr);
        wholedisk::flash_recorded(
            ctx.hosts.as_mut(),
            &chosen,
            FlashJob {
                boxdef: b,
                ack: &ack,
                bundle: &vb,
                seed: seed_bytes.as_deref(),
                proof: Some(&r.proof),
                cancel: &cancel,
                progress: &mut p,
            },
            Some(ledger),
            &mut |_| {},
        )?
    };
    ctx.out.phase_end();
    ctx.out.result(
        "flash",
        json!({"dry_run":false,"disk":chosen.info().id,"bytes_written":report.bytes_written,"read_back_bytes":report.read_back_bytes,"library":{"unidentified":true,"backup":"legacy"}}),
        &[format!("Written and read back ({} bytes compared).", report.read_back_bytes)],
    );
    Ok(())
}

/// Used by `restore`: the library's check that a factory backup goes only to its own board.
pub fn check_restore(lo: &LibOpts, folder: &Path, board: Option<&BoardId>) -> Result<()> {
    gate::check_restore(&lo.lib, folder, board)
}

/// The record of a board by key, for `restore --stock`.
pub fn stock_folder(lo: &LibOpts, key: &str) -> Result<(BoardRecord, PathBuf)> {
    let key = boardid::parse_key(key)?;
    let rec = lo.lib.board(&key)?.ok_or_else(|| {
        Error::Settings(format!("no board {} in the library", boardid::shown(&key)))
    })?;
    let s = rec.best_stock().ok_or_else(|| {
        Error::NoWayBackToFactory(format!(
            "No factory system backup is in your library for {}.",
            rec.shown_name()
        ))
    })?;
    let f = lo.lib.backup_folder(&rec.board_key, &s.id);
    Ok((rec, f))
}

fn merge_names(own: &[(String, Vec<u8>)], supplied: &[(String, Vec<u8>)]) -> Vec<String> {
    disk::merge_firmware(own, &[], supplied)
        .into_iter()
        .map(|(n, _)| n)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(d: &Path) -> LibOpts {
        LibOpts {
            lib: Library::init(&d.join("lib")).unwrap(),
            state: d.join("state"),
            identified: None,
            mode: BackupMode::Auto,
            no_way_back: false,
        }
    }

    #[test]
    fn a_library_that_went_away_is_library_lost_not_a_new_empty_one() {
        let d = tempfile::tempdir().unwrap();
        let lo = opts(d.path());
        lo.lib.ensure_reachable().unwrap();
        std::fs::remove_file(lo.lib.root().join("library.json")).unwrap();
        let e = lo.lib.ensure_reachable().unwrap_err();
        assert_eq!(e.code(), "library_lost");
        // An error from a step while it is gone becomes library_lost; a stop stays a stop.
        let r: Result<()> = lost(&lo.lib, Err(Error::Io(std::io::Error::other("gone"))));
        assert_eq!(r.unwrap_err().code(), "library_lost");
        let r: Result<()> = lost(&lo.lib, Err(Error::Cancelled));
        assert_eq!(r.unwrap_err().code(), "cancelled");
        // Another library at the same path is not this one.
        std::fs::remove_dir_all(lo.lib.root()).unwrap();
        Library::init(lo.lib.root()).unwrap();
        assert_eq!(
            lo.lib.ensure_reachable().unwrap_err().code(),
            "library_lost"
        );
    }

    #[test]
    fn a_history_line_that_could_not_be_written_is_kept_and_added_when_the_library_is_back() {
        let d = tempfile::tempdir().unwrap();
        let lo = opts(d.path());
        let key = "cm4:serial:7c3e91d2";
        // The line is kept on this computer when the library cannot take it...
        std::fs::create_dir_all(&lo.state).unwrap();
        let kept = json!({"board_key": key, "line": {"event":"write","utc":"2026-12-28T10:00:00Z","tool_version":"t"}});
        std::fs::write(lo.state.join(PENDING), format!("{kept}\n")).unwrap();
        // ...is not added while the library is away...
        let hidden = d.path().join("hidden");
        std::fs::rename(lo.lib.root().join("library.json"), &hidden).unwrap();
        assert_eq!(flush_pending(&lo), 0);
        assert!(lo.state.join(PENDING).exists());
        // ...and is added, with its own time, when it is back.
        std::fs::rename(&hidden, lo.lib.root().join("library.json")).unwrap();
        assert_eq!(flush_pending(&lo), 1);
        assert!(!lo.state.join(PENDING).exists());
        let h = lo.lib.read_history(key);
        assert_eq!(h.len(), 1);
        assert_eq!(h[0]["utc"], "2026-12-28T10:00:00Z");
    }

    #[test]
    fn boot_files_are_fetched_when_missing_and_offline_is_boot_files_missing() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("cache").join("boot-files");
        let mut asked = 0;
        let e = disk::ensure_boot_files(
            &dir,
            &mut |_, _, _| {
                asked += 1;
                Err(Error::NoBackend("download failed: no network".into()))
            },
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(e.code(), "boot_files_missing", "{e}");
        assert!(e.to_string().contains("Connect to the internet once"));
        assert_eq!(asked, 1, "it tried to fetch");
        // A copy that does not match its pin is not served (and a file that was only part of a
        // download is not left in place).
        let e = disk::ensure_boot_files(
            &dir,
            &mut |_, _, w| {
                w.write_all(b"not the pinned file").unwrap();
                Ok(())
            },
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(e.code(), "image_bad");
        assert!(!dir.join("bootfiles.bin").exists());
    }
}
