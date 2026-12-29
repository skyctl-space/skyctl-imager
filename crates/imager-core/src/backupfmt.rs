//! Backup format 2 (docs/design/library.md 4.4): one sequential read of the disk, written as one
//! zstd file per partition plus one for everything that is not inside a partition.
//!
//! - `p0-head.bin.zst`: the bytes outside every partition (the MBR, the gaps, an extended
//!   partition's own records, the space after the last one), concatenated in disk order; the
//!   record lists the extents.
//! - `p<N>-<label>.img.zst`: partition N, numbered as the table numbers it.
//!
//! The record keeps the SHA-256 of the whole disk, so a restore is still bit for bit the disk that
//! was read. Each part has its own raw SHA-256 (of the uncompressed content): that is the key the
//! library's hard links use. Format 1 (one `backup.img.zst`) stays readable.
//!
//! A part's raw bytes that are not in any file (an import of partitions only) are not on the
//! backup: `covers` is `"partitions"` and a read there fails with a message.

use crate::backupcheck;
use crate::gpt::{Gpt, SECTOR};
use crate::image::{ReadAt, ZstdImage};
use crate::parttab::{self, TableKind};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const HEAD_FILE: &str = "p0-head.bin.zst";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct Extent {
    pub start: u64,
    pub len: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PartRecord {
    pub file: String,
    /// `head` or `part`.
    pub kind: String,
    /// 0 for the head, else the table's number.
    pub number: u32,
    pub label: String,
    pub fs: String,
    pub start_lba: u64,
    pub sectors: u64,
    /// The head's extents (byte ranges of the disk, in disk order); empty for a partition.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extents: Vec<Extent>,
    pub raw_size: u64,
    /// SHA-256 of the uncompressed content: the key of the library's hard links.
    pub raw_sha256: String,
    /// The compressed file.
    pub size: u64,
    pub sha256: String,
}

impl PartRecord {
    pub fn is_head(&self) -> bool {
        self.kind == "head"
    }
}

#[derive(Debug, Clone)]
struct Spec {
    head: bool,
    number: u32,
    label: String,
    fs: String,
    start_lba: u64,
    sectors: u64,
    extents: Vec<Extent>,
}

#[derive(Debug, Clone, Copy)]
struct Seg {
    end: u64,
    spec: usize,
}

/// How a disk is cut into files. Spec 0 is always the head.
#[derive(Debug, Clone)]
pub struct Plan {
    specs: Vec<Spec>,
    segs: Vec<Seg>,
    size: u64,
}

fn clean_label(s: &str) -> String {
    let v: String = s
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(16)
        .collect();
    if v.is_empty() { "part".into() } else { v }
}

impl Plan {
    /// Everything in the head: used when the table is missing or not sane.
    pub fn whole_head(size: u64) -> Plan {
        Plan {
            specs: vec![Spec {
                head: true,
                number: 0,
                label: "head".into(),
                fs: String::new(),
                start_lba: 0,
                sectors: 0,
                extents: vec![Extent {
                    start: 0,
                    len: size,
                }],
            }],
            segs: vec![Seg { end: size, spec: 0 }],
            size,
        }
    }

    /// Reads the partition table of `r` and cuts the disk along it. A table that is missing,
    /// overlaps itself or leaves the disk is not an error: the whole disk goes into the head.
    pub fn of_disk(r: &mut dyn ReadAt) -> Plan {
        let size = r.size();
        let Ok(table) = parttab::read(r) else {
            return Plan::whole_head(size);
        };
        let names: Vec<String> = if table.kind == TableKind::Gpt {
            Gpt::read(&mut |lba, buf| r.read_at(lba * SECTOR as u64, buf))
                .map(|g| g.partitions.iter().map(|p| p.name.clone()).collect())
                .unwrap_or_default()
        } else {
            vec![]
        };
        let mut parts: Vec<_> = table
            .parts
            .iter()
            .filter(|p| !p.container && p.sectors > 0)
            .cloned()
            .collect();
        parts.sort_by_key(|p| p.first_lba);
        let ok = parts
            .iter()
            .all(|p| p.end_lba().saturating_mul(SECTOR as u64) <= size)
            && parts.windows(2).all(|w| w[1].first_lba >= w[0].end_lba());
        if !ok || parts.is_empty() {
            return Plan::whole_head(size);
        }
        let mut specs = vec![Spec {
            head: true,
            number: 0,
            label: "head".into(),
            fs: String::new(),
            start_lba: 0,
            sectors: 0,
            extents: vec![],
        }];
        let mut segs: Vec<Seg> = vec![];
        let mut at = 0u64;
        let push_head = |segs: &mut Vec<Seg>, specs: &mut Vec<Spec>, from: u64, to: u64| {
            if to > from {
                specs[0].extents.push(Extent {
                    start: from,
                    len: to - from,
                });
                segs.push(Seg { end: to, spec: 0 });
            }
        };
        for p in &parts {
            let s = p.first_lba * SECTOR as u64;
            let e = p.end_lba() * SECTOR as u64;
            push_head(&mut segs, &mut specs, at, s);
            let mut first = vec![0u8; ((e - s).min(4096)) as usize];
            let (fs, fslabel) = match r.read_at(s, &mut first) {
                Ok(()) => backupcheck::sniff(&first),
                Err(_) => ("unknown", String::new()),
            };
            let name = names
                .get(p.number as usize - 1)
                .cloned()
                .unwrap_or_default();
            let label = if !name.is_empty() {
                name
            } else if !fslabel.trim().is_empty() {
                fslabel
            } else {
                fs.to_string()
            };
            specs.push(Spec {
                head: false,
                number: p.number,
                label: clean_label(&label),
                fs: fs.into(),
                start_lba: p.first_lba,
                sectors: p.sectors,
                extents: vec![],
            });
            segs.push(Seg {
                end: e,
                spec: specs.len() - 1,
            });
            at = e;
        }
        push_head(&mut segs, &mut specs, at, size);
        Plan { specs, segs, size }
    }

    pub fn file_of(spec_head: bool, number: u32, label: &str) -> String {
        if spec_head {
            HEAD_FILE.into()
        } else {
            format!("p{number}-{label}.img.zst")
        }
    }

    fn file_name(&self, i: usize) -> String {
        let s = &self.specs[i];
        Plan::file_of(s.head, s.number, &s.label)
    }

    pub fn part_count(&self) -> usize {
        self.specs.len()
    }
}

struct HashWrite<W: Write> {
    inner: W,
    h: Sha256,
    n: u64,
}

impl<W: Write> Write for HashWrite<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let k = self.inner.write(buf)?;
        self.h.update(&buf[..k]);
        self.n += k as u64;
        Ok(k)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

struct Out {
    enc: zstd::stream::write::Encoder<'static, HashWrite<std::fs::File>>,
    raw: Sha256,
    raw_n: u64,
}

/// Takes the disk's bytes in order and writes them to the files of a [`Plan`].
pub struct Splitter {
    plan: Plan,
    outs: Vec<Out>,
    seg: usize,
    pos: u64,
    whole: Sha256,
}

impl Splitter {
    pub fn create(dir: &Path, plan: Plan) -> Result<Splitter> {
        let mut outs = Vec::new();
        for i in 0..plan.specs.len() {
            let f = std::fs::File::create(dir.join(plan.file_name(i)))?;
            outs.push(Out {
                enc: zstd::stream::write::Encoder::new(
                    HashWrite {
                        inner: f,
                        h: Sha256::new(),
                        n: 0,
                    },
                    3,
                )?,
                raw: Sha256::new(),
                raw_n: 0,
            });
        }
        Ok(Splitter {
            plan,
            outs,
            seg: 0,
            pos: 0,
            whole: Sha256::new(),
        })
    }

    /// The next bytes of the disk, from where the last call ended.
    pub fn feed(&mut self, mut data: &[u8]) -> Result<()> {
        self.whole.update(data);
        while !data.is_empty() {
            let seg = self.plan.segs.get(self.seg).copied().ok_or_else(|| {
                Error::ImageBad("more bytes than the disk's size were given".into())
            })?;
            let n = ((seg.end - self.pos) as usize).min(data.len());
            let o = &mut self.outs[seg.spec];
            o.raw.update(&data[..n]);
            o.raw_n += n as u64;
            o.enc.write_all(&data[..n])?;
            data = &data[n..];
            self.pos += n as u64;
            if self.pos == seg.end {
                self.seg += 1;
            }
        }
        Ok(())
    }

    /// Closes every file; returns the parts' records and the whole disk's SHA-256.
    pub fn finish(self) -> Result<(Vec<PartRecord>, String)> {
        if self.pos != self.plan.size {
            return Err(Error::ImageBad("the disk was not read to its end".into()));
        }
        let mut parts = vec![];
        for (i, o) in self.outs.into_iter().enumerate() {
            let mut w = o.enc.finish()?;
            w.flush()?;
            w.inner.sync_all()?;
            let s = &self.plan.specs[i];
            parts.push(PartRecord {
                file: self.plan.file_name(i),
                kind: if s.head { "head" } else { "part" }.into(),
                number: s.number,
                label: s.label.clone(),
                fs: s.fs.clone(),
                start_lba: s.start_lba,
                sectors: s.sectors,
                extents: s.extents.clone(),
                raw_size: o.raw_n,
                raw_sha256: hex::encode(o.raw.finalize()),
                size: w.n,
                sha256: hex::encode(w.h.finalize()),
            });
        }
        Ok((parts, hex::encode(self.whole.finalize())))
    }
}

/// Cuts a disk image that can be read at any place (a file, a backup) into the files of `plan` in
/// `dir`, reading it once from the start. Returns the parts' records and the whole image's SHA-256.
pub fn split_image(
    dir: &Path,
    r: &mut dyn ReadAt,
    plan: Plan,
    cancel: &dyn Fn() -> bool,
    mut on_bytes: impl FnMut(u64),
) -> Result<(Vec<PartRecord>, String)> {
    let total = r.size();
    let mut sp = Splitter::create(dir, plan)?;
    let mut buf = vec![0u8; crate::util::CHUNK];
    let mut off = 0u64;
    while off < total {
        if cancel() {
            return Err(Error::Cancelled);
        }
        let n = ((total - off) as usize).min(buf.len());
        r.read_at(off, &mut buf[..n])?;
        sp.feed(&buf[..n])?;
        off += n as u64;
        on_bytes(n as u64);
    }
    sp.finish()
}

// ------------------------------------------------------------------------------------ reading

/// One mapped run of the disk: `len` bytes at `disk` live at `part_off` of part `part`.
#[derive(Debug, Clone, Copy)]
struct Map {
    disk: u64,
    len: u64,
    part: usize,
    part_off: u64,
}

fn maps_of(parts: &[PartRecord], size: u64) -> Result<Vec<Map>> {
    let mut v: Vec<Map> = vec![];
    for (i, p) in parts.iter().enumerate() {
        if p.is_head() {
            let mut off = 0;
            for e in &p.extents {
                v.push(Map {
                    disk: e.start,
                    len: e.len,
                    part: i,
                    part_off: off,
                });
                off += e.len;
            }
            if off != p.raw_size {
                return Err(Error::ImageBad(format!(
                    "{}: its extents do not add up to its size",
                    p.file
                )));
            }
        } else {
            let len = p.sectors * SECTOR as u64;
            if len != p.raw_size {
                return Err(Error::ImageBad(format!(
                    "{}: its size is not its partition's size",
                    p.file
                )));
            }
            v.push(Map {
                disk: p.start_lba * SECTOR as u64,
                len,
                part: i,
                part_off: 0,
            });
        }
    }
    v.sort_by_key(|m| m.disk);
    for w in v.windows(2) {
        if w[0].disk + w[0].len > w[1].disk {
            return Err(Error::ImageBad("the backup's parts overlap".into()));
        }
    }
    if v.last().is_some_and(|m| m.disk + m.len > size) {
        return Err(Error::ImageBad("a part lies past the disk's end".into()));
    }
    Ok(v)
}

/// The backup record's parts must be well formed, and (for `covers == "disk"`) tile the disk.
pub fn check_parts(parts: &[PartRecord], size: u64, whole_disk: bool) -> Result<()> {
    let mut seen = std::collections::HashSet::new();
    for p in parts {
        if p.file.is_empty()
            || p.file.contains('/')
            || p.file.contains('\\')
            || p.file.starts_with('.')
            || !seen.insert(p.file.clone())
        {
            return Err(Error::ImageBad("the backup record is not valid".into()));
        }
    }
    let maps = maps_of(parts, size)?;
    if whole_disk {
        let mut at = 0;
        for m in &maps {
            if m.disk != at {
                return Err(Error::ImageBad(
                    "the backup's parts do not cover the disk".into(),
                ));
            }
            at += m.len;
        }
        if at != size {
            return Err(Error::ImageBad(
                "the backup's parts do not cover the disk".into(),
            ));
        }
    }
    Ok(())
}

/// A format 2 backup read as a disk.
pub struct PartsImage {
    size: u64,
    maps: Vec<Map>,
    imgs: Vec<ZstdImage>,
}

impl PartsImage {
    pub fn open(folder: &Path, parts: &[PartRecord], size: u64) -> Result<PartsImage> {
        let maps = maps_of(parts, size)?;
        let imgs = parts
            .iter()
            .map(|p| ZstdImage::open(&folder.join(&p.file), p.raw_size))
            .collect::<Result<Vec<_>>>()?;
        Ok(PartsImage { size, maps, imgs })
    }

    /// Whether `off .. off+len` is all inside the backup.
    pub fn covered(&self, off: u64, len: u64) -> bool {
        let mut at = off;
        let end = off + len;
        for m in &self.maps {
            if m.disk + m.len <= at {
                continue;
            }
            if m.disk > at {
                return false;
            }
            at = m.disk + m.len;
            if at >= end {
                return true;
            }
        }
        at >= end
    }
}

impl ReadAt for PartsImage {
    fn size(&self) -> u64 {
        self.size
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> Result<()> {
        if off
            .checked_add(buf.len() as u64)
            .is_none_or(|e| e > self.size)
        {
            return Err(Error::ImageBad(format!(
                "read of {} bytes at {off} is past the end of the image ({} bytes)",
                buf.len(),
                self.size
            )));
        }
        let mut done = 0usize;
        while done < buf.len() {
            let at = off + done as u64;
            let i = self.maps.partition_point(|m| m.disk + m.len <= at);
            let m = match self.maps.get(i) {
                Some(m) if m.disk <= at => *m,
                _ => {
                    return Err(Error::ImageBad(
                        "that part of the disk is not in this backup".into(),
                    ));
                }
            };
            let n = ((m.disk + m.len - at) as usize).min(buf.len() - done);
            self.imgs[m.part].read_at(m.part_off + (at - m.disk), &mut buf[done..done + n])?;
            done += n;
        }
        Ok(())
    }
}

/// A backup, of either format, read as a disk.
pub enum BackupImage {
    One(ZstdImage),
    Parts(PartsImage),
}

impl ReadAt for BackupImage {
    fn size(&self) -> u64 {
        match self {
            BackupImage::One(i) => i.size(),
            BackupImage::Parts(i) => i.size(),
        }
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> Result<()> {
        match self {
            BackupImage::One(i) => i.read_at(off, buf),
            BackupImage::Parts(i) => i.read_at(off, buf),
        }
    }
}

/// The disk's bytes in order, from a format 2 backup (every byte must be in it).
pub struct PartsReader {
    maps: Vec<Map>,
    decs: Vec<Option<zstd::stream::read::Decoder<'static, std::io::BufReader<std::fs::File>>>>,
    files: Vec<PathBuf>,
    cur: usize,
    left: u64,
    pos: u64,
    strict: bool,
}

impl PartsReader {
    /// `strict`: every byte of the disk must be in the backup, in order (a partitions-only import
    /// is read with `false`: its parts in disk order, the bytes between them not there).
    pub fn open(
        folder: &Path,
        parts: &[PartRecord],
        size: u64,
        strict: bool,
    ) -> Result<PartsReader> {
        let maps = maps_of(parts, size)?;
        Ok(PartsReader {
            left: maps.first().map(|m| m.len).unwrap_or(0),
            decs: parts.iter().map(|_| None).collect(),
            files: parts.iter().map(|p| folder.join(&p.file)).collect(),
            maps,
            cur: 0,
            pos: 0,
            strict,
        })
    }

    /// Like `read`, and says which part the bytes came from.
    pub fn read_tagged(&mut self, buf: &mut [u8]) -> std::io::Result<(usize, usize)> {
        while self.cur < self.maps.len() && self.left == 0 {
            self.cur += 1;
            self.left = self.maps.get(self.cur).map(|m| m.len).unwrap_or(0);
        }
        let Some(m) = self.maps.get(self.cur).copied() else {
            return Ok((0, 0));
        };
        if self.strict && self.left == m.len && m.disk != self.pos {
            return Err(std::io::Error::other(
                "the backup does not hold every byte of the disk",
            ));
        }
        if self.decs[m.part].is_none() {
            self.decs[m.part] = Some(zstd::stream::read::Decoder::new(std::fs::File::open(
                &self.files[m.part],
            )?)?);
        }
        let n = (self.left as usize).min(buf.len());
        let k = self.decs[m.part].as_mut().unwrap().read(&mut buf[..n])?;
        if k == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                format!("{} ended early", self.files[m.part].display()),
            ));
        }
        self.left -= k as u64;
        self.pos += k as u64;
        Ok((k, m.part))
    }
}

impl Read for PartsReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.read_tagged(buf).map(|(k, _)| k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::MemImage;
    use crate::synth;

    fn disk() -> Vec<u8> {
        synth::stock_cm4(&synth::Stock::default())
    }

    #[test]
    fn a_disk_is_cut_along_its_table_and_reads_back_whole() {
        let img = disk();
        let plan = Plan::of_disk(&mut MemImage(&img));
        // The MBR, the gaps, the extended records: one head; then the table's partitions.
        assert!(plan.part_count() >= 4, "{}", plan.part_count());
        let d = tempfile::tempdir().unwrap();
        let (parts, whole) =
            split_image(d.path(), &mut MemImage(&img), plan, &|| false, |_| {}).unwrap();
        assert_eq!(parts[0].file, HEAD_FILE);
        assert!(parts[0].is_head() && parts[0].raw_size < img.len() as u64);
        assert!(parts.iter().skip(1).all(|p| !p.is_head() && p.sectors > 0));
        assert_eq!(
            parts.iter().map(|p| p.raw_size).sum::<u64>(),
            img.len() as u64
        );
        assert_eq!(whole, hex::encode(Sha256::digest(&img)));
        check_parts(&parts, img.len() as u64, true).unwrap();
        // Random reads through the parts equal the disk, across part borders too.
        let mut pi = PartsImage::open(d.path(), &parts, img.len() as u64).unwrap();
        for (off, n) in [
            (0usize, 512usize),
            (510, 20),
            (1_000_000, 70_000),
            (img.len() - 100, 100),
        ] {
            let mut b = vec![0u8; n];
            pi.read_at(off as u64, &mut b).unwrap();
            assert_eq!(b, &img[off..off + n], "at {off}");
        }
        // And the stream is the disk.
        let mut all = vec![];
        PartsReader::open(d.path(), &parts, img.len() as u64, true)
            .unwrap()
            .read_to_end(&mut all)
            .unwrap();
        assert!(all == img);
    }

    #[test]
    fn a_table_that_is_not_sane_puts_the_whole_disk_in_the_head() {
        let mut img = disk();
        img[510] = 0;
        let plan = Plan::of_disk(&mut MemImage(&img));
        assert_eq!(plan.part_count(), 1);
        let d = tempfile::tempdir().unwrap();
        let (parts, _) =
            split_image(d.path(), &mut MemImage(&img), plan, &|| false, |_| {}).unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].raw_size, img.len() as u64);
    }

    #[test]
    fn parts_that_overlap_or_leave_a_hole_are_refused() {
        let img = disk();
        let d = tempfile::tempdir().unwrap();
        let (mut parts, _) = split_image(
            d.path(),
            &mut MemImage(&img),
            Plan::of_disk(&mut MemImage(&img)),
            &|| false,
            |_| {},
        )
        .unwrap();
        let size = img.len() as u64;
        let last = parts.pop().unwrap();
        assert!(check_parts(&parts, size, true).is_err(), "a hole");
        // Not for a partitions-only import.
        check_parts(&parts, size, false).unwrap();
        parts.push(last.clone());
        parts.push(PartRecord {
            file: "dup.img.zst".into(),
            ..last
        });
        assert!(check_parts(&parts, size, true).is_err(), "overlap");
    }
}
