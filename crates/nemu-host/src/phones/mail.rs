//! The message centre: text messages between the phones here, and to Nemu itself.
//!
//! A message is one small file. It waits in the folder `mail` of the phone it is for, so it does
//! not matter which process has that phone, or whether it is on. What is for Nemu stays in the
//! folder `messages` until the user deletes it. Messages for linked devices go through their
//! encrypted group connections; an outbox keeps them for three days while nobody there runs.
//!
//! Any program on a phone can send, with any content. So there are limits, and only what is
//! shown to the user is looked into.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::AtomicU32;
use std::time::Instant;

use nemu_gsm::text::{Sent, Text};
use nemu_gsm::{smart, Cell};
use nemu_group::{PhoneEntry, TextEvent, TextPacket};
use crate::range::Range;
use sha2::{Digest, Sha256};

use super::*;

/// Nemu's own number: its name on the keys.
const NEMU: &str = "6368";
pub(super) const BOX: &str = "mail";
const STORE: &str = "messages";
const OUTBOX: &str = "outbox";
/// A remote message waits this long for its device. One packet is small JSON.
const KEEP: Duration = Duration::from_secs(3 * 24 * 60 * 60);
const PACKET: usize = 4096;
const RESEND: Duration = Duration::from_secs(5);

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

    fn outbox(&self) -> PathBuf {
        self.data.join(OUTBOX)
    }

    fn listings(&self) -> Vec<PhoneEntry> {
        self.dirs()
            .into_iter()
            .filter(|(_, dir)| is_phone(dir))
            .filter_map(|(id, dir)| {
                let d = read(&dir)?;
                Some(PhoneEntry { id: id_bytes(&id)?, name: text(&d, "name").into(), number: text(&d, "number").into(), device: String::new() })
            })
            .collect()
    }

    /// Apply the same rule on both sides: the lower phone id keeps its number. Every other phone
    /// takes its first hashed number that no lower id uses. Only this device writes its own phones.
    pub(crate) fn directory(&self, remote: &[PhoneEntry]) -> (Vec<PhoneEntry>, Vec<PhoneEntry>) {
        let local = self.listings();
        let own: HashSet<_> = local.iter().map(|p| p.id).collect();
        let mut all: Vec<_> = local.iter().cloned().chain(remote.iter().filter(|p| !own.contains(&p.id)).cloned()).collect();
        all.sort_by_key(|p| p.id);
        let mut used = HashSet::new();
        for phone in &mut all {
            if !is_number(&phone.number) || used.contains(&phone.number) {
                phone.number = numbers(&hex(&phone.id)).find(|n| !used.contains(n)).expect("there are more numbers than phones");
            }
            used.insert(phone.number.clone());
        }
        for before in &local {
            let after = all.iter().find(|p| p.id == before.id).unwrap();
            if after.number != before.number {
                let id = hex(&before.id);
                let number = after.number.clone();
                let _ = self.edit(&id, |d| drop(d.insert("number".into(), number.into())));
            }
        }
        let local = all.iter().filter(|p| own.contains(&p.id)).cloned().collect();
        (local, all)
    }

    fn with_id(&self, id: [u8; 16]) -> Option<(String, PathBuf, Description)> {
        let id = hex(&id);
        let dir = self.dir(&id).ok()?;
        Some((id, dir.clone(), read(&dir)?))
    }
}

pub(super) fn id_bytes(id: &str) -> Option<[u8; 16]> {
    unhex(id)?.try_into().ok()
}

/// A message on its way, or in the store.
#[derive(Debug, Clone, PartialEq)]
struct Message {
    from: String,
    /// When it was sent, in seconds since 1970, and the time zone in quarters of an hour.
    at: (u64, i8),
    content: Content,
    /// Where its delivery report goes, and how a repeated packet is recognised.
    remote: Option<Remote>,
}

#[derive(Debug, Clone, PartialEq)]
struct Remote {
    origin: [u8; 16],
    id: [u8; 16],
    device: String,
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
        if let Some(remote) = &self.remote {
            json["origin"] = hex(&remote.origin).into();
            json["packet"] = hex(&remote.id).into();
            json["device"] = remote.device.clone().into();
        }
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
        let remote = match d.get("origin") {
            Some(origin) => {
                let device = text(d, "device");
                if device.chars().count() > 40 || device.chars().any(char::is_control) {
                    return None;
                }
                Some(Remote { origin: id_bytes(origin.as_str()?)?, id: id_bytes(text(d, "packet"))?, device: device.into() })
            }
            None => None,
        };
        let from = text(d, "from");
        if from != NEMU && !is_number(from) {
            return None;
        }
        Some(Message { from: from.into(), at: time("at", "zone")?, content, remote })
    }

    fn read(file: &Path) -> Option<Self> {
        if fs::metadata(file).ok()?.len() > PACKET as u64 {
            return None;
        }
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
    if let Some(remote) = &message.remote {
        let from_device = there.iter().filter_map(|f| Message::read(f)).filter(|m| m.remote.as_ref().is_some_and(|r| r.device == remote.device)).count();
        if from_device >= from_one {
            return false;
        }
    }
    let name = format!("{:011}-{:010}{from}.json", message.at.0, COUNT.fetch_add(1, Ordering::Relaxed));
    let written = fs::create_dir_all(folder).and_then(|()| storage::replace(&folder.join(name), message.to_json().to_string().as_bytes()));
    written.inspect_err(|e| complain(format_args!("a message was not kept: {e}"))).is_ok()
}

/// A message that waits for a linked device.
#[derive(Debug, Clone, PartialEq)]
struct Outgoing {
    id: [u8; 16],
    from: [u8; 16],
    to: [u8; 16],
    device: String,
    expires: u64,
    message: Message,
}

impl Outgoing {
    fn read(file: &Path) -> Option<Self> {
        if fs::metadata(file).ok()?.len() > PACKET as u64 {
            return None;
        }
        let mut d: Description = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
        let id = id_bytes(text(&d, "packetId"))?;
        let from = id_bytes(text(&d, "sender"))?;
        let to = id_bytes(text(&d, "to"))?;
        let device = text(&d, "targetDevice").into();
        let expires = d.get("expires")?.as_u64()?;
        for key in ["packetId", "sender", "to", "targetDevice", "expires"] {
            d.remove(key);
        }
        let message = Message::from_json(&d)?;
        if message.remote.is_some() {
            return None;
        }
        Some(Outgoing { id, from, to, device, expires, message })
    }

    fn write(&self) -> Vec<u8> {
        let mut json = self.message.to_json();
        json["packetId"] = hex(&self.id).into();
        json["sender"] = hex(&self.from).into();
        json["to"] = hex(&self.to).into();
        json["targetDevice"] = self.device.clone().into();
        json["expires"] = self.expires.into();
        json.to_string().into_bytes()
    }
}

/// Lock the outbox against another message centre in this or another process.
fn outbox_lock(folder: &Path) -> Option<File> {
    fs::create_dir_all(folder).ok()?;
    let lock = File::options().create(true).truncate(false).write(true).open(folder.with_extension("lock")).ok()?;
    lock.try_lock().is_ok().then_some(lock)
}

/// What a running phone has to do with it.
pub(crate) struct Mail {
    folder: Arc<Folder>,
    id: [u8; 16],
    dir: PathBuf,
    number: String,
    /// Local and remote phones with their effective numbers.
    phones: Vec<PhoneEntry>,
    /// When it sent its last messages, and when remote devices did.
    sent: VecDeque<Instant>,
    remote_sent: HashMap<String, VecDeque<Instant>>,
    /// The message that the phone is getting.
    coming: Option<(PathBuf, Message)>,
    /// When to look for the next one, and when to try the outbox.
    look: Instant,
    outbox_look: Instant,
    resent: HashMap<[u8; 16], Instant>,
}

impl Mail {
    pub(super) fn new(folder: Arc<Folder>, id: &str) -> Option<Self> {
        let dir = folder.dir(id).ok()?;
        let number = text(&read(&dir)?, "number").to_owned();
        Some(Mail {
            folder,
            id: id_bytes(id)?,
            dir,
            number,
            phones: Vec::new(),
            sent: VecDeque::new(),
            remote_sent: HashMap::new(),
            coming: None,
            look: Instant::now(),
            outbox_look: Instant::now(),
            resent: HashMap::new(),
        })
    }

    /// After every run of the phone.
    pub fn step(&mut self, cell: &mut Cell, range: Option<&mut Range>) {
        if let Some(range) = range {
            self.sync(range);
        }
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

    fn sync(&mut self, range: &mut Range) {
        if self.phones != *range.phones() {
            self.phones = range.phones().to_vec();
            if let Some(own) = self.phones.iter().find(|p| p.id == self.id) {
                self.number.clone_from(&own.number);
            }
        }
        for event in range.take_texts() {
            match event {
                TextEvent::Message { device, packet } => self.receive(range, device, packet),
                TextEvent::Accepted(id) => self.accepted(id),
            }
        }
        if self.outbox_look <= Instant::now() {
            self.outbox_look = Instant::now() + LOOK;
            self.pump(range);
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
        let Sent { to, report, text } = sent;
        let content = Content::Text(text, if to == NEMU { None } else { report });
        let message = Message { from: self.number.clone(), at, content, remote: None };
        if to == NEMU {
            let done = put(&self.folder.mail_store(), &message, (STORED, STORED_FROM_ONE));
            if let Some(number) = report.filter(|_| done) {
                let report = Message { from: to, at, content: Content::Arrived(number, at), remote: None };
                put(&self.dir.join(BOX), &report, (WAITING, FROM_ONE));
            }
            return done;
        }
        if let Some((_, dir, _)) = self.folder.with_number(&to) {
            return put(&dir.join(BOX), &message, (WAITING, FROM_ONE));
        }
        let Some(remote) = self.phones.iter().find(|p| p.number == to) else { return false };
        self.queue(remote.id, &remote.device, message)
    }

    fn queue(&self, to: [u8; 16], device: &str, message: Message) -> bool {
        let folder = self.folder.outbox();
        let Some(_lock) = outbox_lock(&folder) else { return false };
        let there = files(&folder);
        let existing: Vec<_> = there.iter().filter_map(|f| Outgoing::read(f)).collect();
        let from = existing.iter().filter(|o| o.from == self.id).count();
        let for_device = existing.iter().filter(|o| o.device == device).count();
        if there.len() >= WAITING || from >= FROM_ONE || for_device >= FROM_ONE {
            return false;
        }
        let mut id = [0; 16];
        if getrandom::fill(&mut id).is_err() {
            return false;
        }
        let outgoing = Outgoing { id, from: self.id, to, device: device.into(), expires: time().0 + KEEP.as_secs(), message };
        let name = format!("{:011}-{}.json", outgoing.message.at.0, hex(&id));
        storage::replace(&folder.join(name), &outgoing.write()).is_ok()
    }

    fn receive(&mut self, range: &mut Range, device: String, packet: TextPacket) {
        if packet.body.len() > PACKET {
            return;
        }
        let Ok(d) = serde_json::from_slice(&packet.body) else { return };
        let Some(mut message) = Message::from_json(&d) else { return };
        let Some((_, dir, _)) = self.folder.with_id(packet.to) else { return };
        let repeated = files(&dir.join(BOX)).iter().filter_map(|f| Message::read(f)).any(|m| m.remote.as_ref().is_some_and(|r| r.id == packet.id));
        let allowed = repeated || matches!(message.content, Content::Arrived(..)) || self.remote_allowed(&device);
        message.remote = Some(Remote { origin: packet.from, id: packet.id, device });
        let done = allowed && put(&dir.join(BOX), &message, (WAITING, FROM_ONE));
        if done {
            range.accept_text(packet.id, packet.from);
        }
    }

    fn remote_allowed(&mut self, device: &str) -> bool {
        let sent = self.remote_sent.entry(device.into()).or_default();
        sent.retain(|at| at.elapsed() < RATE.1);
        if sent.len() >= RATE.0 {
            return false;
        }
        sent.push_back(Instant::now());
        true
    }

    fn accepted(&mut self, id: [u8; 16]) {
        let folder = self.folder.outbox();
        let Some(_lock) = outbox_lock(&folder) else { return };
        if let Some(file) = files(&folder).into_iter().find(|f| Outgoing::read(f).is_some_and(|o| o.id == id)) {
            let _ = fs::remove_file(file);
        }
        self.resent.remove(&id);
    }

    fn pump(&mut self, range: &mut Range) {
        let folder = self.folder.outbox();
        let Some(_lock) = outbox_lock(&folder) else { return };
        let now = time().0;
        for file in files(&folder) {
            let Some(outgoing) = Outgoing::read(&file) else {
                let _ = fs::remove_file(file);
                continue;
            };
            if outgoing.expires <= now {
                let _ = fs::remove_file(file);
                continue;
            }
            if self.resent.get(&outgoing.id).is_some_and(|at| at.elapsed() < RESEND) {
                continue;
            }
            let body = outgoing.message.to_json().to_string().into_bytes();
            let packet = TextPacket { id: outgoing.id, from: outgoing.from, to: outgoing.to, body };
            if range.send_text(packet) {
                self.resent.insert(outgoing.id, Instant::now());
            }
        }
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
        let Content::Text(_, Some(number)) = &message.content else { return };
        if !result.is_ok() {
            return;
        }
        let report = Message { from: self.number.clone(), at: message.at, content: Content::Arrived(*number, time()), remote: None };
        if let Some(remote) = &message.remote {
            self.queue(remote.origin, &remote.device, report);
        } else if let Some((_, dir, _)) = self.folder.with_number(&message.from) {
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
            let Some(Message { from, at, content: Content::Text(text, _), .. }) = Message::read(&file) else { continue };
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
            let message = Message { from: NEMU.into(), at, content: Content::Text(text, None), remote: None };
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
    use crate::range::Range;
    use crate::sharing::Membership;
    use crate::storage::testing::Temp;
    use nemu_group::{Key, Reach};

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

    /// Two centres, one process, the same key: a tune crosses as it is, and the sender hears of it
    /// only when the other phone got it. A number that both had is settled by the shared rule.
    #[test]
    fn messages_go_from_one_centre_to_another_and_back() {
        let place = |key: &Key, device: &str| Membership { key: key.clone(), device: device.into(), reach: Reach::default() };
        let dir_phones = |phones: &Phones, id: &str| phones.folder.dir(id).unwrap();
        let entry = |phones: &Phones, id: &str| {
            let d = read(&dir_phones(phones, id)).unwrap();
            PhoneEntry { id: id_bytes(id).unwrap(), name: text(&d, "name").into(), number: text(&d, "number").into(), device: String::new() }
        };
        let temp_a = Temp::new("mail-a");
        let temp_b = Temp::new("mail-b");
        let (phones_a, phones_b) = (phones(&temp_a), phones(&temp_b));
        let (a, b) = (add(&phones_a, "A"), add(&phones_b, "B"));
        let key = Key::random();
        let both = number(&phones_a, &a);
        let _ = phones_b.folder.edit(&b, |d| drop(d.insert("number".into(), both.clone().into())));
        let (own_a, own_b) = (id_bytes(&a).unwrap(), id_bytes(&b).unwrap());
        let (local_a, all_a) = phones_a.folder.directory(&[entry(&phones_b, &b)]);
        let mut range_a = Range::new(place(&key, "a"), "A".into(), "RM-561".into(), own_a, local_a);
        let (local_b, _) = phones_b.folder.directory(&[]);
        let mut range_b = Range::new(place(&key, "b"), "B".into(), "RM-561".into(), own_b, local_b);
        let follow = |phones: &Phones, range: &mut Range| {
            let remote = range.remote_phones();
            let (local, all) = phones.folder.directory(&remote);
            range.set_phones(local, all);
        };

        // while b is not there, a knows its number and keeps the message
        let remote_b = all_a.iter().find(|p| p.id == own_b).cloned().unwrap();
        let mut mail_a = mail(&phones_a, &a);
        mail_a.phones = vec![remote_b.clone()];
        assert!(mail_a.accept(sent(&remote_b.number, "a tune", Some(5)).remove(0)));
        assert_eq!(files(&phones_a.folder.outbox()).len(), 1);
        assert!(files(&dir(&temp_b, &b).join(BOX)).is_empty());
        assert!(matches!(&waiting(&phones_a, &temp_a, &a)[..], []), "sent means sent, not arrived");

        let begin = Instant::now();
        while !range_a.phones().iter().any(|p| p.device == "b") {
            assert!(begin.elapsed() < Duration::from_secs(10), "the centres do not find each other");
            range_a.step_texts(false);
            range_b.step_texts(false);
            follow(&phones_a, &mut range_a);
            follow(&phones_b, &mut range_b);
            std::thread::sleep(Duration::from_millis(1));
        }
        let (number_a, number_b) = (number(&phones_a, &a), number(&phones_b, &b));
        assert_ne!(number_a, number_b, "the same number becomes two");
        assert_eq!(range_a.phone_book().unwrap(), [("Nemu".into(), "6368".into()), ("B".into(), number_b.clone())]);
        assert_eq!(range_b.phone_book().unwrap(), [("Nemu".into(), "6368".into()), ("A".into(), number_a.clone())]);

        let mut mail_b = mail(&phones_b, &b);
        let begin = Instant::now();
        while waiting(&phones_b, &temp_b, &b).is_empty() {
            assert!(begin.elapsed() < Duration::from_secs(30), "the tune does not arrive");
            range_a.step_texts(false);
            range_b.step_texts(false);
            mail_a.sync(&mut range_a);
            mail_b.sync(&mut range_b);
            std::thread::sleep(Duration::from_millis(1));
        }
        let file = files(&dir(&temp_b, &b).join(BOX)).remove(0);
        let message = Message::read(&file).unwrap();
        assert_eq!(message.from, number_a);
        assert!(matches!(&message.content, Content::Text(text, Some(5)) if text.read().as_deref() == Some("a tune")));

        // the report waits until the phone says that it got it
        assert!(waiting(&phones_a, &temp_a, &a).is_empty());
        mail_b.arrived(Ok(()), &file, &message);
        let begin = Instant::now();
        while waiting(&phones_a, &temp_a, &a).is_empty() || !files(&phones_b.folder.outbox()).is_empty() {
            assert!(begin.elapsed() < Duration::from_secs(30), "the report does not arrive");
            range_a.step_texts(false);
            range_b.step_texts(false);
            mail_a.sync(&mut range_a);
            mail_b.sync(&mut range_b);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(matches!(&waiting(&phones_a, &temp_a, &a)[..], [Message { content: Content::Arrived(5, _), from, .. }] if *from == number_b));
        assert!(files(&phones_a.folder.outbox()).is_empty(), "the accepted copy goes away");
        assert!(files(&phones_b.folder.outbox()).is_empty(), "the accepted copy goes away");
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
