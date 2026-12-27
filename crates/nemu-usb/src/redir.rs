//! usbredir server, for QEMU's `usb-redir` device and what builds on it. All numbers are
//! little-endian.

use crate::remote::{Closed, Session, MAX_TRANSFER, MAX_WAITING};
use crate::{Finished, Link, Port, Status, Transfer};

/// The port in the texts that the user copies; usbredir has none of its own.
pub const TCP_PORT: u16 = 4000;

// messages
const HELLO: u32 = 0;
const CONNECT: u32 = 1;
const DISCONNECT: u32 = 2;
const RESET: u32 = 3;
const INTERFACES: u32 = 4;
const ENDPOINTS: u32 = 5;
const SET_CONFIGURATION: u32 = 6;
const GET_CONFIGURATION: u32 = 7;
const CONFIGURATION: u32 = 8;
const SET_ALTERNATIVE: u32 = 9;
const GET_ALTERNATIVE: u32 = 10;
const ALTERNATIVE: u32 = 11;
const START_INTERRUPTS: u32 = 15;
const STOP_INTERRUPTS: u32 = 16;
const INTERRUPTS: u32 = 17;
const CANCEL: u32 = 21;
const CONTROL_DATA: u32 = 100;
const BULK_DATA: u32 = 101;
const INTERRUPT_DATA: u32 = 103;

// abilities, by bit
/// Endpoints come with the size of their packets. XHCI controllers need it.
const PACKET_SIZES: u32 = 1 << 4;
/// Ids have 64 bits.
const LONG_IDS: u32 = 1 << 5;
/// Bulk data has a 32-bit length.
const LONG_BULK: u32 = 1 << 6;

// status
const OK: u8 = 0;
const CANCELLED: u8 = 1;
const INVALID: u8 = 2;
const STALLED: u8 = 4;
const BABBLE: u8 = 6;

const NAME: &[u8] = b"Nemu";
const FULL_SPEED: u8 = 1;
/// The server's own transfers that wait for interrupts have this and the endpoint as id.
const STANDING: u64 = 1 << 40;

pub(crate) struct Server {
    /// The abilities of both sides. None before the other side's hello.
    abilities: Option<u32>,
    connected: bool,
    configuration: u8,
    alternatives: [u8; 32],
    /// What was asked for each waiting transfer: its message, by our id.
    asked: Vec<(u64, u64, u32, Vec<u8>)>,
    next: u64,
    interrupts: u64,
}

fn status(s: Status) -> u8 {
    match s {
        Status::Done => OK,
        Status::Stalled => STALLED,
        Status::Overflow => BABBLE,
    }
}

impl Server {
    pub fn new(output: &mut Vec<u8>) -> Self {
        let mut hello = NAME.to_vec();
        hello.resize(64, 0);
        hello.extend((PACKET_SIZES | LONG_IDS | LONG_BULK).to_le_bytes());
        for v in [HELLO, hello.len() as u32, 0] {
            output.extend(v.to_le_bytes());
        }
        output.extend(hello);
        Server { abilities: None, connected: false, configuration: 0, alternatives: [0; 32], asked: Vec::new(), next: 0, interrupts: 0 }
    }

    fn can(&self, ability: u32) -> bool {
        self.abilities.is_some_and(|a| a & ability != 0)
    }

    fn send(&self, kind: u32, id: u64, parts: &[&[u8]], output: &mut Vec<u8>) {
        output.extend(kind.to_le_bytes());
        output.extend((parts.iter().map(|p| p.len()).sum::<usize>() as u32).to_le_bytes());
        output.extend(&id.to_le_bytes()[..if self.can(LONG_IDS) { 8 } else { 4 }]);
        parts.iter().for_each(|p| output.extend(*p));
    }

    /// Say which interfaces and endpoints there are.
    ///
    /// Endpoints of all alternatives are in the list, since no two interfaces share one.
    fn describe(&self, port: &Port, output: &mut Vec<u8>) {
        let mut interfaces = Vec::new();
        // kind, interval, interface; then the packet size; first endpoints that receive
        let mut endpoints = [[0xFF; 32], [0; 32], [0; 32]];
        let mut sizes = [0u16; 32];
        (endpoints[0][0], endpoints[0][16]) = (0, 0);
        (sizes[0], sizes[16]) = (64, 64);
        let mut current = 0;
        for (kind, d) in port.parts() {
            match (kind, d) {
                (4, &[number, alternative, _, class, subclass, protocol, ..]) => {
                    current = number;
                    if alternative == 0 && interfaces.len() < 32 {
                        interfaces.push([number, class, subclass, protocol]);
                    }
                }
                (5, &[address, attributes, low, high, interval, ..]) => {
                    let i = usize::from(address >> 3 & 0x10 | address & 0xF);
                    for (list, v) in endpoints.iter_mut().zip([attributes & 3, interval, current]) {
                        list[i] = v;
                    }
                    sizes[i] = u16::from_le_bytes([low, high]);
                }
                _ => {}
            }
        }
        let column = |k: usize| std::array::from_fn::<u8, 32, _>(|i| interfaces.get(i).map_or(0, |f| f[k]));
        let count = (interfaces.len() as u32).to_le_bytes();
        self.send(INTERFACES, 0, &[&count, &column(0), &column(1), &column(2), &column(3)], output);
        let sizes: Vec<u8> = sizes.iter().flat_map(|s| s.to_le_bytes()).collect();
        let sizes = if self.can(PACKET_SIZES) { &sizes[..] } else { &[] };
        self.send(ENDPOINTS, 0, &[&endpoints[0], &endpoints[1], &endpoints[2], sizes], output);
    }

    fn forget(&mut self) {
        self.asked.clear();
        (self.configuration, self.alternatives) = (0, [0; 32]);
    }

    fn submit(&mut self, id: u64, kind: u32, head: &[u8], transfer: Transfer, port: &mut Port) {
        self.asked.push((self.next, id, kind, head.to_vec()));
        port.submit(Transfer { id: self.next, ..transfer });
        self.next = (self.next + 1) % STANDING;
    }

    fn wait_for_interrupt(endpoint: u8, port: &mut Port) {
        let length = port.parts().find(|(k, d)| *k == 5 && d.len() >= 4 && d[0] == endpoint);
        let length = length.map_or(64, |(_, d)| usize::from(u16::from_le_bytes([d[2], d[3]]) & 0x7FF));
        port.submit(Transfer { id: STANDING | u64::from(endpoint), endpoint, length, ..Default::default() });
    }

    fn message(&mut self, kind: u32, id: u64, m: &[u8], port: &mut Port, output: &mut Vec<u8>) -> Result<(), Closed> {
        let control = |request| Transfer { request, ..Default::default() };
        match (kind, m) {
            (HELLO, _) if m.len() >= 64 => {
                let theirs = m.get(64..68).map_or(0, |b| u32::from_le_bytes(b.try_into().expect("4 bytes")));
                self.abilities = Some(theirs & (PACKET_SIZES | LONG_IDS | LONG_BULK));
            }
            _ if !self.connected => {} // for a phone that has just gone
            (RESET, _) => {
                self.forget();
                port.reset();
            }
            (SET_CONFIGURATION, &[value, ..]) => self.submit(id, kind, m, control([0, 9, value, 0, 0, 0, 0, 0]), port),
            (GET_CONFIGURATION, _) => self.send(CONFIGURATION, id, &[&[OK, self.configuration]], output),
            (SET_ALTERNATIVE, &[interface, value, ..]) => {
                self.submit(id, kind, m, control([1, 11, value, 0, interface, 0, 0, 0]), port);
            }
            (GET_ALTERNATIVE, &[interface, ..]) => {
                let value = self.alternatives.get(usize::from(interface)).copied().unwrap_or(0);
                self.send(ALTERNATIVE, id, &[&[OK, interface, value]], output);
            }
            (START_INTERRUPTS, &[endpoint, ..]) if endpoint & 0x80 != 0 => {
                port.cancel(STANDING | u64::from(endpoint));
                Self::wait_for_interrupt(endpoint, port);
                self.send(INTERRUPTS, id, &[&[OK, endpoint]], output);
            }
            (STOP_INTERRUPTS, &[endpoint, ..]) => {
                port.cancel(STANDING | u64::from(endpoint));
                self.send(INTERRUPTS, id, &[&[OK, endpoint]], output);
            }
            (CANCEL, _) => {
                let Some(i) = self.asked.iter().position(|a| a.1 == id) else {
                    return Ok(());
                };
                let (own, _, kind, mut head) = self.asked.remove(i);
                port.cancel(own);
                match kind {
                    CONTROL_DATA => (head[3], head[8], head[9]) = (CANCELLED, 0, 0),
                    BULK_DATA => {
                        head[1] = CANCELLED;
                        head[2..4].fill(0);
                        head[8..].fill(0);
                    }
                    _ => return Ok(()),
                }
                self.send(kind, id, &[&head], output);
            }
            (CONTROL_DATA, &[_, request, kind_of, _, v0, v1, i0, i1, l0, l1, ref data @ ..]) => {
                let length = usize::from(u16::from_le_bytes([l0, l1]));
                let transfer = Transfer { data: data.to_vec(), length, ..control([kind_of, request, v0, v1, i0, i1, l0, l1]) };
                self.submit(id, kind, &m[..10], transfer, port);
            }
            (BULK_DATA | INTERRUPT_DATA, _) => {
                let head = self.head(kind);
                if m.len() < head {
                    return Err(Closed);
                }
                let (head, data) = m.split_at(head);
                let mut length = usize::from(u16::from_le_bytes([head[2], head[3]]));
                if kind == BULK_DATA && self.can(LONG_BULK) {
                    length |= usize::from(u16::from_le_bytes([head[8], head[9]])) << 16;
                }
                if length > MAX_TRANSFER {
                    return Err(Closed);
                }
                if head[0] & 0xF == 0 {
                    let mut head = head.to_vec();
                    head[1] = INVALID;
                    self.send(kind, id, &[&head], output);
                    return Ok(());
                }
                self.submit(id, kind, head, Transfer { endpoint: head[0], data: data.to_vec(), length, ..Default::default() }, port);
            }
            _ => {} // for abilities that this side does not have
        }
        Ok(())
    }

    /// Size of what comes before the data.
    fn head(&self, kind: u32) -> usize {
        match kind {
            CONTROL_DATA => 10,
            BULK_DATA if self.can(LONG_BULK) => 10,
            BULK_DATA => 8,
            _ => 4,
        }
    }

    fn finish(&mut self, f: Finished, port: &mut Port, output: &mut Vec<u8>) {
        let (own, endpoint) = (f.transfer.id, f.transfer.endpoint);
        let [l0, l1, l2, l3] = (f.length as u32).to_le_bytes();
        if own & STANDING != 0 {
            let id = self.interrupts;
            self.interrupts += 1;
            self.send(INTERRUPT_DATA, id, &[&[endpoint, status(f.status), l0, l1], &f.transfer.data], output);
            if f.status == Status::Done {
                Self::wait_for_interrupt(endpoint, port);
            }
            return;
        }
        let Some(i) = self.asked.iter().position(|a| a.0 == own) else {
            return;
        };
        let (_, id, kind, mut head) = self.asked.remove(i);
        let status = status(f.status);
        let data = if f.transfer.fetches() { &f.transfer.data[..] } else { &[] };
        match kind {
            SET_CONFIGURATION => {
                if status == OK {
                    self.configuration = head[0];
                }
                self.describe(port, output);
                self.send(CONFIGURATION, id, &[&[status, self.configuration]], output);
            }
            SET_ALTERNATIVE => {
                if let (OK, Some(a)) = (status, self.alternatives.get_mut(usize::from(head[0]))) {
                    *a = head[1];
                }
                self.describe(port, output);
                self.send(ALTERNATIVE, id, &[&[status, head[0], head[1]]], output);
            }
            CONTROL_DATA => {
                (head[3], head[8], head[9]) = (status, l0, l1);
                self.send(kind, id, &[&head, data], output);
            }
            _ => {
                (head[1], head[2], head[3]) = (status, l0, l1);
                if head.len() == 10 {
                    (head[8], head[9]) = (l2, l3);
                }
                self.send(kind, id, &[&head, data], output);
            }
        }
    }
}

impl Session for Server {
    fn receive(&mut self, input: &mut Vec<u8>, port: &mut Port, output: &mut Vec<u8>) -> Result<(), Closed> {
        loop {
            // the hello itself always has a short id
            let header = if self.can(LONG_IDS) { 16 } else { 12 };
            if input.len() < header {
                return Ok(());
            }
            let word = |i: usize| u32::from_le_bytes(input[i..i + 4].try_into().expect("4 bytes"));
            let (kind, length) = (word(0), word(4) as usize);
            let id = u64::from(word(8)) | if header == 16 { u64::from(word(12)) << 32 } else { 0 };
            if length > MAX_TRANSFER + 16 || port.waiting() >= MAX_WAITING || self.abilities.is_none() && kind != HELLO {
                return Err(Closed);
            }
            if input.len() < header + length {
                return Ok(());
            }
            let message: Vec<u8> = input.drain(..header + length).skip(header).collect();
            self.message(kind, id, &message, port, output)?;
        }
    }

    fn poll(&mut self, finished: Vec<Finished>, port: &mut Port, output: &mut Vec<u8>) -> Result<(), Closed> {
        if self.abilities.is_none() {
            return Ok(());
        }
        // not ready also means that the other side has reset it
        if self.connected && port.gone() {
            self.connected = false;
            self.forget();
            self.send(DISCONNECT, 0, &[], output);
        }
        if !self.connected && port.ready() {
            self.connected = true;
            self.describe(port, output);
            let (d, _) = port.descriptors();
            self.send(CONNECT, 0, &[&[FULL_SPEED], &d[4..7], &d[8..12]], output);
        }
        for f in finished {
            self.finish(f, port, output);
        }
        Ok(())
    }

    fn uses(&self) -> bool {
        self.connected
    }
}
