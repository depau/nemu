//! The retail 2700 firmware, 9.98: what a key does while the welcome animation still runs.
//! The image is not in the repository; without it the test says so and passes.
//!
//! Measured on this firmware: the animation takes the keys only from about 5 s of the
//! phone's time, and any key then ends it, so the first picture (the SIM question, or
//! standby) comes about 4 s earlier than the 10 s it takes alone. Before 5 s the keys are
//! still ignored, as on a real phone whose greeting runs from a fixed script.

use nemu_family_rap::{Board, RapMachine, nor_from_fpsx};
use nemu_firmware::load_fpsx;

/// Cycles of a second, and of the 100 ms that a key is held down.
const HZ: u64 = 235_000_000;
const KEY_HOLD: u64 = HZ / 10;
/// When the first picture comes without a key, and the earliest press that ends the animation.
const ALONE: u64 = 10;
const EARLIEST: u64 = 5;

/// A machine with the retail flash and Nemu's SIM, as `nemu-two-rm561` starts one.
fn phone() -> Option<RapMachine> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../firmware/rm561/files/Nokia 2700 (RM-561) 9.98/RM-561");
    let files = ["mcusw", "ppm_mh", "image_mh_blac"].map(|ext| std::fs::read(format!("{dir}/rm561__09.98.{ext}")));
    let [Ok(mcusw), Ok(ppm), Ok(image)] = files else {
        eprintln!("skipped: retail firmware not present");
        return None;
    };
    let files = [mcusw, ppm, image].map(|f| load_fpsx(&f).unwrap());
    let board = Board::rm561();
    let mut machine = RapMachine::new(&board, nor_from_fpsx(&board, &files).unwrap()).unwrap();
    machine.synthetic_drm_key = true;
    machine.cpu.idle_skip = true;
    machine.set_outputs(true);
    machine.insert_sim(None);
    Some(machine)
}

/// Whether the screen shows something, not the boot logo or white: the sign the host reads
/// for the phone to have started, see machine.rs.
fn is_picture(m: &RapMachine) -> bool {
    let lcd = m.lcd.lock().unwrap();
    lcd.on && lcd.frame.iter().filter(|&&b| b != 0 && b != 0xFF).count() > lcd.frame.len() / 4
}

/// The guest seconds so far.
fn seconds(m: &RapMachine) -> u64 {
    m.guest_time() / HZ
}

/// Run until the first picture, and say when it came. Every key is a short press, as the
/// host delivers them while the phone starts.
fn first_picture(m: &mut RapMachine, at: u64, key: &str) -> u64 {
    m.run((at * HZ).saturating_sub(m.guest_time()) as usize).unwrap();
    if !key.is_empty() {
        assert!(m.set_key(key, true));
        m.run(KEY_HOLD as usize).unwrap();
        assert!(m.set_key(key, false));
    }
    while !is_picture(m) {
        m.run(HZ as usize).unwrap();
    }
    seconds(m)
}

#[test]
fn a_key_from_five_seconds_ends_the_welcome_animation() {
    let Some(mut alone) = phone() else { return };
    assert_eq!(first_picture(&mut alone, ALONE, ""), ALONE, "the animation ends by itself");
    // Before the firmware takes the keys, the press changes nothing.
    for (at, key) in [(1, "soft_left"), (3, "centre")] {
        let Some(mut m) = phone() else { return };
        assert_eq!(first_picture(&mut m, at, key), ALONE, "{key} at {at} s is still ignored");
    }
    // From the fifth second on, any key ends it at once.
    for (at, key) in [(EARLIEST, "soft_left"), (EARLIEST, "centre"), (7, "up"), (7, "1")] {
        let Some(mut m) = phone() else { return };
        assert_eq!(first_picture(&mut m, at, key), at + 1, "{key} at {at} s ends the welcome");
    }
}

/// This timing used to interrupt a five-byte SIM command before its FIFO was primed.
/// The transmit handler then read past RAM, at 0xD9D6B000 from 0xFE001A82 [H].
#[test]
fn sim_commands_survive_speed_changes_while_starting() {
    let Some(mut m) = phone() else { return };
    m.set_identity(nemu_family_rap::identity::Identity::from_random(
        std::array::from_fn(|i| (4 * 17 + i * 31) as u8),
    ));
    m.set_random_seed(std::array::from_fn(|i| (4 * 19 + i * 37) as u8));
    m.calibrate();
    m.start_network(nemu_family_rap::Network::default());
    m.take_texts();
    m.set_network_clock(1_798_682_400, 0);
    m.correct_clock(1_798_682_400, 86400);
    for tenth in 0..200 {
        m.set_cpu_speed(96 + (4 + tenth) % 5);
        m.run(HZ as usize / 10).unwrap();
        assert_eq!(m.fault(), None, "SIM command at tenth {tenth}");
        assert_eq!(m.restart(), None, "unexpected restart at tenth {tenth}");
    }
    assert!(is_picture(&m), "the phone reaches its first screen");
}

/// The firmware dims the display and switches the keypad light off before its separate
/// display-off request. A key after that brings the backlight and the picture back.
#[test]
fn backlight_dims_before_the_panel_sleeps_and_a_key_wakes_both() {
    let Some(mut m) = phone() else { return };
    m.start_network(nemu_family_rap::Network::default());
    m.set_network_clock(1_798_682_400, 0);
    m.correct_clock(1_798_682_400, 86400);
    m.run(20 * HZ as usize).unwrap();
    assert!(m.set_key("centre", true));
    m.run(KEY_HOLD as usize).unwrap();
    assert!(m.set_key("centre", false));
    m.run((4 * HZ - KEY_HOLD) as usize).unwrap();
    assert!(m.set_key("soft_right", true));
    m.run(KEY_HOLD as usize).unwrap();
    assert!(m.set_key("soft_right", false));
    m.run(12 * HZ as usize).unwrap();
    {
        let light = m.cbus.lock().unwrap();
        assert_eq!(light.brightness(), 39, "the display has faded from PWM 127 to 50");
        assert!(!light.key_light(), "the keypad light goes off before the display");
        assert!(m.lcd.lock().unwrap().on, "dimming must not hide the picture");
    }
    m.run(10 * HZ as usize).unwrap();
    assert_eq!(m.cbus.lock().unwrap().brightness(), 0);
    assert!(!m.lcd.lock().unwrap().on, "this firmware separately switches the panel off");
    assert!(m.set_key("centre", true));
    m.run(KEY_HOLD as usize).unwrap();
    assert!(m.set_key("centre", false));
    m.run(2 * HZ as usize).unwrap();
    assert_eq!(m.cbus.lock().unwrap().brightness(), 100);
    assert!(m.cbus.lock().unwrap().key_light());
    assert!(m.lcd.lock().unwrap().on);
}

#[test]
fn the_end_key_does_not_switch_a_starting_phone_off() {
    let Some(mut m) = phone() else { return };
    m.run(3 * HZ as usize).unwrap();
    // The host only ever gives the firmware a short press while it starts, however long
    // the user holds the key.
    assert!(m.set_key("end", true));
    m.run(KEY_HOLD as usize).unwrap();
    assert!(m.set_key("end", false));
    m.run(10 * HZ as usize).unwrap();
    assert!(!m.powered_off(), "a short end key cannot switch it off while it starts");
}

/// Out of reach at any moment, also while it searches or rings, it goes on and finds its network again. So does one that
/// started out of reach.
#[test]
fn it_loses_its_network_and_finds_it_again() {
    let Some(mut m) = phone() else { return };
    let calls = |m: &mut RapMachine| m.with_cell(|cell| std::iter::from_fn(|| cell.take_call()).collect::<Vec<_>>()).unwrap();
    m.start_network(nemu_family_rap::Network::default());
    m.with_cell(|cell| cell.take_calls());
    m.leave_network();
    m.run(40 * HZ as usize).unwrap();
    for gone in [0, 300, 2000, 30_000] {
        m.start_network(nemu_family_rap::Network::default());
        calls(&mut m);
        let mut rings = false;
        for _ in 0..60 {
            m.with_cell(|cell| cell.call("6368"));
            m.run(HZ as usize).unwrap();
            rings |= calls(&mut m).contains(&nemu_gsm::CallEvent::Rings);
            if rings { break; }
        }
        assert!(rings, "it hears nobody, after {gone} ms");
        m.leave_network();
        assert!(m.with_cell(|_| ()).is_none() && !m.is_connected());
        m.run((gone * HZ / 1000) as usize).unwrap();
        assert_eq!((m.fault(), m.restart().is_some()), (None, false), "after {gone} ms");
    }
}
