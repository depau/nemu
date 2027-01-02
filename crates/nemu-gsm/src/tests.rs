use super::*;

/// Location updating request of an imaginary phone, with an IMSI of the test network.
const REGISTER: [u8; 18] = [5, 0x48, 0x72, 0, 0xF1, 0x10, 0, 1, 0x33, 8, 0x09, 0x10, 0x10, 0, 0, 0, 0, 0x50];
/// Classmark and identity in a CM service request.
const WHO: [u8; 13] = [3, 0x33, 0x19, 0xA2, 8, 0x09, 0x10, 0x10, 0, 0, 0, 0, 0x50];

/// The phone's side, as simple as the standard lets it be.
struct Phone {
    cell: Cell,
    now: Time,
    /// Every block in both directions, for [`wireshark_agrees`].
    log: Vec<(bool, Channel, u32, Vec<u8>)>,
}

impl Phone {
    fn new(start: Time) -> Self {
        Phone { cell: Cell::new(Network::default()), now: start, log: vec![] }
    }

    /// Everything the cell does in this many frames.
    fn listen(&mut self, frames: u32) -> Vec<Event> {
        let mut events = vec![];
        for _ in 0..frames {
            self.now = next_frame(self.now);
            while let Some(event) = self.cell.to_phone(self.now) {
                if let Event::Block { channel, frame, data } = &event {
                    assert_eq!((frame + 1) % HYPERFRAME as u32, frame_number(self.now), "a block must be over");
                    self.log.push((false, *channel, *frame, data.to_vec()));
                }
                if let Event::Packet { frame, data } = &event {
                    self.log.push((false, Channel::Packet, *frame, data.clone()));
                }
                events.push(event);
            }
        }
        events
    }

    /// Send this on the SDCCH when it is the phone's turn, and wait for the answer.
    fn say(&mut self, block: Block) -> Block {
        while !self.listen(1).contains(&Event::Turn(Channel::Sdcch)) {}
        self.log.push((true, Channel::Sdcch, frame_number(self.now), block.to_vec()));
        self.cell.from_phone(self.now, Channel::Sdcch, &block);
        loop {
            for event in self.listen(1) {
                if let Event::Block { channel: Channel::Sdcch, data, .. } = event {
                    return data;
                }
            }
        }
    }

    /// Ask for a channel, and switch to it.
    fn call(&mut self, first: &[u8]) {
        self.cell.tune(self.now, Tuned::Common);
        let frame = self.cell.access(self.now, 0xA7);
        let events = self.listen(102);
        // pages may follow
        let Some(Event::Block { channel: Channel::Ccch, data, .. }) = events.first() else { panic!("{events:?}") };
        // SDCCH/4, colour code 1, channel 20, then the phone's own burst
        assert_eq!(data[..8], [0x2D, 6, 0x3F, 0, 0x20, 0x20, 20, 0xA7]);
        let time = u32::from(data[8]) << 8 | u32::from(data[9]);
        assert_eq!((time >> 11, time >> 5 & 63, time & 31), (frame / 1326 % 32, frame % 51, frame % 26));
        self.cell.tune(self.now, Tuned::Dedicated);
        let answer = self.say(link::frame(0x01, 0x3F, first, false));
        assert_eq!(answer, link::frame(0x01, 0x73, first, false));
    }

    /// Take the cell's messages up to the end of the conversation.
    fn hear(&mut self) -> Vec<Vec<u8>> {
        let (mut messages, mut message, mut got) = (vec![], vec![], 0);
        let mut block = self.say(link::frame(0x01, 0x03, &[], false));
        loop {
            assert_eq!(block[..2], [0x03, got << 1], "the next number");
            message.extend(&block[3..][..usize::from(block[2] >> 2)]);
            got += 1;
            if block[2] & 2 == 0 {
                messages.push(std::mem::take(&mut message));
                if messages.last().unwrap()[..] == messages::RELEASE {
                    break;
                }
            }
            block = self.say(link::frame(0x03, got << 5 | 1, &[], false));
        }
        self.say(link::frame(0x03, got << 5 | 1, &[], false));
        assert_eq!(self.say(link::frame(0x01, 0x53, &[], false))[1], 0x73);
        self.cell.tune(self.now, Tuned::Common);
        messages
    }
}

fn name(kind: u8) -> [u8; 11] {
    [kind, 9, 0x90, 0, b'N', 0, b'e', 0, b'm', 0, b'u']
}

#[test]
fn a_phone_registers_and_signs_off() {
    // once in the last frames before their numbers start again
    for start in [0, (HYPERFRAME - 60) * 60_000 / 13] {
        let mut p = Phone::new(start);
        p.call(&REGISTER);
        let messages = p.hear();
        assert_eq!(messages[0], [5, 2, 0, 0xF1, 0x10, 0, 1]);
        assert_eq!(messages[1], [&[5, 0x32][..], &name(0x43), &name(0x45)].concat());
        assert_eq!(messages.len(), 3);
        assert!(p.cell.registered());
        assert_eq!(p.listen(5000), [], "nothing to say to a phone in idle mode");
        p.call(&[&[5, 0x01, 0x33], &WHO[4..]].concat());
        assert_eq!(p.hear().len(), 1);
        assert!(!p.cell.registered());
    }
}

#[test]
fn the_network_tells_the_time_that_has_gone_by() {
    let mut p = Phone::new(7_000_000);
    // 15 July 2026, 08:29:58 UTC, in a zone 2 h east
    p.cell.set_clock(1_000_000, 1_784_104_198, 8);
    p.now += 1_800_000_000;
    p.cell.advance_clock(1800);
    p.call(&REGISTER);
    let messages = p.hear();
    assert_eq!(messages[1][24..], [0x47, 0x62, 0x70, 0x51, 0x90, 0x03, 0x40, 0x80]);
}

#[test]
fn dates_and_zones() {
    let element = |utc, zone| Network::default().names(Some((utc, zone)))[25..].to_vec();
    assert_eq!(element(951_827_696, -14), [0x00, 0x20, 0x92, 0x21, 0x43, 0x65, 0x49], "29 February 2000");
    assert_eq!(element(4_102_444_799, 0), [0x99, 0x21, 0x13, 0x32, 0x95, 0x95, 0], "end of 2099");
}

#[test]
fn system_information_forbids_emergency_calls_and_comes_when_wanted() {
    let mut p = Phone::new(0);
    p.cell.tune(0, Tuned::Broadcast);
    let kinds = |events: Vec<Event>| -> Vec<u8> {
        let blocks = events.into_iter().map(|e| match e {
            Event::Block { channel: Channel::Bcch, data, .. } => data,
            _ => panic!("{e:?}"),
        });
        blocks.map(|b| {
            // each type has the bit for access class 10 in another place, and 13 has none
            assert!(b[2] == 0 || b.windows(3).any(|w| w == [0x79, 0x04, 0x00]));
            b[2]
        }).collect()
    };
    assert_eq!(kinds(p.listen(8 * 51)), [0x19, 0x1A, 0x1B, 0x1C, 0x00, 0x1A, 0x1B, 0x1C]);
    p.cell.tune(p.now, Tuned::Common);
    assert_eq!(kinds(p.listen(8 * 51)), [0u8; 0]);
    p.cell.want_broadcast(0b0010_0001);
    assert_eq!(kinds(p.listen(8 * 51)), [0x1B, 0x1C]);
}

#[test]
fn everything_but_registration_is_refused() {
    let release = messages::RELEASE.to_vec();
    // an emergency call, a text message, a supplementary service
    for service in [2, 4, 8] {
        let mut p = Phone::new(0);
        p.call(&[&[5, 0x24, 0x70 | service], &WHO[..]].concat());
        assert_eq!(p.hear(), [vec![5, 0x22, 32], release.clone()]);
    }
    call(&mut Phone::new(0), 0x45);
    // an emergency call on the connection of another one
    call(&mut Phone::new(0), 0x4E);
}

/// Make a call with a setup of two parts.
fn call(p: &mut Phone, kind: u8) {
    p.call(&[&[5, 0x24, 0x71], &WHO[..]].concat());
    assert_eq!(p.say(link::frame(1, 0x03, &[], false)), link::frame(3, 0x00, &[5, 0x21], false));
    let setup = [&[3, kind, 4, 6, 0x60, 4, 2, 0, 5, 0x81][..], &[0x5E, 5, 0x81, 0x55, 0x15, 0x32, 0xF4, 0x15, 2, 1, 1]].concat();
    assert_eq!(p.say(link::frame(1, 0x20, &setup[..20], true)), link::frame(1, 0x21, &[], false));
    let refusal = link::frame(3, 0x42, &[0x83, 0x2A, 8, 2, 0xE0, 0x80 | 29], false);
    assert_eq!(p.say(link::frame(1, 0x22, &setup[20..], false)), refusal);
    assert_eq!(p.say(link::frame(3, 0x41, &[], false)), link::frame(3, 0x44, &messages::RELEASE, false));
}

#[test]
fn a_block_that_comes_twice_counts_once() {
    let mut p = Phone::new(0);
    p.call(&[&[5, 0x24, 0x71], &WHO[..]].concat());
    // the phone did not see the answer to its first frame
    let first = link::frame(0x01, 0x3F, &[&[5, 0x24, 0x71], &WHO[..]].concat(), false);
    assert_eq!(p.say(first)[1], 0x73);
    let accepted = link::frame(3, 0x00, &[5, 0x21], false);
    assert_eq!(p.say(link::frame(1, 0x03, &[], false)), accepted);
    // nor this one: "reject", then the same setup twice
    assert_eq!(p.say(link::frame(3, 0x09, &[], false)), accepted);
    let setup = link::frame(1, 0x20, &[3, 0x45], false);
    assert_eq!(p.say(setup)[..5], [3, 0x22, 6 << 2 | 1, 0x83, 0x2A]);
    assert_eq!(p.say(setup), link::frame(1, 0x21, &[], false));
}

#[test]
fn names_and_codes() {
    assert_eq!(Network::new("x", "001", "012").unwrap().area()[..3], [0x00, 0x21, 0x10]);
    assert_eq!(Network::new("x", "262", "42").unwrap().area()[..3], [0x62, 0xF2, 0x24]);
    for (name, country, network) in [("", "001", "01"), ("x", "01", "001"), ("x", "001", "1"), ("x", "0a1", "01"), ("📱", "001", "01")] {
        assert_eq!(Network::new(name, country, network), None);
    }
}

/// A phone that packs its frames into blocks as this crate's [`packet`] does, and says no more
/// than it must.
struct Data {
    p: Phone,
    /// Control blocks and frames from the network.
    control: Vec<Vec<u8>>,
    frames: Vec<Vec<u8>>,
    partial: Vec<u8>,
}

impl Data {
    /// Registered, and tuned to the common channel.
    fn new() -> Self {
        let mut p = Phone::new(0);
        p.call(&REGISTER);
        p.hear();
        Data { p, control: vec![], frames: vec![], partial: vec![] }
    }

    /// Send frames in a flow of its own, and take what comes until the network has no more.
    fn exchange(&mut self, frames: &[Vec<u8>]) {
        // each frame begins with a new block; the first names the phone
        let mut blocks = vec![];
        for frame in frames {
            let mut rest = &frame[..];
            while !rest.is_empty() {
                let name: &[u8] = if blocks.is_empty() { &[0x80, 0, 0, 1] } else { &[] };
                let room = 50 - name.len();
                // without a length, the frame goes on; one of 0 says so for a block that is one short
                let (n, lengths) = match rest.len() {
                    n if n > room => (room, vec![]),
                    n if n == room => (room - 1, vec![1]),
                    n => (n, vec![(n as u8) << 2 | 1]),
                };
                let (part, after) = rest.split_at(n);
                rest = after;
                let number = blocks.len() as u8 & 0x7F;
                let head = [0x3C, 1 << 1 | u8::from(!name.is_empty()), number << 1 | u8::from(lengths.is_empty())];
                let mut block = [&head[..], &lengths, name, part].concat();
                block.resize(53, 0x2B);
                blocks.push(block);
            }
        }
        if let Some(last) = blocks.last_mut() {
            last[0] = 0; // the countdown is over
        }
        let mut blocks = VecDeque::from(blocks);
        if blocks.is_empty() {
            let events = self.p.listen(200);
            assert!(matches!(events[..], [Event::Block { channel: Channel::Ccch, data, .. }] if data[3] == 0x30), "{events:?}");
        } else {
            self.p.cell.access(self.p.now, 0x7A);
            let events = self.p.listen(60);
            assert!(matches!(events[..], [Event::Block { channel: Channel::Ccch, data, .. }] if data[3] == 0x10), "{events:?}");
        }
        self.p.cell.tune(self.p.now, Tuned::Packet);
        for _ in 0..600 {
            for event in self.p.listen(1) {
                match event {
                    Event::Turn(Channel::Packet) => (0..BLOCKS).filter_map(|_| blocks.pop_front()).for_each(|b| self.p.cell.packet_from_phone(&b)),
                    Event::Packet { data, .. } if data.len() == 23 => {
                        // a question: control acknowledgement
                        if data[0] & 8 != 0 {
                            self.p.cell.packet_from_phone(&[&[0x40, 0x04][..], &[0x2B; 21]].concat());
                        }
                        self.control.push(data);
                    }
                    Event::Packet { data, .. } => self.take(&data),
                    _ => {}
                }
            }
        }
        assert!(blocks.is_empty());
        self.p.cell.tune(self.p.now, Tuned::Common);
    }

    fn take(&mut self, block: &[u8]) {
        assert_eq!(block.len(), 53);
        let mut at = 3;
        let mut lengths = vec![];
        let mut more = block[2] & 1 == 0;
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
            let frame = std::mem::take(&mut self.partial);
            // the network waits with these, which have a wrong check sum
            if frame[..4] != [0x43, 0xC0, 1, 0x2B] {
                self.frames.push(frame);
            }
            open = length & 2 != 0;
        }
        if open {
            self.partial.extend(&block[at..]);
        }
        if block[1] & 1 != 0 && !self.partial.is_empty() {
            self.frames.push(std::mem::take(&mut self.partial));
        }
        if block[0] & 8 != 0 {
            self.p.cell.packet_from_phone(&[&[0x40, 0x08][..], &[0; 21]].concat());
        }
    }

    /// Attach, and open a connection.
    fn connect(&mut self) {
        self.exchange(&[gprs::unconfirmed(1, &[8, 1, 2, 0xE5, 0xE0])]);
        let accepted = self.frames.pop().unwrap();
        assert_eq!(accepted[3..][..11], [8, 2, 1, 0xE0, 0x11, 0, 0xF1, 0x10, 0, 1, 1]);
        // the access point "nemu", and a wish to know who to ask for names
        let wish = [0x28, 5, 4, b'n', b'e', b'm', b'u', 0x27, 4, 0x80, 0, 0x0D, 0];
        self.exchange(&[gprs::unconfirmed(1, &[&[0x0A, 0x41, 5, 3, 3, 0, 0, 0, 2, 1, 0x21][..], &wish].concat())]);
        let active = self.frames.pop().unwrap();
        assert_eq!(active[3..5], [0x8A, 0x42]);
        assert!(active.windows(4).any(|w| w == PHONE) && active.windows(7).any(|w| w == [0, 0x0D, 4, 10, 0, 0, 1]));
        assert!(self.p.cell.connected() && self.frames.is_empty());
    }
}

/// An IP packet as frames of the connection above.
fn packed(packet: &[u8]) -> Vec<Vec<u8>> {
    let mut parts = packet.chunks(400).peekable();
    let mut frames = vec![];
    let mut head = vec![0x65, 0, 0, 0];
    while let Some(part) = parts.next() {
        head[0] |= u8::from(parts.peek().is_some()) << 4;
        frames.push(gprs::unconfirmed(3, &[&head, part].concat()));
        head = vec![0x25, 0, 0];
    }
    frames
}

#[test]
fn packets_go_both_ways() {
    let mut d = Data::new();
    d.p.cell.send_packet(&[1; 40]);
    assert!(!d.p.cell.connected() && !d.p.cell.has_room() || d.p.cell.packets.queue.is_empty(), "lost without a connection");
    d.connect();
    // lengths at which a frame ends just before, at and after the end of a block
    for n in (28..140).chain([499, 500, LONGEST]) {
        let packet: Vec<u8> = (0..n).map(|i| (i * 7 + n) as u8).collect();
        d.exchange(&packed(&packet));
        assert_eq!(d.p.cell.take_packet().as_ref(), Some(&packet), "{n} from the phone");
        d.p.cell.send_packet(&packet);
        d.p.cell.send_packet(&packet[1..]);
        d.exchange(&[]);
        let mut got: Vec<Vec<u8>> = vec![vec![]];
        for frame in std::mem::take(&mut d.frames) {
            let (head, data) = (frame[3], &frame[..frame.len() - 3]);
            got.last_mut().unwrap().extend(&data[if head & 0x40 != 0 { 7 } else { 6 }..]);
            if head & 0x10 == 0 {
                got.push(vec![]);
            }
        }
        assert_eq!(got, [&packet[..], &packet[1..], &[]], "{n} to the phone");
    }
}

#[test]
fn a_phone_that_does_not_come_is_left_alone() {
    let mut d = Data::new();
    d.connect();
    d.p.cell.send_packet(&[1; 40]);
    assert_eq!(d.p.listen(20 * 434).len(), 5);
    d.p.cell.send_packet(&[1; 40]);
    assert_eq!(d.p.listen(20 * 434), [], "until it is heard again");
    // it detaches: no more packets
    d.exchange(&[gprs::unconfirmed(1, &[8, 5, 1])]);
    assert!(!d.p.cell.connected());
}

#[test]
fn a_phone_that_looks_away_is_called_when_it_is_back() {
    let mut d = Data::new();
    d.connect();
    d.p.cell.send_packet(&[1; 40]);
    d.p.cell.look_away(d.p.now);
    assert_eq!(d.p.listen(434), []);
    d.p.cell.tune(d.p.now, Tuned::Common);
    assert!(!d.p.listen(434).is_empty());
}

#[test]
fn a_phone_that_wants_to_send_a_lot_can_do_it_once_in_each_visit() {
    // it names itself, and sends all it has
    let sends = |packets: &mut packet::Packets| {
        packets.turn();
        packets.turn();
        packets.from_phone(&[&[0, 3, 0, 45 << 2 | 1, 0x80, 0, 0, 1], &[9; 45][..]].concat());
        while packets.to_phone().is_none_or(|b| b[..2] != [0x48, 0x24]) {}
        packets.from_phone(&[0x41, 0x07, 0]);
    };
    let wish = wish(0);
    for length in 90..200 {
        let mut packets = packet::Packets::default();
        // no length in a block looks like these
        packets.queue.extend([vec![4; length], vec![8; length], vec![12; 1500]]);
        packets.open_up();
        sends(&mut packets);
        let begun = packets.to_phone().unwrap();
        assert_eq!(begun[3..], [4; 50]);
        packets.from_phone(&wish);
        let got = |packets: &mut packet::Packets, what: u8, end: &dyn Fn(&[u8]) -> bool| {
            let mut got = 0;
            loop {
                let Some(block) = packets.to_phone() else { continue };
                if end(&block) {
                    return got;
                }
                assert!(!block[3..].contains(&(what + 4)), "the next frame waits");
                got += block[3..].iter().filter(|&&b| b == what).count();
            }
        };
        assert_eq!(50 + got(&mut packets, 4, &|b| b[..2] == [0x40, 0x28]), length, "it may send after this frame");
        sends(&mut packets);
        assert_eq!(packets.to_phone().unwrap()[3..], [8; 50]);
        packets.from_phone(&wish);
        assert_eq!(50 + got(&mut packets, 8, &|b| b[1] == 3), length, "the flow ends");
        packets.from_phone(&[0x41, 0x07, 0]);
        assert_eq!(packets.to_phone(), None);
        packets.leave();
        packets.queue.clear();
        packets.ask();
        assert!(packets.open_down().is_some(), "it is called to tell its wish again");
        packets.open_up();
        packets.leave();
        assert!((0..100).all(|_| packets.open_down().is_none()), "that was all");
    }
}

/// Downlink ack/nack with the wish for a flow for so many octets.
fn wish(octets: u8) -> Vec<u8> {
    [&[0x41, 0x08][..], &[0; 9], &[0x10, 0, octets >> 4, octets << 4], &[0; 8]].concat()
}

#[test]
fn a_phone_that_wants_to_send_a_little_leaves_first() {
    let mut packets = packet::Packets::default();
    packets.open_up();
    packets.turn();
    packets.turn();
    packets.from_phone(&[&[0, 3, 0, 45 << 2 | 1, 0x80, 0, 0, 1], &[9; 45][..]].concat());
    packets.queue.extend([vec![4; 120], vec![8; 120]]);
    while packets.to_phone().is_none_or(|b| b[..2] != [0x48, 0x24]) {}
    packets.from_phone(&[0x41, 0x07, 0]);
    packets.to_phone().unwrap();
    packets.from_phone(&wish(51));
    let blocks: Vec<_> = std::iter::from_fn(|| packets.to_phone()).collect();
    assert!(blocks.iter().all(|b| b[..2] != [0x40, 0x28]), "no flow here: it would never send again");
    assert_eq!(blocks.last().unwrap()[1], 3, "the flow ends");
    packets.from_phone(&[0x41, 0x07, 0]);
    packets.leave();
    assert_eq!(packets.queue.len(), 1);
    assert!((0..5).all(|_| packets.open_down().is_none()), "it may ask before it is called");
    assert!((0..100).any(|_| packets.open_down().is_some()), "but it does not have to");
}

#[test]
fn a_question_that_the_phone_misses_is_asked_again() {
    let mut packets = packet::Packets::default();
    packets.open_up();
    packets.turn();
    packets.turn();
    packets.from_phone(&[&[0, 3, 0, 45 << 2 | 1, 0x80, 0, 0, 1], &[9; 45][..]].concat());
    packets.queue.push_back(vec![4; 20]);
    while packets.to_phone().is_none_or(|b| b[..2] != [0x48, 0x24]) {}
    packets.from_phone(&[0x41, 0x07, 0]);
    let mut asked = 0;
    for _ in 0..40 {
        if let Some(block) = packets.to_phone() {
            assert_eq!(block[1] & 1, 0, "the flow does not end without an answer");
            asked += block[0] >> 3 & 1;
        }
    }
    assert!(asked > 4);
    packets.from_phone(&wish(0));
    assert_eq!(packets.to_phone().unwrap()[..2], [0x40, 0x28]);
}

#[test]
fn a_phone_that_asks_for_one_block_is_called() {
    let mut d = Data::new();
    d.connect();
    d.p.listen(500);
    d.p.cell.access(d.p.now, 0x72);
    let heard = d.p.listen(100);
    assert_eq!(heard.len(), 1);
    assert!(d.p.cell.packets.calls());
}

#[test]
fn nonsense_on_the_packet_channel_does_no_harm() {
    let mut d = Data::new();
    d.connect();
    let mut seed = 1u32;
    let mut random = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 24) as u8
    };
    d.p.cell.access(d.p.now, 0x7A);
    d.p.cell.tune(d.p.now, Tuned::Packet);
    let (mut out, area) = (VecDeque::new(), [0; 6]);
    for i in 0..20_000 {
        let length = random() as usize % 54;
        let block: Vec<u8> = (0..length).map(|_| random()).collect();
        d.p.cell.packet_from_phone(&block);
        d.p.cell.gprs.hear(&gprs::unconfirmed([1, 3][i % 2], &block), &area, &mut out);
        d.p.listen(1);
        out.clear();
        while d.p.cell.take_packet().is_some() {}
    }
}

#[test]
fn a_phone_that_does_not_answer_is_let_go() {
    let mut p = Phone::new(0);
    p.call(&REGISTER);
    p.hear();
    p.cell.deliver(vec![1; 30]);
    assert_eq!(p.listen(STARTS as u32 - 600), [], "it is still starting");
    p.call(&[&[6, 0x27, 7, 3, 0x33, 0x19, 0xA2][..], &REGISTER[9..18]].concat());
    let released = |p: &Phone| p.log.iter().filter(|(up, _, _, block)| !up && block[3..6] == messages::RELEASE).count();
    let before = released(&p);
    // it starts the link and is silent then
    p.say(link::frame(0x01, 0x03, &[], false));
    p.say(link::frame(0x0F, 0x73, &[], false));
    p.listen(PATIENCE as u32 - 1000);
    assert_eq!(released(&p), before);
    p.listen(1100);
    assert!(released(&p) > before);
    assert!(p.cell.take_delivered().is_none() && !p.cell.can_deliver(), "it is kept for later");
}

/// The phone's side of the link for text messages.
#[test]
fn the_settings_come_as_a_text_message() {
    let mut p = Phone::new(0);
    p.cell.send_settings("http://nemu/");
    p.call(&REGISTER);
    p.hear();
    let events = p.listen(3000);
    let Some(Event::Block { channel: Channel::Ccch, data, .. }) = events.first() else { panic!("{events:?}") };
    // a page with the number from the registration
    assert_eq!(data[..4], [12 << 2 | 1, 6, 0x21, 0]);
    assert_eq!(data[4..13], [&[8], &REGISTER[10..18]].concat());
    // for 30 s, and then not for a while
    let calls = events.len();
    assert!(calls >= 27, "{calls}");
    assert!((380..385).contains(&(calls + p.listen(9000).len())));

    p.call(&[&[6, 0x27, 7, 3, 0x33, 0x19, 0xA2][..], &REGISTER[9..18]].concat());
    let mut document: Vec<u8> = vec![];
    let (mut got, mut sent) = (0, 0);
    let mut message: Vec<u8> = vec![];
    let mut block = p.say(link::frame(0x01, 0x03, &[], false));
    assert_eq!(block[..2], [0x0F, 0x3F], "the network starts the link");
    block = p.say(link::frame(0x0F, 0x73, &[], false));
    while p.cell.is_sending() {
        assert_eq!((block[0], block[1] >> 1 & 7), (0x0F, got));
        message.extend(&block[3..][..usize::from(block[2] >> 2)]);
        got = (got + 1) % 8;
        if block[2] & 2 != 0 {
            block = p.say(link::frame(0x0F, got << 5 | 1, &[], false));
            continue;
        }
        if message[1] == 1 {
            // behind the header with the port and the number of the part
            let at = message.windows(4).position(|w| w == [0x0B, 0x84, 0xC0, 0x02]).unwrap() + 9;
            assert!(message.len() - at + 12 <= 140);
            document.extend(&message[at..]);
            p.say(link::frame(0x0D, got << 5 | sent << 1, &[0x89, 4], false));
            sent += 1;
            block = p.say(link::frame(0x0D, got << 5 | sent << 1, &[0x89, 1, 2, 2, 1], false));
            sent += 1;
        } else {
            block = p.say(link::frame(0x0F, got << 5 | 1, &[], false));
        }
        message.clear();
    }
    assert_eq!(document[..9], [1, 6, 47, 0x1F, 45, 0xB6, 0x91, 0x80, 0x92]);
    assert!(document.windows(12).any(|w| w == b"http://nemu/"));
}

impl Phone {
    /// Send a message on the link for text messages, and return the answer when it is complete.
    fn say_mail(&mut self, numbers: &mut (u8, u8), message: &[u8]) -> Vec<Vec<u8>> {
        self.say_on(0x0C, numbers, message)
    }

    fn say_on(&mut self, link: u8, numbers: &mut (u8, u8), message: &[u8]) -> Vec<Vec<u8>> {
        let (link_up, link_down) = (link | 1, link | 3);
        let (sent, got) = numbers;
        let parts: Vec<_> = message.chunks(20).collect();
        let (mut heard, mut partial) = (vec![], vec![]);
        let mut take = |block: Block, got: &mut u8| {
            if block[0] == link_down && block[1] & 1 == 0 {
                assert_eq!(block[1] >> 1 & 7, *got);
                *got = (*got + 1) % 8;
                partial.extend(&block[3..][..usize::from(block[2] >> 2)]);
                if block[2] & 2 == 0 {
                    heard.push(std::mem::take(&mut partial));
                }
            }
        };
        for (i, part) in parts.iter().enumerate() {
            let block = self.say(link::frame(link_up, *got << 5 | *sent << 1, part, i + 1 < parts.len()));
            *sent = (*sent + 1) % 8;
            take(block, got);
        }
        for _ in 0..4 {
            let block = self.say(link::frame(link_down, *got << 5 | 1, &[], false));
            take(block, got);
        }
        heard
    }
}

/// CP-DATA with RP-DATA to a message centre, with an SMS-SUBMIT of 10 octets to 6368.
fn submit(number: u8, length: u8) -> Vec<u8> {
    let message = [&[0x21, number, 4, 0x81, 0x36, 0x86, 0, 4, length], &[number; 10][..]].concat();
    let relay = [&[0, number, 0, 3, 0x81, 0x36, 0x86, message.len() as u8], &message[..]].concat();
    [&[9, 1, relay.len() as u8], &relay[..]].concat()
}

#[test]
fn a_phone_sends_text_messages() {
    let mut p = Phone::new(0);
    p.cell.take_texts();
    p.call(&[&[5, 0x24, 0x74], &WHO[..]].concat());
    assert_eq!(p.say(link::frame(1, 0x03, &[], false)), link::frame(3, 0x00, &[5, 0x21], false));
    assert_eq!(p.say(link::frame(0x0D, 0x3F, &[], false))[..2], [0x0D, 0x73], "the phone starts the link");
    let mut numbers = (0, 0);
    for (number, answer) in [(1, Ok(())), (2, Err(1))] {
        assert_eq!(p.say_mail(&mut numbers, &submit(number, 10)), [[0x89, 4]]);
        let sent = p.cell.take_sent().unwrap();
        assert_eq!((&sent.to[..], sent.report, &sent.text.data[..]), ("6368", Some(number), &[number; 10][..]));
        assert_eq!(p.cell.take_sent(), None);
        if number == 1 {
            // it wants to send another one
            let accepted = p.say(link::frame(1, 1 << 5 | 0, &[&[5, 0x24, 0x74], &WHO[..]].concat(), false));
            assert_eq!(accepted[..5], [3, 1 << 5 | 1 << 1, 2 << 2 | 1, 5, 0x21]);
            p.say(link::frame(3, 2 << 5 | 1, &[], false));
        }
        p.cell.answer_sent(answer.is_ok());
        let expected = match answer {
            Ok(()) => vec![0x89, 1, 2, 3, number],
            Err(cause) => vec![0x89, 1, 4, 5, number, 1, cause],
        };
        assert_eq!(p.say_mail(&mut numbers, &[9, 4]), [expected]);
    }
    let releases = p.log.iter().filter(|(up, channel, _, block)| !up && *channel == Channel::Sdcch && block[3..6] == messages::RELEASE);
    assert_eq!(releases.count(), 1, "after the last one");
}

/// The network answers a call of data itself, also where nobody takes calls: the phones of
/// others hear nothing of it. Where it does not, such a call is like any other.
#[test]
fn a_call_of_data_is_for_the_network() {
    for (data, calls) in [(true, false), (true, true), (false, true), (false, false)] {
        let mut p = Phone::new(0);
        if data { p.cell.take_data(); }
        if calls { p.cell.take_calls(); }
        p.call(&REGISTER);
        p.hear();
        p.call(&[&[5, 0x24, 0x71], &WHO[..]].concat());
        assert_eq!(p.say(link::frame(1, 0x03, &[], false)), link::frame(3, 0x00, &[5, 0x21], false));
        let setup = [3, 0x45, 4, 7, 0xA2, 0x88, 0x81, 0x21, 0x15, 0x63, 0xA6, 0x5E, 3, 0x81, 0x36, 0x86];
        let first = p.say_on(0, &mut (0, 1), &setup).remove(0);
        assert_eq!(first[..2], [0x83, if data || calls { 2 } else { 0x2A }], "{data} {calls}");
        assert_eq!(p.cell.call.as_ref().is_some_and(|call| call.data), data);
        assert_eq!(p.cell.take_call(), (calls && !data).then(|| CallEvent::Dials("6368".into())));
    }
}

#[test]
fn a_phone_calls_and_is_called() {
    let mut p = Phone::new(0);
    p.cell.take_calls();
    // still no emergency call
    call(&mut p, 0x4E);
    p.cell.tune(p.now, Tuned::Common);
    assert!(p.cell.take_call().is_none() && !p.cell.can_call());
    p.call(&REGISTER);
    p.hear();

    p.call(&[&[5, 0x24, 0x71], &WHO[..]].concat());
    assert_eq!(p.say(link::frame(1, 0x03, &[], false)), link::frame(3, 0x00, &[5, 0x21], false));
    let mut numbers = (0, 1);
    let mut say = |p: &mut Phone, message: &[u8]| p.say_on(0, &mut numbers, message);
    let setup = [&[3, 0x45, 4, 6, 0x60, 4, 2, 0, 5, 0x81][..], &[0x5E, 5, 0x81, 0x55, 0x15, 0x32, 0xF4, 0x15, 2, 1, 1]].concat();
    assert_eq!(say(&mut p, &setup), [[0x83, 2]]);
    assert_eq!(p.cell.take_call(), Some(CallEvent::Dials("5551234".into())));
    p.cell.other_rings();
    assert_eq!(say(&mut p, &[]), [[0x83, 1]]);
    p.cell.other_answers();
    assert_eq!(say(&mut p, &[]), [[0x83, 7]]);
    assert!(say(&mut p, &[3, 0x4F]).is_empty());
    assert_eq!(say(&mut p, &[3, 0x75, 0x2C, 0x35]), [[0x83, 0x36, 0x2C, 0x35]], "a key");
    assert_eq!(say(&mut p, &setup.iter().enumerate().map(|(i, b)| if i == 0 { 0x13 } else { *b }).collect::<Vec<_>>())[0][..2], [0x93, 0x2A], "a second call");
    p.cell.hang_up(cause::BUSY);
    assert_eq!(say(&mut p, &[]), [[0x83, 0x25, 2, 0xE2, 0x80 | 17]]);
    assert_eq!(say(&mut p, &[3, 0x6D]), [&[0x83, 0x2A][..], &messages::RELEASE]);
    p.cell.tune(p.now, Tuned::Common);
    assert_eq!(p.cell.take_call(), None);

    let comes = [&[6, 0x27, 7, 3, 0x33, 0x19, 0xA2][..], &REGISTER[9..18]].concat();
    for leaves in [false, true] {
        assert!(p.cell.can_call());
        p.cell.call("870840");
        p.call(&comes);
        let mut numbers = (0, 0);
        let mut say = |p: &mut Phone, message: &[u8]| p.say_on(0, &mut numbers, message);
        assert_eq!(say(&mut p, &[]), [[3, 5, 4, 1, 0xA0, 0x34, 1, 0x5C, 4, 0x81, 0x78, 0x80, 0x04]]);
        assert!(say(&mut p, &[0x83, 8]).is_empty() && say(&mut p, &[0x83, 0x41]).is_empty());
        assert_eq!(p.cell.take_call(), Some(CallEvent::Rings));
        if leaves {
            p.cell.tune(p.now, Tuned::Common);
            assert_eq!(p.cell.take_call(), Some(CallEvent::Ends(cause::AWAY)));
            continue;
        }
        assert_eq!(say(&mut p, &[0x83, 7]), [[3, 0x0F]]);
        assert_eq!(p.cell.take_call(), Some(CallEvent::Answers));
        assert_eq!(say(&mut p, &[0x83, 0x65, 2, 0xE0, 0x90]), [[3, 0x2D]]);
        assert_eq!(p.cell.take_call(), Some(CallEvent::Ends(cause::NORMAL)));
        assert_eq!(say(&mut p, &[0x83, 0x2A]), [messages::RELEASE]);
        p.cell.tune(p.now, Tuned::Common);
        assert_eq!(p.cell.take_call(), None);
    }

    p.cell.call("870840");
    p.listen(2400);
    assert_eq!(p.cell.take_call(), Some(CallEvent::Ends(cause::AWAY)), "it does not come");
    assert!(p.cell.can_call());
}

/// What the network wants to say while the phone changes its channel comes on the new one.
#[test]
fn a_call_goes_on_over_the_channel_for_speech() {
    let mut p = Phone::new(0);
    p.cell.take_calls();
    p.call(&REGISTER);
    p.hear();
    p.call(&[&[5, 0x24, 0x71], &WHO[..]].concat());
    p.say(link::frame(1, 0x03, &[], false));
    let mut numbers = (0, 1);
    let setup = [3, 5, 4, 1, 0xA0, 0x5E, 2, 0x81, 0x21];
    assert_eq!(p.say_on(0, &mut numbers, &setup), [[0x83, 2]]);
    assert_eq!(p.cell.take_call(), Some(CallEvent::Dials("12".into())));
    p.cell.assign_channel();
    p.cell.assign_channel();
    p.cell.other_rings();
    // it goes at once, without a confirmation
    let command = p.say(link::frame(3, numbers.1 << 5 | 1, &[], false));
    assert_eq!(command[3..11], [6, 0x2E, 9, 0x20, 20, 5, 0x63, 1]);
    p.cell.change_channel(p.now, true);
    assert!(p.cell.on_traffic() && p.cell.take_call().is_none());
    assert_eq!(p.say(link::frame(1, 0x3F, &[], false))[1], 0x73);
    let mut numbers = (0, 0);
    assert_eq!(p.say_on(0, &mut numbers, &[6, 0x29, 0]), [[0x83, 1]]);
    p.cell.hang_up(cause::NORMAL);
    assert_eq!(p.say_on(0, &mut numbers, &[]), [[0x83, 0x25, 2, 0xE2, 0x90]]);
    assert_eq!(p.say_on(0, &mut numbers, &[3, 0x2D]), [&[0x83, 0x2A][..], &messages::RELEASE]);
    p.cell.tune(p.now, Tuned::Common);
    assert!(!p.cell.on_traffic() && p.cell.can_call());
}

#[test]
fn a_damaged_text_message_is_refused() {
    let mut p = Phone::new(0);
    p.cell.take_texts();
    p.call(&[&[5, 0x24, 0x74], &WHO[..]].concat());
    p.say(link::frame(1, 0x03, &[], false));
    p.say(link::frame(0x0D, 0x3F, &[], false));
    assert_eq!(p.say_mail(&mut (0, 0), &submit(1, 11)), [vec![0x89, 4], vec![0x89, 1, 4, 5, 1, 1, 95]]);
    assert_eq!(p.cell.take_sent(), None);
}

#[test]
fn disconnect_finishes_an_in_flight_message_before_release_without_replaying_later_messages() {
    let mut link = Link::default();
    link.from_phone(&link::frame(1, 0x3F, &[], false));
    assert_eq!(link.to_phone()[1], 0x73);
    link.send(vec![0x12; 21]);
    link.send(vec![0x34; 21]);
    let first = link.to_phone();
    assert_eq!(first[2], 20 << 2 | 3, "the first part is already in flight");
    link.finish_with(messages::RELEASE.to_vec());
    link.from_phone(&link::frame(1, 1 << 5 | 1, &[], false));
    let last = link.to_phone();
    assert_eq!(&last[2..4], &[5, 0x12], "finish the same segmented message");
    link.from_phone(&link::frame(1, 2 << 5 | 1, &[], false));
    let released = link.to_phone();
    assert_eq!(&released[3..6], &messages::RELEASE);
    link.from_phone(&link::frame(1, 3 << 5 | 1, &[], false));
    assert_eq!(link.to_phone()[2], 1, "the later message must not be replayed");
}

#[test]
fn disconnect_keeps_local_registration_but_drops_external_work() {
    let mut p = Phone::new(0);
    p.call(&REGISTER);
    p.hear();
    p.cell.take_texts();
    p.cell.take_calls();
    p.cell.set_clock(p.now, 1_800_000_000, 4);
    let identity = p.cell.identity.clone();
    let clock = p.cell.clock;
    p.cell.deliver(vec![1, 2, 3]);
    p.cell.call("12345");
    p.cell.sent = Some(Sent { to: String::from("12"), report: None, text: text::Text::default() });
    p.cell.delivered = Some(Ok(()));
    p.cell.gprs.packets.push_back(vec![0x45; 20]);
    p.cell.packets.queue.push_back(vec![0x45; 20]);
    p.cell.events.push_back(Event::Turn(Channel::Sdcch));
    p.cell.call_events.push_back(CallEvent::Rings);
    p.cell.disconnect();
    assert!(p.cell.registered() && p.cell.can_deliver() && p.cell.can_call());
    assert_eq!((p.cell.identity.clone(), p.cell.clock), (identity, clock));
    assert_eq!(p.cell.take_sent(), None);
    assert_eq!(p.cell.take_delivered(), None);
    assert_eq!(p.cell.take_packet(), None);
    assert_eq!(p.cell.take_call(), Some(CallEvent::Ends(cause::AWAY)));
    assert_eq!(p.cell.take_call(), None);
    p.cell.tune(p.now, Tuned::Common);
    assert!(p.listen(1000).is_empty(), "old messages and packets must not be delivered again");
}

#[test]
fn a_phone_that_went_back_to_a_snapshot_keeps_its_data_connection() {
    let mut d = Data::new();
    d.connect();
    d.exchange(&packed(&[1; 40]));
    d.p.cell.send_packet(&[2; 40]);
    d.p.cell.disconnect();
    assert!(d.p.cell.connected());
    assert_eq!(d.p.cell.take_packet(), None, "what it sent before is gone");
    d.p.cell.tune(d.p.now, Tuned::Common); // it has found the cell again
    d.exchange(&packed(&[3; 40]));
    assert_eq!(d.p.cell.take_packet(), Some(vec![3; 40]));
}

/// An independent look at the contents of all blocks, if `tshark` is installed.
#[test]
fn wireshark_agrees() {
    let mut p = Phone::new(0);
    p.cell.set_clock(0, 1_784_104_198, 8);
    p.cell.tune(0, Tuned::Broadcast);
    p.listen(8 * 51);
    p.call(&REGISTER);
    p.hear();
    call(&mut p, 0x45);
    let mut d = Data::new();
    d.connect();
    d.p.cell.send_packet(&[0x45; 100]);
    d.exchange(&[]);
    p.log.append(&mut d.p.log);

    // a capture file of IPv4 packets with UDP and GSMTAP
    let mut file = [0xA1B2_C3D4u32, 0x0002_0004, 0, 0, 65_535, 228].map(u32::to_be_bytes).concat();
    for (up, channel, frame, data) in &p.log {
        let channel = match channel {
            Channel::Bcch => 1,
            Channel::Ccch => 2,
            Channel::Sdcch => 7,
            Channel::Tch => 8,
            Channel::Sacch => 0x87,
            Channel::Packet => 11,
        };
        let [high, low] = (ARFCN | u16::from(*up) << 14).to_be_bytes();
        let size = data.len() as u8 + 44;
        let mut packet = vec![0x45, 0, 0, size, 0, 0, 0, 0, 64, 17, 0, 0, 127, 0, 0, 1, 127, 0, 0, 1];
        packet.extend([0x12, 0x79, 0x12, 0x79, 0, size - 20, 0, 0]);
        packet.extend([2, 4, 1, 0, high, low, 0, 0]);
        packet.extend(frame.to_be_bytes());
        packet.extend([channel, 0, 0, 0]);
        packet.extend(data);
        file.extend([0, *frame, size.into(), size.into()].map(u32::to_be_bytes).concat());
        file.extend(packet);
    }
    let path = std::env::temp_dir().join(format!("nemu-gsm-{}.pcap", std::process::id()));
    std::fs::write(&path, file).unwrap();
    let run = std::process::Command::new("tshark").args(["-n", "-T", "fields", "-e", "_ws.expert.message", "-e", "_ws.col.info", "-r"]).arg(&path).output();
    std::fs::remove_file(&path).unwrap();
    let Ok(run) = run else {
        eprintln!("skipping: tshark is not installed");
        return;
    };
    let text = String::from_utf8(run.stdout).unwrap();
    assert_eq!(text.lines().count(), p.log.len(), "{}", String::from_utf8_lossy(&run.stderr));
    for line in text.lines() {
        assert!(line.starts_with('\t'), "{line}");
    }
    for name in ["Type 1", "Type 2", "Type 3", "Type 4", "Type 5", "Type 6", "Type 13", "PACKET_UPLINK_ACK_NACK", "PACKET_DOWNLINK_ASSIGNMENT", "GPRS DL DATA", "Immediate Assignment", "Location Updating Accept", "MM Information", "CM Service Accept", "Release Complete", "Channel Release"] {
        assert!(text.contains(name), "no {name}: {text}");
    }
}

/// A phone can be saved in a call of data: what waits on its traffic channel stays behind.
#[test]
fn saves_without_the_traffic_channel() {
    let mut cell = Cell::new(Network::default());
    cell.events = [
        Event::Turn(Channel::Tch),
        Event::Turn(Channel::Sdcch),
    ].into();
    let saved: Cell = serde_json::from_slice(&serde_json::to_vec(&cell).unwrap()).unwrap();
    assert_eq!(saved.events, [Event::Turn(Channel::Sdcch)]);
}
