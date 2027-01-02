//! FAT16 sectors in Nokia's 128 KiB flash erase blocks [H]. No host filesystem is mounted.

const BLOCK: usize = 128 << 10;
/// The first bytes of a block.
const HEAD: [u8; 2] = [0xF0, 0xF0];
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
    pub at: usize,
}

fn half(bytes: &[u8], at: usize) -> usize {
    bytes.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]).into())
}

impl<'a> Files<'a> {
    pub fn new(flash: &'a [u8]) -> Option<Self> {
        let mut sectors = vec![ABSENT; flash.len() / SECTOR];
        // the 5300's blocks have half the size: then there are heads in the middle, too
        let halves = flash.chunks(BLOCK).filter(|b| b.starts_with(&HEAD)).map(|b| b[b.len().min(BLOCK / 2)..].starts_with(&HEAD));
        let (small, large): (Vec<_>, Vec<_>) = halves.partition(|&small| small);
        let size = if small.len() > large.len() { BLOCK / 2 } else { BLOCK };
        for (block_index, block) in flash.chunks(size).enumerate() {
            for (sector_index, sector) in block.get(8..).unwrap_or_default().chunks_exact(8 + SECTOR).enumerate() {
                let number = u32::from_le_bytes(sector[4..8].try_into().ok()?) as usize;
                if sector[..4] == [0xF0, 0xFF, 0xFF, 0xFF] {
                    if let Some(place) = sectors.get_mut(number) {
                        *place = block_index * size + 8 + sector_index * (8 + SECTOR) + 8;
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
    for (at, e) in folder.chunks_exact(32).enumerate().take_while(|(_, e)| e[0] != 0) {
        if e[11] == 0x0F {
            let letters = [&e[1..11], &e[14..26], &e[28..32]].concat();
            let letters: Vec<_> = letters.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
            long.insert_str(0, &String::from_utf16_lossy(&letters));
            continue;
        }
        let name = std::mem::take(&mut long);
        if !matches!(e[0], 0xE5 | b'.') && e[11] & 8 == 0 {
            let size = u32::from_le_bytes([e[28], e[29], e[30], e[31]]) as usize;
            all.push(Entry { name, folder: e[11] & 16 != 0, cluster: half(e, 26) as u16, size, at: at * 32 });
        }
    }
    all
}

struct Directory {
    bytes: Vec<u8>,
    sectors: Vec<usize>,
}

pub(crate) type Changes = Vec<(usize, [u8; SECTOR])>;

/// An entry without a name, of 2007-01-01 like those that the phone makes by itself [M].
const ENTRY: [u8; 32] = {
    let mut entry = [0; 32];
    (entry[16], entry[17], entry[24], entry[25]) = (0x21, 0x36, 0x21, 0x36);
    entry
};
const FOLDER: u8 = 0x10;

impl Files<'_> {
    fn chain(&self, mut cluster: u16) -> Option<Vec<u16>> {
        let mut chain = Vec::new();
        if cluster == 0 { return Some(chain); }
        while (2..0xFFF0).contains(&cluster) {
            if chain.len() * self.cluster * SECTOR >= LONGEST { return None; }
            chain.push(cluster);
            cluster = half(self.sector(self.table + usize::from(cluster) / 256), usize::from(cluster) % 256 * 2) as u16;
        }
        (cluster >= 0xFFF8).then_some(chain)
    }

    fn directory(&self, path: &[&str]) -> Option<Directory> {
        let mut directory = Directory { bytes: self.root(), sectors: (self.root..self.data).collect() };
        for part in path {
            let entry = entries(&directory.bytes).into_iter().find(|e| e.folder && e.name.eq_ignore_ascii_case(part))?;
            let sectors: Vec<usize> = self.chain(entry.cluster)?.into_iter().flat_map(|c| self.sectors_of(c)).collect();
            let bytes = sectors.iter().flat_map(|n| self.sector(*n)).copied().collect();
            directory = Directory { bytes, sectors };
        }
        Some(directory)
    }

    pub fn file(&self, path: &[&str]) -> Option<Vec<u8>> {
        let (name, folders) = path.split_last()?;
        let directory = self.directory(folders)?;
        let entry = entries(&directory.bytes).into_iter().find(|e| !e.folder && e.name.eq_ignore_ascii_case(name))?;
        self.chain(entry.cluster)?;
        let mut data = self.read(entry.cluster);
        if data.len() < entry.size { return None; }
        data.truncate(entry.size);
        Some(data)
    }

    /// Plan every change before touching flash. Reuse only mapped, free clusters: no new
    /// translation-layer erase blocks or firmware filesystem journals are manufactured.
    pub fn replace(&self, path: &[&str], updates: &[(&str, &[u8])]) -> Option<Changes> {
        let boot = self.sector(0);
        if &boot[54..62] != b"FAT16   " || !(1..=2).contains(&boot[16]) { return None; }
        let mut directory = self.directory(path)?;
        let template = entries(&directory.bytes).into_iter().find(|e| !e.folder);
        let template = template.and_then(|e| directory.bytes.get(e.at..e.at + 32)?.try_into().ok()).unwrap_or(ENTRY);
        let mut plan = Plan::new(self);
        for (name, data) in updates {
            if data.len() > LONGEST { return None; }
            let entry = entries(&directory.bytes).into_iter().find(|e| !e.folder && e.name.eq_ignore_ascii_case(name));
            let (at, old_cluster) = match entry {
                Some(entry) => (entry.at, entry.cluster),
                None => (plan.insert(&mut directory, name, template)?, 0),
            };
            let mut chain = self.chain(old_cluster)?;
            let wanted = data.len().div_ceil(self.cluster * SECTOR);
            for &cluster in chain.iter().skip(wanted) { plan.fat(cluster, 0)?; }
            chain.truncate(wanted);
            while chain.len() < wanted { chain.push(plan.allocate()?); }
            for (i, &cluster) in chain.iter().enumerate() {
                plan.fat(cluster, chain.get(i + 1).copied().unwrap_or(0xFFFF))?;
                for sector in 0..self.cluster {
                    let logical = self.data + (usize::from(cluster) - 2) * self.cluster + sector;
                    let first = (i * self.cluster + sector) * SECTOR;
                    let end = (first + SECTOR).min(data.len());
                    let to = plan.edit(logical)?;
                    to.fill(0);
                    if first < end { to[..end - first].copy_from_slice(&data[first..end]); }
                }
            }
            directory.bytes[at + 26..at + 28].copy_from_slice(&chain.first().copied().unwrap_or(0).to_le_bytes());
            directory.bytes[at + 28..at + 32].copy_from_slice(&(data.len() as u32).to_le_bytes());
        }
        plan.write(&directory)?;
        Some(plan.changes())
    }

    /// Plan an empty folder. Nothing changes if it is there.
    pub fn make_folder(&self, parent: &[&str], name: &str) -> Option<Changes> {
        let mut directory = self.directory(parent)?;
        if entries(&directory.bytes).iter().any(|e| e.folder && e.name.eq_ignore_ascii_case(name)) { return Some(Vec::new()); }
        // 0 stands for the root
        let above = directory.sectors.first()?.checked_sub(self.data).map_or(0, |n| n / self.cluster + 2) as u16;
        let mut plan = Plan::new(self);
        let at = plan.insert(&mut directory, name, ENTRY)?;
        let cluster = plan.allocate()?;
        plan.fat(cluster, 0xFFFF)?;
        directory.bytes[at + 11] = FOLDER | 6; // hidden, system
        directory.bytes[at + 26..at + 28].copy_from_slice(&cluster.to_le_bytes());
        let mut bytes = vec![0; self.cluster * SECTOR];
        for (entry, (name, to)) in bytes.chunks_exact_mut(32).zip([(b".          ", cluster), (b"..         ", above)]) {
            entry.copy_from_slice(&ENTRY);
            entry[..11].copy_from_slice(name);
            entry[11] = FOLDER;
            entry[26..28].copy_from_slice(&to.to_le_bytes());
        }
        plan.write(&Directory { bytes, sectors: self.sectors_of(cluster).collect() })?;
        plan.write(&directory)?;
        Some(plan.changes())
    }

    fn sectors_of(&self, cluster: u16) -> std::ops::Range<usize> {
        let first = self.data + (usize::from(cluster) - 2) * self.cluster;
        first..first + self.cluster
    }
}

struct Plan<'f, 'a> {
    files: &'f Files<'a>,
    sectors: std::collections::BTreeMap<usize, [u8; SECTOR]>,
    next_free: u16,
}

impl<'f, 'a> Plan<'f, 'a> {
    fn new(files: &'f Files<'a>) -> Self {
        Plan { files, sectors: std::collections::BTreeMap::new(), next_free: 2 }
    }

    fn write(&mut self, directory: &Directory) -> Option<()> {
        for (&logical, bytes) in directory.sectors.iter().zip(directory.bytes.chunks_exact(SECTOR)) {
            if self.files.sector(logical) != bytes { self.edit(logical)?.copy_from_slice(bytes); }
        }
        Some(())
    }

    fn changes(self) -> Changes {
        self.sectors.into_iter().map(|(logical, bytes)| (self.files.sectors[logical], bytes)).collect()
    }

    /// A new entry in a folder, which gets longer if it is full.
    fn insert(&mut self, directory: &mut Directory, name: &str, template: [u8; 32]) -> Option<usize> {
        loop {
            if let Some(at) = insert(&mut directory.bytes, name, template) { return Some(at); }
            // the root cannot grow
            let last = directory.sectors.last()?.checked_sub(self.files.data)? / self.files.cluster + 2;
            if directory.bytes.len() >= LONGEST { return None; }
            let cluster = self.allocate()?;
            self.fat(last as u16, cluster)?;
            self.fat(cluster, 0xFFFF)?;
            directory.sectors.extend(self.files.sectors_of(cluster));
            directory.bytes.resize(directory.bytes.len() + self.files.cluster * SECTOR, 0);
        }
    }

    fn edit(&mut self, logical: usize) -> Option<&mut [u8; SECTOR]> {
        let at = *self.files.sectors.get(logical)?;
        self.files.flash.get(at..at.checked_add(SECTOR)?)?;
        Some(self.sectors.entry(logical).or_insert_with(|| {
            let mut bytes = [0; SECTOR];
            bytes.copy_from_slice(self.files.sector(logical));
            bytes
        }))
    }

    fn fat(&mut self, cluster: u16, value: u16) -> Option<()> {
        let copies = self.files.sector(0)[16];
        let length = half(self.files.sector(0), 22);
        for copy in 0..usize::from(copies) {
            let sector = self.files.table + copy * length + usize::from(cluster) / 256;
            let at = usize::from(cluster) % 256 * 2;
            self.edit(sector)?[at..at + 2].copy_from_slice(&value.to_le_bytes());
        }
        Some(())
    }

    fn allocate(&mut self) -> Option<u16> {
        let total = half(self.files.sector(0), 19);
        let clusters = total.checked_sub(self.files.data)? / self.files.cluster;
        while usize::from(self.next_free) < clusters + 2 && self.next_free < 0xFFF0 {
            let cluster = self.next_free;
            self.next_free += 1;
            if half(self.files.sector(self.files.table + usize::from(cluster) / 256), usize::from(cluster) % 256 * 2) != 0 { continue; }
            let first = self.files.data + (usize::from(cluster) - 2) * self.files.cluster;
            if !(first..first + self.files.cluster).all(|n| self.files.sectors.get(n).is_some_and(|at| *at != ABSENT)) { continue; }
            return Some(cluster);
        }
        None
    }
}

fn insert(folder: &mut [u8], name: &str, template: [u8; 32]) -> Option<usize> {
    let mut letters: Vec<u16> = name.encode_utf16().collect();
    if letters.is_empty() || letters.len() > 255 { return None; }
    letters.push(0);
    let long = letters.len().div_ceil(13);
    letters.resize(long * 13, 0xFFFF);
    let end = folder.chunks_exact(32).position(|e| e[0] == 0).unwrap_or(folder.len() / 32);
    let mut available = 0;
    let mut position = None;
    for (i, entry) in folder.chunks_exact(32).enumerate() {
        available = if i >= end || entry[0] == 0xE5 { available + 1 } else { 0 };
        if available == long + 1 { position = Some((i - long) * 32); break; }
    }
    let position = position?;
    let short = (0..100).find_map(|n| {
        let candidate = format!("NEMUCA{n:02}CER");
        (!folder.chunks_exact(32).take(end).any(|e| e[..11] == *candidate.as_bytes()))
            .then(|| candidate.into_bytes())
    })?;
    let checksum = short.iter().fold(0u8, |sum, b| sum.rotate_right(1).wrapping_add(*b));
    for n in 0..long {
        let order = long - n;
        let mut entry = [0; 32];
        entry[0] = order as u8 | if n == 0 { 0x40 } else { 0 };
        entry[11] = 0x0F;
        entry[13] = checksum;
        for (at, letter) in [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30].into_iter()
            .zip(letters[(order - 1) * 13..order * 13].iter()) {
            entry[at..at + 2].copy_from_slice(&letter.to_le_bytes());
        }
        folder[position + n * 32..position + (n + 1) * 32].copy_from_slice(&entry);
    }
    let at = position + long * 32;
    folder[at..at + 32].copy_from_slice(&template);
    folder[at..at + 11].copy_from_slice(&short);
    folder[at + 11] = 0x20;
    if at / 32 >= end && at + 32 < folder.len() { folder[at + 32] = 0; }
    Some(at)
}
