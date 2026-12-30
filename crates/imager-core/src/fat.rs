//! A read-only FAT32 reader: just enough to list a volume's root directory (is `config.txt`
//! there?) and read the volume label. FAT12 and FAT16 are not read.

use crate::image::ReadAt;
use crate::{Error, Result};

pub struct Fat32 {
    base: u64,
    bytes_per_sector: u64,
    sectors_per_cluster: u64,
    fat_start: u64,
    data_start: u64,
    root_cluster: u32,
    clusters: u32,
    label: String,
}

#[derive(Debug, Clone)]
pub struct DirEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u32,
    /// The first cluster of the file's data (0 for an empty file).
    pub first_cluster: u32,
}

fn bad(m: &str) -> Error {
    Error::ImageBad(format!("FAT32: {m}"))
}

fn u16le(b: &[u8], o: usize) -> u64 {
    u16::from_le_bytes([b[o], b[o + 1]]) as u64
}
fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// True when the first sector looks like a FAT32 boot sector.
pub fn sniff(sector0: &[u8]) -> bool {
    sector0.len() >= 512
        && sector0[510] == 0x55
        && sector0[511] == 0xAA
        && &sector0[82..90] == b"FAT32   "
        && u16le(sector0, 11) != 0
        && u16le(sector0, 22) == 0
}

impl Fat32 {
    pub fn open(r: &mut dyn ReadAt, base: u64) -> Result<Fat32> {
        let mut s = [0u8; 512];
        r.read_at(base, &mut s)?;
        if !sniff(&s) {
            return Err(bad("not a FAT32 boot sector"));
        }
        let bps = u16le(&s, 11);
        let spc = s[13] as u64;
        let reserved = u16le(&s, 14);
        let nfats = s[16] as u64;
        let total = if u16le(&s, 19) != 0 {
            u16le(&s, 19)
        } else {
            u32le(&s, 32) as u64
        };
        let fat_sectors = u32le(&s, 36) as u64;
        if !bps.is_power_of_two()
            || !(512..=4096).contains(&bps)
            || spc == 0
            || !spc.is_power_of_two()
            || nfats == 0
            || fat_sectors == 0
            || reserved == 0
        {
            return Err(bad("implausible geometry"));
        }
        let data_start = reserved + nfats * fat_sectors;
        if total <= data_start {
            return Err(bad("the volume is smaller than its tables"));
        }
        let clusters = ((total - data_start) / spc) as u32;
        let label = String::from_utf8_lossy(&s[71..82]).trim_end().to_string();
        Ok(Fat32 {
            base,
            bytes_per_sector: bps,
            sectors_per_cluster: spc,
            fat_start: reserved,
            data_start,
            root_cluster: u32le(&s, 44),
            clusters,
            label,
        })
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    fn cluster_bytes(&self) -> u64 {
        self.bytes_per_sector * self.sectors_per_cluster
    }

    fn next(&self, r: &mut dyn ReadAt, c: u32) -> Result<Option<u32>> {
        let mut b = [0u8; 4];
        r.read_at(
            self.base + self.fat_start * self.bytes_per_sector + c as u64 * 4,
            &mut b,
        )?;
        let n = u32::from_le_bytes(b) & 0x0FFF_FFFF;
        Ok(if n >= 2 && n < self.clusters + 2 {
            Some(n)
        } else {
            None
        })
    }

    /// A file of the root directory, by name (without case), at most `max` bytes of it. `None`
    /// when there is no such file, or it is a directory or larger than `max`.
    pub fn read_file(&self, r: &mut dyn ReadAt, name: &str, max: u64) -> Result<Option<Vec<u8>>> {
        let Some(e) = self
            .list_root(r)?
            .into_iter()
            .find(|e| !e.is_dir && e.name.eq_ignore_ascii_case(name))
        else {
            return Ok(None);
        };
        if e.size as u64 > max {
            return Ok(None);
        }
        let mut out = Vec::with_capacity(e.size as usize);
        if e.size == 0 {
            return Ok(Some(out));
        }
        let mut c = e.first_cluster;
        let mut hops = 0u32;
        while (out.len() as u64) < e.size as u64 {
            if c < 2 || c >= self.clusters + 2 || hops > 1 << 16 {
                return Err(bad("a cluster number outside the volume"));
            }
            let mut buf = vec![0u8; self.cluster_bytes() as usize];
            r.read_at(
                self.base
                    + (self.data_start + (c as u64 - 2) * self.sectors_per_cluster)
                        * self.bytes_per_sector,
                &mut buf,
            )?;
            let want = (e.size as usize - out.len()).min(buf.len());
            out.extend_from_slice(&buf[..want]);
            hops += 1;
            if (out.len() as u64) < e.size as u64 {
                match self.next(r, c)? {
                    Some(n) => c = n,
                    None => return Err(bad("the file's cluster chain ends early")),
                }
            }
        }
        Ok(Some(out))
    }

    /// The root directory's entries (long names where there are some; `.`-less, volume label skipped).
    pub fn list_root(&self, r: &mut dyn ReadAt) -> Result<Vec<DirEntry>> {
        let mut out = Vec::new();
        let mut c = self.root_cluster;
        let mut lfn: Vec<(u8, String)> = Vec::new();
        let mut hops = 0u32;
        loop {
            if c < 2 || c >= self.clusters + 2 {
                return Err(bad("a cluster number outside the volume"));
            }
            let mut buf = vec![0u8; self.cluster_bytes() as usize];
            r.read_at(
                self.base
                    + (self.data_start + (c as u64 - 2) * self.sectors_per_cluster)
                        * self.bytes_per_sector,
                &mut buf,
            )?;
            for e in buf.as_chunks::<32>().0 {
                if e[0] == 0 {
                    return Ok(out);
                }
                if e[0] == 0xE5 {
                    lfn.clear();
                    continue;
                }
                let attr = e[11];
                if attr == 0x0F {
                    let mut name = String::new();
                    for (a, z) in [(1usize, 5usize), (14, 6), (28, 2)] {
                        for i in 0..z {
                            let u = u16::from_le_bytes([e[a + 2 * i], e[a + 2 * i + 1]]);
                            if u == 0 || u == 0xFFFF {
                                break;
                            }
                            name.push(char::from_u32(u as u32).unwrap_or('?'));
                        }
                    }
                    lfn.push((e[0] & 0x1F, name));
                    continue;
                }
                if attr & 0x08 != 0 {
                    lfn.clear();
                    continue;
                }
                let name = if lfn.is_empty() {
                    let base = String::from_utf8_lossy(&e[0..8]).trim_end().to_string();
                    let ext = String::from_utf8_lossy(&e[8..11]).trim_end().to_string();
                    if ext.is_empty() {
                        base
                    } else {
                        format!("{base}.{ext}")
                    }
                } else {
                    lfn.sort_by_key(|x| x.0);
                    lfn.iter().map(|x| x.1.as_str()).collect::<String>()
                };
                lfn.clear();
                out.push(DirEntry {
                    name,
                    is_dir: attr & 0x10 != 0,
                    size: u32le(e, 28),
                    first_cluster: ((u16le(e, 20) as u32) << 16) | u16le(e, 26) as u32,
                });
            }
            hops += 1;
            match self.next(r, c)? {
                Some(n) if hops < 1 << 16 => c = n,
                _ => return Ok(out),
            }
        }
    }
}
