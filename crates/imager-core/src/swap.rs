//! A Linux swap signature (what `mkswap` writes), for the restore: the box's own system expects
//! its swap partition, and writing it also wipes the seed an install left there.

pub const PAGE: usize = 4096;

/// The first page of a swap area of `bytes` bytes (version 1, no label).
pub fn header(bytes: u64, uuid: [u8; 16]) -> Vec<u8> {
    let mut p = vec![0u8; PAGE];
    let last_page = (bytes / PAGE as u64).saturating_sub(1) as u32;
    p[1024..1028].copy_from_slice(&1u32.to_le_bytes());
    p[1028..1032].copy_from_slice(&last_page.to_le_bytes());
    p[1036..1052].copy_from_slice(&uuid);
    p[PAGE - 10..].copy_from_slice(b"SWAPSPACE2");
    p
}
