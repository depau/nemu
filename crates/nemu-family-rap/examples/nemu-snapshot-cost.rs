//! Snapshot costs of the 2700, measured on a booted phone (release build): memory held
//! by one snapshot before and after the first flash write, after it is dropped, and the
//! length of the pause the one-time 64-MiB copy-on-write copy causes in a running phone.
//!
//! `cargo run --release --example nemu-snapshot-cost -- [more boot instructions]`

use nemu_family_rap::{nor_from_fpsx, Board, RapMachine};
use nemu_firmware::load_fpsx;
use std::hint::black_box;
use std::time::Instant;

const OTHER_FILES: [&str; 2] = ["ppm_mh", "image_mh_blac"];

/// Resident pages of this process, in bytes.
fn resident() -> u64 {
    let statm = std::fs::read_to_string("/proc/self/statm").unwrap();
    std::iter::once(0)
        .chain(statm.split(' ').map(|n| n.parse::<u64>().unwrap()))
        .nth(2)
        .unwrap()
        * 4096
}

fn main() {
    let firmware = |name: &str| {
        std::fs::read(format!(
            "{}/../../firmware/rm561/files/Nokia 2700 (RM-561) 9.98/RM-561/rm561__09.98.{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    };
    let mut board = Board::rm561();
    board.synthetic_drm_key = true;
    let files = OTHER_FILES.iter().map(|n| load_fpsx(&firmware(n)).unwrap())
        .chain([load_fpsx(&firmware("mcusw")).unwrap()])
        .collect::<Vec<_>>();
    let nor = nor_from_fpsx(&board, &files).unwrap();
    let mut machine = RapMachine::new(&board, nor).unwrap();
    let extra: usize = std::env::args().nth(1).map_or(0, |n| n.parse().unwrap());
    machine.run(3_000_000_000 + extra).unwrap();

    // Control: the same phone run the same length again, without any snapshot, so that the
    // growth of the running machine itself does not count as a snapshot cost.
    let control_before = resident();
    machine.run(300_000_000).unwrap();
    let control = resident() - control_before;

    // One snapshot held, nothing written to the flash yet.
    let plain = resident();
    let snapshot = machine.snapshot();
    black_box(&snapshot);
    println!("one snapshot held, before the first flash write: {} bytes", resident() - plain);

    // Restore to the snapshot, then let the phone run: the first flash write after the
    // restore copies the shared 64-MiB array once, while the phone is running.
    let after_restore = resident();
    let began = Instant::now();
    let undo = machine.restore(&snapshot).unwrap();
    let restored = began.elapsed();
    black_box(&undo);
    println!("restore, without running: {restored:?}, {} bytes more", resident() - after_restore);
    let began = Instant::now();
    machine.run(300_000_000).unwrap();
    let ran = began.elapsed();
    println!("300M instructions with the undo held, first flash write inside: {ran:?}");
    println!("one snapshot and its undo, after a flash write: {} bytes", resident() - plain);

    // What a second snapshot costs once the flash base is shared with the first.
    let second = machine.snapshot();
    black_box(&second);
    println!("a second snapshot on top: {} bytes more", resident() - plain);

    drop(snapshot);
    drop(undo);
    drop(second);
    println!("all dropped: {} bytes above the plain phone", resident() - plain);
    println!("the same run without any snapshot grows by: {control} bytes");
}
