//! Where others may come from: this computer, and the networks that the owner of a phone names.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};

/// A network that this device is in, by its own address there.
// ponytail: IPv4 only. Every home network has it; IPv6 needs scopes for its local addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Network {
    pub address: Ipv4Addr,
    /// How many leading bits the addresses in it share.
    pub prefix: u8,
}

/// Connections from one address that have not proved yet that they know the secret, and from
/// all. This computer may have eight phones, which all begin at once.
const UNPROVED_EACH: usize = 2;
const UNPROVED_HERE: usize = 8;
const UNPROVED: usize = 16;

impl Network {
    pub(crate) const HERE: Network = Network { address: Ipv4Addr::LOCALHOST, prefix: 8 };

    /// Only addresses that the Internet does not reach: private ones, and those that devices
    /// give themselves without a router.
    pub(crate) fn is_local(&self) -> bool {
        local(self.address) && (8..=30).contains(&self.prefix)
    }

    fn mask(&self) -> u32 {
        u32::MAX.checked_shl(32 - u32::from(self.prefix.min(32))).unwrap_or(0)
    }

    pub(crate) fn contains(&self, address: Ipv4Addr) -> bool {
        (address.to_bits() ^ self.address.to_bits()) & self.mask() == 0
    }

    pub(crate) fn broadcast(&self) -> Ipv4Addr {
        Ipv4Addr::from_bits(self.address.to_bits() | !self.mask())
    }
}

/// Not reachable from the Internet.
pub(crate) fn local(address: Ipv4Addr) -> bool {
    address.is_private() || address.is_link_local() || address.is_loopback()
}

pub(crate) fn v4(address: SocketAddr) -> Option<SocketAddrV4> {
    match address {
        SocketAddr::V4(a) => Some(a),
        SocketAddr::V6(_) => None,
    }
}

/// An open port in one network. It is bound to this device's address there, so other networks,
/// such as a mobile one, do not reach it at all.
pub(crate) struct Door {
    pub network: Network,
    pub port: u16,
    listener: TcpListener,
}

impl Door {
    /// Open the first of these ports that is free; 0 is any.
    pub fn open(network: Network, ports: impl IntoIterator<Item = u16>) -> io::Result<Self> {
        let mut result = Err(io::ErrorKind::AddrInUse.into());
        for port in ports {
            result = TcpListener::bind((network.address, port));
            if !matches!(&result, Err(e) if e.kind() == io::ErrorKind::AddrInUse) {
                break;
            }
        }
        let listener = result?;
        listener.set_nonblocking(true)?;
        Ok(Door { network, port: listener.local_addr()?.port(), listener })
    }

    /// The next connection from somebody in this network. `unproved` are the addresses of those
    /// that are not through yet; when they are too many, it is closed at once.
    pub fn accept(&self, unproved: impl Iterator<Item = Ipv4Addr> + Clone) -> Option<TcpStream> {
        // a limit, for one that connects faster than this
        for _ in 0..UNPROVED {
            let (stream, from) = self.listener.accept().ok()?;
            let Some(from) = v4(from).map(|a| *a.ip()).filter(|&a| self.network.contains(a)) else { continue };
            let each = if from.is_loopback() { UNPROVED_HERE } else { UNPROVED_EACH };
            if unproved.clone().filter(|&a| a == from).count() < each && unproved.clone().count() < UNPROVED {
                return Some(stream);
            }
        }
        None
    }
}

/// Shouts into a network that a phone is here, and hears others do so. Broadcasts, because
/// unlike multicast they need no permission or lock on Android \[M: KDE Connect does the same\].
pub(crate) struct Voice {
    socket: UdpSocket,
    to: Ipv4Addr,
}

impl Voice {
    /// It listens on the same port as the phone's [`Door`], so several phones on one computer
    /// all hear.
    pub fn new(door: &Door) -> io::Result<Self> {
        let to = door.network.broadcast();
        // Bound to its own address, a socket hears no broadcasts, except on Windows.
        let bind = if cfg!(windows) { door.network.address } else { to };
        let socket = UdpSocket::bind((bind, door.port))?;
        socket.set_broadcast(true)?;
        socket.set_nonblocking(true)?;
        Ok(Voice { socket, to })
    }

    pub fn shout(&self, message: &[u8], ports: impl IntoIterator<Item = u16>) {
        for port in ports {
            // nobody may hear it anyway
            let _ = self.socket.send_to(message, (self.to, port));
        }
    }

    pub fn hear(&self) -> Option<(Vec<u8>, Ipv4Addr)> {
        let mut buffer = [0; 256];
        let (len, from) = self.socket.recv_from(&mut buffer).ok()?;
        let IpAddr::V4(from) = from.ip() else { return None };
        Some((buffer[..len].to_vec(), from))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_network_knows_its_addresses() {
        let network = |address: [u8; 4], prefix| Network { address: address.into(), prefix };
        let home = network([192, 168, 1, 20], 24);
        assert!(home.contains([192, 168, 1, 200].into()) && !home.contains([192, 168, 2, 20].into()));
        assert_eq!(home.broadcast(), Ipv4Addr::new(192, 168, 1, 255));
        assert_eq!(network([172, 16, 5, 9], 20).broadcast(), Ipv4Addr::new(172, 16, 15, 255));
        assert!(home.is_local() && network([169, 254, 1, 1], 16).is_local());
        for (address, prefix) in [([8, 8, 8, 8], 24), ([100, 64, 0, 1], 10), ([192, 168, 1, 20], 32), ([10, 0, 0, 1], 0)] {
            assert!(!network(address, prefix).is_local(), "{address:?}/{prefix}");
        }
    }
}
