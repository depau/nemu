//! "Nemu" beside every phone, by Bluetooth: it takes the files that the phone sends, which then are among its
//! messages, and gives it files of the user. It is in this process only, without any network, and no other phone
//! sees it.

use std::io::Write;
use std::sync::mpsc::{self, Sender};

use nemu_bluetooth::peer::{self, Event, Failure, Peer};
use nemu_bluetooth::Address;
use nemu_family_rap::RapMachine;

use super::*;

/// For files, and what is known of each.
const HUB: &str = "files";
/// The largest file, all files, and how many.
const LARGEST: u64 = 20_000_000;
const TOGETHER: u64 = 200_000_000;
const MOST: usize = 500;
/// 02:4E:65:6D:75:00, in the range for private use, with the last byte first.
const ADDRESS: Address = [0x00, 0x75, 0x6D, 0x65, 0x4E, 0x02];

/// A file on its way to a phone, for its [`Hub`].
pub(crate) struct Sending {
    file: peer::File,
    progress: Arc<Progress>,
    done: Sender<Result<(), String>>,
}

/// A file on its way from the phone. Dropped before it is complete, it leaves nothing.
struct Coming {
    file: File,
    part: PathBuf,
    id: String,
    name: String,
    kind: String,
    size: u64,
    failed: bool,
}

impl Drop for Coming {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.part); // it is gone if it was complete
    }
}

/// The device beside one phone, while that is on.
pub(crate) struct Hub {
    store: PathBuf,
    phone: String,
    number: String,
    peer: Peer,
    /// The phone knows of it.
    met: bool,
    looked: Option<Instant>,
    coming: Option<Coming>,
    sending: Option<(Arc<Progress>, u64, Sender<Result<(), String>>)>,
}

fn descriptions(store: &Path) -> Vec<(PathBuf, Description)> {
    let files = fs::read_dir(store).into_iter().flatten().flatten().map(|e| e.path());
    let files = files.filter(|f| f.extension().is_some_and(|e| e == "json"));
    files.filter_map(|f| Some((f.clone(), serde_json::from_slice(&fs::read(f).ok()?).ok()?))).collect()
}

fn size(d: &Description) -> u64 {
    d.get("size").and_then(Value::as_u64).unwrap_or(0)
}

fn find(folder: &Folder, id: &str) -> Option<(PathBuf, Description)> {
    descriptions(&folder.data.join(HUB)).into_iter().find(|(f, _)| stem(f) == id)
}

fn describe(folder: &Folder, file: &Path, d: &Description, full: bool) -> Value {
    let name = folder.dir(text(d, "phone")).ok().and_then(|dir| read(&dir));
    let mut shown = json!({
        "id": stem(file), "from": d.get("from"), "phone": if name.is_some() { text(d, "phone") } else { "" },
        "name": name.as_ref().map_or("", |d| text(d, "name")), "at": d.get("at"), "kind": "file", "complete": true,
        "text": d.get("text"), "type": d.get("type"), "size": size(d),
    });
    if full {
        shown["path"] = file.with_extension("data").to_string_lossy().into();
    }
    shown
}

pub(super) fn list(folder: &Folder) -> Vec<Value> {
    descriptions(&folder.data.join(HUB)).iter().map(|(file, d)| describe(folder, file, d, false)).collect()
}

pub(super) fn show(folder: &Folder, id: &str) -> Option<Value> {
    find(folder, id).map(|(file, d)| describe(folder, &file, &d, true))
}

pub(super) fn delete(folder: &Folder, id: &str) -> Option<Result<(), String>> {
    let (file, _) = find(folder, id)?;
    // the description last: without it nobody would find the content again
    let gone = |path: &Path| fs::remove_file(path).or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(failed(e)) });
    Some(gone(&file.with_extension("data")).and_then(|()| gone(&file)))
}

impl Hub {
    pub(in crate::phones) fn new(folder: &Folder, id: &str) -> Option<Self> {
        let number = text(&read(&folder.dir(id).ok()?)?, "number").to_owned();
        let store = folder.data.join(HUB);
        // what a process has left that was ended in the middle
        for file in fs::read_dir(&store).into_iter().flatten().flatten().map(|e| e.path()) {
            let old = fs::metadata(&file).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|t| t.as_secs() > 3600);
            if old && !file.with_extension("json").exists() {
                let _ = fs::remove_file(file);
            }
        }
        let peer = Peer::new(ADDRESS, "Nemu");
        Some(Hub { store, phone: id.into(), number, peer, met: false, looked: None, coming: None, sending: None })
    }

    /// A file goes to the phone or comes from it.
    pub fn is_busy(&self) -> bool {
        self.coming.is_some() || self.sending.is_some()
    }

    /// After every run of the phone, before its range takes the messages for others.
    pub fn step(&mut self, machine: &RapMachine, queue: &Mutex<VecDeque<Sending>>) {
        let next = if self.sending.is_none() && !self.peer.sends() { queue.lock().unwrap().pop_front() } else { None };
        if machine.with_adapter(|_| ()).is_some() {
            if let Some(next) = next {
                let _ = next.done.send(Err("This phone uses a Bluetooth adapter, so it meets only real devices.".into()));
            }
            return;
        }
        if self.coming.is_none() && self.looked.is_none_or(|t| t.elapsed() >= Duration::from_secs(5)) {
            self.looked = Some(Instant::now());
            self.peer.set_room(self.room());
        }
        machine.with_bluetooth(|controller, now| {
            if !std::mem::replace(&mut self.met, true) {
                // a connection from before the phone was saved
                controller.out_of_range(now, ADDRESS);
                controller.in_range(self.peer.state().clone());
            }
            let phone = controller.state().address;
            let on = controller.is_on();
            if !on {
                self.peer.reset();
            }
            if let Some(Sending { file, progress, done }) = next.filter(|n| !n.progress.cancelled.load(Ordering::Relaxed)) {
                if on {
                    self.sending = Some((progress, file.size.into(), done));
                    self.peer.send(now, phone, file);
                } else {
                    let _ = done.send(Err("Bluetooth is off on this phone.".into()));
                }
            }
            if self.sending.as_ref().is_some_and(|s| s.0.cancelled.load(Ordering::Relaxed)) {
                self.peer.cancel();
            }
            for message in controller.to_peer(ADDRESS) {
                self.peer.from_air(now, phone, message);
            }
            self.peer.poll(now);
            while let Some(event) = self.peer.take_event() {
                self.happened(event);
            }
            while let Some(message) = self.peer.to_air() {
                controller.from_air(now, ADDRESS, message);
            }
        });
        if let (Some((progress, size, _)), Some(is)) = (&self.sending, self.peer.progress()) {
            let (done, total) = match is {
                peer::Progress::Connecting => (0, 0),
                peer::Progress::Asks => (0, *size),
                peer::Progress::Bytes(done) => (done, *size),
            };
            progress.total.store(total, Ordering::Relaxed);
            progress.done.store(done, Ordering::Relaxed);
        }
    }

    fn room(&self) -> u64 {
        let all = descriptions(&self.store);
        let used = all.iter().map(|(_, d)| size(d)).sum();
        if all.len() >= MOST { 0 } else { TOGETHER.saturating_sub(used).min(LARGEST) }
    }

    fn happened(&mut self, event: Event) {
        match event {
            Event::Begins { name, kind } => {
                self.coming = Coming::new(&self.store, name, kind).inspect_err(|e| complain(format_args!("a file by Bluetooth: {e}"))).ok();
            }
            Event::Part(data) => {
                if let Some(coming) = &mut self.coming {
                    coming.failed |= coming.file.write_all(&data).is_err();
                    coming.size += data.len() as u64;
                }
            }
            Event::Complete => {
                let stored = self.coming.take().filter(|_| self.room() > 0).is_some_and(|c| c.keep(&self.store, &self.phone, &self.number));
                self.looked = None;
                self.peer.stored(stored);
            }
            Event::Lost => self.coming = None,
            Event::Sent(result) => {
                let Some((.., done)) = self.sending.take() else { return };
                let _ = done.send(result.map_err(|why| match why {
                    Failure::Unreachable => "The phone does not answer. Its Bluetooth may be off.",
                    Failure::Hidden => "The phone is hidden, so it takes files only from paired devices. Change “My phone’s visibility” in its Bluetooth menu.",
                    Failure::NoService => "The phone takes no files now.",
                    Failure::Refused | Failure::NoAnswer => "The file was not accepted on the phone.",
                    Failure::Full => "The phone has no room for this file.",
                    Failure::Broken => "The connection to the phone broke off.",
                    Failure::Cancelled => "Cancelled.",
                    Failure::File => "The file could not be read.",
                }.into()));
            }
        }
    }
}

impl Coming {
    fn new(store: &Path, name: String, kind: String) -> Result<Self, String> {
        fs::create_dir_all(store).map_err(failed)?;
        let id = random_id()?;
        let part = store.join(format!("{id}.part"));
        let file = File::create(&part).map_err(failed)?;
        let clean = |s: String| s.chars().filter(|c| !c.is_control()).collect();
        Ok(Coming { file, part, id, name: clean(name), kind: clean(kind), size: 0, failed: false })
    }

    /// `false` if the disk is full.
    fn keep(self, store: &Path, phone: &str, number: &str) -> bool {
        let d = json!({"phone": phone, "from": number, "at": time().0 * 1000, "text": self.name, "type": self.kind, "size": self.size});
        let data = store.join(&self.id).with_extension("data");
        let kept = !self.failed
            && self.file.sync_all().is_ok()
            && fs::rename(&self.part, &data).is_ok()
            && storage::replace(&data.with_extension("json"), d.to_string().as_bytes()).is_ok();
        if !kept {
            let _ = fs::remove_file(data);
        }
        kept
    }
}

impl Phones {
    /// Give a phone a file by Bluetooth. What is wrong already is said at once; the rest is work for another thread.
    pub fn send_file(&self, id: &str, from: &Path, name: &str, kind: &str) -> Result<impl FnOnce(&Progress) -> Result<(), Stopped> + Send + use<>, String> {
        let d = read(&self.folder.dir(id)?).ok_or("its description is damaged")?;
        if !model::known(&code(&d)).is_ok_and(|m| m.bluetooth()) {
            return Err("This phone has no Bluetooth.".into());
        }
        let content = File::open(from).map_err(failed)?;
        let about = content.metadata().map_err(failed)?;
        if !about.is_file() {
            return Err("This is not a file.".into());
        }
        if about.len() > LARGEST {
            return Err("The file is larger than 20 MB.".into());
        }
        let content = Box::new(io::BufReader::new(content));
        let file = peer::File { name: name.into(), kind: kind.into(), size: about.len() as u32, content };
        let phone = self.phone(self.handle(id));
        Ok(move |job: &Progress| {
            let off = || Stopped::Failed("The phone is off.".into());
            let phone = phone.filter(|p| p.status().state.on()).ok_or_else(off)?;
            let progress = Arc::new(Progress::default());
            let (done, result) = mpsc::channel();
            phone.give(Sending { file, progress: progress.clone(), done });
            loop {
                match result.recv_timeout(Duration::from_millis(100)) {
                    Ok(result) => return result.map_err(Stopped::Failed),
                    Err(mpsc::RecvTimeoutError::Timeout) if phone.status().state.on() => {}
                    Err(_) => {
                        // it may still be in the queue
                        progress.cancelled.store(true, Ordering::Relaxed);
                        return Err(Stopped::Failed("The phone was switched off.".into()));
                    }
                }
                job.total.store(progress.total.load(Ordering::Relaxed), Ordering::Relaxed);
                job.done.store(progress.done.load(Ordering::Relaxed), Ordering::Relaxed);
                if job.cancelled.load(Ordering::Relaxed) {
                    progress.cancelled.store(true, Ordering::Relaxed);
                    return Err(Stopped::Cancelled);
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phones::tests::phones;
    use crate::storage::testing::Temp;

    #[test]
    fn a_file_from_a_phone_is_among_its_messages() {
        let temp = Temp::new("hub");
        let phones = phones(&temp);
        let id = phones.add("RM-561", None, None, "A", BUILT_IN).unwrap();
        let mut hub = Hub::new(&phones.folder, &id).unwrap();
        let store = phones.folder.data.join(HUB);
        let count = || fs::read_dir(&store).unwrap().count();
        let mut push = |events: Vec<Event>| events.into_iter().for_each(|e| hub.happened(e));
        let begins = || Event::Begins { name: "../a\n.jpg".into(), kind: "image/jpeg".into() };
        push(vec![begins(), Event::Part(b"abc".into()), Event::Lost]);
        assert_eq!((count(), phones.messages()), (0, json!([])), "half a file is none");
        push(vec![begins(), Event::Part(b"abc".into()), Event::Part(b"de".into()), Event::Complete]);
        let all = phones.messages();
        let one = &all[0];
        assert_eq!((&one["kind"], &one["text"], &one["type"], &one["size"], &one["phone"]), (&json!("file"), &json!("../a.jpg"), &json!("image/jpeg"), &json!(5), &json!(id)));
        let message = one["id"].as_str().unwrap();
        let path = PathBuf::from(phones.message(message).unwrap()["path"].as_str().unwrap());
        assert!(path.starts_with(&store) && fs::read(&path).unwrap() == b"abcde");
        assert!(phones.forward_message(message, &id).is_err());
        phones.delete_message(message).unwrap();
        assert_eq!(count(), 0);
        // before anything is asked of the phone
        let send = |from: &Path| phones.send_file(&id, from, "x", "").err();
        assert!(send(&temp.0.join("nothing")).is_some() && send(&temp.0).is_some());
        let file = temp.0.join("large");
        File::create(&file).unwrap().set_len(LARGEST + 1).unwrap();
        assert_eq!(send(&file).unwrap(), "The file is larger than 20 MB.");
        fs::write(&file, "x").unwrap();
        let work = phones.send_file(&id, &file, "x", "").ok().unwrap();
        assert_eq!(work(&Progress::default()), Err(Stopped::Failed("The phone is off.".into())));
    }
}
