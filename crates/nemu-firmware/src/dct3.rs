//! DCT3 `.fls` loader.
//!
//! A `.fls` is flat flash bytes with no header [H, S5/S20 in
//! docs/research/2026-12-26-firmware-formats.md]: file offset = CPU address
//! − 0x200000. Boot sector images are the 2 MB full-flash form; MCU-only
//! and PPM-only files exist and are placed by their own offsets.

use crate::{languages, About, FlashChunk, Part};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum Dct3Error {
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("image larger than DCT3 flash (4 MB): {0} bytes")]
    TooBig(u64),
}

/// Load a raw `.fls` as flash contents.
///
/// The file is the chip from its first byte: MCU+PPM images of 0x1D0000 bytes and full 2 MB
/// (3310) or 4 MB (3410) dumps. The CPU sees the chip at 0x200000. An image of the EEPROM area alone needs
/// [`load_fls_at`].
pub fn load_fls(path: &Path) -> Result<FlashChunk, Dct3Error> {
    load_fls_at(path, 0)
}

/// Load a raw `.fls` placed at a given chip offset (e.g. an EEPROM-only
/// image at 0x1D0000).
pub fn load_fls_at(path: &Path, chip_offset: u32) -> Result<FlashChunk, Dct3Error> {
    let data = std::fs::read(path)?;
    if data.len() as u64 > 4 * 1024 * 1024 {
        return Err(Dct3Error::TooBig(data.len() as u64));
    }
    Ok(FlashChunk { offset: chip_offset, data })
}

/// Where the CPU sees the chip.
const BASE: u32 = 0x20_0000;
/// Holds the address of the address of the text that says what the firmware is \[H, all images
/// from 5.13 to 6.39 and several changed ones\].
const ABOUT: u32 = BASE + 0x3C;
/// A full image has 1.8 or 2 MB; no phone has more than 4 MB.
const SIZES: std::ops::RangeInclusive<u64> = 1 << 20..=4 << 20;

/// Can a file with this start and size be a full image? The start needs 0x40 bytes.
pub fn is_fls(start: &[u8], size: u64) -> bool {
    let at = start.get(0x3C..0x40).map(|b| u32::from_be_bytes(b.try_into().unwrap()));
    SIZES.contains(&size) && at.is_some_and(|at| at % 4 == 0 && (BASE..BASE + size as u32).contains(&at))
}

/// What a full image or the flash of a phone says about itself:
///
/// ```text
/// V 05.79
/// 11-11-02
/// NHM-5
/// (c) NMP.
/// ```
///
/// The name is the letter of the language pack. That begins with `PPM` and a 0 at a multiple of
/// 64 KB, and its letter is at 0x28.
pub fn about_fls(image: &[u8]) -> Option<About> {
    let at = |address: u32| image.get(address.checked_sub(BASE)? as usize..);
    let word = |address| Some(u32::from_be_bytes(*at(address)?.first_chunk()?));
    let record = at(word(word(ABOUT)?)?)?;
    let mut lines = text(record)?.split('\n');
    let (version, date, model, end) = (lines.next()?, lines.next()?, lines.next()?, lines.next()?);
    let &[d0, d1, b'-', m0, m1, b'-', y0, y1] = date.as_bytes() else { return None };
    let [y0, y1, m0, m1, d0, d1] = [y0, y1, m0, m1, d0, d1].map(char::from);
    if !end.starts_with("(c) ") || model.is_empty() || version.is_empty() {
        return None;
    }
    let pack = (0..image.len()).step_by(0x1_0000).map(|at| &image[at..]).find(|block| block.starts_with(b"PPM\0"));
    Some(About {
        part: Part::Program,
        model: model.into(),
        // a changed one may have words of its own there
        version: version.strip_prefix("V ").map_or(version, |v| v.trim_start_matches([' ', '0'])).into(),
        date: format!("20{y0}{y1}-{m0}{m1}-{d0}{d1}"),
        name: pack.and_then(|pack| text(&pack[0x28..])).unwrap_or_default().into(),
        languages: pack.map(languages).unwrap_or_default(),
        games: Vec::new(),
    })
}

/// Up to the 0 at its end; printable, but for the ends of lines.
fn text(bytes: &[u8]) -> Option<&str> {
    let end = bytes.iter().take(48).position(|&b| b == 0)?;
    let printable = bytes[..end].iter().all(|b| matches!(b, b' '..=b'~' | b'\n'));
    std::str::from_utf8(&bytes[..end]).ok().filter(|_| printable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chip_offset_zero_and_custom() {
        let dir = std::env::temp_dir().join("nemu-firmware-test");
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("t.fls");
        std::fs::write(&f, [0x20u8, 0x40, 0x00, 0x00]).unwrap();
        let chunk = load_fls(&f).unwrap();
        assert_eq!(chunk.offset, 0);
        assert_eq!(chunk.data, vec![0x20, 0x40, 0, 0]);
        let eep = load_fls_at(&f, 0x1D0000).unwrap();
        assert_eq!(eep.offset, 0x1D0000);
    }

    #[test]
    fn a_full_image_says_what_it_is() {
        let mut image = vec![0xFF; 0x1D_0000];
        let mut put = |at: usize, bytes: &[u8]| image[at..at + bytes.len()].copy_from_slice(bytes);
        put(0x3C, &[0, 0x20, 2, 0x1C]);
        put(0x21C, &[0, 0x20, 1, 0xFC]);
        put(0x1FC, b"V 05.79\n11-11-02\nNHM-5\n(c) NMP.\0");
        put(0x14_0000, b"PPM\0");
        put(0x14_0028, b"N\0");
        let [model, version, date, name] = ["NHM-5", "5.79", "2002-11-11", "N"].map(String::from);
        assert!(is_fls(&image[..0x40], image.len() as u64));
        assert_eq!(about_fls(&image), Some(About { part: Part::Program, model, version, date, name, languages: Vec::new(), games: Vec::new() }));

        // the 8210 writes its version so
        image[0x1FC..0x204].copy_from_slice(b"V  5.31\n");
        assert_eq!(about_fls(&image).unwrap().version, "5.31");

        // whatever is in it, nothing happens
        for bad in [&[0, 0x3C, 0xFF, 0xFF][..], &[0xFF; 4], &[0; 4], &[0, 0x20, 0, 0x3C]] {
            image[0x3C..0x40].copy_from_slice(bad);
            assert_eq!(about_fls(&image), None);
        }
        assert_eq!((about_fls(&image[..0x3E]), is_fls(&[0; 3], 1 << 21)), (None, false));
    }
}
