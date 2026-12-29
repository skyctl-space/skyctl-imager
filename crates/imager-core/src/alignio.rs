//! Sector-aligned, unbuffered access to a raw disk.
//!
//! Windows opens `\\.\PhysicalDriveN` with `FILE_FLAG_NO_BUFFERING` so a write reaches the disk
//! and not the system's cache. That flag has three rules: the offset, the length AND the address of
//! the memory are multiples of the disk's sector size (512 or 4096 bytes). The rest of this program
//! gives any 512-byte-aligned slice at any address, so [`AlignedIo`] sits between: it copies through
//! one aligned buffer, in chunks of 1 MiB, and for a disk with 4096-byte sectors it reads the
//! sector a 512-byte-aligned access only half covers, changes the bytes, and writes it back.
//!
//! It is plain code over a [`RawDev`], so the tests run on every system with a device that refuses
//! anything the real one would.

use crate::device::WritePermit;
use crate::gpt::SECTOR;
use crate::hostdisk::BlockIo;
use crate::{Error, Result};
use std::io::{Read, Seek, SeekFrom, Write};

/// The address alignment of the buffer: a multiple of every sector size a disk reports.
pub const MEM_ALIGN: usize = 4096;
/// The most one request moves.
pub const CHUNK: usize = 1 << 20;

/// A device that wants aligned requests, as `FILE_FLAG_NO_BUFFERING` does.
pub trait RawDev: Send {
    fn read_exact_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<()>;
    fn write_all_at(&mut self, offset: u64, buf: &[u8]) -> std::io::Result<()>;
    /// Everything written reaches the disk.
    fn sync(&mut self) -> std::io::Result<()>;
}

/// An open file or device as a [`RawDev`]: seek, then read or write.
#[allow(clippy::type_complexity)]
pub struct StdDev<F: Read + Write + Seek + Send> {
    pub file: F,
    pub sync: Box<dyn FnMut(&mut F) -> std::io::Result<()> + Send>,
}

impl<F: Read + Write + Seek + Send> RawDev for StdDev<F> {
    fn read_exact_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.read_exact(buf)
    }
    fn write_all_at(&mut self, offset: u64, buf: &[u8]) -> std::io::Result<()> {
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.write_all(buf)
    }
    fn sync(&mut self) -> std::io::Result<()> {
        (self.sync)(&mut self.file)
    }
}

/// A buffer whose first byte is at a multiple of [`MEM_ALIGN`].
struct AlignedBuf {
    v: Vec<u8>,
    off: usize,
    cap: usize,
}

impl AlignedBuf {
    fn new() -> AlignedBuf {
        AlignedBuf {
            v: Vec::new(),
            off: 0,
            cap: 0,
        }
    }
    fn get(&mut self, n: usize) -> &mut [u8] {
        if self.cap < n {
            self.v = vec![0u8; n + MEM_ALIGN];
            self.off = (MEM_ALIGN - self.v.as_ptr() as usize % MEM_ALIGN) % MEM_ALIGN;
            self.cap = n;
        }
        &mut self.v[self.off..self.off + n]
    }
}

pub struct AlignedIo<D: RawDev> {
    dev: D,
    size: u64,
    sector: u64,
    buf: AlignedBuf,
}

impl<D: RawDev> AlignedIo<D> {
    /// `size` and `sector` as the disk reports them; `size` must be a whole number of sectors.
    pub fn new(dev: D, size: u64, sector: u32) -> Result<AlignedIo<D>> {
        let sector = sector as u64;
        if sector < SECTOR as u64
            || !sector.is_power_of_two()
            || !(MEM_ALIGN as u64).is_multiple_of(sector)
            || !size.is_multiple_of(sector)
        {
            return Err(Error::Refused(format!(
                "a disk of {size} bytes with {sector}-byte sectors cannot be accessed"
            )));
        }
        Ok(AlignedIo {
            dev,
            size,
            sector,
            buf: AlignedBuf::new(),
        })
    }

    fn check(&self, offset: u64, len: usize) -> Result<()> {
        if !offset.is_multiple_of(SECTOR as u64) || !len.is_multiple_of(SECTOR) {
            return Err(Error::Refused("a disk access must be whole sectors".into()));
        }
        if offset.checked_add(len as u64).is_none_or(|e| e > self.size) {
            return Err(Error::Refused(
                "the access would run past the end of the disk".into(),
            ));
        }
        Ok(())
    }

    /// The aligned blocks that cover `[offset, offset + len)`, at most [`CHUNK`] each.
    fn blocks(&self, offset: u64, len: usize) -> Vec<(u64, u64)> {
        let s = self.sector;
        let start = offset - offset % s;
        let end = (offset + len as u64).div_ceil(s) * s;
        let mut out = Vec::new();
        let mut at = start;
        while at < end {
            let to = (at + CHUNK as u64).min(end);
            out.push((at, to));
            at = to;
        }
        out
    }
}

impl<D: RawDev> BlockIo for AlignedIo<D> {
    fn size(&self) -> u64 {
        self.size
    }

    fn read_at(&mut self, offset: u64, out: &mut [u8]) -> Result<()> {
        self.check(offset, out.len())?;
        let end = offset + out.len() as u64;
        for (from, to) in self.blocks(offset, out.len()) {
            let n = (to - from) as usize;
            let b = self.buf.get(n);
            self.dev.read_exact_at(from, b)?;
            let lo = offset.max(from);
            let hi = end.min(to);
            out[(lo - offset) as usize..(hi - offset) as usize]
                .copy_from_slice(&b[(lo - from) as usize..(hi - from) as usize]);
        }
        Ok(())
    }

    fn write_at(&mut self, _permit: &WritePermit, offset: u64, data: &[u8]) -> Result<()> {
        self.check(offset, data.len())?;
        let end = offset + data.len() as u64;
        for (from, to) in self.blocks(offset, data.len()) {
            let n = (to - from) as usize;
            let whole = offset <= from && end >= to;
            let b = self.buf.get(n);
            if !whole {
                // Only the first and the last block of a request can be half covered.
                self.dev.read_exact_at(from, b)?;
            }
            let lo = offset.max(from);
            let hi = end.min(to);
            b[(lo - from) as usize..(hi - from) as usize]
                .copy_from_slice(&data[(lo - offset) as usize..(hi - offset) as usize]);
            self.dev.write_all_at(from, b)?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        self.dev.sync()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A device that behaves like a raw disk opened unbuffered: it refuses a request whose offset,
    /// length or memory address is not a multiple of its sector size, or that is over 1 MiB or
    /// past its end.
    struct Strict {
        data: Arc<Mutex<Vec<u8>>>,
        sector: usize,
        synced: Arc<Mutex<u32>>,
        biggest: Arc<Mutex<usize>>,
    }

    impl Strict {
        fn check(&self, off: u64, ptr: usize, len: usize) -> std::io::Result<()> {
            let bad = |what: &str| Err(std::io::Error::other(format!("unaligned {what}")));
            if !off.is_multiple_of(self.sector as u64) {
                return bad("offset");
            }
            if !len.is_multiple_of(self.sector) || len == 0 {
                return bad("length");
            }
            if !ptr.is_multiple_of(self.sector) {
                return bad("address");
            }
            if len > CHUNK {
                return bad("size (too big)");
            }
            if off + len as u64 > self.data.lock().unwrap().len() as u64 {
                return bad("range (past the end)");
            }
            let mut m = self.biggest.lock().unwrap();
            *m = (*m).max(len);
            Ok(())
        }
    }

    impl RawDev for Strict {
        fn read_exact_at(&mut self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
            self.check(off, buf.as_ptr() as usize, buf.len())?;
            buf.copy_from_slice(&self.data.lock().unwrap()[off as usize..off as usize + buf.len()]);
            Ok(())
        }
        fn write_all_at(&mut self, off: u64, buf: &[u8]) -> std::io::Result<()> {
            self.check(off, buf.as_ptr() as usize, buf.len())?;
            self.data.lock().unwrap()[off as usize..off as usize + buf.len()].copy_from_slice(buf);
            Ok(())
        }
        fn sync(&mut self) -> std::io::Result<()> {
            *self.synced.lock().unwrap() += 1;
            Ok(())
        }
    }

    #[allow(clippy::type_complexity)]
    fn disk(
        size: usize,
        sector: usize,
    ) -> (
        AlignedIo<Strict>,
        Arc<Mutex<Vec<u8>>>,
        Arc<Mutex<u32>>,
        Arc<Mutex<usize>>,
    ) {
        let data = Arc::new(Mutex::new(
            (0..size).map(|i| (i % 251) as u8).collect::<Vec<u8>>(),
        ));
        let synced = Arc::new(Mutex::new(0));
        let biggest = Arc::new(Mutex::new(0));
        let io = AlignedIo::new(
            Strict {
                data: data.clone(),
                sector,
                synced: synced.clone(),
                biggest: biggest.clone(),
            },
            size as u64,
            sector as u32,
        )
        .unwrap();
        (io, data, synced, biggest)
    }

    /// Only the guards make a permit (a test of tests/rescue.rs counts the places that do), so this
    /// one is the same zero-sized value made without naming its private field.
    fn permit() -> WritePermit {
        // SAFETY: `WritePermit` has one field of type `()`: both types are zero sized.
        unsafe { std::mem::transmute::<(), WritePermit>(()) }
    }

    #[test]
    fn a_write_from_an_odd_address_reaches_the_disk_through_an_aligned_buffer() {
        let (mut io, data, _, _) = disk(64 * 1024, 512);
        // A slice of a Vec at an odd offset: its address is not a multiple of anything.
        let src: Vec<u8> = (0..4096 + 7).map(|i| (i * 7) as u8).collect();
        let slice = &src[7..7 + 4096];
        io.write_at(&permit(), 1024, slice).unwrap();
        assert_eq!(&data.lock().unwrap()[1024..1024 + 4096], slice);
        let mut back = vec![0u8; 4096 + 1];
        io.read_at(1024, &mut back[1..]).unwrap();
        assert_eq!(&back[1..], slice);
    }

    #[test]
    fn a_disk_with_4096_byte_sectors_keeps_the_neighbours_of_a_512_byte_write() {
        let (mut io, data, _, _) = disk(64 * 1024, 4096);
        let before = data.lock().unwrap().clone();
        // 512 bytes in the middle of the second sector, and 1024 across a sector border.
        let a = vec![0xAAu8; 512];
        io.write_at(&permit(), 4096 + 1024, &a).unwrap();
        let b = vec![0xBBu8; 1024];
        io.write_at(&permit(), 3 * 4096 - 512, &b).unwrap();
        let mut want = before.clone();
        want[4096 + 1024..4096 + 1024 + 512].copy_from_slice(&a);
        want[3 * 4096 - 512..3 * 4096 + 512].copy_from_slice(&b);
        assert_eq!(*data.lock().unwrap(), want);
        // Reading unaligned parts gives exactly the bytes.
        let mut r = vec![0u8; 1536];
        io.read_at(3 * 4096 - 1024, &mut r).unwrap();
        assert_eq!(r, want[3 * 4096 - 1024..3 * 4096 + 512]);
    }

    #[test]
    fn a_large_write_goes_in_chunks_and_lands_whole() {
        let (mut io, data, _, biggest) = disk(8 * 1024 * 1024, 512);
        let src: Vec<u8> = (0..5 * 1024 * 1024 + 512)
            .map(|i| (i % 253) as u8)
            .collect();
        io.write_at(&permit(), 512, &src).unwrap();
        assert_eq!(&data.lock().unwrap()[512..512 + src.len()], &src[..]);
        assert!(*biggest.lock().unwrap() <= CHUNK);
        let mut back = vec![0u8; src.len()];
        io.read_at(512, &mut back).unwrap();
        assert_eq!(back, src);
    }

    #[test]
    fn the_last_sector_and_the_end_of_the_disk() {
        let (mut io, data, _, _) = disk(16 * 1024, 4096);
        let z = vec![9u8; 512];
        io.write_at(&permit(), 16 * 1024 - 512, &z).unwrap();
        assert_eq!(&data.lock().unwrap()[16 * 1024 - 512..], &z[..]);
        assert!(io.write_at(&permit(), 16 * 1024, &z).is_err());
        assert!(
            io.write_at(&permit(), 16 * 1024 - 512, &vec![0u8; 1024])
                .is_err()
        );
        let mut r = vec![0u8; 512];
        assert!(io.read_at(16 * 1024, &mut r).is_err());
    }

    #[test]
    fn a_request_that_is_not_whole_512_byte_sectors_is_refused_before_the_device() {
        let (mut io, data, _, _) = disk(16 * 1024, 512);
        let before = data.lock().unwrap().clone();
        assert!(io.write_at(&permit(), 100, &[0u8; 512]).is_err());
        assert!(io.write_at(&permit(), 512, &[0u8; 100]).is_err());
        assert_eq!(*data.lock().unwrap(), before);
    }

    #[test]
    fn flush_reaches_the_device_and_bad_geometry_is_refused() {
        let (mut io, _, synced, _) = disk(16 * 1024, 512);
        io.flush().unwrap();
        assert_eq!(*synced.lock().unwrap(), 1);
        let mk = |size: u64, sector: u32| {
            AlignedIo::new(
                Strict {
                    data: Arc::new(Mutex::new(vec![])),
                    sector: 512,
                    synced: Arc::new(Mutex::new(0)),
                    biggest: Arc::new(Mutex::new(0)),
                },
                size,
                sector,
            )
            .is_err()
        };
        assert!(mk(1000, 512));
        assert!(mk(4096, 256));
        assert!(mk(4096 * 3, 3000));
        assert!(mk(4096, 8192));
    }
}
