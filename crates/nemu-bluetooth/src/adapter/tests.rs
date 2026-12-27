use super::*;

const PEER: Address = [1, 2, 3, 4, 5, 6];
const STRANGER: Address = [9, 9, 9, 9, 9, 9];

fn all(a: &mut Adapter) -> Vec<Vec<u8>> {
    std::iter::from_fn(|| a.to_phone(ANSWER)).collect()
}

fn command(a: &mut Adapter, opcode: u16, parameters: &[u8]) {
    let [lo, hi] = opcode.to_le_bytes();
    // with the padding of the 2700
    a.from_phone(0, &[&[1, lo, hi, parameters.len() as u8], parameters, &[0]].concat());
}

/// The adapter takes the next command, which must be this one, and confirms it.
fn takes(a: &mut Adapter, opcode: u16) -> Vec<u8> {
    let packet = a.next_command().expect("a command");
    let [lo, hi] = opcode.to_le_bytes();
    assert_eq!(packet[..2], [lo, hi]);
    a.from_event(&[0x0E, 4, 7, lo, hi, 0]);
    packet
}

/// With a link to [`PEER`], and nothing under way.
fn linked(only: Option<Address>) -> Adapter {
    let mut a = Adapter::new(310, only);
    a.from_event(&[&[CONNECTION_REQUEST, 10], &PEER[..], &[4, 2, 0x5A, 1]].concat());
    command(&mut a, 0x0409, &[&PEER[..], &[1]].concat());
    takes(&mut a, 0x0409);
    a.from_event(&[&[CONNECTION_COMPLETE, 11, 0, 0x2A, 0], &PEER[..], &[1, 0]].concat());
    assert_eq!((all(&mut a).len(), a.links().collect::<Vec<_>>()), (3, vec![0x2A]));
    a
}

#[test]
fn only_known_commands_reach_the_adapter_and_each_has_an_answer() {
    let mut passed = Vec::new();
    for opcode in (0..=u16::MAX).filter(|&o| o != 0x0C35) {
        for length in [0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 13, 20, 22, 23, 248] {
            let mut a = Adapter::new(310, None);
            command(&mut a, opcode, &vec![0; length]);
            let (sent, answers) = (a.next_command(), all(&mut a));
            assert_ne!(sent.is_some(), answers.len() == 1, "{opcode:04X} with {length}");
            passed.extend(sent.map(|_| opcode));
        }
    }
    // those of a maker, tests, stored keys, sound, and what a phone of 2006 does not know
    let never = |o: &u16| o >> 10 == 0x3F || o >> 10 == 6 || [0x0C11, 0x0C12, 0x0407, 0x0428, 0x0429, 0x0C56].contains(o);
    assert!(!passed.iter().any(never) && passed.contains(&0x0C1A));
}

#[test]
fn commands_go_one_by_one() {
    let mut a = Adapter::new(310, None);
    command(&mut a, 0x1009, &[]);
    command(&mut a, 0x0C1A, &[3]);
    assert!(a.next_command().is_some() && a.next_command().is_none() && a.must_answer());
    // neither the news that it is ready, nor an answer to something else
    a.from_event(&[0x0E, 3, 1, 0, 0]);
    a.from_event(&[0x0E, 4, 1, 0x1A, 0x0C, 0]);
    assert!(all(&mut a).is_empty() && a.next_command().is_none());
    a.from_event(&[0x0E, 10, 5, 0x09, 0x10, 0, 1, 2, 3, 4, 5, 6]);
    assert_eq!(all(&mut a), [[4, 0x0E, 10, 1, 0x09, 0x10, 0, 1, 2, 3, 4, 5, 6]]);
    assert_eq!(a.next_command(), Some(vec![0x1A, 0x0C, 1, 3]));
}

#[test]
fn a_reset_forgets_what_was_before() {
    let mut a = linked(None);
    command(&mut a, 0x0401, &[0x33, 0x8B, 0x9E, 8, 0]);
    assert!(a.next_command().is_some());
    a.power_off();
    assert_eq!((a.next_command(), a.is_on()), (Some(vec![3, 0x0C, 0]), false));
    a.from_event(&[0x0F, 4, 0, 1, 0x01, 0x04]);
    a.from_event(&[INQUIRY_COMPLETE, 1, 0]);
    a.from_event(&[0x0E, 4, 1, 3, 0x0C, 0]);
    assert!(all(&mut a).is_empty(), "the phone's chip has done this, not the phone");
    command(&mut a, 0x1009, &[]);
    assert!(a.next_command().is_some());
}

#[test]
fn data_waits_for_the_news_of_its_connection() {
    let mut a = Adapter::new(310, None);
    command(&mut a, 0x0405, &[&PEER[..], &[0x18, 0xCC, 1, 0, 0, 0, 1]].concat());
    takes(&mut a, 0x0405);
    a.from_data(&[0x2A, 0x20, 2, 0, 7, 8]);
    a.from_data(&[0x2B, 0x20, 1, 0, 7]);
    assert_eq!(all(&mut a).len(), 1);
    a.from_event(&[&[CONNECTION_COMPLETE, 11, 0, 0x2A, 0], &PEER[..], &[1, 0]].concat());
    let got = all(&mut a);
    assert_eq!((got.len(), &got[1][..]), (2, &[2, 0x2A, 0x20, 2, 0, 7, 8][..]));
    // The phone's own: its first part has the mark that all adapters know, and it must fit.
    a.from_phone(0, &[2, 0x2A, 0, 1, 0, 5, 0]);
    a.from_phone(0, &[2, 0x2B, 0, 1, 0, 5, 0]);
    a.from_phone(0, &[2, 0x2A, 0, 9, 0, 5]);
    a.from_phone(0, &[&[2, 0x2A, 0, 0x37, 1][..], &[0; 311]].concat());
    assert_eq!((a.next_data(), a.next_data()), (Some(vec![0x2A, 0x20, 1, 0, 5]), None));
}

#[test]
fn sound_and_strangers_are_refused() {
    let mut a = linked(Some(PEER));
    for (from, kind, with) in [(PEER, 0, 0x040A), (PEER, 2, 0x042A), (STRANGER, 1, 0x040A)] {
        a.from_event(&[&[CONNECTION_REQUEST, 10], &from[..], &[0, 0, 0, kind]].concat());
        assert_eq!(takes(&mut a, with)[3..9], from);
        a.from_event(&[&[CONNECTION_COMPLETE, 11, REFUSED, 0, 0], &from[..], &[kind, 0]].concat());
    }
    let found = |by: Address| [&[INQUIRY_RESULT_WITH_RSSI, 15, 1], &by[..], &[0; 8]].concat();
    a.from_event(&found(STRANGER));
    assert!(all(&mut a).is_empty());
    a.from_event(&found(PEER));
    assert_eq!(all(&mut a).len(), 1);
    command(&mut a, 0x0405, &[&STRANGER[..], &[0; 7]].concat());
    command(&mut a, 0x0419, &[&STRANGER[..], &[0; 4]].concat());
    assert!(a.next_command().is_none() && all(&mut a).len() == 2);
}

#[test]
fn a_phone_that_stands_still_cannot_be_found_and_hangs_up_later() {
    let mut a = linked(None);
    command(&mut a, 0x0C1A, &[3]);
    takes(&mut a, 0x0C1A);
    all(&mut a);
    a.rest(true);
    a.rest(true);
    assert_eq!(takes(&mut a, 0x0C1A)[3], 0);
    a.hang_up();
    assert_eq!(a.next_command(), Some(vec![0x06, 0x04, 3, 0x2A, 0, PEER_POWER_OFF]));
    a.from_event(&[0x0F, 4, 0, 1, 0x06, 0x04]);
    a.from_data(&[0x2A, 0x20, 1, 0, 7]);
    a.from_event(&[DISCONNECTION_COMPLETE, 4, 0, 0x2A, 0, 0x16]);
    a.rest(false);
    assert_eq!(takes(&mut a, 0x0C1A)[3], 3);
    assert_eq!(all(&mut a), [[4, DISCONNECTION_COMPLETE, 4, 0, 0x2A, 0, 0x16]]);
}

#[test]
fn nothing_waits_for_an_adapter_that_is_gone() {
    let mut a = linked(None);
    command(&mut a, 0x0401, &[0x33, 0x8B, 0x9E, 8, 0]);
    takes(&mut a, 0x0401);
    command(&mut a, 0x0419, &[&STRANGER[..], &[0; 4]].concat());
    all(&mut a);
    a.fail();
    let events: Vec<_> = all(&mut a).iter().map(|p| (p[1], p.len())).collect();
    assert_eq!(events, [(COMMAND_STATUS, 7), (INQUIRY_COMPLETE, 4), (NAME_COMPLETE, 258), (DISCONNECTION_COMPLETE, 7)]);
    let mut next = Adapter::new(310, None);
    next.replace(&a);
    assert_eq!(all(&mut next), [[4, HARDWARE_ERROR, 1, 0]]);
    a.power_off();
    next.replace(&a);
    assert!(all(&mut next).is_empty(), "its Bluetooth is off now");
    a.rest(true);
    command(&mut a, 0x0C03, &[]);
    command(&mut a, 0x0C1A, &[3]);
    let done = [[4, 0x0E, 4, 1, 3, 0x0C, 0], [4, 0x0E, 4, 1, 0x1A, 0x0C, 0]];
    assert_eq!((all(&mut a), a.next_command(), a.is_on()), (done.map(Vec::from).into(), None, false));
}

/// What an adapter or somebody on the air may send: anything.
#[test]
fn garbage_does_no_harm() {
    let mut seed = 1u32;
    let mut random = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) as u8
    };
    let (mut events, mut data) = (Parts::events(), Parts::data());
    let mut a = linked(None);
    for round in 0..200_000 {
        let mut part: Vec<u8> = (0..random() % 40).map(|_| random()).collect();
        if let Some(code) = part.first_mut() {
            *code %= 0x30;
        }
        if round % 2 == 0 {
            events.add(&part, |e| a.from_event(e));
            // a length that fits gets further
            if let Some(len) = part.len().checked_sub(2) {
                part[1] = len as u8;
                a.from_event(&part);
            }
            a.from_phone(0, &part);
        } else {
            data.add(&part, |d| a.from_data(d));
            a.from_data(&part);
        }
        assert!(a.early.len() <= EARLY && a.pending.len() <= PENDING && a.links.len() <= LINKS);
        assert!(a.queue.len() <= WAITING + 40 && a.commands.len() <= 2 * WAITING);
        if round % 3 == 0 {
            for packet in all(&mut a) {
                assert!(packet[0] == 2 || packet.len() == 3 + usize::from(packet[2]));
            }
        }
    }
}

#[test]
fn packets_come_in_parts() {
    let mut parts = Parts::events();
    let mut got = Vec::new();
    for part in [&[0x0E][..], &[2, 1], &[2, 3, 0, 5, 1], &[6]] {
        parts.add(part, |p| got.push(p.to_vec()));
    }
    assert_eq!(got, [vec![0x0E, 2, 1, 2], vec![3, 0], vec![5, 1, 6]]);
}
