//! The games in the content of a Series 40 firmware \[H, all contents of the 2700\].
//!
//! The content is a FAT16 file system on flash. Each erase block of 128 KB begins with 8 bytes, and
//! then has sectors, each behind 8 more bytes: `F0 FF FF FF` and its number (little-endian). Nokia's
//! games are in the folder `predefjava/predefgames`: in Java each with a `.jad`, a text with its name, or in
//! Flash Lite as a `.nfl`. Those of Gameloft that are only to try have `more_games_status: on` there,
//! and the address of a shop.

use crate::fat16::{entries, Entry, Files};

const FOLDER: [&str; 2] = ["predefjava", "predefgames"];
#[cfg(test)]
const SECTOR: usize = 512;

/// The names of the games that a new phone with this content has, in alphabetical order.
pub fn games(content: &[u8]) -> Vec<String> {
    Files::new(content).and_then(|files| files.games()).unwrap_or_default()
}

impl Files<'_> {
    /// The name of a game, if this file has one.
    fn name(&self, file: &Entry) -> Option<String> {
        let (stem, ending) = file.name.rsplit_once('.')?;
        let name: String = if ending.eq_ignore_ascii_case("jad") {
            let mut text = self.read(file.cluster);
            text.truncate(file.size);
            return described(&String::from_utf8_lossy(&text));
        } else if ending.eq_ignore_ascii_case("nfl") {
            // Sudoku is one in Flash Lite, and has only the name of its file
            let mut letters = stem.chars();
            letters.next()?.to_uppercase().chain(letters).collect()
        } else {
            return None;
        };
        clean(&name)
    }

    fn games(&self) -> Option<Vec<String>> {
        let mut folder = self.root();
        for name in FOLDER {
            folder = self.read(entries(&folder).into_iter().find(|e| e.folder && e.name.eq_ignore_ascii_case(name))?.cluster);
        }
        let mut games: Vec<String> = entries(&folder).iter().filter(|e| !e.folder).filter_map(|e| self.name(e)).collect();
        games.sort();
        games.dedup();
        Some(games)
    }
}

/// A name that can be shown.
fn clean(name: &str) -> Option<String> {
    (!name.is_empty()).then(|| name.chars().filter(|c| !c.is_control()).take(40).collect())
}

/// The name in the text of a `.jad`.
fn described(jad: &str) -> Option<String> {
    let value = |key| jad.lines().find_map(|line| line.trim_start_matches('\u{FEFF}').strip_prefix(key)).map(str::trim);
    let name = clean(title(value("MIDlet-Name:")?)?)?;
    let demo = value("more_games_status:") == Some("on") && !name.to_lowercase().contains("demo");
    Some(if demo { name + " (demo)" } else { name })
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

    /// The sector of the game's text is in the second block of 64 KB.
    #[test]
    fn a_5300_has_smaller_blocks() {
        let large = content();
        let (first, second) = large[8..].split_at(5 * 520);
        let mut small = vec![0xF0; 8];
        small.extend(first);
        small.resize(64 << 10, 0xFF);
        small.extend([0xF0; 8]);
        small.extend(second);
        assert_eq!(games(&small), ["Snake III", "Sudoku"]);
    }

    #[test]
    fn a_game_to_try_says_so() {
        let jad = |name, more| described(&format!("MIDlet-Name: {name}\r\nMIDlet-Vendor: Nokia\r\n{more}"));
        assert_eq!(jad("Diamond Rush", "").as_deref(), Some("Diamond Rush"));
        assert_eq!(jad("Asphalt4 Elite Racing", "more_games_status: on\r\n").as_deref(), Some("Asphalt 4: Elite Racing (demo)"));
        assert_eq!(jad("Asphalt 4 DEMO", "more_games_status: on\r\n").as_deref(), Some("Asphalt 4 Demo"));
        assert_eq!(jad("Tetris", "more_games_status: off\r\n").as_deref(), Some("Tetris"));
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
