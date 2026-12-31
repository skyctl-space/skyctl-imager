//! `releases` and `download`: the published systems (see `skyctl_imager_core::releases`).

use crate::out::Out;
use serde_json::json;
use skyctl_imager_core::releases as core;
use skyctl_imager_core::{Error, Result};
use std::path::Path;

/// `--dir` first, then the library's own `releases/` (`--library`), then the app home's `Releases`.
fn releases_dir(dir: Option<&Path>, library: Option<&Path>) -> Result<std::path::PathBuf> {
    if let Some(d) = dir {
        return Ok(d.to_path_buf());
    }
    if let Some(l) = library {
        return Ok(skyctl_imager_core::library::Library::open(l)?.releases_dir());
    }
    Ok(crate::disk::app_home().join("Releases"))
}

/// `releases --box <id>`: never fails because a network does: `errors` lists what could not be reached.
pub fn list(
    out: &Out,
    box_id: &str,
    dir: Option<&Path>,
    library: Option<&Path>,
    local_only: bool,
) -> Result<()> {
    if !skyctl_imager_core::boxdef::find(box_id).is_some_and(skyctl_imager_core::boxdef::offered) {
        return Err(Error::Unsupported(format!("unknown box {box_id}")));
    }
    let dir = releases_dir(dir, library)?;
    let cancel = &crate::cancel::requested;
    let (mut rels, errs) = if local_only {
        (vec![], vec![])
    } else {
        core::list(box_id)
    };
    // What the library already holds: marked on the listed ones, and the rest added (offline, or gone from GitHub).
    core::mark_downloaded(&mut rels, &dir, cancel);
    for l in core::local(&dir, box_id, cancel) {
        if !rels.iter().any(|r| r.id == l.id) {
            rels.push(l);
        }
    }
    let mut human: Vec<String> = rels
        .iter()
        .map(|r| {
            format!(
                "{:<26} {:<10} {} MB  {}{}",
                r.id,
                r.system,
                r.size / 1_000_000,
                r.title,
                if r.downloaded {
                    "  [in the library]"
                } else {
                    ""
                }
            )
        })
        .collect();
    if rels.is_empty() {
        human.push(format!("No published system for {box_id} yet."));
    }
    for e in &errs {
        human.push(format!("{}: {}", e.system, e.message));
    }
    out.result(
        "releases",
        json!({"box":box_id,"releases":rels,"errors":errs,"offline":!errs.is_empty()}),
        &human,
    );
    Ok(())
}

/// `download <system>/<tag>`.
pub fn download(
    out: &mut Out,
    box_id: &str,
    id: &str,
    dir: Option<&Path>,
    library: Option<&Path>,
) -> Result<()> {
    let (rels, errs) = core::list(box_id);
    let Some(r) = rels.iter().find(|r| r.id == id) else {
        return Err(match errs.first() {
            Some(e) if rels.is_empty() => Error::Network(e.message.clone()),
            _ => Error::ImageBad(format!("no published system {id} for {box_id}")),
        });
    };
    let dir = releases_dir(dir, library)?;
    out.info_c(
        "download_started",
        &format!("Downloading {} ({} MB).", r.asset, r.size / 1_000_000),
    );
    let (path, reused) = {
        let o = &mut *out;
        core::download(r, &dir, &crate::cancel::requested, &mut |d, t| {
            o.simple_progress("download", d, t)
        })?
    };
    out.result(
        "download",
        json!({"id":r.id,"system":r.system,"path":path,"sha256":r.sha256,"size":r.size,"reused":reused,"sha256_checked":true}),
        &[format!(
            "{} kept and checked against its SHA-256 in {}",
            r.asset,
            path.display()
        )],
    );
    Ok(())
}
