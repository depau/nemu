//! The file client against a small file server that answers as the 2700 does.

use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nemu_usb::files::{only_reads, Client, Entry, Error, Outcome, Phone, Place, Reply, Request, Store, Time};
use nemu_usb::phonet::Function;
use nemu_usb::{Finished, Link, Status, Transfer};

/// The Phonet function of the 2700 between two others: (type, content). The 5130 and the 2730
/// have the same configuration, byte for byte.
const PARTS: [(u8, &[u8]); 11] = [
    (4, &[10, 0, 2, 10, 0, 0, 0]),
    (5, &[0x87, 2, 64, 0, 0]),
    (4, &[11, 0, 0, 2, 0xFE, 0, 0]),
    (0x24, &[6, 11, 12]),
    (4, &[12, 0, 0, 10, 0, 0, 0]),
    (4, &[12, 1, 2, 10, 0, 0, 0]),
    (5, &[0x88, 2, 64, 0, 0]),
    (5, &[0x08, 2, 64, 0, 0]),
    (4, &[13, 0, 0, 2, 0xFD, 0, 0]),
    (4, &[14, 1, 2, 10, 0, 0, 0]),
    (5, &[0x09, 2, 64, 0, 0]),
];

#[derive(Default)]
struct Server {
    /// Transfers that the client waits for.
    waiting: Vec<Transfer>,
    /// By path; `None` for a folder. The second value: hidden.
    files: BTreeMap<String, (Option<Vec<u8>>, bool)>,
    open: Option<String>,
    space: usize,
    output: Vec<u8>,
    /// The messages that came.
    kinds: Vec<u8>,
    silent: bool,
    /// Lists do not end.
    endless: bool,
}

impl Link for Server {
    fn submit(&mut self, transfer: Transfer) {
        self.waiting.push(transfer);
    }
}

fn path(bytes: &[u8]) -> String {
    let length = usize::from(u16::from_be_bytes([bytes[0], bytes[1]]));
    let text: Vec<u16> = bytes[2..].chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
    assert_eq!((length, text.last()), (bytes.len() - 2, Some(&0)));
    String::from_utf16(&text[..text.len() - 1]).unwrap()
}

impl Server {
    fn describe(&self, path: &str, status: u8) -> Vec<u8> {
        let Some((content, hidden)) = self.files.get(path) else {
            return [&[0, 6][..], &[0; 24]].concat();
        };
        let size = content.as_ref().map_or(0, |c| c.len() as u32).to_be_bytes();
        let attributes = if content.is_none() { 0x10 } else { 0x20 } | if *hidden { 2 } else { 0 };
        let name: Vec<u8> = path.rsplit('/').next().unwrap().encode_utf16().chain([0]).flat_map(u16::to_be_bytes).collect();
        [&[status, 0, 0, 0, 0, 0], &size[..], &[0x07, 0xEA, 12, 27, 16, 10, 5, 0], &[0; 7], &[attributes], &(name.len() as u16 / 2).to_be_bytes(), &name].concat()
    }

    fn message(&mut self, m: &[u8]) {
        assert_eq!((m[0..4].to_vec(), &m[6..8]), (vec![0x1B, 0, 0x0C, 0x6D], &[0, 1][..]));
        let (transaction, kind, content) = (m[8], m[9], &m[10..]);
        self.kinds.push(kind);
        let mut answers = Vec::new();
        match kind {
            0x58 => {
                let data = &content[10..];
                let file = self.open.clone().map(|p| self.files.get_mut(&p).unwrap().0.as_mut().unwrap());
                answers.push(match file {
                    Some(f) if f.len() + data.len() <= self.space => {
                        f.extend(data);
                        vec![0, 0]
                    }
                    Some(_) => {
                        self.open = None;
                        vec![8, 0]
                    }
                    None => vec![2, 0],
                });
            }
            0x5E => {
                let number = |at: usize| u32::from_be_bytes(content[at..at + 4].try_into().unwrap()) as usize;
                let file = self.files[self.open.as_ref().unwrap()].0.as_ref().unwrap();
                // less than asked for, as a phone may do
                let part = &file[number(6)..file.len().min(number(6) + number(10).min(3000))];
                let status = if part.is_empty() { 0x10 } else { 0 };
                answers.push([&[status, 0], &(part.len() as u32).to_be_bytes()[..], part, &[0x55; 3]].concat());
            }
            0x62 => answers.push(vec![if self.files.remove(&path(content)).is_some() { 0 } else { 6 }, 0]),
            0x64 => {
                self.files.insert(path(content), (None, false));
                answers.push(vec![0, 0]);
            }
            0x68 => {
                let folder = path(content).strip_suffix('*').unwrap().to_string();
                let inside: Vec<_> = self.files.keys().filter(|p| p.strip_prefix(&folder).is_some_and(|n| !n.contains('/'))).collect();
                answers = inside.iter().enumerate().map(|(i, p)| self.describe(p, if i + 1 < inside.len() { 0x0D } else { 0 })).collect();
                if self.endless {
                    answers = vec![self.describe("b:/trip", 0x0D); 70_000];
                }
                if answers.is_empty() {
                    answers.push(vec![0x0E; 30]);
                }
            }
            0x6A => {
                let folder = path(content);
                self.files.retain(|p, _| !p.starts_with(&folder)); // with everything in it
                answers.push(vec![0, 0]);
            }
            0x6C => answers.push(self.describe(&path(content), 0)),
            0x72 => {
                let name = path(&content[2..]);
                if content[..2] == [0x11, 2] {
                    self.files.entry(name.clone()).or_insert((Some(Vec::new()), false));
                }
                let found = self.files.contains_key(&name);
                self.open = Some(name).filter(|_| found);
                answers.push(vec![if found { 0 } else { 6 }, 0, 0, 0, 1, 0x7E]);
            }
            0x74 => answers.push(vec![if self.open.take().is_some() { 0 } else { 2 }, 0]),
            _ => panic!("message {kind:#x}"),
        }
        for a in answers {
            self.output.extend([0x1B, 0x0C, 0, 0x6D]);
            self.output.extend((a.len() as u16 + 4).to_be_bytes());
            self.output.extend([1, 0, transaction, kind + 1]);
            self.output.extend(a);
        }
    }

    /// Finish what can be finished. Input comes in packets that ignore where messages end.
    fn serve(&mut self) -> Vec<Finished> {
        let mut finished = Vec::new();
        for mut transfer in std::mem::take(&mut self.waiting) {
            match transfer.endpoint {
                0 => assert_eq!(transfer.request, [1, 11, 1, 0, 12, 0, 0, 0]),
                0x08 => {
                    if !self.silent {
                        self.message(&transfer.data);
                    }
                }
                0x88 if self.output.is_empty() => {
                    self.waiting.push(transfer);
                    continue;
                }
                0x88 => transfer.data = self.output.drain(..transfer.length.min(self.output.len())).collect(),
                other => panic!("endpoint {other:#x}"),
            }
            finished.push(Finished { length: transfer.data.len(), transfer, status: Status::Done });
        }
        finished
    }
}

struct Bench {
    files: Client,
    server: Server,
    now: Duration,
}

impl Bench {
    fn new(phone: Phone) -> Self {
        let mut server = Server { space: 1 << 20, ..Default::default() };
        for (path, content, hidden) in [
            ("a:/predefgallery", None, false),
            ("a:/predefgallery/predefmusic", None, false),
            ("a:/predefgallery/predefmusic/a.mp3", Some(vec![1; 3]), false),
            ("a:/predefjava", None, true),
            ("a:/predefjava/x", Some(vec![2; 3]), false),
            ("b:/secret", None, true),
            ("b:/secret/y", Some(vec![3; 3]), false),
            ("b:/trip", None, false),
            ("b:/..", Some(vec![4; 3]), false),
            ("b:/trip/z", Some((0..20_000u32).map(|i| i as u8).collect()), false),
        ] {
            server.files.insert(path.into(), (content, hidden));
        }
        let files = Client::open(phone, PARTS.into_iter(), &mut server).unwrap();
        Bench { files, server, now: Duration::ZERO }
    }

    fn step(&mut self) {
        self.now += Duration::from_millis(1);
        let finished = self.server.serve();
        self.files.poll(self.now, finished, &mut self.server).unwrap();
    }

    fn wait(&mut self) -> Outcome {
        for _ in 0..100_000 {
            self.step();
            if let Some((_, outcome)) = self.files.outcomes().pop() {
                return outcome;
            }
        }
        panic!("no outcome");
    }

    fn ask(&mut self, request: Request) -> Outcome {
        self.server.kinds.clear();
        self.files.request(request);
        self.wait()
    }
}

fn entries(outcome: Outcome) -> Vec<Entry> {
    match outcome {
        Ok(Reply::Entries(entries)) => entries,
        other => panic!("{other:?}"),
    }
}

fn memory(path: &str) -> Place {
    Place::new(Store::Memory, path)
}

fn card(path: &str) -> Place {
    Place::new(Store::Card, path)
}

fn data(length: usize) -> Box<Cursor<Vec<u8>>> {
    Box::new(Cursor::new(vec![7; length]))
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn lists_and_copies() {
    let mut b = Bench::new(Phone::Emulated);
    let top = entries(b.ask(Request::List(memory(""))));
    assert_eq!(top.iter().map(|e| (&e.name[..], e.folder, e.system)).collect::<Vec<_>>(), [("predefgallery", true, false), ("predefjava", true, true)]);
    let trip = entries(b.ask(Request::List(card("trip"))));
    assert_eq!((&trip[0].name[..], trip[0].size, trip[0].folder), ("z", 20_000, false));
    assert_eq!(trip[0].changed, Some(Time { year: 2026, month: 12, day: 27, hour: 16, minute: 10, second: 5 }));

    let got = Shared::default();
    b.ask(Request::Get(card("trip/z"), Box::new(got.clone()))).unwrap();
    assert_eq!(Some(&*got.0.lock().unwrap()), b.server.files["b:/trip/z"].0.as_ref());

    // sizes around the length of a piece
    for size in [0, 1, 8000, 8001, 16000] {
        let name = format!("trip/{size}");
        b.ask(Request::Put(card(&name), data(size))).unwrap();
        assert_eq!(b.server.files[&format!("b:/{name}")].0.as_ref().unwrap().len(), size);
        let got = Shared::default();
        b.ask(Request::Get(card(&name), Box::new(got.clone()))).unwrap();
        assert_eq!(got.0.lock().unwrap().len(), size);
    }
    assert!(matches!(b.ask(Request::Get(card("nope"), Box::new(Vec::new()))), Err(Error::NotFound)));
}

#[test]
fn never_overwrites_and_never_leaves_a_part() {
    let mut b = Bench::new(Phone::Emulated);
    let before = b.server.files.clone();
    assert!(matches!(b.ask(Request::Put(card("trip/z"), data(5))), Err(Error::Exists)));

    b.server.space = 10_000;
    assert!(matches!(b.ask(Request::Put(card("full"), data(30_000))), Err(Error::Full)));
    b.server.space = 1 << 20;

    let id = b.files.request(Request::Put(card("cancelled"), data(100_000)));
    while b.files.progress().is_none_or(|p| p.1 < 20_000) {
        b.step();
    }
    b.files.cancel(id);
    assert!(matches!(b.wait(), Err(Error::Cancelled)));
    assert_eq!(b.server.files, before);

    // a folder with something in it would go with all of it
    assert!(matches!(b.ask(Request::DeleteFolder(card("trip"))), Err(Error::NotEmpty)));
    // the phone would take this as all files
    assert!(matches!(b.ask(Request::Delete(card("trip/*"))), Err(Error::Name)));
    assert!(matches!(b.ask(Request::DeleteFolder(card(""))), Err(Error::Name)));
    assert_eq!(b.server.files, before);
}

#[test]
fn java_record_store_names_are_files() {
    let mut b = Bench::new(Phone::Emulated);
    let name = "Apps/snake3d_X1\u{7F}_m_Snake3dHighscore.rms";
    b.ask(Request::Put(card(name), data(20))).unwrap();
    let read = Shared::default();
    b.ask(Request::Get(card(name), Box::new(read.clone()))).unwrap();
    assert_eq!(*read.0.lock().unwrap(), vec![7; 20]);
}

#[test]
fn system_files_of_a_real_phone_are_only_read() {
    let changes = |place: &dyn Fn(&str) -> Place, folder: &str| {
        [
            Request::Put(place(&format!("{folder}/new")), data(5)),
            Request::MakeFolder(place(&format!("{folder}/new"))),
            Request::DeleteFolder(place(folder)),
        ]
    };
    let mut b = Bench::new(Phone::Real);
    let before = b.server.files.clone();
    for request in changes(&memory, "predefjava").into_iter().chain([Request::Delete(memory("predefjava/x")), Request::Delete(memory("top"))]) {
        assert!(matches!(b.ask(request), Err(Error::System)));
        assert_eq!(b.server.kinds, [], "the phone is not even asked");
    }
    // hidden folders on the card: only the phone knows that they are
    for request in changes(&card, "secret").into_iter().chain([Request::Delete(card("secret/y"))]) {
        assert!(matches!(b.ask(request), Err(Error::System)));
        assert_eq!(b.server.kinds, [0x6C]);
    }
    assert_eq!(b.server.files, before);
    b.ask(Request::Get(memory("predefjava/x"), Box::new(Vec::new()))).unwrap();

    // the user's own
    b.ask(Request::Put(memory("predefgallery/predefmusic/new"), data(5))).unwrap();
    b.ask(Request::Delete(memory("predefgallery/predefmusic/a.mp3"))).unwrap();
    b.ask(Request::MakeFolder(card("new"))).unwrap();
    b.ask(Request::DeleteFolder(card("new"))).unwrap();

    // on an emulated phone the user may change everything
    let mut b = Bench::new(Phone::Emulated);
    b.ask(Request::Delete(memory("predefjava/x"))).unwrap();
}

#[test]
fn a_phone_shows_its_own_picture() {
    let small = b"\x89PNG small";
    let large = b"\x89PNG large";
    let bitmap = [5; 40];
    let mut icon = vec![0, 0, 1, 0, 3, 0];
    let mut at = 6 + 3 * 16;
    for (side, data) in [(48, &small[..]), (0, &large[..]), (255, &bitmap[..])] {
        icon.extend([side, side, 0, 0, 1, 0, 32, 0]);
        icon.extend((data.len() as u32).to_le_bytes());
        icon.extend((at as u32).to_le_bytes());
        at += data.len();
    }
    icon.extend([&small[..], large, &bitmap].concat());

    let settings = |name: &str| format!("<Phone Model=\"X\">\n\t<Property Name=\"PB\" Value=\"1\"/>\n\t<Property Name=\"DEV\" Value=\"{name}\"/>");
    let mut b = Bench::new(Phone::Real);
    let ask = |b: &mut Bench| {
        let got = Shared::default();
        let outcome = b.ask(Request::Picture(Box::new(got.clone())));
        let bytes = got.0.lock().unwrap().clone();
        outcome.map(|_| bytes)
    };
    assert!(matches!(ask(&mut b), Err(Error::NotFound)), "another phone may not have it");
    let mut put = |path: &str, data: Vec<u8>| b.server.files.insert(format!("a:/predefhiddenfolder/{path}"), (Some(data), true));
    put("SuiteConf.xml", settings("X.ico").into());
    put("X.ico", icon.clone());
    assert_eq!(ask(&mut b).unwrap(), large);

    // what the phone says is not to be trusted
    for (name, data) in [("../X.ico", icon.clone()), ("X.ico", icon[..40].to_vec()), ("X.ico", vec![0xFF; 100]), ("X.ico", Vec::new())] {
        let mut put = |path: &str, data: Vec<u8>| b.server.files.insert(format!("a:/predefhiddenfolder/{path}"), (Some(data), true));
        put("SuiteConf.xml", settings(name).into());
        put("X.ico", data);
        assert!(matches!(ask(&mut b), Err(Error::NotFound)));
    }
}

#[test]
fn a_phone_that_does_not_answer_fails_one_request_only() {
    let mut b = Bench::new(Phone::Emulated);
    b.server.silent = true;
    assert!(matches!(b.ask(Request::List(card(""))), Err(Error::NoAnswer)));
    b.server.silent = false;
    assert_eq!(entries(b.ask(Request::List(card("")))).len(), 2);

    b.files.request(Request::List(card("")));
    b.files.request(Request::List(card("")));
    b.step();
    let left = b.files.close();
    assert!(left.len() == 2 && left.iter().all(|o| matches!(o.1, Err(Error::Gone))));
}

#[test]
fn a_file_is_closed_when_the_phone_stops_answering() {
    let mut b = Bench::new(Phone::Real);
    b.files.request(Request::Get(card("trip/z"), Box::new(std::io::sink())));
    while b.files.progress().is_none_or(|(_, n)| n == 0) {
        b.step();
    }
    b.server.silent = true;
    assert!(matches!(b.wait(), Err(Error::NoAnswer)));
    b.server.silent = false;
    b.server.kinds.clear();
    b.step();
    assert_eq!((b.server.kinds.as_slice(), &b.server.open), (&[0x74][..], &None));
    assert_eq!(entries(b.ask(Request::List(card("")))).len(), 2);
}

#[test]
fn a_list_that_never_ends_fails() {
    let mut b = Bench::new(Phone::Real);
    b.server.endless = true;
    assert!(matches!(b.ask(Request::List(card(""))), Err(Error::Endless)));
}

#[test]
fn phonet_is_found_wherever_a_model_has_it() {
    let found = Function::find(PARTS.into_iter());
    assert_eq!(found, Some(Function { control: 11, data: 12, alternate: 1, to_phone: 0x08, from_phone: 0x88, packet: 64 }));
    // the 6303 classic, between its AT commands and the first of OBEX
    let other: [(u8, &[u8]); 15] = [
        (4, &[1, 0, 1, 2, 2, 1, 0]),
        (0x24, &[6, 1, 2]),
        (5, &[0x81, 3, 64, 0, 32]),
        (4, &[2, 0, 2, 10, 0, 0, 0]),
        (5, &[0x82, 2, 64, 0, 0]),
        (5, &[0x02, 2, 64, 0, 0]),
        (4, &[3, 0, 0, 2, 0xFE, 0, 0]),
        (0x24, &[6, 3, 4]),
        (4, &[4, 0, 0, 10, 0, 0, 0]),
        (4, &[4, 1, 2, 10, 0, 0, 0]),
        (5, &[0x83, 2, 64, 0, 0]),
        (5, &[0x03, 2, 64, 0, 0]),
        (4, &[5, 0, 0, 2, 11, 0, 0]),
        (0x24, &[6, 5, 6]),
        (4, &[6, 0, 0, 10, 0, 0, 0]),
    ];
    let found = Function::find(other.into_iter());
    assert_eq!(found, Some(Function { control: 3, data: 4, alternate: 1, to_phone: 0x03, from_phone: 0x83, packet: 64 }));
}

#[test]
fn an_endpoint_without_room_is_none() {
    for endpoint in [6, 7] {
        let mut parts = PARTS;
        parts[endpoint].1 = if endpoint == 6 { &[0x88, 2, 0, 0, 0] } else { &[0x08, 2, 0, 0, 0] };
        assert_eq!(Function::find(parts.into_iter()), None);
    }
}

#[test]
fn only_known_messages_count_as_reading() {
    let frame = |resource: u8, kind: u8, content: &[u8]| {
        [&[0x1B, 0, 0x0C, resource, 0, content.len() as u8 + 4, 0, 1, 9, kind], content].concat()
    };
    let allowed = |resource: u8, content: &[u8]| (0..=255).filter(|&kind| only_reads(&frame(resource, kind, content))).collect::<Vec<u8>>();
    assert_eq!(allowed(0x6D, &[0, 2, 0, 0]), [0x5E, 0x68, 0x72, 0x74]);
    assert_eq!(allowed(0x6D, &[0x11, 2, 0, 0]), [0x5E, 0x68, 0x74], "not to open a file for writing");
    assert_eq!(allowed(0x03, &[0; 9]), [0x03, 0x07]);
    // the clock, text messages and all the others
    for resource in (0..=255).filter(|r| ![0x03, 0x6D].contains(r)) {
        assert_eq!(allowed(resource, &[0, 2]), []);
    }
    // a second message behind the first one
    let list = frame(0x6D, 0x68, &[0, 2]);
    assert!(only_reads(&list) && !only_reads(&[&list[..], &frame(0x6D, 0x62, &[0, 2])].concat()) && !only_reads(&list[..11]) && !only_reads(&[]));
}

#[test]
fn other_modes_have_no_files() {
    let storage: [(u8, &[u8]); 3] = [(4, &[0, 0, 2, 8, 6, 0x50, 0]), (5, &[0x81, 2, 64, 0, 0]), (5, &[0x01, 2, 64, 0, 0])];
    let mut server = Server::default();
    assert!(Client::open(Phone::Real, storage.into_iter(), &mut server).is_none());
    assert!(server.waiting.is_empty());
}
