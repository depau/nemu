//! The 3410's firmware on the whole machine. The image is not in the repository:
//! firmware/nhm2/README.md says where it is from. Without it the test passes and does nothing.
//!
//! It does not come far: the CPU runs, the flash answers and the watchdog is fed, but the
//! firmware waits for the DSP to say that it runs, and Nemu does not answer that handshake
//! yet. So the picture is empty.

use nemu_family_dct3::{Board, Dct3Machine};

/// Instructions in 1 ms.
const MS: u64 = 4815;

fn phone() -> Option<Dct3Machine> {
    let path = format!("{}/../../firmware/nhm2/files/3410_5-06c.fls", env!("CARGO_MANIFEST_DIR"));
    let Ok(image) = std::fs::read(&path) else {
        eprintln!("skipped: no {path}");
        return None;
    };
    Some(Dct3Machine::new(Board::nhm2(), &image))
}

#[test]
fn starts_and_runs() {
    let Some(mut phone) = phone() else { return };
    // ten seconds of the phone's time: it neither starts again nor switches off, and it
    // still runs, which feeds the watchdog
    phone.run(10_000 * MS).unwrap();
    assert_eq!((phone.reboots(), phone.powered_off()), (0, false));
    phone.run(20_000 * MS).unwrap();
    assert_eq!((phone.reboots(), phone.powered_off()), (0, false));
    assert!(phone.lcd().to_string().trim().is_empty());
}
