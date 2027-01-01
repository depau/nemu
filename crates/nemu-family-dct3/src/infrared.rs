//! The infrared light of the 8210. Its firmware only tells the DSP what to say and hear; on the other
//! side of this file are the bytes that the light carries, at their speed, as any other device with
//! infrared has them. What goes over the rings \[H, NSM-3 5.31; docs/research/2027-01-01-8210.md\]:
//!
//! | | |
//! |---|---|
//! | 0x4C to the DSP | how to use the light: the service, 0 for frames as on the serial cable and 3 for IrDA; on and the speed, see [`speed`]; two bytes more |
//! | 0x05, 0x8E, 0x8D | frames as on the cable, which begin with 0x1C here, see `fbus.rs` |
//! | 0x4E to the DSP | a frame of IrDA: 0, how many bytes go before it, and the frame |
//! | 0x9B from the DSP | one that came |
//!
//! A frame of IrDA goes over the light as IrLAP wants it: 0xFF several times, 0xC0, the frame with its
//! check sum, 0xC1. In between, these two and 0x7D become 0x7D and the byte with bit 5 turned.

use std::collections::VecDeque;

use crate::fbus::{head, Fbus};
use crate::mad2::CLOCK;

const BEGIN: u8 = 0xC0;
const END: u8 = 0xC1;
const ESCAPE: u8 = 0x7D;
/// What a check sum with itself behind it comes to.
const WHOLE: u16 = 0xF0B8;
/// A frame that came.
pub(crate) const RECEIVED: u8 = 0x9B;
/// The longest frame with its check sum. The firmware has 138 bytes for one.
const LONGEST: usize = 140;
/// Bytes that may wait for the light, and frames for the firmware.
const SENDING: usize = 4096;
const WAITING: usize = 16;

/// How the firmware uses the light.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Service {
    #[default]
    Off,
    Cable,
    Irda,
}

/// Bits a second, from the second byte of 0x4C: 115200 is 0x22 and 9600 0x32, and from one speed to the
/// next it is 4. `None`: the light is off.
fn speed(code: u8) -> Option<u64> {
    [115_200, 57_600, 38_400, 19_200, 9600, 2400].get(usize::from(code >> 2 & 7)).copied().filter(|_| code & 0x22 == 0x22)
}

/// The check sum of IrLAP, before the bits are turned (CRC-16 of X.25).
fn sum(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0xFFFF, |sum, &byte| {
        (0..8).fold(sum ^ u16::from(byte), |sum, _| if sum & 1 == 0 { sum >> 1 } else { sum >> 1 ^ 0x8408 })
    })
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Infrared {
    service: Service,
    speed: u64,
    /// What it is to be when all bytes of IrDA are gone. The firmware changes the speed while its last frame is
    /// still on its way.
    next: Option<(Service, u64)>,
    /// The frames that are those of the cable.
    cable: Fbus,
    /// Bytes of IrDA for the light, each with the cycle at which it is over.
    sending: VecDeque<(u64, u8)>,
    /// The frame that comes in, after its beginning.
    coming: Option<Vec<u8>>,
    escaped: bool,
    /// Records for the firmware, with their cycle.
    came: VecDeque<(u64, Vec<u16>)>,
}

impl Infrared {
    pub(crate) fn new() -> Self {
        Infrared {
            service: Service::Off, speed: 0, next: None, cable: Fbus::light(),
            sending: VecDeque::new(), coming: None, escaped: false, came: VecDeque::new(),
        }
    }

    /// How fast the light is, if it is on.
    pub(crate) fn speed(&self) -> Option<u32> {
        (self.service != Service::Off).then_some(self.speed as u32)
    }

    /// The firmware sets the light up.
    pub(crate) fn set(&mut self, body: &[u8], now: u64) {
        let next = match *body {
            // At 9600 it only says that it is there, and if somebody answers it does not get further.
            [0, code, ..] if speed(code) == Some(115_200) => (Service::Cable, 115_200),
            [3, code, ..] => speed(code).map_or((Service::Off, 0), |speed| (Service::Irda, speed)),
            _ => (Service::Off, 0),
        };
        if self.sending.back().is_some_and(|last| last.0 > now) {
            self.next = Some(next);
        } else {
            self.becomes(next);
        }
    }

    /// What was on its way to the phone is lost.
    fn becomes(&mut self, (service, speed): (Service, u64)) {
        *self = Infrared { service, speed, ..Self::new() };
    }

    /// A frame as on the cable.
    pub(crate) fn transmit(&mut self, posted: &[u8], now: u64) {
        if self.service == Service::Cable {
            self.cable.transmit(posted, now);
        }
    }

    /// A frame of IrDA.
    pub(crate) fn transmit_irda(&mut self, posted: &[u8], now: u64) {
        let (Service::Irda, [_, before, frame @ ..]) = (self.service, posted) else { return };
        if self.sending.len() > SENDING {
            return;
        }
        let first = self.sending.back().map_or(now, |last| last.0.max(now));
        let inside = frame.iter().copied().chain((!sum(frame)).to_le_bytes()).flat_map(|byte| match byte {
            BEGIN | END | ESCAPE => [Some(ESCAPE), Some(byte ^ 0x20)],
            _ => [Some(byte), None],
        });
        let bytes = std::iter::repeat_n(0xFF, before.saturating_sub(1).into()).chain([BEGIN]).chain(inside.flatten()).chain([END]);
        let ticks = 10 * CLOCK / self.speed;
        self.sending.extend((1..).zip(bytes).map(|(n, byte)| (first + n * ticks, byte)));
    }

    /// The bytes that the light has carried by now, and how fast it was, if it was on.
    pub(crate) fn take(&mut self, now: u64) -> (Option<u32>, Vec<u8>) {
        let speed = self.speed();
        let mut bytes = self.cable.take(now);
        while let Some((_, byte)) = self.sending.pop_front_if(|b| b.0 <= now) {
            bytes.push(byte);
        }
        if let Some(next) = self.next.take_if(|_| self.sending.is_empty()) {
            self.becomes(next);
        }
        (speed, bytes)
    }

    /// Light from another device, at the same speed. `now` is the cycle at which the first byte came.
    pub(crate) fn feed(&mut self, bytes: &[u8], now: u64) {
        match self.service {
            Service::Off => {}
            Service::Cable => self.cable.feed(bytes, now),
            Service::Irda => (1..).zip(bytes).for_each(|(n, &byte)| self.byte(byte, now + n * (10 * CLOCK / self.speed))),
        }
    }

    fn byte(&mut self, byte: u8, at: u64) {
        match (byte, &mut self.coming) {
            (BEGIN, _) => (self.coming, self.escaped) = (Some(Vec::new()), false),
            (END, coming) => {
                let Some(frame) = coming.take().filter(|f| f.len() > 2 && sum(f) == WHOLE) else { return };
                let frame = &frame[..frame.len() - 2];
                if self.came.len() < WAITING {
                    let words = frame.chunks(2).map(|two| u16::from_be_bytes([two[0], two.get(1).copied().unwrap_or(0)]));
                    self.came.push_back((at, std::iter::once(head(frame.len(), RECEIVED)).chain(words).collect()));
                }
            }
            (ESCAPE, Some(_)) => self.escaped = true,
            (_, Some(frame)) if frame.len() < LONGEST => frame.push(if std::mem::take(&mut self.escaped) { byte ^ 0x20 } else { byte }),
            (_, coming) => *coming = None,
        }
    }

    /// The records of what has come by now, at most `room`.
    pub(crate) fn records(&mut self, now: u64, room: usize) -> Vec<Vec<u16>> {
        let mut came = self.cable.records(now, room);
        while came.len() < room {
            let Some((_, record)) = self.came.pop_front_if(|c| c.0 <= now) else { break };
            came.push(record);
        }
        came
    }

    /// When the next record is there.
    pub(crate) fn next(&self) -> Option<u64> {
        self.came.front().map(|c| c.0).into_iter().chain(self.cable.next()).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON_9600: [u8; 4] = [3, 0x32, 0, 0xFF];
    const ON_115200: [u8; 4] = [3, 0x22, 0, 0xFF];
    const SECOND: u64 = CLOCK;

    fn on(body: &[u8]) -> Infrared {
        let mut light = Infrared::new();
        light.set(body, 0);
        light
    }

    #[test]
    fn frames_go_over_the_light_and_damaged_ones_do_not_come() {
        // the usual example for CRC-16 of X.25
        assert_eq!(!sum(b"123456789"), 0x906E);
        // a phone looks for others
        let frame = [0xFF, 0x3F, 1, 0, 0, 0x19, 0xC5, 0xFF, 0xFF, 0xFF, 0xFF, 1, 0, 0];
        let mut a = on(&ON_9600);
        a.transmit_irda(&[&[0, 12], &frame[..]].concat(), 0);
        assert!(a.take(10 * CLOCK / 9600 - 1).1.is_empty());
        let (speed, bytes) = a.take(SECOND);
        assert_eq!((speed, &bytes[..12], bytes.len()), (Some(9600), &[&[0xFF; 11][..], &[BEGIN]].concat()[..], 29));
        for (damage, comes) in [(None, 1), (Some(20), 0)] {
            let (mut b, mut bytes) = (on(&ON_9600), bytes.clone());
            damage.map(|at: usize| bytes[at] ^= 1);
            b.feed(&bytes, 0);
            let records = b.records(SECOND, 10);
            assert_eq!(records.len(), comes);
            assert!(records.iter().all(|r| r[0] == 0x0E9B && r[1] == 0xFF3F));
        }
        // bytes with a meaning
        let (mut a, mut b) = (on(&ON_115200), on(&ON_115200));
        a.transmit_irda(&[0, 1, BEGIN, END, ESCAPE, 0x11], 0);
        b.feed(&a.take(SECOND).1, 0);
        assert_eq!(b.records(SECOND, 10), [[0x049B, 0xC0C1, 0x7D11]]);
    }

    #[test]
    fn the_last_frame_goes_out_before_the_speed_changes() {
        let mut light = on(&ON_9600);
        light.transmit_irda(&[0, 1, 1, 2, 3], 0);
        light.set(&ON_115200, 100);
        assert_eq!(light.speed(), Some(9600));
        let (speed, bytes) = light.take(SECOND);
        assert_eq!((speed, bytes.len(), light.speed()), (Some(9600), 7, Some(115_200)));
        light.set(&[0, 0, 0, 4], SECOND);
        assert_eq!(light.speed(), None);
    }

    #[test]
    fn survives_nonsense() {
        for body in [&ON_9600[..], &ON_115200, &[0, 0x22, 0, 0x0A], &[], &[3], &[3, 0x3E, 0, 0]] {
            let mut light = on(body);
            for byte in 0..=0xFF {
                light.feed(&[BEGIN, byte, byte, byte, ESCAPE, END, byte], 0);
                light.feed(&[byte; 300], 0);
                light.transmit_irda(&[byte; 7][..usize::from(byte % 8).min(7)], 0);
                light.transmit(&[byte; 9], 0);
            }
            assert!(light.came.len() <= WAITING && light.sending.len() <= SENDING + 1000);
        }
    }
}
