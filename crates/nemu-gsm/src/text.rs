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
/// Parts of one that Nemu writes.
const PARTS: u8 = 10;
/// Digits of the longest number.
const DIGITS: usize = 20;

/// A message without its way: neither who sent it, nor who gets it.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
    pub fn deliver(&self, from: &str, at: (u64, i8)) -> Vec<u8> {
        // no more messages wait
        let first = 0x04 | u8::from(self.header) << 6;
        [&[first][..], &address(from), &[self.protocol, self.coding], &stamp(at), &[self.length], &self.data].concat()
    }
}

/// When something happened, by the clock of that place, unlike in the message about the network (TS 23.040 9.2.3.11).
fn stamp((utc, zone): (u64, i8)) -> [u8; 7] {
    date(utc.saturating_add_signed(900 * i64::from(zone)), zone)
}

/// SMS-STATUS-REPORT: the message with this number, sent to `to`, has arrived.
pub fn report(number: u8, to: &str, sent: (u64, i8), arrived: (u64, i8)) -> Vec<u8> {
    [&[0x06, number][..], &address(to), &stamp(sent), &stamp(arrived), &[0]].concat()
}

/// A number as [`Text`] has it, or a name of at most 11 letters.
pub(crate) fn address(number: &str) -> Vec<u8> {
    let (kind, digits) = number.strip_prefix('+').map_or((0x81, number), |rest| (0x91, rest));
    let digits: Option<Vec<u8>> = digits.bytes().map(|c| SIGNS.iter().position(|s| *s == c).map(|i| i as u8)).collect();
    match digits {
        Some(digits) => {
            let pairs = digits.chunks(2).map(|pair| pair.get(1).unwrap_or(&0xF) << 4 | pair[0]);
            [digits.len() as u8, kind].into_iter().chain(pairs).collect()
        }
        None => {
            let name = pack(&letters(number).unwrap_or_default().into_iter().take(11).collect::<Vec<_>>());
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

/// The letters of 7 bits, by their number (TS 23.038). 27 begins one of [`MORE`].
const LETTERS: &str = "@£$¥èéùìòÇ\nØø\rÅåΔ_ΦΓΛΩΠΨΣΘΞ\u{1b}ÆæßÉ !\"#¤%&'()*+,-./0123456789:;<=>?¡ABCDEFGHIJKLMNOPQRSTUVWXYZÄÖÑÜ§¿abcdefghijklmnopqrstuvwxyzäöñüà";
const MORE: [(u8, char); 10] =
    [(10, '\u{c}'), (20, '^'), (40, '{'), (41, '}'), (47, '\\'), (60, '['), (61, '~'), (62, ']'), (64, '|'), (101, '€')];
const ESCAPE: u8 = 27;

/// A text as letters of 7 bits, if it has no others.
pub fn letters(text: &str) -> Option<Vec<u8>> {
    let mut found = vec![];
    for c in text.chars() {
        match (LETTERS.chars().position(|l| l == c), MORE.iter().find(|m| m.1 == c)) {
            (Some(i), _) => found.push(i as u8),
            (None, Some(more)) => found.extend([ESCAPE, more.0]),
            _ => return None,
        }
    }
    Some(found)
}

/// Where the data of a message begins in its octets, and what its header says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Header {
    /// Octets of the header, with its length.
    pub size: usize,
    /// The program on the phone that it is for.
    pub port: Option<u16>,
    /// Part of a longer message: its number, how many parts there are, and which one this is.
    pub part: Option<(u16, u8, u8)>,
}

impl Text {
    pub fn read_header(&self) -> Header {
        let mut header = Header::default();
        if !self.header {
            return header;
        }
        let Some((&size, rest)) = self.data.split_first() else { return header };
        let mut rest = &rest[..rest.len().min(size.into())];
        header.size = rest.len() + 1;
        while let [kind, length, more @ ..] = rest {
            let Some((value, after)) = more.split_at_checked((*length).into()) else { break };
            rest = after;
            match (kind, value) {
                (0, [number, count, part]) => header.part = Some((u16::from(*number), *count, *part)),
                (8, [high, low, count, part]) => header.part = Some((u16::from_be_bytes([*high, *low]), *count, *part)),
                (4, [port, _]) => header.port = Some(u16::from(*port)),
                (5, [high, low, ..]) => header.port = Some(u16::from_be_bytes([*high, *low])),
                _ => {}
            }
        }
        header.part = header.part.filter(|&(_, count, part)| 0 < part && part <= count);
        header
    }

    /// The octets behind the header.
    pub fn content(&self) -> &[u8] {
        &self.data[self.read_header().size.min(self.data.len())..]
    }

    /// What it says, if it is a text.
    pub fn read(&self) -> Option<String> {
        if has_letters(self.coding) {
            let skipped = (self.read_header().size * 8).div_ceil(7);
            let letter = |i: usize| {
                let (at, bit) = (i * 7 / 8, i * 7 % 8);
                let bits = u16::from(self.data[at]) | u16::from(*self.data.get(at + 1).unwrap_or(&0)) << 8;
                (bits >> bit & 0x7F) as u8
            };
            let mut numbers = (skipped..self.length.into()).map(letter);
            let table: Vec<char> = LETTERS.chars().collect();
            let mut text = String::new();
            while let Some(number) = numbers.next() {
                text.push(match number {
                    ESCAPE => numbers.next().and_then(|n| MORE.iter().find(|m| m.0 == n)).map_or(' ', |m| m.1),
                    n => table[usize::from(n)],
                });
            }
            return Some(text);
        }
        let wide = self.coding & 0xCC == 8 || self.coding >> 4 == 0xE;
        wide.then(|| {
            let units = self.content().chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]]));
            char::decode_utf16(units).map(|c| c.unwrap_or('?')).collect()
        })
    }

    /// A text in as many messages as it takes. `number` tells the phone which parts belong
    /// together. `None` if it is empty or too long.
    pub fn write(text: &str, number: u8) -> Option<Vec<Text>> {
        // signs that stay together, the coding, and how many fit in one message and in a part
        let (signs, coding, single, part): (Vec<Vec<u8>>, _, _, _) = match letters(text) {
            Some(_) => (text.chars().map(|c| letters(c.encode_utf8(&mut [0; 4])).expect("all are")).collect(), 0, 160, 153),
            None => {
                let wide = |c: char| c.encode_utf16(&mut [0; 2]).iter().flat_map(|u| u.to_be_bytes()).collect();
                (text.chars().map(wide).collect(), 8, 140, 134)
            }
        };
        let room = if signs.iter().map(Vec::len).sum::<usize>() <= single { single } else { part };
        let mut parts: Vec<Vec<u8>> = vec![];
        for sign in signs {
            match parts.last_mut().filter(|part| part.len() + sign.len() <= room) {
                Some(part) => part.extend(sign),
                None => parts.push(sign),
            }
        }
        let count = u8::try_from(parts.len()).ok().filter(|count| (1..=PARTS).contains(count))?;
        let text = |(part, i): (Vec<u8>, u8)| {
            let header: &[u8] = if count == 1 { &[] } else { &[5, 0, 3, number, count, i] };
            let (length, data) = if coding == 0 {
                // the header takes the place of whole letters
                let part = [vec![0; (header.len() * 8).div_ceil(7)], part].concat();
                let mut data = pack(&part);
                data[..header.len()].copy_from_slice(header);
                (part.len(), data)
            } else {
                let data = [header, &part].concat();
                (data.len(), data)
            };
            Text { protocol: 0, coding, header: count > 1, length: length as u8, data }
        };
        Some(parts.into_iter().zip(1..).map(text).collect())
    }

    /// Data for a program of the phone, in as many messages as it takes.
    pub fn to_port(port: u16, data: &[u8], number: u8) -> Option<Vec<Text>> {
        let [high, low] = port.to_be_bytes();
        // 8-bit port: 0xF5, for the phone, not for the card
        Text::addressed(&[5, 4, high, low, high, low], number, data, 0xF5)
    }

    /// The answer to a program of the phone: data for the port that it listens to, as the
    /// games that buy. Letters the same way for any length: 0x04, as the settings that
    /// reach the phone; the phones of Series 40 hand them to their programs.
    pub fn answer_port(port: u16, data: &[u8], number: u8) -> Option<Vec<Text>> {
        let [high, low] = port.to_be_bytes();
        Text::addressed(&[5, 4, high, low, high, low], number, data, 0x04)
    }

    /// The message with a port `address` header, in as many messages as it takes.
    fn addressed(address: &[u8], number: u8, data: &[u8], coding: u8) -> Option<Vec<Text>> {
        let parts: Vec<_> = if data.len() <= LONGEST - 7 { vec![data] } else { data.chunks(LONGEST - 12).collect() };
        let count = u8::try_from(parts.len()).ok().filter(|&count| count <= PARTS)?;
        let text = |(part, i): (&[u8], u8)| {
            let more: &[u8] = if count == 1 { &[] } else { &[0, 3, number, count, i] };
            let data = [&[address.len() as u8 + more.len() as u8][..], address, more, part].concat();
            Text { protocol: 0, coding, header: true, length: data.len() as u8, data }
        };
        Some(parts.into_iter().zip(1..).map(text).collect())
    }
}

/// SMS-SUBMIT: a message as the phone writes it.
fn submitted(message: &[u8]) -> Option<Sent> {
    let [first, number, digits, kind, ref rest @ ..] = *message else { return None };
    let count = usize::from(digits);
    let (to, rest) = rest.split_at_checked(count.div_ceil(2))?;
    if first & 3 != 1 || count > DIGITS || kind >> 4 & 7 == 5 {
        return None;
    }
    let to = number_of(kind, count, to)?;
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

/// The number with so many digits in these octets.
pub(crate) fn number_of(kind: u8, count: usize, octets: &[u8]) -> Option<String> {
    let signs = octets.iter().flat_map(|pair| [pair & 0xF, pair >> 4]).take(count);
    let signs: Option<String> = signs.map(|s| SIGNS.get(usize::from(s)).map(|&c| char::from(c))).collect();
    Some(format!("{}{}", if kind >> 4 & 7 == 1 { "+" } else { "" }, signs?))
}

/// A message as a real network brings it to a phone: SMS-DELIVER behind the number of its centre. Returns who sent it,
/// when, as [`Text::deliver`] takes both, and the message.
pub fn received(pdu: &[u8]) -> Option<(String, (u64, i8), Text)> {
    let [first, count, kind, ref rest @ ..] = *pdu.get(1 + usize::from(*pdu.first()?)..)? else { return None };
    let count = usize::from(count);
    let (address, rest) = rest.split_at_checked(count.div_ceil(2))?;
    if first & 3 != 0 {
        return None;
    }
    let from = if kind >> 4 & 7 == 5 {
        // a name of 7 letters fills its octets like one of 8, of which the last is number 0
        let name = Text { length: (count * 4 / 7) as u8, data: address.into(), ..Text::default() }.read()?;
        name.trim_end_matches('@').to_owned()
    } else {
        number_of(kind, count, address)?
    };
    let [protocol, coding, year, month, day, hour, minute, second, zone, length, ref data @ ..] = *rest else { return None };
    let two = |octet: u8| u64::from(octet & 0xF) * 10 + u64::from(octet >> 4);
    let quarters = two(zone & !8) as i8 * if zone & 8 == 0 { 1 } else { -1 };
    // the inverse of `date`: a year begins with March there
    let (month, day) = (two(month), two(day));
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (year, month) = if month > 2 { (2000 + two(year), month - 3) } else { (1999 + two(year), month + 9) };
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day - 1 - 719_468;
    let local = days * 86_400 + two(hour) * 3600 + two(minute) * 60 + two(second);
    let octets = if has_letters(coding) { (usize::from(length) * 7).div_ceil(8) } else { length.into() };
    let text = Text { protocol, coding, header: first & 0x40 != 0, length, data: data.get(..octets)?.into() };
    text.fits().then(|| (from, (local.saturating_add_signed(-900 * i64::from(quarters)), quarters), text))
}

/// What the phone and the network have to say about messages on a connection.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Mail {
    pub link: Link,
    /// So many messages were brought. Each has a dialogue and a number of its own.
    brought: u8,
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

    /// Has the phone not said yet whether it takes the message?
    pub fn brings(&self) -> bool {
        self.brings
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
        let (dialogue, number) = (self.brought % 7, self.brought);
        self.brought = self.brought.wrapping_add(1);
        let relay = [&[1, number, 3, 0x81, 0x36, 0x86, 0, message.len() as u8], message].concat();
        self.link.send([&[dialogue << 4 | SMS, 0x01, relay.len() as u8], &relay[..]].concat());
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
    fn texts_there_and_back() {
        let long = "Grüße {aus} 日本 ".repeat(9);
        for text in ["He", "Grüße für 5 € [x]", "日本", &"[a]".repeat(100), &long, &"x".repeat(160), &"x".repeat(161)] {
            let parts = Text::write(text, 7).unwrap();
            assert!(parts.iter().all(Text::fits));
            assert_eq!(parts.iter().map(|p| p.read().unwrap()).collect::<String>(), *text);
            for (part, i) in parts.iter().zip(1..) {
                let expected = (parts.len() > 1).then_some((7, parts.len() as u8, i));
                assert_eq!(part.read_header().part, expected);
            }
        }
        assert_eq!((Text::write(&"x".repeat(160), 7).unwrap().len(), Text::write(&"x".repeat(161), 7).unwrap().len()), (1, 2));
        assert!(Text::write("", 7).is_none() && Text::write(&"x".repeat(1531), 7).is_none());
        // from a Nokia 2700
        let he = Text { length: 2, data: vec![200, 50], ..Text::default() };
        assert_eq!(he.read().unwrap(), "He");

        let data: Vec<u8> = (0..200).collect();
        let parts = Text::to_port(0x1581, &data, 9).unwrap();
        assert!(parts.iter().all(|p| p.fits() && p.read_header().port == Some(0x1581)));
        assert_eq!(parts.iter().flat_map(|p| p.content()).copied().collect::<Vec<_>>(), data);
        assert_eq!(Text::to_port(0x1581, &data[..133], 9).unwrap().len(), 1);
    }

    #[test]
    fn a_program_replies_on_a_port() {
        // as the purchase library of the games answers: 8-bit letters, the port of the question
        let data: Vec<u8> = (0..250).collect();
        let parts = Text::answer_port(1820, &data, 9).unwrap();
        assert!(parts.iter().all(|p| p.fits() && p.read_header().port == Some(1820)));
        assert!(parts.iter().all(|p| p.coding == 0x04));
        assert_eq!(parts.iter().flat_map(|p| p.content()).copied().collect::<Vec<_>>(), data);
        assert_eq!(Text::answer_port(1820, &data[..133], 9).unwrap().len(), 1);
    }

    #[test]
    fn a_header_can_say_anything() {
        for data in [&[][..], &[200], &[3, 0, 3, 1], &[1, 5], &[5, 0, 3, 1, 0, 1], &[4, 5, 1, 9], &[0]] {
            for (coding, length) in [(4, data.len()), (0, data.len() * 8 / 7), (8, data.len())] {
                let text = Text { coding, header: true, length: length as u8, data: data.into(), ..Text::default() };
                assert_eq!(text.read_header().part, None);
                let _ = (text.content(), text.read());
            }
        }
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
        let to_phone = [&[0x44, 4, 0x81, 0x36, 0x86, 0, 4][..], &stamp(sent), &[4, 9, 8, 7, 6]].concat();
        assert_eq!(text.deliver("6368", sent), to_phone);
        assert_eq!(stamp((951_827_696, 4)), [0x00, 0x20, 0x92, 0x31, 0x43, 0x65, 0x40], "13:34:56 in Rome");
        for (from, zone) in [("6368", 8), ("+393331234567", -14), ("Vodafone", 0), ("Bank Città", 4), ("Seven77", 4), ("Eleven11111", 4)] {
            let pdu = [&[7, 0x91, 0x93, 0x33, 0, 0, 0, 0xF0][..], &text.deliver(from, (951_827_696, zone))].concat();
            assert_eq!(received(&pdu), Some((from.into(), (951_827_696, zone), text.clone())));
            for end in 0..pdu.len() {
                assert_eq!(received(&pdu[..end]), None, "cut after {end}");
            }
        }
        // 160 letters fit, 161 do not
        let long = |n: u8| Text { length: n, data: vec![0; (usize::from(n) * 7).div_ceil(8)], ..Text::default() }.fits();
        assert!(long(160) && !long(161));
    }
}
