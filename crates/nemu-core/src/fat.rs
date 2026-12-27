//! An empty memory card: a partition table and one FAT32 file system, as on a card from
//! the shop. Layout from Microsoft's "FAT: General Overview of On-Disk Format", 1.03.

use std::io;

use crate::block::{BlockDevice, BLOCK};

/// Start of the partition, 4 MB as on most cards.
const START: u32 = 8192;
/// Blocks before the first FAT.
const RESERVED: u32 = 32;
/// The name of the card, which phones and computers show.
const LABEL: &[u8; 11] = b"MEMORY CARD";
/// With fewer clusters a file system is FAT16 by definition.
const MIN_CLUSTERS: u32 = 65525;

/// Format `device`, which must be all zeros: only blocks with something in them are written,
/// so a sparse image stays sparse. `id` is the serial number of the volume; it should differ
/// from card to card. Fails below about 37 MB.
pub fn format_fat32(device: &mut dyn BlockDevice, id: u32) -> io::Result<()> {
    let blocks = u32::try_from(device.blocks()?).unwrap_or(u32::MAX);
    let size = blocks.saturating_sub(START);
    // sizes of a cluster and of a FAT, both in blocks
    let layout = |cluster: u32| {
        let entries = 128 * cluster + 1; // blocks that one block of both FATs serves, halved
        let fat = size.saturating_sub(RESERVED).div_ceil(entries);
        let clusters = size.saturating_sub(RESERVED + 2 * fat) / cluster;
        (clusters >= MIN_CLUSTERS).then_some((cluster, fat, clusters))
    };
    let (cluster, fat, clusters) = [64, 32, 16, 8, 4, 2, 1]
        .into_iter()
        .filter(|&c| c <= 8 || size / c >= 1 << 21) // 4 KB, larger above 8 GB
        .find_map(layout)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "too small for FAT32"))?;

    let mut table = [0; BLOCK];
    put(&mut table, 0x1BE, &[0, 0xFE, 0xFF, 0xFF, 0x0C, 0xFE, 0xFF, 0xFF]); // FAT32, no CHS
    put(&mut table, 0x1C6, &START.to_le_bytes());
    put(&mut table, 0x1CA, &size.to_le_bytes());
    put(&mut table, 0x1FE, &[0x55, 0xAA]);

    let mut boot = [0; BLOCK];
    put(&mut boot, 0, &[0xEB, 0x58, 0x90]);
    put(&mut boot, 3, b"MSWIN4.1");
    put(&mut boot, 11, &(BLOCK as u16).to_le_bytes());
    boot[13] = cluster as u8;
    put(&mut boot, 14, &(RESERVED as u16).to_le_bytes());
    boot[16] = 2; // FATs
    boot[21] = 0xF8; // fixed disk
    put(&mut boot, 24, &63u16.to_le_bytes()); // geometry, unused
    put(&mut boot, 26, &255u16.to_le_bytes());
    put(&mut boot, 28, &START.to_le_bytes());
    put(&mut boot, 32, &size.to_le_bytes());
    put(&mut boot, 36, &fat.to_le_bytes());
    boot[44] = 2; // cluster of the root directory
    boot[48] = 1; // information block
    boot[50] = 6; // copy of the boot block
    boot[64] = 0x80;
    boot[66] = 0x29;
    put(&mut boot, 67, &id.to_le_bytes());
    put(&mut boot, 71, LABEL);
    put(&mut boot, 82, b"FAT32   ");
    put(&mut boot, 0x1FE, &[0x55, 0xAA]);

    let mut info = [0; BLOCK];
    put(&mut info, 0, b"RRaA");
    put(&mut info, 484, b"rrAa");
    put(&mut info, 488, &(clusters - 1).to_le_bytes()); // free
    put(&mut info, 492, &3u32.to_le_bytes()); // where to look for them
    put(&mut info, 0x1FE, &[0x55, 0xAA]);

    // two entries that stand for nothing, then the root directory's only cluster
    let mut first = [0; BLOCK];
    for (i, entry) in [0x0FFF_FFF8u32, 0x0FFF_FFFF, 0x0FFF_FFFF].into_iter().enumerate() {
        put(&mut first, 4 * i, &entry.to_le_bytes());
    }

    let mut root = [0; BLOCK];
    put(&mut root, 0, LABEL);
    root[11] = 8; // this entry is the name

    // the partition table comes last: without it the card is empty, not damaged
    let fats = START + RESERVED;
    for (at, data) in [
        (START, &boot),
        (START + 1, &info),
        (START + 6, &boot),
        (START + 7, &info),
        (fats, &first),
        (fats + fat, &first),
        (fats + 2 * fat, &root),
        (0, &table),
    ] {
        device.write(at.into(), data)?;
    }
    Ok(())
}

/// Size and free space in bytes of the first file system on a card, if it is FAT. This reads the
/// whole allocation table, some MB on a large card, because the count that FAT32 keeps may be wrong.
pub fn space(device: &mut dyn BlockDevice) -> io::Result<Option<(u64, u64)>> {
    let number = |block: &[u8; BLOCK], at: usize| u32::from_le_bytes(block[at..at + 4].try_into().expect("4 bytes"));
    let short = |block: &[u8; BLOCK], at: usize| u32::from(u16::from_le_bytes([block[at], block[at + 1]]));
    let mut boot = [0; BLOCK];
    device.read(0, &mut boot)?;
    let mut start = 0;
    // a file system begins with a jump, a partition table hardly ever
    if !matches!(boot[0], 0xEB | 0xE9) {
        start = number(&boot, 0x1C6);
        if start == 0 || u64::from(start) >= device.blocks()? {
            return Ok(None);
        }
        device.read(start.into(), &mut boot)?;
    }
    let (cluster, reserved, fats) = (u32::from(boot[13]), short(&boot, 14), u32::from(boot[16]));
    let either = |small: u32, large: u32| if small != 0 { small } else { large };
    let (size, fat) = (either(short(&boot, 19), number(&boot, 32)), either(short(&boot, 22), number(&boot, 36)));
    let root = (32 * short(&boot, 17)).div_ceil(BLOCK as u32);
    let before = u64::from(reserved) + u64::from(fats) * u64::from(fat) + u64::from(root);
    let known = boot[0x1FE..] == [0x55, 0xAA] && short(&boot, 11) == BLOCK as u32 && cluster != 0 && fats != 0;
    let Some(clusters) = u64::from(size).checked_sub(before).filter(|_| known).map(|s| s / u64::from(cluster)) else {
        return Ok(None);
    };
    let bits: u64 = match clusters {
        0..4085 => 12,
        4085..65525 => 16,
        _ => 32,
    };
    let bytes = ((clusters + 2) * bits).div_ceil(8);
    if bytes > u64::from(fat) * BLOCK as u64 {
        return Ok(None);
    }
    let mut table = vec![0; (bytes as usize).next_multiple_of(BLOCK)];
    device.read(u64::from(start) + u64::from(reserved), &mut table)?;
    let free = (2..clusters as usize + 2).filter(|&n| match bits {
        12 => {
            let pair = u16::from_le_bytes([table[n * 3 / 2], table[n * 3 / 2 + 1]]);
            (if n % 2 == 0 { pair & 0xFFF } else { pair >> 4 }) == 0
        }
        16 => table[2 * n..][..2] == [0; 2],
        _ => table[4 * n..][..3] == [0; 3] && table[4 * n + 3] & 0x0F == 0,
    });
    let cluster = u64::from(cluster) * BLOCK as u64;
    Ok(Some((clusters * cluster, free.count() as u64 * cluster)))
}

fn put(block: &mut [u8; BLOCK], at: usize, bytes: &[u8]) {
    block[at..at + bytes.len()].copy_from_slice(bytes);
}
