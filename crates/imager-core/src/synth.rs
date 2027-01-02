//! Small synthetic disks for tests: a FAT32 volume, an ext4 volume, and a "stock" CM4 ASIAIR Plus
//! disk made of them, with the same shape as a real unit's (an MBR, a FAT32 boot partition, an
//! ext4 root, an ext4 home, an extended partition holding a FAT32 storage partition and a swap
//! partition), only far smaller. Nothing here is, or is made from, a real image.

const BS: usize = 4096;
/// Inodes in the one block group.
const IPG: usize = 256;

fn put16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
fn put32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

// ---------------------------------------------------------------------------------- FAT32

fn lfn_checksum(n: &[u8; 11]) -> u8 {
    n.iter()
        .fold(0u8, |s, c| s.rotate_right(1).wrapping_add(*c))
}

/// An 8.3 name when the name is one (lower case allowed, stored upper), else `None`.
fn short_name(name: &str) -> Option<[u8; 11]> {
    let (b, e) = name.rsplit_once('.').unwrap_or((name, ""));
    if b.is_empty() || b.len() > 8 || e.len() > 3 || name.matches('.').count() > 1 {
        return None;
    }
    let ok = |s: &str| {
        s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    if !ok(b) || !ok(e) {
        return None;
    }
    let mut out = [b' '; 11];
    for (i, c) in b.bytes().enumerate() {
        out[i] = c.to_ascii_uppercase();
    }
    for (i, c) in e.bytes().enumerate() {
        out[8 + i] = c.to_ascii_uppercase();
    }
    Some(out)
}

/// A FAT32 volume of `bytes` with the given files in its root directory (long names are written
/// as long-name entries).
pub fn fat32(bytes: usize, label: &str, files: &[(&str, &[u8])]) -> Vec<u8> {
    let n = bytes / 512;
    let spc = 4usize;
    let reserved = 32usize;
    let fat_sectors = ((n - reserved) * 4).div_ceil(512) / spc + 1;
    let data_start = reserved + 2 * fat_sectors;
    let mut v = vec![0u8; bytes];
    v[11..13].copy_from_slice(&512u16.to_le_bytes());
    v[13] = spc as u8;
    put16(&mut v, 14, reserved as u16);
    v[16] = 2;
    put32(&mut v, 32, n as u32);
    put32(&mut v, 36, fat_sectors as u32);
    put32(&mut v, 44, 2);
    v[66] = 0x29;
    let mut l = [b' '; 11];
    for (i, c) in label.bytes().take(11).enumerate() {
        l[i] = c;
    }
    v[71..82].copy_from_slice(&l);
    v[82..90].copy_from_slice(b"FAT32   ");
    v[510] = 0x55;
    v[511] = 0xAA;
    let cluster = spc * 512;
    let cluster_at = |c: usize| (data_start + (c - 2) * spc) * 512;
    let mut fat = vec![0u32; fat_sectors * 128];
    fat[0] = 0x0FFF_FFF8;
    fat[1] = 0x0FFF_FFFF;
    fat[2] = 0x0FFF_FFFF; // the root directory: one cluster
    let mut next = 3usize;
    let mut dir: Vec<u8> = Vec::new();
    for (i, (name, data)) in files.iter().enumerate() {
        let first = if data.is_empty() { 0 } else { next };
        let nclu = data.len().div_ceil(cluster);
        for k in 0..nclu {
            fat[next + k] = if k + 1 == nclu {
                0x0FFF_FFFF
            } else {
                (next + k + 1) as u32
            };
            let at = cluster_at(next + k);
            let part = &data[k * cluster..((k + 1) * cluster).min(data.len())];
            v[at..at + part.len()].copy_from_slice(part);
        }
        next += nclu;
        let short = short_name(name).unwrap_or_else(|| {
            let mut s = *b"LONG~1  TXT";
            s[5] = b'1' + (i as u8 % 9);
            s
        });
        if short_name(name).is_none() {
            let units: Vec<u16> = name.encode_utf16().collect();
            let parts = units.len().div_ceil(13);
            let sum = lfn_checksum(&short);
            for p in (0..parts).rev() {
                let mut e = [0u8; 32];
                e[0] = (p as u8 + 1) | if p + 1 == parts { 0x40 } else { 0 };
                e[11] = 0x0F;
                e[13] = sum;
                for k in 0..13 {
                    let u = units
                        .get(p * 13 + k)
                        .copied()
                        .unwrap_or(if p * 13 + k == units.len() { 0 } else { 0xFFFF });
                    let o = match k {
                        0..=4 => 1 + 2 * k,
                        5..=10 => 14 + 2 * (k - 5),
                        _ => 28 + 2 * (k - 11),
                    };
                    e[o..o + 2].copy_from_slice(&u.to_le_bytes());
                }
                dir.extend_from_slice(&e);
            }
        }
        let mut e = [0u8; 32];
        e[0..11].copy_from_slice(&short);
        e[11] = 0x20;
        put16(&mut e, 20, (first >> 16) as u16);
        put16(&mut e, 26, first as u16);
        put32(&mut e, 28, data.len() as u32);
        dir.extend_from_slice(&e);
    }
    assert!(
        dir.len() <= cluster,
        "the synthetic root directory fits one cluster"
    );
    let at = cluster_at(2);
    v[at..at + dir.len()].copy_from_slice(&dir);
    for f in 0..2 {
        let o = (reserved + f * fat_sectors) * 512;
        for (i, x) in fat.iter().enumerate() {
            v[o + i * 4..o + i * 4 + 4].copy_from_slice(&x.to_le_bytes());
        }
    }
    v
}

// ---------------------------------------------------------------------------------- ext4

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ExtMap {
    /// One extent in the inode.
    Extents,
    /// An extent tree one level deep.
    ExtentsIndexed,
    /// The old block map (direct and one indirect block).
    BlockMap,
}

pub struct Ext4Build {
    pub label: String,
    /// Absolute path and content.
    pub files: Vec<(String, Vec<u8>)>,
    /// Absolute path and target.
    pub symlinks: Vec<(String, String)>,
    pub map: ExtMap,
}

struct Node {
    path: String,
    mode: u16,
    data: Vec<u8>,
    link_inline: bool,
}

/// An ext4 volume of `bytes` (a multiple of 4096, at most 128 MiB: one block group).
pub fn ext4(bytes: usize, b: &Ext4Build) -> Vec<u8> {
    assert!(bytes.is_multiple_of(BS) && bytes <= 128 << 20);
    let mut v = vec![0u8; bytes];
    // The tree: directories (in the order first seen), files, links.
    let mut dirs: Vec<String> = vec![String::new()];
    let mut nodes: Vec<Node> = Vec::new();
    let parent = |p: &str| {
        p.rsplit_once('/')
            .map(|x| x.0.to_string())
            .unwrap_or_default()
    };
    let add_dirs = |p: &str, dirs: &mut Vec<String>| {
        let mut acc = String::new();
        let comps: Vec<&str> = p.split('/').filter(|s| !s.is_empty()).collect();
        for c in &comps[..comps.len() - 1] {
            acc = format!("{acc}/{c}");
            if !dirs.contains(&acc) {
                dirs.push(acc.clone());
            }
        }
    };
    for (p, d) in &b.files {
        add_dirs(p, &mut dirs);
        nodes.push(Node {
            path: p.clone(),
            mode: 0x81A4,
            data: d.clone(),
            link_inline: false,
        });
    }
    for (p, t) in &b.symlinks {
        add_dirs(p, &mut dirs);
        nodes.push(Node {
            path: p.clone(),
            mode: 0xA1FF,
            data: t.as_bytes().to_vec(),
            link_inline: t.len() < 60,
        });
    }
    // Inode numbers: root 2, then 12.. for directories, then the other nodes.
    let dir_ino = |d: &str, dirs: &[String]| {
        if d.is_empty() {
            2u32
        } else {
            12 + dirs.iter().position(|x| x == d).unwrap() as u32 - 1
        }
    };
    let first_node = 12 + dirs.len() as u32 - 1;
    let ino_of = |path: &str| -> u32 {
        first_node + nodes.iter().position(|n| n.path == path).unwrap() as u32
    };
    let mut next_block = 4 + IPG * 256 / BS;
    let mut alloc = |n: usize| {
        let b = next_block;
        next_block += n;
        b
    };
    let itable = 4usize;
    let isz = 256usize;
    let inode_at = |n: u32| itable * BS + (n as usize - 1) * isz;

    let write_inode = |v: &mut Vec<u8>,
                       n: u32,
                       mode: u16,
                       size: usize,
                       flags: u32,
                       blocks: u32,
                       iblock: &[u8; 60]| {
        let o = inode_at(n);
        put16(v, o, mode);
        put32(v, o + 4, size as u32);
        put32(v, o + 28, blocks);
        put32(v, o + 32, flags);
        v[o + 40..o + 100].copy_from_slice(iblock);
    };
    let map_data = |v: &mut Vec<u8>,
                    data: &[u8],
                    alloc: &mut dyn FnMut(usize) -> usize|
     -> (u32, u32, [u8; 60]) {
        let nb = data
            .len()
            .div_ceil(BS)
            .max(if data.is_empty() { 0 } else { 1 });
        let mut ib = [0u8; 60];
        if nb == 0 {
            return (0, 0, ib);
        }
        let first = alloc(nb);
        v[first * BS..first * BS + data.len()].copy_from_slice(data);
        match b.map {
            ExtMap::Extents | ExtMap::ExtentsIndexed => {
                let ext = |buf: &mut [u8]| {
                    put16(buf, 0, 0xF30A);
                    put16(buf, 2, 1);
                    put16(buf, 4, 4);
                    put32(buf, 12, 0);
                    put16(buf, 16, nb as u16);
                    put16(buf, 18, 0);
                    put32(buf, 20, first as u32);
                };
                let mut extra = 0;
                if b.map == ExtMap::Extents {
                    ext(&mut ib);
                } else {
                    let leaf = alloc(1);
                    extra = 1;
                    let mut lb = vec![0u8; BS];
                    ext(&mut lb);
                    put16(&mut lb, 4, 340);
                    v[leaf * BS..(leaf + 1) * BS].copy_from_slice(&lb);
                    put16(&mut ib, 0, 0xF30A);
                    put16(&mut ib, 2, 1);
                    put16(&mut ib, 4, 4);
                    put16(&mut ib, 6, 1);
                    put32(&mut ib, 12, 0);
                    put32(&mut ib, 16, leaf as u32);
                }
                (0x80000, ((nb + extra) * 8) as u32, ib)
            }
            ExtMap::BlockMap => {
                assert!(nb <= 12 + 1024);
                for k in 0..nb.min(12) {
                    put32(&mut ib, k * 4, (first + k) as u32);
                }
                let mut extra = 0;
                if nb > 12 {
                    let ind = alloc(1);
                    extra = 1;
                    for k in 12..nb {
                        put32(v, ind * BS + (k - 12) * 4, (first + k) as u32);
                    }
                    put32(&mut ib, 48, ind as u32);
                }
                (0, ((nb + extra) * 8) as u32, ib)
            }
        }
    };

    // Directories first.
    let mut dir_blocks: Vec<(String, Vec<u8>)> = Vec::new();
    for d in &dirs {
        let me = dir_ino(d, &dirs);
        let up = if d.is_empty() {
            2
        } else {
            dir_ino(&parent(d), &dirs)
        };
        let mut entries: Vec<(u32, u8, String)> = vec![(me, 2, ".".into()), (up, 2, "..".into())];
        for sub in dirs.iter().filter(|x| !x.is_empty() && parent(x) == *d) {
            entries.push((
                dir_ino(sub, &dirs),
                2,
                sub.rsplit('/').next().unwrap().to_string(),
            ));
        }
        for n in nodes.iter().filter(|n| parent(&n.path) == *d) {
            entries.push((
                ino_of(&n.path),
                if n.mode == 0xA1FF { 7 } else { 1 },
                n.path.rsplit('/').next().unwrap().to_string(),
            ));
        }
        let mut blocks: Vec<Vec<u8>> = vec![vec![0u8; BS]];
        let (mut o, mut last) = (0usize, 0usize);
        for (ino, ft, name) in &entries {
            let rec = (8 + name.len()).div_ceil(4) * 4;
            if o + rec > BS {
                let l = blocks.len() - 1;
                put16(&mut blocks[l], last + 4, (BS - last) as u16);
                blocks.push(vec![0u8; BS]);
                o = 0;
            }
            let blk = blocks.last_mut().unwrap();
            put32(blk, o, *ino);
            put16(blk, o + 4, rec as u16);
            blk[o + 6] = name.len() as u8;
            blk[o + 7] = *ft;
            blk[o + 8..o + 8 + name.len()].copy_from_slice(name.as_bytes());
            last = o;
            o += rec;
        }
        let l = blocks.len() - 1;
        put16(&mut blocks[l], last + 4, (BS - last) as u16);
        dir_blocks.push((d.clone(), blocks.concat()));
    }
    let mut allocf = |n: usize| alloc(n);
    for (d, data) in &dir_blocks {
        let (fl, bl, ib) = map_data(&mut v, data, &mut allocf);
        write_inode(&mut v, dir_ino(d, &dirs), 0x41ED, data.len(), fl, bl, &ib);
    }
    for n in &nodes {
        let ino = ino_of(&n.path);
        if n.link_inline {
            let mut ib = [0u8; 60];
            ib[..n.data.len()].copy_from_slice(&n.data);
            write_inode(&mut v, ino, n.mode, n.data.len(), 0, 0, &ib);
        } else {
            let (fl, bl, ib) = map_data(&mut v, &n.data, &mut allocf);
            write_inode(&mut v, ino, n.mode, n.data.len(), fl, bl, &ib);
        }
    }
    assert!(
        next_block * BS <= bytes,
        "the synthetic ext4 volume is too small"
    );
    // Superblock and the one group descriptor.
    let sb = 1024;
    put32(&mut v, sb, IPG as u32);
    put32(&mut v, sb + 4, (bytes / BS) as u32);
    put32(&mut v, sb + 20, 0);
    put32(&mut v, sb + 24, 2);
    put32(&mut v, sb + 32, 32768);
    put32(&mut v, sb + 40, IPG as u32);
    put16(&mut v, sb + 56, 0xEF53);
    put32(&mut v, sb + 76, 1);
    put32(&mut v, sb + 84, 11);
    put16(&mut v, sb + 88, isz as u16);
    put32(
        &mut v,
        sb + 96,
        0x2 | if b.map == ExtMap::BlockMap { 0 } else { 0x40 },
    );
    for (i, c) in b.label.bytes().take(16).enumerate() {
        v[sb + 120 + i] = c;
    }
    put32(&mut v, BS, 2);
    put32(&mut v, BS + 4, 3);
    put32(&mut v, BS + 8, itable as u32);
    v
}

// ---------------------------------------------------------------------------------- the disk

pub struct Stock {
    /// The Renesas firmware to put in `/lib/firmware`, if any.
    pub firmware: Option<Vec<u8>>,
    /// Make `/lib` a symbolic link to `usr/lib`, as a newer Debian does.
    pub lib_is_link: bool,
    pub map: ExtMap,
}

impl Default for Stock {
    fn default() -> Stock {
        Stock {
            firmware: Some(synthetic_firmware()),
            lib_is_link: false,
            map: ExtMap::Extents,
        }
    }
}

/// An 8 MiB disk laid out like one of OUR systems on a CM4: a GPT with `boot`, `rootfs`, `seed`
/// and `data`, and an ext4 root whose `/etc/nightbase/release` is `release`.
pub fn ours_cm4(release: &str) -> Vec<u8> {
    ours_cm4_with_files(release, vec![])
}

/// [`ours_cm4`] with more files on the root (absolute path and content), e.g. a synthetic
/// `/usr/lib/firmware/renesas_usb_fw.mem`.
pub fn ours_cm4_with_files(release: &str, extra: Vec<(String, Vec<u8>)>) -> Vec<u8> {
    let mut d = vec![0u8; DISK_BYTES];
    let total = (d.len() / 512) as u64;
    let root = ext4(
        2 << 20,
        &Ext4Build {
            label: "rootfs".into(),
            files: std::iter::once(("/etc/nightbase/release".into(), release.as_bytes().to_vec()))
                .chain(extra)
                .collect(),
            symlinks: vec![],
            map: ExtMap::Extents,
        },
    );
    let table = crate::gpt::build(
        [9; 16],
        total,
        &[
            ("boot", 2048, 1024),
            ("rootfs", 4096, (root.len() / 512) as u64),
            ("seed", 9000, 1024),
            ("data", 11000, 2048),
        ],
    );
    d[..table.len()].copy_from_slice(&table);
    d[4096 * 512..4096 * 512 + root.len()].copy_from_slice(&root);
    d
}

/// The partitions of [`stock_rk3568`]: the factory names and the box's fixed start, small.
pub const STOCK_RK3568_LAYOUT: &[(&str, u64, u64)] = &[
    ("uboot", 0x4000, 0x2000),
    ("misc", 0x6000, 0x2000),
    ("boot", 0x8000, 0x100),
    ("recovery", 0x8100, 0x80),
    ("asiair", 0x8180, 0x100),
    ("pi", 0x8280, 0x80),
    ("rootfs", 0x8300, 0x200),
    ("swap", 0x8500, 0x80),
];
/// The simulated box's partitions (what `--sim` has), for tests that compare them.
pub const STOCK_RK3568_LAYOUT_SIM: &[(&str, u64, u64)] = crate::sim::SIM_LAYOUT;
pub const STOCK_RK3568_SECTORS: u64 = 0x8580 + 34;
pub const STOCK_RK3568_GUID: [u8; 16] = *b"SYNTH-RK3568-001";

/// A 17 MiB disk shaped like an RK3568 ASIAIR Plus's stock system: the factory partition names,
/// a made-up loader area, patterns in every partition and an ext4 `rootfs`. `salt` makes two
/// units differ.
pub fn stock_rk3568(salt: u8) -> Vec<u8> {
    rk3568_image(
        STOCK_RK3568_GUID,
        STOCK_RK3568_SECTORS,
        STOCK_RK3568_LAYOUT,
        salt,
    )
}

/// [`stock_rk3568`] with the simulated box's own layout and size (what `--sim` has): its unit
/// is this disk, so a backup of it can be put back on the simulator.
pub fn stock_rk3568_sim(salt: u8) -> Vec<u8> {
    rk3568_image(
        crate::sim::SIM_DISK_GUID,
        crate::sim::SIM_CAPACITY,
        crate::sim::SIM_LAYOUT,
        salt,
    )
}

pub fn rk3568_image(guid: [u8; 16], total: u64, layout: &[(&str, u64, u64)], salt: u8) -> Vec<u8> {
    let mut d = vec![0u8; total as usize * 512];
    let table = crate::gpt::build(guid, total, layout);
    d[..table.len()].copy_from_slice(&table);
    for (i, b) in d[64 * 512..0x4000 * 512].iter_mut().enumerate() {
        *b = (i % 251) as u8 ^ salt;
    }
    for (name, start, sectors) in layout {
        let (a, n) = (*start as usize * 512, *sectors as usize * 512);
        if *name == "rootfs" {
            let root = ext4(
                n,
                &Ext4Build {
                    label: "rootfs".into(),
                    files: vec![("/etc/issue".into(), b"synthetic".to_vec())],
                    symlinks: vec![],
                    map: ExtMap::Extents,
                },
            );
            d[a..a + root.len()].copy_from_slice(&root);
        } else {
            for (i, b) in d[a..a + n].iter_mut().enumerate() {
                *b = (i as u32).wrapping_mul(7).wrapping_add(name.len() as u32) as u8 ^ salt;
            }
        }
    }
    d
}

/// Bytes that stand in for the firmware: recognisable, deterministic, not a real file.
pub fn synthetic_firmware() -> Vec<u8> {
    (0..13_012u32)
        .map(|i| (i.wrapping_mul(31) ^ (i >> 5)) as u8)
        .collect()
}

pub const DISK_BYTES: usize = 8 << 20;

fn mbr_entry(buf: &mut [u8], slot: usize, kind: u8, first: u32, sectors: u32) {
    let o = 446 + slot * 16;
    buf[o + 4] = kind;
    put32(buf, o + 8, first);
    put32(buf, o + 12, sectors);
}

/// An 8 MiB "stock" disk shaped like a CM4 ASIAIR Plus: BOOT (FAT32), ROOTFS (ext4, with
/// `/lib/firmware`), PI (ext4), an extended partition with ASIAIR (FAT32) and a swap partition.
pub fn stock_cm4(s: &Stock) -> Vec<u8> {
    let mut d = vec![0u8; DISK_BYTES];
    let place = |d: &mut Vec<u8>, lba: usize, data: &[u8]| {
        d[lba * 512..lba * 512 + data.len()].copy_from_slice(data)
    };
    let boot = fat32(
        1024 * 512,
        "BOOT",
        &[
            ("config.txt", b"dtparam=ant2\n"),
            ("cmdline.txt", b"root=PARTUUID=00000000-02 rootwait ro\n"),
            ("start4.elf", &[0x7F, b'E', b'L', b'F', 1, 2, 3, 4]),
            ("nightbase-user.txt", b"x"),
        ],
    );
    place(&mut d, 2048, &boot);
    let prefix = if s.lib_is_link { "/usr/lib" } else { "/lib" };
    let links = if s.lib_is_link {
        vec![("/lib".to_string(), "usr/lib".to_string())]
    } else {
        vec![]
    };
    let mut files = vec![
        ("/etc/issue".to_string(), b"synthetic\n".to_vec()),
        (
            format!("{prefix}/firmware/brcmfmac43455-sdio.bin"),
            vec![1u8; 5000],
        ),
    ];
    // Many entries, so the firmware directory spans more than one block.
    for i in 0..120 {
        files.push((
            format!("{prefix}/firmware/synthetic-file-{i:03}.bin"),
            vec![i as u8; 17],
        ));
    }
    if let Some(f) = &s.firmware {
        files.push((format!("{prefix}/firmware/renesas_usb_fw.mem"), f.clone()));
    }
    let root = ext4(
        2 << 20,
        &Ext4Build {
            label: "ROOTFS".into(),
            files,
            symlinks: links,
            map: s.map,
        },
    );
    place(&mut d, 3072, &root);
    let home = ext4(
        512 << 10,
        &Ext4Build {
            label: "PI".into(),
            files: vec![("/pi/notes.txt".into(), b"synthetic".to_vec())],
            symlinks: vec![],
            map: ExtMap::Extents,
        },
    );
    place(&mut d, 7168, &home);
    let storage = fat32(2048 * 512, "ASIAIR", &[("readme.txt", b"synthetic")]);
    place(&mut d, 10240, &storage);
    let mut swap = vec![0u8; 4096];
    swap[1024] = 1;
    swap[4086..4096].copy_from_slice(b"SWAPSPACE2");
    place(&mut d, 14336, &swap);
    // The MBR: p1 BOOT, p2 ROOTFS, p3 PI, p4 extended (EBR chain: ASIAIR, swap).
    d[510] = 0x55;
    d[511] = 0xAA;
    mbr_entry(&mut d, 0, 0x0c, 2048, 1024);
    mbr_entry(&mut d, 1, 0x83, 3072, 4096);
    mbr_entry(&mut d, 2, 0x83, 7168, 1024);
    mbr_entry(&mut d, 3, 0x05, 8192, 8192);
    let ebr = |d: &mut Vec<u8>,
               at: usize,
               kind: u8,
               rel_first: u32,
               sectors: u32,
               link: Option<(u32, u32)>| {
        let b = &mut d[at * 512..at * 512 + 512];
        mbr_entry(b, 0, kind, rel_first, sectors);
        if let Some((rel, n)) = link {
            mbr_entry(b, 1, 0x05, rel, n);
        }
        b[510] = 0x55;
        b[511] = 0xAA;
    };
    ebr(&mut d, 8192, 0x0c, 2048, 2048, Some((4096, 2048 + 2048)));
    ebr(&mut d, 12288, 0x82, 2048, 2048, None);
    d
}

/// An 8 MiB MBR disk with two partitions, for tests of what a backup is of: p1 FAT32 labelled
/// `boot_label` with `config.txt` (`config`), `start4.elf` and `cmdline.txt`; p2 ext4 labelled
/// `root_label` with `/lib/firmware/synthetic.bin` and `files` (absolute paths). Synthetic: it holds
/// nothing of any vendor, only the names a test wants to find.
pub fn mini_cm4(
    boot_label: &str,
    config: &str,
    root_label: &str,
    files: &[(&str, &[u8])],
) -> Vec<u8> {
    let mut d = vec![0u8; DISK_BYTES];
    let boot = fat32(
        1024 * 512,
        boot_label,
        &[
            ("config.txt", config.as_bytes()),
            ("cmdline.txt", b"root=PARTUUID=00000000-02 rootwait\n"),
            ("start4.elf", &[0x7F, b'E', b'L', b'F', 1, 2, 3, 4]),
        ],
    );
    d[2048 * 512..2048 * 512 + boot.len()].copy_from_slice(&boot);
    let mut fs = vec![("/lib/firmware/synthetic.bin".to_string(), vec![7u8; 100])];
    for (p, c) in files {
        fs.push((p.to_string(), c.to_vec()));
    }
    let root = ext4(
        2 << 20,
        &Ext4Build {
            label: root_label.into(),
            files: fs,
            symlinks: vec![],
            map: ExtMap::Extents,
        },
    );
    d[3072 * 512..3072 * 512 + root.len()].copy_from_slice(&root);
    d[510] = 0x55;
    d[511] = 0xAA;
    mbr_entry(&mut d, 0, 0x0c, 2048, 1024);
    mbr_entry(&mut d, 1, 0x83, 3072, 4096);
    d
}

/// A "stock" disk shaped like the markers documented for the ToupTek StellaVita's factory system
/// (open-astro's inventory): an MBR with a FAT boot partition and ONE ext4 root that holds the
/// vendor's `/usr/local/astrostation/as_core` and `/home/pi/.as/config`, a `config.txt` with no
/// `gpio=` line. Built from the documented names only; it holds no vendor file.
pub fn stock_stellavita() -> Vec<u8> {
    mini_cm4(
        "boot",
        "dtparam=audio=on\ndtoverlay=dwc2,dr_mode=host\n",
        "rootfs",
        &[
            ("/usr/local/astrostation/as_core", b"synthetic".as_slice()),
            ("/usr/local/astrostation/as_daemon", b"synthetic".as_slice()),
            ("/home/pi/.as/config/settings.db", b"synthetic".as_slice()),
            ("/lib/firmware/renesas_usb_fw.mem", &synthetic_firmware()),
        ],
    )
}

/// Writes a backup folder (`backup.json` and `backup.img.zst`) for `image` as `wholedisk::backup` would.
pub fn write_backup(
    folder: &std::path::Path,
    box_id: &str,
    image: &[u8],
) -> crate::wholedisk::BackupRecord {
    use sha2::{Digest, Sha256};
    std::fs::create_dir_all(folder).unwrap();
    let z = zstd::stream::encode_all(image, 3).unwrap();
    std::fs::write(folder.join(crate::wholedisk::BACKUP_IMAGE), &z).unwrap();
    let rec = crate::wholedisk::BackupRecord {
        format: 1,
        box_id: box_id.into(),
        created_utc: "2026-12-28T00:00:00Z".into(),
        tool_version: "test".into(),
        identity: "00".repeat(16),
        disk_model: "synthetic".into(),
        file: crate::wholedisk::BACKUP_IMAGE.into(),
        size: z.len() as u64,
        sha256: hex::encode(Sha256::digest(&z)),
        uncompressed_size: image.len() as u64,
        uncompressed_sha256: hex::encode(Sha256::digest(image)),
        note: crate::wholedisk::BACKUP_NOTE.into(),
        parts: vec![],
        covers: "disk".into(),
        origin: String::new(),
        source: None,
        overrides: vec![],
    };
    std::fs::write(
        folder.join(crate::wholedisk::BACKUP_MANIFEST),
        serde_json::to_vec_pretty(&rec).unwrap(),
    )
    .unwrap();
    rec
}

/// [`write_backup`] in format 2: one file per partition, as `wholedisk::backup` makes them.
pub fn write_backup2(
    folder: &std::path::Path,
    box_id: &str,
    image: &[u8],
) -> crate::wholedisk::BackupRecord {
    use crate::image::MemImage;
    std::fs::create_dir_all(folder).unwrap();
    let plan = crate::backupfmt::Plan::of_disk(&mut MemImage(image));
    let (parts, whole) =
        crate::backupfmt::split_image(folder, &mut MemImage(image), plan, &|| false, |_| {})
            .unwrap();
    let rec = crate::wholedisk::BackupRecord {
        format: 2,
        box_id: box_id.into(),
        created_utc: "2026-12-28T00:00:00Z".into(),
        tool_version: "test".into(),
        identity: "00".repeat(16),
        disk_model: "synthetic".into(),
        file: String::new(),
        size: parts.iter().map(|p| p.size).sum(),
        sha256: crate::wholedisk::parts_digest(&parts),
        uncompressed_size: image.len() as u64,
        uncompressed_sha256: whole,
        note: crate::wholedisk::BACKUP_NOTE.into(),
        parts,
        covers: "disk".into(),
        origin: String::new(),
        source: None,
        overrides: vec![],
    };
    crate::wholedisk::write_record(folder, &rec).unwrap();
    rec
}
