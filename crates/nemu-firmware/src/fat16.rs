//! FAT16 sectors in Nokia's 128 KiB flash erase blocks [H]. No host filesystem is mounted.

const BLOCK: usize = 128 << 10;
const SECTOR: usize = 512;
const LONGEST: usize = 1 << 20;
const ABSENT: usize = usize::MAX;

pub(crate) struct Files<'a> {
    flash: &'a [u8],
    /// Byte positions of logical sectors; absent sectors have never been written.
    sectors: Vec<usize>,
    cluster: usize,
    table: usize,
    root: usize,
    data: usize,
}

pub(crate) struct Entry {
    pub name: String,
    pub folder: bool,
    pub cluster: u16,
    pub size: usize,
}

fn half(bytes: &[u8], at: usize) -> usize {
    bytes.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]).into())
}

impl<'a> Files<'a> {
    pub fn new(flash: &'a [u8]) -> Option<Self> {
        let mut sectors = vec![ABSENT; flash.len() / SECTOR];
        for (block_index, block) in flash.chunks(BLOCK).enumerate() {
            for (sector_index, sector) in block.get(8..).unwrap_or_default().chunks_exact(8 + SECTOR).enumerate() {
                let number = u32::from_le_bytes(sector[4..8].try_into().ok()?) as usize;
                if sector[..4] == [0xF0, 0xFF, 0xFF, 0xFF] {
                    if let Some(place) = sectors.get_mut(number) {
                        *place = block_index * BLOCK + 8 + sector_index * (8 + SECTOR) + 8;
                    }
                }
            }
        }
        let boot_at = *sectors.first()?;
        let boot = flash.get(boot_at..boot_at.checked_add(SECTOR)?)?;
        if half(boot, 11) != SECTOR || boot[13] == 0 { return None; }
        let table = half(boot, 14);
        let root = table + usize::from(boot[16]) * half(boot, 22);
        Some(Self { flash, sectors, cluster: boot[13].into(), table, root, data: root + half(boot, 17) / 16 })
    }

    fn sector(&self, n: usize) -> &[u8] {
        self.sectors.get(n).and_then(|at| self.flash.get(*at..at.checked_add(SECTOR)?)).unwrap_or(&[0; SECTOR])
    }

    pub fn root(&self) -> Vec<u8> {
        (self.root..self.data).flat_map(|n| self.sector(n)).copied().collect()
    }

    pub fn read(&self, mut cluster: u16) -> Vec<u8> {
        let mut bytes = Vec::new();
        while (2..0xFFF0).contains(&cluster) && bytes.len() < LONGEST {
            let n = usize::from(cluster);
            for i in 0..self.cluster { bytes.extend(self.sector(self.data + (n - 2) * self.cluster + i)); }
            cluster = half(self.sector(self.table + n / 256), n % 256 * 2) as u16;
        }
        bytes
    }
}

pub(crate) fn entries(folder: &[u8]) -> Vec<Entry> {
    let (mut all, mut long) = (Vec::new(), String::new());
    for e in folder.chunks_exact(32).take_while(|e| e[0] != 0) {
        if e[11] == 0x0F {
            let letters = [&e[1..11], &e[14..26], &e[28..32]].concat();
            let letters: Vec<_> = letters.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
            long.insert_str(0, &String::from_utf16_lossy(&letters));
            continue;
        }
        let name = std::mem::take(&mut long);
        if !matches!(e[0], 0xE5 | b'.') && e[11] & 8 == 0 {
            let size = u32::from_le_bytes([e[28], e[29], e[30], e[31]]) as usize;
            all.push(Entry { name, folder: e[11] & 16 != 0, cluster: half(e, 26) as u16, size });
        }
    }
    all
}
