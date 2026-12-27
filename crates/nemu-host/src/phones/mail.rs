//! The message centre: text messages between the phones here, and to Nemu itself.
//!
//! A message is one small file. It waits in the folder `mail` of the phone it is for, so it does
//! not matter which process has that phone, or whether it is on. What is for Nemu stays in the
//! folder `messages` until the user deletes it. **Nothing leaves this device.**
//!
//! Any program on a phone can send, with any content. So there are limits, and only what is
//! shown to the user is looked into.

use std::collections::VecDeque;
use std::sync::atomic::AtomicU32;
use std::time::Instant;

use nemu_gsm::text::{Sent, Text};
use nemu_gsm::{smart, Cell};
use sha2::{Digest, Sha256};

use super::*;

/// Nemu's own number: its name on the keys.
const NEMU: &str = "6368";
pub(super) const BOX: &str = "mail";
const STORE: &str = "messages";

/// Messages that wait for a phone, and those of them from one number. A long text is several.
const WAITING: usize = 200;
const FROM_ONE: usize = 40;
/// The same in Nemu's store.
const STORED: usize = 1000;
const STORED_FROM_ONE: usize = 250;
/// A phone can send so many in this time.
const RATE: (usize, Duration) = (60, Duration::from_secs(600));
/// Between two looks for new messages.
const LOOK: Duration = Duration::from_secs(1);
/// The cause "memory capacity exceeded", and when to try again.
const FULL: u8 = 22;
const TRY_AGAIN: Duration = Duration::from_secs(60);

/// The numbers for the phone with this id, in the order in which they are tried: 6 digits, the first
/// one 2 to 8. No emergency number begins like that, and 700,000 are enough that two phones of
/// different devices rarely have the same. Everybody who knows the id gets the same ones.
pub(super) fn numbers(id: &str) -> impl Iterator<Item = String> + '_ {
    (0u32..).map(move |i| {
        let hash = Sha256::digest([b"nemu number", id.as_bytes(), &i.to_be_bytes()].concat());
        let hash = u64::from_be_bytes(*hash.first_chunk().expect("it has 32"));
        (200_000 + hash % 700_000).to_string()
    })
}

fn is_number(number: &str) -> bool {
    number.len() == 6 && number.bytes().all(|c| c.is_ascii_digit()) && (b'2'..=b'8').contains(&number.as_bytes()[0])
}

impl Folder {
    /// Give a phone its number for good, if it has none or another phone here has the same.
    pub(super) fn set_number(&self, id: &str, d: &mut Description) {
        let others = self.dirs().into_iter().filter(|(other, dir)| other != id && is_phone(dir));
        let taken: Vec<_> = others.filter_map(|(_, dir)| Some(text(&read(&dir)?, "number").to_owned())).collect();
        let free = |number: &str| is_number(number) && !taken.iter().any(|t| t == number);
        if !free(text(d, "number")) {
            let number = numbers(id).find(|n| free(n)).expect("there are more numbers than phones");
            d.insert("number".into(), number.into());
        }
    }

    /// Whom the phone with this id can write to, Nemu first.
    pub(super) fn names(&self, id: &str) -> Vec<(String, String)> {
        let others = self.dirs().into_iter().filter(|(other, dir)| other != id && is_phone(dir));
        let mut names: Vec<_> = others.filter_map(|(_, dir)| read(&dir)).map(|d| (text(&d, "name").to_owned(), text(&d, "number").to_owned())).collect();
        names.retain(|name| is_number(&name.1));
        names.sort();
        [vec![("Nemu".into(), NEMU.into())], names].concat()
    }

    /// Id, folder and description of the phone with this number.
    fn with_number(&self, number: &str) -> Option<(String, PathBuf, Description)> {
        let phones = self.dirs().into_iter().filter(|(_, dir)| is_phone(dir));
        phones.filter_map(|(id, dir)| Some((id, read(&dir)?)).map(|(id, d)| (id, dir, d))).find(|p| text(&p.2, "number") == number)
    }

    fn mail_store(&self) -> PathBuf {
        self.data.join(STORE)
    }
}

/// A message on its way, or in the store.
#[derive(Debug, Clone, PartialEq)]
struct Message {
    from: String,
    /// When it was sent, in seconds since 1970, and the time zone in quarters of an hour.
    at: (u64, i8),
    content: Content,
}

#[derive(Debug, Clone, PartialEq)]
enum Content {
    /// With the number under which the sender wants to know that it has arrived.
    Text(Text, Option<u8>),
    /// The message to `from` with this number has arrived, at this time.
    Arrived(u8, (u64, i8)),
}

fn time() -> (u64, i8) {
    let now = chrono::Local::now();
    (now.timestamp().max(0) as u64, (now.offset().local_minus_utc() / (15 * 60)) as i8)
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let digit = |c: u8| char::from(c).to_digit(16).map(|d| d as u8);
    text.as_bytes().chunks(2).map(|pair| Some(digit(pair[0])? << 4 | digit(*pair.get(1)?)?)).collect()
}

impl Message {
    fn to_json(&self) -> Value {
        let mut json = json!({"from": self.from, "at": self.at.0, "zone": self.at.1});
        let more = match &self.content {
            Content::Text(t, report) => json!({
                "protocol": t.protocol, "coding": t.coding, "header": t.header, "length": t.length, "data": hex(&t.data), "report": report,
            }),
            Content::Arrived(number, at) => json!({"arrived": number, "then": at.0, "thenZone": at.1}),
        };
        json.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json
    }

    fn from_json(d: &Description) -> Option<Self> {
        let small = |key: &str| u8::try_from(d.get(key)?.as_u64()?).ok();
        let time = |at: &str, zone: &str| Some((d.get(at)?.as_u64()?, i8::try_from(d.get(zone)?.as_i64()?).ok()?));
        let content = match small("arrived") {
            Some(number) => Content::Arrived(number, time("then", "thenZone")?),
            None => {
                let header = flag(d, "header");
                let text = Text { protocol: small("protocol")?, coding: small("coding")?, header, length: small("length")?, data: unhex(text(d, "data"))? };
                text.fits().then(|| Content::Text(text, small("report")))?
            }
        };
        Some(Message { from: text(d, "from").into(), at: time("at", "zone")?, content })
    }

    fn read(file: &Path) -> Option<Self> {
        Self::from_json(&serde_json::from_slice(&fs::read(file).ok()?).ok()?)
    }

    /// As the phone gets it.
    fn deliver(&self) -> Vec<u8> {
        match &self.content {
            Content::Text(text, _) => text.deliver(&self.from, self.at),
            Content::Arrived(number, then) => nemu_gsm::text::report(*number, &self.from, self.at, *then),
        }
    }
}

/// The messages in a folder, the oldest first. The name of each says who sent it.
fn files(folder: &Path) -> Vec<PathBuf> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    let mut files: Vec<_> = files.filter(|f| f.extension().is_some_and(|e| e == "json")).collect();
    files.sort();
    files
}

fn stem(file: &Path) -> &str {
    file.file_stem().and_then(|n| n.to_str()).unwrap_or_default()
}

/// `false` if there is no room, or the disk is full.
fn put(folder: &Path, message: &Message, (most, from_one): (usize, usize)) -> bool {
    /// So that the parts of a long text stay in order.
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let (there, from) = (files(folder), format!("-{}", message.from));
    if there.len() >= most || there.iter().filter(|f| stem(f).ends_with(&from)).count() >= from_one {
        return false;
    }
    let name = format!("{:011}-{:010}{from}.json", message.at.0, COUNT.fetch_add(1, Ordering::Relaxed));
    let written = fs::create_dir_all(folder).and_then(|()| storage::replace(&folder.join(name), message.to_json().to_string().as_bytes()));
    written.inspect_err(|e| complain(format_args!("a message was not kept: {e}"))).is_ok()
}

/// What a running phone has to do with it.
pub(crate) struct Mail {
    folder: Arc<Folder>,
    dir: PathBuf,
    number: String,
    /// When it sent its last messages.
    sent: VecDeque<Instant>,
    /// The message that the phone is getting.
    coming: Option<(PathBuf, Message)>,
    /// When to look for the next one.
    look: Instant,
}

impl Mail {
    pub(super) fn new(folder: Arc<Folder>, id: &str) -> Option<Self> {
        let dir = folder.dir(id).ok()?;
        let number = text(&read(&dir)?, "number").to_owned();
        Some(Mail { folder, dir, number, sent: VecDeque::new(), coming: None, look: Instant::now() })
    }

    /// After every run of the phone.
    pub fn step(&mut self, cell: &mut Cell) {
        if let Some(sent) = cell.take_sent() {
            cell.answer_sent(self.accept(sent));
        }
        if let Some(result) = cell.take_delivered() {
            if let Some((file, message)) = self.coming.take() {
                self.arrived(result, &file, &message);
            }
        }
        if self.coming.is_none() && self.look <= Instant::now() && cell.can_deliver() {
            self.look = Instant::now() + LOOK;
            let Some(file) = files(&self.dir.join(BOX)).into_iter().next() else { return };
            match Message::read(&file) {
                Some(message) => {
                    cell.deliver(message.deliver());
                    self.coming = Some((file, message));
                }
                None => drop(fs::remove_file(file)), // not one of ours
            }
        }
    }

    /// A message from the phone. `false` if there is no such number, or too many messages.
    fn accept(&mut self, sent: Sent) -> bool {
        self.sent.retain(|at| at.elapsed() < RATE.1);
        if self.sent.len() >= RATE.0 {
            return false;
        }
        self.sent.push_back(Instant::now());
        let at = time();
        let mut message = Message { from: self.number.clone(), at, content: Content::Text(sent.text, None) };
        // Another way out belongs here, for numbers that are not Nemu's.
        if sent.to == NEMU {
            let done = put(&self.folder.mail_store(), &message, (STORED, STORED_FROM_ONE));
            if let Some(number) = sent.report.filter(|_| done) {
                let report = Message { from: sent.to, at, content: Content::Arrived(number, at) };
                put(&self.dir.join(BOX), &report, (WAITING, FROM_ONE));
            }
            return done;
        }
        let Some((_, dir, _)) = self.folder.with_number(&sent.to) else { return false };
        if let Content::Text(_, report) = &mut message.content {
            *report = sent.report;
        }
        put(&dir.join(BOX), &message, (WAITING, FROM_ONE))
    }

    fn arrived(&mut self, result: Result<(), u8>, file: &Path, message: &Message) {
        if let Err(cause) = result {
            complain(format_args!("the phone refused a text message, cause {cause}"));
        }
        if result == Err(FULL) {
            self.look = Instant::now() + TRY_AGAIN;
            return;
        }
        let _ = fs::remove_file(file);
        self.look = Instant::now(); // the next part
        let Content::Text(_, Some(number)) = message.content else { return };
        if let (Ok(()), Some((_, dir, _))) = (result, self.folder.with_number(&message.from)) {
            let report = Message { from: self.number.clone(), at: message.at, content: Content::Arrived(number, time()) };
            put(&dir.join(BOX), &report, (WAITING, FROM_ONE));
        }
    }
}

/// One message to Nemu, which can be several text messages: part and file of each.
struct Whole {
    from: String,
    at: u64,
    count: usize,
    number: Option<u16>,
    parts: Vec<(u8, PathBuf, Text)>,
}

impl Whole {
    fn id(&self) -> &str {
        stem(&self.parts[0].1)
    }

    /// Everything in the store, the oldest first.
    fn all(store: &Path) -> Vec<Whole> {
        let mut all: Vec<Whole> = vec![];
        for file in files(store) {
            let Some(Message { from, at, content: Content::Text(text, _) }) = Message::read(&file) else { continue };
            let (number, count, part) = text.read_header().part.map_or((None, 1, 1), |(n, count, part)| (Some(n), count.into(), part));
            let fits = |w: &&mut Whole| number.is_some() && w.number == number && w.from == from && w.count == count && w.parts.iter().all(|p| p.0 != part);
            match all.iter_mut().rev().find(fits) {
                Some(whole) => whole.parts.push((part, file, text)),
                None => all.push(Whole { from, at: at.0, count, number, parts: vec![(part, file, text)] }),
            }
        }
        all
    }

    /// For the user; `full` with everything that is needed to play or draw it.
    fn show(&self, folder: &Folder, full: bool) -> Value {
        let mut parts: Vec<_> = self.parts.iter().map(|p| (p.0, &p.2)).collect();
        parts.sort_by_key(|p| p.0);
        let complete = parts.len() == self.count;
        let data = || parts.iter().flat_map(|p| p.1.content()).copied().collect::<Vec<_>>();
        let port = parts[0].1.read_header().port;
        let sender = folder.with_number(&self.from);
        let mut shown = json!({
            "id": self.id(), "from": self.from, "phone": sender.as_ref().map_or("", |s| &s.0), "name": sender.as_ref().map_or("", |s| text(&s.2, "name")),
            "at": self.at * 1000, "complete": complete, "kind": "other", "text": "",
        });
        match port {
            None => {
                let texts: Option<String> = parts.iter().map(|p| p.1.read()).collect();
                if let Some(text) = texts {
                    (shown["kind"], shown["text"]) = ("text".into(), text.into());
                }
            }
            Some(smart::TUNE) if complete => {
                if let Some(tune) = smart::tune(&data()) {
                    (shown["kind"], shown["text"]) = ("tune".into(), tune.name.into());
                    if full {
                        shown["notes"] = tune.notes.iter().map(|n| json!([n.0, n.1])).collect();
                    }
                }
            }
            Some(smart::PICTURE) if complete => {
                if let Some(picture) = smart::picture(&data()) {
                    (shown["kind"], shown["text"]) = ("picture".into(), picture.text.into());
                    if full {
                        (shown["width"], shown["height"], shown["dots"]) = (picture.width.into(), picture.height.into(), hex(&picture.dots).into());
                    }
                }
            }
            _ => {}
        }
        shown
    }
}

impl Phones {
    /// What the phones here have sent to Nemu, the newest first, as `Native.kt` describes it.
    pub fn messages(&self) -> Value {
        Whole::all(&self.folder.mail_store()).iter().rev().map(|w| w.show(&self.folder, false)).collect()
    }

    fn message_with(&self, id: &str) -> Result<Whole, String> {
        let found = Whole::all(&self.folder.mail_store()).into_iter().find(|w| w.id() == id);
        found.ok_or_else(|| "this message does not exist any more".into())
    }

    /// One of them, with the notes of a tune or the dots of a picture.
    pub fn message(&self, id: &str) -> Result<Value, String> {
        Ok(self.message_with(id)?.show(&self.folder, true))
    }

    pub fn delete_message(&self, id: &str) -> Result<(), String> {
        self.message_with(id)?.parts.iter().try_for_each(|p| fs::remove_file(&p.1)).map_err(failed)
    }

    /// Send a message on to a phone, as it is. It comes from Nemu's number.
    pub fn forward_message(&self, id: &str, phone: &str) -> Result<(), String> {
        self.send(phone, Some(self.message_with(id)?.parts.into_iter().map(|p| p.2).collect()))
    }

    /// Put messages of Nemu's into the box of a phone.
    fn send(&self, phone: &str, texts: Option<Vec<Text>>) -> Result<(), String> {
        let (folder, texts) = (self.folder.dir(phone)?.join(BOX), texts.ok_or("this cannot be sent")?);
        let at = time();
        let all = texts.into_iter().all(|text| {
            let message = Message { from: NEMU.into(), at, content: Content::Text(text, None) };
            put(&folder, &message, (WAITING, FROM_ONE))
        });
        if all { Ok(()) } else { Err("too many messages wait for this phone".into()) }
    }

    /// Send a text to a phone. If it is off, it gets it later.
    pub fn send_text(&self, phone: &str, text: &str) -> Result<(), String> {
        self.send(phone, Text::write(text, part_number()))
    }

    /// Send a tune, in the text form RTTTL.
    pub fn send_tune(&self, phone: &str, tune: &str) -> Result<(), String> {
        let data = smart::tune_from_text(tune).ok_or("this is not a tune")?;
        self.send(phone, Text::to_port(smart::TUNE, &data, part_number()))
    }

    /// Send a picture with a text. `dots` has a bit for each dot, in hexadecimal digits; each row
    /// begins with a new octet.
    pub fn send_picture(&self, phone: &str, [width, height]: [u8; 2], dots: &str, text: &str) -> Result<(), String> {
        let picture = unhex(dots).and_then(|dots| smart::Picture { width, height, dots, text: text.into() }.encode());
        self.send(phone, Text::to_port(smart::PICTURE, &picture.ok_or("this is not a picture")?, part_number()))
    }
}

/// By this a phone knows which parts belong together.
fn part_number() -> u8 {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    (now() / 1000) as u8 ^ (NEXT.fetch_add(1, Ordering::Relaxed) as u8).wrapping_mul(37)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{dir, phones};
    use super::*;
    use crate::storage::testing::Temp;

    fn number(phones: &Phones, id: &str) -> String {
        phones.list().as_array().unwrap().iter().find(|p| p["id"] == *id).unwrap()["number"].as_str().unwrap().into()
    }

    fn mail(phones: &Phones, id: &str) -> Mail {
        Mail::new(phones.folder.clone(), id).unwrap()
    }

    fn sent(to: &str, text: &str, report: Option<u8>) -> Vec<Sent> {
        Text::write(text, 1).unwrap().into_iter().map(|text| Sent { to: to.into(), report, text }).collect()
    }

    fn waiting(phones: &Phones, temp: &Temp, id: &str) -> Vec<Message> {
        let _ = phones;
        files(&dir(temp, id).join(BOX)).iter().map(|f| Message::read(f).unwrap()).collect()
    }

    fn add(phones: &Phones, name: &str) -> String {
        phones.add("RM-561", None, None, name, BUILT_IN).unwrap()
    }

    #[test]
    fn numbers_stay_and_are_unlike_real_ones() {
        assert_eq!(numbers("a").take(2).collect::<Vec<_>>(), numbers("a").take(2).collect::<Vec<_>>());
        assert!(numbers("0123").take(1000).all(|n| is_number(&n)));
        let temp = Temp::new("numbers");
        let phones = phones(&temp);
        let (a, b) = (add(&phones, "A"), add(&phones, "B"));
        assert_eq!(number(&phones, &a), numbers(&a).next().unwrap());
        assert_ne!(number(&phones, &a), number(&phones, &b));
        let before = number(&phones, &a);
        assert_eq!(phones.folder.names(&b), [("Nemu".into(), NEMU.into()), ("A".into(), before.clone())]);
        phones.change(&a, json!({"name": "C"}).as_object().unwrap()).unwrap();
        assert_eq!(number(&phones, &a), before);
        assert!(phones.change(&a, json!({"number": "234567"}).as_object().unwrap()).is_err());
        // two phones with the same: the one that asks gets its next one
        let mut d = read(&dir(&temp, &b)).unwrap();
        d.insert("number".into(), before.clone().into());
        phones.folder.set_number(&b, &mut d);
        assert_eq!(text(&d, "number"), numbers(&b).next().unwrap());
    }

    #[test]
    fn a_message_waits_for_its_phone_and_the_sender_hears_of_it() {
        let temp = Temp::new("mail");
        let phones = phones(&temp);
        let (a, b) = (add(&phones, "A"), add(&phones, "B"));
        let (mut of_a, mut of_b) = (mail(&phones, &a), mail(&phones, &b));
        let long = "Grüße an alle. ".repeat(20);
        for part in sent(&number(&phones, &b), &long, Some(5)) {
            assert!(of_a.accept(part));
        }
        for to in ["234567", "112", "+491701234567", ""] {
            assert!(!of_a.accept(sent(to, "x", None).remove(0)), "{to}");
        }
        let there = waiting(&phones, &temp, &b);
        let read = there.iter().map(|m| match &m.content {
            Content::Text(text, Some(5)) => text.read().unwrap(),
            other => panic!("{other:?}"),
        });
        assert_eq!(read.collect::<String>(), long);
        assert_eq!(there[0].from, number(&phones, &a));

        let file = files(&dir(&temp, &b).join(BOX)).remove(0);
        of_b.arrived(Err(FULL), &file, &there[0]);
        assert!(file.exists() && of_b.look > Instant::now(), "a full phone gets it later");
        of_b.arrived(Ok(()), &file, &there[0]);
        assert!(!file.exists());
        assert!(matches!(&waiting(&phones, &temp, &a)[..], [Message { content: Content::Arrived(5, _), from, .. }] if *from == number(&phones, &b)));
        phones.delete(&b).unwrap();
        assert!(!dir(&temp, &b).exists());
    }

    #[test]
    fn nobody_can_fill_the_box_of_another_or_send_for_ever() {
        let temp = Temp::new("limits");
        let phones = phones(&temp);
        let ids: Vec<_> = ["A", "B", "C"].map(|name| add(&phones, name)).into();
        let to = number(&phones, &ids[2]);
        let (mut a, mut b) = (mail(&phones, &ids[0]), mail(&phones, &ids[1]));
        let accepted = |mail: &mut Mail, to: &str| (0..100).filter(|_| mail.accept(sent(to, "x", None).remove(0))).count();
        assert_eq!(accepted(&mut a, &to), FROM_ONE);
        assert!(b.accept(sent(&to, "x", None).remove(0)));
        assert_eq!(accepted(&mut b, NEMU), RATE.0 - 1);
    }

    #[test]
    fn what_is_sent_to_nemu_can_be_read_forwarded_and_deleted() {
        let temp = Temp::new("store");
        let phones = phones(&temp);
        let (a, b) = (add(&phones, "Snake"), add(&phones, "B"));
        let mut mail = mail(&phones, &a);
        let long = "x".repeat(300);
        let tune = smart::tune_from_text("Scale:d=4,o=5,b=100:c,d,e").unwrap();
        let picture = smart::Picture { width: 16, height: 1, dots: vec![0xF0, 0x0F], text: "Hi".into() }.encode().unwrap();
        let mut all = sent(NEMU, &long, Some(1));
        all.extend([(smart::TUNE, &tune), (smart::PICTURE, &picture), (0x23F4, &picture)].iter().flat_map(|(port, data)| {
            Text::to_port(*port, data, 2).unwrap().into_iter().map(|text| Sent { to: NEMU.into(), report: None, text })
        }));
        all.push(sent(NEMU, &long, None).remove(1));
        for one in all {
            assert!(mail.accept(one));
        }
        assert_eq!(waiting(&phones, &temp, &a).len(), 2, "a report for each part that wanted one");
        let list = phones.messages();
        let of = |key: &str| list.as_array().unwrap().iter().map(|m| m[key].clone()).collect::<Vec<_>>();
        assert_eq!(of("kind"), ["text", "other", "picture", "tune", "text"]);
        assert_eq!(of("complete"), [false, true, true, true, true]);
        assert_eq!((&of("text")[4], &of("name")[4], &of("phone")[4]), (&json!(long), &json!("Snake"), &json!(a)));
        let id = |i: usize| of("id")[i].as_str().unwrap().to_owned();
        assert_eq!(phones.message(&id(3)).unwrap()["notes"][0][0].as_f64().unwrap().round(), 523.0);
        assert_eq!(phones.message(&id(2)).unwrap()["dots"], "f00f");

        phones.forward_message(&id(4), &b).unwrap();
        assert_eq!(waiting(&phones, &temp, &b).iter().map(|m| &m.from[..]).collect::<Vec<_>>(), [NEMU; 2]);
        phones.delete_message(&id(4)).unwrap();
        assert_eq!(phones.messages().as_array().unwrap().len(), 4);
        for wrong in ["", "../x", "nothing"] {
            assert!(phones.message(wrong).is_err() && phones.delete_message(wrong).is_err());
        }
        phones.send_text(&b, "Hello").unwrap();
        phones.send_tune(&b, "A:d=4,o=5,b=63:a").unwrap();
        phones.send_picture(&b, [8, 1], "ff", "").unwrap();
        assert!(phones.send_tune(&b, "x").is_err() && phones.send_picture(&b, [8, 2], "ff", "").is_err() && phones.send_text(&b, "").is_err());
        assert_eq!(waiting(&phones, &temp, &b).len(), 5);
    }
}
