//! The games in the content of a Series 40 firmware \[H, all contents of the 2700\].
//!
//! The content is a FAT16 file system on flash. Each erase block of 128 KB begins with 8 bytes, and
//! then has sectors, each behind 8 more bytes: `F0 FF FF FF` and its number (little-endian). Nokia's
//! games are in the folder `predefjava/predefgames`: in Java each with a `.jad`, a text with its name, or in
//! Flash Lite as a `.nfl`.

const BLOCK: usize = 128 << 10;
const SECTOR: usize = 512;
const FOLDER: [&str; 2] = ["predefjava", "predefgames"];
/// No folder or `.jad` is longer; there are never as many sectors in a chain.
const LONGEST: usize = 1 << 20;

/// The names of the games that a new phone with this content has, in alphabetical order.
pub fn games(content: &[u8]) -> Vec<String> {
    Files::new(content).and_then(|files| files.games()).unwrap_or_default()
}

struct Files<'a> {
    /// By their numbers. What is not there was never written.
    sectors: Vec<Option<&'a [u8]>>,
    /// Sectors in a cluster.
    cluster: usize,
    /// First sectors of the table, of the first folder and of the clusters.
    table: usize,
    root: usize,
    data: usize,
}

struct Entry {
    name: String,
    folder: bool,
    cluster: u16,
    size: usize,
}

fn half(bytes: &[u8], at: usize) -> usize {
    bytes.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]).into())
}

impl<'a> Files<'a> {
    fn new(content: &'a [u8]) -> Option<Self> {
        let mut sectors = vec![None; content.len() / SECTOR];
        for sector in content.chunks(BLOCK).flat_map(|block| block.get(8..).unwrap_or_default().chunks_exact(8 + SECTOR)) {
            let (head, data) = sector.split_at(8);
            let number = u32::from_le_bytes(head[4..].try_into().ok()?);
            if let ([0xF0, 0xFF, 0xFF, 0xFF], Some(place)) = (&head[..4], sectors.get_mut(number as usize)) {
                *place = Some(data);
            }
        }
        let boot = (*sectors.first()?)?;
        if half(boot, 11) != SECTOR || boot[13] == 0 {
            return None;
        }
        let table = half(boot, 14);
        let root = table + usize::from(boot[16]) * half(boot, 22);
        Some(Files { sectors, cluster: boot[13].into(), table, root, data: root + half(boot, 17) / 16 })
    }

    fn sector(&self, n: usize) -> &'a [u8] {
        self.sectors.get(n).copied().flatten().unwrap_or(&[0; SECTOR])
    }

    /// A file or folder that begins in this cluster.
    fn read(&self, mut cluster: u16) -> Vec<u8> {
        let mut bytes = Vec::new();
        while (2..0xFFF0).contains(&cluster) && bytes.len() < LONGEST {
            let n = usize::from(cluster);
            (0..self.cluster).for_each(|i| bytes.extend(self.sector(self.data + (n - 2) * self.cluster + i)));
            cluster = half(self.sector(self.table + n / 256), n % 256 * 2) as u16;
        }
        bytes
    }

    /// The name of a game, if this file has one.
    fn name(&self, file: &Entry) -> Option<String> {
        let (stem, ending) = file.name.rsplit_once('.')?;
        let name = if ending.eq_ignore_ascii_case("jad") {
            let mut text = self.read(file.cluster);
            text.truncate(file.size);
            let text = String::from_utf8_lossy(&text);
            title(text.lines().find_map(|line| line.trim_start_matches('\u{FEFF}').strip_prefix("MIDlet-Name:"))?.trim())?.to_owned()
        } else if ending.eq_ignore_ascii_case("nfl") {
            // Sudoku is one in Flash Lite, and has only the name of its file
            let mut letters = stem.chars();
            letters.next()?.to_uppercase().chain(letters).collect()
        } else {
            return None;
        };
        (!name.is_empty()).then(|| name.chars().filter(|c| !c.is_control()).take(40).collect())
    }

    fn games(&self) -> Option<Vec<String>> {
        let mut folder: Vec<u8> = (self.root..self.data).flat_map(|n| self.sector(n)).copied().collect();
        for name in FOLDER {
            folder = self.read(entries(&folder).into_iter().find(|e| e.folder && e.name.eq_ignore_ascii_case(name))?.cluster);
        }
        let mut games: Vec<String> = entries(&folder).iter().filter(|e| !e.folder).filter_map(|e| self.name(e)).collect();
        games.sort();
        games.dedup();
        Some(games)
    }
}

/// As people know the games of the 2700 whose files say it in another way. `None`: it is no game.
fn title(name: &str) -> Option<&str> {
    Some(match name {
        "Asphalt4 Elite Racing" | "Asphalt4: Elite Racing" => "Asphalt 4: Elite Racing",
        "Asphalt 4 DEMO" => "Asphalt 4 Demo",
        "BejeweledTwist" => "Bejeweled Twist",
        "Brain Challenge Vol2 Stress Management" => "Brain Challenge 2: Stress Management",
        "NFSProStreet" => "Need for Speed ProStreet",
        "SPORE" => "Spore",
        "Ovi Store" => return None,
        _ => name,
    })
}

/// What is in a folder.
fn entries(folder: &[u8]) -> Vec<Entry> {
    let (mut all, mut long) = (Vec::new(), String::new());
    for e in folder.chunks_exact(32).take_while(|e| e[0] != 0) {
        if e[11] == 0x0F {
            // 13 letters of a long name; its end comes first
            let letters = [&e[1..11], &e[14..26], &e[28..32]].concat();
            let letters: Vec<_> = letters.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
            long.insert_str(0, &String::from_utf16_lossy(&letters));
            continue;
        }
        let name = std::mem::take(&mut long);
        // deleted, this folder, the one above, or the name of the whole
        if !matches!(e[0], 0xE5 | b'.') && e[11] & 8 == 0 {
            let size = u32::from_le_bytes([e[28], e[29], e[30], e[31]]) as usize;
            all.push(Entry { name, folder: e[11] & 16 != 0, cluster: half(e, 26) as u16, size });
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, folder: bool, cluster: u16, size: u32) -> Vec<u8> {
        let mut letters: Vec<u16> = name.encode_utf16().collect();
        letters.resize(26, 0);
        let part = |letters: &[u16]| {
            let b: Vec<u8> = letters.iter().flat_map(|c| c.to_le_bytes()).collect();
            [&[1], &b[..10], &[0x0F, 0, 0], &b[10..22], &[0, 0], &b[22..]].concat()
        };
        let mut short = [b"SHORT~1    ".to_vec(), vec![if folder { 16 } else { 0 }; 1], vec![0; 14]].concat();
        short.extend(cluster.to_le_bytes());
        short.extend(size.to_le_bytes());
        [part(&letters[13..]), part(&letters[..13]), short].concat()
    }

    /// The sectors of a content with one game, whose text goes over two clusters.
    fn content() -> Vec<u8> {
        let mut boot = vec![0; 32];
        (boot[12], boot[13], boot[14], boot[16], boot[17], boot[22]) = (2, 1, 1, 1, 16, 1);
        let table: Vec<u8> = [0xFFF8u16, 0xFFFF, 0xFFFF, 0xFFFF, 6, 0, 0xFFFF].iter().flat_map(|c| c.to_le_bytes()).collect();
        let text = format!("X: {}\r\nMIDlet-Name: Snake III\r\n", "x".repeat(495));
        let (one, two) = text.as_bytes().split_at(SECTOR);
        let games = [entry("snake3d_O.jad", false, 4, text.len() as u32), entry("snake3d_O.jar", false, 9, 5), entry("sudoku.nfl", false, 9, 5)].concat();
        let sectors = [(0, &boot[..]), (1, &table), (2, &entry("predefjava", true, 2, 0)), (3, &entry("predefgames", true, 3, 0)), (4, &games), (7, two), (5, one)];
        let mut content = vec![0xF0; 8];
        for (n, data) in sectors {
            content.extend([0xF0, 0xFF, 0xFF, 0xFF, n, 0, 0, 0]);
            content.extend(data);
            content.resize(content.len().next_multiple_of(8 + SECTOR) + 8, 0);
        }
        content
    }

    #[test]
    fn the_names_are_in_the_files_of_the_games() {
        assert_eq!(games(&content()), ["Snake III", "Sudoku"]);
    }

    #[test]
    fn a_damaged_content_has_none_or_some() {
        let whole = content();
        for at in 0..whole.len() {
            let mut bad = whole.clone();
            bad[at] ^= 0xFF;
            games(&bad);
        }
        (0..whole.len()).step_by(7).for_each(|len| drop(games(&whole[..len])));
        // a chain that ends in itself
        let mut bad = whole;
        bad[8 + 520 + 8 + 8] = 4;
        games(&bad);
    }
}
