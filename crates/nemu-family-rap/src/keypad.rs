//! GPIO bank 1 (pins 0x20 to 0x3F) with the key matrix and the memory card's switch.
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
//! | `0x20031DB4`, `0x20031DB8` | interrupt on high, on low |
//! | `0x20031DBC` | number of a pin with an interrupt, 0xFFFFFFFF = none |
//!
//! The five rows are pins 0x20 to 0x24 and the four columns pins 0x27 to 0x2A
//! (0xF0E17F20). The scan (0xF017749E) pulls one row low at a time and reads the
//! columns; low = pressed. Between scans all rows are low, and a low column raises
//! line 200. The columns must read high without a key: the "keyboard stuck" test
//! overruns its stack when it finds all 20 keys down (found by lori47).
//!
//! Pin 0x2E is high while a memory card is in (0xF0185B7C) and has line 204 (table at
//! 0xF0EC35B8). The firmware waits for the other level each time. The other inputs of the
//! bank read low.

use std::sync::{Arc, Mutex};

use nemu_core::{Component, Width};

use crate::{intc::IntcState, note, MmioLog};

pub(crate) const OUTPUT_BASE: u32 = 0x2003_1CC4;
const SET: u32 = OUTPUT_BASE;
const CLEAR: u32 = OUTPUT_BASE + 4;
pub(crate) const DIRECTION_BASE: u32 = 0x2003_1CF4;
const MAKE_INPUT: u32 = DIRECTION_BASE;
const MAKE_OUTPUT: u32 = DIRECTION_BASE + 4;
/// The last word of bank 0's interrupt registers, then those of this bank. The
/// handler of line 200 asks bank 0 first.
pub(crate) const INPUT_BASE: u32 = 0x2003_1D7C;
const BANK_0_PENDING: u32 = INPUT_BASE;
const LEVEL: u32 = 0x2003_1D88;
const MASK: u32 = 0x2003_1D8C;
const IRQ_ENABLE: u32 = 0x2003_1D90;
const IRQ_DISABLE: u32 = 0x2003_1D94;
const IRQ_ON_HIGH: u32 = 0x2003_1DB4;
const IRQ_ON_LOW: u32 = 0x2003_1DB8;
const PENDING: u32 = 0x2003_1DBC;

const IRQ: u32 = 200;
const ROWS: u32 = 5;
/// Bit of the first column.
const COLUMN_SHIFT: u32 = 7;
const COLUMNS: u32 = 4;
const CARD_IRQ: u32 = 204;
const CARD: u32 = 1 << 14;

/// A key by its place in the matrix, column * 5 + row, which is the index the
/// firmware uses.
///
/// 0xF0177C40 turns the index into a key code: the first halfword of entry
/// `index` in the table at 0xF0E17F96, 20 bytes each \[M\]. What a code means follows
/// from the firmware's AT+CKPD handler (0xF0548170). Its table at 0xF0EE0562 has a code
/// for each keypad character \[M\], and 3GPP TS 27.007 names the characters \[H\].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key(pub u8);

impl Key {
    /// Left selection key: code 0xE003, `[`.
    pub const SOFT_LEFT: Key = Key(0);
    /// Call key: code 0xE005, `S`.
    pub const SEND: Key = Key(1);
    /// Code 0xE00D, `<`.
    pub const LEFT: Key = Key(5);
    /// Code 0xE007, `^`.
    pub const UP: Key = Key(6);
    /// Right selection key: code 0xE004, `]`.
    pub const SOFT_RIGHT: Key = Key(10);
    /// Middle selection key: code 0xE00C, `M`.
    pub const CENTRE: Key = Key(11);
    /// Code 0xE00E, `>`.
    pub const RIGHT: Key = Key(15);
    /// Code 0xE008, `V`.
    pub const DOWN: Key = Key(16);

    pub const STAR: Key = Key(17);
    pub const HASH: Key = Key(19);

    /// The key of a digit, 0 to 9.
    pub const fn digit(n: usize) -> Key {
        Key([18, 2, 3, 4, 7, 8, 9, 12, 13, 14][n])
    }
}

#[derive(Default)]
pub struct KeypadState {
    outputs: u32,
    /// Pins that are inputs.
    inputs: u32,
    /// Pressed keys, by index.
    pressed: u32,
    mask: u32,
    irq_enabled: u32,
    irq_on_high: u32,
    card: bool,
}

impl KeypadState {
    fn levels(&self) -> u32 {
        let low_rows = !self.inputs & !self.outputs & ((1 << ROWS) - 1);
        (0..COLUMNS)
            .filter(|c| self.pressed >> (c * ROWS) & low_rows == 0)
            .fold(if self.card { CARD } else { 0 }, |levels, c| levels | 1 << (COLUMN_SHIFT + c))
    }

    fn pending(&self) -> u32 {
        // the levels that nemu knows
        const KNOWN: u32 = ((1 << COLUMNS) - 1) << COLUMN_SHIFT | CARD;
        !(self.levels() ^ self.irq_on_high) & self.irq_enabled & KNOWN
    }

    /// Press or release a key.
    pub fn set(&mut self, key: Key, down: bool, intc: &mut IntcState) {
        self.pressed = self.pressed & !(1 << key.0) | u32::from(down) << key.0;
        self.update_irq(intc);
    }

    /// Put a memory card in or take it out.
    pub(crate) fn set_card(&mut self, card: bool, intc: &mut IntcState) {
        self.card = card;
        self.update_irq(intc);
    }

    fn update_irq(&self, intc: &mut IntcState) {
        let pending = self.pending();
        intc.set_line(IRQ, pending & !CARD != 0);
        intc.set_line(CARD_IRQ, pending & CARD != 0);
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
            BANK_0_PENDING => u32::MAX,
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

    fn write(k: &mut Keypad, addr: u32, value: u32) {
        k.write(addr.wrapping_sub(k.base), value, Width::Word);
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
        let mut k = Keypad { base: 0, state: Default::default(), intc: Default::default(), log: Default::default() };
        let (state, intc) = (k.state.clone(), k.intc.clone());
        let press = |key, down| state.lock().unwrap().set(Key(key), down, &mut intc.lock().unwrap());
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
        let mut k = Keypad { base: 0, state: Default::default(), intc: Default::default(), log: Default::default() };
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
}
