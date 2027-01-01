//! Display controller at PA 0x20022200 and the panel behind it, whose size and ID come from the
//! profile.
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
//! the panel's ID; the driver wants none of 0, 0xFF and the command itself there (0xF0222774), or
//! the display's self-test fails (0xF04794A8) \[M\]. 0x28 and 0x29 switch the display off and
//! on: the memory keeps its content, and goes on taking pixels. The other commands have no
//! effect here, and read as 0.
//!
//! The "Power saver" of mcusw 07.15, which later versions do not have, leaves the display on while
//! the phone sleeps: 0x30 sets the rows of a strip with the time, 0x12 shows that strip alone,
//! and 0x39 leaves 1 bit of each colour. 0x13 and 0x38 undo the two \[M, DCS\].

use std::{borrow::Cow, sync::{Arc, Mutex}};

use nemu_core::{Component, Width};

use crate::{dma::DmaState, intc::IntcState, note, Board, MmioLog, PhysBus};

pub(crate) const BASE: u32 = 0x2002_2200;
pub(crate) const SIZE: u32 = 0x20;
pub(crate) const DATA: u32 = BASE + 0x10;

const READY: u32 = 1 << 3;
const IS_DATA: u32 = 1 << 18;
const COUNT: u32 = IS_DATA - 1;

const SET_COLUMNS: u8 = 0x2A;
const SET_ROWS: u8 = 0x2B;
const WRITE_PIXELS: u8 = 0x2C;
const DISPLAY_OFF: u8 = 0x28;
const DISPLAY_ON: u8 = 0x29;
const PARTIAL_ON: u8 = 0x12;
const PARTIAL_OFF: u8 = 0x13;
const PARTIAL_ROWS: u8 = 0x30;
const IDLE_OFF: u8 = 0x38;
const IDLE_ON: u8 = 0x39;

/// The first of the three commands that read the ID \[H, DCS manufacturers' use\].
const READ_ID1: u8 = 0xDA;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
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
    /// Memory of the panel: rows of RGB, one byte each.
    pub frame: Vec<u8>,
    /// The firmware has switched the display on, which it is not after a reset \[H, DCS\].
    pub on: bool,
    /// Width and height.
    size: [usize; 2],
    id: [u8; 3],
    byte_cycles: u64,
    /// Bytes of pixel data received so far, and one for each command that changes what is shown.
    pub received: u64,
    /// First and last row that partial mode shows.
    // Not in snapshots, for their format is fixed: the firmware sends these three again and again while
    // it sleeps. They belong in the next format.
    #[serde(skip)]
    strip: (usize, usize),
    #[serde(skip)]
    partial: bool,
    /// Only the top bit of each colour counts.
    #[serde(skip)]
    idle: bool,
}

impl LcdState {
    pub(crate) fn new(board: &Board) -> Self {
        let panel = &board.panel;
        let [width, height] = panel.size;
        LcdState {
            transfer: 0,
            left: 0,
            reads: 0,
            command: 0,
            params: Vec::new(),
            columns: (0, width - 1),
            rows: (0, height - 1),
            at: 0,
            frame: vec![0; width * height * 3],
            on: false,
            size: panel.size,
            id: panel.id,
            byte_cycles: panel.byte_cycles,
            received: 0,
            strip: (0, height - 1),
            partial: false,
            idle: false,
        }
    }

    /// What the panel shows while it is on.
    pub fn picture(&self) -> Cow<'_, [u8]> {
        if !self.partial && !self.idle {
            return Cow::Borrowed(&self.frame);
        }
        let (first, last) = self.strip;
        let shown = |row| !self.partial || if first <= last { (first..=last).contains(&row) } else { row >= first || row <= last };
        let stride = self.size[0] * 3;
        let level = |byte: u8| if self.idle { if byte < 0x80 { 0 } else { 0xFF } } else { byte };
        Cow::Owned(self.frame.iter().enumerate().map(|(i, &byte)| if shown(i / stride) { level(byte) } else { 0 }).collect())
    }

    /// Bytes that arrive at the panel.
    fn send(&mut self, bytes: &[u8]) {
        if self.transfer & IS_DATA == 0 {
            self.command = bytes[0];
            match self.command {
                DISPLAY_OFF => self.on = false,
                DISPLAY_ON => self.on = true,
                PARTIAL_ON | PARTIAL_OFF => self.partial = self.command == PARTIAL_ON,
                IDLE_ON | IDLE_OFF => self.idle = self.command == IDLE_ON,
                _ => {}
            }
            self.received += u64::from(matches!(self.command, PARTIAL_ON | PARTIAL_OFF | IDLE_ON | IDLE_OFF));
            self.params.clear();
            self.at = 0;
            return;
        }
        match self.command {
            SET_COLUMNS | SET_ROWS | PARTIAL_ROWS => {
                self.params.extend(bytes);
                if let [a, b, c, d] = self.params[..] {
                    let range = (usize::from(a) << 8 | usize::from(b), usize::from(c) << 8 | usize::from(d));
                    match self.command {
                        SET_COLUMNS => self.columns = range,
                        SET_ROWS => self.rows = range,
                        _ => {
                            self.strip = range;
                            self.received += 1;
                        }
                    }
                }
            }
            WRITE_PIXELS => {
                let [width, height] = self.size;
                let stride = (self.columns.1 + 1).saturating_sub(self.columns.0) * 3;
                let mut left = bytes;
                while stride > 0 && !left.is_empty() {
                    let (row, x) = (self.rows.0 + self.at / stride, self.columns.0 * 3 + self.at % stride);
                    let (part, rest) = left.split_at(left.len().min(stride - self.at % stride));
                    if row <= self.rows.1.min(height - 1) && x < width * 3 {
                        let part = &part[..part.len().min(width * 3 - x)];
                        self.frame[row * width * 3 + x..][..part.len()].copy_from_slice(part);
                    }
                    self.at += part.len();
                    left = rest;
                }
                self.received += bytes.len() as u64;
            }
            _ => {}
        }
    }

    /// Next byte from the panel. The first one is a dummy.
    fn receive(&mut self) -> u8 {
        self.reads += 1;
        let id = self.id.get(usize::from(self.command.wrapping_sub(READ_ID1)));
        id.copied().filter(|_| self.reads == 2).unwrap_or(0)
    }

    /// Take what the DMA controller moves to the panel.
    pub(crate) fn poll(&mut self, now: u64, dma: &mut DmaState, bus: &mut PhysBus, intc: &mut IntcState) {
        for (_, bytes) in dma.run_to(DATA, self.byte_cycles, now, bus, intc) {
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
        let mut l = Lcd { state: Arc::new(Mutex::new(LcdState::new(&Board::rm561()))), log: Default::default() };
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
    fn the_firmware_switches_the_display_on_and_off() {
        let state = Arc::new(Mutex::new(LcdState::new(&Board::rm561())));
        let mut l = Lcd { state: state.clone(), log: Default::default() };
        let mut after = |kind, byte| {
            send(&mut l, kind, &[byte]);
            state.lock().unwrap().on
        };
        assert_eq!([after(0, 0x11), after(0, 0x29), after(IS_DATA, 0x28), after(0, 0x28)], [false, true, true, false]);
    }

    /// As mcusw 07.15 does it when its "Power saver" starts.
    #[test]
    fn a_sleeping_phone_shows_a_strip_in_few_colours() {
        let state = Arc::new(Mutex::new(LcdState::new(&Board::rm561())));
        let mut l = Lcd { state: state.clone(), log: Default::default() };
        state.lock().unwrap().frame.fill(0x90);
        let rows = |state: &Mutex<LcdState>| {
            let state = state.lock().unwrap();
            [0x2F, 0x30, 0x5F, 0x60].map(|row| state.picture()[row * 240 * 3])
        };
        send(&mut l, 0, &[PARTIAL_ROWS]);
        send(&mut l, IS_DATA, &[0, 0x30, 0, 0x5F]);
        assert_eq!(rows(&state), [0x90; 4]);
        let before = state.lock().unwrap().received;
        send(&mut l, 0, &[PARTIAL_ON]);
        send(&mut l, 0, &[IDLE_ON]);
        assert_eq!(rows(&state), [0, 0xFF, 0xFF, 0]);
        assert_ne!(state.lock().unwrap().received, before, "the picture is another one");
        send(&mut l, 0, &[PARTIAL_OFF]);
        send(&mut l, 0, &[IDLE_OFF]);
        assert_eq!(rows(&state), [0x90; 4]);
    }

    #[test]
    fn pixels_fill_the_window_row_by_row() {
        let state = Arc::new(Mutex::new(LcdState::new(&Board::rm561())));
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
        let row = |y: usize| &s.frame[(y * 240 + 0xEC) * 3..(y + 1) * 240 * 3];
        assert_eq!(row(318), [0, 0, 0, 1, 2, 3, 4, 5, 6, 0, 0, 0]);
        assert_eq!(row(319), [0, 0, 0, 7, 8, 9, 10, 11, 12, 0, 0, 0]);
    }
}
