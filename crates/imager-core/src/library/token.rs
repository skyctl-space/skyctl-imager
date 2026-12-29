//! The `--identified` token: `identify` leaves the CM4's gadget running and writes a short record
//! in the state folder; `flash` and `restore` accept that disk as "fresh after the rpiboot step"
//! only if all of it still matches and it is under 30 minutes old (docs/design/library.md 4.3).

use crate::boardid::BoardId;
use crate::hostdisk::DiskInfo;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const TOKEN_SECS: i64 = 30 * 60;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Token {
    pub token: String,
    pub box_id: String,
    pub board: BoardId,
    /// The keys of the disks seen before the rpiboot step.
    pub baseline: Vec<String>,
    /// The gadget disk `identify` saw.
    pub disk: DiskInfo,
    pub made_unix: i64,
}

fn dir(state: &Path) -> PathBuf {
    state.join("identified")
}

fn ok_name(t: &str) -> bool {
    !t.is_empty() && t.len() <= 64 && t.chars().all(|c| c.is_ascii_hexdigit())
}

impl Token {
    pub fn new(box_id: &str, board: BoardId, baseline: Vec<String>, disk: DiskInfo) -> Token {
        use sha2::{Digest, Sha256};
        let now = crate::util::now_unix();
        let t = hex::encode(Sha256::digest(
            format!("{now}{}{}{}", std::process::id(), board.key(), disk.key()).as_bytes(),
        ));
        Token {
            token: t[..24].to_string(),
            box_id: box_id.into(),
            board,
            baseline,
            disk,
            made_unix: now,
        }
    }

    pub fn save(&self, state: &Path) -> Result<()> {
        std::fs::create_dir_all(dir(state))?;
        // Older ones are of no use any more.
        if let Ok(rd) = std::fs::read_dir(dir(state)) {
            for e in rd.flatten() {
                if let Ok(raw) = std::fs::read(e.path())
                    && serde_json::from_slice::<Token>(&raw)
                        .map(|t| crate::util::now_unix() - t.made_unix > TOKEN_SECS)
                        .unwrap_or(true)
                {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        std::fs::write(
            dir(state).join(format!("{}.json", self.token)),
            serde_json::to_vec_pretty(self).unwrap(),
        )?;
        Ok(())
    }

    /// Loads a token and checks its age.
    pub fn load(state: &Path, token: &str) -> Result<Token> {
        if !ok_name(token) {
            return Err(Error::BoardChanged("that is not an identify token".into()));
        }
        let raw = std::fs::read(dir(state).join(format!("{token}.json"))).map_err(|_| {
            Error::BoardChanged(
                "the identify token is unknown or has expired. Connect the box again.".into(),
            )
        })?;
        let t: Token = serde_json::from_slice(&raw).map_err(|_| {
            Error::BoardChanged("the identify token is damaged. Connect the box again.".into())
        })?;
        let age = crate::util::now_unix() - t.made_unix;
        if !(-60..=TOKEN_SECS).contains(&age) {
            return Err(Error::BoardChanged(format!(
                "the identify token is {} minutes old (the limit is 30). Connect the box again.",
                age / 60
            )));
        }
        Ok(t)
    }

    /// The gadget disk must still be the one `identify` saw (same id, size, model, serial).
    pub fn check_disk(&self, now: &[DiskInfo]) -> Result<()> {
        match now.iter().find(|d| d.id == self.disk.id) {
            Some(d) if d.key() == self.disk.key() => Ok(()),
            _ => Err(Error::BoardChanged(
                "the box's disk is not the one that was identified (it went away or changed). Connect the box again.".into(),
            )),
        }
    }
}
