//! The user-added X.509 roots in RM-561's FAT16 store [H]. No firmware instructions change.
//! ext_info.sys is a sequence of length-prefixed records; all unrelated records are preserved.
use std::sync::Arc;
use crate::fat16::{Changes, Files};

const FOLDER: &[&str] = &["predefhiddenfolder", "certificates", "auth"];
const INDEX: &str = "ext_info.sys";

fn label(record: &[u8]) -> Option<&str> {
    // [H] X.509 records have five 20-byte hashes after their 12-byte header.
    if record.get(8..12)? != [20, 0, 20, 20] { return None; }
    let length = usize::from(*record.get(112)?);
    let name = record.get(113..113usize.checked_add(length)?)?;
    if name.last() != Some(&0) { return None; }
    std::str::from_utf8(name.get(..name.len().checked_sub(1)?)?).ok()
}

/// The records of an index, or `None` if it is damaged.
fn records(index: &[u8]) -> Option<Vec<&[u8]>> {
    let (mut all, mut rest) = (Vec::new(), index);
    while !rest.is_empty() {
        let size = u32::from_le_bytes(rest.get(..4)?.try_into().ok()?) as usize;
        if size < 114 { return None; }
        let (record, after) = rest.split_at_checked(size)?;
        label(record)?;
        all.push(record);
        rest = after;
    }
    Some(all)
}

fn apply(flash: &mut [u8], changes: Changes) {
    for (at, data) in changes { flash[at..at + data.len()].copy_from_slice(&data); }
}

/// Add or refresh Nemu's own authority while the phone is off. `None` means the native
/// import dialog is needed instead. Any failure leaves every flash byte unchanged.
/// The caller supplies the certificate and the index record made from its public data.
pub fn add_authority(flash: &mut Arc<[u8]>, name: &str, certificate: &[u8], record: &[u8]) -> Option<bool> {
    if label(record)? != name || usize::try_from(u32::from_le_bytes(record.get(..4)?.try_into().ok()?)).ok()? != record.len() { return None; }
    let files = Files::new(flash)?;
    let mut path = FOLDER.to_vec();
    path.push(INDEX);
    let previous = files.file(&path)?;
    let mut index = Vec::with_capacity(previous.len() + record.len());
    let mut matching = false;
    for old in records(&previous)? {
        if label(old)? == name {
            matching |= old.get(12..32) == record.get(12..32);
        } else { index.extend_from_slice(old); }
    }
    path.pop();
    path.push(name);
    if matching && files.file(&path).as_deref() == Some(certificate) {
        // Preserve changes the user made to this root's trust purposes inside the phone.
        return Some(false);
    }
    index.extend_from_slice(record);
    let changes = files.replace(FOLDER, &[(INDEX, &index), (name, certificate)])?;
    apply(Arc::make_mut(flash), changes);
    Some(true)
}

/// What Nokia's service program saves in every new phone after its firmware: the roots of its
/// certificates, which are in no file of the flash [M]. Without them the phone takes no signed game,
/// not even those in its own content: "Certificate not on phone or SIM".
///
/// `profile` is the text of `Certificates_….xml` in the package's `.dcp`. A phone that has one of
/// them has been through this. `None` is a damaged profile or flash; then nothing changes.
pub fn add_factory_authorities(flash: &mut Arc<[u8]>, profile: &str) -> Option<bool> {
    let all = crate::profile::authorities(profile)?;
    let path = [FOLDER, &[INDEX]].concat();
    let previous = Files::new(flash)?.file(&path).unwrap_or_default();
    let has = |name: &str| records(&previous).is_none_or(|all| all.iter().any(|r| label(r) == Some(name)));
    if all.iter().any(|a| has(&a.name)) { return Some(false); }

    let mut new = flash.to_vec();
    for depth in 1..FOLDER.len() {
        let changes = Files::new(&new)?.make_folder(&FOLDER[..depth], FOLDER[depth])?;
        apply(&mut new, changes);
    }
    let mut index = previous.clone();
    for a in &all { index.extend(&a.record); }
    let updates: Vec<_> = all.iter().map(|a| (&a.name[..], &a.certificate[..])).chain([(INDEX, &index[..])]).collect();
    let changes = Files::new(&new)?.replace(FOLDER, &updates)?;
    apply(&mut new, changes);
    *flash = new.into();
    Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fat16::Files;

    const BLOCK: usize = 128 << 10;
    const SECTOR: usize = 512;
    const NAME: &str = "Nemu Internet";
    const OTHER: &str = "Another root";
    const PATH: [&str; 4] = ["predefhiddenfolder", "certificates", "auth", NAME];

    fn block(sectors: &[Option<Vec<u8>>]) -> Vec<u8> {
        let mut flash = vec![0xFF; BLOCK];
        for (number, sector) in sectors.iter().enumerate() {
            let Some(sector) = sector else { continue };
            let at = 8 + number * (8 + SECTOR) + 8;
            flash[at - 8..at - 4].copy_from_slice(&[0xF0, 0xFF, 0xFF, 0xFF]);
            flash[at - 4..at].copy_from_slice(&(number as u32).to_le_bytes());
            flash[at..at + SECTOR].copy_from_slice(sector);
        }
        flash
    }

    fn boot(valid: bool) -> Vec<u8> {
        let mut boot = vec![0; SECTOR];
        boot[11..13].copy_from_slice(&512u16.to_le_bytes());
        boot[13] = 1;
        boot[14..16].copy_from_slice(&1u16.to_le_bytes());
        boot[16] = 1;
        boot[17..19].copy_from_slice(&16u16.to_le_bytes());
        boot[19..21].copy_from_slice(&16u16.to_le_bytes());
        boot[22..24].copy_from_slice(&1u16.to_le_bytes());
        boot[54..62].copy_from_slice(if valid { b"FAT16   " } else { b"FAT32   " });
        boot
    }

    fn fat() -> Vec<u8> {
        let mut fat = vec![0; SECTOR];
        for cluster in 2..=6u16 {
            let at = usize::from(cluster) * 2;
            fat[at..at + 2].copy_from_slice(&0xFFFFu16.to_le_bytes());
        }
        fat
    }

    fn long_entry(name: &str, short: &[u8; 11], folder: bool, cluster: u16, size: usize) -> Vec<u8> {
        let mut letters: Vec<u16> = name.encode_utf16().collect();
        letters.push(0);
        let long = letters.len().div_ceil(13);
        letters.resize(long * 13, 0xFFFF);
        let checksum = short.iter().fold(0u8, |sum, b| sum.rotate_right(1).wrapping_add(*b));
        let mut out = Vec::new();
        for n in 0..long {
            let order = long - n;
            let mut entry = [0; 32];
            entry[0] = order as u8 | if n == 0 { 0x40 } else { 0 };
            entry[11] = 0x0F;
            entry[13] = checksum;
            for (at, letter) in [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30]
                .into_iter()
                .zip(letters[(order - 1) * 13..order * 13].iter())
            {
                entry[at..at + 2].copy_from_slice(&letter.to_le_bytes());
            }
            out.extend_from_slice(&entry);
        }
        let mut entry = [0; 32];
        entry[..11].copy_from_slice(short);
        entry[11] = if folder { 0x10 } else { 0x20 };
        entry[26..28].copy_from_slice(&cluster.to_le_bytes());
        entry[28..32].copy_from_slice(&(size as u32).to_le_bytes());
        out.extend_from_slice(&entry);
        out
    }

    fn short_entry(name: &[u8; 11], cluster: u16, size: usize) -> Vec<u8> {
        let mut entry = [0; 32];
        entry[..11].copy_from_slice(name);
        entry[11] = 0x20;
        entry[26..28].copy_from_slice(&cluster.to_le_bytes());
        entry[28..32].copy_from_slice(&(size as u32).to_le_bytes());
        entry.to_vec()
    }

    fn directory(entries: &[Vec<u8>]) -> Vec<u8> {
        let mut folder = vec![0; SECTOR];
        let mut at = 0;
        for entry in entries {
            folder[at..at + entry.len()].copy_from_slice(entry);
            at += entry.len();
        }
        folder
    }

    fn record(name: &str) -> Vec<u8> {
        let mut bytes = vec![0; 4];
        bytes.extend_from_slice(&[1, 0x43, 2, 0x10, 20, 0, 20, 20]);
        bytes.extend_from_slice(&[0; 100]);
        bytes.push(name.len() as u8 + 1);
        bytes.extend_from_slice(name.as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&0u16.to_be_bytes());
        bytes.extend_from_slice(&[0; 4]);
        bytes.resize(bytes.len().next_multiple_of(8), 0);
        let length = bytes.len() as u32;
        bytes[..4].copy_from_slice(&length.to_le_bytes());
        bytes
    }

    fn store(full: bool, valid: bool) -> Arc<[u8]> {
        let old = record(OTHER);
        let mut auth = if full {
            vec![short_entry(b"EXTINF~1   ", 5, old.len())]
        } else {
            vec![long_entry(
                "ext_info.sys",
                b"EXTINF~1   ",
                false,
                5,
                old.len(),
            )]
        };
        if full {
            for n in 0..15 {
                let mut name = [b' '; 11];
                name[..8].copy_from_slice(format!("FILE{n:04}").as_bytes());
                auth.push(short_entry(&name, 0, 0));
            }
        }
        let sectors = vec![
            Some(boot(valid)),
            Some(fat()),
            Some(directory(&[long_entry("predefhiddenfolder", b"PREDEF~1   ", true, 2, 0)])),
            Some(directory(&[long_entry("certificates", b"CERTIF~1   ", true, 3, 0)])),
            Some(directory(&[long_entry("auth", b"AUTH       ", true, 4, 0)])),
            Some(directory(&auth)),
            Some({
                let mut data = vec![0; SECTOR];
                data[..old.len()].copy_from_slice(&old);
                data
            }),
            Some(vec![0; SECTOR]),
            Some(vec![0; SECTOR]),
        ];
        block(&sectors).into()
    }

    #[test]
    fn a_root_is_added_once_and_keeps_the_rest() {
        let mut flash = store(false, true);
        let before = flash.clone();
        let certificate = b"a certificate".to_vec();
        let new = record(NAME);
        assert_eq!(add_authority(&mut flash, NAME, &certificate, &new), Some(true));
        assert_ne!(flash, before);
        let files = Files::new(&flash).unwrap();
        assert_eq!(files.file(&PATH).unwrap(), certificate);
        let index = files.file(&["predefhiddenfolder", "certificates", "auth", INDEX]).unwrap();
        assert!(index.windows(new.len()).any(|window| window == new), "the new record is in the index");
        assert!(index.windows(record(OTHER).len()).any(|window| window == record(OTHER)), "the old record is kept");
    }

    #[test]
    fn the_same_root_is_left_alone_the_second_time() {
        let mut flash = store(false, true);
        let certificate = b"a certificate".to_vec();
        let new = record(NAME);
        assert_eq!(add_authority(&mut flash, NAME, &certificate, &new), Some(true));
        let after = flash.clone();
        assert_eq!(add_authority(&mut flash, NAME, &certificate, &new), Some(false));
        assert_eq!(flash, after);
    }

    #[test]
    fn another_key_takes_the_place_of_the_old_root() {
        let mut flash = store(false, true);
        let old = b"the old certificate".to_vec();
        let new = b"the new certificate".to_vec();
        let record = record(NAME);
        assert_eq!(add_authority(&mut flash, NAME, &old, &record), Some(true));
        assert_eq!(add_authority(&mut flash, NAME, &new, &record), Some(true));
        let files = Files::new(&flash).unwrap();
        assert_eq!(files.file(&PATH).unwrap(), new);
        let index = files.file(&["predefhiddenfolder", "certificates", "auth", INDEX]).unwrap();
        assert!(!index.windows(old.len()).any(|w| w == old), "the old root is gone");
    }

    #[test]
    fn a_full_store_changes_nothing() {
        let mut flash = store(true, true);
        let before = flash.clone();
        let certificate = b"a certificate".to_vec();
        let new = record(NAME);
        assert_eq!(add_authority(&mut flash, NAME, &certificate, &new), None);
        assert_eq!(flash, before);
    }

    #[test]
    fn a_store_that_is_not_fat16_is_left_alone() {
        let mut flash = store(false, false);
        let before = flash.clone();
        let certificate = b"a certificate".to_vec();
        let new = record(NAME);
        assert_eq!(add_authority(&mut flash, NAME, &certificate, &new), None);
        assert_eq!(flash, before);
    }

    /// A new phone has none of the folders, and a folder with many names gets longer.
    #[test]
    fn a_new_phone_gets_the_roots_of_the_factory_once() {
        let mut big = boot(true);
        big[19..21].copy_from_slice(&200u16.to_le_bytes());
        let mut fat = vec![0; SECTOR];
        fat[4..6].copy_from_slice(&0xFFFFu16.to_le_bytes());
        let hidden = directory(&[long_entry("predefhiddenfolder", b"PREDEF~1   ", true, 2, 0)]);
        let sectors: Vec<_> = [big, fat, hidden].into_iter().chain((3..200).map(|_| vec![0; SECTOR])).map(Some).collect();
        let mut flash: Arc<[u8]> = block(&sectors).into();
        let empty = flash.clone();
        let names: Vec<_> = (0..20).map(|n| format!("A root with a long name, number {n}")).collect();
        let profile = crate::profile::testing::profile(&names.iter().map(|n| &n[..]).collect::<Vec<_>>());

        assert_eq!(add_factory_authorities(&mut flash, "no profile"), None);
        assert!(flash == empty);
        assert_eq!(add_factory_authorities(&mut flash, &profile), Some(true));
        let files = Files::new(&flash).unwrap();
        let file = |name| files.file(&[FOLDER, &[name]].concat()).unwrap();
        for name in &names {
            assert_eq!(file(name), crate::profile::testing::certificate(name));
        }
        let index = file(INDEX);
        assert_eq!(records(&index).unwrap().into_iter().map(|r| label(r).unwrap()).collect::<Vec<_>>(), names);

        let once = flash.clone();
        assert_eq!(add_factory_authorities(&mut flash, &profile), Some(false));
        assert!(flash == once);
    }

    #[test]
    fn the_roots_of_the_factory_need_space() {
        let mut flash = store(false, true);
        let before = flash.clone();
        let profile = crate::profile::testing::profile(&["A", "B", "C", "D"]);
        assert_eq!(add_factory_authorities(&mut flash, &profile), None);
        assert_eq!(flash, before);
    }
}
