//! Rockchip's published loader for the RK356x, the one thing `rescue` sends to a box in Maskrom
//! mode (the SoC's documented USB recovery mode).
//!
//! The file is `rk356x_spl_loader_v1.23.114.bin`: Rockchip's "RKBOOT" container (what Rockchip's
//! `boot_merger` makes from rkbin's parts) holding the DDR set-up (`rk3568_ddr_1560MHz_v1.23`,
//! entry type 471) and the USB plug (entry type 472) that Maskrom mode runs from RAM so that the
//! eMMC can be read and written, followed by flash-side entries this tool does not send. It is
//! **Rockchip's, not ours, and not in this repository**: `skyctl-imager rescue-loader` downloads
//! it from a pinned commit and checks its SHA-256 before it is ever used; see NOTICE.md for where
//! it comes from (it is not in rkbin's own tree, only its DDR part is) and its licence.
//!
//! Nothing here touches a box. [`LoaderImage::steps`] is the list of Maskrom downloads, in the
//! order Rockchip's own tool sends them.

use crate::{Error, Result};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The commit of `open-astro/araos-zwo-asiair-plus-rk3568` that carries the file unmodified (the
/// project that documents this very box, and uses the file for the same recovery).
pub const SOURCE_COMMIT: &str = "b05666340138aff273e8a2539c0433a25ddecd0d";
pub const SOURCE_REPO: &str = "open-astro/araos-zwo-asiair-plus-rk3568";
pub const SOURCE_PATH: &str = "blobs/rk356x_spl_loader_v1.23.114.bin";
pub const FILE_NAME: &str = "rk356x_spl_loader_v1.23.114.bin";
pub const FILE_SIZE: u64 = 481_728;
pub const FILE_SHA256: &str = "0f01e18021077c11c2210d88f6ff45e9bd6e54d762e1d26bee5c93a3a43a982d";
/// The licence text Rockchip ships next to its binaries (rkbin's `LICENSE`, same pin as below).
pub const LICENCE_NAME: &str = "LICENSE.rkbin";
pub const LICENCE_SIZE: u64 = 1359;
pub const LICENCE_SHA256: &str = "1b3cfbd212ef0e645b34aa6beee07343ce954a4f512338f12317ab297a9c9829";
pub const RKBIN_COMMIT: &str = "3e288fe814e059dd06833495f845cab04ac20a5c";

pub fn url() -> String {
    format!("https://raw.githubusercontent.com/{SOURCE_REPO}/{SOURCE_COMMIT}/{SOURCE_PATH}")
}

pub fn licence_url() -> String {
    format!("https://raw.githubusercontent.com/rockchip-linux/rkbin/{RKBIN_COMMIT}/LICENSE")
}

/// The folder for this pin under `root`.
pub fn dir_in(root: &Path) -> PathBuf {
    root.join(format!("rescue-loader-{}", &SOURCE_COMMIT[..8]))
}

const TAG_LDR: u32 = 0x2052_444C; // "LDR "
const TAG_BOOT: u32 = 0x544F_4F42; // "BOOT"
const HEADER_SIZE: u16 = 102;
const ENTRY_SIZE: u8 = 57;
/// The chip field as stored: "RK3568" is written as the bytes `8653`.
const CHIP_RK356X: [u8; 4] = *b"8653";

/// One download to Maskrom mode.
#[derive(Debug, Clone)]
pub struct LoaderStep {
    /// `0x471` (DDR set-up) or `0x472` (the USB plug).
    pub area: u16,
    pub name: String,
    pub data: Vec<u8>,
    /// How long Rockchip's tool waits after this download.
    pub delay_ms: u32,
}

#[derive(Debug, Clone)]
pub struct LoaderImage {
    sha256: String,
    steps: Vec<LoaderStep>,
    pinned: bool,
    synthetic: bool,
}

impl LoaderImage {
    /// Reads the pinned file from `dir` (made by `rescue-loader`): its size and SHA-256 must
    /// match the pin, or it is not used. This is the only way a real run gets a loader.
    pub fn open_pinned(dir: &Path) -> Result<LoaderImage> {
        let path = dir.join(FILE_NAME);
        let raw = std::fs::read(&path).map_err(|_| Error::NoBackend(format!("the Rockchip loader {FILE_NAME} is missing in {}: run `skyctl-imager rescue-loader`", dir.display())))?;
        if raw.len() as u64 != FILE_SIZE || hex::encode(Sha256::digest(&raw)) != FILE_SHA256 {
            return Err(Error::ImageBad(format!(
                "{FILE_NAME} does not match its pinned SHA-256; it is not used"
            )));
        }
        let mut l = LoaderImage::parse(&raw)?;
        l.pinned = true;
        Ok(l)
    }

    /// Parses an RKBOOT file. Nothing about where it came from is vouched for: only
    /// [`LoaderImage::open_pinned`] makes an image a real run may send.
    pub fn parse(raw: &[u8]) -> Result<LoaderImage> {
        let bad = |m: &str| Error::ImageBad(format!("the loader file: {m}"));
        if raw.len() < HEADER_SIZE as usize {
            return Err(bad("too short"));
        }
        let tag = u32::from_le_bytes(raw[0..4].try_into().unwrap());
        if tag != TAG_LDR && tag != TAG_BOOT {
            return Err(bad("not a Rockchip boot file"));
        }
        if u16::from_le_bytes(raw[4..6].try_into().unwrap()) != HEADER_SIZE {
            return Err(bad("unexpected header size"));
        }
        if raw[21..25] != CHIP_RK356X {
            return Err(bad("not for the RK356x"));
        }
        // The sign flag (offset 43) and the RC4 flag (offset 44), after three entry tables.
        let rc4 = raw[44];
        if rc4 != 1 {
            return Err(Error::Unsupported(
                "the loader file is RC4 encrypted, which this tool does not handle".into(),
            ));
        }
        let mut steps = Vec::new();
        for (table, type_code, area) in [(25usize, 1u32, 0x471u16), (31, 2, 0x472)] {
            let count = raw[table] as usize;
            let off = u32::from_le_bytes(raw[table + 1..table + 5].try_into().unwrap()) as usize;
            let size = raw[table + 5];
            if count == 0 || size != ENTRY_SIZE {
                return Err(bad(
                    "an entry table is empty or has an unexpected entry size",
                ));
            }
            for i in 0..count {
                let e = off
                    .checked_add(i * ENTRY_SIZE as usize)
                    .filter(|e| e + ENTRY_SIZE as usize <= raw.len())
                    .ok_or_else(|| bad("an entry lies outside the file"))?;
                if raw[e] != ENTRY_SIZE
                    || u32::from_le_bytes(raw[e + 1..e + 5].try_into().unwrap()) != type_code
                {
                    return Err(bad("an entry has the wrong type"));
                }
                let name: Vec<u16> = raw[e + 5..e + 45]
                    .chunks(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .take_while(|c| *c != 0)
                    .collect();
                let doff = u32::from_le_bytes(raw[e + 45..e + 49].try_into().unwrap()) as usize;
                let dsize = u32::from_le_bytes(raw[e + 49..e + 53].try_into().unwrap()) as usize;
                let delay = u32::from_le_bytes(raw[e + 53..e + 57].try_into().unwrap());
                let data = doff
                    .checked_add(dsize)
                    .filter(|end| *end <= raw.len() && dsize > 0)
                    .map(|end| raw[doff..end].to_vec())
                    .ok_or_else(|| bad("an entry's data lies outside the file"))?;
                steps.push(LoaderStep {
                    area,
                    name: String::from_utf16_lossy(&name),
                    data,
                    delay_ms: delay,
                });
            }
        }
        Ok(LoaderImage {
            sha256: hex::encode(Sha256::digest(raw)),
            steps,
            pinned: false,
            synthetic: false,
        })
    }

    /// A small valid container with made-up contents: what `--sim` and the tests send to the
    /// simulated box. A real run refuses it.
    pub fn synthetic() -> LoaderImage {
        let raw = build(
            &[
                ("UsbHead", vec![0x11; 2048], 1),
                ("ddr", vec![0x22; 4096], 1),
            ],
            &[("usbplug", vec![0x33; 8192], 0)],
        );
        let mut l = LoaderImage::parse(&raw).expect("the synthetic loader is well formed");
        l.synthetic = true;
        l
    }

    pub fn steps(&self) -> &[LoaderStep] {
        &self.steps
    }
    pub fn sha256(&self) -> &str {
        &self.sha256
    }
    /// Whether this image came through the pin's SHA-256 check.
    pub fn is_pinned(&self) -> bool {
        self.pinned
    }
    pub fn is_synthetic(&self) -> bool {
        self.synthetic
    }
}

/// Builds an RKBOOT container (tests and the synthetic loader). 471 entries first, then 472.
pub fn build(e471: &[(&str, Vec<u8>, u32)], e472: &[(&str, Vec<u8>, u32)]) -> Vec<u8> {
    let tables = HEADER_SIZE as usize;
    let n_entries = e471.len() + e472.len();
    let mut data_off = tables + n_entries * ENTRY_SIZE as usize;
    let mut head = vec![0u8; tables];
    head[0..4].copy_from_slice(&TAG_LDR.to_le_bytes());
    head[4..6].copy_from_slice(&HEADER_SIZE.to_le_bytes());
    head[21..25].copy_from_slice(&CHIP_RK356X);
    head[44] = 1;
    let mut entries = Vec::new();
    let mut blobs = Vec::new();
    let mut at = tables;
    for (table, type_code, list) in [(25usize, 1u32, e471), (31, 2, e472)] {
        head[table] = list.len() as u8;
        head[table + 1..table + 5].copy_from_slice(&(at as u32).to_le_bytes());
        head[table + 5] = ENTRY_SIZE;
        for (name, data, delay) in list {
            let mut e = vec![0u8; ENTRY_SIZE as usize];
            e[0] = ENTRY_SIZE;
            e[1..5].copy_from_slice(&type_code.to_le_bytes());
            for (i, c) in name.encode_utf16().take(20).enumerate() {
                e[5 + i * 2..7 + i * 2].copy_from_slice(&c.to_le_bytes());
            }
            e[45..49].copy_from_slice(&(data_off as u32).to_le_bytes());
            e[49..53].copy_from_slice(&(data.len() as u32).to_le_bytes());
            e[53..57].copy_from_slice(&delay.to_le_bytes());
            entries.extend_from_slice(&e);
            blobs.extend_from_slice(data);
            data_off += data.len();
            at += ENTRY_SIZE as usize;
        }
    }
    let mut out = head;
    out.extend_from_slice(&entries);
    out.extend_from_slice(&blobs);
    out
}

/// Downloads what is missing or wrong into `dir`, checking each file against its pin before it
/// is put in place. `get` fetches a URL into a writer (the real one is [`crate::bootfiles::http_get`]).
pub fn fetch(
    dir: &Path,
    get: &mut dyn FnMut(&str, u64, &mut dyn Write) -> Result<()>,
    on_file: &mut dyn FnMut(&str),
) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(FILE_NAME);
    if !sha_of(&path).is_ok_and(|(s, n)| s == FILE_SHA256 && n == FILE_SIZE) {
        on_file(FILE_NAME);
        let part = dir.join(format!("{FILE_NAME}.part"));
        {
            let mut f = std::fs::File::create(&part)?;
            get(&url(), FILE_SIZE, &mut f)?;
            f.sync_all()?;
        }
        let (sum, n) = sha_of(&part)?;
        if n != FILE_SIZE || sum != FILE_SHA256 {
            let _ = std::fs::remove_file(&part);
            return Err(Error::ImageBad(format!(
                "{FILE_NAME} downloaded from the pinned commit does not match its SHA-256"
            )));
        }
        std::fs::rename(&part, &path)?;
    }
    // Rockchip's licence text goes next to the file (the notice must travel with it).
    let lic = dir.join(LICENCE_NAME);
    if !sha_of(&lic).is_ok_and(|(s, n)| s == LICENCE_SHA256 && n == LICENCE_SIZE) {
        on_file(LICENCE_NAME);
        let mut buf = Vec::new();
        get(&licence_url(), LICENCE_SIZE, &mut buf)?;
        if buf.len() as u64 != LICENCE_SIZE || hex::encode(Sha256::digest(&buf)) != LICENCE_SHA256 {
            return Err(Error::ImageBad(
                "the licence text downloaded from rkbin does not match its SHA-256".into(),
            ));
        }
        std::fs::write(&lic, buf)?;
    }
    Ok(())
}

fn sha_of(path: &Path) -> Result<(String, u64)> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; crate::util::CHUNK];
    let mut n = 0u64;
    loop {
        let k = f.read(&mut buf)?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        n += k as u64;
    }
    Ok((hex::encode(h.finalize()), n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_built_container_parses_in_rockchips_order() {
        let l = LoaderImage::synthetic();
        let s = l.steps();
        assert_eq!(
            s.iter()
                .map(|x| (x.area, x.name.as_str(), x.data.len(), x.delay_ms))
                .collect::<Vec<_>>(),
            [
                (0x471, "UsbHead", 2048, 1),
                (0x471, "ddr", 4096, 1),
                (0x472, "usbplug", 8192, 0)
            ]
        );
        assert!(l.is_synthetic() && !l.is_pinned());
    }

    #[test]
    fn damaged_containers_are_refused() {
        let good = build(&[("a", vec![1; 64], 0)], &[("b", vec![2; 64], 0)]);
        assert!(LoaderImage::parse(&good).is_ok());
        assert!(LoaderImage::parse(&good[..50]).is_err());
        let mut x = good.clone();
        x[0] = b'X';
        assert!(LoaderImage::parse(&x).is_err(), "tag");
        let mut x = good.clone();
        x[21] = b'0';
        assert!(LoaderImage::parse(&x).is_err(), "chip");
        let mut x = good.clone();
        x[44] = 0;
        assert!(
            matches!(LoaderImage::parse(&x), Err(Error::Unsupported(_))),
            "rc4"
        );
        assert!(
            LoaderImage::parse(&good[..good.len() - 10]).is_err(),
            "data past the end"
        );
        let mut x = good.clone();
        x[25] = 0;
        assert!(LoaderImage::parse(&x).is_err(), "no 471 entry");
    }

    #[test]
    fn a_file_that_does_not_match_its_pin_is_never_used() {
        let d = tempfile::tempdir().unwrap();
        assert!(matches!(
            LoaderImage::open_pinned(d.path()),
            Err(Error::NoBackend(_))
        ));
        std::fs::write(
            d.path().join(FILE_NAME),
            build(&[("a", vec![1; 64], 0)], &[("b", vec![2; 64], 0)]),
        )
        .unwrap();
        assert!(matches!(
            LoaderImage::open_pinned(d.path()),
            Err(Error::ImageBad(_))
        ));
    }

    #[test]
    fn fetch_checks_the_download_against_its_pin() {
        let d = tempfile::tempdir().unwrap();
        let mut asked = vec![];
        let r = fetch(
            d.path(),
            &mut |u, _l, out| {
                asked.push(u.to_string());
                out.write_all(b"tampered").map_err(Error::Io)
            },
            &mut |_| {},
        );
        assert!(matches!(r, Err(Error::ImageBad(_))));
        assert!(
            asked[0].contains(SOURCE_COMMIT),
            "the URL is pinned to a commit, not a branch"
        );
        assert!(
            !d.path().join(FILE_NAME).exists(),
            "a bad download is not kept"
        );
    }

    #[test]
    fn the_pins_are_well_formed() {
        assert_eq!(FILE_SHA256.len(), 64);
        assert!(FILE_SHA256.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(SOURCE_COMMIT.len(), 40);
        assert_eq!(RKBIN_COMMIT.len(), 40);
    }

    /// Run by hand with the real file: `SKYCTL_TEST_RESCUE_LOADER=<dir> cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn the_real_file_parses_as_rockchips_tool_reads_it() {
        let dir =
            std::env::var("SKYCTL_TEST_RESCUE_LOADER").expect("a folder made by `rescue-loader`");
        let l = LoaderImage::open_pinned(Path::new(&dir)).unwrap();
        let s = l.steps();
        assert_eq!(
            s.iter().map(|x| (x.area, x.data.len())).collect::<Vec<_>>(),
            [(0x471, 2048), (0x471, 59392), (0x472, 100352)]
        );
        assert!(l.is_pinned());
    }
}
