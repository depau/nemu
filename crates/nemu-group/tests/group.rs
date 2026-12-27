//! Several phones in one process, over real sockets on this computer.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use nemu_bluetooth::{Address, Air, Controller};
use nemu_group::{Invitation, Joining, Key, Names, Network, Participant, Progress, Reach};

struct Phone {
    bluetooth: Controller,
    group: Participant,
}

/// A phone that others can find and call. The last digits are its address.
fn phone(key: &Key, device: &str, address: u8) -> Phone {
    let mut bluetooth = Controller::default();
    bluetooth.set_address([address, 0, 0, 0, 0, 2]);
    bluetooth.from_phone(0, &[1, 0x1A, 0x0C, 1, 3]);
    let names = Names { device: device.into(), ..Default::default() };
    let mut group = Participant::new(key.clone(), names);
    group.step(&mut bluetooth, 0);
    Phone { bluetooth, group }
}

/// Step all phones until `done`.
fn until(phones: &mut [&mut Phone], mut done: impl FnMut(&mut [&mut Phone]) -> bool) {
    let begin = Instant::now();
    while !done(phones) {
        assert!(begin.elapsed() < Duration::from_secs(10), "it does not happen");
        phones.iter_mut().for_each(|p| p.group.step(&mut p.bluetooth, 0));
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn members(p: &Phone) -> Vec<&str> {
    let mut names: Vec<_> = p.group.members(&p.bluetooth).map(|m| &m.names.device[..]).collect();
    names.sort();
    names
}

/// The tests use the same few ports, so one at a time.
static PORTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn members_find_each_other_and_strangers_do_not() {
    let _ports = PORTS.lock().unwrap_or_else(|e| e.into_inner());
    let (key, other) = (Key::random(), Key::random());
    let (mut a, mut b, mut c) = (phone(&key, "a", 1), phone(&key, "b", 2), phone(&key, "c", 3));
    let mut stranger = phone(&other, "stranger", 4);
    until(&mut [&mut a, &mut b, &mut c, &mut stranger], |p| p[..3].iter().all(|p| members(p).len() == 2));
    assert_eq!([members(&a), members(&b), members(&c)], [["b", "c"], ["a", "c"], ["a", "b"]]);
    assert_eq!(members(&stranger), [""; 0]);

    // a calls b: the message gets there, and only there
    a.bluetooth.from_phone(0, &[1, 0x05, 0x04, 13, 2, 0, 0, 0, 0, 2, 0x18, 0xCC, 1, 0, 0, 0, 1]);
    let mut request = None;
    until(&mut [&mut a, &mut b, &mut c], |p| {
        request = p[1].bluetooth.to_phone(5000).filter(|p| p[1] == 4);
        request.is_some()
    });
    assert_eq!(request.unwrap()[3..9], [1, 0, 0, 0, 0, 2]);
    assert!(!c.bluetooth.needs_real_time());

    // b switches Bluetooth off
    b.bluetooth.power_off();
    until(&mut [&mut a, &mut b, &mut c], |p| p[1].group.port().is_none() && p[0].group.members(&p[0].bluetooth).count() == 1);
    b.bluetooth.from_phone(0, &[1, 0x1A, 0x0C, 1, 3]);
    until(&mut [&mut a, &mut b, &mut c], |p| p.iter().all(|p| p.group.members(&p.bluetooth).count() == 2));
}

#[test]
fn who_does_not_know_the_key_gets_no_answer() {
    let _ports = PORTS.lock().unwrap_or_else(|e| e.into_inner());
    let mut a = phone(&Key::random(), "a", 1);
    let port = a.group.port().unwrap();
    let mut answer_to = |bytes: &[u8]| {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all(bytes).unwrap();
        stream.set_nonblocking(true).unwrap();
        let mut answer = Vec::new();
        until(&mut [&mut a], |_| stream.read_to_end(&mut answer).is_ok());
        answer
    };
    assert_eq!(answer_to(&[&[1, 0, 48], &[7; 48][..]].concat()), []);
    assert_eq!(answer_to(b"GET / HTTP/1.1\r\n\r\n"), [1], "the version of the protocol");
    assert_eq!(answer_to(&[]), [], "it does not wait for ever");
}

/// Strangers knock at every port as fast as they can, and hold what they get.
#[test]
fn strangers_cannot_keep_members_out() {
    let _ports = PORTS.lock().unwrap_or_else(|e| e.into_inner());
    // what a member sent at the time, and somebody has recorded
    let (key, first) = {
        let mut a = phone(&Key::random(), "a", 1);
        let listener = nemu_group::PORTS.clone().find_map(|p| TcpListener::bind((Ipv4Addr::LOCALHOST, p)).ok()).unwrap();
        listener.set_nonblocking(true).unwrap();
        let (key, mut first) = (Key::random(), [0; 51]);
        a.group = Participant::new(key.clone(), Names::default());
        let mut stream = None;
        until(&mut [&mut a], |_| {
            stream = listener.accept().ok();
            stream.is_some()
        });
        let mut stream = stream.unwrap().0;
        stream.set_nonblocking(false).unwrap();
        a.group.step(&mut a.bluetooth, 0);
        stream.read_exact(&mut first).unwrap();
        (key, first)
    };
    for says in [&[][..], &[1, 0, 48], &first] {
        let stop = AtomicBool::new(false);
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    let mut held = std::collections::VecDeque::new();
                    while !stop.load(Ordering::Relaxed) {
                        for port in nemu_group::PORTS {
                            let to = (Ipv4Addr::LOCALHOST, port).into();
                            if let Ok(mut stream) = TcpStream::connect_timeout(&to, Duration::from_millis(5)) {
                                let _ = stream.write_all(says);
                                held.push_back(stream);
                            }
                        }
                        held.drain(..held.len().saturating_sub(200));
                    }
                });
            }
            let mut a = phone(&key, "a", 1);
            let begin = Instant::now();
            until(&mut [&mut a], |_| begin.elapsed() > Duration::from_secs(1));
            let (begin, mut b) = (Instant::now(), phone(&key, "b", 2));
            let there = |p: &mut [&mut Phone]| p.iter().all(|p| p.group.members(&p.bluetooth).count() == 1);
            let both = &mut [&mut a, &mut b];
            while !there(both) && begin.elapsed() < Duration::from_secs(30) {
                both.iter_mut().for_each(|p| p.group.step(&mut p.bluetooth, 0));
                std::thread::sleep(Duration::from_millis(5));
            }
            stop.store(true, Ordering::Relaxed);
            println!("{} bytes: {:?}", says.len(), begin.elapsed());
            assert!(begin.elapsed() < Duration::from_secs(30), "{} bytes", says.len());
        });
    }
}

#[test]
fn a_copy_of_a_phone_stays_out_of_range() {
    let _ports = PORTS.lock().unwrap_or_else(|e| e.into_inner());
    let key = Key::random();
    let own: Address = [1, 0, 0, 0, 0, 2];
    let mut a = phone(&key, "a", 1);
    let mut b = phone(&key, "b", 2);
    until(&mut [&mut a, &mut b], |p| p.iter().all(|p| p.group.members(&p.bluetooth).count() == 1));
    std::thread::sleep(Duration::from_millis(50)); // two starts in the same instant are not decided
    let mut copy = phone(&key, "copy", 1);
    until(&mut [&mut a, &mut b, &mut copy], |p| p[2].group.same_address(own).is_some());
    let begin = Instant::now();
    until(&mut [&mut a, &mut b, &mut copy], |_| begin.elapsed() > Duration::from_millis(300));
    assert_eq!(copy.group.same_address(own).map(|n| &n.device[..]), Some("a"));
    assert_eq!((a.group.same_address(own), members(&a), members(&b)), (None, vec!["b"], vec!["a"]));
    // b's messages still go to a
    b.bluetooth.from_air(0, own, Air::Answer { status: 0, secure: false });
    a.bluetooth.from_phone(0, &[1, 0x01, 0x04, 5, 0x33, 0x8B, 0x9E, 8, 1]);
    assert!(std::iter::from_fn(|| a.bluetooth.to_phone(3_000_000)).any(|p| p[1] == 2 && p[4] == 2), "a finds b");
}

/// `from` calls `to`, and that one accepts.
fn connect(phones: &mut [&mut Phone], from: usize, to: usize) {
    let address = |p: &Phone| p.bluetooth.state().address;
    let [caller, called] = [address(phones[from]), address(phones[to])];
    let command = |opcode: [u8; 2], address: Address, rest: &[u8]| {
        [&[1, opcode[0], opcode[1], 6 + rest.len() as u8], &address[..], rest].concat()
    };
    phones[from].bluetooth.from_phone(0, &command([0x05, 0x04], called, &[0x18, 0xCC, 1, 0, 0, 0, 1]));
    until(phones, |p| p[to].bluetooth.links().any(|a| a == caller));
    phones[to].bluetooth.from_phone(0, &command([0x09, 0x04], caller, &[1]));
    // for the answer
    let begin = Instant::now();
    until(phones, |_| begin.elapsed() > Duration::from_millis(50));
}

fn waits(p: &Phone) -> Option<(&str, bool)> {
    p.group.waiting_for(&p.bluetooth).map(|w| (&w.names.device[..], w.paused))
}

#[test]
fn a_pause_stops_the_linked_phones_and_no_others() {
    let _ports = PORTS.lock().unwrap_or_else(|e| e.into_inner());
    let key = Key::random();
    let [mut a, mut b, mut c, mut d] = [("a", 1), ("b", 2), ("c", 3), ("d", 4)].map(|(name, n)| phone(&key, name, n));
    let phones = &mut [&mut a, &mut b, &mut c, &mut d];
    until(phones, |p| p.iter().all(|p| members(p).len() == 3));
    connect(phones, 0, 1);
    connect(phones, 1, 2);
    assert!(phones.iter().all(|p| waits(p).is_none()));

    // c waits for a through b
    phones[0].group.set_paused(true);
    until(phones, |p| waits(p[2]).is_some());
    assert_eq!([&*phones[1], &*phones[2]].map(waits), [Some(("a", true)); 2]);
    assert_eq!([&*phones[0], &*phones[3]].map(waits), [None; 2]);
    phones[0].group.set_paused(false);
    until(phones, |p| p.iter().all(|p| waits(p).is_none()));

    // in a circle, too
    connect(phones, 2, 0);
    phones[1].group.set_paused(true);
    until(phones, |p| waits(p[0]).is_some() && waits(p[2]).is_some());
    phones[1].group.set_paused(false);
    until(phones, |p| p.iter().all(|p| waits(p).is_none()));

    // without a link it is only out of range
    phones[3].group.set_paused(true);
    until(phones, |p| p[..3].iter().all(|p| members(p).len() == 2));
    assert!(phones.iter().all(|p| waits(p).is_none()));

    // c does not want to wait for b any more: only that link ends
    phones[1].group.set_paused(true);
    until(phones, |p| waits(p[2]) == Some(("b", true)));
    while waits(phones[2]).is_some() {
        let c = &mut *phones[2];
        c.group.stop_waiting(&mut c.bluetooth, 0);
    }
    // through a and through b itself
    assert_eq!(phones[2].bluetooth.links().count(), 0);
    until(phones, |p| p[0].bluetooth.links().count() == 1 && p[1].bluetooth.links().count() == 1);
    assert_eq!(waits(phones[0]), Some(("b", true)));
}

#[test]
fn a_silent_phone_stops_the_other_one() {
    let _ports = PORTS.lock().unwrap_or_else(|e| e.into_inner());
    let key = Key::random();
    let (mut a, mut b) = (phone(&key, "a", 1), phone(&key, "b", 2));
    let phones = &mut [&mut a, &mut b];
    until(phones, |p| p.iter().all(|p| members(p).len() == 1));
    connect(phones, 0, 1);
    let begin = Instant::now();
    until(&mut phones[..1], |p| waits(p[0]).is_some());
    assert!(begin.elapsed() > Duration::from_millis(500), "a short delay is not a pause");
    assert_eq!(waits(phones[0]), Some(("b", false)));
    until(phones, |p| p.iter().all(|p| waits(p).is_none()));
}

/// Join, with this answer to the question. Both results.
fn join(host: Option<&Key>, guest: Option<&Key>, agree: bool) -> [Progress; 2] {
    let mut invitation = Invitation::new(&[], host.cloned(), "host").unwrap();
    let mut joining = Joining::new(&invitation.link(), guest.cloned(), "guest\n").unwrap();
    let begin = Instant::now();
    let mut met = false;
    loop {
        assert!(begin.elapsed() < Duration::from_secs(10), "it does not end");
        std::thread::sleep(Duration::from_millis(1));
        match [invitation.poll(), joining.poll()] {
            [Progress::Met { name: a, check: x }, Progress::Met { name: b, check: y }] if !met => {
                assert_eq!(([a, b], x), (["guest".into(), "host".into()], y));
                invitation.answer(agree);
                joining.answer(true);
                met = true;
            }
            ends if !ends.iter().any(|p| matches!(p, Progress::Waiting | Progress::Met { .. })) => return ends,
            _ => {}
        }
    }
}

#[test]
fn an_invitation_works_in_both_directions() {
    let (a, b) = (Key::random(), Key::random());
    let joined = |k: &Key| [Progress::Joined(k.clone()), Progress::Joined(k.clone())];
    assert_eq!(join(Some(&a), None, true), joined(&a));
    assert_eq!(join(None, Some(&b), true), joined(&b));
    assert_eq!(join(Some(&a), Some(&b), true), joined(&a), "the one that is shown wins");
    let [Progress::Joined(x), Progress::Joined(y)] = join(None, None, true) else { panic!() };
    assert_eq!(x, y);
    assert_eq!(join(Some(&a), None, false), [Progress::Refused, Progress::Refused]);
}

#[test]
fn an_invitation_is_for_one_device() {
    let mut invitation = Invitation::new(&[], None, "host").unwrap();
    let link = invitation.link();
    let mut first = Joining::new(&link, None, "first").unwrap();
    while !matches!(first.poll(), Progress::Met { .. }) {
        invitation.poll();
    }
    assert!(matches!(invitation.poll(), Progress::Met { name, .. } if name == "first"));
    // somebody else has read the link, and nobody can tell who is the right one
    let mut second = Joining::new(&link, None, "second").unwrap();
    let begin = Instant::now();
    while invitation.poll() != Progress::Contested {
        assert!(begin.elapsed() < Duration::from_secs(10));
        second.poll();
    }
    invitation.answer(true);
    assert_eq!(invitation.poll(), Progress::Contested);
    for joining in [&mut first, &mut second] {
        while matches!(joining.poll(), Progress::Waiting | Progress::Met { .. }) {}
        assert!(!matches!(joining.poll(), Progress::Joined(_)));
    }

    let parts: Vec<&str> = link.split('/').collect();
    assert_eq!(parts[..4], ["nemu:", "", "join", "1"]);
    assert!(parts[5].parse::<SocketAddrV4>().is_ok());
    for bad in ["", "https://example.com", &link[..60], &format!("{link}/x"), &link.replace("127", "é"), &link.replace("127.0.0.1", "8.8.8.8")] {
        assert!(Joining::new(bad, None, "x").is_err(), "{bad}");
    }
}

#[test]
fn a_key_file_is_private() {
    let path = std::env::temp_dir().join(format!("nemu-group-{}.key", std::process::id()));
    let _ = std::fs::remove_file(&path);
    assert_eq!(Key::load(&path).unwrap(), None);
    let key = Key::random();
    key.save(&path).unwrap();
    assert_eq!(Key::load(&path).unwrap(), Some(key));
    #[cfg(unix)]
    assert_eq!(std::os::unix::fs::MetadataExt::mode(&std::fs::metadata(&path).unwrap()) & 0o777, 0o600);
    std::fs::remove_file(&path).unwrap();
    let threads: Vec<_> = (0..8)
        .map(|_| std::thread::spawn({ let path = path.clone(); move || Key::load_or_create(&path).unwrap() }))
        .collect();
    let key = Key::load_or_create(&path).unwrap();
    assert!(threads.into_iter().all(|t| t.join().unwrap() == key));
    std::fs::write(&path, b"short").unwrap();
    assert!(Key::load(&path).is_err());
    std::fs::remove_file(&path).unwrap();
    std::fs::remove_file(path.with_extension("lock")).unwrap();
}

#[test]
fn a_phone_is_open_only_where_it_should_be() {
    let _ports = PORTS.lock().unwrap_or_else(|e| e.into_inner());
    // stands for a real network, which a test should not open anything in
    let network = Network { address: [127, 0, 0, 2].into(), prefix: 24 };
    let mut a = phone(&Key::random(), "a", 1);
    let port = a.group.port().unwrap();
    let open = |address: Ipv4Addr| nemu_group::PORTS.filter(|p| TcpStream::connect((address, *p)).is_ok()).count();
    // other phones may run on this computer
    let here = || TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok();
    assert_eq!((here(), open(network.address)), (true, 0));
    // the Internet, or everything, is no local network
    let bad = [Network { address: [8, 8, 8, 8].into(), prefix: 24 }, Network { address: Ipv4Addr::UNSPECIFIED, prefix: 0 }];
    a.group.set_reach(Reach { networks: bad.to_vec(), addresses: vec![] });
    a.group.step(&mut a.bluetooth, 0);
    assert_eq!(open(network.address), 0);
    assert_eq!(a.group.port(), Some(port));

    a.group.set_reach(Reach { networks: vec![network], addresses: vec![] });
    a.group.step(&mut a.bluetooth, 0);
    assert_eq!(open(network.address), 1);
    a.group.set_reach(Reach::default());
    a.group.step(&mut a.bluetooth, 0);
    assert_eq!((here(), open(network.address)), (true, 0));
}
