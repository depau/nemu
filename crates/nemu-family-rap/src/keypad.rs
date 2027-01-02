//! GPIO bank 1 (pins 0x20 to 0x3F) with the key matrix and the memory card's switch. Which pin is
//! which comes from the profile; what is said about pins here is that of the RM-561.
//!
//! Registers, from the driver's table at 0xF0EC2D84 and the interrupt code at
//! 0xF03D37E8..0xF03D39CE (mcusw 09.98 \[M\]):
//!
//! | PA | Meaning |
//! |---|---|
//! | `0x20031CC4`, `0x20031CC8` | set, clear outputs |
//! | `0x20031CF4`, `0x20031CF8` | make a pin an input, an output |
//! | `0x20031D88` | input levels |
//! | `0x20031D8C` | mask, only stored \[I\] |
//! | `0x20031D90`, `0x20031D94` | enable, disable pin interrupts |
//! | `0x20031DA0` | forget the interrupts of these pins that are stored |
//! | `0x20031DB4`, `0x20031DB8` | interrupt on high, on low |
//! | `0x20031DBC` | number of a pin with an interrupt, 0xFFFFFFFF = none |
//!
//! The five rows are pins 0x20 to 0x24 and the four columns pins 0x27 to 0x2A
//! (0xF0E17F20). The scan (0xF017749E) pulls one row low at a time and reads the
//! columns; low = pressed. Between scans all rows are low, and a low column raises
//! the line of the bank. The columns must read high without a key: the "keyboard stuck" test
//! overruns its stack when it finds all 20 keys down (found by lori47).
//!
//! Pin 0x2E is high while a memory card is in (0xF0185B7C) and has a line for itself
//! ([`crate::gpio::line`]). The firmware waits for the other level each time.
//!
//! Pin 0x2C is the switch in the headset socket: low while a plug is in. The firmware looks for a headset 30 ms after it goes
//! low, and forgets the headset as soon as it goes high (0xF011C732) \[M\]; that it is this switch is \[I\].
//!
//! Pin 0x3D is low while the FM radio wants something (0xF013E8C2). Its handler reads the radio only later, and the
//! interrupt has to be over at once \[H, probe\]: so it is stored when the pin goes low. The other inputs of the bank read low.
//!
//! The converter's pin ([`crate::converter`]) is stored in the same way.
//!
//! The switch of a slide phone is high while the phone is open. The firmware waits for the other level each time
//! (0xF096B1F8 in the 5300's 07.20), as it does for the card.

use std::sync::{Arc, Mutex};

use nemu_core::{Component, Width};

use crate::{board::Matrix, gpio, intc::IntcState, note, Board, MmioLog};

pub(crate) const OUTPUT_BASE: u32 = 0x2003_1CC4;
const SET: u32 = OUTPUT_BASE;
const CLEAR: u32 = OUTPUT_BASE + 4;
pub(crate) const DIRECTION_BASE: u32 = 0x2003_1CF4;
const MAKE_INPUT: u32 = DIRECTION_BASE;
const MAKE_OUTPUT: u32 = DIRECTION_BASE + 4;
pub(crate) const INPUT_BASE: u32 = 0x2003_1D80;
const LEVEL: u32 = 0x2003_1D88;
const MASK: u32 = 0x2003_1D8C;
const IRQ_ENABLE: u32 = 0x2003_1D90;
const IRQ_DISABLE: u32 = 0x2003_1D94;
const FORGET: u32 = 0x2003_1DA0;
const IRQ_ON_HIGH: u32 = 0x2003_1DB4;
const IRQ_ON_LOW: u32 = 0x2003_1DB8;
const PENDING: u32 = 0x2003_1DBC;

/// The key in column `c` and row `r` has the number `c` * rows + `r`, which is also the index the
/// firmware uses. 0xF0177C40 turns it into a key code: the first halfword of the entry in the
/// table at 0xF0E17F96, 20 bytes each \[M\].
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct KeypadState {
    matrix: Matrix,
    /// The pins that nemu knows the level of, by their interrupt line.
    lines: Vec<(u32, u32)>,
    outputs: u32,
    /// Pins that are inputs.
    inputs: u32,
    /// Pressed keys, by number.
    pressed: u64,
    mask: u32,
    irq_enabled: u32,
    irq_on_high: u32,
    card: bool,
    /// The pin of the radio, whether it is low, and whether its interrupt is stored.
    tuner: (u32, bool, bool),
}

/// No interrupt line: the entry of [`KeypadState::lines`] with this number has the pins of
/// [`KeypadState::set_edge`] that are low. It is kept there because a saved 2700 must stay as it is.
const LOW: u32 = u32::MAX;
/// The same, for the pins that have fallen and were not forgotten.
const FALLEN: u32 = u32::MAX - 1;
/// The same, for the switch of the headset socket, and for that pin while the socket is empty.
const SOCKET: u32 = u32::MAX - 4;
const EMPTY: u32 = u32::MAX - 5;
/// The same, for the pin of the slider, and for that pin while the phone is open.
const SLIDER: u32 = u32::MAX - 2;
const OPEN: u32 = u32::MAX - 3;

impl KeypadState {
    pub(crate) fn new(board: &Board) -> Self {
        let matrix = board.matrix.clone();
        let mut lines = Vec::<(u32, u32)>::new();
        let tuner = board.tuner.map_or(0, |t| t.pin);
        for pin in matrix.columns.iter().chain(&matrix.card).chain(&board.slider).chain(Some(&tuner).filter(|t| **t != 0)) {
            let line = gpio::line(0x20 + pin.trailing_zeros());
            match lines.iter_mut().find(|l| l.0 == line) {
                Some((_, pins)) => *pins |= pin,
                None => lines.push((line, *pin)),
            }
        }
        if let Some(converter) = board.converter {
            lines.push((gpio::line(0x20 + converter.pin.trailing_zeros()), converter.pin));
            lines.extend([(LOW, 0), (FALLEN, 0)]);
        }
        if let Some(slider) = board.slider {
            lines.extend([(SLIDER, slider), (OPEN, 0)]);
        }
        let mut state = KeypadState { matrix, lines, outputs: 0, inputs: 0, pressed: 0, mask: 0, irq_enabled: 0, irq_on_high: 0, card: false, tuner: (tuner, false, false) };
        state.add_socket(board.headset_pin);
        state
    }

    /// Connect the switch of the headset socket, if that is not done. Phones saved before 2027-01-02 do not have it.
    pub(crate) fn add_socket(&mut self, pin: u32) {
        if pin != 0 && self.entry(SOCKET) == 0 {
            let line = gpio::line(0x20 + pin.trailing_zeros());
            match self.lines.iter_mut().find(|l| l.0 == line) {
                Some((_, pins)) => *pins |= pin,
                None => self.lines.push((line, pin)),
            }
            self.lines.extend([(SOCKET, pin), (EMPTY, pin)]);
        }
    }

    /// Put a plug into the headset socket, or take it out.
    pub(crate) fn set_plug(&mut self, plug: bool, intc: &mut IntcState) {
        let pin = if plug { 0 } else { self.entry(SOCKET) };
        self.lines.iter_mut().filter(|l| l.0 == EMPTY).for_each(|l| l.1 = pin);
        self.update_irq(intc);
    }

    fn levels(&self) -> u32 {
        let low = !self.inputs & !self.outputs;
        let card = self.matrix.card.filter(|_| self.card).unwrap_or(0) | if self.tuner.1 { 0 } else { self.tuner.0 } | self.entry(EMPTY) | self.entry(OPEN);
        let rows = &self.matrix.rows;
        self.matrix.columns.iter().enumerate().fold(card, |levels, (c, column)| {
            let connected = rows.iter().enumerate().any(|(r, row)| self.pressed >> (c * rows.len() + r) & 1 != 0 && low & row != 0);
            if connected { levels } else { levels | column }
        })
    }

    fn pending(&self) -> u32 {
        let levels = self.matrix.columns.iter().chain(&self.matrix.card).fold(self.entry(SOCKET) | self.entry(SLIDER), |all, pin| all | pin);
        let stored = if self.tuner.2 { self.tuner.0 } else { 0 } | self.entry(FALLEN);
        (!(self.levels() ^ self.irq_on_high) & levels | stored) & self.irq_enabled
    }

    /// Press or release a key, by its number.
    pub(crate) fn set(&mut self, key: usize, down: bool, intc: &mut IntcState) {
        self.pressed = self.pressed & !(1 << key) | u64::from(down) << key;
        self.update_irq(intc);
    }

    /// Put a memory card in or take it out.
    pub(crate) fn set_card(&mut self, card: bool, intc: &mut IntcState) {
        self.card = card;
        self.update_irq(intc);
    }

    /// Open a slide phone, or close it, as it is after the start.
    pub(crate) fn set_slider(&mut self, open: bool, intc: &mut IntcState) {
        let pin = if open { self.entry(SLIDER) } else { 0 };
        self.lines.iter_mut().filter(|l| l.0 == OPEN).for_each(|l| l.1 = pin);
        self.update_irq(intc);
    }

    pub(crate) fn is_open(&self) -> bool {
        self.entry(OPEN) != 0
    }

    /// The FM radio wants something, or not any more.
    pub(crate) fn set_tuner(&mut self, low: bool, intc: &mut IntcState) {
        if self.tuner.1 != low {
            self.tuner.2 |= low;
            self.tuner.1 = low;
            self.update_irq(intc);
        }
    }

    fn entry(&self, name: u32) -> u32 {
        self.lines.iter().find(|l| l.0 == name).map_or(0, |l| l.1)
    }

    /// Drive a pin whose interrupt is stored when it goes low.
    pub(crate) fn set_edge(&mut self, pin: u32, low: bool, intc: &mut IntcState) {
        let before = self.entry(LOW) & pin != 0;
        if before != low {
            for (name, pins) in &mut self.lines {
                match *name {
                    LOW => *pins ^= pin,
                    FALLEN if low => *pins |= pin,
                    _ => {}
                }
            }
            self.update_irq(intc);
        }
    }

    fn update_irq(&self, intc: &mut IntcState) {
        let pending = self.pending();
        for &(line, pins) in self.lines.iter().filter(|l| l.0 < EMPTY) {
            intc.set_line(line, pending & pins != 0);
        }
    }
}

/// Registers of the bank, in three windows.
pub(crate) struct Keypad {
    pub base: u32,
    pub state: Arc<Mutex<KeypadState>>,
    pub intc: Arc<Mutex<IntcState>>,
    pub log: MmioLog,
}

impl Component for Keypad {
    fn read(&mut self, offset: u32, _: Width) -> u32 {
        let addr = self.base + offset;
        let s = self.state.lock().unwrap();
        match addr {
            SET => s.outputs,
            LEVEL => s.levels(),
            MASK => s.mask,
            PENDING => match s.pending() {
                0 => u32::MAX,
                pins => pins.trailing_zeros(),
            },
            _ => {
                note(&self.log, addr, false, 0, "keypad");
                0
            }
        }
    }

    fn write(&mut self, offset: u32, value: u32, _: Width) {
        let addr = self.base + offset;
        let mut s = self.state.lock().unwrap();
        match addr {
            SET => s.outputs |= value,
            CLEAR => s.outputs &= !value,
            MAKE_INPUT => s.inputs |= value,
            MAKE_OUTPUT => s.inputs &= !value,
            MASK => s.mask = value,
            IRQ_ENABLE => s.irq_enabled |= value,
            IRQ_DISABLE => s.irq_enabled &= !value,
            FORGET => {
                s.tuner.2 &= value & s.tuner.0 == 0;
                s.lines.iter_mut().filter(|l| l.0 == FALLEN).for_each(|l| l.1 &= !value);
            }
            IRQ_ON_HIGH => s.irq_on_high |= value,
            IRQ_ON_LOW => s.irq_on_high &= !value,
            _ => note(&self.log, addr, true, value, "keypad"),
        }
        s.update_irq(&mut self.intc.lock().unwrap());
    }

    fn name(&self) -> &str {
        "keypad"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intc::RapIntc;

    const IRQ: u32 = 200;
    const CARD_IRQ: u32 = 204;
    const CARD: u32 = 1 << 14;

    fn keypad() -> Keypad {
        let state = Arc::new(Mutex::new(KeypadState::new(&Board::rm561())));
        Keypad { base: 0, state, intc: Default::default(), log: Default::default() }
    }

    fn write(k: &mut Keypad, addr: u32, value: u32) {
        k.write(addr.wrapping_sub(k.base), value, Width::Word);
    }

    /// Play and back of the 5310 are not in its matrix.
    #[test]
    fn a_key_with_a_pin_of_its_own_needs_no_scan() {
        let board = Board::load(nemu_profile::RM303).unwrap();
        let mut k = Keypad { base: 0, state: Arc::new(Mutex::new(KeypadState::new(&board))), intc: Default::default(), log: Default::default() };
        let key = |name: &str| board.keys.iter().position(|k| k == name).unwrap();
        let (rows, columns) = (0xFu32 << 7, 0x3F | 1 << 6 | 1 << 15);
        write(&mut k, MAKE_INPUT, rows);
        let mut low = |name: &str| {
            k.state.lock().unwrap().set(key(name), true, &mut Default::default());
            let low = !k.read(LEVEL, Width::Word) & columns;
            k.state.lock().unwrap().set(key(name), false, &mut Default::default());
            low
        };
        assert_eq!((low("play"), low("rewind"), low("forward")), (1 << 6, 1 << 15, 0));
        write(&mut k, MAKE_OUTPUT, rows);
        write(&mut k, CLEAR, rows);
        k.state.lock().unwrap().set(key("forward"), true, &mut Default::default());
        assert_eq!(!k.read(LEVEL, Width::Word) & columns, 1 << 5);
    }

    /// As 0xF017749E does it: the keys whose column is low while their row is.
    fn scan(k: &mut Keypad) -> Vec<u8> {
        write(k, MAKE_INPUT, 0x1F);
        let mut keys = Vec::new();
        for row in 0..5 {
            write(k, MAKE_OUTPUT, 1 << row);
            write(k, CLEAR, 1 << row);
            let levels = k.read(LEVEL.wrapping_sub(k.base), Width::Word);
            keys.extend((0..4).filter(|c| levels & 0x80 << c == 0).map(|c| c * 5 + row));
            write(k, MAKE_INPUT, 1 << row);
        }
        write(k, MAKE_OUTPUT, 0x1F);
        write(k, CLEAR, 0x1F);
        keys
    }

    #[test]
    fn a_pressed_key_raises_the_line_and_is_found_by_the_scan() {
        let mut k = keypad();
        let (state, intc) = (k.state.clone(), k.intc.clone());
        let press = |key, down| state.lock().unwrap().set(key, down, &mut intc.lock().unwrap());
        RapIntc::new(intc.clone(), &MmioLog::default()).write(0x0C, IRQ, Width::Word);
        let pending = || intc.lock().unwrap().pending();

        assert_eq!(scan(&mut k), []);
        write(&mut k, IRQ_ON_LOW, 0x780);
        write(&mut k, IRQ_ENABLE, 0x780);
        assert_eq!(pending(), None);
        assert_eq!(k.read(PENDING, Width::Word), u32::MAX);

        press(13, true);
        assert_eq!(pending(), Some(IRQ));
        assert_eq!(k.read(PENDING, Width::Word), 9, "third column");
        write(&mut k, IRQ_DISABLE, 0x780);
        assert_eq!(pending(), None);
        assert_eq!(scan(&mut k), [13]);

        press(13, false);
        assert_eq!(scan(&mut k), []);
    }

    #[test]
    fn the_card_switch_has_its_own_line_and_reports_both_changes() {
        let mut k = keypad();
        let (state, intc) = (k.state.clone(), k.intc.clone());
        for line in [IRQ, CARD_IRQ] {
            RapIntc::new(intc.clone(), &MmioLog::default()).write(0x0C, line, Width::Word);
        }
        let pending = || intc.lock().unwrap().pending();
        // as 0xF0185B7C: no card, so wait for one
        assert_eq!(k.read(LEVEL, Width::Word) & CARD, 0);
        write(&mut k, IRQ_ON_HIGH, CARD);
        write(&mut k, IRQ_ENABLE, CARD);
        assert_eq!(pending(), None);
        for (inserted, next) in [(true, IRQ_ON_LOW), (false, IRQ_ON_HIGH)] {
            state.lock().unwrap().set_card(inserted, &mut intc.lock().unwrap());
            assert_eq!(pending(), Some(CARD_IRQ));
            assert_eq!(k.read(PENDING, Width::Word), 0x2E - 0x20);
            write(&mut k, next, CARD);
            assert_eq!(pending(), None);
        }
    }

    /// The switch is on the line of the keys. The handler waits for the other level each time (0xF011C732).
    #[test]
    fn the_headset_socket_says_when_a_plug_goes_in_and_out() {
        const SWITCH: u32 = 1 << 12;
        let mut k = keypad();
        let (state, intc) = (k.state.clone(), k.intc.clone());
        // as in a phone that was saved without the switch
        state.lock().unwrap().lines.retain_mut(|l| { l.1 &= !SWITCH; l.0 < EMPTY });
        state.lock().unwrap().add_socket(SWITCH);
        RapIntc::new(intc.clone(), &MmioLog::default()).write(0x0C, IRQ, Width::Word);
        let pending = || intc.lock().unwrap().pending();
        write(&mut k, IRQ_ON_LOW, SWITCH);
        write(&mut k, IRQ_ENABLE, SWITCH);
        for (plug, next) in [(false, IRQ_ON_LOW), (true, IRQ_ON_HIGH), (false, IRQ_ON_LOW)] {
            state.lock().unwrap().set_plug(plug, &mut intc.lock().unwrap());
            assert_eq!(k.read(LEVEL, Width::Word) & SWITCH == 0, plug);
            write(&mut k, next, SWITCH);
            assert_eq!(pending(), None);
        }
        for (plug, next) in [(true, IRQ_ON_HIGH), (false, IRQ_ON_LOW)] {
            state.lock().unwrap().set_plug(plug, &mut intc.lock().unwrap());
            assert_eq!((pending(), k.read(PENDING, Width::Word)), (Some(IRQ), 12));
            write(&mut k, next, SWITCH);
            assert_eq!(pending(), None);
        }
    }

    /// As the 5300's 07.20 does it at 0xF096B1F8: read the level and wait for the other one.
    #[test]
    fn a_slider_starts_closed_and_reports_both_changes() {
        const PIN: u32 = 1 << 12;
        let mut k = keypad();
        let state = Arc::new(Mutex::new(KeypadState::new(&Board::load(nemu_profile::RM146).unwrap())));
        k.state = state.clone();
        let intc = k.intc.clone();
        RapIntc::new(intc.clone(), &MmioLog::default()).write(0x0C, IRQ, Width::Word);
        let pending = || intc.lock().unwrap().pending();
        assert_eq!(k.read(LEVEL, Width::Word) & PIN, 0);
        write(&mut k, IRQ_ON_HIGH, PIN);
        write(&mut k, IRQ_ENABLE, PIN);
        assert_eq!(pending(), None);
        for (open, next) in [(true, IRQ_ON_LOW), (false, IRQ_ON_HIGH)] {
            state.lock().unwrap().set_slider(open, &mut intc.lock().unwrap());
            assert_eq!(pending(), Some(IRQ));
            assert_eq!(k.read(PENDING, Width::Word), 12);
            assert_eq!(k.read(LEVEL, Width::Word) & PIN != 0, open);
            write(&mut k, next, PIN);
            assert_eq!(pending(), None);
        }
    }

    #[test]
    fn the_radio_interrupts_once() {
        let mut k = keypad();
        let (state, intc) = (k.state.clone(), k.intc.clone());
        let line = gpio::line(0x3D);
        RapIntc::new(intc.clone(), &MmioLog::default()).write(0x0C, line, Width::Word);
        let pending = || intc.lock().unwrap().pending();
        write(&mut k, IRQ_ENABLE, 1 << 0x1D);
        assert_eq!((pending(), k.read(LEVEL, Width::Word) >> 0x1D & 1), (None, 1));
        for _ in 0..2 {
            state.lock().unwrap().set_tuner(true, &mut intc.lock().unwrap());
            assert_eq!((pending(), k.read(PENDING, Width::Word), k.read(LEVEL, Width::Word) >> 0x1D & 1), (Some(line), 0x1D, 0));
            write(&mut k, FORGET, 1 << 0x1D);
            assert_eq!(pending(), None, "although the radio still waits");
            state.lock().unwrap().set_tuner(false, &mut intc.lock().unwrap());
        }
    }

    /// The converter's pin is stored when it falls, until the handler forgets it (0xF011CCFE in the
    /// 5130's 07.97). That it stays low is no new interrupt.
    #[test]
    fn a_pin_that_falls_interrupts_once() {
        const PIN: u32 = 1 << 19;
        const LINE: u32 = 213;
        let intc = Arc::new(Mutex::new(IntcState::default()));
        let state = Arc::new(Mutex::new(KeypadState::new(&Board::load(nemu_profile::RM495).unwrap())));
        let mut k = Keypad { base: 0, state: state.clone(), intc: intc.clone(), log: Default::default() };
        RapIntc::new(intc.clone(), &MmioLog::default()).write(0x0C, LINE, Width::Word);
        let pending = || intc.lock().unwrap().pending();
        let pull = |low| state.lock().unwrap().set_edge(PIN, low, &mut intc.lock().unwrap());
        write(&mut k, IRQ_ON_LOW, PIN);
        write(&mut k, IRQ_ENABLE, PIN);
        assert_eq!(pending(), None);
        for _ in 0..2 {
            pull(true);
            assert_eq!(pending(), Some(LINE));
            assert_eq!(k.read(PENDING, Width::Word), 19);
            write(&mut k, FORGET, PIN);
            pull(true);
            assert_eq!(pending(), None);
            pull(false);
            assert_eq!(pending(), None);
        }
    }
}
