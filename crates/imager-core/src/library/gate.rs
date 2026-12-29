//! The gate that replaces the sector rule when a library is used (docs/design/library.md 3.3),
//! the backup decision (2) and the rule that a factory system goes back only to its own board (3.4).
//!
//! A write needs a [`StockProof`]. Only [`stock_proof`] makes one, and only from:
//! - the board's key (a [`BoardId`], which only the transport or a token of the same run makes),
//! - the checked factory backup of that board in the library (a `BackupProof`, which only
//!   `wholedisk::verify_backup` makes, so its checksums were verified in this run), or the backup
//!   this run has just made and checked,
//! - or the person's explicit `--i-understand-no-way-back-to-factory`.
//!
//! What is on the disk now does not matter to the proof; it matters to [`decide`] only.

use super::{BackupEntry, BoardRecord, Library};
use crate::boardid::{self, BoardId};
use crate::boxdef::BoxDef;
use crate::classify::Class;
use crate::diskguard::BackupProof;
use crate::{Error, Result};
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    /// The library's checked factory backup, verified in this run.
    LibraryBackup { backup_id: String },
    /// The factory backup this very run made and checked.
    MadeNow { backup_id: String },
    /// No way back to the factory system, and the person said so.
    WaivedNoWayBack,
}

/// Permission to write to the disk of one board. Only [`stock_proof`] makes one.
#[derive(Debug, Clone)]
pub struct StockProof {
    pub(crate) board_key: String,
    pub(crate) box_id: String,
    pub(crate) basis: Basis,
}

impl StockProof {
    pub fn board_key(&self) -> &str {
        &self.board_key
    }
    pub fn basis(&self) -> &Basis {
        &self.basis
    }
}

pub enum How<'a> {
    /// The library's own checked factory backup of this board.
    Library {
        rec: &'a BoardRecord,
        backup_id: &'a str,
        verified: &'a BackupProof,
    },
    /// The backup this run made, already kept in the library.
    MadeNow {
        backup_id: &'a str,
        verified: &'a BackupProof,
    },
    /// `--i-understand-no-way-back-to-factory`.
    Waived { flag: bool },
}

fn stock_entry<'a>(rec: &'a BoardRecord, id: &str) -> Result<&'a BackupEntry> {
    rec.backups
        .iter()
        .find(|b| b.id == id && b.kind == "stock")
        .ok_or_else(|| {
            Error::BackupRequired(format!(
                "the library has no factory system backup {id} for {}",
                boardid::shown(&rec.board_key)
            ))
        })
}

pub fn stock_proof(lib: &Library, board: &BoardId, b: &BoxDef, how: How) -> Result<StockProof> {
    let mk = |basis| StockProof {
        board_key: board.key().to_string(),
        box_id: b.id.clone(),
        basis,
    };
    match how {
        How::Waived { flag: true } => Ok(mk(Basis::WaivedNoWayBack)),
        How::Waived { flag: false } => Err(no_way_back()),
        How::Library {
            rec,
            backup_id,
            verified,
        } => {
            let theirs = std::iter::once(&rec.board_key).chain(rec.aliases.iter());
            if !theirs.into_iter().any(|k| k == board.key())
                && !board.aliases().contains(&rec.board_key)
            {
                return Err(Error::WrongBoard(format!(
                    "that record is of {}, not of this board",
                    boardid::shown(&rec.board_key)
                )));
            }
            let e = stock_entry(rec, backup_id)?;
            if e.checks != "pass"
                || verified.identity() != e.raw_identity
                || verified.box_id != b.id
            {
                return Err(Error::BackupRequired(
                    "the library's factory system backup was not the one checked in this run"
                        .into(),
                ));
            }
            Ok(mk(Basis::LibraryBackup {
                backup_id: backup_id.into(),
            }))
        }
        How::MadeNow {
            backup_id,
            verified,
        } => {
            let rec = lib.lookup(board)?.ok_or_else(|| {
                Error::BackupRequired("the backup of this run is not in the library".into())
            })?;
            let e = stock_entry(&rec, backup_id)?;
            if verified.identity() != e.raw_identity || verified.box_id != b.id {
                return Err(Error::BackupRequired(
                    "the backup just made is not the one that was checked".into(),
                ));
            }
            Ok(mk(Basis::MadeNow {
                backup_id: backup_id.into(),
            }))
        }
    }
}

pub fn no_way_back() -> Error {
    Error::NoWayBackToFactory(
        "The library has no factory system backup of this board, and the disk is not the factory system, so there is nothing of the factory system left to save: SkyCtl Imager cannot put the factory system back on this board (without a backup there is no way back). Nothing was written. To write anyway, give --i-understand-no-way-back-to-factory.".into(),
    )
}

// ------------------------------------------------------------------------------ the decision

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupMode {
    Auto,
    Always,
    Never,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// No backup; the code says why (`ours`, `blank`, `same_as_backup`, `declined`).
    Skip(&'static str),
    /// A backup of this kind. `offered`: on by default but skippable with a countdown; otherwise
    /// it is required.
    Make {
        kind: &'static str,
        offered: bool,
        reason: &'static str,
    },
}

pub struct Facts<'a> {
    pub class: Class,
    /// The board's library record holds a factory system backup whose checks pass.
    pub has_stock: bool,
    pub raw_identity: &'a str,
    pub stock_identity: Option<&'a str>,
    pub mode: BackupMode,
    pub no_way_back_flag: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub backup: Action,
    /// The write goes on with no factory system backup behind it (the person's flag).
    pub waived: bool,
}

/// The backup decision of docs/design/library.md 1.1 and 2. An error means nothing is written.
pub fn decide(f: &Facts) -> Result<Decision> {
    let waived = !f.has_stock && f.class != Class::Stock;
    if waived && !f.no_way_back_flag {
        return Err(no_way_back());
    }
    let skip = |why: &'static str| Action::Skip(why);
    let backup = match f.class {
        Class::Blank | Class::Ours => match (f.mode, f.class) {
            (BackupMode::Always, _) => Action::Make {
                kind: "other",
                offered: false,
                reason: "asked_for",
            },
            (_, Class::Ours) => skip("ours"),
            _ => skip("blank"),
        },
        Class::Stock if !f.has_stock => {
            if f.mode == BackupMode::Never {
                return Err(Error::BackupRequired(
                    "this board has no factory system backup in the library and the disk is the factory system: it must be backed up first (--backup-mode never cannot be used)".into(),
                ));
            }
            Action::Make {
                kind: "stock",
                offered: false,
                reason: "first_time",
            }
        }
        Class::Stock => match f.mode {
            BackupMode::Always => Action::Make {
                kind: "stock",
                offered: false,
                reason: "asked_for",
            },
            BackupMode::Never => skip("declined"),
            BackupMode::Auto if Some(f.raw_identity) == f.stock_identity => skip("same_as_backup"),
            BackupMode::Auto => Action::Make {
                kind: "stock",
                offered: true,
                reason: "factory_changed",
            },
        },
        Class::Other => match f.mode {
            BackupMode::Never => skip("declined"),
            BackupMode::Always => Action::Make {
                kind: "other",
                offered: false,
                reason: "asked_for",
            },
            BackupMode::Auto => Action::Make {
                kind: "other",
                offered: true,
                reason: "other_disk",
            },
        },
    };
    Ok(Decision { backup, waived })
}

// ------------------------------------------------------------------------------ restore

/// A backup of the factory system goes back only to its own board (docs/design/library.md 3.4).
/// `folder` is the backup the person names; `board` is what this run read from the device.
/// A backup outside the library is not judged here (the old rules apply to it). There is no
/// override.
pub fn check_restore(lib: &Library, folder: &Path, board: Option<&BoardId>) -> Result<()> {
    let folder = std::fs::canonicalize(folder).unwrap_or(folder.to_path_buf());
    let root = std::fs::canonicalize(lib.root()).unwrap_or(lib.root().to_path_buf());
    let Ok(rel) = folder.strip_prefix(&root) else {
        return Ok(());
    };
    let parts: Vec<String> = rel
        .iter()
        .map(|c| c.to_string_lossy().into_owned())
        .collect();
    match parts.first().map(|s| s.as_str()) {
        Some("boards") if parts.len() >= 4 && parts[2] == "backups" => {
            let id = &parts[3];
            let rec = lib
                .boards()?
                .into_iter()
                .find(|r| boardid::folder_of(&r.board_key) == parts[1])
                .ok_or_else(|| Error::ImageBad("that backup's board has no record".into()))?;
            let Some(e) = rec.backups.iter().find(|b| b.id == *id) else {
                return Ok(());
            };
            if e.kind != "stock" {
                return Ok(());
            }
            let same = board.is_some_and(|b| {
                b.key() == rec.board_key
                    || rec.aliases.iter().any(|a| a == b.key())
                    || b.aliases().contains(&rec.board_key)
            });
            if same {
                Ok(())
            } else {
                Err(Error::WrongBoard(format!(
                    "This backup belongs to {}. A factory system goes back only to its own board{}.",
                    rec.shown_name(),
                    if board.is_none() {
                        " (this run could not read which board is connected)"
                    } else {
                        ""
                    }
                )))
            }
        }
        Some("legacy") => {
            let lj = lib
                .legacy_dir()
                .join(parts.get(1).map(|s| s.as_str()).unwrap_or(""));
            let kind = std::fs::read(lj.join("legacy.json"))
                .ok()
                .and_then(|r| serde_json::from_slice::<serde_json::Value>(&r).ok())
                .and_then(|v| v["kind"].as_str().map(String::from))
                .unwrap_or_else(|| "stock".into());
            if kind == "stock" {
                Err(Error::WrongBoard(
                    "This factory system backup is not linked to a board yet, so it cannot be put back on any: `library bind` links it.".into(),
                ))
            } else {
                Ok(())
            }
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(
        class: Class,
        has_stock: bool,
        same: bool,
        mode: BackupMode,
        flag: bool,
    ) -> Facts<'static> {
        Facts {
            class,
            has_stock,
            raw_identity: "aaaa",
            stock_identity: if has_stock {
                Some(if same { "aaaa" } else { "bbbb" })
            } else {
                None
            },
            mode,
            no_way_back_flag: flag,
        }
    }

    #[test]
    fn the_factory_system_is_backed_up_the_first_time_and_ours_never() {
        use Action::*;
        let a = BackupMode::Auto;
        assert_eq!(
            decide(&f(Class::Stock, false, false, a, false))
                .unwrap()
                .backup,
            Make {
                kind: "stock",
                offered: false,
                reason: "first_time"
            }
        );
        assert_eq!(
            decide(&f(Class::Stock, true, true, a, false))
                .unwrap()
                .backup,
            Skip("same_as_backup")
        );
        assert_eq!(
            decide(&f(Class::Stock, true, false, a, false))
                .unwrap()
                .backup,
            Make {
                kind: "stock",
                offered: true,
                reason: "factory_changed"
            }
        );
        assert_eq!(
            decide(&f(Class::Ours, true, false, a, false))
                .unwrap()
                .backup,
            Skip("ours")
        );
        assert_eq!(
            decide(&f(Class::Other, true, false, a, false))
                .unwrap()
                .backup,
            Make {
                kind: "other",
                offered: true,
                reason: "other_disk"
            }
        );
        assert_eq!(
            decide(&f(Class::Blank, true, false, a, false))
                .unwrap()
                .backup,
            Skip("blank")
        );
    }

    #[test]
    fn no_factory_backup_and_not_the_factory_disk_stops_unless_the_flag_is_given() {
        for class in [Class::Ours, Class::Other, Class::Blank] {
            let e = decide(&f(class, false, false, BackupMode::Auto, false)).unwrap_err();
            assert_eq!(e.code(), "no_way_back_to_factory", "{class:?}");
            let d = decide(&f(class, false, false, BackupMode::Auto, true)).unwrap();
            assert!(d.waived);
        }
        // The factory disk is never "no way back": it is backed up.
        assert!(
            !decide(&f(Class::Stock, false, false, BackupMode::Auto, false))
                .unwrap()
                .waived
        );
        // A flag nobody needs changes nothing.
        assert!(
            !decide(&f(Class::Ours, true, false, BackupMode::Auto, true))
                .unwrap()
                .waived
        );
    }

    #[test]
    fn never_cannot_skip_the_only_chance_to_save_the_factory_system() {
        let e = decide(&f(Class::Stock, false, false, BackupMode::Never, false)).unwrap_err();
        assert_eq!(e.code(), "backup_required");
        assert_eq!(
            decide(&f(Class::Other, true, false, BackupMode::Never, false))
                .unwrap()
                .backup,
            Action::Skip("declined")
        );
    }
}
