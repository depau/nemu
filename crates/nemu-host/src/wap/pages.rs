//! What a WAP phone gets for an address: decks as they are on the web but compiled, other pages made into decks,
//! pictures as WBMP (WAP-237), and programs and the like unchanged.
//!
//! The pages come from everywhere and are not trusted, see [`simple`].
use std::collections::VecDeque;
use std::net::Ipv4Addr;
use std::sync::Mutex;

use url::Url;

use super::wml::{self, Charset, Encoder, Value};
use crate::https::{self, Cancel, Headers};
use crate::internet::local;
use crate::simple::{self, Attributes, Block, Document, Kind};
use crate::web::Cookies;

const DECK: &str = "application/vnd.wap.wmlc";
/// Pages whose later decks are still here.
const PAGES: usize = 8;
const DECKS: usize = 100;
/// The end of a deck, with the link to the next one.
const TAIL: usize = 64;
/// As long a word stays whole.
const WORD: usize = 40;
/// The text of a link, and of a page's title.
const LABEL: usize = 100;
const TITLE: usize = 24;
/// A longer address is not worth its room in a deck.
const ADDRESS: usize = 400;
/// At 9600 bit/s, each one takes a second.
const PICTURES: usize = 2;
/// The display is 96 pixels wide. As high as that, a picture takes 1156 bytes.
const PICTURE: (u32, u32) = (96, 96);

pub(super) struct Request {
    pub method: &'static str,
    pub url: String,
    pub headers: Headers,
    pub body: Vec<u8>,
    pub charset: Charset,
    /// The longest deck that the phone takes, and the longest that is made here.
    pub most: usize,
    pub wanted: usize,
}

pub(super) struct Answer {
    pub code: u16,
    pub kind: String,
    /// It is another one the next time.
    pub changes: bool,
    pub body: Vec<u8>,
}

/// Whose phone it is, and what it may do.
#[derive(Clone)]
pub(super) struct Phone {
    pub code: String,
    pub on: bool,
    pub allowed: fn(Ipv4Addr) -> bool,
}

/// What is kept between requests.
#[derive(Default)]
pub(super) struct Web {
    pages: Mutex<VecDeque<(String, Vec<Vec<u8>>)>>,
    cookies: Mutex<Cookies>,
}

/// The phone does without `https`, or wants WTLS for it. But it asks this gateway for every address. So an address with
/// `https` is one with `http` at the port of `https` for it, where nobody speaks `http`.
fn alias(url: &Url) -> String {
    match (url.scheme(), url.host_str()) {
        ("https", Some(host)) if url.port().is_none() => format!("http://{host}:443{}", &url[url::Position::BeforePath..]),
        _ => url.to_string(),
    }
}

fn real(mut url: Url) -> Url {
    if url.scheme() == "http" && url.port() == Some(443) { let _ = url.set_scheme("https"); }
    url
}

impl Web {
    pub(super) fn answer(&self, request: Request, phone: &Phone, cancel: &Cancel) -> Answer {
        let answer = self.get(&request, phone, cancel).unwrap_or_else(|problem| self.message(problem, &request));
        if answer.body.len() + answer.kind.len() > request.most { return self.message("This file is too large for the phone.", &request); }
        answer
    }

    pub(super) fn message(&self, text: &str, request: &Request) -> Answer {
        let page = format!("<title>Nemu</title><p>{text}</p>");
        let url = Url::parse("http://nemu/").expect("an address");
        Answer { changes: true, ..self.page(page.as_bytes(), "text/html; charset=utf-8", &url, request) }
    }

    fn get(&self, request: &Request, phone: &Phone, cancel: &Cancel) -> Result<Answer, &'static str> {
        let asked = Url::parse(&request.url).or_else(|_| Url::parse(&format!("http://{}", request.url))).map_err(|_| "This address is not right.")?;
        let own = matches!(asked.host_str(), Some("nemu" | "wap.nemu")) && asked.port().is_none();
        if own || !phone.on { return self.own(if own { asked.path() } else { "/" }, request, phone, cancel); }
        const FAILED: &str = "Nemu could not load this page.";
        let mut sent = https::Request { method: request.method.into(), url: real(asked.clone()), headers: request.headers.clone(), body: request.body.clone() };
        let opened = https::open(&mut sent, None, phone.allowed, https::roots(), cancel, Some(&self.cookies)).map_err(|_| FAILED)?;
        let kind = opened.header("content-type").to_owned();
        let changes = ["no-cache", "no-store", "max-age=0"].iter().any(|word| opened.header("cache-control").contains(word));
        let (code, _, body) = opened.whole(request.method).map_err(|_| FAILED)?;
        let answer = self.convert(code, &kind, body, &sent.url, alias(&sent.url) != alias(&asked), request);
        Ok(Answer { changes: answer.changes || changes, ..answer })
    }

    /// Nemu's own page, what is listed there, and the later decks of pages.
    fn own(&self, path: &str, request: &Request, phone: &Phone, cancel: &Cancel) -> Result<Answer, &'static str> {
        let path = path.trim_start_matches('/');
        if let Some((id, number)) = path.strip_prefix("p/").and_then(|path| path.split_once('/')) {
            let pages = self.pages.lock().unwrap();
            let deck = pages.iter().find(|(own, _)| own == id).and_then(|(_, decks)| decks.get(number.parse::<usize>().ok()?));
            let deck = deck.ok_or("Nemu does not have this page any more. Please open it again.")?;
            return Ok(Answer { code: 200, kind: DECK.into(), changes: false, body: deck.clone() });
        }
        let url = Url::parse("http://nemu/").expect("an address");
        if let Some(ask) = crate::home::ask(&phone.code, path).filter(|_| phone.on) {
            let body = local::file(&ask, phone.allowed, cancel)?;
            return Ok(self.convert(200, ask.content_type(), body, &url, false, request));
        }
        let page = crate::home::page(&phone.code, path, phone.on);
        let body = page.windows(4).position(|end| end == b"\r\n\r\n").map_or(&page[..], |end| &page[end + 4..]);
        Ok(Answer { changes: true, ..self.page(body, "text/html; charset=utf-8", &url, request) })
    }

    /// `moved`: the phone does not know that the page is at `url`, and so not what the addresses in it mean.
    fn convert(&self, code: u16, content_type: &str, body: Vec<u8>, url: &Url, moved: bool, request: &Request) -> Answer {
        let kind = content_type.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
        // Many servers do not know these any more.
        let kind = match url.path().rsplit_once('.').map(|(_, end)| end) {
            _ if code != 200 => &*kind,
            Some("jad") => "text/vnd.sun.j2me.app-descriptor",
            Some("jar") => "application/java-archive",
            Some("wml") if !kind.contains("html") => "text/vnd.wap.wml",
            _ => &*kind,
        };
        let same = |body| Answer { code, kind: kind.into(), changes: false, body };
        if request.method == "HEAD" { return same(vec![]); }
        match kind {
            "text/vnd.wap.wml" => {
                let declared = body.get(..200.min(body.len())).map(String::from_utf8_lossy).and_then(|start| {
                    let (_, value) = start.split("?>").next()?.split_once("encoding=")?;
                    Some(value.trim_start_matches(['"', '\'']).split(['"', '\'']).next()?.to_owned())
                });
                let content_type = match declared {
                    Some(charset) if !content_type.contains("charset") => format!("{kind}; charset={charset}"),
                    _ => content_type.to_owned(),
                };
                let link = |address: &str| match Url::parse(address) {
                    Ok(there) if there.scheme() == "https" => Some(alias(&there)),
                    Err(_) if moved && !address.starts_with('#') => url.join(address).ok().map(|there| alias(&there)),
                    _ => None,
                };
                match wml::compile(&simple::decode(&body, &content_type), request.charset, &link) {
                    Some(deck) if deck.len() <= request.most => Answer { code: 200, kind: DECK.into(), changes: false, body: deck },
                    // At least its text can be read.
                    _ => self.page(&body, &content_type, url, request),
                }
            }
            "text/html" | "application/xhtml+xml" | "application/vnd.wap.xhtml+xml" => self.page(&body, content_type, url, request),
            "text/plain" => {
                let page = format!("<pre>{}</pre>", simple::escape(&simple::decode(&body, content_type)));
                self.page(page.as_bytes(), "text/html; charset=utf-8", url, request)
            }
            "text/vnd.wap.wmlscript" => self.message("This page has a script that Nemu cannot prepare for the phone.", request),
            "text/vnd.sun.j2me.app-descriptor" => {
                // The phone asks here for the program itself, too.
                let secure = b"MIDlet-Jar-URL: https://";
                let Some(at) = body.windows(secure.len()).position(|start| start.eq_ignore_ascii_case(secure)) else { return same(body) };
                let start = at + secure.len() - b"https://".len();
                let end = body[start..].iter().position(|b| b.is_ascii_whitespace()).map_or(body.len(), |end| start + end);
                match std::str::from_utf8(&body[start..end]).ok().and_then(|address| Url::parse(address).ok()) {
                    Some(there) => same([&body[..start], alias(&there).as_bytes(), &body[end..]].concat()),
                    None => same(body),
                }
            }
            "image/vnd.wap.wbmp" => same(body),
            kind if kind.starts_with("image/") => match wbmp(&body) {
                Some(body) => Answer { code, kind: "image/vnd.wap.wbmp".into(), changes: false, body },
                None => Answer { code: 415, kind: "text/plain".into(), changes: false, body: vec![] },
            },
            _ => same(body),
        }
    }

    /// Any page as decks. Returns the first one and keeps the others.
    fn page(&self, body: &[u8], content_type: &str, url: &Url, request: &Request) -> Answer {
        let id = format!("{:08x}", getrandom::u32().unwrap_or_default());
        let decks = write(&simple::parse(body, content_type, url).0, &id, request.charset, request.wanted);
        let first = decks[0].clone();
        if decks.len() > 1 {
            let mut pages = self.pages.lock().unwrap();
            if pages.len() == PAGES { pages.pop_front(); }
            pages.push_back((id, decks));
        }
        Answer { code: 200, kind: DECK.into(), changes: false, body: first }
    }
}

/// Black and white, and as wide as the display at most.
fn wbmp(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut picture = image::DynamicImage::ImageRgb8(simple::shrink(bytes, PICTURE).ok()?).into_luma8();
    let (width, height) = picture.dimensions();
    // It looks at the neighbours.
    if width > 1 && height > 1 { image::imageops::dither(&mut picture, &image::imageops::BiLevel); }
    let mut out = vec![0, 0];
    nemu_gsm::mms::uint(&mut out, width as usize);
    nemu_gsm::mms::uint(&mut out, height as usize);
    for row in picture.rows() {
        let pixels: Vec<bool> = row.map(|pixel| pixel[0] > 127).collect();
        out.extend(pixels.chunks(8).map(|eight| eight.iter().enumerate().fold(0, |byte, (i, white)| byte | u8::from(*white) << (7 - i))));
    }
    Some(out)
}

/// A form of the page. WML sends variables of the browser, and they stay from deck to deck.
struct Form {
    to: String,
    post: bool,
    /// Names, and what is sent: a variable, or else this text.
    fields: Vec<(String, String, bool)>,
    /// What the buttons say, and what they send.
    buttons: Vec<(String, Option<(String, String)>)>,
}

/// Every part of a deck that is not text goes into one deck as a whole.
struct Writer<'a> {
    doc: &'a Document,
    id: &'a str,
    charset: Charset,
    limit: usize,
    deck: Encoder,
    decks: Vec<Vec<u8>>,
    /// Nothing is in this line yet, and white space here would be a second one.
    fresh: bool,
    space: bool,
    pictures: usize,
    form: Option<Form>,
    variables: usize,
    /// There are too many decks.
    full: bool,
}

/// The words in `blocks`, and of their pictures.
fn label(blocks: &[Block], out: &mut String) {
    for block in blocks {
        match block {
            Block::Text(text) => out.push_str(text),
            Block::Element { kind: Kind::Picture, attributes, .. } => out.push_str(simple::value(attributes, "alt").unwrap_or_default()),
            Block::Element { kind, children, .. } => {
                if kind.is_block() || matches!(kind, Kind::Break | Kind::Cell(_)) { out.push(' '); }
                label(children, out);
            }
        }
    }
}

fn short(text: &str, most: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}...", text[..end].trim_end()),
        None => text,
    }
}

fn has_link(blocks: &[Block]) -> bool {
    blocks.iter().any(|block| matches!(block, Block::Element { kind, children, .. } if *kind == Kind::Link || has_link(children)))
}

impl Writer<'_> {
    fn begin(&mut self) {
        let mut deck = Encoder::new(self.charset);
        deck.begin("wml", &[], false);
        deck.begin("card", &[("title", &short(&self.doc.title, TITLE))], false);
        // Without it, the phone has no key for the way back.
        deck.begin("do", &[("type", "prev"), ("label", "Back")], false);
        deck.begin("prev", &[], true);
        deck.end();
        deck.begin("p", &[], false);
        (self.deck, self.fresh, self.space, self.pictures) = (deck, true, true, 0);
    }

    fn finish(&mut self) {
        let mut deck = std::mem::replace(&mut self.deck, Encoder::part(self.charset));
        (0..3).for_each(|_| deck.end());
        self.decks.push(deck.finish());
    }

    /// Go on in the next deck if this one has no room for so much.
    fn room(&mut self, n: usize) {
        if self.full || self.deck.len() + n + TAIL <= self.limit { return; }
        self.full = self.decks.len() + 1 == DECKS;
        if !self.fresh { self.deck.begin("br", &[], true); }
        if self.full { return self.deck.text("[The rest of this page is left out.]"); }
        self.deck.begin("a", &[("href", &format!("http://nemu/p/{}/{}", self.id, self.decks.len() + 1))], false);
        self.deck.text("More");
        self.deck.end();
        self.finish();
        self.begin();
    }

    /// False if it is too long for a deck.
    fn whole(&mut self, piece: Encoder) -> bool {
        if piece.len() > self.limit / 2 { return false; }
        self.room(piece.len());
        if !self.full { self.deck.piece(piece); }
        (self.fresh, self.space) = (false, false);
        true
    }

    fn line(&mut self) {
        self.room(2);
        if !self.fresh && !self.full { self.deck.begin("br", &[], true); }
        (self.fresh, self.space) = (true, true);
    }

    fn text(&mut self, text: &str, pre: bool) {
        for c in text.chars() {
            if self.full { return; }
            if pre && c == '\n' { self.line(); continue; }
            let space = c.is_whitespace();
            if space && self.space { continue; }
            self.room(if self.space { WORD } else { 12 });
            if self.full || space && self.space { continue; }
            self.deck.char(if space { ' ' } else { c });
            (self.fresh, self.space) = (false, space);
        }
    }

    /// An element with only text in it.
    fn simple(&mut self, name: &str, attributes: &[(&str, &str)], text: &str) -> bool {
        let mut piece = Encoder::part(self.charset);
        piece.begin(name, attributes, false);
        piece.text(text);
        piece.end();
        self.whole(piece)
    }

    fn blocks(&mut self, blocks: &[Block], pre: bool) {
        for block in blocks {
            if self.full { return; }
            let (kind, attributes, children) = match block {
                Block::Text(text) => { self.text(text, pre); continue; }
                Block::Element { kind, attributes, children } => (*kind, attributes, children),
            };
            if kind.is_block() { self.line(); }
            match kind {
                Kind::Heading(_) | Kind::Strong if !has_link(children) => {
                    let mut words = String::new();
                    label(children, &mut words);
                    let words = short(&words, LABEL);
                    if !words.is_empty() && !self.simple("b", &[], &words) { self.text(&words, false); }
                }
                Kind::Item => {
                    self.text("- ", false);
                    self.fresh = true;
                    self.blocks(children, pre);
                }
                Kind::Pre => self.blocks(children, true),
                Kind::Break => self.line(),
                Kind::Row => {
                    let empty = |cell: &&Block| simple::is_blank(cell) || matches!(cell, Block::Element { kind: Kind::Cell(_), children, .. } if children.iter().all(simple::is_blank));
                    for (i, cell) in children.iter().filter(|cell| !empty(cell)).enumerate() {
                        if i > 0 { self.text(" | ", false); }
                        self.blocks(std::slice::from_ref(cell), pre);
                    }
                }
                Kind::Link => self.link(attributes, children),
                Kind::Picture => self.picture(attributes),
                Kind::Form if self.form.is_none() => self.form(attributes, children),
                Kind::Field | Kind::Select | Kind::Textarea => self.field(kind, attributes, children),
                _ => self.blocks(children, pre),
            }
            if kind.is_block() { self.line(); }
        }
    }

    fn link(&mut self, attributes: &Attributes, children: &[Block]) {
        let mut words = String::new();
        label(children, &mut words);
        let words = short(&words, LABEL);
        if words.is_empty() { return; }
        let to = simple::value(attributes, "href").filter(|to| !to.starts_with('#')).and_then(|to| simple::address(&self.doc.base, to)).map(|mut to| {
            to.set_fragment(None);
            alias(&to)
        });
        if !to.filter(|to| to.len() <= ADDRESS).is_some_and(|to| self.simple("a", &[("href", &to)], &words)) { self.text(&words, false); }
    }

    fn picture(&mut self, attributes: &Attributes) {
        let words = short(simple::value(attributes, "alt").unwrap_or_default(), LABEL);
        let from = simple::picture_address(self.doc, attributes).map(|from| alias(&from)).filter(|from| from.len() <= ADDRESS && self.pictures < PICTURES);
        if let Some(from) = from {
            let mut piece = Encoder::part(self.charset);
            piece.begin("img", &[("alt", &words), ("src", &from)], true);
            if self.whole(piece) { return self.pictures += 1; }
        }
        if !words.is_empty() { self.text(&format!("[{words}]"), false); }
    }

    fn form(&mut self, attributes: &Attributes, children: &[Block]) {
        let target = simple::value(attributes, "action").filter(|to| !to.is_empty());
        let post = simple::value(attributes, "method").is_some_and(|method| method.eq_ignore_ascii_case("post"));
        let Some(mut to) = target.map_or_else(|| Some(self.doc.url.clone()), |to| simple::address(&self.doc.base, to)) else { return self.blocks(children, false) };
        to.set_fragment(None);
        if !post { to.set_query(None); }
        self.form = Some(Form { to: alias(&to), post, fields: vec![], buttons: vec![] });
        self.blocks(children, false);
        let Some(mut form) = self.form.take() else { return };
        if form.buttons.is_empty() { form.buttons.push(("Send".into(), None)); }
        // The same for every button, and a page may have a lot of both.
        let mut fields = Encoder::part(self.charset);
        for (name, value, variable) in &form.fields {
            if fields.len() > self.limit { break; }
            fields.postfield(name, if *variable { Value::Variable(value) } else { Value::Text(value) });
        }
        let fields = fields.finish();
        let fits = fields.len() + form.to.len() <= self.limit;
        for (words, own) in &form.buttons {
            self.line();
            if self.full { return; }
            if !fits { return self.text("[This form does not work here.]", false); }
            let mut piece = Encoder::part(self.charset);
            piece.begin("anchor", &[], false);
            piece.text(words);
            piece.begin("go", &[("accept-charset", "utf-8"), ("method", if form.post { "post" } else { "get" }), ("href", &form.to)], false);
            piece.raw(&fields);
            if let Some((name, value)) = own { piece.postfield(name, Value::Text(value)); }
            piece.end();
            piece.end();
            if !self.whole(piece) { self.text("[This form does not work here.]", false); }
        }
    }

    /// ponytail: boxes to tick and round buttons send what the page has ticked and are not shown. WML has only lists for
    /// them, and the words for them are somewhere else in the page.
    fn field(&mut self, kind: Kind, attributes: &Attributes, children: &[Block]) {
        let given = |name| simple::value(attributes, name);
        let Some(form) = &mut self.form else { return };
        if given("disabled").is_some() { return; }
        let (name, value) = (given("name").filter(|name| !name.is_empty()).map(str::to_owned), given("value").unwrap_or_default().to_owned());
        let sort = if kind == Kind::Field { given("type").unwrap_or("text").to_ascii_lowercase() } else { String::new() };
        match (sort.as_str(), name) {
            ("submit" | "image", name) => {
                let words = short(if value.is_empty() { "Send" } else { &value }, LABEL);
                return form.buttons.push((words, name.map(|name| (name, value))));
            }
            ("button" | "reset" | "file", _) | (_, None) => {}
            ("hidden", Some(name)) => form.fields.push((name, value, false)),
            ("checkbox" | "radio", Some(name)) => {
                if given("checked").is_some() { form.fields.push((name, if value.is_empty() { "on".into() } else { value }, false)); }
            }
            (_, Some(name)) => {
                // Another page must not find it filled in.
                let variable = format!("v{}_{}", &self.id[..4], self.variables);
                self.variables += 1;
                form.fields.push((name, variable.clone(), true));
                let mut piece = Encoder::part(self.charset);
                if kind == Kind::Select {
                    let options: Vec<_> = children.iter().filter_map(|option| {
                        let Block::Element { kind: Kind::Option, attributes, children } = option else { return None };
                        let mut words = String::new();
                        label(children, &mut words);
                        let words = short(&words, LABEL);
                        Some((simple::value(attributes, "value").unwrap_or(&words).to_owned(), words, simple::value(attributes, "selected").is_some()))
                    }).collect();
                    let Some(first) = options.iter().find(|(_, _, selected)| *selected).or(options.first()) else { return };
                    piece.begin("select", &[("name", &variable), ("value", &first.0)], false);
                    for (value, words, _) in &options {
                        if piece.len() + value.len() + words.len() + 16 > self.limit / 2 { break; }
                        piece.begin("option", &[("value", value)], false);
                        piece.text(words);
                        piece.end();
                    }
                    piece.end();
                } else {
                    let mut text = value;
                    if kind == Kind::Textarea { label(children, &mut text); }
                    let mut all = vec![("name", &*variable), ("emptyok", "true")];
                    if sort == "password" { all.push(("type", "password")); }
                    if !text.is_empty() { all.push(("value", &text)); }
                    piece.begin("input", &all, true);
                }
                if !self.whole(piece) { self.text("[This field is too long for the phone.]", false); }
            }
        }
    }
}

/// At least one deck, none longer than `limit`.
fn write(doc: &Document, id: &str, charset: Charset, limit: usize) -> Vec<Vec<u8>> {
    // Less would not do for the beginning and a link.
    let limit = limit.max(300);
    let mut writer = Writer { doc, id, charset, limit, deck: Encoder::part(charset), decks: vec![], fresh: true, space: true, pictures: 0, form: None, variables: 0, full: false };
    writer.begin();
    writer.blocks(&doc.blocks, false);
    writer.finish();
    writer.decks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decks(html: &str, charset: Charset, limit: usize) -> Vec<String> {
        let doc = simple::parse(html.as_bytes(), "text/html; charset=utf-8", &Url::parse("https://example.org/dir/page?x=1").unwrap()).0;
        write(&doc, "0123abcd", charset, limit).iter().map(|deck| {
            assert!(deck.len() <= limit, "{} {limit}", deck.len());
            wml::show(deck).unwrap()
        }).collect()
    }

    fn body(html: &str) -> String {
        let all = decks(html, Charset::Utf8, 1400);
        assert_eq!(all.len(), 1, "{all:?}");
        all[0].split_once("<prev/></do><p>").unwrap().1.strip_suffix("</p></card></wml>").unwrap().to_owned()
    }

    fn request(method: &'static str, most: usize) -> Request {
        Request { method, url: String::new(), headers: vec![], body: vec![], charset: Charset::Utf8, most, wanted: most.min(1384) }
    }

    #[test]
    fn a_page_becomes_a_deck() {
        assert_eq!(body("<title>x</title><h1>News</h1><p>See <a href='../ok?a=1&amp;b=2#there'>this <b>one</b></a> for $5</p><ul><li>a<li><a href='http://b.com/'><img alt=B></a></ul><table><tr><td>1<td></td><td>2</table><a href='#x'>here</a><a href='ftp://x/'>there</a>"),
            "<b>News</b><br/>See <a href=\"http://example.org:443/ok?a=1&amp;b=2\">this one</a> for $5<br/>- a<br/>- <a href=\"http://b.com/\">B</a><br/>1 | 2<br/>herethere");
        assert_eq!(body("<img src=a.png alt='A &lt;'><img src=b.svg alt=B><img src=c.png><img src=d.png alt=D>"),
            "<img alt=\"A &lt;\" src=\"http://example.org:443/dir/a.png\"/>[B]<img alt=\"\" src=\"http://example.org:443/dir/c.png\"/>[D]");
        assert_eq!(body("<pre>a  b\nc</pre>"), "a b<br/>c<br/>");
    }

    #[test]
    fn a_form_sends_variables() {
        assert_eq!(body("<form action='/find?old=1'>Find <input name=q value='$1'><input type=hidden name=key value='$x'><input type=checkbox name=c checked><input type=radio name=d value=1>\
            <select name=n><option value=1>One<option selected>Two</select><input type=password name=p><button name=go>Go</button><input name=after type=hidden value=z></form>"),
            "Find <input name=\"v0123_0\" emptyok=\"true\" value=\"$1\"/><select name=\"v0123_1\" value=\"Two\"><option value=\"1\">One</option><option value=\"Two\">Two</option></select>\
            <input name=\"v0123_2\" emptyok=\"true\" type=\"password\"/><br/><anchor>Go<go accept-charset=\"utf-8\" method=\"get\" href=\"http://example.org:443/find\">\
            <postfield name=\"q\" value=\"$(v0123_0)\"/><postfield name=\"key\" value=\"$x\"/><postfield name=\"c\" value=\"on\"/><postfield name=\"n\" value=\"$(v0123_1)\"/><postfield name=\"p\" value=\"$(v0123_2)\"/>\
            <postfield name=\"after\" value=\"z\"/><postfield name=\"go\" value=\"Go\"/></go></anchor><br/>");
        assert!(body("<form method=post action=x><input type=hidden name=a></form>").contains("<anchor>Send<go accept-charset=\"utf-8\" method=\"post\" href=\"http://example.org:443/dir/x\"><postfield name=\"a\" value=\"\"/></go></anchor>"));
    }

    /// As much as Nemu loads, made to take as long as possible.
    #[test]
    fn hostile_pages_take_no_time() {
        const MOST: usize = 4 << 20;
        let url = Url::parse("http://example.org/").unwrap();
        let fill = |start: &str, part: &str, end: &str| format!("{start}{}{end}", part.repeat((MOST - start.len() - end.len()) / part.len()));
        let half = |part: &str| part.repeat(MOST / 2 / part.len());
        let (buttons, fields) = ("<input type=submit>", "<input type=hidden name=a value=b>");
        for (kind, page) in [
            ("text/vnd.wap.wml", fill("<wml><card><p><a href='http://", ".com/", "'>x</a></p></card></wml>")),
            ("text/vnd.wap.wml", fill("<wml><card><p>", "$(a", "</p></card></wml>")),
            ("text/html", format!("<form>{}{}</form>", half(buttons), half(fields))),
            ("text/html", format!("<form><input type=hidden name=a value={}>{}</form>", half("b"), half(buttons))),
            ("text/html", format!("<form action='/{}'>{}</form>", half("b"), half(buttons))),
        ] {
            let began = std::time::Instant::now();
            let answer = Web::default().convert(200, kind, page.into_bytes(), &url, false, &request("GET", 60_000));
            let took = began.elapsed();
            eprintln!("{kind}: {took:?}");
            // One that takes its square takes minutes. The machines of the tests can be slow.
            assert!(wml::show(&answer.body).is_some() && took.as_secs() < 30, "{kind}: {took:?}");
        }
    }

    #[test]
    fn no_deck_is_too_long_and_no_text_is_lost() {
        let words: Vec<String> = (0..3000).map(|i| format!("wörd{i}")).collect();
        let html = format!("<title>{}</title><p>{}</p><a href='{}'>x</a><form><input name=a value='{}'></form>", "long ".repeat(50), words.join(" "), "y".repeat(1900), "z".repeat(1900));
        for charset in [Charset::Utf8, Charset::Latin1, Charset::Ascii] {
            for limit in [300, 584, 1384] {
                let all = decks(&html, charset, limit);
                let text: String = all.iter().map(|deck| deck.split_once("<prev/></do><p>").unwrap().1.split("<br/><a href=\"http://nemu/p/").next().unwrap().replace("&#246;", "ö") + " ").collect();
                let all_words: std::collections::HashSet<_> = text.split([' ', '<']).collect();
                let count = words.iter().take_while(|word| all_words.contains(&***word)).count();
                assert!(count == words.len() || all.len() == DECKS && all[DECKS - 1].contains("left out"), "{charset:?} {limit}: {count} in {}", all.len());
                for (i, deck) in all[..all.len() - 1].iter().enumerate() { assert!(deck.contains(&format!("<a href=\"http://nemu/p/0123abcd/{}\">More</a></p>", i + 1)), "{deck}"); }
            }
        }
        for html in ["<div>".repeat(1_000), "<b>x".repeat(5_000), "<ul><li>x".repeat(1_000), "<form><p>x".repeat(1_000), "<form><input name=a>".repeat(1_000), "<img src=x alt=y>".repeat(1_000), String::new()] {
            assert!(!decks(&html, Charset::Ascii, 300).is_empty());
        }
    }

    #[test]
    fn files_and_pictures() {
        let (web, url) = (Web::default(), Url::parse("https://example.org/a/file").unwrap());
        let get = |kind: &str, body: &[u8], url: &Url| web.convert(200, kind, body.to_vec(), url, true, &request("GET", 3000));
        // the larger one is fitted, and black and white alternate in grey
        let mut png = std::io::Cursor::new(vec![]);
        image::GrayImage::from_fn(192, 100, |x, _| image::Luma([if x < 96 { 0 } else { 128 }])).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let picture = get("image/png", png.get_ref(), &url);
        assert_eq!((&*picture.kind, &picture.body[..4], picture.body.len()), ("image/vnd.wap.wbmp", &[0, 0, 96, 50][..], 4 + 12 * 50));
        assert!(picture.body[4 + 24..4 + 30] == [0; 6] && (20..28).contains(&picture.body[4 + 30..4 + 36].iter().map(|b| b.count_ones()).sum::<u32>()));
        assert_eq!(get("image/png", b"x", &url).code, 415);
        // what the program's file says about its address
        let at = |path: &str| url.join(path).unwrap();
        let program = get("text/plain", b"MIDlet-Name: a\r\nMIDlet-Jar-URL: https://example.org/b.jar\r\nX: y", &at("a.jad"));
        assert_eq!((&*program.kind, &*program.body), ("text/vnd.sun.j2me.app-descriptor", &b"MIDlet-Name: a\r\nMIDlet-Jar-URL: http://example.org:443/b.jar\r\nX: y"[..]));
        assert_eq!(get("application/octet-stream", b"PK", &at("a.jar")).kind, "application/java-archive");
        assert_eq!(get("audio/midi", b"MThd", &url).body, b"MThd");
        // a deck that has moved, and one in another alphabet
        let deck = |kind, body: &[u8]| wml::show(&get(kind, body, &url).body).unwrap();
        assert_eq!(deck("text/vnd.wap.wml", b"<wml><card><p><a href='b.wml'>x</a><a href='#c'>y</a><a href='https://z.com/'>z</a></p></card></wml>"),
            "<wml><card><p><a href=\"http://example.org:443/a/b.wml\">x</a><a href=\"#c\">y</a><a href=\"http://z.com:443/\">z</a></p></card></wml>");
        assert!(deck("text/vnd.wap.wml", b"<?xml version='1.0' encoding='windows-1251'?><wml><card><p>\xCF\xF0</p></card></wml>").contains("<p>Пр</p>"));
        // one that is too long for the phone can still be read
        let long = format!("<wml><card><p>{}</p></card></wml>", "word ".repeat(1000));
        assert!(deck("text/vnd.wap.wml", long.as_bytes()).contains("More"));
        assert!(deck("text/plain", b"a <b>\nc").contains("a &lt;b&gt;<br/>c"));
        assert_eq!(real(Url::parse(&alias(&url)).unwrap()), url);
    }
}
