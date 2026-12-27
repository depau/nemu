//! One encrypted connection.
//!
//! The dialling side sends the version of this protocol in one byte and then messages, each
//! with its length in two bytes. The other side does the same, but only when the first message
//! has proved that the dialler knows the secret, or when the versions differ.

use std::io::{ErrorKind, Read, Write};
use std::collections::HashSet;
use std::net::{SocketAddrV4, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use blake2::{Blake2s256, Digest};
use snow::{HandshakeState, TransportState};

use crate::network::v4;

const VERSION: u8 = 1;
const PATTERN: &str = "Noise_NNpsk0_25519_ChaChaPoly_BLAKE2s";
/// What encryption adds to a message.
const TAG: usize = 16;
/// How long the handshake may take.
pub const PATIENCE: Duration = Duration::from_secs(3);
/// Who connects speaks first, and at once.
const SILENCE: Duration = Duration::from_secs(1);
/// More than a message of the handshake. Nobody unknown gets more memory than this.
const HANDSHAKE: usize = 256;
/// More than this unsent means that the other side does not listen.
const BACKLOG: usize = 1 << 20;
/// More than one message. What is above it waits in the network.
const AT_ONCE: usize = 1 << 17;

/// How much work the messages of others may make at once, about in bytes. The rest waits.
pub struct Budget(usize);

impl Budget {
    /// Small messages cost time too: 1 µs each, as much as some hundred bytes.
    const MESSAGE: usize = 200;
    /// To look at a first message, about 0.02 ms.
    const BEGIN: usize = 2_000;
    /// The mathematics of a handshake, about 0.1 ms.
    const HANDSHAKE: usize = 10_000;

    /// About 1 ms.
    pub fn new() -> Self {
        Budget(100_000)
    }

    pub fn is_empty(&self) -> bool {
        self.0 == 0
    }

    /// Let `work` use an eighth of a new one at most, and take that from this one. So one other
    /// side alone cannot use up all.
    pub fn share<T>(&mut self, work: impl FnOnce(&mut Budget) -> T) -> T {
        let whole = Budget::new().0 / 8;
        let mut share = Budget(whole);
        let result = work(&mut share);
        self.take(whole - share.0);
        result
    }

    fn take(&mut self, cost: usize) {
        self.0 = self.0.saturating_sub(cost);
    }
}

/// The first messages that this side has answered, by their random keys. Who has recorded one
/// cannot use it again.
#[derive(Clone, Default)]
pub struct Seen(Arc<Mutex<HashSet<[u8; 32]>>>);

impl Seen {
    /// Only members can fill it. Then it begins again.
    const MOST: usize = 10_000;

    fn is_new(&self, message: &[u8]) -> bool {
        let Some(&random) = message.first_chunk() else { return false };
        let mut seen = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if seen.len() >= Self::MOST {
            seen.clear();
        }
        seen.insert(random)
    }
}

/// What a connection is for. The two kinds do not understand each other.
#[derive(Clone, Copy)]
pub enum Purpose {
    Group,
    Invitation,
    /// Not a connection: a single message to all, see [`seal`].
    Call,
}

/// The BLAKE2s hash of all parts. The first one names what it is for.
pub fn hash(parts: &[&[u8]]) -> [u8; 32] {
    let mut hash = Blake2s256::new();
    parts.iter().for_each(|p| hash.update(p));
    hash.finalize().into()
}

/// A side of a handshake, with a key that serves this purpose only.
fn noise(purpose: Purpose, secret: &[u8; 32], begins: bool) -> HandshakeState {
    let name: &[u8] = match purpose {
        Purpose::Group => b"nemu group",
        Purpose::Invitation => b"nemu invitation",
        Purpose::Call => b"nemu call",
    };
    let key = hash(&[name, b" key", secret]);
    let builder = snow::Builder::new(PATTERN.parse().expect("a valid pattern"));
    let builder = builder.prologue(name).and_then(|b| b.psk(0, &key)).expect("set once each");
    let noise = if begins { builder.build_initiator() } else { builder.build_responder() };
    noise.expect("the pattern needs no other keys")
}

/// A message that everybody who knows the secret can read, and that looks random to all others.
/// It is the first message of a handshake that never goes on. Who heard it can send it again
/// later, so it proves nothing about its sender. `None` if it is too long.
pub fn seal(message: &[u8], secret: &[u8; 32]) -> Option<Vec<u8>> {
    let mut sealed = vec![0; message.len() + 64];
    let mut noise = noise(Purpose::Call, secret, true);
    let len = noise.write_message(message, &mut sealed).ok()?;
    sealed.truncate(len);
    Some(sealed)
}

/// The message in what [`seal`] made.
pub fn unseal(sealed: &[u8], secret: &[u8; 32]) -> Option<Vec<u8>> {
    let mut message = vec![0; sealed.len()];
    let mut noise = noise(Purpose::Call, secret, false);
    let len = noise.read_message(sealed, &mut message).ok()?;
    message.truncate(len);
    Some(message)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Broken {
    Closed,
    /// It does not know the secret, or does not speak this protocol.
    Stranger,
    /// Another version of nemu.
    OtherVersion,
}

enum Stage {
    /// The other side has connected and has to begin. What the handshake needs is made when its
    /// message is there, so that somebody who only connects costs little.
    Waiting(Purpose, [u8; 32]),
    Handshake(Box<HandshakeState>),
    Open(Box<TransportState>),
    /// Only inside [`Wire::finish_handshake`].
    Changing,
}

pub struct Wire {
    stream: TcpStream,
    /// This side's address and the other one's.
    ends: (SocketAddrV4, SocketAddrV4),
    stage: Stage,
    dialled: bool,
    seen: Seen,
    hash: [u8; 32],
    version_seen: bool,
    since: Instant,
    received: Vec<u8>,
    unsent: Vec<u8>,
    closed: bool,
    /// Something could not be sent.
    failed: bool,
    #[cfg(test)]
    messages: usize,
}

impl Wire {
    /// `dialled`: this side made the connection.
    pub fn new(stream: TcpStream, dialled: bool, purpose: Purpose, secret: &[u8; 32]) -> std::io::Result<Self> {
        stream.set_nonblocking(true)?;
        stream.set_nodelay(true)?;
        let ends = v4(stream.local_addr()?).zip(v4(stream.peer_addr()?)).ok_or(ErrorKind::Unsupported)?;
        let mut wire = Wire {
            ends,
            stream,
            stage: if dialled {
                Stage::Handshake(Box::new(noise(purpose, secret, true)))
            } else {
                Stage::Waiting(purpose, *secret)
            },
            hash: [0; 32],
            dialled,
            seen: Seen::default(),
            version_seen: false,
            since: Instant::now(),
            received: Vec::new(),
            unsent: Vec::new(),
            closed: false,
            failed: false,
            #[cfg(test)]
            messages: 0,
        };
        if dialled {
            wire.shake_hands();
        }
        Ok(wire)
    }

    /// Refuse a first message that is among these, and add it to them.
    pub fn only_new(mut self, seen: &Seen) -> Self {
        self.seen = seen.clone();
        self
    }

    /// Pretend that the other side has this address.
    #[cfg(test)]
    pub fn pretend_from(&mut self, address: std::net::Ipv4Addr) {
        self.ends.1.set_ip(address);
    }

    /// How many messages have been taken from this connection.
    #[cfg(test)]
    pub fn taken(&self) -> usize {
        self.messages
    }

    /// Answer a connection as somebody who tries one key after the other, until the hash of the
    /// handshake is as `wanted`.
    #[cfg(test)]
    pub fn search(mut stream: TcpStream, secret: &[u8; 32], wanted: impl Fn(&[u8; 32]) -> bool) -> Self {
        stream.set_nonblocking(false).unwrap();
        let mut head = [0; 3];
        stream.read_exact(&mut head).unwrap();
        let mut first = vec![0; u16::from_be_bytes([head[1], head[2]]).into()];
        stream.read_exact(&mut first).unwrap();
        loop {
            let mut wire = Wire::new(stream.try_clone().unwrap(), false, Purpose::Invitation, secret).unwrap();
            let mut noise = noise(Purpose::Invitation, secret, false);
            noise.read_message(&first, &mut [0; 128]).unwrap();
            wire.stage = Stage::Handshake(Box::new(noise));
            wire.version_seen = true;
            wire.shake_hands();
            wire.finish_handshake();
            if wanted(&wire.hash) {
                return wire;
            }
        }
    }

    pub fn remote(&self) -> SocketAddrV4 {
        self.ends.1
    }

    pub fn local(&self) -> SocketAddrV4 {
        self.ends.0
    }

    /// Of the handshake: the same on both sides of this open connection, and on no other one.
    /// Not a secret.
    pub fn hash(&self) -> &[u8; 32] {
        &self.hash
    }

    pub fn is_open(&self) -> bool {
        matches!(self.stage, Stage::Open(_))
    }

    /// Queue this side's message of the handshake.
    fn shake_hands(&mut self) {
        let Stage::Handshake(noise) = &mut self.stage else { return };
        let mut message = [0; 128];
        let len = noise.write_message(&[], &mut message).expect("it is this side's turn");
        self.unsent.push(VERSION);
        self.unsent.extend((len as u16).to_be_bytes());
        self.unsent.extend(&message[..len]);
    }

    /// Queue a message. If the connection is not open yet, or the message is too long, this ends
    /// the connection.
    pub fn send(&mut self, message: &[u8]) {
        let mut sealed = vec![0; message.len() + TAG];
        let sent = match &mut self.stage {
            Stage::Open(noise) => noise.write_message(message, &mut sealed).is_ok(),
            _ => false,
        };
        if !sent {
            self.failed = true;
            return;
        }
        self.unsent.extend((sealed.len() as u16).to_be_bytes());
        self.unsent.extend(sealed);
    }

    /// Send what is queued, as far as the network takes it.
    pub fn flush(&mut self) -> Result<(), Broken> {
        let mut sent = 0;
        while sent < self.unsent.len() {
            match self.stream.write(&self.unsent[sent..]) {
                Ok(0) => return Err(Broken::Closed),
                Ok(n) => sent += n,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => return Err(Broken::Closed),
            }
        }
        self.unsent.drain(..sent);
        if self.failed || self.unsent.len() > BACKLOG { Err(Broken::Closed) } else { Ok(()) }
    }

    /// The messages that have arrived, as far as the budget lasts.
    pub fn poll(&mut self, budget: &mut Budget) -> Result<Vec<Vec<u8>>, Broken> {
        let mut buffer = [0; 4096];
        // the limits are for a sender that never stops
        let most = if self.is_open() { AT_ONCE } else { HANDSHAKE };
        while !self.closed && self.received.len() < most {
            match self.stream.read(&mut buffer) {
                Ok(0) => self.closed = true,
                Ok(n) => self.received.extend(&buffer[..n]),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => self.closed = true,
            }
        }
        if !self.version_seen && !self.received.is_empty() {
            if self.received.remove(0) != VERSION {
                // The dialler learns the reason. That a nemu is here is no secret.
                if !self.dialled {
                    self.unsent.push(VERSION);
                    let _ = self.flush();
                }
                return Err(Broken::OtherVersion);
            }
            self.version_seen = true;
        }
        let mut messages = Vec::new();
        let mut taken = 0;
        while let Some((len, rest)) = self.received[taken..].split_first_chunk() {
            let len = usize::from(u16::from_be_bytes(*len));
            let Some(sealed) = rest.get(..len).filter(|_| !budget.is_empty()) else { break };
            budget.take(len + Budget::MESSAGE);
            let mut message = vec![0; len];
            if let Stage::Waiting(purpose, secret) = &self.stage {
                budget.take(Budget::BEGIN);
                self.stage = Stage::Handshake(Box::new(noise(*purpose, secret, false)));
            }
            match &mut self.stage {
                Stage::Handshake(noise) => {
                    noise.read_message(sealed, &mut message).map_err(|_| Broken::Stranger)?;
                    if !self.dialled && !self.seen.is_new(sealed) {
                        return Err(Broken::Stranger);
                    }
                    budget.take(Budget::HANDSHAKE);
                }
                Stage::Waiting(..) | Stage::Changing => unreachable!(),
                Stage::Open(noise) => {
                    let len = noise.read_message(sealed, &mut message).map_err(|_| Broken::Stranger)?;
                    message.truncate(len);
                    messages.push(message);
                }
            }
            taken += 2 + sealed.len();
            if !self.dialled {
                self.shake_hands();
            }
            self.finish_handshake();
        }
        self.received.drain(..taken);
        #[cfg(test)]
        (self.messages += messages.len());
        self.flush()?;
        let patience = if self.dialled || self.version_seen { PATIENCE } else { SILENCE };
        if self.closed && messages.is_empty() || !self.is_open() && self.since.elapsed() > patience {
            return Err(Broken::Closed);
        }
        Ok(messages)
    }

    fn finish_handshake(&mut self) {
        self.stage = match std::mem::replace(&mut self.stage, Stage::Changing) {
            Stage::Handshake(noise) if noise.is_handshake_finished() => {
                self.hash = noise.get_handshake_hash().try_into().expect("32 bytes");
                Stage::Open(Box::new(noise.into_transport_mode().expect("it is finished")))
            }
            stage => stage,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::random_here;

    /// Both ends of an open connection.
    fn pair() -> [Wire; 2] {
        let listener = std::net::TcpListener::bind((random_here(), 0)).unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let mut a = Wire::new(stream, true, Purpose::Group, &[1; 32]).unwrap();
        let mut b = Wire::new(listener.accept().unwrap().0, false, Purpose::Group, &[1; 32]).unwrap();
        while !(a.is_open() && b.is_open()) {
            assert!(a.poll(&mut Budget::new()).unwrap().is_empty() && b.poll(&mut Budget::new()).unwrap().is_empty());
        }
        [a, b]
    }

    #[test]
    fn what_cannot_be_sent_ends_the_connection() {
        let [mut a, mut b] = pair();
        let longest = vec![7; 65535 - TAG];
        a.send(&longest);
        a.flush().unwrap();
        let mut messages = Vec::new();
        while messages.is_empty() {
            messages = b.poll(&mut Budget::new()).unwrap();
            a.poll(&mut Budget::new()).unwrap();
        }
        assert!(messages == [longest]);
        a.send(&vec![7; 65536 - TAG]);
        assert_eq!(a.flush(), Err(Broken::Closed));
        assert!(seal(&[0; 65536], &[1; 32]).is_none());

        let listener = std::net::TcpListener::bind((random_here(), 0)).unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let mut early = Wire::new(stream, true, Purpose::Group, &[1; 32]).unwrap();
        early.send(b"x");
        assert_eq!(early.flush(), Err(Broken::Closed));
    }

    /// Messages cross the limit of what is taken at once, and arrive whole and in order.
    #[test]
    fn many_messages_arrive_in_order() {
        let [mut a, mut b] = pair();
        let sent: Vec<Vec<u8>> = (0..2000u32).map(|i| i.to_be_bytes().repeat(1 + i as usize % 60)).collect();
        sent.iter().for_each(|m| a.send(m));
        let mut heard = Vec::new();
        while heard.len() < sent.len() {
            a.poll(&mut Budget::new()).unwrap();
            heard.extend(b.poll(&mut Budget::new()).unwrap());
        }
        assert!(heard == sent);
    }

    #[test]
    fn a_flood_waits_for_the_next_time() {
        let [mut a, mut b] = pair();
        const SENT: usize = 5000;
        (0..SENT).for_each(|_| a.send(b"x"));
        let (mut heard, mut times) = (0, 0);
        while heard < SENT {
            a.flush().unwrap();
            let mut budget = Budget::new();
            let messages = budget.share(|share| b.poll(share)).unwrap().len();
            assert!(messages <= Budget::new().0 / 8 / Budget::MESSAGE + 1);
            assert!(!budget.is_empty(), "the others have their share");
            heard += messages;
            times += 1;
        }
        assert!(times > 50);
    }

    #[test]
    fn a_recorded_first_message_is_worth_nothing() {
        let listener = std::net::TcpListener::bind((random_here(), 0)).unwrap();
        let connect = || TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let member = Wire::new(connect(), true, Purpose::Group, &[1; 32]).unwrap();
        listener.accept().unwrap();
        let recorded = member.unsent.clone();
        let seen = Seen::default();
        for answered in [true, false] {
            let mut stream = connect();
            stream.write_all(&recorded).unwrap();
            let wire = Wire::new(listener.accept().unwrap().0, false, Purpose::Group, &[1; 32]).unwrap();
            let mut wire = wire.only_new(&seen);
            let result = loop {
                match wire.poll(&mut Budget::new()) {
                    Ok(_) if !wire.is_open() => {}
                    result => break result.is_ok(),
                }
            };
            assert_eq!(result, answered);
        }
    }
}
