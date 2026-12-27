//! The contacts client against messages as the 2700 sends them.

use std::time::Duration;

use nemu_usb::contacts::{Contact, Kind, Refusal, Request};
use nemu_usb::files::{self, Client, Error, Outcome, Phone, Reply};
use nemu_usb::{Finished, Link, Status, Transfer};

const PARTS: [(u8, &[u8]); 5] = [
    (4, &[11, 0, 0, 2, 0xFE, 0, 0]),
    (0x24, &[6, 11, 12]),
    (4, &[12, 1, 2, 10, 0, 0, 0]),
    (5, &[0x88, 2, 64, 0, 0]),
    (5, &[0x08, 2, 64, 0, 0]),
];

/// The blocks of "Any", 8, as the emulated phone gives them: with one of its own (2F), and filled
/// up to 4 bytes.
const ANY: &str = "03 0700001001080041006e007900000000 2f00000800018003 0b0000100203000000040038 00000000";

fn hex(s: &str) -> Vec<u8> {
    let s: String = s.split_whitespace().collect();
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
}

/// A phone with these blocks at each place.
#[derive(Default)]
struct Book {
    waiting: Vec<Transfer>,
    places: Vec<Option<Vec<u8>>>,
    output: Vec<u8>,
    kinds: Vec<u8>,
}

impl Link for Book {
    fn submit(&mut self, transfer: Transfer) {
        self.waiting.push(transfer);
    }

    fn cancel(&mut self, _: u64) -> bool {
        unreachable!()
    }
}

impl Book {
    fn message(&mut self, m: &[u8]) {
        assert_eq!(m[3], 3);
        let (kind, c) = (m[9], &m[10..]);
        self.kinds.push(kind);
        let place = |at: usize| u16::from_be_bytes([c[at], c[at + 1]]);
        let failed = |reason| [0, 1, 0x0F, 0, 0, 8, reason, 0, 0, 0].to_vec();
        let answer = match kind {
            3 => {
                let used = self.places.iter().flatten().count() as u16;
                [&[0, 5, 0, 0, 0, 0, 0, 0, 0, 1, 0x10, 0, 0, 0x0C][..], &2000u16.to_be_bytes(), &used.to_be_bytes(), &[1, 2, 0, 0]].concat()
            }
            7 => match self.places.get(usize::from(place(10)) - 1) {
                Some(Some(blocks)) => {
                    let [h, l] = place(10).to_be_bytes();
                    [&[0, 1, 1, 0, 0, 0x10, 0, 5, h, l, 0, 0, h, l, 0, 0, 0][..], blocks].concat()
                }
                _ => failed(0x33),
            },
            0x0B => {
                let at = if place(8) == 0xFFFF { self.places.len() } else { usize::from(place(8)) - 1 };
                self.places.resize(self.places.len().max(at + 1), None);
                self.places[at] = Some(c[17..].to_vec());
                let [h, l] = (at as u16 + 1).to_be_bytes();
                [0, 1, 4, 0, 0, 0x10, 2, 0, h, l, 0, 0, h, l, 5, 0, 0, 0].to_vec()
            }
            0x0F => {
                self.places[usize::from(place(8)) - 1] = None;
                vec![0, 0]
            }
            _ => panic!("message {kind:#x}"),
        };
        self.output.extend([0x1B, 0x0C, 0, 3]);
        self.output.extend((answer.len() as u16 + 4).to_be_bytes());
        self.output.extend([1, 0, m[8], kind + 1]);
        self.output.extend(answer);
    }

    fn ask(&mut self, phone: Phone, request: Request) -> Outcome {
        self.kinds.clear();
        self.waiting.clear();
        let mut client = Client::open(phone, PARTS.into_iter(), self).unwrap();
        client.request(files::Request::Contacts(request));
        for ms in 0..50_000 {
            let mut finished = Vec::new();
            for mut transfer in std::mem::take(&mut self.waiting) {
                match transfer.endpoint {
                    8 => self.message(&transfer.data),
                    0x88 if self.output.is_empty() => {
                        self.waiting.push(transfer);
                        continue;
                    }
                    0x88 => transfer.data = self.output.drain(..self.output.len().min(64)).collect(),
                    _ => {}
                }
                finished.push(Finished { length: transfer.data.len(), transfer, status: Status::Done });
            }
            client.poll(Duration::from_millis(ms), finished, self).unwrap();
            if let Some((_, outcome)) = client.outcomes().pop() {
                return outcome;
            }
        }
        panic!("no outcome");
    }

    fn list(&mut self) -> Vec<(u16, Contact)> {
        match self.ask(Phone::Real, Request::List) {
            Ok(Reply::Contacts(contacts)) => contacts,
            other => panic!("{other:?}"),
        }
    }
}

fn anna() -> Contact {
    Contact {
        first: "Anna".into(),
        last: "Müller 😀".into(),
        numbers: vec![(Kind::Mobile, "+39*#pw".into()), (Kind::Home, "2".into())],
        mails: vec!["a@x.org".into(), "b@x.org".into()],
        webs: vec!["x.org".into()],
        notes: vec!["one\ntwo".into()],
        ..Default::default()
    }
}

#[test]
fn reads_what_it_writes_and_what_the_phone_adds() {
    let mut book = Book { places: vec![None, Some(hex(ANY)), None], ..Default::default() };
    let any = Contact { name: "Any".into(), numbers: vec![(Kind::Mobile, "8".into())], ..Default::default() };
    assert_eq!(book.list(), [(2, any.clone())]);
    assert_eq!(book.kinds, [3, 7, 7], "it stops when all are found");

    assert!(matches!(book.ask(Phone::Emulated, Request::Add(any.clone())), Ok(Reply::Contact(4))));
    // these bytes the emulated phone accepted
    assert_eq!(book.places[3], Some(hex("02 0700000e01080041006e00790000 0b00000e0203000000040038 0000")));
    book.ask(Phone::Emulated, Request::Change(4, any.clone(), anna())).unwrap();
    assert_eq!(book.list(), [(2, any.clone()), (4, anna())]);
    book.ask(Phone::Emulated, Request::Delete(2, any)).unwrap();
    assert_eq!(book.list(), [(4, anna())]);
}

#[test]
fn never_loses_what_it_does_not_know() {
    // a picture, as an unknown kind of block
    let with_picture = [&hex(ANY)[..], &hex("370000100400000000000001 00000000")].concat();
    let mut book = Book { places: vec![Some([&[4], &with_picture[1..]].concat())], ..Default::default() };
    let (place, contact) = book.list().remove(0);
    assert!(contact.more);
    let before = book.places.clone();
    let change = Request::Change(place, contact.clone(), anna());
    assert!(matches!(book.ask(Phone::Emulated, change), Err(Error::Contact(Refusal::More))));

    // the phone changed it, or put another one there
    for request in [Request::Change(place, anna(), anna()), Request::Delete(place, anna()), Request::Delete(9, anna())] {
        assert!(matches!(book.ask(Phone::Emulated, request), Err(Error::Contact(Refusal::Changed))));
    }
    assert_eq!(book.places, before);

    for request in [Request::Add(anna()), Request::Change(place, contact.clone(), anna()), Request::Delete(place, contact)] {
        assert!(matches!(book.ask(Phone::Real, request), Err(Error::System)));
        assert_eq!(book.kinds, [], "a real phone is not even asked");
    }
}

#[test]
fn refuses_what_the_phone_would_cut_or_reject() {
    let named = |name: &str| Contact { name: name.into(), ..Default::default() };
    let number = |n: &str| Contact { numbers: vec![(Kind::Home, n.into())], ..Default::default() };
    let mut book = Book::default();
    for (contact, refusal) in [
        (named(" "), Refusal::Empty),
        (named(&"x".repeat(51)), Refusal::TooLong),
        (Contact { notes: vec!["x".repeat(127)], ..named("n") }, Refusal::TooLong),
        (Contact { numbers: vec![(Kind::Home, "1".into()); 6], ..Default::default() }, Refusal::TooManyNumbers),
        (number("12a"), Refusal::Number),
        (number("1+2"), Refusal::Number),
        (number(""), Refusal::Number),
    ] {
        assert!(matches!(book.ask(Phone::Emulated, Request::Add(contact)), Err(Error::Contact(r)) if r == refusal));
        assert_eq!(book.kinds, []);
    }
    let longest = Contact { notes: vec!["x".repeat(126)], ..named(&"x".repeat(50)) };
    book.ask(Phone::Emulated, Request::Add(longest.clone())).unwrap();
    assert_eq!(book.list(), [(1, longest)]);
}
