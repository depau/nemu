//! What the DSP answers, without running its program: as much as Nokia's firmware needs to start.
//! It has no radio and no sound: key tones and speech would come from here.
//!
//! The two processors share 4 KB of memory. The layout is from bitplane's documents
//! (dsp_service_transport_contract.md, dsp_shared_memory_transitions.md in nokia-dct3-re) \[M\];
//! offsets count bytes, values are halfwords:
//!
//! | Offset | What |
//! |---|---|
//! | 0x000 to 0x0A3 | packets for the DSP, in a ring |
//! | 0x0A4, 0x0A6 | where the phone writes the next one, and where the DSP reads; in halfwords |
//! | 0x0E0 | a command waits, until the DSP makes it 0 |
//! | 0x0E4 | pieces of work for the DSP. It makes it 0, with IRQ 4 |
//! | 0x0FE, 0x100 | at the start: a block of program lies ready. The DSP makes it 1 |
//! | 0x100 to 0x1C7 | packets from the DSP, in a ring |
//! | 0x1C8, 0x1CA | where the DSP writes the next one, and where the phone reads; from 0x80 on |
//!
//! A packet starts with its length in bytes and its type.

use crate::mad2::CLOCK;

const TO_DSP: u32 = 0x0A4;
const TO_DSP_READ: u32 = 0x0A6;
const BUSY: u32 = 0x0E0;
const WORK: u32 = 0x0E4;
const FROM_DSP: u32 = 0x1C8;
/// Halfwords in the rings; the second starts at halfword 0x80.
const TO_DSP_SIZE: u16 = 0x52;
const FROM_DSP_SIZE: u16 = 0x64;
const FROM_DSP_START: u16 = 0x80;

/// The time that the DSP takes for an answer. Not measured.
const DELAY: u64 = CLOCK / 10_000;

/// Interrupts of the phone that the DSP raises.
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub(crate) struct Lines {
    /// FIQ 0: there is a packet.
    pub(crate) packet: bool,
    /// IRQ 4: the work is done.
    pub(crate) done: bool,
}

pub(crate) struct Dsp {
    /// Little-endian words, see the crate.
    pub(crate) memory: Vec<u8>,
    /// When it looks at the memory next.
    due: u64,
}

impl Dsp {
    pub(crate) fn new() -> Self {
        Dsp { memory: vec![0; 0x1000], due: u64::MAX }
    }

    fn word(&self, at: u32) -> u16 {
        let at = at as usize ^ 2;
        u16::from_le_bytes([self.memory[at], self.memory[at + 1]])
    }

    fn set(&mut self, at: u32, value: u16) {
        let at = at as usize ^ 2;
        self.memory[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }

    /// The phone wrote to the halfword at this offset.
    pub(crate) fn written(&mut self, at: u32, now: u64) {
        match at {
            0x0FE | 0x100 if self.word(at) == 0 => {
                self.set(at, 1);
                // its loader is there
                for at in [0, 2, 4] {
                    self.set(at, 1);
                }
            }
            TO_DSP | WORK => self.due = self.due.min(now + DELAY),
            _ => {}
        }
    }

    /// The phone wrote to the interface at 0x30000.
    pub(crate) fn command(&mut self, value: u16) {
        if value & 4 != 0 {
            self.set(BUSY, 0);
        }
    }

    pub(crate) fn poll(&mut self, now: u64) -> Lines {
        let mut lines = Lines::default();
        if now < self.due {
            return lines;
        }
        self.due = u64::MAX;
        if self.word(WORK) != 0 {
            self.set(WORK, 0);
            lines.done = true;
        }
        // the firmware can write anything here
        let end = self.word(TO_DSP) % TO_DSP_SIZE;
        let mut start = self.word(TO_DSP_READ) % TO_DSP_SIZE;
        while start != end {
            let at = |i: u16| u32::from((start + i) % TO_DSP_SIZE) * 2;
            let [length, kind] = self.word(at(0)).to_be_bytes();
            let size = 1 + u16::from(length).div_ceil(2);
            if size > (end + TO_DSP_SIZE - start) % TO_DSP_SIZE {
                start = end;
                break;
            }
            // "Are you there?" All other packets set something up and want no answer.
            if kind == 0x70 && self.word(at(1)) == 0x0D00 {
                self.send(0x74, 0x0D00);
                lines.packet = true;
            }
            start = (start + size) % TO_DSP_SIZE;
        }
        self.set(TO_DSP_READ, start);
        lines
    }

    /// A packet with two bytes.
    fn send(&mut self, kind: u8, body: u16) {
        let mut at = self.word(FROM_DSP);
        for word in [u16::from_be_bytes([2, kind]), body] {
            at = FROM_DSP_START + at.wrapping_sub(FROM_DSP_START) % FROM_DSP_SIZE;
            self.set(u32::from(at) * 2, word);
            at += 1;
        }
        self.set(FROM_DSP, FROM_DSP_START + (at - FROM_DSP_START) % FROM_DSP_SIZE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_across_the_end_of_the_rings() {
        let mut dsp = Dsp::new();
        dsp.set(TO_DSP_READ, 0x50);
        // 3 bytes that want no answer, up to the end of the ring, then the question
        for (at, word) in [(0x50, 0x0105), (0x51, 0xAA00), (0, 0x0270), (1, 0x0D00)] {
            dsp.set(at * 2, word);
        }
        dsp.set(FROM_DSP, 0xE3);
        dsp.set(TO_DSP, 2);
        dsp.written(TO_DSP, 1000);
        assert_eq!(dsp.poll(1000 + DELAY - 1), Lines::default());
        assert_eq!(dsp.poll(1000 + DELAY), Lines { packet: true, done: false });
        assert_eq!([TO_DSP_READ, 0xE3 * 2, 0x80 * 2, FROM_DSP].map(|at| dsp.word(at)), [2, 0x0274, 0x0D00, 0x81]);
    }

    #[test]
    fn survives_nonsense() {
        for (read, write, word) in [(0xFFFF, 0, 0xFFFF), (3, 0xFFFF, 0), (0, 1, 0xFF70), (7, 6, 0x0070)] {
            let mut dsp = Dsp::new();
            dsp.memory.fill(word as u8);
            dsp.set(TO_DSP_READ, read);
            dsp.set(TO_DSP, write);
            dsp.written(TO_DSP, 0);
            dsp.poll(DELAY);
            assert_eq!(dsp.word(TO_DSP_READ), write % TO_DSP_SIZE);
        }
    }
}
