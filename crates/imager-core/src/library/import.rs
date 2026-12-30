//! Importing a backup somebody else made (docs/design/library.md 4.6, decision L7).
//!
//! This tool makes no backup of an RK3568. A person who has a full backup of their box, made by
//! their own means, can bring it in: a raw image (`.img`), a zstd-compressed image, or a folder of
//! per-partition images with the disk's first sectors. **We do not say how such a backup is made.**
//!
//! Every check runs read only, before anything is stored; a failure names the check and keeps
//! nothing. `size`, `partition_table`, `layout`, `fingerprint` and `checksums` are never
//! overridable; only `looks_stock` is, with the same two flags and the same code as a backup that
//! does not look stock (D14). An image of one of OUR systems is never accepted.
//!
//! The import is stored as a format 2 backup (`origin: imported`), split per partition like our
//! own, and shown as "Imported: not made by SkyCtl Imager". The person's own file is left alone.

use super::{Library, adopt};
use crate::backupcheck::{self, Check};
use crate::backupfmt::{self, Extent, HEAD_FILE, PartRecord, Plan};
use crate::boxdef::{BoxDef, WriteModel};
use crate::classify::{self, Class};
use crate::gpt::{Gpt, SECTOR};
use crate::image::ReadAt;
use crate::parttab::{self, TableKind};
use crate::util::{CHUNK, utc_stamp};
use crate::wholedisk::{self, BackupRecord, ImportSource, UnexpectedOverride};
use crate::{Error, Result};
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const IMPORT_NOTE: &str = "Imported: not made by SkyCtl Imager. A full copy of a unit's disk that the person brought in; it is only as good as the way it was made.";

pub struct ImportArgs<'a> {
    pub source: &'a Path,
    pub boxdef: &'static BoxDef,
    /// `--board <key>`: the board the person says this is the backup of.
    pub board: Option<&'a str>,
    pub override_: Option<&'a UnexpectedOverride>,
    /// The disk sizes an image of this box may have (a simulated set asks for smaller ones).
    pub size_bounds: Option<(u64, u64)>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckOut {
    pub id: String,
    pub ok: bool,
    pub detail: String,
}

impl From<&Check> for CheckOut {
    fn from(c: &Check) -> Self {
        CheckOut {
            id: c.id.to_string(),
            ok: c.ok,
            detail: c.detail.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ImportReport {
    pub checks: Vec<CheckOut>,
    /// The failed `looks_stock` checks the person overrode.
    pub overridden: Vec<String>,
    /// The backup's folder name in the library (under the board, or in `legacy/`).
    pub backup: String,
    pub board_key: Option<String>,
    pub bound_by: Option<String>,
    /// Not tied to a board: the code to type with `library bind`.
    pub code: String,
    pub covers: String,
    pub bytes: u64,
    pub stored_bytes: u64,
    pub source_sha256: String,
    pub firmware: Vec<String>,
}

// -------------------------------------------------------------------------------- the source

struct Region {
    start: u64,
    len: u64,
    file: std::fs::File,
}

/// What the checks read: a whole image, or a folder's files at their places on a virtual disk.
pub struct RawMap {
    size: u64,
    regions: Vec<Region>,
}

impl RawMap {
    fn covered_ok(&self, off: u64, len: u64) -> bool {
        let mut at = off;
        let end = off + len;
        let mut v: Vec<&Region> = self.regions.iter().collect();
        v.sort_by_key(|r| r.start);
        for r in v {
            if r.start + r.len <= at {
                continue;
            }
            if r.start > at {
                return false;
            }
            at = r.start + r.len;
            if at >= end {
                return true;
            }
        }
        at >= end
    }

    fn covered_prefix(&self) -> u64 {
        let mut at = 0;
        for r in &self.regions {
            if r.start > at {
                break;
            }
            at = at.max(r.start + r.len);
        }
        at
    }
}

impl ReadAt for RawMap {
    fn size(&self) -> u64 {
        self.size
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> Result<()> {
        if off
            .checked_add(buf.len() as u64)
            .is_none_or(|e| e > self.size)
        {
            return Err(Error::ImageBad("a read past the end of the image".into()));
        }
        let mut done = 0usize;
        while done < buf.len() {
            let at = off + done as u64;
            let Some(r) = self
                .regions
                .iter_mut()
                .find(|r| r.start <= at && at < r.start + r.len)
            else {
                return Err(Error::ImageBad(
                    "that part of the disk is not in what was given".into(),
                ));
            };
            let n = ((r.start + r.len - at) as usize).min(buf.len() - done);
            r.file.seek(SeekFrom::Start(at - r.start))?;
            r.file.read_exact(&mut buf[done..done + n])?;
            done += n;
        }
        Ok(())
    }
}

fn sha_hex_of(path: &Path, cancel: &dyn Fn() -> bool) -> Result<String> {
    Ok(crate::util::sha256_file(path, cancel, |_| {})?.0)
}

/// A `.sha256` next to a file (`<name>.sha256` or `<name>.sha256sum`): the first word is the hash.
fn sibling_sum(path: &Path) -> Option<String> {
    for ext in ["sha256", "sha256sum"] {
        let mut p = path.as_os_str().to_owned();
        p.push(format!(".{ext}"));
        if let Ok(t) = std::fs::read_to_string(PathBuf::from(p)) {
            let w = t.split_whitespace().next()?.to_lowercase();
            if w.len() == 64 && w.chars().all(|c| c.is_ascii_hexdigit()) {
                return Some(w);
            }
        }
    }
    None
}

enum Kind {
    Raw,
    Zstd,
}

/// What a file is, by its first bytes: never anything executable, never an archive.
fn sniff_file(path: &Path) -> Result<Kind> {
    let mut f = std::fs::File::open(path).map_err(|e| Error::unreadable("the file", path, &e))?;
    let mut h = [0u8; 8];
    let n = f.read(&mut h)?;
    let h = &h[..n];
    let starts = |m: &[u8]| h.starts_with(m);
    if starts(&[0x28, 0xB5, 0x2F, 0xFD]) {
        return Ok(Kind::Zstd);
    }
    if starts(&[0xFD, b'7', b'z', b'X', b'Z', 0]) {
        return Err(Error::Unsupported(
            "this is an xz file, which this version does not read: decompress it first (the result is the .img), or compress it with zstd".into(),
        ));
    }
    if starts(&[0x1F, 0x8B]) || starts(b"PK") || starts(b"7z") || starts(b"BZh") {
        return Err(Error::ImageBad(
            "this is an archive, not a disk image: unpack it first and give the image or the folder".into(),
        ));
    }
    if starts(b"MZ")
        || starts(&[0x7F, b'E', b'L', b'F'])
        || starts(b"#!")
        || starts(&[0xCF, 0xFA, 0xED, 0xFE])
        || starts(&[0xCA, 0xFE, 0xBA, 0xBE])
    {
        return Err(Error::ImageBad(
            "this is a program, not a disk image; nothing is run or kept".into(),
        ));
    }
    Ok(Kind::Raw)
}

/// Decompresses `src` into `dst`; returns (SHA-256 of the compressed file as given, raw bytes).
fn unzstd(src: &Path, dst: &Path, cancel: &dyn Fn() -> bool) -> Result<(String, u64)> {
    struct Tee<R: Read> {
        r: R,
        h: Sha256,
    }
    impl<R: Read> Read for Tee<R> {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            let n = self.r.read(b)?;
            self.h.update(&b[..n]);
            Ok(n)
        }
    }
    let tee = Tee {
        r: std::fs::File::open(src)?,
        h: Sha256::new(),
    };
    let mut dec = zstd::stream::read::Decoder::new(tee)?;
    let mut out = std::fs::File::create(dst)?;
    let mut buf = vec![0u8; CHUNK];
    let mut n = 0u64;
    loop {
        if cancel() {
            return Err(Error::Cancelled);
        }
        let k = dec
            .read(&mut buf)
            .map_err(|e| Error::ImageBad(format!("{}: {e}", src.display())))?;
        if k == 0 {
            break;
        }
        out.write_all(&buf[..k])?;
        n += k as u64;
    }
    out.sync_all()?;
    let mut br = dec.finish();
    // The rest of the compressed file (a frame's trailer) is part of what was given.
    let mut rest = vec![];
    br.read_to_end(&mut rest)?;
    let tee = br.into_inner();
    Ok((hex::encode(tee.h.finalize()), n))
}

fn open_raw(path: &Path) -> Result<(std::fs::File, u64)> {
    let f = std::fs::File::open(path).map_err(|e| Error::unreadable("the file", path, &e))?;
    let n = f.metadata()?.len();
    Ok((f, n))
}

/// A folder's files: the head (the disk's first sectors) and one image per partition.
struct FolderFiles {
    head: Option<PathBuf>,
    /// `(raw path, base name without .img)`.
    images: Vec<(PathBuf, String)>,
    temps: Vec<PathBuf>,
}

fn scan_folder(dir: &Path, tmp: &Path, cancel: &dyn Fn() -> bool) -> Result<FolderFiles> {
    if dir.join(wholedisk::BACKUP_MANIFEST).exists() {
        return Err(Error::ImageBad(
            "this folder is already a SkyCtl Imager backup (it has a backup.json): use `library adopt` for it".into(),
        ));
    }
    let mut ff = FolderFiles {
        head: None,
        images: vec![],
        temps: vec![],
    };
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| Error::unreadable("the folder", dir, &e))?
        .flatten()
        .collect();
    names.sort_by_key(|e| e.file_name());
    for e in names {
        let ft = e.file_type()?;
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name.eq_ignore_ascii_case("SHA256SUMS") {
            continue;
        }
        if ft.is_symlink() || ft.is_dir() {
            return Err(Error::ImageBad(format!(
                "{name} is a folder or a link: only plain image files are read"
            )));
        }
        let lower = name.to_lowercase();
        let base = lower
            .strip_suffix(".zst")
            .unwrap_or(&lower)
            .strip_suffix(".img")
            .or_else(|| {
                lower
                    .strip_suffix(".zst")
                    .unwrap_or(&lower)
                    .strip_suffix(".bin")
            })
            .map(str::to_string);
        let Some(base) = base else {
            // Not an image file (a note, a checksum): ignored, never read.
            continue;
        };
        let path = e.path();
        let raw = match sniff_file(&path)? {
            Kind::Raw => path.clone(),
            Kind::Zstd => {
                let dst = tmp.join(format!("{}.raw", ff.temps.len()));
                unzstd(&path, &dst, cancel)?;
                ff.temps.push(dst.clone());
                dst
            }
        };
        if ["head", "gpt", "mbr", "p0-head"].contains(&base.as_str()) {
            ff.head = Some(raw);
        } else {
            // The original's name (case kept) without the extensions.
            let orig = name
                .trim_end_matches(".zst")
                .trim_end_matches(".img")
                .to_string();
            ff.images.push((raw, orig));
        }
    }
    Ok(ff)
}

/// `p5-ASIAIR` / `asiair` / `p5`: the partition's name and number as far as the file name says.
fn name_of(base: &str) -> (Option<u32>, String) {
    let lower = base.to_string();
    if let Some(rest) = lower.strip_prefix(['p', 'P'])
        && let Some(d) = rest.find(|c: char| !c.is_ascii_digit())
        && d > 0
        && rest[d..].starts_with('-')
    {
        return (rest[..d].parse().ok(), rest[d + 1..].to_string());
    }
    if let Some(rest) = lower.strip_prefix(['p', 'P'])
        && !rest.is_empty()
        && rest.chars().all(|c| c.is_ascii_digit())
    {
        return (rest.parse().ok(), String::new());
    }
    (None, lower)
}

// -------------------------------------------------------------------------------- the checks

fn fail(id: &'static str, detail: impl Into<String>) -> Check {
    Check {
        id,
        ok: false,
        detail: detail.into(),
    }
}
fn pass(id: &'static str, detail: impl Into<String>) -> Check {
    Check {
        id,
        ok: true,
        detail: detail.into(),
    }
}

/// The disk size a GPT's own header names (its backup header's place), when there is one.
fn gpt_disk_bytes(r: &mut dyn ReadAt) -> Option<u64> {
    let mut h = [0u8; SECTOR];
    r.read_at(SECTOR as u64, &mut h).ok()?;
    if &h[0..8] != b"EFI PART" {
        return None;
    }
    let alt = u64::from_le_bytes(h[32..40].try_into().ok()?);
    alt.checked_add(1)?.checked_mul(SECTOR as u64)
}

/// The names the factory system of an RK3568 has: the fixed partitions and every labelled one.
fn factory_names(b: &BoxDef) -> Vec<String> {
    let mut v: Vec<String> = b.layout().fixed.iter().map(|f| f.name.clone()).collect();
    for k in b.labels.keys() {
        if *k != b.layout().startup_area.name && !v.contains(k) {
            v.push(k.clone());
        }
    }
    v
}

struct Loaded {
    map: RawMap,
    /// `Some` for a folder: the partition files (disk start, raw path, partition name, number).
    folder: Option<Vec<FolderPart>>,
    head_len: u64,
    head_path: Option<PathBuf>,
    /// The original file's name and SHA-256 as given, when known before storing.
    source_name: String,
    source_sha: Option<String>,
    raw_path: Option<PathBuf>,
    temps: Vec<PathBuf>,
}

struct FolderPart {
    number: u32,
    name: String,
    first_lba: u64,
    sectors: u64,
    path: PathBuf,
}

fn load_file(path: &Path, tmp: &Path, cancel: &dyn Fn() -> bool) -> Result<Loaded> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (raw, source_sha, temps) = match sniff_file(path)? {
        Kind::Raw => (path.to_path_buf(), None, vec![]),
        Kind::Zstd => {
            let dst = tmp.join("image.raw");
            let (sum, _) = unzstd(path, &dst, cancel)?;
            (dst.clone(), Some(sum), vec![dst])
        }
    };
    let (f, n) = open_raw(&raw)?;
    if n == 0 {
        return Err(Error::ImageBad("the image is empty".into()));
    }
    Ok(Loaded {
        map: RawMap {
            size: n,
            regions: vec![Region {
                start: 0,
                len: n,
                file: f,
            }],
        },
        folder: None,
        head_len: n,
        head_path: None,
        source_name: name,
        source_sha,
        raw_path: Some(raw),
        temps,
    })
}

fn load_folder(dir: &Path, b: &BoxDef, tmp: &Path, cancel: &dyn Fn() -> bool) -> Result<Loaded> {
    let ff = scan_folder(dir, tmp, cancel)?;
    let head = ff.head.clone().ok_or_else(|| {
        Error::ImageBad(
            "the folder has no head.bin: the disk's first sectors (with the partition table) are needed to know where each partition goes".into(),
        )
    })?;
    let (mut hf, hn) = open_raw(&head)?;
    if hn < 34 * SECTOR as u64 {
        return Err(Error::ImageBad(
            "head.bin is shorter than the partition table (34 sectors)".into(),
        ));
    }
    // Read the table from the head alone.
    let mut hbuf = vec![0u8; hn.min(1 << 20) as usize];
    hf.read_exact(&mut hbuf)?;
    let mut himg = crate::image::MemImage(&hbuf);
    let table =
        parttab::read(&mut himg).map_err(|e| Error::ImageBad(format!("partition_table: {e}")))?;
    let names: Vec<String> = if table.kind == TableKind::Gpt {
        Gpt::read(&mut |lba, buf| himg.read_at(lba * SECTOR as u64, buf))?
            .partitions
            .iter()
            .map(|p| p.name.clone())
            .collect()
    } else {
        vec![]
    };
    let mut fparts: Vec<FolderPart> = vec![];
    let mut used: Vec<bool> = vec![false; ff.images.len()];
    for p in table.parts.iter().filter(|p| !p.container) {
        let pname = names
            .get(p.number as usize - 1)
            .cloned()
            .unwrap_or_default();
        let hit = ff.images.iter().enumerate().find(|(i, (_, orig))| {
            let (num, nm) = name_of(orig);
            !used[*i]
                && (num == Some(p.number) || (!pname.is_empty() && nm.eq_ignore_ascii_case(&pname)))
        });
        if let Some((i, (path, _))) = hit {
            used[i] = true;
            fparts.push(FolderPart {
                number: p.number,
                name: pname,
                first_lba: p.first_lba,
                sectors: p.sectors,
                path: path.clone(),
            });
        }
    }
    if let Some(i) = used.iter().position(|u| !u) {
        return Err(Error::ImageBad(format!(
            "{} matches no partition of the table in head.bin",
            ff.images[i].1
        )));
    }
    if fparts.is_empty() {
        return Err(Error::ImageBad(
            "the folder holds no partition image that matches the table".into(),
        ));
    }
    let _ = b;
    fparts.sort_by_key(|p| p.first_lba);
    // The head counts only up to the first partition image (that one has the real bytes).
    let first = fparts[0].first_lba * SECTOR as u64;
    let head_used = hn.min(first);
    let mut regions = vec![Region {
        start: 0,
        len: head_used,
        file: std::fs::File::open(&head)?,
    }];
    for p in &fparts {
        let (f, n) = open_raw(&p.path)?;
        if n != p.sectors * SECTOR as u64 {
            return Err(Error::ImageBad(format!(
                "layout: the image of partition {} is {n} bytes and the table says {}",
                p.number,
                p.sectors * SECTOR as u64
            )));
        }
        regions.push(Region {
            start: p.first_lba * SECTOR as u64,
            len: n,
            file: f,
        });
    }
    let end = fparts
        .iter()
        .map(|p| (p.first_lba + p.sectors) * SECTOR as u64)
        .max()
        .unwrap();
    let size = gpt_disk_bytes(&mut himg).unwrap_or(end).max(end);
    Ok(Loaded {
        map: RawMap { size, regions },
        folder: Some(fparts),
        head_len: head_used,
        head_path: Some(head),
        source_name: dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        source_sha: None,
        raw_path: None,
        temps: ff.temps,
    })
}

/// A hash for an import: what the disk is (its size and first sectors), the way a backup's
/// identity is, without a model or a serial (a file has none).
fn import_identity(r: &mut dyn ReadAt, size: u64) -> String {
    let mut head = vec![0u8; 1024.min(size) as usize];
    let _ = r.read_at(0, &mut head);
    let mut h = Sha256::new();
    h.update(b"skyctl-imager import identity v1\0");
    h.update(size.to_le_bytes());
    h.update(&head);
    hex::encode(&h.finalize()[..16])
}

struct Judged {
    checks: Vec<Check>,
    /// The failed checks that `looks_stock` may override (its details).
    overridable: Vec<String>,
    firmware: Vec<(String, Vec<u8>)>,
    rk_key: Option<String>,
    /// RK3568: the boards whose unit fingerprint equals the image's start.
    matched: Vec<String>,
}

fn judge(l: &mut Loaded, a: &ImportArgs, lib: &Library) -> Result<Judged> {
    let b = a.boxdef;
    let r = &mut l.map;
    let size = r.size();
    let mut j = Judged {
        checks: vec![],
        overridable: vec![],
        firmware: vec![],
        rk_key: None,
        matched: vec![],
    };
    let whole = l.folder.is_none();

    // partition_table
    let table = match parttab::read(r) {
        Ok(t) => t,
        Err(e) => {
            j.checks.push(fail("partition_table", e.to_string()));
            return Ok(j);
        }
    };
    let mut problems = vec![];
    let real: Vec<_> = table.parts.iter().filter(|p| !p.container).collect();
    if real.is_empty() {
        problems.push("the table has no partitions".to_string());
    }
    for p in &real {
        if p.end_lba().saturating_mul(SECTOR as u64) > size {
            problems.push(format!("partition {} ends past the disk", p.number));
        }
    }
    let mut sorted = real.clone();
    sorted.sort_by_key(|p| p.first_lba);
    for w in sorted.windows(2) {
        if w[1].first_lba < w[0].end_lba() {
            problems.push(format!(
                "partitions {} and {} overlap",
                w[0].number, w[1].number
            ));
        }
    }
    j.checks.push(if problems.is_empty() {
        pass(
            "partition_table",
            format!(
                "{} with {} partitions",
                table.kind.name().to_uppercase(),
                real.len()
            ),
        )
    } else {
        fail("partition_table", problems.join("; "))
    });

    // size
    let mut size_problems = vec![];
    if whole {
        if let Some(d) = gpt_disk_bytes(r)
            && d != size
        {
            size_problems.push(format!(
                "the image is {size} bytes and its own table says the disk is {d} bytes (an image of only the used part, or with something added, cannot be written back)"
            ));
        }
        if let Some(disk) = &b.disk {
            let (min, max) = a.size_bounds.unwrap_or((disk.min_bytes, disk.max_bytes));
            if size < min || size > max {
                size_problems.push(format!(
                    "{size} bytes is not the size of this box's disk ({min} to {max} bytes)"
                ));
            }
        } else if gpt_disk_bytes(r).is_none() {
            size_problems.push("the image has no GPT to say how big the disk is".into());
        }
    }
    j.checks.push(if size_problems.is_empty() {
        pass(
            "size",
            if whole {
                format!("{size} bytes, the size of the disk")
            } else {
                "a folder of partitions: it is not a whole disk, so there is no disk size to compare".into()
            },
        )
    } else {
        fail("size", size_problems.join("; "))
    });
    if !problems.is_empty() {
        return Ok(j);
    }

    // Our own systems are never imported.
    let ours = match classify::classify(r, b) {
        Ok(c) => matches!(c.class, Class::Ours),
        Err(_) => false,
    };

    // layout and looks_stock
    if b.write_model == WriteModel::NamedPartitions {
        let gpt = Gpt::read(&mut |lba, buf| r.read_at(lba * SECTOR as u64, buf));
        match gpt {
            Err(e) => j.checks.push(fail("layout", format!("no GPT: {e}"))),
            Ok(g) => {
                let want = factory_names(b);
                let mut bad = vec![];
                for n in &want {
                    if g.find(n).is_none() {
                        bad.push(format!("no partition named {n}"));
                    }
                }
                for p in &g.partitions {
                    if !want.contains(&p.name) {
                        bad.push(format!(
                            "partition {} is not one of the factory system's",
                            p.name
                        ));
                    }
                }
                for f in &b.layout().fixed {
                    if let Some(p) = g.find(&f.name) {
                        if p.first_lba != f.start {
                            bad.push(format!(
                                "{} starts at {:#x}, not {:#x}",
                                f.name, p.first_lba, f.start
                            ));
                        }
                        if let Some(s) = f.sectors
                            && p.sectors() != s
                        {
                            bad.push(format!(
                                "{} has {:#x} sectors, not {:#x}",
                                f.name,
                                p.sectors(),
                                s
                            ));
                        }
                    }
                }
                // Coverage (open question 14): everything at or above the write floor is there.
                let floor = b.layout().write_floor_lba;
                if let Some(parts) = &l.folder {
                    for p in g.partitions.iter().filter(|p| p.first_lba >= floor) {
                        if !parts.iter().any(|f| f.name == p.name) {
                            bad.push(format!(
                                "no image for {} (at or above the write floor)",
                                p.name
                            ));
                        }
                    }
                }
                for p in g.partitions.iter().filter(|p| p.first_lba >= floor) {
                    if !r.covered_ok(p.first_lba * SECTOR as u64, SECTOR as u64) {
                        bad.push(format!("{} is not in what was given", p.name));
                    }
                }
                j.checks.push(if bad.is_empty() {
                    pass(
                        "layout",
                        format!(
                            "the factory system's partitions, every one at or above sector {floor} is there"
                        ),
                    )
                } else {
                    fail("layout", bad.join("; "))
                });
                j.rk_key = Some(format!(
                    "rk3568:gpt:{}",
                    crate::identity(&g.disk_guid, size / SECTOR as u64)
                ));
                // looks_stock: our systems never; the root partition must be a Linux file system.
                if ours {
                    j.checks.push(fail(
                        "looks_stock",
                        "this is one of our systems; it can be written from a release, not imported",
                    ));
                } else if let Some(root) = g.find("rootfs") {
                    let mut s = vec![0u8; 4096];
                    let readable = r.read_at(root.first_lba * SECTOR as u64, &mut s).is_ok();
                    let (fs, _) = backupcheck::sniff(&s);
                    if readable && fs.starts_with("ext") {
                        j.checks
                            .push(pass("looks_stock", format!("rootfs is {fs}")));
                    } else {
                        let d = format!(
                            "rootfs is not an ext2/3/4 file system ({})",
                            if readable { fs } else { "not readable" }
                        );
                        j.overridable.push(d.clone());
                        j.checks.push(fail("looks_stock", d));
                    }
                } else {
                    j.checks.push(fail("looks_stock", "no rootfs partition"));
                }
            }
        }
    } else {
        // The CM4: the expectations of our own backups.
        match backupcheck::inspect(r, b) {
            Err(e) => {
                j.checks.push(fail("layout", e.to_string()));
            }
            Ok(ins) => {
                let get = |id: &str| ins.checks.iter().find(|c| c.id == id).cloned();
                j.checks.push(match get("boot_partition") {
                    Some(c) if c.ok => pass("layout", c.detail),
                    Some(c) => fail("layout", c.detail),
                    None => fail("layout", "no boot partition check"),
                });
                if ours {
                    j.checks.push(fail(
                        "looks_stock",
                        "this is one of our systems; it can be written from a release, not imported",
                    ));
                } else {
                    let bad: Vec<&Check> = ["not_blank", "root_partition"]
                        .iter()
                        .filter_map(|id| ins.checks.iter().find(|c| c.id == *id))
                        .filter(|c| !c.ok)
                        .collect();
                    if bad.is_empty() {
                        j.checks.push(pass(
                            "looks_stock",
                            "an ext4 root with the directories the factory system has",
                        ));
                    } else {
                        let d = bad
                            .iter()
                            .map(|c| c.detail.clone())
                            .collect::<Vec<_>>()
                            .join("; ");
                        j.overridable.push(d.clone());
                        j.checks.push(fail("looks_stock", d));
                    }
                }
                // Which box it is: a backup of another box (or of none we know) is not brought
                // in as this one. Not overridable by looks_stock.
                if !ours && let Some(c) = get(crate::backupcheck::BOX_IDENTITY) {
                    j.checks.push(if c.ok {
                        pass("box_identity", c.detail)
                    } else {
                        fail("box_identity", c.detail)
                    });
                }
                j.firmware = ins.firmware_files.clone();
            }
        }
    }

    // fingerprint (RK3568): the first bytes equal the unit's, when the library holds it.
    let mut fp_note = "no unit fingerprint in the library to compare with".to_string();
    let mut fp_ok = true;
    if b.write_model == WriteModel::NamedPartitions {
        let mut matched = vec![];
        let mut mismatched = vec![];
        for rec in lib.boards()?.iter().filter(|x| x.box_id == b.id) {
            let fdir = lib.board_dir(&rec.board_key).join("fingerprints");
            let Ok(rd) = std::fs::read_dir(&fdir) else {
                continue;
            };
            for e in rd.flatten() {
                let Ok(fp) = crate::fingerprint::verify(&e.path(), &|| false) else {
                    continue;
                };
                let have = r.covered_prefix().min(fp.bytes);
                if have < 34 * SECTOR as u64 {
                    continue;
                }
                let mut want = vec![0u8; have as usize];
                let mut got = vec![0u8; have as usize];
                let Ok(mut f) = std::fs::File::open(e.path().join(crate::fingerprint::DATA_FILE))
                else {
                    continue;
                };
                if f.read_exact(&mut want).is_err() || r.read_at(0, &mut got).is_err() {
                    continue;
                }
                if want == got {
                    matched.push(rec.board_key.clone());
                } else {
                    mismatched.push(rec.board_key.clone());
                }
            }
        }
        matched.sort();
        matched.dedup();
        if let Some(k) = a.board {
            let k = crate::boardid::parse_key(k)?;
            let mine_exists = mismatched.contains(&k) || matched.contains(&k);
            if mine_exists && !matched.contains(&k) {
                fp_ok = false;
                fp_note = "the image's first 32 MiB differ from this board's unit fingerprint: it is not a backup of that unit".into();
            } else if matched.contains(&k) {
                fp_note = "the image's start equals this board's unit fingerprint".into();
            }
            if let Some(dk) = &j.rk_key
                && k.starts_with("rk3568:gpt:")
                && *dk != k
            {
                fp_ok = false;
                fp_note = "the image's own disk id is not this board's".into();
            }
        } else if matched.len() == 1 {
            fp_note = format!(
                "the image's start equals the unit fingerprint of {}",
                crate::boardid::shown(&matched[0])
            );
        } else if matched.len() > 1 {
            fp_ok = false;
            fp_note = "the image matches more than one board's fingerprint; give --board".into();
        }
        j.matched = matched.clone();
        j.checks.push(Check {
            id: "fingerprint",
            ok: fp_ok,
            detail: fp_note,
        });
    }
    Ok(j)
}

// --------------------------------------------------------------------------------- the import

fn compress_file(
    src: &Path,
    from: u64,
    len: u64,
    dst: &Path,
    cancel: &dyn Fn() -> bool,
) -> Result<(u64, String, String)> {
    struct HashWrite {
        f: std::fs::File,
        h: Sha256,
        n: u64,
    }
    impl Write for HashWrite {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            let k = self.f.write(b)?;
            self.h.update(&b[..k]);
            self.n += k as u64;
            Ok(k)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.f.flush()
        }
    }
    let mut r = std::fs::File::open(src)?;
    r.seek(SeekFrom::Start(from))?;
    let mut enc = zstd::stream::write::Encoder::new(
        HashWrite {
            f: std::fs::File::create(dst)?,
            h: Sha256::new(),
            n: 0,
        },
        3,
    )?;
    let mut raw = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut left = len;
    while left > 0 {
        if cancel() {
            return Err(Error::Cancelled);
        }
        let n = (left as usize).min(CHUNK);
        r.read_exact(&mut buf[..n])?;
        raw.update(&buf[..n]);
        enc.write_all(&buf[..n])?;
        left -= n as u64;
    }
    let w = enc.finish()?;
    w.f.sync_all()?;
    Ok((
        w.n,
        hex::encode(w.h.finalize()),
        hex::encode(raw.finalize()),
    ))
}

/// Brings a backup in. Everything is checked first; nothing is stored unless every check passes
/// (a `looks_stock` failure may be overridden with both flags and the right code).
pub fn import(
    lib: &Library,
    a: &ImportArgs,
    cancel: &dyn Fn() -> bool,
    mut on_bytes: impl FnMut(u64),
) -> Result<ImportReport> {
    let stamp = utc_stamp(crate::util::now_unix());
    let work = lib.staging_dir().join(format!(
        "import-{}-{}",
        stamp
            .chars()
            .filter(|c| c.is_ascii_digit() || *c == 'T')
            .collect::<String>(),
        std::process::id()
    ));
    std::fs::create_dir_all(&work)?;
    let r = import_in(lib, a, &work, &stamp, cancel, &mut on_bytes);
    let _ = std::fs::remove_dir_all(&work);
    r
}

fn import_in(
    lib: &Library,
    a: &ImportArgs,
    work: &Path,
    stamp: &str,
    cancel: &dyn Fn() -> bool,
    on_bytes: &mut dyn FnMut(u64),
) -> Result<ImportReport> {
    let b = a.boxdef;
    if !lib.root().exists() {
        return Err(Error::LibraryMissing("the library is not there".into()));
    }
    let tmp = work.join("tmp");
    std::fs::create_dir_all(&tmp)?;
    let mut l = if a.source.is_dir() {
        load_folder(a.source, b, &tmp, cancel)?
    } else {
        load_file(a.source, &tmp, cancel)?
    };
    let size = l.map.size();
    // The sibling checksum, before anything else is read at length.
    let mut sums: Vec<Check> = vec![];
    if !a.source.is_dir() {
        let given = sibling_sum(a.source);
        let have = match (&l.source_sha, given.is_some()) {
            (Some(s), _) => Some(s.clone()),
            (None, true) => Some(sha_hex_of(a.source, cancel)?),
            (None, false) => None,
        };
        if let (Some(g), Some(h)) = (&given, &have) {
            if g != h {
                return Err(Error::ImageBad(format!(
                    "checksums: the file's SHA-256 is {h} and the .sha256 next to it says {g}; nothing was kept"
                )));
            }
            l.source_sha = have.clone();
            sums.push(pass(
                "checksums",
                "its SHA-256 agrees with the .sha256 next to it",
            ));
        } else {
            sums.push(pass(
                "checksums",
                "no .sha256 given; its SHA-256 is computed and kept",
            ));
        }
    } else if let Ok(t) = std::fs::read_to_string(a.source.join("SHA256SUMS")) {
        for line in t.lines() {
            let mut w = line.split_whitespace();
            let (Some(h), Some(n)) = (w.next(), w.next()) else {
                continue;
            };
            let p = a.source.join(n.trim_start_matches('*'));
            if p.is_file() && p.parent() == Some(a.source) {
                let got = sha_hex_of(&p, cancel)?;
                if got != h.to_lowercase() {
                    return Err(Error::ImageBad(format!(
                        "checksums: {n} does not match SHA256SUMS; nothing was kept"
                    )));
                }
            }
        }
        sums.push(pass("checksums", "every file in SHA256SUMS agrees"));
    } else {
        sums.push(pass(
            "checksums",
            "no SHA256SUMS given; the files' SHA-256 are computed and kept",
        ));
    }

    let mut j = judge(&mut l, a, lib)?;
    j.checks.extend(sums);
    let identity = import_identity(&mut l.map, size);
    let code = identity.chars().take(8).collect::<String>();
    let outs: Vec<CheckOut> = j.checks.iter().map(CheckOut::from).collect();
    let failed: Vec<&Check> = j.checks.iter().filter(|c| !c.ok).collect();
    let mut overridden = vec![];
    if !failed.is_empty() {
        let all = failed
            .iter()
            .map(|c| format!("{}: {}", c.id, c.detail))
            .collect::<Vec<_>>()
            .join("; ");
        if failed.iter().any(|c| c.id != "looks_stock") {
            return Err(Error::ImageBad(format!(
                "{all} (nothing was kept; only looks_stock can ever be overridden)"
            )));
        }
        if j.overridable.is_empty() {
            return Err(Error::BackupUnexpected(format!(
                "{all} (this check cannot be overridden)"
            )));
        }
        let how = format!(
            "to bring it in anyway, give BOTH --i-understand-backup-unexpected AND --confirm-unexpected {code}"
        );
        match a.override_ {
            Some(o)
                if o.understood
                    && o.confirm_id.as_deref().map(|x| x.trim().to_lowercase())
                        == Some(code.clone()) =>
            {
                overridden = j.overridable.clone()
            }
            Some(o) if o.understood || o.confirm_id.is_some() => {
                return Err(Error::BackupUnexpected(format!(
                    "{all} (the override is not complete or the code is wrong; {how})"
                )));
            }
            _ => return Err(Error::BackupUnexpected(format!("{all} ({how})"))),
        }
    }

    // Which board this is the backup of.
    let mut board: Option<(String, &'static str)> = None;
    if let Some(k) = a.board {
        let k = crate::boardid::parse_key(k)?;
        if let Some(rec) = lib.board(&k)?
            && rec.box_id != b.id
        {
            return Err(Error::WrongBoard(format!(
                "{} is a {}, and this backup is of a {}",
                crate::boardid::shown(&k),
                rec.box_id,
                b.id
            )));
        }
        let by = if j.matched.contains(&k) {
            "fingerprint"
        } else {
            "person"
        };
        board = Some((k, by));
    } else if j.matched.len() == 1 {
        board = Some((j.matched[0].clone(), "fingerprint"));
    }

    // Store: split per partition, like our own backups.
    let folder = work.join("backup");
    std::fs::create_dir_all(&folder)?;
    let (parts, whole_sha, covers) = match &l.folder {
        None => {
            let plan = Plan::of_disk(&mut l.map);
            let (parts, whole) =
                backupfmt::split_image(&folder, &mut l.map, plan, cancel, &mut *on_bytes)?;
            (parts, whole, "disk")
        }
        Some(fp) => {
            let mut parts = vec![];
            let head_path = l.head_path.clone().unwrap();
            let (z, zs, rs) =
                compress_file(&head_path, 0, l.head_len, &folder.join(HEAD_FILE), cancel)?;
            parts.push(PartRecord {
                file: HEAD_FILE.into(),
                kind: "head".into(),
                number: 0,
                label: "head".into(),
                fs: String::new(),
                start_lba: 0,
                sectors: 0,
                extents: vec![Extent {
                    start: 0,
                    len: l.head_len,
                }],
                raw_size: l.head_len,
                raw_sha256: rs,
                size: z,
                sha256: zs,
            });
            on_bytes(l.head_len);
            for p in fp {
                let label: String = if p.name.is_empty() {
                    "part".into()
                } else {
                    p.name
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                        .take(16)
                        .collect()
                };
                let file = Plan::file_of(false, p.number, &label);
                let len = p.sectors * SECTOR as u64;
                let (z, zs, rs) = compress_file(&p.path, 0, len, &folder.join(&file), cancel)?;
                let mut s = vec![0u8; 4096.min(len) as usize];
                let (fs, _) = if l.map.read_at(p.first_lba * SECTOR as u64, &mut s).is_ok() {
                    backupcheck::sniff(&s)
                } else {
                    ("unknown", String::new())
                };
                parts.push(PartRecord {
                    file,
                    kind: "part".into(),
                    number: p.number,
                    label,
                    fs: fs.into(),
                    start_lba: p.first_lba,
                    sectors: p.sectors,
                    extents: vec![],
                    raw_size: len,
                    raw_sha256: rs,
                    size: z,
                    sha256: zs,
                });
                on_bytes(len);
            }
            // The "whole" of a partitions-only import: its parts' raw bytes in disk order.
            parts.sort_by_key(|p| {
                if p.is_head() {
                    0
                } else {
                    p.start_lba * SECTOR as u64
                }
            });
            let mut h = Sha256::new();
            for p in &parts {
                h.update(p.raw_sha256.as_bytes());
            }
            (parts, hex::encode(h.finalize()), "partitions")
        }
    };
    let source_sha = l.source_sha.clone().unwrap_or_else(|| {
        if l.folder.is_none() {
            whole_sha.clone()
        } else {
            String::new()
        }
    });
    let source_bytes = match (&l.raw_path, a.source.is_file()) {
        (_, true) => std::fs::metadata(a.source)?.len(),
        _ => size,
    };
    let rec = BackupRecord {
        format: 2,
        box_id: b.id.clone(),
        created_utc: stamp.to_string(),
        tool_version: env!("CARGO_PKG_VERSION").into(),
        identity: identity.clone(),
        disk_model: "imported".into(),
        file: String::new(),
        size: parts.iter().map(|p| p.size).sum(),
        sha256: wholedisk::parts_digest(&parts),
        uncompressed_size: size,
        uncompressed_sha256: whole_sha,
        note: IMPORT_NOTE.into(),
        parts,
        covers: covers.into(),
        origin: "imported".into(),
        source: Some(ImportSource {
            name: l.source_name.clone(),
            sha256: source_sha.clone(),
            bytes: source_bytes,
        }),
        overrides: if overridden.is_empty() {
            vec![]
        } else {
            vec![wholedisk::OverrideRecord {
                utc: stamp.to_string(),
                tool_version: env!("CARGO_PKG_VERSION").into(),
                failed_checks: overridden.clone(),
            }]
        },
    };
    wholedisk::write_record(&folder, &rec)?;
    // What was written, read back and checked against its record.
    wholedisk::verify_backup(&folder, cancel, |_| {})?;
    for t in &l.temps {
        let _ = std::fs::remove_file(t);
    }

    // Keep it: under its board, or in legacy/ until the person ties it to one.
    let name = format!(
        "{}-{}-{}",
        b.id,
        stamp
            .chars()
            .filter(|c| c.is_ascii_digit() || *c == 'T')
            .collect::<String>(),
        code
    );
    let legacy = lib.legacy_dir().join(&name);
    if legacy.exists() {
        return Err(Error::Settings(
            "this import is already in the library (same image, same moment)".into(),
        ));
    }
    std::fs::create_dir_all(lib.legacy_dir())?;
    std::fs::rename(&folder, &legacy).map_err(Error::Io)?;
    let info = adopt::LegacyInfo {
        kind: "stock".into(),
        box_id: b.id.clone(),
        identity: identity.clone(),
        adopted_utc: stamp.to_string(),
        copied: false,
        checksums_verified_utc: stamp.to_string(),
    };
    super::write_atomic(
        &legacy.join("legacy.json"),
        &serde_json::to_vec_pretty(&info).unwrap(),
    )?;
    let mut report = ImportReport {
        checks: outs,
        overridden,
        backup: name.clone(),
        board_key: None,
        bound_by: None,
        code,
        covers: covers.into(),
        bytes: size,
        stored_bytes: rec.size,
        source_sha256: source_sha,
        firmware: vec![],
    };
    if let Some((key, by)) = board {
        let (k, id) = adopt::bind_by(lib, &name, &key, by)?;
        lib.history(
            &k,
            json!({"event":"backup","backup":id,"kind":"stock","checks":"pass","origin":"imported","bound_by":by}),
        )?;
        report.board_key = Some(k.clone());
        report.bound_by = Some(by.into());
        report.backup = id;
        if let Some(r) = lib.board(&k)? {
            report.firmware = r.firmware.iter().map(|f| f.seed_name.clone()).collect();
        }
    }
    Ok(report)
}
