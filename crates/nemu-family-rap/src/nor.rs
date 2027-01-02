//! NOR flash chip: the array and one of the two command sets the firmware's
//! drivers talk, named by the profile ("intel" or "amd").
//!
//! **Intel**, the commands of the driver for the 0x8982 in mcusw 09.98 (RAM
//! code at 0xFE001234..0xFE0014A3, picked at 0xF01993C0 by the chip IDs in the
//! boot info) \[M\]:
//!
//! | Write | Meaning |
//! |---|---|
//! | 0xFF | read array |
//! | 0x70 | read status |
//! | 0x50 | clear status |
//! | 0x60, then 0x01 or 0xD0 | lock or unlock the block |
//! | 0x20, 0xD0 | erase the block |
//! | 0x40, data | program a halfword |
//! | 0xE8, n - 1, n halfwords, 0xD0 | program from the buffer |
//! | 0xB0 | suspend the erase |
//!
//! **AMD**, the Samsung muxed NOR driver that rm146's mcusw 07.20 copies to
//! 0xFE000000 \[H, dump of the driver\]. It talks a hybrid grammar: its erase,
//! word program and status polling are Intel writes, but the reset, the
//! unlock and the autoselect are AMD's:
//!
//! | Write | Meaning |
//! |---|---|
//! | 0xF0 | reset: read array (its first command, 0xFE000C00) |
//! | 0xAA at +0xAAA, 0x55 at +0x554 | unlock: the next write is the command |
//! | after unlock, 0x90 | autoselect: reads answer with the ids |
//! | after unlock, 0xA0 at the word, then data | program |
//! | after unlock, 0x80, unlock again, 0x30 at the block | erase the block |
//! | 0xB0, then 0x30 | suspend the erase, and go on with it: it is already over (0xFE000554, 0xFE000584) |
//! | 0x60, 0x60 at the block, 0x60 at its 0x84, then 0xF0 | the lock register;
//!   accepted, locks stay unenforced |
//! | after unlock, 0x25 at the buffer, n - 1, n words, 0x29 | program the
//!   buffer, like Intel's 0xE8 with 0xD0 |
//!
//! The Intel grammar that the same driver uses — 0x20/0xD0 erase, 0x40
//! program, 0x70 status, 0x50 clear, 0xB0 suspend, 0xE8 buffer, 0x60 lock —
//! is the same code, so the AMD set answers it too.
//!
//! Only what a driver really sends is modelled, everything else is refused, so
//! that the boot stops there.
//!
//! Both drivers poll status bit 7 (ready), bits 1, 3, 4 and 5 (errors, mask
//! 0x3A) and bit 6 (erase suspended). Errors and suspension are never reported,
//! so the Intel driver never resumes. The Intel driver's block locks are accepted
//! but not enforced. The AMD set has no lock commands in its loader driver.
//!
//! Which set a chip talks is not part of a snapshot: the board names it, and
//! the cycle means what that set says, so the released snapshot shape of both
//! sets stays the one type that it is.

use std::ops::Range;
use std::sync::Arc;

use crate::board::CommandSet;

/// Status register: ready.
const READY: u16 = 0x80;

/// Parts of the array as they were, oldest first.
pub(crate) type Undo = Vec<(usize, Vec<u8>)>;

/// What the next write means. Intel and AMD share the variants, with the
/// command set saying which driver's grammar it is; the fields only ever carry
/// what the set in use produces.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
enum Cycle {
    Command,
    Lock,
    Erase,
    Word,
    Count,
    /// Halfwords still to come, and the ones received (offset, value).
    /// For the AMD set, the erased block, decided but not yet erased.
    Data(usize, Vec<(usize, u16)>),
}

/// The chip; offsets count from its first byte.
pub(crate) struct Nor {
    array: std::sync::Arc<[u8]>,
    /// An erase block has 1 << `shift` bytes.
    shift: u32,
    /// Per block: reads return the status register instead of the array. Real
    /// chips switch whole partitions; their size is unknown here \[I\]. The
    /// firmware runs from the chip while it erases, so it can't be all of it.
    status: Vec<bool>,
    cycle: Cycle,
    /// An erase was started and no status read has seen it yet.
    erasing: bool,
    /// Which driver's grammar `cycle` speaks, from the profile.
    set: CommandSet,
    /// The ids the autoselect answers with, from the profile.
    ids: [u16; 2],
}

/// Command state only. The array is held separately as shared immutable base and blocks.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename = "NorState")]
pub(crate) struct State {
    shift: u32,
    status: Vec<bool>,
    cycle: Cycle,
    erasing: bool,
}

/// Every variant of every saved type, traced for the schema of the whole phone.
#[cfg(feature = "snapshot-schema")]
pub(crate) fn snapshot_schema(tracer: &mut serde_reflection::Tracer) {
    tracer.trace_simple_type::<Cycle>().unwrap();
    tracer.trace_simple_type::<State>().unwrap();
}

impl Nor {
    pub(crate) fn snapshot(&self) -> State {
        let Self { array: _, shift, status, cycle, erasing, .. } = self;
        State { shift: *shift, status: status.clone(), cycle: cycle.clone(), erasing: *erasing }
    }

    pub(crate) fn restore(array: std::sync::Arc<[u8]>, state: &State, set: CommandSet, ids: [u16; 2]) -> Self {
        let State { shift, status, cycle, erasing } = state;
        Self { array, shift: *shift, status: status.clone(), cycle: cycle.clone(), erasing: *erasing, set, ids }
    }

    /// `block` is the size of an erase block, a power of 2. `ids` are the ones
    /// the autoselect of the AMD set answers with: maker, then device.
    pub fn new(array: std::sync::Arc<[u8]>, block: u32, set: CommandSet, ids: [u16; 2]) -> Self {
        let status = vec![false; array.len().div_ceil(block as usize)];
        Nor { array, shift: block.trailing_zeros(), status, cycle: Cycle::Command, erasing: false, set, ids }
    }

    /// What the chip holds.
    pub fn array(&self) -> &std::sync::Arc<[u8]> {
        &self.array
    }

    pub fn block_size(&self) -> usize {
        1 << self.shift
    }

    /// Does the chip answer reads at this offset with the array? If not, with its status.
    pub fn reads_array(&self, offset: usize) -> bool {
        !self.status[offset >> self.shift]
    }

    pub fn read<const N: usize>(&mut self, offset: usize) -> [u8; N] {
        // The Samsung driver's autoselect (0x90): the word the command was
        // written to answers with the maker, the next with the device. It
        // ends with the 0xF0 reset.
        if self.set == CommandSet::Amd && matches!(self.cycle, Cycle::Data(0, ref words) if words.is_empty()) {
            let id = self.ids[usize::from(offset >> 1 & 1)].to_le_bytes();
            return std::array::from_fn(|i| id[(offset + i) & 1]);
        }
        if self.reads_array(offset) {
            return self.array[offset..offset + N].try_into().unwrap();
        }
        // ponytail: an erase takes one status read. The driver (0xFE001410)
        // waits to see the chip busy first, so "always ready" would hang it.
        // Real times were tried and cost too much, see docs/bringup/rm561-boot-log.md, "NOR
        // commands".
        let status = if std::mem::take(&mut self.erasing) { 0 } else { READY };
        std::array::from_fn(|i| status.to_le_bytes()[(offset + i) & 1])
    }

    /// One write cycle. Returns the part of the array it changed, or `None` if
    /// the command is not modelled. What was there before goes to `undo`.
    pub fn write(&mut self, offset: usize, value: u16, undo: Option<&mut Undo>) -> Option<Range<usize>> {
        let block = offset >> self.shift;
        let mut status = true;
        let mut changed = 0..0;
        self.cycle = match (std::mem::replace(&mut self.cycle, Cycle::Command), value) {
            (Cycle::Command, 0xFF) => {
                status = false;
                Cycle::Command
            }
            (Cycle::Command, 0x50) => {
                status = self.status[block];
                Cycle::Command
            }
            (Cycle::Command, 0x70) => Cycle::Command,
            (Cycle::Command, 0xB0) => {
                self.erasing = false; // it finished before it could be suspended
                Cycle::Command
            }
            // The AMD grammar of the Samsung driver, where its writes differ
            // (0xFE000C00 reset, 0xFE000702 unlock). Its erase, word program,
            // status and lock writes are the Intel ones below.
            (Cycle::Command, 0xF0) if self.set == CommandSet::Amd => {
                status = false;
                Cycle::Command
            }
            // An erase that was suspended for something else goes on (0xFE000584). It is over already.
            (Cycle::Command, 0x30) if self.set == CommandSet::Amd => {
                status = false;
                Cycle::Command
            }
            (Cycle::Command, 0xAA) if self.set == CommandSet::Amd => Cycle::Lock, // unlock, first
            (Cycle::Lock, 0x55) if self.set == CommandSet::Amd => Cycle::Erase, // unlock done
            (Cycle::Erase, 0x90) if self.set == CommandSet::Amd => Cycle::Data(0, Vec::new()), // autoselect
            // The lock-register entry of its entry routine (0xFE000C34): 0x60
            // twice at the block, 0x60 at the block's 0x84, then 0xF0. The
            // locks are not enforced, like the Intel set's.
            (Cycle::Lock, 0x60) if self.set == CommandSet::Amd => Cycle::Lock,
            (Cycle::Lock, 0xF0) if self.set == CommandSet::Amd => {
                status = false;
                Cycle::Command
            }
            (Cycle::Erase, 0xA0) if self.set == CommandSet::Amd => Cycle::Word, // program word
            // its write buffer (0xFE00015A): unlock, 0x25 at the buffer, the
            // count less one, that many words, 0x29 as the confirm
            (Cycle::Erase, 0x25) if self.set == CommandSet::Amd => Cycle::Count,
            // The confirm ends the programming and the chip answers with the
            // array again, like AMD's do: its DQ poll (0xFE0004E) reads the
            // programmed address until the word matches and then resets.
            (Cycle::Data(0, ref words), 0x29) if self.set == CommandSet::Amd => {
                changed = self.program(words, undo);
                status = false;
                Cycle::Command
            }
            (Cycle::Erase, 0x80) if self.set == CommandSet::Amd => Cycle::Count, // erase armed
            (Cycle::Count, 0xAA) if self.set == CommandSet::Amd => Cycle::Lock, // unlock repeats
            (Cycle::Erase, 0x30) if self.set == CommandSet::Amd => {
                changed = self.erase_block(offset);
                self.keep(&changed, undo);
                Arc::make_mut(&mut self.array)[changed.clone()].fill(0xFF);
                self.erasing = true;
                Cycle::Command
            }
            (Cycle::Data(0, ref words), 0xF0) if self.set == CommandSet::Amd && words.is_empty() => {
                status = false; // the autoselect ends with the reset
                Cycle::Command
            }
            (Cycle::Command, 0x60) => Cycle::Lock,
            (Cycle::Command, 0x20) => Cycle::Erase,
            (Cycle::Command, 0x40) => Cycle::Word,
            (Cycle::Command, 0xE8) => Cycle::Count,
            (Cycle::Lock, 0x01 | 0xD0) => Cycle::Command,
            (Cycle::Erase, 0xD0) => {
                changed = self.erase_block(offset);
                self.keep(&changed, undo);
                Arc::make_mut(&mut self.array)[changed.clone()].fill(0xFF);
                self.erasing = true;
                Cycle::Command
            }
            (Cycle::Word, _) if self.set == CommandSet::Amd => {
                changed = self.program(&[(offset, value)], undo);
                status = false; // AMD returns to the array when it is done
                Cycle::Command
            }
            (Cycle::Word, _) => {
                changed = self.program(&[(offset, value)], undo);
                Cycle::Command
            }
            (Cycle::Count, n) => Cycle::Data(usize::from(n) + 1, Vec::new()),
            (Cycle::Data(0, words), 0xD0) => {
                changed = self.program(&words, undo);
                Cycle::Command
            }
            (Cycle::Data(left @ 1.., mut words), _) => {
                words.push((offset, value));
                Cycle::Data(left - 1, words)
            }
            _ => return None,
        };
        self.status[block] = status;
        Some(changed)
    }

    /// The block with this offset. The last one of a chip with AMD's commands is eight small ones: the 5300's 07.20
    /// counts so for the chip 0x22FE (0xF08A251C) \[M\].
    fn erase_block(&self, offset: usize) -> Range<usize> {
        let boot = self.set == CommandSet::Amd && offset >> self.shift == self.status.len() - 1;
        let shift = self.shift - if boot { 3 } else { 0 };
        offset >> shift << shift..((offset >> shift) + 1) << shift
    }

    fn keep(&self, range: &Range<usize>, undo: Option<&mut Undo>) {
        if let Some(undo) = undo {
            undo.push((range.start, self.array[range.clone()].to_vec()));
        }
    }

    /// Programming only clears bits. Returns the span of the halfwords.
    fn program(&mut self, words: &[(usize, u16)], undo: Option<&mut Undo>) -> Range<usize> {
        let offsets = || words.iter().map(|w| w.0);
        let span = offsets().min().unwrap()..offsets().max().unwrap() + 2;
        self.keep(&span, undo);
        let array = Arc::make_mut(&mut self.array);
        for &(offset, value) in words {
            for (byte, v) in array[offset..offset + 2].iter_mut().zip(value.to_le_bytes()) {
                *byte &= v;
            }
        }
        span
    }
}
