//! What Nemu does with a phone at the end of its cable: files, contacts, its picture. The results
//! are JSON, as `Native.kt` describes them.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use nemu_usb::contacts::{self, Contact, Kind};
use nemu_usb::files::{Entry, Error, Outcome, Reply, Request, Time};
use serde_json::{json, Map, Value};

use crate::storage::reason;

/// A file that is not complete yet, beside the place where it will be. It goes when this is
/// dropped before [`Part::finish`].
pub(crate) struct Part {
    part: PathBuf,
    to: PathBuf,
}

impl Part {
    pub fn new(to: &Path, number: u64) -> io::Result<(Self, File)> {
        let name = to.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_string_lossy();
        let part = to.with_file_name(format!(".{name}.{}-{number}.part", crate::system::process()));
        let file = File::create_new(&part)?;
        Ok((Part { part, to: to.into() }, file))
    }

    fn finish(self) -> io::Result<()> {
        fs::rename(&self.part, &self.to)
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.part); // not there after `finish`
    }
}

/// A request on its way to the phone's thread, with the number that the frontend knows.
pub(crate) struct Job {
    pub id: u64,
    pub request: Request,
    pub part: Option<Part>,
    /// Work inside Nemu gets the typed answer instead of adding to the frontend's results.
    pub private: Option<Sender<Outcome>>,
}

/// The requests that a [`nemu_usb::Computer`] has, by its own numbers.
#[derive(Default)]
pub(crate) struct Jobs(HashMap<u64, (u64, Option<Part>, Option<Sender<Outcome>>)>);

impl Jobs {
    pub fn add(&mut self, theirs: u64, id: u64, part: Option<Part>, private: Option<Sender<Outcome>>) {
        self.0.insert(theirs, (id, part, private));
    }

    pub fn id(&self, theirs: u64) -> Option<u64> {
        self.0.get(&theirs).map(|j| j.0)
    }

    pub fn theirs(&self, id: u64) -> Option<u64> {
        self.0.iter().find(|(_, j)| j.0 == id).map(|(&theirs, _)| theirs)
    }

    /// Those that have no result yet.
    #[cfg(not(target_family = "wasm"))]
    pub fn all(&self) -> impl Iterator<Item = u64> + '_ {
        self.0.keys().copied()
    }

    /// The results, for the frontend.
    pub fn finish(&mut self, outcomes: Vec<(u64, Outcome)>) -> Vec<Value> {
        let known = outcomes.into_iter().filter_map(|(theirs, outcome)| Some((self.0.remove(&theirs)?, outcome)));
        known.filter_map(|((id, part, private), outcome)| answer(id, part, private, outcome)).collect()
    }

    /// The computer is no longer there.
    pub fn give_up(&mut self) -> Vec<Value> {
        self.0.drain().filter_map(|(_, (id, part, private))| answer(id, part, private, Err(Error::Gone))).collect()
    }
}

/// Finish a request. Private work gets its own answer; the rest goes to the frontend.
pub(crate) fn answer(id: u64, part: Option<Part>, private: Option<Sender<Outcome>>, outcome: Outcome) -> Option<Value> {
    let outcome = outcome.and_then(|reply| {
        part.map_or(Ok(()), Part::finish)?;
        Ok(reply)
    });
    if let Some(private) = private {
        let _ = private.send(outcome);
        return None;
    }
    Some(result(id, outcome))
}

fn result(id: u64, outcome: Outcome) -> Value {
    match outcome {
        Ok(Reply::Done) => json!({"request": id}),
        Ok(Reply::Entries(entries)) => json!({"request": id, "entries": entries.iter().map(entry).collect::<Vec<_>>()}),
        Ok(Reply::Contacts(found)) => {
            json!({"request": id, "contacts": found.iter().map(|(place, c)| contact(*place, c)).collect::<Vec<_>>()})
        }
        Ok(Reply::Contact(place)) => json!({"request": id, "place": place}),
        Err(e) => {
            let text = match &e {
                Error::Io(e) => reason(e),
                e => e.to_string(),
            };
            json!({"request": id, "error": word(&e), "reason": text})
        }
    }
}

fn word(e: &Error) -> &'static str {
    match e {
        Error::NotFound => "notFound",
        Error::Exists => "exists",
        Error::Name => "name",
        Error::Full => "full",
        Error::NoCard => "noCard",
        Error::NotEmpty => "notEmpty",
        Error::System => "system",
        Error::Contact(_) => "contact",
        Error::Refused(_) => "refused",
        Error::NoAnswer => "noAnswer",
        Error::Endless => "endless",
        Error::Gone => "gone",
        Error::Cancelled => "cancelled",
        Error::Io(_) => "here",
    }
}

fn entry(e: &Entry) -> Value {
    let time = |t: &Time| {
        let Time { year, month, day, hour, minute, second } = t;
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}")
    };
    json!({
        "name": e.name, "folder": e.folder, "size": e.size, "changed": e.changed.as_ref().map(time),
        "readOnly": e.read_only, "system": e.system,
    })
}

const KINDS: [(&str, Kind); 5] =
    [("general", Kind::General), ("mobile", Kind::Mobile), ("home", Kind::Home), ("work", Kind::Work), ("fax", Kind::Fax)];

fn contact(place: u16, c: &Contact) -> Value {
    let kind = |kind| KINDS.iter().find(|k| k.1 == kind).expect("all are in there").0;
    let numbers: Vec<_> = c.numbers.iter().map(|(k, number)| json!({"kind": kind(*k), "number": number})).collect();
    json!({
        "place": place, "name": c.name, "first": c.first, "last": c.last, "numbers": numbers,
        "mails": c.mails, "webs": c.webs, "notes": c.notes, "more": c.more,
    })
}

/// A contact as [`contact`] shows it. What is left out is empty. `None` if it is not one.
fn parse(json: &Map<String, Value>) -> Option<Contact> {
    let text = |json: &Value| json.as_str().map(str::to_owned);
    let one = |key| json.get(key).map_or(Some(String::new()), text);
    let list = |key| json.get(key).map_or(Some(&[][..]), |v| v.as_array().map(|a| &a[..]));
    let texts = |key| list(key)?.iter().map(text).collect::<Option<Vec<_>>>();
    let number = |n: &Value| {
        let kind = KINDS.iter().find(|k| n["kind"] == k.0)?.1;
        Some((kind, text(&n["number"])?))
    };
    Some(Contact {
        name: one("name")?,
        first: one("first")?,
        last: one("last")?,
        numbers: list("numbers")?.iter().map(number).collect::<Option<_>>()?,
        mails: texts("mails")?,
        webs: texts("webs")?,
        notes: texts("notes")?,
        more: json.get("more").map_or(Some(false), Value::as_bool)?,
    })
}

/// Add `new`, delete `old`, or replace `old` by `new`. `old` is as the phone gave it. `None` if
/// that makes no sense.
pub fn contact_request(old: Option<&Map<String, Value>>, new: Option<&Map<String, Value>>) -> Option<Request> {
    let old = match old {
        None => None,
        Some(old) => Some((u16::try_from(old.get("place")?.as_u64()?).ok()?, parse(old)?)),
    };
    let new = match new {
        None => None,
        Some(new) => Some(parse(new)?),
    };
    Some(Request::Contacts(match (old, new) {
        (None, Some(new)) => contacts::Request::Add(new),
        (Some((place, old)), Some(new)) => contacts::Request::Change(place, old, new),
        (Some((place, old)), None) => contacts::Request::Delete(place, old),
        (None, None) => return None,
    }))
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn a_file_is_there_only_when_it_is_complete() {
        let dir = std::env::temp_dir().join(format!("nemu-files-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let to = dir.join("photo.jpg");
        fs::write(&to, "old").unwrap();
        let there = || fs::read_dir(&dir).unwrap().count();
        let mut jobs = Jobs::default();

        let (part, mut file) = Part::new(&to, 1).unwrap();
        file.write_all(b"half").unwrap();
        // the writer has ended before the answer comes; Windows keeps a file that is written
        drop(file);
        jobs.add(0, 1, Some(part), None);
        assert_eq!(there(), 2);
        assert_eq!(jobs.give_up(), [json!({"request": 1, "error": "gone", "reason": "the phone is no longer connected"})]);
        assert_eq!((there(), fs::read(&to).unwrap()), (1, b"old".to_vec()));

        let (part, mut file) = Part::new(&to, 2).unwrap();
        file.write_all(b"whole").unwrap();
        drop(file);
        jobs.add(0, 2, Some(part), None);
        assert_eq!(jobs.finish(vec![(7, Ok(Reply::Done)), (0, Ok(Reply::Done))]), [json!({"request": 2})]);
        assert_eq!((there(), fs::read(&to).unwrap()), (1, b"whole".to_vec()));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_contact_comes_back_as_it_was() {
        let all = Contact {
            name: "Ada Lovelace".into(),
            first: "Ada".into(),
            last: "Lovelace".into(),
            numbers: KINDS.iter().map(|k| (k.1, "+44123".into())).collect(),
            mails: vec!["ada@example.org".into()],
            webs: vec!["example.org".into()],
            notes: vec!["\u{1F600} \"note\"".into()],
            more: true,
        };
        let shown = contact(5, &all).to_string();
        let read: Map<String, Value> = serde_json::from_str(&shown).unwrap();
        assert_eq!(parse(&read), Some(all.clone()));
        let Some(Request::Contacts(request)) = contact_request(Some(&read), None) else { panic!() };
        assert_eq!(request, contacts::Request::Delete(5, all));
        let wrong = json!({"numbers": [{"kind": "pager", "number": "1"}]});
        assert!(contact_request(None, wrong.as_object()).is_none() && contact_request(None, None).is_none());
    }
}
