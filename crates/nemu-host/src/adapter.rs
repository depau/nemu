//! USB Bluetooth adapters: which ones there are, and one of them as the Bluetooth of a phone. What
//! may pass between the two is decided in [`nemu_bluetooth::Adapter`]; this is the way through USB.
//!
//! The adapter belongs to the phone from its start until it is off. On Linux the system loses it
//! for that time and gets it back afterwards. On Android the app opens it, see [`adapter_plugged`].

use std::collections::BTreeMap;
use std::fmt;
use std::future::{Future, IntoFuture};
use std::pin::Pin;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Mutex;
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};

use nemu_bluetooth::{Adapter, Address, Parts};
use nemu_family_rap::RapMachine;
use nusb::descriptors::TransferType;
use nusb::transfer::{Bulk, ControlOut, ControlType, Direction, In, Interrupt, Out, Recipient, TransferError};
use nusb::{Device, Endpoint, ErrorKind, Interface, MaybeFuture};

/// An adapter answers a command within milliseconds.
const ANSWER: Duration = Duration::from_secs(2);
/// While a phone runs, others may keep it busy.
const PATIENCE: Duration = Duration::from_secs(5);
/// Between two looks whether an adapter is back.
const LOOK: Duration = Duration::from_secs(1);
/// Between two tries with one that is there, but does not work.
const AGAIN: Duration = Duration::from_secs(15);
/// A phone waits so long for its adapter when it starts. Later, it starts without.
const START: Duration = Duration::from_secs(1);
/// So long do the links of a paused phone stay. Then the others hear that it is switched off.
const HOLD: Duration = Duration::from_secs(15);
/// USB errors in a row that are no accident any more.
const ERRORS: u32 = 10;
/// Enough for the longest data, in whole packets of USB.
const DATA: usize = 1088;
/// For tests: the address of the only device that phones with an adapter may meet.
const ONLY: &str = "NEMU_ADAPTER_ONLY";

/// Why an adapter cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// It is not plugged in.
    Missing,
    /// Android asks the user for each one.
    Permission,
    /// Linux does not let this user have it, unless root runs this line.
    Rights { line: String },
    /// Another phone or program has it.
    Busy,
    /// It needs a file of its maker at each start, which Nemu does not have.
    Firmware,
    /// It says it is one by CSR, but is a copy that delivers no data.
    Copy,
    Failed(String),
}

impl Problem {
    /// For programs.
    pub fn kind(&self) -> &'static str {
        match self {
            Problem::Missing => "missing",
            Problem::Permission => "permission",
            Problem::Rights { .. } => "rights",
            Problem::Busy => "busy",
            Problem::Firmware => "firmware",
            Problem::Copy => "copy",
            Problem::Failed(_) => "failed",
        }
    }

    /// For frontends.
    pub fn show(&self) -> serde_json::Value {
        let line = if let Problem::Rights { line } = self { Some(line) } else { None };
        serde_json::json!({"kind": self.kind(), "text": self.to_string(), "line": line})
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::Missing => write!(f, "The USB Bluetooth adapter is not plugged in."),
            Problem::Permission => write!(f, "Android has not allowed Nemu to use this adapter yet."),
            Problem::Rights { line } => {
                write!(f, "This user may not use the adapter. Run this line in a terminal, then plug the adapter in again: {line}")
            }
            Problem::Busy => write!(f, "Another phone or program is using this adapter."),
            Problem::Firmware => write!(f, "This adapter does not work with Nemu: it needs a file of its maker at each start."),
            Problem::Copy => write!(f, "This adapter does not work with Nemu: it is a copy of one by CSR and receives no data."),
            Problem::Failed(why) => write!(f, "The adapter does not work: {why}. Unplug it and plug it in again."),
        }
    }
}

/// An adapter that is plugged in.
#[derive(Debug, Clone)]
pub struct FoundAdapter {
    /// The same for the same adapter at the same socket; on Android for each of the same kind.
    pub id: String,
    pub name: String,
    /// This system uses it for its own Bluetooth, which will be without it.
    pub system: bool,
    pub problem: Option<Problem>,
    /// Another one each time it is plugged in.
    number: u32,
}

/// What was found out about adapters while they were in use, by id and number.
static KNOWN: Mutex<BTreeMap<(String, u32), Problem>> = Mutex::new(BTreeMap::new());

/// The numbers of those that a phone of this process has. Android's file would let two of them in.
static USED: Mutex<Vec<u32>> = Mutex::new(Vec::new());

struct Used(u32);

impl Used {
    fn new(number: u32) -> Result<Self, Problem> {
        let mut used = USED.lock().unwrap();
        if used.contains(&number) {
            return Err(Problem::Busy);
        }
        used.push(number);
        Ok(Used(number))
    }
}

impl Drop for Used {
    fn drop(&mut self) {
        USED.lock().unwrap().retain(|n| *n != self.0);
    }
}

/// Makers whose adapters all begin without their program, as USB and as Bluetooth number them.
fn needs_firmware(usb: u16) -> bool {
    matches!(usb, 0x8087 | 0x0BDA | 0x0E8D) // Intel, Realtek, MediaTek
}

fn maker_needs_firmware(bluetooth: u16) -> bool {
    matches!(bluetooth, 2 | 93 | 70 | 29 | 69) // the same, Qualcomm, Atheros
}

/// What a device calls itself, as far as it is text.
pub(crate) fn printable(product: Option<&str>) -> String {
    let product: String = product.unwrap_or_default().chars().filter(|c| !c.is_control()).take(60).collect();
    product.trim().into()
}

fn name(product: Option<&str>, vendor: u16, id: u16) -> String {
    match printable(product) {
        product if product.is_empty() => format!("Bluetooth adapter {vendor:04x}:{id:04x}"),
        product => product,
    }
}

/// The adapters that are plugged in.
pub fn adapters() -> Vec<FoundAdapter> {
    let mut found = system::adapters();
    let (known, used) = (KNOWN.lock().unwrap(), USED.lock().unwrap());
    for adapter in &mut found {
        if used.contains(&adapter.number) {
            adapter.problem = Some(Problem::Busy);
        } else if adapter.problem.is_none() {
            adapter.problem = known.get(&(adapter.id.clone(), adapter.number)).cloned();
        }
    }
    found
}

#[cfg(target_os = "linux")]
mod system {
    use std::num::NonZeroU32;
    use std::path::Path;

    use rustix::fs::{access, Access};
    use rustix::ioctl;
    use rustix::net::{socket_with, AddressFamily, Protocol, SocketFlags, SocketType};

    use super::*;

    /// Linux gives up earlier.
    const SET_UP: Duration = Duration::from_secs(20);

    /// Class, subclass and protocol of an interface that speaks HCI. Broadcom says "of the maker".
    fn speaks_hci(vendor: u16, interface: (u8, u8, u8)) -> bool {
        interface == (0xE0, 1, 1) || vendor == 0x0A5C && interface == (0xFF, 1, 1)
    }

    fn all() -> Vec<(FoundAdapter, nusb::DeviceInfo)> {
        let devices = nusb::list_devices().wait().into_iter().flatten().filter_map(|info| {
            let first = info.interfaces().find(|i| i.interface_number() == 0)?;
            let (vendor, product) = (info.vendor_id(), info.product_id());
            if !speaks_hci(vendor, (first.class(), first.subclass(), first.protocol())) {
                return None;
            }
            let path = info.sysfs_path();
            let socket = path.file_name()?.to_str()?.to_owned();
            let driver = std::fs::read_link(path.join(format!("{socket}:1.0/driver"))).unwrap_or_default();
            let driver = driver.file_name().unwrap_or_default().to_owned();
            let file = format!("/dev/bus/usb/{:03}/{:03}", info.busnum(), info.device_address());
            let problem = if needs_firmware(vendor) {
                Some(Problem::Firmware)
            } else if driver == "usbfs" {
                Some(Problem::Busy)
            } else if access(Path::new(&file), Access::READ_OK | Access::WRITE_OK).is_err() {
                Some(Problem::Rights { line: rule(vendor, product) })
            } else {
                None
            };
            let found = FoundAdapter {
                id: format!("{vendor:04x}:{product:04x}@{socket}"),
                name: name(info.product_string(), vendor, product),
                system: driver == "btusb",
                problem,
                number: u32::from(info.busnum()) << 8 | u32::from(info.device_address()),
            };
            Some((found, info))
        });
        let mut all: Vec<_> = devices.collect();
        all.sort_by(|a, b| a.0.id.cmp(&b.0.id));
        all
    }

    /// Whoever sits at this computer may use such adapters. Its number must be below 73, where the
    /// system gives out these rights.
    pub(super) fn rule(vendor: u16, product: u16) -> String {
        let rule = format!(r#"SUBSYSTEM=="usb", ATTR{{idVendor}}=="{vendor:04x}", ATTR{{idProduct}}=="{product:04x}", TAG+="uaccess""#);
        format!("echo '{rule}' | sudo tee -a /etc/udev/rules.d/70-nemu-bluetooth.rules")
    }

    pub fn adapters() -> Vec<FoundAdapter> {
        all().into_iter().map(|a| a.0).collect()
    }

    /// Is the system setting it up just now? Whoever takes a Broadcom adapter while Linux loads its
    /// patch leaves it dead until it is plugged in again.
    fn is_set_up_now(device: &Path) -> bool {
        const GET_INFO: ioctl::Opcode = ioctl::opcode::read::<i32>(b'H', 211);
        const INIT: u32 = 1 << 1;
        let socket = device.file_name().unwrap_or_default().to_string_lossy();
        let controllers = std::fs::read_dir(device.join(format!("{socket}:1.0/bluetooth")));
        let names = controllers.into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok());
        let Some(number) = names.filter_map(|n| n.strip_prefix("hci")?.parse::<u32>().ok()).next() else { return false };
        let protocol = NonZeroU32::new(1).map(Protocol::from_raw); // HCI
        let Ok(hci) = socket_with(AddressFamily::BLUETOOTH, SocketType::RAW, SocketFlags::CLOEXEC, protocol) else { return false };
        // `struct hci_dev_info` has 92 bytes: number, name and address, then the flags.
        let mut info = [0u32; 23];
        info[0] = number.to_le();
        // SAFETY: the call reads the number and writes no more than that structure.
        let known = unsafe { ioctl::ioctl(&hci, ioctl::Updater::<GET_INFO, _>::new(&mut info)) };
        known.is_ok() && info[4] & INIT != 0
    }

    pub fn open(adapter: &FoundAdapter) -> Result<Device, Problem> {
        let info = all().into_iter().find(|a| a.0.id == adapter.id).ok_or(Problem::Missing)?.1;
        // Twice, because it begins a moment after the adapter is there.
        let (end, mut quiet) = (Instant::now() + SET_UP, 0);
        while quiet < 2 {
            quiet = if is_set_up_now(info.sysfs_path()) { 0 } else { quiet + 1 };
            if Instant::now() > end {
                return Err(Problem::Failed("this computer is still setting it up".into()));
            }
            thread::sleep(Duration::from_millis(100));
        }
        info.open().wait().map_err(|e| failed(&e))
    }
}

#[cfg(target_os = "android")]
mod system {
    use std::os::fd::{BorrowedFd, OwnedFd};

    use super::*;

    struct Plugged {
        /// What Android calls it.
        device: String,
        adapter: FoundAdapter,
        file: Option<OwnedFd>,
    }

    static PLUGGED: Mutex<(u32, Vec<Plugged>)> = Mutex::new((0, Vec::new()));

    /// The app has found an adapter, or may use it now. `file` is that of the open connection, which the app
    /// can close afterwards. Without it, the user has not allowed it yet.
    pub fn adapter_plugged(device: &str, product: Option<&str>, [vendor, id]: [u16; 2], file: Option<BorrowedFd>) -> Result<(), String> {
        let file = file.map(|f| f.try_clone_to_owned()).transpose().map_err(|e| e.to_string())?;
        let problem = match file {
            _ if needs_firmware(vendor) => Some(Problem::Firmware),
            None => Some(Problem::Permission),
            Some(_) => None,
        };
        let mut plugged = PLUGGED.lock().unwrap();
        plugged.0 += 1;
        let adapter = FoundAdapter { id: format!("{vendor:04x}:{id:04x}"), name: name(product, vendor, id), system: false, problem, number: plugged.0 };
        plugged.1.retain(|p| p.device != device);
        plugged.1.push(Plugged { device: device.into(), adapter, file });
        Ok(())
    }

    /// It is pulled out.
    pub fn adapter_unplugged(device: &str) {
        PLUGGED.lock().unwrap().1.retain(|p| p.device != device);
    }

    pub fn adapters() -> Vec<FoundAdapter> {
        PLUGGED.lock().unwrap().1.iter().map(|p| p.adapter.clone()).collect()
    }

    pub fn open(adapter: &FoundAdapter) -> Result<Device, Problem> {
        let plugged = PLUGGED.lock().unwrap();
        let one = plugged.1.iter().find(|p| p.adapter.number == adapter.number).ok_or(Problem::Missing)?;
        let file = one.file.as_ref().ok_or(Problem::Permission)?.try_clone();
        drop(plugged);
        Device::from_fd(file.map_err(|e| Problem::Failed(e.to_string()))?).wait().map_err(|e| failed(&e))
    }
}

// ponytail: Windows needs another driver for the adapter, and macOS does not let go of it.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
mod system {
    use super::*;

    pub fn adapters() -> Vec<FoundAdapter> {
        Vec::new()
    }

    pub fn open(_: &FoundAdapter) -> Result<Device, Problem> {
        Err(Problem::Missing)
    }
}

#[cfg(target_os = "android")]
pub use system::{adapter_plugged, adapter_unplugged};

fn failed(e: &nusb::Error) -> Problem {
    match e.kind() {
        ErrorKind::Busy => Problem::Busy,
        ErrorKind::Disconnected => Problem::Missing,
        _ => Problem::Failed(e.to_string()),
    }
}

fn only() -> Result<Option<Address>, Problem> {
    let Ok(text) = std::env::var(ONLY) else { return Ok(None) };
    let bytes: Option<Vec<u8>> = text.split(':').rev().map(|b| u8::from_str_radix(b, 16).ok()).collect();
    let address = bytes.and_then(|b| Address::try_from(b).ok());
    address.map(Some).ok_or_else(|| Problem::Failed(format!("{ONLY} is no address")))
}

fn command(packet: &[u8]) -> ControlOut<'_> {
    ControlOut { control_type: ControlType::Class, recipient: Recipient::Device, request: 0, value: 0, index: 0, data: packet }
}

type Sending = Pin<Box<dyn Future<Output = Result<(), TransferError>> + Send>>;

/// An open adapter. Dropping it ends its links, resets it and gives it back to the system.
struct Usb {
    interface: Interface,
    events: Endpoint<Interrupt, In>,
    incoming: Endpoint<Bulk, In>,
    outgoing: Endpoint<Bulk, Out>,
    parts: [Parts; 2],
    sending: Option<Sending>,
    /// Since when it has owed an answer.
    asked: Option<Instant>,
    errors: u32,
    links: Vec<u16>,
    /// Its longest data, and the only other device, see [`Adapter::new`].
    largest: u16,
    only: Option<Address>,
    /// The last to go: the next phone gets it only when it is reset.
    _used: Used,
}

impl Usb {
    fn open(found: &FoundAdapter) -> Result<Self, Problem> {
        let (only, used) = (only()?, Used::new(found.number)?);
        let interface = system::open(found)?.detach_and_claim_interface(0).wait().map_err(|e| failed(&e))?;
        let unfit = || Problem::Failed("it has no such endpoints".into());
        let endpoints: Vec<_> = interface.descriptor().ok_or_else(unfit)?.endpoints().map(|e| (e.transfer_type(), e.direction(), e.address())).collect();
        let find = |kind, direction| endpoints.iter().find(|e| (e.0, e.1) == (kind, direction)).map(|e| e.2).ok_or_else(unfit);
        let mut usb = Usb {
            events: interface.endpoint(find(TransferType::Interrupt, Direction::In)?).map_err(|e| failed(&e))?,
            incoming: interface.endpoint(find(TransferType::Bulk, Direction::In)?).map_err(|e| failed(&e))?,
            outgoing: interface.endpoint(find(TransferType::Bulk, Direction::Out)?).map_err(|e| failed(&e))?,
            interface,
            parts: [Parts::events(), Parts::data()],
            sending: None,
            asked: None,
            errors: 0,
            links: Vec::new(),
            largest: 0,
            only,
            _used: used,
        };
        let small = usb.events.max_packet_size();
        let data = DATA.next_multiple_of(usb.incoming.max_packet_size());
        for _ in 0..16 {
            usb.events.submit(usb.events.allocate(small));
        }
        for _ in 0..8 {
            usb.incoming.submit(usb.incoming.allocate(data));
        }
        usb.largest = usb.examine()?;
        Ok(usb)
    }

    /// Reset it, and find out whether it will do. Returns the size of its buffers.
    fn examine(&mut self) -> Result<u16, Problem> {
        self.ask(0x0C03, &[])?;
        let version = self.ask(0x1001, &[])?;
        let &[0, _, rev_lo, rev_hi, _, maker_lo, maker_hi, ..] = &version[..] else {
            return Err(Problem::Failed("it does not tell its version".into()));
        };
        let (revision, maker) = (u16::from_le_bytes([rev_lo, rev_hi]), u16::from_le_bytes([maker_lo, maker_hi]));
        if maker_needs_firmware(maker) {
            return Err(Problem::Firmware);
        }
        let &[0, lo, hi, ..] = &self.ask(0x1005, &[])?[..] else {
            return Err(Problem::Failed("it does not tell its buffers".into()));
        };
        // Phones look for two kinds of searches at once. The copies cannot.
        let codes = self.ask(0x0C3A, &[2, 0x00, 0x8B, 0x9E, 0x33, 0x8B, 0x9E])?;
        if codes.first() != Some(&0) || (maker, revision) == (10, 0x0811) {
            return Err(Problem::Copy);
        }
        self.ask(0x0C03, &[])?;
        Ok(u16::from_le_bytes([lo, hi]))
    }

    /// Send a command and wait for what it returns, or for its status. Not while a phone uses it.
    fn ask(&mut self, opcode: u16, parameters: &[u8]) -> Result<Vec<u8>, Problem> {
        let [lo, hi] = opcode.to_le_bytes();
        let packet = [&[lo, hi, parameters.len() as u8], parameters].concat();
        let sent = self.interface.control_out(command(&packet), ANSWER).wait();
        sent.map_err(|e| Problem::Failed(e.to_string()))?;
        let (end, mut answer) = (Instant::now() + ANSWER, None);
        while answer.is_none() {
            let left = end.saturating_duration_since(Instant::now());
            let Some(done) = self.events.wait_next_complete(left) else {
                return Err(Problem::Failed("it does not answer".into()));
            };
            done.status.map_err(|e| Problem::Failed(e.to_string()))?;
            self.parts[0].add(&done.buffer[..done.actual_len], |event| match *event {
                [0x0E, _, _, l, h, ref rest @ ..] if [l, h] == [lo, hi] => answer = Some(rest.to_vec()),
                [0x0F, _, status, _, l, h] if [l, h] == [lo, hi] => answer = Some(vec![status]),
                _ => {}
            });
            self.events.submit(done.buffer);
        }
        Ok(answer.unwrap_or_default())
    }

    /// Carry what there is, without waiting for more. An error is the end of it.
    fn step(&mut self, adapter: &mut Adapter) -> Result<(), String> {
        let mut context = Context::from_waker(Waker::noop());
        loop {
            if let Some(sending) = &mut self.sending {
                match sending.as_mut().poll(&mut context) {
                    Poll::Pending => break,
                    Poll::Ready(sent) => self.sending = sent.map(|()| None).map_err(|e| e.to_string())?,
                }
            }
            let Some(packet) = adapter.next_command() else { break };
            self.sending = Some(Box::pin(self.interface.control_out(command(&packet), ANSWER).into_future()));
            self.asked = None;
        }
        // The news of a connection should come before its first data.
        receive(&mut self.events, &mut self.errors, adapter, |adapter, part| self.parts[0].add(part, |e| adapter.from_event(e)))?;
        receive(&mut self.incoming, &mut self.errors, adapter, |adapter, part| self.parts[1].add(part, |d| adapter.from_data(d)))?;
        while self.outgoing.pending() > 0 {
            let Some(done) = self.outgoing.wait_next_complete(Duration::ZERO) else { break };
            count(done.status, &mut self.errors)?;
        }
        while self.outgoing.pending() < 4 {
            let Some(data) = adapter.next_data() else { break };
            self.outgoing.submit(data.into());
        }
        self.asked = if adapter.must_answer() && !adapter.is_full() { self.asked.or_else(|| Some(Instant::now())) } else { None };
        if self.asked.is_some_and(|since| since.elapsed() > PATIENCE) {
            return Err("it does not answer".into());
        }
        self.links = adapter.links().collect();
        Ok(())
    }
}

/// One error can be an accident. Data that is lost then, the other device sends again.
fn count(status: Result<(), TransferError>, errors: &mut u32) -> Result<(), String> {
    *errors = if status.is_ok() { 0 } else { *errors + 1 };
    match status {
        Err(e) if e == TransferError::Disconnected || *errors > ERRORS => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// Take back everything that is under way, until `end` at most.
pub(crate) fn settle<T: nusb::transfer::BulkOrInterrupt, D: nusb::transfer::EndpointDirection>(endpoint: &mut Endpoint<T, D>, end: Instant) {
    endpoint.cancel_all();
    while endpoint.pending() > 0 && endpoint.wait_next_complete(end.saturating_duration_since(Instant::now())).is_some() {}
}

fn receive<T: nusb::transfer::BulkOrInterrupt>(
    from: &mut Endpoint<T, In>, errors: &mut u32, adapter: &mut Adapter, mut each: impl FnMut(&mut Adapter, &[u8]),
) -> Result<(), String> {
    // At most what was there: a flood must not hold up the phone.
    for _ in 0..from.pending() {
        if adapter.is_full() {
            break;
        }
        let Some(done) = from.wait_next_complete(Duration::ZERO) else { break };
        if done.status.is_ok() {
            each(adapter, &done.buffer[..done.actual_len]);
        }
        count(done.status, errors)?;
        from.submit(done.buffer);
    }
    Ok(())
}

impl Drop for Usb {
    fn drop(&mut self) {
        self.sending = None;
        // The others hear that the phone is switched off, instead of waiting for it.
        let ends = std::mem::take(&mut self.links).into_iter().try_for_each(|handle| {
            let [lo, hi] = handle.to_le_bytes();
            self.ask(0x0406, &[lo, hi, 0x15]).map(drop)
        });
        if ends.is_ok() {
            let _ = self.ask(0x0C03, &[]);
        }
        // The system gets it back when nothing is under way any more.
        let end = Instant::now() + Duration::from_millis(500);
        settle(&mut self.events, end);
        settle(&mut self.incoming, end);
        settle(&mut self.outgoing, end);
    }
}

/// What the user sees of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterState {
    /// How many devices the phone is connected with.
    pub links: usize,
    /// Why the phone has no Bluetooth.
    pub problem: Option<Problem>,
}

/// The Bluetooth of a phone that is on, through an adapter.
pub(crate) struct Radio {
    id: String,
    usb: Option<Usb>,
    /// It is being opened, which can take seconds if the system was just setting it up.
    opening: Option<Receiver<Result<Usb, Problem>>>,
    problem: Option<Problem>,
    /// When to look for it again, if it cannot be used now.
    look: Instant,
    /// Since when the phone stands still, and whether its links have ended because of that.
    still: Option<(Instant, bool)>,
}

impl Radio {
    /// Before the machine runs. `before` is the one of the phone that this one was until a restart: the
    /// system would need the adapter for seconds if it got it back in between.
    pub fn new(id: String, before: Option<Radio>, machine: &RapMachine) -> Self {
        let mut none = Adapter::default();
        none.fail();
        machine.set_bluetooth_adapter(Some(none));
        let before = before.filter(|b| b.id == id);
        let new = || Radio { id, usb: None, opening: None, problem: None, look: Instant::now(), still: None };
        let mut radio = before.unwrap_or_else(new);
        radio.still = None;
        match radio.usb.take() {
            Some(usb) => radio.begin(usb, machine),
            None => {
                radio.open();
                radio.opened(START, machine);
            }
        }
        radio
    }

    fn open(&mut self) {
        let found = adapters().into_iter().find(|a| a.id == self.id);
        let (result, opening) = mpsc::channel();
        match found {
            None => self.problem = Some(Problem::Missing),
            Some(FoundAdapter { problem: Some(problem), .. }) => self.problem = Some(problem),
            Some(found) => {
                self.opening = Some(opening);
                thread::spawn(move || {
                    let opened = Usb::open(&found);
                    if let Err(problem @ (Problem::Copy | Problem::Firmware)) = &opened {
                        KNOWN.lock().unwrap().insert((found.id, found.number), problem.clone());
                    }
                    let _ = result.send(opened); // or it goes back to the system
                });
            }
        }
        self.look = Instant::now() + LOOK;
    }

    /// Use the adapter if it is open by now.
    fn opened(&mut self, wait: Duration, machine: &RapMachine) {
        let Some(opened) = self.opening.as_ref().map(|o| o.recv_timeout(wait)) else { return };
        match opened {
            Err(RecvTimeoutError::Timeout) => return,
            Ok(Ok(usb)) => self.begin(usb, machine),
            Ok(Err(problem)) => {
                // The system has it again, and may need some seconds for it.
                if matches!(problem, Problem::Failed(_)) {
                    self.look = Instant::now() + AGAIN;
                }
                self.problem = Some(problem);
            }
            Err(RecvTimeoutError::Disconnected) => self.problem = Some(Problem::Failed("a fault in Nemu itself".into())),
        }
        self.opening = None;
    }

    fn begin(&mut self, usb: Usb, machine: &RapMachine) {
        let mut adapter = Adapter::new(usb.largest, usb.only);
        machine.with_adapter(|before| adapter.replace(before));
        machine.set_bluetooth_adapter(Some(adapter));
        (self.usb, self.problem) = (Some(usb), None);
    }

    /// Exchange packets with the adapter. Call it after every slice, and while the phone stands still
    /// as long as [`Radio::is_busy`].
    pub fn step(&mut self, machine: &RapMachine, paused: bool) {
        let Some(usb) = &mut self.usb else {
            if self.opening.is_some() {
                self.opened(Duration::ZERO, machine);
            } else if !paused && self.look <= Instant::now() {
                self.open();
            }
            return;
        };
        let since = self.still.get_or_insert((Instant::now(), false));
        let hang_up = paused && !since.1 && since.0.elapsed() > HOLD;
        since.1 |= hang_up;
        if !paused {
            self.still = None;
        }
        let done = machine.with_adapter(|adapter| {
            adapter.rest(paused);
            if hang_up {
                adapter.hang_up();
            }
            usb.step(adapter).inspect_err(|_| adapter.fail())
        });
        if let Some(Err(why)) = done {
            crate::complain::complain(format_args!("Bluetooth adapter {}: {why}", self.id));
            self.usb = None;
            let there = adapters().iter().any(|a| a.id == self.id);
            self.problem = Some(if there { Problem::Failed(why) } else { Problem::Missing });
            self.look = Instant::now() + if there { AGAIN } else { LOOK };
        }
    }

    /// Does the adapter need attention while the phone stands still?
    pub fn is_busy(&self) -> bool {
        self.usb.is_some() && self.still.is_none_or(|(since, _)| since.elapsed() < HOLD + PATIENCE)
    }

    pub fn state(&self) -> AdapterState {
        AdapterState { links: self.usb.as_ref().map_or(0, |usb| usb.links.len()), problem: self.problem.clone() }
    }
}

impl Drop for Radio {
    fn drop(&mut self) {
        // The process may end after this, and the system must have the adapter back before.
        if let Some(opening) = self.opening.take() {
            let _ = opening.recv_timeout(PATIENCE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "linux")]
    fn the_line_for_the_rights_is_a_rule_that_comes_early_enough() {
        let line = system::rule(0x0A5C, 0x21E8);
        assert_eq!(line, r#"echo 'SUBSYSTEM=="usb", ATTR{idVendor}=="0a5c", ATTR{idProduct}=="21e8", TAG+="uaccess"' | sudo tee -a /etc/udev/rules.d/70-nemu-bluetooth.rules"#);
    }

    #[test]
    fn a_product_name_is_only_text() {
        assert_eq!(name(Some("CSR8510\u{7}\n A10 "), 1, 2), "CSR8510 A10");
        assert_eq!(name(Some(" \n"), 0x0A12, 1), "Bluetooth adapter 0a12:0001");
        assert_eq!(name(Some(&"x".repeat(500)), 0, 0).len(), 60);
    }

    #[test]
    fn one_error_is_an_accident_and_many_are_the_end() {
        let mut errors = 0;
        for _ in 0..ERRORS {
            assert!(count(Err(TransferError::Fault), &mut errors).is_ok());
        }
        assert!(count(Err(TransferError::Fault), &mut errors).is_err());
        assert!(count(Ok(()), &mut errors).is_ok() && errors == 0);
        assert!(count(Err(TransferError::Disconnected), &mut errors).is_err());
    }
}
