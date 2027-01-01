//! The browser of a phone that already has a set of a real operator: press Services, Home, and
//! print what the phone does then. With `NEMU_TRACE` the network layer prints every message.
//!
//! `cargo run --release -p nemu-family-dct3 --example wap-browser -- <file.fls> [seconds] [ms:key]…`

use nemu_family_dct3::{Board, Dct3Machine, Network};

/// Instructions in 1 ms.
const MS: u64 = 4815;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let image = std::fs::read(&args[0]).expect("the firmware");
    let end: u64 = args.get(1).map(|s| s.parse().unwrap_or(60)).unwrap_or(60);
    let mut keys = Vec::new();
    for arg in &args[2..] {
        let (ms, key) = arg.split_once(':').expect("ms:key");
        let ms: u64 = ms.parse().expect("milliseconds");
        keys.extend([(ms, key)]);
    }
    let mut phone = Dct3Machine::new(Board::nhm2(), &image);
    phone.insert_fake_sim(None);
    phone.start_network(Network::default());
    phone.set_first_clock(1_798_461_240);
    phone.set_outputs(true);
    phone.run(25_000 * MS).unwrap();
    assert!(phone.is_registered(), "the phone must find the network first");
    phone.with_cell(|cell| cell.take_calls());
    let mut seen = String::new();
    for ms in 0..end * 1000 {
        for &(at, key) in &keys {
            if at == ms {
                if !phone.set_key(key, true) {
                    eprintln!("[trace] key {key} refused at {ms} ms");
                }
                phone.run(150 * MS).unwrap();
                phone.set_key(key, false);
            }
        }
        phone.run(MS).unwrap();
        for event in phone.with_cell(|cell| std::iter::from_fn(|| cell.take_call()).collect::<Vec<_>>()).unwrap_or_default() {
            println!("---- {ms} ms: call {event:?}");
        }
        for taken in phone.with_cell(|cell| std::iter::from_fn(|| cell.take_sent()).collect::<Vec<_>>()).unwrap_or_default() {
            println!("---- {ms} ms: sent {taken:?}");
        }
        for output in phone.take_outputs() {
            if let nemu_core::Output::Wave { quarter_hz, .. } = output.output {
                println!("---- {ms} ms: the buzzer, {} Hz", quarter_hz / 4);
            }
        }
        let picture = phone.lcd().to_string();
        if picture != seen {
            println!("---- {ms} ms\n{picture}");
            seen = picture;
        }
    }
}
