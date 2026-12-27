//! A USB socket of a computer, for one full-speed device.

use std::time::Duration;

use nemu_core::usb::{Answer, UsbDevice};

use crate::log::{Log, Logged};

/// USB 2.0, 7.1.7.3: a device must be in this long before its first reset.
const SETTLE: Duration = Duration::from_millis(100);
/// How long a reset lasts, and how long the device then has to recover.
const RESET: Duration = Duration::from_millis(20);
/// Requests that the port makes for itself have this in their id.
const OWN: u64 = 1 << 63;
/// More than any configuration of a phone. Longer ones end here.
const MAX_CONFIGURATION: u16 = 4096;

/// Something to send or fetch.
#[derive(Debug, Clone, Default)]
pub struct Transfer {
    /// Chosen by the caller, below 2^63, and different for all that are waiting.
    pub id: u64,
    /// The endpoint, with 0x80 if data comes from the device. For endpoint 0 the request says
    /// which way.
    pub endpoint: u8,
    /// For endpoint 0.
    pub request: [u8; 8],
    /// What to send.
    pub data: Vec<u8>,
    /// How much to fetch at most.
    pub length: usize,
    /// End data that fills its last packet with an empty one.
    pub end_with_empty: bool,
}

/// A transfer that is waiting or under way.
struct Running {
    transfer: Transfer,
    stage: Stage,
    sent: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Stage {
    #[default]
    Request,
    Data,
    Status,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Done,
    Stalled,
    /// The device sent more than was asked for.
    Overflow,
}

/// A transfer that is over.
#[derive(Debug)]
pub struct Finished {
    pub transfer: Transfer,
    pub status: Status,
    /// How much was sent, or is in `transfer.data`.
    pub length: usize,
}

/// Where a client puts its transfers: [`Port`], or the USB system of the computer with a real
/// phone on it. The owner of the link gives the client what is [`Finished`].
pub trait Link {
    fn submit(&mut self, transfer: Transfer);
    /// Take back a transfer. False if it is over already.
    fn cancel(&mut self, id: u64) -> bool;
}

impl Link for Port {
    fn submit(&mut self, transfer: Transfer) {
        if let Some(log) = &mut self.log {
            log.submit(&transfer);
        }
        self.waiting.push(Running { transfer, stage: Stage::Request, sent: 0 });
    }

    fn cancel(&mut self, id: u64) -> bool {
        let found = self.waiting.iter().position(|r| r.transfer.id == id).map(|i| self.waiting.remove(i));
        if let Some(log) = &mut self.log {
            log.cancel(id, found.as_ref().map(|r| r.sent.max(r.transfer.data.len())));
        }
        found.is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Empty,
    /// A device is there; reset it then.
    Settling(Duration),
    /// It is being reset until then.
    Reset(Duration),
    /// It gets an address and is asked what it is.
    Asking,
    Ready,
}

pub struct Port {
    state: State,
    waiting: Vec<Running>,
    device: Vec<u8>,
    configuration: Vec<u8>,
    log: Option<Log>,
}

impl Default for Port {
    fn default() -> Self {
        Port { state: State::Empty, waiting: Vec::new(), device: Vec::new(), configuration: Vec::new(), log: None }
    }
}

impl Port {
    /// Write everything that crosses the cable to `to` from now on, as text.
    pub fn record(&mut self, to: Box<dyn std::io::Write + Send>) {
        self.log = Some(Log::new(to));
    }

    /// Is there a device that can be used?
    pub fn ready(&self) -> bool {
        self.state == State::Ready
    }

    /// Has the device gone? A reset does not count.
    pub fn gone(&self) -> bool {
        matches!(self.state, State::Empty)
    }

    /// The device's descriptor, 18 bytes, and that of its first configuration with all that
    /// belongs to it. Only while [`Port::ready`].
    pub fn descriptors(&self) -> (&[u8], &[u8]) {
        (&self.device, &self.configuration)
    }

    /// The descriptors in the configuration: (type, content), without the two bytes of the head.
    pub fn parts(&self) -> impl Iterator<Item = (u8, &[u8])> {
        let mut rest = &self.configuration[..];
        std::iter::from_fn(move || {
            let len = usize::from(*rest.first()?);
            if len < 2 || len > rest.len() {
                return None;
            }
            let (part, next) = rest.split_at(len);
            rest = next;
            Some((part[1], &part[2..]))
        })
    }

    /// Start over with the device: it forgets its configuration. What is waiting is dropped.
    pub fn reset(&mut self) {
        self.waiting.clear();
        if self.state != State::Empty {
            self.state = State::Settling(Duration::ZERO);
        }
    }

    /// How many transfers wait.
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    fn ask(&mut self, step: u64, request: [u8; 8]) {
        let length = u16::from_le_bytes([request[6], request[7]]).into();
        self.submit(Transfer { id: OWN | step, request, length, ..Default::default() });
    }

    /// One of the port's own requests is over. False: the device cannot be used like this.
    fn learn(&mut self, finished: &Finished) -> bool {
        let data = &finished.transfer.data;
        match (finished.transfer.id & !OWN, finished.status) {
            (0, Status::Done) => self.ask(1, [0x80, 6, 0, 1, 0, 0, 18, 0]),
            (1, Status::Done) if data.len() == 18 => {
                self.device = data.clone();
                self.ask(2, [0x80, 6, 0, 2, 0, 0, 9, 0]);
            }
            (2, Status::Done) if data.len() == 9 => {
                let [low, high] = u16::from_le_bytes([data[2], data[3]]).min(MAX_CONFIGURATION).to_le_bytes();
                self.ask(3, [0x80, 6, 0, 2, 0, 0, low, high]);
            }
            (3, Status::Done) => {
                self.configuration = data.clone();
                self.state = State::Ready;
            }
            _ => return false,
        }
        true
    }

    fn packet_size(&self, endpoint: u8) -> usize {
        let descriptor = self.parts().find(|(kind, d)| *kind == 5 && d.len() >= 4 && d[0] == endpoint);
        let size = descriptor.map_or(64, |(_, d)| usize::from(u16::from_le_bytes([d[2], d[3]]) & 0x7FF));
        size.max(1)
    }

    /// Move at most one packet for each endpoint. Returns the transfers that are over.
    pub fn poll(&mut self, now: Duration, device: &mut dyn UsbDevice) -> Vec<Finished> {
        let Some(mut log) = self.log.take() else {
            return self.step(now, device);
        };
        log.tick(now, device, || self.waiting.iter().map(|r| format!("{:x}:{:02x} ", r.transfer.id, r.transfer.endpoint)).collect());
        let was_there = !self.gone();
        // what the port asks for itself is seen as packets
        let finished = self.step(now, &mut Logged { device, log: &mut log });
        finished.iter().for_each(|f| log.finish(f));
        if was_there && self.gone() {
            log.gone();
        }
        self.log = Some(log);
        finished
    }

    fn step(&mut self, now: Duration, device: &mut dyn UsbDevice) -> Vec<Finished> {
        if !device.connected() {
            *self = Port::default();
            return Vec::new();
        }
        match self.state {
            State::Empty => self.state = State::Settling(now + SETTLE),
            State::Settling(until) if now >= until => {
                device.reset();
                self.state = State::Reset(now + RESET);
            }
            State::Reset(until) if now >= until => {
                self.state = State::Asking;
                self.ask(0, [0, 5, 1, 0, 0, 0, 0, 0]); // SET_ADDRESS
            }
            _ => {}
        }
        if !matches!(self.state, State::Asking | State::Ready) {
            return Vec::new();
        }
        let mut finished = Vec::new();
        let mut used = 0u32;
        let mut waiting = std::mem::take(&mut self.waiting);
        waiting.retain_mut(|r| {
            let t = &r.transfer;
            // the device cannot be used before it has said what it is
            if self.state == State::Asking && t.id & OWN == 0 {
                return true;
            }
            let endpoint = if t.endpoint & 0xF == 0 { 0 } else { t.endpoint >> 3 & 0x10 | t.endpoint & 0xF };
            if used & 1 << endpoint != 0 {
                return true;
            }
            used |= 1 << endpoint;
            let packet = self.packet_size(t.endpoint);
            let Some(status) = r.step(packet, device) else {
                return true;
            };
            let transfer = std::mem::take(&mut r.transfer);
            let length = if transfer.fetches() { transfer.data.len() } else { r.sent };
            finished.push(Finished { transfer, status, length });
            false
        });
        self.waiting = waiting;
        if self.state == State::Asking {
            for f in finished.drain(..) {
                if !self.learn(&f) {
                    self.state = State::Settling(now + SETTLE);
                }
            }
        }
        finished
    }
}

impl Transfer {
    /// Does data come from the device?
    pub fn fetches(&self) -> bool {
        let direction = if self.endpoint & 0xF == 0 { self.request[0] } else { self.endpoint };
        direction & 0x80 != 0
    }
}

impl Running {
    /// Move one packet. `Some` if this was the last one.
    fn step(&mut self, packet: usize, device: &mut dyn UsbDevice) -> Option<Status> {
        let t = &mut self.transfer;
        let number = t.endpoint & 0xF;
        let fetches = t.fetches();
        let answer = match self.stage {
            Stage::Request if number == 0 => {
                let answer = device.setup(t.request);
                if answer == Answer::Done {
                    let no_data = if fetches { t.length == 0 } else { t.data.is_empty() };
                    self.stage = if no_data { Stage::Status } else { Stage::Data };
                }
                answer
            }
            Stage::Status => {
                // the other way than the data
                let answer = if fetches { device.send(0, &[]) } else { device.receive(0, &mut Vec::new()) };
                if answer == Answer::Done {
                    return Some(Status::Done);
                }
                answer
            }
            _ if fetches => {
                let before = t.data.len();
                let answer = device.receive(number, &mut t.data);
                if answer == Answer::Done {
                    let last = t.data.len() - before < packet || t.data.len() >= t.length;
                    if t.data.len() > t.length {
                        t.data.truncate(t.length);
                        return Some(Status::Overflow);
                    }
                    if last && number != 0 {
                        return Some(Status::Done);
                    }
                    self.stage = if last { Stage::Status } else { Stage::Data };
                }
                answer
            }
            _ => {
                let end = (self.sent + packet).min(t.data.len());
                let part = &t.data[self.sent..end];
                let answer = device.send(number, part);
                if answer == Answer::Done {
                    let full = part.len() == packet;
                    self.sent = end;
                    if end == t.data.len() && !(full && t.end_with_empty) {
                        if number != 0 {
                            return Some(Status::Done);
                        }
                        self.stage = Stage::Status;
                    }
                }
                answer
            }
        };
        (answer == Answer::Stalled).then_some(Status::Stalled)
    }
}
