//! What a device can do that has the link and means harm.

use std::net::TcpListener;

use super::*;
use crate::network::random_here;

/// Poll until this is `Some`.
fn until<T>(mut poll: impl FnMut() -> Option<T>) -> T {
    let begin = Instant::now();
    loop {
        if let Some(value) = poll() {
            return value;
        }
        assert!(begin.elapsed() < Duration::from_secs(10), "it does not happen");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The next message; `None` if the connection ends.
fn hear(wire: &mut Wire, mut others: impl FnMut()) -> Option<Vec<u8>> {
    until(|| {
        others();
        match wire.poll(&mut Budget::new()) {
            Ok(messages) => messages.into_iter().next().map(Some),
            Err(_) => Some(None),
        }
    })
}

fn say(wire: &mut Wire, parts: &[&[u8]]) {
    wire.send(&parts.concat());
    wire.flush().unwrap();
}

/// A stranger's open connection to a device that shows an invitation.
fn dial(invitation: &mut Invitation) -> Wire {
    let stream = TcpStream::connect(invitation.link.addresses[0]).unwrap();
    let mut wire = Wire::new(stream, true, Purpose::Invitation, &invitation.link.secret).unwrap();
    until(|| {
        invitation.poll();
        wire.poll(&mut Budget::new()).unwrap();
        wire.is_open().then_some(())
    });
    wire
}

/// A device that joins through a stranger: with its link changed to the stranger's address.
fn intercept(invitation: &Invitation, group: Option<Key>) -> (Joining, TcpListener) {
    let listener = TcpListener::bind((random_here(), 28480)).unwrap();
    let std::net::SocketAddr::V4(address) = listener.local_addr().unwrap() else { unreachable!() };
    let link = Link { addresses: vec![address], ..invitation.link.clone() };
    (Joining::new(&link.to_string(), &[], group, "guest").unwrap(), listener)
}

fn accept(joining: &mut Joining, listener: &TcpListener) -> Wire {
    listener.set_nonblocking(true).unwrap();
    let stream = until(|| {
        joining.poll();
        listener.accept().ok()
    });
    let mut wire = Wire::new(stream.0, false, Purpose::Invitation, &joining.link.secret).unwrap();
    until(|| {
        joining.poll();
        wire.poll(&mut Budget::new()).unwrap();
        wire.is_open().then_some(())
    });
    wire
}

fn met(progress: &Progress) -> Option<u32> {
    match progress {
        Progress::Met { check, .. } => Some(*check),
        _ => None,
    }
}

fn end(progress: Progress) -> Option<Progress> {
    (!matches!(progress, Progress::Waiting | Progress::Met { .. })).then_some(progress)
}

#[test]
fn a_key_counts_only_after_the_user_has_agreed() {
    let evil = [7u8; 32];
    let value = [1u8; 32];
    let name: &[&[u8]] = &[&[NAME, 1], &commitment(&value), b"Pixel 9"];
    for own in [None, Some(Key::random())] {
        // at once, before the number, and while the user looks at it
        for early in 0..3 {
            let mut invitation = Invitation::new(&[], own.clone(), "host").unwrap();
            let mut wire = dial(&mut invitation);
            say(&mut wire, name);
            if early > 0 {
                hear(&mut wire, || drop(invitation.poll())).unwrap();
            }
            if early > 1 {
                say(&mut wire, &[&[REVEAL], &value]);
                until(|| met(&invitation.poll()));
            }
            say(&mut wire, &[&[KEY], &evil]);
            assert_eq!(until(|| end(invitation.poll())), Progress::Lost);
            invitation.answer(true);
            assert_eq!(invitation.poll(), Progress::Lost, "no second chance");
        }
    }

    // and only if the other user has agreed too, and this device has no key of its own
    for (own, agrees, joined) in [(None, true, true), (None, false, false), (Some(Key([9; 32])), true, false)] {
        let mut invitation = Invitation::new(&[], own, "host").unwrap();
        let mut wire = dial(&mut invitation);
        say(&mut wire, name);
        hear(&mut wire, || drop(invitation.poll())).unwrap();
        say(&mut wire, &[&[REVEAL], &value]);
        until(|| met(&invitation.poll()));
        invitation.answer(true);
        if agrees {
            wire.send(&[AGREED]);
        }
        say(&mut wire, &[&[KEY], &evil]);
        let end = until(|| end(invitation.poll()));
        assert_eq!(end == Progress::Joined(Key(evil)), joined);
    }
}

/// The key goes out only when both have agreed, whoever is first.
#[test]
fn nobody_gets_the_key_before_both_agree() {
    let value = [1u8; 32];
    for first in ["host", "guest"] {
        let mut invitation = Invitation::new(&[], Some(Key([9; 32])), "host").unwrap();
        let mut wire = dial(&mut invitation);
        say(&mut wire, &[&[NAME, 0], &commitment(&value), b"x"]);
        hear(&mut wire, || drop(invitation.poll())).unwrap();
        say(&mut wire, &[&[REVEAL], &value]);
        until(|| met(&invitation.poll()));
        let mut heard = Vec::new();
        for who in if first == "host" { ["host", "guest"] } else { ["guest", "host"] } {
            assert!(!heard.iter().any(|m: &Vec<u8>| m[0] == KEY));
            if who == "host" {
                invitation.answer(true);
            } else {
                say(&mut wire, &[&[AGREED]]);
            }
            let begin = Instant::now();
            while begin.elapsed() < Duration::from_millis(50) {
                invitation.poll();
                heard.extend(wire.poll(&mut Budget::new()).unwrap());
            }
        }
        assert_eq!(heard, [vec![AGREED], [&[KEY], &[9; 32][..]].concat()]);
        assert_eq!(invitation.poll(), Progress::Joined(Key([9; 32])));
    }
}

#[test]
fn everything_unexpected_ends_an_invitation() {
    let value = [1u8; 32];
    let good = [&[NAME, 0], &commitment(&value)[..], b"x"].concat();
    let reveal = [&[REVEAL], &value[..]].concat();
    let wrong: [&[Vec<u8>]; 9] = [
        &[vec![]],
        &[vec![NAME, 0]],
        std::slice::from_ref(&reveal),
        &[vec![AGREED]],
        &[good.clone(), good.clone()],
        &[good.clone(), [&[REVEAL], &[2; 32][..]].concat()],
        &[good.clone(), vec![REVEAL]],
        &[good.clone(), reveal.clone(), reveal.clone()],
        &[good.clone(), vec![REFUSED]],
    ];
    for messages in wrong {
        let mut invitation = Invitation::new(&[], None, "host").unwrap();
        let mut wire = dial(&mut invitation);
        messages.iter().for_each(|m| say(&mut wire, &[m]));
        assert_eq!(until(|| end(invitation.poll())), Progress::Lost, "{messages:?}");
    }
}

#[test]
fn everything_unexpected_ends_joining() {
    let host = |has_group| [&[NAME, has_group], &[3; 32][..], b"x"].concat();
    let key = [&[KEY], &[7; 32][..]].concat();
    let own = Some(Key([9; 32]));
    for (group, messages) in [
        (None, vec![host(1), host(1)]),
        (None, vec![key.clone()]),
        (None, vec![vec![AGREED]]),
        (None, vec![vec![REFUSED]]),
        (None, vec![vec![EXPIRED]]),
        (None, vec![vec![NAME, 1]]),
        (None, vec![host(1), vec![AGREED], vec![AGREED]]),
        (None, vec![host(1), vec![AGREED, 7]]),
        // before this device's user has agreed
        (None, vec![host(1), key.clone()]),
        (None, vec![host(1), vec![AGREED], key.clone()]),
        (own.clone(), vec![host(0), vec![AGREED], key.clone()]),
    ] {
        let invitation = Invitation::new(&[], None, "host").unwrap();
        let (mut joining, listener) = intercept(&invitation, group);
        let mut wire = accept(&mut joining, &listener);
        messages.iter().for_each(|m| say(&mut wire, &[m]));
        assert_eq!(until(|| end(joining.poll())), Progress::Lost, "{messages:?}");
        while let Some(message) = hear(&mut wire, || drop(joining.poll())).filter(|m| m[0] != REVEAL) {
            assert_eq!(message[0], NAME, "no key");
            if joining.wire.take().is_some() {
                break;
            }
        }
    }
}

/// The attack of the first review: a stranger between the two devices has searched for a key of
/// its own until both handshakes gave the same number. Here it finds one, and it does not help.
#[test]
fn a_stranger_in_the_middle_cannot_make_the_numbers_equal() {
    /// Few, so that the search ends before the guest loses its patience. It showed a million.
    const NUMBERS: u32 = 4;
    let old = |hash: &[u8]| u32::from_be_bytes(*hash.first_chunk().unwrap()) % NUMBERS;
    let mut invitation = Invitation::new(&[], Some(Key::random()), "host").unwrap();
    let mut to_host = dial(&mut invitation);
    let target = old(to_host.hash());

    // the guest's first message, answered with one key after the other
    let (mut joining, listener) = intercept(&invitation, None);
    listener.set_nonblocking(true).unwrap();
    let stream = until(|| {
        joining.poll();
        listener.accept().ok()
    })
    .0;
    // or `peek` waits, and `joining` never gets to send
    stream.set_nonblocking(true).unwrap();
    until(|| {
        joining.poll();
        (stream.peek(&mut [0; 200]).ok()? >= 51).then_some(())
    });
    let mut wire = Wire::search(stream, &invitation.link.secret, |hash| old(hash) == target);
    assert_eq!(old(wire.hash()), target);

    // everything else is passed on as it is
    let commitment = hear(&mut wire, || drop(joining.poll())).unwrap();
    say(&mut to_host, &[&commitment]);
    let host = hear(&mut to_host, || drop(invitation.poll())).unwrap();
    say(&mut wire, &[&host]);
    let reveal = hear(&mut wire, || drop(joining.poll())).unwrap();
    say(&mut to_host, &[&reveal]);
    let numbers = [until(|| met(&invitation.poll())), until(|| met(&joining.poll()))];
    assert_ne!(numbers[0], numbers[1]);
}

/// So that the time since then is longer than `limit`.
fn before(limit: Duration) -> Instant {
    Instant::now().checked_sub(limit + Duration::from_secs(1)).unwrap()
}

#[test]
fn an_invitation_does_not_stay_open() {
    let value = [1u8; 32];
    let name: &[&[u8]] = &[&[NAME, 1], &commitment(&value), b"x"];

    let mut invitation = Invitation::new(&[], None, "host").unwrap();
    let address = invitation.link.addresses[0];
    let (mut joining, _listener) = intercept(&invitation, None);
    invitation.until = Instant::now();
    assert_eq!(invitation.poll(), Progress::Expired);
    assert!(TcpStream::connect(address).is_err());
    // a wrong clock changes nothing, but some time it has to stop trying
    assert_eq!(joining.poll(), Progress::Waiting);
    joining.until = before(Duration::ZERO);
    assert_eq!(joining.poll(), Progress::Expired);

    // a guest that says no more than its name, for ten seconds or until the invitation expires
    for whole in [false, true] {
        let mut invitation = Invitation::new(&[], None, "host").unwrap();
        let mut wire = dial(&mut invitation);
        say(&mut wire, name);
        hear(&mut wire, || drop(invitation.poll())).unwrap();
        if whole {
            invitation.until = Instant::now();
        } else {
            invitation.guest.as_mut().unwrap().since = before(PATIENCE);
        }
        assert_eq!(invitation.poll(), Progress::Expired);
        assert_eq!(hear(&mut wire, || ()), Some(vec![EXPIRED]));
    }

    // the user has two minutes, even if the invitation expires meanwhile
    let mut invitation = Invitation::new(&[], None, "host").unwrap();
    let mut joining = Joining::new(&invitation.link(), &[], Some(Key::random()), "guest").unwrap();
    until(|| {
        joining.poll();
        met(&invitation.poll())
    });
    invitation.until = Instant::now();
    assert!(met(&invitation.poll()).is_some());
    invitation.guest.as_mut().unwrap().since = before(DECIDE);
    assert_eq!(invitation.poll(), Progress::Expired);
    invitation.answer(true);
    assert_eq!(invitation.poll(), Progress::Expired);
    assert_eq!(until(|| end(joining.poll())), Progress::Expired);

    // a guest that keeps its key, and a host that never answers
    let mut invitation = Invitation::new(&[], None, "host").unwrap();
    let mut joining = Joining::new(&invitation.link(), &[], Some(Key::random()), "guest").unwrap();
    until(|| {
        invitation.poll();
        met(&joining.poll())
    });
    until(|| met(&invitation.poll()));
    joining.host.as_mut().unwrap().since = before(DECIDE + PATIENCE);
    assert_eq!(joining.poll(), Progress::Lost);
    invitation.answer(true);
    invitation.guest.as_mut().unwrap().since = before(DECIDE);
    assert_eq!(invitation.poll(), Progress::Expired);
}

#[test]
fn one_guess_for_each_invitation() {
    // before the host's name nothing is known, so a broken connection does no harm
    let invitation = Invitation::new(&[], None, "host").unwrap();
    let (mut joining, listener) = intercept(&invitation, None);
    let mut wire = accept(&mut joining, &listener);
    let first = hear(&mut wire, || drop(joining.poll())).unwrap();
    drop(wire);
    until(|| {
        joining.poll();
        joining.wire.is_none().then_some(())
    });
    let mut wire = accept(&mut joining, &listener);
    let second = hear(&mut wire, || drop(joining.poll())).unwrap();
    assert_ne!(first, second, "a new random value");
    // after it, the guest shows its value, and that was the guess
    say(&mut wire, &[&[NAME, 1], &[3; 32], b"host"]);
    assert_eq!(hear(&mut wire, || drop(joining.poll())).unwrap()[0], REVEAL);
    drop(wire);
    assert_eq!(until(|| end(joining.poll())), Progress::Lost);

    // the same on the other side, before the number and after it
    for reveal in [false, true] {
        let mut invitation = Invitation::new(&[], None, "host").unwrap();
        let mut wire = dial(&mut invitation);
        say(&mut wire, &[&[NAME, 0], &commitment(&[1; 32]), b"x"]);
        hear(&mut wire, || drop(invitation.poll())).unwrap();
        if reveal {
            say(&mut wire, &[&[REVEAL], &[1; 32]]);
            until(|| met(&invitation.poll()));
        }
        drop(wire);
        assert_eq!(until(|| end(invitation.poll())), Progress::Lost);
    }
}

#[test]
fn one_forged_byte_does_not_end_joining() {
    use std::io::Write;
    let invitation = Invitation::new(&[], None, "host").unwrap();
    let (mut joining, listener) = intercept(&invitation, None);
    listener.set_nonblocking(true).unwrap();
    for i in 1..=SURE {
        joining.dial_at = Instant::now();
        let (mut stream, _) = until(|| {
            assert_eq!(joining.poll(), Progress::Waiting);
            listener.accept().ok()
        });
        stream.write_all(&[99]).unwrap();
        until(|| (joining.poll() == Progress::OtherVersion || joining.other_version == i).then_some(()));
    }
    assert_eq!(joining.poll(), Progress::OtherVersion);
}

/// The second review: a host that says yes at once, to any number.
#[test]
fn nobody_joins_without_the_yes_of_its_own_user() {
    let (own, theirs) = (Key([9; 32]), Key([7; 32]));
    for (group, has_group, joined) in [(None, 1, &theirs), (Some(own.clone()), 1, &theirs), (Some(own.clone()), 0, &own)] {
        for agree in [false, true] {
            let invitation = Invitation::new(&[], None, "host").unwrap();
            let (mut joining, listener) = intercept(&invitation, group.clone());
            let mut wire = accept(&mut joining, &listener);
            // both in one packet
            wire.send(&[&[NAME, has_group], &[3; 32][..], b"x"].concat());
            wire.send(&[AGREED]);
            wire.flush().unwrap();
            let mut kinds = Vec::new();
            until(|| {
                joining.poll();
                kinds.extend(wire.poll(&mut Budget::new()).unwrap().iter().map(|m| m[0]));
                (kinds == [NAME, REVEAL]).then_some(())
            });
            let begin = Instant::now();
            while begin.elapsed() < Duration::from_millis(100) {
                assert!(met(&joining.poll()).is_some(), "its user has not seen the number yet");
                assert!(wire.poll(&mut Budget::new()).unwrap().is_empty(), "no key");
            }
            joining.answer(agree);
            if agree {
                assert_eq!(hear(&mut wire, || ()), Some(vec![AGREED]));
                if joined == &theirs {
                    assert!(met(&joining.poll()).is_some(), "without a key there is nothing to join");
                    say(&mut wire, &[&[KEY], &theirs.0]);
                }
                assert_eq!(until(|| end(joining.poll())), Progress::Joined(joined.clone()));
            } else {
                assert_eq!(joining.poll(), Progress::Refused);
                assert_eq!(hear(&mut wire, || ()), Some(vec![REFUSED]));
            }
        }
    }
}

/// The guest's user says no after the host's has said yes.
#[test]
fn the_guest_can_refuse() {
    let mut invitation = Invitation::new(&[], None, "host").unwrap();
    let mut joining = Joining::new(&invitation.link(), &[], Some(Key::random()), "guest").unwrap();
    until(|| {
        joining.poll();
        met(&invitation.poll())
    });
    invitation.answer(true);
    until(|| {
        joining.poll();
        invitation.poll();
        joining.host.as_ref()?.consent.other.then_some(())
    });
    joining.answer(false);
    assert_eq!(until(|| end(invitation.poll())), Progress::Refused);
}

/// All answers and messages in every order: the key goes out only after both have said yes, and
/// one that comes counts only then.
///
/// Each step waits for what it has sent. On macOS that can arrive after the step has returned.
#[test]
fn no_order_of_answers_and_messages_gives_the_key_away() {
    let mut invitation = Invitation::new(&[], None, "host").unwrap();
    let mut other = dial(&mut invitation);
    say(&mut other, &[&[NAME, 0], &[0; 32], b"x"]);
    until(|| {
        invitation.poll();
        invitation.guest.as_ref().map(drop)
    });
    // its greeting, or it would be counted as the first answer where it arrives alone
    let greeting = until(|| other.poll(&mut Budget::new()).ok().filter(|m| !m.is_empty()));
    assert!(matches!(&greeting[..], [name] if name[0] == NAME));
    let wire = &mut invitation.guest.as_mut().unwrap().wire;
    let key = [&[KEY], &[7; 32][..]].concat();
    let messages: [&[u8]; 7] = [&[AGREED], &[REFUSED], &[EXPIRED], &key, &[REVEAL], &[], &[AGREED, 1]];
    let steps = messages.len() + 2;
    for own in [None, Some(Key([9; 32]))] {
        for mut order in 0..steps.pow(4) {
            let mut consent = Consent::new(own.clone());
            let (mut yes, mut agreed) = (false, false);
            for _ in 0..4 {
                let step = order % steps;
                order /= steps;
                // what this step sends, worked out from `Consent` before it runs
                let out = match step.checked_sub(2) {
                    None => match (step == 1, consent.own) {
                        (false, _) => 1, // refusal
                        (_, true) => 0,  // a second yes sends nothing
                        (true, false) => 1 + usize::from(consent.key.is_some() && consent.other),
                    },
                    Some(i) => usize::from(i == 0 && !consent.other && consent.own && consent.key.is_some()),
                };
                let end = match step.checked_sub(2) {
                    None => {
                        yes = step == 1;
                        consent.answer(yes, wire)
                    }
                    Some(i) => {
                        agreed |= i == 0;
                        consent.take(messages[i], wire)
                    }
                };
                let mut left = out;
                while left > 0 {
                    let heard = until(|| other.poll(&mut Budget::new()).ok().filter(|m| !m.is_empty()));
                    left -= heard.len().min(left);
                    assert!(heard.iter().all(|m| m[0] != KEY) || own.is_some() && yes && agreed);
                }
                if let Some(end) = end {
                    let expected = Progress::Joined(own.clone().unwrap_or(Key([7; 32])));
                    assert!(!matches!(end, Progress::Joined(_)) || yes && agreed && end == expected);
                    break;
                }
            }
            // and nothing more
            let more = other.poll(&mut Budget::new());
            assert!(matches!(&more, Ok(heard) if heard.is_empty()), "sent without a reason: {more:?}");
        }
    }
}
