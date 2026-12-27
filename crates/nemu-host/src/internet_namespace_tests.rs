// Linux-only checks. Run this test in a disposable network namespace, never the host network:
// `unshare -rn <nemu-host-test-binary> namespace_routes --ignored --nocapture --test-threads=1`

use super::*;
use std::process::Command;
use std::time::Instant as Wall;

fn ip(args: &[&str]) {
    assert!(Command::new("ip").args(args).status().unwrap().success(), "ip {args:?}");
}

#[test]
#[ignore = "requires a disposable unshare -rn namespace and iproute2"]
fn namespace_routes() {
    ip(&["link", "set", "lo", "up"]);
    for (name, address) in [("wifi", "10.0.0.2/24"), ("vpn", "10.1.0.2/32"), ("wifi2", "10.2.0.2/24")] {
        ip(&["link", "add", name, "type", "dummy"]);
        ip(&["addr", "add", address, "dev", name]);
        ip(&["link", "set", name, "up"]);
    }
    ip(&["route", "add", "default", "via", "10.0.0.1", "dev", "wifi"]);
    let target: Ipv4Addr = "8.8.8.8".parse().unwrap();
    let began = Wall::now();
    let public = is_public(target);
    println!("one is_public check (debug build, isolated Wi-Fi route): {} microseconds", began.elapsed().as_micros());
    assert!(public, "ordinary Wi-Fi");
    for address in ["1.1.1.1", "9.9.9.9", "100.63.0.1", "100.128.0.1", "172.15.0.1", "172.32.0.1", "192.167.0.1", "223.255.255.1"] {
        assert!(is_public(address.parse().unwrap()), "{address}");
    }
    for own in ["11.2.3.4/8", "13.2.3.4/16", "14.2.3.4/24", "15.2.3.4/31", "16.2.3.4/32"] {
        ip(&["addr", "add", own, "dev", "lo"]);
        assert!(!is_public(own.split('/').next().unwrap().parse().unwrap()), "{own}");
    }
    ip(&["route", "add", "local", "8.8.8.8/32", "dev", "lo"]);
    assert!(!is_public(target), "local route without an interface address");
    let tcp = TcpListener::bind((target, 0)).unwrap();
    tcp.set_nonblocking(true).unwrap();
    let udp = UdpSocket::bind((target, 0)).unwrap();
    udp.set_nonblocking(true).unwrap();
    let mut phone = Phone::new(true);
    assert!(phone.talk(at(target.octets(), tcp.local_addr().unwrap().port()), b"blocked").is_empty());
    assert!(tcp.accept().is_err(), "no TCP SYN to the local service");
    phone.send(at(target.octets(), udp.local_addr().unwrap().port()), b"blocked");
    assert!(udp.recv(&mut [0; 32]).is_err(), "no UDP to the local service");
    ip(&["route", "del", "local", "8.8.8.8/32", "dev", "lo"]);

    ip(&["route", "add", "8.8.0.0/16", "dev", "vpn"]);
    assert!(!is_public(target), "split VPN public prefix");
    ip(&["route", "del", "8.8.0.0/16", "dev", "vpn"]);
    ip(&["route", "add", "8.8.0.0/16", "dev", "vpn", "table", "100"]);
    ip(&["rule", "add", "priority", "100", "to", "8.8.0.0/16", "lookup", "100"]);
    assert!(!is_public(target), "policy route to another source");
    ip(&["rule", "del", "priority", "100"]);
    ip(&["rule", "add", "priority", "100", "to", "8.8.8.8/32", "ipproto", "udp", "dport", "123", "lookup", "100"]);
    assert!(is_public(target), "the address-only probe cannot see this port-specific route");
    phone.send(at(target.octets(), 123), b"blocked");
    assert!(phone.internet.talks.is_empty(), "the actual UDP source must match too");
    ip(&["rule", "del", "priority", "100"]);
    ip(&["route", "add", "0.0.0.0/1", "dev", "vpn"]);
    ip(&["route", "add", "128.0.0.0/1", "dev", "vpn"]);
    assert!(is_public(target), "full VPN is the ordinary internet route");
    ip(&["route", "del", "0.0.0.0/1", "dev", "vpn"]);
    ip(&["route", "del", "128.0.0.0/1", "dev", "vpn"]);

    ip(&["tuntap", "add", "p2p", "mode", "tun"]);
    ip(&["addr", "add", "17.0.0.1", "peer", "18.0.0.1/32", "dev", "p2p"]);
    ip(&["link", "set", "p2p", "up"]);
    assert!(if_addrs::get_if_addrs().unwrap().iter().any(|i| i.name == "p2p" && i.is_p2p));
    assert!(!is_public("18.0.0.1".parse().unwrap()), "point-to-point peer outside the local /32");

    ip(&["route", "add", "1.1.1.1/32", "via", "10.2.0.1", "dev", "wifi2"]);
    assert!(is_public(target), "two uplinks, first source");
    assert!(is_public("1.1.1.1".parse().unwrap()), "two uplinks, second source");
    println!("Wi-Fi, /8 /16 /24 /31 /32, local route (TCP/UDP), split VPN, policy route, full VPN, point-to-point, two uplinks: passed");
}

#[test]
#[ignore = "requires a disposable unshare -rn namespace and iptables; takes 20 seconds"]
fn namespace_workers_outlive_resets_but_not_the_process_limit() {
    ip(&["link", "set", "lo", "up"]);
    ip(&["route", "add", "local", "8.8.4.4/32", "dev", "lo"]);
    assert!(Command::new("iptables").args(["-A", "OUTPUT", "-p", "tcp", "--syn", "-d", "8.8.4.4", "-j", "DROP"]).status().unwrap().success());
    let wall = Wall::now();
    let to = at([8, 8, 4, 4], 45679);
    let mut phone = Phone::new(true);
    phone.internet.allowed = |_| true;
    for _ in 0..100 {
        for port in 1024..1024 + THREADS as u16 { phone.internet.call(port, to); }
        phone.internet.reset();
    }
    assert_eq!(Arc::strong_count(&phone.internet.threads) - 1, THREADS);
    phone.internet.switch_off();
    let mut another = Phone::new(true);
    another.internet.allowed = |_| true;
    for port in 1024..1024 + THREADS as u16 { another.internet.call(port, to); }
    assert!(another.internet.calls.is_empty(), "new phones cannot evade outstanding workers");
    assert_eq!(WORKERS.load(Ordering::Relaxed), THREADS);
    another.now = Duration::from_secs(24 * 60 * 60);
    another.internet.poll(another.now);
    assert_eq!(WORKERS.load(Ordering::Relaxed), THREADS, "guest time cannot expire real-time connects");
    println!("100 resets, switch-off, new phone, 24 hours guest time: {} workers, real {:?}", THREADS, wall.elapsed());
    while Arc::strong_count(&phone.internet.threads) > 1 {
        assert!(wall.elapsed() < Duration::from_secs(23));
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(WORKERS.load(Ordering::Relaxed), 0);
    println!("all workers released after {:?}", wall.elapsed());
}
