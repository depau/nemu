//! Two phones of one list find each other over Bluetooth and play Snake III.
//!
//! `cargo run --release -p nemu-host --example two <data folder> <firmware folder> [host|guest]`
//!
//! The data folder should be a new one. Without a third argument both phones run in this
//! process; otherwise only one does, and the other one in a second process at the same time.
//! The host's user pauses for 10 s during the game, so the guest has to wait.
//! Pictures go to the data folder.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nemu_host::{Key, Legacy, Phone, Phones, State};
use serde_json::{json, Value};

/// When, in millions of the phone's cycles since its reset; which key; or something else to do.
type Keys = [(u32, Key, &'static str)];
/// The phone can be used from about here on: it asks for the SIM card.
const FIRST: u32 = 1400;
const MODEL: &str = "RM-561";
const C: Key = Key::Centre;
/// The first press only switches a dark display on.
const WAKE: Key = Key::Digit(1);

fn picture(phone: &Phone, path: PathBuf) {
    let frame = phone.frame();
    let header = format!("P6\n# synthetic DRM key\n{} {}\n255\n", frame.size[0], frame.size[1]);
    std::fs::write(path, [header.as_bytes(), &frame.pixels].concat()).unwrap();
}

/// Press the keys at their times, in seconds since the phone can be used.
fn play(phone: Arc<Phone>, name: &str, keys: &Keys, data: &Path) {
    phone.start();
    while !phone.with_status(|s| s.state.awake()) {
        assert_ne!(phone.status().state, State::Crashed, "{:?}", phone.status());
        std::thread::sleep(Duration::from_millis(10));
    }
    let begin = Instant::now();
    let (mut shown, mut n) = (None, 0);
    let mut until = |time: f64| loop {
        let s = phone.status();
        let now = (s.state, s.bluetooth, s.in_range.clone(), s.waiting.clone());
        if shown.as_ref() != Some(&now) {
            println!("{:5.1} s  {name}: {:?}, Bluetooth {}, {:?}, {:?}", begin.elapsed().as_secs_f64(), s.state, s.bluetooth, s.in_range, s.waiting);
            shown = Some(now);
        }
        if begin.elapsed().as_secs_f64() >= time {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let seconds = |at: u32| f64::from(at - FIRST) / 235.0;
    for &(at, key, what) in keys {
        let at = seconds(at);
        until(at);
        picture(&phone, data.join(format!("{name}-{n:02}.ppm")));
        n += 1;
        match what {
            "pause" => phone.pause(true),
            "resume" => phone.pause(false),
            _ => {
                phone.key(key, true);
                until(at + 0.1);
                phone.key(key, false);
            }
        }
    }
    until(seconds(keys.last().unwrap().0) + 5.0);
    picture(&phone, data.join(format!("{name}-end.ppm")));
    println!("{name}: {:?}", phone.status());
}

/// To the list of games, then Snake III > New game.
const GAMES: &Keys = &[
    (1500, C, ""),
    (4800, C, ""),
    (6000, C, ""),
    (6200, Key::Down, ""),
    (6400, Key::Down, ""),
    (6600, C, ""),
    (7000, C, ""),
    (7500, Key::Down, ""),
    (7700, Key::Down, ""),
    (7900, C, ""),
    (8600, C, ""),
    (9100, C, ""),
];
/// Classic, 2 players, and yes to Bluetooth; later it accepts the guest.
const HOST: &Keys = &[
    (9500, C, ""),
    (9900, Key::Down, ""),
    (10_200, C, ""),
    (10_800, C, ""),
    (11_800, C, ""),
    (12_600, C, ""),
    (20_300, WAKE, ""),
    (20_800, C, ""),
    (23_500, C, "pause"),
    (25_850, C, "resume"),
    (27_000, Key::Up, ""),
];
const GUEST: &Keys = &[
    (9500, Key::Up, ""),
    (9900, C, ""),
    (10_800, C, ""),
    (11_800, C, ""),
    (17_500, WAKE, ""),
    (18_000, C, ""),
    (18_500, C, ""),
    (19_500, C, ""),
    (27_000, Key::Down, ""),
];

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let data = PathBuf::from(args.next().expect("a data folder"));
    let firmware = PathBuf::from(args.next().expect("a firmware folder"));
    let only = args.next();
    let phones = Phones::new(&data, None, Legacy::default())?;
    let files = ["mcusw", "ppm_mh", "image_mh_blac"].map(|e| firmware.join(format!("rm561__09.98.{e}")));
    print!("{}", phones.install_firmware(MODEL, &files, false)?);
    let mut threads = Vec::new();
    for (name, keys) in [("host", HOST), ("guest", GUEST)] {
        if only.as_ref().is_some_and(|o| o != name) {
            continue;
        }
        let id = phones.add(MODEL, name, "")?;
        let Value::Object(no_sim) = json!({"fakeSim": false}) else { unreachable!() };
        phones.change(&id, &no_sim)?;
        let phone = phones.phone(phones.open(&id)?).expect("it is open");
        let (keys, data) = ([GAMES, keys].concat(), data.clone());
        threads.push(std::thread::spawn(move || play(phone, name, &keys, &data)));
    }
    threads.into_iter().for_each(|t| t.join().unwrap());
    Ok(())
}
