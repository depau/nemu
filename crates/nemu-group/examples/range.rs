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
use nemu_group::{Key, Names, Network, Participant, Reach};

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
                reach.networks.push(Network { address: address.parse().unwrap(), prefix: prefix.parse().unwrap() });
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
    let begin = Instant::now();
    let mut before = BTreeSet::new();
    loop {
        group.step(&mut bluetooth, 0);
        let members: BTreeSet<String> = group.members(&bluetooth).map(|m| m.names.device.clone()).collect();
        if members != before {
            println!("{:5.1} s  {device}: {members:?}", begin.elapsed().as_secs_f64());
            before = members;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
