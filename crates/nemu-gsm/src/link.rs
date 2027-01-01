//! The network's side of LAPDm, the link on the phone's own channel (3GPP TS 44.006). No block
//! is ever lost here, so nothing is sent twice unless the phone asks.

use std::collections::VecDeque;

use crate::Block;

/// Octets of a message in one block.
const PART: usize = 20;
/// The longest message there can be.
const LONGEST: usize = 251;
/// Parts that may wait for the phone. A text message has 9, and what a phone gets at once is less
/// than two of them.
const WAITING: usize = 64;
const FILL: u8 = 0x2B;

// Address: extension bit, the bit that tells commands from responses, service access point.
const COMMAND: u8 = 0x03;
const RESPONSE: u8 = 0x01;
/// The final bit of the control octet.
const FINAL: u8 = 0x10;
// The control octets without it.
const SABM: u8 = 0x2F;
const DISC: u8 = 0x43;
const UA: u8 = 0x63;
const DM: u8 = 0x0F;
const UI: u8 = 0x03;
const RR: u8 = 0x01;
const REJ: u8 = 0x09;

pub(crate) fn frame(address: u8, control: u8, part: &[u8], more: bool) -> Block {
    let mut block = [FILL; 23];
    block[0] = address;
    block[1] = control;
    block[2] = (part.len() as u8) << 2 | u8::from(more) << 1 | 1;
    block[3..3 + part.len()].copy_from_slice(part);
    block
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Link {
    /// The service access point, shifted to its place in the address: 0 for signalling, 3 for
    /// text messages.
    point: u8,
    up: bool,
    /// The network starts it, and has not said so yet.
    calling: bool,
    /// Parts of messages for the phone, and whether more of the same message follows. The
    /// first stays until the phone has it.
    queue: VecDeque<(Vec<u8>, bool)>,
    /// The first is on its way.
    sent: bool,
    /// Numbers of the next part to send and to receive.
    next_out: u8,
    next_in: u8,
    /// A frame that must go out before anything else.
    reply: Option<Block>,
    /// The phone waits for a confirmation; with the final bit if it asked for that.
    confirm: Option<u8>,
    /// The message that came with the start of the link.
    first: Vec<u8>,
    /// The parts of a longer message that have arrived.
    partial: Vec<u8>,
}

impl Link {
    /// A link for text messages. `calling`: the network starts it.
    pub fn to_messages(calling: bool) -> Self {
        Link { point: 3 << 2, calling, ..Default::default() }
    }

    /// Does the phone wait for an answer to the start or the end of the link?
    pub fn replies(&self) -> bool {
        self.reply.is_some()
    }

    /// Is there nothing to say?
    pub fn quiet(&self) -> bool {
        !self.calling && self.reply.is_none() && self.confirm.is_none() && (!self.up || self.sent || self.queue.is_empty())
    }

    /// Lost if the phone fetches nothing.
    pub fn send(&mut self, message: Vec<u8>) {
        if self.queue.len() >= WAITING {
            return;
        }
        let parts = message.chunks(PART);
        let last = parts.len() - 1;
        self.queue.extend(parts.enumerate().map(|(i, part)| (part.to_vec(), i < last)));
    }

    /// End the application conversation. A part already sent may still be acknowledged:
    /// keep the rest of that first message so sequence numbers and segmentation stay valid,
    /// but discard later messages and incomplete input before sending the release.
    pub fn finish_with(&mut self, message: Vec<u8>) {
        let keep = self.queue.iter().position(|(_, more)| !more).map_or(0, |last| last + 1);
        self.queue.truncate(keep);
        self.partial.clear();
        self.send(message);
    }

    /// The phone goes to another channel and starts the link again there. What it was not sent yet stays.
    pub fn moved(mut self) -> Self {
        if self.sent {
            let first = self.queue.iter().position(|(_, more)| !more).map_or(0, |last| last + 1);
            self.queue.drain(..first);
        }
        Link { queue: self.queue, ..Default::default() }
    }

    /// The next block for the phone.
    pub fn to_phone(&mut self) -> Block {
        if let Some(reply) = self.reply.take() {
            return reply;
        }
        let (command, response) = (COMMAND | self.point, RESPONSE | self.point);
        if std::mem::take(&mut self.calling) {
            return frame(command, SABM | FINAL, &[], false);
        }
        let numbers = self.next_in << 5;
        match self.queue.front() {
            Some((part, more)) if self.up && !self.sent && self.confirm.is_none_or(|f| f == 0) => {
                self.sent = true;
                self.confirm = None;
                frame(command, numbers | self.next_out << 1, part, *more)
            }
            _ => match self.confirm.take() {
                Some(last) => frame(response, numbers | RR | last, &[], false),
                None => frame(command, UI, &[], false),
            },
        }
    }

    /// A block from the phone. Returns a message when it is complete.
    pub fn from_phone(&mut self, block: &Block) -> Option<Vec<u8>> {
        let [address, control, length, ref rest @ ..] = *block;
        let part = &rest[..usize::from(length >> 2).min(PART)];
        let last = control & FINAL;
        if address & 0x1C != self.point {
            return None;
        }
        let response = RESPONSE | self.point;
        match control & !FINAL {
            UA => {
                self.up = true;
                return None;
            }
            SABM => {
                self.reply = Some(frame(response, UA | last, part, false));
                if self.up && self.first == part {
                    return None; // it did not wait for the answer
                }
                let queue = if self.up { VecDeque::new() } else { std::mem::take(&mut self.queue) };
                *self = Link { point: self.point, up: true, first: part.to_vec(), reply: self.reply, queue, ..Default::default() };
                return (!part.is_empty()).then(|| part.to_vec());
            }
            DISC => {
                let kind = if self.up { UA } else { DM };
                *self = Link { point: self.point, reply: Some(frame(response, kind | last, &[], false)), ..Default::default() };
                return None;
            }
            _ if !self.up || control & 3 == 3 => return None,
            _ => {}
        }
        // the number of the part that the phone expects
        if self.sent && control >> 5 == (self.next_out + 1) & 7 {
            self.next_out = control >> 5;
            self.queue.pop_front();
            self.sent = false;
        }
        if control & 1 != 0 {
            if control & 0xF == REJ {
                self.sent = false;
            }
            if last != 0 && address & 2 == 0 {
                self.confirm = Some(FINAL);
            }
            return None;
        }
        self.confirm = Some(last);
        if control >> 1 & 7 != self.next_in {
            return None; // it has been here before
        }
        self.next_in = (self.next_in + 1) & 7;
        self.partial.extend(part);
        self.partial.truncate(LONGEST);
        (length & 2 == 0).then(|| std::mem::take(&mut self.partial))
    }
}
