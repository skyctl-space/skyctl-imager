//! `library init | where | list | show | adopt | bind | check | forget` (docs/design/library.md 7).
//! None of them writes to a box. Boards are named on screen by the last four characters of their
//! id; the JSON result carries the full key because a window passes it back as `--board`.

use crate::out::Out;
use clap::Subcommand;
use serde_json::{Value, json};
use skyctl_imager_core::boardid;
use skyctl_imager_core::library::{BoardRecord, Library, adopt, import};
use skyctl_imager_core::{Error, Result};
use std::path::{Path, PathBuf};

#[derive(Subcommand)]
pub enum LibCmd {
    /// Make a library in this folder (asked for once). A FAT32 drive is refused; exFAT keeps plain copies.
    Init { dir: PathBuf },
    /// The library in use and whether it can be reached.
    Where,
    /// The boards, their factory system backups, backups not linked to a board yet, and the space used.
    List,
    /// One board: its ids, backups, firmware and history. Name it by its key or the last four characters of its id.
    Show { board: String },
    /// Bring today's Documents/SkyCtl Imager folders (backups, fingerprints, releases) in. Backups of our own systems are left where they are.
    Adopt {
        /// The folder to look in (default: Documents/SkyCtl Imager).
        folder: Option<PathBuf>,
    },
    /// Tie an adopted backup to a board by hand: give the board's key and the backup's 8-character code (its identity's first 8 characters).
    Bind {
        backup: String,
        #[arg(long, value_name = "KEY")]
        board: String,
        #[arg(long, value_name = "CODE")]
        confirm: String,
    },
    /// Read every backup back and compare its checksums (all boards, or one).
    Check { board: Option<String> },
    /// Bring in a backup somebody else made (a raw or zstd image, or a folder of partition images). Needs --box. Not made by SkyCtl Imager, and no way to make one is described here.
    Import {
        /// The image file or the folder.
        source: PathBuf,
        /// Which board it is the backup of (see `library list`); without it the import waits under "Not linked to a board yet" unless the unit's fingerprint says which board it is.
        #[arg(long, value_name = "KEY")]
        board: Option<String>,
        /// A check that it looks like the factory system failed and you accept that (needs --confirm-unexpected too).
        #[arg(long = "i-understand-backup-unexpected")]
        understood_unexpected: bool,
        #[arg(long, value_name = "CODE")]
        confirm_unexpected: Option<String>,
    },
    /// Remove one backup. The only factory system backup of a board needs --i-understand-no-way-back-to-factory.
    Forget {
        backup: String,
        #[arg(long = "i-understand-no-way-back-to-factory")]
        understood: bool,
    },
}

fn gb(n: u64) -> String {
    format!("{:.1} GB", n as f64 / 1e9)
}

fn resolve(lib: &Library, s: &str) -> Result<BoardRecord> {
    let boards = lib.boards()?;
    let s = s.to_ascii_lowercase();
    if let Some(b) = boards
        .iter()
        .find(|b| b.board_key == s || b.aliases.contains(&s))
    {
        return Ok(b.clone());
    }
    let hits: Vec<&BoardRecord> = boards
        .iter()
        .filter(|b| s.len() >= 3 && boardid::last4(&b.board_key).ends_with(&s))
        .collect();
    match hits.len() {
        1 => Ok(hits[0].clone()),
        0 => Err(Error::Settings(format!(
            "no board {s:?} in this library (`library list`)"
        ))),
        _ => Err(Error::Settings(format!(
            "{s:?} matches more than one board; give the whole key"
        ))),
    }
}

fn board_json(r: &BoardRecord) -> Value {
    json!({
        "board_key": r.board_key, "last4": boardid::last4(&r.board_key), "name": r.shown_name(),
        "nickname": r.nickname, "box": r.box_id, "strength": r.strength,
        "first_seen_utc": r.first_seen_utc, "last_seen_utc": r.last_seen_utc,
        "stock_backup": r.stock_backup, "on_disk_now": r.on_disk_now,
        "backups": r.backups, "firmware": r.firmware,
    })
}

pub fn run(
    out: &mut Out,
    cmd: &LibCmd,
    path: Option<&Path>,
    box_id: &str,
    sim_disks: Option<&Path>,
) -> Result<()> {
    let need = || -> Result<Library> {
        let p = path.ok_or_else(|| {
            Error::LibraryMissing("no library chosen: give --library <folder> (or set SKYCTL_IMAGER_LIBRARY); `library init <folder>` makes one".into())
        })?;
        Library::open(p)
    };
    match cmd {
        LibCmd::Init { dir } => {
            let lib = Library::init(dir)?;
            let f = &lib.info().filesystem;
            let mut human = vec![format!("Library ready in {}", dir.display())];
            human.push(if f.hard_links {
                "This drive can keep identical files once (hard links).".to_string()
            } else {
                format!(
                    "This drive keeps plain copies ({} has no hard links).",
                    f.kind
                )
            });
            human.push("Keep it somewhere private: it will hold the factory system, with whatever is in it.".into());
            out.result(
                "library_init",
                json!({"path": dir, "library_id": lib.info().library_id, "filesystem": f}),
                &human,
            );
        }
        LibCmd::Where => {
            let lib = need()?;
            out.result(
                "library_where",
                json!({"path": lib.root(), "library_id": lib.info().library_id, "reachable": true, "filesystem": lib.info().filesystem}),
                &[format!("{} ({})", lib.root().display(), lib.info().library_id)],
            );
        }
        LibCmd::List => {
            let lib = need()?;
            let boards = lib.boards()?;
            let legacy = adopt::legacy(&lib);
            let used = lib.used_bytes();
            let space = lib.space();
            let mut human = vec![];
            for r in &boards {
                human.push(format!(
                    "{}  {}  {}  factory system backup: {}  now: {}",
                    r.shown_name(),
                    r.box_id,
                    boardid::shown(&r.board_key),
                    r.best_stock()
                        .map(|b| b.made_utc[..10.min(b.made_utc.len())].to_string())
                        .unwrap_or_else(|| "none".into()),
                    r.on_disk_now
                        .as_ref()
                        .map(|o| o.class.clone())
                        .unwrap_or_else(|| "unknown".into()),
                ));
            }
            if boards.is_empty() {
                human.push("No boards yet.".into());
            }
            for (n, l) in &legacy {
                human.push(format!(
                    "Not linked to a board yet: {n} ({}, {})",
                    l.kind, l.box_id
                ));
            }
            human.push(format!("Space used: {}", gb(used)));
            human.push(if lib.info().filesystem.hard_links {
                format!(
                    "Saved by keeping identical files once: {}",
                    gb(space.saved_bytes)
                )
            } else {
                "This drive keeps plain copies.".to_string()
            });
            out.result(
                "library_list",
                json!({"path": lib.root(), "library_id": lib.info().library_id,
                    "boards": boards.iter().map(board_json).collect::<Vec<_>>(),
                    "not_linked": legacy.iter().map(|(n, l)| json!({"name": n, "kind": l.kind, "box": l.box_id, "adopted_utc": l.adopted_utc})).collect::<Vec<_>>(),
                    "space_used_bytes": used, "space_saved_bytes": space.saved_bytes, "space_logical_bytes": space.logical_bytes, "space_linked_files": space.linked_files, "filesystem": lib.info().filesystem}),
                &human,
            );
        }
        LibCmd::Show { board } => {
            let lib = need()?;
            let r = resolve(&lib, board)?;
            let hist = lib.read_history(&r.board_key);
            let mut human = vec![
                format!(
                    "{} ({}), {}",
                    r.shown_name(),
                    boardid::shown(&r.board_key),
                    r.box_id
                ),
                format!(
                    "First seen {}, last seen {}",
                    r.first_seen_utc, r.last_seen_utc
                ),
            ];
            for b in &r.backups {
                human.push(format!(
                    "  backup {} ({}, {}, {})",
                    b.id, b.kind, b.checks, b.origin
                ));
            }
            for f in &r.firmware {
                human.push(format!("  firmware {} ({} bytes)", f.seed_name, f.size));
            }
            human.push(format!("{} history lines", hist.len()));
            let mut v = board_json(&r);
            v["history"] = json!(hist);
            v["ids_seen"] = r.ids_seen.clone();
            out.result("library_show", v, &human);
        }
        LibCmd::Adopt { folder } => {
            let lib = need()?;
            let home = folder.clone().unwrap_or_else(crate::disk::app_home);
            let rep = adopt::adopt(&lib, &home, &crate::cancel::requested, |_| {})?;
            let mut human = vec![format!(
                "{} backup(s) brought in (not linked to a board yet), {} fingerprint(s), {} release(s).",
                rep.backups.len(),
                rep.fingerprints,
                rep.releases
            )];
            if rep.copied {
                human.push(
                    "Some folders were copied, not moved: the originals are still where they were."
                        .into(),
                );
            }
            for (n, why) in &rep.skipped {
                human.push(format!("Left out: {n} ({why})"));
            }
            out.result(
                "library_adopt",
                json!({"from": home, "report": rep}),
                &human,
            );
        }
        LibCmd::Bind {
            backup,
            board,
            confirm,
        } => {
            let lib = need()?;
            let (key, id) = adopt::bind(&lib, backup, board, confirm, None)?;
            lib.history(&key, json!({"event":"bound_by_person","backup":id}))?;
            out.result(
                "library_bind",
                json!({"board_key": key, "backup": id, "bound_by": "person"}),
                &[format!("{id} is now a backup of {}.", boardid::shown(&key))],
            );
        }
        LibCmd::Check { board } => {
            let lib = need()?;
            let key = match board {
                Some(b) => Some(resolve(&lib, b)?.board_key),
                None => None,
            };
            let res = lib.check(key.as_deref(), &crate::cancel::requested, |_| {})?;
            let human: Vec<String> = res
                .iter()
                .map(|(k, id, ok, m)| {
                    format!(
                        "{} {id}: {}",
                        boardid::shown(k),
                        if *ok {
                            "matches its checksums".to_string()
                        } else {
                            format!("DAMAGED ({m})")
                        }
                    )
                })
                .collect();
            out.result(
                "library_check",
                json!({"results": res.iter().map(|(k, id, ok, m)| json!({"board_key": k, "backup": id, "ok": ok, "message": m})).collect::<Vec<_>>(),
                    "all_ok": res.iter().all(|r| r.2)}),
                &human,
            );
        }
        LibCmd::Import {
            source,
            board,
            understood_unexpected,
            confirm_unexpected,
        } => {
            let lib = need()?;
            let b = skyctl_imager_core::boxdef::find(box_id)
                .ok_or_else(|| Error::Unsupported(format!("unknown box {box_id}")))?;
            if !b.supported {
                return Err(Error::Unsupported(format!(
                    "{} cannot be handled yet",
                    b.name
                )));
            }
            let size_bounds = match sim_disks {
                Some(p) => {
                    use skyctl_imager_core::hostdisk::HostDisks;
                    skyctl_imager_core::simdisk::SimHosts::from_spec(p)?.size_bounds_override()
                }
                None => None,
            };
            let ov = skyctl_imager_core::wholedisk::UnexpectedOverride {
                understood: *understood_unexpected,
                confirm_id: confirm_unexpected.clone(),
                wrong_box: false,
            };
            let total = std::fs::metadata(source).map(|m| m.len()).unwrap_or(0);
            let mut done = 0u64;
            let rep = import::import(
                &lib,
                &import::ImportArgs {
                    source,
                    boxdef: b,
                    board: board.as_deref(),
                    override_: Some(&ov),
                    size_bounds,
                },
                &crate::cancel::requested,
                |n| {
                    done += n;
                    out.simple_progress("import", done, total.max(done));
                },
            )?;
            let mut human: Vec<String> = rep
                .checks
                .iter()
                .map(|c| {
                    format!(
                        "{}: {} ({})",
                        c.id,
                        if c.ok { "ok" } else { "overridden" },
                        c.detail
                    )
                })
                .collect();
            human.push("Imported: not made by SkyCtl Imager.".into());
            human.push(match &rep.board_key {
                Some(k) => format!(
                    "It is now a factory system backup of {} (tied by {}).",
                    boardid::shown(k),
                    rep.bound_by.as_deref().unwrap_or("?")
                ),
                None => format!(
                    "It waits under \"Not linked to a board yet\" as {}; `library bind {} --board <key> --confirm {}` ties it to a board.",
                    rep.backup, rep.backup, rep.code
                ),
            });
            out.result("library_import", json!({"report": rep, "imported": true, "label": "Imported: not made by SkyCtl Imager"}), &human);
        }
        LibCmd::Forget { backup, understood } => {
            let lib = need()?;
            let (k, id) = lib.forget(backup, *understood)?;
            out.result(
                "library_forget",
                json!({"board_key": k, "backup": id}),
                &[format!("{id} was removed from the library.")],
            );
        }
    }
    Ok(())
}
