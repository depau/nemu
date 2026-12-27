//! How a device joins a group. One device shows an [`Invitation`], as a QR code or as a link;
//! the other one takes it with [`Joining`]. It does not matter which of them has the group: if
//! only the second one has, the first one joins. If neither has, both get a new one.
//!
//! The invitation holds a secret for one use within [`VALID`]. So an old picture of it is
//! worthless, and nobody can guess anything on the network.
//!
//! A link sent through a chat may be read there, so somebody else may use it first, under any
//! name. Therefore the one who shows it must agree to the other device, and both show the same
//! number then, which is another one for each connection. If two devices come with the secret,
//! nobody joins.
//!
//! Somebody who has read the link and also controls the network could stand between the two
//! devices, with a connection to each. The numbers are then different, and that one cannot
//! search for keys that make them the same: the number depends on a random value of either
//! device, and the guest has to commit to its own before it sees the other one, but shows it
//! only afterwards. So one guess in a million remains, and any error ends the invitation:
//!
//! | From | Message |
//! |---|---|
//! | guest | [`NAME`], whether it has a group, the hash of its random value, its name |
//! | host | [`NAME`], whether it has a group, its random value, its name |
//! | guest | [`REVEAL`], its random value. Only now both sides know the number |
//! | both, in any order | [`AGREED`] or [`REFUSED`]; the host also [`EXPIRED`] |
//! | whose key counts | [`KEY`], when both have agreed |
//!
//! The key of the host counts, unless only the guest has a group. Both users have to agree,
//! because each protects only his own device: from giving its key to a stranger, and from joining
//! one, who would say yes to any number.
//!
//! Whatever else comes, or comes at another time, ends the invitation too.

use std::net::{Ipv4Addr, SocketAddrV4, TcpStream};
use std::str::FromStr;
use std::time::{Duration, Instant};

use crate::network::{leads, local, make_room, way, Door, Network};
use crate::wire::{hash, Broken, Budget, Purpose, Seen, Wire};
use crate::{random, tidy, Key};

const VALID: Duration = Duration::from_secs(300);
/// How long the user may take to compare the numbers.
const DECIDE: Duration = Duration::from_secs(120);
/// How long the other device may take for what it does by itself, or to say that time is up.
const PATIENCE: Duration = Duration::from_secs(10);
/// So often in a row must a device claim to have another version. One could be a forgery.
const SURE: u32 = 5;
/// For one attempt to reach one address.
const DIAL: Duration = Duration::from_secs(3);
const RETRY: Duration = Duration::from_secs(2);
/// Addresses in a link. A device is in one or two networks.
const ADDRESSES: usize = 8;
/// The code is shown on the first of these ports that is free, and a link leads to no other one: it
/// may come from a stranger, and printers print whatever is sent to them.
const PORTS: std::ops::RangeInclusive<u16> = 28480..=28487;
const SCHEME: &str = "nemu://join/1/";

/// How an invitation goes, on either side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    /// Nobody has come yet, or nobody answers yet: a used invitation, a blocked network, or nemu
    /// is closed on the other device.
    Waiting,
    /// The device with this name is there. The users of both must say, with `answer`, whether
    /// both show the same number: six digits, with zeros in front.
    Met { name: String, check: u32 },
    /// Done. Before a device replaces its own group's key, it should ask its user.
    Joined(Key),
    Refused,
    /// Two devices know the secret, so somebody else has read the invitation. Nobody joins.
    Contested,
    /// The connection broke before the end.
    Lost,
    Expired,
    /// The other device has another version of nemu.
    OtherVersion,
    /// The way to the other device does not go through the given networks, but through the one in
    /// which this device has this address. Nothing was sent.
    NotAllowed(Ipv4Addr),
}

/// What the QR code and the link contain.
#[derive(Clone)]
struct Link {
    secret: [u8; 32],
    addresses: Vec<SocketAddrV4>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("this is not an invitation from nemu")]
pub struct LinkError;

impl std::fmt::Display for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(SCHEME)?;
        self.secret.iter().try_for_each(|b| write!(f, "{b:02x}"))?;
        self.addresses.iter().enumerate().try_for_each(|(i, a)| write!(f, "{}{a}", if i == 0 { "/" } else { "," }))
    }
}

impl FromStr for Link {
    type Err = LinkError;

    fn from_str(text: &str) -> Result<Self, LinkError> {
        let parse = || {
            let mut parts = text.trim().strip_prefix(SCHEME)?.split('/');
            let hex = parts.next()?.as_bytes().as_chunks::<2>();
            let digits = |pair: &[u8; 2]| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok();
            let secret = hex.0.iter().map(digits).collect::<Option<Vec<_>>>()?.try_into().ok()?;
            let addresses = parts.next()?.split(',').map(|a| a.parse().ok()).collect::<Option<Vec<SocketAddrV4>>>()?;
            // a link from somebody who means harm must not make this device knock anywhere else
            if addresses.len() > ADDRESSES || addresses.iter().any(|a| !local(*a.ip()) || !PORTS.contains(&a.port())) {
                return None;
            }
            (hex.1.is_empty() && parts.next().is_none()).then_some(Link { secret, addresses })
        };
        parse().ok_or(LinkError)
    }
}

// The messages, see the module's description.
const NAME: u8 = 0;
const AGREED: u8 = 1;
const REFUSED: u8 = 2;
const KEY: u8 = 3;
const REVEAL: u8 = 4;
const EXPIRED: u8 = 5;

fn commitment(guest: &[u8; 32]) -> [u8; 32] {
    hash(&[b"nemu invitation commitment", guest])
}

/// The number that both users compare.
fn check(wire: &Wire, guest: &[u8; 32], host: &[u8; 32]) -> u32 {
    let hash = hash(&[b"nemu invitation number", wire.hash(), guest, host]);
    (u64::from_be_bytes(*hash.first_chunk().expect("32 bytes")) % 1_000_000) as u32
}

/// What the users of both devices have said about the number.
struct Consent {
    own: bool,
    other: bool,
    /// The key that both are to have, if it is this device's.
    key: Option<Key>,
}

impl Consent {
    fn new(key: Option<Key>) -> Self {
        Consent { own: false, other: false, key }
    }

    /// This device's user has answered.
    fn answer(&mut self, agree: bool, wire: &mut Wire) -> Option<Progress> {
        if agree && self.own {
            return None;
        }
        self.own = agree;
        wire.send(&[if agree { AGREED } else { REFUSED }]);
        // an error shows up at the next `poll`
        let _ = wire.flush();
        if agree { self.give(wire) } else { Some(Progress::Refused) }
    }

    /// The other device has said this.
    fn take(&mut self, message: &[u8], wire: &mut Wire) -> Option<Progress> {
        match message {
            [AGREED] if !self.other => {
                self.other = true;
                self.give(wire)
            }
            [REFUSED] => Some(Progress::Refused),
            [EXPIRED] => Some(Progress::Expired),
            [KEY, key @ ..] if self.own && self.other && self.key.is_none() => {
                Some(key.try_into().map_or(Progress::Lost, |k| Progress::Joined(Key(k))))
            }
            _ => Some(Progress::Lost),
        }
    }

    /// Both have agreed: then the other device gets the key, if it is to have this one's.
    fn give(&self, wire: &mut Wire) -> Option<Progress> {
        let key = self.key.as_ref().filter(|_| self.own && self.other)?;
        wire.send(&[&[KEY], &key.0[..]].concat());
        Some(wire.flush().map_or(Progress::Lost, |()| Progress::Joined(key.clone())))
    }
}

/// The side that shows the invitation. Dropping it ends the invitation.
pub struct Invitation {
    name: String,
    group: Option<Key>,
    link: Link,
    until: Instant,
    doors: Vec<Door>,
    unproved: Vec<Wire>,
    seen: Seen,
    /// The first device that knew the secret.
    guest: Option<Guest>,
    end: Option<Progress>,
}

struct Guest {
    wire: Wire,
    /// This device's random value, for the number.
    random: [u8; 32],
    name: String,
    consent: Consent,
    stage: Stage,
    since: Instant,
}

/// What the guest has to do next.
#[derive(Clone, Copy)]
enum Stage {
    /// Show the random value to this commitment.
    Reveal([u8; 32]),
    /// Its user and this device's compare this number.
    Compare(u32),
}

impl Invitation {
    /// `networks` are those in which the other device may be; without any, only this computer.
    /// `group` is the key of this device's group, if it has one, and `name` what the other
    /// device shows.
    pub fn new(networks: &[Network], group: Option<Key>, name: &str) -> std::io::Result<Self> {
        let doors = usable(networks).into_iter().map(|n| Door::open(n, PORTS)).collect::<Result<Vec<_>, _>>()?;
        let link = Link {
            secret: random(),
            addresses: doors.iter().map(|d| SocketAddrV4::new(d.network.address, d.port)).collect(),
        };
        let until = Instant::now() + VALID;
        Ok(Invitation { name: name.into(), group, link, until, doors, unproved: vec![], seen: Seen::default(), guest: None, end: None })
    }

    /// Nobody can come any more.
    pub fn close(&mut self) {
        (self.end, self.guest) = (Some(Progress::Expired), None);
        self.doors.clear();
        self.unproved.clear();
    }

    /// For the QR code and to send.
    pub fn link(&self) -> String {
        self.link.to_string()
    }

    /// The addresses of this device and the guest's in the network that it came through.
    pub fn ends(&self) -> Option<(Ipv4Addr, Ipv4Addr)> {
        self.guest.as_ref().map(|g| (*g.wire.local().ip(), *g.wire.remote().ip()))
    }

    pub fn time_left(&self) -> Duration {
        self.until.saturating_duration_since(Instant::now())
    }

    /// Call it often while the invitation is shown, until the end.
    pub fn poll(&mut self) -> Progress {
        if self.end.is_none() {
            self.end = self.advance();
            if self.end.is_some() {
                self.doors.clear();
                self.unproved.clear();
            }
        }
        match (&self.end, &self.guest) {
            (Some(end), _) => end.clone(),
            (None, Some(Guest { name, stage: Stage::Compare(check), .. })) => {
                Progress::Met { name: name.clone(), check: *check }
            }
            _ => Progress::Waiting,
        }
    }

    /// The user's answer to [`Progress::Met`]. The other device's user has to agree too, before
    /// or after this.
    pub fn answer(&mut self, agree: bool) {
        let Some(guest) = self.guest.as_mut().filter(|_| self.end.is_none()) else { return };
        if let Stage::Compare(_) = guest.stage {
            self.end = guest.consent.answer(agree, &mut guest.wire);
        }
    }

    fn advance(&mut self) -> Option<Progress> {
        for door in &self.doors {
            for (stream, from) in door.accept() {
                let there: Vec<_> = self.unproved.iter().map(|w| *w.remote().ip()).collect();
                if let Some(i) = make_room(from, &there) {
                    self.unproved.remove(i);
                }
                let wire = Wire::new(stream, false, Purpose::Invitation, &self.link.secret);
                self.unproved.extend(wire.map(|w| w.only_new(&self.seen)));
            }
        }
        let mut budget = Budget::new();
        for mut wire in std::mem::take(&mut self.unproved) {
            if budget.is_empty() {
                self.unproved.push(wire); // next time
                continue;
            }
            let messages = match budget.share(|share| wire.poll(share)) {
                Ok(messages) => messages,
                Err(_) => continue,
            };
            let Some((first, more)) = messages.split_first() else {
                self.unproved.push(wire);
                continue;
            };
            // it knows the secret
            if let Some(guest) = &mut self.guest {
                guest.say(&[REFUSED]);
                wire.send(&[REFUSED]);
                let _ = wire.flush();
                return Some(Progress::Contested);
            }
            let Some(mut guest) = Guest::new(wire, first, &self.group) else { return Some(Progress::Lost) };
            guest.say(&[&[NAME, self.group.is_some().into()], &guest.random[..], self.name.as_bytes()].concat());
            let end = guest.take(more);
            self.guest = Some(guest);
            if end.is_some() {
                return end;
            }
        }
        let expired = self.time_left().is_zero();
        let Some(guest) = &mut self.guest else { return expired.then_some(Progress::Expired) };
        let end = match guest.wire.poll(&mut Budget::new()) {
            Ok(messages) => guest.take(&messages),
            Err(_) => Some(Progress::Lost),
        };
        let late = match guest.stage {
            Stage::Reveal(_) => expired || guest.since.elapsed() > PATIENCE,
            Stage::Compare(_) => guest.since.elapsed() > DECIDE,
        };
        if end.is_none() && late {
            guest.say(&[EXPIRED]);
            return Some(Progress::Expired);
        }
        end
    }
}

impl Guest {
    /// Its first message must be its name and commitment.
    fn new(wire: Wire, message: &[u8], group: &Option<Key>) -> Option<Self> {
        let (&[NAME, has_group], rest) = message.split_first_chunk()? else { return None };
        let (&commitment, name) = rest.split_first_chunk()?;
        let (stage, since) = (Stage::Reveal(commitment), Instant::now());
        let consent = Consent::new(group.clone().or_else(|| (has_group == 0).then(Key::random)));
        Some(Guest { wire, random: random(), name: tidy(name), consent, stage, since })
    }

    fn say(&mut self, message: &[u8]) {
        self.wire.send(message);
        // an error shows up at the next `poll`
        let _ = self.wire.flush();
    }

    fn take(&mut self, messages: &[Vec<u8>]) -> Option<Progress> {
        messages.iter().find_map(|message| match (self.stage, &message[..]) {
            (Stage::Reveal(committed), [REVEAL, random @ ..]) => {
                let Some(theirs) = random.try_into().ok().filter(|r| commitment(r) == committed) else {
                    return Some(Progress::Lost);
                };
                self.stage = Stage::Compare(check(&self.wire, &theirs, &self.random));
                self.since = Instant::now();
                None
            }
            (Stage::Reveal(_), _) => Some(Progress::Lost),
            (Stage::Compare(_), message) => self.consent.take(message, &mut self.wire),
        })
    }
}

fn usable(networks: &[Network]) -> Vec<Network> {
    let networks: Vec<_> = networks.iter().copied().filter(Network::is_local).take(ADDRESSES).collect();
    if networks.is_empty() { vec![Network::here()] } else { networks }
}

/// The side that has scanned the code or got the link.
pub struct Joining {
    networks: Vec<Network>,
    name: String,
    group: Option<Key>,
    link: Link,
    until: Instant,
    /// Attempts for the addresses in turn, each in a thread because it may take seconds.
    dialling: Option<std::thread::JoinHandle<Option<TcpStream>>>,
    dial_at: Instant,
    next: usize,
    /// Every address was tried once more.
    round: bool,
    wire: Option<Wire>,
    /// This device's random value, a new one for each connection.
    random: [u8; 32],
    host: Option<Host>,
    /// How often in a row somebody has claimed to have another version.
    other_version: u32,
    end: Option<Progress>,
}

/// The device that shows the invitation, once it has said its name. From then on every error is
/// the end: another attempt would be another guess for somebody between the two.
struct Host {
    name: String,
    check: u32,
    since: Instant,
    consent: Consent,
}

impl Joining {
    /// Ask the user first, unless the code was just scanned: if the other device has no group,
    /// it gets this one's. The rest as in [`Invitation::new`]; it connects only through `networks`.
    pub fn new(link: &str, networks: &[Network], group: Option<Key>, name: &str) -> Result<Self, LinkError> {
        let link: Link = link.parse()?;
        // Whether it has expired is up to the other device; the clock of this one may be wrong.
        let dial_at = Instant::now();
        Ok(Joining {
            networks: usable(networks),
            name: name.into(),
            group,
            link,
            until: dial_at + VALID,
            dialling: None,
            dial_at,
            next: 0,
            round: false,
            wire: None,
            random: [0; 32],
            host: None,
            other_version: 0,
            end: None,
        })
    }

    /// Call it often until the end.
    pub fn poll(&mut self) -> Progress {
        if self.end.is_none() {
            self.end = self.advance();
        }
        match (&self.end, &self.host) {
            (Some(end), _) => end.clone(),
            (None, Some(host)) => Progress::Met { name: host.name.clone(), check: host.check },
            _ => Progress::Waiting,
        }
    }

    /// The user's answer to [`Progress::Met`]. The other device's user has to agree too, before
    /// or after this.
    pub fn answer(&mut self, agree: bool) {
        if let (None, Some(host), Some(wire)) = (&self.end, &mut self.host, &mut self.wire) {
            self.end = host.consent.answer(agree, wire);
        }
    }

    /// The addresses of this device and the host's in the network that leads there.
    pub fn ends(&self) -> Option<(Ipv4Addr, Ipv4Addr)> {
        self.wire.as_ref().map(|w| (*w.local().ip(), *w.remote().ip()))
    }

    fn advance(&mut self) -> Option<Progress> {
        match &self.host {
            // no answer, for as long as an invitation can be valid
            None if Instant::now() > self.until => return Some(Progress::Expired),
            Some(host) if host.since.elapsed() > DECIDE + PATIENCE => return Some(Progress::Lost),
            _ => {}
        }
        let Some(wire) = &mut self.wire else {
            return self.dial();
        };
        let was_open = wire.is_open();
        let messages = match wire.poll(&mut Budget::new()) {
            Ok(messages) => messages,
            Err(_) if self.host.is_some() => return Some(Progress::Lost),
            // Not the right one, or not ready. Go on with the next address.
            Err(e) => {
                self.other_version = if e == Broken::OtherVersion { self.other_version + 1 } else { 0 };
                self.wire = None;
                self.dial_at = Instant::now() + RETRY;
                return (self.other_version >= SURE).then_some(Progress::OtherVersion);
            }
        };
        if wire.is_open() && !was_open {
            self.random = random();
            let commitment = commitment(&self.random);
            wire.send(&[&[NAME, self.group.is_some().into()], &commitment[..], self.name.as_bytes()].concat());
        }
        let end = messages.iter().find_map(|m| self.take(m));
        if let Some(wire) = &mut self.wire {
            let _ = wire.flush();
        }
        end
    }

    fn take(&mut self, message: &[u8]) -> Option<Progress> {
        let wire = self.wire.as_mut().expect("the message came through it");
        if let Some(host) = &mut self.host {
            return host.consent.take(message, wire);
        }
        let named = || {
            let (&[NAME, has_group], rest) = message.split_first_chunk()? else { return None };
            let (random, name) = rest.split_first_chunk()?;
            Some((has_group != 0, random, tidy(name)))
        };
        let Some((has_group, random, name)) = named() else { return Some(Progress::Lost) };
        wire.send(&[&[REVEAL], &self.random[..]].concat());
        let check = check(wire, &self.random, random);
        let consent = Consent::new(self.group.clone().filter(|_| !has_group));
        self.host = Some(Host { name, check, since: Instant::now(), consent });
        None
    }

    fn dial(&mut self) -> Option<Progress> {
        if let Some(thread) = self.dialling.take_if(|t| t.is_finished()) {
            let stream = thread.join().ok().flatten();
            self.wire = stream.and_then(|s| Wire::new(s, true, Purpose::Invitation, &self.link.secret).ok());
            // every address once, then a pause
            self.dial_at = Instant::now() + if self.round { RETRY } else { Duration::ZERO };
        } else if self.dialling.is_none() && Instant::now() >= self.dial_at {
            let near = |a: &&SocketAddrV4| leads(self.networks.iter().copied(), *a.ip());
            let near: Vec<_> = self.link.addresses.iter().filter(near).copied().collect();
            if near.is_empty() {
                self.dial_at = Instant::now() + RETRY; // perhaps there is no network at the moment
                return self.link.addresses.iter().find_map(|a| way(*a.ip())).map(Progress::NotAllowed);
            }
            let to = near[self.next % near.len()];
            self.next += 1;
            self.round = self.next.is_multiple_of(near.len());
            self.dialling = Some(std::thread::spawn(move || TcpStream::connect_timeout(&to.into(), DIAL).ok()));
        }
        None
    }
}

#[cfg(test)]
mod tests;
