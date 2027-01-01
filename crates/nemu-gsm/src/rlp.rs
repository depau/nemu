//! The network's side of RLP, the link for data calls (3GPP TS 24.022). Version 1 frames of
//! 240 bits: a 16-bit header, 200 bits of information and a 24-bit frame check sequence.
//! Non-transparent data rides in these on the traffic channel, in both directions.
//!
//! Header bits, in transmission order: C/R, S1 S2, N(S) as six bits, P/F, and N(R) as six
//! bits - or the frame type in an unnumbered frame. An octet carries its bits from bit 1
//! up, so they land there least significant first.
//!
//! The check is computed backwards, as CRC-24 with the reversed generator, all ones to
//! start and the result inverted; the check of a whole frame that arrives undamaged is
//! always the same. Frames seen between real phones and the network agree with this
//! (libosmocore, whose frames those are).

use std::collections::VecDeque;

/// A whole frame, in octets.
pub const FRAME: usize = 240 / 8;
/// The octets between the header and the check.
const INFO: usize = FRAME - 2 - 3;

/// Unnumbered frame types, section 5.2.1 of the specification.
pub const SABM: u8 = 0x07;
pub const UA: u8 = 0x0C;
pub const DISC: u8 = 0x08;
pub const DM: u8 = 0x03;
pub const NULL: u8 = 0x0F;
pub const UI: u8 = 0x00;
pub const XID: u8 = 0x17;
pub const TEST: u8 = 0x1C;

/// The supervisory code of a frame that carries one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Supervise {
    Receive,
    NotReady,
    Reject,
    SomeReject,
}

impl Supervise {
    const fn code(self) -> u8 {
        match self {
            Supervise::Receive => 0,
            Supervise::NotReady => 1,
            Supervise::Reject => 2,
            Supervise::SomeReject => 3,
        }
    }

    const fn from(code: u8) -> Self {
        match code {
            1 => Supervise::NotReady,
            2 => Supervise::Reject,
            3 => Supervise::SomeReject,
            _ => Supervise::Receive,
        }
    }
}

/// A frame that has been read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frame {
    /// Unnumbered; only XID and TEST carry information.
    Unnumbered { command: bool, poll: bool, kind: u8 },
    /// The XID command: the phone asks for other values than the usual ones.
    Exchange { poll: bool, info: [u8; INFO] },
    /// Supervisory: acknowledging or refusing.
    Watch { command: bool, poll: bool, supervise: Supervise, received: u8 },
    /// Numbered: information with an acknowledgement.
    Data {
        command: bool,
        poll: bool,
        supervise: Supervise,
        sent: u8,
        received: u8,
        info: [u8; INFO],
    },
}

/// The generator of the check, x²⁴+x²³+x²¹+x²⁰+x¹⁹+x¹⁷+x¹⁶+x¹⁵+x¹³+x⁸+x⁷+x⁵+x⁴+x²+1,
/// bit-reversed because the check runs against the transmission order.
const POLYNOMIAL: u32 = 0xAD85DD;

/// The frame check sequence of these octets: a CRC-24 over them in transmission order,
/// starting from all ones, inverted at the end.
const fn check(octets: &[u8]) -> u32 {
    /// What one octet, entering an empty register, leaves in the check's remainder.
    const fn remainders() -> [u32; 256] {
        let mut table = [0u32; 256];
        let mut value = 0usize;
        while value < 256 {
            let mut rest = value as u32;
            let mut bit = 0;
            while bit < 8 {
                // The lowest bit of the register decides the division step.
                if rest & 1 == 1 {
                    rest = (rest >> 1) ^ POLYNOMIAL;
                } else {
                    rest >>= 1;
                }
                bit += 1;
            }
            table[value] = rest;
            value += 1;
        }
        table
    }

    let mut remainder = 0xFFFFFF;
    let mut at = 0;
    while at < octets.len() {
        remainder = (remainder >> 8) ^ remainders()[(octets[at] ^ remainder as u8) as usize];
        at += 1;
    }
    !remainder & 0xFFFFFF
}

/// The header of a frame, without the check.
const fn header(command: bool, poll: bool, sent: u8, received: u8, supervise: Option<Supervise>) -> [u8; 2] {
    let mut octets = [0u8; 2];
    match supervise {
        Some(supervise) => octets[0] = (sent & 0x1F) << 3 | supervise.code() << 1,
        // An unnumbered frame has no supervisory code; all ones where N(S) is.
        None => octets[0] = 0x3F << 3,
    }
    octets[0] |= command as u8;
    octets[1] = sent >> 5 & 1 | (poll as u8) << 1 | received << 2;
    octets
}

/// The whole frame: its header, the information and its check.
fn whole(header: [u8; 2], info: &[u8]) -> [u8; FRAME] {
    let mut frame = [0u8; FRAME];
    frame[..2].copy_from_slice(&header);
    frame[2..2 + info.len()].copy_from_slice(&info);
    checked(frame)
}

/// The frame with its check filled in, as a DSP does for the phone's software.
pub fn checked(mut frame: [u8; FRAME]) -> [u8; FRAME] {
    let check = check(&frame[..FRAME - 3]);
    frame[FRAME - 3..].copy_from_slice(&check.to_le_bytes()[..3]);
    frame
}

/// The information frame `sent`, carrying `info` and acknowledging `received`.
pub fn data(command: bool, poll: bool, sent: u8, received: u8, supervise: Supervise, info: &[u8]) -> [u8; FRAME] {
    whole(header(command, poll, sent, received, Some(supervise)), info)
}

/// The supervisory frame acknowledging `received`.
pub fn watch(command: bool, poll: bool, supervise: Supervise, received: u8) -> [u8; FRAME] {
    whole(header(command, poll, 0x3E, received, Some(supervise)), &[])
}

/// The unnumbered frame of this type.
pub fn unnumbered(command: bool, poll: bool, kind: u8) -> [u8; FRAME] {
    whole(header(command, poll, 0x3F, kind, None), &[])
}

/// The unnumbered frame of this type, which only XID and TEST have information for.
pub fn unnumbered_with(command: bool, poll: bool, kind: u8, info: &[u8]) -> [u8; FRAME] {
    whole(header(command, poll, 0x3F, kind, None), info)
}

/// What a frame says, if its check agrees.
pub fn decode(frame: &[u8]) -> Option<Frame> {
    if frame.len() != FRAME {
        return None;
    }
    let stored = u32::from_le_bytes([frame[FRAME - 3], frame[FRAME - 2], frame[FRAME - 1], 0]);
    if check(&frame[..FRAME - 3]) != stored {
        return None;
    }
    let command = frame[0] & 1 == 1;
    let poll = frame[1] & 2 == 2;
    let sent = frame[0] >> 3 | (frame[1] & 1) << 5;
    let received = frame[1] >> 2;
    let mut info = [0u8; INFO];
    info.copy_from_slice(&frame[2..FRAME - 3]);
    match sent {
        0x3F if command && received & 0x1F == XID => Some(Frame::Exchange { poll, info }),
        0x3F => Some(Frame::Unnumbered { command, poll, kind: received & 0x1F }),
        0x3E => Some(Frame::Watch { command, poll, supervise: Supervise::from(frame[0] >> 1 & 3), received }),
        _ => {
            Some(Frame::Data { command, poll, supervise: Supervise::from(frame[0] >> 1 & 3), sent, received, info })
        }
    }
}

/// Numbers of information frames go from 0 to 61; the two above mark the other kinds.
const NUMBERS: u8 = 62;
/// So many of our information frames may wait for the phone's acknowledgement.
const WINDOW: usize = 8;
/// So many turns without one until they go out again, about a second.
const PATIENCE: u8 = 50;

/// In a status octet (3GPP TS 27.002): all of the circuits are on, and no characters follow in
/// this frame, or only characters. A smaller number is how many come before the next octet.
const EMPTY: u8 = 31;
const FULL: u8 = 30;

/// The network's end of the link, which carries the characters of a serial line (L2RCOP). The
/// phone starts it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Link {
    up: bool,
    /// The phone takes fewer than [`WINDOW`] frames at once.
    window: Option<u8>,
    /// The unnumbered frame that the phone is owed.
    owed: Option<[u8; FRAME]>,
    /// The phone asks for an answer at once.
    polled: bool,
    /// The number of the phone's next frame, and whether one was missing.
    expected: u8,
    missing: bool,
    /// What the phone has not acknowledged, the number of the first, and how many of them have
    /// gone out.
    sent: VecDeque<[u8; INFO]>,
    first: u8,
    out: usize,
    /// Turns since the last acknowledgement.
    turns: u8,
    /// Characters for the phone.
    waiting: VecDeque<u8>,
}

impl Link {
    /// Characters for the phone.
    pub fn write(&mut self, characters: &[u8]) {
        self.waiting.extend(characters);
    }

    /// Is there room for another packet of characters to the phone? It is slow.
    pub fn has_room(&self) -> bool {
        self.waiting.len() < crate::LONGEST
    }

    /// The characters in a frame from the phone.
    pub fn hear(&mut self, frame: &Frame) -> Vec<u8> {
        let (poll, supervise, received, data) = match *frame {
            Frame::Unnumbered { kind: SABM, poll, .. } => {
                // the circuits are on: a frame with nothing but that
                *self = Link { up: true, window: self.window, owed: Some(unnumbered(false, poll, UA)), sent: [pack(&mut VecDeque::new())].into(), ..Link::default() };
                return Vec::new();
            }
            Frame::Unnumbered { kind: DISC, poll, .. } => {
                *self = Link { owed: Some(unnumbered(false, poll, UA)), ..Link::default() };
                return Vec::new();
            }
            Frame::Exchange { poll, ref info } => {
                let (agreed, window) = agree(info);
                self.window = window.or(self.window);
                self.owed = Some(unnumbered_with(false, poll, XID, &agreed));
                return Vec::new();
            }
            Frame::Unnumbered { .. } => return Vec::new(),
            Frame::Watch { poll, supervise, received, .. } => (poll, supervise, received, None),
            Frame::Data { poll, supervise, sent, received, ref info, .. } => (poll, supervise, received, Some((sent, info))),
        };
        if !self.up {
            return Vec::new();
        }
        self.polled |= poll;
        let known = usize::from((received + NUMBERS - self.first) % NUMBERS);
        // who asks for one frame again says nothing about those before it, TS 24.022 5.2.3.3
        if supervise != Supervise::SomeReject && (1..=self.out).contains(&known) {
            self.sent.drain(..known);
            self.out -= known;
            self.first = (self.first + known as u8) % NUMBERS;
            self.turns = 0;
        }
        if matches!(supervise, Supervise::Reject | Supervise::SomeReject) {
            self.out = 0;
        }
        match data {
            Some((sent, info)) if sent == self.expected => {
                self.expected = (self.expected + 1) % NUMBERS;
                self.missing = false;
                unpack(info)
            }
            // one that came again is no gap
            Some((sent, _)) => {
                self.missing |= usize::from((sent + NUMBERS - self.expected) % NUMBERS) < usize::from(NUMBERS) / 2;
                Vec::new()
            }
            None => Vec::new(),
        }
    }

    /// The frame for the phone's next turn.
    pub fn turn(&mut self) -> [u8; FRAME] {
        if let Some(frame) = self.owed.take() {
            return frame;
        }
        if !self.up {
            return unnumbered(true, false, NULL);
        }
        let supervise = if std::mem::take(&mut self.missing) { Supervise::Reject } else { Supervise::Receive };
        if std::mem::take(&mut self.polled) {
            return watch(false, true, supervise, self.expected);
        }
        if self.out > 0 {
            self.turns += 1;
            if self.turns == PATIENCE {
                (self.out, self.turns) = (0, 0);
            }
        }
        if self.out == self.sent.len() && self.out < self.window.map_or(WINDOW, usize::from) && !self.waiting.is_empty() {
            self.sent.push_back(pack(&mut self.waiting));
        }
        let Some(info) = self.sent.get(self.out) else {
            return watch(true, false, supervise, self.expected);
        };
        let number = (self.first + self.out as u8) % NUMBERS;
        self.out += 1;
        data(true, false, number, self.expected, supervise, info)
    }
}

/// The values of the link that the network agrees to, of those that the phone asks for in an XID, and how many
/// frames may then wait for the phone. TS 24.022 table 1: who answers may only go down with the version and the
/// windows, and up with the times and repetitions, which are the phone's business. What only other versions have is
/// left out, and so refused.
fn agree(asked: &[u8; INFO]) -> (Vec<u8>, Option<u8>) {
    let (mut agreed, mut window, mut rest) = (Vec::new(), None, &asked[..]);
    while let Some((head, after)) = rest.split_first().filter(|(head, _)| **head >= 0x10) {
        let Some((value, next)) = after.split_at_checked(usize::from(head & 15)) else { break };
        rest = next;
        match (head >> 4, value) {
            (1, [version]) => agreed.extend([*head, (*version).min(1)]),
            (2, [frames]) => {
                let frames = (*frames).min(WINDOW as u8);
                window = Some(frames.max(1)); // none would be no link
                agreed.extend([*head, frames]);
            }
            (3, [frames]) => agreed.extend([*head, (*frames).min(NUMBERS - 1)]),
            (4..=6, [_]) => agreed.extend([*head, value[0]]),
            // compression: in no direction
            (7, [kind, words @ ..]) if words.len() == 3 => agreed.extend([&[*head, kind & 0xF0][..], words].concat()),
            _ => {}
        }
    }
    (agreed, window)
}

/// As many of the characters as one frame takes, with their status octets.
fn pack(characters: &mut VecDeque<u8>) -> [u8; INFO] {
    let mut info = [0; INFO];
    let count = characters.len().min(INFO - 1);
    for (to, from) in info[1..].iter_mut().zip(characters.drain(..count)) {
        *to = from;
    }
    info[0] = match count {
        0 => EMPTY,
        _ if count == INFO - 1 => FULL,
        _ => {
            info[count + 1] = EMPTY;
            count as u8
        }
    };
    info
}

/// The characters between the status octets.
fn unpack(info: &[u8; INFO]) -> Vec<u8> {
    let (mut characters, mut rest) = (Vec::new(), &info[..]);
    while let [status, after @ ..] = rest {
        let count = match status & 0x1F {
            FULL => after.len(),
            count @ 1.. if usize::from(count) <= after.len() => count.into(),
            _ => break, // nothing more, a break, or nonsense
        };
        characters.extend(&after[..count]);
        rest = &after[count..];
    }
    characters
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frames seen between a real phone and the network, as libosmocore keeps them.
    const SABM_FROM_PHONE: [u8; FRAME] = [
        0xF9, 0x1F, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x63, 0xB2, 0xF3,
    ];
    const UA_TO_PHONE: [u8; FRAME] = [
        0xF8, 0x33, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x29, 0xD8, 0x01,
    ];
    const DATA_FROM_PHONE: [u8; FRAME] = [
        0x01, 0x00, 0x1F, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xF1, 0x74, 0xAD,
    ];

    #[test]
    fn agrees_with_a_real_phone() {
        assert_eq!(decode(&SABM_FROM_PHONE), Some(Frame::Unnumbered { command: true, poll: true, kind: SABM }));
        assert_eq!(decode(&UA_TO_PHONE), Some(Frame::Unnumbered { command: false, poll: true, kind: UA }));
        let info = [0x1F, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(
            decode(&DATA_FROM_PHONE),
            Some(Frame::Data {
                command: true,
                poll: false,
                supervise: Supervise::Receive,
                sent: 0,
                received: 0,
                info,
            })
        );
    }

    #[test]
    fn builds_the_same_frames() {
        assert_eq!(unnumbered(true, true, SABM), SABM_FROM_PHONE);
        assert_eq!(unnumbered(false, true, UA), UA_TO_PHONE);
        assert_eq!(data(true, false, 0, 0, Supervise::Receive, &[0x1F]), DATA_FROM_PHONE);
        match decode(&unnumbered(true, false, NULL)) {
            Some(Frame::Unnumbered { kind, poll, .. }) => assert_eq!((kind, poll), (NULL, false)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn supervisory_frames_agree() {
        let frame = watch(true, false, Supervise::Receive, 5);
        assert_eq!(decode(&frame), Some(Frame::Watch { command: true, poll: false, supervise: Supervise::Receive, received: 5 }));
        let frame = watch(false, true, Supervise::SomeReject, 62);
        assert_eq!(&frame[..2], &[0xF6, 0xFB][..]);
        let frame = data(true, true, 33, 62, Supervise::NotReady, &[]);
        assert_eq!(&frame[..2], &[0x0B, 0xFB][..]);
    }

    #[test]
    fn refuses_damaged_frames() {
        let mut damaged = SABM_FROM_PHONE;
        damaged[5] ^= 1;
        assert_eq!(decode(&damaged), None);
        let mut damaged = SABM_FROM_PHONE;
        damaged[29] ^= 1;
        assert_eq!(decode(&damaged), None);
        assert_eq!(decode(&SABM_FROM_PHONE[..FRAME - 1]), None);
        assert_eq!(decode(&[]), None);
    }

    /// The phone's side of the tests: a frame from it, and what the link says next.
    fn exchange(link: &mut Link, frame: [u8; FRAME]) -> (Vec<u8>, Frame) {
        let characters = link.hear(&decode(&frame).unwrap());
        (characters, decode(&link.turn()).unwrap())
    }

    fn up() -> Link {
        let mut link = Link::default();
        let (_, answer) = exchange(&mut link, unnumbered(true, true, SABM));
        assert_eq!(answer, Frame::Unnumbered { command: false, poll: true, kind: UA });
        link
    }

    #[test]
    fn carries_characters_both_ways() {
        let mut link = up();
        // the phone's first frame has only its status, and so has ours
        let (none, ours) = exchange(&mut link, DATA_FROM_PHONE);
        assert!(none.is_empty());
        assert!(matches!(ours, Frame::Data { sent: 0, received: 1, info: [EMPTY, 0, ..], .. }));
        for count in [1, 23, 24, 25, 100] {
            let text: Vec<u8> = (0..count).collect();
            let (mut a, mut b) = (up(), up());
            a.write(&text);
            let mut heard = Vec::new();
            for _ in 0..40 {
                heard.extend(b.hear(&decode(&a.turn()).unwrap()));
                a.hear(&decode(&b.turn()).unwrap());
            }
            assert_eq!(heard, text);
            assert!(a.sent.is_empty());
        }
    }

    #[test]
    fn lost_frames_come_again_and_doubles_count_once() {
        let (mut a, mut b) = (up(), up());
        let text: Vec<u8> = (0..=255).cycle().take(4000).collect();
        a.write(&text);
        let mut heard = Vec::new();
        for turn in 0..2000 {
            let frame = decode(&a.turn()).unwrap();
            if turn % 7 != 3 {
                heard.extend(b.hear(&frame));
            }
            if turn % 11 == 5 {
                heard.extend(b.hear(&frame));
            }
            let back = decode(&b.turn()).unwrap();
            if turn % 5 != 2 {
                a.hear(&back);
            }
        }
        assert!(heard == text, "{} of {}", heard.len(), text.len());
    }

    /// What a phone with other settings asks for, and one with none at all.
    #[test]
    fn agrees_to_other_values_of_the_link() {
        for (asked, answer, window) in [
            (&[0x11, 2, 0x21, 30, 0x31, 61, 0x41, 52, 0x51, 9, 0x61, 5, 0x74, 3, 2, 0, 20, 0x81, 7][..],
                &[0x11, 1, 0x21, 8, 0x31, 61, 0x41, 52, 0x51, 9, 0x61, 5, 0x74, 0, 2, 0, 20][..], WINDOW),
            (&[0x31, 7, 0x21, 3], &[0x31, 7, 0x21, 3], 3),
            (&[0x11, 0, 0x21, 0, 0x31, 0, 0x41, 0, 0x51, 0, 0x61, 5], &[0x11, 0, 0x21, 0, 0x31, 0, 0x41, 0, 0x51, 0, 0x61, 5], 1),
            (&[0x2F, 1], &[], WINDOW),
        ] {
            let mut link = Link::default();
            link.hear(&decode(&unnumbered_with(true, true, XID, asked)).unwrap());
            assert_eq!(link.turn(), unnumbered_with(false, true, XID, answer));
            link.hear(&decode(&SABM_FROM_PHONE).unwrap());
            link.turn();
            link.write(&[1; 1000]);
            let frames = (0..40).filter(|_| matches!(decode(&link.turn()), Some(Frame::Data { .. }))).count();
            assert_eq!(frames, window, "{asked:x?}");
        }
    }

    #[test]
    fn a_frame_asked_for_again_says_nothing_about_those_before() {
        let mut link = up();
        link.write(&[1; 200]);
        for _ in 0..6 { link.turn(); }
        for wanted in [3, 5] { link.hear(&decode(&watch(true, false, Supervise::SomeReject, wanted)).unwrap()); }
        let sent: Vec<_> = (0..6).filter_map(|_| match decode(&link.turn()) { Some(Frame::Data { sent, .. }) => Some(sent), _ => None }).collect();
        assert_eq!(sent, [0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn numbers_that_do_not_exist_do_no_harm() {
        let mut link = up();
        link.write(&[1; 5000]);
        for round in 0..300u32 {
            for _ in 0..8 { link.turn(); }
            link.hear(&decode(&watch(true, false, Supervise::Receive, (link.first + 1 + round as u8 % 8).min(63))).unwrap());
            assert!(link.first < NUMBERS);
        }
    }

    #[test]
    fn a_poll_is_answered_with_the_number_that_comes_next() {
        let mut link = up();
        exchange(&mut link, DATA_FROM_PHONE);
        let (_, answer) = exchange(&mut link, watch(true, true, Supervise::Receive, 0));
        assert_eq!(answer, Frame::Watch { command: false, poll: true, supervise: Supervise::Receive, received: 1 });
    }
}
