//! The network's end of PPP (RFC 1661), which phones speak over a call of data: frames between
//! flags (RFC 1662), then LCP, a name and password (PAP, RFC 1334), an address (IPCP,
//! RFC 1332), and then IP packets.
//!
//! Every name and password is right. The phone asks first and asks again if an answer is lost,
//! so there are no clocks here: what the network wants to know goes out with its answers.

use std::collections::VecDeque;

use crate::{HOST, LONGEST, PHONE};

const FLAG: u8 = 0x7E;
const ESCAPE: u8 = 0x7D;

/// Protocols.
const IP: u16 = 0x0021;
const IPCP: u16 = 0x8021;
const LCP: u16 = 0xC021;
const PAP: u16 = 0xC023;

/// Codes of LCP and IPCP.
const REQUEST: u8 = 1;
const ACK: u8 = 2;
const NAK: u8 = 3;
const REJECT: u8 = 4;
const TERMINATE: u8 = 5;
const TERMINATED: u8 = 6;
const PROTOCOL_REJECT: u8 = 8;
const ECHO: u8 = 9;
const ECHOED: u8 = 10;

/// One of LCP and IPCP: who has agreed to the other's wishes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Agreed {
    phone: bool,
    network: bool,
    /// The phone does not take our options, so we have none.
    plain: bool,
    /// The number of our request. The same one that goes out again keeps it: an answer may be
    /// on its way.
    asked: u8,
}

impl Agreed {
    fn both(self) -> bool {
        self.phone && self.network
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ppp {
    frame: Vec<u8>,
    escaped: bool,
    link: Agreed,
    /// The phone may go on after its name and password.
    known: bool,
    address: Agreed,
    /// So many protocols were refused.
    refused: u8,
    /// Characters for the phone.
    out: Vec<u8>,
    packets: VecDeque<Vec<u8>>,
}

impl Ppp {
    /// Characters from the phone.
    pub fn hear(&mut self, characters: &[u8]) {
        for &c in characters {
            match c {
                FLAG => {
                    let frame = std::mem::take(&mut self.frame);
                    // an escaped flag gives a frame up
                    if !std::mem::take(&mut self.escaped) && frame.len() > 4 && check(&frame) == 0xF0B8 {
                        self.take_frame(&frame[..frame.len() - 2]);
                    }
                }
                ESCAPE => self.escaped = true,
                // one too long fails its check
                _ if self.frame.len() > LONGEST + 8 => {}
                _ => self.frame.push(if std::mem::take(&mut self.escaped) { c ^ 0x20 } else { c }),
            }
        }
    }

    /// The characters for the phone since the last time.
    pub fn take(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.out)
    }

    /// May IP packets go both ways?
    pub fn is_open(&self) -> bool {
        self.link.both() && self.known && self.address.both()
    }

    /// The next IP packet from the phone.
    pub fn take_packet(&mut self) -> Option<Vec<u8>> {
        self.packets.pop_front()
    }

    /// An IP packet for the phone. It is lost if the phone has no connection.
    pub fn send_packet(&mut self, packet: &[u8]) {
        if self.is_open() && packet.len() <= LONGEST {
            self.send(IP, packet);
        }
    }

    fn send(&mut self, protocol: u16, data: &[u8]) {
        let mut frame = [&[0xFF, 0x03][..], &protocol.to_be_bytes(), data].concat();
        frame.extend((!check(&frame)).to_le_bytes());
        self.out.push(FLAG);
        for byte in frame {
            if byte < 0x20 || byte == FLAG || byte == ESCAPE {
                self.out.extend([ESCAPE, byte ^ 0x20]);
            } else {
                self.out.push(byte);
            }
        }
        self.out.push(FLAG);
    }

    fn say(&mut self, protocol: u16, code: u8, number: u8, data: &[u8]) {
        let [high, low] = (data.len() as u16 + 4).to_be_bytes();
        self.send(protocol, &[&[code, number, high, low], data].concat());
    }

    /// What is in a frame that came undamaged, without its check.
    fn take_frame(&mut self, frame: &[u8]) {
        // both are left out if the phone has asked for that
        let frame = frame.strip_prefix(&[0xFF, 0x03]).unwrap_or(frame);
        let (protocol, data) = match *frame {
            [low, ref data @ ..] if low & 1 == 1 => (low.into(), data),
            [high, low, ref data @ ..] => (u16::from_be_bytes([high, low]), data),
            _ => return,
        };
        if protocol == IP {
            if self.is_open() && self.packets.len() < 64 {
                self.packets.push_back(data.to_vec());
            }
            return;
        }
        if !matches!(protocol, LCP | PAP | IPCP) {
            if self.link.both() {
                self.refused = self.refused.wrapping_add(1);
                self.say(LCP, PROTOCOL_REJECT, self.refused, &[&protocol.to_be_bytes(), data].concat());
            }
            return;
        }
        let [code, number, high, low, ref rest @ ..] = *data else { return };
        let Some(body) = usize::from(u16::from_be_bytes([high, low])).checked_sub(4).and_then(|length| rest.get(..length)) else { return };
        match (protocol, code) {
            (PAP, REQUEST) if self.link.both() => {
                self.known = true;
                self.say(PAP, ACK, number, &[0]); // and no message
            }
            (PAP, _) => {}
            // the address is for later
            (IPCP, _) if !self.link.both() || !self.known => {}
            (_, REQUEST) => self.requested(protocol, number, body),
            (_, ACK) if number == self.agreed(protocol).asked => self.agreed(protocol).phone = true,
            (_, NAK | REJECT) if number == self.agreed(protocol).asked => {
                let agreed = self.agreed(protocol);
                (agreed.plain, agreed.asked) = (true, number.wrapping_add(1));
                self.ask(protocol);
            }
            (LCP, TERMINATE) => {
                *self = Ppp { out: std::mem::take(&mut self.out), packets: std::mem::take(&mut self.packets), ..Ppp::default() };
                self.say(LCP, TERMINATED, number, &[]);
            }
            (IPCP, TERMINATE) => {
                self.address = Agreed::default();
                self.say(IPCP, TERMINATED, number, &[]);
            }
            // without a magic number ours is 0
            (LCP, ECHO) if self.link.both() && body.len() >= 4 => self.say(LCP, ECHOED, number, &[&[0; 4], &body[4..]].concat()),
            _ => {}
        }
        // without PAP there is no question about the name
        self.known |= self.link.both() && self.link.plain;
    }

    fn agreed(&mut self, protocol: u16) -> &mut Agreed {
        if protocol == LCP { &mut self.link } else { &mut self.address }
    }

    /// The phone's wishes: refuse the unknown ones, else correct the wrong ones, else agree.
    fn requested(&mut self, protocol: u16, number: u8, body: &[u8]) {
        let (mut refused, mut corrected, mut rest) = (Vec::new(), Vec::new(), body);
        while let [kind, length, ..] = *rest {
            let Some((option, after)) = rest.split_at_checked(length.into()).filter(|_| length >= 2) else { return };
            rest = after;
            match (protocol, kind) {
                // the longest packet, characters to escape, the magic number, shorter headers
                (LCP, 1 | 2 | 5 | 7 | 8) => {}
                // its address, and who knows names
                (IPCP, 3 | 129 | 131) => {
                    let right = [&[kind, 6][..], if kind == 3 { &PHONE } else { &HOST }].concat();
                    if option != right {
                        corrected.extend(right);
                    }
                }
                _ => refused.extend(option),
            }
        }
        let agreed = self.agreed(protocol);
        if agreed.both() || agreed.asked == 0 {
            // it starts anew
            (agreed.phone, agreed.asked) = (false, agreed.asked.wrapping_add(1));
        }
        if protocol == LCP {
            self.known = false;
            self.address = Agreed { plain: self.address.plain, asked: self.address.asked, ..Agreed::default() };
        }
        let (code, answer) = match (&refused[..], &corrected[..]) {
            ([], []) => (ACK, body),
            ([], corrected) => (NAK, corrected),
            (refused, _) => (REJECT, refused),
        };
        self.agreed(protocol).network = code == ACK;
        self.say(protocol, code, number, answer);
        if !self.agreed(protocol).phone {
            self.ask(protocol);
        }
    }

    /// Our own wishes: PAP, and our address.
    fn ask(&mut self, protocol: u16) {
        let Agreed { plain, asked, .. } = *self.agreed(protocol);
        let wish = match protocol {
            _ if plain => Vec::new(),
            LCP => vec![3, 4, 0xC0, 0x23],
            _ => [&[3, 6][..], &HOST].concat(),
        };
        self.say(protocol, REQUEST, asked, &wish);
    }
}

/// The check of a frame (RFC 1662, appendix C). Over a frame with its check it is 0xF0B8.
fn check(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0xFFFF, |sum, &byte| {
        (0..8).fold(sum ^ u16::from(byte), |sum, _| sum >> 1 ^ if sum & 1 == 1 { 0x8408 } else { 0 })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first characters of a Nokia 3410 with v5.42 on a call of data.
    const FIRST: [u8; 37] = [
        0x7E, 0xFF, 0x7D, 0x23, 0xC0, 0x21, 0x7D, 0x21, 0x7D, 0x21, 0x7D, 0x20, 0x7D, 0x2E, 0x7D, 0x27, 0x7D, 0x22, 0x7D,
        0x28, 0x7D, 0x22, 0x7D, 0x22, 0x7D, 0x26, 0x7D, 0x20, 0x7D, 0x20, 0x7D, 0x20, 0x7D, 0x20, 0xAC, 0xB1, 0x7E,
    ];

    /// What the network says to these characters: protocols with their data.
    fn answers(ppp: &mut Ppp, characters: &[u8]) -> Vec<(u16, Vec<u8>)> {
        ppp.hear(characters);
        let out = ppp.take();
        out.split(|&c| c == FLAG).filter(|frame| !frame.is_empty()).map(|frame| {
            let mut plain = Vec::new();
            let mut rest = frame.iter();
            while let Some(&c) = rest.next() {
                plain.push(if c == ESCAPE { rest.next().unwrap() ^ 0x20 } else { c });
            }
            assert_eq!(check(&plain), 0xF0B8);
            assert_eq!(plain[..2], [0xFF, 0x03]);
            (u16::from_be_bytes([plain[2], plain[3]]), plain[4..plain.len() - 2].to_vec())
        }).collect()
    }

    /// The phone's characters for this.
    fn phone(protocol: u16, data: &[u8]) -> Vec<u8> {
        let mut other = Ppp::default();
        other.send(protocol, data);
        other.take()
    }

    fn connected() -> Ppp {
        let mut ppp = Ppp::default();
        assert_eq!(answers(&mut ppp, &FIRST), [
            (LCP, vec![ACK, 1, 0, 14, 7, 2, 8, 2, 2, 6, 0, 0, 0, 0]),
            (LCP, vec![REQUEST, 1, 0, 8, 3, 4, 0xC0, 0x23]),
        ]);
        assert!(answers(&mut ppp, &phone(LCP, &[ACK, 1, 0, 8, 3, 4, 0xC0, 0x23])).is_empty());
        assert_eq!(answers(&mut ppp, &phone(PAP, &[REQUEST, 7, 0, 8, 1, b'a', 1, b'b'])), [(PAP, vec![ACK, 7, 0, 5, 0])]);
        // compression of headers is refused, then a wrong address corrected
        let (none, [a, b, c, d]) = ([0; 4], PHONE);
        let first = [&[REQUEST, 1, 0, 16, 2, 6, 0, 0x2D, 15, 0, 3, 6][..], &none].concat();
        let [refused, (IPCP, own)] = &answers(&mut ppp, &phone(IPCP, &first))[..] else { panic!() };
        assert_eq!(*refused, (IPCP, vec![REJECT, 1, 0, 10, 2, 6, 0, 0x2D, 15, 0]));
        assert!(answers(&mut ppp, &phone(IPCP, &[&[ACK], &own[1..]].concat())).is_empty());
        assert_eq!(answers(&mut ppp, &phone(IPCP, &[REQUEST, 2, 0, 10, 3, 6, 0, 0, 0, 0])), [(IPCP, vec![NAK, 2, 0, 10, 3, 6, a, b, c, d])]);
        assert!(!ppp.is_open());
        assert_eq!(answers(&mut ppp, &phone(IPCP, &[REQUEST, 3, 0, 10, 3, 6, a, b, c, d])), [(IPCP, vec![ACK, 3, 0, 10, 3, 6, a, b, c, d])]);
        assert!(ppp.is_open());
        ppp
    }

    #[test]
    fn a_phone_connects_and_packets_go_both_ways() {
        let mut ppp = connected();
        let packet: Vec<u8> = (0..=255).collect();
        ppp.send_packet(&packet);
        assert_eq!(answers(&mut ppp, &[]), [(IP, packet.clone())]);
        for c in phone(IP, &packet) {
            ppp.hear(&[c]);
        }
        assert_eq!(ppp.take_packet(), Some(packet));
        // the short headers that the phone has asked for
        let mut short = vec![0x21, 0x45, 0x46];
        short.extend((!check(&short)).to_le_bytes());
        ppp.hear(&[&[FLAG][..], &short, &[FLAG]].concat());
        assert_eq!(ppp.take_packet(), Some(vec![0x45, 0x46]));

        assert_eq!(answers(&mut ppp, &phone(0x80FD, &[1, 1, 0, 4])), [(LCP, vec![PROTOCOL_REJECT, 1, 0, 10, 0x80, 0xFD, 1, 1, 0, 4])]);
        assert_eq!(answers(&mut ppp, &phone(LCP, &[TERMINATE, 9, 0, 4])), [(LCP, vec![TERMINATED, 9, 0, 4])]);
        assert!(!ppp.is_open());
    }

    /// The 3410 corrects its address while our request is still on its way.
    #[test]
    fn a_request_that_goes_out_again_keeps_its_number() {
        let mut ppp = Ppp::default();
        let ours = |answers: Vec<(u16, Vec<u8>)>| answers.into_iter().find(|(_, data)| data[0] == REQUEST);
        let first = ours(answers(&mut ppp, &FIRST)).unwrap();
        assert_eq!(ours(answers(&mut ppp, &FIRST)), Some(first.clone()));
        ppp.hear(&phone(LCP, &[&[ACK], &first.1[1..]].concat()));
        assert!(ppp.link.both());
        // a phone that starts anew gets another
        let again = ours(answers(&mut ppp, &FIRST)).unwrap();
        assert_ne!(again.1[1], first.1[1]);
        assert!(!ppp.link.both());
    }

    #[test]
    fn a_phone_without_pap_connects() {
        let mut ppp = Ppp::default();
        answers(&mut ppp, &FIRST);
        assert_eq!(answers(&mut ppp, &phone(LCP, &[REJECT, 1, 0, 8, 3, 4, 0xC0, 0x23])), [(LCP, vec![REQUEST, 2, 0, 4])]);
        answers(&mut ppp, &phone(LCP, &[ACK, 2, 0, 4]));
        assert_eq!(answers(&mut ppp, &phone(IPCP, &[REQUEST, 1, 0, 4])).len(), 2);
    }

    #[test]
    fn survives_nonsense() {
        let mut ppp = connected();
        let mut damaged = phone(IP, &[0x45; 40]);
        damaged[20] ^= 1;
        ppp.hear(&damaged);
        assert_eq!(ppp.take_packet(), None);
        for protocol in [IP, IPCP, LCP, PAP, 0x0001] {
            for code in 0..=12 {
                for body in [&[][..], &[0], &[0, 4], &[0, 3], &[0xFF, 0xFF, 1], &[0, 6, 3, 0], &[0, 6, 3, 9], &[0, 5, 3]] {
                    ppp.hear(&phone(protocol, &[&[code, 1], body].concat()));
                }
            }
        }
        ppp.hear(&[0x55; 5000]);
        assert!(ppp.frame.len() <= LONGEST + 9);
    }
}
