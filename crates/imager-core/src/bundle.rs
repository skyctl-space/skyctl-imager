//! Image bundles: a folder or a `.tar` holding `manifest.json` and the images (optionally
//! zstd-compressed). The manifest says which partitions the bundle fills; the tool assumes
//! nothing beyond the box definition's allow-list. A bare `.img` without a manifest is refused:
//! the tool could not know where it goes. Every part's SHA-256 (of the bytes that will
//! be written) must match before anything is written ([`verify`]).
//!
//! Signatures: `manifest.json.sig` next to the manifest is checked against the built-in public key
//! when [`verify`] starts (see [`crate::manifestsig`]); with no key built in the bundle is an
//! "unsigned build" and only its checksums are checked.

use crate::boxdef::BoxDef;
use crate::manifestsig::{self, Evidence, SigState};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub const MANIFEST: &str = "manifest.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundleManifest {
    pub format: u32,
    pub box_id: String,
    /// `skyctl`, `base` or `other`.
    pub kind: String,
    pub title: String,
    pub version: String,
    #[serde(default)]
    pub base_version: String,
    pub parts: Vec<BundlePart>,
    /// The bundle expects the person's settings in the box's seed partition (`flash --settings`).
    #[serde(default)]
    pub seed: bool,
    #[serde(default)]
    pub signature: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundlePart {
    /// The partition it goes to: one of the box's write allow-list, but never the partition
    /// that is erased at every flash or the seed's.
    pub partition: String,
    pub file: String,
    /// `none` or `zstd`.
    #[serde(default = "none")]
    pub compression: String,
    /// Bytes written (after decompression).
    pub size: u64,
    /// SHA-256 of the bytes written.
    pub sha256: String,
}

fn none() -> String {
    "none".into()
}

#[derive(Debug, Clone)]
enum Source {
    Dir(PathBuf),
    Tar(PathBuf),
}

#[derive(Debug, Clone)]
pub struct Bundle {
    source: Source,
    pub manifest: BundleManifest,
    /// The manifest's bytes and its signature file, for [`verify`].
    evidence: Evidence,
}

impl Bundle {
    pub fn open(path: &Path) -> Result<Bundle> {
        if path.is_dir() {
            let raw = std::fs::read(path.join(MANIFEST))
                .map_err(|_| Error::ImageBad("no manifest.json in the folder".into()))?;
            let manifest = parse(&raw)?;
            let signature = std::fs::read(path.join(manifestsig::SIG_NAME)).ok();
            return Ok(Bundle {
                source: Source::Dir(path.to_path_buf()),
                manifest,
                evidence: Evidence {
                    manifest: raw,
                    signature,
                },
            });
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if name.ends_with(".tar") {
            let mut ar = tar::Archive::new(std::fs::File::open(path)?);
            let (mut raw, mut signature) = (None, None);
            for e in ar.entries()? {
                let mut e = e?;
                let name = e.path()?.to_string_lossy().into_owned();
                if name == MANIFEST || name == manifestsig::SIG_NAME {
                    let mut b = Vec::new();
                    (&mut e).take(1 << 20).read_to_end(&mut b)?;
                    if name == MANIFEST {
                        raw = Some(b);
                    } else {
                        signature = Some(b);
                    }
                }
            }
            let raw = raw.ok_or_else(|| Error::ImageBad("the .tar has no manifest.json".into()))?;
            let manifest = parse(&raw)?;
            return Ok(Bundle {
                source: Source::Tar(path.to_path_buf()),
                manifest,
                evidence: Evidence {
                    manifest: raw,
                    signature,
                },
            });
        }
        Err(Error::ImageBad(
            "a bare image without a manifest is refused: the tool cannot know where it goes".into(),
        ))
    }

    /// The bytes to write for a part (decompressed).
    pub fn open_part(&self, part: &BundlePart) -> Result<Box<dyn Read + Send>> {
        let raw: Box<dyn Read + Send> = match &self.source {
            Source::Dir(d) => Box::new(std::fs::File::open(d.join(&part.file))?),
            Source::Tar(p) => {
                let mut ar = tar::Archive::new(std::fs::File::open(p)?);
                let mut found = None;
                for e in ar.entries()? {
                    let e = e?;
                    if e.path()?.to_string_lossy() == part.file {
                        found = Some((e.raw_file_position(), e.size()));
                        break;
                    }
                }
                let (pos, len) = found.ok_or_else(|| {
                    Error::ImageBad(format!("{} is missing from the bundle", part.file))
                })?;
                let mut f = std::fs::File::open(p)?;
                f.seek(SeekFrom::Start(pos))?;
                Box::new(f.take(len))
            }
        };
        Ok(match part.compression.as_str() {
            "none" => raw,
            "zstd" => Box::new(zstd::stream::read::Decoder::new(raw)?),
            c => return Err(Error::ImageBad(format!("unknown compression {c}"))),
        })
    }

    pub fn total_bytes(&self) -> u64 {
        self.manifest.parts.iter().map(|p| p.size).sum()
    }
}

fn parse(raw: &[u8]) -> Result<BundleManifest> {
    let m: BundleManifest =
        serde_json::from_slice(raw).map_err(|e| Error::ImageBad(format!("manifest.json: {e}")))?;
    if m.format != 1 {
        return Err(Error::ImageBad("unknown bundle format".into()));
    }
    Ok(m)
}

/// A bundle whose every part was just read and matched its SHA-256. Only [`verify`] makes one.
#[derive(Debug, Clone)]
pub struct VerifiedBundle {
    bundle: Bundle,
    /// What the signature check found.
    pub signature: SigState,
}

impl VerifiedBundle {
    pub fn bundle(&self) -> &Bundle {
        &self.bundle
    }
}

/// The partitions a bundle may fill: the allow-list without the erased one and the seed's.
pub fn fillable(b: &BoxDef) -> Vec<&str> {
    b.write_allow
        .iter()
        .map(|s| s.as_str())
        .filter(|p| {
            !b.erase_on_flash.iter().any(|e| e == p) && b.seed_partition.as_deref() != Some(*p)
        })
        .collect()
}

/// Checks a bundle against the box: its parts go only to partitions the box lets a bundle fill,
/// file names are plain, and every part's bytes match their size and SHA-256.
pub fn verify(
    bundle: &Bundle,
    b: &BoxDef,
    cancel: &dyn Fn() -> bool,
    on_bytes: impl FnMut(u64),
) -> Result<VerifiedBundle> {
    // The signature first: a bundle that is refused is not read for minutes before it is.
    let signature = manifestsig::check(&bundle.evidence)?;
    verify_checksums(bundle, b, cancel, on_bytes, signature)
}

/// [`verify`] with an explicit key (the tests make one in memory).
pub fn verify_keyed(
    bundle: &Bundle,
    b: &BoxDef,
    cancel: &dyn Fn() -> bool,
    on_bytes: impl FnMut(u64),
    key: Option<&ed25519_dalek::VerifyingKey>,
    allow_unsigned: bool,
) -> Result<VerifiedBundle> {
    let signature = manifestsig::check_with(key, &bundle.evidence, allow_unsigned)?;
    verify_checksums(bundle, b, cancel, on_bytes, signature)
}

fn verify_checksums(
    bundle: &Bundle,
    b: &BoxDef,
    cancel: &dyn Fn() -> bool,
    mut on_bytes: impl FnMut(u64),
    signature: SigState,
) -> Result<VerifiedBundle> {
    let m = &bundle.manifest;
    if m.box_id != b.id {
        return Err(Error::ImageBad(format!(
            "this image is for another box ({})",
            m.box_id
        )));
    }
    let allowed = fillable(b);
    if m.parts.is_empty() {
        return Err(Error::ImageBad("the image fills no partition".into()));
    }
    if m.seed && b.seed_partition.is_none() {
        return Err(Error::ImageBad(
            "the image wants a seed this box has no place for".into(),
        ));
    }
    let mut seen = Vec::new();
    for p in &m.parts {
        if !allowed.contains(&p.partition.as_str()) {
            return Err(Error::ImageBad(format!(
                "the image wants to write {}: a bundle may fill only {}",
                p.partition,
                allowed.join(", ")
            )));
        }
        if seen.contains(&p.partition) {
            return Err(Error::ImageBad(format!("{} appears twice", p.partition)));
        }
        seen.push(p.partition.clone());
        if p.file.is_empty()
            || p.file.contains('/')
            || p.file.contains('\\')
            || p.file.starts_with('.')
        {
            return Err(Error::ImageBad(
                "a file name in the manifest is not plain".into(),
            ));
        }
        if p.size == 0 || p.size % crate::gpt::SECTOR as u64 != 0 {
            return Err(Error::ImageBad(format!(
                "{} is not a whole number of sectors",
                p.file
            )));
        }
    }
    for p in &m.parts {
        let mut r = bundle.open_part(p)?;
        let mut h = Sha256::new();
        let mut n = 0u64;
        let mut buf = vec![0u8; crate::util::CHUNK];
        loop {
            if cancel() {
                return Err(Error::Cancelled);
            }
            let k = r
                .read(&mut buf)
                .map_err(|e| Error::ImageBad(format!("{}: {e}", p.file)))?;
            if k == 0 {
                break;
            }
            h.update(&buf[..k]);
            n += k as u64;
            on_bytes(k as u64);
        }
        if n != p.size {
            return Err(Error::ImageBad(format!(
                "{} has {n} bytes, the manifest says {}",
                p.file, p.size
            )));
        }
        if hex::encode(h.finalize()) != p.sha256.to_lowercase() {
            return Err(Error::ImageBad(format!(
                "{} does not match its SHA-256",
                p.file
            )));
        }
    }
    Ok(VerifiedBundle {
        bundle: bundle.clone(),
        signature,
    })
}

/// Writes a bundle folder (the simulator's catalogue and the tests).
pub fn write_dir(
    dir: &Path,
    box_id: &str,
    kind: &str,
    title: &str,
    version: &str,
    base: &str,
    parts: &[(&str, &str, Vec<u8>, bool)],
) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut mparts = Vec::new();
    for (partition, file, data, compress) in parts {
        let on_disk = if *compress {
            zstd::encode_all(&data[..], 3)?
        } else {
            data.clone()
        };
        std::fs::write(dir.join(file), on_disk)?;
        mparts.push(BundlePart {
            partition: partition.to_string(),
            file: file.to_string(),
            compression: if *compress {
                "zstd".into()
            } else {
                "none".into()
            },
            size: data.len() as u64,
            sha256: hex::encode(Sha256::digest(data)),
        });
    }
    let m = BundleManifest {
        format: 1,
        box_id: box_id.into(),
        kind: kind.into(),
        title: title.into(),
        version: version.into(),
        base_version: base.into(),
        parts: mparts,
        signature: None,
        seed: false,
    };
    std::fs::write(dir.join(MANIFEST), serde_json::to_vec_pretty(&m).unwrap())?;
    Ok(())
}
