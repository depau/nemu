//! Nokia's firmware 5.31 of the 8210 on the whole machine, with the settings that Nemu makes. The image is not
//! in the repository: models/downloads.json says where it is. Without it the tests pass and do nothing.

use std::collections::{BTreeSet, HashSet};

use nemu_core::{Event, Output};
use nemu_family_dct3::{text, Board, Dct3Machine, Network};
use nemu_gsm::{cause, smart, CallEvent};

/// Instructions in 1 ms.
const MS: u64 = 4815;
/// 2026-12-28, 12:34.
const TIME: u64 = 1_798_461_240;

// Rows of what the phone draws: each is enough to know the words.
const MENU: &str = "███▄███ ▄█▀█▄ ██▀█▄ ██ ██";
const INSERT_SIM: &str = "██ ██ ██ ██▄▄ ██▄██ ██▀▀ ██";
const VOLUME: &str = "▀█▄▄█▀ ▄█▀█▄ ██ ██ ██ ██▀██▀█▄ ▄█▀█▄";
const CHARGING: &str = "██▀▀█▄  ▀▀▀█▄ ██▄██ ▄█▀▀██ ██ ██▀▀█▄ ▄█▀▀██";
const ALARM: &str = "██▄██ ██  ▄▄██ ██▀▀ ██ ██ ██ ██";
const MESSAGE_SENT: &str = "██▀█▄█▀██ ▄█▀▀█▄ ▄█▀▀▀ ▄█▀▀▀  ▀▀▀█▄ ▄█▀▀██ ▄█▀▀█▄";
const MESSAGE: &str = "██▀██▀█▄ ▄█▀█▄ ▄█▀▀ ▄█▀▀  ▀▀█▄ ▄█▀██ ▄█▀█▄";
const PICTURE: &str = "██▄█▀ ██ ██   ██  ██ ██ ██▀▀ ██▄██";
const RINGING: &str = "██▄█▀ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██";
const PLAYING: &str = "██ ██ ██  ▀▀█▄ ██ ██ ██ ██▀█▄ ▄█▀██";
const MISSED: &str = "██▀██▀█▄ ██ ▄█▀▀ ▄█▀▀ ▄█▀█▄ ▄█▀██";
const BUSINESS: &str = "██ ██ ██ ██ ██▄▄ ██ ██ ██ ██▄██ ██▄▄ ██▄▄";
const SILENT: &str = "██   ▄▄ ██  ▄▄▄  ▄▄▄▄  ██▄";

fn image() -> Option<Vec<u8>> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../firmware/nsm3/files/8210_5.31ppm_c.fls");
    std::fs::read(path).inspect_err(|_| eprintln!("skipped: no {path}")).ok()
}

/// A new phone with a card, 16 s after it was switched on.
fn phone(network: bool) -> Option<Dct3Machine> {
    Some(start(&image()?, None, None, network))
}

fn start(flash: &[u8], sim: Option<&[u8]>, clock: Option<u64>, network: bool) -> Dct3Machine {
    let mut phone = Dct3Machine::new(Board::nsm3(), flash);
    phone.insert_fake_sim(sim);
    match clock {
        Some(clock) => phone.set_clock(clock),
        None => phone.set_first_clock(TIME),
    }
    if network {
        phone.start_network(Network::default());
        phone.take_texts();
        phone.with_cell(|cell| cell.take_calls());
    }
    phone.set_outputs(true);
    phone.run(16_000 * MS).unwrap();
    phone
}

/// Switch it off, and on again after these seconds.
fn again_after(phone: &Dct3Machine, seconds: u64) -> Dct3Machine {
    let (sim, clock) = (phone.sim().unwrap(), phone.clock());
    let mut again = Dct3Machine::new(Board::nsm3(), &phone.flash());
    again.insert_fake_sim(Some(&sim));
    again.set_clock(clock);
    again.advance_clock(seconds);
    again.set_outputs(true);
    again.run(16_000 * MS).unwrap();
    again
}

fn tap(phone: &mut Dct3Machine, key: &str, wait: u64) {
    for (down, ms) in [(true, 150), (false, wait)] {
        assert!(phone.set_key(key, down), "{key}");
        phone.run(ms * MS).unwrap();
    }
}

fn taps(phone: &mut Dct3Machine, keys: &str) -> String {
    for key in keys.split(' ') {
        tap(phone, key, 1200);
    }
    phone.lcd().to_string()
}

#[track_caller]
fn shows(phone: &Dct3Machine, words: &str) {
    let picture = phone.lcd().to_string();
    assert!(picture.contains(words), "no {words} in\n{picture}");
}

fn buzzes(events: &std::collections::VecDeque<Event>) -> BTreeSet<u16> {
    let heard = events.iter().filter_map(|event| match &event.output {
        Output::Wave { quarter_hz, wave } if wave.iter().any(|s| s.unsigned_abs() > 100) => Some(quarter_hz / 4),
        _ => None,
    });
    heard.collect()
}

fn shakes(events: &std::collections::VecDeque<Event>) -> bool {
    events.iter().any(|event| matches!(event.output, Output::Vibra { level: 1.. }))
}

fn calls(phone: &mut Dct3Machine) -> Vec<CallEvent> {
    phone.with_cell(|cell| std::iter::from_fn(|| cell.take_call()).collect()).unwrap()
}

fn letters(words: &str) -> text::Text {
    let letters = text::letters(words).unwrap();
    text::Text { protocol: 0, coding: 0, header: false, length: letters.len() as u8, data: text::pack(&letters) }
}

fn deliver(phone: &mut Dct3Machine, parts: &[text::Text]) {
    for part in parts {
        phone.with_cell(|cell| cell.deliver(part.deliver("6368", (1_800_000_000, 4))));
        phone.run(800 * MS).unwrap();
    }
    phone.run(9000 * MS).unwrap();
    assert_eq!(phone.with_cell(|cell| cell.take_delivered()), Some(Some(Ok(()))));
}

#[test]
fn asks_for_a_card() {
    let Some(image) = image() else { return };
    let mut phone = Dct3Machine::new(Board::nsm3(), &image);
    phone.run(12_000 * MS).unwrap();
    shows(&phone, INSERT_SIM);
    assert_eq!((phone.reboots(), phone.powered_off()), (0, false));
}

/// With another version of the DSP's ROM it would stop, and without an answer, too.
#[test]
fn comes_to_standby_and_stays() {
    let Some(mut phone) = phone(false) else { return };
    shows(&phone, MENU);
    phone.run(100_000 * MS).unwrap();
    shows(&phone, MENU);
    // it sleeps, and the light is off
    assert!(!phone.lit() && phone.cpu.skipped > phone.cpu.icount / 2);
    tap(&mut phone, "5", 500);
    assert!(phone.lit());
    assert_eq!((phone.reboots(), phone.powered_off()), (0, false));
}

#[test]
fn registers_and_shows_the_logo() {
    let Some(phone) = phone(true) else { return };
    assert!(phone.is_registered());
    let standby = phone.lcd().to_string();
    let bars = |line: &str| line.starts_with("████") && line.trim_end().ends_with("████");
    assert!(standby.lines().take(3).all(bars), "{standby}");
    // one without the logo gets it in a message
    let mut flash = Dct3Machine::new(Board::nsm3(), &image().unwrap()).flash();
    let (check, place) = (0x1E_0021, 0x1E_0026 + 0x978);
    let sum = flash[place..][..0x88].iter().fold(0u8, |sum, b| sum.wrapping_add(*b));
    flash[place..][..0x88].fill(0);
    flash[check] = flash[check].wrapping_sub(sum);
    let mut phone = start(&flash, None, None, true);
    let without = phone.lcd().to_string();
    assert!(without.contains(MENU) && !without.contains("▀███  ██▄▄██"), "{without}");
    deliver(&mut phone, &[nemu_family_dct3::logo_message()]);
    taps(&mut phone, "soft_left down soft_left");
    phone.run(5000 * MS).unwrap();
    shows(&phone, "▀███  ██▄▄██");
    assert_eq!(phone.reboots(), 0);
}

/// Every key types, clicks or does what is printed on it.
#[test]
fn every_key_is_where_it_belongs() {
    let Some(mut phone) = phone(true) else { return };
    let standby = phone.lcd().to_string();
    // as in every telephone
    let (columns, rows) = ([1209, 1336, 1477], [697, 770, 852, 941]);
    for (i, key) in ["1", "2", "3", "4", "5", "6", "7", "8", "9", "star", "0", "hash"].into_iter().enumerate() {
        phone.take_outputs();
        tap(&mut phone, key, 500);
        let wanted = [columns[i % 3], rows[i / 3], 0, 0];
        let events = phone.take_outputs();
        assert!(events.iter().any(|e| matches!(e.output, Output::Tone { level: 1.., quarter_hz } if quarter_hz.map(|q| q / 4) == wanted)), "{key}");
    }
    shows(&phone, "████"); // the number
    for _ in 0..12 {
        tap(&mut phone, "soft_right", 300);
    }
    assert_eq!(phone.lcd().to_string(), standby);
    tap(&mut phone, "volume_up", 300);
    let loudest = phone.lcd().to_string();
    shows(&phone, VOLUME);
    tap(&mut phone, "volume_down", 300);
    shows(&phone, VOLUME);
    assert!(phone.lcd().to_string() != loudest && phone.call_volume() == 8);
    phone.run(5000 * MS).unwrap();
    let messages = taps(&mut phone, "soft_left");
    let register = taps(&mut phone, "down");
    assert_ne!(messages, register);
    taps(&mut phone, "up");
    assert_ne!(phone.lcd().to_string(), register);
    assert_eq!(taps(&mut phone, "end"), standby);
    // "Switch off!"
    taps(&mut phone, "power");
    tap(&mut phone, "soft_left", 8000);
    assert!(phone.powered_off());
}

#[test]
fn calls_go_out_and_come_in() {
    let Some(mut phone) = phone(true) else { return };
    let standby = phone.lcd().to_string();
    taps(&mut phone, "1 2 call");
    assert_eq!(calls(&mut phone), [CallEvent::Dials("12".into())]);
    phone.with_cell(|cell| {
        cell.other_rings();
        cell.other_answers();
    });
    phone.run(3000 * MS).unwrap();
    assert_ne!(phone.lcd().to_string(), standby);
    assert_eq!(taps(&mut phone, "end"), standby);
    assert!(matches!(calls(&mut phone)[..], [CallEvent::Ends(_)]));

    phone.take_outputs();
    phone.with_cell(|cell| cell.call("6368"));
    phone.run(7000 * MS).unwrap();
    let events = phone.take_outputs();
    assert!(buzzes(&events).len() >= 4 && shakes(&events), "a tune, and the motor: {:?}", buzzes(&events));
    taps(&mut phone, "call");
    assert_eq!(calls(&mut phone), [CallEvent::Rings, CallEvent::Answers]);
    phone.take_outputs();
    phone.run(1000 * MS).unwrap();
    assert!(buzzes(&phone.take_outputs()).is_empty());
    taps(&mut phone, "end");

    phone.with_cell(|cell| cell.call("6368"));
    phone.run(7000 * MS).unwrap();
    phone.with_cell(|cell| cell.hang_up(cause::AWAY));
    phone.run(5000 * MS).unwrap();
    shows(&phone, MISSED);
    assert_eq!(phone.reboots(), 0);
}

#[test]
fn the_silent_profile_is_silent() {
    let Some(mut phone) = phone(true) else { return };
    taps(&mut phone, "soft_left 3 soft_left down soft_left soft_left");
    phone.run(3000 * MS).unwrap();
    taps(&mut phone, "end");
    shows(&phone, SILENT);
    phone.take_outputs();
    phone.with_cell(|cell| cell.call("6368"));
    phone.run(7000 * MS).unwrap();
    assert!(buzzes(&phone.take_outputs()).is_empty());
    let mut again = again_after(&phone, 60);
    again.run(45_000 * MS).unwrap(); // the name comes after the rest
    shows(&again, "██ ██ ██ ██▀▀▀ ██ ██ ██");
}

#[test]
fn texts_go_out_and_come_in() {
    let Some(mut phone) = phone(true) else { return };
    // Messages, Write messages: "g" with the dictionary, Options, Send, to 12
    taps(&mut phone, "soft_left soft_left down down soft_left 4 soft_left soft_left 1 2 soft_left");
    phone.run(3000 * MS).unwrap();
    let sent = phone.with_cell(|cell| cell.take_sent()).flatten().expect("a text");
    assert_eq!((&sent.to[..], sent.text.length), ("12", 1));
    phone.with_cell(|cell| cell.answer_sent(true));
    phone.run(1500 * MS).unwrap();
    shows(&phone, MESSAGE_SENT);
    phone.run(3000 * MS).unwrap();
    taps(&mut phone, "end");
    phone.take_outputs();
    deliver(&mut phone, &[letters("Hello")]);
    shows(&phone, MESSAGE);
    let events = phone.take_outputs();
    assert!(!buzzes(&events).is_empty() && shakes(&events));
    assert_eq!(phone.reboots(), 0);
}

#[test]
fn pictures_and_tunes_come_in() {
    let Some(mut phone) = phone(true) else { return };
    let picture = smart::Picture { width: 72, height: 28, dots: vec![0xAA; 9 * 28], text: "Hi".into() }.encode().unwrap();
    deliver(&mut phone, &text::Text::to_port(smart::PICTURE, &picture, 0).unwrap());
    shows(&phone, PICTURE);
    taps(&mut phone, "soft_left");
    shows(&phone, &"█ ".repeat(36).trim_end());
    tap(&mut phone, "soft_left", 5000);
    // Messages, Picture messages: it is there
    taps(&mut phone, "soft_left soft_left down down down soft_left");
    assert!(!phone.lcd().to_string().contains(MENU));
    taps(&mut phone, "end");

    let tune = smart::tune_from_text("A:d=4,o=5,b=112:4c,4c,4g,4g,4a,4a,4g").unwrap();
    deliver(&mut phone, &text::Text::to_port(smart::TUNE, &tune, 0).unwrap());
    shows(&phone, RINGING);
    phone.take_outputs();
    taps(&mut phone, "soft_left");
    tap(&mut phone, "soft_left", 3000);
    shows(&phone, PLAYING);
    // c5, g5 and a5
    assert!(buzzes(&phone.take_outputs()).is_superset(&[523, 783, 879].into()));
    assert_eq!(phone.reboots(), 0);
}

/// 1 player; round the corner into itself it is over, and the phone shakes.
#[test]
fn snake_plays() {
    let Some(mut phone) = phone(false) else { return };
    taps(&mut phone, "soft_left 6 soft_left down soft_left");
    tap(&mut phone, "soft_left", 300);
    let mut steps = 0;
    for _ in 0..30 {
        let before = phone.picture_serial();
        phone.run(100 * MS).unwrap();
        steps += u32::from(phone.picture_serial() != before);
    }
    assert!((3..=6).contains(&steps), "level 1, as slow as on the 3310: {steps} steps in 3 s");
    phone.take_outputs();
    for (key, wait) in [("2", 1500), ("4", 600), ("8", 600), ("6", 4000)] {
        tap(&mut phone, key, wait);
    }
    let events = phone.take_outputs();
    assert!(!buzzes(&events).is_empty() && shakes(&events), "{}", phone.lcd());
}

#[test]
fn an_alarm_rings_also_after_the_phone_was_off() {
    let Some(mut phone) = phone(false) else { return };
    taps(&mut phone, "soft_left 4 soft_left soft_left 1 2 3 7 soft_left end");
    let off = again_after(&phone, 240);
    phone.take_outputs();
    phone.run(175_000 * MS).unwrap();
    for mut phone in [phone, off] {
        let pitches = buzzes(&phone.take_outputs());
        assert!(!pitches.is_empty());
        // the words blink
        assert!((0..20).any(|_| { phone.run(100 * MS).unwrap(); phone.lcd().to_string().contains(ALARM) }), "{}", phone.lcd());
        tap(&mut phone, "soft_left", 2000);
        phone.take_outputs();
        phone.run(3000 * MS).unwrap();
        assert!(buzzes(&phone.take_outputs()).is_empty());
        shows(&phone, MENU);
    }
}

/// It takes only the battery that belongs to it.
#[test]
fn charges() {
    let Some(mut phone) = phone(false) else { return };
    phone.set_battery(50);
    let pictures = |phone: &mut Dct3Machine| {
        let pictures = (0..25).map(|_| {
            phone.run(200 * MS).unwrap();
            phone.lcd().to_string()
        });
        pictures.collect::<HashSet<_>>().len()
    };
    phone.set_charger(true);
    phone.run(1500 * MS).unwrap();
    shows(&phone, CHARGING);
    phone.run(60_000 * MS).unwrap();
    assert!(pictures(&mut phone) >= 4, "the bars run");
    phone.set_charger(false);
    phone.run(10_000 * MS).unwrap();
    assert!(pictures(&mut phone) <= 2, "they stand, but for the minute");
    assert_eq!(phone.reboots(), 0);
}

#[test]
fn a_snapshot_goes_back() {
    let Some(mut phone) = phone(true) else { return };
    let standby = phone.lcd().to_string();
    let flash = phone.flash();
    let saved = phone.snapshot();
    let keys = "1 2 3 soft_left soft_left";
    let first = taps(&mut phone, keys);
    drop(phone.restore(&saved).unwrap());
    assert_eq!((phone.lcd().to_string(), phone.flash() == flash), (standby, true));
    assert_eq!(taps(&mut phone, keys), first);
    assert!(phone.is_registered() && phone.reboots() == 0);
}

/// Names, and the clock, are still there.
#[test]
fn a_saved_phone_goes_on() {
    let Some(mut phone) = phone(false) else { return };
    let names = "soft_right soft_left soft_left";
    let none = taps(&mut phone, names);
    taps(&mut phone, "end");
    // Names, Add entry: "A", 12
    taps(&mut phone, "soft_right down soft_left 2 soft_left 1 2 soft_left");
    phone.run(3000 * MS).unwrap();
    taps(&mut phone, "end");
    let some = taps(&mut phone, names);
    assert_ne!(some, none);
    let mut again = again_after(&phone, 3600);
    assert_eq!(again.clock(), phone.clock() + 3616);
    assert_eq!(taps(&mut again, names), some);
}

/// What Gammu asks first: the version, on the service cable.
#[test]
fn the_serial_port_tells_the_version() {
    let Some(mut phone) = phone(true) else { return };
    phone.plug_serial();
    let now = phone.guest_time();
    phone.serial_in(&[0x1E, 0x00, 0x0C, 0xD1, 0x00, 0x07, 0x00, 0x01, 0x00, 0x03, 0x00, 0x01, 0x40, 0x00, 0x52, 0xD5], now);
    phone.run(1000 * MS).unwrap();
    let out = phone.serial_out(phone.guest_time());
    assert!(out.windows(30).any(|w| w == b"V  5.31\n08-03-02\nNSM-3\n(c) NMP"), "{out:02X?}");
}

/// "Send via IR" and "Infrared": the two phones find each other at 9600, go on at 115200, and a name goes over.
#[test]
fn a_business_card_goes_by_infrared() {
    let (Some(a), Some(mut b)) = (phone(false), phone(false)) else { return };
    b.run(137 * MS).unwrap(); // or both take the same random numbers
    let mut phones = [a, b];
    let taps = |phones: &mut [Dct3Machine; 2], who: usize, keys: &str| for key in keys.split(' ') {
        for (down, ms) in [(true, 150), (false, 800)] {
            assert!(key == "-" || phones[who].set_key(key, down), "{key}");
            for _ in 0..ms / 5 {
                let light = phones.each_mut().map(|phone| {
                    phone.run(5 * MS).unwrap();
                    phone.light_out(phone.guest_time())
                });
                for (to, (speed, bytes)) in light.into_iter().enumerate().map(|(from, light)| (1 - from, light)) {
                    if speed.is_some() && phones[to].infrared() == speed {
                        let now = phones[to].guest_time();
                        phones[to].light_in(&bytes, now);
                    }
                }
            }
        }
    };
    // a name for 555; then the other one waits for it
    taps(&mut phones, 0, "5 5 5 soft_left 2 - - soft_left - - end");
    taps(&mut phones, 1, "soft_left 9 soft_left");
    assert_eq!(phones.each_ref().map(|p| p.infrared()), [None, Some(9600)]);
    taps(&mut phones, 0, "soft_right soft_left soft_left - soft_left soft_left - down down down down soft_left");
    taps(&mut phones, 0, "- - - - -");
    shows(&phones[1], BUSINESS);
    assert!(phones.iter().all(|p| p.reboots() == 0));
}
