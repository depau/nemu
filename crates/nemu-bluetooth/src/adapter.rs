//! A real Bluetooth adapter in the place of the [`Controller`](crate::Controller): what may pass
//! between the phone's firmware and it. Like the controller it has no I/O and no threads; whoever
//! owns the USB device carries the packets.
//!
//! - **To the adapter** go only the standard commands that a phone needs, with the right length.
//!   Nothing that would change it for good: no command of a maker, no stored keys, no test mode.
//!   Sound is refused, because the phone expects it on wires of its own chip.
//! - **To the phone** go only events that a Bluetooth 2.0 phone knows, and only complete ones. What
//!   others send by radio ends up here, so every length is looked at.
//! - The link keys are in the phone's flash, like those of a real phone. The adapter keeps none.

use std::collections::VecDeque;

use super::*;

/// The event that tells of it.
const HARDWARE_ERROR: u8 = 0x10;
/// The adapter does not do what it is asked, or is gone.
const HARDWARE_FAILURE: u8 = 0x03;
const REFUSED: u8 = 0x0D;
const INVALID_PARAMETERS: u8 = 0x12;
const RESET: u16 = 0x0C03;
const SCAN_ENABLE: u16 = 0x0C1A;
/// Data that came before the news of its connection: the two take different ways through USB.
const EARLY: usize = 8;
/// Connections and names that may be asked for at once.
const PENDING: usize = 16;

/// How long the parameters of a command are, if it may go to the adapter.
fn length(opcode: u16, parameters: &[u8]) -> Option<usize> {
    Some(match opcode {
        // search, connections, names, pairing
        0x0401 => 5,
        0x0402 => 0,
        0x0405 => 13,
        0x0406 => 3,
        0x0408 | 0x040C | 0x040E | 0x041A => 6,
        0x0409 | 0x040A => 7,
        0x040B => 22,
        0x040D => 23,
        0x040F => 4,
        0x0411 | 0x041B | 0x041D => 2,
        0x0413 => 3,
        0x0419 => 10,
        // power saving, roles, policy
        0x0801 | 0x0805 => 6,
        0x0803 => 10,
        0x0804 | 0x0806 => 2,
        0x0807 => 20,
        0x080B => 7,
        0x080D => 4,
        // settings of the controller, all gone after a reset
        RESET | 0x0C14 | 0x0C17 | 0x0C19 | 0x0C23 | 0x0C25 | 0x0C39 => 0,
        0x0C01 => 8,
        0x0C05 => parameters.len().clamp(1, 8),
        0x0C13 => 248,
        0x0C16 | 0x0C18 => 2,
        SCAN_ENABLE | 0x0C20 | 0x0C22 | 0x0C31 | 0x0C43 | 0x0C45 | 0x0C47 | 0x0C49 => 1,
        0x0C1C | 0x0C1E | 0x0C28 | 0x0C37 => 4,
        0x0C24 => 3,
        0x0C33 => 7,
        0x0C35 => 1 + 4 * usize::from(*parameters.first()?),
        0x0C3A => 1 + 3 * usize::from(*parameters.first()?),
        0x0C3F => 10,
        // version, features, buffers, address
        0x1001 | 0x1003 | 0x1005 | 0x1009 => 0,
        _ => return None,
    })
}

/// Is this an event that the phone knows, and as long as it must be?
fn fits(code: u8, p: &[u8]) -> bool {
    let each = |size: usize| p.first().is_some_and(|&n| n != 0 && p.len() == 1 + size * usize::from(n));
    match code {
        INQUIRY_COMPLETE | HARDWARE_ERROR | 0x1A => p.len() == 1,
        INQUIRY_RESULT | INQUIRY_RESULT_WITH_RSSI => each(14),
        CONNECTION_COMPLETE | REMOTE_FEATURES => p.len() == 11,
        CONNECTION_REQUEST => p.len() == 10,
        DISCONNECTION_COMPLETE | ENCRYPTION_CHANGE => p.len() == 4,
        AUTHENTICATION_COMPLETE | 0x1B => p.len() == 3,
        NAME_COMPLETE => p.len() == 255,
        REMOTE_VERSION | 0x12 => p.len() == 8,
        COMMAND_COMPLETE => p.len() >= 3,
        COMMAND_STATUS => p.len() == 4,
        COMPLETED_PACKETS => each(4),
        // mode change, PIN and key requests
        0x14 | PIN_REQUEST | LINK_KEY_REQUEST => p.len() == 6,
        LINK_KEY => p.len() == 23,
        // clock offset, packet types, page scan
        0x1C | PACKET_TYPE_CHANGED => p.len() == 5,
        0x20 => p.len() == 7,
        _ => false,
    }
}

struct Command {
    opcode: u16,
    /// Of this program, so the phone does not hear of the answer.
    own: bool,
    /// As USB carries it: without the type in front.
    packet: Vec<u8>,
}

/// See the module's description.
#[derive(Default)]
pub struct Adapter {
    /// For tests: the only other device that this phone may meet.
    only: Option<Address>,
    /// The longest data that the adapter takes.
    largest: usize,
    /// For the phone, with the time from which on it may have it.
    queue: VecDeque<(Time, Vec<u8>)>,
    /// They go one by one: the next one when the last one is answered.
    commands: VecDeque<Command>,
    /// Whose answer is missing.
    sent: Option<(u16, bool)>,
    /// These go at any time, and have no answer.
    taken: VecDeque<Vec<u8>>,
    data: VecDeque<Vec<u8>>,
    links: Vec<(u16, Address)>,
    early: VecDeque<Vec<u8>>,
    /// The phone waits for this event about this device.
    pending: Vec<(u8, Address)>,
    scan_enable: u8,
    searching: bool,
    /// The phone stands still.
    resting: bool,
    /// Nemu's own controller, with nobody in range, when the adapter is gone: the phone's firmware
    /// does not expect that of its chip.
    alone: Option<Controller>,
    /// The phone's Bluetooth was on when the adapter went.
    was_on: bool,
}

impl Adapter {
    /// `largest` is the size of its buffers for data. With `only`, the phone hears of no other device
    /// than that one, and calls no other.
    pub fn new(largest: u16, only: Option<Address>) -> Self {
        Adapter { largest: largest.into(), only, ..Default::default() }
    }

    fn event(&mut self, at: Time, code: u8, parameters: &[u8]) {
        self.queue.push_back((at, [&[4, code, parameters.len() as u8], parameters].concat()));
    }

    fn own(&mut self, opcode: u16, parameters: &[u8]) {
        self.push(opcode, true, parameters);
    }

    fn push(&mut self, opcode: u16, own: bool, parameters: &[u8]) {
        let [lo, hi] = opcode.to_le_bytes();
        let packet = [&[lo, hi, parameters.len() as u8], parameters].concat();
        if opcode == 0x0C35 {
            self.taken.push_back(packet);
        } else {
            self.commands.push_back(Command { opcode, own, packet });
        }
    }

    /// The phone's chip lost its power or was reset, so the adapter begins again, too.
    pub fn power_off(&mut self) {
        self.forget();
        match &mut self.alone {
            Some(alone) => alone.power_off(),
            None => self.own(RESET, &[]),
        }
    }

    fn forget(&mut self) {
        let Adapter { only, largest, resting, .. } = *self;
        *self = Adapter { only, largest, resting, alone: self.alone.take(), ..Default::default() };
    }

    /// A packet from the phone, as for [`Controller::from_phone`](crate::Controller::from_phone).
    pub fn from_phone(&mut self, now: Time, packet: &[u8]) {
        if let Some(alone) = &mut self.alone {
            return alone.from_phone(now, packet);
        }
        match *packet {
            [1, lo, hi, len, ref rest @ ..] => {
                let opcode = u16::from_le_bytes([lo, hi]);
                let parameters = rest.get(..len.into()).unwrap_or_default();
                self.command(now + ANSWER, opcode, parameters);
            }
            [2, lo, hi, len_lo, len_hi, ref rest @ ..] => {
                let len = usize::from(u16::from_le_bytes([len_lo, len_hi]));
                let Some(bytes) = rest.get(..len).filter(|b| b.len() <= self.largest) else { return };
                if self.link(lo, hi).is_none() || self.data.len() > WAITING {
                    return;
                }
                // Adapters before Bluetooth 2.1 know only this value for the first part.
                let hi = if hi >> 4 & 3 == 0 { hi | BEGINS << 4 } else { hi };
                self.data.push_back([&[lo, hi, len_lo, len_hi], bytes].concat());
            }
            _ => {}
        }
    }

    fn link(&self, lo: u8, hi: u8) -> Option<Address> {
        let handle = u16::from_le_bytes([lo, hi & 0x0F]);
        self.links.iter().find(|l| l.0 == handle).map(|l| l.1)
    }

    fn command(&mut self, at: Time, opcode: u16, p: &[u8]) {
        let [lo, hi] = opcode.to_le_bytes();
        let peer = p.first_chunk::<6>().copied();
        let stranger = |a: Address| self.only.is_some_and(|only| only != a);
        let refused = match opcode {
            // Keys that are stored in the adapter: it has none.
            0x0C12 => return self.event(at, COMMAND_COMPLETE, &[1, lo, hi, 0, 0, 0]),
            0x0405 | 0x0419 if peer.is_some_and(stranger) => DISALLOWED,
            _ => match length(opcode, p) {
                Some(len) if len == p.len() => 0,
                Some(_) => INVALID_PARAMETERS,
                None => UNKNOWN_COMMAND,
            },
        };
        if refused != 0 || self.commands.len() > WAITING {
            return self.event(at, COMMAND_STATUS, &[refused.max(1), 1, lo, hi]);
        }
        match (opcode, peer) {
            (RESET, _) => self.forget(),
            (SCAN_ENABLE, _) => self.scan_enable = p[0],
            (0x0401, _) => self.searching = true,
            (0x0405 | 0x0409 | 0x040A, Some(peer)) => self.expect(CONNECTION_COMPLETE, peer),
            (0x0419, Some(peer)) => self.expect(NAME_COMPLETE, peer),
            _ => {}
        }
        self.push(opcode, false, p);
    }

    fn expect(&mut self, event: u8, peer: Address) {
        if !self.pending.contains(&(event, peer)) && self.pending.len() < PENDING {
            self.pending.push((event, peer));
        }
    }

    /// The next packet for the phone, if there is one.
    pub fn to_phone(&mut self, now: Time) -> Option<Vec<u8>> {
        let first = self.queue.pop_front_if(|q| q.0 <= now).map(|q| q.1);
        first.or_else(|| self.alone.as_mut()?.to_phone(now))
    }

    /// The next command for the adapter, if it can take one.
    pub fn next_command(&mut self) -> Option<Vec<u8>> {
        if self.sent.is_none() {
            if let Some(command) = self.commands.pop_front() {
                self.sent = Some((command.opcode, command.own));
                return Some(command.packet);
            }
        }
        self.taken.pop_front()
    }

    /// The next data for the adapter. The phone knows how many it has room for.
    pub fn next_data(&mut self) -> Option<Vec<u8>> {
        self.data.pop_front()
    }

    /// Does it have to answer a command?
    pub fn must_answer(&self) -> bool {
        self.sent.is_some()
    }

    /// The phone has not taken what there is, so read nothing more from the adapter.
    pub fn is_full(&self) -> bool {
        self.queue.len() > WAITING
    }

    /// A complete event of the adapter.
    pub fn from_event(&mut self, event: &[u8]) {
        let [code, len, ref p @ ..] = *event else { return };
        if self.alone.is_some() || p.len() != usize::from(len) || !fits(code, p) {
            return;
        }
        let answers = match (code, p) {
            (COMMAND_COMPLETE, &[_, lo, hi, ..]) | (COMMAND_STATUS, &[_, _, lo, hi]) => Some(u16::from_le_bytes([lo, hi])),
            _ => None,
        };
        if let Some(opcode) = answers {
            // Others are from before a reset, or only say that the adapter is ready.
            if let Some((_, own)) = self.sent.take_if(|s| s.0 == opcode) {
                if !own {
                    self.answered(code, opcode, p);
                }
            }
            return;
        }
        if self.sent.is_some_and(|s| s.0 == RESET) || self.commands.iter().any(|c| c.opcode == RESET) {
            return; // from before it
        }
        let stranger = |a: &[u8]| self.only.is_some_and(|only| only != a);
        match (code, p) {
            (INQUIRY_COMPLETE, _) => self.searching = false,
            (INQUIRY_RESULT | INQUIRY_RESULT_WITH_RSSI, p) if self.only.is_some() && (p[0] != 1 || stranger(&p[1..7])) => return,
            (CONNECTION_REQUEST, &[a, b, c, d, e, f, .., kind]) => {
                let peer = [a, b, c, d, e, f];
                // Sound has a command of its own for this, except in its oldest form.
                let refuse = if kind == 2 { 0x042A } else { 0x040A };
                if kind != 1 || stranger(&peer) || self.pending.len() >= PENDING {
                    return self.own(refuse, &[&peer[..], &[REFUSED]].concat());
                }
                self.expect(CONNECTION_COMPLETE, peer);
            }
            (CONNECTION_COMPLETE, &[status, lo, hi, a, b, c, d, e, f, ..]) => {
                let peer = [a, b, c, d, e, f];
                let Some(i) = self.pending.iter().position(|p| *p == (code, peer)) else { return };
                self.pending.swap_remove(i);
                self.event(0, code, p);
                if status == 0 && self.links.len() < LINKS {
                    let handle = [lo, hi & 0x0F];
                    self.links.push((u16::from_le_bytes(handle), peer));
                    let (now, later) = std::mem::take(&mut self.early).into_iter().partition(|d| [d[1], d[2] & 0x0F] == handle);
                    self.early = later;
                    let now: VecDeque<Vec<u8>> = now;
                    self.queue.extend(now.into_iter().map(|d| (0, d)));
                }
                return;
            }
            (DISCONNECTION_COMPLETE, &[0, lo, hi, _]) => {
                let handle = u16::from_le_bytes([lo, hi & 0x0F]);
                self.links.retain(|l| l.0 != handle);
                // what the phone has not taken from this link no longer has a place to go
                let its = |lo: u8, hi: u8| u16::from_le_bytes([lo, hi & 0x0F]) == handle;
                self.queue.retain(|(_, q)| !(q[0] == 2 && its(q[1], q[2])));
                self.data.retain(|d| !its(d[0], d[1]));
            }
            (NAME_COMPLETE, &[_, a, b, c, d, e, f, ..]) => self.pending.retain(|p| *p != (code, [a, b, c, d, e, f])),
            _ => {}
        }
        self.event(0, code, p);
    }

    /// The answer to a command of the phone.
    fn answered(&mut self, code: u8, opcode: u16, p: &[u8]) {
        let mut p = p.to_vec();
        // One more may follow, whatever the adapter has room for.
        p[if code == COMMAND_STATUS { 1 } else { 0 }] = 1;
        if code == COMMAND_STATUS && p[0] != 0 {
            match opcode {
                0x0401 => self.searching = false,
                0x0405 | 0x0419 => {
                    let event = if opcode == 0x0405 { CONNECTION_COMPLETE } else { NAME_COMPLETE };
                    self.pending.retain(|w| w.0 != event);
                }
                _ => {}
            }
        }
        // buffers: status, size of data and sound, number of each
        if let (0x1005, [_, _, _, 0, _, _, _, lo, hi, ..]) = (opcode, &mut p[..]) {
            [*lo, *hi] = u16::from_le_bytes([*lo, *hi]).min(ACL_PACKETS).to_le_bytes();
        }
        if (opcode, p.get(3)) == (0x0402, Some(&0)) {
            self.searching = false;
        }
        self.event(0, code, &p);
    }

    /// Complete data from the adapter.
    pub fn from_data(&mut self, data: &[u8]) {
        let [lo, hi, len_lo, len_hi, ref bytes @ ..] = *data else { return };
        let len = usize::from(u16::from_le_bytes([len_lo, len_hi]));
        if self.alone.is_some() || bytes.len() != len || len > ACL_SIZE.into() {
            return;
        }
        let packet = [&[2], data].concat();
        if self.link(lo, hi).is_some() {
            self.queue.push_back((0, packet));
        } else if self.early.len() < EARLY {
            self.early.push_back(packet);
        }
    }

    /// The phone stands still, so nobody may find or call it: it would not answer. Its links stay.
    pub fn rest(&mut self, resting: bool) {
        if std::mem::replace(&mut self.resting, resting) != resting && self.scan_enable != 0 && self.alone.is_none() {
            self.own(SCAN_ENABLE, &[if resting { 0 } else { self.scan_enable }]);
        }
    }

    /// End all links. The other phones hear that this one is switched off.
    pub fn hang_up(&mut self) {
        for (handle, _) in self.links.clone() {
            let [lo, hi] = handle.to_le_bytes();
            self.own(0x0406, &[lo, hi, PEER_POWER_OFF]);
        }
    }

    /// Take the place of one that was gone. If the phone's Bluetooth is on, its firmware is told of a
    /// fault of its chip: it resets the adapter and tells it all settings once more.
    pub fn replace(&mut self, before: &Adapter) {
        if before.was_on || before.alone.as_ref().is_some_and(Controller::is_on) {
            self.event(0, HARDWARE_ERROR, &[0]);
        }
    }

    /// The adapter is gone or no longer answers. The phone's links break, and it finds nobody.
    pub fn fail(&mut self) {
        self.was_on = self.is_on();
        self.alone = Some(Controller::default());
        let before = std::mem::take(&mut self.queue);
        // what it has not taken yet is out of date, but it needs each answer
        self.queue.extend(before.into_iter().filter(|(_, p)| matches!(p[..], [4, COMMAND_COMPLETE | COMMAND_STATUS, ..])));
        let sent = self.sent.take().into_iter().chain(self.commands.drain(..).map(|c| (c.opcode, c.own)));
        for (opcode, _) in sent.filter(|s| !s.1).collect::<Vec<_>>() {
            let [lo, hi] = opcode.to_le_bytes();
            self.event(0, COMMAND_STATUS, &[HARDWARE_FAILURE, 1, lo, hi]);
        }
        if std::mem::take(&mut self.searching) {
            self.event(0, INQUIRY_COMPLETE, &[HARDWARE_FAILURE]);
        }
        for (event, peer) in std::mem::take(&mut self.pending) {
            match event {
                NAME_COMPLETE => self.event(0, event, &[&[HARDWARE_FAILURE], &peer[..], &[0; 248]].concat()),
                _ => self.event(0, event, &[&[HARDWARE_FAILURE, 0, 0], &peer[..], &[1, 0]].concat()),
            }
        }
        for (handle, _) in std::mem::take(&mut self.links) {
            let [lo, hi] = handle.to_le_bytes();
            self.event(0, DISCONNECTION_COMPLETE, &[0, lo, hi, LINK_LOST]);
        }
        self.taken.clear();
        self.data.clear();
        self.early.clear();
        self.scan_enable = 0;
    }

    /// Is Bluetooth switched on, and does the adapter work?
    pub fn is_on(&self) -> bool {
        self.scan_enable != 0 || self.searching || !self.links.is_empty() || !self.pending.is_empty()
    }

    /// The handles of its links.
    pub fn links(&self) -> impl Iterator<Item = u16> + '_ {
        self.links.iter().map(|l| l.0)
    }
}

/// Puts packets together that come in parts, as USB delivers them.
pub struct Parts {
    /// Bytes in front that tell the length: 2 for events, 4 for data.
    header: usize,
    bytes: Vec<u8>,
}

impl Parts {
    pub fn events() -> Self {
        Parts { header: 2, bytes: Vec::new() }
    }

    pub fn data() -> Self {
        Parts { header: 4, bytes: Vec::new() }
    }

    /// Add a part, and take the complete packets out.
    pub fn add(&mut self, part: &[u8], mut each: impl FnMut(&[u8])) {
        self.bytes.extend_from_slice(part);
        let mut begin = 0;
        while let Some(len) = self.length(begin).filter(|len| self.bytes.len() - begin >= *len) {
            each(&self.bytes[begin..begin + len]);
            begin += len;
        }
        self.bytes.drain(..begin);
    }

    /// Of the packet that begins there, as soon as that is known. At most 64 KB.
    fn length(&self, begin: usize) -> Option<usize> {
        let header = self.bytes[begin..].get(..self.header)?;
        Some(self.header + match *header {
            [_, len] => usize::from(len),
            [_, _, lo, hi] => u16::from_le_bytes([lo, hi]).into(),
            _ => 0,
        })
    }
}

#[cfg(test)]
mod tests;
