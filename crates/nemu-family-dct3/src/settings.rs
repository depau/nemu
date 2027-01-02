//! The settings of a new phone. Nokia's firmware keeps them in the flash, in place of an EEPROM.
//! If the area is erased the firmware formats it, but then says "contact service", because the
//! factory's part is missing. This is that part, with values of our own; where erased memory stays,
//! the firmware makes its defaults from it.
//!
//! The flash has a journal: a header, one record with all of the EEPROM, then later changes
//! \[M, bitplane's nse5_pmm_journal.py\]. The meaning of the values was found with firmware 5.79,
//! by trying and in its program \[M\]; 5.13, 6.07, 6.39 and RetroHack 1.00 take them, too. 6.39
//! keeps the profiles and more 0x4C0 bytes further on, Mod 8.1 a few bytes before; see [`place`].
//!
//! A new phone shows in all menus what it shows after "Restore factory settings", which are Nokia's
//! own defaults \[H\]. The reset leaves out some: the games are as in a phone that nobody had played
//! on \[M\]; the language follows the SIM card, and the contrast is what the firmware makes of erased
//! memory \[I\]. The picture messages that Nokia put in are missing.

use std::ops::Range;

/// As the firmware writes it, with version 3.
const HEADER: [u8; 0x20] = [
    0xF0, 0xF0, 0xFF, 0xF8, 0x00, 0x01, b'E', b'E', b'P', b'R', b'O', b'M', 0x00, 0x00, 0x00, 0x01, //
    0xFF, 0xFF, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
];

/// How General, Silent, Discreet, Loud and two of the user's own sound, as "Restore factory settings"
/// of 5.79 writes it \[H\]: volume (6 to 10), alert (1 = ringing, 2 = one beep, 4 = none), tune (0x3A is
/// Nokia's), tones of the keys (0 to 2, 0xFF = off), of warnings and games (4, 0xFF = off), vibration,
/// alert for messages (0 to 4), and five of unknown meaning.
const PROFILES: [[u8; 12]; 6] = [
    [9, 1, 0x3A, 1, 4, 1, 1, 0x19, 0, 0, 0x0E, 0],
    [6, 4, 0x3A, 0xFF, 0xFF, 0, 0, 0x19, 1, 0, 0x0F, 0],
    [6, 2, 0x3A, 0, 0xFF, 1, 3, 0x19, 1, 0, 0x10, 0],
    [10, 1, 0x3A, 2, 4, 1, 2, 0x19, 1, 0, 0x11, 0],
    [8, 1, 0x7C, 1, 4, 1, 1, 0x19, 1, 0, 0x12, 0],
    [8, 1, 0x3A, 1, 4, 1, 1, 0x19, 0, 0, 0x0E, 0],
];

/// The 3410's six profiles, as its v5.06c "Restore factory settings" writes them [H].
/// The first eight fields match the 3310's. Two additional bytes precede the name identifier.
const NHM2_PROFILES: [[u8; 14]; 6] = [
    [9, 1, 0x3A, 1, 4, 1, 1, 0x19, 0, 0, 0, 0x14, 0, 0],
    [6, 4, 0x3A, 0xFF, 0xFF, 0, 0, 0x19, 0, 1, 0, 0x15, 0, 0],
    [6, 2, 0x3A, 0, 0xFF, 1, 3, 0x19, 0, 1, 0, 0x16, 0, 0],
    [10, 1, 0x3A, 2, 4, 1, 2, 0x19, 0, 1, 0, 0x17, 0, 0],
    [8, 1, 0x83, 1, 4, 1, 1, 0x19, 0, 1, 0, 0x18, 0, 0],
    [8, 1, 0x3A, 1, 4, 1, 1, 0x19, 0, 0, 0, 0x14, 0, 0],
];

/// The size of the 8210's EEPROM.
pub(crate) const NSM3: usize = 0x8000;

/// The 8210's seven profiles, as "Restore factory settings" of its 5.31 writes them \[H\]: the fields of
/// the 3310's from the second on, and 0x16 is Nokia's tune.
const NSM3_PROFILES: [[u8; 12]; 7] = [
    [0, 9, 1, 0x16, 1, 4, 1, 1, 0, 0, 0xFF, 0xFF],
    [0, 6, 4, 0x16, 0xFF, 0xFF, 1, 0, 0, 0, 0xFF, 0xFF],
    [0, 6, 2, 0x16, 0, 0xFF, 0, 3, 0, 0, 0xFF, 0xFF],
    [0, 10, 1, 0x16, 2, 4, 1, 2, 0, 0, 0xFF, 0xFF],
    [0, 10, 4, 0x16, 1, 4, 1, 4, 0, 0, 0xFF, 0xFF],
    [1, 8, 1, 0x16, 1, 4, 0, 1, 0, 0, 0xFF, 0xFF],
    [0, 9, 1, 0x16, 1, 4, 1, 1, 0, 0, 0xFF, 0xFF],
];

/// The operator's logo that a phone shows in Nemu's network instead of its number, 72 x 14 dots.
const LOGO: [&[u8; 35]; 10] = [
    b"##...##............................",
    b"###..##............................",
    b"###..##............................",
    b"####.##...####...#####.###...##..##",
    b"##.#.##..##..##..##.###.###..##..##",
    b"##.####..##..##..##..##..##..##..##",
    b"##..###..######..##..##..##..##..##",
    b"##..###..##......##..##..##..##..##",
    b"##...##..##..##..##..##..##..##.###",
    b"##...##...####...##..##..##...###.#",
];

/// As the firmware saves it when it comes in a message: the network 001 01, 5 bytes of unknown meaning, and
/// the picture, 9 bytes for a line \[H, 5.79\].
pub(crate) fn logo() -> [u8; 0x88] {
    let mut saved = [0; 0x88];
    saved[..3].copy_from_slice(&[0x00, 0xF1, 0x10]);
    for (y, line) in LOGO.iter().enumerate() {
        for x in (0..line.len()).filter(|&x| line[x] == b'#') {
            let dot = (y + 2) * 72 + x + 18;
            saved[8 + dot / 8] |= 0x80 >> (dot % 8);
        }
    }
    saved
}

/// The 3410 moved its operator logo from the EEPROM to PMMCAT file 0x89, instance 0 [H, v5.06c].
/// A file has a 12-byte header: live flags, kind, instance, 0x55, padding, length, end offset.
/// Its data is 0x001E, the three-byte network, four unused bytes, the 126-byte bitmap and a pad.
/// The 3310 has five unused bytes instead. The rest of the catalogue is made by the firmware.
pub(crate) fn catalog(size: usize) -> Option<Vec<u8>> {
    if size == NHM6 {
        return Some(services());
    }
    if size != 0x1390 {
        return None;
    }
    let mut saved = [0; 0xB4];
    saved[..32].copy_from_slice(&[
        0xF0, 0xF0, 0xFF, 0xF8, 0, 2, b'P', b'M', b'M', b'C', b'A', b'T', 0, 0, 0, 1,
        0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0, 2, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    ]);
    saved[32..44].copy_from_slice(&[0xF4, 0x89, 0, 0, 0x55, 0xFF, 0xFF, 0xFF, 0, 0x88, 0, 0xB4]);
    saved[44..46].copy_from_slice(&[0, 0x1E]);
    let picture = logo();
    saved[46..49].copy_from_slice(&picture[..3]);
    saved[53..179].copy_from_slice(&picture[8..134]);
    Some(saved.into())
}

/// The storage of a new 3330 with its five sets of settings for Services, as the firmware makes it, but the first
/// set leads to Nemu's gateway: this phone has no use for an operator's message with them. The firmware adds the
/// rest, but not what is missing of these \[H, 4.50: an empty phone, and one after the settings were typed in\].
fn services() -> Vec<u8> {
    let mut storage = vec![0xFF; 32];
    storage[..16].copy_from_slice(&[0xF0, 0xF0, 0xFF, 0xF8, 0, 2, b'P', b'M', b'M', 0, 0, 0x11, 0, 0, 0, 1]);
    (storage[16..18]).fill(0);
    storage[24..26].copy_from_slice(&[0, 1]);
    // Like those of the 3410, but the two bytes before the length are the sum of the data, which begins with 3.
    let mut put = |kind: u8, instance: u8, data: &[u8]| {
        let data = [&[3], data].concat();
        let mut record = record(kind, instance.into(), storage.len(), &data);
        record[6..8].copy_from_slice(&data.iter().map(|&b| u16::from(b)).sum::<u16>().to_be_bytes());
        storage.extend(record);
    };
    // the set that counts
    put(6, 0, &[1, 0, 0, 0]);
    for set in 0..5 {
        // its texts for the start page and the name, and whether it has the first
        put(7, set, &[1, u8::from(set == 0), 0, 2 * set, 0, 2 * set + 1, 0, 0]);
        put(9, 30 + 2 * set, &[0, 0, 0, 70 + 6 * set, 0, 71 + 6 * set, 0, 72 + 6 * set]);
        put(9, 31 + 2 * set, &[0, 0, 0, 73 + 6 * set, 0, 74 + 6 * set, 0, 75 + 6 * set]);
    }
    // two ways to connect for each: a text message, or a data call with address, number, user and password
    for way in 0..10 {
        put(8, way, &[0, 1, 0, 0]);
        let text = 10 + 6 * way;
        put(9, 3 * way, &[0, text, 0, text + 1]);
        put(9, 3 * way + 1, &[0, 1, 0, 1, 0, text + 2, 0, text + 3, 0, text + 4, 0, text + 5]);
        put(9, 3 * way + 2, &[0; 4]);
    }
    for text in 0..100 {
        let words = match text { 0 => "http://nemu", 1 => "Nemu", 18 => "10.0.0.1", 19 => "6368", _ => "" };
        put(10, text, &words.encode_utf16().flat_map(u16::to_be_bytes).collect::<Vec<_>>());
    }
    storage
}

/// A name record of the catalogue, the 0x91 kind: which one of its kind it is, where it is,
/// whether it is a directory, its parent (0xFFFF the root) and its children [H, v5.06c].
struct Name { at: usize, instance: u16, dir: bool, parent: u16, children: Vec<u16> }

/// Where the catalogue lives: one of the 64 KiB areas of the settings, wherever the
/// firmware last wrote its name. It moves to another one, keeping only the records that
/// are current, when the start compacts a full catalogue, and the old area loses its name
/// \[H, v5.06c: 0x370000 and 0x3E0000 seen\].
fn area(settings: &[u8]) -> Option<usize> {
    (0..settings.len().checked_sub(0x20)?).step_by(0x10000).find(|&at| settings.get(at + 6..at + 12) == Some(&b"PMMCAT"[..]))
}
/// The room the firmware's own writer keeps beside the files: it refuses a write once
/// fewer bytes are free in the area, and the compaction at a start needs it \[H, v5.06c:
/// its fopen answers an error then, and a full writer corrupts what it writes\].
pub(crate) const RESERVE: usize = 0x4000;

/// How many bytes are free in the catalogue's area. None if there is no live catalogue.
pub(crate) fn room(settings: &[u8], size: usize) -> Option<usize> {
    if size != 0x1390 {
        return None;
    }
    let base = area(settings)?;
    Some(0x10000 - (catalogue(settings, base)?.end - base))
}

/// What the record chain that [`catalog`] begins holds, from `base` on: the current name
/// records with their names, the records with files' bytes and where each is, the current
/// table of file bytes, where a new record would go, and every instance in use of the file
/// kinds, dead versions included. None if a record is not as the firmware writes them.
struct Catalogue { names: Vec<(String, Name)>, contents: Vec<(usize, u16)>, table: Option<(usize, Vec<u8>)>, end: usize, used: [Vec<u16>; 2] }

fn catalogue(settings: &[u8], base: usize) -> Option<Catalogue> {
    let mut names = Vec::new();
    let mut contents = Vec::new();
    let mut table = None;
    let mut used = [Vec::new(), Vec::new()];
    let mut at = base + 0x20;
    while let Some((&live, rest)) = settings.get(at..).and_then(|s| s.split_first()) {
        if live == 0xFF {
            break;
        }
        let (kind, instance, tag, length) = (*rest.first()?, u16::from_be_bytes(rest.get(1..3)?.try_into().ok()?), rest[3], u16::from_be_bytes(rest.get(7..9)?.try_into().ok()?) as usize);
        let bytes = settings.get(at + 12..at + 12 + length)?;
        if tag != 0x55 {
            return None;
        }
        if (0x90..=0x91).contains(&kind) {
            used[usize::from(kind - 0x90)].push(instance);
        }
        // only the current versions count: bit 0x40 of the live byte says which [H]
        if kind == 0x91 && live & 0x40 != 0 {
            let length = usize::from(u16::from_be_bytes(bytes.get(0..2)?.try_into().ok()?));
            let name = bytes.get(2..2 + 2 * length)?;
            let name = String::from_utf16(&name.chunks_exact(2).map(|chunk| u16::from_be_bytes([chunk[0], chunk[1]])).collect::<Vec<_>>()).ok()?;
            let meta = bytes.get(2 + 2 * length..)?;
            let (dir, parent) = (meta.get(19)? == &2, u16::from_be_bytes(meta.get(22..24)?.try_into().ok()?));
            // a directory keeps its children from here on; a file has none
            let children = match meta.get(32..36) {
                Some(count) => usize::try_from(u32::from_be_bytes(count.try_into().ok()?).saturating_sub(8) / 4).ok()?,
                None => 0,
            };
            let children = (0..children).map(|i| Some(u16::from_be_bytes(meta.get(42 + 4 * i..44 + 4 * i)?.try_into().ok()?))).collect::<Option<Vec<u16>>>()?;
            names.push((name, Name { at, instance, dir, parent, children }));
        }
        if kind == 0x8f && live & 0x40 != 0 {
            table = Some((at, bytes.to_vec()));
        }
        if kind == 0x90 {
            contents.push((at, instance));
        }
        at += 12 + length;
    }
    Some(Catalogue { names, contents, table, end: at, used })
}
/// The bytes of a name record: the name twice the ASCII length, then the fixed part that
/// v5.06c writes [H]. `data` is the instance of the record with the file's bytes, kept at
/// that number's own place; `system` marks the directories the firmware makes itself.
fn named(name: &str, dir: bool, root: bool, parent: u16, system: bool, data: Option<u16>, children: &[u16]) -> Vec<u8> {
    let mut meta = [0x07, 0x6C, 1, 1, 1, 1, 1].to_vec();
    meta.extend([0; 12]);
    if let Some(d) = data {
        meta[12..14].copy_from_slice(&d.to_be_bytes());
    }
    meta.push(u8::from(dir) + 1);
    meta.extend(if root { 0x0FFFu16 } else { 1u16 }.to_be_bytes());
    meta.extend(parent.to_be_bytes());
    meta.extend(u16::from(system).to_be_bytes());
    meta.extend([0, 0]);
    meta.extend(if data.is_none() { [1, 0, 0, 0] } else { [0, 0, 0, 0] });
    if dir {
        meta.extend((8 + 4 * children.len() as u32).to_be_bytes());
        meta.extend(3u32.to_be_bytes());
        for &child in children {
            meta.extend([0, 1]);
            meta.extend(child.to_be_bytes());
        }
    }
    [&(name.len() as u16).to_be_bytes()[..], &name.encode_utf16().flat_map(u16::to_be_bytes).collect::<Vec<u8>>(), &meta].concat()
}

/// One record with its 12-byte header, as [`catalog`]'s doc comment has it, at `at`.
fn record(kind: u8, instance: u16, at: usize, data: &[u8]) -> Vec<u8> {
    [&[0xF4, kind], &instance.to_be_bytes()[..], &[0x55, 0xFF, 0xFF, 0xFF],
        &(data.len() as u16).to_be_bytes(), &((at + 12 + data.len()) as u16).to_be_bytes(), data].concat()
}

/// Put a file into the phone's Java storage while it is off, as the firmware's own file writer
/// does [H, v5.06c]: a name record for every part of the path that does not exist yet, new
/// versions of the directories that gain a child and of the table that says which bytes belong
/// to which name, the file's name record, and its bytes. `settings` is all the flash of the
/// settings on, `path` a file under /PMM whose parts are ASCII. False, and nothing written, if
/// there is no live catalogue, the path is not that of a new file, or the 64 KiB area the
/// catalogue lives in has no room.
pub(crate) fn install(settings: &mut [u8], size: usize, path: &str, content: &[u8]) -> bool {
    if size != 0x1390 || content.is_empty() {
        return false;
    }
    let Some(rest) = path.strip_prefix("/PMM/") else { return false };
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.len() < 2 || parts.iter().any(|part| part.is_empty() || !part.is_ascii() || part.len() > 60) {
        return false;
    }
    let Some(base) = area(settings) else { return false };
    let Some(Catalogue { names, table, end, mut used, .. }) = catalogue(settings, base) else { return false };
    // The firmware's Java tree has fixed places [H]: the marker file that says the preinstalled
    // applications ran is 0, PMM 1, Java 2, MyApps 3 and JavaGames 4. It makes whichever are
    // missing at the next start, whatever else is there, so the host never takes their numbers.
    const PLACES: [(&str, u16); 4] = [("PMM", 1), ("Java", 2), ("MyApps", 3), ("JavaGames", 4)];
    // the first instance of its kind that no record holds, dead versions included, from the
    // first one the firmware leaves alone
    fn free(used: &mut [Vec<u16>; 2], kind: usize, from: u16) -> Option<u16> {
        let own = (from..).find(|instance| !used[kind].contains(instance))?;
        used[kind].push(own);
        Some(own)
    }
    // the directories of the path, the root first: found in the catalogue or made new, at the
    // firmware's own place when it is one of those it makes itself
    let mut dirs: Vec<(u16, u16, &str, Option<Name>)> = Vec::new();
    let mut parent = 0xFFFF;
    for &part in std::iter::once(&"PMM").chain(parts[..parts.len() - 1].iter()) {
        let found = names.iter().find(|(name, record)| name == part && record.parent == parent && record.dir);
        let old = found.map(|(_, record)| Name { at: record.at, instance: record.instance, dir: record.dir, parent: record.parent, children: record.children.clone() });
        let Some(own) = (match &old {
            Some(record) => Some(record.instance),
            None => match PLACES.iter().find(|&&(fixed, _)| fixed == part) {
                Some(&(_, place)) if !used[1].contains(&place) => { used[1].push(place); Some(place) }
                Some(_) => return false,
                None => free(&mut used, 1, 5),
            },
        }) else { return false };
        dirs.push((parent, own, part, old));
        parent = own;
    }
    let name = parts[parts.len() - 1];
    if names.iter().any(|(found, record)| found == name && record.parent == parent) {
        return false;
    }
    // the file's name and the record with its bytes
    let Some(file) = free(&mut used, 1, 5) else { return false };
    let Some(data) = free(&mut used, 0, 1) else { return false };
    // the new records: the directories, the file's name, its bytes, and the table
    let mut out = Vec::new();
    // the record's end offset is from the area's own start, wherever it is
    fn put(out: &mut Vec<u8>, end: usize, base: usize, kind: u8, instance: u16, data: &[u8]) {
        out.extend(record(kind, instance, end + out.len() - base, data));
    }
    // the directories that gain a child; one that already lists it stays as it is
    let mut tombstones = Vec::new();
    for (i, &(parent, own, part, ref old)) in dirs.iter().enumerate() {
        let child = dirs.get(i + 1).map_or(file, |next| next.1);
        let Some((children, parent)) = (match old {
            Some(old) if old.children.contains(&child) => None,
            Some(old) => Some((old.children.iter().copied().chain([child]).collect::<Vec<_>>(), old.parent)),
            None => Some((vec![child], parent)),
        }) else { continue };
        if let Some(old) = old {
            tombstones.push(old.at);
        }
        let system = part == "PMM" || matches!(part, "Java" | "MyApps" | "JavaGames");
        put(&mut out, end, base, 0x91, own, &named(part, true, part == "PMM", parent, system, None, &children));
    }
    put(&mut out, end, base, 0x91, file, &named(name, false, false, parent, false, Some(data), &[]));
    put(&mut out, end, base, 0x90, data, content);
    let table_at = table.as_ref().map(|(at, _)| *at);
    let mut table = table.map(|(_, bytes)| bytes).unwrap_or_default();
    table.extend([0, 1, (file >> 8) as u8, file as u8, (data >> 8) as u8, data as u8, 0, 0]);
    put(&mut out, end, base, 0x8f, 0, &table);
    if end + out.len() - base >= 0x10000 || settings.len() < end + out.len() {
        return false;
    }
    // the old versions of what changed lose the bit that makes them current [H]
    for at in tombstones {
        settings[at] &= !0x40;
    }
    if let Some(at) = table_at {
        settings[at] &= !0x40;
    }
    settings[end..end + out.len()].copy_from_slice(&out);
    true
}
/// The applications the phone lists under Applications: the children of MyApps, as the
/// firmware's own walker reads them \[H\]. None if the tree is not there.
pub(crate) fn apps(settings: &[u8], size: usize) -> Option<Vec<String>> {
    if size != 0x1390 {
        return None;
    }
    let base = area(settings)?;
    let catalogue = catalogue(settings, base)?;
    let directory = |parent: u16, name: &str| {
        catalogue.names.iter().find(|(found, record)| found == name && record.parent == parent && record.dir).map(|(_, record)| record)
    };
    let root = directory(0xFFFF, "PMM")?;
    let java = directory(root.instance, "Java")?;
    let myapps = directory(java.instance, "MyApps")?;
    myapps.children.iter().map(|child| catalogue.names.iter().find(|(_, record)| record.instance == *child).map(|(found, _)| found.clone())).collect()
}

/// Take a suite out of the Java storage, as new versions of everything that names it:
/// the directory of the suite and every file in it lose the bit that makes them current,
/// MyApps lists the suite no more, and the table of file bytes loses its lines. False,
/// and nothing written, if there is no suite of that name.
pub(crate) fn remove(settings: &mut [u8], size: usize, name: &str) -> bool {
    if size != 0x1390 {
        return false;
    }
    let Some(base) = area(settings) else { return false };
    let Some(catalogue) = catalogue(settings, base) else { return false };
    let directory = |parent: u16, name: &str| {
        catalogue.names.iter().find(|(found, record)| found == name && record.parent == parent && record.dir).map(|(_, record)| record)
    };
    let Some(root) = directory(0xFFFF, "PMM") else { return false };
    let Some(java) = directory(root.instance, "Java") else { return false };
    let Some(myapps) = directory(java.instance, "MyApps") else { return false };
    let Some(suite) = catalogue.names.iter().find(|(found, record)| found == name && record.parent == myapps.instance && record.dir).map(|(_, record)| record) else {
        return false;
    };
    // every name record under the suite, with the record of each file's bytes
    let mut kill = vec![suite.at];
    let mut files = Vec::new();
    let mut dirs = vec![suite.instance];
    while let Some(dir) = dirs.pop() {
        for (_, record) in catalogue.names.iter().filter(|(_, record)| record.parent == dir) {
            kill.push(record.at);
            if record.dir {
                dirs.push(record.instance);
            } else {
                files.push(record.instance);
                // the table of file bytes says which record holds this file's bytes
                let data = catalogue.table.as_ref().and_then(|(_, table)| table.chunks_exact(8)
                    .find(|entry| u16::from_be_bytes([entry[2], entry[3]]) == record.instance))
                    .map(|entry| u16::from_be_bytes([entry[4], entry[5]]));
                if let Some((at, _)) = data.and_then(|data| catalogue.contents.iter().find(|(_, instance)| *instance == data)) {
                    kill.push(*at);
                }
            }
        }
    }
    // new versions without the suite: MyApps, and the table of file bytes
    let mut out = Vec::new();
    fn put(out: &mut Vec<u8>, end: usize, base: usize, kind: u8, instance: u16, data: &[u8]) {
        out.extend(record(kind, instance, end + out.len() - base, data));
    }
    let children = myapps.children.iter().copied().filter(|child| *child != suite.instance);
    put(&mut out, catalogue.end, base, 0x91, myapps.instance, &named("MyApps", true, false, myapps.parent, true, None, &children.collect::<Vec<_>>()));
    let table_at = catalogue.table.as_ref().map(|(at, _)| *at);
    if let Some(table) = catalogue.table.as_ref().map(|(_, bytes)| bytes) {
        let kept = table.chunks_exact(8).filter(|entry| !files.contains(&u16::from_be_bytes([entry[2], entry[3]]))).flatten().copied().collect::<Vec<u8>>();
        put(&mut out, catalogue.end, base, 0x8f, 0, &kept);
    }
    if catalogue.end + out.len() - base >= 0x10000 || settings.len() < catalogue.end + out.len() {
        return false;
    }
    for at in kill {
        settings[at] &= !0x40;
    }
    // the old versions of MyApps and of the table lose the bit that makes them current
    settings[myapps.at] &= !0x40;
    if let Some(at) = table_at {
        settings[at] &= !0x40;
    }
    let end = catalogue.end;
    settings[end..end + out.len()].copy_from_slice(&out);
    true
}

/// Where in the EEPROM the firmware keeps something. It has a directory of 18 things: number, place,
/// size and 0, each 16 bits \[H, all images but 5.13\]. `usual` is the place in 5.79.
fn place(firmware: &[u8], number: u16, size: u16, usual: usize) -> usize {
    let [number, next, size] = [number, number + 1, size].map(u16::to_be_bytes);
    let entry = firmware.chunks_exact(2).enumerate().filter(|&(_, half)| half == number).map(|(i, _)| &firmware[2 * i..]);
    let found = entry.filter_map(|entry| entry.first_chunk::<10>()).find(|e| e[4..6] == size && e[6..8] == [0, 0] && e[8..] == next);
    found.map_or(usual, |e| u16::from_be_bytes([e[2], e[3]]).into())
}

/// Two values that the firmware needs to charge, neither 0 nor erased, and a third.
const CHARGING: usize = 0x264;
/// The factory's calibration for charging, as in four real phones \[M\]. For the values before it the
/// firmware has defaults, but without these it takes every charger for a wrong one \[H, 5.79: 0x22A054\].
const CALIBRATION: [u8; 6] = { let ([a, b], [c, d], [e, f]) = (634u16.to_be_bytes(), 649u16.to_be_bytes(), 30u16.to_be_bytes()); [a, b, c, d, e, f] };

/// What a phone needs to charge, and where it belongs.
///
/// After the [`CALIBRATION`] it is how much current each activity takes, from which the phone reckons what the
/// battery has left. The firmware has a table for service shops, and three real phones have the same \[H, 5.79:
/// 0x32E2A0\]. With erased memory here a phone believes after 31 s that it takes 45 A, and has all bars after
/// charging for a moment.
fn charging(firmware: &[u8], size: usize) -> Vec<(usize, Vec<u8>)> {
    const STARTS: [[u8; 5]; 2] = [[100, 75, 100, 100, 100], [100, 94, 86, 82, 78]];
    let table = firmware.windows(0x52).step_by(4).find(|table| table.starts_with(&STARTS[0]) && table[8..].starts_with(&STARTS[1]));
    // Directory 0203/0202/0201 in v5.06c [H]; the 3310 keeps the same tables later.
    let [levels, current, activities] = if size == 0x1390 { [0x32C, 0x333, 0x35C] } else if size == NSM3 { [0x358, 0x35F, 0x388] } else { [0x354, 0x35B, 0x384].map(|at| moved(size, at)) };
    let parts = table.map(|table| [
        (levels, table[..7].to_vec()),
        (current, table[8..0x30].to_vec()),
        (activities, [&table[0x30..if size == NSM3 { 0x50 } else { 0x52 }], &[100]].concat()),
    ]);
    [(charging_place(size), CALIBRATION.to_vec())].into_iter().chain(parts.into_iter().flatten()).collect()
}

/// The settings of the modem in a 3410, and where they belong: the one in use, and two sets. The firmware has
/// them as a table, which it copies only for a service command \[H, v5.06c: 0x308474\]. With erased memory here
/// the phone offers a data call a link without a window or a second try, and no page ever comes.
fn modem(firmware: &[u8]) -> Vec<(usize, Vec<u8>)> {
    const START: [u8; 11] = [0, 0, b'+', b'\r', b'\n', 8, 0, 60, 2, 0, 100];
    const LINK: [u8; 5] = [1, 61, 61, 48, 6];
    let table = firmware.windows(0x31).find(|table| table.starts_with(&START) && table[0x29..].starts_with(&LINK));
    let Some(table) = table else { return Vec::new() };
    let mut all = vec![(place(firmware, 0xA01, 1, 0x1034), vec![0])];
    all.extend([(0xA02, 0x1035), (0xA03, 0x1066)].map(|(number, usual)| (place(firmware, number, 0x31, usual), table.to_vec())));
    all
}

fn charging_place(size: usize) -> usize {
    // v5.06c's directory 0004 moved four bytes along with the tuning checksum [H].
    if size == 0x1390 { 0x260 } else { CHARGING }
}

/// Do these settings, all of the flash after the firmware, know how to charge? Phones that Nemu made
/// before 2026-12-28 do not until [`mend_charging`], and say "Not charging" 4 s after "Charging".
pub(crate) fn can_charge(settings: &[u8], size: usize) -> bool {
    // the firmware begins a new journal elsewhere when one is full
    let journals = (0..settings.len()).step_by(0x100).filter(|&at| settings[at..].get(6..12) == Some(&HEADER[6..12]));
    let mut values = journals.filter_map(|at| settings.get(at + HEADER.len() + 6 + charging_place(size)..)?.first_chunk::<4>());
    values.any(|v| ![[0; 2], [0xFF; 2]].iter().any(|none| v[..2] == *none || v[2..] == *none))
}

/// Give a phone that Nemu made before 2026-12-28 what it lacks to charge, see [`charging`]. `settings` is all of
/// the flash after the firmware, of a phone that is off; `size` that of the EEPROM. Nothing is changed, and it
/// is false, unless all is as expected: one journal, whose first record and all changes after it have the
/// right sums, with those bytes erased and never written since.
pub(crate) fn mend_charging(settings: &mut [u8], size: usize, firmware: &[u8]) -> bool {
    fill_erased(settings, size, &charging(firmware, size))
}

/// Write these values, each with its place, all or none: see [`mend_charging`].
fn fill_erased(settings: &mut [u8], size: usize, missing: &[(usize, Vec<u8>)]) -> bool {
    let sum = |bytes: &[u8]| bytes.iter().fold(0u8, |sum, b| sum.wrapping_add(*b));
    let mut journals = (0..settings.len()).step_by(0x100).filter(|&at| settings[at..].get(6..12) == Some(&HEADER[6..12]));
    let (Some(journal), None) = (journals.next(), journals.next()) else { return false };
    let record = journal + HEADER.len();
    let Some(([0, check, high, low, 0, 0], rest)) = settings[record..].split_first_chunk() else { return false };
    let Some((eeprom, mut changes)) = rest.split_at_checked(size) else { return false };
    if usize::from(u16::from_be_bytes([*high, *low])) != size || sum(eeprom) != *check {
        return false;
    }
    if missing.iter().any(|(at, bytes)| eeprom[*at..][..bytes.len()].iter().any(|&b| b != 0xFF)) {
        return false;
    }
    // Each change: 4 times its length, or 0 and later the length; the sum of the rest; the place; the bytes.
    while let [kind, check, body @ ..] = changes {
        if *kind == 0xFF {
            break;
        }
        let (length, body) = match (kind >> 2, body) {
            (0, [high, low, body @ ..]) => (usize::from(u16::from_be_bytes([*high, *low])), body),
            (length, body) => (length.into(), body),
        };
        let Some((change, next)) = body.split_at_checked(2 + length) else { return false };
        let place = usize::from(u16::from_be_bytes([change[0], change[1]]));
        if sum(change) != *check || missing.iter().any(|(at, bytes)| place < at + bytes.len() && *at < place + length) {
            return false;
        }
        changes = next.get(length % 2..).unwrap_or(&[]);
    }
    for (at, bytes) in missing {
        let values = &mut settings[record + 6 + at..][..bytes.len()];
        let added = sum(bytes).wrapping_sub(sum(values));
        values.copy_from_slice(bytes);
        settings[record + 1] = settings[record + 1].wrapping_add(added);
    }
    true
}

/// What a phone that nobody has used has as 0: how long the last call, all calls, those received and those
/// dialled took, as "Clear timers" writes them, and in the 3410 the time of its alarm and the list of its
/// reminders, as "Delete all" writes it \[H, 5.79, 6.39, v5.06c and v5.46\]. With erased memory the phones
/// show 255255255, 25:25 and a reminder on 31.12., and the 3410 has no room for another.
fn unused(firmware: &[u8], size: usize) -> Vec<(usize, Vec<u8>)> {
    let parts: &[(u16, u16, usize)] = if size == 0x1390 {
        &[(0x71C, 3, 0x6B6), (0x71D, 3, 0x6BC), (0x71E, 3, 0x6C2), (0x71F, 3, 0x6C8), (0x74E, 3, 0xB18), (0x74F, 40, 0xB1C)]
    } else if size == NHM6 {
        &[(0x71C, 4, 0x6B0), (0x71D, 4, 0x6B8), (0x71E, 4, 0x6C0), (0x71F, 4, 0x6C8)]
    } else if size == NSM3 {
        &[] // every 8210 of Nemu's has them
    } else {
        &[(0x719, 4, 0x6A8), (0x71A, 4, 0x6B0), (0x71B, 4, 0x6B8), (0x71C, 4, 0x6C0)]
    };
    parts.iter().map(|&(number, length, usual)| (place(firmware, number, length, usual), vec![0; length.into()])).collect()
}

/// Give a phone from before 2027-01-02 those of its [`unused`] values that are still erased, as [`mend_charging`]
/// does. False if nothing is changed.
pub(crate) fn mend_unused(settings: &mut [u8], size: usize, firmware: &[u8]) -> bool {
    unused(firmware, size).into_iter().fold(false, |mended, value| fill_erased(settings, size, &[value]) || mended)
}

/// Give a 3410 from before 2027-01-02 the settings of its [`modem`], if it has none, as [`mend_charging`] does.
pub(crate) fn mend_modem(settings: &mut [u8], size: usize, firmware: &[u8]) -> bool {
    size == 0x1390 && fill_erased(settings, size, &modem(firmware))
}

/// Let the 3410 use Nemu's settings for Services. It has five sets of them, and saves those of a message as the first
/// that is free, but goes on with the set that was selected. If that one is empty, it says "Check service settings",
/// however often the message comes \[H, 4.26, v5.06c, 5.42, 5.46\].
///
/// A selected set that has a gateway and a number to call stays, unless the user `asked` for Nemu's. Otherwise
/// Nemu's is selected, or without one the free set that the next message will fill. No set changes. `settings` is as
/// for [`install`]. Returns whether Nemu's set is there.
pub(crate) fn select_services(settings: &mut [u8], size: usize, asked: bool) -> bool {
    const SELECTED: u8 = 6;
    const SET: u8 = 7;
    const TEXT: u8 = 10;
    const SETS: u8 = 5;
    if size != 0x1390 {
        return false;
    }
    let Some(base) = area(settings) else { return false };
    let Some(Catalogue { end, .. }) = catalogue(settings, base) else { return false };
    // The one that counts of this kind and number: where it is, and its data, which begins with 3.
    let find = |kind: u8, instance: u8| {
        let mut at = base + 0x20;
        while at < end {
            let length = usize::from(u16::from_be_bytes([settings[at + 8], settings[at + 9]]));
            if settings[at] & 0x40 != 0 && settings[at + 1..at + 4] == [kind, 0, instance] {
                return settings[at + 12..][..length].split_first().map(|(_, data)| (at, data));
            }
            at += 12 + length;
        }
        None
    };
    let Some((old, &[_, selected])) = find(SELECTED, 0) else { return false };
    // Each set has two ways to connect, with six texts each. The third is the gateway, and the fourth the number.
    let way = |way: u8| [12, 13].map(|text| find(TEXT, 6 * way + text).map_or(&[][..], |(_, data)| data));
    let ways = |set: u8| [way(2 * set), way(2 * set + 1)];
    let ours = ["10.0.0.1", "6368"].map(|text| text.encode_utf16().flat_map(u16::to_be_bytes).collect::<Vec<u8>>());
    let is_ours = |set: u8| ways(set).iter().any(|way| *way == ours);
    let nemu = if is_ours(selected) { Some(selected) } else { (0..SETS).find(|&set| is_ours(set)) };
    let works = ways(selected).iter().any(|way| way.iter().all(|text| !text.is_empty()));
    let free = || (0..SETS).find(|&set| find(SET, set).is_some_and(|(_, data)| data.get(1) == Some(&0)));
    let wanted = if works && !asked { None } else { nemu.or_else(|| if works { None } else { free() }) };
    if let Some(set) = wanted.filter(|&set| set != selected) {
        let new = record(SELECTED, 0, end - base, &[3, 1, set]);
        if end + new.len() - base < 0x10000 {
            settings[old] &= !0x50; // as the firmware marks it
            settings[end..][..new.len()].copy_from_slice(&new);
        }
    }
    nemu.is_some()
}

/// Where the firmware keeps the Net Monitor switch, a display for technicians, off in a new phone:
/// directory 0603 as the firmware's table says it for the 3410, 0x560 in the 8210 and in the others
/// the place of 5.79 as its model's EEPROM has it \[H, the same table and the directories of the
/// 8210 and the 3330\].
fn monitor_place(firmware: &[u8], size: usize) -> usize {
    if size == 0x1390 {
        place(firmware, 0x603, 1, 0x54E)
    } else if size == NSM3 {
        0x560
    } else {
        moved(size, 0x57C)
    }
}

/// The current journal of a phone that is switched off: the one whose header counts up, or without
/// one of those the last whose header is intact, as at a start. A full walk of one journal:
/// whether its record's sums hold, the value of the Net Monitor's byte after its last change, and
/// where that byte is and where the sum that covers it is: in the record, or in the last change
/// that covers it \[M\]. `at` is where the switch is in the EEPROM.
fn walked(settings: &[u8], size: usize, at: usize, journal: usize) -> Option<(bool, usize, usize)> {
    let sum = |bytes: &[u8]| bytes.iter().fold(0u8, |sum, &b| sum.wrapping_add(b));
    let record = journal + HEADER.len();
    let Some(([0, check, high, low, 0, 0], rest)) = settings[record..].split_first_chunk() else { return None };
    let Some((eeprom, mut changes)) = rest.split_at_checked(size) else { return None };
    if usize::from(u16::from_be_bytes([*high, *low])) != size || sum(eeprom) != *check {
        return None;
    }
    // in the record: the byte at 6 + `at`, its sum before the record's eeprom
    let (mut value, mut place, mut sum_at) = (*eeprom.get(at)? != 0, record + 6 + at, record + 1);
    // Each change: 4 times its length, or 0 and later the length; the sum of the rest; the place; the bytes.
    while let [kind, check, body @ ..] = changes {
        if *kind == 0xFF {
            break;
        }
        let (length, head, body) = match (kind >> 2, body) {
            (0, [high, low, body @ ..]) => (usize::from(u16::from_be_bytes([*high, *low])), 4, body),
            (length, body) => (length.into(), 2, body),
        };
        let Some((change, next)) = body.split_at_checked(2 + length) else { return None };
        let at_change = usize::from(u16::from_be_bytes([change[0], change[1]]));
        if sum(change) != *check {
            return None;
        }
        if at_change <= at && at < at_change + length {
            // the change's own place in the settings: its kind byte, and its bytes after its head
            let kind_at = changes.as_ptr() as usize - settings.as_ptr() as usize;
            place = kind_at + head + 2 + at - at_change;
            sum_at = kind_at + 1;
            value = change[2 + at - at_change] != 0;
        }
        changes = next.get(length % 2..).unwrap_or(&[]);
    }
    Some((value, place, sum_at))
}

/// Is the Net Monitor on? `settings` is all of the flash after the firmware, of a phone that is on
/// or off. As at a start, the current journal — the one whose header counts up — wins over an older
/// one, even a damaged older one, and a change that came after its record wins over the byte in
/// it \[M\]. `None` if the current journal's sums do not hold.
pub(crate) fn net_monitor(settings: &[u8], size: usize, firmware: &[u8]) -> Option<bool> {
    current_journal(settings).and_then(|journal| walked(settings, size, monitor_place(firmware, size), journal).map(|(value, _, _)| value))
}

/// Where the current journal is: among the ones whose header is intact and whose fourth byte counts
/// up, so that the one it belongs to comes after everything else \[M\]. Without one of those, the last
/// whose header is intact, as before phones kept two.
fn current_journal(settings: &[u8]) -> Option<usize> {
    let journals = (0..settings.len()).step_by(0x100).filter(|&at| settings[at..].get(6..12) == Some(&HEADER[6..12]));
    let mut last = None;
    for journal in journals {
        if settings[journal + 3] == 0xF8 {
            return Some(journal);
        }
        last = Some(journal);
    }
    last
}

/// The bytes to write to turn the Net Monitor on or off in the settings of a phone that is
/// switched off, as its own service menu would: `None` if its current journal does not hold, or a
/// list of places with their bytes, empty when it is as wanted already. `on` writes 0xFF, which
/// shows test 1, as a phone from Nokia's service has it \[H\]. The byte goes into the first record —
/// where the phone's own service menu leaves it — unless a later change holds it, and each record's
/// sum is corrected with it \[M: the shape the firmware writes, seen in the dumps\].
pub(crate) fn switch_monitor(settings: &[u8], size: usize, firmware: &[u8], on: Option<bool>) -> Option<Vec<(usize, u8)>> {
    let journal = current_journal(settings)?;
    let at = monitor_place(firmware, size);
    let (value, place, sum_at) = walked(settings, size, at, journal)?;
    let Some(on) = on else { return Some(vec![]) };
    if value == on {
        return Some(vec![]);
    }
    let byte = if on { 0xFF } else { 0 };
    let sum = settings[sum_at].wrapping_add(byte).wrapping_sub(settings[place]);
    Some(vec![(place, byte), (sum_at, sum)])
}

/// Write the date into what [`new_phone`] made, as the user does in "Date setting": the start of
/// the day on which the power chip counted 0 days, in seconds before the year 2050. After it are the
/// alarm (none), what the firmware expects in the power chip's registers 0xD and 0xF (its upper
/// half), and 0xAA \[H, 5.79 and 6.39\]. `local` is in seconds since 1970; `journal` is the flash from
/// there on, in little-endian words.
pub(crate) fn set_date(journal: &mut [u8], size: usize, local: u64) {
    const YEAR_2050: u32 = 2_524_608_000;
    let date = ((local / 86_400 * 86_400) as u32).wrapping_sub(YEAR_2050);
    let mut sum = 0u8;
    let rest = [0x7F, 0xFF, 0xFF, 0xFF, 0xFF, 0x05, 0xAA];
    // Directory 0403: the same retained-clock record, at 0x46C in v5.06c [H].
    let start = if size == 0x1390 { 0x46C } else if size == NSM3 { 0x47C } else { moved(size, 0x498) };
    for (at, new) in (start..).zip(date.to_be_bytes().into_iter().chain(rest)) {
        let old = std::mem::replace(&mut journal[(HEADER.len() + 6 + at) ^ 3], new);
        sum = sum.wrapping_add(new).wrapping_sub(old);
    }
    let check = &mut journal[(HEADER.len() + 1) ^ 3];
    *check = check.wrapping_add(sum);
}

/// The size of the 3330's EEPROM.
pub(crate) const NHM6: usize = 0x3800;

/// Where the 3330 keeps what is at this place in the 3310's EEPROM, up to 0xCC0: four bytes further
/// on, and from 0x65C on eight \[H, the directories of 5.79 and of the 3330's 4.16 and 4.50\].
fn moved(size: usize, at: usize) -> usize {
    match at {
        _ if size != NHM6 => at,
        0..0x307 => at,
        0x307..0x65C => at + 4,
        _ => at + 8,
    }
}

/// Start of the journal for an EEPROM of this size, which must have room for the values.
pub(crate) fn new_phone(size: usize, firmware: &[u8]) -> Vec<u8> {
    // The IMEI of Nemu's new phone is question marks and check digit 4, not a real unit's.
    let not_locked: u16 = 17 + b"??????????????4".iter().map(|&c| u16::from(c)).sum::<u16>();
    if size == 0x1390 {
        // [H] NHM-2 v5.06c uses a smaller factory EEPROM; application settings
        // live separately. Its tuning sum (0x25CC98) ends at 0x252, not 0x256.
        // Leave unspecified values erased so the firmware supplies its own defaults.
        let mut eeprom = vec![0xFF; size];
        for (at, bytes) in charging(firmware, size).into_iter().chain(unused(firmware, size)) {
            eeprom[at..][..bytes.len()].copy_from_slice(&bytes);
        }
        // Same new-phone records as the 3310, at the NHM-2 directory's own locations:
        // 0603 = Net Monitor off, 070A = failed attempts, 070B = identity consistency.
        let monitor = place(firmware, 0x603, 1, 0x54E).min(size - 1);
        eeprom[monitor] = 0;
        let attempts = place(firmware, 0x70A, 1, 0x648).min(size - 1);
        let consistency = place(firmware, 0x70B, 2, 0x64A).min(size - 2);
        eeprom[attempts] = 0;
        eeprom[consistency..][..2].copy_from_slice(&not_locked.to_be_bytes());
        // [H] Directory entries 0722/0723 and 0742: empty user/operator text
        // and greeting data. Erased lengths otherwise render rows of invalid glyphs.
        for (number, length, usual) in [(0x722, 0x1F, 0x74E), (0x723, 0x1F, 0x76D), (0x742, 0x34A, 0x793)] {
            let at = place(firmware, number, length, usual).min(size - length as usize);
            eeprom[at..at + length as usize].fill(0);
        }
        // Erased profiles select no melody or key tones. The 425 Hz fallback heard on
        // incoming calls is not this phone's ringing sound.
        let profiles = place(firmware, 0x755, 14, 0xFE0).min(size - NHM2_PROFILES.as_flattened().len());
        eeprom[profiles..][..NHM2_PROFILES.as_flattened().len()].copy_from_slice(NHM2_PROFILES.as_flattened());
        let names = place(firmware, 0x756, 20, 0xD34).min(size - 5 * 20);
        eeprom[names..names + 5 * 20].fill(0);
        for (at, bytes) in modem(firmware) {
            eeprom[at..][..bytes.len()].copy_from_slice(&bytes);
        }
        let identity = eeprom[..0x11C].iter().fold(0u16, |sum, &b| sum.wrapping_add(b.into()));
        eeprom[0x11C..0x120].copy_from_slice(&u32::from(identity).to_be_bytes());
        let tuning = eeprom[0x120..0x154].iter().chain(&eeprom[0x156..0x252])
            .fold(0u16, |sum, &b| sum.wrapping_add(b.into()));
        eeprom[0x252..0x254].copy_from_slice(&tuning.to_be_bytes());
        return journal(&eeprom);
    }
    if size == NSM3 {
        return journal(&nsm3(firmware, not_locked));
    }
    let nhm6 = size == NHM6;
    let to = |at| moved(size, at);
    let profiles = if nhm6 { place(firmware, 0x754, 12, 0x2104) } else { place(firmware, 0x74E, 12, 0x3B4C) }.min(size - 72);
    let mut eeprom = vec![0xFF; size];
    // Net Monitor, a display for technicians, is off.
    eeprom[to(0x57C)] = 0;
    for (at, bytes) in charging(firmware, size).into_iter().chain(unused(firmware, size)) {
        eeprom[at..][..bytes.len()].copy_from_slice(&bytes);
    }
    // The volume of calls, 0 to 9, that of accessories, and more that three real phones have alike
    // \[M\]. With erased memory here the keys cannot turn it down.
    eeprom[to(0x48C)..][..9].copy_from_slice(&[9, 5, 5, 5, 0, 0, 0, 0, 1]);
    // Wrong security codes so far. The code itself is 12345 if there is none.
    eeprom[to(0x670)] = 0;
    // The phone is not locked: 17 and the sum of the IMEI as text, which is this without one.
    eeprom[to(0x672)..][..2].copy_from_slice(&not_locked.to_be_bytes());
    // What the user has not filled yet is 0, as in two used phones and in empty settings for service
    // shops: names, lists, picture messages, levels and scores of the games, text and picture at the
    // start. Erased memory there is a level beyond 9 of Snake, or a length that goes past the RAM.
    eeprom[to(0x79C)..size.min(profiles + 0x820)].fill(0);
    eeprom[to(0xC50)..to(0xCB0)].fill(0xFF);
    // With 0 here the keys are locked.
    eeprom[if nhm6 { 0x1A34 } else { profiles - 0x66C }] = 0xFF;
    let place_of_logo = if nhm6 { place(firmware, 0x74B, 0x88, 0xA18) } else { place(firmware, 0x745, 0x88, 0xA10) }.min(size - 0x88);
    eeprom[place_of_logo..][..0x88].copy_from_slice(&logo());
    if !nhm6 {
        // Games: lights off, sounds and shakes on, as in a real phone that nobody had played on.
        let games = place(firmware, 0x751, 16, 0x1660).min(size - 16);
        (eeprom[games + 1], eeprom[games + 2]) = (1, 1);
        // The tunes of the composer. The 3330 has them, and its games, in its other storage.
        (0..7).for_each(|tone| eeprom[0xCDF + 0x130 * tone] = 11);
    }
    // The rest is what "Restore factory settings" writes, but for pieces of its memory that end up there.
    for at in [0x67E, 0x67F, 0x685, 0x693, 0x699, 0x69B] {
        eeprom[to(at)] = 0;
    }
    eeprom[if nhm6 { 0x6A1 } else { 0x69A }] = 30;
    for set in 0..6 {
        let set_at = to(0x704) + 16 * set;
        eeprom[set_at] = 0;
        eeprom[set_at + 10] = 0;
        eeprom[set_at + 13..][..4].copy_from_slice(&[u8::from(set == 2 && !nhm6), 0, 0, 0]);
    }
    // The service command that was sent last: none.
    eeprom[to(0x758)] = 0;
    // The start is animation 1, the hands. 2 is for Orange, 3 for Itineris; 0 is none.
    eeprom[to(0x687)] = 1;
    eeprom[profiles..][..72].copy_from_slice(PROFILES.as_flattened());
    if nhm6 {
        eeprom[0x6A2] = 0;
        // One bit of the factory's profile of the product: with it the user can only choose among the sets
        // of settings for Services, as operators liked it. Without it each has "Edit" and "Rename" [H, 4.50].
        eeprom[0x153] = 0x7F;
        // The modem in the phone, for data calls: which of two profiles counts, and the profiles. What they
        // need are the values that 3GPP TS 24.022 has for RLP: both windows, the timer, the repetitions. With
        // erased memory the phone asks for windows of 0, and no call of Services gets beyond that [H, 4.50].
        eeprom[0x2924..0x2987].fill(0);
        for profile in [0x2925, 0x2956] {
            eeprom[profile + 42..][..4].copy_from_slice(&[61, 61, 48, 6]);
        }
        // Its profiles lack the eighth value. What follows is one place earlier, with nothing at the end.
        for profile in eeprom[profiles..][..72].as_chunks_mut::<12>().0 {
            profile.copy_within(8..11, 7);
            profile[10] = 0;
        }
    }
    // Two sums without which it says "contact service": identity, and tuning but for a word.
    let sum = |eeprom: &[u8], range: Range<usize>| eeprom[range].iter().fold(0u16, |sum, &b| sum.wrapping_add(b.into()));
    let identity = sum(&eeprom, 0..0x11C);
    eeprom[0x11C..0x120].copy_from_slice(&u32::from(identity).to_be_bytes());
    let tuning = sum(&eeprom, 0x120..0x154).wrapping_add(sum(&eeprom, 0x156..0x256));
    eeprom[0x256..0x258].copy_from_slice(&tuning.to_be_bytes());

    journal(&eeprom)
}

/// The EEPROM of a new 8210. The places are those of 5.31's directory (0x334236) \[H\]. What the factory
/// writes and the firmware has no default for is what the 3310 has at its own places; the rest is what
/// "Restore factory settings" writes, and nothing where the user has not stored anything \[H, by trying\].
fn nsm3(firmware: &[u8], not_locked: u16) -> Vec<u8> {
    let mut eeprom = vec![0xFF; NSM3];
    for (at, bytes) in charging(firmware, NSM3) {
        eeprom[at..][..bytes.len()].copy_from_slice(&bytes);
    }
    // the volume of calls and accessories
    eeprom[0x470..0x479].copy_from_slice(&[9, 5, 5, 5, 0, 0, 0, 0, 1]);
    // no Net Monitor, no wrong security code so far, and not locked
    (eeprom[0x560], eeprom[0x56C]) = (0, 0);
    eeprom[0x56E..0x570].copy_from_slice(&not_locked.to_be_bytes());
    // what the phone notes of itself, such as the lengths of calls, then texts, pictures and messages
    eeprom[0x5A0..0x5F8].fill(0);
    eeprom[0x600..0x604].fill(0);
    eeprom[0x6A8..0x33F4].fill(0);
    eeprom[0x3674..0x5F74].fill(0);
    eeprom[0x6AF0..0x7AED].fill(0);
    eeprom[0x580..0x582].fill(0);
    eeprom[0x587..0x58C].copy_from_slice(&[0, 0, 0, 1, 0]);
    eeprom[0x591] = 0;
    eeprom[0x599..0x59D].copy_from_slice(&[0, 0, 30, 0]);
    for set in 0..10 {
        let set_at = 0x604 + 16 * set;
        (eeprom[set_at], eeprom[set_at + 10]) = (0, 0);
        eeprom[set_at + 13..][..3].copy_from_slice(&[if set == 0 { 2 } else { u8::from(set == 5) }, 0, 0]);
    }
    eeprom[0x6A4..0x6A8].copy_from_slice(&[1, 0, 0, 0]);
    eeprom[0x978..][..0x88].copy_from_slice(&logo());
    eeprom[0xA00..0xA0C].copy_from_slice(&[0x31, 0, 0x46, 0xC0, 0, 0, 0x7F, 0xF0, 0, 0, 7, 0x4A]);
    eeprom[0x6AF0..][..84].copy_from_slice(NSM3_PROFILES.as_flattened());
    let sum = |eeprom: &[u8]| eeprom.iter().fold(0u16, |sum, &b| sum.wrapping_add(b.into()));
    let identity = sum(&eeprom[..0x11C]);
    eeprom[0x11C..0x120].copy_from_slice(&u32::from(identity).to_be_bytes());
    let tuning = sum(&eeprom[0x120..0x154]).wrapping_add(sum(&eeprom[0x156..0x254]));
    eeprom[0x254..0x256].copy_from_slice(&tuning.to_be_bytes());
    eeprom
}

fn journal(eeprom: &[u8]) -> Vec<u8> {
    let check = eeprom.iter().fold(0u8, |sum, &b| sum.wrapping_add(b));
    let record = [&[0, check][..], &(eeprom.len() as u16).to_be_bytes(), &[0, 0]].concat();
    let mut journal = [&HEADER[..], &record, eeprom].concat();
    if eeprom.len() == NSM3 {
        journal[0x19] = 0x64; // its own version
    }
    journal
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: usize = 0x4800;
    /// Where the bytes of the EEPROM begin.
    const EEPROM: usize = HEADER.len() + 6;

    /// With a table of what each activity takes.
    fn firmware() -> Vec<u8> {
        let mut table = [50; 0x52];
        table[..5].copy_from_slice(&[100, 75, 100, 100, 100]);
        table[8..13].copy_from_slice(&[100, 94, 86, 82, 78]);
        [&[0; 0x100][..], &table].concat()
    }

    /// All settings of a phone with this journal, as Nemu made them until 2026-12-28: without what it needs to charge.
    fn old(new: &[u8], changes: &[u8]) -> Vec<u8> {
        let mut journal = new.to_vec();
        for (at, bytes) in charging(&firmware(), SIZE) {
            let values = &mut journal[EEPROM + at..][..bytes.len()];
            assert_eq!(values, bytes);
            let less = values.iter().fold(0u8, |sum, v| sum.wrapping_add(0xFFu8.wrapping_sub(*v)));
            values.fill(0xFF);
            journal[HEADER.len() + 1] = journal[HEADER.len() + 1].wrapping_add(less);
        }
        let mut settings = vec![0xFF; 0x3_0000];
        settings[0x1_0000..][..journal.len()].copy_from_slice(&journal);
        settings[0x1_0000 + journal.len()..][..changes.len()].copy_from_slice(changes);
        settings
    }

    fn change(place: u16, bytes: &[u8]) -> Vec<u8> {
        let body = [&place.to_be_bytes()[..], bytes].concat();
        let sum = body.iter().fold(0u8, |sum, b| sum.wrapping_add(*b));
        let length = bytes.len() as u16;
        let head = if length < 0x40 { vec![(length as u8) << 2, sum] } else { [&[0, sum][..], &length.to_be_bytes()].concat() };
        [&head[..], &body, &vec![0xFF; bytes.len() % 2]].concat()
    }

    #[test]
    fn an_old_phone_learns_to_charge_once() {
        let new = new_phone(SIZE, &firmware());
        let changes = [change(0x498, &[1, 2, 3]), change(0x1000, &[7; 100]), change(0x262, &[5; 2]), change(0x26A, &[6; 2]), change(0x383, &[1]), change(0x3A7, &[1])].concat();
        let mut phone = old(&new, &changes);
        assert!(!can_charge(&phone, SIZE));
        assert!(mend_charging(&mut phone, SIZE, &firmware()) && can_charge(&phone, SIZE));
        let mut expected = vec![0xFF; 0x3_0000];
        expected[0x1_0000..][..new.len()].copy_from_slice(&new);
        expected[0x1_0000 + new.len()..][..changes.len()].copy_from_slice(&changes);
        assert!(phone == expected, "as a new phone, and nothing else");
        assert!(!mend_charging(&mut phone, SIZE, &firmware()) && phone == expected);
    }

    #[test]
    fn a_firmware_without_the_table_gives_only_the_calibration() {
        let mut phone = old(&new_phone(SIZE, &firmware()), &[]);
        let before = phone.clone();
        assert!(mend_charging(&mut phone, SIZE, &[]) && can_charge(&phone, SIZE));
        assert_eq!(phone.iter().zip(&before).filter(|(a, b)| a != b).count(), 7);
    }

    #[test]
    fn only_unused_values_that_are_still_erased_become_0() {
        for (size, used) in [(SIZE, 0x6B0), (0x1390, 0xB18)] {
            let new = new_phone(size, &firmware());
            let changes = change(used, &[7, 30]);
            let (mut expected, mut phone) = (vec![0xFF; 0x3_0000], vec![0xFF; 0x3_0000]);
            expected[..new.len()].copy_from_slice(&new);
            for (at, bytes) in unused(&firmware(), size) {
                assert!(new[EEPROM + at..][..bytes.len()] == bytes);
                let erased = at == usize::from(used);
                if erased {
                    expected[EEPROM + at..][..bytes.len()].fill(0xFF);
                    expected[HEADER.len() + 1] = expected[HEADER.len() + 1].wrapping_sub(bytes.len() as u8);
                }
            }
            expected[new.len()..][..changes.len()].copy_from_slice(&changes);
            phone.copy_from_slice(&expected);
            for (at, bytes) in unused(&firmware(), size).into_iter().filter(|v| v.0 != usize::from(used)) {
                phone[EEPROM + at..][..bytes.len()].fill(0xFF);
                phone[HEADER.len() + 1] = phone[HEADER.len() + 1].wrapping_sub(bytes.len() as u8);
            }
            assert!(mend_unused(&mut phone, size, &firmware()) && phone == expected, "what the user has set stays");
            assert!(!mend_unused(&mut phone, size, &firmware()) && phone == expected);
        }
    }

    #[test]
    fn other_settings_stay_as_they_are() {
        let new = new_phone(SIZE, &firmware());
        let good = old(&new, &change(0x498, &[1, 2, 3]));
        let mut with = vec![vec![0xFF; 0x3_0000], vec![], good[..0x1_4000].to_vec(), old(&new, &change(CHARGING as u16 + 5, &[1])), old(&new, &change(0x3A6, &[1])), old(&new, &change(0x200, &[0xFF; 0x80]))];
        // a sum of the record, a byte of it, one of the values, a change's sum, its length, and a second journal
        for (at, value) in [(HEADER.len() + 1, 1), (EEPROM + 0x700, 0x55), (EEPROM + CHARGING, 0), (new.len() + 1, 9), (new.len(), 0xFC)] {
            let mut phone = good.clone();
            assert_ne!(phone[0x1_0000 + at], value);
            phone[0x1_0000 + at] = value;
            with.push(phone);
        }
        let mut two = good.clone();
        two[0x2_0000..][..HEADER.len()].copy_from_slice(&HEADER);
        with.push(two);
        for (n, phone) in with.into_iter().enumerate() {
            let mut after = phone.clone();
            assert!(!mend_charging(&mut after, SIZE, &firmware()) && after == phone, "{n}");
        }
    }

    #[test]
    fn the_net_monitor_switches_and_stays() {
        let new = new_phone(SIZE, &firmware());
        let mut phone = vec![0xFF; 0x3_0000];
        phone[0x1_0000..][..new.len()].copy_from_slice(&new);
        // off, as a new phone is
        assert_eq!(net_monitor(&phone, SIZE, &firmware()), Some(false));
        // on, as its service menu would make it, and off again
        let mut after = phone.clone();
        assert_eq!(switch(&mut after, &firmware(), true).map(|after| after.len()), Some(0));
        assert_eq!(net_monitor(&after, SIZE, &firmware()), Some(true));
        assert_eq!(after[0x1_0000 + EEPROM + 0x57C], 0xFF);
        let mut off = after.clone();
        assert_eq!(switch(&mut off, &firmware(), false).map(|after| after.len()), Some(0));
        assert_eq!(net_monitor(&off, SIZE, &firmware()), Some(false));
        assert_eq!(off[0x1_0000 + EEPROM + 0x57C], 0);
        // nothing else changes
        assert_eq!(after.len(), off.len());
        let bytes = after.iter().zip(&off).filter(|(a, b)| a != b).count();
        assert_eq!(bytes, 2, "the byte and its record's sum");
        // writing what is there already does nothing, and nothing is offered on settings that are not Nemu's
        assert_eq!(switch_monitor(&off, SIZE, &firmware(), Some(false)).map(|after| after.len()), Some(0));
        let mut other = phone.clone();
        other[0x1_0000 + HEADER.len() + 1] = other[0x1_0000 + HEADER.len() + 1].wrapping_add(1);
        assert_eq!(net_monitor(&other, SIZE, &firmware()), None);
        assert_eq!(switch_monitor(&other, SIZE, &firmware(), Some(true)), None);
        // a phone with a change record is still written, at the change that holds the switch
        let changed = old(&new, &change(0x498, &[1, 2, 3]));
        let mut with = vec![0xFF; changed.len()];
        with.copy_from_slice(&changed);
        assert!(switch(&mut with, &firmware(), true).is_some());
        assert!(net_monitor(&with, SIZE, &firmware()).is_some());
    }

    /// The bytes the switch writes, applied where they belong.
    fn switch(phone: &mut [u8], firmware: &[u8], on: bool) -> Option<Vec<(usize, u8)>> {
        let changes = switch_monitor(phone, SIZE, firmware, Some(on))?;
        for (place, byte) in &changes {
            phone[*place] = *byte;
        }
        let _ = changes;
        switch_monitor(phone, SIZE, firmware, None)
    }

    /// A phone that was used: changes before the switch, over it and after it, all valid, as on
    /// the phones whose journals hold 63 to 1546 of them.
    fn used(new: &[u8]) -> Vec<u8> {
        let changes = [
            change(0x498, &[1, 2, 3]),                  // before the switch
            change(0x570, &[9; 12]),                    // before it, ending just short of it
            change(0x577, &[0x11; 12]),                 // over the switch's place, on at its end
            change(0x2B32, &[4; 100]),                   // after it, through a long one
            change(0x3A00, &[7; 0x40]),                 // another length, with its place in a word
        ].concat();
        old(new, &changes)
    }

    #[test]
    fn the_switch_works_on_a_phone_that_was_used() {
        let new = new_phone(SIZE, &firmware());
        let mut phone = used(&new);
        // the change that covers its place holds the switch: 0x11 at 0x57C is not 0, so it is on
        assert_eq!(net_monitor(&phone, SIZE, &firmware()), Some(true));
        let mut off = phone.clone();
        assert_eq!(switch(&mut off, &firmware(), false).map(|after| after.len()), Some(0));
        assert_eq!(net_monitor(&off, SIZE, &firmware()), Some(false));
        // only two bytes change: the switch and the sum of the change that holds it
        let places = phone.iter().zip(&off).enumerate().filter(|(_, (a, b))| a != b).map(|(at, _)| at).collect::<Vec<_>>();
        assert_eq!(places.len(), 2);
        assert!(places[0] < places[1], "the sum of the change that holds it, before its own byte");
        // and back on, which also works from what the switch itself wrote
        let mut on = off.clone();
        assert_eq!(switch(&mut on, &firmware(), true).map(|after| after.len()), Some(0));
        assert_eq!(net_monitor(&on, SIZE, &firmware()), Some(true));
        // the sums still hold: a read after two writes finds the same value
        assert_eq!(switch_monitor(&on, SIZE, &firmware(), None).is_some(), true);
        // writing what is there already writes nothing
        assert_eq!(switch_monitor(&on, SIZE, &firmware(), Some(true)).map(|after| after.len()), Some(0));
        // and the change that holds the switch is written, not the first record
        let mut with = phone.clone();
        assert_eq!(switch(&mut with, &firmware(), false).map(|after| after.len()), Some(0));
        assert_ne!(with, phone);
    }


    #[test]
    fn the_journal_that_counts_up_wins_even_when_it_comes_first() {
        let new = new_phone(SIZE, &firmware());
        let mut phone = vec![0xFF; 0x3_0000];
        phone[0x1_0000..][..new.len()].copy_from_slice(&new);
        // an older journal, its counter run down, with a sum that no longer holds: as on 3410 5.46
        // and 3330 4.04, whose current journal comes first and the old one is left unread
        let mut old_one = new.clone();
        old_one[3] = 0xD0;
        old_one[EEPROM + 0x498] = 1;
        old_one[HEADER.len() + 1] = old_one[HEADER.len() + 1].wrapping_sub(7); // its sum is wrong
        let old_at = 0x2_0000;
        phone[old_at..][..old_one.len()].copy_from_slice(&old_one);
        assert_eq!(net_monitor(&phone, SIZE, &firmware()), Some(false), "the old journal is not even read");
        let mut on = phone.clone();
        assert_eq!(switch(&mut on, &firmware(), true).map(|after| after.len()), Some(0));
        assert_eq!(net_monitor(&on, SIZE, &firmware()), Some(true));
        assert_eq!(on[old_at + 1], old_one[1], "the wrong sum of the old journal is left alone");
        // a journal whose counter counts below the current one, later: the current one still wins
        let mut two = vec![0xFF; 0x3_8000];
        two[..phone.len()].copy_from_slice(&phone);
        let mut later = new.clone();
        later[3] = 0xF7;
        two[0x3_0000..][..later.len()].copy_from_slice(&later);
        assert_eq!(net_monitor(&two, SIZE, &firmware()), Some(false));
    }

    /// The storage of a 3410 with this set selected, and these sets, each with its gateway and number.
    fn services_of(selected: u8, sets: &[(u8, [&str; 2])]) -> Vec<u8> {
        let mut storage = catalog(0x1390).unwrap();
        let mut put = |kind: u8, instance: u8, data: &[u8]| storage.extend(record(kind, instance.into(), storage.len(), data));
        put(6, 0, &[3, 1, selected]);
        for set in 0..5 {
            // the phone also counts the selected one as used
            let used = set == selected || sets.iter().any(|(own, _)| *own == set);
            put(7, set, &[3, 1, used.into(), 0, 2 * set, 0, 2 * set + 1, 0, 0]);
            for (way, text) in [(2 * set, 0), (2 * set, 1), (2 * set + 1, 0), (2 * set + 1, 1)] {
                let words = sets.iter().find(|(own, _)| *own == set).map_or("", |(_, texts)| texts[text]);
                put(10, 12 + 6 * way + text as u8, &[vec![3], words.encode_utf16().flat_map(u16::to_be_bytes).collect()].concat());
            }
        }
        storage.resize(0x8_0000, 0xFF);
        storage
    }

    #[test]
    fn nemus_settings_are_selected_only_where_none_work_or_the_user_asks() {
        const NEMU: [&str; 2] = ["10.0.0.1", "6368"];
        const OTHER: [&str; 2] = ["192.0.2.7", "555"];
        let full = [(0, OTHER), (1, OTHER), (2, OTHER), (3, OTHER), (4, ["", ""])];
        for (selected, sets, asked, found, expected) in [
            (1, &[(0, NEMU)][..], false, true, 0),
            (1, &[(0, OTHER), (3, NEMU)], false, true, 3),
            // the next message fills the first that is free
            (2, &[], false, false, 0),
            (2, &[(0, OTHER)], true, false, 1),
            // half of one leads nowhere
            (0, &[(0, ["", "555"]), (1, NEMU)], false, true, 1),
            // the user's own stays, until he asks for Nemu's
            (0, &[(0, OTHER), (1, NEMU)], false, true, 0),
            (0, &[(0, OTHER), (1, NEMU)], true, true, 1),
            (0, &[(0, OTHER)], true, false, 0),
            (1, &[(0, NEMU), (1, NEMU)], true, true, 1),
            // all are taken: that is for the phone to ask
            (4, &full, true, false, 4),
        ] {
            let case = format!("{selected} {sets:?} {asked}");
            let before = services_of(selected, sets);
            let mut after = before.clone();
            assert_eq!(select_services(&mut after, 0x1390, asked), found, "{case}");
            assert_eq!(after == before, selected == expected, "{case}");
            if selected != expected {
                let end = catalogue(&before, 0).unwrap().end;
                assert_eq!(after[end..][..15], record(6, 0, end, &[3, 1, expected]), "{case}");
                // apart from the mark of the old choice, all is as it was
                assert_eq!(before[..end].iter().zip(&after).filter(|(a, b)| a != b).count(), 1, "{case}");
            }
            let once = after.clone();
            select_services(&mut after, 0x1390, asked);
            assert!(after == once, "{case}");
        }
        assert!(!select_services(&mut vec![0xFF; 0x8_0000], 0x1390, true) && !select_services(&mut services_of(1, &[(0, NEMU)]), SIZE, true));
    }
}
