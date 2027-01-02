//! Infrared port at PA 0x20030000, which the 5300 has \[H, its driver around 0xF0A7D258, 07.20\]:
//! the speeds 2400 to 115200, pulses of 3/16 bit. The receiver is at +0, the transmitter at +0x100,
//! both with the same layout, and the switches of the two at +0x208 and +0x20C. Nothing is in
//! sight of it: nothing arrives, and what is sent is gone at once.
//!
//! | Offset | Receiver | Transmitter |
//! |---|---|---|
//! | 0x04 | 1 = on | 1 = on |
//! | 0x1C, 0x28 | | 0 = idle; the driver stops the phone if it is not after the setup |
//! | 0x20 | | 7 after the setup, read back before each block |
//! | 0x24 | | a byte to send |
//! | 0x2C | how many bytes wait, below 0x20 | |
//! | 0x30, 0x34 | a byte and how it came | |
//!
//! Everything else keeps what was written.

use std::collections::BTreeMap;

use nemu_core::{Component, Width};

pub(crate) const BASE: u32 = 0x2003_0000;
pub(crate) const SIZE: u32 = 0x300;

/// What the hardware says by itself: with nothing in sight always 0.
const STATUS: [u32; 5] = [0x2C, 0x30, 0x34, 0x11C, 0x128];

// ponytail: not in snapshots yet, a 5300 that goes back to one sets infrared up again only at its next start
#[derive(Default)]
pub(crate) struct Irda {
    registers: BTreeMap<u32, u32>,
}

impl Component for Irda {
    fn read(&mut self, offset: u32, _: Width) -> u32 {
        self.registers.get(&offset).copied().unwrap_or(0)
    }

    fn write(&mut self, offset: u32, value: u32, _: Width) {
        if !STATUS.contains(&offset) {
            self.registers.insert(offset, value);
        }
    }

    fn name(&self) -> &str {
        "irda"
    }
}
