use super::*;

/// Everything for the phone until `end`, in 1 ms steps, with the time in ms.
fn packets(c: &mut Controller, from: Time, end: Time) -> Vec<(Time, Vec<u8>)> {
    let times = (from..=end).step_by(1000);
    times.flat_map(|t| std::iter::from_fn(|| c.to_phone(t)).map(|p| (t / 1000, p)).collect::<Vec<_>>()).collect()
}

#[test]
fn a_search_alone_takes_its_time_and_finds_nothing() {
    let mut c = Controller::default();
    // for 8 * 1.28 s, padded like the 2700's packets
    let inquiry = [1, 0x01, 0x04, 5, 0x33, 0x8B, 0x9E, 8, 0, 0];
    c.from_phone(0, &inquiry);
    c.from_phone(2000, &inquiry);
    assert_eq!(
        packets(&mut c, 0, 20_000_000),
        [
            (1, vec![4, 0x0F, 4, 0, 1, 0x01, 0x04]),
            (3, vec![4, 0x0F, 4, DISALLOWED, 1, 0x01, 0x04]),
            (10_241, vec![4, 1, 1, 0]),
        ]
    );
}

#[test]
fn a_reset_ends_a_search_and_keeps_the_address() {
    let mut c = Controller::default();
    c.set_address([1, 2, 3, 4, 5, 2]);
    c.from_phone(0, &[1, 0x01, 0x04, 5, 0x33, 0x8B, 0x9E, 8, 0]);
    c.from_phone(5000, &[1, 0x03, 0x0C, 0]);
    c.from_phone(6000, &[1, 0x09, 0x10, 0]);
    assert_eq!(
        packets(&mut c, 5000, 20_000_000),
        [
            (6, vec![4, 0x0E, 4, 1, 0x03, 0x0C, 0]),
            (7, vec![4, 0x0E, 10, 1, 0x09, 0x10, 0, 1, 2, 3, 4, 5, 2]),
        ]
    );
}

#[test]
fn every_command_gets_an_answer() {
    // The 2700 resets the chip after 8.4 s without one.
    for opcode in (0x0400..0x0C80u16).chain(0x1000..0x1010).filter(|&o| o != 0x0C35) {
        let mut c = Controller::default();
        let [lo, hi] = opcode.to_le_bytes();
        c.from_phone(0, &[&[1, lo, hi, 13], &[0; 13][..]].concat());
        let first = c.to_phone(ANSWER).unwrap_or_else(|| panic!("{opcode:04X}"));
        let answered = match first[..] {
            [4, 0x0E, _, 1, l, h, ..] | [4, 0x0F, 4, _, 1, l, h] => [l, h],
            _ => panic!("{opcode:04X}: {first:02X?}"),
        };
        assert_eq!(answered, [lo, hi]);
    }
}

/// Two phones in range of each other. `run` carries everything between them.
struct Pair([Controller; 2], Time);

const A: Address = [1, 0, 0, 0, 0, 2];
const B: Address = [2, 0, 0, 0, 0, 2];
const GENERAL: [u8; 3] = [0x33, 0x8B, 0x9E];
const LIMITED: [u8; 3] = [0x00, 0x8B, 0x9E];

impl Pair {
    fn new() -> Self {
        let mut pair = Pair(Default::default(), 0);
        pair.0[0].set_address(A);
        pair.0[1].set_address(B);
        pair
    }

    /// Give `command` to a phone's controller.
    fn send(&mut self, phone: usize, opcode: u16, parameters: &[u8]) {
        let [lo, hi] = opcode.to_le_bytes();
        self.0[phone].from_phone(self.1, &[&[1, lo, hi, parameters.len() as u8], parameters].concat());
    }

    /// Let this time pass. What both phones got, but the answers to commands.
    fn run(&mut self, time: Time) -> [Vec<Vec<u8>>; 2] {
        let mut got = [vec![], vec![]];
        for _ in 0..time / 500 {
            self.1 += 500;
            let states = [0, 1].map(|i| self.0[i].state());
            for (i, state) in states.into_iter().rev().enumerate() {
                self.0[i].in_range(state);
                while let Some((to, message)) = self.0[i].to_air() {
                    assert_eq!(to, [B, A][i]);
                    self.0[1 - i].from_air(self.1, [A, B][i], message);
                }
                while let Some(p) = self.0[i].to_phone(self.1) {
                    if !matches!(p[..], [4, COMMAND_COMPLETE | COMMAND_STATUS, ..]) {
                        got[i].push(p);
                    }
                }
            }
        }
        got
    }

    /// Phone 0 calls phone 1, which accepts. Both have handle 1.
    fn connect(&mut self) {
        self.send(1, 0x0C1A, &[2]);
        self.run(5000);
        self.send(0, 0x0405, &[&B[..], &[0x18, 0xCC, 1, 0, 0, 0, 1]].concat());
        assert_eq!(self.run(5000), [vec![], vec![vec![4, 4, 10, 1, 0, 0, 0, 0, 2, 0, 0, 0, 1]]]);
        self.send(1, 0x0409, &[&A[..], &[1]].concat());
        let complete = |of: Address| [&[4, 3, 11, 0, 1, 0], &of[..], &[1, 0]].concat();
        assert_eq!(self.run(5000), [vec![complete(B)], vec![complete(A)]]);
    }
}

#[test]
fn a_search_finds_a_phone_that_listens_for_its_code() {
    let mut pair = Pair::new();
    pair.send(1, 0x0C24, &[4, 2, 0x5A]);
    pair.send(1, 0x0C13, b"phone B");
    pair.send(0, 0x0C45, &[1]);
    let search = |pair: &mut Pair, code: [u8; 3]| {
        pair.send(0, 0x0401, &[code[0], code[1], code[2], 8, 0]);
        pair.run(11_000_000)[0].iter().filter(|p| p[1] == INQUIRY_RESULT_WITH_RSSI).cloned().collect::<Vec<_>>()
    };
    assert_eq!(search(&mut pair, GENERAL), [[0; 0]; 0], "not visible yet");
    pair.send(1, 0x0C1A, &[3]);
    let found = [&[4, 0x22, 15, 1], &B[..], &[1, 0, 4, 2, 0x5A, 0, 0, 0xCE]].concat();
    assert_eq!(search(&mut pair, GENERAL), std::slice::from_ref(&found));
    assert_eq!(search(&mut pair, LIMITED), [[0; 0]; 0]);
    // as Rally 3D does on the host's phone
    pair.send(1, 0x0C3A, &[&[2], &LIMITED[..], &GENERAL].concat());
    assert_eq!(search(&mut pair, LIMITED), [found]);

    pair.send(0, 0x0419, &[&B[..], &[1, 0, 0, 0]].concat());
    let name = &pair.run(10_000)[0][0];
    assert_eq!((&name[..10], &name[10..18]), (&[&[4, 7, 255, 0], &B[..]].concat()[..], &b"phone B\0"[..]));
}

#[test]
fn data_waits_until_the_phone_has_room() {
    let mut pair = Pair::new();
    // phone 1 takes two packets at a time
    pair.send(1, 0x0C33, &[0xFD, 3, 64, 2, 0, 1, 0]);
    pair.send(1, 0x0C31, &[1]);
    pair.connect();
    for n in 0..3 {
        // with a byte of padding
        pair.0[0].from_phone(pair.1, &[2, 1, 0x20, 1, 0, n, 0]);
    }
    let taken = vec![4, 0x13, 5, 1, 1, 0, 1, 0];
    assert_eq!(pair.run(5000), [vec![taken.clone(); 2], vec![vec![2, 1, 0x20, 1, 0, 0], vec![2, 1, 0x20, 1, 0, 1]]]);
    pair.send(1, 0x0C35, &[1, 1, 0, 1, 0]);
    assert_eq!(pair.run(5000), [vec![taken], vec![vec![2, 1, 0x20, 1, 0, 2]]]);
}

/// A phone does not confirm what came over a connection that has ended.
#[test]
fn an_ended_connection_leaves_its_room() {
    let mut pair = Pair::new();
    pair.send(1, 0x0C33, &[0xFD, 3, 64, 1, 0, 1, 0]);
    pair.send(1, 0x0C31, &[1]);
    for _ in 0..3 {
        pair.connect();
        pair.0[0].from_phone(pair.1, &[2, 1, 0x20, 1, 0, 7]);
        assert_eq!(pair.run(5000)[1], [vec![2, 1, 0x20, 1, 0, 7]]);
        pair.send(0, 0x0406, &[1, 0, 0x13]);
        pair.run(5000);
        // too late, and for no connection
        pair.send(1, 0x0C35, &[1, 1, 0, 1, 0]);
    }
}

#[test]
fn a_connection_ends_on_both_sides() {
    let ended = |reason| vec![vec![4, 5, 4, 0, 1, 0, reason]];
    let mut pair = Pair::new();
    pair.connect();
    pair.send(0, 0x0406, &[1, 0, 0x13]);
    assert_eq!(pair.run(5000), [ended(ENDED_HERE), ended(0x13)]);
    assert!(!pair.0[0].needs_real_time() && !pair.0[1].needs_real_time());

    // the firmware switches Bluetooth off
    pair.connect();
    pair.0[0].power_off();
    assert_eq!(pair.run(5000), [vec![], ended(PEER_POWER_OFF)]);

    // the network is gone, with data that the phone did not take
    pair.connect();
    pair.0[1].from_air(pair.1, A, Air::Data { flags: BEGINS, bytes: vec![1] });
    pair.0[1].out_of_range(pair.1, A);
    assert_eq!(pair.0[1].to_phone(pair.1), Some(ended(LINK_LOST).remove(0)));
    assert_eq!(pair.0[1].to_phone(pair.1), None);
}

#[test]
fn a_call_without_an_answer_ends_in_time() {
    let mut pair = Pair::new();
    let call = [&B[..], &[0x18, 0xCC, 1, 0, 0, 0, 1]].concat();
    let failed = |status, of: Address| [&[4, 3, 11, status, 1, 0], &of[..], &[1, 0]].concat();
    pair.send(0, 0x0C18, &[0x80, 0x10]); // 2.64 s
    pair.send(0, 0x0405, &call);
    assert_eq!(pair.run(2_600_000), [const { Vec::<Vec<u8>>::new() }; 2], "phone 1 does not take calls");
    assert_eq!(pair.run(100_000), [vec![failed(PAGE_TIMEOUT, B)], vec![]]);

    // its firmware does not decide: this phone gives up first, then the other one
    pair.send(1, 0x0C1A, &[2]);
    pair.run(5000);
    pair.send(0, 0x0405, &call);
    let [a, b] = pair.run(6_000_000);
    assert_eq!((a, &b[1..]), (vec![failed(PAGE_TIMEOUT, B)], &[failed(ACCEPT_TIMEOUT, A)][..]));

    // it does, but too late
    pair.send(0, 0x0405, &call);
    pair.run(3_000_000);
    pair.send(1, 0x0409, &[&A[..], &[1]].concat());
    assert_eq!(pair.run(5000)[1], [failed(0, A), vec![4, 5, 4, 0, 1, 0, LINK_LOST]]);
    assert!(!pair.0[0].needs_real_time() && !pair.0[1].needs_real_time());
}

#[test]
fn two_phones_that_call_each_other_get_one_connection() {
    let mut pair = Pair::new();
    for i in 0..2 {
        pair.send(i, 0x0C1A, &[2]);
    }
    pair.run(5000);
    for (i, to) in [B, A].iter().enumerate() {
        pair.send(i, 0x0405, &[&to[..], &[0x18, 0xCC, 1, 0, 0, 0, 1]].concat());
    }
    let [a, b] = pair.run(5000);
    assert_eq!(a, [[0; 0]; 0], "the lower address goes on calling");
    assert_eq!([b[0][1], b[0][3], b[1][1]], [CONNECTION_COMPLETE, PAGE_TIMEOUT, CONNECTION_REQUEST]);
    pair.send(1, 0x0409, &[&A[..], &[1]].concat());
    let [a, b] = pair.run(5000);
    assert_eq!([&a[0][..4], &b[0][..4]], [[4, 3, 11, 0]; 2]);
}

#[test]
fn a_phone_that_floods_loses_its_link() {
    let mut pair = Pair::new();
    pair.connect();
    let data = |len| Air::Data { flags: BEGINS, bytes: vec![0; len] };
    pair.0[1].from_air(pair.1, A, data(1022));
    assert_eq!(pair.0[1].links().count(), 0, "longer than what fits");

    let mut pair = Pair::new();
    pair.connect();
    for _ in 0..10_000 {
        pair.0[1].from_air(pair.1, A, data(1021));
        pair.0[1].from_air(pair.1, A, Air::Page { secure: false });
    }
    assert!(pair.0[1].queue.len() < 2 * WAITING);
}

#[test]
fn phones_pair_with_a_pin_and_know_each_other_later() {
    let request = |event, of: Address| vec![[&[4, event, 6], &of[..]].concat()];
    let done = |status| vec![vec![4, AUTHENTICATION_COMPLETE, 3, status, 1, 0]];
    let pin = |to: Address, pin: &[u8; 4]| [&to[..], &[4], pin, &[0; 12]].concat();
    let mut pair = Pair::new();
    pair.connect();
    let mut key = [0; 16];
    for (typed, status) in [(b"4321", AUTHENTICATION_FAILED), (b"1234", 0)] {
        pair.send(0, 0x0411, &[1, 0]);
        assert_eq!(pair.run(5000), [request(LINK_KEY_REQUEST, B), vec![]]);
        pair.send(0, 0x040C, &B);
        assert_eq!(pair.run(5000), [request(PIN_REQUEST, B), vec![]]);
        pair.send(0, 0x040D, &pin(B, b"1234"));
        assert_eq!(pair.run(5000), [vec![], request(PIN_REQUEST, A)]);
        pair.send(1, 0x040D, &pin(A, typed));
        let [mut a, b] = pair.run(5000);
        assert_eq!(a.pop(), done(status).pop());
        if status == 0 {
            key = a[0][9..25].try_into().unwrap();
            let told = |of: Address| vec![[&[4, LINK_KEY, 23], &of[..], &key, &[0]].concat()];
            assert_eq!([a, b], [told(B), told(A)]);
        } else {
            assert!(a.is_empty() && b.is_empty());
        }
    }
    // later, the other way round
    pair.send(1, 0x0406, &[1, 0, 0x13]);
    pair.run(5000);
    pair.connect();
    let with_key = |of: Address, key: [u8; 16]| [&of[..], &key].concat();
    for (theirs, status) in [(Some(key), 0), (Some([9; 16]), AUTHENTICATION_FAILED), (None, KEY_MISSING)] {
        pair.send(1, 0x0411, &[1, 0]);
        assert_eq!(pair.run(5000), [vec![], request(LINK_KEY_REQUEST, A)]);
        pair.send(1, 0x040B, &with_key(A, key));
        assert_eq!(pair.run(5000), [request(LINK_KEY_REQUEST, B), vec![]]);
        match theirs {
            Some(key) => pair.send(0, 0x040B, &with_key(B, key)),
            None => pair.send(0, 0x040C, &B),
        }
        assert_eq!(pair.run(5000), [vec![], done(status)]);
    }
    pair.send(1, 0x0413, &[1, 0, 1]);
    let encrypted = vec![vec![4, ENCRYPTION_CHANGE, 4, 0, 1, 0, 1]];
    assert_eq!(pair.run(5000), [encrypted.clone(), encrypted]);
}

#[test]
fn a_connection_that_must_be_secure_waits_for_the_pin() {
    let complete = |status, of: Address| [&[4, 3, 11, status, 1, 0], &of[..], &[1, 0]].concat();
    let pin = |to: Address, pin: &[u8; 4]| [&to[..], &[4], pin, &[0; 12]].concat();
    for (secure, caller_asks) in [([1, 0], true), ([0, 1], false), ([1, 1], true)] {
        for (typed, status) in [(b"1234", 0), (b"4321", AUTHENTICATION_FAILED)] {
            let mut pair = Pair::new();
            pair.send(1, 0x0C1A, &[2]);
            (0..2).for_each(|i| pair.send(i, 0x0C20, &[secure[i]]));
            pair.run(5000);
            pair.send(0, 0x0405, &[&B[..], &[0x18, 0xCC, 1, 0, 0, 0, 1]].concat());
            pair.run(5000);
            pair.send(1, 0x0409, &[&A[..], &[1]].concat());
            let (asks, asked) = if caller_asks { (0, 1) } else { (1, 0) };
            let of = [B, A];
            let got = pair.run(5000);
            assert_eq!(got[asks], [[&[4, LINK_KEY_REQUEST, 6], &of[asks][..]].concat()], "{secure:?}");
            assert!(got[asked].is_empty(), "nobody is connected yet");
            pair.send(asks, 0x040C, &of[asks]);
            pair.run(5000);
            pair.send(asks, 0x040D, &pin(of[asks], b"1234"));
            assert_eq!(pair.run(5000)[asked], [[&[4, PIN_REQUEST, 6], &of[asked][..]].concat()]);
            pair.send(asked, 0x040D, &pin(of[asked], typed));
            let got = pair.run(5000);
            assert_eq!(got.each_ref().map(|g| g.last()), [Some(&complete(status, B)), Some(&complete(status, A))]);
            assert_eq!(got.map(|g| g.len()), [if status == 0 { 2 } else { 1 }; 2], "with a key");
            assert_eq!(pair.0[0].needs_real_time(), status == 0);
        }
    }

    // the user does not want to type one
    let mut pair = Pair::new();
    pair.send(1, 0x0C1A, &[2]);
    pair.send(0, 0x0C20, &[1]);
    pair.run(5000);
    pair.send(0, 0x0405, &[&B[..], &[0x18, 0xCC, 1, 0, 0, 0, 1]].concat());
    pair.run(5000);
    pair.send(1, 0x0409, &[&A[..], &[1]].concat());
    pair.run(5000);
    pair.send(0, 0x040C, &B);
    pair.run(5000);
    pair.send(0, 0x040E, &B);
    assert_eq!(pair.run(5000), [vec![complete(KEY_MISSING, B)], vec![complete(KEY_MISSING, A)]]);
}

/// The other phone, or its user, stops in the middle of it.
#[test]
fn nobody_waits_for_ever_for_a_proof() {
    let minute = 60_000_000;
    // every link is taken by somebody who calls and never proves who it is
    let mut c = Controller::default();
    c.set_address(A);
    c.from_phone(0, &[1, 0x1A, 0x0C, 1, 3]);
    for n in 0..LINKS as u8 {
        let peer = [n, 7, 7, 7, 7, 7];
        c.from_air(0, peer, Air::Page { secure: true });
        c.from_phone(0, &[&[1, 0x09, 0x04, 7], &peer[..], &[1]].concat());
    }
    packets(&mut c, 0, minute / 2);
    assert_eq!(c.links().count(), LINKS);
    let last = packets(&mut c, minute, minute + 2_000_000);
    assert_eq!(last.iter().filter(|(_, p)| p[1] == CONNECTION_COMPLETE && p[3] == NO_RESPONSE).count(), LINKS);
    assert_eq!(c.links().count(), 0);
    let hangups = std::iter::from_fn(|| c.to_air()).filter(|(_, m)| *m == Air::Hangup { reason: NO_RESPONSE });
    assert_eq!(hangups.count(), LINKS);

    // on an open link, only the proof ends
    let mut pair = Pair::new();
    pair.connect();
    pair.send(0, 0x0411, &[1, 0]);
    pair.run(5000);
    pair.send(0, 0x040B, &[&B[..], &[5; 16]].concat());
    let now = pair.1;
    pair.0[0].to_phone(now); // the other phone never hears of it
    pair.0[0].to_air();
    let got = packets(&mut pair.0[0], now, now + minute + 2_000_000);
    assert_eq!(got.last().unwrap().1, [4, AUTHENTICATION_COMPLETE, 3, NO_RESPONSE, 1, 0]);
    assert_eq!(pair.0[0].links().count(), 1);
    pair.send(0, 0x0411, &[1, 0]);
    assert!(pair.run(5000)[0].contains(&[&[4, LINK_KEY_REQUEST, 6], &B[..]].concat()), "it may ask again");
}

/// The same on an open link, when the phone's own firmware or user does not answer.
#[test]
fn an_open_link_does_not_wait_for_ever_either() {
    let minute = 60_000_000;
    for asks in [true, false] {
        let mut pair = Pair::new();
        pair.connect();
        if asks {
            pair.send(0, 0x0411, &[1, 0]);
        } else {
            pair.0[0].from_air(pair.1, B, Air::Proof([5; 16]));
        }
        let now = pair.1;
        let got = packets(&mut pair.0[0], now, now + minute + 2_000_000);
        assert!(got.iter().any(|(_, p)| p[1] == LINK_KEY_REQUEST));
        let told = got.iter().any(|(_, p)| p[..] == [4, AUTHENTICATION_COMPLETE, 3, NO_RESPONSE, 1, 0]);
        assert_eq!(told, asks);
        let answer = (B, Air::Authenticated { status: NO_RESPONSE });
        assert_eq!(std::iter::from_fn(|| pair.0[0].to_air()).any(|m| m == answer), !asks);
        // then it can be asked again
        pair.0[0].from_air(now + 2 * minute, B, Air::Pin(vec![1]));
        assert!(packets(&mut pair.0[0], now + 2 * minute, now + 2 * minute + 5000).iter().any(|(_, p)| p[1] == PIN_REQUEST));
    }
}

/// Its call never got to somebody who came later, so that one cannot answer it.
#[test]
fn nobody_else_answers_a_call() {
    let mut c = Controller::default();
    c.set_address(A);
    c.in_range(State { address: B, connectable: true, ..State::default() });
    c.from_phone(0, &[&[1, 0x05, 0x04, 13], &B[..], &[0x18, 0xCC, 1, 0, 0, 0, 1]].concat());
    assert_eq!(c.to_air(), Some((B, Air::Page { secure: false })));
    c.out_of_range(1000, B);
    c.in_range(State { address: B, connectable: true, ..State::default() });
    c.from_air(2000, B, Air::Answer { status: 0, secure: false });
    let got = packets(&mut c, 0, 10_000_000);
    assert!(got.iter().any(|(_, p)| p[1] == CONNECTION_COMPLETE && p[3] == PAGE_TIMEOUT), "{got:?}");
}
