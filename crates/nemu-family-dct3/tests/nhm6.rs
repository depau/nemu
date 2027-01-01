//! Nokia's 3330, versions 4.50 and 4.16. The images are not in the repository: models/downloads.json
//! says where they are. Without them the tests pass and do nothing.

use nemu_core::Output;
use nemu_family_dct3::{text, Board, Dct3Machine, Network};
use nemu_gsm::{smart, CallEvent};

/// Instructions in 1 ms.
const MS: u64 = 4815;
/// 2026-12-28, 12:34
const TIME: u64 = 1_798_461_240;
/// Words on the display, or a line of them.
const MENU: &str = "███▄███ ▄█▀█▄ ██▀█▄ ██ ██";
const NEMU: &str = "██▀█ ██  ▄█▀▀█▄  ██▀██▄▀██▄  ██  ██";
const MESSAGES: &str = "██▀█▄█▀██ ▄█▀▀█▄ ▄█▀▀▀ ▄█▀▀▀  ▀▀▀█▄ ▄█▀▀██ ▄█▀▀█▄ ▄█▀▀▀";

fn image(file: &str) -> Option<Vec<u8>> {
    let path = format!("{}/../../firmware/nhm6/files/{file}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).inspect_err(|_| eprintln!("skipped: no {path}")).ok()
}

/// 4.50 with the settings of a new phone, on for 15 s with a SIM card.
fn phone(network: bool) -> Option<Dct3Machine> {
    let mut image = image("3330.fls")?;
    image.truncate(Board::nhm6().firmware_size());
    Some(start(&image, network))
}

fn start(image: &[u8], network: bool) -> Dct3Machine {
    let mut phone = Dct3Machine::new(Board::nhm6(), image);
    phone.insert_fake_sim(None);
    phone.set_first_clock(TIME);
    phone.set_outputs(true);
    if network {
        phone.start_network(Network::default());
        phone.take_texts();
        phone.with_cell(|cell| cell.take_calls());
    }
    wait(&mut phone, 15_000);
    phone
}

fn wait(phone: &mut Dct3Machine, ms: u64) {
    phone.run(ms * MS).unwrap();
}

/// Press these keys, and return the display.
fn tap(phone: &mut Dct3Machine, keys: &str) -> String {
    for key in keys.split(' ') {
        assert!(phone.set_key(key, true), "{key}");
        wait(phone, 200);
        phone.set_key(key, false);
        wait(phone, 1500);
    }
    phone.lcd().to_string()
}

fn pitches(phone: &mut Dct3Machine) -> Vec<u16> {
    let heard = phone.take_outputs().into_iter().filter_map(|event| match event.output {
        Output::Wave { quarter_hz, .. } => Some(quarter_hz / 4),
        _ => None,
    });
    heard.collect()
}

fn deliver(phone: &mut Dct3Machine, parts: Vec<text::Text>) {
    for part in parts {
        phone.with_cell(|cell| cell.deliver(part.deliver("6368", (TIME, 4))));
        wait(phone, 500);
    }
    wait(phone, 8000);
    assert_eq!(phone.with_cell(|cell| cell.take_delivered()), Some(Some(Ok(()))));
}

#[test]
fn it_asks_for_a_sim() {
    let Some(mut image) = image("3330.fls") else { return };
    image.truncate(Board::nhm6().firmware_size());
    let mut phone = Dct3Machine::new(Board::nhm6(), &image);
    wait(&mut phone, 9000);
    let picture = phone.lcd().to_string();
    // "Insert"
    assert!(picture.contains("██ ██ ██ ██▄▄ ██▄██ ██▀▀ ██"), "{picture}");
    assert_eq!((phone.reboots(), phone.powered_off()), (0, false));
}

/// Both versions: no "contact service", no locked keys, the network's logo, and it stays so.
#[test]
fn a_new_phone_starts_to_standby() {
    let old = ["NHM6NX04.160", "NHM6NX04.16C"].map(|name| image(&format!("4.16/{name}")));
    let old = match old {
        [Some(program), Some(texts)] => nemu_firmware::join_service(&[&program, &texts]),
        _ => None,
    };
    let new = image("3330.fls").map(|mut image| {
        image.truncate(Board::nhm6().firmware_size());
        image
    });
    for image in [old, new].into_iter().flatten() {
        let mut phone = start(&image, true);
        let standby = phone.lcd().to_string();
        assert!(standby.contains(NEMU) && standby.contains(MENU) && phone.is_registered(), "{standby}");
        assert!(tap(&mut phone, "menu down").contains(MESSAGES));
        assert_eq!(tap(&mut phone, "clear clear"), standby);
        // every key that types
        phone.take_outputs();
        tap(&mut phone, "1 2 3 4 5 6 7 8 9 0 star hash");
        let tones: Vec<_> = phone.take_outputs().into_iter().filter_map(|event| match event.output {
            Output::Tone { level: 1.., quarter_hz: [a, b, 0, 0] } if b > 0 => Some((b / 4, a / 4)),
            _ => None,
        }).collect();
        let rows = [697, 770, 852].map(|row| [1209, 1336, 1477].map(|column| (row, column)));
        assert_eq!(tones, [rows.as_flattened(), &[(941, 1336), (941, 1209), (941, 1477)]].concat());
        // over a whole search of the network, and the light goes out
        wait(&mut phone, 60_000);
        assert_eq!((phone.reboots(), phone.powered_off(), phone.lit()), (0, false, false));
    }
}

/// What Nemu gives a new phone is what the phone's own "Restore factory settings" makes of it.
#[test]
fn a_new_phone_has_nokias_defaults() {
    let Some(mut phone) = phone(false) else { return };
    // Tones, all nine pages; the settings of the games
    let pages = |phone: &mut Dct3Machine| {
        let mut pages = vec![tap(phone, "menu 5")];
        pages.extend((0..8).map(|_| tap(phone, "down")));
        tap(phone, "clear clear");
        pages.push(tap(phone, "menu 8 down menu"));
        pages.extend((0..2).map(|_| tap(phone, "down")));
        tap(phone, "clear clear clear");
        pages
    };
    let new = pages(&mut phone);
    tap(&mut phone, "menu 6 up menu 1 2 3 4 5 menu");
    wait(&mut phone, 9000);
    tap(&mut phone, "clear clear");
    assert_eq!(pages(&mut phone), new);
}

#[test]
fn calls_go_out_and_in() {
    let Some(mut phone) = phone(true) else { return };
    let standby = phone.lcd().to_string();
    let events = |phone: &mut Dct3Machine| phone.with_cell(|cell| std::iter::from_fn(|| cell.take_call()).collect::<Vec<_>>()).unwrap();
    tap(&mut phone, "1 2 menu");
    wait(&mut phone, 2000);
    assert_eq!(events(&mut phone), [CallEvent::Dials("12".into())]);
    phone.with_cell(|cell| {
        cell.other_rings();
        cell.other_answers();
    });
    wait(&mut phone, 2000);
    // the keys at the side of the menu key change the volume
    let volume = phone.call_volume();
    tap(&mut phone, "down down");
    assert_eq!(phone.call_volume(), volume - 2);
    wait(&mut phone, 4000);
    tap(&mut phone, "menu");
    wait(&mut phone, 3000);
    assert!(matches!(events(&mut phone)[..], [CallEvent::Ends(_)]));
    assert_eq!(phone.lcd().to_string(), standby);

    phone.take_outputs();
    phone.with_cell(|cell| cell.call("6368"));
    wait(&mut phone, 6000);
    let outputs = phone.take_outputs();
    assert!(outputs.iter().any(|event| matches!(event.output, Output::Vibra { level: 1.. })));
    assert!(outputs.iter().filter(|event| matches!(event.output, Output::Wave { .. })).count() > 10);
    tap(&mut phone, "menu");
    assert_eq!(events(&mut phone), [CallEvent::Rings, CallEvent::Answers]);
    tap(&mut phone, "menu");
    wait(&mut phone, 3000);
    assert_eq!(phone.lcd().to_string(), standby);
}

#[test]
fn texts_pictures_and_tunes_come_and_go() {
    let Some(mut phone) = phone(true) else { return };
    // Messages, Write messages: "a", Options, Send, to 12
    tap(&mut phone, "menu 2 menu 2 menu menu 1 2 menu");
    wait(&mut phone, 1000);
    let sent = phone.with_cell(|cell| cell.take_sent()).flatten().expect("the text");
    assert_eq!((&sent.to[..], sent.text.read().as_deref()), ("12", Some("a")));
    phone.with_cell(|cell| cell.answer_sent(true));
    wait(&mut phone, 6000);
    tap(&mut phone, "clear clear clear clear clear");

    deliver(&mut phone, text::Text::write("Hello 3330", 0).unwrap());
    let note = phone.lcd().to_string();
    // the envelope, and the second line, "message"
    assert!(note.contains("███▀▀▀▀▀▀███") && note.contains("██▀██▀█▄ ▄█▀█▄ ▄█▀▀ ▄█▀▀  ▀▀█▄ ▄█▀██ ▄█▀█▄"), "{note}");
    assert_ne!(tap(&mut phone, "menu"), note);
    tap(&mut phone, "clear clear");

    let picture = smart::Picture { width: 72, height: 28, dots: vec![0xAA; 9 * 28], text: "Hi".into() }.encode().unwrap();
    deliver(&mut phone, text::Text::to_port(smart::PICTURE, &picture, 1).unwrap());
    let shown = tap(&mut phone, "menu");
    assert!(shown.lines().filter(|line| line.contains(&"█ ".repeat(30))).count() > 10, "{shown}");
    tap(&mut phone, "menu");
    wait(&mut phone, 3000);

    let tune = smart::tune_from_text("A:d=4,o=5,b=112:4c,4c,4g,4g,4a,4a,4g").unwrap();
    deliver(&mut phone, text::Text::to_port(smart::TUNE, &tune, 2).unwrap());
    phone.take_outputs();
    // Options, Playback
    tap(&mut phone, "menu menu");
    wait(&mut phone, 3000);
    let heard = pitches(&mut phone);
    assert!(heard.len() > 5, "{heard:?}");
    assert_eq!(phone.reboots(), 0);
}

#[test]
fn the_composer_plays_and_is_recognised() {
    let Some(mut phone) = phone(false) else { return };
    tap(&mut phone, "menu 5 4 menu");
    assert!(phone.lcd().composer());
    tap(&mut phone, "1 2 3");
    phone.take_outputs();
    tap(&mut phone, "menu menu");
    wait(&mut phone, 2000);
    let heard = pitches(&mut phone);
    // c, d and e, which the phone sets in two steps
    for note in [522, 586, 658] {
        assert!(heard.contains(&note), "{heard:?}");
    }
}

#[test]
fn snake_takes_turns() {
    let Some(mut phone) = phone(false) else { return };
    tap(&mut phone, "menu 8 menu menu");
    tap(&mut phone, "menu");
    let straight = phone.lcd().to_string();
    wait(&mut phone, 2000);
    assert_ne!(phone.lcd().to_string(), straight, "it moves");
    // around a corner into itself: it beeps and shakes only if it has died
    for key in ["2", "4", "8"] {
        phone.set_key(key, true);
        wait(&mut phone, 200);
        phone.set_key(key, false);
        wait(&mut phone, 500);
    }
    wait(&mut phone, 3000);
    let over = phone.lcd().to_string();
    wait(&mut phone, 2000);
    assert_eq!(phone.lcd().to_string(), over, "the game is over");
}

/// An alarm that fell due while the phone was off rings, and its clock went on.
#[test]
fn an_alarm_rings_after_a_restart() {
    let Some(mut phone) = phone(false) else { return };
    // Clock, Alarm clock, 12:36
    tap(&mut phone, "menu up up up menu menu 1 2 3 6 menu clear clear");
    let (flash, sim, clock) = (phone.flash(), phone.sim(), phone.clock());
    let mut again = Dct3Machine::new(Board::nhm6(), &flash);
    again.insert_fake_sim(sim.as_deref());
    again.set_clock(clock);
    again.advance_clock(120);
    again.set_outputs(true);
    wait(&mut again, 15_000);
    assert!(!pitches(&mut again).is_empty(), "{}", again.lcd());
    tap(&mut again, "clear");
    wait(&mut again, 3000);
    assert!(pitches(&mut again).len() < 50);
    wait(&mut again, 3000);
    assert!(pitches(&mut again).is_empty());
}

#[test]
fn it_charges_also_after_a_restored_snapshot() {
    let Some(mut image) = image("3330.fls") else { return };
    image.truncate(Board::nhm6().firmware_size());
    let mut phone = Dct3Machine::new(Board::nhm6(), &image);
    phone.insert_fake_sim(None);
    phone.set_battery(50);
    wait(&mut phone, 15_000);
    let standby = phone.lcd().to_string();
    let saved = phone.snapshot();
    assert_ne!(tap(&mut phone, "menu"), standby);
    drop(phone.restore(&saved).unwrap());
    assert_eq!(phone.lcd().to_string(), standby);
    let pictures = |phone: &mut Dct3Machine| (0..25).map(|_| {
        wait(phone, 200);
        phone.lcd().to_string()
    }).collect::<std::collections::HashSet<_>>().len();
    assert_eq!(pictures(&mut phone), 1);
    phone.set_charger(true);
    wait(&mut phone, 1500);
    assert_ne!(phone.lcd().to_string(), standby, "Charging");
    // longer than the 31 s after which it knows how much current it takes
    wait(&mut phone, 40_000);
    assert!(pictures(&mut phone) >= 4, "the bars run");
    phone.set_charger(false);
    wait(&mut phone, 30_000);
    assert_eq!((pictures(&mut phone), phone.lcd().to_string()), (1, standby));
}

#[test]
fn the_serial_port_tells_model_and_version() {
    let Some(mut phone) = phone(false) else { return };
    phone.plug_serial();
    // Gammu's `identify` request, as it goes on the wire
    let request = [0x1E, 0x00, 0x0C, 0xD1, 0x00, 0x07, 0x00, 0x01, 0x00, 0x03, 0x00, 0x01, 0x40, 0x00, 0x52, 0xD5];
    phone.serial_in(&request, phone.guest_time());
    wait(&mut phone, 3000);
    let answer = phone.serial_out(phone.guest_time());
    assert!(answer.windows(28).any(|part| part == b"V 04.50\n12-10-01\nNHM-6\n(c) N"), "{answer:02X?}");
}

/// The short press opens the profiles, the long one switches off.
#[test]
fn the_power_key_switches_off() {
    let Some(mut phone) = phone(false) else { return };
    let standby = phone.lcd().to_string();
    assert_ne!(tap(&mut phone, "end"), standby);
    tap(&mut phone, "clear");
    phone.set_key("end", true);
    wait(&mut phone, 2000);
    phone.set_key("end", false);
    wait(&mut phone, 8000);
    assert!(phone.powered_off());
}

/// The user can fill in a set of settings for Services by hand, and then the browser dials.
#[test]
fn services_dial_with_settings_typed_in() {
    let Some(mut phone) = phone(true) else { return };
    // Services, Settings, Connection settings, Set 1, Edit, Homepage
    tap(&mut phone, "menu up menu down down menu menu menu down menu menu");
    for letter in ["6 6", "3 3", "6", "8 8"] {
        for key in letter.split(' ') {
            phone.set_key(key, true);
            wait(&mut phone, 200);
            phone.set_key(key, false);
            wait(&mut phone, 250);
        }
        wait(&mut phone, 1500);
    }
    tap(&mut phone, "menu");
    wait(&mut phone, 2000);
    // Dial-up number 6368, and the next one, IP address 10.0.0.1
    for keys in ["down down down down menu 6 3 6 8 menu", "down menu 1 0 star 0 star 0 star 1 menu"] {
        tap(&mut phone, keys);
        wait(&mut phone, 2000);
    }
    // back, Activate, back, Home
    tap(&mut phone, "clear menu menu");
    wait(&mut phone, 2000);
    tap(&mut phone, "clear clear clear clear menu up menu menu");
    wait(&mut phone, 3000);
    assert_eq!(phone.with_cell(|cell| cell.take_call()), Some(Some(CallEvent::Dials("6368".into()))), "{}", phone.lcd());
}
