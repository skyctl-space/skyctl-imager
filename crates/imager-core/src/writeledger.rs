//! The record of what THIS tool wrote to a unit's disk, kept in the person's state folder.
//!
//! A CM4 flash needs a backup "of this unit as it is now": the identity of the disk (what it
//! reports plus its first two sectors) must be the backup's. Our own write changes those two
//! sectors, so after a write that completed or partly completed, the same stock backup would be
//! refused as "another unit". Before the first write the tool therefore records "this run wrote
//! a disk whose identity becomes X over the stock backup whose identity is B". A later flash
//! (or restore) on a disk whose identity is exactly X accepts B as the proof for that unit.
//! Nothing else is loosened: another unit has another identity (size, model, serial, sectors).

use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const LEDGER_FILE: &str = "disk-writes.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WriteRecord {
    pub box_id: String,
    /// The identity of the stock backup the write was made over.
    pub backup_identity: String,
    /// The identity the disk has once our first sectors are on it.
    pub written_identity: String,
    pub disk_id: String,
    pub utc: String,
    pub tool_version: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    records: Vec<WriteRecord>,
}

/// The ledger in a state folder.
#[derive(Debug, Clone)]
pub struct WriteLedger {
    dir: PathBuf,
}

impl WriteLedger {
    pub fn in_dir(dir: &Path) -> WriteLedger {
        WriteLedger { dir: dir.into() }
    }

    fn path(&self) -> PathBuf {
        self.dir.join(LEDGER_FILE)
    }

    fn load(&self) -> Result<File> {
        match std::fs::read(self.path()) {
            Ok(raw) => serde_json::from_slice(&raw).map_err(|e| {
                Error::Unreadable(format!("{} is not valid: {e}", self.path().display()))
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(File::default()),
            Err(e) => Err(Error::Io(e)),
        }
    }

    /// Adds the record (once), and makes sure it is on the disk before the caller writes.
    pub fn record(&self, r: WriteRecord) -> Result<()> {
        let mut f = self.load()?;
        if f.records.iter().any(|x| {
            x.box_id == r.box_id
                && x.backup_identity == r.backup_identity
                && x.written_identity == r.written_identity
        }) {
            return Ok(());
        }
        f.records.push(r);
        std::fs::create_dir_all(&self.dir)?;
        let tmp = self
            .dir
            .join(format!("{LEDGER_FILE}.{}.tmp", std::process::id()));
        {
            let mut t = std::fs::File::create(&tmp)?;
            std::io::Write::write_all(&mut t, &serde_json::to_vec_pretty(&f).unwrap())?;
            t.sync_all()?;
        }
        std::fs::rename(&tmp, self.path())?;
        Ok(())
    }

    /// The record that says: a disk with identity `current` was written by this tool over the
    /// backup whose identity is `backup_identity`.
    pub fn covers(
        &self,
        box_id: &str,
        backup_identity: &str,
        current: &str,
    ) -> Option<WriteRecord> {
        self.load().ok()?.records.into_iter().find(|x| {
            x.box_id == box_id
                && x.backup_identity == backup_identity
                && x.written_identity == current
        })
    }
}

impl WriteLedger {
    /// Whether the records chain from the backup whose identity is `backup_identity` to a disk
    /// whose identity is `current`: each record says "written X over the backup whose identity is
    /// B", and a later record may name X as the identity of the disk it was written over (a
    /// backup made when the disk was X has identity X). Used to bind an old backup to the unit
    /// that has been written since, through the ledger's own records.
    pub fn chain_reaches(&self, box_id: &str, backup_identity: &str, current: &str) -> bool {
        let Ok(f) = self.load() else {
            return false;
        };
        let mut seen = vec![backup_identity.to_string()];
        let mut i = 0;
        while i < seen.len() {
            let from = seen[i].clone();
            i += 1;
            for r in f
                .records
                .iter()
                .filter(|r| r.box_id == box_id && r.backup_identity == from)
            {
                if r.written_identity == current {
                    return true;
                }
                if !seen.contains(&r.written_identity) {
                    seen.push(r.written_identity.clone());
                }
            }
        }
        false
    }
}
