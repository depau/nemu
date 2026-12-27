//! Nokia's firmware on the whole machine, version 5.79. The image is not in the repository:
//! firmware/nhm5/README.md says where it is from. Without it the tests pass and do
//! nothing.

use nemu_family_dct3::{Board, Dct3Machine};

/// Instructions in 1 ms.
const MS: u64 = 4815;

fn phone() -> Option<Dct3Machine> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../firmware/nhm5/files/noki3310/3310 nr1 v5.79.fls");
    let Ok(image) = std::fs::read(path) else {
        eprintln!("skipped: no {path}");
        return None;
    };
    Some(Dct3Machine::new(Board::nhm5(), &image))
}

/// Press a key for half a second, wait, and return the display.
fn press(phone: &mut Dct3Machine, key: &str, ms: u64) -> String {
    for (down, ms) in [(true, 500), (false, ms)] {
        assert!(phone.set_key(key, down));
        phone.run(ms * MS).unwrap();
    }
    phone.lcd().to_string()
}

#[test]
fn waits_for_a_sim_and_takes_keys() {
    let Some(mut phone) = phone() else { return };
    let mut picture = |key: &str, ms: u64| press(&mut phone, key, ms);
    // it asks for the card, with the battery at the right edge
    let insert = picture("end", 14_500);
    assert!(insert.lines().filter(|line| line.chars().count() > 80).count() > 10, "{insert}");
    let volume = picture("up", 200);
    assert_ne!(volume, insert);
    assert_ne!(picture("down", 200), volume);
    // the volume goes away by itself; the watchdog would have ended this before
    assert_eq!(picture("5", 40_000), insert);
}

#[test]
fn standby_and_menu() {
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim();
    press(&mut phone, "end", 39_500);
    // without a battery the clock stood still, so it asks for the time and then the date
    for key in ["1", "2", "3", "4", "menu"] {
        press(&mut phone, key, 1000);
    }
    phone.run(5000 * MS).unwrap();
    press(&mut phone, "menu", 5000);
    // above "Menu" are the time and a picture that moves
    let below = |picture: String| picture.lines().skip(20).collect::<Vec<_>>().join("\n");
    let standby = below(phone.lcd().to_string());
    phone.run(60_000 * MS).unwrap();
    assert_eq!(below(phone.lcd().to_string()), standby);
    let first = press(&mut phone, "menu", 1000);
    let second = press(&mut phone, "down", 1000);
    assert_ne!(below(first.clone()), standby);
    // the names of the menus
    assert_ne!(first.lines().take(8).collect::<String>(), second.lines().take(8).collect::<String>());
    assert_eq!(below(press(&mut phone, "clear", 3000)), standby);
}
