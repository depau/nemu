//! Stock 3410 v5.06c. The image is optional and is never checked into the repository.
//! Fresh synthetic factory data reaches Insert SIM, or standby and menus with a SIM.

use nemu_core::Output;
use nemu_family_dct3::{Board, Dct3Machine};

const MS: u64 = 4815;

fn phone() -> Option<Dct3Machine> { phone_of("3410_5-06c.fls") }

fn phone_of(version: &str) -> Option<Dct3Machine> {
    let path = format!("{}/../../firmware/nhm2/files/{version}", env!("CARGO_MANIFEST_DIR"));
    let Ok(mut image) = std::fs::read(&path) else {
        eprintln!("skipped: no {path}");
        return None;
    };
    image.truncate(0x37_0000); // some files have the settings of a used phone behind it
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
/// Press a key and wait, as the menus take a moment to open.
fn tap(phone: &mut Dct3Machine, key: &str, ms: u64) {
    for (down, ms) in [(true, 200), (false, ms)] {
        assert!(phone.set_key(key, down));
        phone.run(ms * MS).unwrap();
    }
}

/// The phone registers on Nemu's network, stands by without restarting, and shows the signal.
#[test]
fn it_registers_on_nemu_and_stays() {
    let Some(mut first) = phone() else { return };
    first.insert_fake_sim(None);
    first.run(15_000 * MS).unwrap();
    let alone = first.lcd().to_string();
    drop(first);
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim(None);
    phone.start_network(nemu_family_dct3::Network::default());
    phone.run(25_000 * MS).unwrap();
    assert!(phone.is_registered());
    // Registration draws Nemu's operator logo and the signal bars.
    let standby = phone.lcd().to_string();
    assert_ne!(standby, alone);
    phone.run(60_000 * MS).unwrap();
    assert!(phone.lcd().to_string() == standby && phone.reboots() == 0);
}

/// The factory operator logo is the one the firmware accepts, saves and reloads over the air.
#[test]
fn the_operator_logo_is_saved_in_the_catalogue() {
    let Some(mut phone) = phone() else { return };
    let mut without_logo = phone.flash();
    without_logo[0x370000..0x3FC000].fill(0xFF);
    phone.insert_fake_sim(None);
    phone.start_network(nemu_family_dct3::Network::default());
    phone.run(15_000 * MS).unwrap();
    let standby = phone.lcd().to_string();
    assert!(standby.contains("██▀█ ██  ▄█▀▀█▄  ██▀██▄▀██▄  ██  ██"), "Nemu: {standby}");
    drop(phone);
    let mut phone = Dct3Machine::new(Board::nhm2(), &without_logo);
    phone.insert_fake_sim(None);
    phone.start_network(nemu_family_dct3::Network::default());
    phone.run(15_000 * MS).unwrap();
    assert_ne!(phone.lcd().to_string(), standby);
    phone.with_cell(|cell| cell.deliver(nemu_family_dct3::logo_message().deliver("6368", (1_800_000_000, 4))));
    phone.run(9000 * MS).unwrap();
    assert_eq!(phone.with_cell(|cell| cell.take_delivered()), Some(Some(Ok(()))));
    for key in ["soft_left", "down", "soft_left"] {
        tap(&mut phone, key, 1500);
    }
    phone.run(5000 * MS).unwrap();
    assert_eq!(phone.lcd().to_string(), standby);
    let saved = phone.flash();
    drop(phone);
    let mut again = Dct3Machine::new(Board::nhm2(), &saved);
    again.insert_fake_sim(None);
    again.start_network(nemu_family_dct3::Network::default());
    again.run(15_000 * MS).unwrap();
    assert_eq!(again.lcd().to_string(), standby);
    assert_eq!(again.reboots(), 0);
}

/// A new phone has made no calls and has no reminder: it shows what it does after "Clear timers", and "Delete all"
/// leaves the same list of reminders. An alarm that was never set is at 00:00.
#[test]
fn a_new_phone_has_no_call_times_reminders_or_alarm() {
    for version in ["3410_5-06c.fls", "3410_5-46.fls"] {
        let Some(mut phone) = phone_of(version) else { return };
        phone.insert_fake_sim(None);
        phone.set_first_clock(1_798_461_240);
        phone.run(15_000 * MS).unwrap();
        let home = phone.snapshot();
        let mut show = |before: &[&str], page: &[&str]| {
            phone.restore(&home).unwrap();
            before.iter().for_each(|key| tap(&mut phone, key, 1200));
            if !before.is_empty() {
                phone.run(3000 * MS).unwrap();
                tap(&mut phone, "end", 1500);
            }
            page.iter().for_each(|key| tap(&mut phone, key, 1200));
            phone.run(3000 * MS).unwrap();
            phone.lcd().to_string()
        };
        let duration = ["soft_left", "down", "soft_left", "down", "down", "down", "down", "soft_left"];
        let clear = [&duration[..], &["down", "down", "down", "down", "soft_left", "1", "2", "3", "4", "5", "soft_left"]].concat();
        assert_eq!(show(&[], &duration), show(&clear, &duration), "{version}: call times");
        let reminders = ["soft_left", "down", "down", "down", "down", "soft_left"];
        let delete = [&reminders[..], &["down", "down", "soft_left", "down", "soft_left", "soft_left"]].concat();
        let view = [&reminders[..], &["down", "soft_left"]].concat();
        assert_eq!(show(&[], &view), show(&delete, &view), "{version}: reminders");
        let alarm = ["soft_left", "up", "up", "soft_left", "soft_left"]; // Extras
        assert_eq!(show(&[], &alarm), show(&[], &[&alarm[..], &["0", "0", "0", "0"]].concat()).as_str(), "{version}: alarm");
        assert_eq!(phone.reboots(), 0);
    }
}

/// A text goes through the firmware editor, the radio, and the cell's acknowledgement.
#[test]
fn a_text_goes_out() {
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim(None);
    phone.start_network(nemu_family_dct3::Network::default());
    phone.take_texts();
    phone.run(15_000 * MS).unwrap();
    // Messages / Write messages, "A", Options / Send, to 12 / OK.
    for key in ["soft_left", "soft_left", "soft_left", "2", "soft_left", "soft_left", "1", "2", "soft_left"] {
        tap(&mut phone, key, 1500);
    }
    let sent = phone.with_cell(|cell| cell.take_sent()).flatten().expect("SMS-SUBMIT reaches the cell");
    assert_eq!(sent.to, "12");
    assert_eq!(sent.text, nemu_family_dct3::text::Text {
        protocol: 0, coding: 0, header: false, length: 1, data: vec![65],
    });
    phone.with_cell(|cell| cell.answer_sent(true));
    phone.run(500 * MS).unwrap();
    let picture = phone.lcd().to_string();
    assert!(picture.contains("██  ▀  ██ ██▄▄██ ▀█▄   ▀█▄    ▄▄▄██ ██  ██ ██▄▄██")
        && picture.contains(" ▄▄▄▄  ▄▄▄▄  ▄▄▄▄▄  ▄██▄"), "Message sent: {picture}");
    assert_eq!(phone.reboots(), 0);
}

/// A text comes in and is acknowledged by the firmware.
#[test]
fn a_text_comes_in() {
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim(None);
    phone.start_network(nemu_family_dct3::Network::default());
    phone.take_texts();
    phone.run(15_000 * MS).unwrap();
    let letters = nemu_family_dct3::text::letters("After the 3410").unwrap();
    phone.with_cell(|cell| {
        cell.deliver(nemu_family_dct3::text::Text {
            protocol: 0,
            coding: 0,
            header: false,
            length: letters.len() as u8,
            data: nemu_family_dct3::text::pack(&letters),
        }.deliver("6368", (1_800_000_000, 0)));
    });
    phone.run(15_000 * MS).unwrap();
    assert_eq!(phone.with_cell(|cell| cell.take_delivered()), Some(Some(Ok(()))), "the message arrives");
    assert_eq!(phone.reboots(), 0);
}

/// First-start date initialization must match the phone's own UI and survive time spent off.
#[test]
fn the_clock_matches_manual_setting_and_keeps_the_date() {
    const TIME: u64 = 1_798_461_240; // 2026-12-28 12:34
    let pages = |phone: &mut Dct3Machine| {
        for key in ["soft_left", "4", "down", "soft_left"] {
            tap(phone, key, 1200);
        }
        let clock = phone.lcd().to_string();
        tap(phone, "down", 1200);
        [clock, phone.lcd().to_string()]
    };
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim(None);
    phone.set_first_clock(TIME);
    phone.run(15_000 * MS).unwrap();
    let first = pages(&mut phone);
    let flash = phone.flash();
    let clock = phone.clock();
    drop(phone);
    let mut again = Dct3Machine::new(Board::nhm2(), &flash);
    again.insert_fake_sim(None);
    again.set_clock(clock);
    again.advance_clock(13 * 3600);
    again.run(15_000 * MS).unwrap();
    let later = pages(&mut again);
    assert!(later[0] != first[0] && later[1] != first[1], "the next day's clock and date advance");
    drop(again);
    let Some(mut expected) = self::phone() else { return };
    expected.insert_fake_sim(None);
    expected.set_first_clock(TIME + 13 * 3600);
    expected.run(15_000 * MS).unwrap();
    assert_eq!(pages(&mut expected), later);
    drop(expected);
    let Some(mut by_hand) = self::phone() else { return };
    by_hand.insert_fake_sim(None);
    by_hand.run(15_000 * MS).unwrap();
    for key in [
        "soft_left", "4", "down", "soft_left", "soft_left", "down", "soft_left",
        "1", "2", "3", "4", "soft_left", "2", "8", "1", "2", "2", "0", "2", "6", "soft_left",
        "soft_right", "soft_right", "soft_right",
    ] {
        // Let "Date is set" expire before Back navigates the menus.
        tap(&mut by_hand, key, 1500);
    }
    assert_eq!(pages(&mut by_hand), first);
    assert_eq!(by_hand.reboots(), 0);
}

/// A call nobody answers is missed: the note names it, and leaves nothing on the home screen.
/// A text nobody reads shows its note once, and then the envelope stays beside the operator name.
#[test]
fn the_home_screen_shows_a_missed_call_and_an_unread_text() {
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim(None);
    phone.set_first_clock(1_798_461_240); // 12:34
    phone.start_network(nemu_family_dct3::Network::default());
    phone.run(20_000 * MS).unwrap();
    // The caller gives up before anyone answers.
    phone.with_cell(|cell| { cell.call("12345"); }).unwrap();
    phone.run(20_000 * MS).unwrap();
    assert!(phone.with_cell(|cell| cell.take_call()).flatten().is_some(), "the phone must not answer");
    phone.with_cell(|cell| cell.hang_up(nemu_gsm::cause::AWAY)).unwrap();
    phone.run(20_000 * MS).unwrap();
    let note = phone.lcd().to_string();
    // "1 missed call", with List and Exit.
    assert!(note.contains("████    ▄███     ▄▄▄▄▄▄▄  ▄▄  ▄▄▄▄  ▄▄▄▄  ▄▄▄▄   ▄▄▄██     ▄▄▄   ▄▄▄▄  ██ ██"), "{note}");
    assert!(note.contains("▀▀▀▀      ██     ██ ██ ██ ██ ▄▄▄█▀ ▄▄▄█▀ ▀█▄▄█▀ ▀█▄▄██    ▀█▄█▀ ▀█▄▄██ ██ ██"), "{note}");
    tap(&mut phone, "soft_right", 5000); // Exit
    let home2 = phone.lcd().to_string();
    // The home screen has no trace of the missed call.
    assert!(home2.contains("███▄███ ▄█▀█▄ ██▀█▄ ██ ██"), "{home2}");
    assert!(home2.lines().next().unwrap().starts_with("    "), "no envelope: {home2}");
    // A text arrives: its note, then the envelope on the home screen.
    let letters = nemu_family_dct3::text::letters("Hello there").unwrap();
    let text = nemu_family_dct3::text::Text {
        protocol: 0,
        coding: 0,
        header: false,
        length: letters.len() as u8,
        data: nemu_family_dct3::text::pack(&letters),
    };
    phone.with_cell(|cell| cell.deliver(text.deliver("12345", (1_800_000_000, 0)))).unwrap();
    phone.run(20_000 * MS).unwrap();
    let message = phone.lcd().to_string();
    // "1 message received", with Read and Exit.
    assert!(message.contains("████    ▄███     ▄▄▄▄▄▄▄   ▄▄▄▄   ▄▄▄▄  ▄▄▄▄  ▄▄▄▄   ▄▄▄▄▄  ▄▄▄▄"), "{message}");
    assert!(message.contains("███    ▄▄ ▄▄  ▄▄▄▄   ▄▄▄   ▄▄▄▄  ▄▄ ▄▄  ▄▄  ▄▄▄▄   ▄▄▄██"), "{message}");
    tap(&mut phone, "soft_right", 5000); // Exit
    let home3 = phone.lcd().to_string();
    // The envelope stays beside the operator name.
    assert!(home3.lines().next().unwrap().starts_with(" ███▀▀▀▀▀▀███"), "the envelope: {home3}");
    assert!(home3.contains("███▄███ ▄█▀█▄ ██▀█▄ ██ ██"), "{home3}");
    assert_eq!((phone.reboots(), phone.powered_off()), (0, false));
}

/// The red key leaves the menus, and the key on top opens the profiles with "Switch off!".
#[test]
fn the_red_key_goes_home_and_the_power_key_offers_to_switch_off() {
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim(None);
    phone.run(15_000 * MS).unwrap();
    let home = phone.lcd().to_string();
    for key in ["soft_left", "9", "end"] { tap(&mut phone, key, 1500); }
    assert_eq!(phone.lcd().to_string(), home);
    tap(&mut phone, "power", 1500);
    let profiles = phone.lcd().to_string();
    assert_ne!(profiles, home);
    tap(&mut phone, "soft_left", 8000); // Switch off!
    assert!(phone.powered_off(), "{profiles}");
}

/// The silent profile keeps a call still: the ringing melody that played in General does not,
/// and the phone notes the switch.
#[test]
fn the_silent_profile_mutes_the_ring() {
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim(None);
    phone.set_first_clock(1_798_461_240); // 12:34
    phone.start_network(nemu_family_dct3::Network::default());
    phone.set_outputs(true);
    phone.run(20_000 * MS).unwrap();
    // In General, a call rings its melody.
    phone.with_cell(|cell| { cell.call("12345"); }).unwrap();
    phone.run(8000 * MS).unwrap();
    let ringing = phone.take_outputs();
    assert!(ringing.iter().any(|e| matches!(e.output, nemu_core::Output::Wave { .. })), "{ringing:?}");
    phone.with_cell(|cell| cell.hang_up(nemu_gsm::cause::AWAY)).unwrap();
    phone.run(8000 * MS).unwrap();
    tap(&mut phone, "soft_right", 3000); // Exit the missed-call note
    phone.take_outputs();
    // Menu, 3: the profile list. Down to Silent, Select, Activate.
    for (key, after) in [("soft_left", 1500), ("3", 1500), ("down", 1000), ("soft_left", 1500), ("soft_left", 2500)] {
        tap(&mut phone, key, after);
    }
    let note = phone.lcd().to_string();
    assert!(note.contains("██   ██ ▄█▀▀█▄ ▀██▀ ██ ██  ██  ▀▀▀█▄ ▀██▀ ▄█▀▀█▄ ▄█▀▀██"), "activated: {note}");
    assert!(note.contains("██  ██ ██▀▀▀ ██  ██  ██  ██ ██ ██  ██  ██"), "{note}");
    phone.take_outputs();
    // The same call now rings no melody.
    phone.with_cell(|cell| { cell.call("12345"); }).unwrap();
    phone.run(8000 * MS).unwrap();
    let silent = phone.take_outputs();
    assert!(silent.iter().all(|e| !matches!(e.output, nemu_core::Output::Wave { .. })), "{silent:?}");
    assert_eq!((phone.reboots(), phone.powered_off()), (0, false));
}

/// The serial port: a GET HW/SW frame makes the phone acknowledge and tell its firmware version,
/// exactly as the 3310 does.
#[test]
fn the_serial_port_answers_an_identify_request() {
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim(None);
    phone.set_first_clock(1_798_461_240); // 12:34
    phone.start_network(nemu_family_dct3::Network::default());
    phone.run(20_000 * MS).unwrap();
    phone.plug_serial();
    // Gammu's `identify` request, byte for byte as it goes on the wire.
    phone.serial_in(
        &[0x1E, 0x00, 0x0C, 0xD1, 0x00, 0x07, 0x00, 0x01, 0x00, 0x03, 0x00, 0x01, 0x40, 0x00, 0x52, 0xD5],
        phone.guest_time(),
    );
    phone.run(3000 * MS).unwrap();
    let out = phone.serial_out(phone.guest_time());
    let ack = [0x1E, 0x0C, 0x00, 0x7F, 0x00, 0x02, 0xD1, 0x00, 0xCF, 0x71];
    assert!(out.starts_with(&ack), "{out:02X?}");
    let reply = &out[ack.len()..];
    // Its answer: the version, the date, the model and the copyright.
    let lines: Vec<&[u8]> = reply.split(|&b| b == 0x0A).collect();
    assert_eq!(reply[0..10], [0x1E, 0x0C, 0x00, 0xD2, 0x00, 0x26, 0x01, 0x00, 0x00, 0x03], "{reply:02X?}");
    assert_eq!(lines[0].split_at(10).1, b"V 05.06", "{reply:02X?}");
    assert_eq!(lines[1], b"29-11-02", "{reply:02X?}");
    assert_eq!(lines[2], b"NHM-2", "{reply:02X?}");
    assert!(lines[3].starts_with(b"(c) NMP."), "{reply:02X?}");
    assert_eq!(phone.reboots(), 0);
}

/// Extras holds the composer: the editor paints the three notes widget, and its keys add notes;
/// Options lists Play, which sounds.
#[test]
fn the_composer_edits_and_plays_a_tune() {
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim(None);
    phone.set_first_clock(1_798_461_240); // 12:34
    phone.set_outputs(true);
    phone.run(15_000 * MS).unwrap();
    for key in ["soft_left", "9", "down", "down", "down", "down", "soft_left"] {
        tap(&mut phone, key, 1500);
    }
    // The editor, at Extras item 5, not the ringtone picker under Tones settings.
    assert!(phone.lcd().composer(), "{}", phone.lcd());
    for key in ["1", "2", "3"] {
        tap(&mut phone, key, 1500);
    }
    assert!(phone.lcd().composer(), "{}", phone.lcd());
    // Options lists Play first; it sounds and returns to the editor.
    phone.take_outputs();
    tap(&mut phone, "soft_left", 1500);
    assert!(!phone.lcd().composer(), "{}", phone.lcd());
    tap(&mut phone, "soft_left", 1500);
    phone.run(5000 * MS).unwrap();
    assert!(phone.take_outputs().iter().any(|event| matches!(&event.output,
        Output::Wave { .. })), "the tune plays");
    assert!(phone.lcd().composer(), "{}", phone.lcd());
    assert_eq!(phone.reboots(), 0);
}

/// An alarm programmed through Extras still rings if it fell due while the phone was off.
#[test]
fn an_alarm_rings_after_a_cold_restart_and_can_be_stopped() {
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim(None);
    phone.set_first_clock(1_798_461_240); // 12:34
    phone.run(15_000 * MS).unwrap();
    for key in ["soft_left", "9", "soft_left", "1", "2", "3", "5", "soft_left", "soft_left", "soft_right", "soft_right"] {
        tap(&mut phone, key, 1500);
    }
    let flash = phone.flash();
    let clock = phone.clock();
    drop(phone);
    let mut again = Dct3Machine::new(Board::nhm2(), &flash);
    again.insert_fake_sim(None);
    again.set_clock(clock);
    again.advance_clock(60);
    again.set_outputs(true);
    again.run(15_000 * MS).unwrap();
    let picture = again.lcd().to_string();
    assert!(picture.contains("██▄▄██ ██ ██  ██ ██    ██ ██ ██ ▀▀"), "Alarm!: {picture}");
    assert!(again.take_outputs().iter().any(|event| matches!(&event.output,
        Output::Wave { wave, .. } if wave.iter().any(|sample| sample.unsigned_abs() > 100))));
    tap(&mut again, "soft_left", 1500); // Stop, not Snooze.
    assert!(again.lcd().to_string().contains("███▄███ ▄█▀█▄ ██▀█▄ ██ ██"));
    again.take_outputs();
    again.advance_clock(24 * 3600);
    again.run(1500 * MS).unwrap();
    assert!(!again.take_outputs().iter().any(|event| matches!(event.output,
        Output::Wave { .. } | Output::Vibra { level: 1.. })), "Alarm once must not repeat tomorrow");
    assert_eq!(again.reboots(), 0);
}

/// Charging remains available after restoring a snapshot, and stops when the cable is removed.
#[test]
fn it_charges_after_a_snapshot_restore() {
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim(None);
    phone.set_battery(50);
    phone.run(15_000 * MS).unwrap();
    let standby = phone.lcd().to_string();
    let saved = phone.snapshot();
    press(&mut phone, "soft_left");
    drop(phone.restore(&saved).unwrap());
    let pictures = |phone: &mut Dct3Machine| {
        (0..25).map(|_| {
            phone.run(200 * MS).unwrap();
            phone.lcd().to_string()
        }).collect::<std::collections::HashSet<_>>().len()
    };
    assert_eq!(pictures(&mut phone), 1);
    phone.set_charger(true);
    phone.run(1500 * MS).unwrap();
    assert_ne!(phone.lcd().to_string(), standby);
    // Past the 31-second current calculation: erased consumption data fills all bars at once.
    phone.run(35_000 * MS).unwrap();
    assert!(pictures(&mut phone) >= 4, "battery bars still run, not Not charging or fully charged");
    phone.set_charger(false);
    phone.run(10_000 * MS).unwrap();
    assert_eq!((pictures(&mut phone), phone.lcd().to_string()), (1, standby));
    assert_eq!(phone.reboots(), 0);
}

/// General must start with the firmware's factory profile, not erased sound fields.
#[test]
fn keys_click_and_calls_ring_the_buzzer_and_vibrate() {
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim(None);
    phone.start_network(nemu_family_dct3::Network::default());
    phone.set_outputs(true);
    phone.run(15_000 * MS).unwrap();
    phone.take_outputs();
    tap(&mut phone, "5", 500);
    assert!(phone.take_outputs().iter().any(|event| matches!(event.output,
        Output::Tone { level: 1.., quarter_hz } if quarter_hz.contains(&3080) && quarter_hz.contains(&5344))),
        "5 sounds the standard 770/1336 Hz DTMF pair");
    tap(&mut phone, "soft_right", 500);
    assert!(phone.take_outputs().iter().any(|event| matches!(event.output,
        Output::Tone { level: 1.., quarter_hz: [3600, 0, 0, 0] })), "Clear clicks at 900 Hz");
    phone.with_cell(|cell| { cell.take_calls(); cell.call("6368"); });
    phone.run(5000 * MS).unwrap();
    let outputs = phone.take_outputs();
    let pitches: std::collections::BTreeSet<_> = outputs.iter().filter_map(|event| match &event.output {
        Output::Wave { quarter_hz, wave } if wave.iter().any(|sample| sample.unsigned_abs() > 100) => Some(*quarter_hz),
        _ => None,
    }).collect();
    assert!(pitches.len() >= 4, "a ringing melody, not the erased-profile 425 Hz fallback");
    assert!(outputs.iter().any(|event| matches!(event.output, Output::Vibra { level: 1.. })));
    tap(&mut phone, "call", 1000);
    let events = phone.with_cell(|cell| std::iter::from_fn(|| cell.take_call()).collect::<Vec<_>>()).unwrap();
    assert!(events.contains(&nemu_gsm::CallEvent::Answers), "the ringing phone answers: {events:?}");
    phone.take_outputs();
    phone.run(500 * MS).unwrap();
    assert!(!phone.take_outputs().iter().any(|event| matches!(event.output,
        Output::Wave { .. } | Output::Vibra { level: 1.. })), "ringing ends when the call connects");
    assert_eq!(phone.reboots(), 0);
}

/// A ringing tone over port 0x1581 arrives, is announced, and plays on the buzzer.
#[test]
fn a_tune_arrives_is_announced_and_plays() {
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim(None);
    phone.start_network(nemu_family_dct3::Network::default());
    phone.set_outputs(true);
    phone.run(15_000 * MS).unwrap();
    let tune = |p: &mut Dct3Machine, name: &str| {
        let message = nemu_gsm::text::Text::to_port(nemu_gsm::smart::TUNE,
            &nemu_gsm::smart::tune_from_text(name).unwrap(), 0)
            .unwrap().remove(0).deliver("6368", (1_800_000_000, 4));
        p.with_cell(|cell| cell.deliver(message));
        p.run(5000 * MS).unwrap();
    };
    tune(&mut phone, "A:d=4,o=5,b=112:4c,4c,4g,4g,4a,4a,4g");
    assert_eq!(phone.with_cell(|cell| cell.take_delivered()), Some(Some(Ok(()))), "the tune arrives");
    let shown = phone.lcd().to_string();
    assert!(shown.contains("▄▄▄▄   ▄▄▄▄▄  ▄▄               ▄▄                   ▄▄")
        && shown.contains("████   ██  ██ ▄▄ ▄▄▄▄▄   ▄▄▄▄▄ ▄▄ ▄▄▄▄▄   ▄▄▄▄▄    ▄██▄  ▄▄▄▄  ▄▄▄▄▄   ▄▄▄▄"),
        "Ringing tone received: {shown}");
    phone.take_outputs();
    // Options / Playback: the note's tune sounds on the buzzer.
    tap(&mut phone, "soft_left", 1500);
    tap(&mut phone, "soft_left", 1500);
    assert!(phone.take_outputs().iter().any(|event| matches!(event.output, Output::Wave { .. })),
        "playback reaches the buzzer");
    let playing = phone.lcd().to_string();
    assert!(playing.contains("▄█▀████▄") && playing.contains("██▀▀█▄ ██               ▀▀                   ██"),
        "Playing tone / A: {playing}");
    assert_eq!(phone.reboots(), 0);
}


/// Names from the fake SIM reach the phone's Names list, and one saved there reaches the card.
#[test]
fn names_go_between_the_sim_and_the_phone_book() {
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim(None);
    phone.update_names(&[(String::from("Alice"), String::from("123")), (String::from("Bob"), String::from("+44123"))]);
    phone.start_network(nemu_family_dct3::Network::default());
    phone.run(15_000 * MS).unwrap();
    // Names / Search / List: Alice from the card is in the list, and Bob after her.
    for key in ["soft_right", "soft_left", "soft_left"] {
        tap(&mut phone, key, 1500);
    }
    let names = phone.lcd().to_string();
    assert!(names.contains(" ██   ██ ██ ██ ▄█▀▀█▄ ▄█▀▀█▄") && names.contains("██▀▀▀██"),
        "the Names list opens on Alice: {names}");
    tap(&mut phone, "down", 1500);
    let bob = phone.lcd().to_string();
    assert!(bob.contains(" ██▄▄▄█▀ ▄█▀▀█▄ ██▀▀█▄") && bob.contains("▄▄▄▄▄▄         ▄▄"),
        "Bob follows Alice: {bob}");
    // Back to the Phone book and Add name: the letter J with the number 32,
    // which the phone saves on the card.
    for key in ["soft_right", "soft_right", "down", "soft_left", "5", "soft_left", "3", "2", "soft_left"] {
        tap(&mut phone, key, 1500);
    }
    phone.run(2000 * MS).unwrap();
    let saved = phone.sim().expect("the card is in");
    assert!(search_adn(&saved), "the phone wrote J with 32 onto the card");
    assert_eq!(phone.reboots(), 0);
}

/// Look for the record the phone wrote: a name of one letter J, with the number 32.
fn search_adn(saved: &[u8]) -> bool {
    let mut rest = saved;
    while let Some((&[d0, d1, i0, i1, l0, l1], _tail)) = rest.split_first_chunk() {
        let (directory, id, length) =
            (u16::from_be_bytes([d0, d1]), u16::from_be_bytes([i0, i1]), u16::from_be_bytes([l0, l1]));
        let Some((data, left)) = rest.split_at_checked(6 + usize::from(length)) else { break };
        rest = left;
        if (directory, id) != (0x7F10, 0x6F3A) {
            continue;
        }
        let record = &data[6 + 2 * 32..6 + 3 * 32];
        return record[0] == b'J' && record[18..22] == [0x02, 0x81, 0x23, 0xFF];
    }
    false
}

/// A picture message over port 0x158A is announced, shown with its dots and text, and saved.
#[test]
fn a_picture_message_arrives_is_shown_and_saved() {
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim(None);
    phone.start_network(nemu_family_dct3::Network::default());
    phone.run(15_000 * MS).unwrap();
    let picture = nemu_gsm::smart::Picture {
        width: 72, height: 28, dots: vec![0xAA; 9 * 28], text: String::from("Hi 3410") }.encode().unwrap();
    for part in nemu_gsm::text::Text::to_port(nemu_gsm::smart::PICTURE, &picture, 0).unwrap() {
        phone.with_cell(|cell| cell.deliver(part.deliver("6368", (1_800_000_000, 4))));
        phone.run(500 * MS).unwrap();
    }
    phone.run(5000 * MS).unwrap();
    assert_eq!(phone.with_cell(|cell| cell.take_delivered()), Some(Some(Ok(()))), "the picture parts arrive");
    phone.run(5000 * MS).unwrap(); // the parts come together into the note a little later
    assert!(phone.lcd().to_string().contains("▄▄▄▄   ▄▄▄▄▄  ▄▄        ▄▄"), "Picture message received");
    // View: the stripes of the dots fill the screen.
    tap(&mut phone, "soft_left", 1500);
    let shown = phone.lcd().to_string();
    assert!(shown.contains("            █ █ █ █ █ █ █ █ █ █ █ █ █")
        && shown.contains("▄▄  ▄▄ ▄▄     ▄▄▄▄      ▄▄    ▄▄   ▄▄▄▄"),
        "the dots are drawn: {shown}");
    // Save: the phone takes the picture and stands by.
    tap(&mut phone, "soft_left", 1500);
    let after_save = phone.lcd().to_string();
    assert!(after_save.contains("████                          ▄▄   ▄▄"),
        "back at standby after the save: {after_save}");
    // Messages / Picture messages: the saved picture is there to be viewed.
    for key in ["soft_right", "down", "down", "down", "down", "soft_left", "soft_left"] {
        tap(&mut phone, key, 1500);
    }
    let saved_view = phone.lcd().to_string();
    assert!(saved_view.contains("▄▄▄▄▄▄▄   ▄▄▄▄  ▄▄▄▄▄▄▄   ▄▄▄▄  ▄▄ ▄▄ ▄▄  ▄▄"),
        "the saved picture is in the Pictures list: {saved_view}");
    assert_eq!(phone.reboots(), 0);
}

/// With the operator's settings saved, a phone goes online as it is asked for its home page. So does one
/// from before its modem had settings, once it is mended.
#[test]
fn a_new_phone_and_a_mended_one_go_online_with_the_operators_settings() {
    for old in [false, true] {
        let Some(mut phone) = phone() else { return };
        if old {
            let mut flash = phone.flash();
            const TABLE: [u8; 11] = [0, 0, b'+', b'\r', b'\n', 8, 0, 60, 2, 0, 100];
            let at = 0x37_0000 + flash[0x37_0000..].windows(11).position(|w| w == TABLE).unwrap();
            // one byte before the two sets; the sum of the EEPROM is ahead of it
            let values = &mut flash[at - 1..][..0x63];
            let less = values.iter().fold(0u8, |sum, v| sum.wrapping_add(0xFF - v));
            values.fill(0xFF);
            flash[at - 0x1035 - 5] = flash[at - 0x1035 - 5].wrapping_add(less);
            let mut used = Dct3Machine::new(Board::nhm2(), &flash);
            used.insert_fake_sim(None);
            used.set_first_clock(1_798_461_240);
            used.run(15_000 * MS).unwrap();
            let mut flash = used.flash();
            assert!(nemu_family_dct3::mend_modem(&Board::nhm2(), &mut flash));
            assert!(!nemu_family_dct3::mend_modem(&Board::nhm2(), &mut flash), "once");
            phone = Dct3Machine::new(Board::nhm2(), &flash);
            phone.set_clock(used.clock());
        }
        phone.insert_fake_sim(None);
        if !old {
            phone.set_first_clock(1_798_461_240);
        }
        phone.start_network(nemu_family_dct3::Network::default());
        phone.with_cell(|cell| cell.send_browser_settings("http://nemu/"));
        phone.run(20_000 * MS).unwrap();
        assert_eq!(phone.with_cell(|cell| cell.is_sending()), Some(false));
        let shown = phone.lcd().to_string();
        assert!(shown.contains("███     ▄▄▄▄  ▄▄▄▄  ▄██▄ ▄██▄ ▄▄ ▄▄▄▄▄   ▄▄▄▄▄  ▄▄▄▄"), "Service settings received: {shown}");
        // Options / Save, then Menu / Services / Home
        tap(&mut phone, "soft_left", 900);
        tap(&mut phone, "down", 700);
        tap(&mut phone, "soft_left", 6000);
        for (key, ms) in [("soft_left", 900), ("up", 900), ("soft_left", 1200), ("soft_left", 20_000)] {
            tap(&mut phone, key, ms);
        }
        assert!(phone.is_connected(), "old: {old}, {}", phone.lcd());
        let packet = phone.take_packet().expect("it asks for the page");
        assert_eq!((packet[9], &packet[16..20]), (17, &[10, 0, 0, 1][..]), "UDP to the gateway");
        assert_eq!(phone.reboots(), 0);
    }
}

/// The set of Services that is selected is empty: it says "Check service settings", and saves the operator's settings as
/// another. After a start they are in use, also if the message comes only then.
#[test]
fn a_phone_with_an_empty_set_selected_goes_online() {
    fn keys(phone: &mut Dct3Machine, keys: &[(&str, u64)]) {
        for &(key, ms) in keys {
            tap(phone, key, ms);
        }
    }
    // Options / Save
    const SAVE: [(&str, u64); 3] = [("soft_left", 900), ("down", 700), ("soft_left", 6000)];
    // Menu / Services / Home
    const HOME: [(&str, u64); 4] = [("soft_left", 900), ("up", 900), ("soft_left", 1200), ("soft_left", 10_000)];
    for version in ["3410_5-06c.fls", "3410_5-46.fls"] {
        for saved_before in [true, false] {
            let case = format!("{version}, saved before: {saved_before}");
            let Some(mut phone) = phone_of(version) else { continue };
            phone.insert_fake_sim(None);
            phone.set_first_clock(1_798_461_240);
            phone.start_network(nemu_family_dct3::Network::default());
            phone.run(16_000 * MS).unwrap();
            // Menu / Services / Settings / Connection settings / Set 2 / Options / Activate
            keys(&mut phone, &[("soft_left", 900), ("up", 900), ("soft_left", 1200), ("down", 900), ("down", 900), ("down", 900),
                ("soft_left", 1200), ("soft_left", 1500), ("down", 900), ("soft_left", 1200), ("soft_left", 1800), ("end", 1200)]);
            if saved_before {
                phone.with_cell(|cell| cell.send_browser_settings("http://nemu/"));
                phone.run(15_000 * MS).unwrap();
                keys(&mut phone, &SAVE);
            }
            keys(&mut phone, &HOME);
            assert!(!phone.is_connected(), "{case}: not without help");
            let (mut flash, clock) = (phone.flash(), phone.clock());
            assert_eq!(nemu_family_dct3::select_services(&Board::nhm2(), &mut flash, false), saved_before, "{case}");
            let once = flash.clone();
            nemu_family_dct3::select_services(&Board::nhm2(), &mut flash, false);
            assert!(flash == once, "{case}: every start adds something");

            let mut phone = Dct3Machine::new(Board::nhm2(), &flash);
            phone.set_clock(clock);
            phone.insert_fake_sim(None);
            phone.start_network(nemu_family_dct3::Network::default());
            phone.run(16_000 * MS).unwrap();
            if !saved_before {
                phone.with_cell(|cell| cell.send_browser_settings("http://nemu/"));
                phone.run(15_000 * MS).unwrap();
                keys(&mut phone, &SAVE);
            }
            keys(&mut phone, &HOME);
            assert!(phone.is_connected(), "{case}: {}", phone.lcd());
            assert_eq!(phone.reboots(), 0);
        }
    }
}

/// A call goes out, and one comes in.
#[test]
fn calls_go_out_and_in() {
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim(None);
    phone.start_network(nemu_family_dct3::Network::default());
    phone.with_cell(|cell| cell.take_calls());
    phone.run(15_000 * MS).unwrap();
    let standby = phone.lcd().to_string();
    for key in ["1", "2", "call"] {
        tap(&mut phone, key, 2000);
    }
    let events = phone.with_cell(|cell| std::iter::from_fn(|| cell.take_call()).collect::<Vec<_>>()).unwrap();
    assert!(events.contains(&nemu_gsm::CallEvent::Dials("12".into())), "the phone dials out: {events:?}");
    assert_ne!(phone.lcd().to_string(), standby, "the call screen");
    phone.with_cell(|cell| cell.hang_up(nemu_gsm::cause::NORMAL));
    phone.run(5000 * MS).unwrap();
    assert_eq!(phone.lcd().to_string(), standby, "back to standby after the call");
    phone.with_cell(|cell| cell.call("6368"));
    phone.run(10_000 * MS).unwrap();
    let events = phone.with_cell(|cell| std::iter::from_fn(|| cell.take_call()).collect::<Vec<_>>()).unwrap();
    assert!(events.contains(&nemu_gsm::CallEvent::Rings), "the phone rings: {events:?}");
    assert_ne!(phone.lcd().to_string(), standby, "the ringing screen");
    assert_eq!(phone.reboots(), 0);
}

/// Out of reach at any moment, also while it searches or in a call, it goes on and finds its network again.
#[test]
fn it_loses_its_network_and_finds_it_again() {
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim(None);
    phone.start_network(nemu_family_dct3::Network::default());
    phone.take_texts();
    phone.with_cell(|cell| cell.take_calls());
    phone.run(15_000 * MS).unwrap();
    let standby = phone.lcd().to_string();
    let events = |phone: &mut Dct3Machine| phone.with_cell(|cell| std::iter::from_fn(|| cell.take_call()).collect::<Vec<_>>()).unwrap();
    for (call, gone) in [(false, 90_000), (true, 70_000), (false, 50), (false, 700), (false, 1300), (false, 20_000)] {
        if call {
            for key in ["1", "2", "call"] {
                tap(&mut phone, key, 2000);
            }
            assert!(events(&mut phone).contains(&nemu_gsm::CallEvent::Dials("12".into())));
        }
        phone.leave_network();
        phone.run(gone * MS).unwrap();
        assert!(phone.with_cell(|_| ()).is_none() && !phone.is_registered());
        if gone > 60_000 {
            assert_ne!(phone.lcd().to_string(), standby, "no name of a network, and no call");
        }
        phone.start_network(nemu_family_dct3::Network::default());
        phone.run(60_000 * MS).unwrap();
        assert_eq!(phone.reboots(), 0, "after {gone} ms");
        // It hears when somebody calls.
        events(&mut phone);
        phone.with_cell(|cell| cell.call("6368"));
        phone.run(15_000 * MS).unwrap();
        assert!(events(&mut phone).contains(&nemu_gsm::CallEvent::Rings), "after {gone} ms: {}", phone.lcd());
        if gone > 1000 {
            phone.with_cell(|cell| cell.hang_up(nemu_gsm::cause::NORMAL));
            phone.run(5000 * MS).unwrap();
        } // and otherwise it rings when it leaves
    }
}

/// The same in a call of data: the connection ends, and the phone opens its home page again when it is back.
#[test]
fn it_loses_its_network_in_a_call_of_data() {
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim(None);
    phone.set_first_clock(1_798_461_240);
    phone.start_network(nemu_family_dct3::Network::default());
    phone.with_cell(|cell| cell.send_browser_settings("http://nemu/"));
    phone.run(20_000 * MS).unwrap();
    for (key, ms) in [("soft_left", 900), ("down", 700), ("soft_left", 6000)] {
        tap(&mut phone, key, ms); // Options / Save
    }
    // when it leaves, after "Home": as it calls, as the link comes up, and with a connection
    for (after, gone) in [(1500, 5000), (5000, 40_000), (20_000, 90_000), (20_000, 50)] {
        for key in ["end", "end", "soft_left", "up", "soft_left"] {
            tap(&mut phone, key, 1200);
        }
        tap(&mut phone, "soft_left", after);
        assert!(after < 20_000 || phone.is_connected(), "{}", phone.lcd());
        phone.leave_network();
        phone.run(gone * MS).unwrap();
        assert!(!phone.is_connected());
        phone.start_network(nemu_family_dct3::Network::default());
        phone.run(60_000 * MS).unwrap();
        assert_eq!(phone.reboots(), 0, "after {after} ms, gone {gone}");
    }
    for key in ["end", "end", "soft_left", "up", "soft_left"] {
        tap(&mut phone, key, 1200);
    }
    tap(&mut phone, "soft_left", 20_000);
    assert!(phone.is_connected(), "{}", phone.lcd());
}

/// A MIDlet suite that the host installs into the Java storage of an off phone lists in
/// Applications, opens from the menu and draws its own screen - also after a restart.
/// The suite is `fixtures/midlet`: a MIDP 1.0 stub API, a MIDlet without branches
/// (compiled for CLDC 1.0, class files 45.3), and the JAD beside the JAR.
#[test]
fn a_hosts_midlet_lists_opens_and_draws() {
    let Some(mut phone) = phone() else { return };
    let jar = include_bytes!("fixtures/midlet/Nemu.jar");
    let jad = include_bytes!("fixtures/midlet/Nemu.jad");
    // as a user gets a suite: the JAR with its JAD, and the name from the descriptor
    assert_eq!(phone.install(jar, Some(jad)).as_deref(), Ok("Nemu"), "the suite installs");
    assert_eq!(phone.apps(), ["Nemu"]);
    phone.insert_fake_sim(None);
    phone.start_network(nemu_family_dct3::Network::default());
    phone.run(15_000 * MS).unwrap();
    // Menu 8, Select app.: the suite is the one entry
    for key in ["soft_left", "8", "soft_left"] {
        tap(&mut phone, key, 1500);
    }
    let list = phone.lcd().to_string();
    assert!(list.lines().any(|line| line.starts_with("█   ██  ██▀▀▀▀██▀▀▀▀▀▀▀██▀▀██▀▀█")), "the suite lists: {list}");
    // Options, Open: the MIDlet fills the display and draws its word
    for key in ["soft_left", "soft_left"] {
        tap(&mut phone, key, 2000);
    }
    let first = phone.lcd().to_string();
    assert!(first.contains("████████████████████   ██  ██▀▀▀▀██▀▀▀▀▀▀▀██▀▀██▀▀█"), "the MIDlet draws: {first}");
    assert!(first.contains("████████████████████  ██▄  █▄ ▀▀ ▄█  █  █  █▄ ▀▀  █"), "its word is whole: {first}");
    assert_eq!(phone.reboots(), 0);
    // the same after a restart: the catalogue kept the suite and the KVM opens it again
    let image = phone.flash();
    drop(phone);
    let mut again = Dct3Machine::new(Board::nhm2(), &image);
    again.insert_fake_sim(None);
    again.start_network(nemu_family_dct3::Network::default());
    again.run(15_000 * MS).unwrap();
    for key in ["soft_left", "8", "soft_left", "soft_left", "soft_left"] {
        tap(&mut again, key, 2000);
    }
    let second = again.lcd().to_string();
    assert!(second.contains("████████████████████   ██  ██▀▀▀▀██▀▀▀▀▀▀▀██▀▀██▀▀█"), "it draws again: {second}");
    assert_eq!(again.reboots(), 0);
}

/// A suite the phone's own functions write, inside its Java task at its directory count:
/// the JAR goes in, and is rewritten until the phone's writer stops having room.
fn phone_writes_a_suite(phone: &mut Dct3Machine) {
    use std::{cell::RefCell, rc::Rc};
    use nemu_cpu_arm926::{Arm7tdmiBe, Cpu, Reg, RegisterARM};
    type Cpu7 = Cpu<'static, Arm7tdmiBe>;
    // the guest calls return into a path string, which the firmware never runs: the
    // trampoline it owns cannot sit inside its own code, or a running function passes it
    const RETURN: u32 = 0x4C3040;
    #[derive(Default)]
    struct State { step: usize, base: u32, file: u32, rounds: usize, saved: Vec<(Reg, u64)>, at: u32, done: bool }
    fn put(cpu: &mut Cpu7, address: u32, data: &[u8]) {
        for (i, byte) in data.iter().enumerate() {
            cpu.bus_mut().write8(((address + i as u32) & 0xFFFFFF) ^ 3, *byte).unwrap();
        }
    }
    fn get(cpu: &mut Cpu7, address: u32, data: &mut [u8]) {
        for (i, byte) in data.iter_mut().enumerate() {
            *byte = cpu.bus_mut().read8(((address + i as u32) & 0xFFFFFF) ^ 3).unwrap();
        }
    }
    fn call(cpu: &mut Cpu7, pc: u32, args: [u32; 4]) {
        for (i, value) in args.into_iter().enumerate() {
            cpu.reg_write(Reg(66 + i as i32), value.into()).unwrap();
        }
        cpu.reg_write(RegisterARM::LR, (RETURN | 1).into()).unwrap();
        cpu.set_pc((pc | 1).into()).unwrap();
    }
    let state = Rc::new(RefCell::new(State::default()));
    let entry = state.clone();
    phone.cpu.add_code_hook(0x31CE9A, 0x31CE9A, move |cpu, pc, _| {
        let mut state = entry.borrow_mut();
        if state.step != 0 || state.done { return; }
        let mut wide = [0; 22];
        get(cpu, cpu.reg_read(RegisterARM::R0).unwrap() as u32, &mut wide);
        if !wide.starts_with(b"\0/\0P\0M\0M\0/\0J\0a\0v\0a") { return; }
        state.saved = (66..=78).map(Reg).chain([RegisterARM::SP, RegisterARM::LR, RegisterARM::CPSR]).map(|r| (r, cpu.reg_read(r).unwrap())).collect();
        state.at = pc as u32;
        state.step = 1;
        call(cpu, 0x2F8DE8, [8192, 0, 0, 0]);
    }).unwrap();
    let returning = state.clone();
    phone.cpu.add_code_hook(RETURN.into(), RETURN.into(), move |cpu, _, _| {
        let mut state = returning.borrow_mut();
        if state.step == 0 || state.done { return; }
        let value = cpu.reg_read(RegisterARM::R0).unwrap() as u32;
        let base = state.base;
        match state.step {
            1 => { // the buffer, with the suite's path in it
                state.base = value;
                assert!((0x100000..0x180000).contains(&value), "malloc gave {value:08x}");
                put(cpu, value, b"/PMM/Java/MyApps/Guest\0");
                put(cpu, value + 192, b"/PMM/Java/MyApps/Guest/Guest.jar\0");
                put(cpu, value + 640, b"wb\0");
                put(cpu, value + 4096, &[7; 1000]);
                state.step = 2;
                call(cpu, 0x31CE6E, [value, 0, 0, 0]);
            }
            2 => { // the directory is there: open the JAR and write it
                assert_eq!(value, 0, "mkdir");
                state.step = 3;
                call(cpu, 0x31D2E6, [base + 192, base + 640, 0, 0]);
            }
            step if step % 3 == 0 => { // open, write, close, until the writer stops
                if !(0x100000..0x180000).contains(&value) {
                    // the phone's writer says there is no room: its fopen returns an error
                    state.step = 100;
                    call(cpu, 0x2F8D30, [base, 0, 0, 0]);
                } else {
                    state.file = value;
                    state.step += 1;
                    call(cpu, 0x31D140, [base + 4096, 1, 1000, value]);
                }
            }
            step if step % 3 == 1 => {
                if value != 1000 {
                    // the phone's writer keeps a reserve: its fwrite comes back short
                    state.step = 100;
                    call(cpu, 0x2F8D30, [base, 0, 0, 0]);
                } else {
                    state.step += 1;
                    call(cpu, 0x31CB18, [state.file, 0, 0, 0]);
                }
            }
            100 => { // the buffer is free: back to the task
                for &(register, value) in &state.saved {
                    cpu.reg_write(register, value).unwrap();
                }
                cpu.set_pc((state.at | 1).into()).unwrap();
                state.done = true;
            }
            _ => { // closed: another round, or the end of the rewrites
                state.rounds += 1;
                if state.rounds >= 30 || value != 5 {
                    state.step = 100;
                    call(cpu, 0x2F8D30, [base, 0, 0, 0]);
                } else {
                    state.step += 1;
                    call(cpu, 0x31D2E6, [base + 192, base + 640, 0, 0]);
                }
            }
        }
    }).unwrap();
    for key in ["soft_left", "8", "soft_left"] {
        tap(phone, key, 1500);
    }
    phone.run(5000 * MS).unwrap();
    let state = state.borrow();
    assert!(state.rounds >= 10, "{} rounds filled the writer", state.rounds);
}

/// A phone in use keeps taking apps: a contact and a saved picture, a suite the phone's
/// own functions wrote, and a catalogue the start has compacted to another place. The
/// host's suites list, replace and go away, and fill the storage until it says no.
#[test]
fn a_used_phone_takes_and_gives_up_apps() {
    let Some(mut phone) = phone() else { return };
    phone.insert_fake_sim(None);
    phone.start_network(nemu_family_dct3::Network::default());
    phone.run(15_000 * MS).unwrap();
    // a contact: J with 4111, saved from the dialer, then home
    for key in ["4", "1", "1", "1", "soft_left", "soft_left", "5", "soft_left", "end"] {
        tap(&mut phone, key, 1500);
    }
    let home = phone.lcd().to_string();
    assert!(home.contains("███▄███ ▄█▀█▄ ██▀█▄ ██ ██"), "home with Menu and Names: {home}");
    // a picture message arrives and is saved
    let picture = nemu_gsm::smart::Picture { width: 72, height: 28, dots: vec![0xAA; 9 * 28], text: String::from("Hi") }.encode().unwrap();
    for part in nemu_gsm::text::Text::to_port(nemu_gsm::smart::PICTURE, &picture, 0).unwrap() {
        phone.with_cell(|cell| cell.deliver(part.deliver("6368", (1_800_000_000, 4))));
        phone.run(500 * MS).unwrap();
    }
    phone.run(10_000 * MS).unwrap();
    for key in ["soft_left", "soft_left"] {
        tap(&mut phone, key, 1500);
    }
    // a suite by the phone's own functions, its JAR rewritten until the writer stops
    phone_writes_a_suite(&mut phone);
    // the next start compacts the catalogue, into another place
    let image = phone.flash();
    drop(phone);
    let mut phone = Dct3Machine::new(Board::nhm2(), &image);
    phone.insert_fake_sim(None);
    phone.start_network(nemu_family_dct3::Network::default());
    phone.run(15_000 * MS).unwrap();
    assert_eq!(phone.apps(), ["Guest"], "the phone's own suite survived the compaction");

    // the host's suites: a second one, a replacement, the list, and one that goes away
    let jar = include_bytes!("fixtures/midlet/Nemu.jar");
    let jad = include_bytes!("fixtures/midlet/Nemu.jad");
    let second: Vec<u8> = String::from_utf8_lossy(jad).replace("Nemu", "Second").into_bytes();
    assert_eq!(phone.install(jar, Some(jad)).as_deref(), Ok("Nemu"), "the host's suite installs");
    assert_eq!(phone.install(jar, Some(&second)).as_deref(), Ok("Second"), "a second one too");
    assert_eq!(phone.apps(), ["Guest", "Nemu", "Second"]);
    assert_eq!(phone.install(jar, Some(jad)).as_deref(), Ok("Nemu"), "a replacement");
    assert_eq!(phone.apps(), ["Guest", "Second", "Nemu"], "the replacement takes the suite's place");
    assert!(phone.remove("Second"), "the second one goes away");
    assert_eq!(phone.apps(), ["Guest", "Nemu"]);

    // no room: fill what the phone's own writer would take, one suite at a time
    let filled = (0..).take_while(|n| {
        let name = format!("Fill{n}");
        let jad: Vec<u8> = String::from_utf8_lossy(jad).replace("Nemu", &name).into_bytes();
        phone.install(jar, Some(&jad)).is_ok()
    }).count();
    assert!(filled >= 8, "{filled} suites filled the storage");
    assert_eq!(phone.apps().len(), filled + 2, "everything is listed");
    assert!(matches!(phone.install(jar, Some(jad)), Err(nemu_family_dct3::Refused::NoRoom { .. })), "there is no room");
    assert!(phone.app_room().is_some_and(|free| free < 2 * 1862), "and the phone knows it: {:?}", phone.app_room());
    // and the phone still starts and runs a suite of the host's
    let image = phone.flash();
    drop(phone);
    let mut phone = Dct3Machine::new(Board::nhm2(), &image);
    phone.insert_fake_sim(None);
    phone.start_network(nemu_family_dct3::Network::default());
    phone.run(15_000 * MS).unwrap();
    for key in ["soft_left", "8", "soft_left", "down", "soft_left", "soft_left"] {
        tap(&mut phone, key, 2000);
    }
    let run = phone.lcd().to_string();
    assert!(run.contains("████████████████████   ██  ██▀▀▀▀██▀▀▀▀▀▀▀██▀▀██▀▀█"), "the MIDlet draws after all that: {run}");
    assert_eq!(phone.reboots(), 0);
}

/// A zip of the entries, stored, with the entries deflated that ask for it. Real
/// archives' manifests are usually deflated.
fn zip(entries: &[(&[u8], &[u8], bool)]) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut c = !0u32;
        for &b in data {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
            }
        }
        !c
    }
    fn shrink(data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut zipper = flate2::write::DeflateEncoder::new(&mut out, flate2::Compression::default());
        use std::io::Write;
        zipper.write_all(data).unwrap();
        zipper.finish().unwrap();
        out
    }
    let mut out = Vec::new();
    let mut central = Vec::new();
    for &(name, data, deflate) in entries {
        let (method, packed) = if deflate { (8u16, shrink(data)) } else { (0, data.to_vec()) };
        let (local, crc) = (out.len(), crc32(data));
        out.extend([0x50, 0x4B, 0x03, 0x04, 20, 0, 0, 0]);
        out.extend(method.to_le_bytes());
        out.extend([0, 0, 0, 0]);
        out.extend(crc.to_le_bytes());
        out.extend((packed.len() as u32).to_le_bytes());
        out.extend((data.len() as u32).to_le_bytes());
        out.extend((name.len() as u16).to_le_bytes());
        out.extend([0, 0]);
        out.extend(name);
        out.extend(&packed);
        central.extend([0x50, 0x4B, 0x01, 0x02, 20, 0, 20, 0, 0, 0]);
        central.extend(method.to_le_bytes());
        central.extend([0, 0, 0, 0]);
        central.extend(crc.to_le_bytes());
        central.extend((packed.len() as u32).to_le_bytes());
        central.extend((data.len() as u32).to_le_bytes());
        central.extend((name.len() as u16).to_le_bytes());
        central.extend([0; 12]);
        central.extend((local as u32).to_le_bytes());
        central.extend(name);
    }
    let start = out.len();
    out.extend(&central);
    out.extend([0x50, 0x4B, 0x05, 0x06, 0, 0, 0, 0]);
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((central.len() as u32).to_le_bytes());
    out.extend((start as u32).to_le_bytes());
    out.extend([0, 0]);
    out
}

/// A suite's name comes from its manifest when there is no JAD: deflated, folded over
/// 72 columns, with carriage returns at the line ends. A broken JAR and a suite with no
/// usable name are answers, not broken suites in the phone.
#[test]
fn a_suite_without_a_jad_installs_from_its_manifest() {
    use nemu_family_dct3::Refused;
    let Some(mut phone) = phone() else { return };
    let manifest = b"Manifest-Version: 1.0\r\nMIDlet-Name: A folded\r\n  suite name\r\nMIDlet-1: Folded, , Folded\r\nMicroEdition-Profile: MIDP-1.0\r\nMicroEdition-Configuration: CLDC-1.0\r\n";
    let jar = zip(&[(b"META-INF/MANIFEST.MF", manifest, true)]);
    assert_eq!(phone.install(&jar, None).as_deref(), Ok("A folded suite name"), "the manifest gives the name");
    assert_eq!(phone.apps(), ["A folded suite name"]);
    // the fixture's manifest is deflated too, and the phone opens what it came from
    let jar = include_bytes!("fixtures/midlet/Nemu.jar");
    assert_eq!(phone.install(jar, None).as_deref(), Ok("Nemu"));
    assert_eq!(phone.apps(), ["A folded suite name", "Nemu"]);
    // what is removed leaves no file behind: a record's first byte says whether it is current, 14 before its name
    let current = |phone: &Dct3Machine| {
        let name: Vec<u8> = "Nemu.jar".encode_utf16().flat_map(u16::to_be_bytes).collect();
        let flash = phone.flash();
        (0x370000..flash.len() - 16).filter(|&at| flash[at..].starts_with(&name) && flash[at - 14] & 0x40 != 0).count()
    };
    assert_eq!(current(&phone), 1);
    assert!(phone.remove("Nemu"));
    assert_eq!((current(&phone), phone.apps()), (0, vec!["A folded suite name".into()]));
    // a broken JAR is an answer, not a panic
    for broken in [b"" as &[u8], b"PK\x03\x04", b"PK\x05\x06"] {
        assert_eq!(phone.install(broken, None), Err(Refused::Broken));
    }
    // a suite with no name is not a suite
    let jar = zip(&[(b"META-INF/MANIFEST.MF", b"Manifest-Version: 1.0\r\n", false)]);
    assert_eq!(phone.install(&jar, None), Err(Refused::NotAnApp));
    // and neither is a name the phone's own paths cannot take
    let manifest = "MIDlet-Name: École\r\n".as_bytes();
    let jar = zip(&[(b"META-INF/MANIFEST.MF", manifest, false)]);
    assert_eq!(phone.install(&jar, None), Err(Refused::NotAnApp));
}
