//! An empty FAT32 file system for the restore (proposal 9.1): the box's picture partition goes
//! back as an empty FAT32 store. Built as whole-sector writes only (no read-modify-write: in
//! Loader mode reads past 32 MiB are not real data).
//!
//! Layout: 32 reserved sectors (boot sector at 0, FSInfo at 1, their copies at 6 and 7), two
//! FATs, the root directory in cluster 2. Whether the box's own software accepts a freshly
//! made store is not verified on a real unit (proposal 9.1).

use crate::gpt::SECTOR;

pub enum Extent {
    Bytes { sector: u64, data: Vec<u8> },
    Zeros { sector: u64, sectors: u64 },
}

pub struct Layout {
    pub sectors_per_cluster: u32,
    pub fat_sectors: u32,
    pub clusters: u32,
}

const RESERVED: u32 = 32;

pub fn layout(total_sectors: u64) -> Option<Layout> {
    if total_sectors > u32::MAX as u64 {
        return None;
    }
    let total = total_sectors as u32;
    // Microsoft's table, then the largest cluster that still gives FAT32 at least 65525 clusters.
    let mut spc: u32 = match total_sectors {
        s if s <= 16_777_216 => 8,
        s if s <= 33_554_432 => 16,
        s if s <= 67_108_864 => 32,
        _ => 64,
    };
    loop {
        let tmp1 = (total - RESERVED) as u64;
        let tmp2 = (256 * spc as u64 + 2) / 2;
        let fat = tmp1.div_ceil(tmp2) as u32;
        let data = total.checked_sub(RESERVED + 2 * fat)?;
        let clusters = data / spc;
        if clusters >= 65_525 {
            return Some(Layout { sectors_per_cluster: spc, fat_sectors: fat, clusters });
        }
        if spc == 1 {
            return None;
        }
        spc /= 2;
    }
}

/// The writes that make an empty FAT32 file system in a partition of `total_sectors` that
/// starts at `hidden` (its first sector on the disk). Offsets are relative to the partition.
pub fn format(total_sectors: u64, hidden: u64, volume_id: u32) -> Option<Vec<Extent>> {
    let l = layout(total_sectors)?;
    let mut bs = vec![0u8; SECTOR];
    bs[0..3].copy_from_slice(&[0xEB, 0x58, 0x90]);
    bs[3..11].copy_from_slice(b"MSWIN4.1");
    bs[11..13].copy_from_slice(&(SECTOR as u16).to_le_bytes());
    bs[13] = l.sectors_per_cluster as u8;
    bs[14..16].copy_from_slice(&(RESERVED as u16).to_le_bytes());
    bs[16] = 2; // FATs
    bs[21] = 0xF8; // fixed disk
    bs[24..26].copy_from_slice(&63u16.to_le_bytes());
    bs[26..28].copy_from_slice(&255u16.to_le_bytes());
    bs[28..32].copy_from_slice(&(hidden.min(u32::MAX as u64) as u32).to_le_bytes());
    bs[32..36].copy_from_slice(&(total_sectors as u32).to_le_bytes());
    bs[36..40].copy_from_slice(&l.fat_sectors.to_le_bytes());
    bs[44..48].copy_from_slice(&2u32.to_le_bytes()); // root cluster
    bs[48..50].copy_from_slice(&1u16.to_le_bytes()); // FSInfo
    bs[50..52].copy_from_slice(&6u16.to_le_bytes()); // backup boot sector
    bs[64] = 0x80;
    bs[66] = 0x29;
    bs[67..71].copy_from_slice(&volume_id.to_le_bytes());
    bs[71..82].copy_from_slice(b"NO NAME    ");
    bs[82..90].copy_from_slice(b"FAT32   ");
    bs[510] = 0x55;
    bs[511] = 0xAA;

    let mut fsinfo = vec![0u8; SECTOR];
    fsinfo[0..4].copy_from_slice(&0x4161_5252u32.to_le_bytes());
    fsinfo[484..488].copy_from_slice(&0x6141_7272u32.to_le_bytes());
    fsinfo[488..492].copy_from_slice(&(l.clusters - 1).to_le_bytes()); // free: all but the root
    fsinfo[492..496].copy_from_slice(&3u32.to_le_bytes()); // next free
    fsinfo[508..512].copy_from_slice(&0xAA55_0000u32.to_le_bytes());

    // Reserved area: sectors 0..32, all written (old boot code is wiped).
    let mut reserved = vec![0u8; RESERVED as usize * SECTOR];
    for (at, s) in [(0, &bs), (1, &fsinfo), (6, &bs), (7, &fsinfo)] {
        reserved[at * SECTOR..(at + 1) * SECTOR].copy_from_slice(s);
    }
    let mut ex = vec![Extent::Bytes { sector: 0, data: reserved }];
    let mut fat0 = vec![0u8; SECTOR];
    fat0[0..4].copy_from_slice(&0x0FFF_FFF8u32.to_le_bytes());
    fat0[4..8].copy_from_slice(&0x0FFF_FFFFu32.to_le_bytes());
    fat0[8..12].copy_from_slice(&0x0FFF_FFFFu32.to_le_bytes()); // root directory: one cluster, end of chain
    for f in 0..2u64 {
        let start = RESERVED as u64 + f * l.fat_sectors as u64;
        ex.push(Extent::Bytes { sector: start, data: fat0.clone() });
        ex.push(Extent::Zeros { sector: start + 1, sectors: l.fat_sectors as u64 - 1 });
    }
    let root = RESERVED as u64 + 2 * l.fat_sectors as u64;
    ex.push(Extent::Zeros { sector: root, sectors: l.sectors_per_cluster as u64 });
    Some(ex)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_for_the_real_and_the_simulated_partitions() {
        // 222 GB picture partition of the 256 GB unit.
        let l = layout(0x1BC00000).unwrap();
        assert_eq!(l.sectors_per_cluster, 64);
        assert!(l.clusters > 65_525);
        // The simulator's 64 MiB one still makes FAT32 (smaller clusters).
        let l = layout(0x20000).unwrap();
        assert!(l.clusters >= 65_525);
        // Too small for FAT32 at all.
        assert!(layout(0x8000).is_none());
    }
}
