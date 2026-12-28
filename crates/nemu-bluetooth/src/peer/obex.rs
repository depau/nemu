//! OBEX, how files are pushed over RFCOMM, from the specification of the Infrared Data Association: the side
//! that takes them, and the side that gives one.

use std::collections::VecDeque;
use std::io::Read;

// requests; the highest bit says that it is the last packet
const CONNECT: u8 = 0x80;
const DISCONNECT: u8 = 0x81;
const PUT: u8 = 0x02;
const ABORT: u8 = 0xFF;
const LAST: u8 = 0x80;

// answers
const CONTINUE: u8 = 0x90;
const OK: u8 = 0xA0;
const BAD_REQUEST: u8 = 0xC0;
const UNAUTHORISED: u8 = 0xC1;
const FORBIDDEN: u8 = 0xC3;
const NOT_FOUND: u8 = 0xC4;
const TOO_LARGE: u8 = 0xCD;
const FAILED: u8 = 0xD0;
const NOT_BUILT: u8 = 0xD1;
const FULL: u8 = 0xE0;

// headers
const NAME: u8 = 0x01;
const TYPE: u8 = 0x42;
const LENGTH: u8 = 0xC3;
const BODY: u8 = 0x48;
const END: u8 = 0x49;

/// The longest packet that this side takes, and the longest that it sends.
const PACKET: u16 = 0x2000;
const LONGEST: usize = 4096;
/// Of a name or a type, in letters.
const WORDS: usize = 200;

/// What a phone does with files for this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A file comes. Name and type are what the phone says, with any letters.
    Begins { name: String, kind: String },
    Part(Vec<u8>),
    /// All of it is there: answer with [`super::Peer::stored`].
    Complete,
    /// The rest does not come.
    Lost,
    /// What [`super::Peer::send`] began is over.
    Sent(Result<(), Failure>),
}

/// Why the phone does not have a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The phone does not answer a call: its Bluetooth is off.
    Unreachable,
    /// It is hidden, and then its firmware takes calls only from phones that it is paired with.
    Hidden,
    /// It takes no files.
    NoService,
    /// Its user said no, or the phone did.
    Refused,
    /// Nobody said yes or no.
    NoAnswer,
    Full,
    /// The connection ended.
    Broken,
    Cancelled,
    /// The file could not be read.
    File,
}

fn packet(code: u8, content: &[u8]) -> Vec<u8> {
    [&[code][..], &(content.len() as u16 + 3).to_be_bytes(), content].concat()
}

fn header(kind: u8, content: &[u8]) -> Vec<u8> {
    [&[kind][..], &(content.len() as u16 + 3).to_be_bytes(), content].concat()
}

/// The headers of a packet as far as they are right.
fn headers(mut data: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    std::iter::from_fn(move || {
        let (&kind, rest) = data.split_first()?;
        let (length, rest) = match kind >> 6 {
            0 | 1 => (usize::from(u16::from_be_bytes(*rest.first_chunk()?)).checked_sub(3)?, &rest[2..]),
            2 => (1, rest),
            _ => (4, rest),
        };
        let (content, rest) = rest.split_at_checked(length)?;
        data = rest;
        Some((kind, content))
    })
}

/// The first whole packet in `data`, which loses it. `None` as well if it can never be one.
fn take(data: &mut Vec<u8>) -> Option<Vec<u8>> {
    let length = usize::from(u16::from_be_bytes([*data.get(1)?, *data.get(2)?])).max(3);
    (data.len() >= length).then(|| data.drain(..length).collect())
}

/// Takes files. What it says is in the return values: bytes for the phone.
#[derive(Default)]
pub(super) struct Taker {
    data: Vec<u8>,
    /// Bytes of the present file that there is still room for.
    room: Option<u64>,
    /// The phone waits for the answer to the last packet.
    complete: bool,
    /// Its file was refused, and the phone still sends it.
    refused: Option<u8>,
}

impl Taker {
    /// `room`: how large a file may be.
    pub fn receive(&mut self, data: &[u8], room: u64, events: &mut VecDeque<Event>) -> Vec<u8> {
        self.data.extend(data);
        let mut answers = Vec::new();
        while !self.complete {
            let Some(request) = take(&mut self.data) else { break };
            let content = &request[3..];
            answers.extend(match request[0] {
                // version 1.0, no flags
                CONNECT => packet(OK, &[0x10, 0, (PACKET >> 8) as u8, PACKET as u8]),
                DISCONNECT => packet(OK, &[]),
                ABORT => {
                    self.end(events);
                    packet(OK, &[])
                }
                code if code & !LAST == PUT => match self.put(content, code & LAST != 0, room, events) {
                    Some(answer) => packet(answer, &[]),
                    None => break,
                },
                // The phone asks for a file, such as this device's business card, or for a folder.
                0x03 | 0x83 => packet(NOT_FOUND, &[]),
                _ => packet(NOT_BUILT, &[]),
            });
        }
        answers
    }

    /// `None`: the answer follows with [`Taker::stored`].
    fn put(&mut self, content: &[u8], last: bool, room: u64, events: &mut VecDeque<Event>) -> Option<u8> {
        let text = |bytes: &[u8]| {
            let letters = char::decode_utf16(bytes.as_chunks().0.iter().map(|b| u16::from_be_bytes(*b)));
            letters.map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).take_while(|c| *c != '\0').take(WORDS).collect::<String>()
        };
        let find = |kind| headers(content).find(|h| h.0 == kind).map(|h| h.1);
        // a packet with a name begins another file
        if let Some(refused) = self.refused.take().filter(|_| find(NAME).is_none()) {
            self.refused = Some(refused).filter(|_| !last);
            return Some(refused);
        }
        if self.room.is_none() {
            let size = find(LENGTH).map_or(0, |l| u32::from_be_bytes(*l.first_chunk().expect("4 bytes")));
            if u64::from(size) > room {
                return self.refuse(TOO_LARGE, last, events);
            }
            // without content it is a wish to delete the file
            if last && find(BODY).or(find(END)).is_none() {
                return Some(FORBIDDEN);
            }
            self.room = Some(room);
            let kind = find(TYPE).unwrap_or_default();
            let kind = kind.iter().take_while(|b| **b != 0).take(WORDS).map(|&b| char::from(b)).collect();
            events.push_back(Event::Begins { name: text(find(NAME).unwrap_or_default()), kind });
        }
        for (_, part) in headers(content).filter(|h| [BODY, END].contains(&h.0) && !h.1.is_empty()) {
            let Some(left) = self.room.and_then(|room| room.checked_sub(part.len() as u64)) else { return self.refuse(TOO_LARGE, last, events) };
            self.room = Some(left);
            events.push_back(Event::Part(part.to_vec()));
        }
        if !last {
            return Some(CONTINUE);
        }
        self.room = None;
        self.complete = true;
        events.push_back(Event::Complete);
        None
    }

    fn refuse(&mut self, why: u8, last: bool, events: &mut VecDeque<Event>) -> Option<u8> {
        self.end(events);
        self.refused = Some(why).filter(|_| !last);
        Some(why)
    }

    /// The file that was complete is safe, or could not be stored.
    pub fn stored(&mut self, well: bool) -> Vec<u8> {
        if !std::mem::take(&mut self.complete) {
            return Vec::new();
        }
        packet(if well { OK } else { FAILED }, &[])
    }

    /// The connection is over, or the present file.
    pub fn end(&mut self, events: &mut VecDeque<Event>) {
        if self.room.take().is_some() {
            events.push_back(Event::Lost);
        }
    }
}

/// A file for the phone.
pub struct File {
    pub name: String,
    /// Such as "image/jpeg", or empty.
    pub kind: String,
    pub size: u32,
    pub content: Box<dyn Read + Send>,
}

/// Gives one file.
pub(super) struct Giver {
    file: File,
    data: Vec<u8>,
    /// Longest packet that the phone takes.
    packet: usize,
    connected: bool,
    named: bool,
    /// Bytes of the file in packets that the phone has confirmed, and in the one that it has not.
    pub done: u64,
    sent: u64,
}

impl Giver {
    /// With its first packet.
    pub fn new(file: File) -> (Self, Vec<u8>) {
        let giver = Giver { file, data: Vec::new(), packet: 255, connected: false, named: false, done: 0, sent: 0 };
        (giver, packet(CONNECT, &[0x10, 0, (PACKET >> 8) as u8, PACKET as u8]))
    }

    /// An answer of the phone: the next packet, or how it ended.
    pub fn receive(&mut self, data: &[u8]) -> Option<Result<Vec<u8>, Result<(), Failure>>> {
        self.data.extend(data);
        let answer = take(&mut self.data)?;
        Some(match answer[0] {
            OK if !self.connected => {
                let [_, _, high, low, ..] = answer[3..] else { return Some(Err(Err(Failure::Refused))) };
                self.connected = true;
                self.packet = usize::from(u16::from_be_bytes([high, low])).clamp(255, LONGEST);
                self.next()
            }
            CONTINUE if self.connected => {
                self.done += std::mem::take(&mut self.sent);
                self.next()
            }
            OK => {
                self.done += std::mem::take(&mut self.sent);
                Err(if self.done == u64::from(self.file.size) { Ok(()) } else { Err(Failure::Refused) })
            }
            TOO_LARGE | FULL => Err(Err(Failure::Full)),
            UNAUTHORISED | FORBIDDEN | BAD_REQUEST => Err(Err(Failure::Refused)),
            _ => Err(Err(Failure::Refused)),
        })
    }

    fn next(&mut self) -> Result<Vec<u8>, Result<(), Failure>> {
        let mut content = Vec::new();
        if !std::mem::replace(&mut self.named, true) {
            let name: Vec<u8> = self.file.name.encode_utf16().take(WORDS).chain([0]).flat_map(u16::to_be_bytes).collect();
            content.extend(header(NAME, &name));
            if !self.file.kind.is_empty() && self.file.kind.is_ascii() && self.file.kind.len() < WORDS {
                content.extend(header(TYPE, &[self.file.kind.as_bytes(), &[0]].concat()));
            }
            content.push(LENGTH);
            content.extend(self.file.size.to_be_bytes());
        }
        let left = u64::from(self.file.size) - self.done;
        // the first packet of a long name may have no room for more
        let room = self.packet.saturating_sub(content.len() + 6) as u64;
        let mut part = vec![0; left.min(room) as usize];
        // the file must be as long as it was
        self.file.content.read_exact(&mut part).map_err(|_| Err(Failure::File))?;
        self.sent = part.len() as u64;
        let last = self.sent == left;
        content.extend(header(if last { END } else { BODY }, &part));
        Ok(packet(if last { PUT | LAST } else { PUT }, &content))
    }

    pub fn goodbye() -> Vec<u8> {
        packet(DISCONNECT, &[])
    }
}
