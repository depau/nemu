//! The packet channel of one phone: RLC and MAC, 3GPP TS 44.060. They carry the frames of
//! [`crate::gprs`] in blocks, in a "temporary block flow" for each direction.
//!
//! As no block is ever lost here, nothing is sent twice, and a flow towards the phone runs in
//! the unacknowledged mode. There is one timeslot, and the phone sends when it is told.

use std::collections::VecDeque;

use crate::bits::{read, Writer};
use crate::Block;

/// The number of a flow, the same in both directions.
const FLOW: u32 = 1;
/// The phone's turns have this number (USF).
const TURN: u32 = 1;
/// The packet channel's timeslot.
pub const SLOT: u8 = 1;
/// Coding scheme 4 for data: the most octets, and no protection, which the "air" does not need.
const CODING: u32 = 3;
/// Octets of data in such a block, behind its header of 3.
const DATA: usize = 50;
/// The phone may send this many blocks until the network confirms them. It stops at 64.
const CONFIRM: u32 = 16;
/// Blocks for the phone until it is asked something, so that it can say that it wants to send.
const ASK: u8 = 12;
/// Blocks until the network stops waiting for an answer. It is due after 13 frames, or up to
/// 12 blocks.
const PATIENCE: u8 = 24;
/// Blocks for which a flow to the phone goes on after the last frame. The phone can only say that it wants to send
/// while it lasts: the answer to its last block has no place for that.
const LINGER: u8 = 16;
/// Blocks until such a flow asks again. The phone misses a question while it changes its channels \[H\].
const AGAIN: u8 = 4;
/// Blocks after which a flow without frames needs a sign of life. The phone gives it up after 5 s.
const ALIVE: u8 = 50;
/// Frames until a phone that left with a wish is called. It asks after 1 or 2 by itself, and a call would win.
const COURTESY: u8 = 20;
/// A phone that has been called so often is not there.
const CALLS: u8 = 5;
/// The longest frame there can be.
const LONGEST: usize = 1600;
const FILL: u8 = 0x2B;

/// A flow from the phone.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Up {
    /// Blocks that have arrived, and at the last confirmation.
    count: u32,
    confirmed: u32,
    /// How often it was the phone's turn, up to 2.
    turns: u8,
    /// Tell the phone what has arrived.
    confirm: bool,
    /// The last block is here.
    complete: bool,
    /// Blocks left for the phone's answer to the last confirmation.
    asked: u8,
    /// The start of a frame.
    partial: Vec<u8>,
}

/// A flow to the phone.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Down {
    /// The number of the next block.
    next: u8,
    /// Octets of the first frame in the queue that are sent.
    done: usize,
    /// Blocks since the last question, and those left for its answer.
    open: u8,
    asked: u8,
    /// Blocks since the last frame.
    idle: u8,
    /// The last block is sent.
    complete: bool,
}

impl Down {
    /// The header of the next block. `whole`: no lengths follow.
    fn head(&mut self, ask: bool, last: bool, whole: bool) -> [u8; 3] {
        if ask {
            (self.open, self.asked) = (0, PATIENCE);
        }
        self.complete = last;
        let head = [u8::from(ask) << 3, (FLOW as u8) << 1 | u8::from(last), self.next << 1 | u8::from(whole)];
        self.next = (self.next + 1) & 0x7F;
        head
    }

    /// A block with a frame that means nothing (TS 44.064 6.4.2.2), and a question.
    fn nothing(&mut self, last: bool) -> Vec<u8> {
        const EMPTY: u8 = DATA as u8 - 1;
        let mut block = [&self.head(true, last, false)[..], &[EMPTY << 2 | 1, 0x43, 0xC0, 0x01]].concat();
        block.resize(3 + DATA, FILL);
        block
    }
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Packets {
    /// Frames for the phone.
    pub queue: VecDeque<Vec<u8>>,
    /// The phone's name on this channel (TLLI), from its last flow.
    phone: Option<u32>,
    up: Option<Up>,
    down: Option<Down>,
    /// How often the phone was called since it was last heard.
    called: u8,
    /// The phone wants to send, and has no flow for it.
    wants_up: bool,
    /// It wants to send a lot, and gets a flow at once. For a few octets it has to leave the channel and ask with a
    /// burst: if it gets a flow for those here, it never uses another one, not even after it left \[H\].
    much: bool,
    /// It got one during this visit. It accepts a second one, but never uses it \[H\]: it has to leave first.
    granted: bool,
    /// Frames left until it may be called.
    courtesy: u8,
    /// It has to be called even if there is nothing for it.
    curious: bool,
    /// The last flow has ended, and the phone is about to leave.
    ended: bool,
}

impl Packets {
    /// The phone has left the channel. A frame that was begun starts again.
    pub fn leave(&mut self) {
        let queue = std::mem::take(&mut self.queue);
        let courtesy = if self.wants_up { COURTESY } else { self.courtesy };
        *self = Packets { queue, phone: self.phone, called: self.called, courtesy, ..Default::default() };
    }

    /// The phone asked for a flow with a burst, and is told of it.
    pub fn open_up(&mut self) {
        self.leave();
        self.courtesy = 0;
        self.up = Some(Up::default());
    }

    /// The phone asked for room for one block, in which it would say what it needs. It does that if it left with the
    /// wish to send a lot \[H\]. It tells it as well in the flow of a call, which needs no more messages.
    pub fn ask(&mut self) {
        self.leave();
        (self.curious, self.courtesy) = (true, 0);
    }

    /// The phone is called. It takes that call, also if it has sent a burst.
    pub fn calls(&self) -> bool {
        self.down.is_some()
    }

    /// Open a flow to a phone that is not on the channel, if there is something to send. To be asked in every frame.
    /// Returns the message for it.
    pub fn open_down(&mut self) -> Option<Block> {
        let phone = self.phone.filter(|_| self.up.is_none() && self.down.is_none() && (self.curious || !self.queue.is_empty()))?;
        if self.courtesy > 0 {
            self.courtesy -= 1;
            return None;
        }
        if self.called == CALLS {
            self.queue.clear();
            self.curious = false;
            return None;
        }
        self.called += 1;
        self.curious = false;
        self.down = Some(Down::default());
        Some(call(phone))
    }

    /// May the phone send a block?
    pub fn turn(&mut self) -> bool {
        if let Some(up) = self.up.as_mut().filter(|up| !up.complete || up.turns < 2) {
            up.turns = (up.turns + 1).min(2);
            return true;
        }
        self.down.as_ref().is_some_and(|down| down.asked != 0)
    }

    /// The next block for the phone.
    pub fn to_phone(&mut self) -> Option<Vec<u8>> {
        if self.ended {
            return None;
        }
        if let Some(up) = &mut self.up {
            if up.turns < 2 {
                // The 2700 only believes that the flow is its own if the network says so after
                // its second turn (0xF04F2E60).
                return None;
            }
            up.asked = up.asked.saturating_sub(1);
            // A flow to the phone starts before the last one from it ends: that saves the way
            // through the common channel.
            let last = up.complete && up.asked == 0 && (self.down.is_some() || self.queue.is_empty());
            if up.confirm || last {
                (up.confirm, up.confirmed) = (false, up.count);
                up.asked = if last { PATIENCE } else { 0 };
                return Some(confirmation(up, last, self.phone?).into());
            }
        }
        if self.down.is_none() && self.wants_up {
            self.ended = true;
            return None;
        }
        match &mut self.down {
            None if self.queue.is_empty() => None,
            // It would not listen to one that starts while it still sends \[H\].
            None if self.up.as_ref().is_some_and(|up| !up.complete) => None,
            None => {
                self.down = Some(Down::default());
                Some(assign_down(self.phone?).into())
            }
            Some(down) => {
                down.asked = down.asked.saturating_sub(1);
                if down.complete {
                    if down.asked == 0 {
                        self.down = None; // no answer
                    }
                    return None;
                }
                if down.done > 0 || !self.queue.is_empty() && !self.wants_up {
                    down.idle = 0;
                    return Some(self.data());
                }
                if self.wants_up {
                    if !self.much || self.granted {
                        return Some(down.nothing(true));
                    }
                    (self.wants_up, self.granted) = (false, true);
                    self.up = Some(Up::default());
                    return Some(assign_up(self.phone?).into());
                }
                if self.up.is_some() {
                    // It stays open for what comes later: a second one in the same visit is not taken \[H\].
                    (down.idle, down.open) = (0, down.open + 1);
                    return (down.open >= ALIVE).then(|| down.nothing(false));
                }
                down.idle += 1;
                // It ends when the phone has answered that it wants nothing, or does not answer at all.
                let last = down.idle >= LINGER && down.asked == 0 || down.idle == 4 * LINGER;
                (last || down.asked == 0 || down.idle % AGAIN == 0).then(|| down.nothing(last))
            }
        }
    }

    /// A block with the next frames in the queue.
    fn data(&mut self) -> Vec<u8> {
        let down = self.down.as_mut().unwrap();
        // Length, "more frames in this block", "no more lengths". The bits are set below.
        let (mut lengths, mut data) = (vec![], vec![]);
        let (mut open, mut ended) = (false, false);
        while let Some(frame) = self.queue.front() {
            let rest = &frame[down.done..];
            let room = DATA - lengths.len() - data.len();
            if room == 0 || ended && self.wants_up {
                break;
            }
            if rest.len() < room {
                lengths.push((rest.len() as u8) << 2);
                open = false;
                data.extend(rest);
                self.queue.pop_front();
                down.done = 0;
                ended = true;
                continue;
            }
            // The end would fit, but not its length: a length of 0 says that the frame goes on.
            let part = if rest.len() == room {
                lengths.push(0);
                room - 1
            } else {
                open = true;
                room
            };
            data.extend(&rest[..part]);
            down.done += part;
            break;
        }
        let count = lengths.len();
        for (i, length) in lengths.iter_mut().enumerate() {
            let last = i + 1 == count;
            *length |= u8::from(!last || open && *length != 0) << 1 | u8::from(last);
        }
        down.open += 1;
        let ask = self.queue.is_empty() || down.open == ASK;
        let head = down.head(ask, false, count == 0);
        let mut block = [&head[..], &lengths, &data].concat();
        block.resize(3 + DATA, FILL);
        block
    }

    /// A block from the phone. Returns the frames that are complete with it.
    pub fn from_phone(&mut self, block: &[u8]) -> Vec<Vec<u8>> {
        self.called = 0;
        match block {
            [head, flow, number, rest @ ..] if head >> 6 == 0 => self.data_from_phone([*head, *flow, *number], rest),
            [head, kind, ..] if head >> 6 == 1 => {
                let (up, down) = (&mut self.up, &mut self.down);
                match kind >> 2 {
                    // Packet control acknowledgement
                    0x01 if up.as_ref().is_some_and(|up| up.complete) => {
                        *up = None;
                        self.ended = down.is_none();
                    }
                    // It has the last block, or does not know the flow to it \[H\] and has to leave first.
                    0x01 => self.ended |= down.take().is_some_and(|down| !down.complete),
                    // Packet downlink ack/nack, perhaps with a wish for a flow
                    0x02 => {
                        if up.is_none() && read(block, 91, 1) != 0 {
                            // how many octets; 0 stands for "many" \[H\]
                            (self.wants_up, self.much) = (true, read(block, 100, 16) == 0);
                        }
                        if let Some(d) = down {
                            d.asked = 0;
                            if d.complete {
                                *down = None;
                            }
                        }
                    }
                    _ => {}
                }
                vec![]
            }
            _ => vec![],
        }
    }

    fn data_from_phone(&mut self, [head, flow, number]: [u8; 3], mut rest: &[u8]) -> Vec<Vec<u8>> {
        let mut frames = vec![];
        let Some(up) = &mut self.up else { return frames };
        let mut take = |n: usize| {
            let (part, after) = rest.split_at(n.min(rest.len()));
            rest = after;
            part
        };
        let mut lengths = vec![];
        let mut more = number & 1 == 0;
        while more {
            let [length] = *take(1) else { return frames };
            lengths.push(length);
            more = length & 1 == 0;
        }
        if flow & 1 != 0 {
            // It names itself until the network has repeated the name.
            let Ok(name) = take(4).try_into() else { return frames };
            self.phone = Some(u32::from_be_bytes(name));
            up.confirm |= up.confirmed == 0;
        }
        if flow & 0x40 != 0 {
            take(1); // what kind of data this is
        }
        if u32::from(number >> 1) != up.count % 128 {
            up.confirm |= !up.complete; // it has been here before
            return frames;
        }
        up.count += 1;
        // the phone waits, or is about to
        up.confirm |= head & 2 != 0 || up.count - up.confirmed == CONFIRM;
        let mut open = true;
        for length in lengths {
            if length >> 2 == 0 {
                break;
            }
            up.partial.extend(take((length >> 2).into()));
            frames.push(std::mem::take(&mut up.partial));
            open = length & 2 != 0;
        }
        if open {
            up.partial.extend(take(DATA));
            up.partial.truncate(LONGEST);
        }
        if head >> 2 & 0xF == 0 {
            up.complete = true;
            if !up.partial.is_empty() {
                frames.push(std::mem::take(&mut up.partial));
            }
        }
        frames
    }
}

/// A control block: its header, and 22 octets.
fn control(ask: bool, fields: Writer<22>) -> Block {
    let mut block = [0x40 | u8::from(ask) << 3; 23];
    block[1..].copy_from_slice(&fields.octets);
    block
}

/// Packet uplink ack/nack: everything has arrived. After the `last` one the flow is over.
fn confirmation(up: &Up, last: bool, phone: u32) -> Block {
    let seen = 1u64.checked_shl(up.count).map_or(u64::MAX, |bit| bit - 1);
    let fields = Writer::new().put(6, 0x09).put(2, 0).put(2, 0).put(5, FLOW).put(1, 0).put(2, CODING);
    let fields = fields.put(1, last.into()).put(7, up.count % 128).put(32, (seen >> 32) as u32).put(32, seen as u32);
    // the phone's name; no timing, power, extension or fixed turns
    control(last, fields.put(1, 1).put(32, phone).put(4, 0))
}

/// Packet uplink assignment, for a phone that has asked for a flow in one to it.
fn assign_up(phone: u32) -> Block {
    let fields = Writer::new().put(6, 0x0A).put(2, 0).put(1, 0).put(2, 0b10).put(32, phone).put(1, 0);
    // coding, also for the first blocks; no timing, no frequencies; dynamic: one block for each turn, no power
    let fields = fields.put(2, CODING).put(1, 1).put(2, 0).put(1, 0).put(2, 0b01).put(1, 0).put(1, 0).put(1, 0);
    // the flow, as many blocks as it wants, from now on; the turns on this slot
    let fields = fields.put(1, 1).put(5, FLOW).put(1, 0).put(1, 0).put(1, 0).put(SLOT.into(), 0).put(1, 1).put(3, TURN);
    control(false, fields.put(7 - usize::from(SLOT), 0))
}

/// Packet downlink assignment, for a phone that listens to the packet channel.
fn assign_down(phone: u32) -> Block {
    let fields = Writer::new().put(6, 0x02).put(2, 0).put(1, 0).put(2, 0b10).put(32, phone).put(1, 0);
    // dynamic, unacknowledged, a new flow, the slot; no timing, power or frequencies
    let fields = fields.put(2, 0).put(1, 1).put(1, 0).put(8, 0x80 >> SLOT).put(2, 0).put(1, 0).put(1, 0);
    // the flow; no power control, no start, no measurements
    control(false, fields.put(1, 1).put(5, FLOW).put(3, 0))
}

/// The rest of an immediate assignment: a flow from the phone.
pub(crate) fn rest_up() -> [u8; 11] {
    let fields = Writer::new().high(true).high(true).put(2, 0b00).put(1, 1).put(5, FLOW);
    // no question; dynamic: its turn, one block each, no power; coding, also for the first blocks
    let fields = fields.put(1, 0).put(1, 0).put(3, TURN).put(1, 0).put(1, 0).put(2, CODING).put(1, 1);
    // power as it was, no timing, no start
    fields.put(1, 0).put(5, 0).put(1, 0).put(1, 0).octets
}

/// Immediate assignment of a flow to this phone.
fn call(phone: u32) -> Block {
    let fields = Writer::<11>::new().high(true).high(true).put(2, 0b01).put(32, phone);
    // the flow, unacknowledged; no power; no question; the timing is not valid
    let fields = fields.put(1, 1).put(5, FLOW).put(1, 1).put(1, 0).put(5, 0).put(1, 0).put(1, 0);
    crate::messages::packet_channel(0x30, [0; 3], &fields.put(1, 0).put(1, 0).put(1, 0).octets)
}
