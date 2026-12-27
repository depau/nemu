//! Phone profiles: what is special about one model of phone, as a KDL file. The format is
//! described in `models/README.md`.
//!
//! This crate knows the shape of a profile. What the components and their facts mean is for the
//! family's crate, which takes each one out with [`Profile::take`], [`Component::number`] and so
//! on, and then calls [`Profile::finish`]: a fact that nobody took is an error, so that a file
//! never says something that Nemu ignores.
//!
//! A profile can come from a user. Whatever is in it, the worst that happens is a
//! [`ProfileError`].

mod kdl;

use std::ops::RangeInclusive;

pub use kdl::Value;
use kdl::{short, Node};

/// The profiles that are part of the program.
pub const MODELS: [&str; 2] = [RM561, NHM5];
/// Nokia 3310.
pub const NHM5: &str = include_str!("../../../models/nhm5.kdl");
/// Nokia 2700 classic.
pub const RM561: &str = include_str!("../../../models/rm561.kdl");

/// The keys that a phone can have, by what they mean. Skins use the same names.
pub const KEYS: [&str; 23] = [
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "star", "hash", "up", "down", "left", "right", "centre",
    "soft_left", "soft_right", "call", "end", "menu", "clear",
];

/// The version of the format, `format` of a model.
const FORMAT: u32 = 1;
/// The longest file, ten times as long as ours.
const MAX_SOURCE: usize = 256 << 10;
const MAX_COMPONENTS: usize = 64;
const MAX_LINKS: usize = 16;
/// Letters of an address.
const MAX_ADDRESS: usize = 500;

/// What is wrong with a profile. The text is for users.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("line {line}: {reason}")]
pub struct ProfileError {
    pub line: u32,
    pub reason: String,
}

fn error<T>(line: u32, reason: impl Into<String>) -> Result<T, ProfileError> {
    Err(ProfileError { line, reason: reason.into() })
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Fact {
    name: String,
    line: u32,
    values: Vec<Value>,
}

/// A part of the phone, with the facts that nobody has taken yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component {
    pub kind: String,
    /// Its own name if there are several of a kind, otherwise `kind`.
    pub id: String,
    pub line: u32,
    facts: Vec<Fact>,
}

/// Stands for the name of a file in the address of a link.
const FILE: &str = "{file}";

/// A page in the web where a user can get firmware. Nemu only shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The address leads to one file, once its name stands in the place of `{file}`, see [`Link::of`].
    /// These are the ones to suggest, by product code and version, the first one first.
    pub suggested: Vec<String>,
    /// `https://`, a host name without anything before or behind it, and the rest.
    pub address: String,
    /// What is there.
    pub label: String,
}

impl Link {
    fn new(node: Node) -> Result<Self, ProfileError> {
        let line = node.line;
        let per_file = node.name == "file";
        if !per_file && node.name != "link" || !node.properties.is_empty() || !node.children.is_empty() {
            return error(line, "`firmware-links` has only lines such as `link \"https://example.org/\" \"what is there\"` and `file \"https://example.org/{file}\" \"what is needed\" \"what is suggested\"`");
        }
        let texts: Option<Vec<_>> = node.values.into_iter().map(|v| if let Value::Text(text) = v { Some(text) } else { None }).collect();
        let mut texts = texts.unwrap_or_default().into_iter();
        let (Some(address), Some(label), suggested) = (texts.next(), texts.next(), texts.collect::<Vec<_>>()) else {
            return error(line, "`link` and `file` need an address and what is there, in quotes");
        };
        let link = Link { address, label, suggested };
        if per_file == link.suggested.is_empty() {
            return error(line, "`file`, and only that, needs what is suggested behind the text");
        }
        if per_file != (link.address.matches(FILE).count() == 1) || link.host().contains(FILE) {
            return error(line, format!("the address of a `file`, and only that, has one {FILE} where the name of the file belongs"));
        }
        if link.address.len() > MAX_ADDRESS || !link.address.bytes().all(|b| b.is_ascii_graphic()) || !is_host(link.host()) {
            return error(line, format!("the address of a `link` must start with `https://` and a host name, and have up to {MAX_ADDRESS} letters"));
        }
        if !is_text(&link.label) {
            return error(line, "the text of a `link` can have up to 100 letters");
        }
        Ok(link)
    }

    /// The address of this file.
    pub fn of(&self, file: &str) -> String {
        let encode = |text: &str| -> String {
            let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.~".contains(&b);
            text.bytes().map(|b| if plain(b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
        };
        let mut name = encode(file);
        if self.address.split(FILE).next().is_some_and(|before| before.contains('?')) {
            // an address in an address
            name = encode(&name);
        }
        self.address.replace(FILE, &name)
    }

    /// The name of the computer that it leads to, so that a label cannot claim another one.
    pub fn host(&self) -> &str {
        let rest = self.address.strip_prefix("https://").unwrap_or_default();
        // `\` is `/` for browsers
        rest.split(['/', '\\', '?', '#']).next().unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// The maker's code, such as RM-561. Several files can describe the same model. Letters,
    /// digits, `.`, `_` and `-`, so it can be the name of a folder.
    pub model: String,
    /// For the user.
    pub name: String,
    pub family: String,
    pub line: u32,
    pub firmware_links: Vec<Link>,
    components: Vec<Component>,
}

impl Component {
    fn new(node: Node) -> Result<Self, ProfileError> {
        let [Value::Text(kind)] = &node.values[..] else {
            return error(node.line, format!("`{}` needs one text", node.name));
        };
        let mut c = Component { kind: kind.clone(), id: kind.clone(), line: node.line, facts: Vec::new() };
        for (name, value) in node.properties {
            match (&name[..], value) {
                ("id", Value::Text(id)) => c.id = id,
                ("evidence", value) => evidence(node.line, &value)?,
                (_, value) => c.add(Fact { name, line: node.line, values: vec![value] })?,
            }
        }
        for fact in node.children {
            for (name, value) in &fact.properties {
                if name != "evidence" {
                    return error(fact.line, format!("`{}` cannot have `{}=`", short(&fact.name), short(name)));
                }
                evidence(fact.line, value)?;
            }
            if fact.values.is_empty() {
                return error(fact.line, format!("`{}` has no value", short(&fact.name)));
            }
            c.add(Fact { name: fact.name, line: fact.line, values: fact.values })?;
        }
        Ok(c)
    }

    fn add(&mut self, fact: Fact) -> Result<(), ProfileError> {
        if self.facts.iter().any(|f| f.name == fact.name) {
            return error(fact.line, format!("`{}` stands twice in `{}`", short(&fact.name), short(&self.id)));
        }
        self.facts.push(fact);
        Ok(())
    }

    /// Take the values of a fact, and its line.
    fn values(&mut self, name: &str) -> Result<(u32, Vec<Value>), ProfileError> {
        match self.facts.iter().position(|f| f.name == name) {
            Some(i) => {
                let fact = self.facts.remove(i);
                Ok((fact.line, fact.values))
            }
            None => error(self.line, format!("`{}` needs `{name}`", short(&self.id))),
        }
    }

    pub fn has(&self, name: &str) -> bool {
        self.facts.iter().any(|f| f.name == name)
    }

    /// The line of a fact that is still there, to complain about it.
    pub fn line_of(&self, name: &str) -> u32 {
        self.facts.iter().find(|f| f.name == name).map_or(self.line, |f| f.line)
    }

    fn list<T>(
        &mut self,
        name: &str,
        count: RangeInclusive<usize>,
        wanted: String,
        take: impl Fn(Value) -> Option<T>,
    ) -> Result<Vec<T>, ProfileError> {
        let (line, values) = self.values(name)?;
        if !count.contains(&values.len()) {
            let count = if count.start() == count.end() { count.start().to_string() } else { format!("{} to {}", count.start(), count.end()) };
            return error(line, format!("`{name}` needs {count} value(s), not {}", values.len()));
        }
        let taken: Option<_> = values.into_iter().map(take).collect();
        taken.map_or_else(|| error(line, format!("`{name}` must be {wanted}")), Ok)
    }

    /// Numbers in this range, as many as `count` allows.
    pub fn numbers(&mut self, name: &str, count: RangeInclusive<usize>, range: RangeInclusive<u32>) -> Result<Vec<u32>, ProfileError> {
        let (low, high) = (range.start(), range.end());
        let wanted = if *high > 9999 { format!("from 0x{low:X} to 0x{high:X}") } else { format!("from {low} to {high}") };
        self.list(name, count, wanted, |v| match v {
            Value::Number(n) if range.contains(&n) => Some(n),
            _ => None,
        })
    }

    pub fn number(&mut self, name: &str, range: RangeInclusive<u32>) -> Result<u32, ProfileError> {
        Ok(self.numbers(name, 1..=1, range)?[0])
    }

    /// Texts without control characters, up to 100 letters long.
    pub fn texts(&mut self, name: &str, count: RangeInclusive<usize>) -> Result<Vec<String>, ProfileError> {
        self.list(name, count, "text in quotes, up to 100 letters".into(), |v| match v {
            Value::Text(t) if is_text(&t) || t.is_empty() => Some(t),
            _ => None,
        })
    }

    /// One of these.
    pub fn choice(&mut self, name: &str, choices: &[&str]) -> Result<String, ProfileError> {
        let wanted = choices.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(" or ");
        let taken = self.list(name, 1..=1, wanted, |v| match v {
            Value::Text(t) if choices.contains(&&t[..]) => Some(t),
            _ => None,
        });
        Ok(taken?.remove(0))
    }

    /// False if it is not there.
    pub fn flag(&mut self, name: &str) -> Result<bool, ProfileError> {
        if !self.has(name) {
            return Ok(false);
        }
        let taken = self.list(name, 1..=1, "#true or #false".into(), |v| match v {
            Value::Flag(f) => Some(f),
            _ => None,
        });
        Ok(taken?[0])
    }

    /// All facts have been taken.
    pub fn finish(self) -> Result<(), ProfileError> {
        match self.facts.first() {
            Some(fact) => error(fact.line, format!("Nemu does not know the fact `{}` of `{}`", short(&fact.name), short(&self.id))),
            None => Ok(()),
        }
    }
}

/// How sure a fact is, for the people who read the file.
fn evidence(line: u32, value: &Value) -> Result<(), ProfileError> {
    match value {
        Value::Text(tag) if ["H", "M", "I"].contains(&&tag[..]) => Ok(()),
        _ => error(line, "`evidence` must be \"H\", \"M\" or \"I\""),
    }
}

/// Nothing in it is invisible or turns the direction of what follows.
fn is_text(text: &str) -> bool {
    let hidden = |c| matches!(c, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}');
    (1..=100).contains(&text.chars().count()) && !text.contains(|c: char| c.is_control() || hidden(c))
}

/// A name with a dot, without a user or port.
fn is_host(text: &str) -> bool {
    let part = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    text.contains('.') && text.split('.').all(part)
}

/// Can this be the name of a file or folder everywhere?
fn is_code(text: &str) -> bool {
    (1..=40).contains(&text.len())
        && text.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && !text.ends_with('.')
}

impl Profile {
    pub fn load(source: &str) -> Result<Self, ProfileError> {
        if source.len() > MAX_SOURCE {
            return error(1, format!("the file is longer than {} KB", MAX_SOURCE >> 10));
        }
        let mut nodes = kdl::read(source)?.into_iter();
        let (Some(mut model), None) = (nodes.next().filter(|n| n.name == "model"), nodes.next()) else {
            return error(1, "a profile is one `model` with everything in its block");
        };
        let line = model.line;
        let mut property = |name: &str| {
            let i = model.properties.iter().position(|p| p.0 == name);
            i.map_or_else(|| error(line, format!("`model` needs `{name}=`")), |i| Ok(model.properties.swap_remove(i).1))
        };
        match property("format")? {
            Value::Number(FORMAT) => {}
            _ => return error(line, format!("this Nemu knows only profiles with format={FORMAT}")),
        }
        let mut text = |name| match property(name)? {
            Value::Text(t) if is_text(&t) => Ok(t),
            _ => error(line, format!("`{name}=` must be text in quotes, up to 100 letters")),
        };
        let (family, name) = (text("family")?, text("name")?);
        if let Some((other, _)) = model.properties.first() {
            return error(line, format!("`model` cannot have `{}=`", short(other)));
        }
        let code = match &model.values[..] {
            [Value::Text(code)] if is_code(code) => code.clone(),
            _ => return error(line, "`model` needs its code: up to 40 letters, digits, `.`, `_` and `-`, in quotes"),
        };

        let mut components = Vec::<Component>::new();
        let mut firmware_links = Vec::new();
        for node in model.children {
            let line = node.line;
            if node.name == "firmware-links" {
                if !firmware_links.is_empty() || !node.values.is_empty() || !node.properties.is_empty() {
                    return error(line, "a model can have one `firmware-links`, with only a block");
                }
                if !(1..=MAX_LINKS).contains(&node.children.len()) {
                    return error(line, format!("`firmware-links` needs 1 to {MAX_LINKS} links"));
                }
                firmware_links = node.children.into_iter().map(Link::new).collect::<Result<_, _>>()?;
                continue;
            }
            if node.name != "component" {
                return error(line, format!("a model has only `component` and `firmware-links`, not `{}`", short(&node.name)));
            }
            let c = Component::new(node)?;
            if components.iter().any(|other| other.id == c.id) {
                return error(line, format!("there is already a component `{}`", short(&c.id)));
            }
            if components.len() == MAX_COMPONENTS {
                return error(line, format!("a phone can have up to {MAX_COMPONENTS} components"));
            }
            components.push(c);
        }
        Ok(Profile { model: code, name, family, line, firmware_links, components })
    }

    /// The ids of the components that are not as in `other`, or are only here, and of those that are
    /// only there. The order of the facts, comments and evidence do not matter.
    pub fn compare(&self, other: &Profile) -> (Vec<String>, Vec<String>) {
        fn find<'a>(profile: &'a Profile, id: &str) -> Option<&'a Component> {
            profile.components.iter().find(|c| c.id == id)
        }
        let same = |a: &Component, b: &Component| {
            let has = |fact: &Fact| b.facts.iter().any(|f| (&f.name, &f.values) == (&fact.name, &fact.values));
            a.kind == b.kind && a.facts.len() == b.facts.len() && a.facts.iter().all(has)
        };
        let differs = self.components.iter().filter(|c| !find(other, &c.id).is_some_and(|o| same(c, o)));
        let missing = other.components.iter().filter(|c| find(self, &c.id).is_none());
        (differs.map(|c| c.id.clone()).collect(), missing.map(|c| c.id.clone()).collect())
    }

    /// Take a component out, if there is one.
    pub fn find(&mut self, kind: &str) -> Option<Component> {
        let i = self.components.iter().position(|c| c.kind == kind)?;
        Some(self.components.remove(i))
    }

    /// Take a component out that every phone of the family has.
    pub fn take(&mut self, kind: &str) -> Result<Component, ProfileError> {
        self.find(kind).map_or_else(|| error(self.line, format!("the model has no component `{kind}`")), Ok)
    }

    /// The family has only these kinds of components. Ask first: a misspelt one would show as a
    /// missing one otherwise, without its line.
    pub fn check_kinds(&self, known: &[&str]) -> Result<(), ProfileError> {
        match self.components.iter().find(|c| !known.contains(&&c.kind[..])) {
            Some(c) => error(c.line, format!("Nemu does not know the component `{}`. This family has {}", short(&c.kind), known.join(", "))),
            None => Ok(()),
        }
    }

    /// Everything was taken.
    pub fn finish(self) -> Result<(), ProfileError> {
        match self.components.first() {
            Some(c) => error(c.line, format!("a phone of this family has only one `{}`", short(&c.kind))),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(body: &str) -> Result<Profile, ProfileError> {
        Profile::load(&format!("model \"X-1\" format=1 family=\"y\" name=\"A phone\" {{\n\n{body}\n}}"))
    }

    fn refused(body: &str) -> String {
        profile(body).expect_err(body).to_string()
    }

    #[test]
    fn facts_are_properties_or_nodes_and_must_be_taken() {
        let mut p = profile(
            "component \"lcd\" width=240 evidence=\"M\" { // two\n  id-bytes 0x01 0x8_0 \\\n    82 evidence=\"I\"\n  kind \"a \\\"b\\\"\"; on #true\n}",
        )
        .unwrap();
        assert_eq!((&p.model[..], &p.name[..], &p.family[..]), ("X-1", "A phone", "y"));
        let mut lcd = p.take("lcd").unwrap();
        assert_eq!(lcd.number("width", 1..=1024), Ok(240));
        assert_eq!(lcd.numbers("id-bytes", 3..=3, 0..=0xFF), Ok(vec![1, 0x80, 82]));
        assert_eq!(lcd.flag("on"), Ok(true));
        assert_eq!(lcd.clone().finish().unwrap_err().to_string(), "line 6: Nemu does not know the fact `kind` of `lcd`");
        assert_eq!(lcd.texts("kind", 1..=1), Ok(vec!["a \"b\"".to_string()]));
        assert_eq!(lcd.finish(), Ok(()));
        assert_eq!(p.take("lcd").unwrap_err().to_string(), "line 1: the model has no component `lcd`");
    }

    #[test]
    fn a_wrong_value_is_named_with_its_line_and_range() {
        let lcd = || profile("component \"lcd\" {\n  width 0\n  id-bytes 1 2\n  name 5\n}").unwrap().take("lcd").unwrap();
        assert_eq!(lcd().number("width", 1..=1024).unwrap_err().to_string(), "line 4: `width` must be from 1 to 1024");
        assert_eq!(lcd().numbers("id-bytes", 3..=3, 0..=0xFF).unwrap_err().to_string(), "line 5: `id-bytes` needs 3 value(s), not 2");
        assert_eq!(lcd().choice("name", &["a", "b"]).unwrap_err().to_string(), "line 6: `name` must be \"a\" or \"b\"");
        assert_eq!(lcd().number("height", 1..=9).unwrap_err().to_string(), "line 3: `lcd` needs `height`");
    }

    #[test]
    fn wrong_files_are_refused_with_the_line() {
        for (body, message) in [
            ("component \"a\"\ncomponent \"a\"", "line 4: there is already a component `a`"),
            ("component \"a\" { b 1; b 2; }", "line 3: `b` stands twice in `a`"),
            ("component \"a\" { b { c 1; }; }", "line 3: `b` cannot have a block"),
            ("component \"a\" { b; }", "line 3: `b` has no value"),
            ("component \"a\" { b 0x100000000; }", "line 3: `0x100000000` is not a whole number from 0 to 0xFFFFFFFF"),
            ("component \"a\" { b -1; }", "line 3: `-1` is not a whole number from 0 to 0xFFFFFFFF"),
            ("component \"a\" evidence=\"X\"", "line 3: `evidence` must be \"H\", \"M\" or \"I\""),
            ("component \"a\" b=", "line 3: `b=` has no value"),
            ("component", "line 3: `component` needs one text"),
            ("compnent \"a\"", "line 3: a model has only `component` and `firmware-links`, not `compnent`"),
            ("component \"a", "line 3: this text has no `\"` at its end"),
            ("/* a\n/* b */", "line 3: this comment has no end"),
            ("(u8)a 1", "line 3: profiles do not use `(`"),
            ("}\n}", "line 4: this `}` has no `{`"),
            ("component \"a\" {", "line 1: this `{` has no `}`"),
        ] {
            assert_eq!(refused(body), message);
        }
        for (source, message) in [
            ("", "line 1: a profile is one `model` with everything in its block"),
            ("model \"../x\" format=1 family=\"y\" name=\"z\"", "line 1: `model` needs its code: up to 40 letters, digits, `.`, `_` and `-`, in quotes"),
            ("model \"x\" format=2 family=\"y\" name=\"z\"", "line 1: this Nemu knows only profiles with format=1"),
        ] {
            assert_eq!(Profile::load(source).expect_err(source).to_string(), message);
        }
    }

    #[test]
    fn links_lead_where_they_say() {
        let p = profile("firmware-links {\n link \"https://example.org/a?b#c\" \"Example, 1 GB\"\n link \"https://x-1.example.org\" \"é\"\n}").unwrap();
        assert_eq!(p.firmware_links.iter().map(|l| (l.host(), &l.label[..])).collect::<Vec<_>>(), [("example.org", "Example, 1 GB"), ("x-1.example.org", "é")]);
        for address in [
            "http://example.org/", "HTTPS://example.org/", "javascript:alert(1)", "https://", "https:///a", "https://localhost/",
            "https://archive.org@example.org/", "https://example.org:80/", "https://exa mple.org/", "https://.org/", "https://exämple.org/",
        ] {
            let message = refused(&format!("firmware-links {{ link \"{address}\" \"a\"; }}"));
            assert_eq!(message, "line 3: the address of a `link` must start with `https://` and a host name, and have up to 500 letters");
        }
        let link = "link \"https://example.org/\" \"a\"\n";
        for body in [
            "firmware-links { }".into(),
            format!("firmware-links {{ {} }}", link.repeat(17)),
            format!("firmware-links {{ {link} }}\nfirmware-links {{ {link} }}"),
            format!("firmware-links {{ link \"https://example.org/{}\" \"a\"; }}", "a".repeat(500)),
            format!("firmware-links {{ link \"https://example.org/\" \"{}\"; }}", "a".repeat(101)),
            "firmware-links { link \"https://example.org/\" \"gro.a\u{202E}\"; }".into(),
            "firmware-links { link \"https://example.org/\"; }".into(),
            "firmware-links { other \"https://example.org/\" \"a\"; }".into(),
        ] {
            refused(&body);
        }
        profile(&format!("firmware-links {{ {} }}", link.repeat(16))).unwrap();

        let of = |address: &str| Some(profile(&format!("firmware-links {{ file \"{address}\" \"a\" \"1 2\"; }}")).ok()?.firmware_links[0].of("a[1] b.exe"));
        assert_eq!(of("https://example.org/{file}").unwrap(), "https://example.org/a%5B1%5D%20b.exe");
        assert_eq!(of("https://example.org/login?to=%2F{file}").unwrap(), "https://example.org/login?to=%2Fa%255B1%255D%2520b.exe");
        assert!(["https://example.org/", "https://{file}/", "https://example.org/{file}{file}"].iter().all(|a| of(a).is_none()));
        refused("firmware-links { file \"https://example.org/{file}\" \"a\"; }");
        refused("firmware-links { link \"https://example.org/{file}\" \"a\"; }");
    }

    #[test]
    fn a_comparison_sees_facts_and_nothing_else() {
        let ours = profile("component \"a\" { x 1; y 2 3; }\ncomponent \"b\" z=1\ncomponent \"c\"").unwrap();
        let same = profile("component \"c\" evidence=\"I\"\ncomponent \"b\" { z 1; }\n// new\ncomponent \"a\" { y 0x2 3; x 1 evidence=\"H\"; }").unwrap();
        assert_eq!(same.compare(&ours), (vec![], vec![]));
        let other = profile("component \"a\" { x 1; y 3 2; }\ncomponent \"b\"\ncomponent \"d\"").unwrap();
        assert_eq!(other.compare(&ours), (vec!["a".into(), "b".into(), "d".into()], vec!["c".into()]));
    }

    /// Files that make a parser slow, or that make one that calls itself overflow the stack.
    #[test]
    fn a_hostile_file_is_refused_quickly() {
        let long = MAX_SOURCE;
        for part in ["a {\n", "{", "}", "a =\n", "/*", "/-a {", "\"", "\\", "\\\n", "#", "(", "a 1;", "9", "\u{FEFF}", "é", "component \"a\"{}\n"] {
            let source = part.repeat(long / part.len());
            for source in [format!("model \"x\" format=1 family=\"y\" name=\"z\" {{ {source}"), source] {
                assert!(Profile::load(&source[..]).is_err(), "{part}");
            }
        }
    }

    #[test]
    fn our_profiles_are_real_kdl() {
        for source in MODELS {
            Profile::load(source).unwrap();
            ::kdl::KdlDocument::parse(source).unwrap();
        }
    }
}
