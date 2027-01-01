//! A telephone call, from 3GPP TS 24.008, call control. There is one at a time. Whom it connects
//! is the caller's business, see [`CallEvent`].

use crate::messages::CC;
use crate::text;

/// Why a call ends: causes of TS 24.008, table 10.5.123.
pub mod cause {
    /// Nobody has this number.
    pub const UNKNOWN: u8 = 1;
    /// Somebody has hung up.
    pub const NORMAL: u8 = 16;
    pub const BUSY: u8 = 17;
    pub const NO_ANSWER: u8 = 19;
    /// The other phone is off, or cannot be found.
    pub const AWAY: u8 = 27;
}

/// What the phone does with a call.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CallEvent {
    /// It calls this number, and waits for [`crate::Cell::other_rings`],
    /// [`crate::Cell::other_answers`] or [`crate::Cell::hang_up`].
    Dials(String),
    /// It is called, and rings now.
    Rings,
    /// Its user takes the call.
    Answers,
    /// Its user hangs up or refuses, or the phone was not found. The call is over, for this [`cause`].
    Ends(u8),
}

// Types of messages.
const ALERTING: u8 = 0x01;
const PROCEEDING: u8 = 0x02;
const SETUP: u8 = 0x05;
const CONNECT: u8 = 0x07;
const CONNECTED: u8 = 0x0F;
const DISCONNECT: u8 = 0x25;
const RELEASED: u8 = 0x2A;
const RELEASE: u8 = 0x2D;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum State {
    /// From this number; the phone has not come yet.
    Coming(String),
    On,
    /// The network has hung up.
    Ending,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Call {
    /// The first octet of the network's messages: the phone's have the other top bit.
    protocol: u8,
    state: State,
    /// It is time for a channel of its own. Only until [`Call::wants_channel`], right after the message.
    #[serde(skip)]
    silent: bool,
    /// It carries data, not speech. Not saved, as such a call ends when the phone goes back.
    #[serde(skip)]
    pub(crate) data: bool,
}

#[cfg(feature = "snapshot-schema")]
pub(crate) fn snapshot_schema(tracer: &mut serde_reflection::Tracer) {
    tracer.trace_simple_type::<State>().unwrap();
}

/// What to do after a message.
#[derive(Default)]
pub(crate) struct Next {
    pub say: Vec<Vec<u8>>,
    pub tell: Option<CallEvent>,
    /// The call is over, and the phone's channel is not needed for it any more.
    pub done: bool,
}

fn says(message: Vec<u8>) -> Next {
    Next { say: vec![message], ..Next::default() }
}

/// The cause as an element of a message: coded for GSM, from a network near the user.
fn because(cause: u8) -> [u8; 4] {
    [0x08, 2, 0xE2, 0x80 | cause]
}

/// The cause in a message, behind the element that says so.
fn cause_in(body: &[u8]) -> u8 {
    match body {
        [0x08, length, rest @ ..] => rest.get(usize::from(*length).wrapping_sub(1)).map_or(cause::NORMAL, |c| c & 0x7F),
        [length, _, c, ..] if *length >= 2 => c & 0x7F,
        _ => cause::NORMAL,
    }
}

/// Does the "setup" ask for a call of data, the non-transparent kind whose frames cross the
/// radio interface unchanged? That kind has a channel of its own for its traffic. TS 24.008
/// 9.3.23: the capability of the carrier, octets 3 to 6c; the last one says whether the data
/// crosses as it is, with only its errors corrected.
pub(crate) fn data(body: &[u8]) -> bool {
    let mut elements = body.iter();
    while let Some(&element) = elements.next() {
        if element & 0x80 != 0 {
            continue; // one octet
        }
        let Some(&length) = elements.next() else { return false };
        let mut content = elements.by_ref().take(length.into());
        if element != 0x04 {
            continue;
        }
        // The octets come in one line for anything that is not speech: 3, 4, 5, 6, 6a, 6b
        // and then this one. Its bits 7 and 6 count from the lowest: 01 says
        // non-transparent, the radio link protocol.
        return content.nth(6).is_some_and(|c| c >> 5 & 0b11 == 0b01);
    }
    false
}

/// The number that a phone calls, from its "setup".
fn called(mut body: &[u8]) -> Option<String> {
    while let [element, rest @ ..] = body {
        if element & 0x80 != 0 {
            body = rest; // one octet
            continue;
        }
        let [length, rest @ ..] = rest else { return None };
        let (content, rest) = rest.split_at_checked((*length).into())?;
        if *element == 0x5E {
            let [kind, digits @ ..] = content else { return None };
            let count = 2 * digits.len() - usize::from(digits.last()? >> 4 == 0xF);
            return text::number_of(*kind, count, digits);
        }
        body = rest;
    }
    None
}

impl Call {
    /// The network calls the phone.
    pub fn from(number: &str) -> Self {
        Call { protocol: CC, state: State::Coming(number.into()), silent: false, data: false }
    }

    /// The phone calls, with the content of its "setup". `None` = nothing that can be understood.
    /// `takes_data`: the network answers a call of data itself.
    pub fn to(protocol: u8, body: &[u8], takes_data: bool) -> Option<(Self, Next)> {
        let call = Call { protocol: protocol | 0x80, state: State::On, silent: true, data: takes_data && data(body) };
        let number = called(body)?;
        // a call of data is for no other phone
        let next = Next { tell: (!call.data).then_some(CallEvent::Dials(number)), ..says(vec![call.protocol, PROCEEDING]) };
        Some((call, next))
    }

    /// Does it wait for the phone to come?
    pub fn waits(&self) -> bool {
        matches!(self.state, State::Coming(_))
    }

    /// Is it time for a channel for speech, or for data? Only once.
    pub fn wants_channel(&mut self) -> bool {
        std::mem::take(&mut self.silent)
    }

    /// Has nobody hung up yet?
    pub fn goes_on(&self) -> bool {
        self.state != State::Ending
    }

    /// The phone has come: tell it who calls.
    pub fn arrives(&mut self) -> Option<Vec<u8>> {
        let State::Coming(number) = std::mem::replace(&mut self.state, State::On) else { return None };
        let [_, address @ ..] = &text::address(&number)[..] else { return None };
        // the service: speech
        // and a signal, or the phone rings only once it has a channel for speech
        Some([&[self.protocol, SETUP, 0x04, 1, 0xA0, 0x34, 1, 0x5C, address.len() as u8], address].concat())
    }

    pub fn other_rings(&self) -> Vec<u8> {
        vec![self.protocol, ALERTING]
    }

    pub fn other_answers(&self) -> Vec<u8> {
        vec![self.protocol, CONNECT]
    }

    pub fn hang_up(&mut self, cause: u8) -> Vec<u8> {
        self.state = State::Ending;
        // The cause must be there, so nothing says that it comes (TS 24.008, table 9.67).
        [&[self.protocol, DISCONNECT][..], &because(cause)[1..]].concat()
    }

    /// Is this first octet of a message from the phone about this call?
    pub fn is(&self, protocol: u8) -> bool {
        !self.waits() && protocol ^ 0x80 == self.protocol
    }

    pub fn hear(&mut self, kind: u8, body: &[u8]) -> Next {
        // A late alert/answer cannot revive a call the network has already ended.
        if self.state == State::Ending && matches!(kind, ALERTING | CONNECT) {
            return Next::default();
        }
        let over = |tell: u8| Some(CallEvent::Ends(tell)).filter(|_| self.state != State::Ending && !self.data);
        match kind {
            ALERTING => {
                self.silent = true;
                Next { tell: Some(CallEvent::Rings), ..Next::default() }
            }
            CONNECT => Next { tell: Some(CallEvent::Answers), ..says(vec![self.protocol, CONNECTED]) },
            DISCONNECT => {
                let next = Next { tell: over(cause_in(body)), ..says(vec![self.protocol, RELEASE]) };
                self.state = State::Ending;
                next
            }
            RELEASE => Next { tell: over(cause_in(body)), done: true, ..says(vec![self.protocol, RELEASED]) },
            RELEASED => Next { tell: over(cause_in(body)), done: true, ..Next::default() },
            // the keys' tones, which the other side does not hear
            0x35 => says([&[self.protocol, 0x36], body].concat()),
            0x31 => says(vec![self.protocol, 0x32]),
            // to hold a call and to take it back: not here
            0x18 => says([&[self.protocol, 0x1A][..], &because(29)[1..]].concat()),
            0x1C => says([&[self.protocol, 0x1E][..], &because(29)[1..]].concat()),
            _ => Next::default(),
        }
    }
}
