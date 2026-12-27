//! Several phones in one process, over real sockets on this computer.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use nemu_bluetooth::{Address, Air, Controller};
use nemu_group::{Invitation, Joining, Key, Participant, Progress};

struct Phone {
    bluetooth: Controller,
    group: Participant,
}

/// A phone that others can find and call. The last digits are its address.
fn phone(key: &Key, device: &str, address: u8) -> Phone {
    let mut bluetooth = Controller::default();
    bluetooth.set_address([address, 0, 0, 0, 0, 2]);
    bluetooth.from_phone(0, &[1, 0x1A, 0x0C, 1, 3]);
    let mut group = Participant::new(key.clone(), device);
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
    let mut names: Vec<_> = p.group.members().collect();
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
    until(&mut [&mut a, &mut b, &mut c], |p| p[1].group.port().is_none() && p[0].group.members().count() == 1);
    b.bluetooth.from_phone(0, &[1, 0x1A, 0x0C, 1, 3]);
    until(&mut [&mut a, &mut b, &mut c], |p| p.iter().all(|p| p.group.members().count() == 2));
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

#[test]
fn a_copy_of_a_phone_stays_out_of_range() {
    let _ports = PORTS.lock().unwrap_or_else(|e| e.into_inner());
    let key = Key::random();
    let own: Address = [1, 0, 0, 0, 0, 2];
    let mut a = phone(&key, "a", 1);
    let mut b = phone(&key, "b", 2);
    until(&mut [&mut a, &mut b], |p| p.iter().all(|p| p.group.members().count() == 1));
    std::thread::sleep(Duration::from_millis(50)); // two starts in the same instant are not decided
    let mut copy = phone(&key, "copy", 1);
    until(&mut [&mut a, &mut b, &mut copy], |p| p[2].group.same_address(own).is_some());
    let begin = Instant::now();
    until(&mut [&mut a, &mut b, &mut copy], |_| begin.elapsed() > Duration::from_millis(300));
    assert_eq!(copy.group.same_address(own), Some("a"));
    assert_eq!((a.group.same_address(own), members(&a), members(&b)), (None, vec!["b"], vec!["a"]));
    // b's messages still go to a
    b.bluetooth.from_air(0, own, Air::Answer { status: 0 });
    a.bluetooth.from_phone(0, &[1, 0x01, 0x04, 5, 0x33, 0x8B, 0x9E, 8, 1]);
    assert!(std::iter::from_fn(|| a.bluetooth.to_phone(3_000_000)).any(|p| p[1] == 2 && p[4] == 2), "a finds b");
}

const HERE: [IpAddr; 1] = [IpAddr::V4(Ipv4Addr::LOCALHOST)];

/// Join, with this answer to the question. Both results.
fn join(host: Option<&Key>, guest: Option<&Key>, agree: bool) -> [Progress; 2] {
    let mut invitation = Invitation::new(&HERE, host.cloned(), "host").unwrap();
    let mut joining = Joining::new(&invitation.link(), guest.cloned(), "guest\n").unwrap();
    let begin = Instant::now();
    let mut met = false;
    loop {
        assert!(begin.elapsed() < Duration::from_secs(10), "it does not end");
        std::thread::sleep(Duration::from_millis(1));
        match [invitation.poll(), joining.poll()] {
            [Progress::Met(a), Progress::Met(b)] if !met => {
                assert_eq!([a, b], ["guest", "host"]);
                invitation.answer(agree);
                met = true;
            }
            ends if !ends.iter().any(|p| matches!(p, Progress::Waiting | Progress::Met(_))) => return ends,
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
fn an_invitation_is_for_one_device_and_a_short_time() {
    let mut invitation = Invitation::new(&HERE, None, "host").unwrap();
    let link = invitation.link();
    let mut first = Joining::new(&link, None, "first").unwrap();
    while !matches!(first.poll(), Progress::Met(_)) {
        invitation.poll();
    }
    let mut second = Joining::new(&link, None, "second").unwrap();
    let begin = Instant::now();
    while begin.elapsed() < Duration::from_millis(500) {
        assert_eq!(invitation.poll(), Progress::Met("first".into()));
        assert_eq!(second.poll(), Progress::Waiting);
    }

    let parts: Vec<&str> = link.split('/').collect();
    assert_eq!(parts[..4], ["nemu:", "", "join", "1"]);
    let old = link.replace(parts[4], "5f000000");
    assert_eq!(Joining::new(&old, None, "late").unwrap().poll(), Progress::Expired);
    assert!(parts[6].parse::<SocketAddr>().is_ok());
    for bad in ["", "https://example.com", &link[..60], &format!("{link}/x"), &link.replace("127", "é")] {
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
    std::fs::remove_file(path).unwrap();
}
