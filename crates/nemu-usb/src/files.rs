//! The files of a Nokia phone, through the file server at Phonet resource 0x6D, and the queue
//! that they share with its [`contacts`].
//!
//! One [`Client`] works on an emulated phone and on a real one. Requests wait in a queue and
//! are done one after the other; nothing here blocks.
//!
//! Messages \[H, on 09.98\]; answers have the next number and begin with a status:
//!
//! | Message | Meaning | Content |
//! |---|---|---|
//! | 0x58 | write | 0 (2), handle (4), length (4), data |
//! | 0x5E | read | 0 (2), handle (4), position (4), length (4) twice; the answer has the length at 2 and the data at 6 |
//! | 0x62, 0x6A | delete a file, **a folder with everything in it** | length (2) and path |
//! | 0x64 | make a folder | the same |
//! | 0x68 | list | the same, ending in `/*`; an answer for each entry |
//! | 0x6C | what is it | the same; if it is not there, the second byte of the answer says so |
//! | 0x72 | open | mode (`00 02` read, `11 02` write or make), length and path; the answer has the handle at 2 |
//! | 0x74 | close | 0 (2), handle (4) |
//!
//! Paths are UTF-16, big-endian, with a zero at the end: `a:/...` is the phone's memory, `b:/...`
//! the card. 0x78 stopped the emulated phone when its content was wrong, so do not guess.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::contacts::{self, Next};
use crate::phonet::{self, Broken, Message, Phonet};
use crate::{Finished, Link};

const FILES: u8 = 0x6D;
/// The part of the phone's memory that belongs to the user, and that its Gallery shows.
const GALLERY: &str = "predefgallery";
/// Nokia PC Suite's settings for the phone, which the phone brings itself. They name the
/// picture that PC Suite shows, a Windows icon in the same folder.
const SUITE: &str = "predefhiddenfolder/SuiteConf.xml";
/// Read or write at most this much in one message.
const PIECE: usize = 8000;
/// Without an answer for so long, a request fails.
const PATIENCE: Duration = Duration::from_secs(30);
/// No folder of a FAT file system has more entries.
const MOST_ENTRIES: usize = 65_536;

// messages
const WRITE: u8 = 0x58;
const READ: u8 = 0x5E;
const DELETE: u8 = 0x62;
const MAKE_FOLDER: u8 = 0x64;
const LIST: u8 = 0x68;
const DELETE_FOLDER: u8 = 0x6A;
const LOOK: u8 = 0x6C;
const OPEN: u8 = 0x72;
const CLOSE: u8 = 0x74;

/// How to [`OPEN`] a file that must not change.
const TO_READ: [u8; 2] = [0, 2];

// status
const OK: u8 = 0;
const REFUSED: u8 = 3;
const EXISTS: u8 = 4;
const NOT_FOUND: u8 = 6;
const FULL: u8 = 8;
/// There was no card since the start, and it has been taken out.
const NO_CARD: [u8; 2] = [0x0C, 0x19];
/// An entry of a list, and more follow.
const MORE: u8 = 0x0D;
const EMPTY: u8 = 0x0E;
const END: u8 = 0x10;

// attributes
const READ_ONLY: u8 = 1;
const HIDDEN: u8 = 2;
const FOLDER: u8 = 0x10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phone {
    Emulated,
    /// There is no undo: system files and contacts can only be read.
    Real,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Store {
    Memory,
    Card,
}

/// A file or folder on the phone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub store: Store,
    /// Names with `/` between them; empty for the top.
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub folder: bool,
    pub size: u32,
    pub changed: Option<Time>,
    pub read_only: bool,
    /// Not the user's: outside the gallery and the card, or hidden there.
    pub system: bool,
}

/// By the phone's clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Time {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

pub enum Request {
    List(Place),
    /// Copy a file from the phone.
    Get(Place, Box<dyn Write + Send>),
    /// Copy a file to the phone. It must not exist there. If this fails or is cancelled, the
    /// part on the phone is deleted, if the phone is still there.
    Put(Place, Box<dyn Read + Send>),
    /// The phone's picture of itself, a PNG with transparency: 256 x 256 on the 2700. It takes
    /// about 0.2 s. [`Error::NotFound`] if the phone has none.
    Picture(Box<dyn Write + Send>),
    MakeFolder(Place),
    Delete(Place),
    /// The folder must be empty.
    DeleteFolder(Place),
    Contacts(contacts::Request),
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("there is no such file or folder")]
    NotFound,
    #[error("the name is already used")]
    Exists,
    #[error("the phone cannot store this name")]
    Name,
    #[error("the phone or its card is full")]
    Full,
    #[error("there is no memory card")]
    NoCard,
    #[error("the folder is not empty")]
    NotEmpty,
    #[error("system files and contacts of a real phone cannot be changed")]
    System,
    #[error(transparent)]
    Contact(#[from] contacts::Refusal),
    /// With the phone's status.
    #[error("the phone refuses this ({0:#04x})")]
    Refused(u8),
    #[error("the phone does not answer")]
    NoAnswer,
    /// More than a file or folder can have.
    #[error("the phone does not stop sending")]
    Endless,
    #[error("the phone is no longer connected")]
    Gone,
    #[error("cancelled")]
    Cancelled,
    /// From the reader or writer in the request.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// What came of a request.
pub type Outcome = Result<Reply, Error>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Done,
    /// For [`Request::List`].
    Entries(Vec<Entry>),
    /// For [`contacts::Request::List`].
    Contacts(Vec<contacts::Entry>),
    /// Where a contact was written.
    Contact(u16),
}

/// What the running request does now.
enum Step {
    /// Look at the place and the folders above it, from the top, for hidden ones. How many
    /// names of the path were checked.
    Check(usize),
    /// Make sure that nothing is there.
    Free,
    /// Collect the entries. How many answers came, also those without a usable one.
    List(Vec<Entry>, usize),
    Open,
    /// Copying, with the handle of the file.
    Copy([u8; 4]),
    Close,
    /// Close, then delete what was written.
    Abandon(Error),
    Remove(Error),
    /// The change itself.
    Change,
    /// The message that a request for contacts has sent.
    Contacts(u8, contacts::Job),
}

/// The files of [`Request::Picture`] go here; the second one is the icon.
struct Picture {
    file: Arc<Mutex<Vec<u8>>>,
    icon: bool,
    to: Box<dyn Write + Send>,
}

struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Job {
    id: u64,
    request: Request,
    picture: Option<Picture>,
    step: Step,
    bytes: u64,
}

/// Everything that Nemu asks a phone, in one queue.
pub struct Client {
    phone: Phone,
    phonet: Phonet,
    waiting: VecDeque<(u64, Request)>,
    job: Option<Job>,
    cancel: bool,
    next: u64,
    transaction: u8,
    /// When the phone must have answered. `None` until the first poll after a message.
    deadline: Option<Duration>,
    outcomes: Vec<(u64, Outcome)>,
}

impl Place {
    pub fn new(store: Store, path: impl Into<String>) -> Self {
        Place { store, path: path.into() }
    }

    /// Is this outside of what belongs to the user? Hidden files in there are system files as
    /// well, but only the phone knows them.
    pub fn is_system(&self) -> bool {
        self.store == Store::Memory && self.path.split('/').next() != Some(GALLERY)
    }

    /// Only names that mean one thing on the phone: it takes `*` as "all files". Java record
    /// stores are the exception with their 0x7F between the application's name and `_m_` or `_s_`.
    fn is_valid(&self) -> bool {
        let good = |name: &str| {
            !name.is_empty()
                && !name.chars().all(|c| c == '.')
                && !name.chars().any(|c| c.is_control() && c != '\u{7F}' || "\\:*?\"<>|".contains(c))
        };
        self.path.is_empty() || self.path.split('/').all(good)
    }

    /// Length and path, with something after it.
    fn encode(&self, end: &str) -> Vec<u8> {
        let drive = if self.store == Store::Memory { "a:/" } else { "b:/" };
        // the top alone is "a:", or "a:/*" in a list
        let path = format!("{drive}{}{end}", self.path);
        let path = if self.path.is_empty() { path.replacen("//", "/", 1) } else { path };
        let path = if path.len() == 3 { &path[..2] } else { &path[..] };
        let text: Vec<u8> = path.encode_utf16().chain([0]).flat_map(u16::to_be_bytes).collect();
        [&(text.len() as u16).to_be_bytes(), &text[..]].concat()
    }

    /// The first `count` names.
    fn above(&self, count: usize) -> Place {
        let path = self.path.split('/').take(count).collect::<Vec<_>>().join("/");
        Place { store: self.store, path }
    }
}

impl Request {
    fn place(&self) -> &Place {
        match self {
            Request::List(p) | Request::MakeFolder(p) | Request::Delete(p) | Request::DeleteFolder(p) => p,
            Request::Get(p, _) | Request::Put(p, _) => p,
            Request::Picture(_) | Request::Contacts(_) => unreachable!("it has no place"),
        }
    }

    fn changes(&self) -> bool {
        match self {
            Request::Contacts(request) => request.changes(),
            request => !matches!(request, Request::List(_) | Request::Get(..)),
        }
    }
}

/// The name of the phone's icon in PC Suite's settings: `<Property Name="DEV" Value="..."/>`.
fn icon_name(settings: &str) -> Option<&str> {
    let (_, rest) = settings.split_once("Name=\"DEV\"")?;
    let (value, _) = rest.split_once("Value=\"")?.1.split_once('"')?;
    (!value.contains('/')).then_some(value)
}

/// The largest picture in a Windows icon that is a PNG.
fn largest_png(icon: &[u8]) -> Option<&[u8]> {
    let count = usize::from(u16::from_le_bytes([*icon.get(4)?, *icon.get(5)?]));
    let pictures = icon.get(6..)?.chunks_exact(16).take(count).filter_map(|entry| {
        // 0 stands for 256
        let side = |b: u8| if b == 0 { 256 } else { u32::from(b) };
        let number = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().expect("4 bytes")) as usize;
        let data = icon.get(number(12)..)?.get(..number(8))?;
        data.starts_with(b"\x89PNG").then_some((side(entry[0]) * side(entry[1]), data))
    });
    pictures.max_by_key(|p| p.0).map(|p| p.1)
}

/// Does this message to the phone only read, whatever asked for it? A list of what does, so
/// what is not known does not. Real phones get nothing else.
pub fn only_reads(frame: &[u8]) -> bool {
    match phonet::sent(frame) {
        Some((FILES, LIST | READ | CLOSE, _)) => true,
        Some((FILES, OPEN, content)) => content.starts_with(&TO_READ),
        Some((contacts::PHONEBOOK, kind, _)) => contacts::only_reads(kind),
        _ => false,
    }
}

fn error(status: u8) -> Error {
    match status {
        EXISTS => Error::Exists,
        NOT_FOUND => Error::NotFound,
        FULL => Error::Full,
        s if NO_CARD.contains(&s) => Error::NoCard,
        other => Error::Refused(other),
    }
}

/// The status in the answer to [`LOOK`], which may be in the second byte.
fn looked(content: &[u8]) -> u8 {
    content.iter().take(2).copied().find(|&s| s != OK).unwrap_or(if content.len() < 2 { REFUSED } else { OK })
}

/// Size, time and attributes are at the same place in both kinds of answer.
fn entry(content: &[u8], place: &Place) -> Option<Entry> {
    let name = content.get(28..).unwrap_or_default();
    let name: Vec<u16> = name.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
    let name = String::from_utf16_lossy(&name);
    let &[y0, y1, month, day, hour, minute, second, _] = content.get(10..18)? else {
        return None;
    };
    let year = u16::from_be_bytes([y0, y1]);
    let attributes = *content.get(25)?;
    let inside = Place { store: place.store, path: if place.path.is_empty() { name.clone() } else { place.path.clone() } };
    Some(Entry {
        name,
        folder: attributes & FOLDER != 0,
        size: u32::from_be_bytes(content[6..10].try_into().expect("4 bytes")),
        changed: (year != 0 && year != 0xFFFF).then_some(Time { year, month, day, hour, minute, second }),
        read_only: attributes & READ_ONLY != 0,
        system: attributes & HIDDEN != 0 || inside.is_system(),
    })
}

impl Client {
    /// Open the phone's Phonet function. `None` if the configuration has none, as when the
    /// phone is in another USB mode.
    pub fn open<'a>(phone: Phone, parts: impl Iterator<Item = (u8, &'a [u8])>, link: &mut dyn Link) -> Option<Self> {
        Some(Client {
            phone,
            phonet: Phonet::open(parts, link)?,
            waiting: VecDeque::new(),
            job: None,
            cancel: false,
            next: 0,
            transaction: 0,
            deadline: None,
            outcomes: Vec::new(),
        })
    }

    /// Put a request in the queue. Its [`Outcome`] has the number that this returns.
    pub fn request(&mut self, request: Request) -> u64 {
        let id = self.next;
        self.next += 1;
        self.waiting.push_back((id, request));
        id
    }

    /// Stop a request. It still has an outcome: [`Error::Cancelled`], or what it became before.
    pub fn cancel(&mut self, id: u64) {
        if self.job.as_ref().is_some_and(|j| j.id == id) {
            self.cancel = true;
        } else if let Some(i) = self.waiting.iter().position(|w| w.0 == id) {
            self.waiting.remove(i);
            self.outcomes.push((id, Err(Error::Cancelled)));
        }
    }

    /// The request that is running, and how many bytes it has copied, or contacts read.
    pub fn progress(&self) -> Option<(u64, u64)> {
        self.job.as_ref().map(|j| (j.id, j.bytes))
    }

    /// The requests that are over since the last call.
    pub fn outcomes(&mut self) -> Vec<(u64, Outcome)> {
        std::mem::take(&mut self.outcomes)
    }

    /// The phone is gone: end everything.
    pub fn close(mut self) -> Vec<(u64, Outcome)> {
        let ids = self.job.map(|j| j.id).into_iter().chain(self.waiting.into_iter().map(|w| w.0));
        self.outcomes.extend(ids.map(|id| (id, Err(Error::Gone))));
        self.outcomes
    }

    /// Go on, at `now` in the time of the phone, with the transfers that are over.
    pub fn poll(&mut self, now: Duration, finished: Vec<Finished>, link: &mut dyn Link) -> Result<(), Broken> {
        for f in finished {
            for message in self.phonet.finished(f, link)? {
                self.answer(message, link);
            }
        }
        if self.job.is_some() && now >= *self.deadline.get_or_insert(now + PATIENCE) {
            if let Some(Job { step: Step::Copy(handle), .. }) = self.job {
                // the phone should not keep the file open; its answer comes too late for anybody
                self.close_file(handle, Step::Close, link);
            }
            self.end(Err(Error::NoAnswer));
        }
        while self.job.is_none() {
            let Some((id, request)) = self.waiting.pop_front() else {
                break;
            };
            let (request, picture) = match request {
                Request::Picture(to) => {
                    let file = Arc::default();
                    let get = Request::Get(Place::new(Store::Memory, SUITE), Box::new(Buffer(Arc::clone(&file))));
                    (get, Some(Picture { file, icon: false, to }))
                }
                request => (request, None),
            };
            self.job = Some(Job { id, request, picture, step: Step::Change, bytes: 0 });
            self.start(link);
        }
        Ok(())
    }

    fn send(&mut self, kind: u8, content: &[u8], link: &mut dyn Link) {
        self.send_to(FILES, kind, content, link);
    }

    fn send_to(&mut self, resource: u8, kind: u8, content: &[u8], link: &mut dyn Link) {
        self.transaction = self.transaction.wrapping_add(1);
        self.deadline = None;
        self.phonet.send(resource, self.transaction, kind, content, link);
    }

    fn end(&mut self, outcome: Outcome) {
        if let Some(job) = self.job.take() {
            self.outcomes.push((job.id, outcome));
        }
        self.cancel = false;
    }

    /// Do this step of the job next.
    fn go(&mut self, step: Step, link: &mut dyn Link) {
        let Some(job) = &mut self.job else {
            return;
        };
        let place = job.request.place();
        let (kind, content) = match &step {
            Step::Check(count) => (LOOK, place.above(count + 1).encode("")),
            Step::Free => (LOOK, place.encode("")),
            Step::List(..) => (LIST, place.encode("/*")),
            Step::Open => {
                let mode = if job.request.changes() { [0x11, 2] } else { TO_READ };
                (OPEN, [&mode, &place.encode("")[..]].concat())
            }
            Step::Change | Step::Remove(_) => {
                let kind = match &job.request {
                    Request::MakeFolder(_) => MAKE_FOLDER,
                    Request::DeleteFolder(_) => DELETE_FOLDER,
                    _ => DELETE,
                };
                (kind, place.encode(""))
            }
            Step::Copy(_) | Step::Close | Step::Abandon(_) | Step::Contacts(..) => unreachable!("these are sent elsewhere"),
        };
        job.step = step;
        self.send(kind, &content, link);
    }

    fn start(&mut self, link: &mut dyn Link) {
        let Some(job) = &self.job else {
            return;
        };
        if let Request::Contacts(request) = &job.request {
            if request.changes() && self.phone == Phone::Real {
                return self.end(Err(Error::System));
            }
            let mut contacts = contacts::Job::new(request.clone());
            let next = contacts.start();
            return self.go_on_with_contacts(contacts, next, link);
        }
        let (place, changes) = (job.request.place(), job.request.changes());
        if !place.is_valid() || changes && place.path.is_empty() {
            return self.end(Err(Error::Name));
        }
        if changes && self.phone == Phone::Real {
            if place.is_system() {
                return self.end(Err(Error::System));
            }
            return self.go(Step::Check(0), link);
        }
        self.begin(link);
    }

    /// The first step after the checks.
    fn begin(&mut self, link: &mut dyn Link) {
        let step = match self.job.as_ref().map(|j| &j.request) {
            Some(Request::List(_) | Request::DeleteFolder(_)) => Step::List(Vec::new(), 0),
            Some(Request::Get(..)) => Step::Open,
            Some(Request::Put(..)) => Step::Free,
            _ => Step::Change,
        };
        self.go(step, link);
    }

    fn close_file(&mut self, handle: [u8; 4], step: Step, link: &mut dyn Link) {
        if let Some(job) = &mut self.job {
            job.step = step;
            self.send(CLOSE, &[&[0, 0], &handle[..]].concat(), link);
        }
    }

    /// Ask for the next piece of a file, or send it.
    fn copy(&mut self, handle: [u8; 4], link: &mut dyn Link) {
        let cancelled = std::mem::take(&mut self.cancel);
        let Some(job) = &mut self.job else {
            return;
        };
        if cancelled {
            return self.close_file(handle, Step::Abandon(Error::Cancelled), link);
        }
        job.step = Step::Copy(handle);
        match &mut job.request {
            Request::Put(_, from) => {
                let mut data = Vec::new();
                match from.take(PIECE as u64).read_to_end(&mut data) {
                    Ok(0) => self.close_file(handle, Step::Close, link),
                    Ok(n) => {
                        job.bytes += n as u64;
                        let length = (n as u32).to_be_bytes();
                        self.send(WRITE, &[&[0, 0], &handle[..], &length, &data].concat(), link);
                    }
                    Err(e) => self.close_file(handle, Step::Abandon(e.into()), link),
                }
            }
            _ => {
                let position = (job.bytes as u32).to_be_bytes();
                let length = (PIECE as u32).to_be_bytes();
                self.send(READ, &[&[0, 0], &handle[..], &position, &length, &length].concat(), link);
            }
        }
    }

    fn go_on_with_contacts(&mut self, contacts: contacts::Job, next: Next, link: &mut dyn Link) {
        // between two messages the phone has no half-written contact
        if std::mem::take(&mut self.cancel) && matches!(next, Next::Send(..)) {
            return self.end(Err(Error::Cancelled));
        }
        match next {
            Next::Send(kind, content) => {
                if let Some(job) = &mut self.job {
                    job.bytes = contacts.progress();
                    job.step = Step::Contacts(kind, contacts);
                    self.send_to(contacts::PHONEBOOK, kind, &content, link);
                }
            }
            Next::Done(_, Some(place)) => self.end(Ok(Reply::Contact(place))),
            Next::Done(found, None) => {
                let listed = matches!(self.job, Some(Job { request: Request::Contacts(contacts::Request::List), .. }));
                self.end(Ok(if listed { Reply::Contacts(found) } else { Reply::Done }));
            }
            Next::Refused(refusal) => self.end(Err(refusal.into())),
            Next::Failed(reason) => self.end(Err(Error::Refused(reason))),
        }
    }

    /// A file for [`Request::Picture`] is complete.
    fn go_on_with_picture(&mut self, link: &mut dyn Link) {
        let Some(Job { request, picture: Some(picture), .. }) = &mut self.job else {
            return;
        };
        let file = std::mem::take(&mut *picture.file.lock().unwrap());
        if picture.icon {
            let written = largest_png(&file).ok_or(Error::NotFound).and_then(|png| Ok(picture.to.write_all(png)?));
            return self.end(written.map(|()| Reply::Done));
        }
        let Some(name) = icon_name(&String::from_utf8_lossy(&file)).map(|name| SUITE.replace("SuiteConf.xml", name)) else {
            return self.end(Err(Error::NotFound));
        };
        picture.icon = true;
        *request = Request::Get(Place::new(Store::Memory, name), Box::new(Buffer(Arc::clone(&picture.file))));
        if let Some(job) = &mut self.job {
            job.bytes = 0;
        }
        self.start(link);
    }

    fn answer(&mut self, message: Message, link: &mut dyn Link) {
        let Some(job) = &mut self.job else {
            return;
        };
        // late answers to a request that has failed
        let resource = if matches!(job.step, Step::Contacts(..)) { contacts::PHONEBOOK } else { FILES };
        if message.resource != resource || message.transaction != self.transaction {
            return;
        }
        let content = &message.content[..];
        let status = content.first().copied().unwrap_or(REFUSED);
        self.deadline = None;
        match std::mem::replace(&mut job.step, Step::Change) {
            Step::Contacts(asked, mut contacts) => {
                let next = contacts.answer(asked, content);
                self.go_on_with_contacts(contacts, next, link);
            }
            Step::Check(count) => {
                let found = entry(content, job.request.place()).filter(|_| looked(content) == OK);
                let names = job.request.place().path.split('/').count();
                let last = count + 1 == names;
                match found {
                    // the user's own folders are not hidden
                    Some(e) if e.system => self.end(Err(Error::System)),
                    Some(_) if !last => self.go(Step::Check(count + 1), link),
                    Some(_) => self.begin(link),
                    None if looked(content) == NOT_FOUND && last => self.begin(link),
                    None => self.end(Err(error(looked(content)))),
                }
            }
            Step::Free => match looked(content) {
                NOT_FOUND => self.go(Step::Open, link),
                OK => self.end(Err(Error::Exists)),
                other => self.end(Err(error(other))),
            },
            Step::List(mut entries, count) => {
                if matches!(status, OK | MORE) {
                    // Some phones have entries without a name. Others could have one that leads
                    // elsewhere on this computer.
                    let usable = |e: &Entry| !e.name.contains(['/', '\\']) && !e.name.chars().all(|c| c == '.');
                    entries.extend(entry(content, job.request.place()).filter(usable));
                }
                match status {
                    MORE if count >= MOST_ENTRIES => self.end(Err(Error::Endless)),
                    MORE => job.step = Step::List(entries, count + 1),
                    OK | EMPTY if !job.request.changes() => self.end(Ok(Reply::Entries(entries))),
                    OK | EMPTY if entries.is_empty() => self.go(Step::Change, link),
                    OK | EMPTY => self.end(Err(Error::NotEmpty)),
                    _ => self.end(Err(error(status))),
                }
            }
            Step::Open => match content.get(2..6) {
                Some(handle) if status == OK => {
                    let handle = handle.try_into().expect("4 bytes");
                    self.copy(handle, link);
                }
                _ => self.end(Err(error(status))),
            },
            Step::Copy(handle) => match &mut job.request {
                Request::Get(_, to) => {
                    let length = content.get(2..6).map_or(0, |b| u32::from_be_bytes(b.try_into().expect("4 bytes")) as usize);
                    let data = content.get(6..).unwrap_or_default();
                    let data = &data[..length.min(data.len())];
                    if status == END || status == OK && data.is_empty() {
                        return self.close_file(handle, Step::Close, link);
                    }
                    if status != OK {
                        return self.close_file(handle, Step::Abandon(error(status)), link);
                    }
                    job.bytes += data.len() as u64;
                    if job.bytes > u32::MAX.into() {
                        return self.close_file(handle, Step::Abandon(Error::Endless), link);
                    }
                    match to.write_all(data) {
                        // A short piece need not be the last one: a phone may give less at a time.
                        // The next answer says so.
                        Ok(()) => self.copy(handle, link),
                        Err(e) => self.close_file(handle, Step::Abandon(e.into()), link),
                    }
                }
                _ if status == OK => self.copy(handle, link),
                _ => self.close_file(handle, Step::Abandon(error(status)), link),
            },
            Step::Close => {
                let flushed = match &mut job.request {
                    Request::Get(_, to) => to.flush(),
                    _ => Ok(()),
                };
                match flushed {
                    Ok(()) if status == OK && job.picture.is_some() => self.go_on_with_picture(link),
                    Ok(()) if status == OK => self.end(Ok(Reply::Done)),
                    Ok(()) => self.end(Err(error(status))),
                    Err(e) => self.end(Err(e.into())),
                }
            }
            // the phone closes a file by itself when it is full, so the status does not matter
            Step::Abandon(e) if job.request.changes() => self.go(Step::Remove(e), link),
            Step::Abandon(e) | Step::Remove(e) => self.end(Err(e)),
            Step::Change if status == OK => self.end(Ok(Reply::Done)),
            Step::Change => self.end(Err(error(status))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Status, Transfer};

    #[derive(Default)]
    struct Sent(Vec<Transfer>);

    impl Link for Sent {
        fn submit(&mut self, transfer: Transfer) {
            self.0.push(transfer);
        }
    }

    /// Here, because 4 GB would take too long.
    #[test]
    fn a_file_ends_where_its_size_cannot_grow() {
        let parts: [(u8, &[u8]); 5] =
            [(4, &[1, 0, 0, 2, 0xFE, 0]), (0x24, &[6, 1, 2]), (4, &[2, 1, 2, 10, 0, 0]), (5, &[0x81, 2, 64, 0]), (5, &[1, 2, 64, 0])];
        let mut link = Sent::default();
        let mut client = Client::open(Phone::Real, parts.into_iter(), &mut link).unwrap();
        let opened = Finished { transfer: link.0.remove(0), status: Status::Done, length: 0 };
        client.poll(Duration::ZERO, vec![opened], &mut link).unwrap();
        let request = Request::Get(Place::new(Store::Card, "x"), Box::new(std::io::sink()));
        client.job = Some(Job { id: 0, request, picture: None, step: Step::Copy([0; 4]), bytes: u64::from(u32::MAX) - 1 });
        for kind in [READ, CLOSE] {
            let answer = Message { resource: FILES, transaction: client.transaction, kind: 0, content: vec![0, 0, 0, 0, 0, 1, 7] };
            client.answer(answer, &mut link);
            assert_eq!(link.0.last().unwrap().data[9], kind);
        }
        let end = Message { resource: FILES, transaction: client.transaction, kind: 0, content: vec![0, 0] };
        client.answer(end, &mut link);
        assert!(matches!(client.outcomes()[..], [(0, Err(Error::Endless))]));
    }
}
