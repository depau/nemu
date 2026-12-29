//! A phone without a phone: takes part in a group and says who is in range.
//!
//! `cargo run -p nemu-group --example range <key file> <device name> [address/prefix ... [@address ...]]`
//!
//! The networks are those of this device to use, `@address` is one that the user has typed.
//! Without them it stays on this computer. `examples/range.sh` runs several in a network of
//! their own.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use nemu_bluetooth::Controller;
use nemu_group::{Key, Names, Network, Participant, PhoneEntry, Reach, TextEvent, TextPacket};

fn main() {
    let mut args = std::env::args().skip(1);
    let key = args.next().expect("a key file");
    let device = args.next().expect("a name");
    let key = Key::load_or_create(key.as_ref()).unwrap();
    let mut reach = Reach::default();
    for arg in args {
        match arg.strip_prefix('@') {
            Some(address) => reach.addresses.push(address.parse().unwrap()),
            None => {
                let (address, prefix) = arg.split_once('/').expect("address/prefix");
                reach.networks.push(Network { address: address.parse().unwrap(), prefix: prefix.parse().unwrap(), vpn: false });
            }
        }
    }
    let mut bluetooth = Controller::default();
    let number = device.bytes().fold(1u32, |n, b| n.wrapping_mul(31).wrapping_add(b.into()));
    let [a, b, c, d] = number.to_le_bytes();
    bluetooth.set_address([a, b, c, d, 0, 2]);
    // can be found and called
    bluetooth.from_phone(0, &[1, 0x1A, 0x0C, 1, 3]);
    let names = Names { device: device.clone(), ..Default::default() };
    let mut group = Participant::new(key, names);
    group.set_reach(reach);
    // one saved phone that is not running, so directories and texts are tried, too
    let mut id = [0; 16];
    device.bytes().enumerate().for_each(|(at, byte)| id[at % 16] ^= byte.wrapping_add(at as u8));
    let phone = PhoneEntry { id, name: device.clone(), number: (200_000 + u64::from(number) % 700_000).to_string(), device: String::new() };
    group.set_directory(vec![phone]);
    let begin = Instant::now();
    let (mut members, mut phones, mut sent) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    loop {
        group.step(&mut bluetooth, 0);
        let now_members: BTreeSet<String> = group.members(&bluetooth).map(|m| m.names.device.clone()).collect();
        let now_phones: BTreeSet<String> = group.directory().iter().map(|p| format!("{} {}", p.name, p.number)).collect();
        if now_members != members || now_phones != phones {
            println!("{:5.1} s  {device}: {now_members:?}, phones {now_phones:?}", begin.elapsed().as_secs_f64());
            (members, phones) = (now_members, now_phones);
        }
        for phone in group.directory() {
            if sent.insert(phone.id) {
                group.send_text(TextPacket { id: [7; 16], from: id, to: phone.id, body: b"hello".to_vec() });
            }
        }
        for event in group.take_texts() {
            if let TextEvent::Message { device, packet } = event {
                println!("{:5.1} s  {device}: text {}", begin.elapsed().as_secs_f64(), String::from_utf8_lossy(&packet.body));
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
