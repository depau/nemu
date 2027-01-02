//! What the DSP answers, without running its program: as much as Nokia's firmware needs to start.
//! It knows no speech, but it makes the tones of the keys. A network is in `radio.rs`.
//!
//! The two processors share 4 KB of memory. The layout is from bitplane's documents
//! (dsp_service_transport_contract.md, dsp_shared_memory_transitions.md in nokia-dct3-re) \[M\];
//! offsets count bytes, values are halfwords:
//!
//! | Offset | What |
//! |---|---|
//! | 0x000 to 0x0A3 | packets for the DSP, in a ring |
//! | 0x0A4, 0x0A6 | where the phone writes the next one, and where the DSP reads; in halfwords |
//! | 0x0AE, 0x0B0 | two tones for the earpiece, in quarters of a hertz: a 5 has 770 and 1336 Hz, as in any telephone \[H, 5.79\] |
//! | 0x0B6 | how loud they are, up to 0x7FFF |
//! | 0x0E0 | a command waits, until the DSP makes it 0 |
//! | 0x0E4 | pieces of work for the DSP. It makes it 0, with IRQ 4 |
//! | 0x0FE, 0x100 | at the start: a block of program lies ready. The DSP makes it 1 |
//! | 0x100 to 0x1C7 | packets from the DSP, in a ring |
//! | 0x1C8, 0x1CA | where the DSP writes the next one, and where the phone reads; from 0x80 on |
//!
//! A packet starts with its length in bytes and its type.

use std::collections::VecDeque;

use crate::fbus::{self, Fbus};
use crate::infrared::{self, Infrared};
use crate::{mad2::CLOCK, radio::{Radio, WAITING}};

const TO_DSP: u32 = 0x0A4;
const TO_DSP_READ: u32 = 0x0A6;
const BUSY: u32 = 0x0E0;
const WORK: u32 = 0x0E4;
const FROM_DSP: u32 = 0x1C8;
const FROM_DSP_READ: u32 = 0x1CA;
/// Halfwords in the rings; the second starts at halfword 0x80.
const TO_DSP_SIZE: u16 = 0x52;
const FROM_DSP_SIZE: u16 = 0x64;
const FROM_DSP_START: u16 = 0x80;

/// The bytes that every frame on the wire has before its body.
const BODY_MIN: usize = 6;
/// The time that the DSP takes for an answer. Not measured.
const DELAY: u64 = CLOCK / 10_000;
/// The time for listening to all channels. Not measured either.
const SEARCH: u64 = CLOCK / 2;

/// Interrupts of the phone that the DSP raises.
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub(crate) struct Lines {
    /// FIQ 0: there is a packet.
    pub(crate) packet: bool,
    /// IRQ 4: the work is done.
    pub(crate) done: bool,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Dsp {
    /// Little-endian words, see the crate.
    pub(crate) memory: Vec<u8>,
    /// Board-selected loader protocol; reapplied on restore, not guest state.
    #[serde(skip)]
    ping_pong: bool,
    /// See [`crate::Board`]; reapplied like the one before.
    #[serde(skip)]
    rom: u8,
    /// When it looks at the memory next.
    due: u64,
    /// Packets that did not go into the ring yet, in halfwords.
    waiting: VecDeque<Vec<u16>>,
    /// The result of a search, and when it is there.
    search: Option<(u64, Vec<Vec<u16>>)>,
    /// `None`: there is no network.
    #[serde(with = "radio_part")]
    pub(crate) radio: Option<Radio>,
    /// `None`: no serial port is plugged in.
    pub(crate) fbus: Option<Fbus>,
    /// Not saved: who was on the other side is not there any more.
    #[serde(skip, default = "Infrared::new")]
    pub(crate) infrared: Infrared,
}

nemu_core::snapshot_part!(radio_part, Option<Radio>, "RadioPart", 1);

impl Dsp {
    pub(crate) fn new() -> Self {
        Dsp { memory: vec![0; 0x1000], ping_pong: false, rom: 0, due: u64::MAX, waiting: VecDeque::new(), search: None, radio: None, fbus: None, infrared: Infrared::new() }
    }

    pub(crate) fn configure(&mut self, board: &crate::Board) {
        self.ping_pong = board.dsp_ping_pong;
        self.rom = board.dsp_rom;
        if let Some(radio) = self.radio.as_mut().filter(|_| board.wap()) {
            radio.cell.take_data();
        }
    }

    /// The phone lets the DSP run. One that wants to know the version of its ROM has put a program
    /// there which says it, and waits until it is no longer 0xFFFF \[H, NSM-3 5.31: 0x2CAC80\].
    pub(crate) fn released(&mut self) {
        if self.rom != 0 && self.word(4) == 0xFFFF {
            self.set(4, self.rom.into());
        }
    }

    pub(crate) fn disconnect(&mut self, now: u64) {
        let light = std::mem::replace(&mut self.infrared, Infrared::new()).speed().is_some();
        let serial = self.fbus.take().is_some();
        let radio = self.radio().is_some();
        // Packets not yet delivered by these connections must not become stale replies.
        self.waiting.retain(|packet| {
            let kind = packet.first().copied().unwrap_or(0) as u8;
            !(radio && matches!(kind, 0x80 | 0x83 | 0x84 | 0x86 | 0x89..=0x8C | 0x8F | 0x9C)
                || (serial || light) && matches!(kind, 0x8D | 0x8E | infrared::RECEIVED))
        });
        if let Some(radio) = self.radio() {
            radio.disconnect(now);
            self.due = self.due.min(now);
        }
    }

    /// The one that the phone is in the reach of.
    pub(crate) fn radio(&mut self) -> Option<&mut Radio> {
        self.radio.as_mut().filter(|radio| !radio.is_away())
    }

    pub(crate) fn come_into_reach(&mut self, network: nemu_gsm::Network, now: u64) {
        self.radio.get_or_insert_with(|| Radio::new(network)).come();
        self.due = self.due.min(now);
    }

    pub(crate) fn leave_reach(&mut self, now: u64) {
        if let Some(radio) = self.radio() {
            radio.leave(now);
            self.due = self.due.min(now);
        }
    }

    fn word(&self, at: u32) -> u16 {
        let at = at as usize ^ 2;
        u16::from_le_bytes([self.memory[at], self.memory[at + 1]])
    }

    fn set(&mut self, at: u32, value: u16) {
        let at = at as usize ^ 2;
        self.memory[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }

    /// The phone wrote to the halfword at this offset.
    pub(crate) fn written(&mut self, at: u32, now: u64) {
        match at {
            // [H] NHM-2 v5.06c, 0x348BE2 and 0x348C74: the parked loader
            // clears its sentinel. It is not the 3310's three ready words.
            2 if self.ping_pong && self.word(at) == 0xFFFF && self.word(FROM_DSP_READ) == 0 => self.set(at, 0),
            0x0FE | 0x100 if self.ping_pong && self.word(FROM_DSP_READ) == 0 => {
                let token = self.word(at);
                self.set(at, 0);
                self.set(if at == 0x0FE { 0x100 } else { 0x0FE }, token.max(1));
            }
            0x0FE | 0x100 if !self.ping_pong && self.word(at) == 0 => {
                self.set(at, 1);
                // its loader is there
                for at in [0, 2, 4] {
                    self.set(at, 1);
                }
            }
            TO_DSP | WORK => self.due = self.due.min(now + DELAY),
            _ => {}
        }
    }

    /// Bytes came over the serial cable. Without a network nothing else makes the DSP look.
    pub(crate) fn serial_in(&mut self, bytes: &[u8], now: u64) {
        if let Some(fbus) = &mut self.fbus {
            fbus.feed(bytes, now);
            self.due = self.due.min(fbus.next().unwrap_or(u64::MAX));
        }
    }

    /// Infrared light came.
    pub(crate) fn light_in(&mut self, bytes: &[u8], now: u64) {
        self.infrared.feed(bytes, now);
        self.due = self.due.min(self.infrared.next().unwrap_or(u64::MAX));
    }

    /// The phone wrote to the interface at 0x30000.
    pub(crate) fn command(&mut self, value: u16) {
        if value & 4 != 0 {
            self.set(BUSY, 0);
        }
    }

    /// What the earpiece plays: how loud, and the two tones.
    pub(crate) fn earpiece(&self) -> (u16, [u16; 2]) {
        (self.word(0x0B6), [self.word(0x0AE), self.word(0x0B0)])
    }

    /// The volume of the earpiece in a call, 0 to 9: 0xBE says how many steps below the loudest \[M, tried with 6.39\].
    pub(crate) fn volume(&self) -> u8 {
        9 - (self.word(0x0BE) as u8).min(9)
    }

    pub(crate) fn poll(&mut self, now: u64) -> Lines {
        let mut lines = Lines::default();
        if now < self.due {
            return lines;
        }
        self.due = u64::MAX;
        if self.word(WORK) != 0 {
            self.set(WORK, 0);
            lines.done = true;
        }
        // the firmware can write anything here
        let end = self.word(TO_DSP) % TO_DSP_SIZE;
        let mut start = self.word(TO_DSP_READ) % TO_DSP_SIZE;
        while start != end {
            let at = |i: u16| u32::from((start + i) % TO_DSP_SIZE) * 2;
            let [length, kind] = self.word(at(0)).to_be_bytes();
            let size = 1 + u16::from(length).div_ceil(2);
            if size > (end + TO_DSP_SIZE - start) % TO_DSP_SIZE {
                start = end;
                break;
            }
            let body: Vec<u8> = (1..size).flat_map(|i| self.word(at(i)).to_be_bytes()).take(length.into()).collect();
            if self.radio.as_mut().is_some_and(|radio| radio.hear(now, kind, &body)) {
                start = (start + size) % TO_DSP_SIZE;
                continue;
            }
            match kind {
                // "Are you there?"
                0x70 if self.word(at(1)) == 0x0D00 => self.waiting.push_back(vec![0x0274, 0x0D00]),
                // How strong is every channel?
                0x55 | 0x57 => self.search = Some((now + SEARCH, vec![nothing_measured()])),
                // Is there a network on these channels? Without an answer for each the firmware
                // waits, and restarts the phone after a minute (found by trying, with 5.79).
                0x56 => {
                    let channels = (1..size).map(|i| self.word(at(i))).filter(|&c| c != 0xFFFF);
                    let answers = channels.map(|channel| vec![0x088A, channel, 0, 0, 0]).collect();
                    self.search = Some((now + SEARCH, answers));
                }
                // A frame for the wire of the serial port, which takes the checksum on itself.
                // "Set the service up", shorter than a frame, needs no answer either.
                0x05 if length as usize >= BODY_MIN => {
                    let posted: Vec<u8> = (1..size).flat_map(|i| self.word(at(i)).to_be_bytes()).take(length.into()).collect();
                    match &mut self.fbus {
                        _ if posted[0] == fbus::LIGHT => self.infrared.transmit(&posted, now),
                        Some(fbus) => fbus.transmit(&posted, now),
                        None => {}
                    }
                }
                0x4C => self.infrared.set(&body, now),
                0x4E => self.infrared.transmit_irda(&body, now),
                // the others set something up and want no answer
                _ => {}
            }
            start = (start + size) % TO_DSP_SIZE;
        }
        self.set(TO_DSP_READ, start);
        if let Some((_, result)) = self.search.take_if(|(at, _)| now >= *at) {
            self.waiting.extend(result);
        }
        while let Some(packet) = self.radio.as_mut().and_then(|radio| radio.take(now)) {
            let start = [packet.len() as u8 - 1, packet[0]];
            let words = packet[1..].chunks(2).map(|two| u16::from_be_bytes([two[0], two.get(1).copied().unwrap_or(0)]));
            self.waiting.push_back([u16::from_be_bytes(start)].into_iter().chain(words).collect());
        }
        // the frames that the serial port has taken whole go to the firmware as they come; what
        // its ring cannot take now waits on the wire
        let room = WAITING.saturating_sub(self.waiting.len());
        let mut came = self.fbus.as_mut().map_or(Vec::new(), |fbus| fbus.records(now, room));
        came.extend(self.infrared.records(now, room - came.len()));
        for record in came {
            self.waiting.push_back(record);
            self.due = self.due.min(now + DELAY);
        }
        self.waiting.truncate(WAITING); // the firmware may have stopped reading
        lines.packet = self.send();
        if !self.waiting.is_empty() {
            self.due = now + DELAY;
        } else if let Some((at, _)) = self.search {
            self.due = at;
        }
        for next in self.fbus.iter().filter_map(Fbus::next).chain(self.infrared.next()) {
            self.due = self.due.min(next);
        }
        if let Some(radio) = &self.radio {
            self.due = self.due.min(radio.due(now));
        }
        lines
    }

    /// Put the packets that wait into the ring, as far as there is room. True if there was one.
    fn send(&mut self) -> bool {
        // the firmware can write anything here, too
        let place = |word: u16| word.wrapping_sub(FROM_DSP_START) % FROM_DSP_SIZE;
        let mut at = place(self.word(FROM_DSP));
        let read = place(self.word(FROM_DSP_READ));
        let mut sent = false;
        // a full ring would look like an empty one
        while let Some(packet) = self.waiting.pop_front_if(|p| p.len() as u16 <= (read + FROM_DSP_SIZE - at - 1) % FROM_DSP_SIZE) {
            for word in packet {
                self.set(u32::from(FROM_DSP_START + at) * 2, word);
                at = (at + 1) % FROM_DSP_SIZE;
            }
            sent = true;
        }
        self.set(FROM_DSP, FROM_DSP_START + at);
        sent
    }
}

/// What the receiver measured without a network: 40 times a channel, 0xFFFF for none, and how
/// strong it is. These are the weakest \[M, bitplane's nokia_radio_peer.cpp\].
fn nothing_measured() -> Vec<u16> {
    [0xA68B, 0x0010].into_iter().chain([0xFFFF, 0x0081].repeat(40)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_selects_loader_ownership_and_packets_do_not_reenter_it() {
        let mut dsp = Dsp::new();
        dsp.configure(&crate::Board::nhm2());
        dsp.set(2, 0xFFFF);
        dsp.written(2, 0);
        assert_eq!(dsp.word(2), 0);
        for at in [0x0FE, 0x100, 0x0FE, 0x100] {
            dsp.set(at, 0);
            dsp.written(at, 0);
            assert_eq!(dsp.word(at), 0);
            assert_eq!(dsp.word(if at == 0x0FE { 0x100 } else { 0x0FE }), 1);
            assert_eq!(dsp.word(2), 0, "the 3310's ready words are not the 3410's loader result");
        }
        dsp.set(FROM_DSP_READ, FROM_DSP_START);
        for (at, value) in [(2, 0xFFFF), (0x100, 0x0274)] {
            dsp.set(at, value);
            dsp.written(at, 0);
            assert_eq!(dsp.word(at), value, "runtime ring storage belongs to its producer");
        }
        dsp.configure(&crate::Board::nhm5());
        dsp.set(0x0FE, 0);
        dsp.written(0x0FE, 0);
        assert_eq!([0, 2, 4, 0x0FE].map(|at| dsp.word(at)), [1; 4]);
    }

    #[test]
    fn answers_across_the_end_of_the_rings() {
        let mut dsp = Dsp::new();
        dsp.set(TO_DSP_READ, 0x50);
        // 3 bytes that want no answer, up to the end of the ring, then the question
        for (at, word) in [(0x50, 0x0105), (0x51, 0xAA00), (0, 0x0270), (1, 0x0D00)] {
            dsp.set(at * 2, word);
        }
        dsp.set(FROM_DSP, 0xE3);
        dsp.set(FROM_DSP_READ, 0xE3);
        dsp.set(TO_DSP, 2);
        dsp.written(TO_DSP, 1000);
        assert_eq!(dsp.poll(1000 + DELAY - 1), Lines::default());
        assert_eq!(dsp.poll(1000 + DELAY), Lines { packet: true, done: false });
        assert_eq!([TO_DSP_READ, 0xE3 * 2, 0x80 * 2, FROM_DSP].map(|at| dsp.word(at)), [2, 0x0274, 0x0D00, 0x81]);
    }

    #[test]
    fn finds_no_network() {
        let mut dsp = Dsp::new();
        dsp.set(FROM_DSP, 0x80);
        dsp.set(FROM_DSP_READ, 0x80);
        // measure everything, twice: there is only room for one answer
        for (at, word) in [(0, 0x0455), (1, 0x0305), (2, 0)] {
            dsp.set(at * 2, word);
        }
        for i in 1..=2 {
            let now = i * CLOCK;
            dsp.set(TO_DSP_READ, 0);
            dsp.set(TO_DSP, 3);
            dsp.written(TO_DSP, now);
            assert!(!dsp.poll(now + DELAY).packet);
            assert_eq!(dsp.poll(now + DELAY + SEARCH).packet, i == 1);
            assert_eq!([dsp.word(0x100), dsp.word(0x102), dsp.word(FROM_DSP)], [0xA68B, 0x0010, 0x80 + 82]);
        }
        // the firmware read the first
        dsp.set(FROM_DSP_READ, 0x80 + 82);
        assert!(dsp.poll(3 * CLOCK).packet);
        dsp.set(FROM_DSP_READ, dsp.word(FROM_DSP));

        // two channels
        let start = u32::from(dsp.word(FROM_DSP));
        for (at, word) in [(0, 0x0656), (1, 0x024A), (2, 0xFFFF), (3, 0x0010)] {
            dsp.set(at * 2, word);
        }
        dsp.set(TO_DSP_READ, 0);
        dsp.set(TO_DSP, 4);
        dsp.written(TO_DSP, 4 * CLOCK);
        dsp.poll(4 * CLOCK + DELAY);
        assert!(dsp.poll(5 * CLOCK).packet);
        let word = |i| dsp.word((0x80 + (start - 0x80 + i) % 100) * 2);
        assert_eq!([0, 1, 5, 6].map(word), [0x088A, 0x024A, 0x088A, 0x0010]);
    }

    #[test]
    fn nothing_piles_up_for_a_firmware_that_does_not_read() {
        let mut dsp = Dsp::new();
        dsp.radio = Some(Radio::new(Default::default()));
        // "are you there?", 20 times, and all channels
        for i in 0..40 {
            dsp.set(i * 2, if i % 2 == 0 { 0x0270 } else { 0x0D00 });
        }
        for round in 1..200 {
            let now = round * CLOCK;
            dsp.set(TO_DSP_READ, 0);
            dsp.set(TO_DSP, 40);
            dsp.written(TO_DSP, now);
            dsp.poll(now + DELAY);
        }
        assert_eq!(dsp.waiting.len(), WAITING);
    }

    #[test]
    fn survives_nonsense() {
        for (read, write, word) in [(0xFFFF, 0, 0xFFFF), (3, 0xFFFF, 0), (0, 1, 0xFF70), (7, 6, 0x0070)] {
            let mut dsp = Dsp::new();
            dsp.memory.fill(word as u8);
            dsp.set(TO_DSP_READ, read);
            dsp.set(TO_DSP, write);
            dsp.written(TO_DSP, 0);
            dsp.poll(DELAY);
            assert_eq!(dsp.word(TO_DSP_READ), write % TO_DSP_SIZE);
        }
    }
}
