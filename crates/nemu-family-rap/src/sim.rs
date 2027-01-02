//! RAP SIM reader at PA 0x20036000, driven by the ARM (RM-561 09.98).
//!
//! +0x14 is the FIFO threshold minus one, for the next bytes that are read; after them it is 16 again. The driver takes
//! a long answer in parts of 16 and writes the register only for the last one, below 32 bytes (0xF121A65C, and
//! 0xF0DFA04C in the 5300's 07.20) [M]. With a lower threshold it reads bytes that have not come yet [H]. +0x24 and +0x2C are equal when empty.
//! +0x30/+0x34 set/clear control bits: 0x40 releases reset, 0x80 enables transmit.
//! Line 0x92 requests receive service and 0x93 requests transmit service after a
//! primed FIFO drains. Enabling transmit alone must not raise it: the driver enables
//! the line before filling the FIFO (0xF0421194..0xF04211E4 [M]). Otherwise its
//! 16-byte refill handler runs on a five-byte command and reads past RAM [H].
//! +0x1C bit 2 means the final byte has left. The waiting-time interrupt comes from AVILMA, not
//! this reader: see `cbus.rs` and `docs/research/2026-12-28-rm561-sim.md`.

use std::{collections::VecDeque, sync::{Arc, Mutex}};
use nemu_core::{Component, Width};
use nemu_sim::Card;
use crate::{intc::IntcState, note, Hz, MmioLog, TimersState};

pub(crate) const BASE: u32 = 0x2003_6000;
/// The threshold, and how many bytes it still counts for, in the place of the FIFO, which keeps no value.
const THRESHOLD: usize = 0x14 / 4;
const COUNTS: usize = 0x20 / 4;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct SimState {
    pub card: Option<Card>,
    regs: [u32; 0x20],
    now: u64,
    byte: u64,
    transmit: VecDeque<u8>,
    /// None until the FIFO is primed, or after the driver flushes it with +0x10 = 0x38 [M].
    transmit_at: Option<u64>,
    answer: VecDeque<u8>,
    arrived: VecDeque<u8>,
    next: u64,
}

impl SimState {
    pub fn new(hz: Hz) -> Self {
        Self { card: None, regs: [0; 0x20], now: 0, byte: hz.0 * 12 * 372 / 3_250_000,
            transmit: VecDeque::new(), transmit_at: None,
            answer: VecDeque::new(), arrived: VecDeque::new(), next: 0 }
    }

    pub fn poll(&mut self, now: u64, intc: &mut IntcState) {
        self.now = now;
        let Some(card) = &mut self.card else { return };
        if self.regs[0xC] & 0x80 != 0 && self.transmit_at.is_some_and(|at| at <= now) {
            if let Some(byte) = self.transmit.pop_front() {
                let answer = card.byte(byte);
                if self.answer.is_empty() && !answer.is_empty() {
                    self.next = now + self.byte;
                }
                self.answer.extend(answer);
                self.transmit_at = Some(now + self.byte);
            }
        }
        if now >= self.next {
            if let Some(byte) = self.answer.pop_front() {
                self.arrived.push_back(byte);
                self.next = now + self.byte;
            }
        }
        intc.set_line(0x92, self.arrived.len() > (self.regs[THRESHOLD] & 0x1F) as usize);
        intc.set_line(0x93, self.regs[0xC] & 0x80 != 0
            && self.transmit_at.is_some() && self.transmit.is_empty());
    }

    fn read(&mut self, r: u32) -> u32 {
        match r {
            0x1C => if self.transmit_at.is_some() && self.transmit.is_empty() { 4 } else { 0 },
            0x20 => {
                let byte = self.arrived.pop_front();
                if byte.is_some() && self.regs[COUNTS] > 0 {
                    self.regs[COUNTS] -= 1;
                    if self.regs[COUNTS] == 0 {
                        self.regs[THRESHOLD] = 15;
                    }
                }
                byte.unwrap_or(0).into()
            }
            0x24 => self.arrived.len() as u32,
            0x2C => 0,
            0x10 => self.regs[4] & !0x38,
            _ => self.regs[r as usize / 4],
        }
    }

    fn write(&mut self, r: u32, value: u32) {
        match r {
            0x10 => {
                if value & 0x38 == 0x38 {
                    self.transmit.clear();
                    self.transmit_at = None;
                    // The same strobe resets the RX FIFO \[M ngfxe: RAMCR b3..b5\]:
                    // a command the driver abandons leaves no stale bytes for the next one.
                    self.arrived.clear();
                }
                self.regs[4] = value;
            }
            0x14 => (self.regs[THRESHOLD], self.regs[COUNTS]) = (value, (value & 0x1F) + 1),
            0x28 => {
                if self.transmit.len() < 32 {
                    if self.transmit.is_empty() {
                        self.transmit_at = Some(self.now + self.byte);
                    }
                    self.transmit.push_back(value as u8);
                }
            }
            0x30 => {
                self.regs[0xC] |= value;
                if value & 0x40 != 0 {
                    self.transmit.clear();
                    self.transmit_at = None;
                    self.arrived.clear();
                    self.answer = self.card.as_mut().map(Card::reset).unwrap_or_default().into();
                    self.next = self.now + self.byte;
                }
            }
            0x34 => self.regs[0xC] &= !value,
            // Interrupt status is write-one-to-clear; FIFO levels drive the lines.
            0x08 => {}
            _ => self.regs[r as usize / 4] = value,
        }
    }
}

pub(crate) struct Sim {
    pub state: Arc<Mutex<SimState>>,
    pub intc: Arc<Mutex<IntcState>>,
    pub timers: Arc<Mutex<TimersState>>,
    pub log: MmioLog,
}

impl Component for Sim {
    fn name(&self) -> &str { "sim" }
    fn read(&mut self, offset: u32, _: Width) -> u32 {
        let mut s = self.state.lock().unwrap();
        if s.card.is_none() {
            note(&self.log, BASE + offset, false, 0, "clock-control");
            return 0;
        }
        let value = s.read(offset);
        s.poll(self.timers.lock().unwrap().now, &mut self.intc.lock().unwrap());
        value
    }
    fn write(&mut self, offset: u32, value: u32, _: Width) {
        let mut s = self.state.lock().unwrap();
        if s.card.is_none() {
            note(&self.log, BASE + offset, true, value, "clock-control");
            return;
        }
        s.now = self.timers.lock().unwrap().now;
        s.write(offset, value);
        let now = s.now;
        s.poll(now, &mut self.intc.lock().unwrap());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transmit_irq_waits_for_the_primed_fifo_to_drain() {
        let mut s = SimState::new(Hz(235_000_000));
        s.card = Some(Card::new());
        let intc = Arc::new(Mutex::new(IntcState::default()));
        let mut regs = crate::intc::RapIntc::new(intc.clone(), &MmioLog::default());
        regs.write(0x0C, 0x93, Width::Word);
        // The driver enables the line and transmitter before it primes the FIFO
        // (0xF0421194..0xF04211E4 [M]). No transfer has finished at that point.
        s.write(0x10, 0x38);
        s.write(0x30, 0x80);
        s.poll(0, &mut intc.lock().unwrap());
        assert_eq!(intc.lock().unwrap().pending(), None);
        for byte in [0xA0, 0xA4, 0, 0] { s.write(0x28, byte); }
        for n in 0..4 {
            s.poll(n * s.byte, &mut intc.lock().unwrap());
            assert_eq!(intc.lock().unwrap().pending(), None);
            assert_eq!(s.read(0x1C) & 4, 0, "bytes are still on the wire");
        }
        s.poll(4 * s.byte, &mut intc.lock().unwrap());
        assert_eq!(s.read(0x1C) & 4, 4);
        assert_eq!(intc.lock().unwrap().pending(), Some(0x93));
        // Refilling drops the empty line until the next batch has left.
        s.write(0x28, 2);
        s.poll(s.now, &mut intc.lock().unwrap());
        assert_eq!(intc.lock().unwrap().pending(), None);
        s.poll(5 * s.byte, &mut intc.lock().unwrap());
        assert_eq!(intc.lock().unwrap().pending(), Some(0x93));
        s.write(0x34, 0x80);
        s.poll(s.now, &mut intc.lock().unwrap());
        assert_eq!(intc.lock().unwrap().pending(), None);
        // A FIFO reset cannot leave an old empty indication for the next command.
        s.write(0x10, 0x38);
        s.write(0x30, 0x80);
        s.poll(s.now, &mut intc.lock().unwrap());
        assert_eq!(intc.lock().unwrap().pending(), None);
    }

    /// The driver writes the threshold for the first two bytes and for the last 18, and takes 16 each time in between.
    #[test]
    fn a_long_answer_comes_in_parts_of_sixteen() {
        let mut s = SimState::new(Hz(235_000_000));
        let mut intc = IntcState::default();
        s.card = Some(Card::new());
        let text: Vec<u8> = (0..50).collect();
        s.answer = text.clone().into();
        s.write(0x14, 1);
        let (mut read, mut now) = (Vec::new(), 0);
        for part in [2, 16, 16, 16] {
            while !intc.line(0x92) {
                now += s.byte;
                s.poll(now, &mut intc);
            }
            assert_eq!(s.arrived.len(), part);
            read.extend((0..part).map(|_| s.read(0x20) as u8));
            s.poll(now, &mut intc);
        }
        assert_eq!(read, text);
    }

    #[test]
    fn reset_threshold_and_command_response() {
        let mut s = SimState::new(Hz(235_000_000));
        let mut intc = IntcState::default();
        s.card = Some(Card::new());
        s.write(0x14, 1);
        s.write(0x30, 0x40);
        s.poll(s.byte, &mut intc);
        assert_eq!(s.read(0x24), 1);
        s.poll(2 * s.byte, &mut intc);
        assert_eq!([s.read(0x20), s.read(0x20)], [0x3B, 0x10]);
        s.poll(3 * s.byte, &mut intc);
        assert_eq!(s.read(0x20), 0x11);
        assert_eq!(s.read(0x24), s.read(0x2C));
        s.write(0x30, 0x80);
        for byte in [0xA0, 0xA4, 0, 0, 2, 0x3F, 0] { s.write(0x28, byte); }
        let now = s.now;
        for n in 1..=7 { s.poll(now + n * s.byte, &mut intc); }
        // The card's procedure byte can arrive while the command's data is sent.
        assert_eq!(s.read(0x20), 0xA4);
        let now = s.now;
        let answer: Vec<_> = (1..=2).map(|n| { s.poll(now + n * s.byte, &mut intc); s.read(0x20) }).collect();
        assert_eq!(answer, [0x9F, 22]);
    }
}
