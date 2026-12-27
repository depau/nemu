//! A GSM network of one cell, without a radio. It speaks the standard messages with the phone's
//! firmware: a phone finds the cell, registers and shows the network's name. How the blocks get
//! to the firmware belongs to the model of the phone's radio chip.
//!
//! No sockets, no threads and no clock: every call gets the guest's time in microseconds, so
//! the same calls give the same blocks.
//!
//! **It connects to nothing.** Calls, text messages and everything else are refused. Emergency
//! calls are forbidden in the system information, so that a phone does not even try, and refused
//! if it does. Nobody calls the phone either.
//!
//! From the standards: bursts and blocks 3GPP TS 45.002, system information and channels
//! TS 44.018, the link TS 44.006, registration TS 24.008. There is one phone, one frequency and
//! one timeslot, with the channels combined as BCCH + CCCH + SDCCH/4. Nothing is encrypted: the
//! "air" is memory. Only blocks that a phone waits for are sent.

use std::collections::VecDeque;

mod link;
mod messages;

use link::Link;
pub use messages::Network;

/// Microseconds of the guest's time.
pub type Time = u64;
/// What one block carries on the channels that this cell has.
pub type Block = [u8; 23];

/// The cell's frequency.
pub const ARFCN: u16 = 20;
/// Its colour codes, by which a phone tells cells on one frequency apart.
pub const BSIC: u8 = 1;
/// How strong the phone receives it, in dBm. This is a good signal.
pub const LEVEL: i8 = -60;

/// Frame numbers start again after this many.
const HYPERFRAME: u64 = 26 * 51 * 2048;
/// The frames after the three CCCH blocks in 51 frames.
const COMMON_ENDS: [u32; 3] = [10, 16, 20];

/// A time in frames of 60/13 ms.
fn frames(now: Time) -> u64 {
    (u128::from(now) * 13 / 60_000) as u64
}

/// The number of the frame that a time is in.
pub fn frame_number(now: Time) -> u32 {
    (frames(now) % HYPERFRAME) as u32
}

/// When the next frame begins.
pub fn next_frame(now: Time) -> Time {
    ((u128::from(frames(now)) + 1) * 60_000).div_ceil(13) as Time
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    /// System information.
    Bcch,
    /// Paging and assignments.
    Ccch,
    /// The phone's own channel, for signalling.
    Sdcch,
    /// The slow one that goes with it.
    Sacch,
}

/// What the phone's receiver is tuned to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tuned {
    Nothing,
    /// The BCCH, to read all system information.
    Broadcast,
    /// The CCCH.
    Common,
    /// The SDCCH and SACCH it was assigned.
    Dedicated,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A block for the phone. `frame` is the number of its last burst, which is over now.
    Block { channel: Channel, frame: u32, data: Block },
    /// The phone's turn to send a block on this channel.
    Turn(Channel),
}

/// See the module's description.
#[derive(Debug)]
pub struct Cell {
    network: Network,
    tuned: Tuned,
    /// The first frame that was not looked at yet.
    frame: u64,
    /// The parts of the system information the phone wants, one bit for each of the 8 groups of
    /// frames; the highest is the first.
    wanted: u8,
    /// Assignments, and the first frame at which each may be complete.
    assignments: VecDeque<(u64, Block)>,
    link: Link,
    registered: bool,
    /// The time of day, as seconds since 1970 in UTC, at a guest time; and the time zone.
    clock: Option<(Time, u64, i8)>,
    events: VecDeque<Event>,
}

impl Cell {
    pub fn new(network: Network) -> Self {
        Cell {
            network,
            tuned: Tuned::Nothing,
            frame: 0,
            wanted: 0,
            assignments: VecDeque::new(),
            link: Link::default(),
            registered: false,
            clock: None,
            events: VecDeque::new(),
        }
    }

    /// Has the phone registered, and not signed off since?
    pub fn registered(&self) -> bool {
        self.registered
    }

    /// Tell phones the time when they register: seconds since 1970 in UTC, and the time zone in
    /// quarters of an hour east of it, less than 80. Most phones only take it if their owner has
    /// switched that on. Without this call the network does not know the time.
    ///
    /// The time goes on with the guest's.
    pub fn set_clock(&mut self, now: Time, utc: u64, zone: i8) {
        self.clock = Some((now, utc, zone));
    }

    /// The guest stood still for this long.
    pub fn advance_clock(&mut self, seconds: u64) {
        if let Some((_, utc, _)) = &mut self.clock {
            *utc += seconds;
        }
    }

    /// The phone tunes its receiver. Only blocks it can receive are sent.
    pub fn tune(&mut self, now: Time, tuned: Tuned) {
        if self.tuned == tuned {
            return;
        }
        self.tuned = tuned;
        self.frame = frames(now) + 1;
        self.events.clear();
        self.assignments.clear();
        self.link = Link::default();
        self.wanted = if tuned == Tuned::Broadcast { 0xFF } else { 0 };
    }

    /// The phone wants these parts of the system information again, while it listens to the
    /// CCCH: a bit for each group of 51 frames in 8, the highest for the first.
    pub fn want_broadcast(&mut self, groups: u8) {
        self.wanted = groups;
    }

    /// The content of a synchronisation burst.
    pub fn sync_burst(frame: u32) -> [u8; 4] {
        messages::sync_burst(frame)
    }

    /// The phone sends an access burst to ask for a channel. Returns the number of the frame
    /// it goes out in, which is the present one. The phone must learn the same number.
    pub fn access(&mut self, now: Time, reference: u8) -> u32 {
        let frame = frame_number(now);
        if self.tuned == Tuned::Common {
            // its first burst comes after the phone's
            self.assignments.push_back((frames(now) + 5, messages::assignment(reference, frame)));
        }
        frame
    }

    /// A block from the phone.
    pub fn from_phone(&mut self, now: Time, channel: Channel, data: &Block) {
        if self.tuned != Tuned::Dedicated || channel != Channel::Sdcch {
            return; // the SACCH only has measurements
        }
        if let Some(message) = self.link.from_phone(data) {
            self.answer(now, &message);
        }
    }

    /// What happens next, if it is due.
    pub fn to_phone(&mut self, now: Time) -> Option<Event> {
        while self.events.is_empty() && self.tuned != Tuned::Nothing && self.frame <= frames(now) {
            self.look_at_frame();
            self.frame += 1;
        }
        self.events.pop_front()
    }

    /// The channels' places in the frames. A block is sent in the frame after its last burst.
    fn look_at_frame(&mut self) {
        let last = ((self.frame + HYPERFRAME - 1) % HYPERFRAME) as u32;
        let frame = (self.frame % HYPERFRAME) as u32;
        let (group, place) = (frame / 51, frame % 51);
        let (channel, data) = match (self.tuned, place) {
            (Tuned::Broadcast | Tuned::Common, 6) if self.wanted << (group % 8) & 0x80 != 0 => {
                (Channel::Bcch, self.network.system_information(group % 8))
            }
            (Tuned::Common, _) => {
                // Nobody is called, so there is nothing to page. Phones do not miss it.
                if !COMMON_ENDS.contains(&place) {
                    return;
                }
                match self.assignments.pop_front_if(|a| a.0 <= self.frame) {
                    Some((_, assignment)) => (Channel::Ccch, assignment),
                    None => return,
                }
            }
            (Tuned::Dedicated, 26) => (Channel::Sdcch, self.link.to_phone()),
            (Tuned::Dedicated, 46) if group % 2 == 0 => (Channel::Sacch, self.network.slow_information(group / 2)),
            (Tuned::Dedicated, 36) => return self.events.push_back(Event::Turn(Channel::Sdcch)),
            (Tuned::Dedicated, 5) if group % 2 == 1 => return self.events.push_back(Event::Turn(Channel::Sacch)),
            _ => return,
        };
        self.events.push_back(Event::Block { channel, frame: last, data });
    }

    /// The network's side of a conversation. Whatever the phone wants, it ends with the release
    /// of the channel.
    fn answer(&mut self, now: Time, message: &[u8]) {
        let [protocol, kind, body @ ..] = message else { return };
        // the top bits of the type are a counter
        match (protocol & 0xF, kind & 0x3F, body) {
            // location updating request
            (messages::MM, 0x08, _) => {
                self.registered = true;
                let time = self.clock.map(|(at, utc, zone)| (utc + now.saturating_sub(at) / 1_000_000, zone));
                self.link.send(self.network.registered());
                self.link.send(self.network.names(time));
            }
            // IMSI detach: the phone switches off
            (messages::MM, 0x01, _) => self.registered = false,
            // CM service request for a call. It is refused only in the next step, because
            // then a phone shows the reason.
            (messages::MM, 0x24, [service, ..]) if service & 0xF == 1 => {
                return self.link.send(messages::ACCEPTED.to_vec());
            }
            // Setup, and emergency setup. The phone's identifier of the call gets the bit for
            // the other side.
            (messages::CC, 0x05 | 0x0E, _) => self.link.send(messages::no_call(protocol | 0x80)),
            // CM service request for anything else, and re-establishment. The 2700 marks a text
            // message as failed then.
            (messages::MM, 0x24 | 0x28, _) => self.link.send(messages::REFUSED.to_vec()),
            // status, a change of classmark: nothing to say
            (messages::MM, 0x31, _) | (messages::RR, 0x12 | 0x16, _) => return,
            _ => {}
        }
        self.link.send(messages::RELEASE.to_vec());
    }
}

#[cfg(test)]
mod tests;
