//! The published systems for a box (owner, 2026-12-28, D4): the GitHub releases of
//! `skyctl-space/nightbase` ("Nightbase only") and `skyctl-space/skyctl-os` ("SkyCtl OS",
//! Nightbase plus SkyCtl), listed, downloaded and checked against the SHA-256 the release
//! publishes. Nothing here writes to a disk.
//!
//! A release carries one bundle per box: an asset named `*<box id>*.tar` (the bundle of
//! [`crate::diskbundle`] or [`crate::bundle`]). Its checksum is the asset's GitHub `digest`
//! (`sha256:...`) or, failing that, the first word of a sibling asset `<name>.sha256`. A bundle
//! with no published checksum is listed with an empty `sha256` and is never downloaded.
//! A release with no bundle for the box is left out; no releases at all is an empty list.

use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// (system id, "owner/repo")
pub const SYSTEMS: [(&str, &str); 2] = [
    ("nightbase", "skyctl-space/nightbase"),
    ("skyctl-os", "skyctl-space/skyctl-os"),
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Release {
    /// `<system>/<tag>`: what `download` takes.
    pub id: String,
    /// `nightbase` or `skyctl-os`.
    pub system: String,
    pub repo: String,
    pub tag: String,
    pub title: String,
    pub version: String,
    pub published: String,
    pub asset: String,
    pub size: u64,
    pub sha256: String,
    pub url: String,
    pub prerelease: bool,
    /// The bundle is in the library's releases folder and its SHA-256 was checked (set by
    /// [`mark_downloaded`] and [`local`], never by [`parse`]).
    #[serde(default)]
    pub downloaded: bool,
    /// Where the downloaded copy is.
    #[serde(default)]
    pub path: Option<String>,
    /// Listed from the library only: GitHub did not list it (offline, or the release is gone).
    #[serde(default)]
    pub local_only: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ListError {
    pub system: String,
    pub code: String,
    pub message: String,
}

/// The API root; `SKYCTL_IMAGER_GITHUB_API` replaces it (tests, mirrors).
pub fn api_base() -> String {
    std::env::var("SKYCTL_IMAGER_GITHUB_API")
        .unwrap_or_else(|_| "https://api.github.com".into())
        .trim_end_matches('/')
        .to_string()
}

/// Reads one repository's `releases` JSON for a box. `fetch_sum` gets the text of a sibling
/// `.sha256` asset by URL.
pub fn parse(
    system: &str,
    repo: &str,
    box_id: &str,
    json: &Value,
    fetch_sum: &mut dyn FnMut(&str) -> Option<String>,
) -> Vec<Release> {
    let mut out = vec![];
    let Some(list) = json.as_array() else {
        return out;
    };
    for r in list {
        if r["draft"].as_bool().unwrap_or(false) {
            continue;
        }
        let Some(tag) = r["tag_name"].as_str() else {
            continue;
        };
        let assets = r["assets"].as_array().cloned().unwrap_or_default();
        let name_of = |a: &Value| a["name"].as_str().unwrap_or("").to_string();
        let Some(a) = assets.iter().find(|a| {
            let n = name_of(a);
            n.ends_with(".tar") && n.contains(box_id)
        }) else {
            continue;
        };
        let name = name_of(a);
        let mut sha = a["digest"]
            .as_str()
            .and_then(|d| d.strip_prefix("sha256:"))
            .unwrap_or("")
            .to_lowercase();
        if sha.is_empty()
            && let Some(s) = assets
                .iter()
                .find(|x| name_of(x) == format!("{name}.sha256"))
            && let Some(u) = s["browser_download_url"].as_str()
            && let Some(text) = fetch_sum(u)
        {
            sha = text.split_whitespace().next().unwrap_or("").to_lowercase();
        }
        if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
            sha.clear();
        }
        out.push(Release {
            id: format!("{system}/{tag}"),
            system: system.into(),
            repo: repo.into(),
            tag: tag.into(),
            title: r["name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or(tag)
                .into(),
            version: tag.trim_start_matches('v').into(),
            published: r["published_at"].as_str().unwrap_or("").into(),
            asset: name,
            size: a["size"].as_u64().unwrap_or(0),
            sha256: sha,
            url: a["browser_download_url"].as_str().unwrap_or("").into(),
            prerelease: r["prerelease"].as_bool().unwrap_or(false),
            downloaded: false,
            path: None,
            local_only: false,
        });
    }
    out
}

fn agent() -> ureq::Agent {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(600)))
        .build()
        .into()
}

fn get_text(url: &str, limit: u64) -> Result<String> {
    let mut resp = agent()
        .get(url)
        .header("User-Agent", "skyctl-imager")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| Error::Network(format!("{url}: {e}")))?;
    resp.body_mut()
        .with_config()
        .limit(limit)
        .read_to_string()
        .map_err(|e| Error::Network(format!("{url}: {e}")))
}

/// Every system's releases for a box. A repository that cannot be reached is an entry of the
/// second list, never an error: the other one is still shown, and "Use a file" still works.
pub fn list(box_id: &str) -> (Vec<Release>, Vec<ListError>) {
    let (mut all, mut errs) = (vec![], vec![]);
    for (system, repo) in SYSTEMS {
        let url = format!("{}/repos/{repo}/releases?per_page=30", api_base());
        match get_text(&url, 8 << 20).and_then(|t| {
            serde_json::from_str::<Value>(&t).map_err(|e| Error::Network(format!("{url}: {e}")))
        }) {
            Ok(v) => all.extend(parse(system, repo, box_id, &v, &mut |u| {
                get_text(u, 4096).ok()
            })),
            Err(e) => errs.push(ListError {
                system: system.into(),
                code: e.code().into(),
                message: e.to_string(),
            }),
        }
    }
    (all, errs)
}

/// Where a release's bundle is kept: `<releases dir>/<system>-<tag>-<asset>`.
pub fn dest(dir: &Path, r: &Release) -> PathBuf {
    let safe: String = format!("{}-{}-{}", r.system, r.tag, r.asset)
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    dir.join(safe)
}

pub fn sha_of(path: &Path, cancel: &dyn Fn() -> bool) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; crate::util::CHUNK];
    loop {
        if cancel() {
            return Err(Error::Cancelled);
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

/// What is kept next to a downloaded bundle (`<bundle>.release.json`): the release as it was
/// listed, and the size and modification time of the file when its SHA-256 was checked. With it
/// the library lists its releases offline, and a 700 MB file is hashed again only when it changed.
#[derive(Serialize, Deserialize)]
struct Sidecar {
    release: Release,
    file_size: u64,
    file_mtime_ns: u128,
}

fn sidecar_path(bundle: &Path) -> PathBuf {
    let mut n = bundle.as_os_str().to_owned();
    n.push(".release.json");
    PathBuf::from(n)
}

fn stamp(path: &Path) -> Option<(u64, u128)> {
    let m = std::fs::metadata(path).ok()?;
    let t = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some((m.len(), t))
}

fn write_sidecar(bundle: &Path, r: &Release) {
    let Some((file_size, file_mtime_ns)) = stamp(bundle) else {
        return;
    };
    let mut release = r.clone();
    release.downloaded = false;
    release.path = None;
    release.local_only = false;
    let sc = Sidecar {
        release,
        file_size,
        file_mtime_ns,
    };
    let sp = sidecar_path(bundle);
    if let Ok(b) = serde_json::to_vec_pretty(&sc) {
        let tmp = sp.with_extension("tmp");
        if std::fs::write(&tmp, b).is_ok() {
            let _ = std::fs::rename(&tmp, &sp);
        }
    }
}

/// Is this bundle a complete, checked copy of a release with this SHA-256? Believes the sidecar
/// when the file's size and modification time are the ones recorded; otherwise hashes it (and
/// records the result when it matches).
fn is_verified(bundle: &Path, r: &Release, cancel: &dyn Fn() -> bool) -> bool {
    if r.sha256.is_empty() || !bundle.is_file() {
        return false;
    }
    let sc: Option<Sidecar> = std::fs::read(sidecar_path(bundle))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    if let (Some(sc), Some((sz, mt))) = (&sc, stamp(bundle))
        && sc.release.sha256 == r.sha256
        && sc.file_size == sz
        && sc.file_mtime_ns == mt
    {
        return true;
    }
    if sha_of(bundle, cancel).is_ok_and(|s| s == r.sha256) {
        write_sidecar(bundle, r);
        return true;
    }
    false
}

/// Marks the listed releases that are already in the library (`downloaded`, `path`).
pub fn mark_downloaded(rels: &mut [Release], dir: &Path, cancel: &dyn Fn() -> bool) {
    for r in rels.iter_mut() {
        let p = dest(dir, r);
        if is_verified(&p, r, cancel) {
            r.downloaded = true;
            r.path = Some(p.to_string_lossy().into_owned());
        }
    }
}

/// The checked bundles of this box in the library's releases folder, read from the sidecars:
/// works offline. A bundle that changed since it was checked and no longer matches is left out.
pub fn local(dir: &Path, box_id: &str, cancel: &dyn Fn() -> bool) -> Vec<Release> {
    let mut out = vec![];
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    let mut names: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    names.sort();
    for sp in names {
        let Some(n) = sp.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(base) = n.strip_suffix(".release.json") else {
            continue;
        };
        let Some(sc) = std::fs::read(&sp)
            .ok()
            .and_then(|b| serde_json::from_slice::<Sidecar>(&b).ok())
        else {
            continue;
        };
        let mut r = sc.release;
        if !r.asset.contains(box_id) {
            continue;
        }
        let bundle = dir.join(base);
        if dest(dir, &r) != bundle || !is_verified(&bundle, &r, cancel) {
            continue;
        }
        r.downloaded = true;
        r.local_only = true;
        r.path = Some(bundle.to_string_lossy().into_owned());
        out.push(r);
    }
    out
}

/// One transfer of a bundle into `part`: continues it with a Range request when `part` already
/// holds a start of it and the server answers 206 for that very offset; otherwise starts over.
/// Returns whether it resumed.
fn fetch(
    r: &Release,
    part: &Path,
    cancel: &dyn Fn() -> bool,
    on_progress: &mut dyn FnMut(u64, u64),
    allow_resume: bool,
) -> Result<bool> {
    let have = if allow_resume {
        std::fs::metadata(part).map(|m| m.len()).unwrap_or(0)
    } else {
        0
    };
    let have = if have >= r.size { 0 } else { have };
    let mut req = agent().get(&r.url).header("User-Agent", "skyctl-imager");
    if have > 0 {
        req = req.header("Range", format!("bytes={have}-"));
    }
    let resp = match req.call() {
        Ok(x) => x,
        // The part is not what the server has: start over.
        Err(ureq::Error::StatusCode(416)) if have > 0 => {
            let _ = std::fs::remove_file(part);
            return fetch(r, part, cancel, on_progress, false);
        }
        Err(e) => return Err(Error::Network(format!("{}: {e}", r.url))),
    };
    let resumed = have > 0
        && resp.status().as_u16() == 206
        && resp
            .headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with(&format!("bytes {have}-")));
    let mut done = if resumed { have } else { 0 };
    let total = resp
        .body()
        .content_length()
        .map(|l| l + done)
        .unwrap_or(r.size)
        .max(1);
    let mut rd = resp
        .into_body()
        .into_with_config()
        .limit(r.size.saturating_sub(done) + 1)
        .reader();
    let mut f = if resumed {
        std::fs::OpenOptions::new().append(true).open(part)?
    } else {
        std::fs::File::create(part)?
    };
    let mut buf = vec![0u8; 256 * 1024];
    on_progress(done, total);
    loop {
        if cancel() {
            return Err(Error::Cancelled);
        }
        let n = rd.read(&mut buf).map_err(|e| {
            if e.to_string().contains("larger than") {
                Error::ImageBad(format!("{} is larger than the release says", r.asset))
            } else {
                Error::Network(format!("{}: {e}", r.url))
            }
        })?;
        if n == 0 {
            break;
        }
        f.write_all(&buf[..n])?;
        done += n as u64;
        on_progress(done, total);
    }
    f.sync_all()?;
    Ok(resumed)
}

/// Downloads a release's bundle into `dir` and checks its SHA-256 (a copy already there that
/// matches is reused, `reused` true). `on_progress(done, total)`. An interrupted transfer leaves
/// its `.part` file, and the next call continues it when the server allows a Range request. The
/// file is put in place only after the check of the WHOLE file; a wrong or unpublished checksum
/// is `image_bad`.
pub fn download(
    r: &Release,
    dir: &Path,
    cancel: &dyn Fn() -> bool,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<(PathBuf, bool)> {
    if r.sha256.is_empty() {
        return Err(Error::ImageBad(format!(
            "{} publishes no SHA-256 for {}: it is not downloaded",
            r.id, r.asset
        )));
    }
    std::fs::create_dir_all(dir)?;
    let path = dest(dir, r);
    if is_verified(&path, r, cancel) {
        on_progress(r.size, r.size);
        return Ok((path, true));
    }
    let part = path.with_extension("part");
    let mut resumed = fetch(r, &part, cancel, on_progress, true).inspect_err(|e| {
        // A dropped connection or a cancel keeps what arrived, to continue from; anything else does not.
        if !matches!(e, Error::Network(_) | Error::Cancelled) {
            let _ = std::fs::remove_file(&part);
        }
    })?;
    let mut sum = sha_of(&part, cancel)?;
    if sum != r.sha256 && resumed {
        // A continued part that does not add up: once more, from the start.
        let _ = std::fs::remove_file(&part);
        resumed = fetch(r, &part, cancel, on_progress, false).inspect_err(|e| {
            if !matches!(e, Error::Network(_) | Error::Cancelled) {
                let _ = std::fs::remove_file(&part);
            }
        })?;
        let _ = resumed;
        sum = sha_of(&part, cancel)?;
    }
    if sum != r.sha256 {
        let _ = std::fs::remove_file(&part);
        return Err(Error::ImageBad(format!(
            "{} does not match the SHA-256 the release publishes",
            r.asset
        )));
    }
    std::fs::rename(&part, &path)?;
    write_sidecar(&path, r);
    Ok((path, false))
}
