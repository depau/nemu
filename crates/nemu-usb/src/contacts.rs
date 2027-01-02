//! The contacts in a Nokia phone's memory, through its phonebook server at Phonet resource 0x03.
//!
//! Messages \[H, on 09.98\]; the content begins with a 0, and answers have the next number:
//!
//! | Message | Meaning |
//! |---|---|
//! | 0x03 | how many places there are, and how many are used |
//! | 0x07 | read the place with this number |
//! | 0x0B | write a place, 0xFFFF = the next free one; the answer has the number |
//! | 0x0F | empty a place |
//!
//! A contact is a list of blocks: kind (2), size (2), number of the block, content. **Writing
//! replaces the whole contact**, so what is not sent again is gone. **A block of an odd size
//! before another one stops the phone** with a memory fault at 0xF0BD95F4. So this writes only
//! the kinds that were tried, whose sizes are always even, and does not change contacts that have
//! others.

pub(crate) const PHONEBOOK: u8 = 0x03;

// messages
const COUNT: u8 = 0x03;
const READ: u8 = 0x07;
const WRITE: u8 = 0x0B;
const EMPTY: u8 = 0x0F;

/// The phone's memory; the SIM card is 6 \[M, gammu\].
const MEMORY: u8 = 5;
const NEXT_FREE: u16 = 0xFFFF;
/// In answers: failed, with the reason 4 bytes on.
const FAILED: u8 = 0x0F;
/// Reasons that mean "nothing there".
const NOTHING: [u8; 4] = [0x30, 0x31, 0x33, 0x3B];

// kinds of blocks
const NAME: u8 = 0x07;
const MAIL: u8 = 0x08;
const NOTE: u8 = 0x0A;
const NUMBER: u8 = 0x0B;
const WEB: u8 = 0x2C;
/// The phone adds this by itself; it has the number of the place.
const PLACE: u8 = 0x2F;
const FIRST: u8 = 0x46;
const LAST: u8 = 0x47;

/// Of the first and the last name each, and of a number: what the phone's own form takes. It
/// cuts longer names without a word \[H\].
const NAME_LENGTH: usize = 50;
/// The size of a text has one byte.
const TEXT_LENGTH: usize = 126;
const NUMBERS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Home = 2,
    Mobile = 3,
    Fax = 4,
    Work = 6,
    General = 10,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Contact {
    /// As the phone shows it. It makes this from the first and last name if there are any.
    pub name: String,
    pub first: String,
    pub last: String,
    pub numbers: Vec<(Kind, String)>,
    pub mails: Vec<String>,
    pub webs: Vec<String>,
    pub notes: Vec<String>,
    /// The phone has more about this contact, such as a picture or a birthday. It can be
    /// deleted, but not changed.
    pub more: bool,
}

/// A contact and its place in the phone.
pub type Entry = (u16, Contact);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// All contacts in the phone's memory.
    List,
    Add(Contact),
    /// Replace a contact. The first one is what the caller has read; if the phone has something
    /// else at that place by now, nothing happens.
    Change(u16, Contact, Contact),
    /// The same for deleting.
    Delete(u16, Contact),
}

/// Why a contact cannot be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("the contact is no longer what it was on the phone")]
    Changed,
    #[error("the phone has details of this contact that Nemu would lose")]
    More,
    #[error("a contact needs a name or a number")]
    Empty,
    #[error("names and numbers can have {NAME_LENGTH} characters, other texts {TEXT_LENGTH}")]
    TooLong,
    #[error("a contact can have {NUMBERS} numbers")]
    TooManyNumbers,
    #[error("a number can have digits and + * # p w")]
    Number,
}

/// Messages that leave the phonebook as it is.
pub(crate) fn only_reads(kind: u8) -> bool {
    matches!(kind, COUNT | READ)
}

pub(crate) enum Next {
    Send(u8, Vec<u8>),
    /// What was found, or the place that was written.
    Done(Vec<Entry>, Option<u16>),
    Refused(Refusal),
    /// The phone's reason.
    Failed(u8),
}

/// A request under way.
pub(crate) struct Job {
    request: Request,
    /// The place that was asked for last.
    place: u16,
    places: u16,
    used: u16,
    found: Vec<Entry>,
}

fn text(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_be_bytes).collect()
}

fn read_text(content: &[u8]) -> String {
    let units = content.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).take_while(|&c| c != 0);
    String::from_utf16_lossy(&units.collect::<Vec<_>>())
}

impl Contact {
    fn check(&self) -> Result<(), Refusal> {
        let texts = || self.mails.iter().chain(&self.webs).chain(&self.notes);
        let long = |s: &String, length| s.encode_utf16().count() > length;
        let dialled = |s: &String| !s.is_empty() && s.chars().enumerate().all(|(i, c)| c.is_ascii_digit() || "*#pw".contains(c) || c == '+' && i == 0);
        let names = || [&self.name, &self.first, &self.last].into_iter();
        if names().all(|n| n.trim().is_empty()) && self.numbers.is_empty() {
            Err(Refusal::Empty)
        } else if names().chain(self.numbers.iter().map(|n| &n.1)).any(|s| long(s, NAME_LENGTH)) || texts().any(|t| long(t, TEXT_LENGTH)) {
            Err(Refusal::TooLong)
        } else if self.numbers.len() > NUMBERS {
            Err(Refusal::TooManyNumbers)
        } else if !self.numbers.iter().all(|n| dialled(&n.1)) {
            Err(Refusal::Number)
        } else {
            Ok(())
        }
    }

    fn encode(&self) -> Vec<u8> {
        let mut blocks = vec![0];
        let mut add = |kind: u8, head: &[u8], s: &str| {
            let text = text(&s.replace('\0', " "));
            blocks[0] += 1;
            let number = blocks[0];
            blocks.extend([kind, 0]);
            blocks.extend(((6 + head.len() + text.len()) as u16).to_be_bytes());
            blocks.push(number);
            blocks.extend(head);
            blocks.push(text.len() as u8);
            blocks.extend(text);
        };
        if self.first.is_empty() && self.last.is_empty() {
            if !self.name.is_empty() {
                add(NAME, &[], &self.name);
            }
        } else {
            [(FIRST, &self.first), (LAST, &self.last)].into_iter().filter(|n| !n.1.is_empty()).for_each(|(kind, s)| add(kind, &[], s));
        }
        self.numbers.iter().for_each(|(kind, s)| add(NUMBER, &[*kind as u8, 0, 0, 0], s));
        for (kind, texts) in [(MAIL, &self.mails), (WEB, &self.webs), (NOTE, &self.notes)] {
            texts.iter().for_each(|s| add(kind, &[], s));
        }
        blocks
    }

    /// From the blocks of an answer.
    fn decode(mut blocks: &[u8]) -> Contact {
        let mut c = Contact::default();
        while let &[kind, _, high, low, _, ..] = blocks {
            let size = usize::from(u16::from_be_bytes([high, low]));
            if size < 6 || size > blocks.len() {
                c.more = true;
                break;
            }
            let (block, rest) = blocks.split_at(size);
            blocks = rest;
            let text = || read_text(&block[6..]);
            match kind {
                NAME => c.name = text(),
                FIRST => c.first = text(),
                LAST => c.last = text(),
                MAIL => c.mails.push(text()),
                WEB => c.webs.push(text()),
                NOTE => c.notes.push(text()),
                PLACE => {}
                NUMBER if size > 10 => {
                    let kind = match block[5] {
                        2 => Kind::Home,
                        3 => Kind::Mobile,
                        4 => Kind::Fax,
                        6 => Kind::Work,
                        10 => Kind::General,
                        _ => {
                            c.more = true;
                            Kind::General
                        }
                    };
                    // the bytes between belong to a voice tag
                    c.more |= block[6..9] != [0, 0, 0];
                    c.numbers.push((kind, read_text(&block[10..])));
                }
                _ => c.more = true,
            }
        }
        c
    }
}

impl Request {
    pub(crate) fn changes(&self) -> bool {
        !matches!(self, Request::List)
    }
}

fn read(place: u16) -> Next {
    let [high, low] = place.to_be_bytes();
    Next::Send(READ, vec![1, 1, 0, 1, 0xFE, MEMORY, 0, 0, 0, 0, high, low, 0, 0, 1])
}

fn write(place: u16, contact: &Contact) -> Next {
    let [high, low] = place.to_be_bytes();
    let head = [0, 1, 1, 0, 0, 0x10, 2, MEMORY, high, low, 0, 0, 0, 0, 0, 0, 0];
    Next::Send(WRITE, [&head[..], &contact.encode()].concat())
}

impl Job {
    pub fn new(request: Request) -> Self {
        Job { request, place: 0, places: 0, used: 0, found: Vec::new() }
    }

    /// How many contacts were read.
    pub fn progress(&self) -> u64 {
        self.found.len() as u64
    }

    pub fn start(&mut self) -> Next {
        let new = match &self.request {
            Request::Add(new) | Request::Change(_, _, new) => new.check(),
            Request::List | Request::Delete(..) => Ok(()),
        };
        match (new, &self.request) {
            (Err(refusal), _) => Next::Refused(refusal),
            (_, Request::List) => Next::Send(COUNT, vec![2, MEMORY, 0x55, 0x55, 0x55, 0]),
            (_, Request::Add(new)) => write(NEXT_FREE, new),
            (_, &(Request::Change(place, ..) | Request::Delete(place, _))) => {
                self.place = place;
                read(place)
            }
        }
    }

    /// The answer to the message of kind `asked`.
    pub fn answer(&mut self, asked: u8, content: &[u8]) -> Next {
        let failed = (content.get(2) == Some(&FAILED)).then(|| content.get(6).copied().unwrap_or(0));
        match (asked, &self.request) {
            (COUNT, _) if failed.is_none() && content.len() >= 18 => {
                self.places = u16::from_be_bytes([content[14], content[15]]);
                self.used = u16::from_be_bytes([content[16], content[17]]);
                self.next()
            }
            (READ, Request::List) => {
                match failed {
                    None => self.found.push((self.place, Contact::decode(content.get(18..).unwrap_or_default()))),
                    Some(reason) if NOTHING.contains(&reason) => {}
                    Some(reason) => return Next::Failed(reason),
                }
                self.next()
            }
            (READ, Request::Change(place, old, new)) => match failed {
                None if Contact::decode(content.get(18..).unwrap_or_default()) != *old => Next::Refused(Refusal::Changed),
                None if old.more => Next::Refused(Refusal::More),
                None => write(*place, new),
                Some(reason) if NOTHING.contains(&reason) => Next::Refused(Refusal::Changed),
                Some(reason) => Next::Failed(reason),
            },
            (READ, Request::Delete(place, old)) => match failed {
                None if Contact::decode(content.get(18..).unwrap_or_default()) != *old => Next::Refused(Refusal::Changed),
                None => {
                    let [high, low] = place.to_be_bytes();
                    let rest = [0, 0, 0, 0, MEMORY, 0x55, 0x55, 0x55];
                    Next::Send(EMPTY, [&[0x55, 1, 4, 0x55, 0, 0x10, 0xFF, 2, high, low], &rest[..]].concat())
                }
                Some(reason) if NOTHING.contains(&reason) => Next::Refused(Refusal::Changed),
                Some(reason) => Next::Failed(reason),
            },
            (WRITE, _) if failed.is_none() && content.len() >= 10 => Next::Done(Vec::new(), Some(u16::from_be_bytes([content[8], content[9]]))),
            (EMPTY, _) if failed.is_none() => Next::Done(Vec::new(), None),
            _ => Next::Failed(failed.unwrap_or(0)),
        }
    }

    /// Read on until all contacts were found.
    fn next(&mut self) -> Next {
        if self.found.len() >= usize::from(self.used) || self.place >= self.places {
            return Next::Done(std::mem::take(&mut self.found), None);
        }
        self.place += 1;
        read(self.place)
    }
}
