//! Bounded HTTP/1.0 and HTTP/1.1 for the in-memory page and message centre.
//! No chunked transfers, pipelining, or listening socket.

use nemu_gsm::mms::MAX_SIZE;
use smoltcp::socket::tcp::Socket;
use crate::phones::Centre;

const HEADER: usize = 4096;
const REQUEST: usize = HEADER + MAX_SIZE;

pub(super) struct Local {
    own: bool,
    request: Vec<u8>,
    reply: Option<Vec<u8>>,
    sent: usize,
}

impl Local {
    pub fn new(own: bool) -> Self { Self { own, request: vec![], reply: None, sent: 0 } }

    pub fn poll(&mut self, socket: &mut Socket<'_>, on: bool, centre: &mut Option<Centre>) -> bool {
        if self.reply.is_none() {
            while socket.can_recv() && self.request.len() < REQUEST {
                let left = REQUEST - self.request.len();
                let _ = socket.recv(|data| {
                    let n = left.min(data.len());
                    self.request.extend_from_slice(&data[..n]);
                    (n, ())
                });
            }
            self.reply = answer(&self.request, self.own, on, centre);
            if self.reply.is_none() && (!socket.may_recv() && socket.may_send() || self.request.len() == REQUEST) {
                socket.abort();
                return false;
            }
        }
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
}

fn response(status: &str, body: &[u8]) -> Vec<u8> {
    let header = format!("HTTP/1.1 {status}\r\nContent-Type: application/vnd.wap.mms-message\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", body.len());
    [header.as_bytes(), body].concat()
}

fn answer(data: &[u8], own: bool, on: bool, centre: &mut Option<Centre>) -> Option<Vec<u8>> {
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
    let (mut length, mut mms) = (None, false);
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
    Some(super::page(on))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_bounded_unambiguous_and_internal_only() {
        for on in [false, true] {
            let public = answer(b"POST /mms HTTP/1.1\r\nContent-Length: 1\r\n\r\nx", false, on, &mut None).unwrap();
            assert!(public.starts_with(b"HTTP/1.1 404"));
        }
        for request in [
            b"POST /mms HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 1\r\n\r\nx".as_slice(),
            b"POST /mms HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n",
            b"POST /mms HTTP/1.1\r\nContent-Length: -1\r\n\r\n",
        ] { assert!(answer(request, true, false, &mut None).unwrap().starts_with(b"HTTP/1.1 400")); }
        assert!(answer(b"POST /mms HTTP/1.1\r\nContent-Length: 307201\r\n\r\n", true, false, &mut None).unwrap().starts_with(b"HTTP/1.1 413"));
        assert!(answer(b"POST /mms HTTP/1.1\r\nContent-Length: 10\r\n\r\nx", true, false, &mut None).is_none());
        assert!(answer(&vec![b'x'; HEADER], true, false, &mut None).unwrap().starts_with(b"HTTP/1.1 431"));
    }
}
