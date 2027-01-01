//! A running phone as a member of its group.
//!
//! A Bluetooth address belongs to the connection that names it first, and so do the links to it,
//! until that connection ends. But all members have the same key, so any of them can pretend to
//! be a phone that is not there.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream};
use std::ops::RangeInclusive;
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nemu_bluetooth::{Address, Air, Controller, State, Time};

use crate::network::{leads, local, make_room, Door, Network, Voice};
use crate::wire::{seal, Budget, unseal, Purpose, Seen, Wire, PATIENCE};
use crate::{random, tidy, Key};

/// A phone listens on the first of these ports that is free, in each network, and looks for
/// others on all of them. So one computer can run eight phones. Not registered with IANA, and below the ports
/// that Linux gives out by itself.
pub const PORTS: RangeInclusive<u16> = 28470..=28477;

/// Between two looks for others on this computer.
const LOOK: Duration = Duration::from_secs(1);
/// On the same computer a connection takes some microseconds, and a port that nobody listens on refuses as fast.
/// Not on Android 17, which says nothing: the phone waits for so long then, for each port.
const DIAL_HERE: Duration = Duration::from_millis(2);
/// Two phones may connect to each other at the same instant. One connection is given up then, but
/// only while the other one is younger than this.
const SETTLED: Duration = Duration::from_millis(500);
/// Between two calls into a network.
const CALL: Duration = Duration::from_secs(5);
/// In a network, connecting may take this long. A thread waits for it.
const DIAL: Duration = Duration::from_secs(3);
/// Between two attempts to reach the same address.
const RETRY: Duration = Duration::from_secs(5);
/// Threads that dial, addresses to try, and phones in range, at most. More than enough for the
/// eight phones that are promised.
const DIALLING: usize = 8;
const PLACES: usize = 128;
const PHONES: usize = 32;
/// Saved phones that one device names, in each message, and all that it may name. A member could
/// send more, so this is a limit on memory, not on the phones a user may have.
const DIRECTORY: usize = 128;
const SAVED: usize = 1024;
const TEXTS: usize = 256;
/// Bytes of light that come at once, and those that wait for the phone.
const LIGHT: usize = 4096;
/// One text message as JSON. MMS gets its own kind and limits later.
const TEXT: usize = 4096;
/// With those that are still new, on either side.
const CONNECTIONS: usize = 256;
/// Links of one phone, and access codes that it answers to. No Bluetooth controller has more.
const LINKS: usize = 7;
/// Networks that one device is in.
const ADDRESSES: usize = 8;
const CODES: usize = 64;
/// After this silence a phone shows that it is still there.
const SIGN_OF_LIFE: Duration = Duration::from_secs(1);
/// The same between phones that are linked, and when the other one stops to wait. Snake III
/// survives a pause of 1.5 s on one side alone, and not one of 8 s.
const LINKED_SIGN_OF_LIFE: Duration = Duration::from_millis(300);
const SILENT: Duration = Duration::from_secs(1);
/// After this silence a phone is out of range.
const LOST: Duration = Duration::from_secs(15);

type Id = [u8; 8];

/// How a phone is shown to the user. This has nothing to do with its name in Bluetooth.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Names {
    pub phone: String,
    pub model: String,
    /// The device it runs on.
    pub device: String,
}

/// A phone that can get text messages, whether it is running or not.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PhoneEntry {
    /// The saved phone's 16 random bytes.
    pub id: [u8; 16],
    pub name: String,
    pub number: String,
    /// Filled from the connection, not sent in every entry.
    pub device: String,
}

/// One message for a saved phone. The host decides what `body` means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextPacket {
    /// Different for every new message, so its acceptance can come back.
    pub id: [u8; 16],
    pub from: [u8; 16],
    pub to: [u8; 16],
    pub body: Vec<u8>,
}

/// What a message centre asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextEvent {
    Message { device: String, packet: TextPacket },
    Accepted([u8; 16]),
}

/// Where a phone looks for others besides on its own computer. By default, nowhere: then
/// nothing outside this computer can reach it either.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Reach {
    /// The local networks to use, such as Wi-Fi. Others, such as a mobile one, stay closed.
    /// Networks with addresses of the Internet are ignored.
    pub networks: Vec<Network>,
    /// Devices that the user has named, for networks that do not let broadcasts through.
    pub addresses: Vec<Ipv4Addr>,
}

/// What each side says first.
struct Hello {
    /// Random, new for each start of a phone.
    id: Id,
    /// Where it can be reached in the network of this connection.
    port: u16,
    /// When that phone started, in milliseconds since 1970 by the clock of its computer. For phones on the
    /// same one: both compare the same two numbers, so exactly one of them started later.
    started: u64,
    names: Names,
}

/// A phone in range, for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Member<'a> {
    /// Another one for each start of a phone.
    pub id: [u8; 8],
    pub names: &'a Names,
    /// It runs on this device.
    pub here: bool,
    /// Where it can be reached, also in networks that this phone is not in now. It is only what
    /// that phone says.
    pub addresses: &'a [Ipv4Addr],
    pub paused: bool,
    /// It has a Bluetooth link to this phone.
    pub linked: bool,
}

/// What the pause of one phone means for the others, see [`Participant::waiting_for`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Status {
    paused: bool,
    /// The phones that it is linked to.
    links: Vec<Address>,
    /// How fast its infrared light is, in bits a second, or 0. A Nemu from before this does not say it, and
    /// does not see it: it would hang up at a message that it does not know.
    light: u32,
}

/// Why a phone has to stop although its own user has not paused it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Waiting<'a> {
    /// The phone that it waits for.
    pub names: &'a Names,
    /// Its user has paused it. Otherwise nothing is heard from it.
    pub paused: bool,
    /// The link of this phone that leads there.
    link: Address,
}

struct Peer {
    wire: Wire,
    since: Instant,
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
    /// The saved phones on its device, and those this one told it of.
    phones: Vec<PhoneEntry>,
    told_phones: Option<Vec<PhoneEntry>>,
    /// Those that it was told of, see [`Participant::others`].
    others: HashSet<SocketAddrV4>,
    /// Those of its device, and what it knows of this one's.
    addresses: Vec<Ipv4Addr>,
    told_addresses: Vec<Ipv4Addr>,
    heard: Instant,
    spoke: Instant,
}

/// An address where a phone may be.
struct Place {
    /// Not before.
    next: Instant,
    /// Forget it then.
    until: Instant,
}

/// See the module's description. Make one when the phone starts, and drop it when it stops.
pub struct Participant {
    key: Key,
    names: Names,
    id: Id,
    /// As in [`Hello`].
    started: u64,
    /// On this computer, and in the networks of `reach`.
    doors: Vec<(Door, Option<Voice>)>,
    reach: Reach,
    peers: Vec<Peer>,
    seen: Seen,
    /// Whose messages come next.
    turn: usize,
    /// Calls to phones that are not there yet, until the caller gives up.
    calls: Vec<(Address, Air)>,
    /// All saved phones on this device, and messages for its message centre.
    directory: Vec<PhoneEntry>,
    texts: Vec<TextEvent>,
    /// The phone's infrared light as in [`Status`], and what it sees of the others.
    light: u32,
    seen_light: Vec<u8>,
    places: HashMap<SocketAddrV4, Place>,
    dialling: Vec<(SocketAddrV4, JoinHandle<Option<TcpStream>>)>,
    looked: Option<Instant>,
    /// Free ports did not refuse at the last look, so the next one is after [`CALL`].
    silent: bool,
    called: Option<Instant>,
    paused: bool,
}

impl Participant {
    pub fn new(key: Key, names: Names) -> Self {
        Participant {
            key,
            names,
            id: random(),
            started: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_millis() as u64),
            doors: Vec::new(),
            reach: Reach::default(),
            peers: Vec::new(),
            seen: Seen::default(),
            turn: 0,
            calls: Vec::new(),
            directory: Vec::new(),
            texts: Vec::new(),
            light: 0,
            seen_light: Vec::new(),
            places: HashMap::new(),
            dialling: Vec::new(),
            looked: None,
            silent: false,
            called: None,
            paused: false,
        }
    }

    /// Say it again when the device enters or leaves a network, or gets another address there.
    /// Links through a network that is gone end.
    pub fn set_reach(&mut self, reach: Reach) {
        if self.reach != reach {
            self.reach = reach;
            self.reach.networks.retain(Network::is_local);
            self.reach.addresses.retain(|&a| local(a));
            // do not wait for the next time
            (self.looked, self.called) = (None, None);
            self.places.clear();
        }
    }

    /// Where other phones on this computer reach this one. `None` while its Bluetooth is off,
    /// or if eight others already run here.
    pub fn port(&self) -> Option<u16> {
        self.doors.iter().find(|d| d.0.network == Network::here()).map(|d| d.0.port)
    }

    /// The user has paused the phone, or lets it go on. A paused phone keeps its links, and
    /// the phones at their other ends stop too. Without a link it is out of range.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Name every saved phone of this device. Any running phone can then accept messages for all
    /// of them, and keeps the network open for text messages even with Bluetooth off.
    pub fn set_directory(&mut self, mut phones: Vec<PhoneEntry>) {
        for phone in &mut phones {
            phone.name = tidy(phone.name.as_bytes());
            phone.device = self.names.device.clone();
        }
        self.directory = phones;
    }

    /// The saved phones of the other devices. Entries of a lost device go away with its connections.
    pub fn directory(&self) -> Vec<PhoneEntry> {
        let own: HashSet<_> = self.directory.iter().map(|p| p.id).collect();
        let mut phones = BTreeMap::new();
        for peer in &self.peers {
            for phone in &peer.phones {
                if !own.contains(&phone.id) {
                    phones.entry(phone.id).or_insert_with(|| phone.clone());
                }
            }
        }
        phones.into_values().collect()
    }

    /// Queue a message with a device that names its recipient. `false` while nobody there runs.
    pub fn send_text(&mut self, packet: TextPacket) -> bool {
        if packet.body.len() > TEXT {
            return false;
        }
        // There can be two connections to one phone for a moment; whoever keeps one reads it.
        let peers: Vec<usize> = self.peers.iter().enumerate().filter(|(_, p)| !p.replaced && p.greeted && p.phones.iter().any(|phone| phone.id == packet.to)).map(|(i, _)| i).collect();
        let sent = !peers.is_empty();
        for i in peers {
            self.peers[i].say(&Message::Text(packet.clone()));
        }
        sent
    }

    /// Say that the recipient's message centre kept a message. The sender can drop its outbox copy.
    pub fn accept_text(&mut self, id: [u8; 16], to: [u8; 16]) -> bool {
        let Some(peer) = self.peers.iter_mut().find(|p| p.greeted && p.phones.iter().any(|phone| phone.id == to)) else { return false };
        peer.say(&Message::Accepted { id, to });
        true
    }

    /// Take what arrived since the last call.
    pub fn take_texts(&mut self) -> Vec<TextEvent> {
        std::mem::take(&mut self.texts)
    }

    /// The phone's infrared light: how fast it is, if it is on, and what it says. All phones in range with a
    /// light that is as fast see it. Before [`Participant::step`].
    pub fn shine(&mut self, speed: Option<u32>, bytes: &[u8]) {
        let speed = speed.unwrap_or(0);
        if self.light != speed {
            self.light = speed;
            self.seen_light.clear();
        }
        if speed != 0 {
            for peer in self.peers.iter_mut().filter(|p| p.greeted && !p.replaced && p.status.light == speed) {
                bytes.chunks(LIGHT).for_each(|part| peer.say(&Message::Light(speed, part.to_vec())));
            }
        }
    }

    /// What the phone has seen of the others' light since the last call.
    pub fn take_light(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.seen_light)
    }

    /// Exchange directories and text messages on a phone without Bluetooth.
    pub fn step_texts(&mut self) {
        self.step(&mut Controller::default(), 0);
    }

    /// Close everything on a phone without Bluetooth.
    pub fn leave_texts(&mut self) {
        self.leave(&mut Controller::default(), 0);
    }

    /// Where peers say that their devices are reachable.
    pub fn addresses(&self) -> Vec<Ipv4Addr> {
        self.peers.iter().flat_map(|p| p.addresses.iter().copied()).collect()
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
            let Some(names) = peer.hello.as_ref().map(|h| &h.names) else { continue };
            if peer.status.paused || address == link && peer.heard.elapsed() > SILENT {
                return Some(Waiting { names, paused: peer.status.paused, link });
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

    /// The phones in range. Those of this computer are among them, but not this phone.
    pub fn members<'a>(&'a self, bluetooth: &'a Controller) -> impl Iterator<Item = Member<'a>> {
        self.peers.iter().filter_map(|p| {
            let address = p.state.as_ref()?.address;
            if address == bluetooth.state().address {
                return None; // it cannot reach this phone
            }
            let linked = bluetooth.links().any(|a| a == address);
            let hello = p.hello.as_ref()?;
            let here = p.wire.remote().ip().is_loopback();
            Some(Member { id: hello.id, names: &hello.names, here, addresses: &p.addresses, paused: p.status.paused, linked })
        })
    }

    /// A phone on this device that has the same Bluetooth address and started earlier. Until
    /// that is changed, this phone is out of everybody's range.
    pub fn same_address(&self, own: Address) -> Option<&Names> {
        let earlier = |h: &&Hello| (h.started, h.id) < (self.started, self.id);
        self.with_address(own, true).find(earlier).map(|h| &h.names)
    }

    /// The same on another device. The two cannot see each other, and others only see one of
    /// them. This phone stays in range, or any member could send it away with this address.
    pub fn same_address_elsewhere(&self, own: Address) -> Option<&Names> {
        self.with_address(own, false).next().map(|h| &h.names)
    }

    fn with_address(&self, address: Address, here: bool) -> impl Iterator<Item = &Hello> + '_ {
        let peers = self.peers.iter().filter(move |p| p.wire.remote().ip().is_loopback() == here);
        let same = peers.filter(move |p| p.state.as_ref().is_some_and(|s| s.address == address));
        same.filter_map(|p| p.hello.as_ref())
    }

    /// Go out of range of everybody. The next [`Participant::step`] comes back.
    pub fn leave(&mut self, bluetooth: &mut Controller, now: Time) {
        self.doors.clear();
        self.places.clear();
        self.dialling.clear();
        self.calls.clear();
        (self.looked, self.called) = (None, None);
        while !self.peers.is_empty() {
            self.lose(0, bluetooth, now);
        }
    }

    /// Find the others and exchange messages with them. Call it after every slice of the
    /// phone's time, a few milliseconds at most while [`Controller::needs_real_time`]. While
    /// the phone is paused or waits, go on calling it about every 10 ms.
    pub fn step(&mut self, bluetooth: &mut Controller, now: Time) {
        if !bluetooth.is_on() && self.directory.is_empty() {
            return self.leave(bluetooth, now);
        }
        self.open_doors();
        self.look();
        self.dial();
        let mut budget = Budget::new();
        for _ in 0..self.peers.len() {
            if budget.is_empty() {
                break; // the others are first next time
            }
            self.turn %= self.peers.len();
            match budget.share(|share| self.hear(self.turn, share, bluetooth, now)) {
                Some(()) => self.turn += 1,
                None => self.lose(self.turn, bluetooth, now),
            }
        }
        let status = Status { paused: self.paused, links: bluetooth.links().collect(), light: self.light };
        let own = bluetooth.state();
        let away = !bluetooth.is_on() || self.same_address(own.address).is_some() || self.paused && status.links.is_empty();
        let own = if away { State::default() } else { own };
        // A phone whose Bluetooth was only on for this call has first to find the other one again.
        let mut messages = std::mem::take(&mut self.calls);
        messages.retain(|(to, _)| status.links.contains(to));
        messages.extend(std::iter::from_fn(|| bluetooth.to_air()));
        for (to, message) in messages {
            let peer = self.peers.iter_mut().find(|p| p.state.as_ref().is_some_and(|s| s.address == to));
            let call = matches!(message, Air::Page { .. });
            match peer {
                Some(peer) if !call || peer.since.elapsed() >= SETTLED => peer.say(&Message::Air(message)),
                _ if call && self.calls.iter().all(|c| c.0 != to) => self.calls.push((to, message)),
                _ => {}
            }
        }
        let others = self.others();
        let open = self.doors.iter().map(|d| d.0.network).filter(|n| *n != Network::here());
        let addresses: Vec<_> = open.map(|n| n.address).take(ADDRESSES).collect();
        for peer in self.peers.iter_mut().filter(|p| p.greeted) {
            // tell it again of a phone that was away
            peer.others.retain(|at| others.iter().any(|o| o.1 == *at));
            let news: Vec<_> = others.iter().filter(|o| peer.others.insert(o.1)).copied().collect();
            // only to those who can reach them
            if !news.is_empty() && !peer.wire.remote().ip().is_loopback() {
                peer.say(&Message::Others(news));
            }
            if peer.told_addresses != addresses && !peer.wire.remote().ip().is_loopback() {
                peer.told_addresses.clone_from(&addresses);
                peer.say(&Message::Addresses(addresses.clone()));
            }
            if peer.told_phones.as_ref() != Some(&self.directory) {
                for (at, part) in self.directory.chunks(DIRECTORY).enumerate() {
                    peer.say(&Message::Directory(part.to_vec(), at == 0));
                }
                peer.told_phones = Some(self.directory.clone());
            }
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

    /// Listen on this computer and in the networks of `reach`, and nowhere else.
    fn open_doors(&mut self) {
        let wanted = |n: &Network| *n == Network::here() || self.reach.networks.contains(n);
        self.doors.retain(|d| wanted(&d.0.network));
        if self.looked.is_some_and(|t| t.elapsed() < LOOK) {
            return;
        }
        for network in [Network::here()].iter().chain(&self.reach.networks) {
            if self.doors.iter().any(|d| d.0.network == *network) {
                continue;
            }
            // An address that is gone fails, until the owner names the networks again.
            let Ok(door) = Door::open(*network, PORTS) else { continue };
            let voice = if *network == Network::here() { None } else { Voice::new(&door).ok() };
            self.doors.push((door, voice));
        }
    }

    /// Take the connections that others make, and find out where others are.
    fn look(&mut self) {
        let mut heard = Vec::new();
        for i in 0..self.doors.len() {
            for (stream, from) in self.doors[i].0.accept().collect::<Vec<_>>() {
                let unproved = self.peers.iter().enumerate().filter(|(_, p)| !p.wire.is_open() && !p.dialled);
                let (places, there): (Vec<_>, Vec<_>) =
                    unproved.map(|(i, p)| (i, *p.wire.remote().ip())).unzip();
                if let Some(i) = make_room(from, &there) {
                    // it has no state yet, so nobody misses it
                    self.peers.remove(places[i]);
                }
                // only members can cause this
                if self.peers.len() < CONNECTIONS {
                    self.add(stream, false);
                }
            }
            // a limit, for one that calls faster than this
            let calls = self.doors[i].1.iter().flat_map(|v| std::iter::from_fn(|| v.hear())).take(PLACES);
            heard.extend(calls.filter_map(|(call, from)| {
                let call = unseal(&call, &self.key.0)?;
                let (&id, port) = call.split_first_chunk()?;
                Some((id, SocketAddrV4::new(from, u16::from_be_bytes(port.try_into().ok()?))))
            }));
        }
        heard.into_iter().for_each(|(id, at)| self.heard_of(id, at));

        let look = if self.silent { CALL } else { LOOK };
        if self.looked.is_none_or(|t| t.elapsed() >= look) {
            self.looked = Some(Instant::now());
            self.look_here();
        }
        if self.called.is_none_or(|t| t.elapsed() >= CALL) {
            self.called = Some(Instant::now());
            for (door, voice) in &self.doors {
                if let Some(voice) = voice {
                    let call = [&self.id[..], &door.port.to_be_bytes()].concat();
                    let call = seal(&call, &self.key.0);
                    call.iter().for_each(|call| voice.shout(call, PORTS));
                }
            }
            for address in self.reach.addresses.clone() {
                PORTS.for_each(|port| self.try_place(SocketAddrV4::new(address, port)));
            }
        }
    }

    /// The other phones on this computer.
    fn look_here(&mut self) {
        let here = self.peers.iter().filter(|p| p.wire.remote().ip().is_loopback());
        let known: HashSet<u16> = here.filter_map(Peer::port).chain(self.port()).collect();
        self.silent = false;
        for port in PORTS.filter(|p| !known.contains(p)) {
            match TcpStream::connect_timeout(&(Network::here().address, port).into(), DIAL_HERE) {
                Ok(stream) => self.add(stream, true),
                Err(e) => self.silent |= e.kind() == io::ErrorKind::TimedOut,
            }
        }
    }

    /// Somebody says that a phone is there. It may be wrong, or meant to mislead: a stranger can
    /// send an old call again, under another address. So a phone only knocks at the ports of
    /// other phones in its network, and whoever answers must know the key.
    fn heard_of(&mut self, id: Id, at: SocketAddrV4) {
        let near = self.doors.iter().any(|d| d.0.network != Network::here() && d.0.network.contains(*at.ip()));
        // the phones on this computer are found without the network
        let here = self.doors.iter().any(|d| d.0.network.address == *at.ip());
        let known = id == self.id || self.peers.iter().any(|p| p.hello.as_ref().is_some_and(|h| h.id == id));
        if near && !here && !known && PORTS.contains(&at.port()) {
            self.try_place(at);
        }
    }

    fn try_place(&mut self, at: SocketAddrV4) {
        let now = Instant::now();
        let until = now + 3 * CALL;
        if self.places.len() < PLACES || self.places.contains_key(&at) {
            self.places.entry(at).or_insert(Place { next: now, until }).until = until;
        }
    }

    /// Connect to the places that are due.
    fn dial(&mut self) {
        for (_, thread) in self.dialling.extract_if(.., |d| d.1.is_finished()).collect::<Vec<_>>() {
            if let Some(stream) = thread.join().ok().flatten() {
                self.add(stream, true);
            }
        }
        let now = Instant::now();
        self.places.retain(|_, p| p.until > now);
        // Who waits longest is first, or addresses where nobody is would take all the threads.
        let mut due: Vec<_> = self.places.iter_mut().filter(|p| p.1.next <= now).collect();
        due.sort_by_key(|p| p.1.next);
        for (&at, place) in due {
            let there = |p: &Peer| p.wire.remote().ip() == at.ip() && p.port() == Some(at.port());
            let busy = self.dialling.iter().any(|d| d.0 == at) || self.peers.iter().any(there);
            if !busy && self.dialling.len() < DIALLING {
                place.next = now + RETRY;
                if !leads(self.doors.iter().map(|d| d.0.network).filter(|n| *n != Network::here()), *at.ip()) {
                    continue;
                }
                let thread = std::thread::Builder::new().name("nemu-dial".into());
                let dial = move || TcpStream::connect_timeout(&at.into(), DIAL).ok();
                self.dialling.extend(thread.spawn(dial).ok().map(|thread| (at, thread)));
            }
        }
    }

    /// The phones that this one knows in its networks, and where they are. A member that hears
    /// no broadcasts learns from this of the ones that it does not know yet.
    fn others(&self) -> Vec<(Id, SocketAddrV4)> {
        let known = |p: &Peer| {
            let hello = p.hello.as_ref()?;
            Some((hello.id, SocketAddrV4::new(*p.wire.remote().ip(), hello.port)))
        };
        self.peers.iter().filter_map(known).filter(|o| !o.1.ip().is_loopback()).collect()
    }

    fn add(&mut self, stream: TcpStream, dialled: bool) {
        let Ok(wire) = Wire::new(stream, dialled, Purpose::Group, &self.key.0) else { return };
        let wire = wire.only_new(&self.seen);
        let now = Instant::now();
        let peer =
            Peer {
                wire,
                since: now,
                dialled,
                hello: None,
                greeted: false,
                replaced: false,
                state: None,
                status: Status::default(),
                told: None,
                phones: Vec::new(),
                told_phones: None,
                others: HashSet::new(),
                addresses: Vec::new(),
                told_addresses: Vec::new(),
                heard: now,
                spoke: now,
            };
        self.peers.push(peer);
    }

    /// Take the messages of a peer. `None`: the connection is over.
    fn hear(&mut self, i: usize, budget: &mut Budget, bluetooth: &mut Controller, now: Time) -> Option<()> {
        let peer = &mut self.peers[i];
        // the network that this connection goes through, if it is still there
        let own = *peer.wire.local().ip();
        let here = Network::here();
        let through = |n: Network| if n == here { own.is_loopback() } else { n.address == own };
        let port = self.doors.iter().find(|d| through(d.0.network))?.0.port;
        // who connects must also say something
        if peer.replaced || peer.hello.is_none() && peer.since.elapsed() > 2 * PATIENCE {
            return None;
        }
        let messages = peer.wire.poll(budget).ok()?;
        if peer.wire.is_open() && !peer.greeted {
            peer.greeted = true;
            peer.say(&Message::Hello { id: self.id, port, started: self.started, names: self.names.clone() });
        }
        if !messages.is_empty() {
            peer.heard = Instant::now();
        } else if peer.heard.elapsed() > LOST {
            return None;
        }
        for message in messages {
            let peer = &mut self.peers[i];
            match (Message::read(&message)?, &peer.state) {
                (Message::Hello { id, port, started, names }, _) if peer.hello.is_none() => {
                    peer.hello = Some(Hello { id, port, started, names });
                    if self.peers.iter().filter(|p| p.hello.is_some()).count() > PHONES {
                        return None;
                    }
                    self.only_one(i)?;
                }
                (Message::State(state), _) if peer.hello.is_some() => {
                    let same = |p: &Peer| p.state.as_ref().is_some_and(|s| s.address == state.address);
                    // Another phone has this address already, so this one is not that phone.
                    if self.peers.iter().enumerate().any(|(j, p)| j != i && same(p)) {
                        return None;
                    }
                    let peer = &mut self.peers[i];
                    let old = peer.state.as_ref().map(|s| s.address).filter(|a| *a != state.address);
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
                (Message::Directory(mut phones, first), _) if peer.hello.is_some() => {
                    let device = peer.hello.as_ref().unwrap().names.device.clone();
                    phones.iter_mut().for_each(|p| p.device = device.clone());
                    if first {
                        peer.phones.clear();
                    }
                    if peer.phones.len() + phones.len() <= SAVED {
                        peer.phones.extend(phones);
                    }
                }
                (Message::Text(packet), _) if peer.hello.is_some() => {
                    let from = peer.phones.iter().any(|p| p.id == packet.from);
                    let to = self.directory.iter().any(|p| p.id == packet.to);
                    if from && to && self.texts.len() < TEXTS {
                        let device = peer.hello.as_ref().unwrap().names.device.clone();
                        self.texts.push(TextEvent::Message { device, packet });
                    }
                }
                (Message::Accepted { id, to }, _) => {
                    if self.directory.iter().any(|p| p.id == to) && self.texts.len() < TEXTS {
                        self.texts.push(TextEvent::Accepted(id));
                    }
                }
                (Message::Air(_), Some(state)) if state.address == bluetooth.state().address => {}
                (Message::Air(message), Some(state)) => bluetooth.from_air(now, state.address, message),
                (Message::Light(speed, bytes), _) => {
                    if speed == self.light && self.seen_light.len() + bytes.len() <= LIGHT {
                        self.seen_light.extend(bytes);
                    }
                }
                (Message::Alive, _) => {}
                (Message::Addresses(addresses), _) => {
                    peer.addresses = addresses.into_iter().filter(|a| local(*a) && !a.is_loopback()).collect();
                }
                (Message::Others(others), _) if peer.hello.is_some() => {
                    others.into_iter().for_each(|(id, at)| self.heard_of(id, at));
                }
                _ => return None,
            }
        }
        Some(())
    }

    /// Two connections may lead to the same phone: both sides dialled, or two networks do. If
    /// one side dialled both, it drops the second. Otherwise the one that the lower id dialled
    /// stays; both sides come to the same result. `None`: it is not this one.
    ///
    /// Only a connection that is new itself is replaced, and so none that carries a Bluetooth link,
    /// because the new one could be from another member. Both sides decide this by about the
    /// same clock, and a call waits for that long.
    fn only_one(&mut self, new: usize) -> Option<()> {
        let id = self.peers[new].hello.as_ref()?.id;
        if id == self.id {
            return None;
        }
        let other = (0..self.peers.len()).find(|&i| i != new && self.peers[i].hello.as_ref().is_some_and(|h| h.id == id));
        let Some(other) = other else { return Some(()) };
        if self.peers[new].dialled == self.peers[other].dialled {
            return (!self.peers[new].dialled).then_some(());
        }
        if self.peers[new].dialled != (self.id < id) {
            return None;
        }
        let old = &self.peers[other];
        if old.since.elapsed() >= SETTLED {
            return None;
        }
        // It stays in the list until the loop in `step` comes to it.
        self.peers[new].state = self.peers[other].state.take();
        self.peers[new].status = std::mem::take(&mut self.peers[other].status);
        self.peers[new].phones = std::mem::take(&mut self.peers[other].phones);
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

impl Peer {
    /// Where the phone listens, if that is known.
    fn port(&self) -> Option<u16> {
        self.hello.as_ref().map(|h| h.port).or(self.dialled.then_some(self.wire.remote().port()))
    }

    fn say(&mut self, message: &Message) {
        self.wire.send(&message.write());
        self.spoke = Instant::now();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Message {
    Hello { id: Id, port: u16, started: u64, names: Names },
    State(State),
    Air(Air),
    Alive,
    Status(Status),
    /// See [`Participant::others`].
    Others(Vec<(Id, SocketAddrV4)>),
    /// See [`Member::addresses`].
    Addresses(Vec<Ipv4Addr>),
    Directory(Vec<PhoneEntry>, bool),
    Text(TextPacket),
    Accepted { id: [u8; 16], to: [u8; 16] },
    /// Infrared light at this speed.
    Light(u32, Vec<u8>),
}

impl Message {
    fn write(&self) -> Vec<u8> {
        match self {
            Message::Hello { id, port, started, names } => {
                let names = [&names.phone, &names.model, &names.device].map(|n| n.as_str()).join("\0");
                [&[0], &id[..], &port.to_be_bytes(), &started.to_be_bytes(), names.as_bytes()].concat()
            }
            Message::State(s) => {
                let codes = s.access_codes.as_flattened();
                let fixed = [&[1], &s.address[..], &s.class, &[s.connectable.into(), s.access_codes.len() as u8]];
                [&fixed.concat(), codes, &s.name].concat()
            }
            Message::Air(Air::Page { secure }) => vec![2, (*secure).into()],
            Message::Air(Air::Answer { status, secure }) => vec![3, *status, (*secure).into()],
            Message::Air(Air::Hangup { reason }) => vec![4, *reason],
            Message::Air(Air::Data { flags, bytes }) => [&[5, *flags], &bytes[..]].concat(),
            Message::Air(Air::Delivered { count }) => [&[6][..], &count.to_be_bytes()].concat(),
            Message::Air(Air::Pin(pin)) => [&[10], &pin[..]].concat(),
            Message::Air(Air::Paired(key)) => [&[11], &key[..]].concat(),
            Message::Air(Air::Proof(key)) => [&[12], &key[..]].concat(),
            Message::Air(Air::Authenticated { status }) => vec![13, *status],
            Message::Air(Air::Encrypted(on)) => vec![14, (*on).into()],
            Message::Alive => vec![7],
            // The light is less than an address, so a Nemu that does not know it overlooks it.
            Message::Status(s) => {
                let light = Some(s.light.to_be_bytes()).filter(|_| s.light != 0 && s.links.len() < LINKS);
                [&[8, s.paused.into()], s.links.as_flattened(), light.as_slice().as_flattened()].concat()
            }
            Message::Addresses(all) => [vec![15], all.iter().flat_map(Ipv4Addr::octets).collect()].concat(),
            Message::Others(others) => {
                let one = |(id, at): &(Id, SocketAddrV4)| [&id[..], &at.ip().octets(), &at.port().to_be_bytes()].concat();
                [vec![9], others.iter().flat_map(one).collect()].concat()
            }
            Message::Directory(phones, first) => {
                let one = |p: &PhoneEntry| [&p.id[..], p.number.as_bytes(), &[p.name.len() as u8], p.name.as_bytes()].concat();
                [vec![16, phones.len() as u8, u8::from(*first)], phones.iter().flat_map(one).collect()].concat()
            }
            Message::Text(packet) => [&[17], &packet.id[..], &packet.from[..], &packet.to[..], &packet.body[..]].concat(),
            Message::Accepted { id, to } => [&[18], &id[..], &to[..]].concat(),
            Message::Light(speed, bytes) => [&[19], &speed.to_be_bytes()[..], bytes].concat(),
        }
    }

    /// `None` if it makes no sense.
    fn read(message: &[u8]) -> Option<Self> {
        let (&kind, rest) = message.split_first()?;
        Some(match (kind, rest) {
            (0, rest) => {
                let (&id, rest) = rest.split_first_chunk()?;
                let (&port, rest) = rest.split_first_chunk()?;
                let (&started, names) = rest.split_first_chunk()?;
                let mut names = names.splitn(3, |&b| b == 0).map(tidy);
                let names = Names { phone: names.next()?, model: names.next()?, device: names.next()? };
                Message::Hello { id, port: u16::from_be_bytes(port), started: u64::from_be_bytes(started), names }
            }
            (1, rest) => {
                let (&address, rest) = rest.split_first_chunk()?;
                let (&class, rest) = rest.split_first_chunk()?;
                let (&[connectable, codes_count], rest) = rest.split_first_chunk()?;
                let (codes, name) = rest.split_at_checked(3 * usize::from(codes_count))?;
                if usize::from(codes_count) > CODES {
                    return None;
                }
                // a name is at most this long in HCI
                let name = name.get(..name.len().min(248))?.to_vec();
                let access_codes = codes.as_chunks().0.to_vec();
                Message::State(State { address, class, name, connectable: connectable != 0, access_codes })
            }
            (2, &[secure]) => Message::Air(Air::Page { secure: secure != 0 }),
            (3, &[status, secure]) => Message::Air(Air::Answer { status, secure: secure != 0 }),
            (4, &[reason]) => Message::Air(Air::Hangup { reason }),
            (5, [flags @ 0..=15, bytes @ ..]) => Message::Air(Air::Data { flags: *flags, bytes: bytes.to_vec() }),
            (6, &[a, b]) => Message::Air(Air::Delivered { count: u16::from_be_bytes([a, b]) }),
            (10, pin) if pin.len() <= 16 => Message::Air(Air::Pin(pin.to_vec())),
            (11, key) => Message::Air(Air::Paired(key.try_into().ok()?)),
            (12, key) => Message::Air(Air::Proof(key.try_into().ok()?)),
            (13, &[status]) => Message::Air(Air::Authenticated { status }),
            (14, &[on]) => Message::Air(Air::Encrypted(on != 0)),
            (7, []) => Message::Alive,
            (8, [paused, links @ ..]) if links.len() <= LINKS * size_of::<Address>() => {
                let (links, light) = links.as_chunks();
                let light = light.try_into().map_or(0, u32::from_be_bytes);
                Message::Status(Status { paused: *paused != 0, links: links.to_vec(), light })
            }
            (15, all) if all.len() <= ADDRESSES * 4 => {
                Message::Addresses(all.as_chunks::<4>().0.iter().map(|a| (*a).into()).collect())
            }
            (9, others) if others.len() <= PHONES * 14 => {
                let one = |&[a, b, c, d, e, f, g, h, i, j, k, l, m, n]: &[u8; 14]| {
                    let at = SocketAddrV4::new([i, j, k, l].into(), u16::from_be_bytes([m, n]));
                    ([a, b, c, d, e, f, g, h], at)
                };
                Message::Others(others.as_chunks().0.iter().map(one).collect())
            }
            (16, rest) if rest.len() >= 2 && usize::from(rest[0]) <= DIRECTORY => {
                let (&count, rest) = rest.split_first()?;
                let (&first, mut rest) = rest.split_first()?;
                let mut phones = Vec::new();
                for _ in 0..count {
                    let (&id, after) = rest.split_first_chunk()?;
                    let (number, after) = after.split_at_checked(6)?;
                    let number = std::str::from_utf8(number).ok()?;
                    if number.bytes().any(|c| !c.is_ascii_digit()) || !(b'2'..=b'8').contains(&number.as_bytes()[0]) {
                        return None;
                    }
                    let (&length, after) = after.split_first()?;
                    let (name, after) = after.split_at_checked(length.into())?;
                    phones.push(PhoneEntry { id, name: tidy(name), number: number.into(), device: String::new() });
                    rest = after;
                }
                if !rest.is_empty() {
                    return None;
                }
                Message::Directory(phones, first != 0)
            }
            (17, rest) if (48..=48 + TEXT).contains(&rest.len()) => {
                let (&id, rest) = rest.split_first_chunk()?;
                let (&from, rest) = rest.split_first_chunk()?;
                let (&to, body) = rest.split_first_chunk()?;
                Message::Text(TextPacket { id, from, to, body: body.to_vec() })
            }
            (18, rest) if rest.len() == 32 => {
                let (&id, rest) = rest.split_first_chunk()?;
                let (&to, _) = rest.split_first_chunk()?;
                Message::Accepted { id, to }
            }
            (19, rest) if rest.len() <= 4 + LIGHT => {
                let (&speed, bytes) = rest.split_first_chunk()?;
                Message::Light(u32::from_be_bytes(speed), bytes.to_vec())
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const B: Address = [2, 0, 0, 0, 0, 2];

    fn phone(address: Address) -> Controller {
        let mut bluetooth = Controller::default();
        bluetooth.set_address(address);
        bluetooth.from_phone(0, &[1, 0x1A, 0x0C, 1, 3]);
        bluetooth
    }

    /// A member that says what it likes. It listens on a port in the network 127.0.0.0/8 that
    /// nobody dials.
    fn member(a: &mut Participant, bluetooth: &mut Controller, id: Id, address: Address) -> Wire {
        let stream = TcpStream::connect((Network::here().address, a.port().unwrap())).unwrap();
        let mut wire = Wire::new(stream, true, Purpose::Group, &a.key.0).unwrap();
        while !wire.is_open() {
            a.step(bluetooth, 0);
            wire.poll(&mut Budget::new()).unwrap();
        }
        wire.send(&Message::Hello { id, port: 1, started: u64::MAX, names: Names::default() }.write());
        wire.send(&Message::State(State { address, connectable: true, ..State::default() }).write());
        wire.flush().unwrap();
        for _ in 0..20 {
            a.step(bluetooth, 0);
            std::thread::sleep(Duration::from_millis(1));
        }
        wire
    }

    /// Everything that comes until the connection ends or is quiet.
    fn heard(wire: &mut Wire, a: &mut Participant, bluetooth: &mut Controller) -> (Vec<Message>, bool) {
        let mut messages = Vec::new();
        for _ in 0..50 {
            a.step(bluetooth, 0);
            match wire.poll(&mut Budget::new()) {
                Ok(new) => messages.extend(new.iter().map(|m| Message::read(m).unwrap())),
                Err(_) => return (messages, false),
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        (messages, true)
    }

    /// The third review: another member says that it has the address of a phone that is there.
    #[test]
    fn nobody_takes_the_link_of_another_phone() {
        let mut bluetooth = phone([1, 0, 0, 0, 0, 2]);
        let mut a = Participant::new(Key::random(), Names::default());
        a.step(&mut bluetooth, 0);
        let mut b = member(&mut a, &mut bluetooth, [2; 8], B);
        // with an id of its own, and with that of the real one
        for id in [[3; 8], [2; 8]] {
            let mut other = member(&mut a, &mut bluetooth, id, B);
            other.send(&Message::Air(Air::Page { secure: false }).write());
            let _ = other.flush();
            assert!(!heard(&mut other, &mut a, &mut bluetooth).1, "refused");
            assert_eq!(bluetooth.links().count(), 0);
        }
        // the real one still gets the call, with the PIN that belongs to it
        a.peers.iter_mut().for_each(|p| p.since -= SETTLED);
        bluetooth.from_phone(0, &[&[1, 0x05, 0x04, 13], &B[..], &[0x18, 0xCC, 1, 0, 0, 0, 1]].concat());
        let (messages, there) = heard(&mut b, &mut a, &mut bluetooth);
        assert!(there && messages.contains(&Message::Air(Air::Page { secure: false })), "{messages:?}");
        // nor can somebody say to be this phone itself
        let mut own = member(&mut a, &mut bluetooth, [4; 8], [1, 0, 0, 0, 0, 2]);
        own.send(&Message::Air(Air::Page { secure: false }).write());
        own.flush().unwrap();
        heard(&mut own, &mut a, &mut bluetooth);
        assert_eq!(bluetooth.links().collect::<Vec<_>>(), [B]);
    }

    /// A member on another device says that it has this phone's own address, and was there first.
    #[test]
    fn nobody_elsewhere_sends_this_phone_away() {
        let own = [1, 0, 0, 0, 0, 2];
        for here in [true, false] {
            let mut bluetooth = phone(own);
            let mut a = Participant::new(Key::random(), Names::default());
            a.step(&mut bluetooth, 0);
            let mut b = member(&mut a, &mut bluetooth, [2; 8], B);
            let _other = member(&mut a, &mut bluetooth, [0; 8], own);
            let other = a.peers.iter_mut().find(|p| p.hello.as_ref().is_some_and(|h| h.id == [0; 8])).unwrap();
            other.hello.as_mut().unwrap().started = 0;
            if !here {
                other.wire.pretend_from([192, 168, 1, 7].into());
            }
            let told = heard(&mut b, &mut a, &mut bluetooth).0;
            assert_eq!(told.contains(&Message::State(State::default())), here);
            let seen = (a.same_address(own).is_some(), a.same_address_elsewhere(own).is_some());
            assert_eq!(seen, (here, !here));
            assert_eq!(a.members(&bluetooth).count(), 1, "only b");
        }
    }

    /// A connection that can carry a link is not replaced, whoever has the same id.
    #[test]
    fn a_link_stays_with_its_connection() {
        for settled in [false, true] {
            let mut bluetooth = phone([1, 0, 0, 0, 0, 2]);
            let mut a = Participant::new(Key::random(), Names::default());
            a.step(&mut bluetooth, 0);
            let id = [0xFF; 8]; // higher than any other, so what this phone dialled would stay
            let _b = member(&mut a, &mut bluetooth, id, B);
            let first = a.peers.iter().position(|p| p.state.is_some()).unwrap();
            a.peers[first].dialled = false;
            a.peers[first].since = Instant::now() - if settled { SETTLED } else { Duration::ZERO };
            let other = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            a.add(TcpStream::connect(other.local_addr().unwrap()).unwrap(), true);
            let new = a.peers.len() - 1;
            a.peers[new].hello = Some(Hello { id, port: 1, started: 0, names: Names::default() });
            assert_eq!(a.only_one(new).is_none(), settled);
            assert_eq!(a.peers[first].replaced, !settled);
        }
    }

    /// Many members that never stop talking: each step takes a part, and nobody waits long.
    #[test]
    fn a_flood_does_not_stop_the_phone() {
        let mut bluetooth = phone([1, 0, 0, 0, 0, 2]);
        let mut a = Participant::new(Key::random(), Names::default());
        a.step(&mut bluetooth, 0);
        let mut floods: Vec<_> = (10..30).map(|n| member(&mut a, &mut bluetooth, [n; 8], [n, 0, 0, 0, 0, 2])).collect();
        let mut b = member(&mut a, &mut bluetooth, [2; 8], B);
        for wire in &mut floods {
            (0..5000).for_each(|_| wire.send(&Message::Alive.write()));
            wire.flush().unwrap();
        }
        std::thread::sleep(Duration::from_millis(20));
        b.send(&Message::Status(Status { paused: true, ..Status::default() }).write());
        b.flush().unwrap();
        let mut steps = 0;
        while !a.members(&bluetooth).any(|m| m.paused) {
            let before: usize = a.peers.iter().map(|p| p.wire.taken()).sum();
            a.step(&mut bluetooth, 0);
            let after: usize = a.peers.iter().map(|p| p.wire.taken()).sum();
            assert!(after - before < 1000, "{} messages in one step", after - before);
            steps += 1;
        }
        assert!(steps <= 4, "{steps}");
    }

    #[test]
    fn lists_are_short() {
        let status = |n| Message::Status(Status { links: vec![[1; 6]; n], ..Status::default() }).write();
        let others = |n| Message::Others(vec![([1; 8], "10.0.0.1:28470".parse().unwrap()); n]).write();
        let state = |n| Message::State(State { access_codes: vec![[1; 3]; n], ..State::default() }).write();
        let addresses = |n| Message::Addresses(vec![[10, 0, 0, 1].into(); n]).write();
        let directory = |n| Message::Directory(vec![PhoneEntry { id: [1; 16], number: "234567".into(), ..Default::default() }; n], true).write();
        let text = |n| Message::Text(TextPacket { id: [1; 16], from: [2; 16], to: [3; 16], body: vec![0; n] }).write();
        assert!(Message::read(&addresses(ADDRESSES)).is_some() && Message::read(&addresses(ADDRESSES + 1)).is_none());
        assert!(Message::read(&directory(DIRECTORY)).is_some() && Message::read(&directory(DIRECTORY + 1)).is_none());
        assert!(Message::read(&text(TEXT)).is_some() && Message::read(&text(TEXT + 1)).is_none());
        for (good, bad) in [(status(LINKS), status(LINKS + 1)), (others(PHONES), others(PHONES + 1)), (state(CODES), state(CODES + 1))] {
            assert!(Message::read(&good).is_some() && Message::read(&bad).is_none());
        }
    }

    #[test]
    fn a_call_cannot_send_a_phone_anywhere() {
        let mut a = Participant::new(Key::random(), Names::default());
        let network = Network { address: [127, 0, 0, 10].into(), prefix: 24, vpn: false };
        a.doors.push((Door::open(network, [0]).unwrap(), None));
        for to in ["127.0.0.9:80", "127.0.0.9:28469", "127.0.0.9:28478", "127.0.1.9:28470", "127.0.0.10:28470"] {
            a.heard_of([1; 8], to.parse().unwrap());
            assert!(a.places.is_empty(), "{to}");
        }
        a.heard_of([1; 8], "127.0.0.9:28477".parse().unwrap());
        assert_eq!(a.places.len(), 1);
    }

    #[test]
    fn messages_survive_the_way() {
        let state = State {
            address: [1, 2, 3, 4, 5, 6],
            class: [4, 2, 0x5A],
            name: b"Nokia 2700 classic".to_vec(),
            connectable: true,
            access_codes: vec![[0, 0x8B, 0x9E], [0x33, 0x8B, 0x9E]],
        };
        let names = || Names { phone: "Anna's phone".into(), model: "Nokia 2700 classic".into(), device: "Pixel 9".into() };
        for message in [
            Message::Hello { id: [7; 8], port: 28471, started: 123_456, names: names() },
            Message::State(state),
            Message::State(State::default()),
            Message::Air(Air::Page { secure: true }),
            Message::Air(Air::Answer { status: 4, secure: false }),
            Message::Air(Air::Hangup { reason: 0x13 }),
            Message::Air(Air::Data { flags: 2, bytes: vec![0; 1021] }),
            Message::Air(Air::Delivered { count: 300 }),
            Message::Air(Air::Pin(b"1234".to_vec())),
            Message::Air(Air::Paired([5; 16])),
            Message::Air(Air::Proof([6; 16])),
            Message::Air(Air::Authenticated { status: 5 }),
            Message::Air(Air::Encrypted(true)),
            Message::Alive,
            Message::Addresses(vec![[10, 0, 0, 1].into(), [100, 64, 0, 7].into()]),
            Message::Status(Status { paused: true, links: vec![[1; 6], [2; 6]], light: 0 }),
            Message::Status(Status { paused: false, links: vec![[1; 6]], light: 115_200 }),
            Message::Light(9600, vec![0xC0, 1, 0xC1]),
            Message::Others(vec![([3; 8], "192.168.1.20:28470".parse().unwrap()), ([4; 8], "10.0.0.1:1".parse().unwrap())]),
            Message::Directory(vec![PhoneEntry { id: [3; 16], name: "Anna".into(), number: "234567".into(), device: String::new() }], true),
            Message::Text(TextPacket { id: [4; 16], from: [3; 16], to: [5; 16], body: b"message".to_vec() }),
            Message::Accepted { id: [4; 16], to: [3; 16] },
        ] {
            let written = message.write();
            assert_eq!(Message::read(&written), Some(message));
            for len in 0..written.len().min(20) {
                Message::read(&written[..len]); // does not panic
            }
        }
    }

    /// Changed messages of every kind, and what the controller makes of them.
    #[test]
    fn nothing_that_a_member_sends_ends_the_phone() {
        let state = State { address: B, name: b"b".to_vec(), connectable: true, access_codes: vec![[1; 3]; 2], ..State::default() };
        let valid = [
            Message::Hello { id: [7; 8], port: 28471, started: u64::MAX, names: Names::default() },
            Message::State(state.clone()),
            Message::Status(Status { paused: true, links: vec![B; 2], light: 9600 }),
            Message::Light(9600, vec![7; 20]),
            Message::Others(vec![([3; 8], "192.168.1.20:28470".parse().unwrap()); 2]),
            Message::Addresses(vec![[100, 64, 0, 7].into(); 2]),
            Message::Air(Air::Page { secure: true }),
            Message::Air(Air::Answer { status: 0, secure: false }),
            Message::Air(Air::Data { flags: 2, bytes: vec![0; 20] }),
            Message::Air(Air::Delivered { count: 300 }),
            Message::Air(Air::Pin(b"1234".to_vec())),
            Message::Air(Air::Paired([5; 16])),
            Message::Directory(vec![PhoneEntry { id: [3; 16], name: "Anna".into(), number: "234567".into(), device: String::new() }], true),
            Message::Text(TextPacket { id: [4; 16], from: [3; 16], to: [5; 16], body: vec![7; 100] }),
            Message::Accepted { id: [4; 16], to: [3; 16] },
        ].map(|m| m.write());
        let mut seed = 1u64;
        let mut random = |below: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % below
        };
        let mut bluetooth = phone([1, 0, 0, 0, 0, 2]);
        bluetooth.in_range(state);
        for now in 0..200_000 {
            let mut message = valid[random(valid.len())].clone();
            for _ in 0..random(4) {
                let at = random(message.len().max(1));
                match random(4) {
                    0 => message.truncate(at),
                    1 => message.extend(vec![at as u8; random(600)]),
                    _ => message.iter_mut().skip(at).take(1).for_each(|b| *b = random(256) as u8),
                }
            }
            match Message::read(&message) {
                Some(Message::Air(air)) => bluetooth.from_air(now * 1000, B, air),
                Some(Message::State(state)) => {
                    bluetooth.from_phone(now * 1000, &[&[1, 0x19, 0x04, 10], &state.address[..], &[0; 4]].concat());
                    bluetooth.in_range(state);
                }
                _ => {}
            }
            if random(8) == 0 {
                bluetooth.from_phone(now * 1000, &[&[1, 0x09, 0x04, 7], &B[..], &[0]].concat());
            }
            while bluetooth.to_phone(now * 1000).is_some() {}
            while bluetooth.to_air().is_some() {}
        }
    }

    /// Addresses where nobody is do not keep others from being tried.
    #[test]
    fn every_place_gets_its_turn() {
        let network = Network { address: [127, 0, 0, 1].into(), prefix: 24, vpn: false };
        let mut a = Participant::new(Key::random(), Names::default());
        a.doors.push((Door::open(network, [0]).unwrap(), None));
        let places: Vec<_> = (10..18).flat_map(|n| PORTS.map(move |p| SocketAddrV4::new([127, 0, 0, n].into(), p))).collect();
        places.iter().for_each(|&at| a.try_place(at));
        let mut tried = HashSet::new();
        for _ in 0..8 {
            a.dial();
            tried.extend(a.dialling.iter().map(|d| d.0));
            // as if that had taken until all are due again
            while a.dialling.iter().any(|d| !d.1.is_finished()) {}
            a.dialling.clear();
            // On macOS an address that nobody has takes all of DIAL, which must not use up their time.
            a.places.values_mut().for_each(|p| (p.next, p.until) = (p.next - RETRY, p.until + DIAL));
        }
        assert_eq!(tried.len(), places.len());
        a.heard_of([1; 8], "127.0.0.99:28470".parse().unwrap());
        assert_eq!(a.places.len(), places.len() + 1, "there is room for one that calls");
    }

    /// An address that the user has entered is for the networks that he has allowed.
    #[test]
    fn nothing_is_dialled_outside_the_networks() {
        for (networks, dials) in [(vec![], false), (vec![Network { address: [127, 0, 0, 1].into(), prefix: 8, vpn: false }], true)] {
            let mut a = Participant::new(Key::random(), Names::default());
            for network in networks {
                a.doors.push((Door::open(network, [0]).unwrap(), None));
            }
            a.try_place("127.0.0.9:28470".parse().unwrap());
            a.dial();
            assert_eq!(!a.dialling.is_empty(), dials);
        }
    }
}
