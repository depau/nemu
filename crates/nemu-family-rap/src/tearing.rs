//! GPIO bank 0 (pins 0 to 0x1F) with the only pin that nemu knows there: the tearing signal of the
//! display, a pulse each time the panel begins to show its memory anew.
//!
//! The firmware switches the pin's interrupt on for a single pulse, before pictures that change often, such as
//! those of the camera: "LCD Driver: Update - tearing: 1" (mcusw 09.98). It starts the transfer
//! to the display only then, so without the pulse such a picture never comes \[H\]. All others go out at once.
//!
//! | PA | Meaning \[M\] |
//! |---|---|
//! | `0x20031D4C` | mask, only stored \[I\] |
//! | `0x20031D50`, `0x20031D54` | enable, disable pin interrupts |
//! | `0x20031D60` | drop the interrupts of these pins |
//! | `0x20031D7C` | number of a pin with an interrupt, 0xFFFFFFFF = none |

use std::sync::{Arc, Mutex};

use nemu_core::{Component, Width};

use crate::{gpio, intc::IntcState, note, Board, MmioLog, TimersState};

pub(crate) const BASE: u32 = 0x2003_1D40;
const MASK: u32 = 0x0C;
const ENABLE: u32 = 0x10;
const DISABLE: u32 = 0x14;
const CLEAR: u32 = 0x20;
const PENDING: u32 = 0x3C;
/// Pulses in a second \[I\], as most panels do.
const RATE: u64 = 60;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct TearingState {
    /// The pin, as a bit, and its interrupt line. Without one there are no pulses.
    pin: Option<(u32, u32)>,
    period: u64,
    mask: u32,
    enabled: u32,
    pending: u32,
    /// The next pulse that counts; `u64::MAX` = nobody waits.
    next: u64,
}

impl TearingState {
    pub fn new(board: &Board) -> Self {
        let pin = board.panel.tearing_pin.map(|pin| (1 << pin, gpio::line(pin)));
        TearingState { pin, period: board.hz.0 / RATE, mask: 0, enabled: 0, pending: 0, next: u64::MAX }
    }

    pub fn poll(&mut self, now: u64, intc: &mut IntcState) {
        if now >= self.next {
            self.next = u64::MAX;
            self.pending = self.pin.map_or(0, |pin| pin.0);
            self.update_irq(intc);
        }
    }

    /// When the next pulse comes, if the firmware waits for one.
    fn wait(&mut self, now: u64) {
        let waits = self.pin.is_some_and(|(pin, _)| self.enabled & pin != 0 && self.pending == 0);
        self.next = if waits { (now / self.period + 1) * self.period } else { u64::MAX };
    }

    fn update_irq(&self, intc: &mut IntcState) {
        if let Some((pin, line)) = self.pin {
            intc.set_line(line, self.pending & self.enabled & pin != 0);
        }
    }
}

/// Interrupt registers of the bank.
pub(crate) struct Tearing {
    pub state: Arc<Mutex<TearingState>>,
    pub timers: Arc<Mutex<TimersState>>,
    pub intc: Arc<Mutex<IntcState>>,
    pub log: MmioLog,
}

impl Component for Tearing {
    fn read(&mut self, offset: u32, _: Width) -> u32 {
        let s = self.state.lock().unwrap();
        match offset {
            MASK => s.mask,
            PENDING => match s.pending & s.enabled {
                0 => u32::MAX,
                pins => pins.trailing_zeros(),
            },
            _ => {
                note(&self.log, BASE + offset, false, 0, "gpio-0");
                0
            }
        }
    }

    fn write(&mut self, offset: u32, value: u32, _: Width) {
        let mut s = self.state.lock().unwrap();
        match offset {
            MASK => s.mask = value,
            ENABLE => s.enabled |= value,
            DISABLE => s.enabled &= !value,
            CLEAR => s.pending &= !value,
            _ => note(&self.log, BASE + offset, true, value, "gpio-0"),
        }
        if [ENABLE, DISABLE, CLEAR].contains(&offset) {
            s.wait(self.timers.lock().unwrap().now);
            s.update_irq(&mut self.intc.lock().unwrap());
        }
    }

    fn name(&self) -> &str {
        "gpio-0"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pulse_comes_only_while_the_firmware_waits_for_one() {
        let board = Board::rm561();
        let state = Arc::new(Mutex::new(TearingState::new(&board)));
        let mut t = Tearing { state: state.clone(), timers: Default::default(), intc: Default::default(), log: Default::default() };
        let mut intc = IntcState::default();
        let mut poll = |now| state.lock().unwrap().poll(now, &mut intc);
        let (pin, second) = (1 << 0x19, board.hz.0);
        poll(second);
        assert_eq!(t.read(PENDING, Width::Word), u32::MAX, "it does not wait yet");
        t.write(ENABLE, pin, Width::Word);
        poll(second / RATE - 1);
        assert_eq!(t.read(PENDING, Width::Word), u32::MAX);
        poll(second / RATE);
        assert_eq!(t.read(PENDING, Width::Word), 0x19);
        t.write(CLEAR, pin, Width::Word);
        assert_eq!(t.read(PENDING, Width::Word), u32::MAX);
        poll(second);
        assert_eq!(t.read(PENDING, Width::Word), 0x19, "the next one");
        t.write(DISABLE, pin, Width::Word);
        assert_eq!(t.read(PENDING, Width::Word), u32::MAX);
        assert_eq!(state.lock().unwrap().next, u64::MAX);
    }
}
