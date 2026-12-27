//! Display controller at PA 0x20022200 and the 240x320 panel behind it.
//!
//! Registers, from the driver in mcusw 09.98 (0xF021FA24..0xF021FC0C) \[M\]:
//!
//! | Offset | Meaning |
//! |---|---|
//! | `+0x04` | transfer: bits 0 to 17 = bytes - 1, bit 18 = data (else a command) |
//! | `+0x08` | status, bit 3 = ready |
//! | `+0x0C`, `+0x14` | word format; the driver sets a byte swap, so that the byte at the lowest address goes out first |
//! | `+0x10` | data, by the CPU or by DMA channel 0; when read, a dummy and then the panel's answer (0xF021FAB8) |
//!
//! The panel takes MIPI DCS commands \[H\]: 0x2A and 0x2B set the window, 0x2C
//! writes pixels to it. The firmware sets pixel format 6 and sends 3 bytes for each
//! pixel \[M\], red first as DCS has it for address mode 0 \[H\]. 0xDA to 0xDC read
//! the panel's ID. The other commands have no effect here, and read as 0.

use std::sync::{Arc, Mutex};

use nemu_core::{Component, Width};

use crate::{dma::DmaState, intc::IntcState, note, MmioLog, PhysBus, CPU_HZ};

pub(crate) const BASE: u32 = 0x2002_2200;
pub(crate) const SIZE: u32 = 0x20;
pub(crate) const DATA: u32 = BASE + 0x10;

pub const WIDTH: usize = 240;
pub const HEIGHT: usize = 320;

const READY: u32 = 1 << 3;
const IS_DATA: u32 = 1 << 18;
const COUNT: u32 = IS_DATA - 1;

const SET_COLUMNS: u8 = 0x2A;
const SET_ROWS: u8 = 0x2B;
const WRITE_PIXELS: u8 = 0x2C;

/// The first of the three commands that read the ID \[H, DCS manufacturers' use\].
const READ_ID1: u8 = 0xDA;
/// What they return. The driver wants none of 0, 0xFF and the command itself
/// (0xF0222774); otherwise the display's self-test fails (0xF04794A8) \[M\]. Its
/// table at 0xF0E2A160 knows 98 panels. Which one the 2700 has is unknown. This
/// entry (1, any, 0x52) gets the same start sequence as an unknown panel, and
/// the second byte is free \[I\].
const ID: [u8; 3] = [0x01, 0x80, 0x52];

/// 100 ns per byte, 23 ms for a frame \[I\]. The driver gives up after 80 ms
/// ("QVGA LCD DMA TIMEOUT!!!") \[M\].
const BYTE_INSNS: u64 = (CPU_HZ / 10_000_000) as u64;

pub struct LcdState {
    transfer: u32,
    /// Bytes of the transfer that the CPU still has to write.
    left: usize,
    /// Reads of the data register since the transfer started.
    reads: u32,
    command: u8,
    params: Vec<u8>,
    /// First and last column and row of the window.
    columns: (usize, usize),
    rows: (usize, usize),
    /// Next byte of pixel data in the window.
    at: usize,
    /// What the panel shows: rows of RGB, one byte each.
    pub frame: Vec<u8>,
    /// Bytes of pixel data received so far.
    pub received: u64,
}

impl Default for LcdState {
    fn default() -> Self {
        LcdState {
            transfer: 0,
            left: 0,
            reads: 0,
            command: 0,
            params: Vec::new(),
            columns: (0, WIDTH - 1),
            rows: (0, HEIGHT - 1),
            at: 0,
            frame: vec![0; WIDTH * HEIGHT * 3],
            received: 0,
        }
    }
}

impl LcdState {
    /// Bytes that arrive at the panel.
    fn send(&mut self, bytes: &[u8]) {
        if self.transfer & IS_DATA == 0 {
            self.command = bytes[0];
            self.params.clear();
            self.at = 0;
            return;
        }
        match self.command {
            SET_COLUMNS | SET_ROWS => {
                self.params.extend(bytes);
                if let [a, b, c, d] = self.params[..] {
                    let range = (usize::from(a) << 8 | usize::from(b), usize::from(c) << 8 | usize::from(d));
                    *if self.command == SET_COLUMNS { &mut self.columns } else { &mut self.rows } = range;
                }
            }
            WRITE_PIXELS => {
                let stride = (self.columns.1 + 1).saturating_sub(self.columns.0) * 3;
                for &b in bytes {
                    if stride == 0 {
                        break;
                    }
                    let (row, x) = (self.rows.0 + self.at / stride, self.columns.0 * 3 + self.at % stride);
                    if row <= self.rows.1.min(HEIGHT - 1) && x < WIDTH * 3 {
                        self.frame[row * WIDTH * 3 + x] = b;
                    }
                    self.at += 1;
                }
                self.received += bytes.len() as u64;
            }
            _ => {}
        }
    }

    /// Next byte from the panel. The first one is a dummy.
    fn receive(&mut self) -> u8 {
        self.reads += 1;
        let id = ID.get(usize::from(self.command.wrapping_sub(READ_ID1)));
        id.copied().filter(|_| self.reads == 2).unwrap_or(0)
    }

    /// Take what the DMA controller moves to the panel.
    pub(crate) fn poll(&mut self, now: u64, dma: &mut DmaState, bus: &mut PhysBus, intc: &mut IntcState) {
        for (_, bytes) in dma.run_to(DATA, BYTE_INSNS, now, bus, intc) {
            self.send(&bytes);
        }
    }
}

/// Register file of the controller.
pub(crate) struct Lcd {
    pub state: Arc<Mutex<LcdState>>,
    pub log: MmioLog,
}

impl Component for Lcd {
    fn read(&mut self, offset: u32, _: Width) -> u32 {
        match offset {
            // transfers by the CPU finish at once
            0x08 => READY,
            0x10 => self.state.lock().unwrap().receive().into(),
            _ => {
                note(&self.log, BASE + offset, false, 0, "lcd");
                0
            }
        }
    }

    fn write(&mut self, offset: u32, value: u32, _: Width) {
        let mut s = self.state.lock().unwrap();
        match offset {
            0x04 => {
                s.transfer = value;
                s.reads = 0;
                s.left = (value & COUNT) as usize + 1;
            }
            0x08 => {}
            0x10 => {
                let n = s.left.min(4);
                s.left -= n;
                if n > 0 {
                    s.send(&value.to_le_bytes()[..n]);
                }
            }
            _ => note(&self.log, BASE + offset, true, value, "lcd"),
        }
    }

    fn name(&self) -> &str {
        "lcd"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the driver does it: count and kind first, then words with the first
    /// byte lowest.
    fn send(l: &mut Lcd, kind: u32, bytes: &[u8]) {
        l.write(0x04, 0x0550_0000 | kind | (bytes.len() as u32 - 1), Width::Word);
        for word in bytes.chunks(4) {
            let mut w = [0xAA; 4]; // what lies behind the last byte does not count
            w[..word.len()].copy_from_slice(word);
            l.write(0x10, u32::from_le_bytes(w), Width::Word);
        }
    }

    /// As 0xF022264C does it, with the driver's own check.
    #[test]
    fn the_id_passes_the_drivers_check() {
        let mut l = Lcd { state: Default::default(), log: Default::default() };
        for command in [0xDA, 0xDB, 0xDC] {
            send(&mut l, 0, &[command]);
            l.write(0x04, 0x0BB4_0000, Width::Word);
            l.read(0x10, Width::Word);
            let id = l.read(0x10, Width::Word);
            assert!(![0, u32::from(command), 0xFF].contains(&id), "{command:X}: {id:X}");
        }
        // status, not modelled
        send(&mut l, 0, &[0x0F]);
        l.write(0x04, 0x0BB4_0000, Width::Word);
        assert_eq!([l.read(0x10, Width::Word), l.read(0x10, Width::Word)], [0, 0]);
    }

    #[test]
    fn pixels_fill_the_window_row_by_row() {
        let state = Arc::new(Mutex::new(LcdState::default()));
        let mut l = Lcd { state: state.clone(), log: Default::default() };
        for (command, range) in [(SET_ROWS, [1, 0x3E, 1, 0x3F]), (SET_COLUMNS, [0, 0xED, 0, 0xEE])] {
            send(&mut l, 0, &[command]);
            send(&mut l, IS_DATA, &range);
        }
        send(&mut l, 0, &[WRITE_PIXELS]);
        // two transfers of one write, and three bytes that do not fit
        send(&mut l, IS_DATA, &[1, 2, 3, 4, 5]);
        send(&mut l, IS_DATA, &[6, 7, 8, 9, 10, 11, 12, 13, 14, 15]);
        let s = state.lock().unwrap();
        let row = |y: usize| &s.frame[(y * WIDTH + 0xEC) * 3..(y + 1) * WIDTH * 3];
        assert_eq!(row(318), [0, 0, 0, 1, 2, 3, 4, 5, 6, 0, 0, 0]);
        assert_eq!(row(319), [0, 0, 0, 7, 8, 9, 10, 11, 12, 0, 0, 0]);
    }
}
