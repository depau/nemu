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
//! Not covered: somebody who has read the link and also controls the network between both
//! devices. That one could stand between them, and try keys until the numbers are the same.

use std::net::{SocketAddrV4, TcpStream};
use std::str::FromStr;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::network::{local, Door, Network};
use crate::wire::{Broken, Purpose, Wire};
use crate::{random, tidy, Key};

const VALID: Duration = Duration::from_secs(300);
/// For one attempt to reach one address.
const DIAL: Duration = Duration::from_secs(3);
const RETRY: Duration = Duration::from_secs(2);
/// Addresses in a link. A device is in one or two networks.
const ADDRESSES: usize = 8;
const SCHEME: &str = "nemu://join/1/";

/// How an invitation goes, on either side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    /// Nobody has come yet, or nobody answers yet: a used invitation, a blocked network, or nemu
    /// is closed on the other device.
    Waiting,
    /// The device with this name is there. The one that shows the invitation must agree, if
    /// the other device shows the same number: six digits, with zeros in front.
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
}

/// What the QR code and the link contain.
#[derive(Clone)]
struct Link {
    /// Seconds since 1970.
    expires: u64,
    secret: [u8; 32],
    addresses: Vec<SocketAddrV4>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("this is not an invitation from nemu")]
pub struct LinkError;

impl std::fmt::Display for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{SCHEME}{:x}/", self.expires)?;
        self.secret.iter().try_for_each(|b| write!(f, "{b:02x}"))?;
        self.addresses.iter().enumerate().try_for_each(|(i, a)| write!(f, "{}{a}", if i == 0 { "/" } else { "," }))
    }
}

impl FromStr for Link {
    type Err = LinkError;

    fn from_str(text: &str) -> Result<Self, LinkError> {
        let parse = || {
            let mut parts = text.trim().strip_prefix(SCHEME)?.split('/');
            let expires = u64::from_str_radix(parts.next()?, 16).ok()?;
            let hex = parts.next()?.as_bytes().as_chunks::<2>();
            let digits = |pair: &[u8; 2]| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok();
            let secret = hex.0.iter().map(digits).collect::<Option<Vec<_>>>()?.try_into().ok()?;
            let addresses = parts.next()?.split(',').map(|a| a.parse().ok()).collect::<Option<Vec<SocketAddrV4>>>()?;
            // a link from somebody who means harm must not make this device knock anywhere else
            if addresses.len() > ADDRESSES || addresses.iter().any(|a| !local(*a.ip())) {
                return None;
            }
            (hex.1.is_empty() && parts.next().is_none()).then_some(Link { expires, secret, addresses })
        };
        parse().ok_or(LinkError)
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

// The messages. Both sides begin with NAME; then the one that shows the invitation agrees or
// refuses, and the other one gives its key if that is the only one.
const NAME: u8 = 0;
/// With a key, or without: "I have none, give me yours".
const AGREED: u8 = 1;
const REFUSED: u8 = 2;
const KEY: u8 = 3;

/// The side that shows the invitation. Dropping it ends the invitation.
pub struct Invitation {
    name: String,
    group: Option<Key>,
    link: Link,
    until: Instant,
    doors: Vec<Door>,
    unproved: Vec<Wire>,
    /// The first device that knew the secret.
    guest: Option<Guest>,
    end: Option<Progress>,
}

struct Guest {
    wire: Wire,
    name: Option<String>,
    has_group: bool,
}

impl Invitation {
    /// `networks` are those in which the other device may be; without any, only this computer.
    /// `group` is the key of this device's group, if it has one, and `name` what the other
    /// device shows.
    pub fn new(networks: &[Network], group: Option<Key>, name: &str) -> std::io::Result<Self> {
        let networks: Vec<_> = networks.iter().copied().filter(Network::is_local).take(ADDRESSES).collect();
        let networks = if networks.is_empty() { vec![Network::HERE] } else { networks };
        let doors = networks.into_iter().map(|n| Door::open(n, [0])).collect::<Result<Vec<_>, _>>()?;
        let link = Link {
            expires: now() + VALID.as_secs(),
            secret: random(),
            addresses: doors.iter().map(|d| SocketAddrV4::new(d.network.address, d.port)).collect(),
        };
        let until = Instant::now() + VALID;
        Ok(Invitation { name: name.into(), group, link, until, doors, unproved: vec![], guest: None, end: None })
    }

    /// For the QR code and to send.
    pub fn link(&self) -> String {
        self.link.to_string()
    }

    pub fn time_left(&self) -> Duration {
        self.until.saturating_duration_since(Instant::now())
    }

    /// Call it often while the invitation is shown, until the end.
    pub fn poll(&mut self) -> Progress {
        if self.end.is_none() {
            self.end = self.advance();
        }
        match (&self.end, &self.guest) {
            (Some(end), _) => end.clone(),
            (None, Some(Guest { name: Some(name), wire, .. })) => {
                Progress::Met { name: name.clone(), check: wire.check() }
            }
            _ => Progress::Waiting,
        }
    }

    /// The user's answer to [`Progress::Met`].
    pub fn answer(&mut self, agree: bool) {
        let Some(guest) = self.guest.as_mut().filter(|g| g.name.is_some() && self.end.is_none()) else { return };
        if !agree {
            guest.wire.send(&[REFUSED]);
            self.end = Some(Progress::Refused);
        } else if self.group.is_none() && guest.has_group {
            // it sends its key, and `advance` takes it
            guest.wire.send(&[AGREED]);
        } else {
            let key = self.group.take().unwrap_or_else(Key::random);
            guest.wire.send(&[&[AGREED], &key.0[..]].concat());
            self.end = Some(Progress::Joined(key));
        }
        let _ = guest.wire.flush();
    }

    fn advance(&mut self) -> Option<Progress> {
        for door in &self.doors {
            while let Some(stream) = door.accept(self.unproved.iter().filter_map(|w| Some(*w.remote()?.ip()))) {
                self.unproved.extend(Wire::new(stream, false, Purpose::Invitation, &self.link.secret));
            }
        }
        for mut wire in std::mem::take(&mut self.unproved) {
            match wire.poll() {
                // it knows the secret
                Ok(messages) if !messages.is_empty() => {
                    if let Some(first) = &mut self.guest {
                        for wire in [&mut first.wire, &mut wire] {
                            wire.send(&[REFUSED]);
                            let _ = wire.flush();
                        }
                        return Some(Progress::Contested);
                    }
                    let mut guest = Guest { wire, name: None, has_group: false };
                    guest.wire.send(&[&[NAME, self.group.is_some().into()], self.name.as_bytes()].concat());
                    let end = guest.take(messages);
                    let _ = guest.wire.flush();
                    self.guest = Some(guest);
                    if end.is_some() {
                        return end;
                    }
                }
                Ok(_) => self.unproved.push(wire),
                Err(_) => {}
            }
        }
        match &mut self.guest {
            Some(guest) => match guest.wire.poll() {
                Ok(messages) => guest.take(messages),
                Err(_) => Some(Progress::Lost),
            },
            None => self.time_left().is_zero().then_some(Progress::Expired),
        }
    }
}

impl Guest {
    fn take(&mut self, messages: Vec<Vec<u8>>) -> Option<Progress> {
        for message in messages {
            match (&message[..], &self.name) {
                ([NAME, has_group, name @ ..], None) => {
                    self.name = Some(tidy(name));
                    self.has_group = *has_group != 0;
                }
                ([KEY, key @ ..], Some(_)) if self.has_group => {
                    return Some(key.try_into().map_or(Progress::Lost, |k| Progress::Joined(Key(k))));
                }
                _ => return Some(Progress::Lost),
            }
        }
        None
    }
}

/// The side that has scanned the code or got the link.
pub struct Joining {
    name: String,
    group: Option<Key>,
    link: Link,
    until: Instant,
    /// Attempts for the addresses in turn, each in a thread because it may take seconds.
    dialling: Option<std::thread::JoinHandle<Option<TcpStream>>>,
    dial_at: Instant,
    next: usize,
    wire: Option<Wire>,
    host: Option<String>,
    end: Option<Progress>,
}

impl Joining {
    /// Ask the user first, unless the code was just scanned: if the other device has no group,
    /// it gets this one's. `group` and `name` as in [`Invitation::new`].
    pub fn new(link: &str, group: Option<Key>, name: &str) -> Result<Self, LinkError> {
        let link: Link = link.parse()?;
        // The clocks of both devices may differ. The other one decides in the end.
        let end = (now() > link.expires + 60).then_some(Progress::Expired);
        let dial_at = Instant::now();
        let until = dial_at + VALID;
        Ok(Joining { name: name.into(), group, link, until, dialling: None, dial_at, next: 0, wire: None, host: None, end })
    }

    /// Call it often until the end.
    pub fn poll(&mut self) -> Progress {
        if self.end.is_none() {
            self.end = self.advance();
        }
        match (&self.end, &self.host) {
            (Some(end), _) => end.clone(),
            (None, Some(name)) => {
                Progress::Met { name: name.clone(), check: self.wire.as_ref().map_or(0, Wire::check) }
            }
            _ => Progress::Waiting,
        }
    }

    fn advance(&mut self) -> Option<Progress> {
        if self.host.is_none() && Instant::now() > self.until {
            return Some(Progress::Expired);
        }
        let Some(wire) = &mut self.wire else {
            self.dial();
            return None;
        };
        let was_open = wire.is_open();
        let messages = match wire.poll() {
            Ok(messages) => messages,
            Err(Broken::OtherVersion) => return Some(Progress::OtherVersion),
            Err(_) if self.host.is_some() => return Some(Progress::Lost),
            // Not the right one, or not ready. Go on with the next address.
            Err(_) => {
                self.wire = None;
                self.dial_at = Instant::now() + RETRY;
                return None;
            }
        };
        if wire.is_open() && !was_open {
            wire.send(&[&[NAME, self.group.is_some().into()], self.name.as_bytes()].concat());
        }
        let mut end = None;
        for message in messages {
            end = match (&message[..], &self.host) {
                ([NAME, _, name @ ..], None) => {
                    self.host = Some(tidy(name));
                    None
                }
                ([REFUSED], Some(_)) => Some(Progress::Refused),
                ([AGREED, key @ ..], Some(_)) => match (<[u8; 32]>::try_from(key), &self.group) {
                    (Ok(key), _) => Some(Progress::Joined(Key(key))),
                    (Err(_), Some(own)) if key.is_empty() => {
                        wire.send(&[&[KEY], &own.0[..]].concat());
                        Some(Progress::Joined(own.clone()))
                    }
                    _ => Some(Progress::Lost),
                },
                _ => Some(Progress::Lost),
            };
        }
        let _ = wire.flush();
        end
    }

    fn dial(&mut self) {
        if let Some(thread) = self.dialling.take_if(|t| t.is_finished()) {
            let stream = thread.join().ok().flatten();
            self.wire = stream.and_then(|s| Wire::new(s, true, Purpose::Invitation, &self.link.secret).ok());
            // every address once, then a pause
            let round = self.next.is_multiple_of(self.link.addresses.len());
            self.dial_at = Instant::now() + if round { RETRY } else { Duration::ZERO };
        } else if self.dialling.is_none() && Instant::now() >= self.dial_at {
            let to = self.link.addresses[self.next % self.link.addresses.len()];
            self.next += 1;
            self.dialling = Some(std::thread::spawn(move || TcpStream::connect_timeout(&to.into(), DIAL).ok()));
        }
    }
}
