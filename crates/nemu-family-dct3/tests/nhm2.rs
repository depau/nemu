//! Stock 3410 v5.06c. The image is optional and is never checked into the repository.
//! Fresh synthetic factory data reaches Insert SIM, or standby and menus with a SIM.

use nemu_family_dct3::{Board, Dct3Machine};

const MS: u64 = 4815;

fn phone() -> Option<Dct3Machine> {
    let path = format!("{}/../../firmware/nhm2/files/3410_5-06c.fls", env!("CARGO_MANIFEST_DIR"));
    let Ok(image) = std::fs::read(&path) else {
        eprintln!("skipped: no {path}");
        return None;
    };
    Some(Dct3Machine::new(Board::nhm2(), &image))
}

fn press(phone: &mut Dct3Machine, key: &str) -> String {
    for (down, ms) in [(true, 200), (false, 300)] {
        assert!(phone.set_key(key, down));
        phone.run(ms * MS).unwrap();
    }
    phone.lcd().to_string()
}

#[test]
fn asks_for_a_sim() {
    let Some(mut phone) = phone() else { return };
    phone.run(8000 * MS).unwrap();
    let picture = phone.lcd().to_string();
    // The title's second pixel row: "Insert SIM". A blank or Contact Service frame fails.
    assert!(picture.contains("██ ▄▄▄▄▄   ▄▄▄▄  ▄▄▄▄  ▄▄ ▄▄ ▄██▄    ██  ▀▀ ██ ██▄  ▄██"), "{picture}");
    assert_eq!((phone.reboots(), phone.powered_off()), (0, false));
}

#[test]
fn starts_to_standby_and_navigates_menus_after_restore_and_radio_supervision() {
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim(None);
    phone.run(8000 * MS).unwrap();
    let standby = phone.lcd().to_string();
    // Menu / Names, with no Security code or Contact Service prompt.
    assert!(standby.contains("███▄███ ▄█▀█▄ ██▀█▄ ██ ██"), "{standby}");
    assert!(standby.lines().take(13).all(|line| line.trim().is_empty()), "{standby}");
    let messages = press(&mut phone, "soft_left");
    assert!(messages.contains("██     ██ ██▀▀▀▀  ▀█▄   ▀█▄  ▄█▀▀██ ██  ██"), "{messages}");
    let saved = phone.snapshot();
    let calls = press(&mut phone, "down");
    assert!(calls.contains("██      ▄█▀▀██ ██ ██    ██    ██▀▀▀▀ ██  ██"), "{calls}");
    drop(phone.restore(&saved).unwrap());
    assert_eq!(phone.lcd().to_string(), messages);
    assert_eq!(press(&mut phone, "soft_right"), standby);
    // The first search/supervision deadline must not restart the phone or lose the keypad.
    phone.run(30_000 * MS).unwrap();
    assert_eq!((phone.reboots(), phone.powered_off()), (0, false));
    assert_eq!(phone.lcd().to_string(), standby);
    let dial = press(&mut phone, "1");
    assert_ne!(dial, standby);
    assert_eq!(press(&mut phone, "soft_right"), standby);
}
