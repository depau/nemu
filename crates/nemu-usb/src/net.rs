//! TCP connections for a [`Remote`].

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs};

use crate::{Protocol, Remote};

/// Stop reading while the other computer does not take this much.
const FULL: usize = 1 << 20;

/// Listens for computers that want the phone. Call [`Server::poll`] between runs of the
/// machine; nothing here waits.
pub struct Server {
    listeners: Vec<(Protocol, TcpListener)>,
    stream: Option<TcpStream>,
}

impl Server {
    /// Listen on exactly these addresses. Everybody who reaches one gets the phone.
    pub fn bind<A: ToSocketAddrs>(addresses: impl IntoIterator<Item = (Protocol, A)>) -> std::io::Result<Self> {
        let listeners = addresses.into_iter().map(|(protocol, address)| {
            let listener = TcpListener::bind(address)?;
            listener.set_nonblocking(true)?;
            Ok((protocol, listener))
        });
        Ok(Server { listeners: listeners.collect::<std::io::Result<_>>()?, stream: None })
    }

    /// Where it listens, for the texts that the user copies.
    pub fn addresses(&self) -> impl Iterator<Item = (Protocol, SocketAddr)> + '_ {
        self.listeners.iter().filter_map(|(p, l)| Some((*p, l.local_addr().ok()?)))
    }

    /// The computer that is connected.
    pub fn peer(&self) -> Option<SocketAddr> {
        self.stream.as_ref()?.peer_addr().ok()
    }

    pub fn poll(&mut self, remote: &mut Remote) {
        for (protocol, listener) in &self.listeners {
            // others wait in the queue of the system until the first one is gone
            if self.stream.is_some() {
                break;
            }
            let Ok((stream, _)) = listener.accept() else {
                continue;
            };
            let usable = stream.set_nonblocking(true).is_ok() && stream.set_nodelay(true).is_ok();
            if usable && remote.open(*protocol) {
                self.stream = Some(stream);
            }
        }
        if let Some(stream) = &mut self.stream {
            if !exchange(stream, remote) {
                self.stream = None;
                remote.close();
            }
        }
    }
}

/// False if the connection is over.
fn exchange(stream: &mut TcpStream, remote: &mut Remote) -> bool {
    let mut buffer = [0; 16384];
    while remote.is_open() && remote.output().len() < FULL {
        match stream.read(&mut buffer) {
            Ok(0) => return false,
            Ok(n) => remote.receive(&buffer[..n]),
            Err(e) if e.kind() == ErrorKind::WouldBlock => break,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
    while !remote.output().is_empty() {
        match stream.write(remote.output()) {
            Ok(n) => drop(remote.output().drain(..n)),
            Err(e) if e.kind() == ErrorKind::WouldBlock => return true,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
    remote.is_open()
}
