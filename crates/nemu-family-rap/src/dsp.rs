//! The DSP as the boot sees it: a start bit and the message link the firmware
//! calls MDI. No DSP code runs here.
//!
//! The link is two rings in IRAM and a doorbell block, from the driver in
//! mcusw 09.98 (0xF0453A02..0xF04546D8, 0xF03D34E0) \[M\]:
//!
//! | PA | Meaning |
//! |---|---|
//! | `0x20032D18` | write 1: start the DSP (0xF0454404) |
//! | `0x20040284` | doorbell to the DSP: 0x01 message sent, 0x04 message taken, 0x10 link line seen |
//! | `0x20040288` | write 1 to clear a line: 0x02 = 19, 0x08 = 21, 0x20 = 23 |
//! | `0x08003800` | ring to the DSP: header word, then 16 cells of 16 bytes |
//! | `0x08003C00` | ring from the DSP, same layout |
//!
//! Each side writes only its own ring. The low half of a header counts the cells
//! written to that ring, the high half the cells its owner has read from the
//! *other* one; both run from 0 to 31. A line stays up until it is cleared.
//!
//! | Line | Meaning |
//! |---|---|
//! | 19 | the DSP sent a message |
//! | 21 | room again in the ring to the DSP; never raised, nemu empties it at once |
//! | 23 | twice after the start: the boot code runs, then the rings may be set up |
//!
//! Bytes 10 and 11 of a cell are its kind:
//!
//! | Bytes | Meaning |
//! |---|---|
//! | 1, 0x18 | first message after the start: size and address of the shared memory |
//! | 0, 0x04 | ISI message of up to 14 bytes: bytes 0 to 9 and 12 to 15 |
//! | 0, 0x06 | longer one: bytes 0 to 9, and in 12 to 15 its DSP address |
//! | 2, 0x19 | give up to three such buffers back; byte 8 tells which words count |
//!
//! An ISI message is medium, receiving device, sending device, resource, length
//! after byte 5 (big-endian), receiving object, sending object, then the payload.
//!
//! # Sound and vibration
//!
//! Both go to resource 0xF3 of the DSP \[M\]; [`Message::output`] reads them.
//!
//! | Payload, big-endian | Meaning |
//! |---|---|
//! | `01 00`, flags, level, 4 frequencies, 8 bytes | tone (0xF02AFAC8); flags 0 = silence. A frequency is in 1/4 Hz, at most 4000 Hz (0xF02AFA94) |
//! | phase, `24 00 01 00 0E 00 08 00`, on, level | vibra motor (0xF0119E20); level is signed, 0x7FFF = 100 %, below 0 = brake |
//!
//! A tune (AAC, MIDI) takes another way: samples in the shared memory. The DSP
//! names the places in a table at the start of the IRAM, which the firmware reads
//! when a tune starts (0xF045404A) \[M\]. nemu's DSP offers none, so tunes are silent
//! and not logged.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use nemu_core::Component;

use crate::{intc::IntcState, note, MmioLog, PhysBus, TimersState, CPU_HZ};

pub(crate) const START: u32 = 0x2003_2D18;
/// Base of the doorbell block.
pub(crate) const MDI_BASE: u32 = 0x2004_0280;
const DOORBELL: u32 = MDI_BASE + 0x04;
const CLEAR: u32 = MDI_BASE + 0x08;

const BELL_SENT: u32 = 0x01;
const BELL_LINK: u32 = 0x10;

const MESSAGE: u32 = 0x02;
const LINK: u32 = 0x20;
/// Bits of the clear register and their interrupt lines \[M\].
const LINES: [(u32, u32); 2] = [(MESSAGE, 19), (LINK, 23)];

/// The rings, at fixed offsets in the 16 KB of IRAM (0xF04542DE) \[M\].
const TO_DSP: u32 = 0x0800_3800;
const FROM_DSP: u32 = 0x0800_3C00;
const CELLS: u32 = 16;
/// Table of the places in the shared memory: version, number of entries, then 8 bytes
/// for each. The firmware takes "not found" (0xF04540A4) \[M\].
const TABLE: u32 = 0x0800_0000;
/// The DSP sees SDRAM this much lower than the CPU (0xF0453C76) \[M\].
const DSP_OFFSET: u32 = 0x1000_0000;

/// The device number of the DSP on medium 0x12, the MDI link (0xF04535CA) \[M\].
const DEVICE: u8 = 0x7C;
const MEDIUM: u8 = 0x12;
/// Resource of the alive poll (0xF0456070) \[M\].
const ALIVE: u8 = 0xDA;
/// Resource of the DSP's side of the MTC, the phone's mode server (0xF044A9B0) \[M\].
const MODE: u8 = 0xE6;
/// Resource of the DSP's audio side (0xF02AFAC8, 0xF0119E20) \[M\].
const AUDIO: u8 = 0xF3;

/// Time the DSP takes to start, for each step of the link setup, and to answer
/// \[I\]. It must not be 0: the handlers clear their line at the end.
const DELAY_INSNS: u64 = CPU_HZ as u64 / 1000;

type Cell = [u8; 16];

/// One ISI message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub icount: u64,
    pub to_dsp: bool,
    pub bytes: Vec<u8>,
}

impl std::fmt::Display for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: resource 0x{:02X}:", if self.to_dsp { "to DSP  " } else { "from DSP" }, self.bytes[3])?;
        let shown = self.bytes.len().min(24);
        for b in &self.bytes[..shown] {
            write!(f, " {b:02X}")?;
        }
        if shown < self.bytes.len() {
            write!(f, " ... {} bytes", self.bytes.len())?;
        }
        if self.to_dsp && answer(&self.bytes).is_none() {
            write!(f, ", no answer")?;
        }
        write!(f, ", icount {}", self.icount)
    }
}

/// What a message makes the phone do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// Up to four frequencies in 1/4 Hz, 0 = unused; all 0 = silence. The unit of the
    /// level is unknown.
    Tone { level: u16, quarter_hz: [u16; 4] },
    /// Drive of the vibra motor, 0x7FFF = 100 %. Below 0 it brakes.
    Vibra { level: i16 },
}

impl Output {
    fn is_off(&self) -> bool {
        matches!(self, Output::Tone { quarter_hz: [0, 0, 0, 0], .. } | Output::Vibra { level: 0 })
    }
}

impl Message {
    pub fn output(&self) -> Option<Output> {
        match *self.bytes {
            [MEDIUM, DEVICE, _, AUDIO, 0, 0x18, _, _, 1, 0, _, _, l0, l1, a0, a1, b0, b1, c0, c1, d0, d1, ..] => {
                Some(Output::Tone {
                    level: u16::from_be_bytes([l0, l1]),
                    quarter_hz: [[a0, a1], [b0, b1], [c0, c1], [d0, d1]].map(u16::from_be_bytes),
                })
            }
            [MEDIUM, DEVICE, _, AUDIO, 0, 0x0E, _, _, _, 0x24, 0, 1, 0, 0x0E, 0, 8, 0, _, l0, l1] => {
                Some(Output::Vibra { level: i16::from_be_bytes([l0, l1]) })
            }
            _ => None,
        }
    }
}

/// A tone or a drive of the motor, until the next one of its kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub icount: u64,
    /// In instructions; `None` = still on.
    pub duration: Option<u64>,
    pub output: Output,
}

impl std::fmt::Display for Event {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.output {
            Output::Tone { level, quarter_hz } => {
                let hz: Vec<_> = quarter_hz.iter().filter(|&&q| q != 0).map(|&q| f32::from(q) / 4.0).collect();
                write!(f, "tone: {hz:?} Hz, level 0x{level:04X}")?;
            }
            Output::Vibra { level } => write!(f, "vibra: {:+.0} %", f32::from(level) / 327.67)?,
        }
        match self.duration {
            Some(d) => write!(f, ", {} ms", d * 1000 / CPU_HZ as u64)?,
            None => write!(f, ", still on")?,
        }
        write!(f, ", icount {}", self.icount)
    }
}

/// What the DSP sends back.
fn answer(message: &[u8]) -> Option<Vec<u8>> {
    match *message {
        // The alive poll. The firmware waits for a message with this medium and
        // resource (0xF04536AE) and resets with reason 9 without it [M].
        [MEDIUM, DEVICE, from, ALIVE, 0, 4, _, object, id, _] => {
            Some(vec![MEDIUM, from, DEVICE, ALIVE, 0, 4, object, 0, id, 0])
        }
        // Common message (0xF0) 0x15: the modem may transmit (1) or not (0). The
        // MTC waits up to 10 s for 0x16 with the same number and 0 = done
        // (0xF044B56A), and with it every change of mode [M].
        [MEDIUM, DEVICE, from, MODE, 0, 6, to, object, id, 0xF0, 0x15, _] => {
            Some(vec![MEDIUM, from, DEVICE, MODE, 0, 6, object, to, id, 0xF0, 0x16, 0])
        }
        _ => None,
    }
}

#[derive(Default)]
pub struct DspState {
    /// When line 23 goes up next.
    link_at: Option<u64>,
    /// The CPU rang for a message.
    rung: bool,
    /// Lines that are up, as bits of the clear register.
    raised: u32,
    outbox: VecDeque<(u64, Cell)>,
    /// Every ISI message so far, in order.
    pub messages: Vec<Message>,
}

impl DspState {
    /// The tones and vibrations in [`DspState::messages`], in order.
    pub fn events(&self) -> Vec<Event> {
        let mut events: Vec<Event> = Vec::new();
        for m in &self.messages {
            let Some(output) = m.output() else { continue };
            let kind = std::mem::discriminant(&output);
            if let Some(last) = events.iter_mut().rfind(|e| std::mem::discriminant(&e.output) == kind) {
                last.duration.get_or_insert(m.icount - last.icount);
            }
            if !output.is_off() {
                events.push(Event { icount: m.icount, duration: None, output });
            }
        }
        events
    }

    fn update_irq(&self, intc: &mut IntcState) {
        for (bit, line) in LINES {
            intc.set_line(line, self.raised & bit != 0);
        }
    }

    /// Queue an ISI message of up to 14 bytes.
    // ponytail: longer ones need a buffer in the shared memory (0xF0454154).
    fn send(&mut self, at: u64, bytes: &[u8]) {
        let mut cell = [0; 16];
        let (head, tail) = bytes.split_at(bytes.len().min(10));
        cell[..head.len()].copy_from_slice(head);
        cell[11] = 0x04;
        cell[12..12 + tail.len()].copy_from_slice(tail);
        self.outbox.push_back((at, cell));
    }

    /// Take one cell from the CPU.
    fn take(&mut self, cell: Cell, now: u64, bus: &mut PhysBus) -> Option<()> {
        let len = u16::from_be_bytes([cell[4], cell[5]]) as usize + 6;
        let bytes: Vec<u8> = match (cell[10], cell[11]) {
            // The link is up. The firmware counts a device as present once a
            // message from it has come in (0xF04568FA) and gives this one 5 s.
            // Its own first message to it would come only after 33 s, so the DSP
            // must speak first [M]. That it says it is alive is a guess [I].
            (1, 0x18) => {
                self.send(now + DELAY_INSNS, &[MEDIUM, 0, DEVICE, ALIVE, 0, 4, 0, 0, 0, 0]);
                return Some(());
            }
            (0, 0x04) => cell[..10].iter().chain(&cell[12..]).copied().take(len).collect(),
            (0, 0x06) => {
                let address = u32::from_le_bytes(cell[12..].try_into().unwrap());
                let start = address.wrapping_add(DSP_OFFSET);
                let bytes = (0..len as u32).map(|i| bus.load_memory(start.wrapping_add(i))).collect::<Option<_>>()?;
                let mut free = [0; 16];
                free[..4].copy_from_slice(&address.to_le_bytes());
                free[8] = 1;
                free[10] = 2;
                free[11] = 0x19;
                self.outbox.push_back((now + DELAY_INSNS, free));
                bytes
            }
            _ => return None,
        };
        if let Some(a) = answer(&bytes) {
            self.send(now + DELAY_INSNS, &a);
        }
        self.messages.push(Message { icount: now, to_dsp: true, bytes });
        Some(())
    }

    /// Bring the DSP up to `now`: take what the CPU sent, deliver what is due.
    pub(crate) fn poll(&mut self, now: u64, bus: &mut PhysBus, intc: &mut IntcState) {
        if self.link_at.is_some_and(|t| t <= now) {
            self.link_at = None;
            self.raised |= LINK;
            // version 0, no entries
            for at in [TABLE, TABLE + 4] {
                bus.store(at, [0; 4]).ok();
            }
        }
        if std::mem::take(&mut self.rung) {
            while let Some(cell) = next_cell(bus) {
                if self.take(cell, now, bus).is_none() {
                    eprintln!("warning: dsp: message not understood: {cell:02X?}");
                }
            }
        }
        while self.outbox.front().is_some_and(|c| c.0 <= now && put_cell(bus, &c.1)) {
            let (_, cell) = self.outbox.pop_front().unwrap();
            self.raised |= MESSAGE;
            if cell[11] == 0x04 {
                let bytes = cell[..10].iter().chain(&cell[12..]).copied().take(cell[5] as usize + 6).collect();
                self.messages.push(Message { icount: now, to_dsp: false, bytes });
            }
        }
        self.update_irq(intc);
    }
}

/// Both halves of a ring header: cells written, cells read from the other ring.
fn header(bus: &mut PhysBus, ring: u32) -> Option<(u32, u32)> {
    let word = u32::from_le_bytes(bus.load(ring).ok()?);
    Some((word & 0x1F, word >> 16 & 0x1F))
}

fn set_header(bus: &mut PhysBus, (written, read): (u32, u32)) -> Option<()> {
    bus.store(FROM_DSP, (written | read << 16).to_le_bytes()).ok()
}

fn cell_at(ring: u32, count: u32) -> u32 {
    ring + 4 + count % CELLS * 16
}

/// Take the next cell the CPU wrote.
fn next_cell(bus: &mut PhysBus) -> Option<Cell> {
    let (sent, _) = header(bus, TO_DSP)?;
    let (written, read) = header(bus, FROM_DSP)?;
    if sent == read {
        return None;
    }
    let cell = bus.load(cell_at(TO_DSP, read)).ok()?;
    set_header(bus, (written, (read + 1) % 32))?;
    Some(cell)
}

/// Write a cell for the CPU; false if the ring is full.
fn put_cell(bus: &mut PhysBus, cell: &Cell) -> bool {
    let (Some((_, taken)), Some((written, read))) = (header(bus, TO_DSP), header(bus, FROM_DSP)) else {
        return false;
    };
    written.wrapping_sub(taken) % 32 < CELLS
        && (cell_at(FROM_DSP, written)..).zip(cell).all(|(at, &b)| bus.store_ram(at, b))
        && set_header(bus, ((written + 1) % 32, read)).is_some()
}

/// The start bit or the doorbell block.
pub(crate) struct Dsp {
    pub base: u32,
    pub state: Arc<Mutex<DspState>>,
    pub timers: Arc<Mutex<TimersState>>,
    pub intc: Arc<Mutex<IntcState>>,
    pub log: MmioLog,
}

impl Component for Dsp {
    fn read(&mut self, offset: u32) -> u32 {
        note(&self.log, self.base + offset, false, 0, "dsp");
        0
    }

    fn write(&mut self, offset: u32, value: u32) {
        let addr = self.base + offset;
        note(&self.log, addr, true, value, "dsp");
        let mut s = self.state.lock().unwrap();
        let soon = self.timers.lock().unwrap().now + DELAY_INSNS;
        match addr {
            START if value & 1 != 0 => s.link_at = Some(soon),
            DOORBELL => {
                s.rung |= value & BELL_SENT != 0;
                if value & BELL_LINK != 0 {
                    s.link_at = Some(soon);
                }
            }
            CLEAR => {
                s.raised &= !value;
                s.update_irq(&mut self.intc.lock().unwrap());
            }
            _ => {}
        }
    }

    fn name(&self) -> &str {
        "dsp"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Messages of a run: a key tone, then one pulse of the vibra motor.
    #[test]
    fn tones_and_vibration_become_events() {
        let tone = |flags, level: [u8; 2], hz: [u8; 2]| {
            let mut bytes = vec![0x12, 0x7C, 0, 0xF3, 0, 0x18, 6, 0x49, 1, 0, 0, flags];
            bytes.extend([level, hz, [0, 0], [0, 0], [0, 0], [0xFF, 0x0A], [0xFF, 0], [0, 0x0A]].concat());
            bytes
        };
        let vibra = |phase, level: i16| {
            let mut bytes = vec![0x12, 0x7C, 0, 0xF3, 0, 0x0E, 6, 0x35, phase, 0x24, 0, 1, 0, 0x0E, 0, 8, 0, 1];
            bytes.extend(level.to_be_bytes());
            bytes
        };
        let ms = CPU_HZ as u64 / 1000;
        let sent = [
            (0, tone(0xE1, [0x20, 0x13], [0x0E, 0x10])),
            (40, vibra(1, 0x7FFF)),
            (80, vibra(0, 0x3BEA)),
            (100, tone(0, [0, 0], [0, 0])),
            (290, vibra(0, -0x7FFF)),
            (295, vibra(2, 0)),
            (300, vibra(0, 0)), // off again: changes nothing
            (400, vec![0x12, 0x7C, 0, 0xF3, 0, 0x0E, 6, 0x35, 1, 0x1D, 0, 1, 0, 0x0C, 0, 8, 0, 3, 0, 0]),
            (500, vibra(1, 0x7FFF)),
        ];
        let messages = sent.map(|(at, bytes)| Message { icount: at * ms, to_dsp: true, bytes });
        let state = DspState { messages: messages.into(), ..Default::default() };
        let shown: Vec<String> = state.events().iter().map(|e| e.to_string()).collect();
        assert_eq!(
            shown,
            [
                "tone: [900.0] Hz, level 0x2013, 100 ms, icount 0",
                "vibra: +100 %, 40 ms, icount 9400000",
                "vibra: +47 %, 210 ms, icount 18800000",
                "vibra: -100 %, 5 ms, icount 68150000",
                "vibra: +100 %, still on, icount 117500000",
            ]
        );
    }
}
