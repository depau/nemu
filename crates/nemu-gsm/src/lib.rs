//! A GSM network of one cell, without a radio. It speaks the standard messages with the phone's
//! firmware: a phone finds the cell, registers and shows the network's name. How the blocks get
//! to the firmware belongs to the model of the phone's radio chip.
//!
//! No sockets, no threads and no clock: every call gets the guest's time in microseconds, so
//! the same calls give the same blocks.
//!
//! **It connects to nothing by itself.** Emergency calls are forbidden in the system information, so
//! that a phone does not even try, and refused if it does. What it does not know is refused, too.
//!
//! Calls are refused, unless the caller connects them, see [`Cell::take_calls`]. A call stays on
//! the channel for signalling: the host carries the sound from phone to phone.
//!
//! Text messages are given to the caller, who says whether there is such a number, and brings the
//! phone others, see [`Cell::take_texts`] and [`Cell::deliver`].
//!
//! A phone can open a data connection (GPRS). Its IP packets are given to the caller, who
//! decides what becomes of them, see [`Cell::take_packet`].
//!
//! From the standards: bursts and blocks 3GPP TS 45.002, system information and channels
//! TS 44.018, the link TS 44.006, registration TS 24.008. There is one phone, one frequency and
//! one timeslot, with the channels combined as BCCH + CCCH + SDCCH/4, and another one for
//! packets. Nothing is encrypted: the
//! "air" is memory. Only blocks that a phone waits for are sent.

use std::collections::VecDeque;

mod bits;
mod calls;
mod gprs;
mod link;
mod messages;
mod operator;
mod packet;
pub mod ppp;
pub mod rlp;
pub mod smart;
pub mod text;
pub mod mms;

use calls::{Call, Next};
use gprs::Gprs;
use link::Link;
use packet::Packets;
use text::{Heard, Mail, Sent};
pub use calls::{cause, CallEvent};
pub use gprs::{HOST, LONGEST, PHONE};
pub use messages::Network;
pub use packet::SLOT;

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

/// So many packet blocks go into one block's time, in either direction: 10 KB/s. A real phone
/// has a timeslot for each; this one takes them from the same.
pub const BLOCKS: u8 = 4;

/// Frame numbers start again after this many.
const HYPERFRAME: u64 = 26 * 51 * 2048;
/// Frames for the phone that may wait: about 16 KB, or 6 s.
const WAITING: usize = 32;
/// Assignments that may wait; more bursts are not heard, and a phone sends them again. One in need
/// of a channel sends three.
const ASSIGNMENTS: usize = 8;
/// The phone comes to the packet channel within this many frames, or not at all: 2 s.
const COMES: u64 = 434;
/// A phone listens once in 9 groups of 51 frames, but not for some seconds after a conversation:
/// it is called for 30 s, and again after a minute.
const CALL: u64 = 6500;
const CALL_AGAIN: u64 = 13_000;
/// After a message the network waits so many frames for the next one, before it ends the conversation.
const MORE: u64 = 51;
/// A phone that does not come for a telephone call after so many frames cannot be reached: 10 s.
const COMES_TO_CALL: u64 = 2170;
/// After the network has hung up, the phone has so many frames to say goodbye: 3 s.
const GOODBYE: u64 = 650;
/// A phone that does not say whether it takes a message is let go after so many frames: 30 s.
const PATIENCE: u64 = 6500;
/// A phone that has just registered is still starting: it would listen, but never answer. 10 s.
const STARTS: u64 = 2170;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Channel {
    /// System information.
    Bcch,
    /// Paging and assignments.
    Ccch,
    /// The phone's own channel, for signalling.
    Sdcch,
    /// The slow one that goes with it.
    Sacch,
    /// The one for packets.
    Packet,
    /// The one of a call of data, for the frames of its data. Not saved, see
    /// [`without_traffic`].
    #[serde(skip)]
    Tch,
}

/// What the phone's receiver is tuned to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Tuned {
    Nothing,
    /// The BCCH, to read all system information.
    Broadcast,
    /// The CCCH.
    Common,
    /// The SDCCH and SACCH it was assigned.
    Dedicated,
    /// The channel for packets.
    Packet,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Event {
    /// A block for the phone. `frame` is the number of its last burst, which is over now.
    Block { channel: Channel, frame: u32, data: Block },
    /// A block on the packet channel. Its length tells how it is coded: 23 octets are coding
    /// scheme 1, 53 are number 4.
    Packet { frame: u32, data: Vec<u8> },
    /// The phone's turn to send a block on this channel.
    Turn(Channel),
}

/// See the module's description.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Cell {
    network: Network,
    tuned: Tuned,
    /// The first frame that was not looked at yet.
    frame: u64,
    /// The parts of the system information the phone wants, one bit for each of the 8 groups of
    /// frames; the highest is the first. On a channel of its own: 1 if that is the one for speech or data.
    wanted: u8,
    /// Assignments, and the first frame at which each may be complete.
    assignments: VecDeque<(u64, Block)>,
    link: Link,
    /// While the phone sends text messages or gets one.
    mail: Option<Mail>,
    /// Phones can send text messages. Otherwise they are refused.
    takes_texts: bool,
    /// The one that waits for [`Cell::answer_sent`].
    sent: Option<Sent>,
    /// The start page for the operator's message with the settings, until the phone is there.
    page: Option<String>,
    /// That message is the kind for old phones, see [`Cell::send_browser_settings`]. Not saved, as
    /// [`Cell::disconnect`] forgets the message.
    #[serde(skip)]
    old: bool,
    /// So many of the first messages in `texts` are the operator's.
    settings: usize,
    /// Text messages that the phone does not have yet.
    texts: VecDeque<Vec<u8>>,
    /// What became of the last one from [`Cell::deliver`].
    delivered: Option<Result<(), u8>>,
    /// While the phone gets messages: when the conversation ends if nothing comes, in frames.
    ends: Option<u64>,
    /// It is not called before this frame.
    ready: u64,
    /// The phone may make calls, and gets them. Otherwise they are refused.
    takes_calls: bool,
    /// The network answers calls of data. Not saved: the family knows it from the model.
    #[serde(skip)]
    takes_data: bool,
    call: Option<Call>,
    /// What the phone did with it.
    call_events: VecDeque<CallEvent>,
    /// When the phone was first called for that, in frames.
    called: Option<u64>,
    /// The number of the phone (IMSI) with its length, from its registration.
    identity: Vec<u8>,
    packets: Packets,
    gprs: Gprs,
    /// When the network last asked a phone to come to the packet channel, in frames.
    asked: u64,
    registered: bool,
    /// The time of day, as seconds since 1970 in UTC, at a guest time; and the time zone.
    clock: Option<(Time, u64, i8)>,
    #[serde(serialize_with = "without_traffic")]
    events: VecDeque<Event>,
}

/// What waits on a traffic channel is not saved: [`Cell::disconnect`] drops all events.
fn without_traffic<S: serde::Serializer>(events: &VecDeque<Event>, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(events.iter().filter(|event| {
        !matches!(event, Event::Turn(Channel::Tch))
    }))
}

#[cfg(feature = "snapshot-schema")]
pub fn snapshot_schema(tracer: &mut serde_reflection::Tracer) {
    tracer.trace_simple_type::<Channel>().unwrap();
    tracer.trace_simple_type::<Tuned>().unwrap();
    tracer.trace_simple_type::<Event>().unwrap();
    tracer.trace_simple_type::<CallEvent>().unwrap();
    calls::snapshot_schema(tracer);
    tracer.trace_simple_type::<Result<(), u8>>().unwrap();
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
            mail: None,
            page: None,
            old: false,
            takes_texts: false,
            sent: None,
            settings: 0,
            texts: VecDeque::new(),
            delivered: None,
            ends: None,
            ready: 0,
            takes_calls: false,
            takes_data: false,
            call: None,
            call_events: VecDeque::new(),
            called: None,
            identity: vec![],
            packets: Packets::default(),
            gprs: Gprs::default(),
            asked: 0,
            registered: false,
            clock: None,
            events: VecDeque::new(),
        }
    }

    /// End this execution's connections without retaining messages, packets or delivery
    /// acknowledgements that could be replayed after a snapshot restore. Keep the local
    /// subscriber registration: returning to the same area does not make a phone register
    /// again. Its data connection is part of that: the phone would go on to use it, and get no answer.
    /// The host must also close its actual links and reject old replies.
    ///
    /// True if the dedicated channel is retained briefly for a normal protocol release.
    /// The family must not report reception loss while that release is being delivered.
    pub fn disconnect(&mut self) -> bool {
        // Explicitly classify local subscriber state versus discarded connection work.
        // A new field must make that choice here, not inherit an unnoticed reset.
        let Self {
            network, clock, registered, identity, takes_texts, takes_calls, takes_data, call,
            tuned, frame, link, wanted, assignments: _, mail: _, sent: _,
            page: _, old: _, settings: _, texts: _, delivered: _, ends: _, ready: _,
            call_events: _, called: _, packets: _, gprs, asked: _, events: _,
        } = self;
        let had_call = call.is_some();
        let mut next = Self::new(network.clone());
        next.clock = *clock;
        next.registered = *registered;
        next.identity = identity.clone();
        next.takes_texts = *takes_texts;
        next.takes_calls = *takes_calls;
        next.takes_data = *takes_data;
        next.gprs = std::mem::take(gprs).quiet();
        let releasing = *tuned == Tuned::Dedicated;
        if releasing {
            // The guest must see a real release, especially while it rings or talks.
            // Keep only the LAPDm sequencing needed to finish it, never the outside call.
            next.tuned = *tuned;
            next.frame = *frame;
            next.wanted = *wanted;
            next.link = std::mem::take(link);
            let ending = call.take().filter(|call| !call.waits()).map(|mut call| {
                let message = call.hang_up(cause::AWAY);
                next.call = Some(call);
                message
            });
            next.link.finish_with(ending.unwrap_or_else(|| messages::RELEASE.to_vec()));
            next.ends = Some(*frame + GOODBYE);
        }
        if had_call {
            next.call_events.push_back(CallEvent::Ends(cause::AWAY));
        }
        *self = next;
        releasing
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
        self.mail = None;
        self.ends = None;
        self.sent = None;
        if self.call.take_if(|call| !call.waits()).is_some_and(|call| call.goes_on()) {
            self.call_events.push_back(CallEvent::Ends(cause::AWAY));
        }
        if tuned != Tuned::Packet {
            self.packets.leave();
        }
        self.wanted = if tuned == Tuned::Broadcast { 0xFF } else { 0 };
    }

    /// The phone leaves the CCCH for a moment and then tunes to it again. It would miss a call in between.
    pub fn look_away(&mut self, now: Time) {
        if self.tuned == Tuned::Common {
            self.tune(now, Tuned::Nothing);
        }
    }

    /// The phone wants these parts of the system information again, while it listens to the
    /// CCCH: a bit for each group of 51 frames in 8, the highest for the first.
    pub fn want_broadcast(&mut self, groups: u8) {
        self.wanted = groups;
    }

    /// Is the phone on a channel of its own, for a conversation with the network?
    pub fn on_own_channel(&self) -> bool {
        self.tuned == Tuned::Dedicated
    }

    /// Is the phone on the channel of a call of data, whose information goes in RLP frames?
    pub fn data_call(&self) -> bool {
        self.on_traffic() && self.call.as_ref().is_some_and(|call| call.data)
    }

    /// The system information in this group of 51 frames, of 8.
    pub fn system_information(&self, group: u32) -> Block {
        self.network.system_information(group % 8)
    }

    /// The content of a synchronisation burst.
    pub fn sync_burst(frame: u32) -> [u8; 4] {
        messages::sync_burst(frame)
    }

    /// The phone sends an access burst to ask for a channel. Returns the number of the frame
    /// it goes out in, which is the present one. The phone must learn the same number.
    pub fn access(&mut self, now: Time, reference: u8) -> u32 {
        let frame = frame_number(now);
        if self.tuned == Tuned::Common && self.assignments.len() < ASSIGNMENTS {
            // Of the references on 8 bits (TS 44.018 9.1.8), 8 are for a flow of packets, and 8 for one block.
            let assignment = match reference >> 3 {
                0b01110 | 0b01111 if self.packets.calls() => return frame,
                0b01110 => {
                    self.packets.ask();
                    self.asked = frames(now);
                    return frame;
                }
                0b01111 => {
                    self.packets.open_up();
                    self.asked = frames(now);
                    messages::packet_assignment(reference, frame)
                }
                _ => messages::assignment(reference, frame),
            };
            // its first burst comes after the phone's
            self.assignments.push_back((frames(now) + 5, assignment));
        }
        frame
    }

    /// A block from the phone.
    pub fn from_phone(&mut self, now: Time, channel: Channel, data: &Block) {
        if self.tuned != Tuned::Dedicated || channel != Channel::Sdcch {
            return; // the SACCH only has measurements
        }
        if let Some(mail) = &mut self.mail {
            if let Some(message) = mail.link.from_phone(data) {
                let heard = mail.hear(&message);
                self.answer_mail(heard);
            }
        }
        if let Some(message) = self.link.from_phone(data) {
            self.answer(now, &message);
        }
    }

    /// Send the phone the settings for its data connection, with this start page for the
    /// browser. The phone tells its user, who can save them.
    pub fn send_settings(&mut self, page: &str) {
        (self.page, self.old) = (Some(page.into()), false);
    }

    /// Is there a message that the phone has not received yet?
    pub fn is_sending(&self) -> bool {
        self.page.is_some() || self.settings > 0
    }

    /// Bring the phone the "browser settings" of the OTA settings specification, the way a
    /// network gives them to phones too old for the other document. It asks its user before it
    /// saves them.
    pub fn send_browser_settings(&mut self, page: &str) {
        (self.page, self.old) = (Some(page.into()), true);
    }

    /// Let phones send text messages. The caller then has to look at [`Cell::take_sent`].
    pub fn take_texts(&mut self) {
        self.takes_texts = true;
    }

    /// The text message that the phone is sending. It waits for [`Cell::answer_sent`], up to about
    /// half a minute.
    pub fn take_sent(&mut self) -> Option<Sent> {
        self.sent.take()
    }

    /// Accept the message, or refuse it because nobody has that number.
    pub fn answer_sent(&mut self, accepted: bool) {
        if let Some(mail) = &mut self.mail {
            mail.answer(if accepted { Ok(()) } else { Err(text::UNKNOWN) });
        }
    }

    /// Is the phone there, and does no other message wait for it?
    pub fn can_deliver(&self) -> bool {
        self.registered && self.texts.is_empty() && self.page.is_none()
    }

    /// Bring the phone a message from [`text`]. It is called until it comes.
    pub fn deliver(&mut self, message: Vec<u8>) {
        self.texts.push_back(message);
    }

    /// Does the phone have it, or for which cause does it not want it? 22 = it is full.
    pub fn take_delivered(&mut self) -> Option<Result<(), u8>> {
        self.delivered.take()
    }

    /// Let phones make calls, and call them. The caller then has to look at [`Cell::take_call`].
    pub fn take_calls(&mut self) {
        self.takes_calls = true;
    }

    /// Answer the phone's calls of data, whatever number they are for. For a family that carries
    /// [`Channel::Tch`]. Without this they are like any other call.
    pub fn take_data(&mut self) {
        self.takes_data = true;
    }

    /// What the phone did next with its call.
    pub fn take_call(&mut self) -> Option<CallEvent> {
        self.call_events.pop_front()
    }

    /// Is the phone there, and has no other call?
    pub fn can_call(&self) -> bool {
        self.takes_calls && self.registered && self.call.is_none()
    }

    /// Call the phone, from this number. Only after [`Cell::can_call`].
    pub fn call(&mut self, from: &str) {
        self.called = None;
        self.call = Some(Call::from(from));
    }

    /// Give the call a channel for speech, or for its data, when it is time: to be called after [`Cell::from_phone`], by a
    /// family that knows [`Cell::change_channel`]. Without one the phones of DCT3 count no call as answered.
    pub fn assign_channel(&mut self) {
        if let Some(call) = self.call.as_mut().filter(|call| call.goes_on()) {
            if call.wants_channel() {
                self.link.send(messages::traffic_channel(call.data));
            }
        }
    }

    /// The phone goes to the channel for speech or data that its call got, or back to the SDCCH. Its messages go
    /// on there, for all as [`Channel::Sdcch`], and for speech in the same frames. There is no speech in it.
    pub fn change_channel(&mut self, now: Time, traffic: bool) {
        if self.tuned == Tuned::Dedicated {
            self.wanted = traffic.into();
            self.frame = frames(now) + 1;
            self.events.clear();
            self.link = std::mem::take(&mut self.link).moved();
        }
    }

    /// Is the phone on the channel for speech or data?
    pub fn on_traffic(&self) -> bool {
        self.tuned == Tuned::Dedicated && self.wanted != 0
    }

    /// The phone that this one calls rings.
    pub fn other_rings(&mut self) {
        if let Some(call) = &self.call {
            self.link.send(call.other_rings());
        }
    }

    /// Somebody takes the call that this phone makes.
    pub fn other_answers(&mut self) {
        if let Some(call) = &self.call {
            self.link.send(call.other_answers());
        }
    }

    /// The other side ends the call, or there is none, for this [`cause`].
    pub fn hang_up(&mut self, cause: u8) {
        self.call.take_if(|call| call.waits());
        if let Some(call) = &mut self.call {
            self.link.send(call.hang_up(cause));
            self.ends = Some(self.frame + GOODBYE);
        }
    }

    fn follow_call(&mut self, next: Next) {
        next.say.into_iter().for_each(|message| self.link.send(message));
        self.call_events.extend(next.tell);
        if next.done {
            self.call = None;
            self.link.send(messages::RELEASE.to_vec());
        }
    }

    fn answer_mail(&mut self, heard: Heard) {
        match heard {
            Heard::Nothing => return,
            Heard::Sent(sent) => return self.sent = Some(sent),
            Heard::Done => {}
            Heard::Taken(result) => {
                self.called = None; // the next one need not wait
                self.texts.pop_front();
                if self.settings == 0 {
                    self.delivered = Some(result);
                } else if result.is_err() {
                    self.texts.drain(..self.settings - 1);
                    self.settings = 0;
                } else {
                    self.settings -= 1;
                }
                return self.ends = Some(self.frame + MORE);
            }
        }
        if self.call.is_none() {
            self.link.send(messages::RELEASE.to_vec());
        }
    }

    /// A block from the phone on the packet channel.
    pub fn packet_from_phone(&mut self, data: &[u8]) {
        for frame in self.packets.from_phone(data) {
            self.gprs.hear(&frame, &self.network.routing_area(), &mut self.packets.queue);
            // answers do not look for room; a phone waits for each before it asks for more
            self.packets.queue.truncate(2 * WAITING);
        }
    }

    /// Does the phone have a connection for packets?
    pub fn connected(&self) -> bool {
        self.gprs.connected()
    }

    /// The next IP packet from the phone.
    pub fn take_packet(&mut self) -> Option<Vec<u8>> {
        self.gprs.packets.pop_front()
    }

    /// Is there room for another IP packet to the phone? It is slow.
    pub fn has_room(&self) -> bool {
        self.packets.queue.len() < WAITING
    }

    /// An IP packet for the phone, to its address [`PHONE`]. It is lost if the phone has no
    /// connection.
    pub fn send_packet(&mut self, packet: &[u8]) {
        self.gprs.send(packet, &mut self.packets.queue);
    }

    /// What happens next, if it is due.
    pub fn to_phone(&mut self, now: Time) -> Option<Event> {
        while self.events.is_empty() && self.tuned != Tuned::Nothing && self.frame <= frames(now) {
            self.look_at_frame();
            self.frame += 1;
        }
        self.events.pop_front()
    }

    /// Is the phone called in this frame? In all blocks in which it may listen, and again after
    /// a while if it does not come.
    fn calls(&mut self) -> bool {
        if !self.registered || self.frame < self.ready || !self.assignments.is_empty() {
            return false;
        }
        if let Some(page) = self.page.take() {
            let settings = if self.old {
                vec![operator::browser(&page)]
            } else {
                operator::settings(self.network.name(), &page, self.identity.get(1..).unwrap_or_default())
            };
            self.texts.drain(..self.settings); // those of an earlier page
            self.settings = settings.len();
            settings.into_iter().rev().for_each(|part| self.texts.push_front(part));
        }
        let telephone = self.call.as_ref().is_some_and(Call::waits);
        if self.texts.is_empty() && !telephone {
            return false;
        }
        let since = self.called.filter(|since| self.frame <= since + CALL_AGAIN).unwrap_or(self.frame);
        self.called = Some(since);
        if telephone && self.frame >= since + COMES_TO_CALL {
            self.call = None;
            self.call_events.push_back(CallEvent::Ends(cause::AWAY));
        }
        self.frame < since + CALL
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
                if self.assignments.is_empty() {
                    if self.frame > self.asked + COMES {
                        self.packets.leave();
                    }
                    if let Some(call) = self.packets.open_down() {
                        self.asked = self.frame;
                        self.assignments.push_back((self.frame, call));
                    }
                }
                if !COMMON_ENDS.contains(&place) {
                    return;
                }
                match self.assignments.pop_front_if(|a| a.0 <= self.frame) {
                    Some((_, assignment)) => (Channel::Ccch, assignment),
                    // Phones do not miss the blocks in which nobody is called.
                    None if !self.calls() => return,
                    None => (Channel::Ccch, messages::page(&self.identity)),
                }
            }
            // Three blocks of 4 frames, then one frame without any.
            (Tuned::Packet, _) => match last % 13 {
                1 | 5 | 9 if self.packets.turn() => return self.events.push_back(Event::Turn(Channel::Packet)),
                3 | 7 | 11 => {
                    for _ in 0..BLOCKS {
                        let Some(data) = self.packets.to_phone() else { break };
                        // the phone reads that first
                        let control = data.len() == size_of::<Block>();
                        self.events.push_back(Event::Packet { frame: last, data });
                        if control {
                            break;
                        }
                    }
                    return;
                }
                _ => return,
            },
            (Tuned::Dedicated, 26) => {
                if let Some(ends) = self.ends {
                    if let (Some(next), Some(mail)) = (self.texts.front(), self.mail.as_mut().filter(|mail| !mail.brings())) {
                        mail.bring(next);
                        self.ends = Some(self.frame + PATIENCE);
                    } else if ends <= self.frame {
                        self.link.send(messages::RELEASE.to_vec());
                        self.ends = None;
                    }
                }
                let link = match &mut self.mail {
                    Some(mail) if !self.link.replies() && !mail.link.quiet() => &mut mail.link,
                    _ => &mut self.link,
                };
                (Channel::Sdcch, link.to_phone())
            }
            // The traffic channel of a call of data: a 26-frame multiframe turns every
            // 120 ms. Its twelfth frame carries the slow information, and the frames
            // between the blocks carry the call's signalling: a block every four.
            (Tuned::Dedicated, 12) if self.data_call() => {
                return self.events.push_back(Event::Block { channel: Channel::Sacch, frame: last, data: self.network.slow_information((self.frame / 26) as u32) });
            }
            (Tuned::Dedicated, place) if self.data_call() && matches!(place, 0 | 4 | 8 | 16 | 20 | 24) => {
                self.events.push_back(Event::Turn(Channel::Tch));
                let link = match &mut self.mail {
                    Some(mail) if !self.link.replies() && !mail.link.quiet() => &mut mail.link,
                    _ => &mut self.link,
                };
                if !link.quiet() {
                    return self.events.push_back(Event::Block { channel: Channel::Sdcch, frame: last, data: link.to_phone() });
                }
                return;
            }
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
                self.ready = self.frame + STARTS;
                self.identity = body.iter().skip(7).take(9).copied().collect();
                let time = self.clock.map(|(at, utc, zone)| (utc + now.saturating_sub(at) / 1_000_000, zone));
                self.link.send(self.network.registered());
                self.link.send(self.network.names(time));
            }
            // paging response, for a call first
            (messages::RR, 0x27, _) if self.call.as_ref().is_some_and(Call::waits) => {
                let setup = self.call.as_mut().and_then(Call::arrives);
                return setup.into_iter().for_each(|setup| self.link.send(setup));
            }
            // the phone has taken the traffic channel of its call: the other side is on it
            (messages::RR, 0x29, _) if self.data_call() => {
                if let Some(connect) = self.call.as_ref().map(Call::other_answers) {
                    self.link.send(connect);
                }
                return;
            }
            (messages::RR, 0x27, _) if !self.texts.is_empty() => {
                self.mail = Some(Mail::bringing(&self.texts[0]));
                self.ends = Some(self.frame + PATIENCE);
                return;
            }
            // CM service request for text messages, or for the next one
            (messages::MM, 0x24, [service, ..]) if service & 0xF == 4 && self.takes_texts => {
                match &mut self.mail {
                    Some(mail) => mail.more = mail.more.saturating_add(1),
                    None => self.mail = Some(Mail::taking()),
                }
                return self.link.send(messages::ACCEPTED.to_vec());
            }
            // IMSI detach: the phone switches off
            (messages::MM, 0x01, _) => self.registered = false,
            // CM service request for a call. It is refused only in the next step, because
            // then a phone shows the reason.
            (messages::MM, 0x24, [service, ..]) if service & 0xF == 1 => {
                return self.link.send(messages::ACCEPTED.to_vec());
            }
            (messages::CC, 0x05, _) if (self.takes_calls || self.takes_data && calls::data(body)) && self.call.is_none() => {
                if let Some((call, next)) = Call::to(*protocol, body, self.takes_data) {
                    self.call = Some(call);
                    return self.follow_call(next);
                }
                self.link.send(messages::no_call(protocol | 0x80));
            }
            (messages::CC, kind, _) if self.call.as_ref().is_some_and(|call| call.is(*protocol)) => {
                let next = self.call.as_mut().map(|call| call.hear(kind, body)).unwrap_or_default();
                return self.follow_call(next);
            }
            // another call beside the one there is
            (messages::CC, 0x05, _) if self.call.is_some() => return self.link.send(messages::no_call(protocol | 0x80)),
            // Setup, and emergency setup. The phone's identifier of the call gets the bit for
            // the other side.
            (messages::CC, 0x05 | 0x0E, _) => self.link.send(messages::no_call(protocol | 0x80)),
            // CM service request for anything else, and re-establishment. The 2700 marks a text
            // message as failed then.
            (messages::MM, 0x24 | 0x28, _) => self.link.send(messages::REFUSED.to_vec()),
            // status, a change of classmark, a pause for packets, the channel for speech taken or
            // not: nothing to say
            (messages::MM, 0x31, _) | (messages::RR, 0x12 | 0x16 | 0x29 | 0x2F | 0x34, _) => return,
            _ => {}
        }
        self.link.send(messages::RELEASE.to_vec());
    }
}

#[cfg(test)]
mod tests;
