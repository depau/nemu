//! The display and its chip, a PCD8544 \[H, data sheet\]: columns, and in each a byte with
//! 8 pixels, the lowest bit on top. The 3410's OM6206 answers to the same commands and keeps
//! a bigger one \[M, MAME\], so the size comes from the model.

use crate::Board;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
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

impl Lcd {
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
            // the chip keeps nine banks of rows; smaller ones drop the rest
            0x40..=0x7F => self.bank = usize::from(byte & 0x0F).min(self.banks - 1),
            0x80.. => self.x = usize::from(byte & 0x7F).min(self.width - 1),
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

/// The picture as text, two rows of pixels in a line.
impl std::fmt::Display for Lcd {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        for y in (0..self.height).step_by(2) {
            let line: String = (0..self.width)
                .map(|x| match (y + 1 < self.height, self.dark(x, y), self.dark(x, y + 1)) {
                    (_, false, false) | (false, _, _) => ' ',
                    (_, true, false) => '▀',
                    (_, false, true) => '▄',
                    (_, true, true) => '█',
                })
                .collect();
            writeln!(f, "{}", line.trim_end())?;
        }
        Ok(())
    }
}
