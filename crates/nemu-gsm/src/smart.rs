//! What Nokia phones send each other in text messages besides texts: tunes and pictures, from
//! Nokia's "Smart Messaging Specification" 3.0.0. A tune is a stream of bits.
//!
//! **The data can come from anybody.** Everything here ends, whatever it says.

/// The ports of the phone's programs in the header of a message.
pub const TUNE: u16 = 0x1581;
pub const PICTURE: u16 = 0x158A;

/// Notes of a tune with all its repetitions, at most.
const NOTES: usize = 2000;
/// The largest picture: that of a phone with a bigger display than any with this format.
const SIDE: u8 = 128;
/// Beats a minute.
const TEMPOS: [u16; 32] = [
    25, 28, 31, 35, 40, 45, 50, 56, 63, 70, 80, 90, 100, 112, 125, 140, 160, 180, 200, 225, 250, 285, 320, 355, 400, 450, 500, 565, 635, 715,
    800, 900,
];

#[derive(Debug, Clone, PartialEq)]
pub struct Tune {
    pub name: String,
    /// The frequency in Hz, 0 for a pause, and the length in milliseconds.
    pub notes: Vec<(f32, u32)>,
    /// The same in the text form RTTTL, see [`tune_from_text`]. It knows only one tempo, that of the
    /// first note, and of the longer and shorter notes only those with a dot.
    pub text: String,
}

/// A picture with a text below it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u8,
    pub height: u8,
    /// Row by row, the first dot in the highest bit; each row begins with a new octet.
    pub dots: Vec<u8>,
    pub text: String,
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn take(&mut self, count: usize) -> Option<usize> {
        let mut value = 0;
        for at in self.at..self.at + count {
            value = value << 1 | usize::from(self.data.get(at / 8)? >> (7 - at % 8) & 1);
        }
        self.at += count;
        Some(value)
    }
}

/// How the next notes sound. A new pattern goes on with what the one before has set.
struct Sound {
    /// Octaves above the one with the A of 440 Hz.
    scale: usize,
    tempo: u16,
    /// 0 = with short gaps, 1 = without, 2 = short notes.
    style: usize,
}

/// Read one pattern of a tune. `None` if something in it is wrong.
fn pattern(bits: &mut Bits, instructions: usize, sound: &mut Sound, Tune { notes, text, .. }: &mut Tune) -> Option<()> {
    for _ in 0..instructions {
        match bits.take(3)? {
            1 => {
                let (value, length, special) = (bits.take(4)?, bits.take(3)?, bits.take(2)?);
                let start = if notes.is_empty() { format!("d=4,o=5,b={}:", sound.tempo) } else { ",".into() };
                let letter = ["p", "c", "c#", "d", "d#", "e", "f", "f#", "g", "g#", "a", "a#", "b"].get(value).unwrap_or(&"p");
                // The dot comes after the octave, but Gammu 1.45.1 reads it only before. Without the
                // usual octave there is no question.
                let octave = if *letter == "p" || sound.scale == 1 { String::new() } else { (sound.scale + 4).to_string() };
                let dot = if matches!(special, 1 | 2) { "." } else { "" };
                text.push_str(&format!("{start}{}{letter}{octave}{dot}", 1 << length.min(5)));
                let whole = 240_000 / u32::from(sound.tempo);
                let length = whole >> length.min(5);
                let length = [length, length * 3 / 2, length * 7 / 4, length * 2 / 3][special];
                if value == 0 || value > 12 {
                    notes.push((0.0, length));
                    continue;
                }
                let above = value as f32 - 10.0 + 12.0 * sound.scale as f32;
                // a 3310 leaves 12 ms between notes at any tempo (6.39, measured)
                let sounds = [length - 12.min(length / 2), length, length / 2][sound.style];
                notes.push((440.0 * (above / 12.0).exp2(), sounds));
                if sounds < length {
                    notes.push((0.0, length - sounds));
                }
            }
            2 => sound.scale = bits.take(2)?,
            3 => sound.style = bits.take(2)?.min(2),
            4 => sound.tempo = TEMPOS[bits.take(5)?],
            5 => drop(bits.take(4)?), // the volume
            _ => return None,
        }
    }
    Some(())
}

/// The tune in the data behind the header. Of a damaged one, the part that can be read.
pub fn tune(data: &[u8]) -> Option<Tune> {
    let [commands, rest @ ..] = data else { return None };
    let mut bits = Bits { data: rest, at: 0 };
    let mut wide = false;
    for _ in 0..(*commands).min(8) {
        // each begins with a new octet
        bits.at = bits.at.next_multiple_of(8);
        match bits.take(7)? {
            0x25 => {} // "ringing tone programming"
            0x22 => wide = true,
            0x1D => {
                // only the kind "basic song"
                if bits.take(3)? != 1 {
                    return None;
                }
                let length = bits.take(4)?;
                let letters: Option<Vec<u16>> = (0..length).map(|_| bits.take(if wide { 16 } else { 8 }).map(|c| c as u16)).collect();
                let name = char::decode_utf16(letters?).map(|c| c.unwrap_or('?')).filter(|c| !c.is_control()).collect();
                let mut tune = Tune { name, notes: vec![], text: String::new() };
                let _ = song(&mut bits, &mut tune);
                // the name ends with the first colon
                // and Gammu loses the last note without a new line
                tune.text = format!("{}:{}\n", tune.name.replace(':', " "), tune.text);
                return Some(tune);
            }
            _ => return None,
        }
    }
    None
}

fn song(bits: &mut Bits, tune: &mut Tune) -> Option<()> {
    let mut sound = Sound { scale: 1, tempo: 63, style: 0 };
    let mut known: [Option<(usize, usize)>; 4] = [None; 4];
    for _ in 0..bits.take(8)? {
        if bits.take(3)? != 0 {
            return None;
        }
        let (number, repeats, length) = (bits.take(2)?, bits.take(4)?, bits.take(8)?);
        // 15 is "for ever"
        let times = if repeats == 15 { 2 } else { repeats + 1 };
        // without a length, it is one that was there before
        let (at, length) = if length == 0 { known[number]? } else { (bits.at, length) };
        known[number] = Some((at, length));
        let mut end = bits.at;
        for _ in 0..times {
            if tune.notes.len() > NOTES {
                return None;
            }
            let mut again = Bits { data: bits.data, at };
            pattern(&mut again, length, &mut sound, tune)?;
            end = end.max(again.at);
        }
        bits.at = end;
    }
    Some(())
}

/// Bits that are written one after the other.
#[derive(Default)]
struct Out {
    data: Vec<u8>,
    at: usize,
}

impl Out {
    fn put(&mut self, count: usize, value: usize) {
        for i in (0..count).rev() {
            if self.at % 8 == 0 {
                self.data.push(0);
            }
            *self.data.last_mut().expect("just made") |= ((value >> i & 1) as u8) << (7 - self.at % 8);
            self.at += 1;
        }
    }
}

/// A tune in the text form RTTTL, `name:d=4,o=5,b=63:8a,c#6.,p`, as data for a phone.
pub fn tune_from_text(text: &str) -> Option<Vec<u8>> {
    let mut parts = text.split(':');
    let (name, defaults, notes) = (parts.next()?.trim(), parts.next()?, parts.next()?);
    let (mut length, mut octave, mut tempo) = (4, 6, 63);
    for item in defaults.split(',').map(str::trim).filter(|d| !d.is_empty()) {
        let (key, value) = item.split_once('=')?;
        let value: u16 = value.trim().parse().ok()?;
        match key.trim() {
            "d" => length = value,
            "o" => octave = value,
            "b" => tempo = value,
            _ => {}
        }
    }
    let mut out = Out::default();
    let mut count = 1;
    // the tempo that is nearest
    let nearest = (0..32).min_by_key(|&i| TEMPOS[i].abs_diff(tempo))?;
    out.put(3, 4);
    out.put(5, nearest);
    let mut scale = None;
    for note in notes.split(',').map(|n| n.trim().to_ascii_lowercase()).filter(|n| !n.is_empty()) {
        let digits = note.bytes().take_while(u8::is_ascii_digit).count();
        let (own, rest) = note.split_at(digits);
        let own: u16 = if own.is_empty() { length } else { own.parse().ok()? };
        let value = match rest.as_bytes() {
            [b'p', ..] => 0,
            [letter @ b'a'..=b'h', next @ ..] => [10, 12, 1, 3, 5, 6, 8, 12][usize::from(letter - b'a')] + usize::from(next.first() == Some(&b'#')),
            _ => return None,
        };
        // the names begin with C: B sharp is the next C, which nobody writes
        let value = value.min(12);
        let own_octave = rest.bytes().find(u8::is_ascii_digit).map_or(octave, |d| (d - b'0').into());
        // the octave with 440 Hz is number 4 in RTTTL
        let wanted = usize::from(own_octave.clamp(4, 7) - 4);
        if value != 0 && scale != Some(wanted) {
            out.put(3, 2);
            out.put(2, wanted);
            scale = Some(wanted);
            count += 1;
        }
        out.put(3, 1);
        out.put(4, value);
        out.put(3, usize::from(own.clamp(1, 32).ilog2() as u8));
        out.put(2, usize::from(rest.contains('.')));
        count += 1;
    }
    if count > 255 {
        return None;
    }
    let name: Vec<u8> = name.bytes().filter(|c| (0x20..0x7F).contains(c)).take(15).collect();
    let mut all = Out { data: vec![2, 0x4A], at: 0 };
    all.put(7, 0x1D);
    all.put(3, 1);
    all.put(4, name.len());
    name.iter().for_each(|&c| all.put(8, c.into()));
    all.put(8, 1);
    all.put(3, 0); // a pattern, the first, once
    all.put(2, 0);
    all.put(4, 0);
    all.put(8, count);
    (0..out.at).for_each(|i| all.put(1, usize::from(out.data[i / 8] >> (7 - i % 8) & 1)));
    all.data.push(0);
    Some(all.data)
}

/// The picture message in the data behind the header.
pub fn picture(data: &[u8]) -> Option<Picture> {
    let mut rest = data.strip_prefix(b"0")?;
    let (mut found, mut text) = (None, String::new());
    while let [kind, high, low, more @ ..] = rest {
        let (item, after) = more.split_at_checked(u16::from_be_bytes([*high, *low]).into())?;
        rest = after;
        match kind {
            0 => text = item.iter().map(|&c| char::from(c)).collect(),
            1 => {
                let units = item.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]]));
                text = char::decode_utf16(units).map(|c| c.unwrap_or('?')).collect();
            }
            2 => {
                let [0, width, height, 1, dots @ ..] = item else { return None };
                let size = usize::from(width.div_ceil(8)) * usize::from(*height);
                if *width == 0 || *height == 0 || *width > SIDE || *height > SIDE {
                    return None;
                }
                found = Some((*width, *height, dots.get(..size)?.to_vec()));
            }
            _ => {}
        }
    }
    let (width, height, dots) = found?;
    Some(Picture { width, height, dots, text })
}

impl Picture {
    /// As data for a phone. `None` if its size does not fit its dots.
    pub fn encode(&self) -> Option<Vec<u8>> {
        if self.dots.len() != usize::from(self.width.div_ceil(8)) * usize::from(self.height) || self.width > SIDE || self.height > SIDE {
            return None;
        }
        let item = |kind: u8, data: &[u8]| [&[kind][..], &(data.len() as u16).to_be_bytes(), data].concat();
        let latin: Option<Vec<u8>> = self.text.chars().map(|c| u8::try_from(c).ok()).collect();
        let text = match latin {
            Some(latin) => item(0, &latin),
            None => item(1, &self.text.encode_utf16().flat_map(u16::to_be_bytes).collect::<Vec<_>>()),
        };
        Some([vec![b'0'], text, item(2, &[&[0, self.width, self.height, 1], &self.dots[..]].concat())].concat())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Composed on a Nokia 3310 with firmware 6.39, and sent by it.
    const TWINKLE: [u8; 41] = [
        0x02, 0x4A, 0x3A, 0x45, 0x04, 0x04, 0x00, 0x23, 0x1A, 0xCA, 0xE9, 0x22, 0x84, 0x91, 0x42, 0x4C, 0x21, 0x26, 0x10, 0x93, 0x48, 0x49, 0xA4,
        0x24, 0xC2, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x79, 0x00, 0xD8, 0x00, 0x00, 0x00, 0x00, 0x01,
    ];

    #[test]
    fn a_tune_of_a_real_phone() {
        let tune = tune(&TWINKLE).unwrap();
        assert_eq!(tune.name, "A");
        let heard: Vec<i32> = tune.notes.iter().filter(|n| n.0 > 0.0).map(|n| (12.0 * (n.0 / 440.0).log2()).round() as i32).collect();
        let first = heard[0];
        // c c g g a a g
        assert_eq!(heard.iter().map(|n| n - first).take(7).collect::<Vec<_>>(), [0, 0, 7, 7, 9, 9, 7]);
        assert_eq!(tune.text, "A:d=4,o=5,b=112:4c,4c,4g,4g,4a,4a,4g\n");
        for end in 0..TWINKLE.len() {
            let _ = super::tune(&TWINKLE[..end]);
        }
    }

    #[test]
    fn a_tune_from_text() {
        let data = tune_from_text("Scale:d=8,o=5,b=120:c,d#,4e.,p,a6,16b4").unwrap();
        let tune = tune(&data).unwrap();
        assert_eq!(tune.name, "Scale");
        let notes: Vec<_> = tune.notes.iter().filter(|n| n.0 > 0.0).map(|n| n.0.round() as u32).collect();
        assert_eq!(notes, [523, 622, 659, 1760, 494]);
        // 125 beats a minute are the nearest; a quarter with a dot is as long as three eighths
        let total: u32 = tune.notes.iter().map(|n| n.1).sum();
        assert_eq!(total, 240 * 2 + 720 + 240 * 2 + 120);
        // and back
        assert_eq!(tune.text, "Scale:d=4,o=5,b=125:8c,8d#,4e.,8p,8a6,16b4\n");
        assert_eq!(tune_from_text(&tune.text).unwrap(), data);
        for wrong in ["", "x", "x:d=4", "x:d=a:c", "x:d=4:z", &format!("x:d=4:{}", "c,".repeat(300))] {
            assert_eq!(tune_from_text(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn pictures_and_nonsense() {
        let picture = Picture { width: 9, height: 2, dots: vec![0xFF, 0x80, 0x01, 0], text: "Hi é".into() };
        assert_eq!(super::picture(&picture.encode().unwrap()), Some(picture.clone()));
        let other = Picture { text: "日本".into(), ..picture.clone() };
        assert_eq!(super::picture(&other.encode().unwrap()), Some(other));
        assert_eq!(Picture { width: 17, ..picture }.encode(), None);
        let mut seed = 1u32;
        let mut random = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 24) as u8
        };
        for i in 0..50_000 {
            let mut data: Vec<u8> = (0..random()).map(|_| random()).collect();
            if i % 2 == 0 && data.len() > 8 {
                data[..6].copy_from_slice(&TWINKLE[..6]);
                data[6..8].copy_from_slice(&[0x7F, 0xE0]);
            }
            assert!(super::tune(&data).is_none_or(|t| t.notes.len() < 2 * NOTES));
            let _ = super::picture(&data);
        }
    }
}
