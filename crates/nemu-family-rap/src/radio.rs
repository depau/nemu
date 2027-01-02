//! The radio side of the DSP: the messages between the firmware's control of layer 1 (PH_TASK,
//! 0xF0558096) and the air. The air is one [`Cell`].
//!
//! All are ISI messages to resource 0xF0 of the DSP and back, see [`crate::dsp`]. Offsets are
//! in the payload behind the number \[H, M\], from
//! docs/research/2026-12-27-rm561-internet.md, sections 3.2 and 15:
//!
//! | To the DSP | Meaning |
//! |---|---|
//! | 0x55, 0x57 | search the bands in the mask in byte 0: 3 = 900 and 1800 MHz, 0xC = the American ones. The second comes when the networks found are not the phone's own |
//! | 0x56 | find the synchronisation burst on these channels, 40 entries of 4 bytes |
//! | 0x11 | the same for one channel, bytes 6 and 7, while the phone listens to a cell. A phone that knew the cell before it had read its SIM card asks for it after 0x57, and waits without end \[H\]. With 3 in byte 0 it is a block of system information: bytes 4 and 5 are 0x8000 plus the frame it begins in, of 408. The 5300 asks so for type 13 if it has not got it while it read the others, and until then it does not try to send packets (0xF0319A3E) \[M, H\] |
//! | 0x02 | receive a channel: bytes 7 and 8; bit 6 of byte 12 is a toggle. Bit 2: not at once, but in the frame in bytes 14 and 15, of 408. The 5300 looks so at one block of system information in between, while packets come, and goes back \[H\] |
//! | 0x0F | measure these neighbours; the level of the cell is wanted too |
//! | 0x03 | stop receiving |
//! | 0x45 | read these groups of system information again: byte 2 |
//! | 0x0C | send an access burst with the reference in byte 2 |
//! | 0x1B | send a block: byte 1 = channel, block from byte 4. On the packet channel only control blocks |
//!
//! | From the DSP | Meaning |
//! |---|---|
//! | 0x8B | carriers found: the mask again in the high half of byte 1, then entries of channel (2), 0 and level in dBm; one below -104 ends the list (0xF055610A) |
//! | 0x80 | a block: channel, BSIC, 0 = good, frame (3), ARFCN (2), then the block. On the SACCH its first two bytes come right here, elsewhere two unused bytes come first (0xF0563D06) |
//! | 0x89 | the channel is set; byte 0 repeats the toggle (0xF0563F98) |
//! | 0x84 | the access burst went out: reference, frame (3) (0xF0561324) |
//! | 0x86 | the next block to send, please: channel (0xF0563F94) |
//! | 0x83 | level of the cell in dBm, twice, from byte 2 (0xF056A0A8) |
//!
//! Blocks of data on the packet channel have a resource of their own, 0xFD:
//!
//! | Message | Meaning |
//! |---|---|
//! | 0x01 to the DSP | a block: byte 1 = coding scheme (0x91 to 0x94), then the block and one more byte (0xF059ADAC) |
//! | 0x80 from the DSP | a block: coding scheme, 0, flags (bit 0 = bad, bits 1 to 3 = timeslot), frame (3), 4 unused bytes, the block (0xF059AFB8). Control blocks come as message 0x80 of the other resource |
//! | 0x81 from the DSP | the phone's turn: 0x10 and the number of blocks, frame (3) (0xF059B07E) |
//! | 0x82 from the DSP | byte 5 = timeslots that the phone gets blocks in |

use std::collections::VecDeque;
use nemu_gsm::{frame_number, next_frame, Cell, Channel, Event, Network, Time, Tuned, ARFCN, BLOCKS, BSIC, LEVEL, SLOT};

use crate::dsp::{DELAY, DEVICE, MEDIUM};
use crate::Hz;

/// Resource of the radio (0xF0565CDC) \[M\].
const RADIO: u8 = 0xF0;
/// Resource of the packet channel, and the objects of the DSP and of the phone (0xF1227508) \[M\].
const PACKETS: u8 = 0xFD;
const PACKET_OBJECTS: (u8, u8) = (0x0A, 0x25);
/// Its object on both sides \[H\].
const OBJECT: u8 = 3;

// Kinds of channels in the messages.
const SCH: u8 = 0x40;
const BCCH: u8 = 0x50;
const CCCH: u8 = 0x60;
const SACCH: u8 = 0x70;
const SDCCH: u8 = 0x80;
const PDCH: u8 = 0x91;

/// A channel that begins in a given frame.
const TIMED: u8 = 1 << 2;
const INFORMATION: u16 = 1 << 15;

/// Levels in dBm that the 2700 shows as 1 to 4 bars \[H\]: it changes between -80 and -85, -90 and
/// -95, -95 and -100. At -105 there is no bar.
const BARS: [i8; 4] = [-100, -95, -87, LEVEL];
/// The phone is out of reach.
const AWAY: i8 = i8::MIN;
/// So many reports after a change. The phone shows an average; 8 were enough and 4 were not \[H\].
const REPORTS: u8 = 10;
/// Between two of them, in microseconds, as often as a phone in use measures.
const REPORT_EVERY: u64 = 480_000;

/// The radio of a phone in the reach of one cell.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Radio {
    cell: Cell,
    /// Cycles in a millisecond and in a microsecond.
    delay: u64,
    cycles: u64,
    /// How strong the phone receives the cell, in dBm. [`AWAY`]: it does not.
    level: i8,
    /// While the phone receives the cell: how many more reports it gets, and when the next.
    reports: Option<(u8, u64)>,
    /// When to tell the phone how many timeslots it gets blocks in. It waits for that before
    /// it takes any (0xF04EA5B0).
    slots: Option<u64>,
    /// Failed synchronisations, one for each carrier in a search with no cell. With [`INFORMATION`]: a block of system
    /// information with this group, kept here because a saved 2700 must stay as it is.
    failed: VecDeque<(u64, u16)>,
}

impl Radio {
    pub fn new(network: Network, hz: Hz) -> Self {
        Radio { cell: Cell::new(network), delay: hz.millis(DELAY), cycles: hz.micros(1), level: LEVEL, reports: None, slots: None, failed: VecDeque::new() }
    }

    pub(crate) fn disconnect(&mut self) -> Option<Vec<u8>> {
        self.slots = None;
        self.failed.clear();
        // Keep local registration, but finish a dedicated call before dropping its channel.
        (!self.cell.disconnect()).then(lost)
    }

    pub fn is_away(&self) -> bool {
        self.level == AWAY
    }

    /// Out of the reach of the cell. Who is registered stays so: a phone that comes back to where it was does not
    /// register again. Returns what tells the phone. On a channel of its own it would not listen to that \[H, 2700\]:
    /// then the network ends the conversation first.
    pub fn leave(&mut self, now: u64) -> Option<Vec<u8>> {
        let lost = self.disconnect();
        if lost.is_some() {
            self.cell.tune(self.micros(now), Tuned::Nothing);
        }
        (self.level, self.reports) = (AWAY, None);
        lost
    }

    /// Nothing comes from the cell, and nothing gets there.
    fn hears_nothing(&self) -> bool {
        self.is_away() && !self.cell.on_own_channel()
    }

    /// Back in its reach.
    pub fn come(&mut self) {
        if self.is_away() {
            self.level = LEVEL;
        }
    }

    fn micros(&self, now: u64) -> Time {
        now / self.cycles
    }

    /// See [`Cell::set_clock`].
    pub fn set_clock(&mut self, now: u64, utc: u64, zone: i8) {
        self.cell.set_clock(self.micros(now), utc, zone);
    }

    /// See [`Cell::advance_clock`].
    pub fn advance_clock(&mut self, seconds: u64) {
        self.cell.advance_clock(seconds);
    }

    /// See [`crate::RapMachine::set_signal`].
    pub fn set_signal(&mut self, bars: u8) {
        self.set_level(BARS[usize::from(bars.clamp(1, 4)) - 1]);
    }

    /// See [`crate::RapMachine::set_signal_level`].
    pub fn set_level(&mut self, level: i8) {
        if level != self.level && !self.is_away() {
            self.level = level;
            if let Some((left, _)) = &mut self.reports {
                *left = REPORTS;
            }
        }
    }

    /// See [`crate::RapMachine::send_settings`].
    pub fn send_settings(&mut self, page: &str) {
        self.cell.send_settings(page);
    }

    /// See [`crate::RapMachine::is_sending_settings`].
    pub fn is_sending(&self) -> bool {
        self.cell.is_sending()
    }

    /// For [`crate::RapMachine::with_cell`].
    pub fn cell(&mut self) -> &mut Cell {
        &mut self.cell
    }

    /// See [`crate::RapMachine::take_packet`].
    pub fn take_packet(&mut self) -> Option<Vec<u8>> {
        self.cell.take_packet()
    }

    /// See [`crate::RapMachine::is_connected`].
    pub fn is_connected(&self) -> bool {
        self.cell.connected()
    }

    /// See [`crate::RapMachine::has_packet_room`].
    pub fn has_packet_room(&self) -> bool {
        self.cell.connected() && self.cell.has_room()
    }

    /// See [`crate::RapMachine::send_packet`].
    pub fn send_packet(&mut self, packet: &[u8]) {
        self.cell.send_packet(packet);
    }

    /// When the next frame with this number, of 408, begins.
    fn start_of(&self, time: Time, frame: u16) -> Time {
        let mut at = next_frame(time);
        while frame_number(at) % 408 != u32::from(frame) % 408 {
            at = next_frame(at);
        }
        at
    }

    /// When the block of system information is over that begins in this frame, of 408, and its group of 51 frames, of 8.
    fn information_at(&self, time: Time, frame: u16) -> (u64, u16) {
        let group = frame / 51 % 8;
        (self.start_of(time, group * 51 + 6) * self.cycles, group)
    }

    fn information(&self, at: u64, group: u16) -> Vec<u8> {
        let frame = frame_number(self.micros(at)) - 1;
        received(BCCH, frame, &[&[0, 0], &self.cell.system_information(group.into())[..]].concat())
    }

    fn report(&self) -> Vec<u8> {
        to_phone(0x83, &[0, 0, self.level as u8, self.level as u8, 0, 0, 0, 0])
    }

    /// The next synchronisation burst of the cell, and when it is over: frame 1, 11, 21, 31 or 41 of 51.
    fn sync(&self, time: Time) -> (u64, Vec<u8>) {
        let mut at = next_frame(time);
        while frame_number(at) % 51 % 10 != 1 {
            at = next_frame(at);
        }
        let frame = frame_number(at);
        (next_frame(at) * self.cycles, received(SCH, frame, &[&[0, 0], &Cell::sync_burst(frame)[..]].concat()))
    }

    /// A message from the phone. Returns the answer and when to send it.
    pub fn hear(&mut self, now: u64, message: &[u8]) -> Option<(u64, Vec<u8>)> {
        let here = !self.is_away();
        if let [MEDIUM, DEVICE, _, PACKETS, _, _, _, _, _, 0x01, _, _, block @ .., _] = message {
            if here {
                self.cell.packet_from_phone(block);
            }
            return None;
        }
        let [MEDIUM, DEVICE, _, RADIO, _, _, _, _, _, number, body @ ..] = message else { return None };
        let (soon, time) = (now + self.delay, self.micros(now));
        match (number, body) {
            (0x55 | 0x57, [bands, ..]) => {
                self.failed.clear();
                self.cell.tune(time, Tuned::Nothing);
                let [high, low] = ARFCN.to_be_bytes();
                // the search takes a while on a real phone, but nothing waits for that
                let cell = [high, low, 0, self.level as u8];
                let found: &[u8] = if here && bands & 3 != 0 { &cell } else { &[] };
                let end = [0, 0, 0, i8::MIN as u8];
                Some((soon, to_phone(0x8B, &[&[0, bands << 4], found, &end].concat())))
            }
            (0x56, [_, _, channels @ ..]) => {
                self.failed.clear();
                self.cell.tune(time, Tuned::Nothing);
                let here = here && channels.chunks(4).any(|c| c.starts_with(&ARFCN.to_be_bytes()));
                if !here {
                    let carriers = channels.chunks_exact(4).map(|c| u16::from_be_bytes([c[0], c[1]])).filter(|c| *c != u16::MAX);
                    self.failed.extend(carriers.enumerate().map(|(i, c)| (soon + i as u64 * self.delay, c)));
                    return Some(match self.failed.pop_front() {
                        Some((at, carrier)) => (at, failed_sync(frame_number(time), carrier)),
                        None => (soon, to_phone(0x8F, &[])), // search exhausted (F0558FC6..F0558FE4)
                    });
                }
                Some(self.sync(time))
            }
            (0x11, [_, _, _, _, _, _, high, low, ..]) if !here => Some((soon, failed_sync(frame_number(time), u16::from_be_bytes([*high, *low])))),
            // A phone that has just lost its cell tunes to it once more. It can, see [`crate::dsp`].
            (0x02, [_, _, _, _, _, _, _, _, _, _, _, _, toggle, ..]) if !here => {
                self.cell.tune(time, Tuned::Nothing);
                Some((soon, to_phone(0x89, &[toggle >> 6 & 1])))
            }
            (0x1B, _) if self.hears_nothing() => None,
            (0x11, [3, _, _, _, a, b, high, low, ..]) if [*high, *low] == ARFCN.to_be_bytes() => {
                let (at, group) = self.information_at(time, u16::from_be_bytes([a & 0x7F, *b]));
                Some((at, self.information(at, group)))
            }
            (0x11, [_, _, _, _, _, _, high, low, ..]) if [*high, *low] == ARFCN.to_be_bytes() => Some(self.sync(time)),
            // the phone looks at the block in between, and goes back
            (0x02, [_, _, _, _, _, _, _, _, BCCH, _, _, _, toggle, _, a, b, ..]) if toggle & TIMED != 0 => {
                let start = self.start_of(time, u16::from_be_bytes([*a, *b]));
                let (at, group) = self.information_at(start, u16::from_be_bytes([*a, *b]));
                self.failed.push_back((at, INFORMATION | group));
                self.cell.look_away(time);
                Some((start * self.cycles, to_phone(0x89, &[toggle >> 6 & 1])))
            }
            (0x02, [_, _, _, _, _, _, _, _, channel, _, _, _, toggle, _, a, b, ..]) => {
                let soon = if toggle & TIMED != 0 {
                    self.start_of(time, u16::from_be_bytes([*a, *b])) * self.cycles
                } else {
                    self.failed.clear();
                    soon
                };
                self.cell.tune(time, match *channel {
                    BCCH => Tuned::Broadcast,
                    CCCH => Tuned::Common,
                    SDCCH => Tuned::Dedicated,
                    PDCH => Tuned::Packet,
                    _ => Tuned::Nothing,
                });
                self.slots = (*channel == PDCH).then_some(soon + self.delay);
                Some((soon, to_phone(0x89, &[toggle >> 6 & 1])))
            }
            (0x03, _) => {
                self.failed.clear();
                self.cell.tune(time, Tuned::Nothing);
                self.reports = None;
                None
            }
            // One report is enough until the level changes.
            (0x0F, _) => {
                self.reports = Some((0, soon));
                Some((soon, self.report()))
            }
            (0x45, [_, _, groups, ..]) => {
                self.cell.want_broadcast(*groups);
                None
            }
            (0x0C, [_, _, reference, ..]) => {
                let at = next_frame(time);
                let [_, a, b, c] = self.cell.access(at, *reference).to_be_bytes();
                Some((next_frame(at) * self.cycles, to_phone(0x84, &[*reference, a, b, c])))
            }
            (0x1B, [_, channel, _, _, block @ ..]) => {
                match *channel {
                    // an answer; bytes 2 and 3 have the frame in which it is to go out
                    PDCH => self.cell.packet_from_phone(block),
                    SDCCH => self.cell.from_phone(time, Channel::Sdcch, block.first_chunk()?),
                    _ => self.cell.from_phone(time, Channel::Sacch, block.first_chunk()?),
                }
                None
            }
            _ => None,
        }
    }

    /// The answer to the same question out of reach, if this one is the result of a search.
    pub fn nothing_found(message: &[u8]) -> Option<Vec<u8>> {
        match message.get(9..)? {
            [0x8B, _, bands, ..] => Some(to_phone(0x8B, &[0, *bands, 0, 0, 0, i8::MIN as u8])),
            [0x80, SCH, _, _, _, a, b, high, low, ..] => Some(failed_sync(u16::from_be_bytes([*a, *b]).into(), u16::from_be_bytes([*high, *low]))),
            _ => None,
        }
    }

    /// The next message for the phone, if one is due.
    pub fn due(&mut self, now: u64) -> Option<Vec<u8>> {
        if self.failed.front().is_some_and(|(at, _)| *at <= now) {
            let (at, carrier) = self.failed.pop_front().unwrap();
            if carrier & INFORMATION != 0 {
                return Some(self.information(at, carrier & !INFORMATION));
            }
            return Some(failed_sync(frame_number(self.micros(now)), carrier));
        }
        if let Some((left @ 1.., at)) = &mut self.reports {
            if *at <= now {
                (*left, *at) = (*left - 1, now + REPORT_EVERY * self.cycles);
                return Some(self.report());
            }
        }
        if self.slots.is_some_and(|at| at <= now) {
            self.slots = None;
            return Some(packets(0x82, &[0, 0, 0, 0, 0, 1, 0, 0]));
        }
        if self.hears_nothing() {
            return None;
        }
        Some(match self.cell.to_phone(self.micros(now))? {
            // so many blocks, and that the phone has heard its turn, in the frame that is over
            Event::Turn(Channel::Packet) => {
                let [_, a, b, c] = (frame_number(self.micros(now))).to_be_bytes();
                packets(0x81, &[0x10 | BLOCKS, a, b, c, 0, 0, 0, 0])
            }
            // control blocks go to the other side, which reads them (0xF05636F6)
            Event::Packet { frame, data } if data.len() == 23 => received(PDCH, frame, &[&[0, 0], &data[..]].concat()),
            Event::Packet { frame, data } => {
                let [_, a, b, c] = frame.to_be_bytes();
                packets(0x80, &[&[0x94, 0, SLOT << 1, a, b, c, 0, 0, 0, 0], &data[..]].concat())
            }
            Event::Turn(channel) => to_phone(0x86, &[number(channel), 0]),
            Event::Block { channel: Channel::Sacch, frame, data } => received(SACCH, frame, &data),
            Event::Block { channel, frame, data } => received(number(channel), frame, &[&[0, 0], &data[..]].concat()),
        })
    }
}

/// The phone does not receive its cell any more.
pub(crate) fn lost() -> Vec<u8> {
    to_phone(0x8C, &[])
}

fn number(channel: Channel) -> u8 {
    match channel {
        Channel::Bcch => BCCH,
        Channel::Ccch => CCCH,
        Channel::Sdcch => SDCCH,
        Channel::Sacch => SACCH,
        Channel::Tch => SDCCH, // this family has nothing that calls on one
        Channel::Packet => PDCH,
    }
}

fn to_phone(number: u8, body: &[u8]) -> Vec<u8> {
    let len = (body.len() as u16 + 4).to_be_bytes();
    [&[MEDIUM, 0, DEVICE, RADIO, len[0], len[1], OBJECT, 1, 0, number], body].concat()
}

/// A message about the packet channel.
fn packets(number: u8, body: &[u8]) -> Vec<u8> {
    let len = (body.len() as u16 + 4).to_be_bytes();
    let (from, to) = PACKET_OBJECTS;
    [&[MEDIUM, 0, DEVICE, PACKETS, len[0], len[1], to, from, 0, number], body].concat()
}

/// Something that came in over the air. `frame` is that of its last burst.
fn received(kind: u8, frame: u32, data: &[u8]) -> Vec<u8> {
    let [_, a, b, c] = frame.to_be_bytes();
    let [high, low] = ARFCN.to_be_bytes();
    to_phone(0x80, &[&[kind, BSIC, 0, a, b, c, high, low], data].concat())
}

/// A failed SCH still names the requested carrier (F0556896..F05568AA).
/// Bit 0 of its flags takes the failure branch at F05568FC..F055691E.
fn failed_sync(frame: u32, carrier: u16) -> Vec<u8> {
    let [_, a, b, c] = frame.to_be_bytes();
    let [high, low] = carrier.to_be_bytes();
    to_phone(0x80, &[SCH, 0, 1, a, b, c, high, low, 0, 0, 0, 0, 0, 0])
}

#[cfg(test)]
mod tests {
    use super::*;

    const HZ: Hz = Hz(235_000_000);
    const DELAY_INSNS: u64 = HZ.millis(DELAY);
    const CYCLES: u64 = HZ.micros(1);

    fn from_phone(number: u8, body: &[u8]) -> Vec<u8> {
        [&[MEDIUM, DEVICE, 0, RADIO, 0, body.len() as u8 + 4, 1, OBJECT, 0, number], body].concat()
    }

    /// Message 0x02 with a channel and the toggle.
    fn channel(kind: u8, toggle: u8) -> Vec<u8> {
        let mut body = [0; 48];
        body[8] = kind;
        body[12] = toggle;
        from_phone(0x02, &body)
    }

    #[test]
    fn a_new_signal_is_reported_until_the_phone_has_it() {
        let mut radio = Radio::new(Network::default(), HZ);
        let level = |message: &[u8]| (message[9] == 0x83).then(|| message[12] as i8);
        radio.set_signal(3);
        assert_eq!(radio.due(0), None, "nobody listens yet");
        let (at, first) = radio.hear(0, &from_phone(0x0F, &[0, 0])).unwrap();
        assert_eq!((level(&first), radio.due(at)), (Some(-87), None));
        radio.set_signal(0);
        let mut reports = |from: u64| (from..from + 10_000_000 * CYCLES).step_by(100_000).filter_map(|now| level(&radio.due(now)?)).collect::<Vec<_>>();
        assert_eq!(reports(at), [-100; REPORTS as usize], "never without a bar");
        assert_eq!(reports(at + 10_000_000 * CYCLES), []);
    }

    #[test]
    fn every_absent_carrier_gets_a_failed_sync() {
        let mut radio = Radio::new(Network::default(), HZ);
        let (at, first) = radio.hear(0, &from_phone(0x56, &[1, 0, 0, 21, 0xFF, 0xFF, 0, 22, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF])).unwrap();
        assert_eq!((first[12], &first[16..18]), (1, &[0, 21][..]));
        assert_eq!(radio.due(at), None);
        let next = radio.due(at + DELAY_INSNS).unwrap();
        assert_eq!((next[12], &next[16..18]), (1, &[0, 22][..]));
        assert_eq!(radio.due(at + 2 * DELAY_INSNS), None);
    }

    #[test]
    fn the_phone_finds_the_cell_and_knows_its_own_burst() {
        let mut radio = Radio::new(Network::default(), HZ);
        let mut say = |now, message: &[u8]| radio.hear(now, message).map(|(at, m)| (at, m[9..].to_vec()));
        assert_eq!(say(0, &from_phone(0x55, &[3, 0])), Some((DELAY_INSNS, vec![0x8B, 0, 0x30, 0, 20, 0, 0xC4, 0, 0, 0, 0x80])));
        assert_eq!(say(0, &from_phone(0x57, &[0xC, 0])).unwrap().1, [0x8B, 0, 0xC0, 0, 0, 0, 0x80], "none in America");
        let (at, failed) = say(0, &from_phone(0x56, &[1, 0, 0, 21, 0xFF, 0xFF])).unwrap();
        assert_eq!((at, failed[0], failed[1], failed[3], &failed[7..9]), (DELAY_INSNS, 0x80, SCH, 1, &[0, 21][..]));
        // the burst of frame 1 is over when frame 2 begins
        let frame = 60_000 / 13 * CYCLES;
        let (at, burst) = say(0, &from_phone(0x56, &[1, 0, 0, 20, 0xFF, 0xFF])).unwrap();
        assert_eq!(at / frame, 2);
        assert_eq!(burst, [0x80, 0x40, 1, 0, 0, 0, 1, 0, 20, 0, 0, 4, 0, 4, 0]);
        // as a phone sends it that has not read its SIM card yet
        assert_eq!(say(0, &from_phone(0x11, &[6, 0, 0, 0, 0, 0, 0, 20, 0, 5, 1, 0, 0, 0])).unwrap(), (at, burst));
        // as the 5300 asks for type 13
        let (after, block) = say(at, &from_phone(0x11, &[3, 1, 0, 0, 0x80, 0xCE, 0, 20, 0, 0, 1, 0])).unwrap();
        assert_eq!((after / frame, &block[..2], &block[11..14]), (210, &[0x80, BCCH][..], &[0x01, 0x06, 0x00][..]));
        assert_eq!(say(at, &channel(BCCH, 0x40)).unwrap().1, [0x89, 1]);
        assert_eq!(say(at, &channel(CCCH, 0)).unwrap().1, [0x89, 0]);
        // the phone compares both (0xF05903F6)
        let (at, sent) = say(at, &from_phone(0x0C, &[0, 0, 0xA5, 0x3E])).unwrap();
        let [0x84, 0xA5, 0, 0, number] = sent[..] else { panic!("{sent:02X?}") };
        let assignment = (at..).step_by(100_000).find_map(|now| radio.due(now)).unwrap();
        assert_eq!(assignment[10], CCCH);
        assert_eq!(assignment[27..30], [0xA5, number >> 3, number << 5 | number % 26]);
        radio.hear(at, &from_phone(0x03, &[]));
        assert_eq!((at..at + 500 * frame).step_by(100_000).find_map(|now| radio.due(now)), None);
    }

    /// As the 5300 looks at type 13 between packets: to the broadcasts in frame 204, and back in frame 213.
    #[test]
    fn the_phone_looks_at_one_block_and_goes_back() {
        let mut radio = Radio::new(Network::default(), HZ);
        let frame = 60_000 / 13 * CYCLES;
        let timed = |kind: u8, toggle: u8, frame: u8| {
            let mut message = channel(kind, toggle | TIMED);
            message[25] = frame;
            message
        };
        radio.hear(0, &channel(PDCH, 0));
        let (begins, answer) = radio.hear(0, &timed(BCCH, 0, 204)).unwrap();
        assert_eq!((begins / frame, &answer[9..]), (204, &[0x89, 0][..]));
        let (ends, answer) = radio.hear(begins, &timed(PDCH, 0x40, 213)).unwrap();
        assert_eq!((ends / frame, &answer[9..]), (213, &[0x89, 1][..]));
        let blocks: Vec<_> = (begins..ends).step_by(100_000).filter_map(|now| Some((now / frame, radio.due(now)?)).filter(|(_, m)| m[9..11] == [0x80, BCCH])).collect();
        let [(at, block)] = &blocks[..] else { panic!("{blocks:02X?}") };
        assert_eq!((*at, &block[20..23]), (210, &[0x01, 0x06, 0x00][..]));
    }
}
