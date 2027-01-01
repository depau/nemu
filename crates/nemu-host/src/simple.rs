//! A page of today's web as one that an old browser reads well: [`read`] finds what is in it, [`write`] makes HTML of
//! that, in parts. `wap/pages.rs` makes WML of a [`Document`]. Nothing here opens an address or runs a script.
//!
//! Pages are not trusted. What is too much is left out, and the rest is shown.
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::time::{Duration, Instant};

use encoding_rs::Encoding;
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{states::RawKind, BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts};
use html5ever::LocalName;
use url::Url;

/// How deep elements go, and with them the recursion here.
const DEPTH: usize = 256;
/// Tags, and texts between them.
const TOKENS: usize = 200_000;
const PICTURES: usize = 32;
const TIME: Duration = Duration::from_secs(1);
/// The longest address, name or value in a tag.
const VALUE: usize = 2000;
/// Bytes of HTML in a part. The browser of the 2700 also opens 32 KiB, but slowly.
const PART: usize = 8000;
/// A form is in one part, or the browser would send only a piece of it.
const FORM: usize = 16_000;
const PARTS: usize = 64;
/// A page that says that it is for phones is believed up to here: many say so that are for today's phones.
const MOBILE: usize = 32 * 1024;
/// The largest picture, to the phone and from the web.
const SHOWN: (u32, u32) = (220, 180);
const PIXELS: u32 = 4096;
const PIXEL_BYTES: u64 = 48 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    Main, Division, Paragraph, Heading(u8), List(bool), Item, Table, Row, Cell(bool), Pre, Break,
    Inline, Link, Strong, Emphasis, Picture,
    Form, Field, Select, Option, Textarea,
}

impl Kind {
    fn of(name: &str) -> Self {
        match name {
            "main" => Kind::Main,
            "div" | "section" | "article" | "header" | "figure" | "figcaption" | "dl" | "dt" | "dd" | "blockquote" | "address" | "details" | "summary"
                | "fieldset" | "legend" | "caption" | "center" => Kind::Division,
            "p" => Kind::Paragraph,
            "h1" => Kind::Heading(1), "h2" => Kind::Heading(2), "h3" | "h4" | "h5" | "h6" => Kind::Heading(3),
            "ul" => Kind::List(false), "ol" => Kind::List(true), "li" => Kind::Item,
            "table" => Kind::Table, "tr" => Kind::Row, "td" => Kind::Cell(false), "th" => Kind::Cell(true),
            "pre" => Kind::Pre, "br" | "hr" => Kind::Break,
            "a" => Kind::Link, "b" | "strong" => Kind::Strong, "i" | "em" => Kind::Emphasis, "img" => Kind::Picture,
            "form" => Kind::Form, "input" | "button" => Kind::Field, "select" => Kind::Select, "option" => Kind::Option, "textarea" => Kind::Textarea,
            _ => Kind::Inline,
        }
    }

    /// Does it begin on a line of its own?
    pub(crate) fn is_block(self) -> bool {
        matches!(self, Kind::Main | Kind::Division | Kind::Paragraph | Kind::Heading(_) | Kind::List(_) | Kind::Item | Kind::Table | Kind::Row | Kind::Pre | Kind::Form)
    }

    fn keeps(self, attribute: &str) -> bool {
        attribute == "id" || match self {
            Kind::Link => matches!(attribute, "href" | "name"),
            Kind::Picture => matches!(attribute, "src" | "alt"),
            Kind::Form => matches!(attribute, "action" | "method" | "enctype"),
            Kind::Field => matches!(attribute, "type" | "name" | "value" | "checked" | "disabled" | "readonly" | "maxlength"),
            Kind::Select => matches!(attribute, "name" | "multiple" | "disabled"),
            Kind::Option => matches!(attribute, "value" | "selected" | "disabled"),
            Kind::Textarea => matches!(attribute, "name" | "disabled" | "readonly"),
            _ => false,
        }
    }
}

pub(crate) type Attributes = Vec<(LocalName, String)>;

#[derive(Debug)]
pub(crate) enum Block {
    Text(String),
    Element { kind: Kind, attributes: Attributes, children: Vec<Block> },
}

pub(crate) struct Document {
    pub title: String,
    pub url: Url,
    pub base: Url,
    pub blocks: Vec<Block>,
    /// The places in pages that links on this one name.
    targets: HashSet<String>,
}

pub(crate) struct Written {
    pub parts: Vec<Vec<u8>>,
    /// In which part a place is.
    pub anchors: HashMap<String, usize>,
}

fn attribute<'a>(tag: &'a Tag, name: &str) -> Option<&'a str> {
    tag.attrs.iter().find(|a| &*a.name.local == name).map(|a| a.value.as_ref())
}

pub(crate) fn value<'a>(attributes: &'a Attributes, name: &str) -> Option<&'a str> {
    attributes.iter().find(|(n, _)| &**n == name).map(|(_, v)| v.as_str())
}

fn charset(content_type: &str) -> Option<&'static Encoding> {
    content_type.split(';').skip(1).find_map(|s| {
        let (key, value) = s.trim().split_once('=')?;
        key.eq_ignore_ascii_case("charset").then(|| Encoding::for_label(value.trim().trim_matches(['\'', '"']).as_bytes())).flatten()
    })
}

#[derive(Default)]
struct Meta(RefCell<Option<&'static Encoding>>);

impl TokenSink for Meta {
    type Handle = ();
    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        if let Token::TagToken(tag) = token {
            if &*tag.name == "meta" && self.0.borrow().is_none() {
                *self.0.borrow_mut() = attribute(&tag, "charset").and_then(|s| Encoding::for_label(s.as_bytes()))
                    .or_else(|| attribute(&tag, "http-equiv").filter(|s| s.eq_ignore_ascii_case("content-type")).and(attribute(&tag, "content")).and_then(charset));
            }
        }
        TokenSinkResult::Continue
    }
}

pub(crate) fn decode<'a>(bytes: &'a [u8], content_type: &str) -> Cow<'a, str> {
    let declared = || {
        let tokenizer = Tokenizer::new(Meta::default(), TokenizerOpts::default());
        let queue = BufferQueue::default();
        queue.push_back(StrTendril::from(&*String::from_utf8_lossy(&bytes[..bytes.len().min(4096)])));
        let _ = tokenizer.feed(&queue);
        tokenizer.sink.0.take()
    };
    let encoding = charset(content_type).or_else(declared)
        .unwrap_or_else(|| if std::str::from_utf8(bytes).is_ok() { encoding_rs::UTF_8 } else { encoding_rs::WINDOWS_1252 });
    // a byte order mark counts more
    encoding.decode(bytes).0
}

struct Frame {
    name: LocalName,
    kind: Kind,
    attributes: Attributes,
    children: Vec<Block>,
    hidden: bool,
}

#[derive(Default)]
struct Building {
    /// The first one is the page.
    stack: Vec<Frame>,
    title: String,
    base: Option<String>,
    targets: HashSet<String>,
    tokens: usize,
    pictures: usize,
    any_tag: bool,
    /// Its kind of document is for old phones.
    old: bool,
    /// It says that phones can read it.
    friendly: bool,
}

pub(crate) fn is_blank(block: &Block) -> bool {
    matches!(block, Block::Text(text) if text.trim().is_empty())
}

fn text_of(blocks: &[Block], out: &mut String) {
    for block in blocks {
        match block {
            Block::Text(text) => out.push_str(text),
            Block::Element { children, .. } => text_of(children, out),
        }
    }
}

impl Building {
    fn close(&mut self) {
        let Some(mut frame) = self.stack.pop() else { return };
        let Some(parent) = self.stack.last_mut().filter(|_| !frame.hidden) else { return };
        if &*frame.name == "button" {
            if value(&frame.attributes, "type").is_none() { frame.attributes.push(("type".into(), "submit".into())); }
            let mut label = String::new();
            text_of(&frame.children, &mut label);
            // the browser shows the value, not what is in the button
            if !label.trim().is_empty() {
                frame.attributes.retain(|(n, _)| &**n != "value");
                frame.attributes.push(("value".into(), label.split_whitespace().collect::<Vec<_>>().join(" ")));
            }
            frame.children.clear();
        }
        let named = value(&frame.attributes, "id").is_some() || frame.kind == Kind::Link && value(&frame.attributes, "name").is_some();
        let can_be_empty = matches!(frame.kind, Kind::Cell(_) | Kind::Picture | Kind::Break | Kind::Field | Kind::Select | Kind::Option | Kind::Textarea);
        if !named {
            if frame.kind == Kind::Inline { return parent.children.append(&mut frame.children); }
            if !can_be_empty && frame.children.iter().all(is_blank) {
                if !frame.children.is_empty() { parent.children.push(Block::Text(" ".into())); }
                return;
            }
            // Pages nest boxes a lot. One in another one is one.
            if frame.kind == Kind::Division {
                let mut contents = frame.children.iter().enumerate().filter(|(_, b)| !is_blank(b));
                if let (Some((at, Block::Element { kind, .. })), None) = (contents.next(), contents.next()) {
                    if kind.is_block() && *kind != Kind::Item { return parent.children.push(frame.children.swap_remove(at)); }
                }
            }
        }
        parent.children.push(Block::Element { kind: frame.kind, attributes: frame.attributes, children: frame.children });
    }

    /// Close the innermost element of these names, and what is in it. One of `limits` around here protects what is outside.
    fn close_any(&mut self, names: &[&str], limits: &[&str]) {
        let at = self.stack.iter().rposition(|f| names.contains(&&*f.name) || limits.contains(&&*f.name));
        if let Some(at) = at.filter(|at| names.contains(&&*self.stack[*at].name)) {
            while self.stack.len() > at { self.close(); }
        }
    }

    fn text(&mut self, text: &str) {
        let in_picture = self.stack.iter().any(|f| &*f.name == "svg");
        let Some(frame) = self.stack.last_mut() else { return };
        if &*frame.name == "title" && !in_picture && self.title.len() < 200 { self.title.extend(text.chars().take(200)); }
        if frame.hidden { return; }
        if let Some(Block::Text(last)) = frame.children.last_mut() { last.push_str(text); } else { frame.children.push(Block::Text(text.to_owned())); }
    }

    fn open(&mut self, tag: &Tag) -> TokenSinkResult<()> {
        let name = &*tag.name;
        self.any_tag = true;
        match name {
            "meta" => self.friendly |= attribute(tag, "name").is_some_and(|s| s.eq_ignore_ascii_case("handheldfriendly")) && attribute(tag, "content").is_some_and(|s| s.eq_ignore_ascii_case("true")),
            "base" if self.base.is_none() => self.base = attribute(tag, "href").map(str::to_owned),
            _ => {}
        }
        let kind = Kind::of(name);
        // end tags that HTML lets out
        match name {
            "li" => self.close_any(&["li"], &["ul", "ol"]),
            "dt" | "dd" => self.close_any(&["dt", "dd"], &["dl"]),
            "tr" => self.close_any(&["tr"], &["table"]),
            "td" | "th" => self.close_any(&["td", "th"], &["tr", "table"]),
            "option" => self.close_any(&["option"], &["select"]),
            "a" => self.close_any(&["a"], &["td", "th", "table"]),
            "meta" | "title" | "link" | "script" | "style" | "base" | "noscript" | "template" => {}
            _ => self.close_any(&["head"], &["body", "svg"]),
        }
        if kind.is_block() { self.close_any(&["p"], &["div", "li", "dd", "td", "th", "table", "button"]); }

        let Some(parent) = self.stack.last_mut() else { return TokenSinkResult::Continue };
        // A menu that opens without a script, as the languages of Wikipedia: it stays closed.
        if parent.kind == Kind::Division && name == "input" && attribute(tag, "aria-haspopup") == Some("true") && attribute(tag, "checked").is_none() { parent.hidden = true; }
        let style: String = attribute(tag, "style").unwrap_or_default().split_ascii_whitespace().collect::<String>().to_ascii_lowercase();
        let mut hidden = parent.hidden
            || matches!(name, "head" | "title" | "script" | "style" | "template" | "svg" | "canvas" | "iframe" | "object" | "embed" | "audio" | "video" | "nav" | "aside" | "footer")
            || matches!(attribute(tag, "role"), Some("navigation" | "banner" | "contentinfo" | "toolbar"))
            || attribute(tag, "hidden").is_some() || attribute(tag, "aria-hidden") == Some("true")
            || style.contains("display:none") || style.contains("visibility:hidden")
            // the eyes of advertisers
            || kind == Kind::Picture && ["width", "height"].iter().any(|n| matches!(attribute(tag, n), Some("0" | "1")))
            // without a form, only a script would use it
            || matches!(kind, Kind::Field | Kind::Select | Kind::Textarea) && !self.stack.iter().any(|f| f.kind == Kind::Form);
        let mut attributes: Attributes = tag.attrs.iter().filter(|a| !hidden && a.value.len() <= VALUE && kind.keeps(&a.name.local))
            .map(|a| (a.name.local.clone(), a.value.to_string())).collect();
        if !hidden && kind == Kind::Picture {
            // Often the address is only for a script, or the smallest one is the first of several.
            let first = attribute(tag, "srcset").and_then(|s| s.split_ascii_whitespace().next()).map(|s| s.trim_end_matches(','));
            if let Some(better) = [attribute(tag, "data-src"), first].into_iter().flatten().find(|s| s.len() <= VALUE && !s.starts_with("data:")) {
                attributes.retain(|(n, _)| &**n != "src");
                attributes.push(("src".into(), better.into()));
            }
            self.pictures += 1;
            if self.pictures > PICTURES { attributes.retain(|(n, _)| &**n != "src"); }
        }
        if !hidden && kind == Kind::Link {
            if let Some((_, place)) = attribute(tag, "href").and_then(|h| h.split_once('#')) { self.targets.insert(plain(place)); }
        }
        let raw = match name {
            "script" => Some(RawKind::ScriptData),
            "style" | "iframe" => Some(RawKind::Rawtext),
            "title" | "textarea" => Some(RawKind::Rcdata),
            _ => None,
        };
        let empty = matches!(name, "area" | "base" | "br" | "col" | "embed" | "hr" | "img" | "input" | "link" | "meta" | "param" | "source" | "track" | "wbr");
        // What is deeper is left out, but its end tags must not close what is outside.
        hidden |= self.stack.len() >= DEPTH;
        self.stack.push(Frame { name: tag.name.clone(), kind, attributes, children: vec![], hidden });
        if empty || tag.self_closing && raw.is_none() { self.close(); }
        raw.map_or(TokenSinkResult::Continue, TokenSinkResult::RawData)
    }
}

struct Reader(RefCell<Building>);

impl TokenSink for Reader {
    type Handle = ();
    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        let mut page = self.0.borrow_mut();
        page.tokens += 1;
        match token {
            Token::DoctypeToken(d) => page.old |= d.public_id.is_some_and(|id| {
                let id = id.to_ascii_lowercase();
                id.contains("xhtml mobile") || id.contains("xhtml basic")
            }),
            Token::CharacterTokens(text) => page.text(&text),
            Token::TagToken(tag) if tag.kind == TagKind::StartTag => return page.open(&tag),
            Token::TagToken(tag) => {
                let cell = matches!(&*tag.name, "td" | "th" | "tr" | "tbody" | "thead" | "tfoot" | "table");
                page.close_any(&[&*tag.name], if cell { &["table"] } else { &["td", "th"] });
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

/// What follows the `#` of an address, without its `%20`.
pub(crate) fn plain(place: &str) -> String {
    url::form_urlencoded::parse(place.replace('+', "%2B").as_bytes()).next().map_or(String::new(), |(name, _)| name.into_owned())
}

pub(crate) fn address(base: &Url, target: &str) -> Option<Url> {
    base.join(target.trim()).ok().filter(|u| matches!(u.scheme(), "http" | "https") && u.username().is_empty() && u.password().is_none())
}

pub(crate) fn picture_address(doc: &Document, attributes: &Attributes) -> Option<Url> {
    // Nemu cannot draw SVG, and a script would replace the others.
    let usable = |u: &Url| !u.path().ends_with(".svg") && !u.path().contains("placeholder");
    value(attributes, "src").and_then(|s| address(&doc.base, s)).filter(usable)
}

fn take_main(blocks: &mut [Block]) -> Option<Vec<Block>> {
    blocks.iter_mut().find_map(|block| match block {
        Block::Element { kind: Kind::Main, children, .. } => Some(std::mem::take(children)),
        Block::Element { children, .. } => take_main(children),
        Block::Text(_) => None,
    })
}

/// None: leave it as it is. It is for old phones already, or it is not HTML, whatever its server says.
pub(crate) fn read(bytes: &[u8], content_type: &str, url: &Url) -> Option<Document> {
    let (doc, change) = parse(bytes, content_type, url);
    change.then_some(doc)
}

/// Also whether it needs to be changed for an old browser of HTML.
pub(crate) fn parse(bytes: &[u8], content_type: &str, url: &Url) -> (Document, bool) {
    let began = Instant::now();
    let text = decode(bytes, content_type);
    let page = Frame { name: "".into(), kind: Kind::Main, attributes: vec![], children: vec![], hidden: false };
    let tokenizer = Tokenizer::new(Reader(RefCell::new(Building { stack: vec![page], ..Building::default() })), TokenizerOpts::default());
    let queue = BufferQueue::default();
    let mut rest = &*text;
    while !rest.is_empty() && began.elapsed() < TIME && tokenizer.sink.0.borrow().tokens < TOKENS {
        let (now, later) = rest.split_at(rest.floor_char_boundary(4096));
        queue.push_back(StrTendril::from(now));
        let _ = tokenizer.feed(&queue);
        rest = later;
    }
    tokenizer.end();
    let mut built = tokenizer.sink.0.into_inner();
    let change = !built.old && built.any_tag && !(built.friendly && bytes.len() <= MOBILE);
    while built.stack.len() > 1 { built.close(); }
    let mut blocks = built.stack.pop().map_or(vec![], |page| page.children);
    let blocks = take_main(&mut blocks).unwrap_or(blocks);
    let base = built.base.and_then(|b| address(url, &b)).unwrap_or_else(|| url.clone());
    (Document { title: built.title.trim().to_owned(), url: url.clone(), base, blocks, targets: built.targets }, change)
}

fn escape_into(c: char, out: &mut String) {
    match c {
        '&' => out.push_str("&amp;"),
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        '"' => out.push_str("&quot;"),
        _ => out.push(c),
    }
}

pub(crate) fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    s.chars().for_each(|c| escape_into(c, &mut out));
    out
}

#[derive(Debug, PartialEq)]
enum Full {
    /// This element does not fit into a part.
    Element,
    /// There are too many parts.
    Page,
}

/// The elements that are open are closed at the end of a part, and opened again in the next one.
struct Writer<'a, F> {
    doc: &'a Document,
    rewrite: &'a mut F,
    part: String,
    parts: Vec<String>,
    open: Vec<(String, &'static str)>,
    /// The bytes that open them again, and that close them.
    around: (usize, usize),
    anchors: HashMap<String, usize>,
    in_form: bool,
}

impl<F: FnMut(&Url, Kind) -> Option<String>> Writer<'_, F> {
    fn begin(&mut self, start: String, end: &'static str) {
        self.part.push_str(&start);
        self.around = (self.around.0 + start.len(), self.around.1 + end.len());
        self.open.push((start, end));
    }

    fn end(&mut self) {
        let Some((start, end)) = self.open.pop() else { return };
        self.part.push_str(end);
        self.around = (self.around.0 - start.len(), self.around.1 - end.len());
    }

    fn room(&mut self, n: usize) -> Result<(), Full> {
        let (starts, ends) = self.around;
        if self.part.len() + ends + n <= if self.in_form { FORM } else { PART } { return Ok(()); }
        if self.in_form || starts + ends + n > PART { return Err(Full::Element); }
        self.split()
    }

    fn split(&mut self) -> Result<(), Full> {
        if self.parts.len() + 1 == PARTS { return Err(Full::Page); }
        self.open.iter().rev().for_each(|(_, end)| self.part.push_str(end));
        self.parts.push(std::mem::take(&mut self.part));
        self.open.iter().for_each(|(start, _)| self.part.push_str(start));
        Ok(())
    }

    fn text(&mut self, text: &str, pre: bool) -> Result<(), Full> {
        let mut space = self.part.ends_with(char::is_whitespace);
        let mut begins = space || self.part.ends_with('>');
        for c in text.chars() {
            if pre || !c.is_whitespace() {
                // so that most words stay whole
                self.room(if begins { 40 } else { 6 })?;
                escape_into(c, &mut self.part);
                (space, begins) = (false, pre && c.is_whitespace());
            } else if !space {
                self.room(6)?;
                self.part.push(' ');
                (space, begins) = (true, true);
            }
        }
        Ok(())
    }

    fn element(&mut self, start: String, end: &'static str, children: &[Block], pre: bool) -> Result<(), Full> {
        let (starts, ends) = self.around;
        // Without this one, there is room for the rest.
        if !self.in_form && starts + ends + start.len() + end.len() > PART / 2 { return self.blocks(children, pre); }
        self.room(start.len() + end.len())?;
        if end.is_empty() {
            self.part.push_str(&start);
            return Ok(());
        }
        self.begin(start, end);
        self.blocks(children, pre)?;
        self.end();
        Ok(())
    }

    fn form(&mut self, attributes: &Attributes, children: &[Block], pre: bool) -> Result<(), Full> {
        let target = value(attributes, "action").filter(|a| !a.is_empty());
        let to = target.map_or_else(|| Some(self.doc.url.clone()), |a| address(&self.doc.base, a)).and_then(|mut url| {
            url.set_fragment(None);
            (self.rewrite)(&url, Kind::Form)
        });
        if let Some(to) = to {
            let mut start = format!("<form action=\"{}\"", escape(&to));
            if value(attributes, "method").is_some_and(|m| m.eq_ignore_ascii_case("post")) { start.push_str(" method=\"post\""); }
            if value(attributes, "enctype").is_some_and(|m| m.eq_ignore_ascii_case("multipart/form-data")) { start.push_str(" enctype=\"multipart/form-data\""); }
            start.push('>');
            let mut form = Writer { doc: self.doc, rewrite: &mut *self.rewrite, part: String::new(), parts: vec![], open: vec![], around: (0, 0), anchors: HashMap::new(), in_form: true };
            if form.element(start, "</form>", children, pre).is_ok() {
                let (part, anchors) = (form.part, form.anchors);
                if self.part.len() + part.len() > PART { self.split()?; }
                self.part.push_str(&part);
                self.anchors.extend(anchors.into_keys().map(|a| (a, self.parts.len())));
                return Ok(());
            }
        }
        // Some pages are one form as a whole. They can still be read.
        self.text("[This form does not work here.]", false)?;
        self.blocks(children, pre)
    }

    fn field(&mut self, attributes: &Attributes) -> Result<(), Full> {
        let kind = value(attributes, "type").unwrap_or("text").to_ascii_lowercase();
        let kind = match kind.as_str() {
            "hidden" | "password" | "submit" | "reset" | "checkbox" | "radio" => &*kind,
            "image" => "submit",
            // only scripts use it
            "button" => return Ok(()),
            "file" => return self.text("[Nemu cannot send files here.]", false),
            _ => "text",
        };
        let size = if matches!(kind, "text" | "password") { " size=\"16\"" } else { "" };
        let start = format!("<input type=\"{kind}\"{size}{}>", self.rest(attributes));
        self.element(start, "", &[], false)
    }

    /// The attributes that need no care.
    fn rest(&self, attributes: &Attributes) -> String {
        attributes.iter().filter(|(n, _)| !matches!(&**n, "id" | "type")).map(|(n, v)| format!(" {n}=\"{}\"", escape(v))).collect()
    }

    fn blocks(&mut self, blocks: &[Block], pre: bool) -> Result<(), Full> {
        for block in blocks {
            let (kind, attributes, children) = match block {
                Block::Text(text) => { self.text(text, pre)?; continue; }
                Block::Element { kind, attributes, children } => (*kind, attributes, children),
            };
            if let Some(name) = [value(attributes, "id"), value(attributes, "name").filter(|_| kind == Kind::Link)].into_iter().flatten().find(|n| self.doc.targets.contains(*n)) {
                let anchor = format!("<a name=\"{}\"></a>", escape(name));
                self.room(anchor.len())?;
                self.part.push_str(&anchor);
                self.anchors.entry(name.into()).or_insert(self.parts.len());
            }
            let (start, end) = match kind {
                Kind::Main | Kind::Inline | Kind::Table | Kind::Cell(false) => { self.blocks(children, pre)?; continue; }
                Kind::Division => ("<div>", "</div>"),
                Kind::Paragraph => ("<p>", "</p>"),
                // The first size fills the display with a few words.
                Kind::Heading(1) => ("<h2>", "</h2>"),
                Kind::Heading(2) => ("<h3>", "</h3>"),
                Kind::Heading(_) => ("<h4>", "</h4>"),
                Kind::List(false) => ("<ul>", "</ul>"),
                Kind::List(true) => ("<ol>", "</ol>"),
                Kind::Item => ("<li>", "</li>"),
                Kind::Pre => { self.element("<pre>".into(), "</pre>", children, true)?; continue; }
                Kind::Break => ("<br>", ""),
                Kind::Strong | Kind::Cell(true) => ("<b>", "</b>"),
                Kind::Emphasis => ("<i>", "</i>"),
                // The display is too narrow for columns.
                Kind::Row => {
                    let mut cells: Vec<&[Block]> = vec![];
                    for cell in children.chunks(1).filter(|c| !is_blank(&c[0])) {
                        if matches!(&cell[0], Block::Element { kind: Kind::Cell(_), children, .. } if children.iter().all(is_blank)) { continue; }
                        cells.push(cell);
                    }
                    if cells.is_empty() { continue; }
                    self.room(11)?;
                    self.begin("<div>".into(), "</div>");
                    for (i, cell) in cells.into_iter().enumerate() {
                        if i > 0 { self.text(" | ", false)?; }
                        self.blocks(cell, pre)?;
                    }
                    self.end();
                    continue;
                }
                Kind::Link => {
                    let to = value(attributes, "href").and_then(|h| address(&self.doc.base, h)).and_then(|u| (self.rewrite)(&u, kind));
                    match to {
                        Some(to) => self.element(format!("<a href=\"{}\">", escape(&to)), "</a>", children, pre)?,
                        None => self.blocks(children, pre)?,
                    }
                    continue;
                }
                Kind::Picture => {
                    let alt = value(attributes, "alt").unwrap_or_default();
                    match picture_address(self.doc, attributes).and_then(|u| (self.rewrite)(&u, kind)) {
                        Some(to) => self.element(format!("<img src=\"{}\" alt=\"{}\">", escape(&to), escape(alt)), "", &[], pre)?,
                        None => self.text(alt, false)?,
                    }
                    continue;
                }
                Kind::Form if self.in_form => { self.blocks(children, pre)?; continue; }
                Kind::Form => { self.form(attributes, children, pre)?; continue; }
                Kind::Field => { self.field(attributes)?; continue; }
                Kind::Select => { self.element(format!("<select{}>", self.rest(attributes)), "</select>", children, false)?; continue; }
                Kind::Option => { self.element(format!("<option{}>", self.rest(attributes)), "</option>", children, false)?; continue; }
                Kind::Textarea => { self.element(format!("<textarea rows=\"3\" cols=\"20\"{}>", self.rest(attributes)), "</textarea>", children, true)?; continue; }
            };
            self.element(start.into(), end, children, pre)?;
        }
        Ok(())
    }
}

/// `part` and a number are the address of a part. `rewrite` says how the phone reaches an address of the page, if it does.
pub(crate) fn write(doc: &Document, part: &str, rewrite: &mut impl FnMut(&Url, Kind) -> Option<String>) -> Written {
    let mut writer = Writer { doc, rewrite, part: String::new(), parts: vec![], open: vec![], around: (0, 0), anchors: HashMap::new(), in_form: false };
    if writer.blocks(&doc.blocks, false).is_err() {
        while !writer.open.is_empty() { writer.end(); }
        writer.part.push_str("<p>[The rest of this page is left out.]</p>");
    }
    let Writer { part: last, mut parts, anchors, .. } = writer;
    if !last.trim().is_empty() || parts.is_empty() { parts.push(last); }
    let (count, title) = (parts.len(), escape(&doc.title));
    let parts = parts.iter().enumerate().map(|(i, contents)| {
        let mut links = String::new();
        if count > 1 {
            links = format!("<p>Part {} of {count}", i + 1);
            if i > 0 { links.push_str(&format!(" | <a href=\"{part}/{}\">Previous</a>", i - 1)); }
            if i + 1 < count { links.push_str(&format!(" | <a href=\"{part}/{}\">Next</a>", i + 1)); }
            links.push_str("</p>");
        }
        format!("<!DOCTYPE html><html><head><meta http-equiv=\"Content-Type\" content=\"text/html; charset=utf-8\"><title>{title}</title></head><body>{links}{contents}{links}</body></html>").into_bytes()
    }).collect();
    Written { parts, anchors }
}

/// A picture that fits on the display, as JPEG. The first one if it moves.
pub(crate) fn picture(bytes: &[u8]) -> image::ImageResult<Vec<u8>> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 65).encode_image(&shrink(bytes, SHOWN)?)?;
    Ok(out)
}

/// A picture that is at most as large as `size`.
pub(crate) fn shrink(bytes: &[u8], size: (u32, u32)) -> image::ImageResult<image::RgbImage> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(PIXELS);
    limits.max_image_height = Some(PIXELS);
    limits.max_alloc = Some(PIXEL_BYTES);
    reader.limits(limits);
    let mut whole = reader.decode()?;
    if whole.width() > size.0 || whole.height() > size.1 { whole = whole.thumbnail(size.0, size.1); }
    // what is transparent is white, as the page is
    let mut small = whole.into_rgba8();
    for p in small.pixels_mut() {
        let a = u16::from(p[3]);
        for c in 0..3 { p[c] = ((u16::from(p[c]) * a + 255 * (255 - a)) / 255) as u8; }
    }
    Ok(image::DynamicImage::ImageRgba8(small).into_rgb8())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(html: &[u8], content_type: &str) -> Written {
        let doc = read(html, content_type, &Url::parse("https://example.org/dir/page").unwrap()).unwrap();
        write(&doc, "http://nemu:81/part/1", &mut |u, _| Some(u.to_string()))
    }

    fn body(html: &str) -> String {
        let parts = page(html.as_bytes(), "text/html").parts;
        assert_eq!(parts.len(), 1);
        let page = String::from_utf8(parts.into_iter().next().unwrap()).unwrap();
        page.split_once("<body>").unwrap().1.strip_suffix("</body></html>").unwrap().to_owned()
    }

    #[test]
    fn what_is_read_stays_and_what_is_run_or_hidden_goes() {
        let html = "<html><head><title>T &amp; X</title><style>p{color:red}</style><body><nav>MENU</nav><h1>News</h1><p>See <a href='../ok?a=1&amp;b=2'>this</a><p>and<script>document.write('BAD')</script><p hidden>BAD</p>\
            <p style='display: none'>BAD</p><ul><li>one<ul><li>inner</ul><li>two</ul><table><tr><th>A<td>red<tr><th>B<td><table><tr><td>x</table><td>blue</table><a href='javascript:alert(1)'>bad</a>";
        assert_eq!(body("<div>Language<input type=checkbox aria-haspopup=true><ul><li>Suomi</ul></div>x"), "x");
        assert_eq!(body(html), "<h2>News</h2><p>See <a href=\"https://example.org/ok?a=1&amp;b=2\">this</a></p><p>and</p><ul><li>one<ul><li>inner</li></ul></li><li>two</li></ul>\
            <div><b>A</b> | red</div><div><b>B</b> | <div>x</div> | blue</div>bad");
        assert!(String::from_utf8(page(html.as_bytes(), "text/html").parts.remove(0)).unwrap().contains("<title>T &amp; X</title>"));
    }

    #[test]
    fn forms_can_be_sent() {
        let html = "<input name='outside'><form method=post><input id=q name=q value='&quot;x&quot;'><input type=hidden name=key value=42><input type=search name=s>\
            <select name=n><option value=1 selected>One<option>Two</select><textarea name=t>A &amp; B</textarea><button type=button>Script</button><button><span>Find</span></button></form>";
        assert_eq!(body(html), "<form action=\"https://example.org/dir/page\" method=\"post\"><input type=\"text\" size=\"16\" name=\"q\" value=\"&quot;x&quot;\"><input type=\"hidden\" name=\"key\" value=\"42\">\
            <input type=\"text\" size=\"16\" name=\"s\"><select name=\"n\"><option value=\"1\" selected=\"\">One</option><option>Two</option></select>\
            <textarea rows=\"3\" cols=\"20\" name=\"t\">A &amp; B</textarea><input type=\"submit\" value=\"Find\"></form>");
        // the text of a page that is one large form can still be read
        let large = page(format!("<form><h1>News</h1>{}</form>", "<p>word</p>".repeat(5000)).as_bytes(), "text/html");
        assert!(large.parts.len() > 1 && String::from_utf8_lossy(&large.parts[0]).contains("does not work here.]<h2>News</h2>"));
    }

    #[test]
    fn characters_come_out_right() {
        for (html, content_type) in [
            (&b"<meta charset=windows-1252><p>Caf\xe9 \x93x\x94</p>"[..], "text/html"),
            (b"<p>Caf\xe9 \x93x\x94</p>", "text/html"),
            (b"<p>Caf\xe9 \x93x\x94</p>", "text/html; charset=iso-8859-1"),
            ("<p>Café “x”</p>".as_bytes(), "text/html"),
        ] {
            assert!(String::from_utf8(page(html, content_type).parts.remove(0)).unwrap().contains("<p>Café “x”</p>"));
        }
    }

    #[test]
    fn pictures_have_the_address_that_is_not_for_a_script() {
        assert_eq!(body("<img src='data:x' data-src='/a.jpg' alt=A><img src=b.png srcset='c.png 240w, d.png 480w'><img src='data:x' alt=E><img src=x.svg alt=F><img src=eye.gif width=1>"),
            "<img src=\"https://example.org/a.jpg\" alt=\"A\"><img src=\"https://example.org/dir/c.png\" alt=\"\">EF");
    }

    #[test]
    fn pages_for_old_phones_and_what_is_no_page_stay() {
        let url = Url::parse("http://example.org/").unwrap();
        let friendly = "<meta name=HandheldFriendly content=true><p>x</p>";
        for html in ["<!DOCTYPE html PUBLIC '-//WAPFORUM//DTD XHTML Mobile 1.0//EN' 'x'><p>x</p>", friendly, "score=1<2"] {
            assert!(read(html.as_bytes(), "text/html", &url).is_none());
        }
        assert!(read((friendly.to_owned() + &" ".repeat(MOBILE)).as_bytes(), "text/html", &url).is_some());
    }

    #[test]
    fn long_pages_are_split_between_words_and_places_are_found() {
        let html = format!("<a href='#the%20end'>End</a><div id=other><ul><li>{}</ul></div><p id='the end'>End</p>", "café &amp; text ".repeat(3000));
        let written = page(html.as_bytes(), "text/html");
        let parts: Vec<_> = written.parts.iter().map(|p| std::str::from_utf8(p).unwrap()).collect();
        assert_eq!(written.anchors, HashMap::from([("the end".into(), parts.len() - 1)]));
        for (i, part) in parts.iter().enumerate() {
            assert!(part.len() < PART + 400);
            assert_eq!((part.matches("<li>").count(), part.matches("</li></ul>").count()), (1, 1));
            assert_eq!((part.contains("Previous"), part.contains("Next")), (i > 0, i + 1 < parts.len()));
            assert!(!part.contains("caf<") && !part.contains("tex<"));
        }
    }

    #[test]
    fn hostile_pages_are_cut() {
        for html in ["<div>".repeat(1_000), "<b>x".repeat(1_000), "<ul><li>x".repeat(1_000), "<form><p>x".repeat(1_000), "<table><tr><td>x".repeat(1_000),
            format!("<a {}>x", (0..1_000).map(|i| format!("a{i} ")).collect::<String>()), format!("<b>{}</b>", "&amp;".repeat(20_000)), format!("<a href='{}'>x</a>", "&amp;".repeat(1000)).repeat(200)] {
            let began = Instant::now();
            let doc = read(html.as_bytes(), "text/html", &Url::parse("http://example.org/").unwrap());
            let parts = doc.map_or(vec![], |d| write(&d, "", &mut |u, _| Some(u.to_string())).parts);
            assert!(parts.len() <= PARTS && parts.iter().all(|p| p.len() < PART + FORM), "{}", &html[..20]);
            assert!(began.elapsed() < TIME * 10);
        }
    }

    #[test]
    fn pictures_fit_and_are_not_made_larger() {
        let png = |w, h| {
            let mut out = Cursor::new(vec![]);
            image::RgbaImage::from_pixel(w, h, image::Rgba([9, 9, 9, 0])).write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        let shown = |bytes: &[u8]| image::load_from_memory(&picture(bytes).unwrap()).unwrap().into_rgb8();
        assert_eq!(shown(&png(880, 600)).dimensions(), (220, 150));
        assert_eq!((shown(&png(16, 16)).dimensions(), shown(&png(16, 16))[(3, 3)].0), ((16, 16), [255; 3]));
        // Only its header says that it is large.
        assert!(picture(b"GIF89a\x60\xEA\x60\xEA\0\0\0;").is_err());
        let mut large = png(1, 1);
        large[16..24].copy_from_slice(&[0, 0, 0x0F, 0xFF, 0, 0, 0x0F, 0xFF]);
        assert!(picture(&large).is_err());
    }
}
