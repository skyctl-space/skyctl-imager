//! `identify`: detect the board first (docs/design/library.md 7). Reads what the box says about
//! itself, looks it up in the library, and writes nothing to the box. The CM4 case runs the rpiboot
//! step, reads the second stage's serial and the metadata, and leaves the gadget disk running
//! with a 30-minute token for `flash` and `restore`. The RK3568 uses the interim disk key.
//!
//! UNVERIFIED ON HARDWARE: that the CM4's second-stage USB string is the board serial.

use crate::disk::{self, DiskCtx};
use crate::libflow::LibOpts;
use serde_json::{Value, json};
use skyctl_imager_core::boardid::{self, BoardId};
use skyctl_imager_core::boxdef::BoxDef;
use skyctl_imager_core::diskguard;
use skyctl_imager_core::library::BoardRecord;
use skyctl_imager_core::library::token::{TOKEN_SECS, Token};
use skyctl_imager_core::{Error, Result};

/// What the library knows about a board, as `identify` reports it.
pub fn known_json(rec: Option<&BoardRecord>) -> Value {
    match rec {
        None => json!({"known":false,"nickname":null,"stock_backup":null,"on_disk_now":null}),
        Some(r) => {
            let s = r.best_stock();
            json!({
                "known": true,
                "nickname": r.nickname,
                "stock_backup": s.map(|s| json!({"id":s.id,"made_utc":s.made_utc,"last_checked_utc":s.last_checked_utc,"origin":s.origin})),
                "on_disk_now": r.on_disk_now,
                "last_seen_utc": r.last_seen_utc,
            })
        }
    }
}

fn plan_json(rec: Option<&BoardRecord>) -> Value {
    let has = rec.is_some_and(|r| r.best_stock().is_some());
    let fw = rec.is_some_and(|r| !r.firmware.is_empty());
    json!({
        "backup": if has { "already_in_library" } else { "made_first_if_the_disk_is_the_factory_system" },
        "firmware": if fw { "library" } else if has { "from_the_library_backup" } else { "from_the_backup_made_in_the_run" },
        "way_back": has,
    })
}

pub fn cm4(ctx: &mut DiskCtx, b: &'static BoxDef, lo: Option<&LibOpts>) -> Result<()> {
    let (p, c, all, found) = disk::listing(ctx, b, 0, true)?;
    if !found {
        return Err(Error::NoDisk(format!(
            "no disk that identifies as the module appeared after the rpiboot step in {} s",
            ctx.wait.as_secs()
        )));
    }
    let sel = diskguard::select(&p, &all, &c, None)?;
    let disk = sel.info().clone();
    let ids = ctx.step.as_ref().and_then(|s| s.ids());
    let board = ids.as_ref().and_then(BoardId::from_cm4);
    ctx.out.event(
        "info",
        json!({"code":"rpiboot_ids","message":"The module's ids were read.",
            "has_serial": ids.as_ref().is_some_and(|i| i.usb_serial_stage2.is_some()),
            "metadata_keys": ids.as_ref().map(|i| i.metadata.keys().cloned().collect::<Vec<_>>()).unwrap_or_default(),
            "board": board.as_ref().map(|b| b.last4())}),
    );
    let Some(board) = board else {
        ctx.out.warning_c(
            "unidentified",
            "This board did not say who it is. It can still be written (the disk is backed up in the run), but nothing is kept per board.",
        );
        ctx.out.result(
            "identify",
            json!({"box":b.id,"simulated":ctx.simulated,"unidentified":true,"known":false,
                "disk":{"id":disk.id,"model":disk.model,"size_bytes":disk.size_bytes}}),
            &["The board did not say who it is.".to_string()],
        );
        return Ok(());
    };
    let rec = match lo {
        Some(lo) => lo.lib.lookup(&board)?,
        None => None,
    };
    let tok = Token::new(
        &b.id,
        board.clone(),
        c.baseline.clone().unwrap_or_default(),
        disk.clone(),
    );
    if let Some(lo) = lo {
        tok.save(&lo.state)?;
    }
    let mut v = json!({
        "box": b.id, "simulated": ctx.simulated,
        "board_key": board.key(), "last4": board.last4(), "strength": board.strength(),
        "unidentified": false,
        "disk": {"id": disk.id, "model": disk.model, "size_bytes": disk.size_bytes},
        "plan": plan_json(rec.as_ref()),
        "library": lo.is_some(),
    });
    if lo.is_some() {
        v["token"] = json!(tok.token);
        v["token_valid_secs"] = json!(TOKEN_SECS);
    }
    for (k, x) in known_json(rec.as_ref()).as_object().unwrap() {
        v[k] = x.clone();
    }
    let human = vec![
        format!(
            "{} ({}).",
            boardid::shown(board.key()),
            if rec.is_some() { "known" } else { "new" }
        ),
        match rec.as_ref().and_then(|r| r.best_stock()) {
            Some(s) => format!(
                "The factory system backup of {} is in the library.",
                &s.made_utc[..10.min(s.made_utc.len())]
            ),
            None => "No factory system backup is in the library yet.".to_string(),
        },
    ];
    ctx.out.result("identify", v, &human);
    Ok(())
}
