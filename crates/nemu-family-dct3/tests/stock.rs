//! Nokia's firmware on the whole machine, version 5.79 and for some also the last one, 6.39. The
//! images are not in the repository: firmware/nhm5/README.md says where they are from. Without them
//! the tests pass and do nothing.

use nemu_core::Output;
use nemu_family_dct3::{Board, Dct3Machine};

/// Instructions in 1 ms.
const MS: u64 = 4815;

const V5_79: &str = "noki3310/3310 nr1 v5.79.fls";
/// It keeps some settings elsewhere.
const V6_39: &str = "3310 v6.39 Converted MCU+PPM B.fls";

/// 5.79, with the settings in the image or with those of a new phone.
fn phone(new: bool) -> Option<Dct3Machine> {
    phone_with(V5_79, new)
}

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
    keys_change_the_volume(V5_79, false);
    keys_change_the_volume(V5_79, true);
    keys_change_the_volume(V6_39, true);
}

fn keys_change_the_volume(firmware: &str, new: bool) {
    let Some(mut phone) = phone_with(firmware, new) else { return };
    let mut picture = |key: &str, ms: u64| press(&mut phone, key, ms);
    // it asks for the card, with the battery at the right edge
    let insert = picture("clear", 14_500);
    assert!(insert.lines().filter(|line| line.chars().count() > 80).count() > 10, "{insert}");
    let volume = picture("up", 200);
    assert_ne!(volume, insert);
    assert_ne!(picture("down", 200), volume);
    // the volume goes away by itself; the watchdog would have ended this before
    assert_eq!(picture("5", 40_000), insert);
}

#[test]
fn a_key_ends_the_welcome_of_a_new_phone() {
    let Some(mut phone) = phone(true) else { return };
    phone.insert_fake_sim(None);
    // Halfway through its welcome, with the hands still on the display.
    phone.run(12_000 * MS).unwrap();
    // A short press, as the host delivers keys while the phone starts.
    assert!(phone.set_key("clear", true));
    phone.run(500 * MS).unwrap();
    assert!(phone.set_key("clear", false));
    phone.run(3_000 * MS).unwrap();
    let text = |picture: &str| picture.lines().map(|line| line.chars().take(78).collect::<String>().trim_end().to_string()).collect::<Vec<_>>();
    let after = text(&phone.lcd().to_string());
    // The standby screen, instead of the rest of the animation.
    assert!(after[..13].iter().all(String::is_empty) && !after[21].is_empty(), "the key ends the welcome, not the animation that follows");
}

/// The same that it shows after the firmware's own "Clear timers".
#[test]
fn a_new_phone_has_no_call_times() {
    for version in [V5_79, V6_39] {
        let Some(mut phone) = phone_with(version, true) else { return };
        phone.insert_fake_sim(None);
        phone.run(20_000 * MS).unwrap();
        let mut show = |keys: &[&str]| {
            keys.iter().for_each(|key| { press(&mut phone, key, 1200); });
            phone.run(3000 * MS).unwrap();
            phone.lcd().to_string()
        };
        let duration = ["menu", "down", "down", "down", "menu", "down", "down", "down", "down", "menu"];
        let new = show(&duration);
        show(&["down", "down", "down", "down", "menu", "1", "2", "3", "4", "5", "menu"]);
        let flash = phone.flash();
        let mut again = Dct3Machine::new(Board::nhm5(), &flash);
        again.insert_fake_sim(None);
        again.run(20_000 * MS).unwrap();
        duration.iter().for_each(|key| { press(&mut again, key, 1200); });
        again.run(3000 * MS).unwrap();
        assert_eq!(new, again.lcd().to_string(), "{version}");
    }
}

#[test]
fn a_new_phone_starts_to_standby() {
    let Some(mut phone) = phone(true) else { return };
    phone.insert_fake_sim(None);
    // no "contact service", no question for the security code
    let standby = press(&mut phone, "clear", 19_500);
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
fn a_phone_finds_the_network() {
    for (firmware, new) in [(V5_79, true), (V6_39, true), (V5_79, false)] {
        let Some(mut phone) = phone_with(firmware, new) else { return };
        phone.insert_fake_sim(None);
        phone.start_network(nemu_family_dct3::Network::default());
        phone.run(25_000 * MS).unwrap();
        assert!(phone.is_registered(), "{firmware}");
        if !new {
            continue; // it asks for the time first
        }
        // bars at the left edge, from the top on
        let standby = phone.lcd().to_string();
        assert!(standby.lines().take(3).all(|line| line.starts_with("████")), "{standby}");
        // it stays, and does not register again and again
        phone.run(60_000 * MS).unwrap();
        assert!(phone.lcd().to_string() == standby && phone.reboots() == 0);
    }
}

/// Compose it, send it, and get it back.
#[test]
fn a_tune_goes_through_the_network() {
    for firmware in [V5_79, V6_39] {
        let Some(mut phone) = phone_with(firmware, true) else { return };
        phone.insert_fake_sim(None);
        phone.start_network(nemu_family_dct3::Network::default());
        phone.take_texts();
        phone.run(14_000 * MS).unwrap();
        // Tones, Composer, the first place: c c g g a a g
        let tap = |phone: &mut Dct3Machine, key: &str, ms: u64| {
            for (down, ms) in [(true, 200), (false, ms)] {
                assert!(phone.set_key(key, down));
                phone.run(ms * MS).unwrap();
            }
        };
        for key in ["menu", "5", "4", "menu", "1", "1", "5", "5", "6", "6", "5", "menu", "down", "down", "down", "menu"] {
            tap(&mut phone, key, 1500);
        }
        // Send, with the name "A", to 12
        for key in ["2", "menu", "1", "2", "menu"] {
            tap(&mut phone, key, 1500);
        }
        let mut sent = None;
        for _ in 0..100 {
            phone.run(100 * MS).unwrap();
            sent = phone.with_cell(|cell| cell.take_sent()).unwrap();
            if sent.is_some() {
                break;
            }
        }
        let sent = sent.expect(firmware);
        // the port for ringing tones, and the notes
        assert!(sent.to == "12" && sent.text.header && sent.text.fits(), "{sent:?}");
        assert_eq!(sent.text.data[..5], [6, 5, 4, 0x15, 0x81]);
        assert_eq!(sent.text.data[7..17], [0x02, 0x4A, 0x3A, 0x45, 0x04, 0x04, 0x00, 0x23, 0x1A, 0xCA]);
        phone.with_cell(|cell| {
            cell.answer_sent(true);
            cell.deliver(sent.text.deliver("6368", (1_800_000_000, 4)));
        });
        phone.run(15_000 * MS).unwrap();
        assert_eq!(phone.with_cell(|cell| cell.take_delivered()), Some(Some(Ok(()))), "{firmware}");
    }
}

/// The bars of the battery run while it charges, for good, and stand still without a charger.
#[test]
fn a_new_phone_charges_and_one_without_a_calibration_hears_nothing() {
    // how many different pictures there are in 5 s
    let pictures = |phone: &mut Dct3Machine| {
        let pictures = (0..25).map(|_| {
            phone.run(200 * MS).unwrap();
            phone.lcd().to_string()
        });
        pictures.collect::<std::collections::HashSet<_>>().len()
    };
    for firmware in [V5_79, V6_39] {
        let Some(mut phone) = phone_with(firmware, true) else { return };
        phone.insert_fake_sim(None);
        phone.set_battery(50);
        // from before: the same phone with the place of the calibration erased
        let mut flash = phone.flash();
        let (check, place) = (0x1E_0021, 0x1E_0026 + 0x264);
        let sum = flash[place..][..6].iter().fold(0u8, |sum, b| sum.wrapping_add(0xFF - b));
        flash[place..][..6].fill(0xFF);
        flash[check] = flash[check].wrapping_add(sum);

        phone.run(14_000 * MS).unwrap();
        let standby = phone.lcd().to_string();
        assert_eq!(pictures(&mut phone), 1, "{firmware}");
        phone.set_charger(true);
        phone.run(1500 * MS).unwrap();
        assert_ne!(phone.lcd().to_string(), standby, "{firmware}: Charging");
        phone.run(60_000 * MS).unwrap();
        assert!(pictures(&mut phone) >= 4, "{firmware}");
        phone.set_charger(false);
        phone.run(30_000 * MS).unwrap(); // the level settles
        assert_eq!((pictures(&mut phone), phone.lcd().to_string()), (1, standby), "{firmware}");

        let mut phone = Dct3Machine::new(Board::nhm5(), &flash);
        phone.insert_fake_sim(None);
        phone.set_battery(50);
        phone.run(14_000 * MS).unwrap();
        phone.set_charger(true);
        assert_eq!(pictures(&mut phone), 1, "{firmware}");
    }
}

/// A phone without the logo gets it in a message, and then looks like a new one.
#[test]
fn the_logo_can_come_in_a_message() {
    // a short one: a longer one scrolls on
    let tap = |phone: &mut Dct3Machine, key: &str| {
        for (down, ms) in [(true, 200), (false, 1500)] {
            assert!(phone.set_key(key, down));
            phone.run(ms * MS).unwrap();
        }
    };
    for firmware in [V5_79, V6_39] {
        let Some(mut phone) = phone_with(firmware, true) else { return };
        phone.insert_fake_sim(None);
        phone.start_network(nemu_family_dct3::Network::default());
        phone.run(14_000 * MS).unwrap();
        let standby = phone.lcd().to_string();
        // "Restore factory settings" removes it
        for key in ["menu", "6", "up", "up", "menu", "1", "2", "3", "4", "5", "menu"] {
            tap(&mut phone, key);
        }
        phone.run(9000 * MS).unwrap();
        for _ in 0..2 {
            tap(&mut phone, "clear");
        }
        assert_ne!(phone.lcd().to_string(), standby, "{firmware}");
        phone.with_cell(|cell| cell.deliver(nemu_family_dct3::logo_message().deliver("6368", (1_800_000_000, 4))));
        phone.run(9000 * MS).unwrap();
        assert_eq!(phone.with_cell(|cell| cell.take_delivered()), Some(Some(Ok(()))), "{firmware}");
        // Options, Save
        for key in ["menu", "down", "menu"] {
            tap(&mut phone, key);
        }
        phone.run(5000 * MS).unwrap();
        assert_eq!(phone.lcd().to_string(), standby, "{firmware}");
    }
}

/// The clock of a new phone is as if the user had set it by hand, and both keep it when they are off.
#[test]
fn a_new_phone_knows_the_date() {
    // 2026-12-28, 12:34
    const TIME: u64 = 1_798_461_240;
    let tap = |phone: &mut Dct3Machine, keys: &str| {
        for key in keys.split(' ') {
            for (down, ms) in [(true, 200), (false, 1200)] {
                assert!(phone.set_key(key, down));
                phone.run(ms * MS).unwrap();
            }
        }
        phone.lcd().to_string()
    };
    // Clock settings, Date setting
    let pages = |phone: &mut Dct3Machine| [tap(phone, "menu up up up menu down"), tap(phone, "down")];
    let start = |firmware, time: Option<u64>| {
        let mut phone = phone_with(firmware, true)?;
        phone.insert_fake_sim(None);
        if let Some(time) = time {
            phone.set_first_clock(time);
        }
        phone.run(14_000 * MS).unwrap();
        Some(phone)
    };
    let two_hours_off = |phone: &Dct3Machine| {
        let mut again = Dct3Machine::new(Board::nhm5(), &phone.flash());
        again.insert_fake_sim(phone.sim().as_deref());
        again.set_clock(phone.clock());
        again.advance_clock(7200);
        again.run(14_000 * MS).unwrap();
        again
    };
    for firmware in [V5_79, V6_39] {
        let Some(mut by_hand) = start(firmware, None) else { return };
        // Set the time, and then it asks for the date
        tap(&mut by_hand, "menu up up up menu down menu down menu 1 2 3 4 menu 2 8 1 2 2 0 2 6 menu");
        press(&mut by_hand, "clear", 1000);
        let mut again = two_hours_off(&by_hand);
        let first = pages(&mut start(firmware, Some(TIME)).unwrap());
        assert_ne!(first, pages(&mut start(firmware, None).unwrap()), "{firmware}: not set");
        let later = pages(&mut two_hours_off(&start(firmware, Some(TIME)).unwrap()));
        assert_eq!(pages(&mut again), later, "{firmware}");
        assert!(first[0] != later[0] && first[1] == later[1], "{firmware}: another hour of the same day");
    }
}

#[test]
fn a_used_phone_asks_for_the_time() {
    let Some(mut phone) = phone(false) else { return };
    phone.insert_fake_sim(None);
    let time = press(&mut phone, "clear", 14_500);
    for key in ["1", "2", "3", "4", "menu"] {
        press(&mut phone, key, 1000);
    }
    assert_ne!(phone.lcd().to_string(), time);
    // it remembers a channel, and asks the DSP for that one first
    phone.run(130_000 * MS).unwrap();
    assert_eq!(phone.reboots(), 0);
}

#[test]
fn a_saved_phone_goes_on() {
    let Some(mut phone) = phone(true) else { return };
    phone.insert_fake_sim(None);
    phone.run(15_000 * MS).unwrap();
    // each is held for 300 ms; two digits of a menu's number must follow each other soon
    let keys = |phone: &mut Dct3Machine, keys: &[(&str, u64)]| {
        for &(key, wait) in keys {
            assert!(phone.set_key(key, true));
            phone.run(300 * MS).unwrap();
            phone.set_key(key, false);
            phone.run(wait * MS).unwrap();
        }
        phone.lcd().to_string()
    };
    let slowly = |phone: &mut Dct3Machine, names: &[&str]| keys(phone, &names.iter().map(|&name| (name, 1700)).collect::<Vec<_>>());
    let new = phone.lcd().to_string();
    // Phone book, Add name: "A", 12
    let added = slowly(&mut phone, &["menu", "menu", "down", "menu", "2", "menu", "1", "2", "menu", "clear"]);
    assert_eq!(slowly(&mut phone, &["clear"; 3]), new);
    // Phone book, Search: a big "A"
    let search = ["menu"; 4];
    assert_eq!(slowly(&mut phone, &search), added);
    assert_eq!(slowly(&mut phone, &["clear"; 4]), new);
    // 12, the profiles. Silent, Activate
    let silent = keys(&mut phone, &[("menu", 700), ("1", 200), ("2", 1700), ("2", 1700), ("1", 5000)]);
    assert_ne!(silent, new);

    let (flash, sim, clock) = (phone.flash(), phone.sim().unwrap(), phone.clock());
    assert!(phone.changes() > 0);
    let mut again = Dct3Machine::new(Board::nhm5(), &flash);
    assert!(again.flash() == flash);
    again.insert_fake_sim(Some(&sim));
    again.set_clock(clock);
    again.advance_clock(3600);
    // the profile's name comes some time after the rest
    again.run(60_000 * MS).unwrap();
    assert_eq!((again.lcd().to_string(), again.clock()), (silent, clock + 3660));
    assert_eq!(slowly(&mut again, &search), added);
}

#[test]
fn keys_click_and_the_nokia_tune_plays() {
    clicks_and_tune(V5_79);
    clicks_and_tune(V6_39);
}

fn clicks_and_tune(firmware: &str) {
    let Some(mut phone) = phone_with(firmware, true) else { return };
    phone.insert_fake_sim(None);
    phone.set_outputs(true);
    phone.run(15_000 * MS).unwrap();
    let mut tones = |keys: &[&str], ms: u64| {
        phone.take_outputs();
        for key in keys {
            for (down, ms) in [(true, 200), (false, ms)] {
                assert!(phone.set_key(key, down));
                phone.run(ms * MS).unwrap();
            }
        }
        let heard = phone.take_outputs().into_iter().filter_map(|event| match event.output {
            Output::Tone { level: 1.., quarter_hz } => Some((event.at, quarter_hz.map(|q| q / 4))),
            Output::Wave { quarter_hz, .. } => Some((event.at, [quarter_hz / 4, 0, 0, 0])),
            _ => None,
        });
        // the firmware writes a new frequency in two steps
        let heard: Vec<_> = heard.collect();
        let kept = heard.iter().enumerate().filter(|&(i, tone)| heard.get(i + 1).is_none_or(|next| next.0 > tone.0 + 10));
        let mut tones: Vec<_> = kept.map(|(_, tone)| tone.1).collect();
        tones.dedup();
        tones
    };
    // as in every telephone
    assert_eq!(tones(&["5"], 500), [[1336, 770, 0, 0]]);
    assert_eq!(tones(&["clear"], 500), [[900, 0, 0, 0]]);
    // Tones, Ringing tone: down to the next one and up again
    tones(&["menu", "5", "menu", "down"], 1500);
    let mut tune = tones(&["up"], 5000);
    tune.retain(|tone| tone[0] != 900); // of the key
    // E D F# G#, C# B D E, B A C# E, A
    let notes = [1318, 1174, 739, 830, 1109, 987, 586, 658, 987, 879, 553, 658, 879];
    assert_eq!(tune, notes.map(|hz| [hz, 0, 0, 0]));
}

/// The original takes 658 ms for a step at level 1, says github.com/oddurs/3310.
#[test]
fn the_snake_of_a_new_phone_starts_slowly() {
    snake(V5_79);
    snake(V6_39);
}

fn snake(firmware: &str) {
    let Some(mut phone) = phone_with(firmware, true) else { return };
    phone.insert_fake_sim(None);
    phone.set_outputs(true);
    phone.run(15_000 * MS).unwrap();
    let play = |phone: &mut Dct3Machine, keys: &[(&str, u64)]| {
        for &(key, wait) in keys {
            phone.set_key(key, true);
            phone.run(200 * MS).unwrap();
            phone.set_key(key, false);
            phone.run(wait * MS).unwrap();
        }
    };
    play(&mut phone, &[("menu", 700), ("8", 1500), ("menu", 2000), ("down", 500), ("menu", 300)]);
    let mut steps = 0;
    for _ in 0..100 {
        let before = phone.picture_serial();
        phone.run(100 * MS).unwrap();
        steps += u32::from(phone.picture_serial() != before);
    }
    // 10 s, in which it hits no wall
    assert!((14..=17).contains(&steps), "{steps}");
    // around the corner into itself: it beeps and shakes
    phone.take_outputs();
    play(&mut phone, &[("2", 500), ("4", 500), ("8", 3000)]);
    let outputs = phone.take_outputs();
    let heard = |wanted: fn(&Output) -> bool| outputs.iter().any(|event| wanted(&event.output));
    assert!(heard(|o| matches!(o, Output::Wave { .. })) && heard(|o| matches!(o, Output::Vibra { level: 1.. })));
}
