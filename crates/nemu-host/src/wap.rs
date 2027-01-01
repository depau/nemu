//! A WAP gateway, for phones whose browser knows only WAP 1.x, such as the 3410. The real ones are gone.
//!
//! The phone asks with WSP (WAP-230): without a session at port 9200, and with one at 9201, over WTP (WAP-224). Nemu asks
//! the web for it, see [`pages`]. At 9202 and 9203 would be the same with encryption, WTLS. Nobody answers there, as WTLS
//! has only ciphers that are broken today, and nothing between the phone and this gateway can be overheard.
//!
//! Left out: requests in several packets, which are refused as WTP wants it, pushes, and sign in of HTTP.
mod pages;
#[cfg(test)]
mod tests;
mod wml;
#[cfg(test)]
pub(crate) use wml::show;

use std::collections::VecDeque;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use nemu_gsm::mms::{length, number, uint, Bytes};

use crate::https::Cancel;
use crate::internet::Worker;
use pages::{Answer, Phone, Request, Web};
use wml::Charset;

pub(crate) const PLAIN: u16 = 9200;
pub(crate) const SESSION: u16 = 9201;
/// What a phone takes that does not say it, and the largest request here.
const USUAL: usize = 1400;
/// The largest deck that Nemu makes, with its headers. Not measured yet: browsers of then give up at some 2 kB, whatever
/// they say when they connect.
const WANTED: usize = 1400;
/// The headers of an answer, without the kind of its content.
const HEADERS: usize = 16;
/// Of an answer in one packet of WTP.
const SEGMENT: usize = 1400;
/// Segments that wait for one acknowledgement, if the phone takes so many.
const GROUP: usize = 4;
const SESSIONS: usize = 4;
const TRANSACTIONS: usize = 16;
/// More packets than all of them send at once do not wait for the phone: it can ask again.
const WAITING: usize = 2 * TRANSACTIONS * GROUP;

// The times for IP over a circuit switched call, WAP-224 appendix A.
const HOLD_ON: Duration = Duration::from_secs(2);
const AGAIN: Duration = Duration::from_secs(7);
const FORGET: Duration = Duration::from_secs(40);
const ATTEMPTS: u8 = 8;

const AGENT: &str = "Nemu (+https://github.com/depau/nemu)";

/// WTP packets.
const INVOKE: u8 = 1;
const RESULT: u8 = 2;
const ACK: u8 = 3;
const ABORT: u8 = 4;
const NEXT_RESULT: u8 = 6;
const NACK: u8 = 7;
/// The last packet of a group and of all, and one that is sent again.
const GROUP_END: u8 = 4;
const LAST: u8 = 2;
const REPEATED: u8 = 1;

/// Reasons to abort: of WTP, and of WSP.
const PROTOCOL: (u8, u8) = (0, 1);
const NO_SEGMENTS: (u8, u8) = (0, 4);
const VERSION: (u8, u8) = (0, 6);
const BUSY: (u8, u8) = (0, 7);
const WRONG: (u8, u8) = (1, 0xE0);
const DISCONNECTED: (u8, u8) = (1, 0xE1);

/// Kinds of content that have a number in WSP 1.1. Others go as text.
const KINDS: &[(&str, u8)] = &[
    ("text/html", 0x02), ("text/plain", 0x03), ("text/vnd.wap.wml", 0x08), ("text/vnd.wap.wmlscript", 0x09), ("multipart/form-data", 0x0D),
    ("application/x-www-form-urlencoded", 0x12), ("application/vnd.wap.wmlc", 0x14), ("application/vnd.wap.wmlscriptc", 0x15),
    ("image/gif", 0x1D), ("image/jpeg", 0x1E), ("image/png", 0x20), ("image/vnd.wap.wbmp", 0x21),
];

/// ISO 639 languages from number 1 on, WAP-230 table 41, which has a wrong name for Polish.
const LANGUAGES: &str = "aaabafamarasayazbabebgbhbibnbobrcacocscydadedzeleneoeseteufafifjurfruzgagdglgnguhahehihrhuhyviidwoxhisityojajwkakkzakmknkokskukyzhlnloltlvmg\
    mimkmlmnmomrmsmtmyuknenlnoocomorpaplpsptquzurnrorurwsasdsgshsiskslsmsnsosqsrssstsusvswtatetgthtitktltntotrtstttwug  nafofyiavoieikyiiukllarm";

/// What the phone says about itself when it connects.
#[derive(Clone)]
struct Client {
    agent: String,
    languages: Vec<String>,
    charset: Option<Charset>,
    /// The longest answer that it takes.
    most: usize,
}

impl Default for Client {
    fn default() -> Self { Client { agent: String::new(), languages: vec![], charset: None, most: USUAL } }
}

impl Client {
    fn read(&mut self, headers: &[u8]) -> Option<()> {
        let (mut bytes, mut usual_page) = (Bytes(headers), true);
        while let Some(&first) = bytes.0.first() {
            let field = match first {
                128.. => bytes.byte()? & 127,
                // other numbers from here on, for programs of a maker
                0..=31 => { usual_page = bytes.byte()? == 1; continue; }
                127 => { bytes.byte()?; usual_page = bytes.byte()? == 1; continue; }
                _ => match bytes.text()?.to_ascii_lowercase().as_slice() {
                    b"accept-charset" => 0x01,
                    b"accept-language" => 0x03,
                    b"user-agent" => 0x29,
                    _ => 127,
                },
            };
            let value = bytes.value()?;
            if !usual_page { continue; }
            // Most come with how much the phone likes them, after them.
            let mut inner = Bytes(value);
            if value[0] <= 31 { inner = Bytes(&value[value.len() - inner.length()?..]); }
            let code = inner.0.first().filter(|first| **first >= 128).map(|first| first & 127);
            let text = || inner_text(value, inner.0);
            match field {
                0x01 | 0x3B => {
                    // 0: any
                    let charset = match (code, &*text()) {
                        (Some(0 | 106), _) | (_, "*") => Charset::Utf8,
                        (Some(4), _) => Charset::Latin1,
                        (Some(3), _) => Charset::Ascii,
                        (None, text) if text.to_ascii_lowercase().contains("utf-8") => Charset::Utf8,
                        _ => continue,
                    };
                    self.charset = Some(self.charset.map_or(charset, |known| if charset == Charset::Utf8 || known == Charset::Ascii { charset } else { known }));
                }
                0x03 if self.languages.len() < 8 => match code {
                    Some(code) => self.languages.extend(usize::from(code).checked_sub(1).and_then(|at| LANGUAGES.get(2 * at..2 * at + 2)).map(str::to_owned)),
                    None => self.languages.push(text()),
                },
                0x29 => self.agent = text(),
                _ => {}
            }
        }
        Some(())
    }

    fn request(&self, method: &'static str, url: &[u8], headers: Option<(&str, &[u8])>) -> Request {
        let agent = if self.agent.is_empty() { AGENT.to_owned() } else { format!("{} {AGENT}", self.agent) };
        let mut all = vec![
            ("User-Agent".to_owned(), agent.into_bytes()),
            ("Accept".to_owned(), b"text/vnd.wap.wml, image/vnd.wap.wbmp, text/html;q=0.8, */*;q=0.5".to_vec()),
        ];
        if !self.languages.is_empty() { all.push(("Accept-Language".into(), self.languages.join(", ").into())); }
        if let Some((kind, _)) = headers { all.push(("Content-Type".into(), kind.into())); }
        Request {
            method,
            url: String::from_utf8_lossy(url).into_owned(),
            headers: all,
            body: headers.map_or(vec![], |(_, body)| body.to_vec()),
            charset: self.charset.unwrap_or(Charset::Utf8),
            most: self.most.saturating_sub(HEADERS),
            wanted: self.most.min(WANTED).saturating_sub(HEADERS),
        }
    }
}

/// Text in a header that can go into one of HTTP.
fn inner_text(value: &[u8], inner: &[u8]) -> String {
    let text = Bytes(if value[0] <= 31 { inner } else { value }).text().unwrap_or_default();
    text.iter().take(200).filter(|b| (b' '..127).contains(*b)).map(|b| char::from(*b)).collect()
}

struct Session {
    id: usize,
    /// None: it is suspended.
    port: Option<u16>,
    client: Client,
}

struct Job {
    answer: Receiver<Answer>,
    cancel: Arc<Cancel>,
}

impl Drop for Job {
    fn drop(&mut self) { self.cancel.stop(); }
}

enum State {
    Working(Job),
    /// The answer, and the segments of it that the phone did not acknowledge yet: from where, and how many.
    Sending { pdu: Vec<u8>, first: usize, count: usize, attempts: u8 },
    /// It is known for a while, as the phone may ask again.
    Done,
}

/// A request of the phone, with its answer.
struct Transaction {
    /// The port of the phone, and where it thinks that the gateway is.
    from: (u16, SocketAddrV4),
    /// Without a session, only the low byte is used.
    id: u16,
    /// How many segments the phone takes at once. None: it does not know segments.
    group: Option<usize>,
    state: State,
    /// The last time that something was sent, or came.
    since: Duration,
    held: bool,
}

/// A packet of UDP for the phone: where it comes from, the port of the phone, and what is in it.
pub(crate) type Packet = (SocketAddrV4, u16, Vec<u8>);

#[derive(Default)]
pub(crate) struct Gateway {
    web: Arc<Web>,
    sessions: Vec<Session>,
    last_session: usize,
    transactions: Vec<Transaction>,
    out: VecDeque<Packet>,
}

fn number_of(bytes: &[u8]) -> usize { bytes.iter().take(4).fold(0, |n, b| n << 8 | usize::from(*b)) }

/// What is in the variable part of a header of WTP: the most octets in a group, and the number of a segment.
fn options(bytes: &mut Bytes) -> Option<(Option<usize>, Option<usize>)> {
    let (mut group, mut segment) = (None, None);
    loop {
        let first = bytes.byte()?;
        let size = if first & 4 != 0 { bytes.byte()?.into() } else { usize::from(first & 3) };
        let data = bytes.take(size)?;
        match (first >> 3 & 15, data) {
            (2, [4, size @ ..]) => group = Some(number_of(size)),
            (3, number) => segment = Some(number_of(number)),
            _ => {}
        }
        if first & 128 == 0 { return Some((group, segment)); }
    }
}

/// WSP's number for a code of HTTP.
fn status(code: u16) -> u8 {
    match code {
        100..=599 => (code / 100 * 16 + (code % 100).min(15)) as u8 + if code >= 500 { 16 } else { 0 },
        _ => 0x60,
    }
}

fn reply(answer: &Answer) -> Vec<u8> {
    let kind = answer.kind.split(';').next().unwrap_or_default().trim();
    let mut headers = vec![];
    match KINDS.iter().find(|(name, _)| *name == kind) {
        Some((_, code)) => headers.push(128 | code),
        None => headers.extend(kind.bytes().take(200).filter(|b| (33..127).contains(b)).chain([0])),
    }
    // Cache-Control: no-cache
    if answer.changes { headers.extend([0x88, 0x80]); }
    let mut pdu = vec![0x04, status(answer.code)];
    uint(&mut pdu, headers.len());
    pdu.extend(headers);
    pdu.extend(&answer.body);
    pdu
}

fn failed(code: u16) -> Vec<u8> { reply(&Answer { code, kind: "text/plain".into(), changes: true, body: vec![] }) }

/// The kind of what the phone sends, as in HTTP.
fn content_type(value: &[u8]) -> Option<String> {
    let mut bytes = Bytes(value);
    if *value.first()? <= 31 { let n = bytes.length()?; bytes = Bytes(bytes.take(n)?); }
    let mut kind = match *bytes.0.first()? {
        code @ 128.. => { bytes.byte()?; KINDS.iter().find(|(_, own)| *own == code & 127)?.0.to_owned() }
        _ => inner_text(value, bytes.0),
    };
    if bytes.0.first() == Some(&0x81) {
        bytes.byte()?;
        if let Some(charset) = number(&mut bytes).and_then(|code| [(106, "utf-8"), (4, "iso-8859-1"), (3, "us-ascii")].into_iter().find(|(own, _)| *own == code)) {
            kind = format!("{kind}; charset={}", charset.1);
        }
    }
    Some(kind)
}

/// The answer to what the phone can do, and how long the longest answer may be.
fn capabilities(asked: &[u8], client: &mut Client) -> Option<Vec<u8>> {
    let (mut bytes, mut out) = (Bytes(asked), vec![]);
    while !bytes.0.is_empty() {
        let size = bytes.uint()?;
        let mut one = Bytes(bytes.take(size)?);
        let Some(128..) = one.0.first() else { continue };
        let id = one.byte()?;
        let mut mine = vec![id];
        match id & 127 {
            0 => {
                // 0: no limit
                client.most = one.uint().filter(|most| *most > 0).unwrap_or(usize::MAX);
                continue; // as the phone says
            }
            1 => {
                if one.uint().is_some_and(|most| (1..=USUAL).contains(&most)) { continue; }
                uint(&mut mine, USUAL);
            }
            // only that a session can go on later
            2 => mine.push(one.byte()? & 0x20),
            3 => mine.push(one.byte()?.clamp(1, 4)),
            4 => continue,
            // none of it: methods, pages of headers, and what is not known
            _ => {}
        }
        length(&mut out, mine.len()); // it is never longer than 30
        out.extend(mine);
    }
    Some(out)
}

impl Gateway {
    /// The phone's connection has ended. It may go on with its session in the next one.
    pub(crate) fn hang_up(mut self) -> Self {
        self.transactions.clear();
        self.out.clear();
        self
    }

    pub(crate) fn is_idle(&self) -> bool { self.transactions.is_empty() && self.out.is_empty() }

    /// `to`: any address, as the phone has one of a gateway that is long gone, and [`PLAIN`] or [`SESSION`]. `code`, `on` and `allowed` are as in [`crate::internet::Internet`].
    pub(crate) fn from_phone(&mut self, now: Duration, port: u16, to: SocketAddrV4, data: &[u8], code: &str, on: bool, allowed: fn(Ipv4Addr) -> bool) {
        let phone = Phone { code: code.to_owned(), on, allowed };
        let from = (port, to);
        if to.port() == PLAIN {
            let Some((id, pdu)) = data.split_first() else { return };
            if self.transactions.iter().any(|t| t.from == from && t.id == u16::from(*id)) { return; }
            let client = Client::default();
            if let Some(Ok(state)) = self.method(pdu, client, &phone) { self.add(now, from, u16::from(*id), None, state); }
            return;
        }
        let mut all = Bytes(data);
        if data.first() != Some(&0) {
            self.packet(now, from, data, &phone);
            return;
        }
        all.byte();
        while let Some(size) = all.byte() {
            let size = match size { 0..=127 => usize::from(size), _ => usize::from(size & 127) << 8 | usize::from(all.byte().unwrap_or(0)) };
            let Some(one) = all.take(size) else { return };
            self.packet(now, from, one, &phone);
        }
    }

    fn add(&mut self, now: Duration, from: (u16, SocketAddrV4), id: u16, group: Option<usize>, state: State) {
        self.transactions.push(Transaction { from, id, group, state, since: now, held: false });
    }

    fn abort(&mut self, from: (u16, SocketAddrV4), id: u16, (kind, reason): (u8, u8)) {
        let [high, low] = (id ^ 0x8000).to_be_bytes();
        self.out.push_back((from.1, from.0, vec![ABORT << 3 | kind, high, low, reason]));
    }

    /// One packet of WTP.
    fn packet(&mut self, now: Duration, from: (u16, SocketAddrV4), data: &[u8], phone: &Phone) -> Option<()> {
        if self.out.len() > WAITING { return None; }
        let mut bytes = Bytes(data);
        let first = bytes.byte()?;
        let id = u16::from_be_bytes([bytes.byte()?, bytes.byte()?]);
        let known = self.transactions.iter().position(|t| t.from == from && t.id == id);
        match first >> 3 & 15 {
            INVOKE => {
                let class = bytes.byte()?;
                if let Some(at) = known {
                    // It asks again, as it heard nothing. What is being sent comes again of itself.
                    if self.transactions[at].held && matches!(self.transactions[at].state, State::Working(_)) { self.hold_on(at); }
                    return Some(());
                }
                if class >> 6 != 0 { self.abort(from, id, VERSION); return None; }
                let group = if first & 128 != 0 { options(&mut bytes)?.0 } else { None };
                if first & LAST == 0 { self.abort(from, id, NO_SEGMENTS); return None; }
                let group = (first & GROUP_END == 0 || group.is_some()).then(|| (group.unwrap_or(0) / SEGMENT).clamp(1, GROUP));
                match class & 3 {
                    0 => self.end_session(from, bytes.0)?,
                    2 if self.transactions.iter().filter(|t| !matches!(t.state, State::Done)).count() >= TRANSACTIONS => self.abort(from, id, BUSY),
                    2 => match self.request(from, bytes.0, group.is_some(), phone) {
                        Ok(state) => {
                            self.add(now, from, id, group, state);
                            self.send(self.transactions.len() - 1, now, 0);
                        }
                        Err(reason) => self.abort(from, id, reason),
                    },
                    _ => self.abort(from, id, PROTOCOL),
                }
            }
            ACK => {
                let segment = if first & 128 != 0 { options(&mut bytes)?.1 } else { None };
                // It only says that it still wants this answer.
                if first & 4 != 0 { return None; }
                let at = known?;
                let transaction = &mut self.transactions[at];
                let State::Sending { pdu, first, count, attempts } = &mut transaction.state else { return None };
                if segment.is_some_and(|segment| segment + 1 != *first + *count) { return None; }
                *first += *count;
                *attempts = 0;
                transaction.since = now;
                if *first * SEGMENT >= pdu.len() { transaction.state = State::Done; } else { self.send(at, now, 0); }
            }
            NACK => {
                let missing = bytes.byte()?;
                let missing = bytes.take(missing.into())?.to_vec();
                let at = known?;
                if let State::Sending { first, count, .. } = self.transactions[at].state {
                    for segment in first..first + count {
                        if missing.is_empty() || missing.contains(&(segment as u8)) { self.segment(at, segment, REPEATED); }
                    }
                }
            }
            ABORT => {
                let at = known?;
                self.transactions[at].state = State::Done;
                self.transactions[at].since = now;
            }
            _ => {}
        }
        Some(())
    }

    /// The phone does not wait for an answer to these.
    fn end_session(&mut self, from: (u16, SocketAddrV4), pdu: &[u8]) -> Option<()> {
        let mut bytes = Bytes(pdu);
        let (kind, id) = (bytes.byte()?, bytes.uint()?);
        let at = self.sessions.iter().position(|session| session.id == id)?;
        match kind {
            0x05 => { self.sessions.remove(at); }
            0x08 => self.sessions[at].port = None,
            _ => return None,
        }
        self.transactions.retain(|t| t.from != from || matches!(t.state, State::Done));
        Some(())
    }

    /// A request in a session, or for one. `segments`: the phone knows them.
    fn request(&mut self, from: (u16, SocketAddrV4), pdu: &[u8], segments: bool, phone: &Phone) -> Result<State, (u8, u8)> {
        let ready = |pdu| State::Sending { pdu, first: 0, count: 0, attempts: 0 };
        let mut bytes = Bytes(pdu);
        match pdu.first() {
            Some(0x01) => {
                let (client, mine) = connect(&mut bytes).ok_or(WRONG)?;
                // The phone has one session from here.
                self.sessions.retain(|session| session.port != Some(from.0));
                if self.sessions.len() == SESSIONS { self.sessions.remove(0); }
                self.last_session += 1;
                let id = self.last_session;
                self.sessions.push(Session { id, port: Some(from.0), client });
                let mut pdu = vec![0x02];
                uint(&mut pdu, id);
                uint(&mut pdu, mine.len());
                pdu.push(0);
                pdu.extend(mine);
                Ok(ready(pdu))
            }
            Some(0x09) => {
                bytes.byte();
                let id = bytes.uint().ok_or(WRONG)?;
                // After a new start of Nemu, none is known.
                let session = self.sessions.iter_mut().find(|session| session.id == id).ok_or(DISCONNECTED)?;
                session.port = Some(from.0);
                Ok(ready(vec![0x04, 0x20, 0]))
            }
            _ => {
                let mut client = self.sessions.iter().find(|session| session.port == Some(from.0)).ok_or(DISCONNECTED)?.client.clone();
                // The number of a segment is one octet.
                client.most = client.most.min(if segments { 255 * SEGMENT } else { SEGMENT });
                self.method(pdu, client, phone).ok_or(WRONG)?.or_else(|pdu| Ok(ready(pdu)))
            }
        }
    }

    /// Ask the web. `Err`: the answer is here already.
    fn method(&self, pdu: &[u8], mut client: Client, phone: &Phone) -> Option<Result<State, Vec<u8>>> {
        let mut bytes = Bytes(pdu);
        let method = match bytes.byte()? {
            0x40 => "GET",
            0x42 => "HEAD",
            0x60 => "POST",
            0x41..=0x7F => return Some(Err(failed(501))),
            _ => return None,
        };
        let size = bytes.uint()?;
        let request = if method == "POST" {
            let headers = bytes.uint()?;
            let url = bytes.take(size)?;
            let mut headers = Bytes(bytes.take(headers)?);
            let kind = content_type(headers.value()?).unwrap_or_else(|| "application/octet-stream".into());
            client.read(headers.0);
            client.request(method, url, Some((&kind, bytes.0)))
        } else {
            let url = bytes.take(size)?;
            // What cannot be read of them does not matter.
            client.read(bytes.0);
            client.request(method, url, None)
        };
        let busy = |web: &Web, request: &Request| Some(Err(reply(&web.message("Nemu is busy. Please try again.", request))));
        let Some(permit) = Worker::take() else { return busy(&self.web, &request) };
        let (sender, answer) = sync_channel(1);
        let cancel = Arc::new(Cancel::default());
        let (web, phone, its_cancel) = (self.web.clone(), phone.clone(), cancel.clone());
        let work = move || {
            let _permit = permit;
            let _ = sender.send(web.answer(request, &phone, &its_cancel));
        };
        if thread::Builder::new().name("nemu-wap".into()).spawn(work).is_err() { return Some(Err(failed(503))); }
        Some(Ok(State::Working(Job { answer, cancel })))
    }

    fn hold_on(&mut self, at: usize) {
        let transaction = &mut self.transactions[at];
        transaction.held = true;
        let [high, low] = (transaction.id ^ 0x8000).to_be_bytes();
        self.out.push_back((transaction.from.1, transaction.from.0, vec![ACK << 3, high, low]));
    }

    /// Send the next group of segments, if there is an answer.
    fn send(&mut self, at: usize, now: Duration, repeated: u8) {
        let transaction = &mut self.transactions[at];
        let State::Sending { pdu, first, count, .. } = &mut transaction.state else { return };
        // At least one: an answer is never empty.
        *count = pdu.len().div_ceil(SEGMENT).saturating_sub(*first).min(transaction.group.unwrap_or(1));
        transaction.since = now;
        for segment in *first..*first + *count { self.segment(at, segment, repeated); }
    }

    fn segment(&mut self, at: usize, segment: usize, repeated: u8) {
        let transaction = &self.transactions[at];
        let State::Sending { pdu, first, count, .. } = &transaction.state else { return };
        let Some(rest) = pdu.get(segment * SEGMENT..) else { return };
        let [high, low] = (transaction.id ^ 0x8000).to_be_bytes();
        let end = match (rest.len() <= SEGMENT, segment + 1 == first + count) {
            (true, _) if segment == 0 => LAST | GROUP_END,
            (true, _) => LAST,
            (false, true) => GROUP_END,
            (false, false) => 0,
        };
        let kind = if segment == 0 { RESULT } else { NEXT_RESULT };
        let mut packet = vec![kind << 3 | end | repeated, high, low];
        if segment > 0 { packet.push(segment as u8); }
        packet.extend(&rest[..rest.len().min(SEGMENT)]);
        self.out.push_back((transaction.from.1, transaction.from.0, packet));
    }

    /// The next packet for the phone. Call it until there is none.
    pub(crate) fn poll(&mut self, now: Duration) -> Option<Packet> {
        for at in (0..self.transactions.len()).rev() {
            let transaction = &mut self.transactions[at];
            let waited = now.saturating_sub(transaction.since);
            match &mut transaction.state {
                State::Working(job) => {
                    let pdu = match job.answer.try_recv() {
                        Ok(answer) => reply(&answer),
                        Err(TryRecvError::Disconnected) => failed(500),
                        Err(TryRecvError::Empty) => {
                            if transaction.from.1.port() == SESSION && !transaction.held && waited >= HOLD_ON { self.hold_on(at); }
                            continue;
                        }
                    };
                    if transaction.from.1.port() == PLAIN {
                        let (from, id) = (transaction.from, transaction.id as u8);
                        self.transactions.remove(at);
                        self.out.push_back((from.1, from.0, [&[id], &pdu[..]].concat()));
                    } else {
                        transaction.state = State::Sending { pdu, first: 0, count: 0, attempts: 0 };
                        self.send(at, now, 0);
                    }
                }
                // A call carries 1200 octets in a second at most.
                State::Sending { count, attempts, .. } if waited >= AGAIN + Duration::from_secs(*count as u64) => {
                    *attempts += 1;
                    if *attempts > ATTEMPTS { self.transactions.remove(at); } else { self.send(at, now, REPEATED); }
                }
                State::Done if waited >= FORGET => { self.transactions.remove(at); }
                _ => {}
            }
        }
        let done = self.transactions.iter().filter(|t| matches!(t.state, State::Done)).count();
        if done > TRANSACTIONS {
            if let Some(oldest) = self.transactions.iter().position(|t| matches!(t.state, State::Done)) { self.transactions.remove(oldest); }
        }
        self.out.pop_front()
    }
}

/// The phone, and the capabilities in the answer.
fn connect(bytes: &mut Bytes) -> Option<(Client, Vec<u8>)> {
    let (_, version) = (bytes.byte()?, bytes.byte()?);
    if version >> 4 != 1 { return None; }
    let (asked, headers) = (bytes.uint()?, bytes.uint()?);
    let mut client = Client::default();
    let mine = capabilities(bytes.take(asked)?, &mut client)?;
    client.read(bytes.take(headers)?);
    Some((client, mine))
}
