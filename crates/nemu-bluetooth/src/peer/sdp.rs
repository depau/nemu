//! SDP, how devices ask each other for their services: one record here, that of a device that takes files, and
//! the question for the same at the phone. From the Bluetooth specification.

/// "OBEX Object Push", the class of the service.
const PUSH: u32 = 0x1105;
const L2CAP: u32 = 0x0100;
const RFCOMM: u32 = 0x0003;
const OBEX: u32 = 0x0008;
const PUBLIC: u32 = 0x1002;
/// The end of all short UUIDs written out.
const BASE: [u8; 12] = [0, 0, 0x10, 0, 0x80, 0, 0, 0x80, 0x5F, 0x9B, 0x34, 0xFB];

const HANDLE: u32 = 0x1_0000;
/// The attribute with the protocols and their channels.
const PROTOCOLS: u16 = 4;

// questions; their answers are one higher
const SEARCH: u8 = 2;
const ATTRIBUTES: u8 = 4;
const BOTH: u8 = 6;
const ERROR: u8 = 1;

fn sequence(parts: &[Vec<u8>]) -> Vec<u8> {
    let content = parts.concat();
    [&[0x35, content.len() as u8], &content[..]].concat()
}

fn uuid(short: u32) -> Vec<u8> {
    [&[0x19], &(short as u16).to_be_bytes()[..]].concat()
}

fn number(value: u16) -> Vec<u8> {
    [&[0x09], &value.to_be_bytes()[..]].concat()
}

/// The service here, on this channel of RFCOMM: its attributes with their numbers, in order.
fn record(channel: u8) -> Vec<(u16, Vec<u8>)> {
    let name = b"OBEX Object Push";
    vec![
        (0, [&[0x0A], &HANDLE.to_be_bytes()[..]].concat()),
        (1, sequence(&[uuid(PUSH)])),
        (PROTOCOLS, sequence(&[sequence(&[uuid(L2CAP)]), sequence(&[uuid(RFCOMM), vec![0x08, channel]]), sequence(&[uuid(OBEX)])])),
        (5, sequence(&[uuid(PUBLIC)])),
        // names are in English, in UTF-8
        (6, sequence(&[number(0x656E), number(106), number(0x100)])),
        (9, sequence(&[sequence(&[uuid(PUSH), number(0x100)])])),
        (0x100, [&[0x25, name.len() as u8], &name[..]].concat()),
        // any kind of file
        (0x303, sequence(&[vec![0x08, 0xFF]])),
    ]
}

/// One element: its type, its content, and what comes after it.
fn element(data: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (head, rest) = data.split_first()?;
    let (length, rest) = match head & 7 {
        5 => (usize::from(*rest.first()?), &rest[1..]),
        6 => (usize::from(u16::from_be_bytes(*rest.first_chunk()?)), &rest[2..]),
        7 => (u32::from_be_bytes(*rest.first_chunk()?) as usize, &rest[4..]),
        _ if head >> 3 == 0 => (0, rest),
        size => (1 << size, rest),
    };
    let (content, rest) = rest.split_at_checked(length)?;
    Some((head >> 3, content, rest))
}

fn elements(mut data: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    std::iter::from_fn(move || {
        let (kind, content, rest) = element(data)?;
        data = rest;
        Some((kind, content))
    })
}

const UUID: u8 = 3;
const NUMBER: u8 = 1;
const SEQUENCE: u8 = 6;

fn short(uuid: &[u8]) -> Option<u32> {
    match uuid.len() {
        2 => Some(u16::from_be_bytes([uuid[0], uuid[1]]).into()),
        4 | 16 if uuid[4..].is_empty() || uuid[4..] == BASE => Some(u32::from_be_bytes(*uuid.first_chunk()?)),
        _ => None,
    }
}

/// The answer to a question of the phone. `mtu`: how long it may be.
pub(super) fn answer(question: &[u8], channel: u8, mtu: u16) -> Option<Vec<u8>> {
    let [kind, a, b, _, _, content @ ..] = question else { return None };
    let reply = |kind: u8, content: &[u8]| {
        let length = (content.len() as u16).to_be_bytes();
        Some([&[kind, *a, *b], &length[..], content].concat())
    };
    let wrong = || reply(ERROR, &[0, 3]);
    // what is asked for: the services with all of these, or one by its handle
    let (found, rest) = if *kind == ATTRIBUTES {
        let Some((handle, rest)) = content.split_first_chunk() else { return wrong() };
        (u32::from_be_bytes(*handle) == HANDLE, rest)
    } else {
        let Some((SEQUENCE, wanted, rest)) = element(content) else { return wrong() };
        let has = |id: u32| [PUSH, L2CAP, RFCOMM, OBEX, PUBLIC].contains(&id);
        (elements(wanted).all(|(kind, id)| kind == UUID && short(id).is_some_and(has)), rest)
    };
    let Some((most, rest)) = rest.split_first_chunk() else { return wrong() };
    let most = u16::from_be_bytes(*most);
    let (whole, rest) = match *kind {
        SEARCH => {
            let found = found && most > 0;
            let count = [0, found.into(), 0, found.into()];
            return reply(SEARCH + 1, &[&count[..], if found { &[0, 1, 0, 0] } else { &[] }, &[0]].concat());
        }
        ATTRIBUTES | BOTH => {
            let Some((SEQUENCE, ranges, rest)) = element(rest) else { return wrong() };
            let wanted = |number: u16| elements(ranges).any(|(kind, range)| kind == NUMBER && match *range {
                [a, b] => u16::from_be_bytes([a, b]) == number,
                [a, b, c, d] => (u16::from_be_bytes([a, b])..=u16::from_be_bytes([c, d])).contains(&number),
                _ => false,
            });
            let list: Vec<_> = record(channel).into_iter().filter(|(at, _)| found && wanted(*at)).flat_map(|(at, value)| [number(at), value]).collect();
            let list = if found { sequence(&list) } else { Vec::new() };
            (if *kind == BOTH || !found { sequence(&[list]) } else { list }, rest)
        }
        _ => return wrong(),
    };
    // a long answer comes in parts: the phone sends back how far it was
    let from = match rest {
        [2, a, b] => usize::from(u16::from_be_bytes([*a, *b])),
        _ => 0,
    };
    let Some(part) = whole.get(from..) else { return wrong() };
    let room = usize::from(most).min(usize::from(mtu).saturating_sub(12)).max(7);
    let (part, more) = part.split_at(room.min(part.len()));
    let next = ((from + part.len()) as u16).to_be_bytes();
    let more = if more.is_empty() { vec![0] } else { vec![2, next[0], next[1]] };
    reply(kind + 1, &[&(part.len() as u16).to_be_bytes(), part, &more].concat())
}

/// Ask the phone on which channel it takes files. `from`: as the last answer said.
pub(super) fn question(from: &[u8]) -> Vec<u8> {
    let content = [&sequence(&[uuid(PUSH)])[..], &512u16.to_be_bytes(), &sequence(&[number(PROTOCOLS)]), &[from.len() as u8], from].concat();
    [&[BOTH, 0, 1], &(content.len() as u16).to_be_bytes()[..], &content].concat()
}

/// A part of the answer to that, and how to ask for the next one.
pub(super) fn part(answer: &[u8]) -> Option<(&[u8], &[u8])> {
    let [kind, _, _, _, _, high, low, rest @ ..] = answer else { return None };
    let (part, more) = rest.split_at_checked(u16::from_be_bytes([*high, *low]).into())?;
    (*kind == BOTH + 1).then_some((part, more.get(1..)?))
}

/// The channel in the whole answer.
pub(super) fn channel(data: &[u8]) -> Option<u8> {
    // [service [attribute number, [[L2CAP], [RFCOMM, channel], [OBEX]]]]
    fn find(data: &[u8], depth: u8) -> Option<u8> {
        let parts: Vec<_> = elements(data).collect();
        if let [(UUID, id), (NUMBER, &[channel]), ..] = parts[..] {
            if short(id) == Some(RFCOMM) {
                return Some(channel).filter(|c| (1..=30).contains(c));
            }
        }
        parts.iter().filter(|p| p.0 == SEQUENCE && depth < 6).find_map(|p| find(p.1, depth + 1))
    }
    find(data, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_finds_its_own_service_also_in_parts() {
        for mtu in [672, 48, 20] {
            let (mut whole, mut from, mut parts) = (vec![], vec![], 0);
            loop {
                let answer = answer(&question(&from), 7, mtu).unwrap();
                assert!(answer.len() <= mtu.into());
                let (part, more) = part(&answer).unwrap();
                whole.extend(part);
                (from, parts) = (more.to_vec(), parts + 1);
                if from.is_empty() {
                    break;
                }
            }
            assert_eq!((channel(&whole), parts > 1), (Some(7), mtu < 48));
        }
    }

    #[test]
    fn other_questions() {
        let ask = |kind: u8, content: &[u8]| answer(&[&[kind, 9, 9, 0, content.len() as u8], content].concat(), 7, 672).unwrap();
        // by a long UUID, by one that is not here, by none
        let long = [&[0x35, 0x11, 0x1C, 0, 0, 0x11, 0x05][..], &BASE].concat();
        assert_eq!(ask(SEARCH, &[&long[..], &[0, 10, 0]].concat()), [3, 9, 9, 0, 9, 0, 1, 0, 1, 0, 1, 0, 0, 0]);
        assert_eq!(ask(SEARCH, &[0x35, 3, 0x19, 0x11, 0x06, 0, 10, 0]), [3, 9, 9, 0, 5, 0, 0, 0, 0, 0]);
        // everything of the one service
        let all = ask(ATTRIBUTES, &[0, 1, 0, 0, 0x02, 0, 0x35, 5, 0x0A, 0, 0, 0xFF, 0xFF, 0]);
        assert_eq!((all[0], channel(&all[7..])), (5, Some(7)));
        assert_eq!(ask(0x55, &[]), [1, 9, 9, 0, 2, 0, 3]);
    }
}
