//! The MAD2's reader for the SIM card, registers 0x36 to 0x3F. From bitplane's sim_subsystem.md
//! \[M\]:
//!
//! | Register | What |
//! |---|---|
//! | 0x36, 0x37 | byte for the card, byte from the card |
//! | 0x38 | why there is an interrupt: 0x10 all was sent, 0x40 a byte came. Writing clears |
//! | 0x39 | bit 0: power, bit 7: the card may start, bit 3: there is no card, bit 6: ready |
//! | 0x3C, 0x3F | bytes that wait to be read, and to be sent |
//! | 0x3E | 0 sends what was written, 4 collects |

use std::collections::VecDeque;

use nemu_sim::Card;
use crate::mad2::CLOCK;

const SENT: u8 = 0x10;
const RECEIVED: u8 = 0x40;
const NO_CARD: u8 = 0x08;
const READY: u8 = 0x40;

/// One byte: 12 units of 372 clocks at 3.25 MHz (GSM 11.11).
const BYTE: u64 = 12 * 372 * CLOCK / 3_250_000;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Simi {
    pub(crate) card: Option<Card>,
    regs: [u8; 0x10],
    causes: u8,
    sending: VecDeque<u8>,
    /// When the last byte has gone out.
    sent: Option<u64>,
    /// What the card has to say, and when the next byte of it is there.
    answer: VecDeque<u8>,
    next: u64,
    arrived: Option<u8>,
}

impl Simi {
    pub(crate) fn new() -> Self {
        Simi { card: None, regs: [0; 0x10], causes: 0, sending: VecDeque::new(), sent: None, answer: VecDeque::new(), next: 0, arrived: None }
    }

    /// A reset of the phone, which takes the power from the card.
    pub(crate) fn reset(&mut self) {
        *self = Simi { card: self.card.take(), ..Simi::new() };
    }

    pub(crate) fn read(&mut self, r: u8) -> u8 {
        match r {
            0x37 => self.arrived.take().unwrap_or(0),
            0x38 => self.causes,
            0x39 => {
                let control = self.regs[0x9] & !(NO_CARD | READY);
                control | (control & 1) * READY | u8::from(self.card.is_none()) * NO_CARD
            }
            0x3C => self.arrived.is_some().into(),
            0x3F => self.sending.len() as u8,
            _ => self.regs[usize::from(r & 0xF)],
        }
    }

    pub(crate) fn write(&mut self, r: u8, value: u8, now: u64) {
        let before = std::mem::replace(&mut self.regs[usize::from(r & 0xF)], value);
        match r {
            0x36 if self.sending.len() < 16 => self.sending.push_back(value),
            0x38 => self.causes &= !value,
            0x39 => {
                let on = |control: u8| control & 0x81 == 0x81;
                if !on(value) {
                    self.answer.clear();
                } else if !on(before) {
                    self.answer = self.card.as_mut().map(Card::reset).unwrap_or_default().into();
                    self.next = now + BYTE;
                }
            }
            0x3E if value & 4 == 0 && !self.sending.is_empty() => {
                let end = now + self.sending.len() as u64 * BYTE;
                if let Some(card) = &mut self.card {
                    self.answer.extend(self.sending.iter().flat_map(|&byte| card.byte(byte)));
                }
                self.sending.clear();
                self.sent = Some(end);
                self.next = end + BYTE;
            }
            _ => {}
        }
    }

    /// Returns true for a new interrupt.
    pub(crate) fn poll(&mut self, now: u64) -> bool {
        let mut new = false;
        if self.sent.is_some_and(|at| now >= at) {
            self.sent = None;
            self.causes |= SENT;
            new = true;
        }
        if self.arrived.is_none() && now >= self.next {
            if let Some(byte) = self.answer.pop_front() {
                self.arrived = Some(byte);
                self.next = now + BYTE;
                self.causes |= RECEIVED;
                new = true;
            }
        }
        new
    }
}
