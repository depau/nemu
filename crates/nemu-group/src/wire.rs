//! One encrypted connection.
//!
//! The dialling side sends the version of this protocol in one byte and then messages, each
//! with its length in two bytes. The other side does the same, but only when the first message
//! has proved that the dialler knows the secret, or when the versions differ.

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddrV4, TcpStream};
use std::time::{Duration, Instant};

use snow::{HandshakeState, TransportState};

use crate::network::v4;

const VERSION: u8 = 1;
const PATTERN: &str = "Noise_NNpsk0_25519_ChaChaPoly_BLAKE2s";
/// What encryption adds to a message.
const TAG: usize = 16;
/// How long the handshake may take.
pub const PATIENCE: Duration = Duration::from_secs(3);
/// More than a message of the handshake. Nobody unknown gets more memory than this.
const HANDSHAKE: usize = 256;
/// More than this unsent means that the other side does not listen.
const BACKLOG: usize = 1 << 20;

/// What a connection is for. The two kinds do not understand each other.
#[derive(Clone, Copy)]
pub enum Purpose {
    Group,
    Invitation,
    /// Not a connection: a single message to all, see [`seal`].
    Call,
}

fn noise(purpose: Purpose, secret: &[u8; 32]) -> snow::Builder<'_> {
    let prologue: &[u8] = match purpose {
        Purpose::Group => b"nemu group",
        Purpose::Invitation => b"nemu invitation",
        Purpose::Call => b"nemu call",
    };
    let builder = snow::Builder::new(PATTERN.parse().expect("a valid pattern"));
    builder.prologue(prologue).and_then(|b| b.psk(0, secret)).expect("set once each")
}

/// A message that everybody who knows the secret can read, and that looks random to all others.
/// It is the first message of a handshake that never goes on. Who heard it can send it again
/// later, so it proves nothing about its sender.
pub fn seal(message: &[u8], secret: &[u8; 32]) -> Vec<u8> {
    let mut sealed = vec![0; message.len() + 64];
    let mut noise = noise(Purpose::Call, secret).build_initiator().expect(NO_KEYS);
    let len = noise.write_message(message, &mut sealed).expect("messages are short");
    sealed.truncate(len);
    sealed
}

/// The message in what [`seal`] made.
pub fn unseal(sealed: &[u8], secret: &[u8; 32]) -> Option<Vec<u8>> {
    let mut message = vec![0; sealed.len()];
    let mut noise = noise(Purpose::Call, secret).build_responder().expect(NO_KEYS);
    let len = noise.read_message(sealed, &mut message).ok()?;
    message.truncate(len);
    Some(message)
}

const NO_KEYS: &str = "the pattern needs no other keys";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Broken {
    Closed,
    /// It does not know the secret, or does not speak this protocol.
    Stranger,
    /// Another version of nemu.
    OtherVersion,
}

enum Stage {
    Handshake(Box<HandshakeState>),
    Open(Box<TransportState>),
    /// Only inside [`Wire::finish_handshake`].
    Changing,
}

pub struct Wire {
    stream: TcpStream,
    stage: Stage,
    dialled: bool,
    hash: u32,
    version_seen: bool,
    since: Instant,
    received: Vec<u8>,
    unsent: Vec<u8>,
    closed: bool,
}

impl Wire {
    /// `dialled`: this side made the connection.
    pub fn new(stream: TcpStream, dialled: bool, purpose: Purpose, secret: &[u8; 32]) -> std::io::Result<Self> {
        stream.set_nonblocking(true)?;
        stream.set_nodelay(true)?;
        let builder = noise(purpose, secret);
        let noise = if dialled { builder.build_initiator() } else { builder.build_responder() };
        let mut wire = Wire {
            stream,
            stage: Stage::Handshake(Box::new(noise.expect(NO_KEYS))),
            hash: 0,
            dialled,
            version_seen: false,
            since: Instant::now(),
            received: Vec::new(),
            unsent: Vec::new(),
            closed: false,
        };
        if dialled {
            wire.shake_hands();
        }
        Ok(wire)
    }

    pub fn remote(&self) -> Option<SocketAddrV4> {
        v4(self.stream.peer_addr().ok()?)
    }

    pub fn local(&self) -> Option<SocketAddrV4> {
        v4(self.stream.local_addr().ok()?)
    }

    /// Six digits that are the same on both sides of this connection, and on no other one.
    pub fn check(&self) -> u32 {
        self.hash % 1_000_000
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

    /// Queue a message. The connection must be open.
    pub fn send(&mut self, message: &[u8]) {
        let Stage::Open(noise) = &mut self.stage else { panic!("not open yet") };
        let mut sealed = vec![0; message.len() + TAG];
        noise.write_message(message, &mut sealed).expect("messages are short");
        self.unsent.extend((sealed.len() as u16).to_be_bytes());
        self.unsent.extend(sealed);
    }

    /// Send what is queued, as far as the network takes it.
    pub fn flush(&mut self) -> Result<(), Broken> {
        while !self.unsent.is_empty() {
            match self.stream.write(&self.unsent) {
                Ok(0) => return Err(Broken::Closed),
                Ok(n) => drop(self.unsent.drain(..n)),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => return Err(Broken::Closed),
            }
        }
        if self.unsent.len() > BACKLOG { Err(Broken::Closed) } else { Ok(()) }
    }

    /// The messages that have arrived.
    pub fn poll(&mut self) -> Result<Vec<Vec<u8>>, Broken> {
        let mut buffer = [0; 4096];
        // the limits are for a sender that never stops
        let most = if self.is_open() { BACKLOG } else { HANDSHAKE };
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
        while let Some((len, rest)) = self.received.split_first_chunk() {
            let len = usize::from(u16::from_be_bytes(*len));
            let Some(sealed) = rest.get(..len) else { break };
            let mut message = vec![0; len];
            match &mut self.stage {
                Stage::Handshake(noise) => {
                    noise.read_message(sealed, &mut message).map_err(|_| Broken::Stranger)?;
                }
                Stage::Changing => unreachable!(),
                Stage::Open(noise) => {
                    let len = noise.read_message(sealed, &mut message).map_err(|_| Broken::Stranger)?;
                    message.truncate(len);
                    messages.push(message);
                }
            }
            self.received.drain(..2 + len);
            if !self.dialled {
                self.shake_hands();
            }
            self.finish_handshake();
        }
        self.flush()?;
        if self.closed && messages.is_empty() || !self.is_open() && self.since.elapsed() > PATIENCE {
            return Err(Broken::Closed);
        }
        Ok(messages)
    }

    fn finish_handshake(&mut self) {
        self.stage = match std::mem::replace(&mut self.stage, Stage::Changing) {
            Stage::Handshake(noise) if noise.is_handshake_finished() => {
                let hash = noise.get_handshake_hash().first_chunk().expect("32 bytes");
                self.hash = u32::from_be_bytes(*hash);
                Stage::Open(Box::new(noise.into_transport_mode().expect("it is finished")))
            }
            stage => stage,
        };
    }
}
