//! MADos, a free operating system for the 3310, on the whole machine. Its image is not in the
//! repository: firmware/nhm5/README.md says how to build it. Without it the tests pass and do
//! nothing.

use nemu_cpu_arm926::RegisterARM as R;
use nemu_family_dct3::{Board, Dct3Machine};

/// Instructions in 1 ms.
const MS: u64 = 4815;

fn phone() -> Option<Dct3Machine> {
    // The "new" one is for a keypad with other wiring.
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../firmware/nhm5/custom/MADos/mados_3310_old.fls");
    let Ok(image) = std::fs::read(path) else {
        eprintln!("skipped: no {path}");
        return None;
    };
    Some(Dct3Machine::new(Board::nhm5(), &image))
}

/// Press a key for 300 ms, wait and return the display.
fn press(phone: &mut Dct3Machine, key: &str) -> String {
    for (down, ms) in [(true, 300), (false, 1200)] {
        assert!(phone.set_key(key, down));
        phone.run(ms * MS).unwrap();
    }
    phone.lcd().to_string()
}

/// Press it until the display changes. MADos loses a key that comes in the moment in which it
/// switches its interrupts on (`int_enable`); on a real phone the contact bounces.
fn change(phone: &mut Dct3Machine, key: &str) -> String {
    let before = phone.lcd().to_string();
    let mut presses = (0..5).map(|_| press(phone, key));
    presses.find(|now| *now != before).unwrap_or_else(|| panic!("{key} does nothing:\n{before}"))
}

/// Switch it on with the end key and leave the picture at the start.
fn started() -> Option<Dct3Machine> {
    let mut phone = phone()?;
    press(&mut phone, "end");
    press(&mut phone, "menu");
    Some(phone)
}

#[test]
fn menu_and_power_key() {
    let Some(mut phone) = started() else { return };
    assert!(phone.lit());
    let first = phone.lcd().to_string();
    assert!(!first.trim().is_empty() && !change(&mut phone, "down").trim().is_empty());
    assert_eq!(change(&mut phone, "up"), first);

    // the firmware feeds the watchdog, which would turn the phone off after 32 s
    phone.run(60_000 * MS).unwrap();
    assert!(!phone.powered_off());

    // The menu of the power key has "Reboot" and below it "Off".
    for entry in ["reboot", "off"] {
        let mut phone = started().unwrap();
        change(&mut phone, "end");
        if entry == "off" {
            change(&mut phone, "down");
        } else {
            // else it would switch off when it has started again
            phone.set_key("end", true);
        }
        assert_ne!(press(&mut phone, "menu"), first);
        assert_eq!(phone.powered_off(), entry == "off", "{entry}");
    }
}

#[test]
fn how_runs_are_cut_does_not_matter() {
    let (Some(mut whole), Some(mut cut)) = (started(), started()) else { return };
    let end = whole.cpu.icount + 500_000;
    whole.run(500_000).unwrap();
    // a run ends a little later than asked
    for n in (1..).map(|i| i * i % 997 + 1) {
        let Some(left) = end.checked_sub(cut.cpu.icount).filter(|&left| left > 0) else { break };
        cut.run(n.min(left)).unwrap();
    }
    assert_eq!(cut.guest_time(), whole.guest_time());
    for r in [R::R0, R::R1, R::R2, R::R3, R::SP, R::LR, R::PC, R::CPSR] {
        assert_eq!(cut.cpu.reg_read(r).unwrap(), whole.cpu.reg_read(r).unwrap());
    }
    assert!(press(&mut cut, "down") == press(&mut whole, "down"));
}
