//! The USB cable of a phone: to a computer or a virtual machine over TCP, or to Nemu itself.

use std::fs::File;
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nemu_family_rap::RapMachine;
use nemu_usb::files::Outcome;
use nemu_usb::{net::Server, redir, usbip, Computer, Offer, Protocol, Remote, State};

pub use nemu_usb::usbip::BUS_ID;

use crate::network;
use crate::storage::reason;

/// So often, look whether the address is still there.
const LOOK: Duration = Duration::from_secs(2);

/// With the name of a file in this variable, everything that crosses the cable is written there,
/// for the search for faults. **The file has the user's data in it**, so only he can read it.
const LOG: &str = "NEMU_USB_LOG";

fn log() -> Option<Box<dyn Write + Send>> {
    let path = std::env::var_os(LOG)?;
    let mut options = File::options();
    options.append(true).create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    match options.open(&path) {
        Ok(file) => {
            eprintln!("recording the USB cable to {}; it has the phone's contacts and files in it", path.display());
            Some(Box::new(file))
        }
        Err(e) => {
            eprintln!("warning: cannot record the USB cable to {}: {e}", path.display());
            None
        }
    }
}

/// What the user plugs the cable into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Nothing,
    /// Whoever reaches this address of this device. **Neither protocol has a password**, so
    /// anything but [`End::THIS_COMPUTER`] is for the user to choose.
    Computer(IpAddr),
    Nemu,
}

impl End {
    pub const THIS_COMPUTER: End = End::Computer(IpAddr::V4(Ipv4Addr::LOCALHOST));
}

/// Where another computer or program can take the phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ports {
    pub address: IpAddr,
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
    /// With the address of the computer.
    Connected(Ports, IpAddr),
    /// This device no longer has the address. If it comes back, the cable goes on.
    NoNetwork(Ports),
    /// In Nemu, and what the phone offers there.
    Nemu(Offer),
}

/// The cable while it is in the phone.
pub(crate) enum Plugged {
    Lent { remote: Arc<Mutex<Remote>>, server: Server, ports: Ports, there: bool, looked: Instant },
    Nemu(Arc<Mutex<Computer>>),
}

impl Plugged {
    /// Plug the cable in. `None` for [`End::Nothing`].
    pub fn new(machine: &mut RapMachine, end: End) -> Result<Option<Self>, String> {
        let address = match end {
            End::Nothing => return Ok(None),
            End::Nemu => {
                let computer: Arc<Mutex<Computer>> = Default::default();
                if let Some(to) = log() {
                    computer.lock().unwrap().record(to);
                }
                machine.plug_usb(computer.clone());
                return Ok(Some(Plugged::Nemu(computer)));
            }
            End::Computer(address) => address,
        };
        if address.is_unspecified() {
            return Err("this is not one address but all of them".into());
        }
        let mut result = Err(String::new());
        // Another phone may have the usual ports.
        for n in 0..10 {
            let ports = Ports { address, usbip: usbip::TCP_PORT + n, redir: redir::TCP_PORT + n };
            result = Server::bind([(Protocol::UsbIp, (address, ports.usbip)), (Protocol::Redir, (address, ports.redir))])
                .map(|server| (server, ports))
                .map_err(|e| reason(&e));
            if result.is_ok() {
                break;
            }
        }
        let (server, ports) = result?;
        let remote: Arc<Mutex<Remote>> = Default::default();
        if let Some(to) = log() {
            remote.lock().unwrap().record(to);
        }
        machine.plug_usb(remote.clone());
        Ok(Some(Plugged::Lent { remote, server, ports, there: true, looked: Instant::now() }))
    }

    /// Move the data, between runs of the machine.
    pub fn poll(&mut self) -> Cable {
        match self {
            Plugged::Nemu(computer) => Cable::Nemu(computer.lock().unwrap().offer()),
            Plugged::Lent { remote, server, ports, there, looked } => {
                let mut remote = remote.lock().unwrap();
                server.poll(&mut remote);
                if looked.elapsed() > LOOK {
                    (*there, *looked) = (network::has(ports.address), Instant::now());
                }
                match (remote.state(), server.peer()) {
                    _ if !*there => Cable::NoNetwork(*ports),
                    (State::Connected(_), Some(peer)) => Cable::Connected(*ports, peer.ip()),
                    _ => Cable::Waiting(*ports),
                }
            }
        }
    }

    /// Nemu, if it is at the other end.
    pub fn computer(&self) -> Option<std::sync::MutexGuard<'_, Computer>> {
        match self {
            Plugged::Nemu(computer) => Some(computer.lock().unwrap()),
            Plugged::Lent { .. } => None,
        }
    }

    pub fn outcomes(&self) -> Vec<(u64, Outcome)> {
        self.computer().map_or_else(Vec::new, |mut c| c.outcomes())
    }
}
