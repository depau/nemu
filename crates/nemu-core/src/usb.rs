//! The two ends of a USB cable: a phone's controller on one, a computer on the other. Packets,
//! not registers, so neither knows how the other works.

use std::time::Duration;

/// How the phone's controller answers a packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Taken, or given.
    Done,
    /// Try again later.
    NotReady,
    /// The phone refuses: a request that it does not know, or a halted endpoint.
    Stalled,
}

/// The phone's end, at full speed.
pub trait UsbDevice {
    /// Has the phone switched on its pull-up? It goes off and on when the phone turns into
    /// another device.
    fn connected(&self) -> bool;
    /// Reset the bus: the phone forgets its address and configuration.
    fn reset(&mut self);
    /// Start a request on endpoint 0.
    fn setup(&mut self, request: [u8; 8]) -> Answer;
    /// Send a packet to the phone.
    fn send(&mut self, endpoint: u8, packet: &[u8]) -> Answer;
    /// Ask the phone for a packet and append it to `packet`.
    fn receive(&mut self, endpoint: u8, packet: &mut Vec<u8>) -> Answer;
    /// The controller's state, for a log.
    fn describe(&self) -> String {
        String::new()
    }
}

/// The computer's end.
pub trait UsbHost: Send {
    /// Do what is due at `now`, the phone's time since its start. Called every 31 µs of it
    /// or so while the cable is in, and once more when it is pulled out.
    fn poll(&mut self, now: Duration, device: &mut dyn UsbDevice);
}

/// The end of a cable without a phone.
pub struct Unplugged;

impl UsbDevice for Unplugged {
    fn connected(&self) -> bool {
        false
    }

    fn reset(&mut self) {}

    fn setup(&mut self, _: [u8; 8]) -> Answer {
        Answer::NotReady
    }

    fn send(&mut self, _: u8, _: &[u8]) -> Answer {
        Answer::NotReady
    }

    fn receive(&mut self, _: u8, _: &mut Vec<u8>) -> Answer {
        Answer::NotReady
    }
}
