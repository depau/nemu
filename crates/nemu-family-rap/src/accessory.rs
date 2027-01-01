//! The bus on which an accessory in the headset socket can say what it is, at PA 0x20032000 (IRQ 110).
//!
//! Registers from the driver of mcusw 07.15, 0xFE000000 to 0xFE0008EA \[M\]:
//!
//! | Offset | Meaning |
//! |---|---|
//! | `+0x04` | bits 0 to 2 = command: 1 = reset the accessory, 2 and 3 = send, 4 = receive, 0 = stop; bits 4 and 5 unknown |
//! | `+0x08` | the byte to send |
//! | `+0x0C` | the byte received; bit 7 = level of the line |
//! | `+0x10` | interrupt mask, 1 = off |
//! | `+0x14` | interrupts, write 1 to clear |
//!
//! Each start of the phone resets the accessory, also with an empty socket, and after that each
//! new headset. One that speaks here answers; for a plain headset and an empty socket the block has to
//! report that nobody did. 07.15 watches the socket only after that report: its own time limit of 200 ms
//! (0xF011C33E) gives an error that it never recovers from. 07.80 and later take the limit for
//! the report.
//!
//! No such accessory exists here, so every command ends with that report, at once. The level of the
//! interrupt line is the whole state, and so it is in the snapshots already. The driver opens the mask
//! before each command, and it is not modelled.

use std::sync::{Arc, Mutex};

use nemu_core::{Component, Width};

use crate::{intc::IntcState, note, MmioLog};

pub(crate) const BASE: u32 = 0x2003_2000;
pub(crate) const SIZE: u32 = 0x20;
/// Interrupt line \[M, registered at 0xF011C492\].
const IRQ: u32 = 110;
const CONTROL: u32 = 0x04;
const COMMAND: u32 = 7;
const MASK: u32 = 0x10;
const STATUS: u32 = 0x14;
/// Nobody answered. Bits 2 and 7 also end a reset without an accessory (0xFE000660 and the others \[M\]);
/// that it is this one is \[I\].
const SILENCE: u32 = 1 << 6;

pub(crate) struct AccessoryBus {
    pub intc: Arc<Mutex<IntcState>>,
    pub log: MmioLog,
}

impl Component for AccessoryBus {
    fn read(&mut self, offset: u32, _: Width) -> u32 {
        if offset == STATUS {
            return if self.intc.lock().unwrap().line(IRQ) { SILENCE } else { 0 };
        }
        if ![CONTROL, MASK].contains(&offset) {
            note(&self.log, BASE + offset, false, 0, self.name());
        }
        0
    }

    fn write(&mut self, offset: u32, value: u32, _: Width) {
        match offset {
            CONTROL if value & COMMAND != 0 => self.intc.lock().unwrap().set_line(IRQ, true),
            STATUS if value & SILENCE != 0 => self.intc.lock().unwrap().set_line(IRQ, false),
            CONTROL | MASK | STATUS => {}
            _ => note(&self.log, BASE + offset, true, value, self.name()),
        }
    }

    fn name(&self) -> &str {
        "accessory-bus"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As 07.15 does it: clear old interrupts, set the two levels, reset, and read why it was interrupted.
    #[test]
    fn a_reset_of_an_empty_socket_ends_with_silence() {
        let intc = Arc::new(Mutex::new(IntcState::default()));
        let mut bus = AccessoryBus { intc: intc.clone(), log: Default::default() };
        bus.write(STATUS, 0xFE, Width::Word);
        bus.write(CONTROL, 0x30, Width::Word);
        assert_eq!((bus.read(STATUS, Width::Word), intc.lock().unwrap().line(IRQ)), (0, false));
        bus.write(CONTROL, 0x31, Width::Word);
        assert_eq!((bus.read(STATUS, Width::Word), intc.lock().unwrap().line(IRQ)), (SILENCE, true));
        bus.write(STATUS, SILENCE, Width::Word);
        bus.write(CONTROL, 0, Width::Word);
        assert_eq!((bus.read(STATUS, Width::Word), intc.lock().unwrap().line(IRQ)), (0, false));
    }
}
