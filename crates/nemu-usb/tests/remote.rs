//! Both servers against a small device, byte by byte as the protocols say.

use std::collections::VecDeque;
use std::time::Duration;

use nemu_core::usb::{Answer, UsbDevice, UsbHost};
use nemu_usb::{Protocol, Remote, State};

const DEVICE: [u8; 18] = [18, 1, 0, 2, 2, 0, 0, 64, 0x21, 4, 0x8F, 2, 0x98, 9, 1, 2, 0, 1];
/// One interface with bulk endpoints 1 (both ways) and an interrupt endpoint 0x82 of 8 bytes.
const CONFIGURATION: [u8; 39] = [
    9, 2, 39, 0, 1, 1, 0, 0xC0, 50, 9, 4, 0, 0, 3, 8, 6, 80, 0, 7, 5, 0x01, 2, 64, 0, 0, 7, 5, 0x81, 2, 64, 0, 0, 7, 5, 0x82, 3, 8, 0, 10,
];

/// Sends back on 0x81 what it gets on 0x01, packet by packet.
#[derive(Default)]
struct Echo {
    in_use: bool,
    resets: u32,
    address: bool,
    configured: u8,
    answer: Option<Vec<u8>>,
    /// Data that a request brings: how much is missing, and what came.
    incoming: Option<(usize, Vec<u8>)>,
    refused: bool,
    packets: VecDeque<Vec<u8>>,
    interrupts: VecDeque<Vec<u8>>,
    /// Every second attempt has to be repeated.
    slow: bool,
}

impl UsbDevice for Echo {
    fn connected(&self) -> bool {
        self.in_use
    }

    fn reset(&mut self) {
        *self = Echo { in_use: true, resets: self.resets + 1, ..Default::default() };
    }

    fn setup(&mut self, r: [u8; 8]) -> Answer {
        let length = usize::from(u16::from_le_bytes([r[6], r[7]]));
        (self.answer, self.incoming, self.refused) = (None, None, false);
        match (r[0], r[1], r[3]) {
            (0, 5, _) => self.address = true,
            (0x80, 6, 1) => self.answer = Some(DEVICE[..length.min(18)].to_vec()),
            (0x80, 6, 2) => self.answer = Some(CONFIGURATION[..length.min(39)].to_vec()),
            (0, 9, _) => self.configured = r[2],
            (0x21, 0x20, _) => self.incoming = Some((length, Vec::new())),
            _ => self.refused = true,
        }
        Answer::Done
    }

    fn send(&mut self, endpoint: u8, packet: &[u8]) -> Answer {
        assert!(packet.len() <= 64);
        if self.refused {
            return Answer::Stalled;
        }
        self.slow = !self.slow;
        match endpoint {
            _ if self.slow => return Answer::NotReady,
            0 => {
                if let Some((_, data)) = &mut self.incoming {
                    data.extend(packet);
                }
            }
            _ => {
                assert_eq!(self.configured, 1);
                self.packets.push_back(packet.to_vec());
            }
        }
        Answer::Done
    }

    fn receive(&mut self, endpoint: u8, packet: &mut Vec<u8>) -> Answer {
        let from = match endpoint {
            0 if self.refused => return Answer::Stalled,
            0 => {
                if let Some((length, data)) = &self.incoming {
                    assert_eq!(*length, data.len(), "the status comes after all data");
                }
                self.answer.take()
            }
            1 => match self.packets.pop_front() {
                Some(p) => Some(p),
                None => return Answer::NotReady,
            },
            _ => match self.interrupts.pop_front() {
                Some(p) => Some(p),
                None => return Answer::NotReady,
            },
        };
        packet.extend(from.unwrap_or_default());
        Answer::Done
    }
}

struct Bench {
    remote: Remote,
    device: Echo,
    now: Duration,
}

impl Bench {
    fn new() -> Self {
        let mut b = Bench { remote: Remote::default(), device: Echo { in_use: true, ..Default::default() }, now: Duration::ZERO };
        b.run(200);
        assert_eq!((b.device.resets, b.device.address), (1, true));
        b
    }

    fn run(&mut self, milliseconds: u32) {
        for _ in 0..milliseconds * 10 {
            self.now += Duration::from_micros(100);
            self.remote.poll(self.now, &mut self.device);
        }
    }

    /// Send in small pieces, as a network may, and return what comes back.
    fn talk(&mut self, bytes: &[u8]) -> Vec<u8> {
        bytes.chunks(7).for_each(|part| self.remote.receive(part));
        self.run(20);
        std::mem::take(self.remote.output())
    }
}

fn big(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_be_bytes()).collect()
}

fn submit(id: u32, fetch: bool, endpoint: u32, flags: u32, length: usize, request: [u8; 8], data: &[u8]) -> Vec<u8> {
    [big(&[1, id, 0x10001, fetch.into(), endpoint, flags, length as u32, 0, 0, 0]), request.to_vec(), data.to_vec()].concat()
}

/// (command, id, status, length) and the data after the header.
fn result(answer: &[u8]) -> ([i32; 4], &[u8]) {
    let word = |i: usize| i32::from_be_bytes(answer[4 * i..4 * i + 4].try_into().unwrap());
    ([word(0), word(1), word(5), word(6)], &answer[48..])
}

fn import(bus: &str) -> Vec<u8> {
    let mut m = vec![1, 0x11, 0x80, 3, 0, 0, 0, 0];
    m.extend(bus.as_bytes());
    m.resize(40, 0);
    m
}

#[test]
fn usbip_lists_and_lends_the_phone() {
    let mut b = Bench::new();
    assert!(b.remote.open(Protocol::UsbIp));
    let list = b.talk(&[1, 0x11, 0x80, 5, 0, 0, 0, 0]);
    assert_eq!(list[..12], [1, 0x11, 0, 5, 0, 0, 0, 0, 0, 0, 0, 1]);
    assert_eq!(list.len(), 12 + 312 + 4);
    assert_eq!(list[12 + 300..], [4, 0x21, 2, 0x8F, 9, 0x98, 2, 0, 0, 0, 1, 1, 8, 6, 80, 0]);
    assert!(!b.remote.is_open(), "a list ends the connection");

    assert!(b.remote.open(Protocol::UsbIp));
    assert_eq!(b.talk(&import("2-7")), [1, 0x11, 0, 3, 0, 0, 0, 1], "no such device");
    assert!(!b.remote.is_open());

    assert!(b.remote.open(Protocol::UsbIp));
    assert!(!b.remote.open(Protocol::Redir), "one computer at a time");
    let taken = b.talk(&import("1-1"));
    assert_eq!((taken.len(), &taken[..8]), (8 + 312, &[1, 0x11, 0, 3, 0, 0, 0, 0][..]));
    assert_eq!(b.remote.state(), State::Connected(Protocol::UsbIp));

    let answer = b.talk(&submit(1, true, 0, 0, 255, [0x80, 6, 0, 1, 0, 0, 255, 0], &[]));
    assert_eq!(result(&answer), ([3, 1, 0, 18], &DEVICE[..]));
    let answer = b.talk(&submit(2, true, 0, 0, 255, [0x80, 6, 0, 3, 0, 0, 255, 0], &[]));
    assert_eq!(result(&answer), ([3, 2, -32, 0], &[][..]), "refused");
    b.talk(&submit(3, false, 0, 0, 0, [0, 9, 1, 0, 0, 0, 0, 0], &[]));
    assert_eq!(b.device.configured, 1);
    let answer = b.talk(&submit(4, false, 0, 0, 100, [0x21, 0x20, 0, 0, 0, 0, 100, 0], &[7; 100]));
    assert_eq!(result(&answer).0, [3, 4, 0, 100]);
    assert_eq!(b.device.incoming.as_ref().unwrap().1, [7; 100]);

    // 128 bytes end with an empty packet only if the flag says so
    for (flags, packets) in [(0, 2), (0x40, 3)] {
        let answer = b.talk(&submit(5, false, 1, flags, 128, [0; 8], &[9; 128]));
        assert_eq!(result(&answer).0, [3, 5, 0, 128]);
        assert_eq!(b.device.packets.len(), packets);
        b.device.packets.clear();
    }

    // a waiting transfer is taken back, and its late data stays with the phone
    assert_eq!(b.talk(&submit(6, true, 1, 0, 200, [0; 8], &[])), []);
    let answer = b.talk(&[big(&[2, 7, 0x10001, 0, 0, 6]), vec![0; 24]].concat());
    assert_eq!((result(&answer).0, answer.len()), ([4, 7, -104, 0], 48));
    let answer = b.talk(&[big(&[2, 8, 0x10001, 0, 0, 6]), vec![0; 24]].concat());
    assert_eq!(result(&answer).0[..3], [4, 8, 0], "over already");

    // the phone turns into another device
    b.device.in_use = false;
    b.run(1);
    assert!(!b.remote.is_open());
    b.device.in_use = true;
    b.run(200);
    assert!(b.remote.open(Protocol::UsbIp));
    assert_eq!(b.talk(&import("1-1")).len(), 8 + 312);
    let resets = b.device.resets;
    b.remote.close();
    b.run(200);
    assert_eq!(b.device.resets, resets + 1, "new for the next computer");
}

#[test]
fn usbip_hangs_up_on_nonsense() {
    let huge = submit(1, false, 1, 0, 1 << 30, [0; 8], &[]);
    for bytes in [vec![9; 48], huge, submit(1, true, 99, 0, 8, [0; 8], &[])] {
        let mut b = Bench::new();
        b.remote.open(Protocol::UsbIp);
        b.talk(&import("1-1"));
        b.talk(&bytes);
        assert!(!b.remote.is_open());
    }
}

/// There is no phone yet, so nothing that comes after the request can be handled.
#[test]
fn a_computer_that_waits_for_the_phone_cannot_fill_the_memory() {
    let mut remote = Remote::default();
    remote.open(Protocol::UsbIp);
    remote.receive(&import("1-1"));
    remote.receive(&[0; 1 << 20]);
    assert!(remote.is_open(), "as much as one message");
    remote.receive(&[0; 1 << 10]);
    assert!(!remote.is_open());
}

/// The messages in a stream: kind, id, content.
fn messages(mut bytes: &[u8], long: bool) -> Vec<(u32, u64, Vec<u8>)> {
    let mut all = Vec::new();
    while !bytes.is_empty() {
        let word = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
        let head = if long { 16 } else { 12 };
        let id = u64::from(word(8)) | if long { u64::from(word(12)) << 32 } else { 0 };
        let end = head + word(4) as usize;
        all.push((word(0), id, bytes[head..end].to_vec()));
        bytes = &bytes[end..];
    }
    all
}

fn message(kind: u32, id: u64, content: &[u8], long: bool) -> Vec<u8> {
    let id = &id.to_le_bytes()[..if long { 8 } else { 4 }];
    [&kind.to_le_bytes()[..], &(content.len() as u32).to_le_bytes(), id, content].concat()
}

fn hello(abilities: u32) -> Vec<u8> {
    let mut text = b"test".to_vec();
    text.resize(64, 0);
    text.extend(abilities.to_le_bytes());
    message(0, 0, &text, false)
}

#[test]
fn usbredir_adapts_to_the_abilities_of_the_other_side() {
    for abilities in [0, 0x70, 0xFF] {
        let long = abilities != 0;
        let mut b = Bench::new();
        assert!(b.remote.open(Protocol::Redir));
        let greeting = messages(&std::mem::take(b.remote.output()), false);
        assert_eq!((greeting[0].0, greeting[0].2.len(), greeting[0].2[64]), (0, 68, 0x70));

        let start = messages(&b.talk(&hello(abilities)), long);
        assert_eq!(start.iter().map(|m| m.0).collect::<Vec<_>>(), [4, 5, 1]);
        let endpoints = &start[1].2;
        assert_eq!(endpoints.len(), if long { 160 } else { 96 });
        assert_eq!([endpoints[1], endpoints[16], endpoints[17], endpoints[18], endpoints[2]], [2, 0, 2, 3, 0xFF]);
        assert_eq!(start[2].2, [1, 2, 0, 0, 0x21, 4, 0x8F, 2]);

        let say = |b: &mut Bench, kind, id, content: &[u8]| messages(&b.talk(&message(kind, id, content, long)), long);
        let set = say(&mut b, 6, 3, &[1]);
        assert_eq!(set.last().unwrap(), &(8, 3, vec![0, 1]));

        // bulk: 100 bytes out, then back in
        let head = |endpoint: u8, length: u8| [&[endpoint, 0, length, 0, 0, 0, 0, 0][..], if long { &[0, 0] } else { &[] }].concat();
        let sent = say(&mut b, 101, 4, &[head(1, 100), vec![5; 100]].concat());
        assert_eq!(sent, [(101, 4, head(1, 100))]);
        let got = say(&mut b, 101, 5, &head(0x81, 200));
        assert_eq!(got, [(101, 5, [head(0x81, 100), vec![5; 100]].concat())]);

        // interrupts come by themselves
        assert_eq!(say(&mut b, 15, 6, &[0x82]), [(17, 6, vec![0, 0x82])]);
        b.device.interrupts.extend([vec![1, 2], vec![3]]);
        b.run(1);
        let events = messages(&std::mem::take(b.remote.output()), long);
        assert_eq!(events, [(103, 0, vec![0x82, 0, 2, 0, 1, 2]), (103, 1, vec![0x82, 0, 1, 0, 3])]);

        // a cancelled transfer says so
        assert_eq!(say(&mut b, 101, 7, &head(0x81, 64)), []);
        let mut cancelled = head(0x81, 0);
        cancelled[1] = 1;
        assert_eq!(say(&mut b, 21, 7, &[]), [(101, 7, cancelled)]);

        // refused request
        let request = [0x80, 6, 0x80, 0, 0, 3, 0, 0, 255, 0];
        assert_eq!(say(&mut b, 100, 8, &request), [(100, 8, vec![0x80, 6, 0x80, 4, 0, 3, 0, 0, 0, 0])]);

        // Another mode: the phone goes and comes back on the same connection.
        b.device.in_use = false;
        b.run(1);
        assert_eq!(messages(&std::mem::take(b.remote.output()), long), [(2, 0, vec![])]);
        b.device.in_use = true;
        b.run(200);
        let again = messages(&std::mem::take(b.remote.output()), long);
        assert_eq!(again.iter().map(|m| m.0).collect::<Vec<_>>(), [4, 5, 1]);

        // a reset is not a disconnect, and what follows at once is not lost
        let resets = b.device.resets;
        b.remote.receive(&[message(3, 0, &[], long), message(6, 9, &[1], long)].concat());
        b.run(200);
        let after = messages(&std::mem::take(b.remote.output()), long);
        assert_eq!(after.last().unwrap(), &(8, 9, vec![0, 1]));
        assert!(after.iter().all(|m| m.0 != 2));
        assert_eq!(b.device.resets, resets + 1);
    }
}
