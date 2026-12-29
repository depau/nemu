//! The addresses of this device, for the user to choose from.

use std::net::{IpAddr, Ipv4Addr};

use crate::if_addrs::{self, IfAddr};
use nemu_group::Network;
use serde_json::{json, Value};

/// By name, as far as the names of interfaces tell. `None` for those that are not offered.
fn kind(name: &str) -> Option<&'static str> {
    let starts = |prefixes: &[&str]| prefixes.iter().any(|p| name.starts_with(p));
    // Mobile data would offer the phone to the internet.
    if starts(&["rmnet", "ccmni", "wwan", "pdp", "v4-rmnet", "veth", "dummy"]) {
        None
    } else if starts(&["wlan", "wlp", "wlo", "wlx", "Wi-Fi"]) {
        Some("wifi")
    } else if starts(&["virbr", "vmnet", "vboxnet", "docker", "br-", "lxc"]) {
        Some("vm")
    } else if starts(&["tun", "tap", "wg", "wt", "ppp", "utun", "tailscale", "ipsec"]) {
        Some("vpn")
    } else if starts(&["ap", "swlan", "softap", "rndis", "usb", "ncm", "bt-pan", "bridge"]) {
        Some("sharing")
    } else if starts(&["eth", "en", "em", "Ethernet"]) {
        Some("ethernet")
    } else {
        Some("other")
    }
}

/// The best first: a phone is used in a Wi-Fi, a computer has virtual machines.
const ORDER: [&str; 6] = if cfg!(target_os = "android") {
    ["wifi", "ethernet", "sharing", "vpn", "vm", "other"]
} else {
    ["vm", "ethernet", "wifi", "sharing", "vpn", "other"]
};

/// The lasting IPv6 addresses in Linux's `if_inet6`, with their interfaces. Other systems do not
/// tell so easily which ones are temporary.
fn lasting_v6(table: &str) -> Vec<(String, IpAddr)> {
    let line = |line: &str| {
        let fields: Vec<_> = line.split_whitespace().collect();
        let [address, _, _, scope, flags, name] = fields[..] else { return None };
        let number = |text| u128::from_str_radix(text, 16).ok();
        const TEMPORARY_OLD_OR_UNTESTED: u128 = 0x01 | 0x20 | 0x40;
        let fits = number(scope)? == 0 && number(flags)? & TEMPORARY_OLD_OR_UNTESTED == 0;
        fits.then_some((name.to_owned(), IpAddr::V6(number(address)?.into())))
    };
    table.lines().filter_map(line).collect()
}

/// Where other computers may reach this one: kind, interface and address.
fn others() -> Vec<(&'static str, String, IpAddr)> {
    let all = if_addrs::get_if_addrs().unwrap_or_default().into_iter().filter(|i| i.is_oper_up());
    let v4 = all.filter_map(|i| match &i.addr {
        IfAddr::V4(a) if !a.ip.is_loopback() && !a.ip.is_link_local() => Some((i.name.clone(), IpAddr::V4(a.ip))),
        _ => None,
    });
    let v6 = lasting_v6(&std::fs::read_to_string("/proc/net/if_inet6").unwrap_or_default());
    let mut found: Vec<_> = v4.chain(v6).filter_map(|(name, ip)| Some((kind(&name)?, name, ip))).collect();
    let place = |kind| ORDER.iter().position(|k| *k == kind);
    found.sort_by(|a, b| (place(a.0), &a.1, a.2).cmp(&(place(b.0), &b.1, b.2)));
    found
}

/// A network that this device is in, as the user is asked about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Net {
    /// The same for the same network at another time. Empty if there is no way to tell: then it
    /// is asked about again after each change.
    pub id: String,
    pub name: String,
    pub kind: String,
    pub network: Network,
}

/// Is this the side of a network that this device shares with others? A computer that uses the
/// connection of a smartphone over a cable has an interface with such a name, too.
fn shares(name: &str) -> bool {
    cfg!(target_os = "android") || !["rndis", "usb", "ncm", "bt-pan"].iter().any(|p| name.starts_with(p))
}

/// The addresses of the network behind an interface. In a VPN each device is often alone in its
/// own, and all others are somewhere in the block that the address is from.
fn whole(address: Ipv4Addr, prefix: u8, kind: &str) -> Option<Network> {
    let prefix = match address.octets() {
        _ if prefix <= 30 => prefix,
        _ if kind != "vpn" => return None,
        [10, ..] => 8,
        [100, ..] => 10,
        [172, ..] => 12,
        _ => 16,
    };
    Some(Network { address, prefix, vpn: kind == "vpn" })
}

/// Private addresses, and those of 100.64.0.0/10, which VPNs use. So do providers of mobile data,
/// but the kind of the interface leaves these out.
fn fits(address: Ipv4Addr, kind: &str) -> bool {
    let [a, b, ..] = address.octets();
    address.is_private() || kind == "vpn" && a == 100 && b & 0xC0 == 64
}

/// The interfaces whose networks may be used, with the kind of each: Wi-Fi, cable, a VPN, and what
/// this device shares itself. An unknown kind does not count, so mobile data never does.
fn usable() -> Vec<(String, &'static str, Network)> {
    let all = if_addrs::get_if_addrs().unwrap_or_default().into_iter().filter(|i| i.is_oper_up());
    let mut found: Vec<_> = all
        .filter_map(|i| {
            let kind = kind(&i.name).filter(|k| matches!(*k, "wifi" | "ethernet" | "vpn") || *k == "sharing" && shares(&i.name))?;
            let IfAddr::V4(a) = &i.addr else { return None };
            let network = whole(a.ip, a.prefixlen, kind).filter(|_| fits(a.ip, kind))?;
            Some((i.name, kind, network))
        })
        .collect();
    found.sort_by(|a, b| (&a.0, a.2.address).cmp(&(&b.0, b.2.address)));
    found
}

/// The hardware address of the router behind an interface, by the tables of Linux.
fn router(routes: &str, neighbours: &str, interface: &str) -> Option<(Ipv4Addr, Option<String>)> {
    let gateway = routes.lines().find_map(|line| {
        let fields: Vec<_> = line.split_whitespace().collect();
        let [name, "00000000", gateway, ..] = fields[..] else { return None };
        (name == interface).then(|| u32::from_str_radix(gateway, 16).ok().map(|g| Ipv4Addr::from(g.to_ne_bytes())))?
    })?;
    let hardware = neighbours.lines().find_map(|line| {
        let fields: Vec<_> = line.split_whitespace().collect();
        let [ip, _, _, hardware, _, name] = fields[..] else { return None };
        let known = hardware != "00:00:00:00:00:00";
        (name == interface && ip.parse() == Ok(gateway) && known).then(|| hardware.to_owned())
    });
    Some((gateway, hardware))
}

fn router_of(interface: &str) -> Option<String> {
    let read = |path| std::fs::read_to_string(path).unwrap_or_default();
    let look = || router(&read("/proc/net/route"), &read("/proc/net/arp"), interface);
    let (gateway, hardware) = look()?;
    hardware.or_else(|| {
        // Whoever sends something there learns its hardware address first.
        let socket = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
        socket.send_to(&[], (gateway, 9)).ok()?;
        std::thread::sleep(std::time::Duration::from_millis(200));
        look()?.1
    })
}

/// The name of the Wi-Fi in the answer of NetworkManager's nmcli.
fn wifi_in(answer: &str, interface: &str) -> Option<String> {
    let name = answer.lines().find_map(|line| line.strip_prefix("yes:")?.strip_prefix(interface)?.strip_prefix(':'))?;
    Some(name.replace("\\:", ":").replace("\\\\", "\\")).filter(|n| !n.is_empty())
}

fn wifi_of(interface: &str) -> Option<String> {
    let command = ["-t", "-f", "ACTIVE,DEVICE,SSID", "device", "wifi", "list", "--rescan", "no"];
    let output = std::process::Command::new("nmcli").args(command).output().ok()?;
    wifi_in(&String::from_utf8_lossy(&output.stdout), interface)
}

/// When this changes, it is another network: the interface, the addresses, and the router.
type Mark = (String, Network, Option<String>);

/// Finds the networks of this device, and asks the system about one only when it has changed.
#[derive(Default)]
pub(crate) struct Finder {
    known: Vec<(Mark, Net)>,
    /// What the frontend has said, where the system tells only an app.
    given: Option<Vec<Net>>,
}

impl Finder {
    /// The frontend knows the networks: their id, name, kind and address. Android tells them only to
    /// an app with a permission. Of what this device shares itself, Nemu often knows by the name of the interface.
    pub fn give(&mut self, given: Vec<(String, String, String, Ipv4Addr)>) {
        let nets = given.into_iter().filter_map(|(id, name, kind, address)| {
            let found = usable().into_iter().find(|u| u.2.address == address)?;
            Some(Net { id, name, network: whole(address, found.2.prefix, &kind)?, kind })
        });
        self.given = Some(nets.collect());
    }

    /// May take some hundred milliseconds after a change.
    pub fn look(&mut self) -> Vec<Net> {
        let usable = usable();
        if cfg!(target_os = "android") || self.given.is_some() {
            let there = |n: &&Net| usable.iter().any(|u| u.2.address == n.network.address);
            let given = self.given.iter().flatten().filter(there).cloned();
            let mut all: Vec<Net> = given.collect();
            let told = |network: Network| self.given.iter().flatten().any(|n| n.network == network);
            all.extend(usable.iter().filter(|u| u.1 == "sharing" && !told(u.2)).map(|u| describe(&u.0, u.1, u.2, None)));
            return all;
        }
        let before = std::mem::take(&mut self.known);
        for (interface, kind, network) in usable {
            let router = if matches!(kind, "wifi" | "ethernet") { router_of(&interface) } else { None };
            let mark = (interface, network, router);
            let net = before.iter().find(|k| k.0 == mark).map(|k| k.1.clone());
            let net = net.unwrap_or_else(|| describe(&mark.0, kind, network, mark.2.as_deref()));
            self.known.push((mark, net));
        }
        self.known.iter().map(|k| k.1.clone()).collect()
    }
}

fn describe(interface: &str, kind: &str, network: Network, router: Option<&str>) -> Net {
    let wifi = if kind == "wifi" { wifi_of(interface) } else { None };
    let id = match (kind, &wifi, router) {
        ("wifi", Some(name), _) => format!("wifi:{name}"),
        ("wifi" | "ethernet", _, Some(router)) => format!("router:{router}"),
        // the next VPN may have the same interface
        ("vpn", ..) => format!("vpn:{interface}:{}", network.address),
        ("sharing", ..) => "sharing".into(),
        _ => String::new(),
    };
    let name = match kind {
        "wifi" => wifi.unwrap_or_else(|| "Wi-Fi".into()),
        "ethernet" => "Ethernet".into(),
        "sharing" => "Hotspot of this device".into(),
        _ => interface.into(),
    };
    Net { id, name, kind: kind.into(), network }
}

pub fn addresses() -> Value {
    let show = |(kind, name, ip): (&str, String, IpAddr)| json!({"kind": kind, "interface": name, "address": ip.to_string()});
    std::iter::once(("this", String::new(), Ipv4Addr::LOCALHOST.into())).chain(others()).map(show).collect()
}

/// Does this device still have the address?
pub(crate) fn has(address: IpAddr) -> bool {
    let all = if_addrs::get_if_addrs();
    address.is_loopback() || all.map_or(true, |all| all.iter().any(|i| i.ip() == address))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_lasting_addresses_of_the_whole_network_count() {
        let table = "\
fe80000000000000fc5400fffe123456 6fe 40 20 80    vnet0
fd00000000000000123456fffe789abc 03 40 00 00  enp35s0
fd000000000000000000000000000001 03 40 00 01  enp35s0
fd000000000000000000000000000002 03 40 00 20  enp35s0
00000000000000000000000000000001 01 80 10 80       lo
";
        assert_eq!(lasting_v6(table), [("enp35s0".into(), "fd00::1234:56ff:fe78:9abc".parse().unwrap())]);
    }

    #[test]
    fn this_computer_is_first_and_nothing_is_there_that_is_gone() {
        let list = addresses();
        assert_eq!((&list[0]["kind"], &list[0]["address"]), (&json!("this"), &json!("127.0.0.1")));
        for entry in list.as_array().unwrap() {
            assert!(has(entry["address"].as_str().unwrap().parse().unwrap()));
        }
        assert!(!has("192.0.2.1".parse().unwrap()), "an address for documents");
        assert!(!fits([100, 64, 1, 2].into(), "ethernet") && !fits([8, 8, 8, 8].into(), "vpn"));
        assert_eq!((kind("rmnet_data0"), kind("wlan0"), kind("virbr0")), (None, Some("wifi"), Some("vm")));
    }

    #[test]
    fn a_vpn_is_as_wide_as_its_block() {
        let prefix = |ip: [u8; 4], prefix, kind| whole(ip.into(), prefix, kind).map(|n| n.prefix);
        assert_eq!(prefix([100, 102, 1, 2], 32, "vpn"), Some(10));
        assert_eq!(prefix([10, 7, 0, 2], 32, "vpn"), Some(8));
        assert_eq!(prefix([10, 7, 0, 2], 24, "vpn"), Some(24));
        assert_eq!(prefix([192, 168, 1, 2], 32, "ethernet"), None);
        assert!(fits([100, 102, 1, 2].into(), "vpn"));
    }

    #[test]
    fn a_network_is_known_by_its_router_or_its_name() {
        let routes = "\
Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT
eth0\t0001A8C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\t0\t0
eth0\t00000000\tFE01A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0
";
        let neighbours = "\
IP address       HW type     Flags       HW address            Mask     Device
192.168.1.254    0x1         0x2         02:00:00:00:00:01     *        wlan0
192.168.1.254    0x1         0x2         02:00:00:00:00:02     *        eth0
192.168.1.7      0x1         0x2         02:00:00:00:00:03     *        eth0
";
        if cfg!(target_endian = "little") {
            let gateway = Ipv4Addr::new(192, 168, 1, 254);
            assert_eq!(router(routes, neighbours, "eth0"), Some((gateway, Some("02:00:00:00:00:02".into()))));
            assert_eq!(router(routes, "", "eth0"), Some((gateway, None)));
        }
        assert_eq!(router(routes, neighbours, "wlan0"), None);
        let answer = "no:wlan0:Neighbour\nyes:wlan1:Other\nyes:wlan0:Caf\u{e9}\\: guests\n";
        assert_eq!(wifi_in(answer, "wlan0").as_deref(), Some("Caf\u{e9}: guests"));
        assert_eq!(wifi_in(answer, "wlan2"), None);
    }
}
