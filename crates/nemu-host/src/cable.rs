//! The USB cable from the phone to a computer or a virtual machine, over TCP.

use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};

use nemu_family_rap::RapMachine;
use nemu_usb::{net::Server, redir, usbip, Protocol, Remote, State};

pub use nemu_usb::usbip::BUS_ID;

/// The ports on this computer where a program can take the phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ports {
    /// USB/IP, for Linux and Windows.
    pub usbip: u16,
    /// usbredir, for virtual machines.
    pub redir: u16,
}

/// Where the cable is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cable {
    Unplugged,
    /// In the phone, and no computer at the other end yet.
    Waiting(Ports),
    Connected(Ports),
}

/// The cable while it is in the phone.
pub(crate) struct Plugged {
    remote: Arc<Mutex<Remote>>,
    server: Server,
    ports: Ports,
}

impl Plugged {
    /// Plug the cable in. Only programs on this computer reach it: neither protocol has a
    /// password.
    pub fn new(machine: &mut RapMachine) -> Result<Self, String> {
        let mut result = Err(String::new());
        // Another phone may have the usual ports.
        for n in 0..10 {
            let ports = Ports { usbip: usbip::TCP_PORT + n, redir: redir::TCP_PORT + n };
            let here = |port| (Ipv4Addr::LOCALHOST, port);
            result = Server::bind([(Protocol::UsbIp, here(ports.usbip)), (Protocol::Redir, here(ports.redir))])
                .map(|server| (server, ports))
                .map_err(|e| e.to_string());
            if result.is_ok() {
                break;
            }
        }
        let (server, ports) = result?;
        let remote: Arc<Mutex<Remote>> = Default::default();
        machine.plug_usb(remote.clone());
        Ok(Self { remote, server, ports })
    }

    /// Move the data, between runs of the machine.
    pub fn poll(&mut self) -> Cable {
        let mut remote = self.remote.lock().unwrap();
        self.server.poll(&mut remote);
        match remote.state() {
            State::Waiting => Cable::Waiting(self.ports),
            State::Connected(_) => Cable::Connected(self.ports),
        }
    }
}
