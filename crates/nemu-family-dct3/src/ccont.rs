//! CCONT, the power chip: ADC, clock, watchdog and the switch that turns the phone off.
//!
//! It hangs on a serial line. The first byte says which register (bits 3 to 7) and whether to
//! read it (bit 2); to write, the value follows \[M: MAME, MADos\].
//!
//! Not modelled: its interrupts, the alarm, the charger.

use crate::{board::Board, mad2::CLOCK};

const ADC: u8 = 0x0;
const ADC_LOW: u8 = 0x2;
const ADC_HIGH: u8 = 0x3;
const WATCHDOG: u8 = 0x5;
/// Seconds, minutes, hours and days, each in a register, and how long one of them lasts.
const TIME: u8 = 0x7;
const UNITS: [(i64, i64); 4] = [(1, 60), (60, 60), (3600, 24), (86_400, 256)];

pub(crate) struct Ccont {
    regs: [u8; 0x20],
    /// The next byte is for this register.
    writing: Option<u8>,
    answer: Option<u8>,
    /// Values of the ADC's inputs, 10 bits.
    inputs: [u16; 8],
    /// Seconds between the start of the phone and the start of its clock.
    clock: i64,
    now: u64,
    /// The phone goes off at this cycle.
    deadline: u64,
    pub(crate) off: bool,
}

impl Ccont {
    pub(crate) fn new(board: &Board) -> Self {
        // ponytail: not running until the firmware sets it. The time that the chip starts with
        // is 32 s [M, MADos], but the boot ROM is not emulated either.
        Ccont { regs: [0; 0x20], writing: None, answer: None, inputs: board.adc, clock: 0, now: 0, deadline: u64::MAX, off: false }
    }

    fn seconds(&self) -> i64 {
        self.clock + (self.now / CLOCK) as i64
    }

    pub(crate) fn write(&mut self, byte: u8, now: u64) {
        self.now = now;
        if let Some(register) = self.writing.take() {
            self.set(register, byte);
        } else if byte & 4 != 0 {
            self.answer = Some(self.get(byte >> 3));
        } else {
            self.writing = Some(byte >> 3);
        }
    }

    /// Is there an answer that was not read?
    pub(crate) fn ready(&self) -> bool {
        self.answer.is_some()
    }

    pub(crate) fn answer(&mut self) -> u8 {
        self.answer.take().unwrap_or(0xFF)
    }

    fn get(&self, register: u8) -> u8 {
        let input = self.inputs[usize::from(self.regs[usize::from(ADC)] >> 4 & 7)];
        match register {
            ADC_LOW => input as u8,
            // the other bits are always these [M, MAME]
            ADC_HIGH => 0xB0 | (input >> 8) as u8,
            TIME..=0xA => {
                let (unit, count) = UNITS[usize::from(register - TIME)];
                (self.seconds().div_euclid(unit) % count) as u8
            }
            _ => self.regs[usize::from(register)],
        }
    }

    fn set(&mut self, register: u8, value: u8) {
        self.regs[usize::from(register)] = value;
        match register {
            // Seconds; 0 is now, and 0x3F stops it [M, Blacksphere].
            WATCHDOG => match value & 0x3F {
                0x3F => self.deadline = u64::MAX,
                seconds => self.deadline = self.now + u64::from(seconds) * CLOCK,
            },
            TIME..=0xA => {
                let (unit, count) = UNITS[usize::from(register - TIME)];
                self.clock += (i64::from(value) % count - self.seconds().div_euclid(unit) % count) * unit;
            }
            _ => {}
        }
    }

    pub(crate) fn poll(&mut self, now: u64) {
        self.off |= now >= self.deadline;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_and_watchdog() {
        let mut c = Ccont::new(&Board::nhm5());
        let day = 86_400 * CLOCK;
        for (register, value) in [(7, 58), (8, 59), (9, 23), (0xA, 4)] {
            c.write(register << 3, 5 * day);
            c.write(value, 5 * day);
        }
        let mut time = |now| [7u8, 8, 9, 0xA].map(|r| {
            c.write(r << 3 | 4, now);
            assert!(c.ready());
            c.answer()
        });
        assert_eq!(time(5 * day + CLOCK), [59, 59, 23, 4]);
        assert_eq!(time(5 * day + 2 * CLOCK), [0, 0, 0, 5]);

        c.write(WATCHDOG << 3, day);
        c.write(0x20, day);
        c.poll(day + 32 * CLOCK - 1);
        assert!(!c.off);
        c.poll(day + 32 * CLOCK);
        assert!(c.off);
    }
}
