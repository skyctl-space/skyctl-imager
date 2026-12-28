//! Reads a disk image's partition table, MBR (with its chain of extended boot records) or GPT,
//! from any [`ReadAt`]. Read-only. A table that is not there or not sane is an
//! [`Error::Gpt`]; the caller turns that into a failed check.

use crate::gpt::{Gpt, SECTOR};
use crate::image::ReadAt;
use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// 1 to 4 for the MBR's primary slots, 5 and up for logical partitions; GPT: the slot, from 1.
    pub number: u32,
    /// `0x0c` for an MBR type byte, `gpt` for a GPT entry.
    pub kind: String,
    pub first_lba: u64,
    pub sectors: u64,
    /// An MBR extended partition: it holds the logical ones and has no content of its own.
    pub container: bool,
    pub logical: bool,
}

impl Part {
    pub fn end_lba(&self) -> u64 {
        self.first_lba + self.sectors
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableKind {
    Mbr,
    Gpt,
}

impl TableKind {
    pub fn name(self) -> &'static str {
        match self {
            TableKind::Mbr => "mbr",
            TableKind::Gpt => "gpt",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Table {
    pub kind: TableKind,
    pub parts: Vec<Part>,
}

fn u32le(b: &[u8], o: usize) -> u64 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as u64
}

fn is_extended(t: u8) -> bool {
    matches!(t, 0x05 | 0x0f | 0x85)
}

pub fn read(r: &mut dyn ReadAt) -> Result<Table> {
    let mut s0 = [0u8; SECTOR];
    r.read_at(0, &mut s0)?;
    if s0[510] != 0x55 || s0[511] != 0xAA {
        return Err(Error::Gpt(
            "no partition table: sector 0 has no 0x55AA signature".into(),
        ));
    }
    let entries: Vec<(u32, u8, u64, u64)> = (0..4)
        .map(|i| {
            let e = &s0[446 + i * 16..462 + i * 16];
            (i as u32 + 1, e[4], u32le(e, 8), u32le(e, 12))
        })
        .filter(|e| e.1 != 0 && e.3 != 0)
        .collect();
    if entries.iter().any(|e| e.1 == 0xEE) {
        let gpt = Gpt::read(&mut |lba, buf| r.read_at(lba * SECTOR as u64, buf))?;
        let parts = gpt
            .partitions
            .iter()
            .enumerate()
            .map(|(i, p)| Part {
                number: i as u32 + 1,
                kind: "gpt".into(),
                first_lba: p.first_lba,
                sectors: p.sectors(),
                container: false,
                logical: false,
            })
            .collect();
        return Ok(Table {
            kind: TableKind::Gpt,
            parts,
        });
    }
    if entries.is_empty() {
        return Err(Error::Gpt("the partition table is empty".into()));
    }
    let mut parts = Vec::new();
    let mut next_logical = 5u32;
    for (n, t, first, sectors) in entries {
        let ext = is_extended(t);
        parts.push(Part {
            number: n,
            kind: format!("0x{t:02x}"),
            first_lba: first,
            sectors,
            container: ext,
            logical: false,
        });
        if ext {
            let mut ebr = first;
            for _ in 0..64 {
                let mut s = [0u8; SECTOR];
                if ebr
                    .checked_add(1)
                    .is_none_or(|e| e * SECTOR as u64 > r.size())
                {
                    return Err(Error::Gpt(format!(
                        "an extended boot record at sector {ebr} lies outside the disk"
                    )));
                }
                r.read_at(ebr * SECTOR as u64, &mut s)?;
                if s[510] != 0x55 || s[511] != 0xAA {
                    return Err(Error::Gpt(format!(
                        "the extended boot record at sector {ebr} has no signature"
                    )));
                }
                let (e0, e1) = (&s[446..462], &s[462..478]);
                if e0[4] != 0 && u32le(e0, 12) != 0 {
                    parts.push(Part {
                        number: next_logical,
                        kind: format!("0x{:02x}", e0[4]),
                        first_lba: ebr + u32le(e0, 8),
                        sectors: u32le(e0, 12),
                        container: false,
                        logical: true,
                    });
                    next_logical += 1;
                }
                if is_extended(e1[4]) && u32le(e1, 8) != 0 {
                    ebr = first + u32le(e1, 8);
                } else {
                    break;
                }
            }
        }
    }
    Ok(Table {
        kind: TableKind::Mbr,
        parts,
    })
}
