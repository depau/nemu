//! Where others may come from: this computer, and the networks that the owner of a phone names.

use std::cmp::Reverse;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};

/// A network that this device is in, by its own address there.
// ponytail: IPv4 only. Every home network has it; IPv6 needs scopes for its local addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Network {
    pub address: Ipv4Addr,
    /// How many leading bits the addresses in it share.
    pub prefix: u8,
    /// The server of a VPN often stands for the others, with an address of the network behind it.
    pub vpn: bool,
}

/// Connections from one address that have not proved yet that they know the secret, and from
/// all. A computer may have eight phones, which all begin at once. On this one, all others have
/// the same address, and a program that means harm too.
const UNPROVED_EACH: usize = 8;
const UNPROVED_HERE: usize = 64;
const UNPROVED: usize = 64;
/// So many are taken at once at most. If it were only a few, strangers could keep the queue of
/// the system full, and members would not get into it.
const AT_ONCE: usize = 32;

impl Network {
    /// This computer alone.
    pub(crate) fn here() -> Self {
        #[cfg(not(test))]
        let address = Ipv4Addr::LOCALHOST;
        // Tests that run at the same time must not meet, also not those of another process. Only
        // Linux has all these addresses. Elsewhere: --test-threads=1, and on macOS 127.0.0.9 and
        // 127.0.0.10 have to be added to `lo0`, see `tests.yml`.
        #[cfg(all(test, target_os = "linux"))]
        let address = {
            thread_local!(static ADDRESS: Ipv4Addr = random_here());
            ADDRESS.with(|a| *a)
        };
        #[cfg(all(test, not(target_os = "linux")))]
        let address = Ipv4Addr::new(127, 0, 0, 9);
        Network { address, prefix: 8, vpn: false }
    }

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

    /// Can a connection from this address have come through it?
    pub(crate) fn may_send(&self, from: Ipv4Addr) -> bool {
        self.contains(from) || self.vpn && local(from)
    }

    pub(crate) fn broadcast(&self) -> Ipv4Addr {
        Ipv4Addr::from_bits(self.address.to_bits() | !self.mask())
    }
}

/// Another address of this computer than that of [`Network::here`].
#[cfg(test)]
pub(crate) fn random_here() -> Ipv4Addr {
    #[cfg(target_os = "linux")]
    {
        let [a, b, c] = crate::random();
        Ipv4Addr::new(127, a, b, c.clamp(1, 254))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Ipv4Addr::new(127, 0, 0, 10)
    }
}

/// Not reachable from the Internet. 100.64.0.0/10 is for networks behind a provider's router, and
/// VPNs such as Tailscale use it.
pub(crate) fn local(address: Ipv4Addr) -> bool {
    let [a, b, ..] = address.octets();
    address.is_private() || address.is_link_local() || address.is_loopback() || a == 100 && b & 0xC0 == 64
}

/// This device's address on the way to another one. The system chooses the way; nothing is sent.
pub(crate) fn way(to: Ipv4Addr) -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((to, 9)).ok()?;
    Some(*v4(socket.local_addr().ok()?)?.ip())
}

/// Can `to` be reached through one of these networks? A VPN may lead beyond its own block.
pub(crate) fn leads(networks: impl IntoIterator<Item = Network>, to: Ipv4Addr) -> bool {
    let mut near = networks.into_iter().filter(|n| n.may_send(to)).peekable();
    let route = near.peek().and_then(|_| way(to));
    near.any(|n| leads_via(n, to, route))
}

fn leads_via(network: Network, to: Ipv4Addr, route: Option<Ipv4Addr>) -> bool {
    network.may_send(to) && (to.is_loopback() || route == Some(network.address))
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

    /// The next connections from somebody in this network. Ask [`make_room`] for each.
    pub fn accept(&self) -> impl Iterator<Item = (TcpStream, Ipv4Addr)> + '_ {
        let new = std::iter::from_fn(|| self.listener.accept().ok()).take(AT_ONCE);
        let new = new.filter_map(|(stream, from)| Some((stream, *v4(from)?.ip())));
        new.filter(|(_, from)| self.network.may_send(*from))
    }
}

/// Which connection has to go so that a new one from this address gets a place? `unproved` are
/// the addresses of those that have not proved themselves, the oldest first.
///
/// There is always a place for a new one, so nobody can keep others out by taking all. It is the
/// place of the oldest one from the address that has most. A member says its first message as
/// soon as it is connected, so it has proved itself before others push it out.
pub(crate) fn make_room(from: Ipv4Addr, unproved: &[Ipv4Addr]) -> Option<usize> {
    let count = |address| unproved.iter().filter(|&&a| a == address).count();
    if count(from) >= if from.is_loopback() { UNPROVED_HERE } else { UNPROVED_EACH } {
        return unproved.iter().position(|a| *a == from);
    }
    if unproved.len() < UNPROVED {
        return None;
    }
    unproved.iter().enumerate().min_by_key(|(i, a)| (Reverse(count(**a)), *i)).map(|(i, _)| i)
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
        let network = |address: [u8; 4], prefix| Network { address: address.into(), prefix, vpn: false };
        let home = network([192, 168, 1, 20], 24);
        assert!(home.contains([192, 168, 1, 200].into()) && !home.contains([192, 168, 2, 20].into()));
        assert_eq!(home.broadcast(), Ipv4Addr::new(192, 168, 1, 255));
        assert_eq!(network([172, 16, 5, 9], 20).broadcast(), Ipv4Addr::new(172, 16, 15, 255));
        assert!(home.is_local() && network([169, 254, 1, 1], 16).is_local() && network([100, 127, 0, 1], 10).is_local());
        let vpn = Network { vpn: true, ..network([10, 61, 0, 2], 8) };
        assert!(vpn.may_send([192, 168, 3, 231].into()) && !vpn.may_send([8, 8, 8, 8].into()));
        assert!(!home.may_send([192, 168, 3, 231].into()));
        for (address, prefix) in [([8, 8, 8, 8], 24), ([100, 128, 0, 1], 10), ([192, 168, 1, 20], 32), ([10, 0, 0, 1], 0)] {
            assert!(!network(address, prefix).is_local(), "{address:?}/{prefix}");
        }
    }

    #[test]
    fn a_vpn_can_lead_to_a_local_address_beyond_its_block() {
        let vpn = Network { address: [10, 61, 0, 2].into(), prefix: 24, vpn: true };
        let other = [192, 168, 3, 231].into();
        assert!(leads_via(vpn, other, Some(vpn.address)));
        assert!(!leads_via(Network { vpn: false, ..vpn }, other, Some(vpn.address)));
        assert!(!leads_via(vpn, other, Some([10, 62, 0, 2].into())));
        assert!(!leads_via(vpn, [8, 8, 8, 8].into(), Some(vpn.address)));
        assert!(leads([Network { address: [127, 0, 0, 1].into(), prefix: 24, vpn: true }], [127, 1, 0, 1].into()));
    }

    #[test]
    fn there_is_always_room() {
        let [a, b, c] = [1, 2, 3].map(|n| Ipv4Addr::new(192, 168, 1, n));
        assert_eq!(make_room(a, &[]), None);
        assert_eq!(make_room(a, &[a; UNPROVED_EACH - 1]), None);
        // who has too many pushes out its own oldest one
        let mut list = vec![b];
        list.extend([a; UNPROVED_EACH]);
        assert_eq!(make_room(a, &list), Some(1));
        assert_eq!(make_room(b, &list), None);
        // many addresses together push out the one that has most, not the one that waits longest
        let mut list = vec![c];
        list.extend((10..).map(|n| Ipv4Addr::new(192, 168, 1, n)).take(UNPROVED - 3));
        list.extend([b; 2]);
        assert_eq!(make_room(a, &list), Some(UNPROVED - 2));
    }
}
