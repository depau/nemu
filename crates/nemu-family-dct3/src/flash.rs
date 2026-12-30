//! The flash chip, a NOR flash with Intel's command set. Commands are halfwords and count for
//! the whole chip.
//!
//! Not modelled: how long it takes, locked blocks, and the table that says what it can do.

use std::ops::Range;

/// Status: ready, no error.
const READY: u8 = 0x80;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
enum Reads {
    Array,
    Status,
    Id,
}

/// What the next write is.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
enum Next {
    Command,
    Word,
    /// This many words to program, 16 bits each.
    Words(u8),
    Erase,
    Lock,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Flash {
    /// Little-endian words, see the crate.
    #[serde(skip)]
    pub(crate) array: Vec<u8>,
    ids: [u16; 2],
    /// Number and size of the blocks, from the start of the chip.
    blocks: Vec<(u32, u32)>,
    reads: Reads,
    next: Next,
    /// An erase that nobody has seen running yet.
    erasing: bool,
    /// How often the array changed.
    pub(crate) changes: u64,
}

#[cfg(feature = "snapshot-schema")]
pub(crate) fn snapshot_schema(tracer: &mut serde_reflection::Tracer) {
    tracer.trace_simple_type::<Reads>().unwrap();
    tracer.trace_simple_type::<Next>().unwrap();
}

impl Flash {
    pub(crate) fn new(array: Vec<u8>, ids: [u16; 2], blocks: Vec<(u32, u32)>) -> Self {
        Flash { array, ids, blocks, reads: Reads::Array, next: Next::Command, erasing: false, changes: 0 }
    }

    pub(crate) fn reads_array(&self) -> bool {
        self.reads == Reads::Array
    }

    /// Offsets are those of the array: the halfword that the guest sees at `a` is at `a ^ 2`.
    pub(crate) fn read16(&mut self, offset: usize) -> u16 {
        match self.reads {
            Reads::Array => u16::from_le_bytes(self.array[offset..offset + 2].try_into().unwrap()),
            // ponytail: an erase is seen running once, then it is over; give it a duration when
            // the firmware starts to do something meanwhile
            Reads::Status if std::mem::take(&mut self.erasing) => 0,
            Reads::Status => READY.into(),
            // the halfwords after these two say which blocks are locked
            Reads::Id => self.ids.get((offset ^ 2) >> 1 & 0x7F).copied().unwrap_or(0),
        }
    }

    /// One write cycle. Returns the part of the array it changed, or `None` if the command is
    /// not modelled.
    pub(crate) fn write16(&mut self, offset: usize, value: u16) -> Option<Range<usize>> {
        let mut changed = 0..0;
        self.reads = Reads::Status;
        // the chip looks only at the low byte of a command
        let command = value & 0xFF;
        self.next = match (self.next, command) {
            // 0xF0 is for chips of AMD. Nokia's firmware writes it after 0xFF, to be sure.
            (Next::Command, 0xFF | 0xF0) => {
                self.reads = Reads::Array;
                Next::Command
            }
            (Next::Command, 0x90) => {
                self.reads = Reads::Id;
                Next::Command
            }
            (Next::Command, 0x70 | 0x50) => Next::Command,
            // Suspend: it is finished. And what goes on is nothing.
            (Next::Command, 0xB0 | 0xD0) => {
                self.erasing = false;
                Next::Command
            }
            (Next::Command, 0x10 | 0x40) => Next::Word,
            (Next::Command, 0x30) => Next::Words(2),
            (Next::Command, 0x20) => Next::Erase,
            (Next::Command, 0x60) => Next::Lock,
            (Next::Lock, 0x01 | 0x2F | 0xD0) => Next::Command,
            (Next::Erase, 0xD0) => {
                changed = self.block(offset);
                self.array[changed.clone()].fill(0xFF);
                self.erasing = true;
                Next::Command
            }
            (Next::Word | Next::Words(_), _) => {
                changed = offset..offset + 2;
                for (byte, v) in self.array[changed.clone()].iter_mut().zip(value.to_le_bytes()) {
                    *byte &= v;
                }
                match self.next {
                    Next::Words(n) if n > 1 => Next::Words(n - 1),
                    _ => Next::Command,
                }
            }
            // the table of what it can do, and the memory for a serial number
            (Next::Command, 0x98 | 0xC0) => return None,
            // No command. RetroHack writes over its own program by mistake, and gets away with it.
            _ => {
                self.reads = Reads::Array;
                Next::Command
            }
        };
        self.changes += u64::from(!changed.is_empty());
        Some(changed)
    }

    /// The erase block with this offset.
    fn block(&self, offset: usize) -> Range<usize> {
        let mut start = 0;
        for &(count, size) in &self.blocks {
            let (count, size) = (count as usize, size as usize);
            if offset < start + count * size {
                let start = start + (offset - start) / size * size;
                return start..start + size;
            }
            start += count * size;
        }
        unreachable!("the blocks cover the chip");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_erases_and_tells_its_id() {
        let mut f = Flash::new(vec![0xFF; 0x20_0000], [0x20, 0x90], vec![(31, 0x1_0000), (8, 0x2000)]);
        let write = |f: &mut Flash, cycles: &[(usize, u16)]| {
            cycles.iter().map(|&(offset, value)| f.write16(offset, value).unwrap()).last().unwrap()
        };
        write(&mut f, &[(2, 0x90)]);
        assert_eq!([f.read16(2), f.read16(0)], [0x20, 0x90]);
        // programming only clears bits, and data is not a command
        assert_eq!(write(&mut f, &[(0x1F_2000, 0x40), (0x1F_2000, 0x20FF), (0x1F_2000, 0x40), (0x1F_2000, 0xFF0F)]), 0x1F_2000..0x1F_2002);
        assert_eq!(f.read16(0), 0x80);
        write(&mut f, &[(0x1F_4000, 0x30), (0x1F_4000, 1), (0x1F_4002, 2), (0, 0xFF)]);
        assert_eq!([0x1F_2000, 0x1F_4000, 0x1F_4002].map(|o| f.read16(o)), [0x200F, 1, 2]);
        assert_eq!(write(&mut f, &[(0x1F_2010, 0x20), (0x1F_3FFE, 0xD0)]), 0x1F_2000..0x1F_4000);
        assert_eq!([f.read16(0), f.read16(0)], [0, 0x80]);
        assert_eq!(write(&mut f, &[(0x1E_0004, 0x20), (0x1E_0004, 0xD0)]), 0x1E_0000..0x1F_0000);
        write(&mut f, &[(0, 0xFF)]);
        assert_eq!([0x1F_2000, 0x1F_4000].map(|o| f.read16(o)), [0xFFFF, 1]);
        assert_eq!(f.write16(0, 0x98), None);
        // a stray write does nothing
        write(&mut f, &[(0x1F_4000, 0x1234)]);
        assert_eq!(f.read16(0x1F_4000), 1);
    }
}
