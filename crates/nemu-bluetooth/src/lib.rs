//! A Bluetooth controller without a radio. It speaks standard HCI with the phone's firmware,
//! which brings everything above that. What a chip has besides, such as its transport and its
//! maker's commands, belongs to the model of that chip.
//!
//! No sockets, no threads and no clock: every call gets the guest's time in microseconds, so
//! the same calls give the same packets.
//!
//! Layouts and numbers are from the Bluetooth Core Specification, volume "Host Controller
//! Interface". The commands are those that the Nokia 2700 classic uses
//! (docs/research/2026-12-27-rm561-bluetooth.md, 4.1).

use std::collections::BTreeMap;

/// A device address, last byte first, as HCI writes it.
pub type Address = [u8; 6];
/// Microseconds of the guest's time.
pub type Time = u64;

/// From a command to its answer. The Nokia 2700 classic does not expect it at once.
const ANSWER: Time = 1000;
/// Unit of the lengths that HCI gives in "slots".
const SLOT: Time = 625;
/// Unit of the length of a search.
const INQUIRY_UNIT: Time = 1_280_000;
/// ACL packets the controller has room for, and their size. More packets are of no use: they
/// do not wait for a radio.
const ACL_PACKETS: u16 = 10;
const ACL_SIZE: u16 = 1021;

// status codes
const UNKNOWN_COMMAND: u8 = 0x01;
const NO_CONNECTION: u8 = 0x02;
const PAGE_TIMEOUT: u8 = 0x04;
const DISALLOWED: u8 = 0x0C;

// events
const INQUIRY_COMPLETE: u8 = 0x01;
const CONNECTION_COMPLETE: u8 = 0x03;
const NAME_COMPLETE: u8 = 0x07;
const COMMAND_COMPLETE: u8 = 0x0E;
const COMMAND_STATUS: u8 = 0x0F;

/// What the firmware has set. The defaults are those of the specification after a reset.
#[derive(Debug, Clone)]
struct Settings {
    name: [u8; 248],
    class: [u8; 3],
    /// Bit 0: can be found. Bit 1: can be called.
    scan_enable: u8,
    /// The access codes under which it can be found.
    access_codes: Vec<[u8; 3]>,
    page_timeout: Time,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            name: [0; 248],
            class: [0; 3],
            scan_enable: 0,
            access_codes: vec![[0x33, 0x8B, 0x9E]],
            page_timeout: 0x2000 * SLOT,
        }
    }
}

/// See the module's description. A new one is a chip that has just got power.
#[derive(Debug, Default)]
pub struct Controller {
    address: Address,
    settings: Settings,
    /// Packets for the phone: when each is due, and a number that keeps their order.
    queue: BTreeMap<(Time, u64), Vec<u8>>,
    queued: u64,
    /// When the search ends.
    inquiry: Option<Time>,
}

impl Controller {
    /// The chip's own address, from now on.
    pub fn set_address(&mut self, address: Address) {
        self.address = address;
    }

    /// The chip lost its power or was reset: everything but the address is gone.
    pub fn power_off(&mut self) {
        *self = Controller { address: self.address, ..Default::default() };
    }

    /// A command from the phone: type 1, opcode, length and parameters. Bytes behind that are
    /// ignored, and so are other packets.
    pub fn from_phone(&mut self, now: Time, packet: &[u8]) {
        if let [1, lo, hi, len, ref parameters @ ..] = *packet {
            let parameters = &parameters[..parameters.len().min(len.into())];
            self.command(now, u16::from_le_bytes([lo, hi]), parameters);
        }
    }

    /// The next packet for the phone, if one is due.
    pub fn to_phone(&mut self, now: Time) -> Option<Vec<u8>> {
        if let Some(end) = self.inquiry.filter(|&end| end <= now) {
            self.inquiry = None;
            self.event(end, INQUIRY_COMPLETE, &[0]);
        }
        let first = self.queue.first_entry()?;
        (first.key().0 <= now).then(|| first.remove())
    }

    fn event(&mut self, at: Time, code: u8, parameters: &[u8]) {
        self.queued += 1;
        let packet = [&[4, code, parameters.len() as u8], parameters].concat();
        self.queue.insert((at, self.queued), packet);
    }

    fn command(&mut self, now: Time, opcode: u16, parameters: &[u8]) {
        let at = now + ANSWER;
        let [lo, hi] = opcode.to_le_bytes();
        // a command that takes longer is only confirmed
        let started = |c: &mut Self, status| c.event(at, COMMAND_STATUS, &[status, 1, lo, hi]);
        let settings = &mut self.settings;
        let answer: Vec<u8> = match (opcode, parameters) {
            // inquiry: access code, length, number of answers wanted
            (0x0401, &[_, _, _, length, _]) => {
                let status = if self.inquiry.is_some() { DISALLOWED } else { 0 };
                started(self, status);
                if status == 0 {
                    self.inquiry = Some(at + Time::from(length) * INQUIRY_UNIT);
                }
                return;
            }
            (0x0402, _) => vec![if self.inquiry.take().is_some() { 0 } else { DISALLOWED }],
            // create connection
            (0x0405, &[a, b, c, d, e, f, ..]) => {
                let end = at + settings.page_timeout;
                started(self, 0);
                self.event(end, CONNECTION_COMPLETE, &[PAGE_TIMEOUT, 0, 0, a, b, c, d, e, f, 1, 0]);
                return;
            }
            // accept, reject, packet types, authentication, encryption, features, version
            (0x0406 | 0x0409 | 0x040A | 0x040F | 0x0411 | 0x0413 | 0x041B | 0x041D, _) => {
                return started(self, NO_CONNECTION);
            }
            // name of another device
            (0x0419, &[a, b, c, d, e, f, ..]) => {
                let end = at + settings.page_timeout;
                started(self, 0);
                self.event(end, NAME_COMPLETE, &[&[PAGE_TIMEOUT, a, b, c, d, e, f][..], &[0; 248]].concat());
                return;
            }
            // Reset. The phone does it when it switches Bluetooth on.
            (0x0C03, _) => {
                self.power_off();
                vec![0]
            }
            (0x0C13, name) => {
                settings.name = [0; 248];
                let len = name.len().min(248);
                settings.name[..len].copy_from_slice(&name[..len]);
                vec![0]
            }
            (0x0C14, _) => [&[0], &settings.name[..]].concat(),
            (0x0C17, _) => [&[0], &((settings.page_timeout / SLOT) as u16).to_le_bytes()[..]].concat(),
            (0x0C18, &[lo, hi]) => {
                settings.page_timeout = Time::from(u16::from_le_bytes([lo, hi])) * SLOT;
                vec![0]
            }
            (0x0C19, _) => vec![0, settings.scan_enable],
            (0x0C1A, &[enable]) => {
                settings.scan_enable = enable;
                vec![0]
            }
            (0x0C23, _) => [&[0], &settings.class[..]].concat(),
            (0x0C24, &[a, b, c]) => {
                settings.class = [a, b, c];
                vec![0]
            }
            // voice setting: 16 bits linear, CVSD on air
            (0x0C25, _) => vec![0, 0x60, 0],
            (0x0C39, _) => [&[0, settings.access_codes.len() as u8], settings.access_codes.as_flattened()].concat(),
            (0x0C3A, &[_, ref codes @ ..]) => {
                settings.access_codes = codes.as_chunks().0.to_vec();
                vec![0]
            }
            // The phone took packets: no answer, by the specification.
            (0x0C35, _) => return,
            // no link keys are kept here
            (0x0C12, _) => vec![0, 0, 0],
            // About one connection: link policy, flush and supervision timeout.
            (0x080D | 0x0C28 | 0x0C37, &[lo, hi, ..]) => vec![NO_CONNECTION, lo, hi],
            // Accepted, and without a meaning where there is no radio: event mask and filter,
            // stored link keys, timeouts, scan timing, authentication and encryption for
            // everyone, the phone's buffers, scan types, form of the search results, channels.
            (
                0x0C01 | 0x0C05 | 0x0C16 | 0x0C1C | 0x0C1E | 0x0C20 | 0x0C22 | 0x0C26 | 0x0C31 | 0x0C33 | 0x0C3F
                | 0x0C43 | 0x0C45 | 0x0C47 | 0x0C49,
                _,
            ) => vec![0],
            // Version 2.0 + EDR, the last before Secure Simple Pairing, by Broadcom.
            (0x1001, _) => vec![0, 3, 0, 0, 3, 15, 0, 0, 0],
            (0x1003, _) => [&[0], &FEATURES[..]].concat(),
            (0x1005, _) => {
                let [a, b] = ACL_SIZE.to_le_bytes();
                let [c, d] = ACL_PACKETS.to_le_bytes();
                // Sound does not go through here, but no buffers at all would be odd.
                vec![0, a, b, 64, c, d, 1, 0]
            }
            (0x1009, _) => [&[0], &self.address[..]].concat(),
            _ => return started(self, UNKNOWN_COMMAND),
        };
        // one more command may follow
        self.event(at, COMMAND_COMPLETE, &[&[1, lo, hi][..], &answer].concat());
    }
}

/// Long packets, encryption, slot offset, timing accuracy, role switch, signal strength, power
/// control, and signal strength in search results. No sound and no power saving.
const FEATURES: [u8; 8] = [0x3F, 0x02, 0x04, 0x40, 0, 0, 0, 0];

#[cfg(test)]
mod tests;
