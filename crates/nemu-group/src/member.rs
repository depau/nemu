//! A running phone as a member of its group.

use std::collections::HashSet;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::ops::RangeInclusive;
use std::time::{Duration, Instant};

use nemu_bluetooth::{Address, Air, Controller, State, Time};

use crate::wire::{Purpose, Wire};
use crate::{random, tidy, Key};

/// A phone listens on the first of these ports that is free, and looks for others on all of
/// them. So one computer can run eight phones. Not registered with IANA, and below the ports
/// that Linux gives out by itself.
pub const PORTS: RangeInclusive<u16> = 28470..=28477;

/// Between two looks for others.
const LOOK: Duration = Duration::from_secs(1);
/// On the same computer, a port that nobody listens on refuses at once.
const DIAL: Duration = Duration::from_millis(100);
/// Connections that have not proved yet that they know the key.
const UNPROVED: usize = 8;
/// After this silence a phone shows that it is still there.
const SIGN_OF_LIFE: Duration = Duration::from_secs(1);
/// The same between phones that are linked, and when the other one stops to wait. Snake III
/// survives a pause of 1.5 s on one side alone, and not one of 8 s.
const LINKED_SIGN_OF_LIFE: Duration = Duration::from_millis(300);
const SILENT: Duration = Duration::from_secs(1);
/// After this silence a phone is out of range.
const LOST: Duration = Duration::from_secs(15);

type Id = [u8; 8];

/// What each side says first.
struct Hello {
    /// Random, new for each start of a phone.
    id: Id,
    port: u16,
    /// When that phone started, by this computer's clock.
    started: Instant,
    /// Of the device it runs on.
    name: String,
}

/// What the pause of one phone means for the others, see [`Participant::waiting_for`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Status {
    paused: bool,
    /// The phones that it is linked to.
    links: Vec<Address>,
}

/// Why a phone has to stop although its own user has not paused it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Waiting<'a> {
    /// The device that it waits for.
    pub device: &'a str,
    /// Its user has paused it. Otherwise nothing is heard from it.
    pub paused: bool,
    /// The link of this phone that leads there.
    link: Address,
}

struct Peer {
    wire: Wire,
    dialled: bool,
    hello: Option<Hello>,
    greeted: bool,
    /// Another connection to the same phone took its place.
    replaced: bool,
    /// What it says about its phone.
    state: Option<State>,
    status: Status,
    /// What it knows of this phone.
    told: Option<(State, Status)>,
    heard: Instant,
    spoke: Instant,
}

/// See the module's description. Make one when the phone starts, and drop it when it stops.
pub struct Participant {
    key: Key,
    name: String,
    id: Id,
    started: Instant,
    listener: Option<(TcpListener, u16)>,
    peers: Vec<Peer>,
    looked: Option<Instant>,
    paused: bool,
}

impl Participant {
    /// `name` is what the others see: the device, not the phone.
    pub fn new(key: Key, name: &str) -> Self {
        let started = Instant::now();
        Participant { key, name: name.into(), id: random(), started, listener: None, peers: Vec::new(), looked: None, paused: false }
    }

    /// Where the others reach this phone. `None` while its Bluetooth is off, or if eight others
    /// already run on this computer.
    pub fn port(&self) -> Option<u16> {
        self.listener.as_ref().map(|l| l.1)
    }

    /// The user has paused the phone, or lets it go on. A paused phone keeps its links, and
    /// the phones at their other ends stop too. Without a link it is out of range.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Must this phone stop now? It must while any phone is paused that it is linked to,
    /// directly or through others, and while a linked one is silent. Everyone finds this out
    /// from what all say about themselves, so nobody passes a stop on.
    ///
    /// After 15 s of silence the link ends by itself. A pause lasts as long as it lasts.
    pub fn waiting_for(&self, bluetooth: &Controller) -> Option<Waiting<'_>> {
        let find = |address| self.peers.iter().find(|p| p.state.as_ref().is_some_and(|s| s.address == address));
        // (a phone to look at, the own link that leads there)
        let mut next: Vec<(Address, Address)> = bluetooth.links().map(|a| (a, a)).collect();
        let mut seen: HashSet<Address> = [bluetooth.state().address].into();
        while let Some((address, link)) = next.pop() {
            if !seen.insert(address) {
                continue;
            }
            let Some(peer) = find(address) else { continue };
            let device = peer.hello.as_ref().map_or("", |h| &h.name);
            if peer.status.paused || address == link && peer.heard.elapsed() > SILENT {
                return Some(Waiting { device, paused: peer.status.paused, link });
            }
            next.extend(peer.status.links.iter().map(|&a| (a, link)));
        }
        None
    }

    /// Go on without the phone that this one waits for: end the link to it.
    pub fn stop_waiting(&self, bluetooth: &mut Controller, now: Time) {
        if let Some(waiting) = self.waiting_for(bluetooth) {
            bluetooth.drop_link(now, waiting.link);
        }
    }

    /// The devices whose phones are in range.
    pub fn members(&self) -> impl Iterator<Item = &str> {
        self.peers.iter().filter(|p| p.state.is_some()).filter_map(|p| Some(p.hello.as_ref()?.name.as_str()))
    }

    /// The device of a phone that has the same Bluetooth address and started earlier. Until
    /// that is changed, this phone is out of everybody's range.
    pub fn same_address(&self, own: Address) -> Option<&str> {
        let earlier = |h: &&Hello| (h.started, h.id) < (self.started, self.id);
        let same = self.peers.iter().filter(|p| p.state.as_ref().is_some_and(|s| s.address == own));
        same.filter_map(|p| p.hello.as_ref()).find(earlier).map(|h| h.name.as_str())
    }

    /// Find the others and exchange messages with them. Call it after every slice of the
    /// phone's time, a few milliseconds at most while [`Controller::needs_real_time`]. While
    /// the phone is paused or waits, go on calling it about every 10 ms.
    pub fn step(&mut self, bluetooth: &mut Controller, now: Time) {
        if !bluetooth.is_on() {
            self.listener = None;
            self.looked = None;
            while !self.peers.is_empty() {
                self.lose(0, bluetooth, now);
            }
            return;
        }
        self.look();
        for i in (0..self.peers.len()).rev() {
            if self.hear(i, bluetooth, now).is_none() {
                self.lose(i, bluetooth, now);
            }
        }
        let status = Status { paused: self.paused, links: bluetooth.links().collect() };
        let own = bluetooth.state();
        let away = self.same_address(own.address).is_some() || self.paused && status.links.is_empty();
        let own = if away { State::default() } else { own };
        while let Some((to, message)) = bluetooth.to_air() {
            let peer = self.peers.iter_mut().find(|p| p.state.as_ref().is_some_and(|s| s.address == to));
            if let Some(peer) = peer {
                peer.say(&Message::Air(message));
            }
        }
        for peer in self.peers.iter_mut().filter(|p| p.greeted) {
            let told = peer.told.as_ref();
            let news = [told.is_none_or(|t| t.0 != own), told.is_none_or(|t| t.1 != status)];
            if news[0] {
                peer.say(&Message::State(own.clone()));
            }
            if news[1] {
                peer.say(&Message::Status(status.clone()));
            }
            let linked = peer.state.as_ref().is_some_and(|s| status.links.contains(&s.address));
            if news != [false; 2] {
                peer.told = Some((own.clone(), status.clone()));
            } else if peer.spoke.elapsed() > if linked { LINKED_SIGN_OF_LIFE } else { SIGN_OF_LIFE } {
                peer.say(&Message::Alive);
            }
            // an error shows up at the next `hear`
            let _ = peer.wire.flush();
        }
    }

    /// Take the connections that others make, and make some.
    fn look(&mut self) {
        while let Some(Ok((stream, _))) = self.listener.as_ref().map(|l| l.0.accept()) {
            if self.peers.iter().filter(|p| p.hello.is_none()).count() < UNPROVED {
                self.add(stream, false);
            }
        }
        if self.looked.is_some_and(|t| t.elapsed() < LOOK) {
            return;
        }
        self.looked = Some(Instant::now());
        if self.listener.is_none() {
            self.listener = listen();
        }
        let known: HashSet<u16> = self
            .peers
            .iter()
            .filter_map(|p| match &p.hello {
                Some(hello) => Some(hello.port),
                None => p.wire.remote().filter(|_| p.dialled).map(|a| a.port()),
            })
            .chain(self.port())
            .collect();
        for port in PORTS.filter(|p| !known.contains(p)) {
            let to = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
            if let Ok(stream) = TcpStream::connect_timeout(&to, DIAL) {
                self.add(stream, true);
            }
        }
    }

    fn add(&mut self, stream: TcpStream, dialled: bool) {
        let Ok(wire) = Wire::new(stream, dialled, Purpose::Group, &self.key.0) else { return };
        let now = Instant::now();
        let peer =
            Peer { wire, dialled, hello: None, greeted: false, replaced: false, state: None, status: Status::default(), told: None, heard: now, spoke: now };
        self.peers.push(peer);
    }

    /// Take the messages of a peer. `None`: the connection is over.
    fn hear(&mut self, i: usize, bluetooth: &mut Controller, now: Time) -> Option<()> {
        let port = self.port()?;
        let peer = &mut self.peers[i];
        if peer.replaced {
            return None;
        }
        let messages = peer.wire.poll().ok()?;
        if peer.wire.is_open() && !peer.greeted {
            peer.greeted = true;
            let age = self.started.elapsed().as_millis() as u64;
            peer.say(&Message::Hello { id: self.id, port, age, name: self.name.clone() });
        }
        if !messages.is_empty() {
            peer.heard = Instant::now();
        } else if peer.heard.elapsed() > LOST {
            return None;
        }
        for message in messages {
            let peer = &mut self.peers[i];
            match (Message::read(&message)?, &peer.state) {
                (Message::Hello { id, port, age, name }, _) if peer.hello.is_none() => {
                    let started = Instant::now().checked_sub(Duration::from_millis(age)).unwrap_or(self.started);
                    peer.hello = Some(Hello { id, port, started, name });
                    self.only_one(i)?;
                }
                (Message::State(state), old) if peer.hello.is_some() => {
                    let old = old.as_ref().map(|s| s.address).filter(|a| *a != state.address);
                    // without an address there is no phone
                    let there = state.address != Address::default();
                    peer.state = there.then(|| state.clone());
                    if let Some(address) = old {
                        self.gone(address, bluetooth, now);
                    }
                    if there && state.address != bluetooth.state().address {
                        bluetooth.in_range(state);
                    }
                }
                (Message::Status(status), _) => peer.status = status,
                (Message::Air(message), Some(state)) => bluetooth.from_air(now, state.address, message),
                (Message::Alive, _) => {}
                _ => return None,
            }
        }
        Some(())
    }

    /// If both sides dialled, two connections lead to the same phone. The one that the lower id
    /// dialled stays; both sides come to the same result. `None`: it is not this one.
    fn only_one(&mut self, new: usize) -> Option<()> {
        let id = self.peers[new].hello.as_ref()?.id;
        if id == self.id {
            return None;
        }
        let other = (0..self.peers.len()).find(|&i| i != new && self.peers[i].hello.as_ref().is_some_and(|h| h.id == id));
        let Some(other) = other else { return Some(()) };
        if self.peers[new].dialled != (self.id < id) {
            return None;
        }
        // It stays in the list until the loop in `step` comes to it.
        self.peers[new].state = self.peers[other].state.take();
        self.peers[new].status = std::mem::take(&mut self.peers[other].status);
        self.peers[other].replaced = true;
        Some(())
    }

    fn lose(&mut self, i: usize, bluetooth: &mut Controller, now: Time) {
        if let Some(state) = self.peers.remove(i).state {
            self.gone(state.address, bluetooth, now);
        }
    }

    /// The phone with this address is out of range, unless there is another one with it.
    fn gone(&self, address: Address, bluetooth: &mut Controller, now: Time) {
        if !self.peers.iter().any(|p| p.state.as_ref().is_some_and(|s| s.address == address)) {
            bluetooth.out_of_range(now, address);
        }
    }
}

/// Only this computer can connect.
fn listen() -> Option<(TcpListener, u16)> {
    let mut ports = PORTS.filter_map(|port| Some((TcpListener::bind((Ipv4Addr::LOCALHOST, port)).ok()?, port)));
    ports.next().filter(|l| l.0.set_nonblocking(true).is_ok())
}

impl Peer {
    fn say(&mut self, message: &Message) {
        self.wire.send(&message.write());
        self.spoke = Instant::now();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Message {
    /// `age`: how long the phone has been running, in milliseconds.
    Hello { id: Id, port: u16, age: u64, name: String },
    State(State),
    Air(Air),
    Alive,
    Status(Status),
}

impl Message {
    fn write(&self) -> Vec<u8> {
        match self {
            Message::Hello { id, port, age, name } => {
                [&[0], &id[..], &port.to_be_bytes(), &age.to_be_bytes(), name.as_bytes()].concat()
            }
            Message::State(s) => {
                let codes = s.access_codes.as_flattened();
                let fixed = [&[1], &s.address[..], &s.class, &[s.connectable.into(), s.access_codes.len() as u8]];
                [&fixed.concat(), codes, &s.name].concat()
            }
            Message::Air(Air::Page) => vec![2],
            Message::Air(Air::Answer { status }) => vec![3, *status],
            Message::Air(Air::Hangup { reason }) => vec![4, *reason],
            Message::Air(Air::Data { flags, bytes }) => [&[5, *flags], &bytes[..]].concat(),
            Message::Air(Air::Delivered { count }) => [&[6][..], &count.to_be_bytes()].concat(),
            Message::Alive => vec![7],
            Message::Status(s) => [&[8, s.paused.into()], s.links.as_flattened()].concat(),
        }
    }

    /// `None` if it makes no sense.
    fn read(message: &[u8]) -> Option<Self> {
        let (&kind, rest) = message.split_first()?;
        Some(match (kind, rest) {
            (0, rest) => {
                let (&id, rest) = rest.split_first_chunk()?;
                let (&port, rest) = rest.split_first_chunk()?;
                let (&age, name) = rest.split_first_chunk()?;
                Message::Hello { id, port: u16::from_be_bytes(port), age: u64::from_be_bytes(age), name: tidy(name) }
            }
            (1, rest) => {
                let (&address, rest) = rest.split_first_chunk()?;
                let (&class, rest) = rest.split_first_chunk()?;
                let (&[connectable, codes], rest) = rest.split_first_chunk()?;
                let (codes, name) = rest.split_at_checked(3 * usize::from(codes))?;
                // a name is at most this long in HCI
                let name = name.get(..name.len().min(248))?.to_vec();
                let access_codes = codes.as_chunks().0.to_vec();
                Message::State(State { address, class, name, connectable: connectable != 0, access_codes })
            }
            (2, []) => Message::Air(Air::Page),
            (3, &[status]) => Message::Air(Air::Answer { status }),
            (4, &[reason]) => Message::Air(Air::Hangup { reason }),
            (5, [flags @ 0..=15, bytes @ ..]) => Message::Air(Air::Data { flags: *flags, bytes: bytes.to_vec() }),
            (6, &[a, b]) => Message::Air(Air::Delivered { count: u16::from_be_bytes([a, b]) }),
            (7, []) => Message::Alive,
            (8, [paused, links @ ..]) => {
                Message::Status(Status { paused: *paused != 0, links: links.as_chunks().0.to_vec() })
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_the_way() {
        let state = State {
            address: [1, 2, 3, 4, 5, 6],
            class: [4, 2, 0x5A],
            name: b"Nokia 2700 classic".to_vec(),
            connectable: true,
            access_codes: vec![[0, 0x8B, 0x9E], [0x33, 0x8B, 0x9E]],
        };
        for message in [
            Message::Hello { id: [7; 8], port: 28471, age: 123_456, name: "Pixel 9".into() },
            Message::State(state),
            Message::State(State::default()),
            Message::Air(Air::Page),
            Message::Air(Air::Answer { status: 4 }),
            Message::Air(Air::Hangup { reason: 0x13 }),
            Message::Air(Air::Data { flags: 2, bytes: vec![0; 1021] }),
            Message::Air(Air::Delivered { count: 300 }),
            Message::Alive,
            Message::Status(Status { paused: true, links: vec![[1; 6], [2; 6]] }),
        ] {
            let written = message.write();
            assert_eq!(Message::read(&written), Some(message));
            for len in 0..written.len().min(20) {
                Message::read(&written[..len]); // does not panic
            }
        }
    }
}
