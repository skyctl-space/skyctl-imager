//! The unit's GUID partition table, read from LBA 1 (inside the first 32 MiB, so readable in
//! Loader mode). Only the primary table is read; it is never written by this app.

use crate::{Error, Result};

pub const SECTOR: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Partition {
    pub name: String,
    pub first_lba: u64,
    /// Inclusive, as in the GPT.
    pub last_lba: u64,
}

impl Partition {
    pub fn sectors(&self) -> u64 {
        self.last_lba + 1 - self.first_lba
    }
    pub fn bytes(&self) -> u64 {
        self.sectors() * SECTOR as u64
    }
}

#[derive(Debug, Clone)]
pub struct Gpt {
    pub disk_guid: [u8; 16],
    pub partitions: Vec<Partition>,
}

impl Gpt {
    pub fn find(&self, name: &str) -> Option<&Partition> {
        self.partitions.iter().find(|p| p.name == name)
    }

    /// Reads the header at LBA 1 and its entries. Both CRCs must match.
    pub fn read(read: &mut dyn FnMut(u64, &mut [u8]) -> Result<()>) -> Result<Gpt> {
        let mut hdr = vec![0u8; SECTOR];
        read(1, &mut hdr)?;
        if &hdr[0..8] != b"EFI PART" {
            return Err(Error::Gpt("no GPT signature at sector 1".into()));
        }
        let hsize = u32le(&hdr, 12) as usize;
        if !(92..=SECTOR).contains(&hsize) {
            return Err(Error::Gpt("bad GPT header size".into()));
        }
        let want = u32le(&hdr, 16);
        let mut h = hdr[..hsize].to_vec();
        h[16..20].fill(0);
        if crc32fast::hash(&h) != want {
            return Err(Error::Gpt("GPT header checksum does not match".into()));
        }
        let mut disk_guid = [0u8; 16];
        disk_guid.copy_from_slice(&hdr[56..72]);
        let entries_lba = u64le(&hdr, 72);
        let count = u32le(&hdr, 80) as usize;
        let esize = u32le(&hdr, 84) as usize;
        let ecrc = u32le(&hdr, 88);
        if esize < 128 || count == 0 || count > 1024 || !(2..=64).contains(&entries_lba) {
            return Err(Error::Gpt("implausible GPT entry table".into()));
        }
        let bytes = count * esize;
        let mut table = vec![0u8; bytes.div_ceil(SECTOR) * SECTOR];
        read(entries_lba, &mut table)?;
        table.truncate(bytes);
        if crc32fast::hash(&table) != ecrc {
            return Err(Error::Gpt("GPT entry table checksum does not match".into()));
        }
        let mut partitions = Vec::new();
        for e in table.chunks(esize) {
            if e[0..16].iter().all(|b| *b == 0) {
                continue;
            }
            let first_lba = u64le(e, 32);
            let last_lba = u64le(e, 40);
            if last_lba < first_lba {
                return Err(Error::Gpt("a GPT entry ends before it starts".into()));
            }
            let name: Vec<u16> = e[56..128]
                .chunks(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|c| *c != 0)
                .collect();
            partitions.push(Partition {
                name: String::from_utf16_lossy(&name),
                first_lba,
                last_lba,
            });
        }
        Ok(Gpt {
            disk_guid,
            partitions,
        })
    }
}

fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

/// Builds a protective MBR, a primary GPT header and its entries (sectors 0 to 33) for a disk of
/// `total` sectors. Used by the simulator and the tests only: the app never writes a GPT.
pub fn build(disk_guid: [u8; 16], total: u64, parts: &[(&str, u64, u64)]) -> Vec<u8> {
    let mut out = vec![0u8; 34 * SECTOR];
    // Protective MBR.
    out[446 + 4] = 0xEE;
    out[446 + 8..446 + 12].copy_from_slice(&1u32.to_le_bytes());
    out[446 + 12..446 + 16]
        .copy_from_slice(&((total - 1).min(u32::MAX as u64) as u32).to_le_bytes());
    out[510] = 0x55;
    out[511] = 0xAA;
    let mut table = vec![0u8; 128 * 128];
    for (i, (name, start, sectors)) in parts.iter().enumerate() {
        let e = &mut table[i * 128..(i + 1) * 128];
        // A Linux-data type GUID; the type is not read by the app.
        e[0..16].copy_from_slice(&[
            0xAF, 0x3D, 0xC6, 0x0F, 0x83, 0x84, 0x72, 0x47, 0x8E, 0x79, 0x3D, 0x69, 0xD8, 0x47,
            0x7D, 0xE4,
        ]);
        e[16] = i as u8 + 1;
        e[17..33].copy_from_slice(&disk_guid);
        e[32..40].copy_from_slice(&start.to_le_bytes());
        e[40..48].copy_from_slice(&(start + sectors - 1).to_le_bytes());
        for (j, c) in name.encode_utf16().take(36).enumerate() {
            e[56 + j * 2..58 + j * 2].copy_from_slice(&c.to_le_bytes());
        }
    }
    let h = &mut out[SECTOR..2 * SECTOR];
    h[0..8].copy_from_slice(b"EFI PART");
    h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
    h[12..16].copy_from_slice(&92u32.to_le_bytes());
    h[24..32].copy_from_slice(&1u64.to_le_bytes());
    h[32..40].copy_from_slice(&(total - 1).to_le_bytes());
    h[40..48].copy_from_slice(&34u64.to_le_bytes());
    h[48..56].copy_from_slice(&(total - 34).to_le_bytes());
    h[56..72].copy_from_slice(&disk_guid);
    h[72..80].copy_from_slice(&2u64.to_le_bytes());
    h[80..84].copy_from_slice(&128u32.to_le_bytes());
    h[84..88].copy_from_slice(&128u32.to_le_bytes());
    h[88..92].copy_from_slice(&crc32fast::hash(&table).to_le_bytes());
    let crc = crc32fast::hash(&h[..92]);
    h[16..20].copy_from_slice(&crc.to_le_bytes());
    out[2 * SECTOR..].copy_from_slice(&table);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_built_table_reads_back_and_a_damaged_one_is_refused() {
        let raw = build(
            [7; 16],
            1_000_000,
            &[("boot", 0x8000, 0x20000), ("rootfs", 0x40000, 0x1000)],
        );
        let mut rd = |lba: u64, buf: &mut [u8]| -> Result<()> {
            let o = lba as usize * SECTOR;
            buf.copy_from_slice(&raw[o..o + buf.len()]);
            Ok(())
        };
        let g = Gpt::read(&mut rd).unwrap();
        assert_eq!(g.disk_guid, [7; 16]);
        assert_eq!(g.find("boot").unwrap().sectors(), 0x20000);
        assert_eq!(g.find("rootfs").unwrap().first_lba, 0x40000);

        let mut bad = raw.clone();
        bad[2 * SECTOR + 40] ^= 1; // move a partition's end without fixing the checksum
        let mut rd = |lba: u64, buf: &mut [u8]| -> Result<()> {
            let o = lba as usize * SECTOR;
            buf.copy_from_slice(&bad[o..o + buf.len()]);
            Ok(())
        };
        assert!(Gpt::read(&mut rd).is_err());
    }
}
