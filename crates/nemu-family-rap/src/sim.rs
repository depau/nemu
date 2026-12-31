//! RAP SIM reader at PA 0x20036000, driven by the ARM (RM-561 09.98).
//!
//! +0x14 is the FIFO threshold minus one; +0x24 and +0x2C are equal when empty.
//! +0x30/+0x34 set/clear control bits: 0x40 releases reset, 0x80 enables transmit.
//! Line 0x92 requests receive service and 0x93 requests transmit service. +0x1C bit 2
//! means the final byte has left. The waiting-time interrupt comes from AVILMA, not
//! this reader: see `cbus.rs` and `docs/research/2026-12-28-rm561-sim.md`.

use std::{collections::VecDeque, sync::{Arc, Mutex}};
use nemu_core::{Component, Width};
use nemu_sim::Card;
use crate::{intc::IntcState, note, Hz, MmioLog, TimersState};

pub(crate) const BASE: u32 = 0x2003_6000;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct SimState {
    pub card: Option<Card>,
    regs: [u32; 0x20],
    now: u64,
    byte: u64,
    answer: VecDeque<u8>,
    arrived: VecDeque<u8>,
    next: u64,
}

impl SimState {
    pub fn new(hz: Hz) -> Self {
        Self { card: None, regs: [0; 0x20], now: 0, byte: hz.0 * 12 * 372 / 3_250_000,
            answer: VecDeque::new(), arrived: VecDeque::new(), next: 0 }
    }

    pub fn poll(&mut self, now: u64, intc: &mut IntcState) {
        self.now = now;
        if self.card.is_none() { return; }
        if now >= self.next {
            if let Some(byte) = self.answer.pop_front() {
                self.arrived.push_back(byte);
                self.next = now + self.byte;
            }
        }
        intc.set_line(0x92, self.arrived.len() > (self.regs[5] & 0x1F) as usize);
        intc.set_line(0x93, self.regs[0xC] & 0x80 != 0);
    }

    fn read(&mut self, r: u32) -> u32 {
        match r {
            0x1C => 4,
            0x20 => self.arrived.pop_front().unwrap_or(0).into(),
            0x24 => self.arrived.len() as u32,
            0x2C => 0,
            0x10 => self.regs[4] & !0x38,
            _ => self.regs[r as usize / 4],
        }
    }

    fn write(&mut self, r: u32, value: u32) {
        match r {
            0x28 => {
                if let Some(card) = &mut self.card {
                    self.answer.extend(card.byte(value as u8));
                    self.next = self.now + self.byte;
                }
            }
            0x30 => {
                self.regs[0xC] |= value;
                if value & 0x40 != 0 {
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
        for byte in [0xA0, 0xA4, 0, 0, 2, 0x3F, 0] { s.write(0x28, byte); }
        let now = s.now;
        let answer: Vec<_> = (1..=3).map(|n| { s.poll(now + n * s.byte, &mut intc); s.read(0x20) }).collect();
        assert_eq!(answer, [0xA4, 0x9F, 22]);
    }
}
