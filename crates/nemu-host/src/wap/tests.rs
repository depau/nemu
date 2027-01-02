use std::time::Instant;

use super::*;

const GATEWAY: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 1);
const FROM: (u16, SocketAddrV4) = (49998, SocketAddrV4::new(GATEWAY, SESSION));

/// Connect, WTP class 2, with segments: 3000 octets, all options, resume and push, one request, an unknown capability.
/// Headers: Accept wmlc, charsets utf-8 and iso-8859-1;q=0.5, en;q=0.7, sv, and who it is.
fn connect_pdu(id: u8) -> Vec<u8> {
    let can: &[u8] = &[3, 0x80, 0x97, 0x38, 2, 0x82, 0xF0, 2, 0x83, 1, 2, 0x8A, 1];
    let headers = b"\x80\x94\x81\xEA\x81\x02\x84\x33\x83\x02\x99\x47\x83\xF0\xA9Nokia3410/1.0 (05.06)\0";
    let mut pdu = vec![INVOKE << 3 | LAST, 0, id, 2, 0x01, 0x10];
    uint(&mut pdu, can.len());
    uint(&mut pdu, headers.len());
    [&pdu[..], can, headers].concat()
}

fn get_pdu(id: u8, url: &str) -> Vec<u8> {
    let mut pdu = vec![INVOKE << 3 | LAST, 0, id, 2, 0x40];
    uint(&mut pdu, url.len());
    [&pdu[..], url.as_bytes()].concat()
}

fn tell(gateway: &mut Gateway, now: u64, data: &[u8]) -> Vec<Vec<u8>> {
    gateway.from_phone(Duration::from_secs(now), FROM.0, FROM.1, data, "NHM-2", false, |_| false);
    packets(gateway, now)
}

fn packets(gateway: &mut Gateway, now: u64) -> Vec<Vec<u8>> {
    std::iter::from_fn(|| gateway.poll(Duration::from_secs(now))).map(|(from, to, data)| {
        assert_eq!((to, from), FROM);
        data
    }).collect()
}

fn wait(gateway: &mut Gateway, now: u64) -> Vec<Vec<u8>> {
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        let all = packets(gateway, now);
        if !all.is_empty() { return all; }
        thread::sleep(Duration::from_millis(1));
    }
    panic!("no answer");
}

/// A gateway that sends this answer, and has sent its first packets.
fn sending(length: usize, group: Option<usize>) -> (Gateway, Vec<Vec<u8>>) {
    let mut gateway = Gateway::default();
    let pdu = (0..length).map(|i| (i % 251) as u8).collect();
    gateway.add(Duration::ZERO, FROM, 7, group, State::Sending { pdu, first: 0, count: 0, attempts: 0 });
    gateway.send(0, Duration::ZERO, 0);
    let first = packets(&mut gateway, 0);
    (gateway, first)
}

/// The first packet of a 3410 with v5.42 [H]. It takes 100000 octets, and pushes.
const PHONE: &[u8] = b"\x0A\0\x01\x12\x01\x10\x0D\x82t\x04\x80\x86\x8D \x04\x81\x86\x8D \x02\x82@\x80\x94\x80\x95\x80\xA1\x80\x98\x80\x9D\
    \x80\x83\x80\xAE\x80application/x-NokiaGameData\0\x80application/x-mrm-text\0\x80audio/vnd.nok-ringingtone\0\x80ima\
    ge/vnd.nok-picturemessage\0\x80image/vnd.nok-3Dscreensaver\0\x80image/vnd.nok-oplogo\0\x80text/x-co-desc\0\x80appli\
    cation/octet-stream\0\x80text/vnd.sun.j2me.app-descriptor\0\x80application/java-archive\0\x80application/x-java-arc\
    hive\0\x80application/java\0\x83\xD8\x81\x84\x81\x02\xEAQ\x81\x04\x02\x03\xE8=\xA9Nokia3410/1.0 (05.42)\0X-WAP.TOD\
    \0\x01\0";

#[test]
fn the_real_phone_connects() {
    let mut gateway = Gateway::default();
    let reply = tell(&mut gateway, 0, PHONE);
    assert_eq!(reply, [[0x16, 0x80, 1, 0x02, 1, 7, 0, 3, 0x81, 0x8A, 0x78, 2, 0x82, 0]]);
    let client = &gateway.sessions[0].client;
    assert_eq!((client.most, client.charset, &*client.agent, &client.languages[..]), (100_000, Some(Charset::Utf8), "Nokia3410/1.0 (05.42)", &["pl".to_owned()][..]));
    // It repeats it with another first octet, 4.9 seconds later.
    let again = [&[0x0B], &PHONE[1..]].concat();
    assert!(tell(&mut gateway, 5, &again).is_empty());
    assert_eq!(packets(&mut gateway, 8).len(), 1);
}

/// The header fields of WAP-230 appendix B.
#[test]
fn headers_of_the_specification() {
    let mut client = Client::default();
    client.read(b"\x80\x94\x83\x02\x99\x47\x83\x99\x83\xF0\x92\x04\x35\x3f\x45\x11\x90\x03\x00\x88\x01\x84new-range-unit\0X-New-header\0foo\0\x7F\x40\x83\xB4\x10\x83\xB4").unwrap();
    assert_eq!(client.languages, ["en", "en", "sv"], "and nothing of the pages 64 and 16");
    client.read(b"\x83\x02\xB4\x47\x83\x96user-agent\0Nokia\0").unwrap();
    assert_eq!((&client.languages[3..], &*client.agent), (&["it".to_owned(), "de".to_owned()][..], "Nokia"));
    for (headers, charset) in [(&b"\x81\x84"[..], Charset::Latin1), (b"\x81\x84\x81\xEA", Charset::Utf8), (b"\xBB\xEA\xBB\x84", Charset::Utf8), (b"\x81\x80", Charset::Utf8), (b"\x81\x83\x81\x84", Charset::Latin1)] {
        let mut client = Client::default();
        client.read(headers).unwrap();
        assert_eq!(client.charset, Some(charset), "{headers:x?}");
    }
    assert_eq!(content_type(b"\x03\x92\x81\xEA").as_deref(), Some("application/x-www-form-urlencoded; charset=utf-8"));
    assert_eq!(content_type(b"text/x-a\0").as_deref(), Some("text/x-a"));
    assert_eq!([100, 200, 404, 417, 500, 505, 7].map(status), [0x10, 0x20, 0x44, 0x4F, 0x60, 0x65, 0x60]);
}

#[test]
fn a_session_begins_sleeps_and_goes_on() {
    let mut gateway = Gateway::default();
    let reply = tell(&mut gateway, 0, &connect_pdu(1));
    // the identifier's highest bit says who speaks; no push, only resume, and nothing for what is unknown
    assert_eq!(reply, [[0x16, 0x80, 1, 0x02, 1, 8, 0, 2, 0x82, 0x20, 2, 0x83, 1, 1, 0x8A]]);
    let client = &gateway.sessions[0].client;
    assert_eq!((client.most, client.charset, &*client.agent), (3000, Some(Charset::Utf8), "Nokia3410/1.0 (05.06)"));
    assert!(tell(&mut gateway, 0, &[0x18, 0, 1]).is_empty());
    // Suspend, class 0. Then nothing is known at this port.
    assert!(tell(&mut gateway, 1, &[0x0A, 0, 2, 0, 0x08, 1]).is_empty());
    assert_eq!(tell(&mut gateway, 1, &get_pdu(3, "http://nemu/")), [[0x21, 0x80, 3, 0xE1]]);
    let mut gateway = gateway.hang_up();
    assert_eq!(tell(&mut gateway, 2, &[0x0A, 0, 4, 2, 0x09, 1, 0]), [[0x16, 0x80, 4, 0x04, 0x20, 0]]);
    let mut reply = tell(&mut gateway, 2, &get_pdu(5, "http://nemu/"));
    if reply.is_empty() { reply = wait(&mut gateway, 2); }
    assert_eq!(reply[0][3..8], [0x04, 0x20, 3, 0x94, 0x88]);
    // Disconnect
    assert!(tell(&mut gateway, 3, &[0x0A, 0, 6, 0, 0x05, 1]).is_empty());
    assert_eq!(tell(&mut gateway, 3, &[0x0A, 0, 7, 2, 0x09, 1, 0]), [[0x21, 0x80, 7, 0xE1]]);
}

#[test]
fn what_is_not_known_is_refused() {
    let mut gateway = Gateway::default();
    for (packet, reason) in [(&[0x0A, 0, 1, 0x42, 1][..], [0x20, 6]), (&[0x08, 0, 2, 2, 1], [0x20, 4]), (&[0x0A, 0, 3, 1, 1], [0x20, 1]), (&[0x0A, 0, 4, 2, 0x01, 0x20, 0, 0], [0x21, 0xE0])] {
        assert_eq!(tell(&mut gateway, 0, packet), [[reason[0], 0x80, packet[2], reason[1]]]);
    }
    // two packets in one
    let two = [&[0, 4, 0x08, 0, 5, 2, 0x80, 4][..], &[0x08, 0, 6, 2]].concat();
    assert_eq!(tell(&mut gateway, 0, &two), [[0x20, 0x80, 5, 4], [0x20, 0x80, 6, 4]]);
}

#[test]
fn an_answer_comes_again_until_it_is_heard() {
    let (mut gateway, first) = sending(1400, None);
    assert_eq!((first.len(), &first[0][..3], first[0].len()), (1, &[0x16, 0x80, 7][..], 1403));
    assert!(packets(&mut gateway, 7).is_empty());
    let again = packets(&mut gateway, 8);
    assert_eq!((again[0][0], &again[0][1..]), (0x17, &first[0][1..]));
    assert!(tell(&mut gateway, 9, &[0x18, 0, 7]).is_empty());
    assert!(packets(&mut gateway, 30).is_empty() && !gateway.is_idle());
    assert!(packets(&mut gateway, 50).is_empty() && gateway.is_idle());
    // nobody hears it
    let (mut gateway, _) = sending(1400, None);
    let count: usize = (1..200).map(|now| packets(&mut gateway, now).len()).sum();
    assert_eq!((count, gateway.is_idle()), (ATTEMPTS.into(), true));
}

#[test]
fn a_long_answer_goes_in_groups_of_segments() {
    for group in 1..=GROUP {
        let (mut gateway, mut heard) = sending(SEGMENT * 6, Some(group));
        let (mut all, mut number): (Vec<u8>, u8) = (vec![], 0);
        loop {
            assert!(heard.len() <= group && !heard.is_empty());
            let last = heard.len() - 1;
            for (i, packet) in heard.iter().enumerate() {
                let end = if number == 5 { LAST } else if i == last { GROUP_END } else { 0 };
                let header = if number == 0 { vec![RESULT << 3 | end, 0x80, 7] } else { vec![NEXT_RESULT << 3 | end, 0x80, 7, number] };
                assert!(packet.starts_with(&header), "{number} {:x?}", &packet[..4]);
                all.extend(&packet[header.len()..]);
                number += 1;
            }
            // One is missing, and then all are there, twice.
            assert_eq!(tell(&mut gateway, 1, &[0x38, 0, 7, 1, number - 1]).len(), 1);
            let ack = [0x98, 0, 7, 0x19, number - 1];
            heard = tell(&mut gateway, 1, &ack);
            assert!(tell(&mut gateway, 1, &ack).is_empty());
            if number == 6 { break; }
        }
        assert!(heard.is_empty() && all.len() == SEGMENT * 6 && all.iter().enumerate().all(|(i, b)| *b == (i % 251) as u8));
    }
}

#[test]
fn the_phone_is_told_to_wait() {
    let mut gateway = Gateway::default();
    let (_sender, answer) = sync_channel(1);
    gateway.add(Duration::ZERO, FROM, 7, None, State::Working(Job { answer, cancel: Arc::default() }));
    assert!(packets(&mut gateway, 1).is_empty());
    assert_eq!(packets(&mut gateway, 2), [[0x18, 0x80, 7]]);
    assert!(packets(&mut gateway, 9).is_empty());
    // it asks again, as it did not hear that
    assert_eq!(tell(&mut gateway, 9, &[0x0B, 0, 7, 2, 0x40, 0]), [[0x18, 0x80, 7]]);
    tell(&mut gateway, 9, &[0x21, 0, 7, 0xE8]);
    assert!(matches!(gateway.transactions[0].state, State::Done));
}

#[test]
fn without_a_session() {
    let mut gateway = Gateway::default();
    gateway.from_phone(Duration::ZERO, 5, SocketAddrV4::new(GATEWAY, PLAIN), b"\x2A\x40\x0Chttp://nemu/", "NHM-2", false, |_| false);
    let end = Instant::now() + Duration::from_secs(20);
    let (from, to, data) = loop {
        if let Some(packet) = gateway.poll(Duration::ZERO) { break packet; }
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(1));
    };
    assert_eq!((from, to, &data[..7]), (SocketAddrV4::new(GATEWAY, PLAIN), 5, &[0x2A, 0x04, 0x20, 3, 0x94, 0x88, 0x80][..]));
    assert!(wml::show(&data[7..]).unwrap().contains("switched off") && gateway.is_idle());
}

#[test]
fn a_packet_that_asks_for_everything_again_and_again_gets_little() {
    let (mut gateway, _) = sending(20_000, Some(GROUP));
    let all = [&[0][..], &[4, NACK << 3, 0, 7, 0].repeat(290)].concat();
    let sent = tell(&mut gateway, 1, &all).len();
    assert!((GROUP..=WAITING + GROUP).contains(&sent), "{sent}");
}

#[test]
fn nonsense_does_no_harm() {
    let mut gateway = Gateway::default();
    let mut seed = 1u32;
    let mut random = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 24) as u8
    };
    let good = [connect_pdu(1), get_pdu(2, "http://nemu/p/1/2"), b"\x0A\x00\x03\x02\x60\x01\x04a\x03\x92\x81\xEAx=1".to_vec(), vec![0x98, 0, 1, 0x19, 0], vec![0, 5, 0x38, 0, 1, 1, 0]];
    for packet in &good {
        for end in 0..packet.len() { tell(&mut gateway, 0, &packet[..end]); }
    }
    for i in 0..30_000u64 {
        let mut packet = good[usize::from(random()) % good.len()].clone();
        for _ in 0..random() % 4 { let at = usize::from(random()) % packet.len(); packet[at] = random(); }
        // lengths that are far too large
        if i % 7 == 0 { let at = usize::from(random()) % packet.len(); packet.splice(at..at, [0xFF, 0xFF, 0xFF, 0xFF, 0x7F]); }
        gateway.from_phone(Duration::from_millis(i), FROM.0, SocketAddrV4::new(GATEWAY, if i % 5 == 0 { PLAIN } else { SESSION }), &packet, "NHM-2", false, |_| false);
        while gateway.poll(Duration::from_millis(i)).is_some() {}
        assert!(gateway.sessions.len() <= SESSIONS && gateway.transactions.len() <= 2 * TRANSACTIONS + 2, "{}", gateway.transactions.len());
    }
}
