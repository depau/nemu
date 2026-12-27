//! A USB socket of a computer, for one full-speed device.

use std::time::Duration;

use nemu_core::usb::{Answer, UsbDevice};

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
    pub(crate) stage: Stage,
    pub(crate) sent: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) enum Stage {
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
    waiting: Vec<Transfer>,
    device: Vec<u8>,
    configuration: Vec<u8>,
}

impl Default for Port {
    fn default() -> Self {
        Port { state: State::Empty, waiting: Vec::new(), device: Vec::new(), configuration: Vec::new() }
    }
}

impl Port {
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

    pub fn submit(&mut self, transfer: Transfer) {
        self.waiting.push(transfer);
    }

    /// Take back a transfer. False if it is over already.
    pub fn cancel(&mut self, id: u64) -> bool {
        let before = self.waiting.len();
        self.waiting.retain(|t| t.id != id);
        self.waiting.len() < before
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
        waiting.retain_mut(|t| {
            // the device cannot be used before it has said what it is
            if self.state == State::Asking && t.id & OWN == 0 {
                return true;
            }
            let endpoint = if t.endpoint & 0xF == 0 { 0 } else { t.endpoint >> 3 & 0x10 | t.endpoint & 0xF };
            if used & 1 << endpoint != 0 {
                return true;
            }
            used |= 1 << endpoint;
            let Some(status) = t.step(self.packet_size(t.endpoint), device) else {
                return true;
            };
            let transfer = std::mem::take(t);
            let length = if transfer.fetches() { transfer.data.len() } else { transfer.sent };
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

    /// Move one packet. `Some` if this was the last one.
    fn step(&mut self, packet: usize, device: &mut dyn UsbDevice) -> Option<Status> {
        let number = self.endpoint & 0xF;
        let fetches = self.fetches();
        let answer = match self.stage {
            Stage::Request if number == 0 => {
                let answer = device.setup(self.request);
                if answer == Answer::Done {
                    let no_data = if fetches { self.length == 0 } else { self.data.is_empty() };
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
                let before = self.data.len();
                let answer = device.receive(number, &mut self.data);
                if answer == Answer::Done {
                    let last = self.data.len() - before < packet || self.data.len() >= self.length;
                    if self.data.len() > self.length {
                        self.data.truncate(self.length);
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
                let end = (self.sent + packet).min(self.data.len());
                let part = &self.data[self.sent..end];
                let answer = device.send(number, part);
                if answer == Answer::Done {
                    let full = part.len() == packet;
                    self.sent = end;
                    if end == self.data.len() && !(full && self.end_with_empty) {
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
