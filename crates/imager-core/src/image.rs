//! Reading bytes at an offset from a disk image: a plain file, a zstd-compressed file (a
//! backup), or memory. Read-only; nothing here can write.
//!
//! A zstd stream cannot seek. [`ZstdImage`] decompresses forward, discards what lies before the
//! wanted offset, and starts again from the beginning when asked for an earlier one. Wrap it in
//! [`Cached`] so the file systems' repeated reads of the same metadata blocks do not restart it.

use crate::{Error, Result};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub trait ReadAt {
    /// The image's size in bytes.
    fn size(&self) -> u64;
    /// Fills `buf` from `off`. Reading past the end is an error.
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> Result<()>;
}

fn past_end(off: u64, n: usize, size: u64) -> Error {
    Error::ImageBad(format!(
        "read of {n} bytes at {off} is past the end of the image ({size} bytes)"
    ))
}

/// An image held in memory (the tests).
pub struct MemImage<'a>(pub &'a [u8]);

impl ReadAt for MemImage<'_> {
    fn size(&self) -> u64 {
        self.0.len() as u64
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> Result<()> {
        let end = off
            .checked_add(buf.len() as u64)
            .filter(|e| *e <= self.0.len() as u64)
            .ok_or_else(|| past_end(off, buf.len(), self.size()))?;
        buf.copy_from_slice(&self.0[off as usize..end as usize]);
        Ok(())
    }
}

pub struct FileImage {
    f: std::fs::File,
    size: u64,
}

impl FileImage {
    pub fn open(path: &Path) -> Result<FileImage> {
        let f = std::fs::File::open(path)?;
        let size = f.metadata()?.len();
        Ok(FileImage { f, size })
    }
}

impl ReadAt for FileImage {
    fn size(&self) -> u64 {
        self.size
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> Result<()> {
        if off
            .checked_add(buf.len() as u64)
            .is_none_or(|e| e > self.size)
        {
            return Err(past_end(off, buf.len(), self.size));
        }
        self.f.seek(SeekFrom::Start(off))?;
        self.f.read_exact(buf)?;
        Ok(())
    }
}

type Dec = zstd::stream::read::Decoder<'static, std::io::BufReader<std::fs::File>>;

/// A `.zst` image of known uncompressed size.
pub struct ZstdImage {
    path: PathBuf,
    size: u64,
    dec: Option<Dec>,
    pos: u64,
}

impl ZstdImage {
    pub fn open(path: &Path, uncompressed_size: u64) -> Result<ZstdImage> {
        std::fs::File::open(path)?;
        Ok(ZstdImage {
            path: path.to_path_buf(),
            size: uncompressed_size,
            dec: None,
            pos: 0,
        })
    }
}

impl ReadAt for ZstdImage {
    fn size(&self) -> u64 {
        self.size
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> Result<()> {
        if off
            .checked_add(buf.len() as u64)
            .is_none_or(|e| e > self.size)
        {
            return Err(past_end(off, buf.len(), self.size));
        }
        if self.dec.is_none() || off < self.pos {
            self.dec = Some(zstd::stream::read::Decoder::new(std::fs::File::open(
                &self.path,
            )?)?);
            self.pos = 0;
        }
        let dec = self.dec.as_mut().unwrap();
        let ended = |e: std::io::Error| Error::ImageBad(format!("{}: {e}", self.path.display()));
        let mut skip = off - self.pos;
        let mut scratch = vec![0u8; (1 << 20).min(skip.max(1) as usize)];
        while skip > 0 {
            let n = (skip as usize).min(scratch.len());
            dec.read_exact(&mut scratch[..n]).map_err(ended)?;
            skip -= n as u64;
        }
        dec.read_exact(buf).map_err(ended)?;
        self.pos = off + buf.len() as u64;
        Ok(())
    }
}

const BLOCK: u64 = 4096;
const MAX_BLOCKS: usize = 16384;

/// Remembers the 4 KiB blocks it has read.
pub struct Cached<R: ReadAt> {
    inner: R,
    blocks: HashMap<u64, Vec<u8>>,
}

impl<R: ReadAt> Cached<R> {
    pub fn new(inner: R) -> Cached<R> {
        Cached {
            inner,
            blocks: HashMap::new(),
        }
    }
}

impl<R: ReadAt> ReadAt for Cached<R> {
    fn size(&self) -> u64 {
        self.inner.size()
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> Result<()> {
        let size = self.inner.size();
        if off.checked_add(buf.len() as u64).is_none_or(|e| e > size) {
            return Err(past_end(off, buf.len(), size));
        }
        let mut done = 0usize;
        while done < buf.len() {
            let at = off + done as u64;
            let b = at / BLOCK;
            if !self.blocks.contains_key(&b) {
                let start = b * BLOCK;
                let mut v = vec![0u8; (size - start).min(BLOCK) as usize];
                self.inner.read_at(start, &mut v)?;
                if self.blocks.len() >= MAX_BLOCKS {
                    self.blocks.clear();
                }
                self.blocks.insert(b, v);
            }
            let blk = &self.blocks[&b];
            let from = (at - b * BLOCK) as usize;
            let n = (blk.len() - from).min(buf.len() - done);
            buf[done..done + n].copy_from_slice(&blk[from..from + n]);
            done += n;
        }
        Ok(())
    }
}
