//! A phone that sends any IP packet: valid ones with changed fields, in any order, on connections
//! that are partly right.
//!
//! Without `FUZZ_NET` the internet is off, and only Nemu's page and names are there. With it, the
//! servers below play the internet. That needs a network of its own, or it would call real addresses:
//!
//! `unshare -rn sh -c 'ip link set lo up; ip route add local 8.8.0.0/16 dev lo; FUZZ_NET=1 cargo test -p nemu-host fuzz'`
//!
//! `FUZZ_SECONDS` runs it for longer than the usual moment, and `FUZZ_SEED` repeats one run.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, UdpSocket};
use std::thread;
use std::time::{Duration, Instant};

use nemu_family_rap::{HOST, LONGEST, PHONE};

use crate::internet::Internet;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16
    }

    fn below(&mut self, n: usize) -> usize {
        self.next() as usize % n
    }

    fn octets(&mut self, most: usize) -> Vec<u8> {
        (0..self.below(most + 1)).map(|_| self.next() as u8).collect()
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }
}

fn sum(parts: &[&[u8]]) -> u16 {
    let mut sum = 0u32;
    for part in parts {
        for pair in part.chunks(2) {
            sum += u32::from(pair[0]) << 8 | u32::from(*pair.get(1).unwrap_or(&0));
        }
    }
    while sum > 0xFFFF {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !sum as u16
}

fn ip(protocol: u8, to: [u8; 4], mut payload: Vec<u8>) -> Vec<u8> {
    let length = (payload.len() as u16).to_be_bytes();
    let at = if protocol == 6 { 16 } else { 6 };
    let check = sum(&[&PHONE, &to, &[0, protocol], &length, &payload]);
    payload[at..at + 2].copy_from_slice(&check.to_be_bytes());
    let [high, low] = (payload.len() as u16 + 20).to_be_bytes();
    let mut head = [&[0x45, 0, high, low, 0, 0, 0, 0, 64, protocol, 0, 0][..], &PHONE, &to].concat();
    let check = sum(&[&head]);
    head[10..12].copy_from_slice(&check.to_be_bytes());
    [head, payload].concat()
}

fn udp(port: u16, to: ([u8; 4], u16), data: &[u8]) -> Vec<u8> {
    let head = [port, to.1, data.len() as u16 + 8, 0].map(u16::to_be_bytes);
    ip(17, to.0, [head.as_flattened(), data].concat())
}

const FIN: u8 = 1;
const SYN: u8 = 2;
const RST: u8 = 4;
const ACK: u8 = 16;

struct Segment<'a> {
    port: u16,
    to: ([u8; 4], u16),
    seq: u32,
    ack: u32,
    flags: u8,
    window: u16,
    options: &'a [u8],
    data: &'a [u8],
}

fn tcp(s: &Segment) -> Vec<u8> {
    let mut options = s.options.to_vec();
    options.resize(options.len().next_multiple_of(4).min(40), 0);
    let ports = [s.port, s.to.1].map(u16::to_be_bytes);
    let numbers = [s.seq, s.ack].map(u32::to_be_bytes);
    let head = [(5 + options.len() as u8 / 4) << 4, s.flags];
    ip(6, s.to.0, [ports.as_flattened(), numbers.as_flattened(), &head, &s.window.to_be_bytes(), &[0; 4], &options, s.data].concat())
}

/// A connection as the phone sees it.
#[derive(Clone, Copy)]
struct Flow {
    to: ([u8; 4], u16),
    seq: u32,
    ack: u32,
}

struct Phone {
    internet: Internet,
    now: Duration,
    r: Random,
    flows: BTreeMap<u16, Flow>,
    port: u16,
    net: bool,
    accepted: usize,
    got: usize,
    slowest: Duration,
}

impl Phone {
    fn new(seed: u64, net: bool) -> Self {
        let internet = Internet::new(net);
        Phone { internet, now: Duration::ZERO, r: Random(seed), flows: BTreeMap::new(), port: 1000, net, accepted: 0, got: 0, slowest: Duration::ZERO }
    }

    fn send(&mut self, packet: Vec<u8>) {
        let start = Instant::now();
        self.internet.from_phone(self.now, packet);
        self.slowest = self.slowest.max(start.elapsed());
    }

    /// Take some of what there is for the phone, and perhaps answer it.
    fn fetch(&mut self, most: usize, polite: bool) {
        let start = Instant::now();
        self.internet.poll(self.now);
        self.slowest = self.slowest.max(start.elapsed());
        for _ in 0..most {
            let Some(p) = self.internet.to_phone() else { break };
            self.got += 1;
            assert!(p.len() <= LONGEST && p.len() == usize::from(p[2]) << 8 | usize::from(p[3]), "{p:02X?}");
            assert_eq!((p[0], sum(&[&p[..20]]), &p[16..20]), (0x45, 0, &PHONE[..]));
            if p[9] != 6 {
                continue;
            }
            let word = |at: usize| u32::from_be_bytes(p[at..at + 4].try_into().unwrap());
            let (port, flags) = (word(20) as u16, p[33]);
            let data = p.len() - 20 - usize::from(p[32] >> 4) * 4;
            let Some(flow) = self.flows.get_mut(&port) else { continue };
            if flags & RST != 0 {
                self.flows.remove(&port);
                continue;
            }
            self.accepted += usize::from(flags & SYN != 0);
            if flags & SYN != 0 || word(24) == flow.ack {
                flow.ack = word(24).wrapping_add(data as u32 + u32::from(flags & SYN != 0) + u32::from(flags & FIN != 0));
            }
            if polite {
                let f = *flow;
                self.send(tcp(&Segment { port, to: f.to, seq: f.seq, ack: f.ack, flags: ACK, window: 8000, options: &[], data: &[] }));
            }
        }
    }

    fn place(&mut self) -> ([u8; 4], u16) {
        match (self.net, self.r.below(10)) {
            (_, 0) => (self.r.pick(&[[0; 4], [255; 4], [224, 0, 0, 1], [127, 0, 0, 1], PHONE]), self.r.pick(&[0, 80, 443])),
            (false, _) => (HOST, 80),
            (true, 1 | 2) => (HOST, 80),
            (true, _) => ([8, 8, 0, self.r.below(9) as u8], 7001 + self.r.below(6) as u16),
        }
    }

    fn call(&mut self) -> u16 {
        self.port = self.port.checked_add(1).unwrap_or(1000);
        let (port, to) = (self.port, self.place());
        let seq: u32 = self.r.pick(&[0, 0x7FFF_FFF0, 0xFFFF_FFF0, 12345]);
        let options = match self.r.below(4) {
            0 => vec![],
            1 => vec![2, 4, 5, 0xB4, 3, 3, self.r.pick(&[0, 7, 14, 15, 255])],
            2 => vec![2, 4, self.r.pick(&[0, 1]), self.r.pick(&[0, 1, 255]), 4, 2, 8, 10, 0, 0, 0, 1, 0, 0, 0, 0],
            _ => self.r.octets(40),
        };
        let window = self.r.pick(&[0, 1, 8000, 0xFFFF]);
        let data = if self.r.below(8) == 0 { self.r.octets(100) } else { vec![] };
        self.flows.insert(port, Flow { to, seq: seq.wrapping_add(1), ack: 0 });
        self.send(tcp(&Segment { port, to, seq, ack: 0, flags: SYN, window, options: &options, data: &data }));
        port
    }

    /// Something on a connection that there is, more or less right.
    fn go_on(&mut self) {
        let Some(&port) = self.flows.keys().nth(self.r.below(self.flows.len().max(1))) else { return };
        let f = self.flows[&port];
        let near = |r: &mut Random, n: u32| match r.below(8) {
            0 => n.wrapping_add(r.pick(&[1, 2, 1000, 16_384, 40_000, 0x7FFF_FFFF, 0x8000_0000])),
            1 => n.wrapping_sub(r.pick(&[1, 2, 1000, 16_384, 40_000])),
            _ => n,
        };
        let (seq, ack) = (near(&mut self.r, f.seq), near(&mut self.r, f.ack));
        let flags = match self.r.below(16) {
            0 => self.r.next() as u8,
            1 => ACK | FIN,
            2 => RST,
            3 => SYN | ACK,
            4 => 0,
            _ => ACK | 8,
        };
        let data = match self.r.below(5) {
            0 => vec![],
            1 => b"GET / HTTP/1.1\r\n\r\n".to_vec(),
            2 => self.r.octets(30),
            _ => self.r.octets(1400),
        };
        let options = if self.r.below(5) == 0 { self.r.octets(40) } else { vec![] };
        let window = self.r.pick(&[0, 1, 100, 8000, 8000, 0xFFFF]);
        self.send(tcp(&Segment { port, to: f.to, seq, ack, flags, window, options: &options, data: &data }));
        if seq == f.seq {
            if let Some(flow) = self.flows.get_mut(&port) {
                flow.seq = f.seq.wrapping_add(data.len() as u32 + u32::from(flags & FIN != 0));
            }
        }
    }

    fn ask(&mut self) {
        let mut query = [&[1, 2, self.r.pick(&[1, 1, 1, 0x80, 0xFF]), 0, 0, self.r.pick(&[1, 1, 1, 0, 2]), 0, 0, 0, 0, 0, 0][..]].concat();
        for _ in 0..self.r.pick(&[0, 1, 2, 3, 20, 130, 300]) {
            let n = self.r.pick(&[1, 1, 4, 9, 63, 64, 192, 255]);
            query.push(n as u8);
            query.extend(std::iter::repeat_n(self.r.pick(b"aZ0-_. \0\xFF"), n));
        }
        if self.r.below(3) == 0 {
            query.truncate(12);
            query.extend(self.r.pick(&[&b"\x04nemu"[..], b"\x09localhost", b"\x018\x018\x010\x011"]));
        }
        query.extend([0, 0, self.r.pick(&[1, 1, 28, 255]), 0, 1]);
        if self.r.below(5) == 0 {
            query.truncate(self.r.below(query.len()));
        }
        query.truncate(1472);
        self.send(udp(1000, (HOST, 53), &query));
    }

    fn step(&mut self) {
        match self.r.below(20) {
            0..=2 => drop(self.call()),
            3..=9 => self.go_on(),
            10 | 11 => self.ask(),
            12 | 13 => {
                let (to, data) = (self.place(), self.r.octets(1472));
                let port = self.r.pick(&[0, 1, 2, 3, 65535]);
                self.send(udp(port, to, &data));
            }
            14 | 15 => {
                // a header that is wrong somewhere, with a checksum that is right or not
                let mut packet = tcp(&Segment { port: 1000, to: (HOST, 80), seq: 0, ack: 0, flags: SYN, window: 1, options: &[2, 4, 1, 1], data: &[7; 30] });
                if self.r.below(2) == 0 {
                    packet = udp(9, (HOST, 53), &[0; 40]);
                }
                for _ in 0..=self.r.below(3) {
                    let at = self.r.below(44);
                    packet[at] = self.r.pick(&[0, 1, 0x0F, 0x4F, 0x60, 0xFF, 0x46]);
                }
                if self.r.below(2) == 0 {
                    packet[10..12].fill(0);
                    let length = usize::from(packet[0] & 0xF) * 4;
                    let check = sum(&[&packet[..length]]);
                    packet[10..12].copy_from_slice(&check.to_be_bytes());
                }
                packet.truncate(self.r.pick(&[0, 19, 20, 27, 39, 41, 100]));
                self.send(packet);
            }
            16 => {
                // nobody fetches
                for _ in 0..50 {
                    self.ask();
                }
            }
            17 if self.r.below(20) == 0 => self.internet.reset(),
            18 if self.r.below(500) == 0 => self.internet.switch_off(),
            _ => {}
        }
        self.now += Duration::from_millis(self.r.pick(&[0, 1, 10, 100, 100, 1000, 1000, 9000]));
        if self.r.below(200) == 0 {
            self.now += Duration::from_secs(400);
        }
        let (most, polite) = (self.r.pick(&[0, 1, 5, 100, 100]), self.r.below(3) != 0);
        self.fetch(most, polite);
        if self.net && self.r.below(10) == 0 {
            thread::sleep(Duration::from_micros(300)); // the servers are threads
        }
    }

    /// With the phone silent for long, all its places are free again.
    fn end(&mut self) {
        for _ in 0..450 {
            self.now += Duration::from_secs(1);
            self.fetch(100, false);
            if self.net {
                thread::sleep(Duration::from_micros(200));
            }
        }
        self.flows.clear();
        self.accepted = 0;
        for i in 0..32 {
            let (port, to) = (40_000 + i, (HOST, 80));
            self.flows.insert(port, Flow { to, seq: 1, ack: 0 });
            self.send(tcp(&Segment { port, to, seq: 0, ack: 0, flags: SYN, window: 100, options: &[], data: &[] }));
            self.fetch(100, false);
        }
        assert_eq!(self.accepted, 32, "connections were left over");
    }
}

/// What a server can do to somebody who calls.
fn servers() {
    for port in 7001..=7005 {
        let server = TcpListener::bind(("0.0.0.0", port)).unwrap();
        thread::spawn(move || {
            for stream in server.incoming() {
                let Ok(mut stream) = stream else { continue };
                thread::spawn(move || {
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                    let mut data = [0; 5000];
                    match port {
                        7001 => while stream.read(&mut data).is_ok_and(|n| n > 0 && stream.write_all(&data[..n]).is_ok()) {},
                        7002 => while stream.write_all(&data).is_ok() {},
                        7003 => {} // it ends at once
                        7004 => drop(stream.read_to_end(&mut vec![])), // it says nothing
                        _ => drop(stream.read(&mut data[..1])),        // it leaves in the middle: a reset
                    }
                });
            }
        });
        let peer = UdpSocket::bind(("0.0.0.0", port)).unwrap();
        thread::spawn(move || {
            let mut data = [0; 2000];
            while let Ok((n, from)) = peer.recv_from(&mut data) {
                for size in [0, n, 1472, 1473, 2000].into_iter().cycle().take(usize::from(port - 7000) * 3) {
                    let _ = peer.send_to(&data[..size], from);
                }
            }
        });
    }
}

#[test]
fn a_phone_may_send_anything() {
    let variable = |name| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    let net = variable("FUZZ_NET").is_some();
    if net {
        servers();
    }
    let until = Instant::now() + Duration::from_secs(variable("FUZZ_SECONDS").unwrap_or(0));
    let (mut seed, one) = (variable("FUZZ_SEED").unwrap_or(1), variable("FUZZ_SEED").is_some());
    let (mut got, mut accepted, mut slowest, mut open) = (0, 0, Duration::ZERO, 0);
    loop {
        println!("FUZZ_SEED={seed}"); // shown if it fails
        let mut phone = Phone::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15), net);
        for _ in 0..1000 {
            phone.step();
        }
        accepted += phone.accepted;
        if net {
            open = open.max(std::fs::read_dir("/proc/self/fd").unwrap().count());
        }
        phone.end();
        (got, slowest) = (got + phone.got, slowest.max(phone.slowest));
        seed += 1;
        if one || seed > 10 && Instant::now() >= until {
            break;
        }
    }
    println!("{} runs, {got} packets to the phone, {accepted} connections, the slowest call {slowest:?}, at most {open} files", seed - 1);
    assert!(one || accepted > 50, "it must get far enough: {accepted}");
}
