//! The display and its chip, a PCD8544 \[H, data sheet\]: columns, and in each a byte with
//! 8 pixels, the lowest bit on top. The 3410's OM6206 answers to the same commands and keeps
//! a bigger one \[M, MAME\], so the size comes from the model.

use crate::Board;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename = "SizedLcd")]
pub struct Lcd {
    memory: Vec<u8>,
    x: usize,
    bank: usize,
    width: usize,
    height: usize,
    banks: usize,
    /// The last "function set": extended commands, going down first, switched off.
    function: u8,
    /// Bits D and E of the "display control".
    control: u8,
    /// Bytes of picture that it got, to see that it changed.
    pub received: u64,
}

/// The released 3310 representation stays exactly as it was. Larger controllers have their
/// own display-part version; this does not change any enclosing part or old file.
pub(crate) mod saved {
    use serde::{Deserialize, Serialize, de::{Error, MapAccess, SeqAccess, Visitor}, ser::SerializeStruct};

    #[derive(Serialize, Deserialize)]
    #[serde(rename = "Lcd")]
    struct Legacy {
        #[serde(with = "nemu_core::serde_array")]
        memory: [u8; 504],
        x: usize,
        bank: usize,
        function: u8,
        control: u8,
        received: u64,
    }

    impl From<Legacy> for super::Lcd {
        fn from(old: Legacy) -> Self {
            Self { memory: old.memory.to_vec(), x: old.x, bank: old.bank, width: 84,
                height: 48, banks: 6, function: old.function, control: old.control, received: old.received }
        }
    }

    pub fn serialize<S: serde::Serializer>(lcd: &super::Lcd, serializer: S) -> Result<S::Ok, S::Error> {
        let legacy = (lcd.width, lcd.height) == (84, 48);
        let mut part = serializer.serialize_struct("DisplayPart", 2)?;
        part.serialize_field("version", &if legacy { 1u32 } else { 2 })?;
        if legacy {
            part.serialize_field("data", &Legacy { memory: lcd.memory[..].try_into().unwrap(),
                x: lcd.x, bank: lcd.bank, function: lcd.function, control: lcd.control, received: lcd.received })?;
        } else {
            part.serialize_field("data", lcd)?;
        }
        part.end()
    }

    fn check<E: Error>(version: u32) -> Result<(), E> {
        match version {
            1 | 2 => Ok(()),
            0 => Err(E::custom("unreadable old snapshot part: DisplayPart")),
            _ => Err(E::custom("newer snapshot part: DisplayPart")),
        }
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<super::Lcd, D::Error> {
        struct Part;
        impl<'de> Visitor<'de> for Part {
            type Value = super::Lcd;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("DisplayPart with version before data")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let version = seq.next_element()?.ok_or_else(|| Error::missing_field("version"))?;
                check::<A::Error>(version)?;
                if version == 1 {
                    seq.next_element::<Legacy>()?.map(Into::into).ok_or_else(|| Error::missing_field("data"))
                } else {
                    seq.next_element()?.ok_or_else(|| Error::missing_field("data"))
                }
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let (mut version, mut data) = (None, None);
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "version" if version.is_none() => {
                            let value = map.next_value()?;
                            check::<A::Error>(value)?;
                            version = Some(value);
                        }
                        "data" if version.is_some() && data.is_none() => {
                            data = Some(if version == Some(1) { map.next_value::<Legacy>()?.into() } else { map.next_value()? });
                        }
                        "version" | "data" => return Err(Error::custom("Duplicate field or part data before version.")),
                        _ => { let _ = map.next_value::<serde::de::IgnoredAny>()?; }
                    }
                }
                data.ok_or_else(|| Error::missing_field("data"))
            }
        }
        let lcd = deserializer.deserialize_struct("DisplayPart", &["version", "data"], Part)?;
        if !(1..=1024).contains(&lcd.width) || !(8..=1024).contains(&lcd.height)
            || lcd.banks != lcd.height.div_ceil(8) || lcd.memory.len() != lcd.width * lcd.banks
            || lcd.x >= lcd.width || lcd.bank >= lcd.banks
        {
            return Err(Error::custom("The snapshot has a damaged display."));
        }
        Ok(lcd)
    }
}

impl Lcd {
    pub(crate) fn dimensions(&self) -> [usize; 2] {
        [self.width, self.height]
    }

    /// As big as the model's display; the last rows may sit in a part byte, so round the banks up.
    pub fn new(board: &Board) -> Self {
        let width = board.lcd_width as usize;
        let height = board.lcd_height as usize;
        let banks = (height + 7) / 8;
        Lcd { memory: vec![0; width * banks], x: 0, bank: 0, width, height, banks, function: 4, control: 0, received: 0 }
    }

    pub(crate) fn data(&mut self, byte: u8) {
        self.memory[self.bank * self.width + self.x] = byte;
        self.received += 1;
        let step = |at: &mut usize, count| {
            *at = (*at + 1) % count;
            *at == 0
        };
        if self.function & 2 != 0 {
            if step(&mut self.bank, self.banks) {
                step(&mut self.x, self.width);
            }
        } else if step(&mut self.x, self.width) {
            step(&mut self.bank, self.banks);
        }
    }

    pub(crate) fn command(&mut self, byte: u8) {
        match byte {
            0x20..=0x27 => self.function = byte & 7,
            // contrast, bias and temperature change nothing here
            _ if self.function & 1 != 0 => {}
            0x08..=0x0F => self.control = byte & 5,
            0x40..=0x47 if self.banks == 6 => self.bank = usize::from(byte & 7) % self.banks,
            // The larger chip keeps nine banks, the last with only one visible row.
            0x40..=0x7F if self.banks > 6 => self.bank = usize::from(byte & 0x0F).min(self.banks - 1),
            0x80.. => self.x = usize::from(byte & 0x7F) % self.width,
            _ => {}
        }
    }

    /// Is this pixel dark?
    pub fn dark(&self, x: usize, y: usize) -> bool {
        let set = self.memory[y / 8 * self.width + x] >> (y % 8) & 1 != 0;
        self.function & 4 == 0
            && match self.control {
                0 => false,
                1 => true,
                4 => set,
                _ => !set,
            }
    }

    /// The three notes in the top left corner of the composer. Row `y`, bit `x`.
    const NOTES: [u32; 7] = [0xC210, 0x14210, 0x4210, 0x739C, 0x7BD2, 0x318C, 0];

    /// Does the 3310's composer edit a tune? Only then it shows its three notes, the same in every version and
    /// language that was tried, changed firmware included.
    pub fn composer(&self) -> bool {
        (0..7).all(|y| (0..17).all(|x| self.dark(x, y) == (Self::NOTES[y] >> x & 1 != 0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Serialize, serde::Deserialize)]
    struct Display(#[serde(with = "saved")] Lcd);

    #[test]
    fn both_saved_displays_preserve_pixels_and_cursor() {
        for board in [Board::nhm5(), Board::nhm2()] {
            let mut lcd = Lcd::new(&board);
            lcd.command(0x20);
            lcd.command(0x0C);
            lcd.command(0x40 + lcd.banks as u8 - 1);
            lcd.command(0x80 + lcd.width as u8 - 1);
            lcd.data(1 << ((lcd.height - 1) % 8));
            let last = (lcd.width - 1, lcd.height - 1);
            assert!(lcd.dark(last.0, last.1));
            // An odd final row is rendered, without reading the nonexistent next row.
            assert!(lcd.to_string().lines().last().unwrap().ends_with(if lcd.height % 2 == 1 { '▀' } else { '▄' }));
            let saved = serde_json::to_string(&Display(lcd.clone())).unwrap();
            let value: serde_json::Value = serde_json::from_str(&saved).unwrap();
            assert_eq!(value["version"], if board.display() == [84, 48] { 1 } else { 2 });
            let mut restored: Display = serde_json::from_str(&saved).unwrap();
            assert_eq!(restored.0, lcd);
            lcd.data(0x81);
            restored.0.data(0x81);
            assert_eq!(restored.0, lcd, "the cursor wraps at the saved geometry");
            if board.display() == [96, 65] {
                let mut broken = value;
                broken["data"]["memory"] = serde_json::json!([]);
                let broken = format!(r#"{{"version":2,"data":{}}}"#, broken["data"]);
                let error = serde_json::from_str::<Display>(&broken).err().unwrap();
                assert!(error.to_string().contains("damaged display"));
            }
        }
    }
}

/// The picture as text, two rows of pixels in a line.
impl std::fmt::Display for Lcd {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        for y in (0..self.height).step_by(2) {
            let line: String = (0..self.width)
                .map(|x| match (self.dark(x, y), y + 1 < self.height && self.dark(x, y + 1)) {
                    (false, false) => ' ',
                    (true, false) => '▀',
                    (false, true) => '▄',
                    (true, true) => '█',
                })
                .collect();
            writeln!(f, "{}", line.trim_end())?;
        }
        Ok(())
    }
}
