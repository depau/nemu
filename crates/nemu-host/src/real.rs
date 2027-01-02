//! Real Nokia phones at a USB socket of this computer: which ones there are, and the files and
//! contacts of one in PC Suite mode.
//!
//! **A real phone has no undo, so this only reads**, and two things see to it: [`RealPhone`] has
//! no function that changes something, and [`Reading`] lets no message through that
//! [`only_reads`] does not know.
//!
//! Only the phone's Phonet function is taken, two of its 15 interfaces. On Linux its driver has
//! them back afterwards. The phone is never reset or configured.
//!
//! On Android the app opens the phone, see [`real_phone_plugged`]. On Windows there are none: they would need another
//! driver, and then Nokia's own programs could not use the phone any more.

use std::collections::VecDeque;
use std::fmt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use nemu_usb::files::{self, only_reads, Client, Error, Place, Request};
use nemu_usb::phonet::Function;
use nemu_usb::{Finished, Link, Offer, Status, Transfer};
use nusb::transfer::{Bulk, Completion, EndpointDirection, In, Out, TransferError};
use nusb::{Device, Endpoint, ErrorKind, Interface, MaybeFuture};
use serde_json::{json, Value};

#[cfg(not(windows))]
use crate::adapter::printable;
use crate::adapter::settle;
use crate::contacts;
use crate::files::{answer, Job, Jobs, Part};
use crate::storage::reason;

/// What the user does may wait so long for an idle phone.
const WAIT: Duration = Duration::from_millis(20);
/// The phone may take so long to close its file when nobody wants it any more.
const PATIENCE: Duration = Duration::from_secs(2);
/// Why a phone cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// It is not plugged in any more, or has changed its mode.
    Missing,
    /// It is in another mode than PC Suite, which only the user can choose, on the phone.
    Mode,
    /// Linux does not let this user have it, unless root runs this line.
    Rights { line: String },
    /// Android asks the user each time it is plugged in.
    Permission,
    /// Another program has it.
    Busy,
    Failed(String),
}

impl Problem {
    /// For frontends.
    pub fn show(&self) -> Value {
        let kind = match self {
            Problem::Missing => "missing",
            Problem::Mode => "mode",
            Problem::Rights { .. } => "rights",
            Problem::Permission => "permission",
            Problem::Busy => "busy",
            Problem::Failed(_) => "failed",
        };
        let line = if let Problem::Rights { line } = self { Some(line) } else { None };
        json!({"kind": kind, "text": self.to_string(), "line": line})
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::Missing => write!(f, "The phone is not connected."),
            Problem::Mode => write!(f, "Choose PC Suite on the phone."),
            Problem::Rights { line } => {
                write!(f, "This user may not use the phone. Run this line in a terminal, then plug the phone in again: {line}")
            }
            Problem::Busy => write!(f, "Another program is using this phone."),
            Problem::Permission => write!(f, "Android has not allowed Nemu to use this phone yet."),
            Problem::Failed(why) => write!(f, "The phone does not work: {why}. Unplug it and plug it in again."),
        }
    }
}

fn failed(e: &nusb::Error) -> Problem {
    match e.kind() {
        ErrorKind::Busy => Problem::Busy,
        ErrorKind::Disconnected | ErrorKind::NotFound => Problem::Missing,
        #[cfg(target_os = "linux")]
        ErrorKind::PermissionDenied => Problem::Rights { line: system::line() },
        _ => Problem::Failed(e.to_string()),
    }
}

/// A phone that is plugged in.
#[derive(Clone)]
pub struct FoundPhone {
    /// The same while it stays plugged in, and another one in another mode. **Not its serial number**, which may be
    /// the IMEI.
    pub id: String,
    pub name: String,
    pub offer: Offer,
    /// Why [`RealPhone::open`] would fail, as far as that is known without touching the phone.
    pub problem: Option<Problem>,
    device: system::Found,
}

impl FoundPhone {
    /// `None` for what is not a phone, such as cables and modems. `refusal` tells why Nemu may not use it.
    #[cfg(not(windows))]
    fn new(
        id: String, name: Option<&str>, classes: impl Iterator<Item = [u8; 3]>, device: system::Found,
        refusal: impl FnOnce(&system::Found) -> Option<Problem>,
    ) -> Option<Self> {
        let offer = Offer::of(classes);
        let problem = match offer {
            Offer::Files => refusal(&device),
            Offer::Storage | Offer::Media => Some(Problem::Mode),
            Offer::Unknown | Offer::Nothing => return None,
        };
        let name = Some(printable(name)).filter(|name| !name.is_empty()).unwrap_or_else(|| "Nokia phone".into());
        Some(FoundPhone { id, name, offer, problem, device })
    }

    /// For frontends.
    pub fn show(&self) -> Value {
        json!({"id": self.id, "name": self.name, "problem": self.problem.as_ref().map(Problem::show)})
    }
}

/// The phones that are plugged in. This asks the system only, not the phones.
pub fn real_phones() -> Vec<FoundPhone> {
    let mut found = system::phones();
    found.sort_by(|a, b| a.id.cmp(&b.id));
    found
}

#[cfg(not(any(windows, target_os = "android")))]
mod system {
    use super::*;

    pub type Found = nusb::DeviceInfo;

    const NOKIA: u16 = 0x0421;
    /// The same file is in the packages that can have it. The line of the rule is the last one.
    #[cfg(target_os = "linux")]
    const RULE: &str = include_str!("../../../packaging/linux/70-nemu-phone.rules");

    #[cfg(target_os = "linux")]
    pub fn line() -> String {
        let rule = RULE.lines().last().unwrap_or_default();
        format!("echo '{rule}' | sudo tee /etc/udev/rules.d/70-nemu-phone.rules")
    }

    #[cfg(target_os = "linux")]
    fn refusal(info: &Found) -> Option<Problem> {
        use rustix::fs::{access, Access};
        let file = format!("/dev/bus/usb/{:03}/{:03}", info.busnum(), info.device_address());
        access(&file, Access::READ_OK | Access::WRITE_OK).is_err().then(|| Problem::Rights { line: line() })
    }

    #[cfg(not(target_os = "linux"))]
    fn refusal(_: &Found) -> Option<Problem> {
        None
    }

    pub fn phones() -> Vec<FoundPhone> {
        let phones = nusb::list_devices().wait().into_iter().flatten().filter(|info| info.vendor_id() == NOKIA);
        let found = phones.filter_map(|info| {
            let id = format!("{:04x}@{}-{}", info.product_id(), info.bus_id(), info.device_address());
            let classes: Vec<_> = info.interfaces().map(|i| [i.class(), i.subclass(), i.protocol()]).collect();
            let name = info.product_string().map(str::to_owned);
            FoundPhone::new(id, name.as_deref(), classes.into_iter(), info, refusal)
        });
        found.collect()
    }

    pub fn open(info: &Found) -> Result<Device, Problem> {
        info.open().wait().map_err(|e| failed(&e))
    }
}

#[cfg(target_os = "android")]
mod system {
    use std::os::fd::{BorrowedFd, OwnedFd};

    use super::*;

    /// The open connection, if the user has allowed it.
    pub type Found = Option<Arc<OwnedFd>>;

    static PLUGGED: Mutex<Vec<FoundPhone>> = Mutex::new(Vec::new());

    /// The app has found something by Nokia, or may use it now. `device` is what Android calls it, `classes` has three
    /// bytes for each interface. `file` is that of the open connection, which the app can close afterwards. Without it,
    /// the user has not allowed it yet.
    pub fn real_phone_plugged(device: &str, name: Option<&str>, classes: &[u8], file: Option<BorrowedFd>) -> Result<(), String> {
        let file = file.map(|f| f.try_clone_to_owned()).transpose().map_err(|e| e.to_string())?.map(Arc::new);
        let classes = classes.chunks_exact(3).map(|c| [c[0], c[1], c[2]]);
        let refusal = |file: &Found| file.is_none().then_some(Problem::Permission);
        real_phone_unplugged(device);
        PLUGGED.lock().unwrap().extend(FoundPhone::new(device.into(), name, classes, file, refusal));
        Ok(())
    }

    /// It is pulled out, or has changed its mode.
    pub fn real_phone_unplugged(device: &str) {
        PLUGGED.lock().unwrap().retain(|p| p.id != device);
    }

    pub fn phones() -> Vec<FoundPhone> {
        PLUGGED.lock().unwrap().clone()
    }

    pub fn open(file: &Found) -> Result<Device, Problem> {
        let file = file.as_ref().ok_or(Problem::Permission)?.try_clone();
        Device::from_fd(file.map_err(|e| Problem::Failed(e.to_string()))?).wait().map_err(|e| failed(&e))
    }
}

#[cfg(windows)]
mod system {
    use super::*;

    pub type Found = std::convert::Infallible;

    pub fn phones() -> Vec<FoundPhone> {
        Vec::new()
    }

    pub fn open(found: &Found) -> Result<Device, Problem> {
        match *found {}
    }
}

#[cfg(target_os = "android")]
pub use system::{real_phone_plugged, real_phone_unplugged};

/// What [`Client`] talks through.
trait Socket: Link {
    /// What is over. Waits a little if nothing is. An error is the end of it.
    fn poll(&mut self) -> Result<Vec<Finished>, String>;
}

/// Lets only through what leaves the phone as it is. The rest comes back as if the phone had
/// refused it, and that ends the connection.
struct Reading<S> {
    socket: S,
    refused: Vec<Finished>,
}

impl<S: Socket> Link for Reading<S> {
    fn submit(&mut self, transfer: Transfer) {
        let harmless = match transfer.endpoint {
            // SET_INTERFACE
            0 => transfer.request[..2] == [1, 11] && transfer.data.is_empty(),
            _ => transfer.fetches() || only_reads(&transfer.data),
        };
        if harmless {
            self.socket.submit(transfer);
        } else {
            self.refused.push(Finished { transfer, status: Status::Stalled, length: 0 });
        }
    }
}

/// A conversation with a phone.
struct Session<S> {
    client: Client,
    link: Reading<S>,
}

impl<S: Socket> Session<S> {
    /// `None` if the phone has no Phonet function.
    fn new<'a>(socket: S, parts: impl Iterator<Item = (u8, &'a [u8])>) -> Option<Self> {
        let mut link = Reading { socket, refused: Vec::new() };
        Some(Session { client: Client::open(files::Phone::Real, parts, &mut link)?, link })
    }

    fn step(&mut self, now: Duration) -> Result<(), String> {
        let mut finished = self.link.socket.poll()?;
        finished.append(&mut self.link.refused);
        self.client.poll(now, finished, &mut self.link).map_err(|_| "it does not answer as Nokia's phones do".into())
    }
}

enum Order {
    Request(Job),
    Cancel(u64),
}

#[derive(Default)]
struct Shared {
    results: Vec<Value>,
    progress: Option<(u64, u64)>,
    /// Why there is no connection any more.
    end: Option<String>,
}

/// A real phone in PC Suite mode, open for reading. Dropping it gives it back to the system.
pub struct RealPhone {
    /// Gone only while this is dropped.
    orders: Option<Sender<Order>>,
    thread: Option<JoinHandle<()>>,
    shared: Arc<Mutex<Shared>>,
    requests: AtomicU64,
}

impl RealPhone {
    pub fn open(found: &FoundPhone) -> Result<Self, Problem> {
        if let Some(problem) = &found.problem {
            return Err(problem.clone());
        }
        let device = system::open(&found.device)?;
        let configuration = device.active_configuration().map_err(|e| Problem::Failed(e.to_string()))?;
        let parts = || configuration.descriptors().filter_map(|d| Some((d.descriptor_type(), d.as_bytes().get(2..)?)));
        let function = Function::find(parts()).ok_or(Problem::Mode)?;
        let session = Session::new(Usb::open(&device, function)?, parts()).ok_or(Problem::Mode)?;
        Ok(Self::with(session))
    }

    fn with<S: Socket + Send + 'static>(session: Session<S>) -> Self {
        let (orders, queue) = mpsc::channel();
        let shared = Arc::<Mutex<Shared>>::default();
        let theirs = Arc::clone(&shared);
        let thread = thread::spawn(move || serve(session, &queue, &theirs));
        RealPhone { orders: Some(orders), thread: Some(thread), shared, requests: AtomicU64::new(0) }
    }

    fn next(&self) -> u64 {
        self.requests.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn order(&self, order: Order) {
        if let Some(orders) = &self.orders {
            let _ = orders.send(order); // the thread listens as long as this is there
        }
    }

    fn send(&self, id: u64, request: Request, part: Option<Part>) -> u64 {
        self.order(Order::Request(Job { id, request, part, private: None }));
        id
    }

    /// The files in a folder. [`RealPhone::results`] has them later, under this number.
    pub fn list(&self, place: Place) -> u64 {
        self.send(self.next(), Request::List(place), None)
    }

    /// The contacts in the phone's memory, in the same way.
    pub fn contacts(&self) -> u64 {
        self.send(self.next(), Request::Contacts(contacts::Request::List), None)
    }

    /// Copy a file from the phone, or its picture of itself if there is no `place`. A file that is
    /// already in `to` is replaced when the copy is complete.
    pub fn copy_from(&self, place: Option<Place>, to: &Path) -> Result<u64, String> {
        let id = self.next();
        let (part, file) = Part::new(to, id).map_err(|e| reason(&e))?;
        let file = Box::new(file);
        let request = match place {
            Some(place) => Request::Get(place, file),
            None => Request::Picture(file),
        };
        Ok(self.send(id, request, Some(part)))
    }

    /// Stop a request. It still has a result.
    pub fn cancel(&self, request: u64) {
        self.order(Order::Cancel(request));
    }

    /// The results since the last call, as [`crate::Phone::results`] gives them.
    pub fn results(&self) -> Vec<Value> {
        std::mem::take(&mut self.shared.lock().unwrap().results)
    }

    /// The request that is running, and how many bytes it has copied or contacts it has read.
    pub fn progress(&self) -> Option<(u64, u64)> {
        self.shared.lock().unwrap().progress
    }

    /// Why there is no connection any more. It does not come back by itself: open the phone again.
    pub fn end(&self) -> Option<String> {
        self.shared.lock().unwrap().end.clone()
    }
}

impl Drop for RealPhone {
    fn drop(&mut self) {
        self.orders = None;
        // The process may end after this, and the system must have the phone back before.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The thread of a phone, until its [`RealPhone`] is dropped.
fn serve<S: Socket>(mut session: Session<S>, orders: &Receiver<Order>, shared: &Mutex<Shared>) {
    let begin = Instant::now();
    let mut jobs = Jobs::default();
    let end = loop {
        match orders.try_recv() {
            Ok(Order::Request(Job { id, request, part, private })) => {
                jobs.add(session.client.request(request), id, part, private);
                continue;
            }
            Ok(Order::Cancel(id)) => {
                if let Some(theirs) = jobs.theirs(id) {
                    session.client.cancel(theirs);
                }
                continue;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                // The phone should close the file that it is reading.
                jobs.all().for_each(|theirs| session.client.cancel(theirs));
                let end = Instant::now() + PATIENCE;
                while session.client.progress().is_some() && Instant::now() < end && session.step(begin.elapsed()).is_ok() {}
                return;
            }
        }
        let step = session.step(begin.elapsed());
        let results = jobs.finish(session.client.outcomes());
        let mut shared = shared.lock().unwrap();
        shared.results.extend(results);
        shared.progress = session.client.progress().and_then(|(theirs, n)| Some((jobs.id(theirs)?, n)));
        if let Err(why) = step {
            break why;
        }
    };
    // The interfaces go back at once, not when the user has closed the page.
    drop(session);
    let mut gone = jobs.give_up();
    {
        let mut shared = shared.lock().unwrap();
        shared.results.append(&mut gone);
        (shared.progress, shared.end) = (None, Some(end));
    }
    for order in orders {
        if let Order::Request(Job { id, request, part, private }) = order {
            drop(request);
            shared.lock().unwrap().results.extend(answer(id, part, private, Err(Error::Gone)));
        }
    }
}

/// One direction of the Phonet function.
struct Pipe<D: EndpointDirection> {
    endpoint: Endpoint<Bulk, D>,
    /// What [`Endpoint`] has, in the same order. `None` is the empty packet after a transfer.
    waiting: VecDeque<Option<Transfer>>,
}

impl<D: EndpointDirection> Pipe<D> {
    fn take(&mut self, wait: Duration) -> Option<(Option<Transfer>, Completion)> {
        if self.endpoint.pending() == 0 {
            return None;
        }
        let done = self.endpoint.wait_next_complete(wait)?;
        Some((self.waiting.pop_front()?, done))
    }
}

/// The Phonet function of a phone through the system's USB.
struct Usb {
    function: Function,
    pipes: Option<(Pipe<In>, Pipe<Out>)>,
    done: Vec<Finished>,
    /// Goes back to the system before `_control`, whose driver takes both.
    data: Interface,
    _control: Interface,
}

impl Usb {
    fn open(device: &Device, function: Function) -> Result<Self, Problem> {
        // Linux's driver sits on the first one and lets go of both.
        let control = device.detach_and_claim_interface(function.control).wait().map_err(|e| failed(&e))?;
        let data = device.claim_interface(function.data).wait().map_err(|e| failed(&e))?;
        Ok(Usb { function, pipes: None, done: Vec::new(), data, _control: control })
    }

    /// The endpoints are there only in the alternate setting.
    fn choose(&mut self, alternate: u8) -> Result<(), nusb::Error> {
        self.data.set_alt_setting(alternate).wait()?;
        let from = Pipe { endpoint: self.data.endpoint(self.function.from_phone)?, waiting: VecDeque::new() };
        let to = Pipe { endpoint: self.data.endpoint(self.function.to_phone)?, waiting: VecDeque::new() };
        self.pipes = Some((from, to));
        Ok(())
    }
}

impl Link for Usb {
    fn submit(&mut self, transfer: Transfer) {
        let status = match &mut self.pipes {
            None if transfer.endpoint == 0 => self.choose(transfer.request[2]).map_or(Status::Stalled, |()| Status::Done),
            Some((from, _)) if transfer.endpoint == self.function.from_phone => {
                from.endpoint.submit(from.endpoint.allocate(transfer.length));
                return from.waiting.push_back(Some(transfer));
            }
            Some((_, to)) if transfer.endpoint == self.function.to_phone => {
                let full = transfer.data.len() % to.endpoint.max_packet_size() == 0;
                let empty = transfer.end_with_empty && full;
                to.endpoint.submit(transfer.data.clone().into());
                to.waiting.push_back(Some(transfer));
                if empty {
                    to.endpoint.submit(Vec::<u8>::new().into());
                    to.waiting.push_back(None);
                }
                return;
            }
            _ => Status::Stalled,
        };
        self.done.push(Finished { transfer, status, length: 0 });
    }
}

/// An error that is not the phone's answer is the end.
fn status(status: Result<(), TransferError>) -> Result<Status, String> {
    match status {
        Ok(()) => Ok(Status::Done),
        Err(TransferError::Stall) => Ok(Status::Stalled),
        Err(e) => Err(e.to_string()),
    }
}

impl Socket for Usb {
    fn poll(&mut self) -> Result<Vec<Finished>, String> {
        let mut done = std::mem::take(&mut self.done);
        let Some((from, to)) = &mut self.pipes else { return Ok(done) };
        while let Some((transfer, sent)) = to.take(Duration::ZERO) {
            let status = status(sent.status)?;
            done.extend(transfer.map(|transfer| Finished { transfer, status, length: sent.actual_len }));
        }
        while let Some((transfer, got)) = from.take(if done.is_empty() { WAIT } else { Duration::ZERO }) {
            let status = status(got.status)?;
            let data = got.buffer[..got.actual_len].to_vec();
            done.extend(transfer.map(|transfer| Finished { transfer: Transfer { data, ..transfer }, status, length: got.actual_len }));
        }
        Ok(done)
    }
}

impl Drop for Usb {
    fn drop(&mut self) {
        if let Some((from, to)) = &mut self.pipes {
            let end = Instant::now() + Duration::from_millis(500);
            settle(&mut from.endpoint, end);
            settle(&mut to.endpoint, end);
        }
    }
}

#[cfg(test)]
#[path = "real_tests.rs"]
mod tests;
