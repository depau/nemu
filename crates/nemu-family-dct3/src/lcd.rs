//! The display and its chip, a PCD8544 \[H, data sheet\]: 84 columns, and in each 6 bytes with
//! 8 pixels, the lowest bit on top.

pub const WIDTH: usize = 84;
pub const HEIGHT: usize = 48;
const BANKS: usize = HEIGHT / 8;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Lcd {
    #[serde(with = "nemu_core::serde_array")]
    memory: [u8; WIDTH * BANKS],
    x: usize,
    bank: usize,
    /// The last "function set": extended commands, going down first, switched off.
    function: u8,
    /// Bits D and E of the "display control".
    control: u8,
    /// Bytes of picture that it got, to see that it changed.
    pub received: u64,
}

impl Default for Lcd {
    fn default() -> Self {
        Lcd { memory: [0; WIDTH * BANKS], x: 0, bank: 0, function: 4, control: 0, received: 0 }
    }
}

impl Lcd {
    pub(crate) fn data(&mut self, byte: u8) {
        self.memory[self.bank * WIDTH + self.x] = byte;
        self.received += 1;
        let step = |at: &mut usize, count| {
            *at = (*at + 1) % count;
            *at == 0
        };
        if self.function & 2 != 0 {
            if step(&mut self.bank, BANKS) {
                step(&mut self.x, WIDTH);
            }
        } else if step(&mut self.x, WIDTH) {
            step(&mut self.bank, BANKS);
        }
    }

    pub(crate) fn command(&mut self, byte: u8) {
        match byte {
            0x20..=0x27 => self.function = byte & 7,
            // contrast, bias and temperature change nothing here
            _ if self.function & 1 != 0 => {}
            0x08..=0x0F => self.control = byte & 5,
            0x40..=0x47 => self.bank = usize::from(byte & 7) % BANKS,
            0x80.. => self.x = usize::from(byte & 0x7F) % WIDTH,
            _ => {}
        }
    }

    /// Is this pixel dark?
    pub fn dark(&self, x: usize, y: usize) -> bool {
        let set = self.memory[y / 8 * WIDTH + x] >> (y % 8) & 1 != 0;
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

/// The picture as text, two rows of pixels in a line.
impl std::fmt::Display for Lcd {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        for y in (0..HEIGHT).step_by(2) {
            let line: String = (0..WIDTH)
                .map(|x| match (self.dark(x, y), self.dark(x, y + 1)) {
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
