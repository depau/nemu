//! NOR flash chip: the array and the Intel command set.
//!
//! Only the commands of the firmware's driver for the Intel 0x8982 are here
//! (RAM code at 0xFE001234..0xFE0014A3, picked at 0xF01993C0 by the chip IDs in
//! the boot info) \[M\]:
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
//! Anything else is refused, so that the boot stops there.
//!
//! The driver polls status bit 7 (ready), bits 1, 3, 4 and 5 (errors, mask
//! 0x3A) and bit 6 (erase suspended). Errors and suspension are never reported,
//! so the driver never sends the resume command (0xD0). Block locks are accepted
//! but not enforced.

use std::ops::Range;
use std::sync::Arc;

/// Status register: ready.
const READY: u16 = 0x80;

/// Parts of the array as they were, oldest first.
pub(crate) type Undo = Vec<(usize, Vec<u8>)>;

/// What the next write means.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
enum Cycle {
    Command,
    Lock,
    Erase,
    Word,
    Count,
    /// Halfwords still to come, and the ones received (offset, value).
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
        let Self { array: _, shift, status, cycle, erasing } = self;
        State { shift: *shift, status: status.clone(), cycle: cycle.clone(), erasing: *erasing }
    }

    pub(crate) fn restore(array: std::sync::Arc<[u8]>, state: &State) -> Self {
        let State { shift, status, cycle, erasing } = state;
        Self { array, shift: *shift, status: status.clone(), cycle: cycle.clone(), erasing: *erasing }
    }

    /// `block` is the size of an erase block, a power of 2.
    pub fn new(array: std::sync::Arc<[u8]>, block: u32) -> Self {
        let status = vec![false; array.len().div_ceil(block as usize)];
        Nor { array, shift: block.trailing_zeros(), status, cycle: Cycle::Command, erasing: false }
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
            (Cycle::Command, 0x60) => Cycle::Lock,
            (Cycle::Command, 0x20) => Cycle::Erase,
            (Cycle::Command, 0x40) => Cycle::Word,
            (Cycle::Command, 0xE8) => Cycle::Count,
            (Cycle::Lock, 0x01 | 0xD0) => Cycle::Command,
            (Cycle::Erase, 0xD0) => {
                changed = block << self.shift..(block + 1) << self.shift;
                self.keep(&changed, undo);
                Arc::make_mut(&mut self.array)[changed.clone()].fill(0xFF);
                self.erasing = true;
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
