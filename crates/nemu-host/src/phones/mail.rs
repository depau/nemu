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
use std::time::{Instant, SystemTime};

use nemu_gsm::text::{Sent, Text};
use nemu_gsm::{smart, Cell};
#[cfg(test)]
use nemu_gsm::Network;
use nemu_group::{PhoneEntry, TextEvent, TextPacket};
use crate::range::Range;
use sha2::{Digest, Sha256};

use super::calls::Calls;
use super::games::Games;
use super::*;

#[path = "multimedia.rs"]
pub(super) mod multimedia;
#[path = "hub.rs"]
pub(super) mod hub;

/// Nemu's own number: its name on the keys.
pub(super) const NEMU: &str = "6368";
pub(super) const BOX: &str = "mail";
/// Texts on their way through the real SIM of the device, one JSON file each. The app gives a file one of these endings.
pub(super) const REALBOX: &str = "realbox";
const TAKEN: &str = "taken";
const REFUSED: &str = "refused";
const STORE: &str = "messages";
const OUTBOX: &str = "outbox";
/// A remote message waits this long for its device. One packet is small JSON.
const KEEP: Duration = Duration::from_secs(3 * 24 * 60 * 60);
const PACKET: usize = 4096;
const RESEND: Duration = Duration::from_secs(5);

/// Messages that wait for a phone, and those of them from one number. A long text is several.
pub(super) const WAITING: usize = 200;
pub(super) const FROM_ONE: usize = 40;
/// The same in Nemu's store.
const STORED: usize = 1000;
const STORED_FROM_ONE: usize = 250;
/// A phone can send so many in this time.
const RATE: (usize, Duration) = (60, Duration::from_secs(600));
/// And no more than this many through the real SIM in an hour. That costs the user money.
const REAL_RATE: (usize, Duration) = (25, Duration::from_secs(3600));
/// The app has this long to say what became of a text; after that the phone hears that it failed,
/// before its own patience runs out (see `nemu_gsm`).
const REAL_WAIT: Duration = Duration::from_secs(25);
/// How many wait for the app at most.
const WAITING_APP: usize = 20;
/// The port that the notices of multimedia messages go to, as texts. Such a text is not a
/// message of its own: the multimedia folder has what it tells of.
pub(super) const WAP: u16 = 2948;
/// While a phone is on, what waits less than this does not count: it is on its way in already.
const STILL_THERE: u64 = 5;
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

/// A text field of a JSON object, "" if it is not one.
fn value<'a>(d: &'a Description, key: &str) -> &'a str {
    d.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn is_number(number: &str) -> bool {
    number.len() == 6 && number.bytes().all(|c| c.is_ascii_digit()) && (b'2'..=b'8').contains(&number.as_bytes()[0])
}

/// Can a text for this number be given to the real network? It is how phones write one: digits,
/// `*` and `#`, with a `+` in front for far ones, and not too short for any real subscriber.
/// Emergency numbers are alone in being short, so they are never allowed past this.
fn looks_real(number: &str) -> bool {
    let rest = number.strip_prefix('+').unwrap_or(number);
    rest.len() >= 6 && rest.bytes().all(|c| c.is_ascii_digit())
}

/// Can a text from the real network come from there? A number, also a short one, or a name like "Vodafone".
fn is_sender(from: &str) -> bool {
    let digits = from.strip_prefix('+').unwrap_or(from);
    if digits.bytes().all(|c| c.is_ascii_digit()) {
        return (3..=20).contains(&digits.len());
    }
    !from.contains(char::is_control) && nemu_gsm::text::letters(from).is_some_and(|name| name.len() <= 11)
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
    pub(super) fn with_number(&self, number: &str) -> Option<(String, PathBuf, Description)> {
        let phones = self.dirs().into_iter().filter(|(_, dir)| is_phone(dir));
        phones.filter_map(|(id, dir)| Some((id, read(&dir)?)).map(|(id, d)| (id, dir, d))).find(|p| text(&p.2, "number") == number)
    }

    /// Put messages of Nemu's into the box of a phone.
    pub(super) fn send(&self, phone: &str, texts: Option<Vec<Text>>) -> Result<(), String> {
        let (folder, texts) = (self.dir(phone)?.join(BOX), texts.ok_or("this cannot be sent")?);
        let at = time();
        let all = texts.into_iter().all(|text| {
            let message = Message { from: NEMU.into(), at, content: Content::Text(text, None), remote: None };
            put(&folder, &message, (WAITING, FROM_ONE))
        });
        if all { Ok(()) } else { Err("too many messages wait for this phone".into()) }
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
pub(super) struct Message {
    pub(super) from: String,
    /// When it was sent, in seconds since 1970, and the time zone in quarters of an hour.
    pub(super) at: (u64, i8),
    pub(super) content: Content,
    /// Where its delivery report goes, and how a repeated packet is recognised.
    pub(super) remote: Option<Remote>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Remote {
    origin: [u8; 16],
    id: [u8; 16],
    device: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Content {
    /// With the number under which the sender wants to know that it has arrived.
    Text(Text, Option<u8>),
    /// The message to `from` with this number has arrived, at this time.
    Arrived(u8, (u64, i8)),
}

pub(super) fn time() -> (u64, i8) {
    let now = crate::system::now();
    (now.timestamp().max(0) as u64, (now.offset().local_minus_utc() / (15 * 60)) as i8)
}

pub(super) fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

pub(super) fn unhex(text: &str) -> Option<Vec<u8>> {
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
        if !is_sender(from) {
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
pub(super) fn files(folder: &Path) -> Vec<PathBuf> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    let mut files: Vec<_> = files.filter(|f| f.extension().is_some_and(|e| e == "json")).collect();
    files.sort();
    files
}

fn stem(file: &Path) -> &str {
    file.file_stem().and_then(|n| n.to_str()).unwrap_or_default()
}

/// `false` if there is no room, or the disk is full.
pub(super) fn put(folder: &Path, message: &Message, (most, from_one): (usize, usize)) -> bool {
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

/// A text on its way through the real SIM of the device. One small JSON file in [`REALBOX`],
/// until the app claims it with [`Phones::real_take`] and sends it.
#[derive(Debug, Clone, PartialEq)]
struct Leaving {
    /// Its random name, also the name of the file.
    id: [u8; 16],
    /// The phone's own number.
    from: String,
    to: String,
    report: Option<u8>,
    text: Text,
}

impl Leaving {
    fn write(&self) -> Vec<u8> {
        let json = json!({
            "id": hex(&self.id), "from": self.from, "to": self.to, "report": self.report,
            "protocol": self.text.protocol, "coding": self.text.coding, "header": self.text.header,
            "length": self.text.length, "data": hex(&self.text.data),
        });
        json.to_string().into_bytes()
    }
    fn from_json(d: &Description) -> Option<Self> {
        let id = id_bytes(value(d, "id"))?;
        let message = Text {
            protocol: u8::try_from(d.get("protocol")?.as_u64()?).ok()?,
            coding: u8::try_from(d.get("coding")?.as_u64()?).ok()?,
            header: flag(d, "header"),
            length: u8::try_from(d.get("length")?.as_u64()?).ok()?,
            data: unhex(value(d, "data"))?,
        };
        message.fits().then_some(())?;
        let (from, to) = (value(d, "from"), value(d, "to"));
        let short = |name: &str| !name.is_empty() && name.bytes().count() <= 20;
        if !short(from) || !short(to) {
            return None;
        }
        let report = d.get("report").and_then(Value::as_u64).and_then(|n| u8::try_from(n).ok());
        Some(Leaving { id, from: from.into(), to: to.into(), report, text: message })
    }

    fn read(file: &Path) -> Option<Self> {
        if fs::metadata(file).ok()?.len() > PACKET as u64 {
            return None;
        }
        let d: Description = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
        Self::from_json(&d)
    }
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
    /// When it last put texts into [`REALBOX`], and those that wait for what the app made of them.
    real_sent: VecDeque<Instant>,
    /// With the key of each in the log.
    leaving: Vec<([u8; 16], Instant, u64, String)>,
    /// Real-SIM replies may finish outside Nemu, but cannot answer a restored guest request.
    generation: u64,
    remote_sent: HashMap<String, VecDeque<Instant>>,
    /// The message that the phone is getting.
    coming: Option<(PathBuf, Message)>,
    /// When to look for the next one, and when to try the outbox.
    look: Instant,
    outbox_look: Instant,
    resent: HashMap<[u8; 16], Instant>,
    calls: Calls,
    /// The games that this phone buys and Nemu answers, see [`Games`].
    games: Games,
}

impl Drop for Mail {
    fn drop(&mut self) {
        let past = self.calls.take_past();
        self.log_calls(past);
    }
}

impl Mail {
    pub(super) fn new(folder: Arc<Folder>, id: &str) -> Option<Self> {
        let dir = folder.dir(id).ok()?;
        let number = text(&read(&dir)?, "number").to_owned();
        // The app has forgotten what is left in the real box: nothing may go out behind this
        // run's back.
        let _ = fs::remove_dir_all(dir.join(REALBOX));
        Some(Mail {
            calls: Calls::new(folder.exchange.clone()),
            folder,
            id: id_bytes(id)?,
            dir,
            number,
            phones: Vec::new(),
            sent: VecDeque::new(),
            real_sent: VecDeque::new(),
            leaving: Vec::new(),
            generation: 0,
            remote_sent: HashMap::new(),
            coming: None,
            look: Instant::now(),
            outbox_look: Instant::now(),
            resent: HashMap::new(),
            games: Games::default(),
        })
    }

    /// Keep delivery files, sent/outbox history and rate limits in the host's current time.
    /// An unacknowledged incoming message stays in its file and may be delivered again.
    pub fn disconnect(&mut self, number: Option<&str>) {
        self.generation = self.generation.wrapping_add(1);
        self.coming = None;
        self.look = Instant::now();
        self.calls.disconnect();
        if let Some(number) = number {
            self.number = number.into();
        }
    }

    pub fn centre(&self) -> multimedia::Centre {
        multimedia::Centre::new(self)
    }

    /// After every run of the phone.
    pub fn step(&mut self, cell: &mut Cell, range: Option<&mut Range>) {
        if let Some(range) = range {
            self.sync(range);
        }
        let exists = |number: &str| self.phones.iter().any(|p| p.number == number) || self.folder.with_number(number).is_some();
        self.calls.step(cell, &self.number, exists);
        let ended: Vec<_> = self.calls.ended().collect();
        self.log_calls(ended);
        if let Some(sent) = cell.take_sent() {
            if let Some(answer) = self.accept(sent) {
                cell.answer_sent(answer);
            }
        }
        self.real_back(cell);
        if let Some(result) = cell.take_delivered() {
            if let Some((file, message)) = self.coming.take() {
                self.arrived(result, &file, &message);
            }
        }
        if self.coming.is_none() && self.look <= Instant::now() && cell.can_deliver() {
            self.look = Instant::now() + LOOK;
            multimedia::offer(&self.folder, &self.dir);
            let Some(file) = files(&self.dir.join(BOX)).into_iter().next() else {
                // Only now: what a game still has to hear before the end of its purchase has arrived.
                self.games.pushes(&self.dir);
                return;
            };
            match Message::read(&file) {
                Some(message) => {
                    cell.deliver(message.deliver());
                    self.coming = Some((file, message));
                }
                None => drop(fs::remove_file(file)), // not one of ours
            }
        }
    }

    /// The call, see [`Calls::talks`].
    pub fn calls(&mut self) -> &mut Calls {
        &mut self.calls
    }

    /// What the user of the phone should hear once, if anything: what came of a game that
    /// asked to be bought.
    pub fn told(&mut self) -> Option<String> {
        Some(
            match self.games.take_event()? {
                games::Event::Answered => "A game asks to be bought. Nemu answers.",
                games::Event::Unlocked => "The game is unlocked.",
                games::Event::Failed => "The game was not unlocked. Try again.",
            }
            .into(),
        )
    }

    /// The phone has the message with its settings.
    pub fn settings_came(&self) {
        log::add(&self.dir, &json!({"at": time().0 * 1000, "out": false, "with": NEMU, "kind": "settings", "state": "arrived"}));
    }

    fn log_calls(&self, calls: Vec<super::calls::Past>) {
        for call in calls {
            let at = now().saturating_sub(call.ago.as_millis() as u64);
            log::add(&self.dir, &json!({
                "at": at, "out": call.dialled, "with": call.number, "kind": "call", "seconds": call.talked.map(|t| t.as_secs()),
            }));
        }
    }

    /// Does the phone ring, or is it in a call?
    pub fn in_call(&self) -> bool {
        self.calls.any()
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

    /// A message from the phone. `Some(false)` if there is no such number, or too many
    /// messages; `None` if it went into [`REALBOX`], to be answered by [`real_back`].
    fn accept(&mut self, sent: Sent) -> Option<bool> {
        self.sent.retain(|at| at.elapsed() < RATE.1);
        if self.sent.len() >= RATE.0 {
            return Some(false);
        }
        self.sent.push_back(Instant::now());
        let (at, to, text, report) = (time(), sent.to.clone(), sent.text.clone(), sent.report);
        let (answer, there) = self.route(sent, at);
        let state = match answer {
            Some(true) if there => "arrived",
            Some(true) => "sent",
            Some(false) => "failed",
            None => "waiting",
        };
        if let Some(mut entry) = log::text_entry(true, &to, at.0, &text, state) {
            entry["key"] = log::key(at.0, &text).into();
            entry["report"] = report.into();
            log::add(&self.dir, &entry);
        }
        answer
    }

    /// The answer of [`Self::accept`], and whether the message is where it should go already.
    fn route(&mut self, sent: Sent, at: (u64, i8)) -> (Option<bool>, bool) {
        // The games that ask to be bought are answered here, before any routing: there is
        // no server left to send them to. Their answer goes into the phone's own box.
        if read(&self.dir).is_some_and(|d| games::unlocks(&d)) {
            if let Some(answer) = self.games.asks(&sent, &self.dir) {
                return (Some(answer), true);
            }
        }
        let Sent { to, report, text } = sent;
        let content = Content::Text(text.clone(), if to == NEMU { None } else { report });
        let message = Message { from: self.number.clone(), at, content, remote: None };
        if to == NEMU {
            let done = put(&self.folder.mail_store(), &message, (STORED, STORED_FROM_ONE));
            if let Some(number) = report.filter(|_| done) {
                let report = Message { from: to.clone(), at, content: Content::Arrived(number, at), remote: None };
                put(&self.dir.join(BOX), &report, (WAITING, FROM_ONE));
            }
            return (Some(done), true);
        }
        if let Some((_, dir, _)) = self.folder.with_number(&to) {
            return (Some(put(&dir.join(BOX), &message, (WAITING, FROM_ONE))), false);
        }
        let Some(remote) = self.phones.iter().find(|p| p.number == to) else {
            // No number of ours, and Nemu is not it: only the real SIM of this device can send
            // it there, and only while its user allows that for this phone. Numbers of fewer
            // than 6 digits, also the emergency ones, never go out: they are nobody's.
            if !(read(&self.dir).is_some_and(|d| flag(&d, "real_outgoing")) && looks_real(&to)) {
                return (Some(false), false);
            }
            // The phone is answered by `real_back`, once the app has taken the text.
            let waits = self.real_queue(report, &text, &to, log::key(at.0, &text));
            return (if waits { None } else { Some(false) }, false);
        };
        (Some(self.queue(remote.id, &remote.device, message)), false)
    }

    /// Put a text into [`REALBOX`], where the app claims it and sends it through the real SIM of
    /// this device; what the phone then hears is decided in [`Mail::real_back`].
    fn real_queue(&mut self, report: Option<u8>, text: &Text, to: &str, key: String) -> bool {
        // No hour holds more texts than the user said, whatever phone sent them: what waits in
        // the boxes and what the app answered this hour is the one number.
        self.real_sent.retain(|at| at.elapsed() < REAL_RATE.1);
        let with_app = self.folder.dirs().iter().flat_map(|(_, dir)| files(&dir.join(REALBOX))).filter(|f| Leaving::read(f).is_some()).count();
        if self.real_sent.len() + with_app >= REAL_RATE.0 {
            return false;
        }
        if files(&self.dir.join(REALBOX)).len() >= WAITING_APP {
            return false;
        }
        let mut id = [0; 16];
        if getrandom::fill(&mut id).is_err() {
            return false;
        }
        let leaving = Leaving { id, from: self.number.clone(), to: to.into(), report, text: text.clone() };
        let name = format!("{}.json", hex(&id));
        let folder = self.dir.join(REALBOX);
        let written = fs::create_dir_all(&folder).and_then(|()| storage::replace(&folder.join(name), &leaving.write()));
        if written.is_ok() {
            self.leaving.push((id, Instant::now() + REAL_WAIT, self.generation, key));
        }
        written.inspect_err(|e| complain(format_args!("a text for the real SIM was not kept: {e}"))).is_ok()
    }

    /// Tell the phone what became of its texts: the app has taken one, or it did not come in time.
    fn real_back(&mut self, cell: &mut Cell) {
        let folder = self.dir.join(REALBOX);
        let generation = self.generation;
        self.leaving.retain(|(id, until, execution, key)| {
            let file = folder.join(format!("{}.json", hex(id)));
            let gone = |ending| fs::remove_file(file.with_extension(ending)).is_ok();
            let answer = if gone(TAKEN) {
                Some(true)
            } else if gone(REFUSED) {
                Some(false)
            } else if *until <= Instant::now() {
                // If it can be removed, the app cannot take it any more.
                Some(!gone("json") && gone(TAKEN))
            } else {
                None
            };
            if let Some(sent) = answer {
                log::mark(&self.dir, key, if sent { "sent" } else { "failed" });
                if sent {
                    self.real_sent.push_back(Instant::now());
                }
                if *execution == generation {
                    cell.answer_sent(sent);
                }
            }
            answer.is_none()
        });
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
        match &message.content {
            Content::Text(text, _) => {
                let entry = log::text_entry(false, &message.from, time().0, text, if result.is_ok() { "arrived" } else { "failed" });
                entry.iter().for_each(|entry| log::add(&self.dir, entry));
                if let (Ok(()), None, Some((_, dir, _))) = (result, &message.remote, self.folder.with_number(&message.from)) {
                    log::mark(&dir, &log::key(message.at.0, text), "arrived");
                }
            }
            // From a linked device nothing else tells that it is there.
            Content::Arrived(number, _) => log::reported(&self.dir, &message.from, *number),
        }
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
                        shown["rtttl"] = tune.text.into();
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
        let mut messages: Vec<_> = Whole::all(&self.folder.mail_store()).iter().rev().map(|w| w.show(&self.folder, false)).collect();
        messages.extend(multimedia::list(&self.folder));
        messages.extend(hub::list(&self.folder));
        messages.sort_by_key(|m| std::cmp::Reverse(m["at"].as_u64().unwrap_or(0)));
        messages.into()
    }

    fn message_with(&self, id: &str) -> Result<Whole, String> {
        let found = Whole::all(&self.folder.mail_store()).into_iter().find(|w| w.id() == id);
        found.ok_or_else(|| "this message does not exist any more".into())
    }

    /// One of them, with the notes of a tune or the dots of a picture.
    pub fn message(&self, id: &str) -> Result<Value, String> {
        if let Some(message) = multimedia::show(&self.folder, id).or_else(|| hub::show(&self.folder, id)) { return Ok(message); }
        Ok(self.message_with(id)?.show(&self.folder, true))
    }

    pub fn delete_message(&self, id: &str) -> Result<(), String> {
        if let Some(result) = multimedia::delete(&self.folder, id).or_else(|| hub::delete(&self.folder, id)) { return result; }
        self.message_with(id)?.parts.iter().try_for_each(|p| fs::remove_file(&p.1)).map_err(failed)
    }

    /// Send a message on to a phone, as it is. It comes from Nemu's number.
    pub fn forward_message(&self, id: &str, phone: &str) -> Result<(), String> {
        if let Some(result) = multimedia::forward(&self.folder, id, phone) {
            return result;
        }
        if hub::show(&self.folder, id).is_some() {
            return Err("a file goes to a phone by Bluetooth".into());
        }
        self.folder.send(phone, Some(self.message_with(id)?.parts.into_iter().map(|p| p.2).collect()))
    }

    /// Send a text to a phone. If it is off, it gets it later.
    pub fn send_text(&self, phone: &str, text: &str) -> Result<(), String> {
        self.folder.send(phone, Text::write(text, part_number()))
    }

    /// Send a picture in a file, JPEG, PNG or GIF, with a text, as a multimedia message.
    pub fn send_photo(&self, phone: &str, from: &Path, text: &str) -> Result<(), String> {
        multimedia::send_photo(&self.folder, phone, from, text)
    }

    /// Send a tune, in the text form RTTTL.
    pub fn send_tune(&self, phone: &str, tune: &str) -> Result<(), String> {
        let data = smart::tune_from_text(tune).ok_or("this is not a tune")?;
        self.folder.send(phone, Text::to_port(smart::TUNE, &data, part_number()))
    }

    /// Send a picture with a text. `dots` has a bit for each dot, in hexadecimal digits; each row
    /// begins with a new octet.
    pub fn send_picture(&self, phone: &str, [width, height]: [u8; 2], dots: &str, text: &str) -> Result<(), String> {
        let picture = unhex(dots).and_then(|dots| smart::Picture { width, height, dots, text: text.into() }.encode());
        self.folder.send(phone, Text::to_port(smart::PICTURE, &picture.ok_or("this is not a picture")?, part_number()))
    }

    /// What waits for the phone with this id, for the list of phones: one entry per message,
    /// never what it says. The parts of one long text or picture message are one entry. A
    /// delivery report is not a message, and a text that only carries the notice of a
    /// multimedia message or its report is none either: the multimedia folder has the message
    /// itself. This runs at every refresh of the list, so the folders are read again only when
    /// they changed since the last time.
    pub(crate) fn waiting(&self, id: &str) -> Value {
        let Ok(dir) = self.folder.dir(id) else { return json!([]) };
        let now = crate::system::now().timestamp().max(0) as u64;
        let on = self.handle(&id) != 0 || is_open(&dir);
        // Taking or putting a message changes the folder itself, so its time is enough to know
        // by. While the phone is on, what counts changes with the clock, so nothing is kept.
        let stamp = |box_dir: &Path| fs::metadata(box_dir).and_then(|m| m.modified()).map_or(0, |t| t.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0));
        let stamp = [stamp(&dir.join(BOX)), stamp(&dir.join(multimedia::BOX))];
        if !on && self.folder.waiting.lock().unwrap().get(id).is_some_and(|(was, _)| *was == stamp) {
            return self.folder.waiting.lock().unwrap()[id].1.clone();
        }
        let name = |from: &str| match self.folder.with_number(from) {
            Some((_, _, d)) => text(&d, "name").to_owned(),
            None if from == NEMU => "Nemu".to_owned(),
            None => from.to_owned(),
        };
        let mut waiting: Vec<Value> = vec![];
        // The parts of one message belong together, by its number and sender, exactly as the
        // phone puts them together.
        let mut parts: Vec<(u16, String)> = vec![];
        for file in files(&dir.join(BOX)) {
            let Some(Message { from, at, content: Content::Text(text, _), .. }) = Message::read(&file) else { continue };
            let port = text.read_header().port;
            if port == Some(WAP) { continue; }
            let kind = match port {
                Some(smart::TUNE) => "tune",
                Some(smart::PICTURE | 0x1582) => "picture",
                _ => "text",
            };
            // The parts of one message are one entry, wherever in the folder count they are.
            let together = text.read_header().part.filter(|&(_, count, _)| count > 1).map(|(number, ..)| (number, from.clone()));
            if let Some(one) = &together {
                if parts.contains(one) { continue; }
                parts.push(one.clone());
            }
            waiting.push(json!({"kind": kind, "from": name(&from), "time": at.0 * 1000}));
        }
        for message in multimedia::waiting(&self.folder, &dir) {
            waiting.push(message);
        }
        let mut shown = json!(waiting);
        if on {
            // Nothing flickers onto the card while the phone is taking it, but what it cannot
            // take comes back into sight as soon as it is old enough.
            shown.as_array_mut().unwrap().retain(|w| w["time"].as_u64().unwrap_or_default() <= now.saturating_sub(STILL_THERE));
        } else if stamp.iter().all(|t| t / 1_000_000_000 + 2 < now) {
            // Files keep their time only roughly: another change just after this one may not show in it.
            self.folder.waiting.lock().unwrap().insert(id.into(), (stamp, shown.clone()));
        }
        shown
    }

    /// The texts waiting to go out through the real SIM, the oldest first, every field that
    /// `SmsManager` needs. See `Leaving::json` for what one looks like.
    pub fn real_send_list(&self) -> Value {
        let dirs = self.folder.dirs().into_iter().filter(|(_, dir)| is_phone(dir));
        let all = dirs.flat_map(|(id, dir)| files(&dir.join(REALBOX)).into_iter().filter_map(move |f| Some((id.clone(), Leaving::read(&f)?))));
        let shown = |(phone, l): (String, Leaving)| {
            let header = l.text.read_header();
            let text = if header.port.is_none() { l.text.read() } else { None };
            json!({"id": hex(&l.id), "phone": phone, "to": l.to, "text": text, "port": header.port, "data": hex(l.text.content()),
                "part": header.part.map(|(number, count, part)| [number, count.into(), part.into()])})
        };
        all.map(shown).collect()
    }

    /// The app takes one of [`Self::real_send_list`] right before it sends it through the real SIM, or without `send`
    /// because the user does not want it to go. The phone hears that. The file is renamed, so it can be taken only once.
    /// Sending it is the app's business from then on, see [`Phones::real_failed`].
    pub fn real_take(&self, id: &str, send: bool) -> Result<(), String> {
        let id = id_bytes(id).ok_or("this is no text")?;
        let boxes: Vec<_> = self.folder.dirs().iter().filter(|(_, dir)| is_phone(dir)).map(|(_, dir)| dir.join(REALBOX)).collect();
        let file = boxes.iter().flat_map(|b| files(b)).find(|f| Leaving::read(f).is_some_and(|l| l.id == id));
        let file = file.ok_or("this text is not waiting any more")?;
        fs::rename(&file, file.with_extension(if send { TAKEN } else { REFUSED })).map_err(failed)
    }

    /// What the app then could not send after all: the phone hears it from the message centre.
    pub fn real_failed(&self, phone: &str, to: &str) -> Result<(), String> {
        let dir = self.folder.dir(phone)?;
        let words = format!("The text to {to} could not be sent.");
        let text = Text::write(&words, 0).ok_or("this is no text")?.into_iter().next().ok_or("this is no text")?;
        let message = Message { from: NEMU.into(), at: time(), content: Content::Text(text, None), remote: None };
        put(&dir.join(BOX), &message, (WAITING, FROM_ONE)).then_some(()).ok_or_else(|| "too many messages wait for this phone".to_string())
    }

    /// A text that came in through the real SIM of this device, for the phone of the user's choice: `pdu` as the network
    /// brought it, hexadecimal. It waits until the phone can take it, and is refused when too many do: the user has it
    /// among the messages of the device.
    pub fn real_receive(&self, phone: &str, pdu: &str) -> Result<(), String> {
        let dir = self.folder.dir(phone)?;
        if !read(&dir).is_some_and(|d| flag(&d, "real_incoming")) {
            return Err("this phone does not take real texts".into());
        }
        let text = unhex(pdu).and_then(|pdu| nemu_gsm::text::received(&pdu)).filter(|(from, ..)| is_sender(from));
        let (from, at, text) = text.ok_or("this is no text message")?;
        let message = Message { from, at, content: Content::Text(text, None), remote: None };
        if !put(&dir.join(BOX), &message, (WAITING, FROM_ONE)) {
            return Err("too many messages wait for this phone".into());
        }
        Ok(())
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

    /// The phone takes what waits in its box, as it does over the cell when its host
    /// tells it that a text came.
    fn takes(of: &mut Mail, temp: &Temp, id: &str) {
        for file in files(&dir(temp, id).join(BOX)) {
            of.arrived(Ok(()), &file, &Message::read(&file).unwrap());
        }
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
        assert_eq!(mail_a.accept(sent(&remote_b.number, "a tune", Some(5)).remove(0)), Some(true));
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
    fn snapshot_disconnect_keeps_delivery_history_pending_mail_and_rate_limits_current() {
        let temp = Temp::new("snapshot-mail");
        let phones = phones(&temp);
        let id = add(&phones, "A");
        let mut centre = mail(&phones, &id);
        let message = Message { from: String::from(NEMU), at: time(),
            content: Content::Text(Text::write("After snapshot", 1).unwrap().remove(0), None), remote: None };
        assert!(put(&centre.dir.join(BOX), &message, (WAITING, FROM_ONE)));
        let delivered = files(&centre.dir.join(BOX)).remove(0);
        // This is the same acknowledgement path the running phone uses after accepting SMS.
        centre.arrived(Ok(()), &delivered, &message);
        assert!(!delivered.exists());
        let mut pending = message.clone();
        pending.at.0 += 1;
        assert!(put(&centre.dir.join(BOX), &pending, (WAITING, FROM_ONE)));
        let file = files(&centre.dir.join(BOX)).remove(0);
        centre.coming = Some((file.clone(), pending.clone()));
        let now = Instant::now();
        centre.sent.push_back(now);
        centre.real_sent.push_back(now);
        centre.remote_sent.insert("other".into(), VecDeque::from([now]));
        let payload = Text::write("Outgoing", 1).unwrap().remove(0);
        assert!(centre.real_queue(None, &payload, "+123456789", String::new()));
        let (outgoing, _, generation, _) = centre.leaving[0];
        centre.disconnect(Some("345678"));
        assert!(!delivered.exists(), "completed delivery is not put back into the inbox");
        assert_eq!(waiting(&phones, &temp, &id), [pending], "unacknowledged mail still waits");
        assert!(centre.coming.is_none());
        assert_eq!((centre.sent.len(), centre.real_sent.len(), centre.remote_sent["other"].len()), (1, 1, 1));
        assert_eq!(centre.number, "345678");
        assert_ne!(centre.generation, generation);
        // Completion of a real-world send still counts against its original budget, but is
        // tagged with the old execution and cannot answer a new guest transaction.
        let file = centre.dir.join(REALBOX).join(format!("{}.json", hex(&outgoing)));
        fs::rename(&file, file.with_extension(TAKEN)).unwrap();
        centre.real_back(&mut Cell::new(Network::default()));
        assert!(centre.leaving.is_empty());
        assert_eq!(centre.real_sent.len(), 2);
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
    fn a_3310_from_before_gets_the_logo_once() {
        let temp = Temp::new("logo");
        let phones = phones(&temp);
        let [new, old] = ["new", "old"].map(|name| phones.add("NHM-5", None, None, name, BUILT_IN).unwrap());
        let other = add(&phones, "2700");
        for id in [&old, &other] {
            crate::storage::testing::fake(&dir(&temp, id).join("state"), 7);
        }
        let start = |id: &str| {
            Keeper { folder: phones.folder.clone(), id: id.into() }.boots().unwrap();
            waiting(&phones, &temp, id).len()
        };
        assert_eq!([&new, &old, &other].map(|id| start(id)), [0, 1, 0]);
        // the phone has got it, and now the new one has contents, too
        fs::remove_dir_all(dir(&temp, &old).join(BOX)).unwrap();
        crate::storage::testing::fake(&dir(&temp, &new).join("state"), 7);
        assert_eq!([&new, &old].map(|id| start(id)), [0, 0]);
    }

    #[test]
    fn a_message_waits_for_its_phone_and_the_sender_hears_of_it() {
        let temp = Temp::new("mail");
        let phones = phones(&temp);
        let (a, b) = (add(&phones, "A"), add(&phones, "B"));
        let (mut of_a, mut of_b) = (mail(&phones, &a), mail(&phones, &b));
        let long = "Grüße an alle. ".repeat(20);
        for part in sent(&number(&phones, &b), &long, Some(5)) {
            assert_eq!(of_a.accept(part), Some(true));
        }
        for to in ["234567", "112", "+491701234567", ""] {
            assert_eq!(of_a.accept(sent(to, "x", None).remove(0)), Some(false), "{to}");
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
        let accepted = |mail: &mut Mail, to: &str| (0..100).filter(|_| mail.accept(sent(to, "x", None).remove(0)) == Some(true)).count();
        assert_eq!(accepted(&mut a, &to), FROM_ONE);
        assert_eq!(b.accept(sent(&to, "x", None).remove(0)), Some(true));
        assert_eq!(accepted(&mut b, NEMU), RATE.0 - 1);
    }

    /// A number of nobody can only be reached through the real SIM, and only while the user lets
    /// that phone use it; the app claims one before it sends it, and no more than so many an hour
    /// go out.
    #[test]
    fn texts_to_unknown_numbers_wait_for_the_real_sim() {
        let temp = Temp::new("real-sim");
        let phones = phones(&temp);
        let (a, b) = (add(&phones, "A"), add(&phones, "B"));
        let mut of_a = mail(&phones, &a);
        let mut cell = Cell::new(Network::default());
        // without the switch it is refused, whatever the number looks like
        assert_eq!(of_a.accept(sent("+491701234567", "x", None).remove(0)), Some(false));

        phones.change(&a, json!({"realOutgoing": true}).as_object().unwrap()).unwrap();
        assert_eq!(of_a.accept(sent("+491701234567", "x", None).remove(0)), None);
        let list = phones.real_send_list();
        let one = list.as_array().unwrap();
        assert_eq!([&one[0]["to"], &one[0]["phone"], &one[0]["text"]], ["+491701234567", &a[..], "x"]);
        let id = one[0]["id"].as_str().unwrap().to_owned();
        assert_eq!(one.len(), 1);

        // the app claims it: the phone hears it went out right away, and the box is empty
        phones.real_take(&id, true).unwrap();
        of_a.real_back(&mut cell);
        assert_eq!(phones.real_send_list().as_array().unwrap().len(), 0);
        assert_eq!(of_a.real_sent.len(), 1);
        // the same text cannot be claimed twice
        assert!(phones.real_take(&id, true).is_err());

        // the user says no: it is gone, and does not count
        assert_eq!(of_a.accept(sent("+491701234567", "x", None).remove(0)), None);
        let id = phones.real_send_list()[0]["id"].as_str().unwrap().to_owned();
        phones.real_take(&id, false).unwrap();
        of_a.real_back(&mut cell);
        assert_eq!((phones.real_send_list(), of_a.real_sent.len(), of_a.leaving.len()), (json!([]), 1, 0));

        // what nobody has: an emergency number never goes out
        for to in ["112", "911", "999"] {
            assert_eq!(of_a.accept(sent(to, "x", None).remove(0)), Some(false), "{to}");
        }
        // and the box does not grow past its limit
        phones.change(&b, json!({"realOutgoing": true}).as_object().unwrap()).unwrap();
        let mut of_b = mail(&phones, &b);
        // no more texts than a phone's box holds wait for the app, and an hour holds no more
        assert_eq!((0..WAITING_APP).filter(|_| of_b.accept(sent("+441234567890", "x", None).remove(0)).is_none()).count(), WAITING_APP);
        assert_eq!(of_b.accept(sent("+441234567890", "x", None).remove(0)), Some(false), "its box is full");
        // what the app claimed still counts against the hour
        for f in files(&dir(&temp, &b).join(REALBOX)) {
            phones.real_take(f.file_stem().unwrap().to_str().unwrap(), true).unwrap();
        }
        of_b.real_back(&mut cell);
        assert_eq!(of_b.real_sent.len(), WAITING_APP);
        for _ in of_b.real_sent.len()..REAL_RATE.0 {
            assert!(of_b.accept(sent("+441234567890", "x", None).remove(0)).is_none(), "there is still room in this hour");
        }
        assert_eq!(of_b.accept(sent("+441234567890", "x", None).remove(0)), Some(false), "this hour is full");

        // a text that comes in through the real SIM waits in the box of the phone that takes it
        phones.change(&b, json!({"realIncoming": true}).as_object().unwrap()).unwrap();
        let pdu = |from, text| hex(&[&[0][..], &Text::write(text, 1).unwrap()[0].deliver(from, (1_800_000_000, 4))].concat());
        assert_eq!(phones.real_receive(&b, &pdu("+491701234567", "hello")), Ok(()));
        // also from a sender that is a name, as the real network writes them
        assert_eq!(phones.real_receive(&b, &pdu("Vodafone", "free")), Ok(()));
        assert!(phones.real_receive(&b, "00").is_err() && phones.real_receive(&b, "xyz").is_err());
        let there = waiting(&phones, &temp, &b);
        assert_eq!(there.len(), 2, "A's texts went out, not into any phone");
        assert_eq!(match &there[0].content { Content::Text(t, _) => t.read().unwrap(), other => panic!("{other:?}") }, "hello");
        assert_eq!((&there[0].from[..], there[0].at), ("+491701234567", (1_800_000_000, 4)));
        assert_eq!(there[1].from, "Vodafone");
        // a phone without the switch for real texts must refuse it
        assert!(phones.real_receive(&a, &pdu("+491701234567", "no")).is_err(), "the switch is per phone");
    }

    /// Silence from the app is an answer too: after the wait the phone hears the text did not
    /// go out, and the file is gone, so it cannot go out behind the phone's back. What the app
    /// took but could not send is told to the phone by the message centre.
    #[test]
    fn a_text_the_app_says_nothing_about_fails() {
        let temp = Temp::new("real-left");
        let phones = phones(&temp);
        let a = add(&phones, "A");
        phones.change(&a, json!({"realOutgoing": true}).as_object().unwrap()).unwrap();
        let mut of_a = mail(&phones, &a);
        assert!(of_a.accept(sent("+491701234567", "x", None).remove(0)).is_none());
        let mut cell = Cell::new(Network::default());
        // the wait is only there for the app to come and claim the text
        let (id, ..) = of_a.leaving[0];
        of_a.leaving[0].1 = Instant::now();
        of_a.real_back(&mut cell);
        assert!(of_a.leaving.is_empty());
        assert!(phones.real_take(&hex(&id), true).is_err(), "it cannot go out any more");

        // what the app claimed but could not send: the phone hears it from Nemu
        assert_eq!(of_a.accept(sent("+491701234567", "x", None).remove(0)), None);
        let id = of_a.leaving[0].0;
        phones.real_take(&hex(&id), true).unwrap();
        phones.real_failed(&a, "+491701234567").unwrap();
        let there = waiting(&phones, &temp, &a);
        let told: Vec<_> = there.iter().map(|m| match &m.content { Content::Text(t, _) => t.read().unwrap(), _ => panic!() }).collect();
        assert_eq!(told, ["The text to +491701234567 could not be sent."]);
        assert_eq!(there[0].from, NEMU);
        // and it is erased at the next run of the phone: the app has forgotten it
        mail(&phones, &a);
        assert!(files(&dir(&temp, &a).join(REALBOX)).is_empty(), "nothing waits after a run");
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
            assert_eq!(mail.accept(one), Some(true));
        }
        assert_eq!(waiting(&phones, &temp, &a).len(), 2, "a report for each part that wanted one");
        let list = phones.messages();
        let of = |key: &str| list.as_array().unwrap().iter().map(|m| m[key].clone()).collect::<Vec<_>>();
        assert_eq!(of("kind"), ["text", "other", "picture", "tune", "text"]);
        assert_eq!(of("complete"), [false, true, true, true, true]);
        assert_eq!((&of("text")[4], &of("name")[4], &of("phone")[4]), (&json!(long), &json!("Snake"), &json!(a)));
        let id = |i: usize| of("id")[i].as_str().unwrap().to_owned();
        assert_eq!(phones.message(&id(3)).unwrap()["notes"][0][0].as_f64().unwrap().round(), 523.0);
        assert_eq!(phones.message(&id(3)).unwrap()["rtttl"], "Scale:d=4,o=5,b=100:4c,4d,4e\n");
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

    #[test]
    fn the_list_of_phones_shows_what_waits_and_it_goes_when_taken() {
        let temp = Temp::new("waiting");
        let phones = phones(&temp);
        let (a, b) = (add(&phones, "A"), add(&phones, "B"));
        let seen = phones.wait(0, Duration::ZERO);
        assert_eq!(phones.wait(seen, Duration::ZERO), seen);
        // One long text in three parts, a tune, a picture message, and two texts: 5 entries.
        phones.send_text(&b, &"y".repeat(300)).unwrap();
        phones.send_tune(&b, "A:d=4,o=5,b=63:a").unwrap();
        phones.send_picture(&b, [8, 1], "ff", "").unwrap();
        phones.send_text(&b, "one").unwrap();
        phones.send_text(&b, "two").unwrap();
        assert_ne!(phones.wait(seen, Duration::ZERO), seen, "the app hears of it");
        // A delivery report and the notice of a multimedia message are not messages of their own.
        let report = Message { from: number(&phones, &a), at: time(), content: Content::Arrived(5, time()), remote: None };
        put(&dir(&temp, &b).join(BOX), &report, (WAITING, FROM_ONE));
        let notice = Message { from: NEMU.into(), at: time(), content: Content::Text(nemu_gsm::mms::push(b"").unwrap().remove(0), None), remote: None };
        put(&dir(&temp, &b).join(BOX), &notice, (WAITING, FROM_ONE));
        // A damaged file is quietly looked over.
        fs::write(dir(&temp, &b).join(BOX).join("broken.json"), "{").unwrap();
        let shown = phones.waiting(&b);
        assert_eq!(
            shown.as_array().unwrap().iter().map(|w| (w["kind"].as_str().unwrap(), w["from"].as_str().unwrap())).collect::<Vec<_>>(),
            vec![("text", "Nemu"), ("tune", "Nemu"), ("picture", "Nemu"), ("text", "Nemu"), ("text", "Nemu")],
            "the parts of the long text are one entry: {shown}"
        );
        assert!(shown.as_array().unwrap().iter().all(|w| w["time"].as_u64().is_some()));

        // When the phone takes a message, its entry is gone.
        let mut of_b = mail(&phones, &b);
        let file = files(&dir(&temp, &b).join(BOX)).into_iter().find(|f| {
            matches!(Message::read(f), Some(Message { content: Content::Text(t, _), .. }) if t.read().is_some_and(|t| t == "one"))
        }).unwrap();
        of_b.arrived(Ok(()), &file, &Message::read(&file).unwrap());
        assert_eq!(phones.waiting(&b).as_array().unwrap().len(), 4, "the taken text is gone");
    }

    /// A game that asks its price over a text is answered as the service that is gone
    /// answered: what it costs, where to send the confirmation, and that it went through.
    /// The whole purchase runs over these, and needs no real number to reach.
    #[test]
    fn games_ask_and_are_answered_and_pushed_until_done() {
        let temp = Temp::new("games");
        let phones = phones(&temp);
        let (a, _b) = (add(&phones, "A"), add(&phones, "B"));
        let mut of_a = mail(&phones, &a);
        macro_rules! buy {
            ($text:literal) => { of_a.accept(sent(games::PURCHASE, $text, None).remove(0)) };
        }
        let box_of_a = || {
            files(&dir(&temp, &a).join(BOX)).into_iter().map(|f| Message::read(&f).unwrap()).collect::<Vec<_>>()
        };
        let texts = |box_of: Vec<Message>| box_of.into_iter().filter_map(|m| match m.content {
            Content::Text(t, _) => Some(t),
            _ => None,
        }).collect::<Vec<Text>>();
        // The answers are for a port, in octets, not letters.
        let says = |t: &Text| String::from_utf8_lossy(t.content()).into_owned();

        // The price question, as the library of the games writes it: what it buys, where
        // it listens, and what its registration is.
        assert_eq!(
            buy!("mpg I1;001;01;001;01;en;cid:21463@content.nokia.com;85669;;Nokia2700c-2%2F09.95;1820;004400001409174;001010101300139;;"),
            Some(true)
        );
        let answers = texts(box_of_a());
        assert_eq!(answers.len(), 1);
        assert_eq!(says(&answers[0]), "I1;1-1;nemu;0;;;;[F;RnJlZQ==;P;;]");
        assert_eq!(answers[0].read_header().port, Some(1820), "it answers on the library's own port");
        assert_eq!(box_of_a()[0].from, "0004567");

        // No end of the purchase goes out until its user has taken the offer: however
        // often the library is given one, it drops them all.
        assert_eq!(of_a.told().as_deref(), Some("A game asks to be bought. Nemu answers."));
        for _ in 0..100 {
            assert!(!of_a.games.pushes(&dir(&temp, &a)), "its user has not accepted the price yet");
        }
        assert_eq!(of_a.told(), None, "a purchase that never ends says nothing yet");
        // The user took the offer: the answer says the text will cost nothing, and one
        // end of the purchase follows for every time the library asks for one, until it
        // asks whether the rights are there: they are, and nothing goes out.
        assert_eq!(buy!("mpg C1;nemu;F;P;"), Some(true));
        assert_eq!(says(&texts(box_of_a())[1]), "C1;1-1;nemu;P;1;;;");
        let reg_of = |t: &Text| says(t).split(';').nth(4).unwrap().to_string();
        takes(&mut of_a, &temp, &a);
        assert!(of_a.games.pushes(&dir(&temp, &a)));
        assert_eq!(reg_of(&texts(box_of_a())[0]), "85669", "the push is of this purchase");
        for _ in 0..4 {
            assert!(!of_a.games.pushes(&dir(&temp, &a)), "its last end still waits for the library");
            takes(&mut of_a, &temp, &a);
            assert!(of_a.games.pushes(&dir(&temp, &a)), "and the library having taken it, another comes");
        }
        assert_eq!(buy!("mpg N1;0;cid:21463@content.nokia.com;nemu112;"), Some(true), "the service heard the rights question");
        takes(&mut of_a, &temp, &a);
        assert!(!of_a.games.pushes(&dir(&temp, &a)), "the purchase is over, and so is the pushing");
        assert!(!of_a.games.pushes(&dir(&temp, &a)), "turning again does not push either");
        assert_eq!(of_a.told().as_deref(), Some("The game is unlocked."));
        assert_eq!(of_a.told(), None, "the user hears of it once");

        // Anything else that the phone writes there is not a purchase: it goes as any
        // other text of its would, and no answer is put behind it.
        let before = box_of_a().len();
        assert_eq!(buy!("mpg X1;anything"), Some(false), "it is not answered, nor does it reach anyone");
        assert_eq!(box_of_a().len(), before);
    }

    /// The user hears of a purchase at its first question, not at each one.
    #[test]
    fn a_purchase_is_told_at_its_beginning() {
        let temp = Temp::new("games-told");
        let phones = phones(&temp);
        let mut of_a = mail(&phones, &add(&phones, "A"));
        let price = "mpg I1;001;01;001;01;en;cid:21462@content.nokia.com;91234;;Nokia2700c-2%2F09.95;1820;";
        of_a.accept(sent(games::PURCHASE, price, None).remove(0));
        assert_eq!(of_a.told().as_deref(), Some("A game asks to be bought. Nemu answers."));
        of_a.accept(sent(games::PURCHASE, price, None).remove(0));
        assert_eq!(of_a.told(), None);
    }

    /// Both ends have a text in their logs, and the sender's says when the other phone took it.
    #[test]
    fn the_log_says_what_became_of_a_text() {
        let temp = Temp::new("log-texts");
        let phones = phones(&temp);
        let (a, b) = (add(&phones, "A"), add(&phones, "B"));
        let (mut of_a, mut of_b) = (mail(&phones, &a), mail(&phones, &b));
        of_a.accept(sent(&number(&phones, &b), "Hello", None).remove(0));
        of_a.accept(sent("123", "Nobody", None).remove(0));
        let states = |id: &str| phones.log(id).unwrap().as_array().unwrap().iter()
            .map(|e| ["text", "name", "state"].map(|key| e[key].as_str().unwrap().to_owned()).join(" ")).collect::<HashSet<_>>();
        let set = |all: [&str; 2]| all.map(String::from).into_iter().collect::<HashSet<_>>();
        assert_eq!(states(&a), set(["Hello B sent", "Nobody  failed"]));
        assert!(states(&b).is_empty(), "it waits");
        let file = files(&dir(&temp, &b).join(BOX)).remove(0);
        of_b.arrived(Ok(()), &file, &Message::read(&file).unwrap());
        assert_eq!(states(&a), set(["Hello B arrived", "Nobody  failed"]));
        assert_eq!(states(&b), HashSet::from(["Hello A arrived".to_owned()]));
        phones.erase(&b).unwrap();
        assert!(states(&b).is_empty());
    }

    /// Nothing else may wait for the phone when the end of its purchase is pushed: the
    /// library of the games drops whatever comes while it is not asking for one, so a box
    /// of ends that came early is what kept a real phone waiting for its game for ever.
    #[test]
    fn the_end_of_a_purchase_waits_until_nothing_else_does() {
        let temp = Temp::new("games-waits");
        let phones = phones(&temp);
        let a = add(&phones, "A");
        let mut of_a = mail(&phones, &a);
        macro_rules! buy {
            ($text:literal) => { of_a.accept(sent(games::PURCHASE, $text, None).remove(0)) };
        }
        // The price is taken, but its answers still wait in the box: no end may join them.
        buy!("mpg I1;001;01;001;01;en;cid:21463@content.nokia.com;85669;;Nokia2700c-2%2F09.95;1820;004400001409174;001010101300139;");
        buy!("mpg C1;nemu;F;P;");
        assert!(!of_a.games.pushes(&dir(&temp, &a)), "the answers are still in the way");
        takes(&mut of_a, &temp, &a);
        assert!(of_a.games.pushes(&dir(&temp, &a)), "nothing else waits now");
        assert!(!of_a.games.pushes(&dir(&temp, &a)), "not while its own end waits in the box");
        takes(&mut of_a, &temp, &a);
        assert!(of_a.games.pushes(&dir(&temp, &a)), "the library having taken it, another comes");
    }

    /// The answers need the setting on, and it is on for every phone that has not turned
    /// it off; what a phone asks without it goes as any other text of its would.
    #[test]
    fn games_are_not_answered_when_the_phone_turned_them_off() {
        let temp = Temp::new("games-off");
        let phones = phones(&temp);
        let (a, b) = (add(&phones, "A"), add(&phones, "B"));
        assert!(games::unlocks(&read(&dir(&temp, &a)).unwrap()), "on at first");
        phones.change(&b, &Map::from_iter([("gameUnlocks".to_string(), Value::Bool(false))])).unwrap();
        assert!(!games::unlocks(&read(&dir(&temp, &b)).unwrap()));
        let mut of_b = mail(&phones, &b);
        assert_eq!(
            of_b.accept(sent(games::PURCHASE, "mpg I1;001;;", None).remove(0)),
            Some(false),
            "no such number, as any other text of a closed phone"
        );
        assert!(files(&dir(&temp, &b).join(BOX)).is_empty(), "no answer is put");
        // The setting shows in the list of phones, as the app's toggle reads it.
        let shown = |phones: &Phones, id: &str| {
            phones.list().as_array().unwrap().iter().find(|p| p["id"] == *id).unwrap()["gameUnlocks"].clone()
        };
        assert_eq!(shown(&phones, &a), Value::Bool(true), "on at first");
        assert_eq!(shown(&phones, &b), Value::Bool(false));
    }

    /// The purchase of a new game forgets the one before: the port and the registration
    /// come from the last price question.
    #[test]
    fn a_new_price_question_starts_a_new_purchase() {
        let temp = Temp::new("games-again");
        let phones = phones(&temp);
        let a = add(&phones, "A");
        let mut of_a = mail(&phones, &a);
        let price = "mpg I1;001;01;001;01;en;cid:21462@content.nokia.com;91234;;Nokia2700c-2%2F09.95;1820;004400001409174;001010101300139;";
        let ask = |of_a: &mut Mail, text: &str| of_a.accept(sent(games::PURCHASE, text, None).remove(0));
        ask(&mut of_a, price);
        ask(&mut of_a, "mpg C1;nemu;F;P;");
        // The other game's price comes before the library of the first is done: a phone
        // could have more than one asking at once, and the later one is what is answered.
        let again = "mpg I1;001;01;001;01;en;cid:21463@content.nokia.com;85669;;Nokia2700c-2%2F09.95;1830;004400001409174;001010101300139;";
        ask(&mut of_a, again);
        assert!(!of_a.games.pushes(&dir(&temp, &a)), "the new price has not been taken yet");
        ask(&mut of_a, "mpg C1;nemu;F;P;");
        takes(&mut of_a, &temp, &a);
        assert!(of_a.games.pushes(&dir(&temp, &a)));
        let last = files(&dir(&temp, &a).join(BOX)).into_iter().map(|f| Message::read(&f).unwrap()).find_map(|m| match m.content {
            Content::Text(t, _) if String::from_utf8_lossy(t.content()).starts_with("S1;") => Some(t),
            _ => None,
        }).unwrap();
        let says = String::from_utf8_lossy(last.content()).into_owned();
        let fields: Vec<&str> = says.split(';').collect();
        assert_eq!((fields[4], last.read_header().port), ("85669", Some(1830)), "the last question's");
    }
}
