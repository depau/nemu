//! A phone lent to another computer.

use std::time::Duration;

use nemu_core::usb::{UsbDevice, UsbHost};

use crate::{redir, usbip, Finished, Port};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    /// Linux and Windows: <https://docs.kernel.org/usb/usbip_protocol.html>.
    UsbIp,
    /// Virtual machines: <https://gitlab.freedesktop.org/spice/usbredir>.
    Redir,
}

/// What to tell the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// No computer uses the phone.
    Waiting,
    /// A computer uses the phone, or has asked for it.
    Connected(Protocol),
}

/// One end of a connection.
pub(crate) trait Session: Send {
    /// Take bytes from the other computer out of `input`, as far as they are complete.
    fn receive(&mut self, input: &mut Vec<u8>, port: &mut Port, output: &mut Vec<u8>) -> Result<(), Closed>;
    /// The phone came or went, or finished something.
    fn poll(&mut self, finished: Vec<Finished>, port: &mut Port, output: &mut Vec<u8>) -> Result<(), Closed>;
    /// Has the computer taken the phone, not only asked about it?
    fn uses(&self) -> bool;
}

/// The connection is over: the other side is done, or broke the rules.
pub(crate) struct Closed;

/// Bounds for what an unknown computer may ask for, so that it cannot fill the memory.
pub(crate) const MAX_TRANSFER: usize = 1 << 20;
pub(crate) const MAX_WAITING: usize = 256;
/// One message with its header.
const MAX_INPUT: usize = MAX_TRANSFER + 64;

/// Lends the phone to one computer at a time. The host has the connection: it calls
/// [`Remote::open`], moves bytes with [`Remote::receive`] and [`Remote::output`], and ends
/// it when [`Remote::is_open`] is false and the output is gone.
///
/// Anyone who can connect gets the phone; neither protocol has passwords or encryption.
#[derive(Default)]
pub struct Remote {
    port: Port,
    session: Option<(Protocol, Box<dyn Session>)>,
    input: Vec<u8>,
    output: Vec<u8>,
}

impl Remote {
    /// Write everything that crosses the cable to `to`, as text. It has the user's data in it.
    pub fn record(&mut self, to: Box<dyn std::io::Write + Send>) {
        self.port.record(to);
    }

    /// A computer has connected. False if there is one already; then hang up.
    pub fn open(&mut self, protocol: Protocol) -> bool {
        if self.session.is_some() || !self.output.is_empty() {
            return false;
        }
        self.input.clear();
        let session: Box<dyn Session> = match protocol {
            Protocol::UsbIp => Box::<usbip::Server>::default(),
            Protocol::Redir => Box::new(redir::Server::new(&mut self.output)),
        };
        self.session = Some((protocol, session));
        true
    }

    /// The computer has gone.
    pub fn close(&mut self) {
        self.output.clear();
        self.end();
    }

    fn end(&mut self) {
        // the next computer must find the phone as new
        if self.session.take().is_some_and(|(_, s)| s.uses()) {
            self.port.reset();
        }
    }

    pub fn is_open(&self) -> bool {
        self.session.is_some()
    }

    pub fn state(&self) -> State {
        match &self.session {
            Some((protocol, session)) if session.uses() => State::Connected(*protocol),
            _ => State::Waiting,
        }
    }

    /// Bytes from the computer.
    pub fn receive(&mut self, bytes: &[u8]) {
        let Some((_, session)) = &mut self.session else {
            return;
        };
        self.input.extend(bytes);
        let result = session.receive(&mut self.input, &mut self.port, &mut self.output);
        // What is left is an unfinished message, or came before the computer got the phone.
        if result.is_err() || self.input.len() > MAX_INPUT {
            self.end();
        }
    }

    /// Bytes for the computer. The host may leave in there what it could not send.
    pub fn output(&mut self) -> &mut Vec<u8> {
        &mut self.output
    }
}

impl UsbHost for Remote {
    fn poll(&mut self, now: Duration, device: &mut dyn UsbDevice) {
        let finished = self.port.poll(now, device);
        let Some((_, session)) = &mut self.session else {
            return;
        };
        if session.poll(finished, &mut self.port, &mut self.output).is_err() {
            self.end();
        }
    }
}
