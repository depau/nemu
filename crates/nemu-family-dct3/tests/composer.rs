//! Nemu sees in the picture that the composer edits a tune. Without the firmware the test passes and does nothing.

use nemu_family_dct3::{Board, Dct3Machine};

/// Instructions in 1 ms.
const MS: u64 = 4815;

const V5_79: &str = "noki3310/3310 nr1 v5.79.fls";
const V6_39: &str = "3310 v6.39 Converted MCU+PPM B.fls";

/// The phone with its firmware, if the image is there.
fn phone_with(firmware: &str, new: bool) -> Option<Dct3Machine> {
    let path = format!("{}/../../firmware/nhm5/files/{firmware}", env!("CARGO_MANIFEST_DIR"));
    let Ok(mut image) = std::fs::read(&path) else {
        eprintln!("skipped: no {path}");
        return None;
    };
    if new {
        image.truncate(0x1D_0000);
    }
    Some(Dct3Machine::new(Board::nhm5(), &image))
}

/// Tap a key, and wait the gap after it goes up.
fn tap(phone: &mut Dct3Machine, key: &str, gap: u64) {
    for (down, ms) in [(true, 200u64), (false, gap)] {
        assert!(phone.set_key(key, down), "{key}");
        phone.run(ms * MS).unwrap();
    }
}

/// The editor shows its notes, and the other places do not.
#[test]
fn the_editor_shows_its_notes() {
    for firmware in [V5_79, V6_39] {
        let Some(mut phone) = phone_with(firmware, true) else { continue };
        phone.insert_fake_sim(None);
        phone.run(14_000 * MS).unwrap();
        // Standby: no notes.
        assert!(!phone.lcd().composer(), "{firmware}: standby");
        // Menu, Tones and Composer, the tune list, and then the editor.
        tap(&mut phone, "menu", 1500);
        tap(&mut phone, "5", 1500);
        tap(&mut phone, "4", 1500);
        // The tune list has its own picture at the top, not the notes.
        assert!(!phone.lcd().composer(), "{firmware}: tune list");
        tap(&mut phone, "menu", 1500);
        // The editor shows its notes.
        assert!(phone.lcd().composer(), "{firmware}: editor");
        // Two notes in, still the editor.
        tap(&mut phone, "1", 1500);
        tap(&mut phone, "5", 1500);
        assert!(phone.lcd().composer(), "{firmware}: editor with notes");
        // Options, another place, not the notes.
        tap(&mut phone, "menu", 1500);
        assert!(!phone.lcd().composer(), "{firmware}: options");
        // Out of the composer, and to the menu.
        for _ in 0..5 {
            tap(&mut phone, "clear", 1500);
        }
        assert!(!phone.lcd().composer(), "{firmware}: out of the composer");
    }
}
