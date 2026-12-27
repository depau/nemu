//! Nokia's firmware on the whole machine, version 5.79. The image is not in the repository:
//! firmware/nhm5/README.md says where it is from. Without it the tests pass and do
//! nothing.

use nemu_family_dct3::{Board, Dct3Machine};

/// Instructions in 1 ms.
const MS: u64 = 4815;

/// The phone, with the settings in the image or with those of a new phone.
fn phone(new: bool) -> Option<Dct3Machine> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../firmware/nhm5/files/noki3310/3310 nr1 v5.79.fls");
    let Ok(mut image) = std::fs::read(path) else {
        eprintln!("skipped: no {path}");
        return None;
    };
    if new {
        image.truncate(0x1D_0000);
    }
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
    let Some(mut phone) = phone(false) else { return };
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
fn a_new_phone_starts_to_standby() {
    let Some(mut phone) = phone(true) else { return };
    phone.insert_fake_sim();
    // no "contact service", no question for the security code
    let standby = press(&mut phone, "end", 19_500);
    let text = |picture: &str| picture.lines().map(|line| line.chars().take(78).collect::<String>().trim_end().to_string()).collect::<Vec<_>>();
    // only "Menu" and a small antenna, which says that there is no network
    assert!(text(&standby)[..13].iter().all(String::is_empty) && !text(&standby)[21].is_empty(), "{standby}");
    let first = press(&mut phone, "menu", 1000);
    let second = press(&mut phone, "down", 1000);
    // the names of the menus
    assert_ne!(first.lines().take(8).collect::<String>(), second.lines().take(8).collect::<String>());
    assert_eq!(press(&mut phone, "clear", 3000), standby);
    // it looks for a network every 31 s, and would start again if the DSP did not answer
    phone.run(200_000 * MS).unwrap();
    assert_eq!((phone.lcd().to_string(), phone.reboots(), phone.powered_off()), (standby, 0, false));
}

#[test]
fn a_used_phone_asks_for_the_time() {
    let Some(mut phone) = phone(false) else { return };
    phone.insert_fake_sim();
    let time = press(&mut phone, "end", 14_500);
    for key in ["1", "2", "3", "4", "menu"] {
        press(&mut phone, key, 1000);
    }
    assert_ne!(phone.lcd().to_string(), time);
    // it remembers a channel, and asks the DSP for that one first
    phone.run(130_000 * MS).unwrap();
    assert_eq!(phone.reboots(), 0);
}
