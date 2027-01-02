//! The radio, as far as the phone's firmware sees it: packets between it and the DSP, which would
//! do the first layer of GSM. The air is one [`Cell`] of nemu-gsm.
//!
//! What the packets mean is from bitplane's documents (network_scouting.md, dsp_interface.md and the
//! radio peer in nokia-dct3-re) \[M\]. Numbers are big-endian:
//!
//! | To the DSP | |
//! |---|---|
//! | 0x55 | how strong is every channel? |
//! | 0x56 | is there a cell on one of these 80 channels? 0xFFFF for none |
//! | 0x02 | tune to a channel: at 8 which kind, see [`BCCH`] and so on |
//! | 0x03 | stop listening |
//! | 0x0C | at 2 the reference of an access burst, or 0 |
//! | 0x1B | at 1 the kind of channel, from 2 on a block to send |
//! | 0x50 | in a call of data: a flag, the kind of channel, a frame of RLP without its check \[H\] |
//!
//! | From the DSP | |
//! |---|---|
//! | 0x80 | a block: kind of channel, BSIC, 1 if it is damaged, frame (3 bytes), channel, 2 bytes, then the data |
//! | 0x83 | how strong the cell is, twice, at 2 |
//! | 0x84 | an access burst went out: its reference and frame |
//! | 0x86 | send a block, on this kind of channel |
//! | 0x89 | tuned; 1 for the phone's own channel, but not for speech |
//! | 0x8A, 0x8F | no cell on this channel; on no other channel |
//! | 0x8B | 40 channels with their strength |
//! | 0x9C | in a call of data: kind of channel, 1 if it is damaged, a frame of RLP \[H\] |

use std::collections::VecDeque;

use nemu_gsm::{next_frame, ppp::Ppp, rlp, Cell, Channel, Event, Network, Time, Tuned, ARFCN, BSIC, LEVEL};

use crate::mad2::CLOCK;

/// Kinds of channels.
const SCH: u8 = 0x40;
const BCCH: u8 = 0x50;
const CCCH: u8 = 0x60;
const SDCCH: u8 = 0x80;
/// Messages on a channel for speech or data, and the two kinds of that channel (dsp_interface.md and
/// network_scouting.md; that for data \[H\]).
const FACCH: u8 = 0xB0;
const TCH: u8 = 0xC1;
const DATA: u8 = 0xD9;

/// Cycles in a microsecond.
const CYCLES: u64 = CLOCK / 1_000_000;
/// The time for listening to all channels, and for tuning to one. Not measured.
const SEARCH: u64 = CLOCK / 2;
const TUNE: u64 = CLOCK / 100;
/// So many packets wait for the phone at most, against a firmware that asks and does not listen.
/// One question can have 127 answers.
pub(crate) const WAITING: usize = 256;

/// It never comes to that. It has no field of its own, because saved phones must stay as they are.
const AWAY: Option<(u64, Tuned)> = Some((u64::MAX, Tuned::Nothing));

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Radio {
    pub(crate) cell: Cell,
    /// Packets for the phone, type first, and when they are due.
    waiting: VecDeque<(u64, Vec<u8>)>,
    /// What to tune to, and when. [`AWAY`]: the phone is out of reach.
    tuning: Option<(u64, Tuned)>,
    /// The link of a call of data. Not saved: the call ends when the phone goes back, see
    /// [`Radio::disconnect`].
    #[serde(skip)]
    link: rlp::Link,
    #[serde(skip)]
    pub(crate) ppp: Ppp,
}

/// A block that was received, in the frame that is over now.
fn block(kind: u8, frame: u32, data: &[u8]) -> Vec<u8> {
    let [_, f2, f1, f0] = frame.to_be_bytes();
    let [high, low] = ARFCN.to_be_bytes();
    [&[0x80, kind, BSIC, 0, f2, f1, f0, high, low, 0, 0], data].concat()
}

impl Radio {
    pub(crate) fn new(network: Network) -> Self {
        Radio { cell: Cell::new(network), waiting: VecDeque::new(), tuning: None, link: rlp::Link::default(), ppp: Ppp::default() }
    }

    /// The other end cannot go back with the phone. Drop old blocks and tell the firmware
    /// that reception was lost before it can look for a cell again.
    pub(crate) fn disconnect(&mut self, now: u64) {
        let releasing = self.cell.disconnect();
        self.waiting.clear();
        (self.link, self.ppp) = Default::default();
        self.tuning = None;
        if !releasing {
            // DOWNLINK_SIGNALLING_FAIL is bodyless. 0x8F ends a power-scan list instead.
            // Recovered protocol: bitplane/nokia-dct3-re, docs/network_scouting.md.
            self.send(now, vec![0x8C]);
        }
    }

    pub(crate) fn is_away(&self) -> bool {
        self.tuning == AWAY
    }

    /// Nothing comes from the cell, and nothing gets there.
    fn hears_nothing(&self) -> bool {
        self.is_away() && !self.cell.on_own_channel()
    }

    /// Out of the reach of the cell. Who is registered stays so: a phone that comes back to where it was does not
    /// register again. Without the answer to a search that it has begun it waits, and restarts after a minute. So
    /// it does if it has a channel of its own: then the network ends the conversation first.
    pub(crate) fn leave(&mut self, now: u64) {
        let asked = std::mem::take(&mut self.waiting);
        self.disconnect(now);
        self.tuning = AWAY;
        if self.cell.on_own_channel() {
            return;
        }
        self.cell.tune(now / CYCLES, Tuned::Nothing);
        self.waiting.clear();
        for (at, packet) in asked {
            match packet[..] {
                [0x8B, ..] => self.hear_nothing(at, 0x55, &[]),
                [0x80, SCH, ..] => self.hear_nothing(at, 0x56, &ARFCN.to_be_bytes()),
                [0x84 | 0x89 | 0x8A | 0x8F, ..] => self.send(at, packet),
                _ => {}
            }
        }
        if now != 0 {
            self.send(now, vec![0x8C]);
        }
    }

    /// Back in its reach.
    pub(crate) fn come(&mut self) {
        self.tuning.take_if(|tuning| Some(*tuning) == AWAY);
    }

    /// The answer out of reach, at this time.
    fn hear_nothing(&mut self, at: u64, kind: u8, body: &[u8]) {
        match kind {
            0x55 | 0x57 => self.send(at, [&[0x8B, 0, 0x10][..], &[0xFF, 0xFF, 0, 0x81].repeat(40)].concat()),
            0x56 => {
                for channel in body.chunks_exact(2).filter(|c| *c != [0xFF; 2]) {
                    self.send(at, [&[0x8A][..], channel, &[0; 6]].concat());
                }
            }
            // A phone that has just lost its cell listens to it once more. It can, and then it is lost again.
            0x02 => {
                self.send(at, [&[0x89, u8::from(body.get(8) == Some(&SDCCH))][..], &[0; 7]].concat());
                self.send(at, vec![0x8C]);
            }
            _ => {}
        }
    }

    pub(crate) fn set_clock(&mut self, now: u64, utc: u64, zone: i8) {
        self.cell.set_clock(now / CYCLES, utc, zone);
    }

    pub(crate) fn registered(&self) -> bool {
        !self.is_away() && self.cell.registered()
    }

    fn send(&mut self, at: u64, packet: Vec<u8>) {
        if self.waiting.len() < WAITING {
            self.waiting.push_back((at, packet));
        }
    }

    /// Has the phone a connection for packets?
    pub(crate) fn is_connected(&self) -> bool {
        self.cell.data_call() && self.ppp.is_open()
    }

    /// And room for another one?
    pub(crate) fn has_packet_room(&self) -> bool {
        self.is_connected() && self.link.has_room()
    }

    pub(crate) fn send_packet(&mut self, packet: &[u8]) {
        self.ppp.send_packet(packet);
        self.link.write(&self.ppp.take());
    }

    fn tune(&mut self, now: u64, tuned: Tuned) {
        self.tuning = Some((now + TUNE, tuned));
    }

    /// A packet from the phone. False if it is not for the radio.
    pub(crate) fn hear(&mut self, now: u64, kind: u8, body: &[u8]) -> bool {
        if self.is_away() && kind == 0x50 {
            return true; // the call is ending, and nobody listens to its data
        }
        if self.is_away() && matches!(kind, 0x55..=0x57 | 0x02 | 0x03 | 0x0C) || self.hears_nothing() && kind == 0x1B {
            self.cell.tune(now / CYCLES, Tuned::Nothing);
            self.hear_nothing(now + if kind == 0x02 { TUNE } else { SEARCH }, kind, body);
            return true;
        }
        let [high, low] = ARFCN.to_be_bytes();
        match kind {
            0x55 | 0x57 => {
                let none = [0xFF, 0xFF, 0, 0x81];
                self.send(now + SEARCH, [&[0x8B, 0, 0x10, high, low, 0, LEVEL as u8][..], &none.repeat(39)].concat());
            }
            0x56 => {
                let at = now + SEARCH;
                let channels = body.chunks_exact(2).map(|c| [c[0], c[1]]).filter(|c| *c != [0xFF; 2]);
                for [high, low] in channels.filter(|c| *c != ARFCN.to_be_bytes()) {
                    self.send(at, vec![0x8A, high, low, 0, 0, 0, 0, 0, 0]);
                }
                if body.chunks_exact(2).any(|c| c == ARFCN.to_be_bytes()) {
                    let frame = nemu_gsm::frame_number(at / CYCLES);
                    self.send(at, block(SCH, frame, &Cell::sync_burst(frame)));
                }
            }
            // from the one channel of its own to the other
            0x02 if matches!(body.get(8), Some(&(TCH | DATA))) || body.get(8) == Some(&SDCCH) && self.cell.on_traffic() => {
                let kind = body[8];
                self.cell.change_channel((now + TUNE) / CYCLES, kind != SDCCH);
                if kind == DATA {
                    (self.link, self.ppp) = Default::default();
                }
                self.send(now + TUNE, [&[0x89, u8::from(kind == SDCCH)][..], &[0; 7]].concat());
            }
            0x02 => {
                let tuned = match body.get(8) {
                    Some(&SDCCH) => Tuned::Dedicated,
                    Some(&CCCH) => Tuned::Common,
                    _ => Tuned::Broadcast,
                };
                self.tune(now, tuned);
                if tuned == Tuned::Broadcast {
                    self.send(now + TUNE, [&[0x8F][..], &[0; 8]].concat());
                }
                self.send(now + TUNE, [&[0x89, u8::from(tuned == Tuned::Dedicated)][..], &[0; 7]].concat());
            }
            0x03 => {
                self.waiting.clear();
                self.tune(now, Tuned::Nothing);
            }
            0x0C => {
                if let Some(reference @ 1..) = body.get(2).copied() {
                    let [_, f2, f1, f0] = self.cell.access(now / CYCLES, reference).to_be_bytes();
                    self.send(now, vec![0x84, reference, f2, f1, f0, 0, 0, 0, 0]);
                }
            }
            0x1B => {
                if let (Some(&(SDCCH | FACCH)), Some(data)) = (body.get(1), body.get(2..).and_then(|b| b.first_chunk())) {
                    self.cell.from_phone(now / CYCLES, Channel::Sdcch, data);
                    self.cell.assign_channel();
                }
            }
            // [H] NHM-2 v5.42, 0x308044: a flag, the channel and a frame of RLP, whose check is
            // left to the DSP. The phone sends one for each that it gets.
            0x50 if body.get(1) == Some(&DATA) => {
                let Some(frame) = body.get(2..).and_then(|b| b.first_chunk()) else { return true };
                if let Some(frame) = rlp::decode(&rlp::checked(*frame)) {
                    self.ppp.hear(&self.link.hear(&frame));
                    self.link.write(&self.ppp.take());
                }
            }
            _ => return false,
        }
        true
    }

    /// What is due for the phone.
    pub(crate) fn take(&mut self, now: u64) -> Option<Vec<u8>> {
        if let Some((_, tuned)) = self.tuning.take_if(|t| t.0 <= now) {
            self.cell.tune(now / CYCLES, tuned);
            if tuned == Tuned::Common {
                self.cell.want_broadcast(0xFF);
            }
        }
        if let Some((_, packet)) = self.waiting.pop_front_if(|w| w.0 <= now) {
            return Some(packet);
        }
        if self.hears_nothing() {
            return None;
        }
        while let Some(event) = self.cell.to_phone(now / CYCLES) {
            let traffic = self.cell.on_traffic();
            let kind = |channel| match channel {
                Channel::Sdcch if traffic => Some(FACCH),
                Channel::Bcch => Some(BCCH),
                Channel::Ccch => Some(CCCH),
                Channel::Sdcch => Some(SDCCH),
                Channel::Sacch | Channel::Packet | Channel::Tch => None,
            };
            match event {
                Event::Block { channel, frame, data } => {
                    let Some(kind) = kind(channel) else { continue };
                    if kind == BCCH {
                        self.send(now, vec![0x83, 0, 0, LEVEL as u8, LEVEL as u8, 0, 0, 0, 0]);
                    }
                    return Some(block(kind, frame, &[&data[..], &[0]].concat()));
                }
                Event::Turn(channel) => {
                    // In a call of data the phone answers each frame of RLP with its own.
                    if channel == Channel::Tch {
                        // [H] NHM-2 v5.42, 0x3E3758: the channel, then bit 0 set if the frame
                        // came damaged. A block 0x80 on this channel is dropped.
                        return Some([&[0x9C, DATA, 0][..], &self.link.turn()].concat());
                    }
                    let Some(kind) = kind(channel) else { continue };
                    return Some([&[0x86, kind][..], &[0; 7]].concat());
                }
                Event::Packet { .. } => {}
            }
        }
        None
    }

    /// When to ask next.
    pub(crate) fn due(&self, now: u64) -> u64 {
        let frame = next_frame(now / CYCLES as Time) * CYCLES;
        let own = self.waiting.front().map(|w| w.0).into_iter().chain(self.tuning.map(|t| t.0)).min().unwrap_or(u64::MAX);
        if self.hears_nothing() { own } else { own.min(frame) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = CLOCK;

    /// All packets up to this moment.
    fn until(radio: &mut Radio, now: &mut u64, end: u64) -> Vec<Vec<u8>> {
        let mut packets = Vec::new();
        while *now < end {
            packets.extend(std::iter::from_fn(|| radio.take(*now)));
            *now = radio.due(*now);
        }
        packets
    }

    /// As 6.39 does it, but shorter.
    #[test]
    fn a_phone_registers() {
        let (mut radio, mut now) = (Radio::new(Network::default()), SECOND);
        let types = |packets: &[Vec<u8>]| packets.iter().map(|p| p[0]).collect::<Vec<_>>();
        assert!(!radio.hear(now, 0x70, &[0x0D, 0]));
        radio.hear(now, 0x55, &[3, 5, 0, 0]);
        let found = until(&mut radio, &mut now, 2 * SECOND);
        assert_eq!((found.len(), found[0].len(), &found[0][..11]), (1, 163, &[0x8B, 0, 0x10, 0, 20, 0, 0xC4, 0xFF, 0xFF, 0, 0x81][..]));

        // two channels, only one has the cell
        radio.hear(now, 0x56, &[0, 20, 0, 21, 0xFF, 0xFF]);
        let cells = until(&mut radio, &mut now, 3 * SECOND);
        assert_eq!((types(&cells), &cells[0][..3], cells[1][1], cells[1].len()), (vec![0x8A, 0x80], &[0x8A, 0, 21][..], SCH, 15));

        let tune = |kind: u8| [&[4, 1, 0, 0, 0, 0, 0, 0, kind][..], &[0; 11]].concat();
        radio.hear(now, 0x02, &tune(BCCH));
        let system = until(&mut radio, &mut now, 6 * SECOND);
        assert_eq!(types(&system)[..4], [0x8F, 0x89, 0x80, 0x83]);
        assert!(system[2][1] == BCCH && system[2].len() == 35 && system.len() > 8);

        radio.hear(now, 0x02, &tune(CCCH));
        until(&mut radio, &mut now, 7 * SECOND);
        radio.hear(now, 0x0C, &[0, 1, 0x1B, 5, 0, 0, 0, 0]);
        let answers = until(&mut radio, &mut now, 8 * SECOND);
        assert_eq!(answers[0][..2], [0x84, 0x1B]);
        // the assignment is for this very burst
        let assigned = answers.iter().find(|p| p[..2] == [0x80, CCCH]).unwrap();
        assert_eq!((assigned[11 + 2], assigned[11 + 7]), (0x3F, 0x1B));

        radio.hear(now, 0x02, &tune(SDCCH));
        let update = [0x01, 0x3F, 0x49, 5, 8, 0x70, 0, 0xF0, 0, 0xFF, 0xFE, 0x33, 8, 9, 0x10, 0x10, 0, 0, 0, 0, 0x10, 0x2B, 0x2B];
        radio.hear(now, 0x1B, &[&[0, SDCCH][..], &update, &[0; 3]].concat());
        assert!(!radio.registered(), "not on that channel yet");
        let tuned = until(&mut radio, &mut now, 9 * SECOND);
        assert!(tuned[0][..2] == [0x89, 1] && tuned.iter().any(|p| p[..2] == [0x86, SDCCH]));
        radio.hear(now, 0x1B, &[&[0, SDCCH][..], &update, &[0; 3]].concat());
        assert!(radio.registered());

        radio.hear(now, 0x03, &[]);
        assert!(until(&mut radio, &mut now, 12 * SECOND).len() <= 1, "it listens no more");
    }

    /// The first frames of NHM-2 v5.42 on a call of data: it is idle, then asks for the link.
    #[test]
    fn answers_the_link_of_a_call_of_data() {
        let mut radio = Radio::new(Network::default());
        let said = |flag: u8, header: [u8; 2]| [&[flag, DATA][..], &header, &[0; 28]].concat();
        assert!(radio.hear(0, 0x50, &said(1, [0xF8, 0x3D])));
        assert_eq!(radio.link.turn(), rlp::unnumbered(true, false, rlp::NULL));
        assert!(radio.hear(0, 0x50, &said(0, [0xF9, 0x1F])));
        assert_eq!(radio.link.turn(), rlp::unnumbered(false, true, rlp::UA));
    }

    #[test]
    fn survives_nonsense() {
        let (mut radio, mut now) = (Radio::new(Network::default()), 0);
        for kind in 0..=0xFF {
            for body in [&[][..], &[0xFF], &[0; 3], &[SDCCH; 11], &[0xFF; 255]] {
                radio.hear(now, kind, body);
            }
        }
        assert!(radio.waiting.len() <= WAITING);
        until(&mut radio, &mut now, SECOND);
    }
}
