//! Nokia's firmware on the whole machine, version 5.79. The image is not in the repository:
//! firmware/nhm5/README.md says where it is from. Without it the test passes and does nothing.

use nemu_family_dct3::{Board, Dct3Machine};

/// Instructions in 1 ms.
const MS: u64 = 4815;

#[test]
fn waits_for_a_sim_and_takes_keys() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../firmware/nhm5/files/noki3310/3310 nr1 v5.79.fls");
    let Ok(image) = std::fs::read(path) else {
        eprintln!("skipped: no {path}");
        return;
    };
    let mut phone = Dct3Machine::new(Board::nhm5(), &image);
    let mut picture = |key: &str, ms: u64| {
        for (down, ms) in [(true, 500), (false, ms)] {
            assert!(phone.set_key(key, down));
            phone.run(ms * MS).unwrap();
        }
        phone.lcd().to_string()
    };
    // it asks for the card, with the battery at the right edge
    let insert = picture("end", 14_500);
    assert!(insert.lines().filter(|line| line.chars().count() > 80).count() > 10, "{insert}");
    let volume = picture("up", 200);
    assert_ne!(volume, insert);
    assert_ne!(picture("down", 200), volume);
    // the volume goes away by itself; the watchdog would have ended this before
    assert_eq!(picture("5", 40_000), insert);
}
