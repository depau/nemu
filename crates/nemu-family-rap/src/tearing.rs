//! GPIO bank 0 (pins 0 to 0x1F) with the pins that nemu knows there: the tearing signal of the
//! display, a pulse each time the panel begins to show its memory anew, and in some phones the switches of the card slot
//! and of the headset socket.
//!
//! The firmware switches the pin's interrupt on for a single pulse, before pictures that change often, such as
//! those of the camera: "LCD Driver: Update - tearing: 1" (mcusw 09.98). It starts the transfer
//! to the display only then, so without the pulse such a picture never comes \[H\]. All others go out at once.
//!
//! | PA | Meaning \[M\] |
//! |---|---|
//! | `0x20031D48` | input levels |
//! | `0x20031D4C` | mask, only stored \[I\] |
//! | `0x20031D50`, `0x20031D54` | enable, disable pin interrupts |
//! | `0x20031D60` | drop the interrupts of these pins |
//! | `0x20031D74`, `0x20031D78` | interrupt on high, on low |
//! | `0x20031D7C` | number of a pin with an interrupt, 0xFFFFFFFF = none |
//!
//! The card's switch is high while a card is in, as in [`crate::keypad`]. The 5300's 07.20 reads it at 0xF093C894 and
//! then waits for the other level \[M\]. The one of the headset is low while a plug is in (0xF096AB56) \[M, H\].

use std::sync::{Arc, Mutex};

use nemu_core::{Component, Width};

use crate::{gpio, intc::IntcState, note, Board, MmioLog, TimersState};

pub(crate) const BASE: u32 = 0x2003_1D40;
const LEVEL: u32 = 0x08;
const MASK: u32 = 0x0C;
const ENABLE: u32 = 0x10;
const DISABLE: u32 = 0x14;
const CLEAR: u32 = 0x20;
const ON_HIGH: u32 = 0x34;
const ON_LOW: u32 = 0x38;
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
    // Not in snapshots, for their format is fixed. One that is opened has no card in, and the firmware then looks at the
    // switches once.
    /// The switches, as bits, and those that are high.
    #[serde(skip)]
    switches: u32,
    #[serde(skip)]
    high: u32,
    #[serde(skip, default = "all")]
    on_high: u32,
}

fn all() -> u32 {
    u32::MAX
}

impl TearingState {
    pub fn new(board: &Board) -> Self {
        let pin = board.panel.tearing_pin.map(|pin| (1 << pin, gpio::line(pin)));
        TearingState { pin, period: board.hz.0 / RATE, mask: 0, enabled: 0, pending: 0, next: u64::MAX, switches: board.switches(), high: board.plug, on_high: all() }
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

    fn level(&self) -> u32 {
        self.high
    }

    /// The pins with an interrupt.
    fn interrupts(&self) -> u32 {
        (self.pending | !(self.level() ^ self.on_high) & self.switches) & self.enabled
    }

    /// What a snapshot leaves out.
    pub fn restore_switches(&mut self, board: &Board, headset: bool) {
        (self.switches, self.high) = (board.switches(), if headset { 0 } else { board.plug });
    }

    /// Open or close the switch with this bit.
    pub fn set_switch(&mut self, switch: u32, high: bool, intc: &mut IntcState) {
        self.high = self.high & !switch | if high { switch & self.switches } else { 0 };
        self.update_irq(intc);
    }

    fn update_irq(&self, intc: &mut IntcState) {
        let pins = self.interrupts();
        let all = self.switches | self.pin.map_or(0, |pin| pin.0);
        let bits = |pins: u32| (0..32).filter(move |bit| pins >> bit & 1 != 0);
        for line in bits(all).map(gpio::line) {
            intc.set_line(line, bits(pins & all).any(|bit| gpio::line(bit) == line));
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
            LEVEL => {
                if s.switches == 0 {
                    note(&self.log, BASE + offset, false, 0, "gpio-0");
                }
                s.level()
            }
            MASK => s.mask,
            PENDING => match s.interrupts() {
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
            ON_HIGH if s.switches != 0 => s.on_high |= value,
            ON_LOW if s.switches != 0 => s.on_high &= !value,
            _ => note(&self.log, BASE + offset, true, value, "gpio-0"),
        }
        if [ENABLE, DISABLE, CLEAR].contains(&offset) {
            s.wait(self.timers.lock().unwrap().now);
        }
        s.update_irq(&mut self.intc.lock().unwrap());
    }

    fn name(&self) -> &str {
        "gpio-0"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intc::RapIntc;

    /// As 0xF093C894 in the 5300's 07.20: read the level, and wait for the other one.
    #[test]
    fn the_card_switch_reports_both_changes() {
        const PIN: u32 = 1 << 6;
        const LINE: u32 = 210;
        let board = Board::load(nemu_profile::RM146).unwrap();
        let (state, intc) = (Arc::new(Mutex::new(TearingState::new(&board))), Arc::new(Mutex::new(IntcState::default())));
        let mut t = Tearing { state: state.clone(), timers: Default::default(), intc: intc.clone(), log: Default::default() };
        RapIntc::new(intc.clone(), &MmioLog::default()).write(0x0C, LINE, Width::Word);
        let pending = || intc.lock().unwrap().pending();
        t.write(ON_HIGH, PIN, Width::Word);
        t.write(ENABLE, PIN, Width::Word);
        assert_eq!((t.read(LEVEL, Width::Word) & PIN, pending()), (0, None));
        for (card, next) in [(true, ON_LOW), (false, ON_HIGH)] {
            state.lock().unwrap().set_switch(PIN, card, &mut intc.lock().unwrap());
            assert_eq!((t.read(LEVEL, Width::Word) & PIN != 0, pending(), t.read(PENDING, Width::Word)), (card, Some(LINE), 6));
            t.write(next, PIN, Width::Word);
            assert_eq!(pending(), None);
        }
    }

    /// As 0xF096AB56 in the 5300's 07.20. Both switches share an interrupt line.
    #[test]
    fn the_switch_of_the_headset_is_low_with_a_plug() {
        let board = Board::load(nemu_profile::RM146).unwrap();
        let mut state = TearingState::new(&board);
        let mut intc = IntcState::default();
        assert_eq!(state.level(), board.plug);
        (state.enabled, state.on_high) = (board.plug, !board.plug);
        state.set_switch(board.card_on_bank_0.unwrap(), true, &mut intc);
        assert!(!intc.line(210));
        state.set_switch(board.plug, false, &mut intc);
        assert!(intc.line(210) && state.level() & board.plug == 0);
        state.restore_switches(&board, true);
        assert_eq!(state.level(), 0);
    }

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
