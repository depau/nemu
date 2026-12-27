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
    log: Vec<(bool, Channel, u32, Block)>,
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
                    self.log.push((false, *channel, *frame, *data));
                }
                events.push(event);
            }
        }
        events
    }

    /// Send this on the SDCCH when it is the phone's turn, and wait for the answer.
    fn say(&mut self, block: Block) -> Block {
        while !self.listen(1).contains(&Event::Turn(Channel::Sdcch)) {}
        self.log.push((true, Channel::Sdcch, frame_number(self.now), block));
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
        let [Event::Block { channel: Channel::Ccch, data, .. }] = events[..] else { panic!("{events:?}") };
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
            // each type has the bit for access class 10 in another place
            let end = usize::from(b[0] >> 2) + 1;
            assert_eq!(b[end - 3..end], [0x79, 0x04, 0x00]);
            b[2]
        }).collect()
    };
    assert_eq!(kinds(p.listen(8 * 51)), [0x19, 0x1A, 0x1B, 0x1C, 0x1B, 0x1A, 0x1B, 0x1C]);
    p.cell.tune(p.now, Tuned::Common);
    assert_eq!(kinds(p.listen(8 * 51)), []);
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

    // a capture file of IPv4 packets with UDP and GSMTAP
    let mut file = [0xA1B2_C3D4u32, 0x0002_0004, 0, 0, 65_535, 228].map(u32::to_be_bytes).concat();
    for (up, channel, frame, data) in &p.log {
        let channel = match channel {
            Channel::Bcch => 1,
            Channel::Ccch => 2,
            Channel::Sdcch => 7,
            Channel::Sacch => 0x87,
        };
        let [high, low] = (ARFCN | u16::from(*up) << 14).to_be_bytes();
        let mut packet = vec![0x45, 0, 0, 67, 0, 0, 0, 0, 64, 17, 0, 0, 127, 0, 0, 1, 127, 0, 0, 1];
        packet.extend([0x12, 0x79, 0x12, 0x79, 0, 47, 0, 0]);
        packet.extend([2, 4, 1, 0, high, low, 0, 0]);
        packet.extend(frame.to_be_bytes());
        packet.extend([channel, 0, 0, 0]);
        packet.extend(data);
        file.extend([0, *frame, 67, 67].map(u32::to_be_bytes).concat());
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
    for name in ["Type 1", "Type 2", "Type 3", "Type 4", "Type 5", "Type 6", "Immediate Assignment", "Location Updating Accept", "MM Information", "CM Service Accept", "Release Complete", "Channel Release"] {
        assert!(text.contains(name), "no {name}: {text}");
    }
}
