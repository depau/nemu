//! Stock 3410 v5.06c. The image is optional and is never checked into the repository.
//! Fresh synthetic factory data reaches Insert SIM, or the Security code editor with a SIM.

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
fn security_editor_takes_digits_and_clear_and_survives_restore() {
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim(None);
    phone.run(5000 * MS).unwrap();
    let editor = phone.lcd().to_string();
    // The Security code title and OK softkey, not merely a nonempty frame.
    assert!(editor.contains("██▄    ▄▄▄   ▄▄▄ ▄▄ ▄▄ ▄▄ ▄ ▄▄ ██▄ ▄▄ ▄▄     ▄▄▄  ▄▄▄   ▄▄██"), "{editor}");
    assert!(editor.contains("▄█▀▀█▄ ██ ▄█▀"), "{editor}");
    let one = press(&mut phone, "1");
    assert!(one.contains("▀▀███▀▀"), "a masked digit must appear: {one}");
    assert_eq!(press(&mut phone, "soft_right"), editor);
    let saved = phone.snapshot();
    assert_eq!(press(&mut phone, "5"), one, "another digit has the same mask");
    drop(phone.restore(&saved).unwrap());
    assert_eq!(phone.lcd().to_string(), editor);
    // Beyond the radio supervision deadline, the editor still accepts physical keys.
    phone.run(30_000 * MS).unwrap();
    assert_eq!((phone.reboots(), phone.powered_off()), (0, false));
    assert_eq!(press(&mut phone, "3"), one);
    assert_eq!(press(&mut phone, "soft_right"), editor);
}
