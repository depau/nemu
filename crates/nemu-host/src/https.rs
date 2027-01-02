//! HTTP requests for the optional HTTPS redirect proxy. Nothing from a request is logged.
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use url::Url;

use crate::internet::SILENCE;
use crate::web::Cookies;

const HEADER: usize = 16 * 1024;
const BODY: usize = 4 * 1024 * 1024;
/// A request with both.
pub(crate) const LONGEST: usize = HEADER + BODY;
const TIME: Duration = Duration::from_secs(20);
const REDIRECTS: usize = 8;
const USER_AGENT: &str = concat!("Nemu/", env!("CARGO_PKG_VERSION"), " (+https://github.com/depau/nemu)");

#[derive(Default)]
pub(crate) struct Cancel {
    stopped: AtomicBool,
    socket: Mutex<Option<TcpStream>>,
}

impl Cancel {
    pub(crate) fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        if let Some(socket) = self.socket.lock().unwrap().take() {
            let _ = socket.shutdown(std::net::Shutdown::Both);
        }
    }

    pub(crate) fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    /// Wait, but not after [`Cancel::stop`].
    pub(crate) fn sleep(&self, time: Duration) {
        let end = Instant::now() + time;
        while !self.stopped() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn track(&self, stream: &TcpStream) -> io::Result<()> {
        let mut socket = self.socket.lock().unwrap();
        if self.stopped.load(Ordering::SeqCst) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
        }
        *socket = Some(stream.try_clone()?);
        Ok(())
    }
}

fn bad() -> io::Error { io::Error::new(io::ErrorKind::InvalidData, "invalid HTTP") }

/// The end of a chunked body, and its decoded contents. None means it is incomplete.
fn chunks(data: &[u8]) -> io::Result<Option<(usize, Vec<u8>)>> {
    let (mut at, mut out) = (0, Vec::new());
    loop {
        let Some(end) = data[at..].windows(2).position(|w| w == b"\r\n").map(|n| n + at) else {
            if data.len() - at > HEADER { return Err(bad()); }
            return Ok(None);
        };
        let number = std::str::from_utf8(&data[at..end]).map_err(|_| bad())?.split(';').next().ok_or_else(bad)?;
        let size = usize::from_str_radix(number.trim(), 16).map_err(|_| bad())?;
        at = end + 2;
        if size == 0 {
            if data.get(at..at + 2) == Some(b"\r\n") { return Ok(Some((at + 2, out))); }
            let Some(end) = data[at..].windows(4).position(|w| w == b"\r\n\r\n") else {
                if data.len() - at > HEADER { return Err(bad()); }
                return Ok(None);
            };
            return Ok(Some((at + end + 4, out)));
        }
        if size > BODY - out.len() { return Err(bad()); }
        let end = at.checked_add(size).ok_or_else(bad)?;
        let Some(part) = data.get(at..end) else { return Ok(None) };
        let Some(tail) = data.get(end..end + 2) else { return Ok(None) };
        if tail != b"\r\n" { return Err(bad()); }
        out.extend_from_slice(part);
        at = end + 2;
    }
}

pub(crate) type Headers = Vec<(String, Vec<u8>)>;

pub(crate) struct Request {
    pub method: String,
    pub url: Url,
    pub headers: Headers,
    pub body: Vec<u8>,
}

/// Parse one complete request. Do not retain bytes after its end.
pub(crate) fn request(data: &[u8]) -> io::Result<Option<Request>> {
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut parsed = httparse::Request::new(&mut headers);
    let end = match parsed.parse(data).map_err(|_| bad())? {
        httparse::Status::Partial if data.len() <= HEADER => return Ok(None),
        httparse::Status::Partial => return Err(bad()),
        httparse::Status::Complete(n) if n <= HEADER => n,
        _ => return Err(bad()),
    };
    let method = parsed.method.ok_or_else(bad)?.to_owned();
    let path = parsed.path.ok_or_else(bad)?;
    let hosts: Vec<_> = parsed.headers.iter().filter(|h| h.name.eq_ignore_ascii_case("host")).collect();
    if hosts.len() != 1 { return Err(bad()); }
    let host = std::str::from_utf8(hosts[0].value).map_err(|_| bad())?;
    let base = Url::parse(&format!("http://{host}/")).map_err(|_| bad())?;
    let url = base.join(path).map_err(|_| bad())?;
    if url.scheme() != "http" || url.host_str() != base.host_str() || url.port_or_known_default() != base.port_or_known_default() || !url.username().is_empty() || url.password().is_some() { return Err(bad()); }
    let lengths: Vec<_> = parsed.headers.iter().filter(|h| h.name.eq_ignore_ascii_case("content-length")).collect();
    let transfers: Vec<_> = parsed.headers.iter().filter(|h| h.name.eq_ignore_ascii_case("transfer-encoding")).collect();
    if lengths.len() > 1 || transfers.len() > 1 || !lengths.is_empty() && !transfers.is_empty() { return Err(bad()); }
    let body = if let Some(h) = transfers.first() {
        if !h.value.eq_ignore_ascii_case(b"chunked") { return Err(bad()); }
        match chunks(&data[end..])? { Some((_, body)) => body, None => return Ok(None) }
    } else {
        let n = match lengths.first() {
            Some(h) => std::str::from_utf8(h.value).map_err(|_| bad())?.trim().parse::<usize>().map_err(|_| bad())?,
            None => 0,
        };
        if n > BODY { return Err(bad()); }
        let Some(body) = data.get(end..end + n) else { return Ok(None) };
        body.to_vec()
    };
    let headers = parsed.headers.iter().filter(|h| !["host", "connection", "proxy-connection", "content-length", "transfer-encoding", "accept-encoding"].iter().any(|n| h.name.eq_ignore_ascii_case(n)))
        .map(|h| (h.name.to_owned(), h.value.to_vec())).collect();
    Ok(Some(Request { method, url, headers, body }))
}

/// Whether the phone's browser begins to ask for something here, if that can be said already. All that is not surely so
/// is for somebody else, and not for Nemu to read.
pub(crate) fn from_browser(data: &[u8]) -> Option<bool> {
    if data.is_empty() { return None; }
    if !["GET ", "POST ", "HEAD "].iter().any(|m| data.iter().zip(m.as_bytes()).all(|(a, b)| a == b)) { return Some(false); }
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut parsed = httparse::Request::new(&mut headers);
    match parsed.parse(data) {
        Ok(httparse::Status::Partial) => None,
        Ok(_) => Some(is_browser(parsed.headers.iter().map(|h| (h.name, h.value))) && request(data).is_ok()),
        Err(_) => Some(false),
    }
}

/// The firmware gives the requests of Java programs the `User-Agent` of its browser, so that does not tell them apart
/// \[H\]. Only the browser names all kinds of pages that it knows.
pub(crate) fn is_browser<'a>(headers: impl Iterator<Item = (&'a str, &'a [u8])>) -> bool {
    let (mut phone, mut pages) = (false, false);
    for (name, value) in headers {
        let has = |what: &[u8]| value.windows(what.len()).any(|w| w.eq_ignore_ascii_case(what));
        if name.eq_ignore_ascii_case("user-agent") { phone = value.starts_with(b"Nokia") && has(b"Profile/MIDP"); }
        if name.eq_ignore_ascii_case("accept") { pages = has(b"text/html") && has(b"application/vnd.wap.xhtml+xml") && has(b"text/vnd.wap.wml"); }
    }
    phone && pages
}

trait Stream: Read + Write {}
impl<T: Read + Write> Stream for T {}

/// What went wrong before the phone's secure page could be answered.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum SecureError {
    /// The site's certificate is not to be trusted, and why.
    Certificate(CertificateFault),
    /// The site did not answer in time.
    Timeout,
    /// The site could not be reached, or the TLS exchange failed for another reason.
    Unreachable,
}

/// The certificate problems the phone gets their own sentence for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum CertificateFault {
    Expired,
    ForAnotherSite,
    UnknownIssuer,
    NotValid,
}

impl CertificateFault {
    fn from_rustls(error: &rustls::CertificateError) -> Self {
        match error {
            rustls::CertificateError::Expired | rustls::CertificateError::ExpiredContext { .. } => Self::Expired,
            rustls::CertificateError::NotValidForName | rustls::CertificateError::NotValidForNameContext { .. } => Self::ForAnotherSite,
            rustls::CertificateError::UnknownIssuer => Self::UnknownIssuer,
            _ => Self::NotValid,
        }
    }
}

/// Connect to `first` as `https://name/` and check the site's certificate before anything is sent.
pub(crate) fn connect_secure(name: &str, first: SocketAddrV4, allowed: fn(Ipv4Addr) -> bool, roots: Arc<ClientConfig>, cancel: &Cancel) -> Result<StreamOwned<ClientConnection, TcpStream>, SecureError> {
    let url = Url::parse(&format!("https://{name}/")).map_err(|_| SecureError::Unreachable)?;
    let host = url.host_str().ok_or(SecureError::Unreachable)?;
    if !allowed(*first.ip()) || cancel.stopped() { return Err(SecureError::Unreachable); }
    let address = SocketAddr::V4(first);
    let mut stream = TcpStream::connect_timeout(&address, TIME).map_err(io_failure)?;
    if !crate::internet::source_address(*first.ip()).is_some_and(|source| stream.local_addr().is_ok_and(|local| local.ip() == IpAddr::V4(source))) {
        return Err(SecureError::Unreachable);
    }
    cancel.track(&stream).map_err(|_| SecureError::Unreachable)?;
    stream.set_read_timeout(Some(TIME)).map_err(io_failure)?;
    stream.set_write_timeout(Some(TIME)).map_err(io_failure)?;
    let server = rustls::pki_types::ServerName::try_from(host.to_owned()).map_err(|_| SecureError::Unreachable)?;
    let mut tls = ClientConnection::new(roots, server).map_err(|_| SecureError::Unreachable)?;
    match tls.complete_io(&mut stream) {
        Ok(_) => Ok(StreamOwned::new(tls, stream)),
        Err(error) => Err(tls_failure(&error)),
    }
}

fn io_failure(error: io::Error) -> SecureError {
    if error.kind() == io::ErrorKind::TimedOut { SecureError::Timeout } else { SecureError::Unreachable }
}

fn tls_failure(error: &io::Error) -> SecureError {
    if let Some(rustls) = error.get_ref().and_then(|inner| inner.downcast_ref::<rustls::Error>()) {
        return match rustls {
            rustls::Error::InvalidCertificate(certificate) => SecureError::Certificate(CertificateFault::from_rustls(certificate)),
            _ => SecureError::Unreachable,
        };
    }
    io_failure(io::Error::new(error.kind(), "tls"))
}

fn connect(url: &Url, first: Option<SocketAddrV4>, allowed: fn(Ipv4Addr) -> bool, roots: Arc<ClientConfig>, cancel: &Cancel) -> io::Result<Box<dyn Stream>> {
    let port = url.port_or_known_default().ok_or_else(bad)?;
    let host = url.host_str().ok_or_else(bad)?;
    let addresses: Vec<SocketAddr> = if let Some(first) = first { vec![first.into()] } else {
        (host, port).to_socket_addrs()?.filter(|a| matches!(a.ip(), IpAddr::V4(ip) if allowed(ip))).take(8).collect()
    };
    let mut connected = None;
    for address in addresses {
        if cancel.stopped.load(Ordering::SeqCst) { return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled")); }
        if let IpAddr::V4(ip) = address.ip() {
            if !allowed(ip) { continue; }
            if let Ok(stream) = TcpStream::connect_timeout(&address, TIME) {
                if allowed(ip) && crate::internet::source_address(ip).is_some_and(|source| stream.local_addr().is_ok_and(|local| local.ip() == IpAddr::V4(source))) {
                    connected = Some(stream);
                    break;
                }
            }
        }
    }
    let stream = connected.ok_or_else(|| io::Error::new(io::ErrorKind::ConnectionRefused, "no permitted address"))?;
    cancel.track(&stream)?;
    stream.set_read_timeout(Some(TIME))?;
    stream.set_write_timeout(Some(TIME))?;
    if url.scheme() == "https" {
        let name = rustls::pki_types::ServerName::try_from(host.to_owned()).map_err(|_| bad())?;
        let tls = ClientConnection::new(roots, name).map_err(|_| bad())?;
        Ok(Box::new(StreamOwned::new(tls, stream)))
    } else if url.scheme() == "http" { Ok(Box::new(stream)) } else { Err(bad()) }
}

// ring needs no C compiler for each target, as aws-lc does. It lacks only key exchanges against quantum computers.
#[allow(deprecated)]
pub(crate) fn roots() -> Arc<ClientConfig> {
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    Arc::new(ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions().expect("TLS versions").with_root_certificates(roots).with_no_client_auth())
}

/// An answer whose body is still to come.
pub(crate) struct Opened {
    code: u16,
    headers: Headers,
    /// The beginning of the body.
    data: Vec<u8>,
    stream: Box<dyn Stream>,
}

fn read_head(mut stream: Box<dyn Stream>) -> io::Result<Opened> {
    let start = Instant::now();
    let mut data = Vec::new();
    let mut buffer = [0; 8192];
    let mut interim = 0;
    let (code, headers, end) = loop {
        let mut headers = [httparse::EMPTY_HEADER; 64];
        let mut response = httparse::Response::new(&mut headers);
        match response.parse(&data).map_err(|_| bad())? {
            httparse::Status::Complete(end) if end <= HEADER => {
                let code = response.code.ok_or_else(bad)?;
                if (100..200).contains(&code) {
                    interim += 1;
                    if code == 101 || interim > 8 { return Err(bad()); }
                    data.drain(..end);
                    continue;
                }
                let headers = response.headers.iter().map(|h| (h.name.to_owned(), h.value.to_vec())).collect::<Vec<_>>();
                break (code, headers, end);
            }
            httparse::Status::Complete(_) => return Err(bad()),
            httparse::Status::Partial if data.len() >= HEADER => return Err(bad()),
            _ => {}
        }
        if start.elapsed() >= TIME { return Err(bad()); }
        let n = stream.read(&mut buffer)?;
        if n == 0 { return Err(bad()); }
        data.extend_from_slice(&buffer[..n]);
    };
    Ok(Opened { code, headers, data: data.split_off(end), stream })
}

impl Opened {
    /// Empty if there is none.
    pub(crate) fn header(&self, name: &str) -> &str {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).and_then(|(_, v)| std::str::from_utf8(v).ok()).unwrap_or_default()
    }

    /// The body as it comes, however long it is, while `to` takes it.
    pub(crate) fn pass_on(mut self, method: &str, to: &SyncSender<Vec<u8>>) {
        let empty = method == "HEAD" || self.code == 204 || self.code == 304;
        let length = if empty { 0 } else { self.header("content-length").trim().parse().unwrap_or(u64::MAX) };
        let mut left = length.saturating_sub(self.data.len() as u64);
        let mut piece = [head(self.code, self.headers, None), self.data].concat();
        let mut buffer = [0; 16 * 1024];
        while to.send(piece).is_ok() && left > 0 {
            let heard = Instant::now();
            let n = loop {
                match self.stream.read(&mut buffer) {
                    Ok(n) => break n,
                    // The site may think for a while.
                    Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) && heard.elapsed() < SILENCE => {}
                    Err(_) => return,
                }
            };
            if n == 0 { return; }
            piece = buffer[..n].to_vec();
            left = left.saturating_sub(n as u64);
        }
    }

    pub(crate) fn whole(self, method: &str) -> io::Result<(u16, Headers, Vec<u8>)> {
        let Opened { code, headers, mut data, mut stream } = self;
        let start = Instant::now();
        let mut buffer = [0; 8192];
        let length: Vec<_> = headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case("content-length")).collect();
        let transfer: Vec<_> = headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case("transfer-encoding")).collect();
        if length.len() > 1 || transfer.len() > 1 || !length.is_empty() && !transfer.is_empty() { return Err(bad()); }
        let chunked = transfer.first().is_some_and(|(_, v)| v.eq_ignore_ascii_case(b"chunked"));
        if !transfer.is_empty() && !chunked { return Err(bad()); }
        let wanted = match length.first() {
            Some((_, v)) => Some(std::str::from_utf8(v).map_err(|_| bad())?.trim().parse::<usize>().map_err(|_| bad())?),
            None => None,
        };
        if wanted.is_some_and(|n| n > BODY) { return Err(bad()); }
        if headers.iter().any(|(n, v)| n.eq_ignore_ascii_case("content-encoding") && !v.eq_ignore_ascii_case(b"identity")) { return Err(bad()); }
        if method == "HEAD" || code == 204 || code == 304 { return Ok((code, headers, vec![])); }
        loop {
            if chunked {
                if let Some((_, body)) = chunks(&data)? { return Ok((code, headers, body)); }
            } else if let Some(wanted) = wanted {
                if data.len() >= wanted { data.truncate(wanted); return Ok((code, headers, data)); }
            }
            if data.len() > BODY + HEADER || start.elapsed() >= TIME { return Err(bad()); }
            let n = stream.read(&mut buffer)?;
            if n == 0 {
                return if wanted.is_none() && !chunked && data.len() <= BODY { Ok((code, headers, data)) } else { Err(bad()) };
            }
            data.extend_from_slice(&buffer[..n]);
        }
    }
}

fn send(request: &Request, stream: &mut dyn Stream) -> io::Result<()> {
    let host = request.url.host_str().ok_or_else(bad)?;
    let host = match request.url.port() { Some(port) => format!("{host}:{port}"), None => host.to_owned() };
    let mut path = request.url.path().to_owned();
    if let Some(query) = request.url.query() { path.push('?'); path.push_str(query); }
    write!(stream, "{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nAccept-Encoding: identity\r\nContent-Length: {}\r\n", request.method, path, host, request.body.len())?;
    if !request.headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("user-agent")) {
        write!(stream, "User-Agent: {USER_AGENT}\r\n")?;
    }
    for (name, value) in &request.headers {
        write!(stream, "{name}: ")?;
        stream.write_all(value)?;
        stream.write_all(b"\r\n")?;
    }
    stream.write_all(b"\r\n")?;
    stream.write_all(&request.body)?;
    stream.flush()
}

/// The body of an answer that does not end, such as that of a radio station.
pub(crate) fn stream(mut url: Url, allowed: fn(Ipv4Addr) -> bool, cancel: &Cancel) -> io::Result<impl Read> {
    let roots = roots();
    for _ in 0..REDIRECTS {
        let mut stream = connect(&url, None, allowed, roots.clone(), cancel)?;
        let path = &url[url::Position::BeforePath..url::Position::AfterQuery];
        let host = &url[url::Position::BeforeHost..url::Position::AfterPort];
        // 1.0: not in chunks
        stream.write_all(format!("GET {path} HTTP/1.0\r\nHost: {host}\r\nUser-Agent: {USER_AGENT}\r\nAccept: */*\r\nConnection: close\r\n\r\n").as_bytes())?;
        stream.flush()?;
        let mut stream = io::BufReader::new(stream);
        let mut data = Vec::new();
        while !data.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            stream.read_exact(&mut byte)?;
            data.push(byte[0]);
            if data.len() > HEADER {
                return Err(bad());
            }
        }
        let mut headers = [httparse::EMPTY_HEADER; 64];
        let mut response = httparse::Response::new(&mut headers);
        if !response.parse(&data).map_err(|_| bad())?.is_complete() {
            return Err(bad());
        }
        match response.code {
            Some(200) => return Ok(stream),
            Some(301 | 302 | 303 | 307 | 308) => {
                let to = response.headers.iter().find(|h| h.name.eq_ignore_ascii_case("location")).ok_or_else(bad)?;
                url = url.join(std::str::from_utf8(to.value).map_err(|_| bad())?).map_err(|_| bad())?;
            }
            _ => return Err(bad()),
        }
    }
    Err(bad())
}

/// Answer in pieces, as it comes.
pub(crate) fn fetch(mut request: Request, first: SocketAddrV4, allowed: fn(Ipv4Addr) -> bool, cancel: &Cancel, answer: &SyncSender<Vec<u8>>) {
    match open(&mut request, Some(first), allowed, roots(), cancel, None) {
        Ok(opened) => opened.pass_on(&request.method, answer),
        Err(_) => { let _ = answer.send(b"HTTP/1.0 502 Bad Gateway\r\nContent-Type: text/plain; charset=utf-8\r\nConnection: close\r\n\r\nNemu could not load this page.\n".to_vec()); }
    }
}

/// Send `request` to `first`, or to where its address is, and follow redirects. `cookies`: the phone does not keep its own.
pub(crate) fn open(request: &mut Request, mut first: Option<SocketAddrV4>, allowed: fn(Ipv4Addr) -> bool, roots: Arc<ClientConfig>, cancel: &Cancel, cookies: Option<&Mutex<Cookies>>) -> io::Result<Opened> {
    for _ in 0..=REDIRECTS {
        if let Some(cookies) = cookies { cookies.lock().unwrap().give(request); }
        let mut stream = connect(&request.url, first.take(), allowed, roots.clone(), cancel)?;
        send(request, &mut *stream)?;
        let mut opened = read_head(stream)?;
        if let Some(cookies) = cookies { cookies.lock().unwrap().take(&request.url, &mut opened.headers); }
        if matches!(opened.code, 301 | 302 | 303 | 307 | 308) {
            let location = opened.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case("location")).ok_or_else(bad)?;
            let next = request.url.join(std::str::from_utf8(&location.1).map_err(|_| bad())?).map_err(|_| bad())?;
            if !["http", "https"].contains(&next.scheme()) || !next.username().is_empty() || next.password().is_some() || request.url.scheme() == "https" && next.scheme() == "http" { return Err(bad()); }
            if request.url.origin() != next.origin() { request.headers.retain(|(n, _)| !n.eq_ignore_ascii_case("authorization") && !n.eq_ignore_ascii_case("cookie")); }
            if opened.code == 303 || matches!(opened.code, 301 | 302) && request.method == "POST" {
                request.method = "GET".into();
                request.body.clear();
                request.headers.retain(|(n, _)| !n.eq_ignore_ascii_case("content-type") && !n.eq_ignore_ascii_case("content-encoding"));
            }
            request.url = next;
            continue;
        }
        return Ok(opened);
    }
    Err(bad())
}

/// `length`: of a body that is here as a whole, and so not in chunks any more.
fn head(code: u16, headers: Headers, length: Option<usize>) -> Vec<u8> {
    let mut out = match length {
        Some(length) => format!("HTTP/1.0 {code} Response\r\nContent-Length: {length}\r\nConnection: close\r\n"),
        None => format!("HTTP/1.1 {code} Response\r\nConnection: close\r\n"),
    }.into_bytes();
    for (name, value) in headers {
        if ["connection", "strict-transport-security"].iter().any(|n| name.eq_ignore_ascii_case(n)) { continue; }
        if length.is_some() && ["transfer-encoding", "content-length"].iter().any(|n| name.eq_ignore_ascii_case(n)) { continue; }
        if name.eq_ignore_ascii_case("set-cookie") && value.split(|b| *b == b';').skip(1).any(|p| p.trim_ascii().eq_ignore_ascii_case(b"secure")) { continue; }
        out.extend_from_slice(name.as_bytes()); out.extend_from_slice(b": "); out.extend_from_slice(&value); out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b"\r\n");
    out
}

pub(crate) fn answer(method: &str, code: u16, headers: Headers, body: Vec<u8>) -> Vec<u8> {
    let length = if method == "HEAD" {
        headers.iter().find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, value)| std::str::from_utf8(value).ok()).and_then(|s| s.trim().parse::<usize>().ok()).unwrap_or(0)
    } else { body.len() };
    [head(code, headers, Some(length)), body].concat()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::mpsc::sync_channel;
    use std::thread;
    use rustls::{ServerConfig, ServerConnection};
    use rustls::pki_types::PrivatePkcs8KeyDer;

    /// A socket that waits at most a little longer than the client's own timeouts.
    fn bounded(socket: &TcpStream) {
        // Windows and macOS give it the mode of the listener.
        socket.set_nonblocking(false).unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        socket.set_write_timeout(Some(Duration::from_secs(30))).unwrap();
    }

    fn accept(listener: TcpListener) -> Option<TcpStream> {
        listener.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(90);
        while Instant::now() < deadline {
            match listener.accept() {
                Ok((socket, _)) => { bounded(&socket); return Some(socket); }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(5)),
                Err(_) => return None,
            }
        }
        None
    }

    #[allow(deprecated)]
    fn pair(response: Vec<u8>) -> (u16, Arc<ClientConfig>, thread::JoinHandle<()>) {
        pair_for("localhost", response)
    }

    fn pair_for(name: &str, response: Vec<u8>) -> (u16, Arc<ClientConfig>, thread::JoinHandle<()>) {
        let rcgen::CertifiedKey { cert, signing_key } = rcgen::generate_simple_self_signed(vec![name.into()]).unwrap();
        let mut roots = RootCertStore::empty();
        roots.add(cert.der().clone()).unwrap();
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let client = Arc::new(ClientConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions().unwrap().with_root_certificates(roots).with_no_client_auth());
        let key = PrivatePkcs8KeyDer::from(signing_key.serialize_der());
        let server = Arc::new(ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_single_cert(vec![cert.der().clone()], key.into()).unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            if let Some(socket) = accept(listener) {
                let mut stream = StreamOwned::new(ServerConnection::new(server).unwrap(), socket);
                let mut data = [0; 4096];
                if stream.read(&mut data).is_ok() {
                    let _ = stream.write_all(&response);
                    // wait for the other end, so closing cannot destroy the answer
                    while stream.read(&mut data).is_ok_and(|n| n > 0) {}
                }
            }
        });
        (port, client, handle)
    }

    /// A server with a certificate signed by a CA of its own, so that a name that does not match
    /// is refused for that reason and not because the leaf is no CA.
    fn signed_pair(name: &str, response: Vec<u8>) -> (u16, Arc<ClientConfig>, thread::JoinHandle<()>) {
        let mut ca_params = rcgen::CertificateParams::new(Vec::new()).unwrap();
        ca_params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let ca_key = rcgen::KeyPair::generate().unwrap();
        let ca = ca_params.self_signed(&ca_key).unwrap();
        let issuer = rcgen::Issuer::from_params(&ca_params, &ca_key);
        let server = rcgen::CertificateParams::new(vec![name.into()]).unwrap();
        let server_key = rcgen::KeyPair::generate().unwrap();
        let server = server.signed_by(&server_key, &issuer).unwrap();
        let mut roots = RootCertStore::empty();
        roots.add(ca.der().clone()).unwrap();
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let client = Arc::new(ClientConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions().unwrap().with_root_certificates(roots).with_no_client_auth());
        let key = PrivatePkcs8KeyDer::from(server_key.serialize_der());
        let config = Arc::new(ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_single_cert(vec![server.der().clone()], key.into()).unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            if let Some(socket) = accept(listener) {
                let mut stream = StreamOwned::new(ServerConnection::new(config).unwrap(), socket);
                let mut data = [0; 4096];
                if stream.read(&mut data).is_ok() {
                    let _ = stream.write_all(&response);
                    while stream.read(&mut data).is_ok_and(|n| n > 0) {}
                }
            }
        });
        (port, client, handle)
    }

    #[test]
    fn a_verified_site_is_connected_before_anything_is_sent() {
        let (port, roots, server) = pair(b"HTTP/1.0 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec());
        let first = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
        let cancel = Cancel::default();
        let mut stream = connect_secure("localhost", first, |_| true, roots, &cancel).unwrap();
        stream.write_all(b"GET / HTTP/1.0\r\nHost: localhost\r\n\r\n").unwrap();
        let expected = b"HTTP/1.0 200 OK\r\nContent-Length: 2\r\n\r\nok";
        let mut answer = vec![0; expected.len()];
        stream.read_exact(&mut answer).unwrap();
        assert_eq!(answer, expected);
        server.join().unwrap();
    }

    #[test]
    fn a_certificate_for_another_site_is_refused_in_words() {
        let (port, roots, server) = signed_pair("elsewhere", Vec::new());
        let first = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
        let cancel = Cancel::default();
        let answer = connect_secure("localhost", first, |_| true, roots, &cancel);
        assert_eq!(answer.err(), Some(SecureError::Certificate(CertificateFault::ForAnotherSite)), "the reason says what is wrong");
        server.join().unwrap();
    }

    #[test]
    fn certificate_errors_are_classified_by_their_type() {
        let certificate = |e| io::Error::new(io::ErrorKind::InvalidData, rustls::Error::InvalidCertificate(e));
        assert_eq!(tls_failure(&certificate(rustls::CertificateError::Expired)), SecureError::Certificate(CertificateFault::Expired));
        assert_eq!(tls_failure(&certificate(rustls::CertificateError::NotValidForName)), SecureError::Certificate(CertificateFault::ForAnotherSite));
        assert_eq!(tls_failure(&certificate(rustls::CertificateError::UnknownIssuer)), SecureError::Certificate(CertificateFault::UnknownIssuer));
        assert_eq!(tls_failure(&certificate(rustls::CertificateError::Revoked)), SecureError::Certificate(CertificateFault::NotValid));
        assert_eq!(tls_failure(&io::Error::new(io::ErrorKind::ConnectionReset, "gone")), SecureError::Unreachable);
        assert_eq!(tls_failure(&io::Error::new(io::ErrorKind::TimedOut, "slow")), SecureError::Timeout);
    }

    fn redirect(location: String) -> (SocketAddrV4, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = match listener.local_addr().unwrap() { SocketAddr::V4(a) => a, _ => unreachable!() };
        let handle = thread::spawn(move || {
            if let Some(mut stream) = accept(listener) {
                let mut data = [0; 4096];
                let _ = stream.read(&mut data);
                let _ = write!(stream, "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                while stream.read(&mut data).is_ok_and(|n| n > 0) {}
            }
        });
        (address, handle)
    }

    fn get() -> Request {
        request(b"GET / HTTP/1.1\r\nHost: first.test\r\n\r\n").unwrap().unwrap()
    }

    #[test]
    fn requests_identify_nemu_without_replacing_the_phone_identity() {
        for supplied in [None, Some("Nokia2700c/9.98")] {
            let mut request = get();
            if let Some(agent) = supplied {
                request.headers.push(("uSeR-aGeNt".into(), agent.as_bytes().into()));
            }
            let mut wire = io::Cursor::new(Vec::new());
            send(&request, &mut wire).unwrap();
            let text = String::from_utf8(wire.into_inner()).unwrap();
            let agents: Vec<_> = text.lines().filter_map(|line| line.split_once(':'))
                .filter(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
                .map(|(_, value)| value.trim()).collect();
            assert_eq!(agents, vec![supplied.unwrap_or(USER_AGENT)]);
        }
    }

    #[test]
    fn redirect_to_tls_checks_certificate_and_decodes_chunks() {
        let (port, roots, tls) = pair(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nTransfer-Encoding: chunked\r\nSet-Cookie: secret=x; Secure\r\n\r\n5\r\nhello\r\n0\r\n\r\n".to_vec());
        let (first, redirect) = redirect(format!("https://localhost:{port}/page"));
        let (code, headers, body) = open(&mut get(), Some(first), |_| true, roots, &Cancel::default(), None).unwrap().whole("GET").unwrap();
        let answer = answer("GET", code, headers, body);
        assert!(answer.ends_with(b"\r\n\r\nhello"));
        assert!(!answer.windows(10).any(|s| s.eq_ignore_ascii_case(b"set-cookie")));
        redirect.join().unwrap(); tls.join().unwrap();
    }

    #[test]
    fn untrusted_certificate_returns_error_page() {
        let (port, _, tls) = pair(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec());
        let (first, redirect) = redirect(format!("https://localhost:{port}/"));
        let (sender, answer) = sync_channel(1);
        fetch(get(), first, |_| true, &Cancel::default(), &sender);
        let answer = answer.recv().unwrap();
        assert!(answer.starts_with(b"HTTP/1.0 502"));
        redirect.join().unwrap(); tls.join().unwrap();
    }

    #[test]
    fn wrong_certificate_name_is_rejected() {
        let (port, roots, tls) = pair(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec());
        let (first, redirect) = redirect(format!("https://127.0.0.1:{port}/"));
        assert!(open(&mut get(), Some(first), |_| true, roots, &Cancel::default(), None).is_err());
        redirect.join().unwrap(); tls.join().unwrap();
    }

    #[test]
    fn redirect_to_forbidden_address_is_rejected() {
        let (first, redirect) = redirect("http://127.0.0.2/".into());
        let (sender, answer) = sync_channel(1);
        fetch(get(), first, |ip| ip == Ipv4Addr::LOCALHOST, &Cancel::default(), &sender);
        let answer = answer.recv().unwrap();
        assert!(answer.starts_with(b"HTTP/1.0 502"));
        redirect.join().unwrap();
    }

    #[test]
    fn endless_tls_answer_is_cut() {
        let mut response = b"HTTP/1.1 200 OK\r\n\r\n".to_vec();
        response.resize(BODY + HEADER + 8192, b'x');
        let (port, roots, tls) = pair(response);
        let (first, redirect) = redirect(format!("https://localhost:{port}/"));
        assert!(open(&mut get(), Some(first), |_| true, roots, &Cancel::default(), None).unwrap().whole("GET").is_err());
        redirect.join().unwrap(); tls.join().unwrap();
    }

    #[test]
    fn informational_response_precedes_final_response() {
        let input = io::Cursor::new(b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec());
        let (code, _, body) = read_head(Box::new(input)).unwrap().whole("GET").unwrap();
        assert_eq!((code, body.as_slice()), (200, &b"ok"[..]));
    }

    #[test]
    fn too_large_or_compressed_response_is_rejected() {
        for response in [
            &b"HTTP/1.1 200 OK\r\nContent-Length: 4194305\r\n\r\n"[..],
            &b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 0\r\n\r\n"[..],
        ] {
            let input = io::Cursor::new(response.to_vec());
            assert!(read_head(Box::new(input)).unwrap().whole("GET").is_err());
        }
    }

    #[test]
    fn switching_off_closes_the_upstream_socket() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = match listener.local_addr().unwrap() { SocketAddr::V4(a) => a, _ => unreachable!() };
        let cancel = Arc::new(Cancel::default());
        let worker_cancel = cancel.clone();
        let worker = thread::spawn(move || {
            let (sender, answer) = sync_channel(1);
            fetch(get(), address, |_| true, &worker_cancel, &sender);
            answer.recv().unwrap()
        });
        let mut socket = accept(listener).expect("the worker did not connect");
        let mut buffer = [0; 4096];
        assert!(socket.read(&mut buffer).unwrap() > 0);
        cancel.stop();
        assert_eq!(socket.read(&mut buffer).unwrap(), 0);
        assert!(worker.join().unwrap().starts_with(b"HTTP/1.0 502"));
    }

    #[test]
    fn malformed_http_is_safe_to_parse() {
        let mut seed = 7u32;
        for _ in 0..10_000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let mut data = b"POST / HTTP/1.1\r\nHost: test\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
            for _ in 0..(seed as usize % 128) {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                data.push((seed >> 24) as u8);
            }
            let _ = request(&data);
            let _ = chunks(&data);
        }
    }

    #[test]
    fn request_framing_is_bounded_and_unambiguous() {
        assert!(request(b"POST / HTTP/1.1\r\nHost: test\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n").is_err());
        let parsed = request(b"POST / HTTP/1.1\r\nHost: test\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n").unwrap().unwrap();
        assert_eq!(parsed.body, b"abc");
        assert!(request(b"POST / HTTP/1.1\r\nHost: test\r\nContent-Length: 4194305\r\n\r\n").is_err());
    }
}
