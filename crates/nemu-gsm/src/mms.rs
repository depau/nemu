//! The small part of OMA MMS Encapsulation 1.3 and WSP that a local message centre needs.
//! Attachments stay unchanged. Lengths and counts come from untrusted phones.

use crate::text::Text;

pub const MAX_SIZE: usize = 300 * 1024;
pub const ADDRESS: &str = "http://10.0.0.1/mms";
pub const LIFETIME: u64 = 7 * 24 * 60 * 60;
const HEADERS: usize = 128;
const PARTS: usize = 64;

#[derive(Debug)]
pub struct Pdu<'a> {
    fields: Vec<(u8, &'a [u8])>,
    pub body: &'a [u8],
}

/// A cursor over WSP data whose every operation checks the remaining length.
pub struct Bytes<'a>(pub &'a [u8]);

impl<'a> Bytes<'a> {
    pub fn byte(&mut self) -> Option<u8> {
        let (&first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(first)
    }

    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (value, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(value)
    }

    /// A `uintvar`.
    pub fn uint(&mut self) -> Option<usize> {
        let mut n = 0usize;
        for _ in 0..5 {
            let b = self.byte()?;
            n = n.checked_mul(128)?.checked_add(usize::from(b & 127))?;
            if b & 128 == 0 { return Some(n); }
        }
        None
    }

    pub fn text(&mut self) -> Option<&'a [u8]> {
        if self.0.first() == Some(&127) { self.byte()?; }
        let n = self.0.iter().position(|&b| b == 0)?;
        let value = self.take(n)?;
        self.byte()?;
        Some(value)
    }

    pub fn length(&mut self) -> Option<usize> {
        match self.byte()? { 31 => self.uint(), n @ 0..=30 => Some(n.into()), _ => None }
    }

    /// The value of a header, as it is.
    pub fn value(&mut self) -> Option<&'a [u8]> {
        let before = self.0;
        match *before.first()? {
            0..=31 => { let n = self.length()?; self.take(n)?; }
            128..=255 => { self.byte()?; }
            _ => { self.text()?; }
        }
        Some(&before[..before.len() - self.0.len()])
    }
}

impl<'a> Pdu<'a> {
    pub fn read(data: &'a [u8]) -> Option<Self> {
        if data.len() > MAX_SIZE || data.first() != Some(&0x8c) { return None; }
        let mut bytes = Bytes(data);
        let mut fields = Vec::new();
        let mut body = &[][..];
        while !bytes.0.is_empty() {
            if fields.len() == HEADERS { return None; }
            let name = bytes.byte()?;
            if name < 128 {
                // Application headers have text names and one WSP value.
                bytes.0 = &data[data.len() - bytes.0.len() - 1..];
                bytes.text()?;
                bytes.value()?;
                continue;
            }
            let value = bytes.value()?;
            if name != 0x97 && name != 0x81 && name != 0x82 && fields.iter().any(|f: &(u8, &[u8])| f.0 == name) {
                return None;
            }
            fields.push((name, value));
            if name == 0x84 { body = bytes.0; break; }
        }
        let pdu = Self { fields, body };
        pdu.kind()?;
        pdu.version()?;
        Some(pdu)
    }

    pub fn field(&self, name: u8) -> Option<&'a [u8]> {
        self.fields.iter().find(|f| f.0 == name).map(|f| f.1)
    }

    pub fn kind(&self) -> Option<u8> { self.field(0x8c)?.first().copied() }
    pub fn version(&self) -> Option<u8> {
        self.field(0x8d)?.first().copied().filter(|v| (0x90..=0x93).contains(v))
    }
    pub fn transaction(&self) -> Option<&'a str> {
        let value = Bytes(self.field(0x98)?).text()?;
        (value.len() <= 128 && !value.is_empty()).then_some(std::str::from_utf8(value).ok()?)
    }

    pub fn recipients(&self) -> Option<Vec<String>> {
        let mut to = Vec::new();
        for (_, value) in self.fields.iter().filter(|f| [0x81, 0x82, 0x97].contains(&f.0)) {
            if to.len() == 16 { return None; }
            let address = string(value)?;
            let number = address.strip_suffix("/TYPE=PLMN").unwrap_or(&address).trim_start_matches('+');
            if number.is_empty() || number.len() > 20 || !number.bytes().all(|b| b.is_ascii_digit()) { return None; }
            if !to.iter().any(|n| n == number) { to.push(number.to_owned()); }
        }
        (!to.is_empty()).then_some(to)
    }

    pub fn subject(&self) -> String { self.field(0x96).and_then(string).unwrap_or_default() }

    pub fn parts(&self) -> Option<Vec<Part<'a>>> {
        let (kind, _, _) = media(self.field(0x84)?)?;
        if !kind.starts_with("application/vnd.wap.multipart.") {
            return Some(vec![part(self.field(0x84)?, self.body)?]);
        }
        let mut bytes = Bytes(self.body);
        let count = bytes.uint()?;
        if count == 0 || count > PARTS { return None; }
        let mut parts = Vec::with_capacity(count);
        for _ in 0..count {
            let head = bytes.uint()?;
            let size = bytes.uint()?;
            let headers = bytes.take(head)?;
            let data = bytes.take(size)?;
            parts.push(part(headers, data)?);
        }
        bytes.0.is_empty().then_some(parts)
    }

    /// Only sender identity and envelope are rewritten. The presentation and attachments are not.
    pub fn retrieve(&self, id: &str, from: &str, to: &str, at: u64) -> Option<Vec<u8>> {
        self.parts()?;
        let mut out = prefix(0x84, id, self.version()?);
        field_text(&mut out, 0x8b, id);
        out.push(0x85);
        integer(&mut out, at);
        sender(&mut out, from);
        field_text(&mut out, 0x97, &format!("{to}/TYPE=PLMN"));
        for name in [0x96, 0x8f, 0x8a, 0x86, 0x90] {
            if let Some(value) = self.field(name) { out.push(name); out.extend(value); }
        }
        out.push(0x84);
        out.extend(self.field(0x84)?);
        out.extend(self.body);
        (out.len() <= MAX_SIZE).then_some(out)
    }
}

#[derive(Debug)]
pub struct Part<'a> {
    pub kind: String,
    pub name: String,
    pub data: &'a [u8],
    pub text: Option<String>,
}

fn string(value: &[u8]) -> Option<String> {
    let mut bytes = Bytes(value);
    let charset = if *value.first()? <= 31 {
        let n = bytes.length()?;
        bytes = Bytes(bytes.take(n)?);
        number(&mut bytes)?
    } else { 106 };
    decode(bytes.text()?, charset)
}

/// An `Integer-value`.
pub fn number(bytes: &mut Bytes<'_>) -> Option<u64> {
    match *bytes.0.first()? {
        128..=255 => Some(u64::from(bytes.byte()? & 127)),
        n @ 1..=8 => { bytes.byte()?; Some(bytes.take(n.into())?.iter().fold(0, |n, b| n * 256 + u64::from(*b))) }
        _ => None,
    }
}

fn decode(data: &[u8], charset: u64) -> Option<String> {
    match charset {
        3 | 106 => std::str::from_utf8(data).ok().map(str::to_owned),
        4 => Some(data.iter().map(|&b| char::from(b)).collect()),
        1000 | 1013 | 1015 if data.len().is_multiple_of(2) => {
            let (little, data) = match data { [255, 254, rest @ ..] => (true, rest), [254, 255, rest @ ..] => (false, rest), _ => (false, data) };
            let units = data.chunks_exact(2).map(|b| if little { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) });
            Some(char::decode_utf16(units).map(|c| c.unwrap_or('\u{fffd}')).collect())
        }
        _ => None,
    }
}

fn media(value: &[u8]) -> Option<(String, String, u64)> {
    let mut bytes = Bytes(value);
    if *value.first()? <= 31 { let n = bytes.length()?; bytes = Bytes(bytes.take(n)?); }
    let kind = if bytes.0.first()? & 128 != 0 {
        match bytes.byte()? & 127 {
            3 => "text/plain", 0x1d => "image/gif", 0x1e => "image/jpeg", 0x20 => "image/png",
            0x23 => "application/vnd.wap.multipart.mixed", 0x26 => "application/vnd.wap.multipart.alternative",
            0x33 => "application/vnd.wap.multipart.related", 0x3e => "application/vnd.wap.mms-message",
            _ => "application/octet-stream",
        }.to_owned()
    } else { std::str::from_utf8(bytes.text()?).ok()?.to_ascii_lowercase() };
    let (mut name, mut charset) = (String::new(), 106);
    for _ in 0..HEADERS {
        if bytes.0.is_empty() { return Some((kind, name, charset)); }
        let token = bytes.byte()?;
        if token < 128 { return Some((kind, name, charset)); }
        let value = bytes.value()?;
        match token & 127 {
            1 => charset = number(&mut Bytes(value))?,
            5 | 6 | 0x17 | 0x18 => name = string(value)?,
            _ => {}
        }
    }
    None
}

fn part<'a>(headers: &[u8], data: &'a [u8]) -> Option<Part<'a>> {
    let mut bytes = Bytes(headers);
    let (kind, mut name, charset) = media(bytes.value()?)?;
    for _ in 0..HEADERS {
        if bytes.0.is_empty() { break; }
        let field = bytes.byte()?;
        if field < 128 { bytes.text()?; }
        let value = bytes.value()?;
        if field == 0x8e && name.is_empty() { name = string(value)?; }
    }
    if !bytes.0.is_empty() { return None; }
    let text = kind.starts_with("text/").then(|| decode(data, charset)).flatten();
    Some(Part { kind, name, data, text })
}

pub fn uint(out: &mut Vec<u8>, n: usize) {
    if n >= 128 { uint(out, n >> 7); if let Some(last) = out.last_mut() { *last |= 128; } }
    out.push((n & 127) as u8);
}
pub fn length(out: &mut Vec<u8>, n: usize) { if n <= 30 { out.push(n as u8); } else { out.push(31); uint(out, n); } }
fn integer(out: &mut Vec<u8>, n: u64) {
    let bytes = n.to_be_bytes();
    let at = bytes.iter().position(|&b| b != 0).unwrap_or(7);
    out.push((8 - at) as u8);
    out.extend(&bytes[at..]);
}
fn field_text(out: &mut Vec<u8>, field: u8, value: &str) { out.push(field); out.extend(value.bytes()); out.push(0); }
fn prefix(kind: u8, transaction: &str, version: u8) -> Vec<u8> {
    let mut out = vec![0x8c, kind];
    field_text(&mut out, 0x98, transaction);
    out.extend([0x8d, version]);
    out
}
fn sender(out: &mut Vec<u8>, from: &str) {
    let address = format!("{from}/TYPE=PLMN");
    out.push(0x89);
    length(out, address.len() + 2);
    field_text(out, 0x80, &address);
}

/// A received message with one picture, a JPEG, PNG or GIF, and a text below it. `None`: it is something else, or too
/// large.
pub fn picture(picture: &[u8], text: &str, id: &str, [from, to]: [&str; 2], at: u64) -> Option<Vec<u8>> {
    let (kind, name) = match picture {
        [0xFF, 0xD8, 0xFF, ..] => (0x9e, "picture.jpg"),
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n', ..] => (0xa0, "picture.png"),
        [b'G', b'I', b'F', b'8', ..] => (0x9d, "picture.gif"),
        _ => return None,
    };
    let mut out = prefix(0x84, id, 0x92);
    field_text(&mut out, 0x8b, id);
    out.push(0x85);
    integer(&mut out, at);
    sender(&mut out, from);
    field_text(&mut out, 0x97, &format!("{to}/TYPE=PLMN"));
    // personal, and the parts belong together: the one named <show> says how
    out.extend([0x8a, 0x80, 0x84]);
    let mut related = vec![0xb3];
    field_text(&mut related, 0x8a, "<show>");
    field_text(&mut related, 0x89, "application/smil");
    length(&mut out, related.len());
    out.extend(related);

    let mut add = |kind: &[u8], name: &str, id: &str, data: &[u8]| {
        let mut about = kind.to_vec();
        field_text(&mut about, 0x85, name);
        let mut head = Vec::new();
        length(&mut head, about.len());
        head.extend(about);
        field_text(&mut head, 0xc0, &format!("\"<{id}>"));
        field_text(&mut head, 0x8e, name);
        uint(&mut out, head.len());
        uint(&mut out, data.len());
        out.extend(head);
        out.extend(data);
    };
    let below = if text.is_empty() { "" } else { r#"<text src="text.txt" region="Text"/>"# };
    let show = format!(
        r#"<smil><head><layout><root-layout/><region id="Image" top="0" left="0" height="70%" width="100%" fit="meet"/><region id="Text" top="70%" left="0" height="30%" width="100%" fit="scroll"/></layout></head><body><par dur="10000ms"><img src="{name}" region="Image"/>{below}</par></body></smil>"#
    );
    add(b"application/smil\0", "show.smil", "show", show.as_bytes());
    add(&[kind], name, "picture", picture);
    if !text.is_empty() {
        // in UTF-8
        add(&[0x83, 0x81, 0xea], "text.txt", "text", text.as_bytes());
    }
    // the count of parts goes before them
    let body = Pdu::read(&out)?.body.len();
    out.insert(out.len() - body, if text.is_empty() { 2 } else { 3 });
    (out.len() <= MAX_SIZE).then_some(out)
}

pub fn confirmation(transaction: &str, version: u8, result: Result<&str, u8>) -> Vec<u8> {
    let mut out = prefix(0x81, transaction, version);
    out.extend([0x92, result.err().unwrap_or(0x80)]);
    if let Ok(id) = result { field_text(&mut out, 0x8b, id); }
    out
}

pub fn notification(id: &str, from: &str, size: usize) -> Option<Vec<Text>> {
    let mut out = prefix(0x82, id, 0x92);
    sender(&mut out, from);
    out.extend([0x8a, 0x80, 0x8e]);
    integer(&mut out, size as u64);
    let mut expiry = vec![0x81];
    integer(&mut expiry, LIFETIME);
    out.push(0x88);
    length(&mut out, expiry.len());
    out.extend(expiry);
    field_text(&mut out, 0x83, &format!("{ADDRESS}/{id}"));
    push(&out)
}

pub fn push(pdu: &[u8]) -> Option<Vec<Text>> {
    // WSP Push: MMS content type, X-Wap-Application-Id = x-wap-application:mms.ua.
    Text::to_port(2948, &[&[1, 6, 3, 0xbe, 0xaf, 0x84], pdu].concat(), 1)
}

pub fn delivery(id: &str, to: &str, at: u64) -> Vec<u8> {
    let mut out = vec![0x8c, 0x86, 0x8d, 0x92];
    field_text(&mut out, 0x8b, id);
    field_text(&mut out, 0x97, &format!("{to}/TYPE=PLMN"));
    out.push(0x85);
    integer(&mut out, at);
    out.extend([0x95, 0x81]); // Retrieved.
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> Vec<u8> {
        let mut out = prefix(0x80, "tx", 0x92);
        field_text(&mut out, 0x97, "6368/TYPE=PLMN");
        out.extend([0x89, 1, 0x81, 0x84, 0xa3, 2, 1, 5, 0x83]);
        out.extend(b"Hello");
        out.extend([1, 3, 0x9e, 0xff, 0xd8, 0xff]);
        out
    }

    #[test]
    fn attachments_survive_the_envelope_and_push() {
        let data = request();
        let pdu = Pdu::read(&data).unwrap();
        assert_eq!(pdu.recipients().unwrap(), ["6368"]);
        let retrieve = pdu.retrieve("abc", "234567", "6368", 1790000000).unwrap();
        let pdu = Pdu::read(&retrieve).unwrap();
        let parts = pdu.parts().unwrap();
        assert_eq!(parts[0].text.as_deref(), Some("Hello"));
        assert_eq!(parts[1].kind, "image/jpeg");
        assert_eq!(parts[1].data, [0xff, 0xd8, 0xff]);
        let texts = notification("0123456789abcdef0123456789abcdef", "234567", retrieve.len()).unwrap();
        assert!(texts.iter().all(|t| t.fits() && t.read_header().port == Some(2948)));
        let push: Vec<_> = texts.iter().flat_map(|t| t.content()).copied().collect();
        assert_eq!(Pdu::read(&push[6..]).unwrap().kind(), Some(0x82));
    }

    #[test]
    fn a_picture_is_read_as_it_was_written() {
        let jpeg = [&[0xFF, 0xD8, 0xFF][..], &[7; 70_000]].concat();
        for text in ["", "Gr\u{fc}\u{df}e \u{1F600}"] {
            let data = picture(&jpeg, text, "abc", ["6368", "234567"], 1790000000).unwrap();
            let pdu = Pdu::read(&data).unwrap();
            let parts = pdu.parts().unwrap();
            assert_eq!((pdu.kind(), pdu.recipients().unwrap().concat()), (Some(0x84), "234567".into()));
            assert_eq!((parts[0].kind.as_str(), parts[1].kind.as_str(), parts[1].name.as_str(), parts[1].data), ("application/smil", "image/jpeg", "picture.jpg", &jpeg[..]));
            assert_eq!(parts.get(2).and_then(|p| p.text.as_deref()).unwrap_or(""), text);
        }
        assert!(picture(b"hello", "", "abc", ["6368", "234567"], 1).is_none());
        assert!(picture(&[&jpeg[..], &vec![0; MAX_SIZE]].concat(), "", "abc", ["6368", "234567"], 1).is_none());
    }

    #[test]
    fn damaged_lengths_and_counts_are_refused() {
        let good = request();
        for end in 0..good.len() { assert!(Pdu::read(&good[..end]).and_then(|p| p.parts()).is_none()); }
        for i in 0..good.len() {
            for b in [0, 31, 127, 128, 255] {
                let mut data = good.clone(); data[i] = b;
                if let Some(p) = Pdu::read(&data) { let _ = (p.parts(), p.recipients(), p.subject(), p.transaction()); }
            }
        }
        let mut data = prefix(0x80, "tx", 0x92);
        data.extend([0x84, 0xa3, 255, 255, 255, 255, 255]);
        assert!(Pdu::read(&data).unwrap().parts().is_none());
    }
}
