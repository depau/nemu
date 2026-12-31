//! A Bluetooth controller without a radio. It speaks standard HCI with the phone's firmware,
//! which brings everything above that. What a chip has besides, such as its transport and its
//! maker's commands, belongs to the model of that chip.
//!
//! Other phones are reached through [`Air`]: whoever owns two controllers carries the messages
//! between them, in one program or over a network. Being in range means that messages get
//! through; whether a phone can be found or called is decided by its firmware.
//!
//! [`Adapter`] is for a real controller in its place.
//!
//! No sockets, no threads and no clock: every call gets the guest's time in microseconds, so
//! the same calls give the same packets.
//!
//! Layouts and numbers are from the Bluetooth Core Specification, volume "Host Controller
//! Interface". The commands are those that the Nokia 2700 classic uses
//! (docs/research/2026-12-27-rm561-bluetooth.md, 4.1).

mod adapter;
pub mod peer;

pub use adapter::{Adapter, Parts};

#[cfg(feature = "snapshot-schema")]
pub fn snapshot_schema(tracer: &mut serde_reflection::Tracer) {
    tracer.trace_simple_type::<State>().unwrap();
    tracer.trace_simple_type::<Air>().unwrap();
    tracer.trace_simple_type::<Snapshot>().unwrap();
}

use std::collections::{BTreeMap, VecDeque};

/// A device address, last byte first, as HCI writes it.
pub type Address = [u8; 6];
/// Microseconds of the guest's time.
pub type Time = u64;

/// From a command to its answer. The Nokia 2700 classic does not expect it at once.
const ANSWER: Time = 1000;
/// Unit of the lengths that HCI gives in "slots".
const SLOT: Time = 625;
/// Unit of the length of a search.
const INQUIRY_UNIT: Time = 1_280_000;
/// ACL packets the controller has room for, and their size. More packets are of no use: they
/// do not wait for a radio.
const ACL_PACKETS: u16 = 10;
const ACL_SIZE: u16 = 1021;

// status codes
const UNKNOWN_COMMAND: u8 = 0x01;
const NO_CONNECTION: u8 = 0x02;
const PAGE_TIMEOUT: u8 = 0x04;
const AUTHENTICATION_FAILED: u8 = 0x05;
const KEY_MISSING: u8 = 0x06;
const LINK_LOST: u8 = 0x08;
const TOO_MANY_LINKS: u8 = 0x09;
/// How a phone that is hidden refuses one that it is not paired with.
const UNACCEPTABLE_ADDRESS: u8 = 0x0F;
const NO_RESPONSE: u8 = 0x22;
const LINK_EXISTS: u8 = 0x0B;
const DISALLOWED: u8 = 0x0C;
const ACCEPT_TIMEOUT: u8 = 0x10;
const PEER_POWER_OFF: u8 = 0x15;
const ENDED_HERE: u8 = 0x16;
const COLLISION: u8 = 0x23;

// events
const INQUIRY_COMPLETE: u8 = 0x01;
const INQUIRY_RESULT: u8 = 0x02;
const CONNECTION_COMPLETE: u8 = 0x03;
const CONNECTION_REQUEST: u8 = 0x04;
const DISCONNECTION_COMPLETE: u8 = 0x05;
const AUTHENTICATION_COMPLETE: u8 = 0x06;
const NAME_COMPLETE: u8 = 0x07;
const ENCRYPTION_CHANGE: u8 = 0x08;
const REMOTE_FEATURES: u8 = 0x0B;
const REMOTE_VERSION: u8 = 0x0C;
const COMMAND_COMPLETE: u8 = 0x0E;
const COMMAND_STATUS: u8 = 0x0F;
const COMPLETED_PACKETS: u8 = 0x13;
const PIN_REQUEST: u8 = 0x16;
const LINK_KEY_REQUEST: u8 = 0x17;
const LINK_KEY: u8 = 0x18;
const PACKET_TYPE_CHANGED: u8 = 0x1D;
const INQUIRY_RESULT_WITH_RSSI: u8 = 0x22;

/// Links that one controller can have, as in a piconet.
const LINKS: usize = 7;
/// Packets that may wait for the phone. A controller like this one never sends more data than
/// the phone has room for, and a phone takes its events at once, so more come from one that
/// means harm.
const WAITING: usize = 200;
/// So long may each step take while the phones prove who they are. A user may have to type a
/// PIN.
const PROVE: Time = 60_000_000;
/// An ACL packet that begins a message. The other value for that is only used by the phone.
const BEGINS: u8 = 0b10;

/// What others in range know about a phone. Its controller has it ready at all times, so that
/// a search or a question for the name needs no time on the way.
///
/// The default has no address: there is no phone.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct State {
    pub address: Address,
    pub class: [u8; 3],
    /// UTF-8. Empty if the phone cannot be called: a real one would not tell it then.
    pub name: Vec<u8>,
    pub connectable: bool,
    /// Under which access codes it can be found; none if it cannot.
    pub access_codes: Vec<[u8; 3]>,
}

/// What goes from one controller to another. The order must be kept, and nothing lost while
/// both are in range.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Air {
    /// "I want a connection." With `secure`, its controller first wants to know who is there.
    Page { secure: bool },
    /// To a page: 0 for yes, or the reason for no. With `secure`, the called side wants to know
    /// who calls.
    Answer { status: u8, secure: bool },
    /// The connection ends, for this reason.
    Hangup { reason: u8 },
    /// An ACL packet; `flags` are the four bits above the handle.
    Data { flags: u8, bytes: Vec<u8> },
    /// The phone has taken this many packets.
    Delivered { count: u16 },
    /// "My user has typed this. Ask yours." PIN and key go as they are: what carries the
    /// messages must keep them secret, and the phones trust each other's controllers.
    Pin(Vec<u8>),
    /// Both have typed the same: the key that they share from now on.
    Paired(LinkKey),
    /// "I know you from before. Do you have this key?"
    Proof(LinkKey),
    /// The end of a pairing that failed, or the answer to a proof, 0 for yes.
    Authenticated { status: u8 },
    /// The phones think that their link is encrypted from now on, or no longer.
    Encrypted(bool),
}

pub type LinkKey = [u8; 16];

/// How far a link is with proving who is at its ends.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Proving {
    /// This phone began, and its firmware looks for a key or asks for the PIN.
    OwnKey,
    OwnPin,
    /// The other phone has to answer.
    Sent,
    /// The other phone began; the firmware here must have the same.
    Proof(LinkKey),
    Pin(Vec<u8>),
}

/// A fixed-size name, written out and read back as bytes: serde's own array limits stop at 32.
mod name_bytes {
    pub(super) fn serialize<S: serde::Serializer>(name: &[u8; 248], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bytes(name)
    }

    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[u8; 248], D::Error> {
        struct Name;
        impl<'de> serde::de::Visitor<'de> for Name {
            type Value = [u8; 248];
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("the name, 248 bytes")
            }
            fn visit_bytes<E: serde::de::Error>(self, bytes: &[u8]) -> Result<Self::Value, E> {
                bytes.try_into().map_err(|_| E::invalid_length(bytes.len(), &"248 bytes"))
            }
        }
        d.deserialize_bytes(Name)
    }
}

/// What the firmware has set. The defaults are those of the specification after a reset.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct Settings {
    #[serde(with = "name_bytes")]
    name: [u8; 248],
    class: [u8; 3],
    /// Bit 0: can be found. Bit 1: can be called.
    scan_enable: u8,
    /// The access codes under which it can be found.
    access_codes: Vec<[u8; 3]>,
    page_timeout: Time,
    accept_timeout: Time,
    /// Every new connection must be secure.
    secure: bool,
    /// Search results come with the signal strength.
    rssi: bool,
    /// How many ACL packets the phone can still take, if it wants to be asked.
    room: Option<u16>,
    /// The same when it has taken all of them.
    host_packets: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            name: [0; 248],
            class: [0; 3],
            scan_enable: 0,
            access_codes: vec![[0x33, 0x8B, 0x9E]],
            page_timeout: 0x2000 * SLOT,
            accept_timeout: 0x1F40 * SLOT,
            secure: false,
            rssi: false,
            room: None,
            host_packets: u16::MAX,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Stage {
    /// This phone calls, until then.
    Calling(Time),
    /// The other one calls; the firmware has until then to decide. With its `secure`.
    Called(Time, bool),
    /// Both want it, and it opens when they have proved who they are. The firmware only hears
    /// the requests for key and PIN until then.
    Securing,
    /// The firmware knows it since then.
    Open(Time),
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct Link {
    peer: Address,
    handle: u16,
    stage: Stage,
    proving: Option<Proving>,
    /// Whoever's turn it is has until then for the next step of proving who the phones are.
    patience: Time,
    /// The phone that was called has gone, so nobody can answer.
    lost: bool,
    /// Packets that the phone has got and not confirmed, for [`Settings::room`].
    held: u16,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct Inquiry {
    begin: Time,
    end: Time,
    access_code: [u8; 3],
    /// How many devices are wanted, 0 = all.
    limit: u8,
    found: Vec<Address>,
}

/// See the module's description. A new one is a chip that has just got power.
#[derive(Debug, Default)]
pub struct Controller {
    address: Address,
    settings: Settings,
    /// Packets for the phone: when each is due, and a number that keeps their order.
    queue: BTreeMap<(Time, u64), Vec<u8>>,
    queued: u64,
    inquiry: Option<Inquiry>,
    links: Vec<Link>,
    /// The phones in range.
    peers: BTreeMap<Address, State>,
    air: VecDeque<(Address, Air)>,
}

/// The local controller, without an air link or a directory of outside devices.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Snapshot {
    address: Address,
    settings: Settings,
    queue: BTreeMap<(Time, u64), Vec<u8>>,
    queued: u64,
    inquiry: Option<Inquiry>,
    links: Vec<Link>,
}

impl Controller {
    pub fn snapshot(&self) -> Snapshot {
        let Self { address, settings, queue, queued, inquiry, links, peers: _, air: _ } = self;
        Snapshot { address: *address, settings: settings.clone(), queue: queue.clone(),
            queued: *queued, inquiry: inquiry.clone(), links: links.clone() }
    }

    /// Restore the controller's local settings and transport, then tell the firmware
    /// that every old link ended. Current peers also receive their ordinary hangup.
    pub fn restore(&mut self, snapshot: &Snapshot, now: Time) {
        let air = self.links.iter().map(|l| (l.peer, Air::Hangup { reason: LINK_LOST })).collect();
        let Snapshot { address, settings, queue, queued, inquiry, links } = snapshot;
        *self = Self { address: *address, settings: settings.clone(), queue: queue.clone(),
            queued: *queued, inquiry: inquiry.clone(), links: links.clone(),
            peers: BTreeMap::new(), air };
        self.queue.retain(|_, packet| packet.first() != Some(&2));
        let at = self.queue.last_key_value().map_or(now, |(key, _)| now.max(key.0));
        if self.inquiry.take().is_some() {
            self.event(at, INQUIRY_COMPLETE, &[0]);
        }
        let peers: Vec<_> = self.links.iter().map(|l| l.peer).collect();
        for peer in peers {
            self.hung_up(at, peer, LINK_LOST);
        }
    }

    /// The chip's own address, from now on.
    pub fn set_address(&mut self, address: Address) {
        self.address = address;
    }

    /// The chip lost its power or was reset: everything but the address is gone.
    pub fn power_off(&mut self) {
        let mut air = std::mem::take(&mut self.air);
        air.extend(self.links.iter().map(|l| (l.peer, Air::Hangup { reason: PEER_POWER_OFF })));
        let peers = std::mem::take(&mut self.peers);
        *self = Controller { address: self.address, peers, air, ..Default::default() };
    }

    /// A packet from the phone: a command (type 1, opcode, length, parameters) or ACL data (type
    /// 2, handle and flags, length, data). Bytes behind that are ignored, and so are others.
    pub fn from_phone(&mut self, now: Time, packet: &[u8]) {
        match *packet {
            [1, lo, hi, len, ref parameters @ ..] => {
                let parameters = &parameters[..parameters.len().min(len.into())];
                self.command(now, u16::from_le_bytes([lo, hi]), parameters);
            }
            [2, handle, high, lo, hi, ref data @ ..] => {
                let Some(link) = self.open_link(&[handle, high]) else { return };
                let flags = match high >> 4 {
                    f if f & 3 == 0 => f | BEGINS,
                    f => f,
                };
                let bytes = data[..data.len().min(u16::from_le_bytes([lo, hi]).into())].to_vec();
                self.air.push_back((link.peer, Air::Data { flags, bytes }));
            }
            _ => {}
        }
    }

    fn open_link(&self, handle: &[u8]) -> Option<&Link> {
        let handle = u16::from_le_bytes([handle[0], handle[1] & 0x0F]);
        self.links.iter().find(|l| l.handle == handle && matches!(l.stage, Stage::Open(_)))
    }

    /// What the others may know now. Send it to them when it changes.
    pub fn state(&self) -> State {
        let s = &self.settings;
        let connectable = s.scan_enable & 2 != 0;
        let name = s.name.split(|&b| b == 0).next().unwrap_or_default();
        State {
            address: self.address,
            class: s.class,
            name: if connectable { name.to_vec() } else { Vec::new() },
            connectable,
            access_codes: if s.scan_enable & 1 != 0 { s.access_codes.clone() } else { Vec::new() },
        }
    }

    /// Is Bluetooth switched on? A phone that is switched off can no longer be called; the 2700
    /// says so with 0x0C1A.
    pub fn is_on(&self) -> bool {
        self.settings.scan_enable != 0 || self.inquiry.is_some() || !self.links.is_empty()
    }

    /// Does the phone talk to another one, or try to? Then it must not run faster than real
    /// time: its timeouts would pass before an answer can arrive.
    pub fn needs_real_time(&self) -> bool {
        !self.links.is_empty()
    }

    /// The phones that this one talks to, or tries to.
    pub fn links(&self) -> impl Iterator<Item = Address> + '_ {
        self.links.iter().map(|l| l.peer)
    }

    /// End the link to `peer`, for both phones like one that broke.
    pub fn drop_link(&mut self, now: Time, peer: Address) {
        if self.links.iter().any(|l| l.peer == peer) {
            self.air.push_back((peer, Air::Hangup { reason: LINK_LOST }));
            self.hung_up(now, peer, LINK_LOST);
        }
    }

    /// Another phone came into range or changed.
    pub fn in_range(&mut self, peer: State) {
        self.peers.insert(peer.address, peer);
    }

    /// Another phone is no longer in range.
    pub fn out_of_range(&mut self, now: Time, peer: Address) {
        self.peers.remove(&peer);
        self.links.iter_mut().filter(|l| l.peer == peer).for_each(|l| l.lost = true);
        self.air.retain(|(to, _)| *to != peer);
        // one that is being called does not answer, as if it had never been there
        if self.links.iter().any(|l| l.peer == peer && !matches!(l.stage, Stage::Calling(_))) {
            self.hung_up(now, peer, LINK_LOST);
        }
    }

    /// The next message for another phone.
    pub fn to_air(&mut self) -> Option<(Address, Air)> {
        self.air.pop_front()
    }

    /// The messages for this one, before [`Controller::to_air`] gives them to somebody else.
    pub fn to_peer(&mut self, peer: Address) -> Vec<Air> {
        let (its, others) = self.air.drain(..).partition(|(to, _)| *to == peer);
        self.air = others;
        let its: VecDeque<_> = its;
        its.into_iter().map(|(_, message)| message).collect()
    }

    /// A message from another phone.
    pub fn from_air(&mut self, now: Time, peer: Address, message: Air) {
        let too_long = matches!(&message, Air::Data { bytes, .. } if bytes.len() > ACL_SIZE.into());
        if self.queue.len() > WAITING || too_long {
            self.drop_link(now, peer);
            return;
        }
        let link = self.links.iter().position(|l| l.peer == peer);
        let stage = link.map(|i| self.links[i].stage);
        match (message, stage) {
            (Air::Page { secure }, stage) => {
                // Both call: the lower address wins, and the other one has to take the call.
                if matches!(stage, Some(Stage::Calling(_))) && self.address < peer {
                    return;
                }
                // To an old connection: the other side has forgotten it.
                match stage {
                    Some(Stage::Calling(_)) => self.connected(now, link.unwrap(), PAGE_TIMEOUT),
                    Some(_) => self.hung_up(now, peer, LINK_LOST),
                    None => {}
                }
                if self.settings.scan_enable & 2 == 0 {
                    return; // it gets no answer, like from a real phone
                }
                let until = now + self.settings.accept_timeout;
                if self.add_link(peer, Stage::Called(until, secure)) {
                    let class = self.peers.get(&peer).map_or([0; 3], |p| p.class);
                    self.event(now, CONNECTION_REQUEST, &[&peer[..], &class, &[1]].concat());
                } else {
                    self.air.push_back((peer, Air::Answer { status: TOO_MANY_LINKS, secure: false }));
                }
            }
            (Air::Answer { .. }, Some(Stage::Calling(_))) if self.links[link.unwrap()].lost => {}
            (Air::Answer { status, secure }, Some(Stage::Calling(_))) => {
                self.agreed(now, link.unwrap(), status, self.settings.secure, secure);
            }
            // too late: this phone has given up
            (Air::Answer { status: 0, .. }, None) => {
                self.air.push_back((peer, Air::Hangup { reason: LINK_LOST }));
            }
            (Air::Hangup { reason }, Some(_)) => self.hung_up(now, peer, reason),
            (Air::Data { flags, bytes }, Some(Stage::Open(since))) => {
                let [lo, hi] = self.links[link.unwrap()].handle.to_le_bytes();
                let [len_lo, len_hi] = (bytes.len() as u16).to_le_bytes();
                let packet = [&[2, lo, hi | flags << 4, len_lo, len_hi][..], &bytes].concat();
                self.enqueue(now.max(since), packet);
            }
            (Air::Delivered { count }, Some(Stage::Open(_))) => {
                let [a, b] = self.links[link.unwrap()].handle.to_le_bytes();
                let [c, d] = count.to_le_bytes();
                self.event(now, COMPLETED_PACKETS, &[1, a, b, c, d]);
            }
            (message, Some(Stage::Open(_) | Stage::Securing)) => self.prove(now, link.unwrap(), message),
            _ => {}
        }
    }

    /// A message about who the phones are, for an open link.
    fn prove(&mut self, now: Time, link: usize, message: Air) {
        let Link { peer, handle, ref proving, .. } = self.links[link];
        let [lo, hi] = handle.to_le_bytes();
        let (own, event) = match (message, proving) {
            (Air::Pin(pin), None) => (Some(Proving::Pin(pin)), PIN_REQUEST),
            (Air::Proof(key), None) => (Some(Proving::Proof(key)), LINK_KEY_REQUEST),
            // both began
            (Air::Pin(_) | Air::Proof(_), Some(_)) => {
                return self.air.push_back((peer, Air::Authenticated { status: COLLISION }));
            }
            (Air::Paired(key), Some(Proving::Sent)) => {
                self.event(now, LINK_KEY, &[&peer[..], &key, &[0]].concat());
                return self.settled(now, link, 0, true);
            }
            (Air::Authenticated { status }, Some(Proving::Sent)) => return self.settled(now, link, status, true),
            (Air::Encrypted(on), _) if matches!(self.links[link].stage, Stage::Open(_)) => return self.event(now, ENCRYPTION_CHANGE, &[0, lo, hi, on.into()]),
            _ => return,
        };
        self.links[link].proving = own;
        self.links[link].patience = now + PROVE;
        self.event(now, event, &peer);
    }

    /// The firmware has answered a request for a key or a PIN. `None`: it has none.
    fn proved(&mut self, now: Time, peer: Address, key: Option<LinkKey>, pin: Option<&[u8]>) {
        let Some(i) = self.links.iter().position(|l| l.peer == peer) else { return };
        self.links[i].patience = now + PROVE;
        // for the other phone, and what this one is told: a status, and whether it asked
        let (answer, settled) = match (self.links[i].proving.take(), key, pin) {
            (Some(Proving::OwnKey), Some(key), _) => {
                self.links[i].proving = Some(Proving::Sent);
                (Air::Proof(key), None)
            }
            (Some(Proving::OwnKey), None, _) => {
                self.links[i].proving = Some(Proving::OwnPin);
                return self.event(now, PIN_REQUEST, &peer);
            }
            (Some(Proving::OwnPin), _, Some(pin)) => {
                self.links[i].proving = Some(Proving::Sent);
                (Air::Pin(pin.to_vec()), None)
            }
            // The other phone has heard nothing yet, except that this one would ask.
            (Some(Proving::OwnPin), _, None) => {
                if self.links[i].stage == Stage::Securing {
                    self.air.push_back((peer, Air::Hangup { reason: KEY_MISSING }));
                }
                return self.settled(now, i, KEY_MISSING, true);
            }
            (Some(Proving::Pin(theirs)), _, Some(ours)) if theirs == ours => {
                // It only has to differ from others; no secret depends on it.
                let mut key = [0u8; 16];
                let source = [&self.address[..], &peer, ours, &now.to_le_bytes()].concat();
                source.iter().enumerate().for_each(|(i, b)| key[i % 16] = key[i % 16].wrapping_mul(31).wrapping_add(*b));
                self.event(now, LINK_KEY, &[&peer[..], &key, &[0]].concat());
                (Air::Paired(key), Some(0))
            }
            (Some(Proving::Proof(theirs)), Some(ours), _) if theirs == ours => {
                (Air::Authenticated { status: 0 }, Some(0))
            }
            (Some(Proving::Pin(_)), _, Some(_)) | (Some(Proving::Proof(_)), Some(_), _) => {
                (Air::Authenticated { status: AUTHENTICATION_FAILED }, Some(AUTHENTICATION_FAILED))
            }
            (Some(Proving::Pin(_) | Proving::Proof(_)), ..) => {
                (Air::Authenticated { status: KEY_MISSING }, Some(KEY_MISSING))
            }
            // nobody has asked
            (other, ..) => {
                self.links[i].proving = other;
                return;
            }
        };
        self.air.push_back((peer, answer));
        if let Some(status) = settled {
            self.settled(now, i, status, false);
        }
    }

    /// Room for a link to `peer`? Then begin one.
    fn add_link(&mut self, peer: Address, stage: Stage) -> bool {
        let handle = (1..=LINKS as u16).find(|h| self.links.iter().all(|l| l.handle != *h));
        self.links.extend(handle.map(|handle| Link { peer, handle, stage, proving: None, patience: 0, lost: false, held: 0 }));
        handle.is_some()
    }

    /// A call was answered, by whichever side. If one side wants it, the phones first prove who
    /// they are; if this one does, or both, the caller begins.
    fn agreed(&mut self, at: Time, link: usize, status: u8, begin: bool, other: bool) {
        if status != 0 || !(begin || other) {
            return self.connected(at, link, status);
        }
        let l = &mut self.links[link];
        l.stage = Stage::Securing;
        l.patience = at + PROVE;
        if begin {
            l.proving = Some(Proving::OwnKey);
            let peer = l.peer;
            self.event(at, LINK_KEY_REQUEST, &peer);
        }
    }

    /// The phones have proved who they are, or not. Who asked for that hears of it; a link that
    /// waited for it opens or fails on both sides.
    fn settled(&mut self, at: Time, link: usize, status: u8, asked: bool) {
        self.links[link].proving = None;
        if self.links[link].stage == Stage::Securing {
            self.connected(at, link, status);
        } else if asked {
            let [lo, hi] = self.links[link].handle.to_le_bytes();
            self.event(at, AUTHENTICATION_COMPLETE, &[status, lo, hi]);
        }
    }

    /// A call was answered and is secure, or failed.
    fn connected(&mut self, at: Time, link: usize, status: u8) {
        let l = &mut self.links[link];
        l.stage = Stage::Open(at);
        let [lo, hi] = l.handle.to_le_bytes();
        let peer = l.peer;
        if status != 0 {
            self.links.remove(link);
        }
        self.event(at, CONNECTION_COMPLETE, &[&[status, lo, hi][..], &peer, &[1, 0]].concat());
    }

    /// The link to `peer` is over, and the firmware must hear of it.
    fn hung_up(&mut self, at: Time, peer: Address, reason: u8) {
        let Some(i) = self.links.iter().position(|l| l.peer == peer) else { return };
        if !matches!(self.links[i].stage, Stage::Open(_)) {
            return self.connected(at, i, reason);
        }
        let Link { handle, held, .. } = self.links.remove(i);
        let [lo, hi] = handle.to_le_bytes();
        // The phone does not confirm the packets of a link that has ended: its room is free again.
        self.settings.room = self.settings.room.map(|r| r.saturating_add(held).min(self.settings.host_packets));
        // what the phone has not taken from this link no longer has a place to go
        self.queue.retain(|_, p| !(p[0] == 2 && [p[1], p[2] & 0x0F] == [lo, hi]));
        self.event(at, DISCONNECTION_COMPLETE, &[0, lo, hi, reason]);
    }

    /// The next packet for the phone, if one is due.
    pub fn to_phone(&mut self, now: Time) -> Option<Vec<u8>> {
        self.search(now);
        self.give_up(now);
        let first = self.queue.first_entry()?;
        if first.key().0 > now {
            return None;
        }
        if let [2, lo, hi, ..] = first.get()[..] {
            if let Some(room) = &mut self.settings.room {
                *room = room.checked_sub(1)?;
            }
            let packet = first.remove();
            let link = self.links.iter_mut().find(|l| l.handle == u16::from_le_bytes([lo, hi & 0x0F])).expect("its data ends with a link");
            link.held = link.held.saturating_add(1);
            let peer = link.peer;
            self.air.push_back((peer, Air::Delivered { count: 1 }));
            return Some(packet);
        }
        Some(first.remove())
    }

    /// Report what a search finds, and its end.
    fn search(&mut self, now: Time) {
        let Some(inquiry) = &mut self.inquiry else { return };
        let mut results = Vec::new();
        for (address, peer) in &self.peers {
            let there = peer.access_codes.contains(&inquiry.access_code);
            if there && !inquiry.found.contains(address) && inquiry.begin + answer_delay(&self.address, address) <= now {
                inquiry.found.push(*address);
                results.push((*address, peer.class));
            }
        }
        let full = inquiry.limit != 0 && inquiry.found.len() >= inquiry.limit.into();
        let end = if full { Some(now) } else { Some(inquiry.end).filter(|&end| end <= now) };
        for (address, class) in results {
            // the page scan mode, one or two reserved bytes, and the clock's offset are 0
            if self.settings.rssi {
                let near = -50i8 as u8;
                self.event(now, INQUIRY_RESULT_WITH_RSSI, &[&[1], &address[..], &[1, 0], &class, &[0, 0, near]].concat());
            } else {
                self.event(now, INQUIRY_RESULT, &[&[1], &address[..], &[1, 0, 0], &class, &[0, 0]].concat());
            }
        }
        if let Some(end) = end {
            self.inquiry = None;
            self.event(end, INQUIRY_COMPLETE, &[0]);
        }
    }

    /// End what took too long: calls, and waiting for the other phone to prove who it is.
    fn give_up(&mut self, now: Time) {
        let late = |l: &Link| match l.stage {
            Stage::Calling(until) if until <= now => Some((until, PAGE_TIMEOUT)),
            Stage::Called(until, _) if until <= now => Some((until, ACCEPT_TIMEOUT)),
            _ => None,
        };
        while let Some((i, (at, status))) = self.links.iter().enumerate().find_map(|(i, l)| Some((i, late(l)?))) {
            if status == ACCEPT_TIMEOUT {
                self.air.push_back((self.links[i].peer, Air::Answer { status, secure: false }));
            }
            self.connected(at, i, status);
        }
        let proves = |l: &Link| l.stage == Stage::Securing || l.proving.is_some();
        while let Some(i) = self.links.iter().position(|l| proves(l) && l.patience <= now) {
            let Link { peer, stage, ref proving, .. } = self.links[i];
            let asked = !matches!(proving, Some(Proving::Proof(_) | Proving::Pin(_)));
            if stage == Stage::Securing {
                self.air.push_back((peer, Air::Hangup { reason: NO_RESPONSE }));
            } else if !asked {
                self.air.push_back((peer, Air::Authenticated { status: NO_RESPONSE }));
            }
            self.settled(now, i, NO_RESPONSE, asked);
        }
    }

    fn enqueue(&mut self, at: Time, packet: Vec<u8>) {
        self.queued += 1;
        self.queue.insert((at, self.queued), packet);
    }

    fn event(&mut self, at: Time, code: u8, parameters: &[u8]) {
        self.enqueue(at, [&[4, code, parameters.len() as u8], parameters].concat());
    }

    fn command(&mut self, now: Time, opcode: u16, parameters: &[u8]) {
        let at = now + ANSWER;
        let [lo, hi] = opcode.to_le_bytes();
        // a command that takes longer is only confirmed
        let started = |c: &mut Self, status| c.event(at, COMMAND_STATUS, &[status, 1, lo, hi]);
        let settings = &mut self.settings;
        let answer: Vec<u8> = match (opcode, parameters) {
            // inquiry: access code, length, number of answers wanted
            (0x0401, &[a, b, c, length, limit]) => {
                let status = if self.inquiry.is_some() { DISALLOWED } else { 0 };
                started(self, status);
                if status == 0 {
                    let end = at + Time::from(length) * INQUIRY_UNIT;
                    self.inquiry = Some(Inquiry { begin: at, end, access_code: [a, b, c], limit, found: Vec::new() });
                }
                return;
            }
            (0x0402, _) => vec![if self.inquiry.take().is_some() { 0 } else { DISALLOWED }],
            // create connection
            (0x0405, &[a, b, c, d, e, f, ..]) => {
                let peer = [a, b, c, d, e, f];
                let until = at + settings.page_timeout;
                let status = if self.links.iter().any(|l| l.peer == peer) {
                    LINK_EXISTS
                } else if self.links.iter().any(|l| matches!(l.stage, Stage::Calling(_))) {
                    DISALLOWED
                } else if !self.add_link(peer, Stage::Calling(until)) {
                    TOO_MANY_LINKS
                } else {
                    self.air.push_back((peer, Air::Page { secure: self.settings.secure }));
                    0
                };
                return started(self, status);
            }
            // disconnect: handle, reason
            (0x0406, &[lo, hi, reason]) => {
                let Some(peer) = self.open_link(&[lo, hi]).map(|l| l.peer) else {
                    return started(self, NO_CONNECTION);
                };
                started(self, 0);
                self.air.push_back((peer, Air::Hangup { reason }));
                return self.hung_up(at, peer, ENDED_HERE);
            }
            // Accept a call, or reject it for a reason.
            // ponytail: the role is not switched when the phone asks for it here.
            (0x0409 | 0x040A, &[a, b, c, d, e, f, reason]) => {
                let peer = [a, b, c, d, e, f];
                let called = |(i, l): (usize, &Link)| match l.stage {
                    Stage::Called(_, secure) if l.peer == peer => Some((i, secure)),
                    _ => None,
                };
                let Some((i, caller)) = self.links.iter().enumerate().find_map(called) else {
                    return started(self, NO_CONNECTION);
                };
                let own = settings.secure;
                let status = if opcode == 0x0409 { 0 } else { reason };
                started(self, 0);
                self.air.push_back((peer, Air::Answer { status, secure: own }));
                return self.agreed(at, i, status, own && !caller, caller);
            }
            // Link key or PIN, or none. These are confirmed with the address.
            (0x040B..=0x040E, &[a, b, c, d, e, f, ref rest @ ..]) => {
                let peer = [a, b, c, d, e, f];
                self.event(at, COMMAND_COMPLETE, &[&[1, lo, hi, 0], &peer[..]].concat());
                let (key, pin) = match (opcode, rest) {
                    (0x040B, rest) => (rest.first_chunk().copied(), None),
                    (0x040D, &[len, ref pin @ ..]) => (None, pin.get(..len.min(16).into())),
                    _ => (None, None),
                };
                return self.proved(at, peer, key, pin);
            }
            // authentication
            (0x0411, &[lo, hi, ..]) => {
                let Some(peer) = self.open_link(&[lo, hi]).map(|l| l.peer) else {
                    return started(self, NO_CONNECTION);
                };
                let link = self.links.iter_mut().find(|l| l.peer == peer).expect("it is open");
                if link.proving.is_some() {
                    return started(self, DISALLOWED);
                }
                link.proving = Some(Proving::OwnKey);
                link.patience = at + PROVE;
                started(self, 0);
                return self.event(at, LINK_KEY_REQUEST, &peer);
            }
            // encryption
            (0x0413, &[lo, hi, on]) => {
                let Some(peer) = self.open_link(&[lo, hi]).map(|l| l.peer) else {
                    return started(self, NO_CONNECTION);
                };
                started(self, 0);
                self.air.push_back((peer, Air::Encrypted(on != 0)));
                return self.event(at, ENCRYPTION_CHANGE, &[0, lo, hi, on]);
            }
            // about a connection: packet types, remote features and version
            (0x040F | 0x041B | 0x041D, &[lo, hi, ref rest @ ..]) => {
                if self.open_link(&[lo, hi]).is_none() {
                    return started(self, NO_CONNECTION);
                }
                started(self, 0);
                let (event, status, answer): (_, _, &[u8]) = match opcode {
                    0x040F => (PACKET_TYPE_CHANGED, 0, rest),
                    0x041B => (REMOTE_FEATURES, 0, &FEATURES),
                    _ => (REMOTE_VERSION, 0, &VERSION),
                };
                return self.event(at, event, &[&[status, lo, hi], answer].concat());
            }
            // name of another device
            (0x0419, &[a, b, c, d, e, f, ..]) => {
                let peer = [a, b, c, d, e, f];
                let mut name = [0; 248];
                let known = self.peers.get(&peer).filter(|p| p.connectable);
                let (end, status) = match known {
                    Some(p) => {
                        name[..p.name.len()].copy_from_slice(&p.name);
                        (at, 0)
                    }
                    None => (at + settings.page_timeout, PAGE_TIMEOUT),
                };
                started(self, 0);
                return self.event(end, NAME_COMPLETE, &[&[status], &peer[..], &name].concat());
            }
            // Reset. The phone does it when it switches Bluetooth on.
            (0x0C03, _) => {
                self.power_off();
                vec![0]
            }
            (0x0C13, name) => {
                settings.name = [0; 248];
                let len = name.len().min(248);
                settings.name[..len].copy_from_slice(&name[..len]);
                vec![0]
            }
            (0x0C14, _) => [&[0], &settings.name[..]].concat(),
            (0x0C17, _) => [&[0], &((settings.page_timeout / SLOT) as u16).to_le_bytes()[..]].concat(),
            (0x0C18, &[lo, hi]) => {
                settings.page_timeout = Time::from(u16::from_le_bytes([lo, hi])) * SLOT;
                vec![0]
            }
            (0x0C19, _) => vec![0, settings.scan_enable],
            (0x0C1A, &[enable]) => {
                settings.scan_enable = enable;
                vec![0]
            }
            (0x0C23, _) => [&[0], &settings.class[..]].concat(),
            (0x0C24, &[a, b, c]) => {
                settings.class = [a, b, c];
                vec![0]
            }
            // voice setting: 16 bits linear, CVSD on air
            (0x0C25, _) => vec![0, 0x60, 0],
            (0x0C39, _) => [&[0, settings.access_codes.len() as u8], settings.access_codes.as_flattened()].concat(),
            (0x0C3A, &[_, ref codes @ ..]) => {
                settings.access_codes = codes.as_chunks().0.to_vec();
                vec![0]
            }
            // How many ACL packets the phone can take, and whether it wants to be asked.
            (0x0C33, &[_, _, _, lo, hi, ..]) => {
                settings.host_packets = u16::from_le_bytes([lo, hi]);
                vec![0]
            }
            (0x0C31, &[on]) => {
                settings.room = (on & 1 != 0).then_some(settings.host_packets);
                vec![0]
            }
            // The phone took packets, by connection. No answer, by the specification.
            (0x0C35, &[_, ref taken @ ..]) => {
                for &[a, b, lo, hi] in taken.as_chunks().0 {
                    let Some(link) = self.links.iter_mut().find(|l| l.handle == u16::from_le_bytes([a, b]) & 0xFFF) else { continue };
                    let taken = u16::from_le_bytes([lo, hi]).min(link.held);
                    link.held -= taken;
                    settings.room = settings.room.map(|r| r.saturating_add(taken).min(settings.host_packets));
                }
                return;
            }
            (0x0C16, &[lo, hi]) => {
                settings.accept_timeout = Time::from(u16::from_le_bytes([lo, hi])) * SLOT;
                vec![0]
            }
            // Authenticate every connection. The 2700 sets it before it calls a phone to pair.
            (0x0C20, &[on]) => {
                settings.secure = on != 0;
                vec![0]
            }
            (0x0C45, &[mode]) => {
                settings.rssi = mode != 0;
                vec![0]
            }
            // no link keys are kept here
            (0x0C12, _) => vec![0, 0, 0],
            // About one connection: link policy, flush and supervision timeout.
            (0x080D | 0x0C28 | 0x0C37, &[lo, hi, ..]) => {
                vec![if self.open_link(&[lo, hi]).is_some() { 0 } else { NO_CONNECTION }, lo, hi]
            }
            // Accepted, and without a meaning where there is no radio: event mask and filter,
            // scan timing, encryption for everyone, scan types, channels.
            (0x0C01 | 0x0C05 | 0x0C1C | 0x0C1E | 0x0C22 | 0x0C26 | 0x0C3F | 0x0C43 | 0x0C47 | 0x0C49, _) => {
                vec![0]
            }
            (0x1001, _) => [&[0, VERSION[0], 0, 0], &VERSION[..]].concat(),
            (0x1003, _) => [&[0], &FEATURES[..]].concat(),
            (0x1005, _) => {
                let [a, b] = ACL_SIZE.to_le_bytes();
                let [c, d] = ACL_PACKETS.to_le_bytes();
                // Sound does not go through here, but no buffers at all would be odd.
                vec![0, a, b, 64, c, d, 1, 0]
            }
            (0x1009, _) => [&[0], &self.address[..]].concat(),
            _ => return started(self, UNKNOWN_COMMAND),
        };
        // one more command may follow
        self.event(at, COMMAND_COMPLETE, &[&[1, lo, hi][..], &answer].concat());
    }
}

/// When a phone answers a search: a real one waits a random time, so that not all speak at once.
/// Here it is always the same for the same two phones.
fn answer_delay(searching: &Address, found: &Address) -> Time {
    let mix = searching.iter().chain(found).fold(0, |n: u64, &b| n.wrapping_mul(31).wrapping_add(b.into()));
    100_000 + mix % 2_000_000
}

/// Version 2.0 + EDR, the last before Secure Simple Pairing; maker Broadcom; no subversion.
const VERSION: [u8; 5] = [3, 15, 0, 0, 0];
/// Long packets, encryption, slot offset, timing accuracy, role switch, signal strength, power
/// control, and signal strength in search results. No sound and no power saving.
const FEATURES: [u8; 8] = [0x3F, 0x02, 0x04, 0x40, 0, 0, 0, 0];

#[cfg(test)]
mod tests;
