//! What is behind the data connection of a phone: a page of Nemu's own, and the internet if the
//! phone's user wants that.
//!
//! The phone's TCP connections end here, in smoltcp, and each goes on as an ordinary socket of
//! this computer. UDP is passed on in the same way, and names are asked of this computer. So it
//! needs no rights, and nothing from outside can connect to the phone.
//!
//! **A program on the phone must not reach the user's own network.** So only public addresses
//! are called ([`is_public`]). It is the address of the socket that is checked, not the name.
//! This is not a routing firewall: public-address services behind the normal gateway, a full
//! VPN, or administrator-made routes that preserve the normal source address can still be reached.

use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::mpsc::{channel, sync_channel, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError, TrySendError};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant as WallInstant};

use nemu_family_rap::{HOST, LONGEST, PHONE};
use smoltcp::iface::{Config, Interface, SocketHandle, SocketSet};
use smoltcp::phy::{Checksum, ChecksumCapabilities, Device, DeviceCapabilities, Medium, RxToken, TxToken};
use smoltcp::socket::tcp::{self, Socket, SocketBuffer};
use smoltcp::time::Instant;
use smoltcp::wire::{HardwareAddress, IpAddress, IpCidr, IpListenEndpoint, IpProtocol, Ipv4Packet, Ipv4Repr, TcpPacket, UdpPacket, UdpRepr};

use crate::wap::{self, Gateway};
use crate::web::{Session, Way};
use crate::certificates::Authority;
use crate::https::{CertificateFault, SecureError};

/// Connections that the phone can have at once: a browser of its time opens 2 to 4 for a page.
const CALLS: usize = 32;
/// UDP is not connected; it is remembered who talked with whom, as in a home router.
const TALKS: usize = 16;
const TALK_ENDS: Duration = Duration::from_secs(60);
/// Threads that wait for somebody to pick up or for a name, across all phones and restarts.
const THREADS: usize = 32;
static WORKERS: AtomicUsize = AtomicUsize::new(0);

/// A worker keeps its slot until it exits, even after its phone has gone.
pub(crate) struct Worker;

impl Worker {
    pub(crate) fn take() -> Option<Self> {
        WORKERS.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < THREADS).then_some(n + 1)).ok().map(|_| Worker)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        WORKERS.fetch_sub(1, Ordering::Relaxed);
    }
}
/// What waits in one connection, to the phone and from it.
const DOWN: usize = 32 * 1024;
const UP: usize = 16 * 1024;
/// Packets that wait for the phone's slow radio. What they carry is still in `DOWN`.
const PACKETS: usize = 4;
/// With so many the phone is not heard any more: answers to it do not count in `PACKETS`.
const ANSWERS: usize = 32;
/// How long the other side may take to pick up, and either side to say nothing at all.
const PICK_UP: Duration = Duration::from_secs(20);
pub(crate) const SILENCE: Duration = Duration::from_secs(300);
/// How long the phone may take to say that it is its browser. A server may also be the one that speaks first.
const DECISION: Duration = Duration::from_secs(3);
pub(crate) mod local;
use crate::if_addrs;
use crate::phones::Centre;

const NEMU: Ipv4Addr = Ipv4Addr::new(HOST[0], HOST[1], HOST[2], HOST[3]);
const THE_PHONE: Ipv4Addr = Ipv4Addr::new(PHONE[0], PHONE[1], PHONE[2], PHONE[3]);
const DNS: u16 = 53;
const HTTP: u16 = 80;
/// How many names and their addresses are remembered, so that each name gets an address of its own.
const NAMES: usize = 1024;
/// The benchmarking range used for names, 198.18.0.0/15.
const NAMES_BASE: u32 = 0xC6120000;
const NAMES_RANGE: u32 = 0x20000;

fn is_name_address(address: Ipv4Addr) -> bool {
    let [a, b, ..] = address.octets();
    a == 198 && (b == 18 || b == 19)
}

/// Is this an address on the internet, and not one in the network of this computer?
pub(crate) fn is_public(address: Ipv4Addr) -> bool {
    let [a, b, c, _] = address.octets();
    // IANA's registry of special addresses. From 224 on: multicast, reserved and broadcast.
    let special = match (a, b, c) {
        (0 | 10 | 127 | 224.., _, _) => true,
        (100, 64..=127, _) => true,
        (169, 254, _) | (192, 168, _) => true,
        (172, 16..=31, _) => true,
        (192, 0, 0 | 2) | (192, 31, 196) | (192, 52, 193) | (192, 88, 99) | (192, 175, 48) => true,
        (198, 51, 100) | (203, 0, 113) => true,
        (198, 18 | 19, _) => true,
        _ => false,
    };
    if special {
        return false;
    }
    let Ok(interfaces) = if_addrs::get_if_addrs() else { return false };
    let Some(source) = source_address(address) else { return false };
    if source == address || source.is_loopback() || source.is_unspecified() {
        return false;
    }
    // A source outside this list means the list is incomplete, not that the network is public.
    if !interfaces.iter().any(|interface| interface.ip() == IpAddr::V4(source))
        || interfaces.iter().any(|interface| match &interface.addr {
            if_addrs::IfAddr::V4(own) => on_own_network(address, own),
            _ => false,
        })
    {
        return false;
    }
    // A different source usually means a split VPN, a policy route, or another local link.
    // A full VPN is allowed. Routes through the normal gateway cannot be distinguished here.
    let (Some(first), Some(second)) = (source_address(Ipv4Addr::new(1, 1, 1, 1)), source_address(Ipv4Addr::new(9, 9, 9, 9))) else {
        return false;
    };
    source == first || source == second
}

fn on_own_network(address: Ipv4Addr, own: &if_addrs::Ifv4Addr) -> bool {
    let mask = u32::from(own.netmask);
    address == own.ip || mask != 0 && u32::from(own.ip) & mask == u32::from(address) & mask
}

/// Ask the kernel which source it would use. UDP connect sends no packet.
pub(crate) fn source_address(target: Ipv4Addr) -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((target, DNS)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(source) => Some(source),
        _ => None,
    }
}

/// The packets between the phone and smoltcp.
#[derive(Default)]
struct Wire {
    from_phone: VecDeque<Vec<u8>>,
    to_phone: VecDeque<Vec<u8>>,
}

struct Incoming(Vec<u8>);
struct Outgoing<'a>(&'a mut VecDeque<Vec<u8>>);

impl RxToken for Incoming {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(&self.0)
    }
}

impl TxToken for Outgoing<'_> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        let mut packet = vec![0; len];
        let result = f(&mut packet);
        self.0.push_back(packet);
        result
    }
}

impl Device for Wire {
    type RxToken<'a> = Incoming;
    type TxToken<'a> = Outgoing<'a>;

    fn receive(&mut self, _: Instant) -> Option<(Incoming, Outgoing<'_>)> {
        Some((Incoming(self.from_phone.pop_front()?), Outgoing(&mut self.to_phone)))
    }

    fn transmit(&mut self, _: Instant) -> Option<Outgoing<'_>> {
        (self.to_phone.len() < PACKETS).then(|| Outgoing(&mut self.to_phone))
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut capabilities = DeviceCapabilities::default();
        capabilities.medium = Medium::Ip;
        capabilities.max_transmission_unit = LONGEST;
        capabilities
    }
}

/// Who a TCP connection of the phone is with.
enum Peer {
    /// Nemu itself; the request so far.
    Page(local::Local),
    /// It is not known yet whether this is the phone's browser. What the phone says stays in the socket until then.
    Undecided { since: WallInstant, proxy: Proxy },
    ProxyRequest { request: Vec<u8>, proxy: Proxy },
    /// And what goes to the phone now, and how much of it is there.
    ProxyWaiting(ProxyJob, Vec<u8>, usize),
    ProxyAnswer(Vec<u8>, usize),
    Calling(Receiver<Option<TcpStream>>),
    /// Nemu answers the phone's own TLS after the site's certificate has been checked.
    Secure(SecureJob),
    Open(TcpStream),
    /// Nobody any more. What is on its way to the phone still goes there.
    Gone,
}

/// What Nemu needs to ask a site for the phone's browser.
struct Proxy {
    to: SocketAddrV4,
    allowed: fn(Ipv4Addr) -> bool,
    threads: Arc<()>,
    web: Option<Arc<Session>>,
}

struct ProxyJob {
    answer: Receiver<Vec<u8>>,
    cancel: Arc<crate::https::Cancel>,
}

impl Drop for ProxyJob {
    fn drop(&mut self) { self.cancel.stop(); }
}

struct Call {
    port: u16,
    to: SocketAddrV4,
    handle: SocketHandle,
    peer: Peer,
    app: App,
}

/// What a name asked of this computer turned out to be, for the phone and for us.
struct Answer {
    question: Question,
    port: u16,
    addresses: Vec<Ipv4Addr>,
}

/// One name the phone asked about, and the address of its own that Nemu gave it.
struct NameEntry {
    virtual_address: Ipv4Addr,
    real_address: Ipv4Addr,
    name: String,
    last_used: WallInstant,
}

/// A secure connection of the phone, answered by Nemu after the site has been checked.
struct SecureJob {
    /// Raw bytes from the phone to the thread that speaks to the site.
    to_thread: SyncSender<Vec<u8>>,
    /// One chunk of the phone's bytes that did not fit in the channel yet.
    to_thread_pending: Vec<u8>,
    /// Raw bytes from the thread to the phone.
    from_thread: Receiver<Vec<u8>>,
    /// What is still to go to the phone, and how much of it has gone.
    pending: Vec<u8>,
    sent: usize,
    /// Stops the thread when the phone goes.
    cancel: Arc<crate::https::Cancel>,
}

impl Drop for SecureJob {
    fn drop(&mut self) { self.cancel.stop(); }
}

struct Talk {
    port: u16,
    /// The address the phone talks to, which may be a name's own address.
    to: SocketAddrV4,
    /// The real address it stands for.
    real: SocketAddrV4,
    socket: UdpSocket,
    used: Instant,
    checked: WallInstant,
}

pub(crate) struct Internet {
    on: bool,
    /// The code of the phone, such as `RM-561`, so Nemu's page is for it.
    code: String,
    /// The port on which [`https`](crate::https) follows redirects, if it may.
    proxy: Option<u16>,
    /// Whether Nemu may answer secure pages itself.
    secure: bool,
    /// The authority that signs the leaves for secure pages, if the phone has one.
    authority: Option<Arc<Authority>>,
    /// Each name that got an address of its own, and the real address it stands for.
    names: Vec<NameEntry>,
    /// The next off-heap address to give a name.
    next_name: u32,
    /// The pages, if they are made simple.
    web: Option<Arc<Session>>,
    centre: Option<Centre>,
    wire: Wire,
    stack: Interface,
    sockets: SocketSet<'static>,
    calls: Vec<Call>,
    talks: Vec<Talk>,
    /// Answers about names, as packets for the phone.
    answers: (Sender<Answer>, Receiver<Answer>),
    /// For a browser that does not know the web.
    wap: Gateway,
    /// One may still come.
    asked: bool,
    /// Each of the [`THREADS`] has a copy.
    threads: Arc<()>,
    /// [`is_public`], but for tests.
    allowed: fn(Ipv4Addr) -> bool,
}

impl Internet {
    /// `on`: the phone's user wants the internet. Otherwise there is only the page.
    pub fn new(on: bool) -> Self {
        Self::with_proxy(on, false, false)
    }

    pub fn with_proxy(on: bool, proxy: bool, simplify: bool) -> Self {
        Self::with_secure(on, proxy, simplify, None, crate::model::first().model.clone())
    }

    /// The same, with the authority that answers secure pages for this phone, and the code of the phone.
    pub fn with_secure(on: bool, proxy: bool, simplify: bool, authority: Option<Arc<Authority>>, code: String) -> Self {
        let mut wire = Wire::default();
        let mut stack = Interface::new(Config::new(HardwareAddress::Ip), &mut wire, Instant::ZERO);
        stack.update_ip_addrs(|addresses| addresses.push(IpCidr::new(IpAddress::Ipv4(NEMU), 24)).unwrap());
        // It answers for every address.
        stack.set_any_ip(true);
        stack.routes_mut().add_default_ipv4_route(NEMU).unwrap();
        Internet {
            on,
            code,
            proxy: (proxy || simplify).then_some(HTTP),
            secure: proxy,
            authority,
            names: Vec::new(),
            next_name: 1,
            web: (on && simplify).then(Arc::default),
            centre: None,
            wire,
            stack,
            sockets: SocketSet::new(vec![]),
            calls: vec![],
            talks: vec![],
            answers: channel(),
            wap: Gateway::default(),
            asked: false,
            threads: Arc::default(),
            allowed: is_public,
        }
    }

    pub fn set_message_centre(&mut self, centre: Option<Centre>) {
        self.centre = centre;
    }

    /// The phone's connection has ended: hang up everywhere.
    pub fn reset(&mut self) {
        if self.asked || !self.wap.is_idle() || !self.calls.is_empty() || !self.talks.is_empty() || !self.wire.to_phone.is_empty() {
            let (authority, secure, names, next_name, code) = (self.authority.clone(), self.secure, std::mem::take(&mut self.names), self.next_name, self.code.clone());
            *self = Internet { centre: self.centre.take(), threads: self.threads.clone(), allowed: self.allowed, proxy: self.proxy,
                authority, secure, names, next_name, web: self.web.clone(), code, wap: std::mem::take(&mut self.wap).hang_up(), ..Internet::new(self.on) };
        }
    }

    /// For this phone after it went back to a snapshot, with the user's settings of now. Nothing is open
    /// any more. The phone may think so; it is told when it sends something there. What it may remember
    /// stays as long as it can: the addresses of names, and the pages made simple.
    pub fn after_snapshot(&mut self, settings: &crate::storage::Settings, authority: Option<Arc<Authority>>) -> Self {
        let new = Self::with_secure(settings.internet, settings.https_proxy, settings.simplify_pages, authority, self.code.clone());
        Internet { names: std::mem::take(&mut self.names), next_name: self.next_name, threads: self.threads.clone(), allowed: self.allowed,
            web: new.web.as_ref().map(|web| self.web.as_ref().unwrap_or(web).clone()), wap: std::mem::take(&mut self.wap).hang_up(), ..new }
    }

    #[cfg(test)]
    pub fn code(&self) -> &str { &self.code }

    pub fn is_on(&self) -> bool {
        self.on
    }

    /// The phone's user does not want the internet any more: hang up, and leave only the page.
    pub fn switch_off(&mut self) {
        let (authority, secure, names, next_name, code) = (self.authority.clone(), self.secure, std::mem::take(&mut self.names), self.next_name, self.code.clone());
        *self = Internet { centre: self.centre.take(), threads: self.threads.clone(), allowed: self.allowed,
            authority, secure, names, next_name, code, wap: std::mem::take(&mut self.wap).hang_up(), ..Internet::new(false) };
    }

    /// What the user wants now. What is open goes on, unless the internet ends.
    pub fn switch(&mut self, on: bool, simplify: bool) {
        if !on {
            return if self.on { self.switch_off() };
        }
        self.on = true;
        self.proxy = (self.secure || simplify).then_some(HTTP);
        self.web = simplify.then(|| self.web.take().unwrap_or_default());
    }

    /// A packet from the phone. `time` is the phone's, since its start.
    pub fn from_phone(&mut self, time: Duration, packet: Vec<u8>) {
        let now = instant(time);
        let Ok(ip) = Ipv4Packet::new_checked(&packet[..]) else { return };
        if self.wire.to_phone.len() >= ANSWERS || ip.src_addr() != THE_PHONE || ip.more_frags() || ip.frag_offset() != 0 {
            return;
        }
        let to = ip.dst_addr();
        match ip.next_header() {
            IpProtocol::Tcp => {
                let Ok(tcp) = TcpPacket::new_checked(ip.payload()) else { return };
                if tcp.syn() && !tcp.ack() {
                    self.call(tcp.src_port(), SocketAddrV4::new(to, tcp.dst_port()));
                }
                self.wire.from_phone.push_back(packet);
                self.stack.poll(now, &mut self.wire, &mut self.sockets);
            }
            IpProtocol::Udp => {
                let Ok(udp) = UdpPacket::new_checked(ip.payload()) else { return };
                let (port, to) = (udp.src_port(), SocketAddrV4::new(to, udp.dst_port()));
                if *to.ip() == NEMU && to.port() == DNS {
                    self.question(port, udp.payload());
                } else if matches!(to.port(), wap::PLAIN | wap::SESSION) && crate::model::known(&self.code).is_ok_and(|model| model.wap()) {
                    self.wap.from_phone(time, port, to, udp.payload(), &self.code, self.on, self.allowed);
                } else {
                    self.talk(now, port, to, udp.payload());
                }
            }
            _ => {}
        }
    }

    /// The next packet for the phone.
    pub fn to_phone(&mut self) -> Option<Vec<u8>> {
        self.wire.to_phone.pop_front()
    }

    /// Move what has come in on this computer's sockets. Often, as long as the phone runs.
    pub fn poll(&mut self, now: Duration) {
        while self.wire.to_phone.len() < PACKETS {
            let Some((from, port, data)) = self.wap.poll(now) else { break };
            self.wire.to_phone.push_back(datagram(from, port, &data));
        }
        let now = instant(now);
        while let Ok(answer) = self.answers.1.try_recv() {
            let addresses = if answer.addresses.is_empty() {
                None
            } else if self.secure {
                self.name_address(&answer.question.name, answer.addresses[0]).map(|address| vec![address])
            } else {
                Some(answer.addresses.clone())
            };
            let packet = datagram(SocketAddrV4::new(NEMU, DNS), answer.port, &answer.question.answer(addresses));
            self.wire.to_phone.push_back(packet);
        }
        let wire = &mut self.wire;
        let allowed = self.allowed;
        let real_now = WallInstant::now();
        self.talks.retain_mut(|talk| {
            if real_now.duration_since(talk.checked) >= Duration::from_secs(1) {
                talk.checked = real_now;
                if !allowed(*talk.real.ip()) {
                    return false;
                }
            }
            let mut data = [0; LONGEST];
            while wire.to_phone.len() < PACKETS {
                match talk.socket.recv(&mut data) {
                    // one that was too long is cut, and of no use
                    Ok(n) if n <= LONGEST - 28 => {
                        talk.used = now;
                        wire.to_phone.push_back(datagram(talk.to, talk.port, &data[..n]));
                    }
                    Ok(_) => {}
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(_) => return false,
                }
            }
            talk.used + TALK_ENDS.into() > now
        });
        if self.calls.is_empty() {
            return;
        }
        for call in &mut self.calls {
            call.peer.poll(self.sockets.get_mut(call.handle), self.on, &mut self.centre, &mut call.app);
        }
        self.stack.poll(now, &mut self.wire, &mut self.sockets);
        self.calls.retain(|call| {
            let socket = self.sockets.get::<Socket>(call.handle);
            // One that was given up knows its phone until that is told. One that still listens
            // did not like the phone's first packet.
            let open = socket.remote_endpoint().is_some();
            if !open {
                self.sockets.remove(call.handle);
            }
            open
        });
    }

    /// The phone opens a connection. If nobody takes it, smoltcp refuses it.
    fn call(&mut self, port: u16, to: SocketAddrV4) {
        if self.calls.len() == CALLS || self.calls.iter().any(|call| (call.port, call.to) == (port, to)) {
            return; // the latter asks again
        }
        let mut real = to;
        let mut secure_name = None;
        if self.secure && is_name_address(*to.ip()) {
            let Some((name, address)) = self.lookup_name(*to.ip()) else { return }; // it asks again
            real = SocketAddrV4::new(address, to.port());
            secure_name = Some(name);
        }
        // Without the internet, the page is everywhere and says so.
        let peer = if real.port() == HTTP && (*real.ip() == NEMU || !self.on) {
            Peer::Page(local::Local::new(*real.ip() == NEMU, self.code.clone(), self.allowed))
        } else if self.on && self.secure && real.port() == 443 && (self.allowed)(*real.ip()) {
            let Some(name) = secure_name else { return };
            let Some(authority) = self.authority.clone() else { return };
            let Some(permit) = Worker::take() else { return };
            let (to_thread, from_phone) = sync_channel(4);
            let (to_phone, from_thread) = sync_channel(4);
            let cancel = Arc::new(crate::https::Cancel::default());
            let worker_cancel = cancel.clone();
            let (thread, allowed, address) = (self.threads.clone(), self.allowed, *real.ip());
            let work = move || {
                let (_thread, _permit) = (thread, permit);
                secure(name, address, authority, allowed, from_phone, to_phone, &worker_cancel);
            };
            if thread::Builder::new().name("nemu-secure".into()).spawn(work).is_err() {
                return;
            }
            Peer::Secure(SecureJob { to_thread, to_thread_pending: vec![], from_thread, pending: vec![], sent: 0, cancel })
        } else if self.web.is_some() && *real.ip() == NEMU && real.port() == crate::web::PORT {
            Peer::ProxyRequest { request: vec![], proxy: self.proxy_to(real) }
        } else if self.on && self.proxy == Some(real.port()) && (self.allowed)(*real.ip()) {
            Peer::Undecided { since: WallInstant::now(), proxy: self.proxy_to(real) }
        } else if self.on && (self.allowed)(*real.ip()) {
            let Some(peer) = Peer::calling(real, self.allowed, &self.threads) else { return };
            peer
        } else {
            return;
        };
        let mut socket = Socket::new(SocketBuffer::new(vec![0; UP]), SocketBuffer::new(vec![0; DOWN]));
        socket.set_timeout(Some(SILENCE.into()));
        let endpoint = IpListenEndpoint { addr: Some(IpAddress::Ipv4(*to.ip())), port: to.port() };
        if socket.listen(endpoint).is_ok() {
            self.calls.push(Call { port, to, handle: self.sockets.add(socket), peer, app: App::default() });
        }
    }

    fn proxy_to(&self, to: SocketAddrV4) -> Proxy {
        Proxy { to, allowed: self.allowed, threads: self.threads.clone(), web: self.web.clone() }
    }

    /// UDP from the phone to somebody.
    fn talk(&mut self, now: Instant, port: u16, to: SocketAddrV4, data: &[u8]) {
        let mut real = to;
        if self.secure && is_name_address(*to.ip()) {
            let Some((_, address)) = self.lookup_name(*to.ip()) else { return };
            real = SocketAddrV4::new(address, to.port());
        }
        if !self.on || real.port() == 0 || !(self.allowed)(*real.ip()) {
            return;
        }
        let i = match self.talks.iter().position(|talk| (talk.port, talk.to) == (port, to)) {
            Some(i) => i,
            None => {
                // A connected socket only hears the one that it talks to.
                let open = || {
                    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
                    socket.connect(real)?;
                    // A port-specific policy route may differ from the address-only probe.
                    if !source_address(*real.ip()).is_some_and(|source| socket.local_addr().is_ok_and(|local| local.ip() == IpAddr::V4(source))) {
                        return Err(ErrorKind::PermissionDenied.into());
                    }
                    socket.set_nonblocking(true)?;
                    std::io::Result::Ok(socket)
                };
                let Ok(socket) = open() else { return };
                if self.talks.len() == TALKS {
                    let oldest = (0..TALKS).min_by_key(|&i| self.talks[i].used).unwrap();
                    self.talks.swap_remove(oldest);
                }
                self.talks.push(Talk { port, to, real, socket, used: now, checked: WallInstant::now() });
                self.talks.len() - 1
            }
        };
        self.talks[i].used = now;
        let _ = self.talks[i].socket.send(data); // it may get lost, as everywhere
    }

    /// The name and real address behind one of the addresses Nemu gave out, if it still knows it.
    fn lookup_name(&mut self, address: Ipv4Addr) -> Option<(String, Ipv4Addr)> {
        let entry = self.names.iter_mut().find(|entry| entry.virtual_address == address)?;
        entry.last_used = WallInstant::now();
        Some((entry.name.clone(), entry.real_address))
    }

    /// The address of its own for a name, stable while the name is remembered.
    fn name_address(&mut self, name: &str, real: Ipv4Addr) -> Option<Ipv4Addr> {
        if let Some(entry) = self.names.iter_mut().find(|entry| entry.name.eq_ignore_ascii_case(name)) {
            entry.real_address = real;
            entry.last_used = WallInstant::now();
            return Some(entry.virtual_address);
        }
        if self.names.len() == NAMES {
            let oldest = {
                let in_use = |address: Ipv4Addr| self.calls.iter().any(|call| *call.to.ip() == address)
                    || self.talks.iter().any(|talk| *talk.to.ip() == address);
                self.names.iter().enumerate().filter(|(_, entry)| !in_use(entry.virtual_address))
                    .min_by_key(|(_, entry)| entry.last_used).map(|(i, _)| i)
            };
            let Some(oldest) = oldest else { return None };
            self.names.remove(oldest);
        }
        let address = self.allocate_name_address()?;
        self.names.push(NameEntry { virtual_address: address, real_address: real, name: name.to_string(), last_used: WallInstant::now() });
        Some(address)
    }

    fn allocate_name_address(&mut self) -> Option<Ipv4Addr> {
        for _ in 0..NAMES_RANGE {
            let offset = self.next_name % NAMES_RANGE;
            self.next_name = (self.next_name + 1) % NAMES_RANGE;
            if offset == 0 || offset == NAMES_RANGE - 1 { continue; }
            let address = Ipv4Addr::from(NAMES_BASE + offset);
            if !self.names.iter().any(|entry| entry.virtual_address == address) {
                return Some(address);
            }
        }
        None
    }

    /// The phone asks for the address of a name.
    fn question(&mut self, port: u16, query: &[u8]) {
        let Some(question) = Question::read(query) else { return };
        let from = SocketAddrV4::new(NEMU, DNS);
        // The real nokia.mobi is dead, and so Nemu answers for it, as for its own name.
        let own = question.name.eq_ignore_ascii_case("nemu") || question.name.eq_ignore_ascii_case("nokia.mobi") || question.name.eq_ignore_ascii_case("www.nokia.mobi") || !self.on || self.web.is_some() && question.name.to_ascii_lowercase().ends_with(crate::web::SUFFIX);
        if own || !question.wants_address {
            let answer = question.answer(Some(if own { vec![NEMU] } else { vec![] }));
            return self.wire.to_phone.push_back(datagram(from, port, &answer));
        }
        if Arc::strong_count(&self.threads) > THREADS {
            return; // the phone asks again
        }
        let Some(permit) = Worker::take() else { return };
        let (sender, thread, allowed) = (self.answers.0.clone(), self.threads.clone(), self.allowed);
        let look_up = move || {
            let (_thread, _permit) = (thread, permit);
            let found = (&question.name[..], 0).to_socket_addrs().ok();
            // An address that may not be called is not told either, nor that there is one: names in
            // the user's network are not the phone's business.
            let addresses = found.map(|found| {
                let v4 = found.filter_map(|a| match a.ip() {
                    IpAddr::V4(a) => Some(a),
                    IpAddr::V6(a) => a.to_ipv4_mapped(),
                });
                v4.filter(|a| allowed(*a)).take(8).collect::<Vec<_>>()
            });
            let addresses = addresses.unwrap_or_default();
            let _ = sender.send(Answer { question, port, addresses });
        };
        self.asked = thread::Builder::new().name("nemu-name".into()).spawn(look_up).is_ok() || self.asked;
    }
}

/// Feed `bytes` to the phone's TLS connection, draining what it says and what it decrypted
/// whenever that can go now. Returns how many bytes of `bytes` were used; the rest waits while
/// the phone is not taking its own bytes. Err means the connection or the phone ended.
pub(crate) fn exchange(
    phone: &mut crate::legacy_tls::Connection, bytes: &[u8], to_phone: &SyncSender<Vec<u8>>,
    plaintext: &mut dyn FnMut(&[u8]) -> bool,
) -> Result<usize, ()> {
    let mut used = 0;
    loop {
        if !phone.outgoing().is_empty() {
            let out = phone.outgoing().to_vec();
            match to_phone.try_send(out.clone()) {
                Ok(()) => phone.sent(out.len()),
                Err(TrySendError::Full(_)) => return Ok(used),
                Err(TrySendError::Disconnected(_)) => return Err(()),
            }
        }
        if !phone.plaintext().is_empty() {
            let plain = phone.plaintext().to_vec();
            phone.consumed(plain.len());
            if !plaintext(&plain) { return Err(()); }
        }
        if used == bytes.len() { return Ok(used); }
        let step = match phone.feed(&bytes[used..]) {
            Ok(0) => {
                if phone.outgoing().is_empty() && phone.plaintext().is_empty() { return Ok(used); }
                0
            }
            Ok(step) => step,
            Err(_) => {
                // send the alert that feed left, then end
                let _ = drain(phone, to_phone);
                return Err(());
            }
        };
        used += step;
    }
}

/// Send what the connection has for the phone, as far as the phone takes it now.
/// Ok(true) if none is left, Ok(false) if the phone's channel is full.
fn drain(phone: &mut crate::legacy_tls::Connection, to_phone: &SyncSender<Vec<u8>>) -> Result<bool, ()> {
    while !phone.outgoing().is_empty() {
        let out = phone.outgoing().to_vec();
        match to_phone.try_send(out.clone()) {
            Ok(()) => phone.sent(out.len()),
            Err(TrySendError::Full(_)) => return Ok(false),
            Err(TrySendError::Disconnected(_)) => return Err(()),
        }
    }
    Ok(true)
}

/// Seal all of `bytes` that can go now, in as many records as it takes. Returns how many bytes
/// were sealed; the rest waits while the phone's channel is full.
pub(crate) fn send_all(phone: &mut crate::legacy_tls::Connection, bytes: &[u8], to_phone: &SyncSender<Vec<u8>>) -> Result<usize, ()> {
    let mut sent = 0;
    loop {
        if !drain(phone, to_phone)? { return Ok(sent); }
        if sent == bytes.len() { return Ok(sent); }
        match phone.send(&bytes[sent..]) {
            Ok(0) => {}
            Ok(count) => sent += count,
            Err(_) => { let _ = drain(phone, to_phone); return Err(()); }
        }
    }
}

/// Run the phone's handshake and return what it already said in plaintext, and any bytes of its
/// last chunk that could not be fed yet.
pub(crate) fn handshake(
    phone: &mut crate::legacy_tls::Connection, from_phone: &Receiver<Vec<u8>>, to_phone: &SyncSender<Vec<u8>>,
    cancel: &crate::https::Cancel,
) -> Result<(Vec<u8>, Vec<u8>), ()> {
    let start = WallInstant::now();
    let mut pending_in: Vec<u8> = Vec::new();
    let mut plaintext: Vec<u8> = Vec::new();
    while !phone.is_open() && !phone.is_closed() && !cancel.stopped() {
        let mut progress = false;
        if pending_in.is_empty() {
            match from_phone.recv_timeout(Duration::from_millis(100)) {
                Ok(bytes) => { pending_in = bytes; progress = true; }
                Err(RecvTimeoutError::Timeout) if start.elapsed() < PICK_UP => {}
                _ => return Err(()),
            }
        }
        if !pending_in.is_empty() {
            match exchange(phone, &pending_in, to_phone, &mut |data| { plaintext.extend_from_slice(data); true }) {
                Ok(used) => { if used > 0 { pending_in.drain(..used); progress = true; } }
                Err(()) => return Err(()),
            }
        } else if !phone.outgoing().is_empty() {
            match drain(phone, to_phone) {
                Ok(all) => progress |= all,
                Err(()) => return Err(()),
            }
        }
        if !progress { thread::sleep(Duration::from_millis(1)); }
    }
    if phone.is_closed() || cancel.stopped() { return Err(()); }
    Ok((plaintext, pending_in))
}

/// Read and throw away the phone's request so that it does not see a reset when the page is sent.
pub(crate) fn discard_request(
    phone: &mut crate::legacy_tls::Connection, from_phone: &Receiver<Vec<u8>>, to_phone: &SyncSender<Vec<u8>>,
    mut pending_in: Vec<u8>, mut plaintext: Vec<u8>, cancel: &crate::https::Cancel,
) -> Result<Vec<u8>, ()> {
    let deadline = WallInstant::now() + PICK_UP;
    loop {
        if plaintext.windows(4).any(|window| window == b"\r\n\r\n") || phone.is_closed() || cancel.stopped() || WallInstant::now() >= deadline {
            return Ok(plaintext);
        }
        let mut progress = false;
        if !pending_in.is_empty() {
            match exchange(phone, &pending_in, to_phone, &mut |data| { plaintext.extend_from_slice(data); true }) {
                Ok(used) => { if used > 0 { pending_in.drain(..used); progress = true; } }
                Err(()) => return Ok(plaintext),
            }
        } else if !phone.outgoing().is_empty() {
            match drain(phone, to_phone) {
                Ok(all) => progress |= all,
                Err(()) => return Ok(plaintext),
            }
        } else {
            match from_phone.recv_timeout(Duration::from_millis(100)) {
                Ok(bytes) => { pending_in = bytes; progress = true; }
                Err(RecvTimeoutError::Timeout) => {}
                _ => return Ok(plaintext),
            }
        }
        if !progress { thread::sleep(Duration::from_millis(1)); }
    }
}

/// Move the phone's plaintext to the site and the site's bytes back, ending after `silence` with
/// neither side saying anything.
pub(crate) fn relay<S: Read + Write>(
    phone: &mut crate::legacy_tls::Connection, stream: &mut S, from_phone: &Receiver<Vec<u8>>,
    to_phone: &SyncSender<Vec<u8>>, mut pending_in: Vec<u8>, handshake_plaintext: Vec<u8>,
    cancel: &crate::https::Cancel, silence: Duration,
) -> Result<(), ()> {
    if !handshake_plaintext.is_empty() && stream.write_all(&handshake_plaintext).is_err() { return Err(()); }
    let mut buffer = vec![0; 16 * 1024];
    let mut pending_upstream: Vec<u8> = Vec::new();
    let mut last = WallInstant::now();
    loop {
        if cancel.stopped() || phone.is_closed() || last.elapsed() >= silence { break; }
        let mut progress = false;
        match drain(phone, to_phone) {
            Ok(all) => progress |= all,
            Err(()) => return Err(()),
        }
        if !pending_in.is_empty() {
            let mut plain = Vec::new();
            match exchange(phone, &pending_in, to_phone, &mut |data| { plain.extend_from_slice(data); true }) {
                Ok(used) => {
                    if used > 0 { pending_in.drain(..used); progress = true; last = WallInstant::now(); }
                    if !plain.is_empty() {
                        if stream.write_all(&plain).is_err() { return Err(()); }
                        progress = true;
                        last = WallInstant::now();
                    }
                }
                Err(()) => return Err(()),
            }
        } else {
            match from_phone.try_recv() {
                Ok(bytes) => { pending_in = bytes; progress = true; last = WallInstant::now(); }
                Err(TryRecvError::Disconnected) => break,
                Err(TryRecvError::Empty) => {}
            }
        }
        if !pending_upstream.is_empty() {
            match send_all(phone, &pending_upstream, to_phone) {
                Ok(used) => { if used > 0 { pending_upstream.drain(..used); progress = true; last = WallInstant::now(); } }
                Err(()) => return Err(()),
            }
        }
        if pending_upstream.is_empty() && phone.outgoing().is_empty() {
            match stream.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => { pending_upstream.extend_from_slice(&buffer[..count]); progress = true; last = WallInstant::now(); }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(_) => break,
            }
        }
        if !progress { thread::sleep(Duration::from_millis(1)); }
    }
    Ok(())
}

/// Answer the phone's TLS 1.0 with a leaf of our own, after the site's certificate has been checked.
/// If the check fails, the phone still gets its page, saying why; nothing is sent to the site.
fn secure(name: String, address: Ipv4Addr, authority: Arc<Authority>, allowed: fn(Ipv4Addr) -> bool,
    from_phone: Receiver<Vec<u8>>, to_phone: SyncSender<Vec<u8>>, cancel: &crate::https::Cancel) {
    let Ok((key, certificate)) = authority.leaf(&name) else { return };
    let Ok(mut phone) = crate::legacy_tls::Connection::new(key, certificate) else { return };
    let upstream = crate::https::connect_secure(&name, SocketAddrV4::new(address, 443), allowed, crate::https::roots(), cancel);

    // The phone's handshake is answered only after the site's certificate is known to be good.
    let (handshake_plaintext, pending_in) = match handshake(&mut phone, &from_phone, &to_phone, cancel) {
        Ok(done) => done,
        Err(()) => return,
    };

    match upstream {
        Err(error) => {
            let request = discard_request(&mut phone, &from_phone, &to_phone, pending_in, handshake_plaintext, cancel).unwrap_or_default();
            let page = match error {
                SecureError::Certificate(fault) => unsafe_page(fault, reads_pages(&request)),
                SecureError::Timeout => unreachable_page(504),
                SecureError::Unreachable => unreachable_page(502),
            };
            let mut left = page.as_bytes();
            let deadline = WallInstant::now() + PICK_UP;
            while (!left.is_empty() || !phone.outgoing().is_empty()) && WallInstant::now() < deadline && !cancel.stopped() {
                match send_all(&mut phone, left, &to_phone) {
                    Ok(used) => { left = &left[used..]; }
                    Err(()) => return,
                }
                if !left.is_empty() || !phone.outgoing().is_empty() { thread::sleep(Duration::from_millis(1)); }
            }
            let _ = phone.close();
            let deadline = WallInstant::now() + PICK_UP;
            while !phone.outgoing().is_empty() && WallInstant::now() < deadline && !cancel.stopped() {
                match drain(&mut phone, &to_phone) {
                    Ok(true) => break,
                    Ok(false) => thread::sleep(Duration::from_millis(1)),
                    Err(()) => return,
                }
            }
        }
        Ok(mut stream) => {
            let _ = stream.sock.set_read_timeout(Some(Duration::from_millis(100)));
            let _ = stream.sock.set_write_timeout(Some(PICK_UP));
            if relay(&mut phone, &mut stream, &from_phone, &to_phone, pending_in, handshake_plaintext, cancel, SILENCE).is_err() {
                return;
            }
            let _ = phone.close();
            let deadline = WallInstant::now() + PICK_UP;
            while !phone.outgoing().is_empty() && WallInstant::now() < deadline && !cancel.stopped() {
                match drain(&mut phone, &to_phone) {
                    Ok(true) => break,
                    Ok(false) => thread::sleep(Duration::from_millis(1)),
                    Err(()) => return,
                }
            }
        }
    }
}

/// Does this request come from a browser? It names the kinds of page it shows.
fn reads_pages(request: &[u8]) -> bool {
    String::from_utf8_lossy(request).to_ascii_lowercase().lines().any(|line| line.starts_with("accept:") && line.contains("html"))
}

/// The page the phone gets when the site's certificate is not in order. The phone's browser shows words of its own,
/// "No gateway reply", instead of a page with an error \[H\]. A program gets the error, so that it does not take the
/// page for what it asked for.
fn unsafe_page(fault: CertificateFault, browser: bool) -> String {
    let status = if browser { "200 OK" } else { "502 Bad Gateway" };
    let sentence = match fault {
        CertificateFault::Expired => "Its certificate has expired.",
        CertificateFault::ForAnotherSite => "Its certificate is for another site.",
        CertificateFault::UnknownIssuer => "Its certificate comes from an unknown issuer.",
        CertificateFault::NotValid => "Its certificate is not valid.",
    };
    format!(
        "HTTP/1.0 {status}\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n\
         <html><head><title>This site is not safe</title></head><body>\
         <h1>This site is not safe</h1><p>{sentence}</p>\
         </body></html>"
    )
}

/// The page the phone gets when the site cannot be reached.
fn unreachable_page(status: u16) -> String {
    let reason = if status == 504 { "Gateway Timeout" } else { "Bad Gateway" };
    format!(
        "HTTP/1.0 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n\
         <html><head><title>This site cannot be reached</title></head><body>\
         <h1>This site cannot be reached</h1>\
         </body></html>"
    )
}

impl Peer {
    /// Start to connect with `to`. None if too much is going on.
    fn calling(to: SocketAddrV4, allowed: fn(Ipv4Addr) -> bool, threads: &Arc<()>) -> Option<Self> {
        if Arc::strong_count(threads) > THREADS { return None; }
        let permit = Worker::take()?;
        let (sender, receiver) = channel();
        let thread = threads.clone();
        let call = move || {
            let (_thread, _permit) = (thread, permit);
            if !allowed(*to.ip()) {
                return;
            }
            let stream = TcpStream::connect_timeout(&SocketAddr::V4(to), PICK_UP);
            let _ = sender.send(stream.ok().filter(|s| {
                allowed(*to.ip())
                    && source_address(*to.ip()).is_some_and(|source| s.local_addr().is_ok_and(|local| local.ip() == IpAddr::V4(source)))
                    && s.set_nonblocking(true).is_ok()
            }));
        };
        thread::Builder::new().name("nemu-call".into()).spawn(call).ok()?;
        Some(Peer::Calling(receiver))
    }

    /// Move data between the phone's `socket` and the other side.
    fn poll(&mut self, socket: &mut Socket<'_>, on: bool, centre: &mut Option<Centre>, app: &mut App) {
        match self {
            Peer::Page(request) => {
                if !request.poll(socket, on, centre) { *self = Peer::Gone; }
            }
            Peer::Undecided { since, proxy } => {
                // Nothing is taken out, so this is all in one piece.
                let browser = match socket.peek(UP) {
                    Ok(said) => crate::https::from_browser(said).or((said.len() == UP).then_some(false)),
                    Err(_) => None,
                };
                let ended = socket.state() == tcp::State::CloseWait;
                match browser.or((ended || since.elapsed() > DECISION).then_some(false)) {
                    Some(true) => {
                        let Peer::Undecided { proxy, .. } = std::mem::replace(self, Peer::Gone) else { unreachable!() };
                        *self = Peer::ProxyRequest { request: vec![], proxy };
                    }
                    Some(false) => {
                        *self = Peer::calling(proxy.to, proxy.allowed, &proxy.threads).unwrap_or_else(|| {
                            socket.abort();
                            Peer::Gone
                        });
                    }
                    None => {}
                }
            }
            Peer::ProxyRequest { request, proxy: Proxy { to, allowed, threads, web } } => {
                while socket.can_recv() {
                    let _ = socket.recv(|data| (data.len(), request.extend_from_slice(data)));
                }
                match crate::https::request(request) {
                    Ok(Some(parsed)) if Arc::strong_count(threads) <= THREADS => {
                          let Some(permit) = Worker::take() else {
                              *self = Peer::ProxyAnswer(b"HTTP/1.0 503 Service Unavailable\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".to_vec(), 0);
                              return;
                          };
                        // a download waits for the phone
                        let (sender, receiver) = sync_channel(2);
                        let (to, allowed, thread, web) = (*to, *allowed, threads.clone(), web.clone());
                        let cancel = Arc::new(crate::https::Cancel::default());
                        let worker_cancel = cancel.clone();
                        if thread::Builder::new().name("nemu-https".into()).spawn(move || {
                              let (_thread, _permit) = (thread, permit);
                              match web {
                                  Some(web) => web.fetch(parsed, &Way { first: to, allowed, cancel: &worker_cancel }, &sender),
                                  None => crate::https::fetch(parsed, to, allowed, &worker_cancel, &sender),
                              }
                        }).is_ok() {
                            *self = Peer::ProxyWaiting(ProxyJob { answer: receiver, cancel }, vec![], 0);
                        } else {
                            socket.abort();
                        }
                    }
                    Ok(Some(_)) | Err(_) => {
                        *self = Peer::ProxyAnswer(b"HTTP/1.0 502 Bad Gateway\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".to_vec(), 0);
                    }
                    Ok(None) if request.len() > crate::https::LONGEST || !socket.may_recv() && socket.may_send() => socket.abort(),
                    Ok(None) => {}
                }
            }
            Peer::ProxyWaiting(result, piece, sent) => {
                if *sent == piece.len() {
                    match result.answer.try_recv() {
                        Ok(mut next) => {
                            app.unsign(&mut next);
                            (*piece, *sent) = (next, 0);
                        }
                        Err(TryRecvError::Disconnected) => {
                            socket.close();
                            *self = Peer::Gone;
                            return;
                        }
                        Err(TryRecvError::Empty) => {}
                    }
                }
                if socket.can_send() {
                    if let Ok(n) = socket.send_slice(&piece[*sent..]) { *sent += n; }
                }
            }
            Peer::ProxyAnswer(answer, sent) => {
                if socket.can_send() {
                    if let Ok(n) = socket.send_slice(&answer[*sent..]) { *sent += n; }
                }
                if *sent == answer.len() {
                    socket.close();
                    *self = Peer::Gone;
                }
            }
            Peer::Secure(job) => {
                if !job.to_thread_pending.is_empty() {
                    match job.to_thread.try_send(std::mem::take(&mut job.to_thread_pending)) {
                        Ok(()) => {}
                        Err(TrySendError::Full(data)) => job.to_thread_pending = data,
                        Err(TrySendError::Disconnected(_)) => {
                            socket.close();
                            *self = Peer::Gone;
                            return;
                        }
                    }
                }
                if job.to_thread_pending.is_empty() && socket.can_recv() {
                    let mut chunk = Vec::new();
                    let _ = socket.recv(|data| { chunk.extend_from_slice(data); (data.len(), ()) });
                    if !chunk.is_empty() {
                        match job.to_thread.try_send(chunk) {
                            Ok(()) => {}
                            Err(TrySendError::Full(data)) => job.to_thread_pending = data,
                            Err(TrySendError::Disconnected(_)) => {
                                socket.close();
                                *self = Peer::Gone;
                                return;
                            }
                        }
                    }
                }
                if job.sent == job.pending.len() {
                    match job.from_thread.try_recv() {
                        Ok(next) => (job.pending, job.sent) = (next, 0),
                        Err(TryRecvError::Disconnected) => {
                            socket.close();
                            *self = Peer::Gone;
                            return;
                        }
                        Err(TryRecvError::Empty) => {}
                    }
                }
                if socket.can_send() {
                    if let Ok(count) = socket.send_slice(&job.pending[job.sent..]) { job.sent += count; }
                }
            }
            Peer::Calling(result) => match result.try_recv() {
                Ok(Some(stream)) => *self = Peer::Open(stream),
                Ok(None) | Err(TryRecvError::Disconnected) => {
                    socket.abort();
                    *self = Peer::Gone;
                }
                Err(TryRecvError::Empty) => {}
            },
            Peer::Open(stream) => {
                if !pass_on(stream, socket, app) {
                    *self = Peer::Gone;
                }
            }
            Peer::Gone => {
                while socket.can_recv() {
                    let _ = socket.recv(|data| (data.len(), ()));
                }
            }
        }
    }
}

/// Finds the signature of a Java program in what comes for the phone, however it is cut.
#[derive(Default)]
struct App {
    /// The description of a program has begun.
    described: bool,
    /// So much of the text that is looked for is there.
    found: usize,
}

impl App {
    /// The phone refuses a program whose signature it cannot check, and only asks about one without. The last of its
    /// root certificates ended in February 2026, so it can check none. With another name, of the same length, the
    /// signature is nothing to the phone.
    fn unsign(&mut self, data: &mut [u8]) {
        for byte in data {
            let text: &[u8] = if self.described { b"MIDlet-Jar-RSA-SHA1" } else { b"text/vnd.sun.j2me.app-descriptor" };
            if !byte.eq_ignore_ascii_case(&text[self.found]) {
                self.found = 0;
            }
            if byte.eq_ignore_ascii_case(&text[self.found]) {
                self.found += 1;
            }
            if self.found == text.len() {
                if self.described {
                    *byte = b'0';
                }
                (self.described, self.found) = (true, 0);
            }
        }
    }
}

/// Move data between two connections. False if the other side has ended or failed.
fn pass_on(stream: &mut TcpStream, socket: &mut Socket<'_>, app: &mut App) -> bool {
    let mut failed = false;
    let mut full = false;
    while !failed && !full && socket.can_recv() {
        let _ = socket.recv(|data| match stream.write(data) {
            Ok(n) => {
                full = n < data.len();
                (n, ())
            }
            Err(e) => {
                full = e.kind() == ErrorKind::WouldBlock;
                failed = !full && e.kind() != ErrorKind::Interrupted;
                (0, ())
            }
        });
    }
    let established = !matches!(socket.state(), tcp::State::Listen | tcp::State::SynReceived);
    if established && !socket.may_recv() && !socket.can_recv() {
        let _ = stream.shutdown(Shutdown::Write); // the phone has said everything
    }
    let mut empty = false;
    let mut ended = false;
    while !failed && !empty && !ended && socket.can_send() {
        let _ = socket.send(|room| match stream.read(room) {
            Ok(n) => {
                app.unsign(&mut room[..n]);
                ended = n == 0;
                (n, ())
            }
            Err(e) => {
                empty = e.kind() == ErrorKind::WouldBlock;
                failed = !empty && e.kind() != ErrorKind::Interrupted;
                (0, ())
            }
        });
    }
    if failed || !socket.is_open() {
        socket.abort();
    } else if ended {
        socket.close();
    }
    !failed && !ended && socket.is_open()
}

fn instant(time: Duration) -> Instant {
    Instant::from_micros(time.as_micros() as i64)
}

/// An IP packet with UDP for the phone.
fn datagram(from: SocketAddrV4, port: u16, data: &[u8]) -> Vec<u8> {
    let udp = UdpRepr { src_port: from.port(), dst_port: port };
    let ip = Ipv4Repr {
        src_addr: *from.ip(),
        dst_addr: THE_PHONE,
        next_header: IpProtocol::Udp,
        payload_len: udp.header_len() + data.len(),
        hop_limit: 64,
    };
    let mut checksums = ChecksumCapabilities::default();
    checksums.udp = Checksum::Both;
    let mut packet = vec![0; ip.buffer_len() + ip.payload_len];
    let mut out = Ipv4Packet::new_unchecked(&mut packet);
    ip.emit(&mut out, &checksums);
    let mut payload = UdpPacket::new_unchecked(out.payload_mut());
    udp.emit(&mut payload, &ip.src_addr.into(), &ip.dst_addr.into(), data.len(), |p| p.copy_from_slice(data), &checksums);
    packet
}

/// A question about one name (RFC 1035).
#[derive(Debug, PartialEq)]
#[derive(Clone)]
struct Question {
    /// The identifier, and the question as it was asked.
    id: [u8; 2],
    question: Vec<u8>,
    name: String,
    wants_address: bool,
}

impl Question {
    fn read(query: &[u8]) -> Option<Self> {
        let (head, body) = query.split_at_checked(12)?;
        // a query with one question
        if head[2] & 0xF8 != 0 || head[4..6] != [0, 1] {
            return None;
        }
        let mut name = String::new();
        let mut at = 0;
        loop {
            let length = usize::from(*body.get(at)?);
            at += 1;
            if length == 0 {
                break;
            }
            let label = body.get(at..at + length)?;
            at += length;
            if length > 63 || !label.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')) {
                return None;
            }
            if !name.is_empty() {
                name.push('.');
            }
            name.extend(label.iter().map(|&c| char::from(c)));
        }
        let kind = body.get(at..at + 4)?;
        let ok = !name.is_empty() && name.len() <= 253;
        ok.then(|| Question { id: [head[0], head[1]], question: body[..at + 4].into(), name, wants_address: kind == [0, 1, 0, 1] })
    }

    /// `None` if there is no such name.
    fn answer(&self, addresses: Option<Vec<Ipv4Addr>>) -> Vec<u8> {
        let status = if addresses.is_some() { 0 } else { 3 };
        let addresses = addresses.unwrap_or_default();
        let count = if self.wants_address { addresses.len() as u8 } else { 0 };
        let mut answer = [&self.id[..], &[0x81, 0x80 | status, 0, 1, 0, count, 0, 0, 0, 0], &self.question].concat();
        for address in &addresses[..count.into()] {
            // the name of the question, an address, for a minute
            answer.extend([0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4]);
            answer.extend(address.octets());
        }
        answer
    }
}

#[cfg(test)]
mod tests {
    use std::net::{TcpListener, UdpSocket};

    use super::*;

    /// A phone with a TCP of its own.
    struct Phone {
        internet: Internet,
        wire: Wire,
        stack: Interface,
        sockets: SocketSet<'static>,
        now: Duration,
        port: u16,
        /// UDP that has come in.
        heard: Vec<Vec<u8>>,
    }

    impl Phone {
        fn new(on: bool) -> Self {
            let mut wire = Wire::default();
            let mut stack = Interface::new(Config::new(HardwareAddress::Ip), &mut wire, Instant::ZERO);
            stack.update_ip_addrs(|a| a.push(IpCidr::new(IpAddress::Ipv4(THE_PHONE), 24)).unwrap());
            stack.routes_mut().add_default_ipv4_route(NEMU).unwrap();
            let internet = Internet::new(on);
            Phone { internet, wire, stack, sockets: SocketSet::new(vec![]), now: Duration::ZERO, port: 1024, heard: vec![] }
        }

        fn call(&mut self, to: SocketAddrV4) -> SocketHandle {
            self.port += 1;
            let mut socket = Socket::new(SocketBuffer::new(vec![0; 8192]), SocketBuffer::new(vec![0; 8192]));
            socket.connect(self.stack.context(), (IpAddress::Ipv4(*to.ip()), to.port()), self.port).unwrap();
            self.sockets.add(socket)
        }

        /// Exchange packets for 10 ms of the phone's time.
        fn step(&mut self) {
            self.now += Duration::from_millis(10);
            self.stack.poll(instant(self.now), &mut self.wire, &mut self.sockets);
            while let Some(packet) = self.wire.to_phone.pop_front() {
                self.internet.from_phone(self.now, packet);
            }
            self.internet.poll(self.now);
            while let Some(packet) = self.internet.to_phone() {
                assert!(packet.len() <= LONGEST);
                match packet[9] {
                    17 => self.heard.push(packet[28..].to_vec()),
                    _ => self.wire.from_phone.push_back(packet),
                }
            }
        }

        /// Send `data`, and return what comes until the other side ends.
        fn talk(&mut self, to: SocketAddrV4, data: &[u8]) -> Vec<u8> {
            let (handle, mut sent, mut got) = (self.call(to), 0, vec![]);
            for _ in 0..5000 {
                self.step();
                let socket = self.sockets.get_mut::<Socket>(handle);
                if socket.can_send() && sent < data.len() {
                    sent += socket.send_slice(&data[sent..]).unwrap();
                }
                while socket.can_recv() {
                    socket.recv(|d| (d.len(), got.extend_from_slice(d))).unwrap();
                }
                if !socket.is_open() || socket.state() == tcp::State::CloseWait {
                    socket.close();
                    return got;
                }
                thread::sleep(Duration::from_micros(200));
            }
            panic!("no end after {} octets", got.len());
        }

        fn ask(&mut self, name: &str, kind: u8) -> Vec<u8> {
            let mut query = vec![7, 8, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
            for label in name.split('.') {
                query.push(label.len() as u8);
                query.extend(label.bytes());
            }
            query.extend([0, 0, kind, 0, 1]);
            self.send(SocketAddrV4::new(NEMU, DNS), &query);
            for _ in 0..1000 {
                self.step();
                if let Some(answer) = self.heard.pop() {
                    return answer;
                }
                thread::sleep(Duration::from_millis(1));
            }
            panic!("no answer about {name}");
        }

        fn send(&mut self, to: SocketAddrV4, data: &[u8]) {
            let mut packet = datagram(SocketAddrV4::new(THE_PHONE, 1000), to.port(), data);
            packet[16..20].copy_from_slice(&to.ip().octets());
            self.internet.from_phone(self.now, packet);
        }
    }

    #[cfg(target_os = "linux")]
    mod namespace_tests {
        include!("internet_namespace_tests.rs");
    }

    fn at(address: [u8; 4], port: u16) -> SocketAddrV4 {
        SocketAddrV4::new(address.into(), port)
    }

    /// The phone went back to a moment when it had a connection: that ends, and a new one works.
    #[test]
    fn a_connection_from_a_snapshot_is_refused_and_the_next_one_goes_through() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let to = at([127, 0, 0, 1], server.local_addr().unwrap().port());
        let mut phone = Phone::new(true);
        phone.internet.allowed = |_| true;
        let old = phone.call(to);
        let until = |phone: &mut Phone, done: fn(&Socket) -> bool| {
            for _ in 0..2000 {
                phone.step();
                if done(phone.sockets.get::<Socket>(old)) { return; }
                thread::sleep(Duration::from_millis(1));
            }
            panic!("still {}", phone.sockets.get::<Socket>(old).state());
        };
        until(&mut phone, |s| s.can_send());
        let settings = crate::storage::Settings { identity: Default::default(), fake_sim: true, fake_network: true, internet: true, adapter: None, https_proxy: true, simplify_pages: true, net_monitor: None };
        phone.internet.names.push(NameEntry { virtual_address: Ipv4Addr::from(NAMES_BASE + 1), real_address: NEMU, name: "a".into(), last_used: WallInstant::now() });
        phone.internet = phone.internet.after_snapshot(&settings, None);
        assert!(phone.internet.on && phone.internet.secure && phone.internet.web.is_some() && phone.internet.names.len() == 1);
        phone.sockets.get_mut::<Socket>(old).send_slice(b"more").unwrap();
        until(&mut phone, |s| !s.is_open());
        drop(server.accept().unwrap());

        phone.internet = phone.internet.after_snapshot(&crate::storage::Settings { https_proxy: false, simplify_pages: false, ..settings }, None);
        assert!(phone.internet.web.is_none() && !phone.internet.secure);
        let answers = thread::spawn(move || server.accept().unwrap().0.write_all(b"new").unwrap());
        assert_eq!(phone.talk(to, b""), b"new");
        answers.join().unwrap();
    }

    #[test]
    fn secure_names_get_their_own_addresses_and_translate_talk() {
        let mut phone = Phone::new(true);
        phone.internet.secure = true;
        phone.internet.allowed = |_| true;
        let answer = phone.ask("localhost", 1);
        let virtual_address = Ipv4Addr::from(<[u8; 4]>::try_from(&answer[answer.len() - 4..]).unwrap());
        assert!(is_name_address(virtual_address), "{virtual_address}");
        let again = phone.ask("localhost", 1);
        assert_eq!(&again[again.len() - 4..], virtual_address.octets(), "stable per name");
        let peer = UdpSocket::bind("127.0.0.1:0").unwrap();
        peer.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
        let to = SocketAddrV4::new(virtual_address, peer.local_addr().unwrap().port());
        phone.send(to, b"hello");
        let mut data = [0; 32];
        let (n, _) = peer.recv_from(&mut data).unwrap();
        assert_eq!(&data[..n], b"hello");
        assert_eq!(phone.internet.talks[0].to, to);
        assert_eq!(*phone.internet.talks[0].real.ip(), Ipv4Addr::LOCALHOST);
    }

    #[test]
    fn secure_names_are_distinct_even_for_the_same_real_address() {
        let mut phone = Phone::new(true);
        phone.internet.secure = true;
        let real = Ipv4Addr::new(93, 184, 216, 34);
        let one = phone.internet.name_address("one.example", real).unwrap();
        let two = phone.internet.name_address("two.example", real).unwrap();
        assert_ne!(one, two);
        assert!(is_name_address(one) && is_name_address(two));
        assert_eq!(phone.internet.name_address("one.example", real), Some(one));
    }

    #[test]
    fn a_name_address_the_table_forgot_is_refused() {
        let mut phone = Phone::new(true);
        phone.internet.secure = true;
        phone.internet.allowed = |_| true;
        let address = phone.internet.name_address("example.com", Ipv4Addr::new(93, 184, 216, 34)).unwrap();
        phone.internet.names.clear();
        let _ = phone.call(at(address.octets(), 12345));
        for _ in 0..5 { phone.step(); }
        assert!(phone.internet.calls.is_empty(), "a forgotten address asks again");
    }

    #[test]
    fn only_the_internet_is_public() {
        for no in [
            "0.0.0.0", "10.0.0.1", "100.64.0.1", "100.127.255.255", "127.0.0.1", "169.254.169.254", "172.16.0.1", "172.31.255.255",
            "192.0.0.1", "192.0.2.1", "192.31.196.1", "192.52.193.1", "192.88.99.1", "192.175.48.1", "192.168.1.1",
            "198.18.0.1", "198.19.0.1", "198.51.100.1", "203.0.113.1",
            "224.0.0.1", "239.255.255.250", "240.0.0.1", "255.255.255.255",
        ] {
            assert!(!is_public(no.parse().unwrap()), "{no}");
        }
        // Positive cases depend on the host's routes; the namespace test covers them.
    }

    #[test]
    fn own_addresses_and_networks_include_host_routes_and_unknown_masks() {
        for prefix in [0, 8, 16, 24, 31, 32] {
            let own = if_addrs::Ifv4Addr {
                ip: Ipv4Addr::new(11, 2, 3, 4),
                netmask: Ipv4Addr::from(if prefix == 0 { 0 } else { u32::MAX << (32 - prefix) }),
                prefixlen: prefix,
                broadcast: None,
            };
            assert!(on_own_network(own.ip, &own), "/{prefix}");
            assert_eq!(on_own_network(Ipv4Addr::new(11, 2, 3, 5), &own), prefix > 0 && prefix < 32, "/{prefix}");
            assert!(!on_own_network(Ipv4Addr::new(12, 2, 3, 4), &own), "/{prefix}");
        }
    }

    #[test]
    fn a_connection_is_checked_again_before_phone_data_is_sent() {
        static CHECKS: AtomicUsize = AtomicUsize::new(0);
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let to = at([127, 0, 0, 1], server.local_addr().unwrap().port());
        let peer = thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            assert_eq!(stream.read(&mut [0; 32]).unwrap(), 0, "no phone data after permission changes");
        });
        let mut phone = Phone::new(true);
        // Initial guard and worker guard pass; the check after connect fails.
        phone.internet.allowed = |_| CHECKS.fetch_add(1, Ordering::Relaxed) < 2;
        assert!(phone.talk(to, b"private").is_empty());
        peer.join().unwrap();
    }

    #[test]
    fn udp_partners_are_checked_again_and_cannot_be_spoofed_by_local_sockets() {
        let peer = UdpSocket::bind("127.0.0.1:0").unwrap();
        peer.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
        let to = at([127, 0, 0, 1], peer.local_addr().unwrap().port());
        let mut phone = Phone::new(true);
        phone.internet.allowed = |_| true;
        phone.send(to, b"before");
        let mut data = [0; 32];
        let (n, from) = peer.recv_from(&mut data).unwrap();
        assert_eq!(&data[..n], b"before");
        let stranger = UdpSocket::bind("127.0.0.1:0").unwrap();
        stranger.send_to(b"stranger", from).unwrap();
        phone.step();
        assert!(phone.heard.is_empty());
        peer.send_to(b"peer", from).unwrap();
        // macOS brings it later
        for _ in 0..100 {
            phone.step();
            if !phone.heard.is_empty() { break; }
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(phone.heard, [b"peer"]);
        phone.internet.allowed = |_| false;
        phone.send(to, b"after");
        assert!(peer.recv(&mut data).is_err(), "no packet after the route becomes forbidden");
        phone.now += Duration::from_secs(10);
        phone.step();
        assert_eq!(phone.internet.talks.len(), 1, "polling uses a real-time recheck interval");
        phone.internet.talks[0].checked -= Duration::from_secs(1);
        phone.step();
        assert!(phone.internet.talks.is_empty(), "the old socket is dropped at the next recheck");
    }

    #[test]
    fn without_the_internet_there_is_only_the_page() {
        let mut phone = Phone::new(false);
        let answer = phone.ask("example.org", 1);
        assert_eq!((&answer[..8], &answer[answer.len() - 4..]), (&[7, 8, 0x81, 0x80, 0, 1, 0, 1][..], &HOST[..]));
        assert_eq!(phone.ask("example.org", 28)[7], 0, "no IPv6");
        for to in [HOST, [93, 184, 216, 34]] {
            let page = String::from_utf8(phone.talk(at(to, HTTP), b"GET / HTTP/1.1\r\n\r\n")).unwrap();
            assert!(page.starts_with("HTTP/1.0 200 OK\r\n") && page.contains("switched off") && page.ends_with("</html>"), "{page}");
        }
        assert_eq!(phone.talk(at([93, 184, 216, 34], 443), b"x"), b"", "refused");
        phone.send(at([93, 184, 216, 34], 123), b"x");
        assert!(phone.internet.talks.is_empty());
        // a request without an end
        assert!(phone.talk(at(HOST, HTTP), &[b'x'; 9000]).starts_with(b"HTTP/1.1 431"));
    }

    #[test]
    fn nokia_mobi_is_answered_as_nemu() {
        for name in ["nokia.mobi", "www.nokia.mobi", "NOKIA.MOBI"] {
            let mut phone = Phone::new(true);
            let answer = phone.ask(name, 1);
            // The answer gives the address of Nemu, and so the page is reached.
            assert!(answer.windows(4).any(|w| w == HOST), "{name} -> {answer:?}");
        }
    }

    #[test]
    fn the_users_own_network_is_out_of_reach() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        server.set_nonblocking(true).unwrap();
        let port = server.local_addr().unwrap().port();
        let mut phone = Phone::new(true);
        for address in [[127, 0, 0, 1], [192, 168, 1, 1], HOST] {
            assert_eq!(phone.talk(at(address, port), b"x"), b"");
            phone.send(at(address, port), b"x");
        }
        assert!(server.accept().is_err() && phone.internet.talks.is_empty());
        // a name for such an address: nothing is told
        let answer = phone.ask("localhost", 1);
        assert_eq!((answer[3] & 0xF, answer[7]), (3, 0), "as for a name that does not exist");
    }

    /// With a server on this computer, which only a test may reach.
    #[test]
    fn data_goes_both_ways_and_connections_end() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let to = at([127, 0, 0, 1], server.local_addr().unwrap().port());
        let echo = thread::spawn(move || {
            for stream in server.incoming().take(3) {
                let mut stream = stream.unwrap();
                let mut all = vec![0; 100_000];
                stream.read_exact(&mut all).unwrap();
                stream.write_all(&all).unwrap();
            }
        });
        let mut phone = Phone::new(true);
        phone.internet.allowed = |_| true;
        let data: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        for _ in 0..3 {
            assert!(phone.talk(to, &data) == data);
        }
        echo.join().unwrap();
        assert_eq!(phone.talk(to, b"x"), b"", "nobody is there any more");
        for _ in 0..3000 {
            phone.step();
        }
        assert!(phone.internet.calls.is_empty() && phone.internet.sockets.iter().count() == 0);

        let peer = UdpSocket::bind("127.0.0.1:0").unwrap();
        phone.send(at([127, 0, 0, 1], peer.local_addr().unwrap().port()), b"ping");
        let mut buffer = [0; 10];
        let (n, from) = peer.recv_from(&mut buffer).unwrap();
        assert_eq!(&buffer[..n], b"ping");
        peer.send_to(&[1; 1473], from).unwrap(); // too long, lost
        peer.send_to(b"pong", from).unwrap();
        while phone.heard.is_empty() {
            phone.step();
        }
        assert_eq!(phone.heard, [b"pong"]);
        phone.now += TALK_ENDS;
        phone.step();
        assert!(phone.internet.talks.is_empty());
    }

    #[test]
    fn simple_pages_come_from_nemu_only_when_wanted() {
        let own = SocketAddrV4::new(NEMU, crate::web::PORT);
        let ask = b"GET /part/0/0 HTTP/1.1\r\nHost: nemu:81\r\nAccept: text/html\r\n\r\n";
        let mut phone = Phone::new(true);
        assert!(phone.internet.proxy.is_none() && phone.internet.web.is_none());
        phone.internet = Internet::with_proxy(true, false, true);
        assert!(phone.internet.proxy == Some(HTTP));
        let answer = phone.talk(own, ask);
        assert!(String::from_utf8_lossy(&answer).contains("does not have this page any more"), "{answer:?}");
        let web = phone.internet.web.clone().unwrap();
        phone.internet.reset();
        assert!(Arc::ptr_eq(&web, phone.internet.web.as_ref().unwrap()), "the next connection finds the other parts");
        phone.internet.switch_off();
        assert!(phone.internet.web.is_none());
        assert!(Internet::with_proxy(false, false, true).web.is_none());
    }

    /// The user switches it on, and simple pages on and off, while the phone is connected.
    #[test]
    fn the_switches_count_for_a_phone_that_is_connected() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let to = at([127, 0, 0, 1], server.local_addr().unwrap().port());
        let echo = thread::spawn(move || for _ in 0..2 {
            let mut stream = server.accept().unwrap().0;
            let mut first = [0; 4];
            stream.read_exact(&mut first).unwrap();
            stream.write_all(&first).unwrap();
        });
        let mut phone = Phone::new(false);
        phone.internet.allowed = |_| true;
        assert_eq!(phone.talk(to, b"ping"), b"", "only the page");
        phone.internet.switch(true, false);
        assert_eq!(phone.talk(to, b"ping"), b"ping");
        assert!(phone.internet.proxy.is_none() && phone.internet.web.is_none());

        // what is open goes on
        let handle = phone.call(to);
        while !phone.sockets.get::<Socket>(handle).may_send() { phone.step(); }
        phone.internet.switch(true, true);
        let web = phone.internet.web.clone().expect("simple pages");
        assert_eq!(phone.internet.proxy, Some(HTTP));
        phone.internet.switch(true, true);
        assert!(Arc::ptr_eq(&web, phone.internet.web.as_ref().unwrap()), "it keeps the pages that it has");
        phone.sockets.get_mut::<Socket>(handle).send_slice(b"pong").unwrap();
        while !phone.sockets.get::<Socket>(handle).can_recv() { phone.step(); }
        echo.join().unwrap();
        phone.internet.switch(true, false);
        assert!(phone.internet.proxy.is_none() && phone.internet.web.is_none());
        phone.internet.switch(false, true);
        assert!(!phone.internet.is_on() && phone.internet.web.is_none() && phone.internet.calls.is_empty());
    }

    /// What a 3410 does. Returns what WTP brings, without its headers.
    fn wap(phone: &mut Phone, id: u8, pdu: &[u8]) -> Vec<u8> {
        let to = SocketAddrV4::new(NEMU, wap::SESSION);
        // Class 2, and it knows segments: up to 2800 octets at once.
        phone.send(to, &[&[0x8A, 0, id, 2, 0x13, 4, 0x0A, 0xF0][..], pdu].concat());
        let (mut all, mut next) = (vec![], 0);
        for _ in 0..60_000 {
            phone.step();
            for packet in std::mem::take(&mut phone.heard) {
                assert_eq!(packet[1..3], [0x80, id]);
                let (segment, data) = match packet[0] >> 3 { 2 => (0, &packet[3..]), 6 => (packet[3], &packet[4..]), 3 => continue, _ => panic!("{packet:x?}") };
                if segment == next {
                    all.extend(data);
                    next = next.wrapping_add(1);
                }
                // the end of a group or of all
                if packet[0] & 6 != 0 { phone.send(to, &[0x98, 0, id, 0x19, segment]); }
                if packet[0] & 2 != 0 { return all; }
            }
            thread::sleep(Duration::from_millis(1));
        }
        panic!("no answer");
    }

    fn wap_connect(phone: &mut Phone) {
        // The longest answer is 65535 octets. Accept-Charset: utf-8, and the name of the phone.
        let reply = wap(phone, 1, b"\x01\x10\x05\x19\x04\x80\x83\xFF\x7F\x81\xEA\xA9Nokia3410/1.0 (05.06)\0");
        assert_eq!(reply, [2, 1, 0, 0]);
    }

    /// The status and the headers, and the content.
    fn wap_get(phone: &mut Phone, id: u8, url: &str) -> (Vec<u8>, Vec<u8>) {
        assert!(url.len() < 128);
        let mut answer = wap(phone, id, &[&[0x40, url.len() as u8], url.as_bytes()].concat());
        let body = answer.split_off(3 + usize::from(answer[2]));
        (answer, body)
    }

    #[test]
    fn a_wap_phone_opens_pages_and_loads_a_program() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = server.local_addr().unwrap();
        let program: Vec<u8> = (0..48_000u32).map(|i| (i % 251) as u8).collect();
        let bodies = [("text/html", b"<title>Hi</title><p>A <a href='/x'>page</a>".to_vec()), ("application/java-archive", program.clone())];
        let worker = thread::spawn(move || bodies.map(|(kind, body)| {
            let (mut stream, _) = server.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
            let (mut request, mut byte) = (vec![], [0]);
            while !request.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() > 0 { request.push(byte[0]); }
            stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n", body.len()).as_bytes()).unwrap();
            stream.write_all(&body).unwrap();
            String::from_utf8(request).unwrap()
        }));
        let mut phone = Phone::new(true);
        // only for phones with such a browser
        phone.send(SocketAddrV4::new(NEMU, wap::SESSION), &[0x0A, 0, 1, 2, 1, 0x10, 0, 0]);
        phone.step();
        assert!(phone.internet.wap.is_idle());
        phone.internet.code = "NHM-2".into();
        // also after the phone went back to a snapshot
        let settings = crate::storage::Settings { identity: Default::default(), fake_sim: true, fake_network: true, internet: true, adapter: None, https_proxy: false, simplify_pages: false, net_monitor: None };
        phone.internet = phone.internet.after_snapshot(&settings, None);
        phone.internet.allowed = |_| true;
        wap_connect(&mut phone);
        for home in ["http://nemu/", "http://wap.nemu"] {
            let (head, body) = wap_get(&mut phone, 2 + home.len() as u8, home);
            assert_eq!(head, [0x04, 0x20, 3, 0x94, 0x88, 0x80]);
            let deck = wap::show(&body).unwrap();
            assert!(deck.starts_with("<wml><card title=\"Nemu\">") && deck.contains("For Nokia 3410.") && deck.contains("http://nemu/games") && deck.contains("http://wap.frogfind.com/"), "{deck}");
        }
        let (_, body) = wap_get(&mut phone, 50, "http://nemu/games");
        assert!(wap::show(&body).unwrap().contains("<a href=\"http://nemu/jad/games/reversi\">jtReversi</a>"));
        let (_, body) = wap_get(&mut phone, 51, &format!("http://{at}/"));
        assert!(wap::show(&body).unwrap().contains(&format!("<p>A <a href=\"http://{at}/x\">page</a>")));
        let (head, body) = wap_get(&mut phone, 52, &format!("http://{at}/a.jar"));
        assert_eq!(head, [&[0x04, 0x20, 25][..], b"application/java-archive\0"].concat());
        assert!(body == program);
        assert!(worker.join().unwrap().iter().all(|request| request.contains("User-Agent: Nokia3410/1.0 (05.06) Nemu")));
        // what is not public is not asked
        phone.internet.allowed = |_| false;
        let (_, body) = wap_get(&mut phone, 53, &format!("http://{at}/"));
        assert!(wap::show(&body).unwrap().contains("Nemu could not load this page."));
        phone.internet.switch_off();
        let (_, body) = wap_get(&mut phone, 54, "http://example.org/");
        assert!(wap::show(&body).unwrap().contains("switched off"));
    }

    /// Prints what a 3410 gets for addresses of the real web:
    /// `WAP='http://nemu/ http://wap.frogfind.com/' cargo test -p nemu-host browse_as_a_3410 -- --ignored --nocapture`
    #[test]
    #[ignore = "needs the internet"]
    fn browse_as_a_3410() {
        let pages = std::env::var("WAP").unwrap_or_else(|_| "http://nemu/ http://wap.frogfind.com/".into());
        let mut phone = Phone::new(true);
        phone.internet.code = "NHM-2".into();
        wap_connect(&mut phone);
        for (i, url) in pages.split_whitespace().enumerate() {
            let (head, body) = wap_get(&mut phone, 2 + i as u8, url);
            println!("\n{url}: {:02x?}, {} octets\n{}", &head[..2], body.len(), wap::show(&body).unwrap_or_else(|| String::from_utf8_lossy(&head[3..]).into_owned()));
            if let Ok(folder) = std::env::var("WAP_OUT") { std::fs::write(format!("{folder}/{i}.wmlc"), &body).unwrap(); }
        }
    }

    #[test]
    fn a_program_loses_its_signature_and_nothing_else() {
        let page = b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\nMIDlet-Jar-RSA-SHA1: a";
        let mut same = *page;
        App::default().unsign(&mut same);
        assert_eq!(same, *page);
        let program = b"Content-Type: text/vnd.sun.j2me.app-descriptor\r\n\r\nMIDlet-Jar-Size: 9\r\nMIDlet-Jar-RSA-SHA1: ab=\r\nMIDlet-Name: B";
        let without = String::from_utf8_lossy(program).replace("SHA1", "SHA0");
        for cut in 0..program.len() {
            let mut data = *program;
            let (first, second) = data.split_at_mut(cut);
            let mut app = App::default();
            app.unsign(first);
            app.unsign(second);
            assert_eq!(String::from_utf8_lossy(&data), without, "cut at {cut}");
        }
    }

    /// How the browser of the 2700 asks \[H\].
    const BROWSER: &[u8] = b"GET / HTTP/1.1\r\nHost: localhost\r\nAccept: application/vnd.wap.wmlscriptc, text/vnd.wap.wml, application/vnd.wap.xhtml+xml, \
        application/xhtml+xml, text/html, multipart/mixed, */*\r\nUser-Agent: Nokia2700c-2/2.0 (09.98) Profile/MIDP-2.1 Configuration/CLDC-1.1\r\n";

    /// The phone says the first of each step and hears the second, which the server only says after the phone has
    /// heard all before. Returns what each of them heard instead.
    fn script(phone: &mut Phone, steps: &'static [(&'static [u8], &'static [u8])]) -> (Vec<u8>, Vec<u8>) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let to = at([127, 0, 0, 1], server.local_addr().unwrap().port());
        phone.internet.proxy = Some(to.port());
        let (heard, next) = channel();
        let worker = thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            let mut got = vec![];
            for (say, answer) in steps {
                let begin = got.len();
                got.resize(begin + say.len(), 0);
                if stream.read_exact(&mut got[begin..]).is_err() { break; }
                stream.write_all(answer).unwrap();
                if next.recv().is_err() { break; }
            }
            got
        });
        let (handle, mut got, mut want) = (phone.call(to), vec![], 0);
        let deadline = WallInstant::now() + Duration::from_secs(30);
        'steps: for (say, answer) in steps {
            let mut sent = 0;
            want += answer.len();
            while sent < say.len() || got.len() < want {
                phone.step();
                let socket = phone.sockets.get_mut::<Socket>(handle);
                if socket.can_send() && sent < say.len() { sent += socket.send_slice(&say[sent..]).unwrap(); }
                while socket.can_recv() { socket.recv(|d| (d.len(), got.extend_from_slice(d))).unwrap(); }
                if WallInstant::now() > deadline || !socket.is_open() { break 'steps; }
                thread::sleep(Duration::from_micros(200));
            }
            let _ = heard.send(());
        }
        drop(heard);
        phone.sockets.get_mut::<Socket>(handle).abort();
        phone.step();
        (worker.join().unwrap(), got)
    }

    #[test]
    fn only_the_browser_is_read_and_everything_else_passes_as_it_is() {
        const PROGRAM: &[(&[u8], &[u8])] = &[
            // As Opera Mini does; the firmware adds the name of the browser.
            (b"POST / HTTP/1.1\r\nhost: a\r\naccept: */*\r\nUser-Agent: Nokia2700c-2/2.0 (09.98) Profile/MIDP-2.1 Configuration/CLDC-1.1\r\nConnection: Keep-Alive\r\nContent-Length: 4\r\n\r\n\0\xFF\r\n",
             b"HTTP/1.1 302 Elsewhere\r\nlocation: http://b/\r\nContent-Length: 0\r\n\r\n"),
            (b"POST /2 HTTP/1.1\r\nhost: a\r\nAccept: text/html\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n", b"HTTP/1.1 100 Continue\r\n\r\n"),
            (b"hi\r\n0\r\n\r\n", b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nSet-Cookie: a=b; Secure\r\nContent-Length: 14\r\n\r\n<script>x</scr"),
            (b"GET /3 HTTP/1.1\r\nhost: a\r\n\r\n", b"HTTP/1.0 200 OK\r\nContent-Type: application/octet-stream\r\n\r\n\0\x01"),
            (b"", b"\xFF\xFE\r\n"),
            (b"", b"the end"),
        ];
        const ODD: &[(&[u8], &[u8])] = &[(b"\x01\0GET", b"\x02"), (b"GET", b"\x03")];
        const LISTENS: &[(&[u8], &[u8])] = &[(b"", b"hello"), (b"GET ", b"what?")];
        for web in [None, Some(Arc::new(Session::default()))] {
            for steps in [PROGRAM, ODD, LISTENS] {
                let mut phone = Phone::new(true);
                phone.internet.allowed = |_| true;
                phone.internet.web = web.clone();
                let (server, heard) = script(&mut phone, steps);
                let whole = |part: fn(&(&'static [u8], &'static [u8])) -> &'static [u8]| steps.iter().flat_map(part).copied().collect::<Vec<u8>>();
                assert_eq!(String::from_utf8_lossy(&server), String::from_utf8_lossy(&whole(|s| s.0)));
                assert_eq!(heard, whole(|s| s.1));
            }
        }
    }

    #[test]
    fn a_download_of_the_browser_comes_in_pieces() {
        for web in [None, Some(Arc::new(Session::default()))] {
            let server = TcpListener::bind("127.0.0.1:0").unwrap();
            let to = at([127, 0, 0, 1], server.local_addr().unwrap().port());
            let mut phone = Phone::new(true);
            phone.internet.allowed = |_| true;
            (phone.internet.web, phone.internet.proxy) = (web, Some(to.port()));
            let (heard, next) = channel::<()>();
            let worker = thread::spawn(move || {
                let (mut stream, _) = server.accept().unwrap();
                let _ = stream.read(&mut [0; 4096]);
                stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/java-archive\r\n\r\nPK\0").unwrap();
                let early = next.recv_timeout(Duration::from_secs(15)).is_ok();
                stream.write_all(b"\xFF\0").unwrap();
                early
            });
            let (handle, mut got) = (phone.call(to), vec![]);
            let (mut heard, deadline) = (Some(heard), WallInstant::now() + Duration::from_secs(30));
            let mut asked = false;
            while !got.ends_with(b"PK\0\xFF\0") && WallInstant::now() < deadline {
                phone.step();
                let socket = phone.sockets.get_mut::<Socket>(handle);
                if !asked && socket.can_send() { asked = socket.send_slice(&[BROWSER, b"\r\n"].concat()).is_ok(); }
                while socket.can_recv() { socket.recv(|d| (d.len(), got.extend_from_slice(d))).unwrap(); }
                if got.ends_with(b"PK\0") { if let Some(heard) = heard.take() { let _ = heard.send(()); } }
                thread::sleep(Duration::from_micros(200));
            }
            assert!(worker.join().unwrap(), "the first piece comes before the last is there");
            assert!(got.ends_with(b"\r\n\r\nPK\0\xFF\0"), "{got:?}");
        }
    }

    #[test]
    fn proxy_serves_a_phone_request() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let to = at([127, 0, 0, 1], server.local_addr().unwrap().port());
        let worker = thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
            stream.set_write_timeout(Some(Duration::from_secs(30))).unwrap();
            let mut request = Vec::new();
            while !request.windows(4).any(|w| w == b"\r\n\r\n") && request.len() < 4096 {
                let mut part = [0; 512];
                match stream.read(&mut part) { Ok(0) | Err(_) => break, Ok(n) => request.extend_from_slice(&part[..n]) }
            }
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Type: text/plain\r\n\r\nhello");
            let _ = stream.shutdown(Shutdown::Write);
            let mut left = [0; 512];
            while stream.read(&mut left).is_ok_and(|n| n > 0) {}
        });
        let mut phone = Phone::new(true);
        phone.internet.allowed = |_| true;
        phone.internet.proxy = Some(to.port());
        // Other tests can hold all worker slots for a while; then the answer is "busy" and
        // no connection is made. Wait for a free slot and ask again.
        let mut answer = Vec::new();
        for _ in 0..5 {
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            while WORKERS.load(Ordering::Relaxed) >= THREADS && std::time::Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
            answer = phone.talk(to, &[BROWSER, b"\r\n"].concat());
            if !answer.starts_with(b"HTTP/1.0 503") { break; }
        }
        assert!(answer.ends_with(b"\r\n\r\nhello"), "{answer:?}");
        worker.join().unwrap();
    }

    #[test]
    fn switched_off_it_hangs_up_at_once() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let to = at([127, 0, 0, 1], server.local_addr().unwrap().port());
        let mut phone = Phone::new(true);
        phone.internet.allowed = |_| true;
        let handle = phone.call(to);
        // The server may pick up before the phone has heard so.
        while !matches!(phone.internet.calls[..], [Call { peer: Peer::Open(_), .. }]) || !phone.sockets.get::<Socket>(handle).may_send() {
            phone.step();
        }
        let (mut stream, _) = server.accept().unwrap();
        phone.send(to, b"x");
        assert_eq!(phone.internet.talks.len(), 1);
        phone.internet.switch_off();
        assert_eq!(stream.read(&mut [0]).unwrap(), 0, "the server is told");
        assert!(phone.internet.calls.is_empty() && phone.internet.talks.is_empty());
        let socket = phone.sockets.get_mut::<Socket>(handle);
        socket.send_slice(b"x").unwrap();
        (0..10).for_each(|_| phone.step());
        assert!(!phone.sockets.get::<Socket>(handle).is_open(), "and so is the phone");
        assert_eq!(phone.talk(to, b"x"), b"", "refused");
        let page = phone.talk(at(HOST, HTTP), b"GET / HTTP/1.1\r\n\r\n");
        assert!(String::from_utf8(page).unwrap().contains("switched off"));
    }

    #[test]
    fn an_answer_does_not_come_into_the_next_connection() {
        let mut phone = Phone::new(true);
        phone.send(at(HOST, DNS), b"\x07\x08\x01\0\0\x01\0\0\0\0\0\0\x09localhost\0\0\x01\0\x01");
        phone.internet.reset();
        while Arc::strong_count(&phone.internet.threads) > 1 {
            thread::sleep(Duration::from_millis(1));
        }
        phone.step();
        assert!(phone.heard.is_empty());
    }

    #[test]
    fn there_are_limits() {
        // nobody accepts, but the system picks up
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let to = at([127, 0, 0, 1], server.local_addr().unwrap().port());
        let mut phone = Phone::new(true);
        phone.internet.allowed = |_| true;
        for _ in 0..CALLS + 5 {
            phone.call(to);
            phone.step();
        }
        // Other tests may have the workers, and then the phone asks again.
        for _ in 0..5000 {
            if phone.internet.calls.len() == CALLS { break; }
            phone.step();
            thread::sleep(Duration::from_micros(200));
        }
        assert_eq!(phone.internet.calls.len(), CALLS);
        for i in 0..TALKS + 5 {
            // No system gives these ports to the sockets of other tests.
            phone.send(at([127, 0, 0, 1], 20_000 + i as u16), b"x");
        }
        assert!(phone.internet.talks.len() <= TALKS);
        for _ in 0..1000 {
            phone.send(at(HOST, DNS), b"\x07\x08\x01\0\0\x01\0\0\0\0\0\0\x04nemu\0\0\x01\0\x01");
        }
        assert!(phone.internet.wire.to_phone.len() <= ANSWERS + PACKETS);
        phone.internet.reset();
        assert!(phone.internet.calls.is_empty() && phone.internet.to_phone().is_none());
    }

    #[test]
    fn nonsense_from_the_phone_does_no_harm() {
        let mut phone = Phone::new(false);
        let mut seed = 1u32;
        let mut random = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 24) as u8
        };
        for i in 0..50_000 {
            let mut packet: Vec<u8> = (0..random() as usize % 80).map(|_| random()).collect();
            if i % 2 == 0 {
                packet = datagram(at(PHONE, 1), DNS, &packet);
                packet[16..20].copy_from_slice(&HOST);
            } else if packet.len() > 24 {
                // a header that is right, for TCP to the page
                packet[..20].copy_from_slice(&datagram(at(PHONE, 1), 1, &[0; 60])[..20]);
                let length = packet.len() as u8;
                (packet[3], packet[9]) = (length, 6);
                packet[16..20].copy_from_slice(&HOST);
                packet[22..24].copy_from_slice(&[0, 80]);
            }
            phone.internet.from_phone(phone.now, packet);
            phone.step();
        }
        assert!(phone.internet.calls.len() <= CALLS);
    }

    #[test]
    fn the_unsafe_page_says_why() {
        let page = unsafe_page(CertificateFault::Expired, reads_pages(b"GET / HTTP/1.1\r\nHost: a\r\nAccept: text/HTML, */*\r\n\r\n"));
        assert!(page.starts_with("HTTP/1.0 200 OK\r\n"), "{page}");
        let program = unsafe_page(CertificateFault::Expired, reads_pages(b"GET /html HTTP/1.1\r\nAccept: */*\r\n\r\n"));
        assert!(program.starts_with("HTTP/1.0 502 Bad Gateway\r\n"), "{program}");
        assert!(page.contains("This site is not safe"), "{page}");
        assert!(page.contains("Its certificate has expired."), "{page}");
        let page = unsafe_page(CertificateFault::ForAnotherSite, true);
        assert!(page.contains("Its certificate is for another site."), "{page}");
        let page = unsafe_page(CertificateFault::UnknownIssuer, true);
        assert!(page.contains("Its certificate comes from an unknown issuer."), "{page}");
        let page = unsafe_page(CertificateFault::NotValid, true);
        assert!(page.contains("Its certificate is not valid."), "{page}");
    }

    #[test]
    fn an_unreachable_site_has_its_own_page() {
        let page = unreachable_page(502);
        assert!(page.contains("502 Bad Gateway"), "{page}");
        assert!(page.contains("This site cannot be reached"), "{page}");
        assert!(!page.contains("This site is not safe"), "{page}");
        let page = unreachable_page(504);
        assert!(page.contains("504 Gateway Timeout"), "{page}");
        assert!(page.contains("This site cannot be reached"), "{page}");
    }
}
