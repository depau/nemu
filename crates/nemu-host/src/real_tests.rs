//! An emulated 2700 as if it were a real one: its firmware answers, and the test plays the
//! computer's USB system. The firmware is not in the repository; without it these say so and pass.

use std::io::{Cursor, Write};

use nemu_core::usb::{UsbDevice, UsbHost};
use nemu_family_rap::{nor_from_fpsx, Board, RapMachine};
use nemu_firmware::load_fpsx;
use nemu_usb::files::{Entry, Outcome, Reply, Store};
use nemu_usb::Port;

use super::*;

const HZ: u64 = 235_000_000;
const MS: usize = HZ as usize / 1000;
const UNPLUGGED: &str = "device disconnected";

/// What the kernel does with a phone: it gives it an address and chooses the configuration.
#[derive(Default)]
struct Kernel {
    port: Port,
    configured: bool,
    parts: Vec<(u8, Vec<u8>)>,
    product: u16,
    finished: Vec<Finished>,
    /// Counts the times that a phone came.
    came: u32,
}

const CONFIGURE: u64 = 1 << 50;

impl UsbHost for Kernel {
    fn poll(&mut self, now: Duration, device: &mut dyn UsbDevice) {
        let finished = self.port.poll(now, device);
        if !self.port.ready() {
            (self.configured, self.parts) = (false, Vec::new());
            return;
        }
        if self.parts.is_empty() {
            self.parts = self.port.parts().map(|(kind, d)| (kind, d.to_vec())).collect();
            let (d, _) = self.port.descriptors();
            self.product = u16::from_le_bytes([d[10], d[11]]);
            self.port.submit(Transfer { id: CONFIGURE, request: [0, 9, 1, 0, 0, 0, 0, 0], ..Default::default() });
        }
        for f in finished {
            if f.transfer.id == CONFIGURE {
                (self.configured, self.came) = (true, self.came + 1);
            } else {
                self.finished.push(f);
            }
        }
    }
}

struct Phone {
    machine: RapMachine,
    kernel: Arc<Mutex<Kernel>>,
}

impl Phone {
    fn new() -> Option<Self> {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../firmware/rm561/files/Nokia 2700 (RM-561) 9.98/RM-561");
        let files = ["mcusw", "ppm_mh", "image_mh_blac"].map(|ext| std::fs::read(format!("{dir}/rm561__09.98.{ext}")));
        let [Ok(mcusw), Ok(ppm), Ok(image)] = files else {
            eprintln!("skipped: retail firmware not present");
            return None;
        };
        let files = [mcusw, ppm, image].map(|f| load_fpsx(&f).unwrap());
        let board = Board::rm561();
        let mut machine = RapMachine::new(&board, nor_from_fpsx(&board, &files).unwrap()).unwrap();
        machine.synthetic_drm_key = true;
        machine.cpu.idle_skip = true;
        machine.insert_sim(None);
        machine.run(20 * HZ as usize).unwrap();
        let mut phone = Phone { machine, kernel: Default::default() };
        phone.plug();
        Some(phone)
    }

    fn plug(&mut self) {
        let came = self.kernel.lock().unwrap().came;
        self.machine.plug_usb(self.kernel.clone());
        self.wait_for(came);
    }

    /// Until the phone is there once more.
    fn wait_for(&mut self, came: u32) {
        for _ in 0..20_000 {
            self.machine.run(MS).unwrap();
            if self.kernel.lock().unwrap().came > came {
                return;
            }
        }
        panic!("the phone does not come");
    }

    fn offer(&self) -> Offer {
        let kernel = self.kernel.lock().unwrap();
        Offer::of(kernel.parts.iter().filter(|(kind, _)| *kind == 4).map(|(_, d)| [d[3], d[4], d[5]]))
    }

    fn parts(&self) -> Vec<(u8, Vec<u8>)> {
        self.kernel.lock().unwrap().parts.clone()
    }

    fn press(&mut self, key: &str) {
        for down in [true, false] {
            assert!(self.machine.set_key(key, down));
            self.machine.run(200 * MS).unwrap();
        }
    }

    /// Time of the phone, whoever is at the cable.
    fn now(&self) -> Duration {
        self.machine.duration(self.machine.guest_time())
    }
}

/// The cable in the hand of a [`Session`]: the phone runs while it waits.
struct Cable {
    phone: Phone,
    /// What was sent to the phone.
    sent: Vec<Vec<u8>>,
}

impl Link for Cable {
    fn submit(&mut self, transfer: Transfer) {
        if !transfer.fetches() && transfer.endpoint != 0 {
            self.sent.push(transfer.data.clone());
        }
        self.phone.kernel.lock().unwrap().port.submit(transfer);
    }
}

impl Socket for Cable {
    fn poll(&mut self) -> Result<Vec<Finished>, String> {
        self.phone.machine.run(MS).unwrap();
        let mut kernel = self.phone.kernel.lock().unwrap();
        if kernel.configured { Ok(std::mem::take(&mut kernel.finished)) } else { Err(UNPLUGGED.into()) }
    }
}

fn open(phone: Phone) -> Session<Cable> {
    let parts = phone.parts();
    Session::new(Cable { phone, sent: Vec::new() }, parts.iter().map(|(kind, d)| (*kind, &d[..]))).expect("it has Phonet")
}

/// As Linux does it when a program lets go of the interface: what waits is taken back, and the phone is told.
fn close(session: Session<Cable>) -> Phone {
    let mut phone = session.link.socket.phone;
    let data = Function::find(phone.parts().iter().map(|(kind, d)| (*kind, &d[..]))).unwrap().data;
    {
        let port = &mut phone.kernel.lock().unwrap().port;
        (0..100).for_each(|id| drop(port.cancel(id)));
        port.submit(Transfer { id: CONFIGURE - 1, request: [1, 11, 0, 0, data, 0, 0, 0], ..Default::default() });
    }
    while !std::mem::take(&mut phone.kernel.lock().unwrap().finished).iter().any(|f| f.transfer.id == CONFIGURE - 1) {
        phone.machine.run(MS).unwrap();
    }
    phone
}

/// As an emulated phone's own cable would: put files there, which [`Session`] cannot.
fn put(mut phone: Phone, files: &[(Place, Vec<u8>)]) -> Phone {
    let parts = phone.parts();
    let link = &phone.kernel;
    let mut client =
        Client::open(files::Phone::Emulated, parts.iter().map(|(kind, d)| (*kind, &d[..])), &mut link.lock().unwrap().port).unwrap();
    for (place, data) in files {
        client.request(Request::Put(place.clone(), Box::new(Cursor::new(data.clone()))));
    }
    let mut missing = files.len();
    while missing > 0 {
        phone.machine.run(MS).unwrap();
        let now = phone.now();
        let kernel = &mut *phone.kernel.lock().unwrap();
        client.poll(now, std::mem::take(&mut kernel.finished), &mut kernel.port).unwrap();
        for (_, outcome) in client.outcomes() {
            outcome.unwrap();
            missing -= 1;
        }
    }
    phone
}

fn step(session: &mut Session<Cable>) -> Result<(), String> {
    let now = session.link.socket.phone.now();
    session.step(now)
}

fn ask(session: &mut Session<Cable>, request: Request) -> Outcome {
    session.client.request(request);
    for _ in 0..60_000 {
        step(session).unwrap();
        if let Some((_, outcome)) = session.client.outcomes().pop() {
            return outcome;
        }
    }
    panic!("no outcome");
}

fn list(session: &mut Session<Cable>, path: &str) -> Vec<Entry> {
    match ask(session, Request::List(memory(path))) {
        Ok(Reply::Entries(entries)) => entries,
        other => panic!("{other:?}"),
    }
}

fn memory(path: &str) -> Place {
    Place::new(Store::Memory, path)
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn get(session: &mut Session<Cable>, place: Place) -> Vec<u8> {
    let to = Shared::default();
    ask(session, Request::Get(place, Box::new(to.clone()))).unwrap();
    let data = to.0.lock().unwrap().clone();
    data
}

#[test]
fn files_contacts_and_the_picture_of_a_2700_are_read_and_nothing_is_written() {
    let Some(phone) = Phone::new() else { return };
    assert_eq!(phone.kernel.lock().unwrap().product, 0x028F);
    assert_eq!(phone.offer(), Offer::Files);
    let data = |length: usize| (0..length).map(|i| (i * 7 % 251) as u8).collect::<Vec<_>>();
    let folder = "predefgallery/predefgraphics";
    // empty, whole packets, whole pieces, and more than the length of one USB transfer
    let all = [
        ("empty.bin".to_string(), data(0)),
        ("64.bin".into(), data(64)),
        ("8000.bin".into(), data(8000)),
        ("large.bin".into(), data(300_001)),
        ("Фото è 照片 'a' & #1 %20.jpg".into(), data(77)),
        (format!("{}.txt", "long".repeat(25)), data(5)),
    ];
    let files: Vec<_> = all.iter().map(|(name, data)| (memory(&format!("{folder}/{name}")), data.clone())).collect();
    let phone = plug_again(put(phone, &files));

    let mut session = open(phone);
    let before = list(&mut session, folder);
    for (name, data) in &all {
        let entry = before.iter().find(|e| e.name == *name).unwrap_or_else(|| panic!("{name} is not in the list"));
        assert_eq!((entry.size as usize, entry.folder), (data.len(), false));
        assert!(get(&mut session, memory(&format!("{folder}/{name}"))) == *data, "{name}");
    }
    assert!(list(&mut session, "").iter().any(|e| e.system && e.folder));
    assert!(matches!(ask(&mut session, Request::List(Place::new(Store::Card, ""))), Err(Error::NoCard)));
    assert!(matches!(ask(&mut session, Request::Contacts(contacts::Request::List)), Ok(Reply::Contacts(found)) if found.is_empty()));
    let picture = Shared::default();
    ask(&mut session, Request::Picture(Box::new(picture.clone()))).unwrap();
    assert!(picture.0.lock().unwrap().starts_with(b"\x89PNG"));
    assert!(session.link.socket.sent.len() > 50 && session.link.socket.sent.iter().all(|m| only_reads(m)));

    // Nemu has no function for these. If it had, the phone would still not hear of it.
    let (place, inside) = (memory(&format!("{folder}/64.bin")), memory(&format!("{folder}/new")));
    for request in [
        Request::Delete(place.clone()),
        Request::MakeFolder(inside.clone()),
        Request::DeleteFolder(memory(folder)),
        Request::Put(inside, Box::new(Cursor::new(vec![1]))),
    ] {
        session.link.socket.sent.clear();
        session.client.request(request);
        while step(&mut session).is_ok() {
            assert!(session.client.outcomes().is_empty(), "it must not work");
        }
        assert_eq!(session.link.socket.sent, [] as [Vec<u8>; 0]);
        session = open(close(session));
    }
    assert_eq!(list(&mut session, folder), before);
}

/// Let the phone be found again, as after the cable was pulled out.
fn plug_again(mut phone: Phone) -> Phone {
    phone.machine.unplug_usb();
    phone.machine.run(2 * HZ as usize).unwrap();
    phone.plug();
    phone
}

#[test]
fn a_phone_that_is_pulled_out_or_changes_its_mode_ends_the_connection() {
    let Some(phone) = Phone::new() else { return };
    let place = memory("predefgallery/predefgraphics/large.bin");
    let phone = plug_again(put(phone, &[(place.clone(), vec![5; 200_000])]));
    let mut session = open(phone);

    // stopped by the user, it can be read again
    let id = session.client.request(Request::Get(place.clone(), Box::new(Shared::default())));
    while session.client.progress().is_none_or(|(_, n)| n < 20_000) {
        step(&mut session).unwrap();
    }
    session.client.cancel(id);
    while session.client.progress().is_some() {
        step(&mut session).unwrap();
    }
    assert!(matches!(session.client.outcomes()[..], [(_, Err(Error::Cancelled))]));
    // and while it asks for its mode, as it does all the time here
    assert_eq!(get(&mut session, place.clone()).len(), 200_000);

    // pulled out in the middle
    session.client.request(Request::Get(place, Box::new(Shared::default())));
    while session.client.progress().is_none_or(|(_, n)| n < 20_000) {
        step(&mut session).unwrap();
    }
    session.link.socket.phone.machine.unplug_usb();
    assert_eq!(step(&mut session), Err(UNPLUGGED.into()));

    // It comes back and asks for its mode. The emulated 2700 answers no message any more after this,
    // until it is restarted; whether real ones do is not known.
    let mut session = open(plug_again(session.link.socket.phone));

    // the user chooses the last one, Data storage
    let phone = &mut session.link.socket.phone;
    phone.press("down");
    phone.press("down");
    let came = phone.kernel.lock().unwrap().came;
    phone.press("centre");
    phone.wait_for(came);
    assert_eq!(phone.offer(), Offer::Storage);
    assert!(Function::find(phone.parts().iter().map(|(kind, d)| (*kind, &d[..]))).is_none());
}

/// A phone for which the time stands still while nobody asks it. It answers every list with nothing.
#[derive(Default)]
struct Fake {
    finished: Vec<Finished>,
    reads: Vec<Transfer>,
    output: Vec<Vec<u8>>,
    /// When to pull it out.
    answers: usize,
    silent: bool,
}

impl Link for Fake {
    fn submit(&mut self, transfer: Transfer) {
        if transfer.fetches() {
            return self.reads.push(transfer);
        }
        if let [0x1B, 0, 0x0C, resource, _, _, _, _, transaction, kind, ..] = transfer.data[..] {
            if !self.silent {
                self.output.push(vec![0x1B, 0x0C, 0, resource, 0, 5, 1, 0, transaction, kind + 1, 0x0E]);
            }
        }
        self.finished.push(Finished { length: transfer.data.len(), transfer, status: Status::Done });
    }
}

impl Socket for Fake {
    fn poll(&mut self) -> Result<Vec<Finished>, String> {
        if !self.output.is_empty() && !self.reads.is_empty() {
            self.answers = self.answers.checked_sub(1).ok_or(UNPLUGGED)?;
            let transfer = Transfer { data: self.output.remove(0), ..self.reads.remove(0) };
            self.finished.push(Finished { length: transfer.data.len(), transfer, status: Status::Done });
        } else if self.finished.is_empty() {
            thread::sleep(Duration::from_millis(1));
        }
        Ok(std::mem::take(&mut self.finished))
    }
}

const PHONET: [(u8, &[u8]); 6] = [
    (4, &[3, 0, 0, 2, 0xFE, 0, 0]),
    (0x24, &[6, 3, 4]),
    (4, &[4, 0, 0, 10, 0, 0, 0]),
    (4, &[4, 1, 2, 10, 0, 0, 0]),
    (5, &[0x83, 2, 64, 0, 0]),
    (5, &[0x03, 2, 64, 0, 0]),
];

fn results(phone: &RealPhone, count: usize) -> Vec<Value> {
    let (mut all, until) = (Vec::new(), Instant::now() + Duration::from_secs(60));
    while all.len() < count {
        assert!(Instant::now() < until, "{all:?}");
        all.extend(phone.results());
        thread::sleep(Duration::from_millis(1));
    }
    all
}

#[test]
fn every_request_has_a_result_also_after_the_phone_has_gone() {
    let phone = |fake| RealPhone::with(Session::new(fake, PHONET.into_iter()).unwrap());
    let one = phone(Fake { answers: 2, ..Default::default() });
    let other = phone(Fake { answers: 9, ..Default::default() });
    let ids: Vec<u64> = (0..4).map(|_| one.list(memory(""))).collect();
    let found = results(&one, 4);
    let gone = |id: u64| json!({"request": id, "error": "gone", "reason": "the phone is no longer connected"});
    assert_eq!(found[..2], [json!({"request": ids[0], "entries": []}), json!({"request": ids[1], "entries": []})]);
    assert!(found[2..].iter().all(|r| *r == gone(ids[2]) || *r == gone(ids[3])), "{found:?}");
    assert_eq!(one.end().as_deref(), Some(UNPLUGGED));
    let late = one.contacts();
    assert_eq!(results(&one, 1), [gone(late)]);
    // the other phone does not mind
    let id = other.list(memory(""));
    assert_eq!(results(&other, 1), [json!({"request": id, "entries": []})]);
    assert_eq!(other.end(), None);

    // a busy phone: the user need not wait for it
    let silent = phone(Fake { silent: true, ..Default::default() });
    let (begin, _) = (Instant::now(), silent.list(memory("")));
    drop(silent);
    assert!(begin.elapsed() < PATIENCE + Duration::from_secs(20));
}

#[test]
#[cfg(target_os = "linux")]
fn the_line_for_the_rights_has_the_rule_of_the_packages() {
    assert_eq!(
        line(),
        r#"echo 'SUBSYSTEM=="usb", ATTR{idVendor}=="0421", ENV{ID_USB_INTERFACES}=="*:02fe??:*", TAG+="uaccess"' | sudo tee /etc/udev/rules.d/70-nemu-phone.rules"#
    );
}
