//! Bounded HTTP/1.0 and HTTP/1.1 for the in-memory page and the message centre.
//! No chunked transfers, pipelining, or listening socket. A download from the data is asked
//! for here, with the phone's internet, and not of its own, and an address that is not in the
//! data is not asked for.

use std::net::Ipv4Addr;
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;

use nemu_gsm::mms::MAX_SIZE;
use smoltcp::socket::tcp::Socket;
use url::Url;

use crate::https;
use crate::phones::Centre;

const HEADER: usize = 4096;
const REQUEST: usize = HEADER + MAX_SIZE;

pub(super) struct Local {
    own: bool,
    /// The code of the phone, such as `RM-561`, so the page is for it.
    code: String,
    request: Vec<u8>,
    reply: Option<Vec<u8>>,
    sent: usize,
    /// A thing from the data is asked for, and is got, if at all.
    ask: Option<crate::home::Ask>,
    fetching: Option<Fetch>,
    /// The address is asked if it is.
    allowed: fn(Ipv4Addr) -> bool,
}

struct Fetch {
    answer: Receiver<Result<Vec<u8>, &'static str>>,
    cancel: Arc<https::Cancel>,
}

impl Drop for Fetch {
    fn drop(&mut self) { self.cancel.stop(); }
}

impl Local {
    pub fn new(own: bool, code: String, allowed: fn(Ipv4Addr) -> bool) -> Self {
        Self { own, code, request: vec![], reply: None, sent: 0, ask: None, fetching: None, allowed }
    }

    pub fn poll(&mut self, socket: &mut Socket<'_>, on: bool, centre: &mut Option<Centre>) -> bool {
        if self.reply.is_none() && self.ask.is_none() && self.fetching.is_none() {
            while socket.can_recv() && self.request.len() < REQUEST {
                let left = REQUEST - self.request.len();
                let _ = socket.recv(|data| {
                    let n = left.min(data.len());
                    self.request.extend_from_slice(&data[..n]);
                    (n, ())
                });
            }
            // A listed thing is asked for on a thread, and not answered as a page.
            match self.listed() {
                Some(ask) => self.ask = Some(ask),
                None => {
                    self.reply = answer(&self.request, self.own, &self.code, on, centre);
                    if self.reply.is_none() && (!socket.may_recv() && socket.may_send() || self.request.len() == REQUEST) {
                        socket.abort();
                        return false;
                    }
                }
            }
        }
        // A download is asked for, and so it is got, on a thread, if the internet is on.
        if self.ask.is_some() && self.fetching.is_none() {
            if !on {
                self.ask = None;
                self.reply = Some(crate::home::page(&self.code, "/", on));
            } else {
                if let Some(fetching) = fetch(self.ask.as_ref().unwrap(), self.allowed) {
                    self.fetching = Some(fetching);
                }
            }
        }
        // The download is got, and so the answer is made.
        if let Some(fetching) = &mut self.fetching {
            match fetching.answer.try_recv() {
                Ok(Ok(body)) => {
                    let ask = self.ask.take().unwrap();
                    self.reply = Some(answer_file(&ask, &body));
                    self.fetching = None;
                }
                Ok(Err(why)) => {
                    self.ask = None;
                    self.fetching = None;
                    self.reply = Some(crate::home::bad(why));
                }
                Err(TryRecvError::Disconnected) => {
                    self.ask = None;
                    self.fetching = None;
                    self.reply = Some(crate::home::bad("The site could not be reached."));
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        // The reply is sent, and so the connection is ended.
        if let Some(reply) = &self.reply {
            if socket.can_send() {
                if let Ok(n) = socket.send_slice(&reply[self.sent..]) { self.sent += n; }
            }
            if self.sent == reply.len() {
                socket.close();
                return false;
            }
        }
        true
    }

    /// A listed thing the phone is asked for, from the request that is here now, or `None`.
    fn listed(&self) -> Option<crate::home::Ask> {
        let Some(end) = self.request.windows(4).position(|w| w == b"\r\n\r\n").map(|n| n + 4) else { return None };
        let Ok(header) = std::str::from_utf8(&self.request[..end]) else { return None };
        let Some(line) = header.split("\r\n").next() else { return None };
        let mut parts = line.split_ascii_whitespace();
        parts.next()?;
        let path = parts.next()?;
        crate::home::ask(&self.code, path.strip_prefix('/').unwrap_or(path))
    }
}

fn response(status: &str, body: &[u8]) -> Vec<u8> {
    let header = format!("HTTP/1.1 {status}\r\nContent-Type: application/vnd.wap.mms-message\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", body.len());
    [header.as_bytes(), body].concat()
}

fn answer(data: &[u8], own: bool, code: &str, on: bool, centre: &mut Option<Centre>) -> Option<Vec<u8>> {
    let error = |status| Some(response(status, &[]));
    let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n").map(|n| n + 4) else {
        return if data.len() >= HEADER { error("431 Request Header Fields Too Large") } else { None };
    };
    if end > HEADER { return error("431 Request Header Fields Too Large"); }
    let Ok(header) = std::str::from_utf8(&data[..end]) else { return error("400 Bad Request") };
    let mut lines = header.split("\r\n");
    let mut first = lines.next()?.split_ascii_whitespace();
    let (Some(method), Some(path), Some(version), None) = (first.next(), first.next(), first.next(), first.next()) else { return error("400 Bad Request") };
    if !matches!(version, "HTTP/1.0" | "HTTP/1.1") { return error("400 Bad Request"); }
    let (mut length, mut mms, mut nokia) = (None, false, false);
    for line in lines.filter(|line| !line.is_empty()) {
        let Some((name, value)) = line.split_once(':') else { return error("400 Bad Request") };
        let value = value.trim();
        if name.eq_ignore_ascii_case("transfer-encoding") { return error("400 Bad Request"); }
        if name.eq_ignore_ascii_case("content-length") {
            if length.is_some() || !value.bytes().all(|b| b.is_ascii_digit()) { return error("400 Bad Request"); }
            let Ok(n) = value.parse::<usize>() else { return error("413 Content Too Large") };
            if n > MAX_SIZE { return error("413 Content Too Large"); }
            length = Some(n);
        }
        if name.eq_ignore_ascii_case("content-type") {
            mms = value.split(';').next().unwrap_or_default().trim().eq_ignore_ascii_case("application/vnd.wap.mms-message");
        }
        if name.eq_ignore_ascii_case("host") {
            let host = value.split(':').next().unwrap_or_default();
            nokia = host.eq_ignore_ascii_case("nokia.mobi") || host.eq_ignore_ascii_case("www.nokia.mobi");
        }
    }
    let size = length.unwrap_or(0);
    if data.len() < end + size { return None; }
    if path == "/mms" || path.starts_with("/mms/") {
        if !own { return error("404 Not Found"); }
        let Some(centre) = centre else { return error("503 Service Unavailable") };
        return match method {
            "POST" if path == "/mms" && length.is_none() => error("411 Length Required"),
            "POST" if path == "/mms" && !mms => error("415 Unsupported Media Type"),
            "POST" if path == "/mms" => match centre.post(&data[end..end + size]) {
                Some(body) => Some(response("200 OK", &body)),
                None => error("400 Bad Request"),
            },
            "GET" => match path.strip_prefix("/mms/").and_then(|id| centre.get(id)) {
                Some(body) => Some(response("200 OK", &body)),
                None => error("404 Not Found"),
            },
            _ => error("405 Method Not Allowed"),
        };
    }
    // Built-in Nokia bookmarks include legacy paths and query strings. The whole retired
    // site is Nemu's entry page; links from that page use Nemu's own host.
    if nokia { return Some(crate::home::entry(code, on)); }
    Some(crate::home::page(code, path.strip_prefix('/').unwrap_or(path), on))
}

/// The download is got, on a thread, with the phone's internet. `None`: there is no thread now.
fn fetch(ask: &crate::home::Ask, allowed: fn(Ipv4Addr) -> bool) -> Option<Fetch> {
    let permit = super::Worker::take()?;
    let (from_thread, to_phone) = sync_channel(1);
    let (source, allowed) = (ask.source().to_owned(), allowed);
    let cancel = Arc::new(https::Cancel::default());
    let worker_cancel = cancel.clone();
    let work = move || {
        let _permit = permit;
        let result = get(&source, allowed, &worker_cancel);
        let _ = from_thread.send(result);
    };
    if thread::Builder::new().name("nemu-ask".into()).spawn(work).is_err() {
        return None;
    }
    Some(Fetch { answer: to_phone, cancel })
}

/// The thing is got, with the phone's internet, and not of its own. Only a `200` is kept: a page
/// of another kind, such as a `404`, is not a file. Redirects are followed, and each hop is
/// answered as the phone's internet.
fn get(source: &str, allowed: fn(Ipv4Addr) -> bool, cancel: &https::Cancel) -> Result<Vec<u8>, &'static str> {
    let url = Url::parse(source).map_err(|_| "The address could not be read.")?;
    let mut request = https::Request {
        method: "GET".into(),
        url,
        headers: vec![
            ("Accept".to_owned(), b"*/*".to_vec()),
            ("Accept-Encoding".to_owned(), b"identity".to_vec()),
        ],
        body: vec![],
    };
    match https::open(&mut request, None, allowed, https::roots(), cancel, None) {
        Ok(opened) => match opened.whole("GET") {
            Ok((200, _, body)) => Ok(body),
            Ok((_, _, _)) => Err("The site did not give the file."),
            Err(_) => Err("The site could not be reached."),
        },
        Err(_) => Err("The site could not be reached."),
    }
}

/// A listed file, as the phone is to get it.
pub(crate) fn file(ask: &crate::home::Ask, allowed: fn(Ipv4Addr) -> bool, cancel: &https::Cancel) -> Result<Vec<u8>, &'static str> {
    let body = get(ask.source(), allowed, cancel)?;
    Ok(if ask.jad() { rewrite_jad(&body, ask.target()) } else { body })
}

/// The download is answered, with the header the phone keeps it by, and the description is
/// fixed to point at Nemu, and not at its maker.
fn answer_file(ask: &crate::home::Ask, body: &[u8]) -> Vec<u8> {
    let body = if ask.jad() { rewrite_jad(body, ask.target()) } else { body.to_vec() };
    let header = format!(
        "HTTP/1.0 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nContent-Disposition: attachment; filename=\"{}\"\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
        ask.content_type(), body.len(), ask.file()
    );
    [header.as_bytes(), body.as_slice()].concat()
}

/// The description is fixed to ask the file at Nemu, and not at its maker, and it is not signed.
fn rewrite_jad(jad: &[u8], target: &str) -> Vec<u8> {
    let text = String::from_utf8(jad.to_vec()).unwrap_or_default();
    let mut out = String::new();
    for line in text.lines() {
        if line.starts_with("MIDlet-Jar-RSA-SHA1") {
            continue;
        }
        if line.starts_with("MIDlet-Jar-URL:") {
            out.push_str(&format!("MIDlet-Jar-URL: {target}"));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{SocketAddrV4, TcpListener};

    /// A plain HTTP server on a fixed address, so a download is asked for and answered, or not.
    fn server(reply: String, body: Vec<u8>) -> (SocketAddrV4, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = match listener.local_addr().unwrap() { std::net::SocketAddr::V4(a) => a, _ => unreachable!() };
        let handle = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                // To its end, in however many parts it comes: closing with unread data would cut off the answer.
                let (mut request, mut part) = (Vec::new(), [0; 4096]);
                while !request.ends_with(b"\r\n\r\n") {
                    match stream.read(&mut part) {
                        Ok(n) if n > 0 => request.extend_from_slice(&part[..n]),
                        _ => return,
                    }
                }
                let _ = stream.write_all(reply.as_bytes());
                if reply.starts_with("HTTP/1.1 200") { let _ = stream.write_all(&body); }
                let _ = stream.read(&mut part);
            }
        });
        (address, handle)
    }

    /// A download is asked for as the phone's internet would, and only a `200` is kept: a page of
    /// another kind, such as a `404`, is not a file.
    fn status(request: &mut https::Request, first: SocketAddrV4) -> Result<Vec<u8>, &'static str> {
        match https::open(request, Some(first), |ip| ip == Ipv4Addr::LOCALHOST, https::roots(), &https::Cancel::default(), None) {
            Ok(opened) => match opened.whole("GET") {
                Ok((200, _, body)) => Ok(body),
                Ok((_, _, _)) => Err("The site did not give the file."),
                Err(_) => Err("The site could not be reached."),
            },
            Err(_) => Err("The site could not be reached."),
        }
    }

    #[test]
    fn a_download_is_answered_only_on_200() {
        let make = |address: SocketAddrV4| https::Request {
            method: "GET".into(),
            url: Url::parse(&format!("http://127.0.0.1:{}", address.port())).unwrap(),
            headers: vec![("Accept".to_owned(), b"*/*".to_vec())],
            body: vec![],
        };
        // A 200 is the file, and is the only thing the phone is handed.
        let (address, one) = server("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 4\r\nConnection: close\r\n\r\n".to_owned(), b"file".to_vec());
        let mut request = make(address);
        assert_eq!(status(&mut request, address), Ok(b"file".to_vec()));
        one.join().unwrap();
        // A 404 is a page of another kind, and so it is not a file.
        let (address, other) = server("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned(), vec![]);
        let mut request = make(address);
        assert!(status(&mut request, address).is_err());
        other.join().unwrap();
    }

    #[test]
    fn downloads_identify_the_client_to_sites_that_require_it() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                let mut part = [0; 1024];
                let n = stream.read(&mut part).unwrap();
                assert!(n > 0 && request.len() + n <= 4096);
                request.extend_from_slice(&part[..n]);
            }
            let identified = std::str::from_utf8(&request).unwrap().lines().any(|line| {
                line.split_once(':').is_some_and(|(name, value)| name.eq_ignore_ascii_case("user-agent") && !value.trim().is_empty())
            });
            let reply = if identified {
                b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nfile".as_slice()
            } else {
                b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".as_slice()
            };
            stream.write_all(reply).unwrap();
        });
        let result = get(&format!("http://{address}/image.jpg"), |ip| ip == Ipv4Addr::LOCALHOST, &https::Cancel::default());
        server.join().unwrap();
        assert_eq!(result, Ok(b"file".to_vec()));
    }

    #[test]
    fn legacy_nokia_bookmarks_open_the_entry_page() {
        for host in ["nokia.mobi", "www.nokia.mobi:80", "NOKIA.MOBI"] {
            let request = format!("GET /entry/van/main/2700 HTTP/1.1\r\nHost: {host}\r\n\r\n");
            for on in [false, true] {
                let page = answer(request.as_bytes(), true, "RM-561", on, &mut None).unwrap();
                assert_eq!(page, crate::home::entry("RM-561", on));
            }
        }
        let page = answer(b"GET /entry/van/main/2700 HTTP/1.1\r\nHost: nemu\r\n\r\n", true, "RM-561", true, &mut None).unwrap();
        assert_eq!(page, crate::home::bad("This page has nothing."));
    }

    #[test]
    fn requests_are_bounded_unambiguous_and_internal_only() {
        for on in [false, true] {
            let public = answer(b"POST /mms HTTP/1.1\r\nContent-Length: 1\r\n\r\nx", false, "RM-561", on, &mut None).unwrap();
            assert!(public.starts_with(b"HTTP/1.1 404"));
        }
        for request in [
            b"POST /mms HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 1\r\n\r\nx".as_slice(),
            b"POST /mms HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n",
            b"POST /mms HTTP/1.1\r\nContent-Length: -1\r\n\r\n",
        ] { assert!(answer(request, true, "RM-561", false, &mut None).unwrap().starts_with(b"HTTP/1.1 400")); }
        assert!(answer(b"POST /mms HTTP/1.1\r\nContent-Length: 307201\r\n\r\n", true, "RM-561", false, &mut None).unwrap().starts_with(b"HTTP/1.1 413"));
        assert!(answer(b"POST /mms HTTP/1.1\r\nContent-Length: 10\r\n\r\nx", true, "RM-561", false, &mut None).is_none());
        assert!(answer(&vec![b'x'; HEADER], true, "RM-561", false, &mut None).unwrap().starts_with(b"HTTP/1.1 431"));
    }

    #[test]
    fn a_listed_download_is_answered_with_the_right_type_and_name() {
        let ask = crate::home::ask("RM-561", "download/games/retro-snake").unwrap();
        let answer = String::from_utf8(answer_file(&ask, b"the jar")).unwrap();
        assert!(answer.starts_with("HTTP/1.0 200 OK\r\n"), "{answer}");
        assert!(answer.contains("Content-Type: application/java-archive\r\n"), "{answer}");
        assert!(answer.contains("Content-Disposition: attachment; filename=\"RetroSnake.jar\"\r\n"), "{answer}");
        assert!(answer.contains("Content-Length: 7\r\n"), "{answer}");
        assert!(answer.ends_with("\r\n\r\nthe jar"), "{answer}");
        let tone = crate::home::ask("RM-561", "download/tones/fur-elise").unwrap();
        let midi = b"MThd\0\0\0\x06\0\x01\0\x01\0\x60";
        let answer = answer_file(&tone, midi);
        let end = answer.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        let header = std::str::from_utf8(&answer[..end]).unwrap();
        assert!(header.contains("Content-Type: audio/midi\r\n"), "{header}");
        assert!(header.contains("filename=\"FurElise.mid\""), "{header}");
        assert!(header.contains(&format!("Content-Length: {}\r\n", midi.len())), "{header}");
        assert_eq!(&answer[end..], midi);
        // A description is asked for, so it is fixed to ask the file at Nemu, and its signature is gone.
        let jad = crate::home::ask("RM-561", "jad/games/retro-snake").unwrap();
        assert!(jad.jad());
        let answer = String::from_utf8(answer_file(&jad, b"MIDlet-Jar-URL: http://elsewhere/RetroSnake.jar\r\nMIDlet-Jar-RSA-SHA1: a\r\nMIDlet-Name: x")).unwrap();
        assert!(answer.contains("Content-Type: text/vnd.sun.j2me.app-descriptor\r\n"), "{answer}");
        assert!(answer.contains("MIDlet-Jar-URL: http://nemu/download/games/retro-snake"), "{answer}");
        assert!(!answer.contains("MIDlet-Jar-RSA-SHA1"), "{answer}");
    }
}
