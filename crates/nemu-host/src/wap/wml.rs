//! WML for phones of WAP 1.x, which read it only as WBXML: an encoder, and a compiler for decks as text.
//!
//! The tokens are from WAP-191 (WML 1.3) and WAP-192 (WBXML 1.3). What only WML 1.2 and later have is left out, as the
//! phones here are from before. There is no string table: names without a token are dropped, as no browser of then knows
//! them.
use std::cell::RefCell;

use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts};

const END: u8 = 0x01;
const ENTITY: u8 = 0x02;
const STRING: u8 = 0x03;
/// A variable, by what is done to its value: URL escaped, unescaped, as it is.
pub(super) const ESCAPED: u8 = 0x40;
const UNESCAPED: u8 = 0x41;
pub(super) const AS_IS: u8 = 0x42;
const CONTENT: u8 = 0x40;
const ATTRIBUTES: u8 = 0x80;
/// How deep elements go. What is deeper is left out.
const DEPTH: usize = 64;
/// No phone takes a deck of this size. The time for a hostile one grows with its square.
const SOURCE: usize = 64 << 10;

const TAGS: &[(&str, u8)] = &[
    ("a", 0x1C), ("td", 0x1D), ("tr", 0x1E), ("table", 0x1F), ("p", 0x20), ("postfield", 0x21), ("anchor", 0x22), ("access", 0x23),
    ("b", 0x24), ("big", 0x25), ("br", 0x26), ("card", 0x27), ("do", 0x28), ("em", 0x29), ("fieldset", 0x2A), ("go", 0x2B), ("head", 0x2C),
    ("i", 0x2D), ("img", 0x2E), ("input", 0x2F), ("meta", 0x30), ("noop", 0x31), ("prev", 0x32), ("onevent", 0x33), ("optgroup", 0x34),
    ("option", 0x35), ("refresh", 0x36), ("select", 0x37), ("small", 0x38), ("strong", 0x39), ("template", 0x3B), ("timer", 0x3C),
    ("u", 0x3D), ("setvar", 0x3E), ("wml", 0x3F),
];

/// Names with the beginning of their value. Longer ones come first.
const ATTRIBUTE_STARTS: &[(&str, &str, u8)] = &[
    ("accept-charset", "", 0x05), ("align", "bottom", 0x06), ("align", "center", 0x07), ("align", "left", 0x08), ("align", "middle", 0x09),
    ("align", "right", 0x0A), ("align", "top", 0x0B), ("align", "", 0x52), ("alt", "", 0x0C), ("content", "", 0x0D), ("domain", "", 0x0F),
    ("emptyok", "false", 0x10), ("emptyok", "true", 0x11), ("format", "", 0x12), ("height", "", 0x13), ("hspace", "", 0x14),
    ("ivalue", "", 0x15), ("iname", "", 0x16), ("label", "", 0x18), ("localsrc", "", 0x19), ("maxlength", "", 0x1A), ("method", "get", 0x1B),
    ("method", "post", 0x1C), ("mode", "nowrap", 0x1D), ("mode", "wrap", 0x1E), ("multiple", "false", 0x1F), ("multiple", "true", 0x20),
    ("name", "", 0x21), ("newcontext", "false", 0x22), ("newcontext", "true", 0x23), ("onpick", "", 0x24), ("onenterbackward", "", 0x25),
    ("onenterforward", "", 0x26), ("ontimer", "", 0x27), ("optional", "false", 0x28), ("optional", "true", 0x29), ("path", "", 0x2A),
    ("scheme", "", 0x2E), ("sendreferer", "false", 0x2F), ("sendreferer", "true", 0x30), ("size", "", 0x31), ("src", "http://", 0x58),
    ("src", "https://", 0x59), ("src", "", 0x32), ("ordered", "true", 0x33), ("ordered", "false", 0x34), ("tabindex", "", 0x35),
    ("title", "", 0x36), ("type", "accept", 0x38), ("type", "delete", 0x39), ("type", "help", 0x3A), ("type", "password", 0x3B),
    ("type", "onpick", 0x3C), ("type", "onenterbackward", 0x3D), ("type", "onenterforward", 0x3E), ("type", "ontimer", 0x3F),
    ("type", "options", 0x45), ("type", "prev", 0x46), ("type", "reset", 0x47), ("type", "text", 0x48), ("type", "vnd.", 0x49),
    ("type", "", 0x37), ("href", "http://", 0x4B), ("href", "https://", 0x4C), ("href", "", 0x4A), ("value", "", 0x4D), ("vspace", "", 0x4E),
    ("width", "", 0x4F), ("xml:lang", "", 0x50), ("columns", "", 0x53), ("class", "", 0x54), ("id", "", 0x55), ("forua", "false", 0x56),
    ("forua", "true", 0x57), ("http-equiv", "", 0x5A),
];

/// What often is in an address.
const ADDRESS_PARTS: &[(&str, u8)] = &[(".com/", 0x85), (".edu/", 0x86), (".net/", 0x87), (".org/", 0x88)];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Charset {
    Utf8,
    Latin1,
    Ascii,
}

impl Charset {
    /// Its number at IANA, which WSP and WBXML use.
    fn number(self) -> u8 {
        match self { Charset::Utf8 => 106, Charset::Latin1 => 4, Charset::Ascii => 3 }
    }
}

/// A deck that grows. The caller ends what it began.
pub(super) struct Encoder {
    out: Vec<u8>,
    charset: Charset,
    in_string: bool,
}

impl Encoder {
    pub(super) fn new(charset: Charset) -> Self {
        // WBXML 1.1, WML 1.1, and no string table
        Encoder { out: vec![0x01, 0x04, charset.number(), 0], charset, in_string: false }
    }

    /// Only a piece of a deck, for [`Encoder::piece`].
    pub(super) fn part(charset: Charset) -> Self {
        Encoder { out: vec![], charset, in_string: false }
    }

    pub(super) fn piece(&mut self, piece: Encoder) { self.raw(&piece.finish()); }

    /// What [`Encoder::finish`] gave for a piece.
    pub(super) fn raw(&mut self, piece: &[u8]) {
        self.close_string();
        self.out.extend(piece);
    }

    pub(super) fn finish(mut self) -> Vec<u8> {
        self.close_string();
        self.out
    }

    /// With the end of a string that is still open.
    pub(super) fn len(&self) -> usize { self.out.len() + usize::from(self.in_string) }

    fn close_string(&mut self) {
        if std::mem::take(&mut self.in_string) { self.out.push(0); }
    }

    fn token(&mut self, token: u8) {
        self.close_string();
        self.out.push(token);
    }

    pub(super) fn char(&mut self, c: char) {
        let fits = match self.charset { Charset::Utf8 => true, Charset::Latin1 => u32::from(c) < 256, Charset::Ascii => c.is_ascii() };
        if c == '\0' { return; }
        if !fits {
            self.token(ENTITY);
            return nemu_gsm::mms::uint(&mut self.out, c as usize);
        }
        if !self.in_string { self.token(STRING); }
        self.in_string = true;
        if self.charset == Charset::Utf8 { self.out.extend(c.encode_utf8(&mut [0; 4]).as_bytes()); } else { self.out.push(c as u8); }
    }

    /// Without variables: a `$` is one.
    pub(super) fn text(&mut self, text: &str) { text.chars().for_each(|c| self.char(c)); }

    /// `conversion`: [`ESCAPED`] and so on.
    pub(super) fn variable(&mut self, name: &str, conversion: u8) {
        self.token(conversion);
        self.out.extend(name.as_bytes());
        self.out.push(0);
    }

    /// Text with `$(name)` in it. `default`: what is done to a variable that does not say it.
    fn with_variables(&mut self, mut text: &str, default: u8) {
        while let Some(at) = text.find('$') {
            self.text(&text[..at]);
            text = &text[at + 1..];
            if let Some(rest) = text.strip_prefix('$') {
                self.char('$');
                text = rest;
            } else if let Some((name, conversion, rest)) = variable(text) {
                self.variable(name, conversion.unwrap_or(default));
                text = rest;
            } else {
                self.char('$');
            }
        }
        self.text(text);
    }

    /// `name`: one of [`TAGS`].
    fn element(&mut self, name: &str, flags: u8) {
        if let Some((_, token)) = TAGS.iter().find(|(tag, _)| *tag == name) { self.token(token | flags); }
    }

    /// An element with attributes, and with contents unless it is `empty`. Ends with [`Encoder::end`], if it is not.
    pub(super) fn begin(&mut self, name: &str, attributes: &[(&str, &str)], empty: bool) {
        let content = if empty { 0 } else { CONTENT };
        self.element(name, content | if attributes.is_empty() { 0 } else { ATTRIBUTES });
        for (name, value) in attributes { self.attribute(name, |to, rest| to.text(rest), value); }
        if !attributes.is_empty() { self.token(END); }
    }

    /// False if it has no token.
    fn attribute(&mut self, name: &str, write: impl Fn(&mut Self, &str), value: &str) -> bool {
        let Some((_, start, token)) = ATTRIBUTE_STARTS.iter().find(|(n, start, _)| *n == name && value.starts_with(start)) else { return false };
        self.token(*token);
        let mut rest = &value[start.len()..];
        if matches!(name, "href" | "src") {
            while let Some((at, part, token)) = ADDRESS_PARTS.iter().filter_map(|(part, token)| Some((rest.find(part)?, part, token))).min() {
                write(self, &rest[..at]);
                self.token(*token);
                rest = &rest[at + part.len()..];
            }
        }
        write(self, rest);
        true
    }

    /// The value of the variable `name`, in an attribute that is still to be begun.
    pub(super) fn postfield(&mut self, name: &str, value: Value) {
        self.element("postfield", ATTRIBUTES);
        self.attribute("name", |to, rest| to.text(rest), name);
        self.attribute("value", |_, _| {}, "");
        match value {
            Value::Text(text) => self.text(text),
            Value::Variable(name) => self.variable(name, AS_IS),
        }
        self.token(END);
    }

    pub(super) fn end(&mut self) { self.token(END); }
}

pub(super) enum Value<'a> {
    Text(&'a str),
    Variable(&'a str),
}

/// What follows the `$` of a variable: its name, what is done to it, and the rest.
fn variable(text: &str) -> Option<(&str, Option<u8>, &str)> {
    let inner = text.strip_prefix('(');
    let text = inner.unwrap_or(text);
    let end = text.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(text.len());
    let (name, rest) = text.split_at(end);
    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) { return None; }
    if inner.is_none() { return Some((name, None, rest)); }
    let (conversion, rest) = rest.split_once(')')?;
    let conversion = match conversion.to_ascii_lowercase().as_str() {
        "" => None,
        ":e" | ":escape" => Some(ESCAPED),
        ":n" | ":noesc" => Some(AS_IS),
        ":u" | ":unesc" => Some(UNESCAPED),
        _ => return None,
    };
    Some((name, conversion, rest))
}

/// Elements that are in a paragraph, and in a card only by mistake.
fn is_inline(name: &str) -> bool {
    matches!(name, "a" | "anchor" | "b" | "big" | "br" | "em" | "i" | "img" | "input" | "select" | "small" | "strong" | "u" | "table" | "fieldset")
}

struct Compiler<'a> {
    deck: Encoder,
    link: &'a dyn Fn(&str) -> Option<String>,
    /// The elements that are open. None: it is not written, as it has no token.
    open: Vec<(String, bool)>,
    text: String,
    /// White space here would be a second one.
    space: bool,
    cards: usize,
}

impl Compiler<'_> {
    fn innermost(&self) -> &str { self.open.iter().rev().find(|(_, written)| *written).map_or("", |(name, _)| name) }

    /// Nothing of the head is for the reader.
    fn is_hidden(&self) -> bool { self.open.len() >= DEPTH || self.open.iter().any(|(name, _)| name == "head") }

    fn flush(&mut self) {
        let text = std::mem::take(&mut self.text);
        let blank = text.trim().is_empty();
        if self.innermost() == "card" && !blank { self.begin_paragraph(); }
        let has_text = is_inline(self.innermost()) && !matches!(self.innermost(), "select" | "table") || matches!(self.innermost(), "p" | "td" | "option");
        if self.is_hidden() || !has_text { return; }
        let mut words = String::new();
        for c in text.chars() {
            let space = c.is_ascii_whitespace();
            if !space || !self.space { words.push(if space { ' ' } else { c }); }
            self.space = space;
        }
        self.deck.with_variables(&words, AS_IS);
    }

    fn begin_paragraph(&mut self) {
        self.deck.begin("p", &[], false);
        self.open.push(("p".into(), true));
        self.space = true;
    }

    fn close(&mut self) {
        if self.open.pop().is_some_and(|(_, written)| written) { self.deck.end(); }
    }

    /// Close the innermost of these and what is in it, unless it is outside of a card.
    fn close_to(&mut self, name: &str) {
        let at = self.open.iter().rposition(|(n, _)| n == name || n == "card" && name != "wml");
        if let Some(at) = at.filter(|at| self.open[*at].0 == name) {
            while self.open.len() > at { self.close(); }
        }
    }

    fn start(&mut self, tag: &Tag) {
        let name = &*tag.name;
        if matches!(name, "p" | "do" | "onevent" | "timer" | "card" | "template") { self.close_to("p"); }
        if matches!(name, "card" | "template") { self.close_to("card"); }
        if is_inline(name) && self.innermost() == "card" { self.begin_paragraph(); }
        let known = TAGS.iter().any(|(tag, _)| *tag == name);
        let in_place = if name == "wml" { self.open.is_empty() } else { self.open.first().is_some_and(|(name, _)| name == "wml") };
        let empty = tag.self_closing || matches!(name, "br" | "img" | "input" | "setvar" | "postfield" | "timer" | "access" | "meta");
        let written = known && in_place && name != "head" && !self.is_hidden();
        if written {
            // The browser takes no attribute twice, and so the tokenizer gives none twice.
            let mut attributes = Encoder::part(self.deck.charset);
            let mut any = false;
            for attribute in &tag.attrs {
                let (name, value) = (&*attribute.name.local, &*attribute.value);
                let address = matches!(name, "href" | "src");
                let real = if address { (self.link)(value) } else { None };
                let default = if address || name.starts_with("on") { ESCAPED } else { AS_IS };
                // `xml:lang` has its prefix apart only in a tree.
                any |= attributes.attribute(name, |to, rest| to.with_variables(rest, default), real.as_deref().unwrap_or(value));
            }
            self.deck.element(name, if empty { 0 } else { CONTENT } | if any { ATTRIBUTES } else { 0 });
            self.deck.piece(attributes);
            if any { self.deck.end(); }
            self.cards += usize::from(name == "card");
            if matches!(name, "br" | "p" | "card" | "td" | "option") { self.space = true; }
            if matches!(name, "img" | "input") { self.space = false; }
        }
        if !empty && self.open.len() < DEPTH { self.open.push((name.to_owned(), written)); }
    }
}

struct Reader<'a>(RefCell<Compiler<'a>>);

impl TokenSink for Reader<'_> {
    type Handle = ();
    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        let mut compiler = self.0.borrow_mut();
        match token {
            Token::CharacterTokens(text) => compiler.text.push_str(&text),
            Token::TagToken(tag) => {
                compiler.flush();
                if tag.kind == TagKind::StartTag { compiler.start(&tag); } else { compiler.close_to(&tag.name); }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }

    /// So that it knows `<![CDATA[`.
    fn adjusted_current_node_present_but_not_in_html_namespace(&self) -> bool { true }
}

/// None if it is no deck, or far too long for one. `link` may give another address for one in an attribute.
///
/// It is not as strict as WAP-191 wants it: what is wrong is left out, as few would look for the mistake today.
pub(super) fn compile(source: &str, charset: Charset, link: &dyn Fn(&str) -> Option<String>) -> Option<Vec<u8>> {
    if source.len() > SOURCE { return None; }
    let compiler = Compiler { deck: Encoder::new(charset), link, open: vec![], text: String::new(), space: true, cards: 0 };
    let tokenizer = Tokenizer::new(Reader(RefCell::new(compiler)), TokenizerOpts::default());
    let queue = BufferQueue::default();
    queue.push_back(StrTendril::from(source));
    let _ = tokenizer.feed(&queue);
    tokenizer.end();
    let mut compiler = tokenizer.sink.0.into_inner();
    while !compiler.open.is_empty() { compiler.close(); }
    (compiler.cards > 0).then(|| compiler.deck.finish())
}

/// A deck as text, so that tests can read it. None if it is not well formed.
#[cfg(test)]
pub(crate) fn show(deck: &[u8]) -> Option<String> {
    use nemu_gsm::mms::Bytes;
    const VALUES: &[(u8, &str)] = &[(0x85, ".com/"), (0x86, ".edu/"), (0x87, ".net/"), (0x88, ".org/")];
    let mut bytes = Bytes(deck);
    let (_, _, charset, table) = (bytes.byte()?, bytes.uint()?, bytes.uint()?, bytes.uint()?);
    let table = bytes.take(table)?;
    let string = |data: &[u8]| if charset == 4 { data.iter().map(|b| char::from(*b)).collect() } else { String::from_utf8(data.to_vec()).unwrap() };
    let text = |bytes: &mut Bytes, token: u8| -> Option<String> {
        let mut data = |from_table: bool| -> Option<String> {
            if from_table { return Some(string(Bytes(table.get(bytes.uint()?..)?).text()?)); }
            let end = bytes.0.iter().position(|b| *b == 0)?;
            let data = bytes.take(end)?;
            bytes.byte()?;
            Some(string(data))
        };
        let name = |data: String, conversion| format!("$({data}{})", [":escape", ":unesc", ""][conversion]);
        Some(match token {
            0x03 => crate::simple::escape(&data(false)?),
            0x83 => crate::simple::escape(&data(true)?),
            0x40..=0x42 => name(data(false)?, usize::from(token - 0x40)),
            0x80..=0x82 => name(data(true)?, usize::from(token - 0x80)),
            0x02 => format!("&#{};", bytes.uint()?),
            _ => return None,
        })
    };
    let (mut out, mut open) = (String::new(), vec![]);
    loop {
        let token = bytes.byte()?;
        if token == END {
            out.push_str(&format!("</{}>", open.pop()?));
            if open.is_empty() { return bytes.0.is_empty().then_some(out); }
            continue;
        }
        if let Some(text) = text(&mut bytes, token) { out.push_str(&text); continue; }
        let name = TAGS.iter().find(|(_, t)| *t == token & 0x3F)?.0;
        out.push_str(&format!("<{name}"));
        if token & ATTRIBUTES != 0 {
            let mut first = true;
            loop {
                let token = bytes.byte()?;
                if let Some((name, start, _)) = ATTRIBUTE_STARTS.iter().find(|(_, _, t)| *t == token) {
                    out.push_str(&format!("{} {name}=\"{start}", if first { "" } else { "\"" }));
                    first = false;
                } else if token == END {
                    out.push('"');
                    break;
                } else if let Some((_, value)) = VALUES.iter().find(|(t, _)| *t == token) {
                    out.push_str(value);
                } else {
                    out.push_str(&text(&mut bytes, token)?);
                }
            }
        }
        if token & CONTENT != 0 { open.push(name); out.push('>'); } else { out.push_str("/>"); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deck(source: &str) -> String { show(&compile(source, Charset::Utf8, &|_| None).unwrap()).unwrap() }

    /// The deck of WAP-191, section 14.4. Its own encoding uses the string table, so only what both say is the same.
    #[test]
    fn the_example_of_the_specification() {
        let source = "<wml><card id=\"abc\" ordered=\"true\"><p><do type=\"accept\"><go href=\"http://xyz.org/s\"/></do>\n X: $(X)<br/>\n Y: $(&#x59;)<br/>\n \
            Enter name: <input type=\"text\" name=\"N\"/></p></card></wml>";
        let mut theirs = b"\x02\x08\x6A\x04X\0Y\0\x7F\xE7\x55\x03abc\0\x33\x01\x60\xE8\x38\x01\xAB\x4B\x03xyz\0\x88\x03s\0\x01\x01\x03 X: \0\x82\x00\x26\x03 Y: \0\x82\x02\x26\x03 \
            Enter name: \0\xAF\x48\x21\x03N\0\x01\x01\x01\x01".to_vec();
        let shown = show(&theirs).unwrap();
        assert_eq!(shown, "<wml><card id=\"abc\" ordered=\"true\"><p><do type=\"accept\"><go href=\"http://xyz.org/s\"/></do> X: $(X)<br/> Y: $(Y)<br/> Enter name: <input type=\"text\" name=\"N\"/></p></card></wml>");
        // Ours has `do` outside of the paragraph only if the source does, and no space at the beginning of a line.
        let ours = compile(source, Charset::Utf8, &|_| None).unwrap();
        let expected = b"\x01\x04\x6A\0\x7F\xE7\x55\x03abc\0\x33\x01\x60\x01\xE8\x38\x01\xAB\x4B\x03xyz\0\x88\x03s\0\x01\x01\x60\x03X: \0\x42X\0\x26\x03Y: \0\x42Y\0\x26\x03\
            Enter name: \0\xAF\x48\x21\x03N\0\x01\x01\x01\x01";
        assert_eq!(show(&ours), show(expected));
        assert_eq!(ours, expected);
        theirs.truncate(40);
        assert_eq!(show(&theirs), None);
    }

    #[test]
    fn variables_and_characters() {
        assert_eq!(deck("<wml><card><p>$$5 $a $(b:e) $(c:noesc)$(d:U) $(1) $10 $</p><do type='x$$'><go href='/?a=$(q)&amp;b=$(r:n)#$$x'/></do></card></wml>"),
            "<wml><card><p>$5 $(a) $(b:escape) $(c)$(d:unesc) $(1) $10 $</p><do type=\"x$\"><go href=\"/?a=$(q:escape)&amp;b=$(r)#$x\"/></do></card></wml>");
        let shown = |charset| show(&compile("<wml><card><p>é€&#x20AC;&nbsp;x</p></card></wml>", charset, &|_| None).unwrap()).unwrap();
        assert_eq!(shown(Charset::Utf8), "<wml><card><p>é€€\u{a0}x</p></card></wml>");
        assert_eq!(shown(Charset::Latin1), "<wml><card><p>é&#8364;&#8364;\u{a0}x</p></card></wml>");
        assert_eq!(shown(Charset::Ascii), "<wml><card><p>&#233;&#8364;&#8364;&#160;x</p></card></wml>");
    }

    #[test]
    fn what_is_wrong_is_mended_or_left_out() {
        assert_eq!(deck("<?xml version='1.0'?><!DOCTYPE wml><!-- x --><wml><head><meta name='a'/>x</head>\n<card id='a' foo='b'>\n Hi <blink><b>you</blink><br>all\n\n<p>new<![CDATA[ <&> ]]><do type='prev'><prev/></do>x</card><card id=b><p/></card></wml>"),
            "<wml><card id=\"a\"><p>Hi <b>you</b><br/>all </p><p>new &lt;&amp;&gt; </p><do type=\"prev\"><prev/></do><p>x</p></card><card id=\"b\"><p/></card></wml>");
        for none in ["", "<html><p>x</html>", "<wml></wml>", "text", "<card>x</card>"] { assert!(compile(none, Charset::Utf8, &|_| None).is_none(), "{none}"); }
        let deep = format!("<wml><card><p>{}x", "<b>".repeat(100_000));
        assert!(compile(&deep[..SOURCE], Charset::Utf8, &|_| None).unwrap().len() < 200);
        // one paragraph more than what may be open
        let deep = format!("<wml><card>{}x<b>y</b><i>z</i>", "<blink>".repeat(DEPTH - 2));
        assert!(show(&compile(&deep, Charset::Utf8, &|_| None).unwrap()).is_some());
    }
}
