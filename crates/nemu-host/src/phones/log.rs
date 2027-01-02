//! What each phone sent and got, for its user: texts, multimedia messages, calls and settings.
//!
//! It is one file in the folder of the phone, with a line of JSON for each entry. Nothing else
//! takes it along: no export, copy or snapshot has it, and it goes with the phone and when that is
//! erased. What became of an entry later is a line of its own, which names the `key` of the entry.
//!
//! Each line begins with its line break, so half a line from a crash spoils no other.

use std::io::Write;

use nemu_gsm::smart;
use nemu_gsm::text::Text;
use sha2::{Digest, Sha256};

use super::games::{PURCHASE, SELLER};
use super::mail::{hex, unhex, NEMU, WAP};
use super::*;

pub(super) const FILE: &str = "log.jsonl";
/// When the file is larger, the older half goes. That is more than 1000 messages.
const LARGEST: usize = 1 << 20;
/// Of the text of one entry, in letters.
const LONGEST: usize = 2000;

/// The phones and the app write in several threads.
static LOCK: Mutex<()> = Mutex::new(());

pub(super) fn add(dir: &Path, entry: &Value) {
    let _lock = LOCK.lock().unwrap();
    let path = dir.join(FILE);
    let write = || {
        let mut file = File::options().create(true).append(true).open(&path)?;
        file.write_all(format!("\n{entry}").as_bytes())?;
        if file.metadata()?.len() <= LARGEST as u64 {
            return Ok(());
        }
        drop(file);
        let all = fs::read(&path)?;
        let newer = &all[all.len() - LARGEST / 2..];
        let line = newer.iter().position(|&b| b == b'\n').unwrap_or(0);
        storage::replace(&path, &newer[line..])
    };
    if let Err(e) = write() {
        complain(format_args!("the log of a phone: {e}"));
    }
}

/// What became of the entry with this key: `arrived`, `sent` or `failed`.
pub(super) fn mark(dir: &Path, key: &str, state: &str) {
    add(dir, &json!({"mark": key, "state": state}));
}

/// The last text to `with` that asked for a report with this number has arrived.
pub(super) fn reported(dir: &Path, with: &str, number: u8) {
    let all = fs::read(dir.join(FILE)).unwrap_or_default();
    let found = all.split(|&b| b == b'\n').rev().filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .find(|e| e["out"] == true && e["with"] == with && e["report"] == number);
    if let Some(key) = found.as_ref().and_then(|e| e["key"].as_str()) {
        mark(dir, key, "arrived");
    }
}

/// How both ends of a text know it: when it was sent, and what it says.
pub(super) fn key(at: u64, text: &Text) -> String {
    format!("{at}-{}", hex(&Sha256::digest(&text.data)[..6]))
}

/// A text message, or a part of one. `None` for the notices of multimedia messages, which have
/// entries of their own.
pub(super) fn text_entry(out: bool, with: &str, at: u64, text: &Text, state: &str) -> Option<Value> {
    let header = text.read_header();
    let words = text.read();
    let kind = match header.port {
        _ if with == PURCHASE || with == SELLER => "game",
        Some(WAP) => return None,
        Some(smart::TUNE) => "tune",
        Some(smart::PICTURE | 0x1582) => "picture",
        None if words.is_some() => "text",
        _ => "data",
    };
    let data = if words.is_none() { hex(text.content()) } else { String::new() };
    Some(json!({
        "at": at * 1000, "out": out, "with": with, "kind": kind, "text": words, "data": data,
        "part": header.part.map(|(number, count, part)| json!([number, count, part])), "state": state,
    }))
}

pub(super) fn multimedia_entry(out: bool, with: &str, at: u64, words: &str, state: &str) -> Value {
    let words: String = words.chars().take(LONGEST).collect();
    json!({"at": at * 1000, "out": out, "with": with, "kind": "multimedia", "text": words, "state": state})
}

/// One that is shown, of one or more lines.
struct Entry {
    line: Value,
    /// Number, text, data, key and state of each part.
    parts: Vec<(u64, String, Vec<u8>, String, String)>,
    count: u32,
}

impl Entry {
    fn same(&self, other: &Entry) -> bool {
        let says = |e: &Entry| e.parts.iter().map(|p| (p.1.clone(), p.2.clone(), p.4.clone())).collect::<Vec<_>>();
        self.line["kind"] != "call" && ["out", "with", "kind"].iter().all(|key| self.line[key] == other.line[key]) && says(self) == says(other)
    }

    fn state(&self) -> &str {
        let states = ["failed", "waiting", "sent"];
        states.into_iter().find(|s| self.parts.iter().any(|p| p.4 == *s)).unwrap_or(&self.parts[0].4)
    }

    fn show(mut self, name: String) -> Value {
        self.parts.sort_by_key(|p| p.0);
        let words: String = self.parts.iter().map(|p| &p.1[..]).collect();
        let data: Vec<u8> = self.parts.iter().flat_map(|p| p.2.iter().copied()).collect();
        let plain = || String::from_utf8(data.clone()).ok().filter(|t| !t.contains(char::is_control));
        let raw = if data.is_empty() { words.clone() } else { plain().unwrap_or_else(|| hex(&data)) };
        let text = match self.line["kind"].as_str() {
            Some("tune") => smart::tune(&data).map(|t| t.name),
            Some("picture") => smart::picture(&data).map(|p| p.text),
            _ if data.is_empty() => Some(words),
            _ => plain(),
        };
        json!({
            "at": self.line["at"], "out": self.line["out"], "with": self.line["with"], "name": name, "kind": self.line["kind"],
            "text": text.unwrap_or_default(), "raw": raw, "state": self.state(), "seconds": self.line["seconds"], "count": self.count,
        })
    }
}

/// The entries in a file, the oldest first. A line that is broken is not there.
fn read_entries(all: &[u8]) -> Vec<Entry> {
    let mut entries: Vec<Entry> = vec![];
    for line in all.split(|&b| b == b'\n') {
        let Ok(Value::Object(d)) = serde_json::from_slice(line) else { continue };
        let (state, mark) = (text(&d, "state").to_owned(), text(&d, "mark"));
        if !mark.is_empty() {
            let part = entries.iter_mut().rev().flat_map(|e| &mut e.parts).find(|p| p.3 == mark);
            part.into_iter().for_each(|p| p.4.clone_from(&state));
            continue;
        }
        if text(&d, "kind").is_empty() {
            continue;
        }
        let place = d.get("part").and_then(|p| p[2].as_u64());
        let part = (place.unwrap_or(1), text(&d, "text").to_owned(), unhex(text(&d, "data")).unwrap_or_default(), text(&d, "key").to_owned(), state);
        let line = Value::Object(d);
        // The parts of a long text are one message, as the phone puts them together.
        let whole = |e: &&mut Entry| {
            ["out", "with", "kind"].iter().all(|key| e.line[key] == line[key])
                && (0..2).all(|i| e.line["part"][i] == line["part"][i])
                && e.parts.iter().all(|p| p.0 != part.0)
        };
        match entries.iter_mut().rev().find(|e| place.is_some() && whole(e)) {
            Some(entry) => entry.parts.push(part),
            None => entries.push(Entry { line, parts: vec![part], count: 1 }),
        }
    }
    // One that came again and again is one entry, with the time of the last.
    entries.dedup_by(|new, old| {
        let same = new.same(old);
        if same {
            old.count += 1;
            old.line = new.line.take();
        }
        same
    });
    entries
}

impl Phones {
    /// What the phone with this id sent and got, the newest first, as `Native.kt` describes it.
    pub fn log(&self, id: &str) -> Result<Value, String> {
        let all = match fs::read(self.folder.dir(id)?.join(FILE)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => vec![],
            all => all.map_err(failed)?,
        };
        let mut names = HashMap::from([(NEMU.to_owned(), "Nemu".to_owned())]);
        let mut shown: Vec<_> = read_entries(&all).into_iter().rev().map(|entry| {
            let with = entry.line["with"].as_str().unwrap_or_default().to_owned();
            let find = || self.folder.with_number(&with).map_or_else(String::new, |(_, _, d)| text(&d, "name").to_owned());
            let name = names.entry(with.clone()).or_insert_with(find).clone();
            entry.show(name)
        }).collect();
        // A call is written at its end, with the time of its beginning.
        shown.sort_by_key(|e| std::cmp::Reverse(e["at"].as_u64()));
        Ok(shown.into())
    }

    pub fn clear_log(&self, id: &str) -> Result<(), String> {
        let _lock = LOCK.lock().unwrap();
        match fs::remove_file(self.folder.dir(id)?.join(FILE)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(failed(e)),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::phones;
    use super::*;
    use crate::storage::testing::Temp;

    fn says(text: &str) -> Value {
        text_entry(false, NEMU, 1, &Text::write(text, 1).unwrap()[0], "arrived").unwrap()
    }

    fn texts(log: &Value) -> Vec<(&str, u64)> {
        log.as_array().unwrap().iter().map(|e| (e["text"].as_str().unwrap(), e["count"].as_u64().unwrap())).collect()
    }

    #[test]
    fn a_broken_line_loses_only_itself_and_repeated_ones_are_one() {
        let temp = Temp::new("log");
        let phones = phones(&temp);
        let id = phones.add("RM-561", None, None, "A", BUILT_IN).unwrap();
        let dir = phones.folder.dir(&id).unwrap();
        assert_eq!(phones.log(&id).unwrap(), json!([]));
        add(&dir, &says("one"));
        let mut file = File::options().append(true).open(dir.join(FILE)).unwrap();
        file.write_all(b"\n{\"at\": 1000, \"kind\": \"te\xff").unwrap(); // the process was killed here
        add(&dir, &says("two"));
        add(&dir, &says("two"));
        add(&dir, &says("one"));
        assert_eq!(texts(&phones.log(&id).unwrap()), [("one", 1), ("two", 2), ("one", 1)]);
        for part in Text::write(&"long ".repeat(60), 7).unwrap() {
            add(&dir, &text_entry(true, NEMU, 2, &part, "sent").unwrap());
        }
        assert_eq!(texts(&phones.log(&id).unwrap())[0], (&"long ".repeat(60)[..], 1), "its parts are one message");
        phones.clear_log(&id).unwrap();
        phones.clear_log(&id).unwrap();
        assert_eq!(phones.log(&id).unwrap(), json!([]));
    }

    #[test]
    fn the_file_has_an_end_and_the_newest_stay() {
        let temp = Temp::new("log-end");
        fs::create_dir_all(&temp.0).unwrap();
        let long = "x".repeat(LONGEST);
        for i in 0..1200 {
            add(&temp.0, &multimedia_entry(true, NEMU, i, &format!("{i} {long}"), "sent"));
            assert!(fs::metadata(temp.0.join(FILE)).unwrap().len() <= LARGEST as u64);
        }
        let all = read_entries(&fs::read(temp.0.join(FILE)).unwrap());
        assert!(all.len() > 200 && all.last().unwrap().line["at"] == 1_199_000);
    }
}
