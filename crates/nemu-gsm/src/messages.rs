//! The messages of the network, as octets.

use crate::bits::Writer;
use crate::{packet, Block, ARFCN, BSIC};

/// Protocols: calls, mobility management, and radio resources.
pub(crate) const CC: u8 = 3;
pub(crate) const MM: u8 = 5;
pub(crate) const RR: u8 = 6;

/// CM service accept.
pub(crate) const ACCEPTED: [u8; 2] = [MM, 0x21];
/// CM service reject, "service option not supported".
pub(crate) const REFUSED: [u8; 3] = [MM, 0x22, 32];
/// Channel release, normal.
pub(crate) const RELEASE: [u8; 3] = [RR, 0x0D, 0];
/// Two repeats of an access burst, spread over 50 frames; a lost call is not taken up again.
/// Then the classes of phones that may not call: only the bit against emergency calls is set.
const ACCESS: [u8; 3] = [0x79, 0x04, 0x00];
/// Hysteresis 6 dB, the phone's highest power, no lowest level.
const SELECTION: [u8; 2] = [0x65, 0x00];
/// Radio link timeout after 24 lost blocks.
const OPTIONS: u8 = 0x15;
const CELL: [u8; 2] = [0, 1];
const AREA: [u8; 2] = [0, 1];
/// The part of the area that packets are routed to.
const ROUTING: u8 = 1;

/// A block with the filling that the standard asks for.
const fn padded(octets: &[u8]) -> Block {
    let mut block = [0x2B; 23];
    let (start, _) = block.split_at_mut(octets.len());
    start.copy_from_slice(octets);
    block
}

/// What the network calls itself.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Network {
    name: String,
    /// Country and network code, as in messages.
    code: [u8; 3],
}

impl Default for Network {
    /// "Nemu", in the test network 001 01.
    fn default() -> Self {
        Network::new("Nemu", "001", "01").unwrap()
    }
}

impl Network {
    /// `None` unless the name has 1 to 20 characters, `country` 3 digits and `network` 2 or 3.
    pub fn new(name: &str, country: &str, network: &str) -> Option<Self> {
        let digits = [country, network].concat().bytes().map(|d| d.is_ascii_digit().then(|| d - b'0')).collect::<Option<Vec<_>>>()?;
        let third = match (country.len(), network.len()) {
            (3, 2) => 0xF,
            (3, 3) => digits[5],
            _ => return None,
        };
        let [a, b, c, d, e, ..] = digits[..] else { return None };
        // UTF-16 without surrogates, which phones of the time do not know
        let ok = (1..=20).contains(&name.chars().count()) && name.chars().all(|c| !c.is_control() && c <= '\u{FFFF}');
        ok.then(|| Network { name: name.into(), code: [b << 4 | a, third << 4 | c, e << 4 | d] })
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn area(&self) -> [u8; 5] {
        let [a, b, c] = self.code;
        [a, b, c, AREA[0], AREA[1]]
    }

    pub(crate) fn routing_area(&self) -> [u8; 6] {
        let [a, b, c, d, e] = self.area();
        [a, b, c, d, e, ROUTING]
    }

    /// The system information that belongs in this group of 51 frames, of 8.
    pub(crate) fn system_information(&self, group: u32) -> Block {
        match group {
            // type 1: the frequencies of the cell
            0 => {
                let mut channels = [0; 16];
                let n = usize::from(ARFCN) - 1;
                channels[15 - n / 8] = 1 << (n % 8);
                padded(&[&[0x55, RR, 0x19][..], &channels, &ACCESS].concat())
            }
            // type 2: the neighbours, none
            1 | 5 => padded(&[&[0x59, RR, 0x1A][..], &[0; 16], &[0xFF], &ACCESS].concat()),
            // Type 4. Its last octet says that the cell does packets.
            3 | 7 => padded(&[&[0x31, RR, 0x1C][..], &self.area(), &SELECTION, &ACCESS, &[0x01]].concat()),
            4 => packet_information(),
            // Type 3. Its channel description: phones sign off, the channels are combined, a
            // phone looks for a page every 9 groups, which is the least, and it does not
            // register again after a time. Its last octet is that of type 4, in another place.
            _ => {
                let channels = [0x49, 7, 0];
                padded(&[&[0x49, RR, 0x1B][..], &CELL, &self.area(), &channels, &[OPTIONS], &SELECTION, &ACCESS, &[0x2C]].concat())
            }
        }
    }

    /// The blocks of the SACCH: power and timing for the phone, then system information type 5
    /// and 6 in turn.
    pub(crate) fn slow_information(&self, count: u32) -> Block {
        let start = [5, 0, 3, 3];
        padded(&if count % 2 == 0 {
            [&start[..], &[0x49, RR, 0x1D], &[0; 16]].concat()
        } else {
            [&start[..], &[0x2D, RR, 0x1E], &CELL, &self.area(), &[OPTIONS, 0xFF]].concat()
        })
    }

    /// Location updating accept.
    pub(crate) fn registered(&self) -> Vec<u8> {
        [&[MM, 0x02][..], &self.area()].concat()
    }

    /// MM information with the full and the short name, and the time if that is known.
    pub(crate) fn names(&self, time: Option<(u64, i8)>) -> Vec<u8> {
        // UCS-2, because it needs no table of characters
        let name: Vec<u8> = self.name.encode_utf16().flat_map(u16::to_be_bytes).collect();
        let element = |kind| [&[kind, name.len() as u8 + 1, 0x90], &name[..]].concat();
        let time = time.map_or(vec![], |(utc, zone)| [vec![0x47], date(utc, zone).to_vec()].concat());
        [vec![MM, 0x32], element(0x43), element(0x45), time].concat()
    }
}

/// System information type 13: how this cell does packets.
fn packet_information() -> Block {
    // nothing has changed, no frequencies to hop, no broadcast channel for packets
    let fields = Writer::<20>::new().high(true).put(3, 0).put(4, 0).put(1, 0).put(1, 0);
    // the routing area, no other paging, access for everyone, no reports from the phone
    let fields = fields.put(8, ROUTING.into()).put(1, 0).put(3, 6).put(2, 0);
    // Calls and packets are paged apart; a phone waits 0.5 s for a flow and leaves the channel at once
    // after one, as only then it can ask for the next; it listens all the time. Short bursts, answers as blocks.
    let fields = fields.put(2, 1).put(3, 0).put(3, 3).put(3, 7).put(1, 0).put(1, 1);
    // the countdown starts one block before the end; no more options
    let fields = fields.put(4, 1).put(1, 0).put(1, 0);
    // the phone's power does not matter
    let fields = fields.put(4, 0).put(5, 0).put(5, 0).put(1, 0).put(4, 0);
    padded(&[&[0x01, RR, 0x00][..], &fields.octets].concat())
}

/// Release complete for a call: "facility rejected". Of 16 causes tried, the 2700 has the best
/// text for this one, "Check network services", and is done with the call at once.
pub(crate) fn no_call(protocol: u8) -> Vec<u8> {
    vec![protocol, 0x2A, 0x08, 2, 0xE0, 0x80 | 29]
}

/// Year, month, day, hour, minute, second and zone, each as two digits, the first one low.
pub(crate) fn date(utc: u64, zone: i8) -> [u8; 7] {
    let (days, seconds) = (utc / 86_400, utc % 86_400);
    // Days since 1 March of year 0, by eras of 400 years: Howard Hinnant, "chrono-compatible
    // low-level date algorithms".
    let days = days + 719_468;
    let day = days % 146_097;
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let date = day - (153 * month + 2) / 5 + 1;
    let (month, year) = if month < 10 { (month + 3, year) } else { (month - 9, year + 1) };
    let digits = |n: u64| ((n % 10) << 4 | n / 10 % 10) as u8;
    let sign = if zone < 0 { 0x08 } else { 0 };
    let mut octets = [year, month, date, seconds / 3600, seconds / 60 % 60, seconds % 60, zone.unsigned_abs().into()].map(digits);
    octets[6] |= sign;
    octets
}

/// Cell colours and frame number, as TS 44.018 9.1.30 writes them.
pub(crate) fn sync_burst(frame: u32) -> [u8; 4] {
    let (t1, t2, t3) = (frame / 1326, frame % 26, (frame % 51).saturating_sub(1) / 10);
    let word = u32::from(BSIC) << 19 | t1 << 8 | t2 << 3 | t3;
    // 25 bits; the last one is alone in its octet
    [(word >> 17) as u8, (word >> 9) as u8, (word >> 1) as u8, (word & 1) as u8]
}

/// Paging request type 1: this phone, any channel. `identity` begins with its length.
pub(crate) fn page(identity: &[u8]) -> Block {
    padded(&[&[(identity.len() as u8 + 3) << 2 | 1, RR, 0x21, 0], identity].concat())
}

/// How a phone knows its own access burst: the reference and the frame.
fn burst(reference: u8, frame: u32) -> [u8; 3] {
    let (t1, t2, t3) = (frame / 1326 % 32, frame % 26, frame % 51);
    let [high, low] = ((t1 << 11 | t3 << 5 | t2) as u16).to_be_bytes();
    [reference, high, low]
}

/// Immediate assignment to the first SDCCH.
pub(crate) fn assignment(reference: u8, frame: u32) -> Block {
    immediate(0, 0x20, burst(reference, frame), &[])
}

/// Assignment of a channel at full rate, in time slot 1: for speech, or for data at 9600 bits a second. Its
/// mode is the element 0x63, TS 44.018 10.5.2.6.
pub(crate) fn traffic_channel(data: bool) -> Vec<u8> {
    let [high, low] = place();
    vec![RR, 0x2E, 0x09, high, low, 5, 0x63, if data { 3 } else { 1 }]
}

/// Immediate assignment of a flow from the phone.
pub(crate) fn packet_assignment(reference: u8, frame: u32) -> Block {
    packet_channel(0x10, burst(reference, frame), &packet::rest_up())
}

/// Immediate assignment of the packet channel; `kind` is 0x10 from the phone, 0x30 to it.
pub(crate) fn packet_channel(kind: u8, burst: [u8; 3], rest: &[u8; 11]) -> Block {
    immediate(kind, 0x08 | packet::SLOT, burst, rest)
}

/// The training sequence and the frequency of a channel.
fn place() -> [u8; 2] {
    ((u16::from(BSIC) & 7) << 13 | ARFCN).to_be_bytes()
}

fn immediate(kind: u8, channel: u8, [reference, a, b]: [u8; 3], rest: &[u8]) -> Block {
    let [high, low] = place();
    padded(&[&[0x2D, RR, 0x3F, kind, channel, high, low, reference, a, b, 0, 0], rest].concat())
}
