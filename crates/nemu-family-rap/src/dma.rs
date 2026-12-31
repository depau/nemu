//! DMA controller at PA 0x20040780, as far as the Bluetooth UART, the display, the
//! memory card and USB use it.
//!
//! Register map from the driver in mcusw 09.98 \[M\]. It has two kinds of
//! channel:
//!
//! **Six one-shot channels** (0xF03D2DEE start, 0xF03D2C68 completion) at
//! `0x20040C00 + 0x400 * n`, interrupt lines 0 to 5:
//!
//! | Offset | Meaning |
//! |---|---|
//! | `+0x08` | nonzero starts; the driver writes 0 to stop and polls for 0 |
//! | `+0x0C`, `+0x10` | first bytes of an unaligned source: a word, and how many of its upper bits count |
//! | `+0x14` | source, physical |
//! | `+0x1C` | source width in bits |
//! | `+0x20` | destination, physical |
//! | `+0x28` | destination width in bits |
//! | `+0x2C` | number of units of the device's width - 1 |
//!
//! **Four ring channels** (0xF03D30B4 setup, 0xF03D33EE read), one word per
//! channel in each row, lines 6 to 9:
//!
//! | PA | Meaning |
//! |---|---|
//! | `0x20042440` | mode: 0 off, 1 to the device, 2 from the device |
//! | `0x20042480` | free units; the line is up while this is below the threshold |
//! | `0x200424C0` | the driver writes how many units it took out |
//! | `0x20042540` | unit size in bytes |
//! | `0x200425C0` | device data register, physical |
//! | `0x20042600`, `0x20042680` | buffer and its size in units |
//! | `0x200426C0` | position of the next unit |
//! | `0x20042700` | threshold |
//!
//! Which device a one-shot channel serves is only visible in its addresses.
//! Channels that touch another device are logged and never complete.

use std::sync::{Arc, Mutex};

use nemu_core::{Component, Width};

use crate::{bluetooth, camera, intc::IntcState, lcd, mmc, note, udc, MmioLog, PhysBus};

pub(crate) const BASE: u32 = 0x2004_0780;
pub(crate) const SIZE: u32 = 0x2080;
const ONE_SHOT: u32 = 0x480;
const RING: u32 = 0x1C80;
/// Interrupt line of the first ring channel.
const RING_IRQ: u32 = 6;

// words of a one-shot channel
const START: usize = 2;
const HEAD: usize = 3;
const HEAD_BITS: usize = 4;
const SOURCE: usize = 5;
const SOURCE_BITS: usize = 7;
const DEST: usize = 8;
const DEST_BITS: usize = 10;
const COUNT: usize = 11;

// rows of the ring channels, 0x40 bytes each
const MODE: usize = 1;
const FREE: usize = 2;
const TAKEN: usize = 3;
const DEVICE: usize = 7;
const BUFFER: usize = 8;
const LENGTH: usize = 10;
const POSITION: usize = 11;
const THRESHOLD: usize = 12;
const FROM_DEVICE: u32 = 2;

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct DmaState {
    one_shot: [[u32; 16]; 6],
    ring: [[u32; 4]; 14],
    /// One-shot channels that were started and have not run yet.
    started: [bool; 6],
    /// When the one-shot channels that are running will have moved their last byte.
    done_at: [Option<u64>; 6],
}

impl DmaState {
    /// The channels that are in use, for a log.
    pub(crate) fn describe(&self) -> String {
        let one_shot = self.one_shot.iter().enumerate().filter(|(_, r)| r.iter().any(|&v| v != 0));
        let one_shot = one_shot.map(|(n, r)| format!("  DMA {n}: started {} done at {:?} {r:x?}\n", self.started[n], self.done_at[n]));
        let ring = self.ring.iter().enumerate().map(|(row, r)| format!(" {row}:{r:x?}"));
        one_shot.collect::<String>() + "  rings" + &ring.collect::<String>()
    }

    fn ring_irqs(&self, intc: &mut IntcState) {
        for n in 0..4 {
            let on = self.ring[MODE][n] == FROM_DEVICE && self.ring[FREE][n] < self.ring[THRESHOLD][n];
            intc.set_line(RING_IRQ + n as u32, on);
        }
    }

    /// Finish the transfers that are due, start new ones to `device` and return
    /// their bytes, with the time at which the last one is out.
    pub(crate) fn run_to(
        &mut self,
        device: u32,
        byte_insns: u64,
        now: u64,
        bus: &mut PhysBus,
        intc: &mut IntcState,
    ) -> Vec<(u64, Vec<u8>)> {
        let mut sent = Vec::new();
        for n in 0..self.one_shot.len() {
            if self.done_at[n].is_some_and(|t| t <= now) {
                self.done_at[n] = None;
                intc.set_line(n as u32, true);
            }
            let r = &self.one_shot[n];
            if !self.started[n] || r[DEST] != device {
                continue;
            }
            self.started[n] = false;
            let head = (r[HEAD_BITS] / 8).min(4) as usize;
            let len = (r[COUNT] as usize + 1) * r[DEST_BITS] as usize / 8;
            let mut bytes = r[HEAD].to_le_bytes()[4 - head..].to_vec();
            bytes.truncate(len);
            let complete = bus.copy_memory(r[SOURCE], len - bytes.len(), &mut bytes);
            let done = now + len as u64 * byte_insns;
            self.done_at[n] = Some(done);
            sent.extend(complete.then_some((done, bytes)));
        }
        sent
    }

    /// Take the next `count` bytes from the one-shot channel that brings `device` data. `None`
    /// if there is no such channel, or it has less. The channel stays open until all is taken.
    pub(crate) fn take(&mut self, device: u32, count: usize, bus: &mut PhysBus, intc: &mut IntcState) -> Option<Vec<u8>> {
        let n = (0..self.one_shot.len()).find(|&n| self.started[n] && self.one_shot[n][DEST] == device)?;
        let r = &mut self.one_shot[n];
        let unit = (r[DEST_BITS] / 8).max(1) as usize;
        let units = count.div_ceil(unit);
        if units > r[COUNT] as usize + 1 {
            return None;
        }
        let head = (r[HEAD_BITS] / 8).min(4) as usize;
        let mut bytes = r[HEAD].to_le_bytes()[4 - head..].to_vec();
        bytes.truncate(count);
        if !bus.copy_memory(r[SOURCE], count - bytes.len(), &mut bytes) {
            return None;
        }
        r[HEAD_BITS] = 8 * head.saturating_sub(count) as u32;
        r[SOURCE] += count.saturating_sub(head) as u32;
        if units > r[COUNT] as usize {
            r[COUNT] = 0;
            self.started[n] = false;
            intc.set_line(n as u32, true);
        } else {
            r[COUNT] -= units as u32;
        }
        Some(bytes)
    }

    /// Is a one-shot channel open that takes data from `device`?
    pub(crate) fn listens(&self, device: u32) -> bool {
        (0..self.one_shot.len()).any(|n| self.started[n] && self.one_shot[n][SOURCE] == device)
    }

    /// Give the one-shot channel that waits for `device` what fits of `bytes`, and return how
    /// many it took. If the device has no more, the channel stays open; its count then says how
    /// much is missing (0xF03D3098).
    pub(crate) fn run_from(&mut self, device: u32, bytes: &[u8], bus: &mut PhysBus, intc: &mut IntcState) -> usize {
        let waits = |&n: &usize| self.started[n] && self.one_shot[n][SOURCE] == device;
        let Some(n) = (0..self.one_shot.len()).find(waits) else {
            return 0;
        };
        let r = &mut self.one_shot[n];
        let unit = (r[SOURCE_BITS] as usize / 8).max(1);
        let units = bytes.len().div_ceil(unit).min(r[COUNT] as usize + 1);
        let len = bytes.len().min(units * unit);
        if !bus.store_ram_block(r[DEST], &bytes[..len]) {
            return 0; // like a target nothing answers at: it never completes
        }
        r[DEST] += len as u32;
        if units > r[COUNT] as usize {
            r[COUNT] = 0;
            self.started[n] = false;
            intc.set_line(n as u32, true);
        } else {
            r[COUNT] -= units as u32;
        }
        len
    }

    /// How many bytes the ring takes that listens to `device`; 0 if there is none.
    pub(crate) fn room(&self, device: u32) -> usize {
        let listens = |n: &usize| self.ring[MODE][*n] == FROM_DEVICE && self.ring[DEVICE][*n] == device;
        (0..4).find(listens).map_or(0, |n| self.ring[FREE][n] as usize)
    }

    /// Store `bytes` from `device` in the ring that listens to it. False if
    /// there is none, or no room: the device keeps them.
    pub(crate) fn receive(&mut self, device: u32, bytes: &[u8], bus: &mut PhysBus, intc: &mut IntcState) -> bool {
        let row = &mut self.ring;
        let Some(n) = (0..4).find(|&n| row[MODE][n] == FROM_DEVICE && row[DEVICE][n] == device) else {
            return false;
        };
        if (row[FREE][n] as usize) < bytes.len() {
            return false;
        }
        for &b in bytes {
            if !bus.store_ram(row[BUFFER][n].wrapping_add(row[POSITION][n]), b) {
                return false;
            }
            row[FREE][n] -= 1;
            row[POSITION][n] += 1;
            if row[POSITION][n] >= row[LENGTH][n] {
                row[POSITION][n] = 0;
            }
        }
        self.ring_irqs(intc);
        true
    }
}

/// Register file of the controller.
pub(crate) struct Dma {
    pub state: Arc<Mutex<DmaState>>,
    pub intc: Arc<Mutex<IntcState>>,
    pub log: MmioLog,
}

/// Row and channel of a ring register.
fn ring_at(offset: u32) -> Option<(usize, usize)> {
    let o = offset.checked_sub(RING)? as usize;
    (o / 0x40 < 14 && o % 0x40 < 0x10).then_some((o / 0x40, o % 0x40 / 4))
}

/// One-shot channel and word of a register.
fn one_shot_at(offset: u32) -> Option<(usize, usize)> {
    let o = offset.checked_sub(ONE_SHOT)? as usize;
    (o / 0x400 < 6 && o % 0x400 < 0x40).then_some((o / 0x400, o % 0x400 / 4))
}

impl Component for Dma {
    fn read(&mut self, offset: u32, _: Width) -> u32 {
        let s = self.state.lock().unwrap();
        match (one_shot_at(offset), ring_at(offset)) {
            (Some((n, word)), _) => s.one_shot[n][word],
            // Row 0 holds the abort command, polled until it reads 0.
            (_, Some((row, n))) if row > 0 => s.ring[row][n],
            _ => {
                note(&self.log, BASE + offset, false, 0, "dma");
                0
            }
        }
    }

    fn write(&mut self, offset: u32, value: u32, _: Width) {
        let mut s = self.state.lock().unwrap();
        let mut intc = self.intc.lock().unwrap();
        if let Some((n, word)) = one_shot_at(offset) {
            s.one_shot[n][word] = value;
            if word == START {
                s.started[n] = value != 0;
                s.done_at[n] = None;
                intc.set_line(n as u32, false);
                let (source, dest) = (s.one_shot[n][SOURCE], s.one_shot[n][DEST]);
                let known = [bluetooth::TX_DATA, lcd::DATA, mmc::DATA, udc::DATA].contains(&dest)
                    || [mmc::DATA, udc::DATA, camera::DATA].contains(&source);
                if value != 0 && !known {
                    let register = BASE + offset + 4 * (DEST - START) as u32;
                    note(&self.log, register, true, dest, "dma, never completes");
                }
            }
        } else if let Some((row, n)) = ring_at(offset).filter(|r| r.0 > 0) {
            if row == TAKEN {
                s.ring[FREE][n] = s.ring[FREE][n].wrapping_add(value);
            } else {
                s.ring[row][n] = value;
            }
            s.ring_irqs(&mut intc);
        } else {
            note(&self.log, BASE + offset, true, value, "dma");
        }
    }

    fn name(&self) -> &str {
        "dma"
    }
}
