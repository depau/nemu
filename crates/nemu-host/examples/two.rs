//! Two phones play Snake III, pair, or send a file or a composed tune over Bluetooth.
//!
//! `cargo run --release -p nemu-host --example two <data folder> <firmware folder> snake|pair|file|tune [host|guest [link file]]`
//!
//! The data folder should be a new one. Without a fourth argument both phones run in this
//! process; otherwise only one does, and the other one in a second process at the same time.
//! With a link file they are two devices, each with a data folder of its own: the host shows a
//! code, the guest finds its link in the file and uses it, and both users agree. `two.sh` does that
//! in two networks of their own.
//!
//! With `ADAPTER=<id>` a phone that is alone uses this USB adapter, and `ADAPTER=list` shows which there are.
//! **Set `NEMU_ADAPTER_ONLY` to the address of the other end, too:** a search for a game or a file
//! contacts every device nearby otherwise.
//!
//! In the game the host's user pauses for 10 s, so the guest has to wait. Pictures go to the data folder.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nemu_host::{Key, Legacy, Phone, Phones, State};
use nemu_group::Key as GroupKey;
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
        let now = (s.state, s.bluetooth, s.in_range.clone(), s.waiting.clone(), s.adapter.clone());
        if shown.as_ref() != Some(&now) {
            println!("{:5.1} s  {name}: {:?}, Bluetooth {}, {:?}, {:?}, {:?}", begin.elapsed().as_secs_f64(), s.state, s.bluetooth, s.in_range, s.waiting, s.adapter);
            shown = Some(now);
        }
        if begin.elapsed().as_secs_f64() >= time {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    // Allow slow starts and menu transitions on a busy computer, but do not double Bluetooth's
    // waits: the applications give up if the other player does not answer in time.
    let seconds = |at: u32| f64::from(at.min(12_600) - FIRST) / 117.5 + f64::from(at.saturating_sub(12_600)) / 235.0;
    // so much later than planned
    let mut late = 0.0;
    for &(at, key, what) in keys {
        let at = seconds(at) + late;
        until(at);
        if what == "connected" {
            // the phones did not start at the same instant; this one waits for the other's call
            while !phone.with_status(|s| s.in_range.iter().any(|p| p.connected) || s.adapter.as_ref().is_some_and(|a| a.links > 0)) && begin.elapsed().as_secs_f64() < at + 60.0 {
                until(begin.elapsed().as_secs_f64() + 0.1);
            }
            late += (begin.elapsed().as_secs_f64() - at).max(0.0);
            continue;
        }
        picture(&phone, data.join(format!("{name}-{n:02}.ppm")));
        n += 1;
        match what {
            // how fluent the game is
            "count" => {
                let before = phone.status().pictures;
                until(at + 4.0);
                println!("{name}: {} pictures a second", (phone.status().pictures - before) / 4);
            }
            "pause" => phone.pause(true),
            "resume" => phone.pause(false),
            _ => {
                phone.key(key, true);
                until(at + 0.5);
                phone.key(key, false);
            }
        }
    }
    until(seconds(keys.last().unwrap().0) + late + 15.0);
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
    (23_200, C, "count"),
    (24_300, C, "pause"),
    (26_650, C, "resume"),
    (27_800, Key::Up, ""),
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
    (23_200, C, "count"),
    (27_800, Key::Down, ""),
];

/// Settings > Connectivity > Bluetooth > On, visible.
const BLUETOOTH_ON: &Keys = &[
    (1500, C, ""),
    (4800, C, ""),
    (6000, C, ""),
    (6300, Key::Down, ""),
    (6450, Key::Left, ""),
    (6600, C, ""),
    (7000, Key::Down, ""),
    (7150, Key::Down, ""),
    (7300, Key::Down, ""),
    (7450, Key::Down, ""),
    (7600, Key::Down, ""),
    (7750, Key::Down, ""),
    (7900, Key::Down, ""),
    (8050, Key::Down, ""),
    (8250, C, ""),
    (8600, C, ""),
    (9000, C, ""),
    (9400, Key::Up, ""),
    (9600, C, ""),
    (10_500, C, ""),
];
/// The host is at its home screen: only there it says what it has received.
const PAIR_HOST: &Keys = &[
    (11_600, Key::End, ""),
    (19_000, C, "connected"),
    (20_300, C, ""),
    (20_900, Key::Digit(1), ""),
    (21_100, Key::Digit(2), ""),
    (21_300, Key::Digit(3), ""),
    (21_500, Key::Digit(4), ""),
    (21_800, C, ""),
];
/// Paired devices > Add new device, and the same passcode.
const PAIR_GUEST: &Keys = &[
    (11_600, Key::Down, ""),
    (11_800, Key::Down, ""),
    (12_000, C, ""),
    (13_200, C, ""),
    (16_400, Key::Digit(1), ""),
    (16_800, C, ""),
    (18_000, Key::Digit(1), ""),
    (18_200, Key::Digit(2), ""),
    (18_400, Key::Digit(3), ""),
    (18_600, Key::Digit(4), ""),
    (19_000, C, ""),
];
const FILE_HOST: &Keys = &[
    (1500, C, ""),
    (4800, C, ""),
    (6000, C, ""),
    (6300, Key::Down, ""),
    (6450, Key::Left, ""),
    (6600, C, ""),
    (7000, Key::Down, ""),
    (7150, Key::Down, ""),
    (7300, Key::Down, ""),
    (7450, Key::Down, ""),
    (7600, Key::Down, ""),
    (7750, Key::Down, ""),
    (7900, Key::Down, ""),
    (8050, Key::Down, ""),
    (8250, C, ""),
    (8600, C, ""),
    (9000, C, ""),
    (9400, Key::Up, ""),
    (9600, C, ""),
    (10_500, C, ""),
    (11_600, Key::End, ""),
    (15_500, C, "connected"),
    (18_400, C, ""),
    (23_400, C, ""),
    (24_900, C, ""),
];
/// Gallery > Tones > Alert tones, the first one, Send > Via Bluetooth.
const FILE_GUEST: &Keys = &[
    (1500, C, ""),
    (4800, C, ""),
    (5600, C, ""),
    (6000, Key::Right, ""),
    (6200, C, ""),
    (6900, Key::Down, ""),
    (7200, Key::Down, ""),
    (7500, Key::Down, ""),
    (7800, Key::Down, ""),
    (8100, Key::Down, ""),
    (8500, C, ""),
    (9100, Key::Down, ""),
    (9400, Key::Down, ""),
    (9800, C, ""),
    (10_500, Key::SoftLeft, ""),
    (11_000, Key::Down, ""),
    (11_300, Key::Down, ""),
    (11_600, Key::Down, ""),
    (11_900, C, ""),
    (12_500, Key::Up, ""),
    (13_400, C, ""),
    (16_800, C, ""),
    (22_100, Key::Digit(1), ""),
];

/// The 3310 composes a tune and sends it to the 2700 classic of the other device.
fn tune(data: &Path, firmware: &Path, only: &Option<String>, link: Option<&Path>) -> Result<(), String> {
    /// A phone that runs, until its `Phones` is given back.
    fn begin(phones: Phones, firmware: &Path, model: &str, name: &str) -> Result<(Phones, i64, String, Arc<Phone>), String> {
        let added = phones.add_firmware(&[firmware.to_owned()])?;
        added.problems.iter().for_each(|p| println!("{p}"));
        let id = phones.add(model, None, None, name, "")?;
        let handle = phones.open(&id)?;
        let phone = phones.phone(handle).expect("it is open");
        phone.start();
        while !phone.with_status(|s| s.state.awake()) {
            assert_ne!(phone.status().state, State::Crashed, "{:?}", phone.status());
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok((phones, handle, id, phone))
    }

    /// Says its number, then waits for the tune.
    fn host(phones: Phones, firmware: &Path, data: &Path, exchange: &Path) -> Result<(), String> {
        let (phones, handle, id, _) = begin(phones, firmware, "RM-561", "host")?;
        let number = loop {
            let number = phones.list().as_array().unwrap().iter().find(|p| p["id"] == *id).unwrap()["number"].as_str().unwrap().to_owned();
            if !number.is_empty() {
                break number;
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        let part = exchange.with_extension("part");
        std::fs::write(&part, number).and_then(|()| std::fs::rename(&part, exchange)).map_err(|e| e.to_string())?;
        let box_of = data.join("phones").join(&id).join("mail");
        let begin = Instant::now();
        let mut parts = 0;
        while begin.elapsed() < Duration::from_secs(180) {
            let files: Vec<_> = std::fs::read_dir(&box_of).into_iter().flatten().flatten().map(|e| e.path()).collect();
            parts = files.len();
            if parts > 0 {
                let message: Value = serde_json::from_slice(&std::fs::read(&files[0]).map_err(|e| e.to_string())?).unwrap_or_default();
                println!("host got: {}", message["data"].as_str().unwrap_or_default());
                assert!(message["header"] == true && message["data"].as_str().unwrap_or_default().contains("1581"), "not a tune: {message}");
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        phones.close(handle, false)?;
        (parts > 0).then_some(()).ok_or_else(|| "no tune arrived".to_string())
    }

    /// Composes a tune and sends it to the number in `exchange`.
    fn guest(phones: Phones, firmware: &Path, data: &Path, exchange: &Path) -> Result<(), String> {
        let (phones, handle, _, phone) = begin(phones, firmware, "NHM-5", "guest")?;
        while !exchange.exists() {
            std::thread::sleep(Duration::from_millis(100));
        }
        let number = std::fs::read_to_string(exchange).map_err(|e| e.to_string())?;
        std::thread::sleep(Duration::from_secs(15));
        let tap = |key: Key| {
            phone.key(key, true);
            std::thread::sleep(Duration::from_millis(200));
            phone.key(key, false);
            std::thread::sleep(Duration::from_millis(1300));
        };
        for key in [Key::Menu, Key::Digit(5), Key::Digit(4), Key::Menu, Key::Digit(1), Key::Digit(1), Key::Digit(5), Key::Digit(5), Key::Digit(6), Key::Digit(6), Key::Digit(5), Key::Menu, Key::Down, Key::Down, Key::Down, Key::Menu] {
            tap(key);
        }
        tap(Key::Digit(2));
        tap(Key::Menu);
        for digit in number.trim().bytes() {
            tap(Key::Digit(digit - b'0'));
        }
        tap(Key::Menu);
        std::thread::sleep(Duration::from_secs(5));
        picture(&phone, data.join("guest-end.ppm"));
        phones.close(handle, false)
    }

    let new = |data: &Path| Phones::new(data, None, None, Legacy::default());
    match (only.as_deref(), link) {
        (None, _) => {
            let (here, there) = (data.join("host"), data.join("guest"));
            std::fs::create_dir_all(&there).map_err(|e| e.to_string())?;
            let key = GroupKey::load_or_create(&here.join("range.key")).map_err(|e| e.to_string())?;
            key.save(&there.join("range.key")).map_err(|e| e.to_string())?;
            let exchange = data.join("tune.number");
            let to_guest = exchange.clone();
            let (firmware, for_guest) = (firmware.to_owned(), firmware.to_owned());
            let host = std::thread::spawn(move || host(new(&here)?, &firmware, &here, &exchange));
            let guest = std::thread::spawn(move || guest(new(&there)?, &for_guest, &there, &to_guest));
            host.join().map_err(|_| "the host thread panicked")??;
            guest.join().map_err(|_| "the guest thread panicked")??;
            Ok(())
        }
        (Some("host"), Some(link)) => {
            let phones = new(data)?;
            add_device(&phones, true, link)?;
            host(phones, firmware, data, &link.with_extension("number"))
        }
        (Some("guest"), Some(link)) => {
            let phones = new(data)?;
            add_device(&phones, false, link)?;
            guest(phones, firmware, data, &link.with_extension("number"))
        }
        _ => Err("tune needs host or guest and a link file".into()),
    }
}

/// Two devices share a range: both users see the same number, and say so.
fn add_device(phones: &Phones, shows: bool, file: &Path) -> Result<(), String> {
    let sharing = phones.sharing();
    // a VPN must be allowed first; the other networks count as allowed by this
    for network in sharing.list()?["networks"].as_array().unwrap().iter().filter(|n| n["kind"] == "vpn") {
        sharing.allow(network["address"].as_str().unwrap(), true)?;
    }
    if shows {
        sharing.show_code()?;
        let link = sharing.exchange_state().unwrap()["link"].as_str().unwrap().to_owned();
        std::fs::write(file.with_extension("part"), link).and_then(|()| std::fs::rename(file.with_extension("part"), file)).unwrap();
    } else {
        while !file.exists() {
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(sharing.use_code(&std::fs::read_to_string(file).unwrap())?, "a link");
    }
    let mut shown = None;
    loop {
        let state = sharing.exchange_state().unwrap();
        if shown.as_ref() != Some(&state["state"]) {
            println!("  {}: {state}", if shows { "host" } else { "guest" });
            shown = Some(state["state"].clone());
        }
        match state["state"].as_str().unwrap() {
            "met" => sharing.answer(true),
            "waiting" | "agreed" => {}
            "added" => return Ok(()),
            end => return Err(format!("the devices do not share a range: {end}")),
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn main() -> Result<(), String> {
    let adapter = std::env::var("ADAPTER").ok();
    if adapter.as_deref() == Some("list") {
        nemu_host::adapters().iter().for_each(|a| println!("{a:?}"));
        return Ok(());
    }
    let mut args = std::env::args().skip(1);
    let data = PathBuf::from(args.next().expect("a data folder"));
    let firmware = PathBuf::from(args.next().expect("a firmware folder"));
    let game = args.next().expect("snake, pair, file or tune");
    let (only, link) = (args.next(), args.next());
    if game == "tune" {
        return tune(&data, &firmware, &only, link.as_deref().map(Path::new));
    }
    let games: [(&str, [&Keys; 2]); 2] = match &*game {
        "snake" => [("host", [GAMES, HOST]), ("guest", [GAMES, GUEST])],
        "pair" => [("host", [BLUETOOTH_ON, PAIR_HOST]), ("guest", [BLUETOOTH_ON, PAIR_GUEST])],
        "file" => [("host", [&[], FILE_HOST]), ("guest", [&[], FILE_GUEST])],
        _ => return Err("snake, pair, file or tune".into()),
    };
    let phones = Phones::new(&data, None, None, Legacy::default())?;
    let added = phones.add_firmware(&[firmware])?;
    added.problems.iter().for_each(|p| println!("{p}"));
    let mut threads = Vec::new();
    if let (Some(only), Some(link)) = (&only, link) {
        add_device(&phones, only == "host", Path::new(&link))?;
    }
    for (name, keys) in games {
        if only.as_ref().is_some_and(|o| o != name) {
            continue;
        }
        let id = phones.add(MODEL, None, None, name, "")?;
        let Value::Object(no_sim) = json!({"fakeSim": false}) else { unreachable!() };
        phones.change(&id, &no_sim)?;
        if let Some(adapter) = &adapter {
            phones.change(&id, json!({"adapter": adapter}).as_object().unwrap())?;
        }
        let phone = phones.phone(phones.open(&id)?).expect("it is open");
        let (keys, data) = (keys.concat(), data.clone());
        threads.push(std::thread::spawn(move || play(phone, name, &keys, &data)));
    }
    threads.into_iter().for_each(|t| t.join().unwrap());
    Ok(())
}
