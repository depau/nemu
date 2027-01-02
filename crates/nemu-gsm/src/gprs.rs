//! The packet network above the radio: frames (LLC, 3GPP TS 44.064), registration and
//! connections (GMM and SM, TS 24.008), and the IP packets in the frames (SNDCP, TS 44.065).
//!
//! Every access point name is accepted, and so are all wishes about quality, because there is
//! only one quality here. Nothing is encrypted, compressed or sent again.

use std::collections::{BTreeMap, VecDeque};

/// The address that a phone gets.
pub const PHONE: [u8; 4] = [10, 0, 0, 2];
/// The other end: the phone is told to ask it for names.
pub const HOST: [u8; 4] = [10, 0, 0, 1];
/// The longest IP packet.
pub const LONGEST: usize = 1500;

/// The service access point of LLC for messages.
const SIGNALS: u8 = 1;
/// Protocols of the messages.
const GMM: u8 = 8;
const SM: u8 = 10;
/// The number that the phone gets when it registers (P-TMSI).
const NUMBER: [u8; 4] = [0xC0, 0, 0, 1];
/// Octets that fit in a frame for data, unless the phone wants something else.
const PART: usize = 500;
/// Packets from the phone that wait for somebody to take them.
const WAITING: usize = 64;

/// One connection of the phone.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Connection {
    /// The dialogue that it was made in.
    dialogue: u8,
    /// The service access point of its frames.
    point: u8,
    /// The number of the next packet for the phone.
    number: u16,
    /// The start of a packet from the phone.
    partial: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Gprs {
    /// The phone's connections, by the number that is in front of each packet (NSAPI).
    connections: BTreeMap<u8, Connection>,
    /// The numbers of the next frames, by service access point.
    frames: [u16; 16],
    /// Packets from the phone.
    pub packets: VecDeque<Vec<u8>>,
}

impl Gprs {
    /// The same connection, without what the phone has sent in it.
    pub fn quiet(mut self) -> Self {
        self.packets.clear();
        self
    }

    pub fn connected(&self) -> bool {
        !self.connections.is_empty()
    }

    /// Give a packet to the phone, as frames. A phone with several connections gets it on the
    /// first one: they all have the same address.
    pub fn send(&mut self, packet: &[u8], out: &mut VecDeque<Vec<u8>>) {
        let Some((&id, connection)) = self.connections.iter_mut().next() else { return };
        let (point, number) = (connection.point, connection.number);
        connection.number = (number + 1) & 0xFFF;
        // the first part has one octet more in front, about compression
        let parts = packet.chunks(PART - 4);
        let last = parts.len().saturating_sub(1);
        for (i, part) in parts.enumerate() {
            let more = u8::from(i < last) << 4;
            let [high, low] = ((i as u16) << 12 | number).to_be_bytes();
            let head = if i == 0 { vec![0x60 | more | id, 0, high, low] } else { vec![0x20 | more | id, high, low] };
            self.frame(point, &[&head, part].concat(), out);
        }
    }

    /// An unconfirmed frame.
    fn frame(&mut self, point: u8, data: &[u8], out: &mut VecDeque<Vec<u8>>) {
        let number = &mut self.frames[usize::from(point & 0xF)];
        let [high, low] = (0xC000 | *number << 2 | 1).to_be_bytes();
        *number = (*number + 1) & 0x1FF;
        out.push_back(checked([&[0x40 | point, high, low], data].concat()));
    }

    /// A frame from the phone. `area` is where it is, with the routing area.
    pub fn hear(&mut self, frame: &[u8], area: &[u8; 6], out: &mut VecDeque<Vec<u8>>) {
        let Some(end) = frame.len().checked_sub(3).filter(|&end| frame[end..] == check(&frame[..end])) else { return };
        match frame[..end] {
            // Unconfirmed information. Only the phone's commands have this bit clear.
            [address, a, b, ref data @ ..] if a >> 5 == 0b110 && b & 2 == 0 => match address & 0xF {
                SIGNALS => self.signal(data, area, out),
                3 | 5 | 9 | 11 => self.packet(data),
                _ => {}
            },
            // Exchange of parameters: agree to all
            [address, control, ref wishes @ ..] if control & 0xEF == 0xEB => {
                if address & 0x40 == 0 {
                    out.push_back(checked([&[address & 0xF, control], wishes].concat()));
                }
            }
            // The phone wants a confirmed link, or ends one: there is none.
            [address, control, ..] if matches!(control & 0xEF, 0xE7 | 0xE4) => {
                out.push_back(checked(vec![address & 0xF, 0xE1 | control & 0x10]));
            }
            _ => {}
        }
    }

    /// Part of an IP packet.
    fn packet(&mut self, data: &[u8]) {
        let [head, rest @ ..] = data else { return };
        let Some(connection) = self.connections.get_mut(&(head & 0xF)) else { return };
        let first = head & 0x40 != 0;
        let Some(part) = rest.get(if first { 3 } else { 2 }..) else { return };
        if first {
            connection.partial.clear();
        }
        connection.partial.extend(part);
        if connection.partial.len() > LONGEST {
            connection.partial.clear();
        } else if head & 0x10 == 0 {
            let packet = std::mem::take(&mut connection.partial);
            if self.packets.len() < WAITING {
                self.packets.push_back(packet);
            }
        }
    }

    /// A message about registration or a connection.
    fn signal(&mut self, message: &[u8], area: &[u8; 6], out: &mut VecDeque<Vec<u8>>) {
        let [protocol, kind, body @ ..] = message else { return };
        let answer = match (protocol & 0xF, kind) {
            // Attach request. No updates after a time, and the phone gets a number.
            (GMM, 0x01) => {
                self.connections.clear();
                // The phone counts from 0 again. It takes the 32 numbers before that for frames that it has had.
                self.frames = [0; 16];
                [&[GMM, 0x02, 1, 0xE0, 0x11], &area[..], &[0x18, 5, 0xF4], &NUMBER].concat()
            }
            // Detach request, unless the phone switches off
            (GMM, 0x05) => {
                self.connections.clear();
                if body.first().is_some_and(|kind| kind & 8 != 0) {
                    return;
                }
                vec![GMM, 0x06, 0]
            }
            // Routing area update request
            (GMM, 0x08) => [&[GMM, 0x09, 0, 0xE0], &area[..]].concat(),
            // Activate PDP context request
            (SM, 0x41) => {
                let [id, point, quality, ..] = *body else { return };
                self.connections.insert(id & 0xF, Connection { dialogue: protocol >> 4, point: point & 0xF, ..Default::default() });
                let quality = usize::from(quality) + 3;
                let address = body.get(quality).map_or(quality, |&n| quality + 1 + usize::from(n));
                let options = body.get(address..).map_or(vec![], |rest| options(rest));
                // the quality: best effort, unconfirmed, as fast as it goes
                let head = [protocol ^ 0x80, 0x42, point & 0xF, 3, 0x23, 0x92, 0x1F, 1, 0x2B, 6, 1, 0x21];
                [&head[..], &PHONE, &options].concat()
            }
            // Deactivate PDP context request
            (SM, 0x46) => {
                self.connections.retain(|_, c| c.dialogue != protocol >> 4);
                vec![protocol ^ 0x80, 0x47]
            }
            // Modify PDP context request
            (SM, 0x4A) => vec![protocol ^ 0x80, 0x4B],
            _ => return,
        };
        self.frame(SIGNALS, &answer, out);
    }
}

/// The answer to the "protocol configuration options" in the end of a request: where to ask for
/// names. The phone asks as in PPP (IPCP), or by a number of its own.
fn options(mut elements: &[u8]) -> Vec<u8> {
    let mut answer = vec![0x80];
    while let [kind, length, rest @ ..] = elements {
        let (value, after) = rest.split_at(rest.len().min((*length).into()));
        elements = after;
        let mut options = if *kind == 0x27 { value.get(1..).unwrap_or(&[]) } else { &[] };
        while let [a, b, length, rest @ ..] = options {
            if answer.len() > 200 {
                break; // the length is one octet; phones have 3 or 4 wishes
            }
            let (value, after) = rest.split_at(rest.len().min((*length).into()));
            options = after;
            match ([*a, *b], value) {
                // Configure request: "no, take this". Both servers are the same.
                ([0x80, 0x21], [1, id, ..]) => {
                    let servers = [&[129, 6][..], &HOST, &[131, 6], &HOST].concat();
                    let length = servers.len() as u8 + 4;
                    answer.extend([&[0x80, 0x21, length, 3, *id, 0, length], &servers[..]].concat());
                }
                // Password: welcome
                ([0xC0, 0x23], [1, id, ..]) => answer.extend([0xC0, 0x23, 5, 2, *id, 0, 5, 0]),
                ([0, 0x0D], _) => answer.extend([&[0, 0x0D, 4], &HOST[..]].concat()),
                _ => {}
            }
        }
    }
    if answer.len() == 1 {
        return vec![];
    }
    [&[0x27, answer.len() as u8], &answer[..]].concat()
}

/// The checksum of a frame, a CRC of 24 bits.
fn check(frame: &[u8]) -> [u8; 3] {
    let mut crc = 0xFF_FFFFu32;
    for octet in frame {
        crc ^= u32::from(*octet);
        for _ in 0..8 {
            crc = crc >> 1 ^ if crc & 1 != 0 { 0xAD_85DD } else { 0 };
        }
    }
    let [a, b, c, _] = (!crc).to_le_bytes();
    [a, b, c]
}

fn checked(mut frame: Vec<u8>) -> Vec<u8> {
    let check = check(&frame);
    frame.extend(check);
    frame
}

/// An unconfirmed frame from a phone.
#[cfg(test)]
pub(crate) fn unconfirmed(point: u8, data: &[u8]) -> Vec<u8> {
    checked([&[point, 0xC0, 1], data].concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The attach request of a Nokia 2700.
    #[test]
    fn the_checksum_is_that_of_a_real_phone() {
        let frame = [
            0x01, 0xC0, 0x01, 0x08, 0x01, 0x02, 0xE5, 0xE0, 0x71, 0x07, 0x04, 0x08, 0x09, 0x10, 0x10, 0x10, 0x10, 0x03, 0x10, 0x93, 0x00, 0x00, 0x00,
            0xFF, 0xFE, 0xFF, 0x10, 0x18, 0x53, 0x42, 0x33, 0x57, 0x2B, 0xB2, 0x12, 0x00, 0x84, 0xD2, 0x14, 0x32, 0x12, 0x00, 0x80, 0x17, 0x16, 0x36,
            0x30, 0x87,
        ];
        assert_eq!(checked(frame[..frame.len() - 3].to_vec()), frame);
    }

    #[test]
    fn a_phone_that_attaches_again_hears_frames_from_0() {
        let (mut network, mut out) = (Gprs::default(), VecDeque::new());
        let connect = |network: &mut Gprs, out: &mut VecDeque<Vec<u8>>| {
            network.hear(&unconfirmed(SIGNALS, &[GMM, 1, 2, 0xE5, 0xE0]), &[0; 6], out);
            network.hear(&unconfirmed(SIGNALS, &[SM, 0x41, 5, 3, 3, 0, 0, 0, 2, 1, 0x21]), &[0; 6], out);
        };
        connect(&mut network, &mut out);
        for _ in 0..480 { network.send(&[0x45; 20], &mut out); }
        out.clear();
        connect(&mut network, &mut out);
        network.send(&[0x45; 20], &mut out);
        let numbers: Vec<_> = out.iter().map(|f| (f[0] & 0xF, (u16::from(f[1]) << 8 | u16::from(f[2])) >> 2 & 0x1FF)).collect();
        assert_eq!(numbers, [(SIGNALS, 0), (SIGNALS, 1), (3, 0)]);
    }
}
