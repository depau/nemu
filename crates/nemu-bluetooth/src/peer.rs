//! A device beside a phone that is not a phone: it takes files by "Object Push", as other phones do, and gives
//! them. It speaks with the phone's [`Controller`](crate::Controller) in [`Air`] messages, and has the layers above
//! that itself: L2CAP here, SDP, RFCOMM and OBEX below.
//!
//! Like the controller it has no sockets, no threads and no clock. Anybody may pair with it: whatever the user
//! types on the phone is right.

mod obex;
mod rfcomm;
mod sdp;

use std::collections::VecDeque;

pub use obex::{Event, Failure, File};

use crate::{Address, Air, State, Time, ACL_SIZE, BEGINS, ENDED_HERE, UNACCEPTABLE_ADDRESS};
use obex::{Giver, Taker};
use rfcomm::Mux;

/// A computer that transfers objects.
const CLASS: [u8; 3] = [0x04, 0x01, 0x10];
/// The general access code, under which every search looks.
const EVERYBODY: [u8; 3] = [0x33, 0x8B, 0x9E];
/// The channel of RFCOMM on which it takes files.
const SERVICE: u8 = 9;

// protocols in L2CAP
const SDP: u16 = 1;
const RFCOMM: u16 = 3;

// commands of L2CAP
const REJECT: u8 = 1;
const CONNECT: u8 = 2;
const CONNECTED: u8 = 3;
const CONFIGURE: u8 = 4;
const CONFIGURED: u8 = 5;
const DISCONNECT: u8 = 6;
const DISCONNECTED: u8 = 7;
const ECHO: u8 = 8;
const ECHOED: u8 = 9;
const INFORM: u8 = 0x0A;
const INFORMED: u8 = 0x0B;

/// The longest message that this device takes: in one packet of the controller.
const MTU: u16 = ACL_SIZE - 4;
/// So long every message may be if nobody says otherwise.
const USUAL: u16 = 672;
/// Packets on their way that the phone has not taken.
const ON_THE_WAY: usize = 8;
/// Channels that the phone may have here.
const CHANNELS: usize = 8;

/// How long the phone may take to answer a call, to let its user say yes, and between two packets.
const CALL: Time = 6_000_000;
const ASKS: Time = 120_000_000;
const SILENCE: Time = 30_000_000;
/// For ending a connection in good order.
const GOODBYE: Time = 3_000_000;

/// A channel of L2CAP.
struct Channel {
    protocol: u16,
    /// This device wanted it.
    ours: bool,
    own: u16,
    theirs: u16,
    /// How long a message to the phone may be.
    mtu: u16,
    /// Each side has said how it wants the channel, and the other one has agreed.
    agreed: [bool; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Line {
    None,
    Calling,
    /// `ours`: this device has called.
    Open { ours: bool },
}

/// How far the file for the phone is.
enum Step {
    /// Until the phone is free and there is a connection.
    Wait(File),
    /// Asking for the channel, with what the phone has said so far.
    Ask(File, Vec<u8>),
    Open(File),
    Give(Giver),
    /// It is over, and the connection ends.
    End,
}

struct Job {
    step: Step,
    until: Time,
    size: u32,
}

/// How far a file for the phone is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    Connecting,
    /// The phone asks its user.
    Asks,
    Bytes(u64),
}

pub struct Peer {
    state: State,
    phone: Address,
    line: Line,
    air: VecDeque<Air>,
    /// Packets for the phone, and how many it has not taken.
    packets: VecDeque<(u8, Vec<u8>)>,
    on_the_way: usize,
    /// The message of which the first packets have come.
    message: Vec<u8>,
    channels: Vec<Channel>,
    /// The next channel and the next command.
    next: u16,
    command: u8,
    mux: Option<Mux>,
    /// On which channel of RFCOMM the phone takes files.
    service: u8,
    taker: Taker,
    room: u64,
    job: Option<Job>,
    now: Time,
    events: VecDeque<Event>,
}

impl Peer {
    pub fn new(address: Address, name: &str) -> Self {
        let state = State { address, class: CLASS, name: name.into(), connectable: true, access_codes: vec![EVERYBODY] };
        Peer {
            state, phone: [0; 6], line: Line::None, air: VecDeque::new(), packets: VecDeque::new(), on_the_way: 0, message: Vec::new(),
            channels: Vec::new(), next: 0x40, command: 0, mux: None, service: 0, taker: Taker::default(), room: 0, job: None, now: 0, events: VecDeque::new(),
        }
    }

    /// For the phone's [`Controller::in_range`](crate::Controller::in_range).
    pub fn state(&self) -> &State {
        &self.state
    }

    /// How large a file from the phone may be now.
    pub fn set_room(&mut self, bytes: u64) {
        self.room = bytes;
    }

    /// The file of [`Event::Complete`] is safe, or could not be stored. The phone waits for that.
    pub fn stored(&mut self, well: bool) {
        let answer = self.taker.stored(well);
        self.say(&answer);
    }

    /// Give the phone at this address a file, one at a time. [`Event::Sent`] says how it went.
    pub fn send(&mut self, now: Time, phone: Address, file: File) {
        self.phone = phone;
        self.job = Some(Job { size: file.size, step: Step::Wait(file), until: now + ASKS });
    }

    pub fn sends(&self) -> bool {
        self.job.is_some()
    }

    /// Of what it sends.
    pub fn progress(&self) -> Option<Progress> {
        Some(match &self.job.as_ref()?.step {
            Step::Wait(_) | Step::Ask(..) => Progress::Connecting,
            Step::Give(giver) if giver.done > 0 => Progress::Bytes(giver.done),
            Step::Open(_) | Step::Give(_) => Progress::Asks,
            Step::End => Progress::Bytes(self.job.as_ref()?.size.into()),
        })
    }

    pub fn cancel(&mut self) {
        self.finish(Err(Failure::Cancelled));
    }

    pub fn take_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    pub fn to_air(&mut self) -> Option<Air> {
        self.air.pop_front().or_else(|| {
            if self.on_the_way >= ON_THE_WAY {
                return None;
            }
            let (flags, bytes) = self.packets.pop_front()?;
            self.on_the_way += 1;
            Some(Air::Data { flags, bytes })
        })
    }

    /// Begin what can begin now, and end what takes too long. Call it often.
    pub fn poll(&mut self, now: Time) {
        self.now = now;
        self.begin();
        self.pump();
        let Some(job) = &self.job else { return };
        if job.until > now {
            return;
        }
        match job.step {
            Step::End => self.hang_up(),
            Step::Wait(_) => self.finish(Err(if self.line == Line::Calling { Failure::Unreachable } else { Failure::NoAnswer })),
            Step::Ask(..) => self.finish(Err(Failure::Broken)),
            Step::Open(_) | Step::Give(_) => self.finish(Err(Failure::NoAnswer)),
        }
    }

    /// The phone is off, or its Bluetooth.
    pub fn reset(&mut self) {
        self.air.clear();
        self.gone();
    }

    pub fn from_air(&mut self, now: Time, phone: Address, message: Air) {
        self.now = now;
        self.phone = phone;
        match message {
            Air::Page { .. } => {
                // Both call: the phone has the higher address or not, but it has the user.
                if self.line != Line::Calling {
                    self.gone();
                }
                self.line = Line::Open { ours: false };
                self.air.push_back(Air::Answer { status: 0, secure: false });
            }
            Air::Answer { status: 0, .. } if self.line == Line::Calling => self.line = Line::Open { ours: true },
            Air::Answer { status, .. } => {
                if self.line == Line::Calling {
                    self.line = Line::None;
                    self.finish(Err(if status == UNACCEPTABLE_ADDRESS { Failure::Hidden } else { Failure::Unreachable }));
                }
            }
            Air::Hangup { .. } => self.gone(),
            // it only has to differ from others
            Air::Pin(pin) => {
                let mut key = [0x4E; 16];
                pin.iter().chain(&phone).enumerate().for_each(|(i, b)| key[i % 16] ^= b.rotate_left(i as u32 % 8));
                self.air.push_back(Air::Paired(key));
            }
            Air::Proof(_) => self.air.push_back(Air::Authenticated { status: 0 }),
            Air::Delivered { count } => self.on_the_way = self.on_the_way.saturating_sub(count.into()),
            Air::Data { flags, bytes } => {
                self.air.push_back(Air::Delivered { count: 1 });
                if flags & 3 != 1 {
                    self.message.clear();
                }
                self.message.extend(bytes);
                if let Some([a, b, c, d]) = self.message.first_chunk() {
                    let (length, channel) = (usize::from(u16::from_le_bytes([*a, *b])), u16::from_le_bytes([*c, *d]));
                    if self.message.len() >= 4 + length {
                        let message = std::mem::take(&mut self.message);
                        self.hear(channel, &message[4..4 + length]);
                    }
                }
            }
            Air::Paired(_) | Air::Authenticated { .. } | Air::Encrypted(_) => {}
        }
        self.begin();
        self.pump();
    }

    /// The connection has ended.
    fn gone(&mut self) {
        self.line = Line::None;
        self.packets.clear();
        self.message.clear();
        self.on_the_way = 0;
        self.channels.clear();
        self.mux = None;
        std::mem::take(&mut self.taker).end(&mut self.events);
        // a file that has not begun waits for the next connection
        if !matches!(self.job, None | Some(Job { step: Step::Wait(_), .. })) {
            self.finish(Err(Failure::Broken));
        }
    }

    fn hang_up(&mut self) {
        if matches!(self.line, Line::Open { ours: true }) {
            self.air.push_back(Air::Hangup { reason: ENDED_HERE });
            self.gone();
        }
        self.job.take_if(|job| matches!(job.step, Step::End));
    }

    /// The file is with the phone, or will not be.
    fn finish(&mut self, result: Result<(), Failure>) {
        let Some(job) = &mut self.job else { return };
        if matches!(job.step, Step::End) {
            if self.line == Line::None {
                self.job = None;
            }
            return;
        }
        self.events.push_back(Event::Sent(result));
        job.step = Step::End;
        job.until = self.now + GOODBYE;
        if self.line == Line::Calling {
            self.air.push_back(Air::Hangup { reason: ENDED_HERE });
            self.line = Line::None;
        }
        if self.line == Line::None {
            self.job = None;
        } else if result.is_err() {
            // the phone's own connection stays, but not what this device had begun on it
            if self.mux.take().is_some() {
                self.unplugged();
            }
            self.hang_up();
        }
    }

    /// Go on with the file for the phone, if that has to wait no longer.
    fn begin(&mut self) {
        let Some(job) = &mut self.job else { return };
        if !matches!(job.step, Step::Wait(_)) || self.mux.is_some() {
            return;
        }
        match self.line {
            Line::None => {
                job.until = self.now + CALL;
                self.line = Line::Calling;
                self.air.push_back(Air::Page { secure: false });
            }
            Line::Calling => {}
            Line::Open { .. } => {
                let Step::Wait(file) = std::mem::replace(&mut job.step, Step::End) else { unreachable!() };
                job.step = Step::Ask(file, Vec::new());
                job.until = self.now + SILENCE;
                self.open(SDP);
            }
        }
    }

    // ---- L2CAP ----

    fn say_on(&mut self, channel: u16, message: &[u8]) {
        let ([a, b], [c, d]) = ((message.len() as u16).to_le_bytes(), channel.to_le_bytes());
        let whole = [&[a, b, c, d], message].concat();
        self.packets.extend(whole.chunks(ACL_SIZE.into()).enumerate().map(|(i, part)| (if i == 0 { BEGINS } else { 1 }, part.to_vec())));
    }

    fn order(&mut self, kind: u8, id: u8, content: &[u8]) {
        let [low, high] = (content.len() as u16).to_le_bytes();
        self.say_on(1, &[&[kind, id, low, high], content].concat());
    }

    fn id(&mut self) -> u8 {
        self.command = self.command % 0xFF + 1;
        self.command
    }

    fn open(&mut self, protocol: u16) {
        let own = self.add(protocol, true, 0);
        let id = self.id();
        self.order(CONNECT, id, &[protocol.to_le_bytes(), own.to_le_bytes()].concat());
    }

    fn add(&mut self, protocol: u16, ours: bool, theirs: u16) -> u16 {
        let own = self.next;
        self.next = own.checked_add(1).unwrap_or(0x40);
        self.channels.push(Channel { protocol, ours, own, theirs, mtu: USUAL, agreed: [false; 2] });
        own
    }

    fn configure(&mut self, theirs: u16) {
        let id = self.id();
        let ([a, b], [c, d]) = (theirs.to_le_bytes(), MTU.to_le_bytes());
        self.order(CONFIGURE, id, &[a, b, 0, 0, 1, 2, c, d]);
    }

    fn close(&mut self, own: u16) {
        let Some(i) = self.channels.iter().position(|c| c.own == own) else { return };
        let theirs = self.channels.remove(i).theirs;
        let id = self.id();
        self.order(DISCONNECT, id, &[theirs.to_le_bytes(), own.to_le_bytes()].concat());
    }

    fn hear(&mut self, channel: u16, message: &[u8]) {
        if channel != 1 {
            let found = self.channels.iter().find(|c| c.own == channel).map(|c| (c.protocol, c.ours, c.theirs, c.mtu));
            return match found {
                Some((SDP, true, ..)) => self.answered(channel, message),
                Some((SDP, false, theirs, mtu)) => {
                    if let Some(answer) = sdp::answer(message, SERVICE, mtu) {
                        self.say_on(theirs, &answer);
                    }
                }
                Some((RFCOMM, ..)) => self.heard(message),
                _ => {}
            };
        }
        let mut commands = message;
        while let [kind, id, low, high, rest @ ..] = commands {
            let Some((content, rest)) = rest.split_at_checked(u16::from_le_bytes([*low, *high]).into()) else { return };
            commands = rest;
            self.obey(*kind, *id, content);
        }
    }

    /// A command of L2CAP, or the answer to one.
    fn obey(&mut self, kind: u8, id: u8, content: &[u8]) {
        let pair = |at: usize| content.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
        match (kind, pair(0), pair(2)) {
            (CONNECT, Some(protocol), Some(theirs)) => {
                let busy = protocol == RFCOMM && self.mux.is_some() || self.channels.len() >= CHANNELS;
                // 2: there is no such protocol; 4: no room
                let result = if ![SDP, RFCOMM].contains(&protocol) { 2 } else if busy { 4 } else { 0u16 };
                let own = if result == 0 { self.add(protocol, false, theirs) } else { 0 };
                self.order(CONNECTED, id, &[own.to_le_bytes(), theirs.to_le_bytes(), result.to_le_bytes(), [0; 2]].concat());
                if result == 0 {
                    self.configure(theirs);
                }
            }
            (CONNECTED, Some(theirs), Some(own)) => {
                let Some(i) = self.channels.iter().position(|c| c.own == own && c.theirs == 0) else { return };
                match pair(4) {
                    Some(0) => {
                        self.channels[i].theirs = theirs;
                        self.configure(theirs);
                    }
                    // "pending": the phone asks its user
                    Some(1) => {}
                    _ => {
                        let protocol = self.channels.remove(i).protocol;
                        self.finish(Err(if protocol == SDP { Failure::NoService } else { Failure::Refused }));
                    }
                }
            }
            (CONFIGURE, Some(own), Some(flags)) => {
                let Some(channel) = self.channels.iter_mut().find(|c| c.own == own) else { return };
                let mut options = content.get(4..).unwrap_or_default();
                while let [kind, length, rest @ ..] = options {
                    let Some((value, rest)) = rest.split_at_checked((*length).into()) else { break };
                    if let (1, &[low, high]) = (kind & 0x7F, value) {
                        channel.mtu = u16::from_le_bytes([low, high]).max(48);
                    }
                    options = rest;
                }
                let theirs = channel.theirs;
                // bit 0: more options follow
                channel.agreed[0] |= flags & 1 == 0;
                self.order(CONFIGURED, id, &[theirs.to_le_bytes(), [flags as u8 & 1, 0], [0; 2]].concat());
                self.ready(own);
            }
            (CONFIGURED, Some(own), _) if pair(4) == Some(0) => {
                self.channels.iter_mut().filter(|c| c.own == own).for_each(|c| c.agreed[1] = true);
                self.ready(own);
            }
            (DISCONNECT, Some(own), Some(theirs)) => {
                self.order(DISCONNECTED, id, &[own.to_le_bytes(), theirs.to_le_bytes()].concat());
                if let Some(i) = self.channels.iter().position(|c| c.own == own) {
                    if self.channels.remove(i).protocol == RFCOMM {
                        self.unplugged();
                    }
                }
            }
            (ECHO, ..) => self.order(ECHOED, id, content),
            // what else it can do: nothing (1 = not supported)
            (INFORM, Some(what), _) => self.order(INFORMED, id, &[what.to_le_bytes(), [1, 0]].concat()),
            (REJECT | CONFIGURED | DISCONNECTED | ECHOED | INFORMED, ..) => {}
            _ => self.order(REJECT, id, &[0, 0]),
        }
    }

    /// Both sides have agreed on a channel? Then use it.
    fn ready(&mut self, own: u16) {
        let Some(channel) = self.channels.iter().find(|c| c.own == own && c.agreed == [true; 2]) else { return };
        let (protocol, ours, theirs, mtu) = (channel.protocol, channel.ours, channel.theirs, channel.mtu);
        match (protocol, ours) {
            (SDP, true) => self.say_on(theirs, &sdp::question(&[])),
            (RFCOMM, false) if self.mux.is_none() => {
                self.mux = Some(Mux::new(false, SERVICE, mtu));
            }
            (RFCOMM, true) => {
                let service = std::mem::take(&mut self.service);
                self.mux = Some(Mux::new(true, service, mtu));
            }
            _ => {}
        }
    }

    // ---- the services ----

    /// The phone has said something about its services.
    fn answered(&mut self, own: u16, message: &[u8]) {
        let Some(Job { step: Step::Ask(_, data), until, .. }) = &mut self.job else { return };
        let more = sdp::part(message).map(|(part, more)| {
            data.extend(part);
            more
        });
        *until = self.now + SILENCE;
        match more {
            Some(more) if !more.is_empty() && data.len() < 4096 => {
                let theirs = self.channels.iter().find(|c| c.own == own).map(|c| c.theirs);
                theirs.into_iter().for_each(|theirs| self.say_on(theirs, &sdp::question(more)));
            }
            _ => {
                let service = more.and_then(|_| sdp::channel(data));
                self.close(own);
                let Some(service) = service else { return self.finish(Err(Failure::NoService)) };
                self.service = service;
                let Some(job) = &mut self.job else { return };
                if let Step::Ask(file, _) = std::mem::replace(&mut job.step, Step::End) {
                    job.step = Step::Open(file);
                    job.until = self.now + ASKS;
                }
                self.open(RFCOMM);
            }
        }
    }

    /// A frame for the serial port.
    fn heard(&mut self, frame: &[u8]) {
        let Some(mux) = &mut self.mux else { return };
        mux.receive(frame);
        let (data, open, closed) = (mux.take_data(), mux.is_open(), mux.is_closed());
        if !data.is_empty() {
            self.took(&data);
        }
        let Some(job) = &mut self.job else {
            return if closed { self.unplugged() };
        };
        if open && matches!(job.step, Step::Open(_)) {
            let Step::Open(file) = std::mem::replace(&mut job.step, Step::End) else { unreachable!() };
            let (giver, hello) = Giver::new(file);
            job.step = Step::Give(giver);
            self.say(&hello);
        }
        if closed {
            self.unplugged();
        }
    }

    /// Bytes of OBEX: for the file that goes out, or from the phone.
    fn took(&mut self, data: &[u8]) {
        let Some(job) = &mut self.job else {
            let answers = self.taker.receive(data, self.room, &mut self.events);
            return self.say(&answers);
        };
        match &mut job.step {
            Step::Give(giver) => match giver.receive(data) {
                None => {}
                Some(Ok(next)) => {
                    job.until = self.now + if giver.done > 0 { SILENCE } else { ASKS };
                    self.say(&next);
                }
                Some(Err(Ok(()))) => {
                    self.say(&Giver::goodbye());
                    self.finish(Ok(()));
                }
                Some(Err(failure)) => self.finish(failure),
            },
            // the answer to the goodbye
            Step::End => self.mux.iter_mut().for_each(Mux::close),
            // the phone sends something first
            _ => {
                let answers = self.taker.receive(data, self.room, &mut self.events);
                self.say(&answers);
            }
        }
    }

    /// The serial port is closed.
    fn unplugged(&mut self) {
        self.mux = None;
        std::mem::take(&mut self.taker).end(&mut self.events);
        if let Some(own) = self.channels.iter().find(|c| c.protocol == RFCOMM).map(|c| c.own) {
            self.close(own);
        }
        match self.job.as_ref().map(|job| &job.step) {
            Some(Step::Open(_)) => self.finish(Err(Failure::Refused)),
            Some(Step::Give(_)) => self.finish(Err(Failure::Broken)),
            // give the last packets some time
            Some(Step::End) => self.job.iter_mut().for_each(|job| job.until = job.until.min(self.now + GOODBYE / 6)),
            _ => {}
        }
    }

    fn say(&mut self, data: &[u8]) {
        if let Some(mux) = &mut self.mux {
            mux.send(data);
        }
    }

    /// Frames from the serial port, as many as the phone takes now.
    fn pump(&mut self) {
        let Some(theirs) = self.channels.iter().find(|c| c.protocol == RFCOMM).map(|c| c.theirs) else { return };
        while self.packets.len() < ON_THE_WAY {
            let Some(frame) = self.mux.as_mut().and_then(Mux::take_frame) else { return };
            self.say_on(theirs, &frame);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Address = [1, 0, 0, 0, 0, 2];
    const B: Address = [2, 0, 0, 0, 0, 2];

    /// Two of these devices, what happened at each, and a clock.
    struct Pair {
        a: Peer,
        b: Peer,
        now: Time,
        at_a: Vec<Event>,
        at_b: Vec<Event>,
        /// B says at once that a file is safe.
        stores: bool,
    }

    impl Pair {
        fn new() -> Self {
            let mut pair = Pair { a: Peer::new(A, "a"), b: Peer::new(B, "b"), now: 0, at_a: vec![], at_b: vec![], stores: true };
            pair.b.set_room(100_000);
            pair
        }

        fn run(&mut self, seconds: u64) {
            for _ in 0..seconds * 100 {
                self.now += 10_000;
                self.a.poll(self.now);
                self.b.poll(self.now);
                while let Some((to_a, message)) = self.a.to_air().map(|m| (false, m)).or_else(|| Some((true, self.b.to_air()?))) {
                    if to_a { self.a.from_air(self.now, B, message) } else { self.b.from_air(self.now, A, message) }
                    self.at_a.extend(std::iter::from_fn(|| self.a.take_event()));
                    while let Some(event) = self.b.take_event() {
                        if event == Event::Complete && self.stores {
                            self.b.stored(true);
                        }
                        self.at_b.push(event);
                    }
                }
                self.at_a.extend(std::iter::from_fn(|| self.a.take_event()));
            }
        }

        /// A's file, and what B has got.
        fn send(&mut self, name: &str, content: &[u8]) -> (Vec<Event>, Vec<Event>) {
            let file = File { name: name.into(), kind: "image/jpeg".into(), size: content.len() as u32, content: Box::new(std::io::Cursor::new(content.to_vec())) };
            self.a.send(self.now, B, file);
            self.run(8);
            (std::mem::take(&mut self.at_a), std::mem::take(&mut self.at_b))
        }
    }

    fn content(events: &[Event]) -> Vec<u8> {
        events.iter().flat_map(|e| if let Event::Part(part) = e { part.clone() } else { vec![] }).collect()
    }

    #[test]
    fn files_arrive_whole_one_after_the_other() {
        let mut pair = Pair::new();
        for size in [0, 1, 4000, 99_999] {
            let data: Vec<u8> = (0..size as u32).map(|i| (i.wrapping_mul(i) >> 5) as u8).collect();
            let (at_a, at_b) = pair.send("Gr\u{fc}\u{df}e \u{1F600}.jpg", &data);
            assert_eq!(at_a, [Event::Sent(Ok(()))], "{size}");
            assert_eq!(at_b[0], Event::Begins { name: "Gr\u{fc}\u{df}e \u{1F600}.jpg".into(), kind: "image/jpeg".into() });
            assert!(at_b.last() == Some(&Event::Complete) && content(&at_b) == data, "{size}");
            assert!(pair.a.line == Line::None && pair.b.line == Line::None && !pair.a.sends());
        }
    }

    #[test]
    fn what_goes_wrong_is_told() {
        let mut pair = Pair::new();
        // too large
        assert_eq!(pair.send("x", &[1; 100_001]), (vec![Event::Sent(Err(Failure::Full))], vec![]));
        assert_eq!(pair.send("x", &[1; 5]).0, [Event::Sent(Ok(()))], "after that it goes on");
        // B does not say that the file is safe
        pair.stores = false;
        assert_eq!(pair.send("x", &[1; 5]).0, []);
        assert_eq!(pair.a.progress(), Some(Progress::Asks));
        pair.run(121);
        assert_eq!(std::mem::take(&mut pair.at_a), [Event::Sent(Err(Failure::NoAnswer))]);
        // the file is shorter than it was
        let mut pair = Pair::new();
        pair.a.send(0, B, File { name: "x".into(), kind: String::new(), size: 50_000, content: Box::new(&[7; 20_000][..]) });
        pair.run(8);
        assert_eq!((&pair.at_a[..], pair.at_b.last()), (&[Event::Sent(Err(Failure::File))][..], Some(&Event::Lost)));
        // cancelled, and nobody there
        let mut pair = Pair::new();
        pair.a.send(0, B, File { name: "x".into(), kind: String::new(), size: 5, content: Box::new(&[7; 5][..]) });
        pair.a.cancel();
        assert_eq!(pair.a.take_event(), Some(Event::Sent(Err(Failure::Cancelled))));
        pair.a.send(0, B, File { name: "x".into(), kind: String::new(), size: 5, content: Box::new(&[7; 5][..]) });
        (0..700).for_each(|i| pair.a.poll(i * 10_000));
        assert_eq!((pair.a.take_event(), pair.a.sends()), (Some(Event::Sent(Err(Failure::Unreachable))), false));
        // it is hidden
        pair.a.send(0, B, File { name: "x".into(), kind: String::new(), size: 5, content: Box::new(&[7; 5][..]) });
        pair.a.poll(0);
        pair.a.from_air(0, B, Air::Answer { status: UNACCEPTABLE_ADDRESS, secure: false });
        assert_eq!(pair.a.take_event(), Some(Event::Sent(Err(Failure::Hidden))));
    }

    /// Whatever a program on the phone sends: no panic, and no memory without end.
    #[test]
    fn nonsense_does_no_harm() {
        let mut seed = 1u64;
        let mut random = |below: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % below.max(1)
        };
        // what a real one says, damaged
        let mut pair = Pair::new();
        pair.a.send(0, B, File { name: "x".into(), kind: "a/b".into(), size: 3000, content: Box::new(&[7; 3000][..]) });
        let mut said = vec![];
        for i in 0..300 {
            pair.a.poll(i * 10_000);
            pair.b.poll(i * 10_000);
            while let Some(m) = pair.a.to_air() {
                said.push(m.clone());
                pair.b.from_air(i * 10_000, A, m);
            }
            while let Some(m) = pair.b.to_air() {
                said.push(m.clone());
                pair.a.from_air(i * 10_000, B, m);
            }
        }
        assert!(said.len() > 40);
        let mut b = Peer::new(B, "b");
        b.set_room(10_000);
        for now in 0..200_000u64 {
            let mut message = said[random(said.len())].clone();
            if let Air::Data { bytes, .. } = &mut message {
                for _ in 0..random(3) {
                    let at = random(bytes.len());
                    match random(3) {
                        0 => bytes.truncate(at),
                        1 => bytes.extend(vec![at as u8; random(300)]),
                        _ => bytes.iter_mut().skip(at).take(1).for_each(|b| *b = random(256) as u8),
                    }
                }
            }
            b.from_air(now * 1000, A, message);
            if random(500) == 0 && !b.sends() {
                b.send(now * 1000, A, File { name: "x".into(), kind: String::new(), size: 9, content: Box::new(&[7; 9][..]) });
            }
            b.poll(now * 1000);
            while b.to_air().is_some() {}
            while b.take_event().is_some() {}
            b.stored(random(2) == 0);
            assert!(b.packets.len() < 100_000 && b.message.len() < 200_000 && b.channels.len() <= CHANNELS + 2);
        }
    }
}
