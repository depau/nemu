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
