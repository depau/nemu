//! Text messages: what a phone writes and reads (3GPP TS 23.040), and how the network takes and
//! brings one (the relay and control layers of TS 24.011).
//!
//! The content stays as it is. It can be a text, a part of a longer one, or anything else that
//! phones send each other in this way: tunes, logos, pictures, contacts. **It comes from any
//! program on the phone**, so only what is said here about its length can be relied on.

use crate::link::Link;
use crate::messages::date;

/// Protocol of text messages.
pub(crate) const SMS: u8 = 9;
/// Octets that fit in a message.
pub const LONGEST: usize = 140;
/// Digits of the longest number.
const DIGITS: usize = 20;

/// A message without its way: neither who sent it, nor who gets it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Text {
    /// TP-Protocol-Identifier: 0 for phones.
    pub protocol: u8,
    /// TP-Data-Coding-Scheme: letters of 7 bits, octets, UTF-16, or for the display only.
    pub coding: u8,
    /// The data begins with a header, for example with the port of a program.
    pub header: bool,
    /// In letters if they have 7 bits, otherwise in octets.
    pub length: u8,
    /// At most [`LONGEST`], and as many as `length` says.
    pub data: Vec<u8>,
}

/// A message from the phone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    /// Whom it is for: digits, `*` and `#`, with a `+` for an international number.
    pub to: String,
    /// The phone's own number for the message. It wants a report with that when the message has
    /// arrived.
    pub report: Option<u8>,
    pub text: Text,
}

/// Does this coding have letters of 7 bits (TS 23.038)?
pub fn has_letters(coding: u8) -> bool {
    match coding >> 4 {
        0..=7 => coding >> 2 & 3 == 0 || coding >> 2 & 3 == 3,
        0xF => coding & 4 == 0,
        0xC | 0xD => true,
        _ => false,
    }
}

impl Text {
    /// Is the length right?
    pub fn fits(&self) -> bool {
        let length = usize::from(self.length);
        let octets = if has_letters(self.coding) { (length * 7).div_ceil(8) } else { length };
        octets == self.data.len() && octets <= LONGEST
    }

    /// SMS-DELIVER: the message as another phone gets it. `at` is when it was sent, in seconds
    /// since 1970 in UTC, with the time zone in quarters of an hour east of it.
    pub fn deliver(&self, from: &str, (utc, zone): (u64, i8)) -> Vec<u8> {
        // no more messages wait
        let first = 0x04 | u8::from(self.header) << 6;
        [&[first][..], &address(from), &[self.protocol, self.coding], &date(utc, zone), &[self.length], &self.data].concat()
    }
}

/// SMS-STATUS-REPORT: the message with this number, sent to `to`, has arrived.
pub fn report(number: u8, to: &str, sent: (u64, i8), arrived: (u64, i8)) -> Vec<u8> {
    [&[0x06, number][..], &address(to), &date(sent.0, sent.1), &date(arrived.0, arrived.1), &[0]].concat()
}

/// A number as [`Text`] has it, or a name of at most 11 letters.
fn address(number: &str) -> Vec<u8> {
    let (kind, digits) = number.strip_prefix('+').map_or((0x81, number), |rest| (0x91, rest));
    let digits: Option<Vec<u8>> = digits.bytes().map(|c| SIGNS.iter().position(|s| *s == c).map(|i| i as u8)).collect();
    match digits {
        Some(digits) => {
            let pairs = digits.chunks(2).map(|pair| pair.get(1).unwrap_or(&0xF) << 4 | pair[0]);
            [digits.len() as u8, kind].into_iter().chain(pairs).collect()
        }
        None => {
            let name = pack(&number.bytes().take(11).collect::<Vec<_>>());
            [&[name.len() as u8 * 2, 0xD0], &name[..]].concat()
        }
    }
}

const SIGNS: &[u8; 12] = b"0123456789*#";

/// Letters of 7 bits, one after the other.
pub fn pack(letters: &[u8]) -> Vec<u8> {
    let mut octets = vec![0; (letters.len() * 7).div_ceil(8)];
    for (i, letter) in letters.iter().enumerate() {
        let at = i * 7;
        let bits = u16::from(letter & 0x7F) << (at % 8);
        octets[at / 8] |= bits as u8;
        if bits > 0xFF {
            octets[at / 8 + 1] |= (bits >> 8) as u8;
        }
    }
    octets
}

/// SMS-SUBMIT: a message as the phone writes it.
fn submitted(message: &[u8]) -> Option<Sent> {
    let [first, number, digits, kind, ref rest @ ..] = *message else { return None };
    let count = usize::from(digits);
    let (to, rest) = rest.split_at_checked(count.div_ceil(2))?;
    if first & 3 != 1 || count > DIGITS || kind >> 4 & 7 == 5 {
        return None;
    }
    let signs = to.iter().flat_map(|pair| [pair & 0xF, pair >> 4]).take(count);
    let signs: Option<String> = signs.map(|s| SIGNS.get(usize::from(s)).map(|&c| char::from(c))).collect();
    let to = format!("{}{}", if kind >> 4 & 7 == 1 { "+" } else { "" }, signs?);
    let [protocol, coding, rest @ ..] = rest else { return None };
    // how long the network should keep it, in three forms
    let validity = match first >> 3 & 3 {
        0 => 0,
        2 => 1,
        _ => 7,
    };
    let [length, data @ ..] = rest.get(validity..)? else { return None };
    let text = Text { protocol: *protocol, coding: *coding, header: first & 0x40 != 0, length: *length, data: data.into() };
    text.fits().then(|| Sent { to, report: (first & 0x20 != 0).then_some(number), text })
}

/// What the phone and the network have to say about messages on a connection.
#[derive(Debug, Default)]
pub(crate) struct Mail {
    pub link: Link,
    /// The network brings a message, and the phone has not taken it yet.
    brings: bool,
    /// The phone's dialogue, and the number of its message, which wait for an answer.
    open: Option<(u8, u8)>,
    /// The answer has been given.
    answered: bool,
    /// The phone has asked to send so many more.
    pub more: u8,
}

/// What came of a message from the phone.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    Nothing,
    /// The phone has sent this, and waits for [`Mail::answer`].
    Sent(Sent),
    /// It has the message that was brought, or refuses it for this cause.
    Taken(Result<(), u8>),
    /// It has no more to say.
    Done,
}

impl Mail {
    /// The phone wants to send.
    pub fn taking() -> Self {
        Mail { link: Link::to_messages(false), ..Default::default() }
    }

    /// Bring the phone a message.
    pub fn bringing(message: &[u8]) -> Self {
        let mut mail = Mail { link: Link::to_messages(true), ..Default::default() };
        mail.bring(message);
        mail
    }

    pub fn bring(&mut self, message: &[u8]) {
        self.brings = true;
        // from a message centre with Nemu's number, to the phone
        let relay = [&[1, 0, 3, 0x81, 0x36, 0x86, 0, message.len() as u8], message].concat();
        self.link.send([&[SMS, 0x01, relay.len() as u8], &relay[..]].concat());
    }

    /// Tell the phone that its message is accepted, or refused for this cause.
    pub fn answer(&mut self, result: Result<(), u8>) {
        let Some((dialogue, number)) = self.open.take() else { return };
        self.answered = true;
        self.link.send(match result {
            Ok(()) => vec![dialogue, 0x01, 2, 3, number],
            Err(cause) => vec![dialogue, 0x01, 4, 5, number, 1, cause],
        });
    }

    /// A message from the phone on this link.
    pub fn hear(&mut self, message: &[u8]) -> Heard {
        let [protocol, kind, body @ ..] = message else { return Heard::Nothing };
        // the bit for the other side
        let dialogue = protocol ^ 0x80;
        match (kind, body) {
            // Confirmed. After an answer of the network, that was all.
            (0x04, _) if self.answered && !self.brings => {
                self.answered = false;
                if self.more == 0 {
                    return Heard::Done;
                }
                self.more -= 1;
                Heard::Nothing
            }
            (0x04, _) => Heard::Nothing,
            (0x01, [_, relay @ ..]) => {
                self.link.send(vec![dialogue, 0x04]);
                match *relay {
                    [2, ..] if std::mem::take(&mut self.brings) => Heard::Taken(Ok(())),
                    [4, _, _, cause, ..] if std::mem::take(&mut self.brings) => Heard::Taken(Err(cause & 0x7F)),
                    // a message: from nobody, to a message centre
                    [0, number, 0, digits, ref rest @ ..] => {
                        self.open = Some((dialogue, number));
                        let sent = rest.get(usize::from(digits)..).and_then(|rest| {
                            let [length, message @ ..] = rest else { return None };
                            submitted(message.get(..usize::from(*length))?)
                        });
                        if let Some(sent) = sent {
                            return Heard::Sent(sent);
                        }
                        self.answer(Err(INCORRECT));
                        Heard::Nothing
                    }
                    // there is room again
                    [6, number, ..] => {
                        self.open = Some((dialogue, number));
                        self.answer(Ok(()));
                        Heard::Nothing
                    }
                    _ => Heard::Nothing,
                }
            }
            _ => Heard::Done,
        }
    }
}

/// "Semantically incorrect message".
const INCORRECT: u8 = 95;
/// "Unassigned number".
pub(crate) const UNKNOWN: u8 = 1;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_and_numbers() {
        assert_eq!(pack(b"hellohello"), [0xE8, 0x32, 0x9B, 0xFD, 0x46, 0x97, 0xD9, 0xEC, 0x37]);
        assert_eq!(address("6368"), [4, 0x81, 0x36, 0x86]);
        assert_eq!(address("+49123"), [5, 0x91, 0x94, 0x21, 0xF3]);
        assert_eq!(address("Nemu"), [8, 0xD0, 0xCE, 0x72, 0xBB, 0x0E]);
    }

    #[test]
    fn a_message_from_a_phone() {
        // with a header and a wish for a report, valid for a time in short form
        let message = [0x71, 7, 5, 0x81, 0x32, 0x54, 0xF6, 0, 4, 0xAA, 4, 9, 8, 7, 6];
        let text = Text { protocol: 0, coding: 4, header: true, length: 4, data: vec![9, 8, 7, 6] };
        assert_eq!(submitted(&message), Some(Sent { to: "23456".into(), report: Some(7), text: text.clone() }));
        for end in 0..message.len() {
            assert_eq!(submitted(&message[..end]), None, "cut after {end}");
        }
        assert_eq!(submitted(&[&message[..], &[1]].concat()), None, "too long");
        let sent = (1_784_104_198, 8);
        let to_phone = [&[0x44, 4, 0x81, 0x36, 0x86, 0, 4][..], &date(sent.0, sent.1), &[4, 9, 8, 7, 6]].concat();
        assert_eq!(text.deliver("6368", sent), to_phone);
        // 160 letters fit, 161 do not
        let long = |n: u8| Text { length: n, data: vec![0; (usize::from(n) * 7).div_ceil(8)], ..Text::default() }.fits();
        assert!(long(160) && !long(161));
    }
}
