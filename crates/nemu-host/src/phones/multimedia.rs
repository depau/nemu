//! MMS stays here, in the receiving phone's folder, until its acknowledgement or expiry.
//! Only the synthetic packet connection can call the centre; it opens no listening socket.

use nemu_gsm::mms::{self, Pdu};
use super::*;

pub(in crate::phones) const BOX: &str = "multimedia";
const WAITING: usize = 40;
const FROM_ONE: usize = 10;
const STORED: usize = 100;
const STORED_FROM_ONE: usize = 25;
const RATE: usize = 10;
const WINDOW: Duration = Duration::from_secs(600);
/// The longest that a notification that no phone has answered waits before it is sent again,
/// doubling from two minutes; the date of the file says when. A phone whose user saves the
/// settings in between fetches the picture then, without anyone sending it again; one that has
/// none gets its note again. The fetch takes the message away, and with it the repeats.
pub(in crate::phones) const REOFFER: Duration = Duration::from_secs(30 * 60);
/// The shortest wait for a repeated notification.
const SOONEST: Duration = Duration::from_secs(2 * 60);
/// Of a picture from the user, which leaves room for its text.
const PICTURE: u64 = 280 * 1024;
const FILE_SIZE: u64 = (mms::MAX_SIZE * 2 + 4096) as u64;

pub(crate) struct Centre {
    folder: Arc<Folder>,
    dir: PathBuf,
    number: String,
    sent: VecDeque<Instant>,
}

struct Multimedia {
    id: String,
    from: String,
    to: String,
    at: u64,
    data: Vec<u8>,
}

/// The time in a message, for the phone. It should be that of Greenwich, and the phone shows it by its own time zone. But the
/// zone of a phone in Nemu stays at Greenwich, while its clock shows our local time.
fn shown(at: u64) -> u64 {
    at.saturating_add_signed(i64::from(time().1) * 15 * 60)
}

fn valid_id(id: &str) -> bool { id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()) }

fn files(folder: &Path) -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path())
        .filter(|f| f.extension().is_some_and(|e| e == "json" || e == "notified")).collect();
    files.sort();
    files
}

impl Multimedia {
    fn read(path: &Path) -> Option<Self> {
        use std::io::Read;
        let mut bytes = Vec::new();
        File::open(path).ok()?.take(FILE_SIZE + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() as u64 > FILE_SIZE { return None; }
        let d: Description = serde_json::from_slice(&bytes).ok()?;
        let id = text(&d, "id").to_owned();
        if !valid_id(&id) { return None; }
        let data = unhex(text(&d, "data"))?;
        Pdu::read(&data)?.parts()?;
        Some(Self { id, from: text(&d, "from").into(), to: text(&d, "to").into(), at: d.get("at")?.as_u64()?, data })
    }

    fn write(&self, path: &Path) -> io::Result<()> {
        fs::create_dir_all(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        let d = json!({"id": self.id, "from": self.from, "to": self.to, "at": self.at, "data": hex(&self.data)});
        storage::replace(path, d.to_string().as_bytes())
    }

    fn show(&self, folder: &Folder, full: bool) -> Value {
        let sender = folder.with_number(&self.from);
        let pdu = Pdu::read(&self.data);
        let mut shown = json!({
            "id": self.id, "from": self.from, "phone": sender.as_ref().map_or("", |s| &s.0),
            "name": sender.as_ref().map_or("", |s| text(&s.2, "name")), "at": self.at.saturating_mul(1000),
            "kind": "multimedia", "complete": true, "text": "", "subject": pdu.as_ref().map(Pdu::subject).unwrap_or_default(),
        });
        if let Some(parts) = pdu.and_then(|p| p.parts()) {
            shown["text"] = parts.iter().filter_map(|p| p.text.as_deref()).collect::<Vec<_>>().join("\n").into();
            if full {
                shown["parts"] = parts.iter().map(|p| json!({"type": p.kind, "name": p.name, "text": p.text, "data": hex(p.data)})).collect();
            }
        }
        shown
    }
}

/// The subject and the texts of a message.
fn words(data: &[u8]) -> String {
    let Some(pdu) = Pdu::read(data) else { return String::new() };
    let texts = pdu.parts().unwrap_or_default().into_iter().filter_map(|p| p.text);
    let all: Vec<_> = std::iter::once(pdu.subject()).chain(texts).filter(|t| !t.is_empty()).collect();
    all.join("\n")
}

fn lock(folder: &Folder) -> Option<crate::system::Lock> {
    let store = folder.data.join(BOX);
    fs::create_dir_all(&store).ok()?;
    storage::lock(&store).ok()
}

fn find(folder: &Path, id: &str) -> Option<(PathBuf, Multimedia)> {
    if !valid_id(id) { return None; }
    let path = files(folder).into_iter().find(|f| stem(f).split('-').next() == Some(id))?;
    Some((path.clone(), Multimedia::read(&path)?))
}

fn room(folder: &Path, from: &str, stored: bool) -> bool {
    let all = files(folder);
    let suffix = format!("-{from}");
    let (total, one) = if stored { (STORED, STORED_FROM_ONE) } else { (WAITING, FROM_ONE) };
    all.len() < total && all.iter().filter(|p| stem(p).ends_with(&suffix)).count() < one
}

/// The message itself is durable before the SMS is queued. A crash between the two writes can
/// repeat a notification, but cannot lose the attachment.
pub(super) fn offer(folder: &Folder, dir: &Path) {
    let Some(_lock) = lock(folder) else { return };
    let now = time().0;
    for path in files(&dir.join(BOX)) {
        let notified = path.extension().is_some_and(|e| e == "notified");
        // The date of the file is that of the next notification: the last one pushed, and its
        // age, at most again. A date more than [REOFFER] ahead means the clock was changed: due.
        if notified && fs::metadata(&path).and_then(|m| m.modified()).ok().is_some_and(|at| {
            match at.duration_since(SystemTime::now()) {
                Ok(ahead) => ahead <= REOFFER,
                Err(_) => false,
            }
        }) {
            continue;
        }
        let Some(message) = Multimedia::read(&path) else { continue };
        if now.saturating_sub(message.at) >= mms::LIFETIME {
            let _ = fs::remove_file(path);
            continue;
        }
        let Some(texts) = mms::notification(&message.id, &message.from, message.data.len()) else { continue };
        let all = texts.into_iter().all(|text| {
            let text = Message { from: NEMU.into(), at: time(), content: Content::Text(text, None), remote: None };
            put(&dir.join(super::BOX), &text, (super::WAITING, super::FROM_ONE))
        });
        if all {
            // The next notification comes after the message's own age: two minutes at first,
            // then four, eight, sixteen, [REOFFER], [REOFFER]…
            let wait = SOONEST.max(Duration::from_secs(now.saturating_sub(message.at))).min(REOFFER);
            let _ = File::options().write(true).open(&path).and_then(|f| f.set_modified(SystemTime::now() + wait));
            if !notified { let _ = fs::rename(&path, path.with_extension("notified")); }
        }
        break;
    }
}

impl Centre {
    pub(super) fn new(mail: &Mail) -> Self {
        Self { folder: mail.folder.clone(), dir: mail.dir.clone(), number: mail.number.clone(), sent: VecDeque::new() }
    }

    /// HTTP POST's payload. No number supplied by the phone can change its sender identity.
    pub(crate) fn post(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        let pdu = Pdu::read(data)?;
        let transaction = pdu.transaction()?;
        let version = pdu.version()?;
        let _lock = lock(&self.folder)?;
        match pdu.kind()? {
            0x80 => {
                self.sent.retain(|at| at.elapsed() < WINDOW);
                let result = if self.sent.len() >= RATE { Err(0xc0) } else {
                    self.sent.push_back(Instant::now());
                    self.accept(&pdu)
                };
                Some(mms::confirmation(transaction, version, result.as_deref().map_err(|e| *e)))
            }
            0x83 | 0x85 => {
                // Deferred notifications keep the message. Only Retrieved, Rejected, or a full
                // acknowledgement end it. The URL and transaction belong to this phone only.
                let status = pdu.field(0x95).and_then(|v| v.first()).copied();
                if pdu.kind() == Some(0x85) || matches!(status, Some(0x81 | 0x82)) {
                    if let Some((path, message)) = find(&self.dir.join(BOX), transaction) {
                        if status != Some(0x82) { self.log_taken(&message); }
                        if status != Some(0x82) && pdu.field(0x91) != Some(&[0x81][..]) { self.report(&message); }
                        let _ = fs::remove_file(path);
                    }
                }
                // The settings work: this is the phone's first multimedia answer.
                let _ = fs::write(self.dir.join(crate::storage::MMS_WORKS), []);
                Some(vec![])
            }
            _ => Some(mms::confirmation(transaction, version, Err(0x88))),
        }
    }

    /// The phone has the message. Both ends have it in their logs.
    fn log_taken(&self, message: &Multimedia) {
        log::add(&self.dir, &log::multimedia_entry(false, &message.from, time().0, &words(&message.data), "arrived"));
        if let Some((_, dir, _)) = self.folder.with_number(&message.from) {
            log::mark(&dir, &format!("{}-{}", message.id, message.to), "arrived");
        }
    }

    fn accept(&self, pdu: &Pdu<'_>) -> Result<String, u8> {
        let recipients = pdu.recipients().ok_or(0x89u8)?;
        pdu.parts().ok_or(0x83u8)?;
        let mut targets = Vec::new();
        for to in recipients {
            let folder = if to == NEMU { self.folder.data.join(BOX) } else {
                let (_, dir, description) = self.folder.with_number(&to).ok_or(0x89u8)?;
                if !receives(&code(&description)) { return Err(0x89); }
                dir.join(BOX)
            };
            if !room(&folder, &self.number, to == NEMU) { return Err(0xc0); }
            targets.push((to, folder));
        }
        let id = random_id().map_err(|_| 0xc0u8)?;
        let at = time().0;
        let (mut written, mut entries) = (Vec::new(), Vec::new());
        for (to, folder) in targets {
            let message = Multimedia { data: pdu.retrieve(&id, &self.number, &to, shown(at)).ok_or(0x83u8)?, id: id.clone(), from: self.number.clone(), to, at };
            let path = folder.join(format!("{id}-{}.json", self.number));
            if message.write(&path).is_err() {
                for path in written { let _ = fs::remove_file(path); }
                return Err(0xc0);
            }
            if message.to == NEMU { self.report(&message); }
            let mut entry = log::multimedia_entry(true, &message.to, at, &words(&message.data), if message.to == NEMU { "arrived" } else { "sent" });
            entry["key"] = format!("{id}-{}", message.to).into();
            entries.push(entry);
            written.push(path);
        }
        entries.iter().for_each(|entry| log::add(&self.dir, entry));
        Ok(id)
    }

    fn report(&self, message: &Multimedia) {
        if Pdu::read(&message.data).and_then(|p| p.field(0x86)) != Some(&[0x80][..]) { return; }
        let Some((_, dir, _)) = self.folder.with_number(&message.from) else { return };
        let Some(texts) = mms::push(&mms::delivery(&message.id, &message.to, shown(time().0))) else { return };
        for text in texts {
            let report = Message { from: NEMU.into(), at: time(), content: Content::Text(text, None), remote: None };
            put(&dir.join(super::BOX), &report, (super::WAITING, super::FROM_ONE));
        }
    }

    /// No global lookup: another phone cannot fetch this phone's messages, even with its URL.
    pub(crate) fn get(&self, id: &str) -> Option<Vec<u8>> {
        let _lock = lock(&self.folder)?;
        let (_, message) = find(&self.dir.join(BOX), id)?;
        let works = time().0.saturating_sub(message.at) < mms::LIFETIME;
        // The settings work: this is the phone's first multimedia fetch.
        if works { let _ = fs::write(self.dir.join(crate::storage::MMS_WORKS), []); }
        works.then_some(message.data)
    }
}

pub(super) fn list(folder: &Folder) -> Vec<Value> {
    files(&folder.data.join(BOX)).iter().filter_map(|f| Multimedia::read(f)).map(|m| m.show(folder, false)).collect()
}

/// The multimedia messages that wait in the box of the phone in this folder, one entry each for
/// the list of phones, never what they say. A message that was noticed already is the same file
/// under another ending.
pub(in crate::phones) fn waiting(folder: &Folder, dir: &Path) -> Vec<Value> {
    let mut ids: Vec<String> = vec![];
    files(&dir.join(BOX)).into_iter().filter_map(|f| {
        let message = Multimedia::read(&f)?;
        if ids.contains(&message.id) { return None; }
        ids.push(message.id.clone());
        let name = folder.with_number(&message.from).map_or_else(|| message.from.clone(), |(_, _, d)| text(&d, "name").to_owned());
        Some(json!({"kind": "photo", "from": name, "time": message.at * 1000}))
    }).collect()
}
pub(super) fn show(folder: &Folder, id: &str) -> Option<Value> { Some(find(&folder.data.join(BOX), id)?.1.show(folder, true)) }
pub(super) fn delete(folder: &Folder, id: &str) -> Option<Result<(), String>> {
    let _lock = lock(folder)?;
    let (path, _) = find(&folder.data.join(BOX), id)?;
    Some(fs::remove_file(path).map_err(failed))
}
pub(super) fn forward(folder: &Folder, id: &str, phone: &str) -> Option<Result<(), String>> {
    let _lock = lock(folder)?;
    let (_, message) = find(&folder.data.join(BOX), id)?;
    Some(give(folder, phone, |id, to, at| Pdu::read(&message.data).and_then(|p| p.retrieve(id, NEMU, to, at)).ok_or("this message is damaged".into())))
}

/// Send a picture with a text to a phone, from Nemu's number.
pub(super) fn send_photo(folder: &Folder, phone: &str, from: &Path, text: &str) -> Result<(), String> {
    use std::io::Read;
    let mut picture = Vec::new();
    File::open(from).and_then(|f| f.take(PICTURE + 1).read_to_end(&mut picture)).map_err(failed)?;
    if picture.len() as u64 > PICTURE { return Err("The picture is larger than 280 KB.".into()); }
    let _lock = lock(folder).ok_or("the messages are in use")?;
    give(folder, phone, |id, to, at| mms::picture(&picture, text, id, [NEMU, to], at).ok_or("This is not a JPEG, PNG or GIF picture, or its text is too long.".into()))
}

/// Can a phone of this model receive multimedia messages?
fn receives(model: &str) -> bool {
    crate::model::known(model).is_ok_and(|m| matches!(m.board, crate::model::Board::Rap(_)))
}

/// Put a message into the box of a phone. `write` gets its id, the phone's number, and the time.
fn give(folder: &Folder, phone: &str, write: impl FnOnce(&str, &str, u64) -> Result<Vec<u8>, String>) -> Result<(), String> {
    let dir = folder.dir(phone)?;
    let d = read(&dir).ok_or("its description is damaged")?;
    if !receives(&code(&d)) { return Err("this phone cannot receive MMS".into()); }
    if !room(&dir.join(BOX), NEMU, false) { return Err("too many multimedia messages wait for this phone".into()); }
    let (id, to, at) = (random_id()?, text(&d, "number").to_owned(), time().0);
    let message = Multimedia { data: write(&id, &to, shown(at))?, id, from: NEMU.into(), to, at };
    message.write(&dir.join(BOX).join(format!("{}-{NEMU}.json", message.id))).map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::testing::Temp;
    use crate::phones::tests::phones;

    fn send(to: &str) -> Vec<u8> {
        let mut data = vec![0x8c, 0x80, 0x98, b't', 0, 0x8d, 0x92, 0x97];
        data.extend(to.bytes());
        data.extend([0, 0x89, 1, 0x81, 0x84, 0x83]);
        data.extend(b"Hello picture");
        data
    }

    #[test]
    fn offline_delivery_storage_forwarding_and_recipient_isolation() {
        let temp = Temp::new("multimedia");
        let phones = phones(&temp);
        let a = phones.add("RM-561", None, None, "A", BUILT_IN).unwrap();
        let b = phones.add("RM-561", None, None, "B", BUILT_IN).unwrap();
        let mut a = Centre::new(&Mail::new(phones.folder.clone(), &a).unwrap());
        let b = Centre::new(&Mail::new(phones.folder.clone(), &b).unwrap());
        let reply = a.post(&send(&b.number)).unwrap();
        let pdu = Pdu::read(&reply).unwrap();
        assert_eq!(pdu.field(0x92), Some(&[0x80][..]));
        let value = pdu.field(0x8b).unwrap();
        let id = std::str::from_utf8(&value[..value.len() - 1]).unwrap().to_owned();
        assert!(a.get(&id).is_none());
        let retrieved = b.get(&id).unwrap();
        assert_eq!(Pdu::read(&retrieved).unwrap().parts().unwrap()[0].text.as_deref(), Some("Hello picture"));
        offer(&phones.folder, &b.dir);
        assert!(!files(&b.dir.join(super::super::BOX)).is_empty());
        assert_eq!(files(&b.dir.join(BOX))[0].extension().unwrap(), "notified");
        a.post(&send(NEMU)).unwrap();
        assert_eq!(phones.messages()[0]["kind"], "multimedia");
        let id = phones.messages()[0]["id"].as_str().unwrap().to_owned();
        assert_eq!(phones.message(&id).unwrap()["parts"][0]["text"], "Hello picture");
        assert!(phones.forward_message(&id, "unused").is_err());
        let b_id = phones.list().as_array().unwrap().iter().find(|p| p["name"] == "B").unwrap()["id"].as_str().unwrap().to_owned();
        phones.forward_message(&id, &b_id).unwrap();
        assert_eq!(files(&b.dir.join(BOX)).len(), 2);
        phones.delete_message(&id).unwrap();
        assert!(phones.messages().as_array().unwrap().is_empty());
        let mut b = b;
        let mut ack = vec![0x8c, 0x85, 0x98];
        ack.extend(Pdu::read(&retrieved).unwrap().transaction().unwrap().bytes());
        ack.extend([0, 0x8d, 0x92]);
        b.post(&ack).unwrap();
        assert!(b.get(Pdu::read(&retrieved).unwrap().transaction().unwrap()).is_none());
    }

    #[test]
    fn an_unanswered_notification_is_repeated_not_before_its_time() {
        let temp = Temp::new("multimedia-reoffer");
        let phones = phones(&temp);
        let a = phones.add("RM-561", None, None, "A", BUILT_IN).unwrap();
        let b = phones.add("RM-561", None, None, "B", BUILT_IN).unwrap();
        let mut a = Centre::new(&Mail::new(phones.folder.clone(), &a).unwrap());
        let mut b = Centre::new(&Mail::new(phones.folder.clone(), &b).unwrap());
        let reply = a.post(&send(&b.number)).unwrap();
        let value = Pdu::read(&reply).unwrap().field(0x8b).unwrap();
        let id = std::str::from_utf8(&value[..value.len() - 1]).unwrap().to_owned();
        assert!(!b.dir.join(crate::storage::MMS_WORKS).exists());
        offer(&phones.folder, &b.dir);
        let (file, message) = find(&b.dir.join(BOX), &id).unwrap();
        assert_eq!(file.extension().unwrap(), "notified");
        // The push that already went out is not repeated at once: the file's date is the next
        // one's, two minutes away. The parts already in the phone's mail box must have been
        // taken out first.
        let first = fs::metadata(&file).unwrap().modified().unwrap();
        assert!(first > SystemTime::now());
        let _ = fs::remove_dir_all(b.dir.join(super::super::BOX));
        offer(&phones.folder, &b.dir);
        assert!(files(&b.dir.join(super::super::BOX)).is_empty());
        // A date too far ahead means the clock was changed: the notification is due again.
        let _ = fs::remove_dir_all(b.dir.join(super::super::BOX));
        let _ = File::options().write(true).open(&file).unwrap().set_modified(SystemTime::now() + REOFFER + Duration::from_secs(1));
        offer(&phones.folder, &b.dir);
        assert!(!files(&b.dir.join(super::super::BOX)).is_empty());
        // Once its time has passed, the notification is sent again, for a phone that has
        // saved its settings in between.
        let _ = fs::remove_dir_all(b.dir.join(super::super::BOX));
        let _ = File::options().write(true).open(&file).unwrap().set_modified(SystemTime::now() - Duration::from_secs(1));
        offer(&phones.folder, &b.dir);
        assert_eq!(files(&b.dir.join(super::super::BOX)).len(), 1);
        assert_eq!(files(&b.dir.join(BOX))[0].extension().unwrap(), "notified");
        assert!(!b.dir.join(crate::storage::MMS_WORKS).exists());
        // The answer of the phone ends it, and remembers that its settings work.
        let mut ack = vec![0x8c, 0x85, 0x98];
        ack.extend(Pdu::read(&message.data).unwrap().transaction().unwrap().bytes());
        ack.extend([0, 0x8d, 0x92]);
        b.post(&ack).unwrap();
        assert!(files(&b.dir.join(BOX)).is_empty());
        assert!(b.dir.join(crate::storage::MMS_WORKS).exists());
    }

    #[test]
    fn unknown_numbers_and_limits_refuse_without_storing() {
        let temp = Temp::new("multimedia-limits");
        let phones = phones(&temp);
        let a = phones.add("RM-561", None, None, "A", BUILT_IN).unwrap();
        let mut centre = Centre::new(&Mail::new(phones.folder.clone(), &a).unwrap());
        let reply = centre.post(&send("112")).unwrap();
        assert_ne!(Pdu::read(&reply).unwrap().field(0x92), Some(&[0x80][..]));
        for _ in 1..RATE { let reply = centre.post(&send(NEMU)).unwrap(); assert_eq!(Pdu::read(&reply).unwrap().field(0x92), Some(&[0x80][..])); }
        let reply = centre.post(&send(NEMU)).unwrap();
        assert_eq!(Pdu::read(&reply).unwrap().field(0x92), Some(&[0xc0][..]));
        assert_eq!(phones.messages().as_array().unwrap().len(), RATE - 1);
    }
}
