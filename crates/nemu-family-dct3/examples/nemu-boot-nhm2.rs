//! Run a firmware without a window and print its display.
//!
//! `cargo run --release -p nemu-family-dct3 --example nemu-boot-nhm2 -- <file.fls> <seconds> [sim] [ms:key]…`
//!
//! `sim` puts a SIM card in, `network` starts Nemu's cell. `900:menu` presses the menu key for 300 ms at 0.9 s.

use nemu_cpu_arm926::RegisterARM as R;
use nemu_family_dct3::{mad2::CLOCK, Board, Dct3Machine};

/// Instructions in 1 ms.
const MS: u64 = 4815;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let image = std::fs::read(&args[0]).expect("the firmware");
    let end: u64 = 1000 * args[1].parse::<u64>().expect("seconds");
    let mut keys = Vec::new();
    for arg in args[2..].iter().filter(|arg| !["sim", "3330", "3410", "network"].contains(&arg.as_str())) {
        let (ms, key) = arg.split_once(':').expect("ms:key");
        let ms: u64 = ms.parse().expect("milliseconds");
        keys.extend([(ms, key, true), (ms + 300, key, false)]);
    }
    let has = |name: &str| args.iter().any(|arg| arg == name);
    let board = if has("3410") { Board::nhm2() } else if has("3330") { Board::nhm6() } else { Board::nhm5() };
    let mut phone = Dct3Machine::new(board, &image);
    phone.set_outputs(true);
    if args.iter().any(|arg| arg == "sim") {
        phone.insert_fake_sim(None);
    }
    if args.iter().any(|arg| arg == "network") {
        phone.start_network(nemu_family_dct3::Network::default());
    }
    let mut seen = String::new();
    for ms in 0..end {
        for &(at, key, down) in &keys {
            if at == ms {
                assert!(phone.set_key(key, down), "no key {key}");
            }
        }
        if let Err(e) = phone.run(MS) {
            println!("{ms} ms: {e}");
            for (name, register) in [("pc", R::PC), ("lr", R::LR), ("sp", R::SP), ("r0", R::R0), ("r1", R::R1), ("r2", R::R2), ("r3", R::R3)] {
                print!("{name} {:08X}  ", phone.cpu.reg_read(register).unwrap());
            }
            println!();
            break;
        }
        if phone.powered_off() {
            println!("{ms} ms: off");
            break;
        }
        for event in phone.take_outputs() {
            match event.output {
                nemu_core::Output::Wave { quarter_hz, .. } => println!("{ms} ms: the buzzer, {} Hz", quarter_hz / 4),
                output => println!("{ms} ms: {output:?}"),
            }
        }
        let picture = phone.lcd().to_string();
        if ms % 500 == 499 && picture != seen {
            println!("---- {ms} ms, light {}\n{picture}", phone.lit());
            seen = picture;
        }
    }
    let seconds = phone.guest_time() as f64 / CLOCK as f64;
    println!("{seconds:.3} s of the phone's time, {} instructions, {} reboots, registered {}", phone.cpu.icount, phone.reboots(), phone.is_registered());
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    format!("{:?}", phone.cpu.snapshot()).hash(&mut hash);
    phone.snapshot().take_ram().hash(&mut hash);
    phone.flash().hash(&mut hash);
    phone.lcd().to_string().hash(&mut hash);
    println!("state hash: {:016x}", hash.finish());
}
