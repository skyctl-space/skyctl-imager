//! Nightbase's whole-disk bundle (its `rpi` flavour): a folder with `manifest.json` and one
//! zstd-compressed GPT disk image (`*.img.zst`). The manifest (Nightbase's `manifest_version` 1,
//! made by `build/make-manifest.py`) says which box the image is for, how it is installed
//! (`install.method`, `requires_full_backup`, `opens_case`), the image's checksums and
//! partitions, and where the first-boot seed goes (`seed.offset_bytes`). This module reads it,
//! accepts only what the box definition allows, and checks every byte before anything is written:
//! the compressed file's SHA-256 and size, the decompressed image's SHA-256 and size, and that
//! the image's own partition table says what the manifest says.
//!
//! There is no signature yet (`"signature": null`); nothing is signature-checked.

use crate::boxdef::BoxDef;
use crate::gpt::{Gpt, SECTOR};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};

pub const MANIFEST: &str = "manifest.json";

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DiskManifest {
    pub manifest_version: u32,
    pub bundle: BundleInfo,
    #[serde(rename = "box")]
    pub box_info: BoxInfo,
    pub write: WriteInfo,
    pub seed: SeedInfo,
    #[serde(default)]
    pub signature: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct BundleInfo {
    pub name: String,
    #[serde(default)]
    pub layer: String,
    #[serde(default)]
    pub flavour: String,
    /// The box id.
    #[serde(rename = "box")]
    pub box_id: String,
    #[serde(default)]
    pub release_name: String,
    pub version: String,
    #[serde(default)]
    pub verified_on_hardware: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct BoxInfo {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub min_storage_gb: u64,
    #[serde(default)]
    pub install: Install,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Install {
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub requires_full_backup: bool,
    #[serde(default)]
    pub opens_case: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct WriteInfo {
    pub kind: String,
    pub file: String,
    pub compression: String,
    pub size: u64,
    pub sha256: String,
    pub uncompressed_size: u64,
    pub uncompressed_sha256: String,
    pub partition_table: String,
    pub partitions: Vec<DiskPart>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DiskPart {
    #[serde(default)]
    pub role: String,
    pub name: String,
    pub offset_bytes: u64,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SeedInfo {
    pub partition: String,
    pub offset_bytes: u64,
    pub size_bytes: u64,
}

/// True when the path holds a Nightbase whole-disk manifest (as opposed to the partition-bundle
/// format of the RK3568).
pub fn looks_like(path: &Path) -> bool {
    let m = manifest_path(path);
    std::fs::read(m)
        .ok()
        .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
        .is_some_and(|v| v.get("manifest_version").is_some())
}

fn manifest_path(path: &Path) -> PathBuf {
    if path.is_dir() {
        path.join(MANIFEST)
    } else {
        path.to_path_buf()
    }
}

#[derive(Debug, Clone)]
pub struct DiskBundle {
    dir: PathBuf,
    pub manifest: DiskManifest,
}

impl DiskBundle {
    pub fn open(path: &Path) -> Result<DiskBundle> {
        let mp = manifest_path(path);
        let raw = std::fs::read(&mp)
            .map_err(|_| Error::ImageBad(format!("no {MANIFEST} at {}", path.display())))?;
        let manifest: DiskManifest = serde_json::from_slice(&raw)
            .map_err(|e| Error::ImageBad(format!("{MANIFEST}: {e}")))?;
        if manifest.manifest_version != 1 {
            return Err(Error::ImageBad("unknown manifest_version".into()));
        }
        let dir = mp
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        Ok(DiskBundle { dir, manifest })
    }

    pub fn title(&self) -> String {
        format!(
            "{} ({})",
            self.manifest.bundle.release_name, self.manifest.bundle.version
        )
    }

    pub fn image_bytes(&self) -> u64 {
        self.manifest.write.uncompressed_size
    }

    /// Bytes `verify` reads (the file once, then the image once): its progress total.
    pub fn verify_bytes(&self) -> u64 {
        self.manifest.write.size + self.manifest.write.uncompressed_size
    }

    /// The decompressed image.
    pub fn open_image(&self) -> Result<Box<dyn Read + Send>> {
        let f = std::fs::File::open(self.dir.join(&self.manifest.write.file))?;
        Ok(match self.manifest.write.compression.as_str() {
            "none" => Box::new(f),
            "zstd" => Box::new(zstd::stream::read::Decoder::new(f)?),
            c => return Err(Error::ImageBad(format!("unknown compression {c}"))),
        })
    }
}

/// A bundle whose files were read and matched. Only [`verify`] makes one.
#[derive(Debug, Clone)]
pub struct VerifiedDiskBundle {
    bundle: DiskBundle,
}

impl VerifiedDiskBundle {
    pub fn bundle(&self) -> &DiskBundle {
        &self.bundle
    }
}

/// Whether the box needs a full backup before a write: its definition says so, or the bundle
/// does. A bundle can only add this rule, never remove it.
pub fn needs_backup(b: &BoxDef, m: &DiskManifest) -> bool {
    b.requires_backup || m.box_info.install.requires_full_backup
}

/// Checks the manifest against the box, then every checksum. `on_bytes` gets the bytes read.
pub fn verify(
    bundle: &DiskBundle,
    b: &BoxDef,
    cancel: &dyn Fn() -> bool,
    mut on_bytes: impl FnMut(u64),
) -> Result<VerifiedDiskBundle> {
    let m = &bundle.manifest;
    let w = &m.write;
    if m.bundle.box_id != b.id || m.box_info.id != b.id {
        return Err(Error::ImageBad(format!(
            "this image is for another box ({})",
            m.box_info.id
        )));
    }
    let method = match b.transport.as_ref().map(|t| t.kind.as_str()) {
        Some("rpiboot") => "rpiboot-usb-disk",
        _ => "block-device",
    };
    if m.box_info.install.method != method {
        return Err(Error::ImageBad(format!(
            "this image is installed by {:?}, this box by {method:?}",
            m.box_info.install.method
        )));
    }
    if w.kind != "disk-image" || w.partition_table != "gpt" {
        return Err(Error::ImageBad(
            "only a GPT disk image can be written".into(),
        ));
    }
    if w.file.is_empty() || w.file.contains('/') || w.file.contains('\\') || w.file.starts_with('.')
    {
        return Err(Error::ImageBad(
            "the image's file name in the manifest is not plain".into(),
        ));
    }
    if !matches!(w.compression.as_str(), "zstd" | "none") {
        return Err(Error::ImageBad(format!(
            "unknown compression {}",
            w.compression
        )));
    }
    if w.uncompressed_size == 0 || !w.uncompressed_size.is_multiple_of(SECTOR as u64) {
        return Err(Error::ImageBad(
            "the image is not a whole number of sectors".into(),
        ));
    }
    if w.partitions.is_empty() {
        return Err(Error::ImageBad("the image lists no partitions".into()));
    }
    let mut sorted: Vec<&DiskPart> = w.partitions.iter().collect();
    sorted.sort_by_key(|p| p.offset_bytes);
    for (i, p) in sorted.iter().enumerate() {
        if p.offset_bytes % SECTOR as u64 != 0
            || p.size_bytes % SECTOR as u64 != 0
            || p.size_bytes == 0
        {
            return Err(Error::ImageBad(format!(
                "partition {} is not whole sectors",
                p.name
            )));
        }
        if p.offset_bytes
            .checked_add(p.size_bytes)
            .is_none_or(|e| e > w.uncompressed_size)
        {
            return Err(Error::ImageBad(format!(
                "partition {} lies outside the image",
                p.name
            )));
        }
        if i > 0 && sorted[i - 1].offset_bytes + sorted[i - 1].size_bytes > p.offset_bytes {
            return Err(Error::ImageBad(format!(
                "partitions {} and {} overlap",
                sorted[i - 1].name,
                p.name
            )));
        }
    }
    let seed_part = w
        .partitions
        .iter()
        .find(|p| p.name == m.seed.partition)
        .ok_or_else(|| Error::ImageBad("the seed's partition is not in the image".into()))?;
    if seed_part.offset_bytes != m.seed.offset_bytes || seed_part.size_bytes != m.seed.size_bytes {
        return Err(Error::ImageBad(
            "the seed's place does not match its partition".into(),
        ));
    }

    // Pass 1: the file as it is.
    let mut f = std::fs::File::open(bundle.dir.join(&w.file))
        .map_err(|e| Error::ImageBad(format!("{}: {e}", w.file)))?;
    let mut h = Sha256::new();
    let mut n = 0u64;
    let mut buf = vec![0u8; crate::util::CHUNK];
    loop {
        if cancel() {
            return Err(Error::Cancelled);
        }
        let k = f.read(&mut buf)?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        n += k as u64;
        on_bytes(k as u64);
    }
    if n != w.size {
        return Err(Error::ImageBad(format!(
            "{} has {n} bytes, the manifest says {}",
            w.file, w.size
        )));
    }
    if hex::encode(h.finalize()) != w.sha256.to_lowercase() {
        return Err(Error::ImageBad(format!(
            "{} does not match its SHA-256",
            w.file
        )));
    }

    // Pass 2: the image it holds.
    let mut r = bundle.open_image()?;
    let mut h = Sha256::new();
    let mut n = 0u64;
    let mut head = Vec::with_capacity(34 * SECTOR);
    loop {
        if cancel() {
            return Err(Error::Cancelled);
        }
        let k = read_some(&mut *r, &mut buf)
            .map_err(|e| Error::ImageBad(format!("{}: {e}", w.file)))?;
        if k == 0 {
            break;
        }
        if head.len() < 34 * SECTOR {
            let take = (34 * SECTOR - head.len()).min(k);
            head.extend_from_slice(&buf[..take]);
        }
        h.update(&buf[..k]);
        n += k as u64;
        on_bytes(k as u64);
    }
    if n != w.uncompressed_size {
        return Err(Error::ImageBad(format!(
            "the image has {n} bytes, the manifest says {}",
            w.uncompressed_size
        )));
    }
    if hex::encode(h.finalize()) != w.uncompressed_sha256.to_lowercase() {
        return Err(Error::ImageBad(
            "the image does not match its SHA-256".into(),
        ));
    }

    // The image's own partition table says what the manifest says.
    if head.len() < 34 * SECTOR {
        return Err(Error::ImageBad(
            "the image is too short to hold a partition table".into(),
        ));
    }
    let gpt = Gpt::read(&mut |lba, out| {
        let o = lba as usize * SECTOR;
        out.copy_from_slice(&head[o..o + out.len()]);
        Ok(())
    })
    .map_err(|e| Error::ImageBad(format!("the image's partition table: {e}")))?;
    for p in &w.partitions {
        let g = gpt
            .find(&p.name)
            .ok_or_else(|| Error::ImageBad(format!("the image has no partition {}", p.name)))?;
        if g.first_lba * SECTOR as u64 != p.offset_bytes || g.bytes() != p.size_bytes {
            return Err(Error::ImageBad(format!(
                "partition {} is not where the manifest says",
                p.name
            )));
        }
    }
    Ok(VerifiedDiskBundle {
        bundle: bundle.clone(),
    })
}

fn read_some(r: &mut dyn Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut got = 0;
    while got < buf.len() {
        let n = r.read(&mut buf[got..])?;
        if n == 0 {
            break;
        }
        got += n;
    }
    Ok(got)
}

/// Writes a bundle folder in Nightbase's format: for the tests and the simulator's catalogue.
/// `parts` are (name, offset_bytes, size_bytes, content): the content is placed at the offset
/// of the image of `total_bytes`; the partition table is built to match.
#[allow(clippy::too_many_arguments)] // a test and simulator helper that spells out a whole bundle
pub fn write_dir(
    dir: &Path,
    box_id: &str,
    method: &str,
    requires_backup: bool,
    version: &str,
    total_bytes: u64,
    parts: &[(&str, u64, u64, Vec<u8>)],
    seed: &str,
) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let sectors = total_bytes / SECTOR as u64;
    let table: Vec<(&str, u64, u64)> = parts
        .iter()
        .map(|(n, o, s, _)| (*n, o / SECTOR as u64, s / SECTOR as u64))
        .collect();
    let mut img = vec![0u8; total_bytes as usize];
    let gpt = crate::gpt::build(*b"TEST-DISK-IMG-01", sectors, &table);
    img[..gpt.len()].copy_from_slice(&gpt);
    for (_, o, _, data) in parts {
        let o = *o as usize;
        img[o..o + data.len()].copy_from_slice(data);
    }
    let file = format!("nightbase-rpi-{box_id}-{version}.img");
    let z = zstd::encode_all(&img[..], 3)?;
    std::fs::write(dir.join(format!("{file}.zst")), &z)?;
    let seed_part = parts
        .iter()
        .find(|p| p.0 == seed)
        .expect("a seed partition");
    let m = serde_json::json!({
        "manifest_version": 1,
        "bundle": {"name": "nightbase", "layer": "base", "flavour": "rpi", "box": box_id, "release_name": format!("nightbase-rpi-{box_id}-{version}"), "version": version, "commit": "test", "verified_on_hardware": false, "own_kernel": false},
        "box": {"id": box_id, "name": box_id, "min_storage_gb": 8, "install": {"method": method, "requires_full_backup": requires_backup, "opens_case": method == "rpiboot-usb-disk"}},
        "write": {
            "kind": "disk-image", "file": format!("{file}.zst"), "compression": "zstd",
            "size": z.len(), "sha256": hex::encode(Sha256::digest(&z)),
            "uncompressed_size": total_bytes, "uncompressed_sha256": hex::encode(Sha256::digest(&img)),
            "partition_table": "gpt",
            "partitions": parts.iter().map(|(n, o, s, _)| serde_json::json!({"role": n, "name": n, "offset_bytes": o, "size_bytes": s})).collect::<Vec<_>>(),
        },
        "seed": {"partition": seed, "offset_bytes": seed_part.1, "size_bytes": seed_part.2, "format": "docs/seed-format.md", "firmware_from_backup": []},
        "files": [], "signature": null
    });
    std::fs::write(dir.join(MANIFEST), serde_json::to_vec_pretty(&m).unwrap())?;
    Ok(())
}
