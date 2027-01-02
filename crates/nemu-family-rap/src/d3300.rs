//! The D3300, a chip between the camera's sensor and the phone: ST's STV0984. The phone talks only to this chip, and gets
//! finished pictures from it. Its registers have numbers of two bytes.
//!
//! ST's data brief of 2005 does not name them. They are from the drivers of the 6300 (mcusw 07.30, 0xF08E8302 to
//! 0xF08E92D0) and the 5300 (07.20), and from runs:
//!
//! | Register | Meaning |
//! |---|---|
//! | `0x4700` | command: 0x39 = start, 0x12 = stop, 0x13 = pictures one after the other, 0x14 = a photo, 0x15 = pictures for a video \[H\] |
//! | `0x4780` | what it does now: 0x11 once it has started, else the command \[M\] |
//! | `0x120C` | 1 = there is a sensor \[M\] |
//! | `0x120F`, `0x1212`, `0x1214` | the sensor's model (two bytes), revision and maker \[M\]. The 6300 knows 19 sensors (0xF0D978D8) and takes any other as it is |
//! | `0x0880` | what to do with a register of the sensor: 0 and 1 = read one or two bytes \[M\], 3 and 4 = write them \[I\] |
//! | `0x0885` | the number of that register |
//! | `0x0981` | its value: two bytes, the second one for a single byte \[H\] |
//! | `0x0882` | 1 and 2 in turn: do it. `0x0900` becomes the same when it is done (0xF08E83F0) \[M\] |
//! | `0x4884`, `0x4886`, `0x4888`, `0x488A` | width of a photo or of a video's picture, lower and upper byte, and height; written for each size in the menu \[M\] |
//! | `0x4906` | quality of a photo: 0xA3 = basic, 0xA4 = normal, 0xA5 = high \[M\] |
//! | `0x4898`, `0x489A`, `0x489C`, `0x489E` | width of the picture for the display, lower and upper byte, and height \[H\] |
//!
//! At the start the phone writes a small program for the 8051 in the chip to `0xE8D0`. Nemu keeps it and does not run it.
//!
//! In each word of 32 bits that the chip sends, the last byte comes first.
//!
//! A photo is a JPEG, and the phone finishes it (0xF08ED082, 0xF0A0C9FC). Where bytes look like a mark of the line between
//! the chip and the phone, one byte follows that the phone takes out. The phone puts a JFIF header over the first two
//! bytes, so that the chip must not send one. It turns the picture by a quarter, and one table for brightness and one for
//! colours have to be there for that.
//!
//! For a video each picture comes twice, first for the display, then for the file, with 16 bits for a dot: in turn
//! blue and red, and brightness. The phone makes room for just both (218368 bytes for 262 x 320 and 144 x 176) \[H\].

use jpeg_encoder::{ColorType, Encoder, SamplingFactor};

/// Registers of the chip; those of the sensor follow.
const REGISTERS: usize = 0x1_0000;
const COMMAND: usize = 0x4700;
const STATE: usize = 0x4780;
const START: u8 = 0x39;
const STARTED: u8 = 0x11;
const VIEW: u8 = 0x13;
const PHOTO: u8 = 0x14;
const VIDEO: u8 = 0x15;
const QUALITY: usize = 0x4906;
const ACCESS: usize = 0x0880;
const DO: usize = 0x0882;
const NUMBER: usize = 0x0885;
const DONE: usize = 0x0900;
const VALUE: usize = 0x0981;

/// The registers after a reset, in front of those of a sensor: its maker, model and revision.
pub(crate) fn registers([maker, model, revision]: [u16; 3], sensor: &[u8]) -> Vec<u8> {
    let mut regs = vec![0; REGISTERS];
    regs[0x120C] = 1;
    regs[0x120F..0x1211].copy_from_slice(&model.to_be_bytes());
    regs[0x1212] = revision as u8;
    regs[0x1214] = maker as u8;
    regs.extend(sensor);
    regs
}

/// The phone has written to this register.
pub(crate) fn written(regs: &mut [u8], at: usize) {
    match at {
        COMMAND => regs[STATE] = if regs[COMMAND] == START { STARTED } else { regs[COMMAND] },
        DO => {
            let number = REGISTERS + usize::from(u16::from_be_bytes([regs[NUMBER], regs[NUMBER + 1]]));
            let (sensor, value) = match regs[ACCESS] {
                0 | 3 => (number..number + 1, VALUE + 1..VALUE + 2),
                _ => (number..number + 2, VALUE..VALUE + 2),
            };
            if sensor.end <= regs.len() {
                let (from, to) = if regs[ACCESS] < 3 { (sensor, value.start) } else { (value, sensor.start) };
                regs.copy_within(from, to);
            }
            regs[DONE] = regs[DO];
        }
        _ => {}
    }
}

pub(crate) fn streams(regs: &[u8]) -> bool {
    matches!(regs[STATE], VIEW | PHOTO | VIDEO)
}

pub(crate) fn takes_photo(regs: &[u8]) -> bool {
    regs[STATE] == PHOTO
}

fn size(regs: &[u8], at: usize) -> [usize; 2] {
    [at, at + 4].map(|at| usize::from(u16::from_le_bytes([regs[at], regs[at + 2]])).min(1 << 12))
}

/// Width and height of the picture for the display.
pub(crate) fn shown(regs: &[u8]) -> Option<[usize; 2]> {
    (!takes_photo(regs)).then(|| size(regs, 0x4898))
}

/// Width and height of the photo, or of a video's picture.
pub(crate) fn kept(regs: &[u8]) -> Option<[usize; 2]> {
    matches!(regs[STATE], PHOTO | VIDEO).then(|| size(regs, 0x4884))
}

/// A photo as the chip sends it, but for the order of the bytes in a word, from red, green and blue.
pub(crate) fn photo(regs: &[u8], [width, height]: [usize; 2], rgb: &[u8]) -> Vec<u8> {
    // how good the chip's three qualities are is not known
    let quality = match regs[QUALITY] {
        0xA3 => 70,
        0xA5 => 90,
        _ => 80,
    };
    let mut jpeg = Vec::new();
    let mut encoder = Encoder::new(&mut jpeg, quality);
    encoder.set_sampling_factor(SamplingFactor::F_2_1); // the phone stops with the full number of colours
    if encoder.encode(rgb, width as u16, height as u16, ColorType::Rgb).is_err() {
        return Vec::new(); // a size of 0
    }
    jpeg.drain(2..20); // the JFIF header
    // the colours are 1, 2 and 3 in such files (JFIF 1.02), and the phone counts on it; the encoder says 0, 1 and 2
    let scan = jpeg.windows(2).position(|w| w == [0xFF, 0xDA]).unwrap_or(0);
    for at in [12, 15, 18, scan + 5, scan + 7, scan + 9] {
        jpeg[at] += 1;
    }
    let mut sent: Vec<u8> = Vec::with_capacity(jpeg.len() + jpeg.len() / 64);
    for byte in jpeg {
        let mark = byte == 0 && matches!(sent[..], [.., a, b] if (0..8).any(|n| b == !((0xFF00u32 >> n) as u8) && (0xFF00u32 >> n) as u8 & !a == 0));
        sent.push(byte);
        if mark {
            sent.push(0xA5); // any value will do
        }
    }
    sent.resize(sent.len().next_multiple_of(4), 0);
    sent
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the phone does with a photo (0xF0A0C9FC): after what looks like a mark it leaves one byte out.
    #[test]
    fn the_phone_finds_the_jpeg_in_a_photo() {
        let mut regs = registers([0; 3], &[]);
        regs[COMMAND] = PHOTO;
        written(&mut regs, COMMAND);
        let noise: Vec<u8> = (0..3 * 160 * 120u32).map(|n| (n.wrapping_mul(2_654_435_761) >> 21) as u8).collect();
        let sent = photo(&regs, [160, 120], &noise);
        let (mut jpeg, mut left_out) = (Vec::<u8>::new(), 0);
        let mut bytes = sent.into_iter();
        while !jpeg.ends_with(&[0xFF, 0xD9]) {
            jpeg.push(bytes.next().expect("an end"));
            if let [.., a, b, 0] = jpeg[..] {
                if (0..8).map(|n| (0xFF00u32 >> n) as u8).any(|m| b == !m && m & !a == 0) {
                    bytes.next();
                    left_out += 1;
                }
            }
        }
        assert!(left_out > 0);
        assert!(bytes.count() < 4);
        assert_eq!(jpeg[..21], [0xFF, 0xD8, 0xFF, 0xC0, 0, 17, 8, 0, 120, 0, 160, 3, 1, 0x21, 0, 2, 0x11, 1, 3, 0x11, 1]);
        let parts = jpeg.windows(4).filter(|w| matches!(w, [0xFF, 0xDB, 0, 67])).count();
        assert_eq!(parts, 2, "one table for brightness and one for colours");
    }
}
