//! A minimal read-only ext2/3/4 reader: look a path up (following symbolic links) and read a
//! regular file. Written from the on-disk format of the Linux kernel's `ext4` documentation; no
//! code from any other project. It exists so SkyCtl Imager can take one file (a firmware blob)
//! out of the user's own backup without a file-system driver, and writes nothing.
//!
//! Read: the superblock, group descriptors (32 and 64 byte), inodes, extent trees and the old
//! block map, linear directory blocks (hashed directories read the same way: their index blocks
//! look like empty entries), fast and long symbolic links. Not read: inline data, `meta_bg`
//! layouts, encryption; checksums are not checked (the backup's own SHA-256 is).

use crate::image::ReadAt;
use crate::{Error, Result};

const MAGIC: u16 = 0xEF53;
const ROOT: u32 = 2;
const INCOMPAT_COMPRESSION: u32 = 0x1;
const INCOMPAT_META_BG: u32 = 0x10;
const INCOMPAT_EXTENTS: u32 = 0x40;
const INCOMPAT_64BIT: u32 = 0x80;
const INCOMPAT_INLINE_DATA: u32 = 0x8000;
const FL_EXTENTS: u32 = 0x80000;
const FL_INLINE: u32 = 0x1000_0000;
const MAX_DIR: u64 = 64 << 20;

fn bad(m: impl std::fmt::Display) -> Error {
    Error::ImageBad(format!("ext4: {m}"))
}

fn u16le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// True when a partition's bytes at 1024 carry the ext superblock magic. `sb` is `[1024..2048)`.
pub fn sniff(sb: &[u8]) -> bool {
    sb.len() >= 1024 && u16le(sb, 56) == MAGIC
}

#[derive(Debug, Clone)]
pub struct Inode {
    pub number: u32,
    pub mode: u16,
    pub size: u64,
    flags: u32,
    /// `i_blocks`: 512-byte units of data blocks; 0 for a fast symbolic link.
    blocks: u32,
    block: [u8; 60],
}

impl Inode {
    pub fn is_dir(&self) -> bool {
        self.mode & 0xF000 == 0x4000
    }
    pub fn is_file(&self) -> bool {
        self.mode & 0xF000 == 0x8000
    }
    fn is_symlink(&self) -> bool {
        self.mode & 0xF000 == 0xA000
    }
}

pub struct Ext4 {
    base: u64,
    block_size: u64,
    inodes_per_group: u64,
    inode_size: u64,
    desc_size: u64,
    first_data_block: u64,
    incompat: u32,
    label: String,
    groups: u64,
}

impl Ext4 {
    pub fn open(r: &mut dyn ReadAt, base: u64) -> Result<Ext4> {
        let mut sb = [0u8; 1024];
        r.read_at(base + 1024, &mut sb)?;
        if !sniff(&sb) {
            return Err(bad("no superblock"));
        }
        let log = u32le(&sb, 24);
        if log > 6 {
            return Err(bad("implausible block size"));
        }
        let block_size = 1024u64 << log;
        let incompat = u32le(&sb, 96);
        if incompat & (INCOMPAT_INLINE_DATA | INCOMPAT_META_BG | INCOMPAT_COMPRESSION) != 0 {
            return Err(Error::Unsupported("this ext4 volume uses inline data, meta_bg or compression, which the reader does not handle".into()));
        }
        let rev = u32le(&sb, 76);
        let inode_size = if rev >= 1 { u16le(&sb, 88) as u64 } else { 128 };
        let desc_size = if incompat & INCOMPAT_64BIT != 0 {
            u16le(&sb, 254) as u64
        } else {
            32
        };
        let blocks = u32le(&sb, 4) as u64
            | if incompat & INCOMPAT_64BIT != 0 {
                (u32le(&sb, 0x150) as u64) << 32
            } else {
                0
            };
        let bpg = u32le(&sb, 32) as u64;
        let ipg = u32le(&sb, 40) as u64;
        if inode_size < 128 || inode_size > block_size || desc_size < 32 || bpg == 0 || ipg == 0 {
            return Err(bad("implausible geometry"));
        }
        let first_data_block = u32le(&sb, 20) as u64;
        let groups = blocks.saturating_sub(first_data_block).div_ceil(bpg);
        let label = String::from_utf8_lossy(&sb[120..136])
            .trim_end_matches('\0')
            .to_string();
        Ok(Ext4 {
            base,
            block_size,
            inodes_per_group: ipg,
            inode_size,
            desc_size,
            first_data_block,
            incompat,
            label,
            groups,
        })
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    /// `ext4` when the volume uses extents, `ext2/3` otherwise.
    pub fn kind(&self) -> &'static str {
        if self.incompat & INCOMPAT_EXTENTS != 0 {
            "ext4"
        } else {
            "ext2/3"
        }
    }

    fn block(&self, r: &mut dyn ReadAt, n: u64) -> Result<Vec<u8>> {
        let mut v = vec![0u8; self.block_size as usize];
        r.read_at(self.base + n * self.block_size, &mut v)?;
        Ok(v)
    }

    pub fn inode(&self, r: &mut dyn ReadAt, n: u32) -> Result<Inode> {
        if n == 0 {
            return Err(bad("inode 0"));
        }
        let g = (n as u64 - 1) / self.inodes_per_group;
        let idx = (n as u64 - 1) % self.inodes_per_group;
        if g >= self.groups {
            return Err(bad("inode outside the volume"));
        }
        let mut d = vec![0u8; self.desc_size as usize];
        r.read_at(
            self.base + (self.first_data_block + 1) * self.block_size + g * self.desc_size,
            &mut d,
        )?;
        let mut table = u32le(&d, 8) as u64;
        if self.desc_size >= 64 {
            table |= (u32le(&d, 0x28) as u64) << 32;
        }
        let mut raw = vec![0u8; 128];
        r.read_at(
            self.base + table * self.block_size + idx * self.inode_size,
            &mut raw,
        )?;
        let mut block = [0u8; 60];
        block.copy_from_slice(&raw[40..100]);
        let mode = u16le(&raw, 0);
        let size = u32le(&raw, 4) as u64
            | if mode & 0xF000 == 0x8000 {
                (u32le(&raw, 108) as u64) << 32
            } else {
                0
            };
        let flags = u32le(&raw, 32);
        if flags & FL_INLINE != 0 {
            return Err(Error::Unsupported("an ext4 inode with inline data".into()));
        }
        Ok(Inode {
            number: n,
            mode,
            size,
            flags,
            blocks: u32le(&raw, 28),
            block,
        })
    }

    /// The physical block of logical block `lblk`, or `None` for a hole.
    fn map(&self, r: &mut dyn ReadAt, ino: &Inode, lblk: u64) -> Result<Option<u64>> {
        if ino.flags & FL_EXTENTS != 0 {
            let mut node = ino.block.to_vec();
            for _ in 0..6 {
                if u16le(&node, 0) != 0xF30A {
                    return Err(bad("bad extent header"));
                }
                let n = u16le(&node, 2) as usize;
                let depth = u16le(&node, 6);
                if 12 + n * 12 > node.len() {
                    return Err(bad("extent node overflows"));
                }
                if depth == 0 {
                    for i in 0..n {
                        let e = &node[12 + i * 12..24 + i * 12];
                        let first = u32le(e, 0) as u64;
                        let mut len = u16le(e, 4) as u64;
                        let uninit = len > 32768;
                        if uninit {
                            len -= 32768;
                        }
                        if lblk >= first && lblk < first + len {
                            if uninit {
                                return Ok(None);
                            }
                            let start = u32le(e, 8) as u64 | (u16le(e, 6) as u64) << 32;
                            return Ok(Some(start + (lblk - first)));
                        }
                    }
                    return Ok(None);
                }
                let mut next = None;
                for i in 0..n {
                    let e = &node[12 + i * 12..24 + i * 12];
                    if u32le(e, 0) as u64 <= lblk {
                        next = Some(u32le(e, 4) as u64 | (u16le(e, 8) as u64) << 32);
                    }
                }
                match next {
                    Some(b) => node = self.block(r, b)?,
                    None => return Ok(None),
                }
            }
            return Err(bad("extent tree too deep"));
        }
        // The old block map.
        let per = self.block_size / 4;
        let slot = |b: &[u8], i: u64| u32le(b, (i * 4) as usize) as u64;
        let nz = |b: u64| if b == 0 { None } else { Some(b) };
        if lblk < 12 {
            return Ok(nz(slot(&ino.block, lblk)));
        }
        let mut l = lblk - 12;
        let (mut cur, levels) = if l < per {
            (slot(&ino.block, 12), 1)
        } else if l - per < per * per {
            l -= per;
            (slot(&ino.block, 13), 2)
        } else if l - per - per * per < per * per * per {
            l -= per + per * per;
            (slot(&ino.block, 14), 3)
        } else {
            return Ok(None);
        };
        for lv in (0..levels).rev() {
            if cur == 0 {
                return Ok(None);
            }
            let b = self.block(r, cur)?;
            let div = per.pow(lv);
            cur = slot(&b, (l / div) % per);
            l %= div.max(1);
        }
        Ok(nz(cur))
    }

    /// Reads at most `max` bytes of a file or directory's data; a larger one is an error.
    pub fn read_data(&self, r: &mut dyn ReadAt, ino: &Inode, max: u64) -> Result<Vec<u8>> {
        if ino.size > max {
            return Err(bad(format!(
                "a file of {} bytes is larger than the {max} allowed",
                ino.size
            )));
        }
        let mut out = Vec::with_capacity(ino.size as usize);
        let blocks = ino.size.div_ceil(self.block_size);
        for l in 0..blocks {
            match self.map(r, ino, l)? {
                Some(p) => out.extend_from_slice(&self.block(r, p)?),
                None => out.resize(out.len() + self.block_size as usize, 0),
            }
        }
        out.truncate(ino.size as usize);
        Ok(out)
    }

    fn find_in_dir(&self, r: &mut dyn ReadAt, dir: &Inode, name: &str) -> Result<Option<u32>> {
        let data = self.read_data(r, dir, MAX_DIR)?;
        for blk in data.chunks(self.block_size as usize) {
            let mut o = 0usize;
            while o + 8 <= blk.len() {
                let ino = u32le(blk, o);
                let rec = u16le(blk, o + 4) as usize;
                let nl = blk[o + 6] as usize;
                if rec < 8 || !rec.is_multiple_of(4) || o + rec > blk.len() || 8 + nl > rec {
                    break;
                }
                if ino != 0 && &blk[o + 8..o + 8 + nl] == name.as_bytes() {
                    return Ok(Some(ino));
                }
                o += rec;
            }
        }
        Ok(None)
    }

    fn link_target(&self, r: &mut dyn ReadAt, ino: &Inode) -> Result<String> {
        // A fast link keeps its target in the inode: it has no data blocks.
        let raw = if ino.size < 60 && ino.blocks == 0 {
            ino.block[..ino.size as usize].to_vec()
        } else {
            self.read_data(r, ino, 4096)?
        };
        Ok(String::from_utf8_lossy(&raw).into_owned())
    }

    /// Looks a path up from the root, following symbolic links (at most 16). `None`: not there.
    pub fn lookup(&self, r: &mut dyn ReadAt, path: &str) -> Result<Option<Inode>> {
        let mut todo: Vec<String> = path
            .split('/')
            .filter(|s| !s.is_empty())
            .rev()
            .map(|s| s.to_string())
            .collect();
        let mut cur = self.inode(r, ROOT)?;
        let mut follows = 0;
        let mut trail: Vec<Inode> = Vec::new();
        while let Some(part) = todo.pop() {
            if part == "." {
                continue;
            }
            if part == ".." {
                cur = trail.pop().unwrap_or(cur);
                continue;
            }
            if !cur.is_dir() {
                return Ok(None);
            }
            let Some(n) = self.find_in_dir(r, &cur, &part)? else {
                return Ok(None);
            };
            let next = self.inode(r, n)?;
            if next.is_symlink() {
                follows += 1;
                if follows > 16 {
                    return Err(bad("too many symbolic links"));
                }
                let t = self.link_target(r, &next)?;
                if t.starts_with('/') {
                    cur = self.inode(r, ROOT)?;
                    trail.clear();
                }
                for p in t.split('/').filter(|s| !s.is_empty()).rev() {
                    todo.push(p.to_string());
                }
                continue;
            }
            trail.push(std::mem::replace(&mut cur, next));
        }
        Ok(Some(cur))
    }
}
