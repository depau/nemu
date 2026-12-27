//! The addresses of this device, for the user to choose from.

use std::net::{IpAddr, Ipv4Addr};

use if_addrs::IfAddr;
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
        assert_eq!((kind("rmnet_data0"), kind("wlan0"), kind("virbr0")), (None, Some("wifi"), Some("vm")));
    }
}
