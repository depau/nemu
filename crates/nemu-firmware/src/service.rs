//! The files of a DCT3 firmware as Nokia gave them to its service shops: one for the program, such
//! as `NHM5NY06.390`, and one for each language pack, such as `NHM5NY06.39B`. A phone needs the
//! program and one pack.
//!
//! A file is records up to its end \[H, all 23 files of the 3310's 6.39\]:
//!
//! | Bytes | Content |
//! |---|---|
//! | 1 | 0x0B |
//! | 3 | address, as the CPU sees it: the flash starts at 0x200000 |
//! | 1 | minus the sum of the data |
//! | 3 | length of the data |
//! | 1 | the sum of the seven bytes before, inverted |
//! | | data |
//!
//! Numbers are big-endian. Both files in one image, with 0xFF between them, are what others offer
//! as `.fls`.

use crate::{about_fls, languages, About, Part};

/// Where the CPU sees the flash, and the most that a phone has.
const FLASH: std::ops::Range<usize> = 0x20_0000..0x60_0000;
const HEAD: usize = 9;

fn sum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |sum, b| sum.wrapping_add(*b))
}

/// Address and length of the data of the record that starts here, if its head is right.
fn head(bytes: &[u8]) -> Option<(usize, usize)> {
    let &[0x0B, a0, a1, a2, _, l0, l1, l2, check] = bytes.first_chunk::<HEAD>()? else { return None };
    let [address, length] = [[0, a0, a1, a2], [0, l0, l1, l2]].map(|n| u32::from_be_bytes(n) as usize);
    let fits = address >= FLASH.start && address + length <= FLASH.end && length > 0;
    (fits && !sum(&bytes[1..HEAD - 1]) == check).then_some((address - FLASH.start, length))
}

/// Can a file with this start be one of these?
pub fn is_service(start: &[u8]) -> bool {
    head(start).is_some()
}

/// Put what is in these files into one image, from the start of the flash on, with 0xFF where
/// nothing is. `None`: one of them is no such file, or it is damaged.
pub fn join_service(files: &[&[u8]]) -> Option<Vec<u8>> {
    let mut image = Vec::new();
    for mut rest in files.iter().copied() {
        while !rest.is_empty() {
            let (at, length) = head(rest)?;
            let data = rest.get(HEAD..HEAD + length)?;
            if sum(data) != rest[4].wrapping_neg() {
                return None;
            }
            if image.len() < at + length {
                image.resize(at + length, 0xFF);
            }
            image[at..at + length].copy_from_slice(data);
            rest = &rest[HEAD + length..];
        }
    }
    Some(image)
}

/// What a file is: the program, without a name, or the texts, with the letter of the pack.
pub fn about_service(file: &[u8]) -> Option<About> {
    let image = join_service(&[file])?;
    if let Some(program) = about_fls(&image) {
        return Some(program);
    }
    // `PPM`, 0, and then the same lines as in the program, and the pack's letter at 0x28
    let pack = (0..image.len()).step_by(0x1_0000).map(|at| &image[at..]).find(|block| block.starts_with(b"PPM\0"))?;
    let text = |from: usize| {
        let text = pack.get(from..)?.split(|&b| b == 0).next()?;
        std::str::from_utf8(text).ok().filter(|t| (1..=48).contains(&t.len()))
    };
    let mut lines = text(4)?.split('\n');
    let (version, date, model) = (lines.next()?.trim(), lines.next()?, lines.next()?);
    let &[d0, d1, b'-', m0, m1, b'-', y0, y1] = date.as_bytes() else { return None };
    let [y0, y1, m0, m1, d0, d1] = [y0, y1, m0, m1, d0, d1].map(char::from);
    Some(About {
        part: Part::Texts,
        model: model.into(),
        version: version.trim_start_matches("V ").trim_start_matches('0').into(),
        date: format!("20{y0}{y1}-{m0}{m1}-{d0}{d1}"),
        name: text(0x28)?.into(),
        languages: languages(pack),
        games: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(address: u32, data: &[u8]) -> Vec<u8> {
        let mut head = vec![0x0B];
        head.extend(&address.to_be_bytes()[1..]);
        head.push(sum(data).wrapping_neg());
        head.extend(&(data.len() as u32).to_be_bytes()[1..]);
        head.push(!sum(&head[1..]));
        [head, data.to_vec()].concat()
    }

    #[test]
    fn program_and_pack_make_one_image() {
        // as the first record of 6.39 has them
        assert!(is_service(&[0x0B, 0x20, 0, 0, 0x11, 0, 0x20, 0, 0xAE]) && !is_service(&[0x0B, 0x20, 0, 0, 0x11, 0, 0x20, 0, 0xAF]));
        let mut program = [0xFF; 0x240];
        let mut put = |at: usize, bytes: &[u8]| program[at..at + bytes.len()].copy_from_slice(bytes);
        put(0x3C, &[0, 0x20, 2, 0x1C]);
        put(0x21C, &[0, 0x20, 1, 0xFC]);
        put(0x1FC, b"V 06.39\n23-12-04\nNHM-5\n(c) NMP.\0");
        let program = [record(0x20_0000, &program[..0x200]), record(0x20_0200, &program[0x200..])].concat();
        let pack = record(0x34_0000, b"PPM\0V 06.39\n23-12-04\nNHM-5\n(c) NMP.\0\xFF\xFF\xFF\0B\0");
        let about = |part, name: &str| {
            let [model, version, date] = ["NHM-5", "6.39", "2004-12-23"].map(String::from);
            Some(About { part, model, version, date, name: name.into(), languages: Vec::new(), games: Vec::new() })
        };
        assert_eq!(about_service(&program), about(Part::Program, ""));
        assert_eq!(about_service(&pack), about(Part::Texts, "B"));
        let image = join_service(&[&program, &pack]).unwrap();
        assert_eq!((about_fls(&image), image[0x1000]), (about(Part::Program, "B"), 0xFF));

        for at in 0..pack.len() {
            let mut damaged = pack.clone();
            damaged[at] ^= 4;
            assert_eq!(join_service(&[&damaged]), None, "{at}");
            assert_eq!(join_service(&[&pack[..at]]).is_some(), at == 0);
        }
    }

    /// Nokia's files of 6.39 and what somebody made of two of them.
    #[test]
    fn the_real_ones_are_the_same_as_the_converted_one() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../firmware/nhm5/files");
        let read = |name: &str| std::fs::read(format!("{folder}/{name}"));
        let Ok(fls) = read("3310 v6.39 Converted MCU+PPM B.fls") else { return eprintln!("skipped: no firmware") };
        let [program, pack] = ["0", "B"].map(|end| read(&format!("Nokia 3310 v6.39 (MCU + all PPM)/NHM5NY06.39{end}")).unwrap());
        assert!(join_service(&[&program, &pack]).unwrap() == fls);
    }
}
