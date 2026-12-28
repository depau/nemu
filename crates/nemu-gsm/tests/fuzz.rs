//! A phone that says anything: valid blocks and frames with changed fields, in any order.
//!
//! Every frame that the cell sends must come out whole on the other side, whatever the phone does
//! in between. `FUZZ_SECONDS` runs it for longer than the usual moment, and `FUZZ_SEED` repeats
//! one run.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use nemu_gsm::text::{has_letters, report, Text};
use nemu_gsm::{next_frame, Cell, Channel, Event, Network, Tuned, BLOCKS, LONGEST};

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

    fn octet(&mut self) -> u8 {
        self.next() as u8
    }

    fn octets(&mut self, most: usize) -> Vec<u8> {
        (0..self.below(most + 1)).map(|_| self.octet()).collect()
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }

    /// Change a few octets, or the length.
    fn spoil(&mut self, data: &mut Vec<u8>) {
        for _ in 0..=self.below(3) {
            if data.is_empty() {
                return;
            }
            let at = self.below(data.len());
            match self.below(5) {
                0 => data[at] ^= 1 << self.below(8),
                1 => data[at] = self.pick(&[0, 1, 0x7F, 0x80, 0xFE, 0xFF]),
                2 => data[at] = self.octet(),
                3 => data.truncate(at),
                _ => data.insert(at, self.octet()),
            }
        }
    }
}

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

const ATTACH: [u8; 5] = [8, 1, 2, 0xE5, 0xE0];
const ACTIVATE: [u8; 24] = [0x0A, 0x41, 5, 3, 3, 0, 0, 0, 2, 1, 0x21, 0x28, 5, 4, b'n', b'e', b'm', b'u', 0x27, 4, 0x80, 0, 0x0D, 0];

/// A frame, valid but for its content, which may be spoilt.
fn frame(r: &mut Random) -> Vec<u8> {
    let (point, mut data) = match r.below(8) {
        0 => (1, ATTACH.to_vec()),
        1 | 2 => (1, ACTIVATE.to_vec()),
        3 => {
            // the options of a request, many of them
            let mut options = vec![0x80];
            for _ in 0..r.below(40) {
                let value = [&[r.pick(&[1, 1, 1, 2]), r.octet()][..], &r.octets(6)].concat();
                options.extend(r.pick(&[[0x80, 0x21], [0xC0, 0x23], [0, 0x0D], [0, 3]]));
                options.push(value.len() as u8);
                options.extend(value);
            }
            (1, [&ACTIVATE[..11], &[0x27, options.len() as u8], &options].concat())
        }
        4 => (1, [&[r.pick(&[8, 0x0A, 0x7A]), r.pick(&[1, 5, 8, 0x41, 0x46, 0x4A])][..], &r.octets(30)].concat()),
        _ => {
            let (first, more) = (r.below(3) != 0, r.below(3) == 0);
            let head = [u8::from(first) << 6 | 0x20 | u8::from(more) << 4 | r.pick(&[5, 5, 5, 6, 15])];
            let most = r.pick(&[3, 43, 503, 1503]);
            let rest = r.octets(most);
            (r.pick(&[3, 3, 5, 9, 11, 0]), [&head[..], &rest].concat())
        }
    };
    if r.below(4) == 0 {
        r.spoil(&mut data);
    }
    let mut frame = match r.below(12) {
        0 => [&[r.octet(), r.pick(&[0xEB, 0xFB, 0xE7, 0xF7, 0xE4, 0xF4])][..], &r.octets(20)].concat(),
        1 => r.octets(30),
        _ => [&[point, 0xC0, 1][..], &data].concat(),
    };
    frame.truncate(1597);
    let mut frame = checked(frame);
    if r.below(30) == 0 {
        r.spoil(&mut frame);
    }
    frame
}

/// Frames in blocks, as a flow of the phone's.
fn blocks(r: &mut Random, frames: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut blocks: Vec<Vec<u8>> = vec![];
    for frame in frames {
        let mut rest = &frame[..];
        while !rest.is_empty() {
            let name: &[u8] = if blocks.is_empty() { &[0x80, 0, 0, 1] } else { &[] };
            let room = 50 - name.len();
            let (n, lengths) = match rest.len() {
                n if n > room => (room, vec![]),
                n if n == room => (room - 1, vec![1]),
                n => (n, vec![(n as u8) << 2 | 1]),
            };
            let (part, after) = rest.split_at(n);
            rest = after;
            let head = [0x3C, 2 | u8::from(!name.is_empty()), (blocks.len() as u8) << 1 | u8::from(lengths.is_empty())];
            let mut block = [&head[..], &lengths, name, part].concat();
            block.resize(53, 0x2B);
            blocks.push(block);
        }
    }
    if let Some(last) = blocks.last_mut() {
        last[0] = 0;
    }
    if r.below(4) == 0 && !blocks.is_empty() {
        let i = r.below(blocks.len());
        match r.below(3) {
            0 => drop(blocks.remove(i)),
            1 => blocks.insert(i, blocks[i].clone()),
            _ => r.spoil(&mut blocks[i]),
        }
    }
    blocks
}

const REGISTER: [u8; 18] = [5, 0x48, 0x72, 0, 0xF1, 0x10, 0, 1, 0x33, 8, 9, 0x10, 0x10, 0, 0, 0, 0, 0x50];
const PAGED: [u8; 15] = [6, 0x27, 7, 3, 0x33, 0x19, 0xA2, 8, 9, 0x10, 0x10, 0, 0, 0, 0];
const WANTS_MAIL: [u8; 15] = [5, 0x24, 0x74, 3, 0x33, 0x19, 0xA2, 8, 9, 0x10, 0x10, 0, 0, 0, 0];
/// The places of the two links in their addresses: signalling, and text messages.
const LINKS: [u8; 2] = [0, 3 << 2];

/// The phone's side of a link.
#[derive(Default)]
struct Link {
    sent: u8,
    got: u8,
    partial: Vec<u8>,
}

/// A text message as the phone writes it, in the layers around it.
fn submit(r: &mut Random) -> Vec<u8> {
    let (coding, first) = (if r.below(5) == 0 { r.octet() } else { r.pick(&[0, 4, 8, 0xF5]) }, r.pick(&[1, 0x11, 0x31, 0x71, 0x19]));
    let length = r.below(161) as u8;
    let octets = if has_letters(coding) { (usize::from(length) * 7).div_ceil(8) } else { length.into() };
    let to: &[u8] = r.pick(&[&[4, 0x81, 0x36, 0x86][..], &[3, 0x91, 0x21, 0xF3], &[4, 0x81, 0xBA, 0xAB], &[4, 0xD0, 1, 2], &[0, 0x81]]);
    let validity = match first >> 3 & 3 { 0 => 0, 2 => 1, _ => 7 };
    let data: Vec<u8> = (0..validity + 1 + octets).map(|i| if i == validity { length } else { r.octet() }).collect();
    let mut message = [&[first, r.octet()][..], to, &[0, coding], &data].concat();
    if r.below(4) == 0 {
        r.spoil(&mut message);
    }
    let mut relay = [&[0, r.octet(), 0, 3, 0x81, 0x36, 0x86, message.len() as u8][..], &message].concat();
    if r.below(8) == 0 {
        r.spoil(&mut relay);
    }
    [&[r.pick(&[0x09, 0x19, 0x79]), 1, relay.len() as u8][..], &relay].concat()
}

struct Phone {
    cell: Cell,
    now: u64,
    r: Random,
    tuned: Tuned,
    /// Blocks to send when it is the phone's turn.
    up: std::collections::VecDeque<Vec<u8>>,
    /// The next block of the network's flow, and the frame that has begun in it.
    next: Option<u8>,
    partial: Vec<u8>,
    frames: usize,
    packets: usize,
    links: [Link; 2],
    /// Messages of the network on the first link.
    heard: usize,
    /// Text messages for the phone, those that came, those that it wrote, and what became of the first.
    delivered: HashSet<Vec<u8>>,
    deliveries: usize,
    brought: usize,
    written: usize,
    results: usize,
}

impl Phone {
    fn new(seed: u64) -> Self {
        Phone { cell: Cell::new(Network::default()), now: 0, r: Random(seed), tuned: Tuned::Nothing, up: Default::default(), next: None, partial: vec![], frames: 0, packets: 0, links: Default::default(), heard: 0, delivered: HashSet::new(), deliveries: 0, brought: 0, written: 0, results: 0 }
    }

    fn whole(&mut self) {
        let frame = std::mem::take(&mut self.partial);
        if frame.starts_with(&[0x43, 0xC0, 1, 0x2B]) {
            return; // the network waits, in case the phone wants to send
        }
        let end = frame.len().checked_sub(3).expect("a frame has a checksum");
        assert_eq!(frame[end..], check(&frame[..end]), "a frame of {} octets came out wrong", frame.len());
        self.frames += 1;
    }

    /// Unpack a data block of the network's.
    fn take(&mut self, block: &[u8]) {
        assert_eq!(block.len(), 53);
        let number = block[2] >> 1;
        if number == 0 && self.next != Some(0) {
            self.partial.clear(); // a new flow
        } else {
            assert_eq!(Some(number), self.next, "the next block");
        }
        self.next = Some((number + 1) & 0x7F);
        let (mut at, mut lengths, mut more) = (3, vec![], block[2] & 1 == 0);
        while more {
            lengths.push(block[at]);
            more = block[at] & 1 == 0;
            at += 1;
        }
        let mut open = true;
        for length in lengths {
            let n = usize::from(length >> 2);
            if n == 0 {
                break;
            }
            self.partial.extend(&block[at..at + n]);
            at += n;
            self.whole();
            open = length & 2 != 0;
        }
        if open {
            self.partial.extend(&block[at..]);
        }
        if block[1] & 1 != 0 {
            if !self.partial.is_empty() {
                self.whole();
            }
            self.next = None;
        }
    }

    fn tune(&mut self, tuned: Tuned) {
        self.cell.tune(self.now, tuned);
        if self.tuned != tuned {
            (self.tuned, self.next, _) = (tuned, None, self.partial.clear());
        }
    }

    fn listen(&mut self, frames: usize) {
        for _ in 0..frames {
            self.now = next_frame(self.now);
            let mut events = 0;
            while let Some(event) = self.cell.to_phone(self.now) {
                events += 1;
                assert!(events < 20_000, "no end of events");
                match event {
                    Event::Turn(Channel::Packet) => {
                        for _ in 0..BLOCKS {
                            let Some(block) = self.up.pop_front() else { break };
                            self.cell.packet_from_phone(&block);
                        }
                    }
                    Event::Packet { data, .. } if data.len() == 23 => {
                        if data[1] >> 2 == 2 {
                            (self.next, _) = (None, self.partial.clear()); // a new flow to the phone
                        }
                        if data[0] & 8 != 0 && self.r.below(8) != 0 {
                            self.cell.packet_from_phone(&[&[0x40, 0x04][..], &[0x2B; 21]].concat());
                        }
                    }
                    Event::Packet { data, .. } => {
                        self.take(&data);
                        if data[0] & 8 != 0 && self.r.below(8) != 0 {
                            // perhaps with a wish for a flow
                            let wish = if self.r.below(4) == 0 { 0x10 } else { 0 };
                            self.cell.packet_from_phone(&[&[0x40, 0x08][..], &[0; 9], &[wish], &[0; 11]].concat());
                        }
                    }
                    Event::Block { channel: Channel::Sdcch, data, .. } => self.hear(&data),
                    _ => {}
                }
            }
        }
    }

    /// A block of the network's on one of the links.
    fn hear(&mut self, block: &[u8]) {
        let (address, control) = (block[0], block[1]);
        let n = LINKS.iter().position(|point| address & 0x1C == *point).expect("one of two links");
        let part = &block[3..][..usize::from(block[2] >> 2)];
        if control == 0x3F {
            // the network starts it
            self.links[n] = Link::default();
            self.block(n, 0x73, &[], false);
        } else if control & 1 == 0 && control >> 1 & 7 == self.links[n].got {
            let link = &mut self.links[n];
            link.got = (link.got + 1) & 7;
            link.partial.extend(part);
            if block[2] & 2 == 0 {
                let message = std::mem::take(&mut link.partial);
                match message[..] {
                    [9, 1, all, 1, _, 3, 0x81, 0x36, 0x86, 0, length, ref text @ ..] if n == 1 => {
                        assert_eq!((usize::from(all), usize::from(length)), (message.len() - 3, text.len()));
                        let settings = text.windows(4).any(|w| w == [0x0B, 0x84, 0xC0, 0x02]);
                        assert!(settings || self.delivered.contains(text), "nobody sent {text:02X?}");
                        self.brought += 1;
                    }
                    _ => self.heard += 1,
                }
            }
            if self.r.below(16) != 0 {
                self.block(n, self.links[n].got << 5 | 1, &[], false);
            }
        }
    }

    fn block(&mut self, n: usize, control: u8, part: &[u8], more: bool) {
        // commands but for the confirmations
        let address = LINKS[n] | if control & 3 == 1 || control == 0x73 { 3 } else { 1 };
        let mut block = [&[address, control, (part.len() as u8) << 2 | u8::from(more) << 1 | 1][..], part].concat();
        block.resize(23, 0x2B);
        self.cell.from_phone(self.now, Channel::Sdcch, block[..].try_into().unwrap());
    }

    /// Start a link, perhaps with a message.
    fn start(&mut self, n: usize, message: &[u8]) {
        self.links[n] = Link::default();
        self.block(n, 0x3F, message, false);
    }

    /// Send a message on a link, and wait for a moment.
    fn say(&mut self, n: usize, message: &[u8]) {
        let parts: Vec<_> = message.chunks(20).collect();
        for (i, part) in parts.iter().enumerate() {
            let link = &mut self.links[n];
            let control = link.got << 5 | link.sent << 1;
            link.sent = (link.sent + 1) & 7;
            self.block(n, control, part, i + 1 < parts.len());
        }
        let wait = self.r.pick(&[0, 51, 51, 204, 600]);
        self.listen(wait);
    }

    /// Take the channel for signalling, and say this first.
    fn connect(&mut self, first: &[u8]) {
        self.tune(Tuned::Common);
        self.cell.access(self.now, 0xA7);
        let wait = self.r.below(200);
        self.listen(wait);
        self.tune(Tuned::Dedicated);
        self.start(0, first);
        self.listen(51);
    }

    /// Send and get text messages, in the usual order or nearly so.
    fn mail(&mut self) {
        if !self.cell.registered() || self.r.below(10) == 0 {
            self.connect(&REGISTER);
        }
        for _ in 0..self.r.below(3) {
            if !self.cell.can_deliver() && self.r.below(10) != 0 {
                break;
            }
            let coding = self.r.pick(&[0, 4, 8, 0xF5]);
            let length = self.r.below(141) as u8;
            let octets = if has_letters(coding) { (usize::from(length) * 7).div_ceil(8) } else { length.into() };
            let data = (0..octets).map(|_| self.r.octet()).collect();
            let text = Text { protocol: self.r.octet(), coding, header: self.r.below(2) == 0, length, data };
            assert!(text.fits());
            let from = self.r.pick(&["6368", "+49", "Snake phone 27", "*#", "", "Größe"]);
            let message = match self.r.below(5) {
                0 => report(self.r.octet(), from, (self.r.next() >> 16, -8), (0, 0)),
                _ => text.deliver(from, (self.r.next() >> 16, 79)),
            };
            self.delivered.insert(message.clone());
            self.cell.deliver(message);
            self.deliveries += 1;
        }
        let paged = self.r.below(2) == 0;
        self.connect(if paged { &PAGED } else { &WANTS_MAIL });
        if !paged {
            self.start(1, &[]);
        }
        self.listen(204);
        for _ in 0..self.r.below(8) {
            let number = self.r.octet();
            match (self.r.below(10), paged) {
                (0..=4, true) => {
                    self.say(1, &[0x89, 4]);
                    self.say(1, &[0x89, 1, 2, 2, number]);
                }
                (5, _) => self.say(1, &[0x89, 1, 4, 4, number, 1, 22]),
                (0..=4, false) | (6, _) => {
                    let message = submit(&mut self.r);
                    self.say(1, &message);
                }
                (7, _) => self.say(0, &WANTS_MAIL),
                (8, _) => self.say(1, &[9, 1, 2, 6, number]),
                _ => {
                    let message = self.r.octets(60);
                    if !message.is_empty() {
                        self.say(1, &message);
                    }
                }
            }
            if let Some(sent) = self.cell.take_sent() {
                self.written += 1;
                assert!(sent.text.fits() && sent.to.len() <= 21, "{sent:?}");
                // another phone gets it
                let message = sent.text.deliver(&sent.to, (0, 0));
                assert!(message.len() <= 175);
                if self.r.below(3) == 0 && self.cell.can_deliver() {
                    self.delivered.insert(message.clone());
                    self.cell.deliver(message);
            self.deliveries += 1;
                }
            }
            for _ in 0..self.r.pick(&[0, 1, 1, 1, 2]) {
                self.cell.answer_sent(self.r.below(3) != 0);
            }
            self.say(1, &[9, 4]);
            if let Some(result) = self.cell.take_delivered() {
                assert!(result.is_ok() || result.is_err_and(|cause| cause < 0x80));
                self.results += 1;
                assert!(self.results <= self.deliveries, "the phone got more than there was");
            }
        }
    }

    /// A block on the phone's own channel.
    fn signal(&mut self) {
        let message = match self.r.below(8) {
            0 | 1 => REGISTER.to_vec(),
            2 => vec![6, 0x27, 7, 3, 0x33, 0x19, 0xA2, 8, 9, 0x10, 0x10],
            3 => vec![0x89, 1, 2, 2, 1],
            4 => vec![0x89, 4],
            5 => vec![5, 0x24, 0x71],
            6 => vec![3, 0x45, 4],
            _ => self.r.octets(20),
        };
        let address = self.r.pick(&[1, 3, 0x0D, 0x0F]);
        let control = match self.r.below(4) {
            0 => self.r.pick(&[0x3F, 0x73, 0x53, 0x1F, 0x03]),
            1 => (self.r.octet() & 7) << 5 | 1 | self.r.pick(&[0, 8, 0x10]),
            _ => (self.r.octet() & 7) << 5 | (self.r.octet() & 7) << 1,
        };
        let more = u8::from(self.r.below(5) == 0) << 1;
        let mut block = [&[address, control, (message.len() as u8) << 2 | more | 1][..], &message].concat();
        if self.r.below(5) == 0 {
            self.r.spoil(&mut block);
        }
        block.resize(23, 0x2B);
        self.cell.from_phone(self.now, Channel::Sdcch, block[..].try_into().unwrap());
    }

    fn step(&mut self) {
        match self.r.below(48) {
            // the usual way: ask for a flow, and send frames in it
            0..=9 => {
                self.tune(Tuned::Common);
                let first = [checked([&[1, 0xC0, 1][..], &ATTACH].concat()), checked([&[1, 0xC0, 1][..], &ACTIVATE].concat())];
                let mut frames: Vec<_> = (0..self.r.below(5)).map(|_| frame(&mut self.r)).collect();
                if self.r.below(3) == 0 {
                    frames.splice(0..0, first);
                }
                self.up = blocks(&mut self.r, &frames).into();
                self.cell.access(self.now, 0x78 | self.r.octet() & 7);
                let wait = self.r.below(60);
                self.listen(wait);
                self.tune(Tuned::Packet);
                let wait = self.r.below(400);
                self.listen(wait);
            }
            10..=17 => {
                let wait = self.r.below(60);
                self.listen(wait);
            }
            18 | 19 => {
                let tuned = self.r.pick(&[Tuned::Nothing, Tuned::Broadcast, Tuned::Common, Tuned::Dedicated, Tuned::Packet]);
                self.tune(tuned);
            }
            20 => _ = self.cell.access(self.now, self.r.octet()),
            21..=26 => {
                let n = self.r.pick(&[1, 40, 60, 500, 1500]);
                let packet = self.r.octets(n);
                if !packet.is_empty() && self.cell.has_room() {
                    self.cell.send_packet(&packet);
                }
            }
            27 | 28 => {
                // no order at all
                let length = self.r.pick(&[4, 23, 53, 300, 3000]);
                let mut block = self.r.octets(length);
                if let Some(head) = block.first_mut() {
                    *head &= 0x7F;
                }
                self.cell.packet_from_phone(&block);
            }
            29 => {
                let mut block = [&[0x40, self.r.pick(&[4, 8, 0x0C])][..], &[self.r.octet(); 21]].concat();
                self.r.spoil(&mut block);
                self.cell.packet_from_phone(&block);
            }
            30..=36 => {
                if self.r.below(3) == 0 {
                    self.tune(Tuned::Dedicated);
                }
                self.signal();
                self.listen(self.now as usize % 40);
            }
            37 => self.cell.send_settings("http://nemu/"),
            38 => {
                self.cell.want_broadcast(self.r.octet());
                self.cell.set_clock(self.now, self.r.next() >> 24, self.r.octet() as i8 % 80);
            }
            40..=47 => self.mail(),
            _ => self.now += self.r.pick(&[1_000, 1_000_000, 15_000_000]),
        }
        if self.r.below(3) == 0 {
            let mut waiting = 0;
            while let Some(packet) = self.cell.take_packet() {
                assert!(packet.len() <= LONGEST);
                waiting += 1;
            }
            assert!(waiting <= 64);
            self.packets += waiting;
        }
    }
}

#[test]
fn a_phone_may_say_anything() {
    let variable = |name| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    let until = Instant::now() + Duration::from_secs(variable("FUZZ_SECONDS").unwrap_or(0));
    let (mut seed, one) = (variable("FUZZ_SEED").unwrap_or(1), variable("FUZZ_SEED").is_some());
    let (mut frames, mut packets, mut texts, mut slowest) = (0, 0, [0; 3], Duration::ZERO);
    loop {
        // shown if it fails
        println!("FUZZ_SEED={seed}");
        let mut phone = Phone::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        if seed % 4 != 0 {
            phone.cell.take_texts();
        }
        for _ in 0..300 {
            let start = Instant::now();
            phone.step();
            slowest = slowest.max(start.elapsed());
        }
        (frames, packets) = (frames + phone.frames, packets + phone.packets);
        for (all, new) in texts.iter_mut().zip([phone.written, phone.brought, phone.results]) {
            *all += new;
        }
        seed += 1;
        if one || seed > 20 && Instant::now() >= until {
            break;
        }
    }
    println!("{} runs, {frames} frames to the phone, {packets} packets from it, texts written, brought and done {texts:?}, the slowest step {slowest:?}", seed - 1);
    assert!(one || frames > 100 && packets > 100 && texts.iter().all(|&n| n > 100), "it must get far enough: {frames} frames, {packets} packets, {texts:?}");
}

/// Answers wait for the phone, which is slow, or does not listen at all.
#[test]
fn answers_that_nobody_fetches_have_a_limit() {
    const ASKED: usize = 5000;
    let mut phone = Phone::new(1);
    phone.tune(Tuned::Common);
    phone.cell.access(0, 0x78);
    phone.tune(Tuned::Packet);
    let attach = checked([&[1, 0xC0, 1][..], &ATTACH].concat());
    for number in 0..ASKED {
        // the name of the phone in each, as it is not told that the network knows it
        let more = if number + 1 < ASKED { 0x3C } else { 0 };
        let head = [more, 3, (number as u8) << 1, (attach.len() as u8) << 2 | 1, 0x80, 0, 0, 1];
        phone.cell.packet_from_phone(&[&head[..], &attach].concat());
    }
    phone.listen(100_000);
    assert!(phone.frames > 0 && phone.frames <= 200, "{} answers were kept for {ASKED} questions", phone.frames);
}

#[test]
fn bursts_and_signalling_have_a_limit() {
    let mut phone = Phone::new(1);
    phone.tune(Tuned::Common);
    for _ in 0..1000 {
        phone.cell.access(0, 0xA7);
    }
    let assigned = (0..5000).filter(|_| {
        phone.now = next_frame(phone.now);
        phone.cell.to_phone(phone.now).is_some()
    });
    assert_eq!(assigned.count(), 8);

    phone.tune(Tuned::Dedicated);
    phone.start(0, &[5, 0x24, 0x78]);
    for _ in 0..1000 {
        let control = phone.links[0].sent << 1;
        phone.links[0].sent = (phone.links[0].sent + 1) & 7;
        phone.block(0, control, &[5, 0x24, 0x78], false);
    }
    phone.listen(51 * 1000);
    assert!((2..=65).contains(&phone.heard), "{} messages", phone.heard);
}
