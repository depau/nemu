//! What a phone gets when its pages are made simple, see [`simple`].
//!
//! Its browser is too old for today's `https`. So `https://example.com/a` is `http://example.com.443.pages.nemu:81/a` for
//! it, and Nemu asks the site with encryption. Only Nemu answers for these names, and no other program can ask it.
use std::collections::{HashMap, VecDeque};
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::mpsc::SyncSender;
use std::sync::Mutex;

use url::Url;

use crate::https::{self, Cancel, Headers, Request};
use crate::simple::{self, Kind, Written};

pub(crate) const PORT: u16 = 81;
pub(crate) const SUFFIX: &str = ".pages.nemu";
/// For the later parts of pages, and for pictures.
const OWN: &str = "http://nemu:81";
/// With at most 64 parts each, some 5 MB.
const PAGES: usize = 8;
const COOKIES: usize = 256;

struct Page {
    id: String,
    parts: Vec<Vec<u8>>,
    pictures: Vec<Url>,
}

struct Cookie {
    host: String,
    name: String,
    value: String,
    secure: bool,
}

/// What sites want to be told again, until the phone stops. The browser cannot keep it: it does not know who a site
/// really is.
///
/// ponytail: only the same host gets it back, so a login for all of example.com works on one of its hosts. More needs the
/// list of public suffixes.
#[derive(Default)]
pub(crate) struct Cookies(Vec<Cookie>);

impl Cookies {
    pub(crate) fn give(&self, request: &mut Request) {
        request.headers.retain(|(n, _)| !n.eq_ignore_ascii_case("cookie"));
        let own = self.0.iter().filter(|c| request.url.host_str() == Some(&c.host) && (!c.secure || request.url.scheme() == "https"));
        let all = own.map(|c| format!("{}={}", c.name, c.value)).collect::<Vec<_>>().join("; ");
        if !all.is_empty() { request.headers.push(("Cookie".into(), all.into())); }
    }

    /// Takes them out of `headers`.
    pub(crate) fn take(&mut self, url: &Url, headers: &mut Headers) {
        for (_, line) in headers.extract_if(.., |(n, _)| n.eq_ignore_ascii_case("set-cookie")) {
            let (Ok(line), Some(host)) = (std::str::from_utf8(&line), url.host_str()) else { continue };
            let mut fields = line.split(';').map(|f| f.split_once('=').map_or((f.trim(), ""), |(n, v)| (n.trim(), v.trim())));
            let Some((name, value)) = fields.next().filter(|(n, _)| !n.is_empty()) else { continue };
            let (mut secure, mut max_age, mut expires) = (false, None, None);
            for (field, value) in fields {
                match field.to_ascii_lowercase().as_str() {
                    "secure" => secure = true,
                    "max-age" => max_age = value.parse::<i64>().ok(),
                    "expires" => expires = chrono::DateTime::parse_from_rfc2822(&value.replace('-', " ")).ok(),
                    _ => {}
                }
            }
            let encrypted = url.scheme() == "https";
            let old = self.0.iter().position(|c| c.host == host && c.name == name);
            // Who can change what is not encrypted must not change this.
            if !encrypted && (secure || old.is_some_and(|at| self.0[at].secure)) { continue; }
            if let Some(at) = old { self.0.remove(at); }
            if max_age.map_or_else(|| expires.is_some_and(|e| e <= crate::system::now()), |a| a <= 0) { continue; }
            if self.0.len() == COOKIES { self.0.remove(0); }
            self.0.push(Cookie { host: host.into(), name: name.into(), value: value.into(), secure });
        }
    }
}

#[derive(Default)]
pub(crate) struct Session {
    pages: Mutex<VecDeque<Page>>,
    cookies: Mutex<Cookies>,
}

/// The address for the phone. Without encryption it is the same one.
fn alias(url: &Url) -> Option<String> {
    if url.scheme() == "http" { return Some(url.to_string()); }
    let mut alias = url.clone();
    alias.set_scheme("http").ok()?;
    alias.set_host(Some(&format!("{}.{}{SUFFIX}", url.host_str()?, url.port_or_known_default()?))).ok()?;
    alias.set_port(Some(PORT)).ok()?;
    Some(alias.into())
}

fn real(alias: &Url) -> Option<Url> {
    let (host, port) = alias.host_str()?.strip_suffix(SUFFIX)?.rsplit_once('.')?;
    let mut url = Url::parse(&format!("https://{host}:{}/", port.parse::<u16>().ok()?)).ok()?;
    url.set_path(alias.path());
    url.set_query(alias.query());
    Some(url)
}

fn response(content_type: &str, body: &[u8]) -> Vec<u8> {
    let head = format!("HTTP/1.0 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
    // A picture has its address for ever.
    let keep = if content_type.starts_with("image/") { "\r\n" } else { "Cache-Control: no-cache\r\n\r\n" };
    [head.as_bytes(), keep.as_bytes(), body].concat()
}

/// How the phone is asked and who may be asked, see [`https::open`].
pub(crate) struct Way<'a> {
    pub first: SocketAddrV4,
    pub allowed: fn(Ipv4Addr) -> bool,
    pub cancel: &'a Cancel,
}

impl Session {
    /// Answer in pieces: a download can be longer than what fits here.
    pub(crate) fn fetch(&self, mut request: Request, way: &Way, answer: &SyncSender<Vec<u8>>) {
        if let Err(problem) = self.answer(&mut request, way, answer) {
            let page = format!("<html><head><title>Nemu</title></head><body><h2>Nemu</h2><p>{problem}</p></body></html>");
            let _ = answer.send(response("text/html; charset=utf-8", page.as_bytes()));
        }
    }

    fn answer(&self, request: &mut Request, way: &Way, answer: &SyncSender<Vec<u8>>) -> Result<(), &'static str> {
        const FAILED: &str = "Nemu could not load this page.";
        let mut first = Some(way.first);
        if request.url.port() == Some(PORT) {
            if request.url.host_str() == Some("nemu") {
                let _ = answer.send(self.own(&request.url, way)?);
                return Ok(());
            }
            request.url = real(&request.url).ok_or(FAILED)?;
            first = None;
        }
        // Not the part that loads programs, which has no use for a page.
        let browser = https::is_browser(request.headers.iter().map(|(n, v)| (n.as_str(), v.as_slice())));
        if browser {
            // It would name Nemu instead of the page, and what the phone has from before can be the page as it was.
            request.headers.retain(|(n, _)| !["referer", "if-modified-since", "if-none-match"].iter().any(|own| n.eq_ignore_ascii_case(own)));
        }
        let opened = https::open(request, first, way.allowed, https::roots(), way.cancel, browser.then_some(&self.cookies)).map_err(|_| FAILED)?;
        let content_type = opened.header("content-type").to_owned();
        let kind = content_type.split(';').next().unwrap_or_default().trim();
        let page = kind.eq_ignore_ascii_case("text/html") || kind.eq_ignore_ascii_case("application/xhtml+xml");
        if !browser || !page || request.method == "HEAD" || opened.header("content-disposition").trim_start().to_ascii_lowercase().starts_with("attachment") {
            opened.pass_on(&request.method, answer);
            return Ok(());
        }
        let (code, headers, body) = opened.whole(&request.method).map_err(|_| FAILED)?;
        let first = match simple::read(&body, &content_type, &request.url) {
            Some(doc) => response("text/html; charset=utf-8", &self.keep(&doc, &request.url)),
            None => https::answer(&request.method, code, headers, body),
        };
        let _ = answer.send(first);
        Ok(())
    }

    /// Returns the first part.
    fn keep(&self, doc: &simple::Document, url: &Url) -> Vec<u8> {
        let id = format!("{:016x}", getrandom::u64().unwrap_or_default());
        let write = |anchors: &HashMap<String, usize>| {
            let mut pictures = vec![];
            let written = simple::write(doc, &format!("{OWN}/part/{id}"), &mut |to, kind| {
                if kind == Kind::Picture {
                    pictures.push(to.clone());
                    return Some(format!("{OWN}/picture/{id}/{}", pictures.len() - 1));
                }
                if let Some(place) = to.fragment().filter(|_| to[..url::Position::AfterQuery] == url[..url::Position::AfterQuery]) {
                    // as long for every part, so that nothing moves the second time
                    return Some(format!("{OWN}/part/{id}/{:02}#{place}", anchors.get(&simple::plain(place)).unwrap_or(&0)));
                }
                alias(to)
            });
            (written, pictures)
        };
        // In which part a place is, is known only at the end.
        let anchors = write(&HashMap::new()).0.anchors;
        let (Written { parts, .. }, pictures) = write(&anchors);
        let first = parts[0].clone();
        let mut pages = self.pages.lock().unwrap();
        if pages.len() == PAGES { pages.pop_front(); }
        pages.push_back(Page { id, parts, pictures });
        first
    }

    fn own(&self, url: &Url, way: &Way) -> Result<Vec<u8>, &'static str> {
        const GONE: &str = "Nemu does not have this page any more. Please open it again.";
        let mut path = url.path().split('/').skip(1);
        let (kind, id, number) = (path.next(), path.next().ok_or(GONE)?, path.next().and_then(|n| n.parse::<usize>().ok()));
        let picture = {
            let pages = self.pages.lock().unwrap();
            let page = pages.iter().find(|p| p.id == id).ok_or(GONE)?;
            match kind {
                Some("part") => return Ok(response("text/html; charset=utf-8", number.and_then(|n| page.parts.get(n)).ok_or(GONE)?)),
                Some("picture") => number.and_then(|n| page.pictures.get(n)).ok_or(GONE)?.clone(),
                _ => return Err(GONE),
            }
        };
        let mut request = Request { method: "GET".into(), url: picture, headers: vec![], body: vec![] };
        let opened = https::open(&mut request, None, way.allowed, https::roots(), way.cancel, Some(&self.cookies));
        let small = opened.and_then(|o| o.whole("GET")).ok().and_then(|(_, _, body)| simple::picture(&body).ok());
        Ok(response("image/jpeg", &small.ok_or("Nemu could not load this picture.")?))
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc::sync_channel;
    use std::time::Duration;

    use super::*;

    /// What the browser of the 2700 accepts \[H\].
    const KINDS: &str = "application/vnd.wap.wmlscriptc, text/vnd.wap.wml, application/vnd.wap.xhtml+xml, application/xhtml+xml, text/html, multipart/mixed, */*";

    /// A site at 127.0.0.1 that gives these answers, and what it was asked.
    fn site(answers: Vec<Vec<u8>>) -> (SocketAddrV4, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let std::net::SocketAddr::V4(at) = listener.local_addr().unwrap() else { unreachable!() };
        let asked = move || answers.into_iter().map(|answer| {
            let mut stream = listener.accept().unwrap().0;
            stream.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
            let (mut request, mut byte) = (vec![], [0]);
            while !request.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() > 0 { request.push(byte[0]); }
            let _ = stream.write_all(&answer);
            String::from_utf8(request).unwrap()
        }).collect();
        (at, std::thread::spawn(asked))
    }

    fn ask(session: &Session, url: &str, accept: &str, allowed: fn(Ipv4Addr) -> bool) -> Vec<u8> {
        let (sender, receiver) = sync_channel(1000);
        let url = Url::parse(url).unwrap();
        let first = SocketAddrV4::new(Ipv4Addr::LOCALHOST, url.port().unwrap());
        let headers = vec![("Accept".into(), accept.into()), ("User-Agent".into(), b"Nokia2700c-2/2.0 (09.98) Profile/MIDP-2.1 Configuration/CLDC-1.1".to_vec()), ("Cookie".into(), b"own=1".to_vec())];
        session.fetch(Request { method: "GET".into(), url, headers, body: vec![] }, &Way { first, allowed, cancel: &Cancel::default() }, &sender);
        drop(sender);
        receiver.iter().flatten().collect()
    }

    fn ok(headers: &str, body: &[u8]) -> Vec<u8> {
        [format!("HTTP/1.1 200 OK\r\n{headers}Content-Length: {}\r\n\r\n", body.len()).as_bytes(), body].concat()
    }

    fn body(answer: &[u8]) -> &[u8] {
        &answer[answer.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4..]
    }

    #[test]
    fn parts_and_places_are_there_without_the_site() {
        let html = format!("<p>{}</p><p id=end>End</p><a href='#end'>To the end</a><a href='https://example.com/a?b=1'>Other</a>", "word ".repeat(3000));
        let (at, site) = site(vec![ok("Content-Type: text/html\r\n", html.as_bytes())]);
        let session = Session::default();
        let first = ask(&session, &format!("http://{at}/page"), KINDS, |_| true);
        site.join().unwrap();
        assert!(String::from_utf8_lossy(&first).contains("Part 1 of 2 | <a href=\"http://nemu:81/part/"));
        let id = session.pages.lock().unwrap()[0].id.clone();
        let second = String::from_utf8(ask(&session, &format!("{OWN}/part/{id}/1"), "", |_| false)).unwrap();
        assert!(second.contains(&format!("{OWN}/part/{id}/01#end")) && second.contains("<a name=\"end\">") && second.contains("http://example.com.443.pages.nemu:81/a?b=1"), "{second}");
        for other in ["part/0/0", "part/", "", &format!("part/{id}/9"), &format!("picture/{id}/0")] {
            assert!(String::from_utf8_lossy(&ask(&session, &format!("{OWN}/{other}"), "", |_| false)).contains("any more"));
        }
        for _ in 0..PAGES { session.keep(&simple::read(b"<p>x", "", &Url::parse("http://x/").unwrap()).unwrap(), &Url::parse("http://x/").unwrap()); }
        assert_eq!(session.pages.lock().unwrap().len(), PAGES);
    }

    #[test]
    fn only_pages_for_the_browser_change() {
        let page = b"<h1>x</h1><script>y</script>";
        let old = b"<!DOCTYPE html PUBLIC '-//WAPFORUM//DTD XHTML Mobile 1.0//EN' 'x'><p>x</p>";
        for (accept, headers, content) in [
            (KINDS, "Content-Type: application/java-archive\r\n", &vec![0xFF; 5 << 20][..]),
            (KINDS, "Content-Type: application/vnd.wap.xhtml+xml\r\n", page),
            (KINDS, "Content-Type: text/html\r\nContent-Disposition: attachment\r\n", page),
            (KINDS, "Content-Type: text/html\r\n", old),
            ("*/*", "Content-Type: text/html\r\nSet-Cookie: game=1\r\n", page),
            ("text/html, */*", "Content-Type: text/html\r\nSet-Cookie: game=1\r\n", page),
        ] {
            let (at, site) = site(vec![ok(headers, content)]);
            let answer = ask(&Session::default(), &format!("http://{at}/"), accept, |_| true);
            assert!(body(&answer) == content, "{headers}");
            // a game has cookies of its own
            let asked = site.join().unwrap().remove(0);
            assert_eq!((asked.contains("own=1"), String::from_utf8_lossy(&answer[..200.min(answer.len())]).contains("game=1")), (accept != KINDS, accept != KINDS));
        }
    }

    #[test]
    fn a_picture_cannot_come_from_a_home_network() {
        let forbidden = TcpListener::bind("127.0.0.10:0").unwrap();
        forbidden.set_nonblocking(true).unwrap();
        let inside = format!("http://{}/", forbidden.local_addr().unwrap());
        let (at, site) = site(vec![format!("HTTP/1.1 302 Found\r\nLocation: {inside}\r\nContent-Length: 0\r\n\r\n").into()]);
        let session = Session::default();
        let url = Url::parse("http://example.org/").unwrap();
        session.keep(&simple::read(format!("<img src='http://{at}/'><img src='{inside}'>").as_bytes(), "", &url).unwrap(), &url);
        let id = session.pages.lock().unwrap()[0].id.clone();
        for n in 0..2 {
            let answer = ask(&session, &format!("{OWN}/picture/{id}/{n}"), "", |ip| ip == Ipv4Addr::LOCALHOST);
            assert!(String::from_utf8_lossy(&answer).contains("could not load this picture"));
        }
        site.join().unwrap();
        assert!(forbidden.accept().is_err());
    }

    #[test]
    fn addresses_come_back_as_they_were() {
        for url in ["https://example.com/a/b?q=1&r=%20", "https://example.com:8443/", "https://1.2.3.4/x"] {
            let there = Url::parse(&alias(&Url::parse(url).unwrap()).unwrap()).unwrap();
            assert!(there.scheme() == "http" && there.port() == Some(PORT));
            assert_eq!(real(&there).unwrap().as_str(), url);
        }
        assert_eq!(alias(&Url::parse("https://[::1]/").unwrap()), None);
        assert!(real(&Url::parse("http://x.pages.nemu:81/").unwrap()).is_none());
    }

    #[test]
    fn cookies_go_only_to_who_set_them() {
        let mut cookies = Cookies::default();
        let mut set = |url: &str, line: &str| cookies.take(&Url::parse(url).unwrap(), &mut vec![("Set-Cookie".into(), line.into())]);
        set("https://example.com/", "secret=a; Secure; Path=/");
        set("https://example.com/", "all=b; Domain=example.com");
        set("https://example.com/", "old=c");
        set("https://example.com/", "old=; Expires=Thu, 01-Jan-1970 00:00:00 GMT");
        set("https://example.com/", "gone=d; Max-Age=0");
        set("http://example.com/", "secret=changed");
        set("https://com/", "x=y; Domain=com");
        let given = |url: &str| {
            let mut request = Request { method: "GET".into(), url: Url::parse(url).unwrap(), headers: vec![("Cookie".into(), b"own=1".to_vec())], body: vec![] };
            cookies.give(&mut request);
            request.headers.pop().map(|(_, v)| String::from_utf8(v).unwrap())
        };
        assert_eq!(given("https://example.com/x").as_deref(), Some("secret=a; all=b"));
        assert_eq!(given("http://example.com/").as_deref(), Some("all=b"));
        assert_eq!(given("https://sub.example.com/"), None);
        assert_eq!(given("https://other.com/"), None);
    }
}
