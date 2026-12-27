//! Two RM-561 phones play a game, pair, or send a file over Bluetooth.
//!
//! `cargo run --release --example nemu-two-rm561 snake|rally|pair|file [path/to/rm561__09.98.mcusw [icount limit [host|guest|replay-host|replay-guest]]]`
//!
//! Each phone has a thread. They wait for each other after every slice of guest time to
//! exchange the messages of their controllers, so every run is the same.
//!
//! With `host` or `guest` this process runs only that phone, at the speed of a real one from
//! [`Game::meet`] on, and finds the other one through the group whose key is `target/group.key`.
//! Run the other one at the same time. It records what its Bluetooth controller said, in
//! `target/rm561-<phone>.bluetooth`; `replay-host` and `replay-guest` run that phone alone with
//! it, and end in the same state.
//!
//! The phones are new ones, and they are not saved. The game asks for Bluetooth itself.
//!
//! Frames go to `target/rm561-<phone>-<name>.ppm`, one for each named key.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use nemu_bluetooth::{Air, State};
use nemu_group::{Key as GroupKey, Names, Participant};
use nemu_family_rap::{bluetooth::Input, bootinfo::RM561_RAM, identity::Identity, keypad::Key, lcd, nor_from_fpsx, RapMachine, CPU_HZ};
use nemu_firmware::load_fpsx;

const FIRMWARE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../firmware/rm561/files/Nokia 2700 (RM-561) 9.98/RM-561/rm561__09.98.mcusw"
);
const TARGET: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target");
/// Instructions between two looks at the messages, 0.4 ms.
const SLICE: usize = 100_000;
/// Between two looks at the others while the phone waits.
const PATIENCE: Duration = Duration::from_millis(10);
/// A press of 100 ms.
const KEY_HOLD: u64 = 23_500_000;

type Keys = [(u64, Key, &'static str)];

/// From the first start of a phone to its list of games.
const GAMES: &Keys = &[
    (1_500_000_000, Key::CENTRE, "no-sim"),
    (4_800_000_000, Key::CENTRE, "first-date-time"),
    (6_000_000_000, Key::CENTRE, "home"),
    (6_200_000_000, Key::DOWN, "menu"),
    (6_400_000_000, Key::DOWN, ""),
    (6_600_000_000, Key::CENTRE, "apps"),
    (7_000_000_000, Key::CENTRE, "applications"),
    (7_500_000_000, Key::DOWN, "games"),
];
/// A digit only switches the display's light on. The host starts a game, and accepts the guest when the phone asks.
const SNAKE_HOST: &Keys = &[
    (7_700_000_000, Key::DOWN, ""),
    (7_900_000_000, Key::CENTRE, "snake"),
    (8_600_000_000, Key::CENTRE, "splash"),
    (9_100_000_000, Key::CENTRE, "snake-menu"),
    (9_500_000_000, Key::CENTRE, "new-game"),
    (9_900_000_000, Key::DOWN, "type"),
    (10_200_000_000, Key::CENTRE, "players"),
    (10_800_000_000, Key::CENTRE, "switch-on"),
    (11_800_000_000, Key::CENTRE, "name"),
    (12_600_000_000, Key::CENTRE, "visible"),
    (16_000_000_000, Key::digit(1), "waiting"),
    (20_800_000_000, Key::CENTRE, "connect-with"),
    (22_500_000_000, Key::digit(1), "joined"),
    (24_000_000_000, Key::UP, "play"),
    (25_000_000_000, Key::LEFT, "up"),
];
const SNAKE_GUEST: &Keys = &[
    (7_700_000_000, Key::DOWN, ""),
    (7_900_000_000, Key::CENTRE, "snake"),
    (8_600_000_000, Key::CENTRE, "splash"),
    (9_100_000_000, Key::CENTRE, "snake-menu"),
    (9_500_000_000, Key::UP, "new-game"),
    (9_900_000_000, Key::CENTRE, "join"),
    (10_800_000_000, Key::CENTRE, "switch-on"),
    (11_800_000_000, Key::CENTRE, "visible"),
    (15_000_000_000, Key::digit(1), "searching"),
    (18_000_000_000, Key::CENTRE, "found"),
    (18_500_000_000, Key::CENTRE, "open-games"),
    (19_500_000_000, Key::CENTRE, "name"),
    (24_000_000_000, Key::DOWN, "play"),
    (25_000_000_000, Key::RIGHT, "down"),
];
const SNAKE: Game = Game { before: GAMES, host: SNAKE_HOST, guest: SNAKE_GUEST, meet: 12_400_000_000, end: 26_500_000_000 };
const RALLY_HOST: &Keys = &[
    (7_700_000_000, Key::CENTRE, "rally"),
    (9_800_000_000, Key::CENTRE, "rally-menu"),
    (10_700_000_000, Key::DOWN, ""),
    (11_000_000_000, Key::DOWN, ""),
    (11_300_000_000, Key::CENTRE, "multiplayer"),
    (12_300_000_000, Key::CENTRE, "start-game"),
    (13_300_000_000, Key::CENTRE, "switch-on"),
    (14_300_000_000, Key::CENTRE, "visible"),
    (20_500_000_000, Key::CENTRE, "connect-with"),
    (22_500_000_000, Key::CENTRE, "car"),
    (24_000_000_000, Key::CENTRE, "track"),
    (31_000_000_000, Key::digit(1), "race"),
    (33_000_000_000, Key::digit(1), "race-later"),
];
const RALLY_GUEST: &Keys = &[
    (7_700_000_000, Key::CENTRE, "rally"),
    (9_800_000_000, Key::CENTRE, "rally-menu"),
    (10_700_000_000, Key::DOWN, ""),
    (11_000_000_000, Key::DOWN, ""),
    (11_300_000_000, Key::CENTRE, "multiplayer"),
    (12_300_000_000, Key::DOWN, "join-game"),
    (12_800_000_000, Key::CENTRE, ""),
    (13_800_000_000, Key::CENTRE, "switch-on"),
    (14_800_000_000, Key::CENTRE, "visible"),
    (18_500_000_000, Key::CENTRE, "select-device"),
    (25_500_000_000, Key::CENTRE, "car"),
    (31_000_000_000, Key::digit(1), "race"),
    (33_000_000_000, Key::SOFT_RIGHT, "race-later"),
];
const RALLY: Game = Game { before: GAMES, host: RALLY_HOST, guest: RALLY_GUEST, meet: 15_400_000_000, end: 36_000_000_000 };

/// What one phone tells the other after each slice.
type Messages = (State, Vec<Air>);

/// The end key. It is not in the matrix, so this is a name for [`Phone::run`] only.
const END: Key = Key(100);
/// Settings > Connectivity > Bluetooth > On, visible.
const BLUETOOTH_ON: &Keys = &[
    (1_500_000_000, Key::CENTRE, ""),
    (4_800_000_000, Key::CENTRE, ""),
    (6_000_000_000, Key::CENTRE, ""),
    (6_300_000_000, Key::DOWN, ""),
    (6_450_000_000, Key::LEFT, ""),
    (6_600_000_000, Key::CENTRE, ""),
    (7_000_000_000, Key::DOWN, ""),
    (7_150_000_000, Key::DOWN, ""),
    (7_300_000_000, Key::DOWN, ""),
    (7_450_000_000, Key::DOWN, ""),
    (7_600_000_000, Key::DOWN, ""),
    (7_750_000_000, Key::DOWN, ""),
    (7_900_000_000, Key::DOWN, ""),
    (8_050_000_000, Key::DOWN, ""),
    (8_250_000_000, Key::CENTRE, ""),
    (8_600_000_000, Key::CENTRE, ""),
    (9_000_000_000, Key::CENTRE, ""),
    (9_400_000_000, Key::UP, ""),
    (9_600_000_000, Key::CENTRE, ""),
    (10_500_000_000, Key::CENTRE, ""),
];
/// The host is at its home screen: only there it says what it has received.
const PAIR_HOST: &Keys = &[
    (11_600_000_000, END, ""),
    (20_300_000_000, Key::CENTRE, "accept-pairing"),
    (20_900_000_000, Key::digit(1), "passcode"),
    (21_100_000_000, Key::digit(2), ""),
    (21_300_000_000, Key::digit(3), ""),
    (21_500_000_000, Key::digit(4), ""),
    (21_800_000_000, Key::CENTRE, ""),
];
/// Paired devices > Add new device, and the same passcode.
const PAIR_GUEST: &Keys = &[
    (11_600_000_000, Key::DOWN, ""),
    (11_800_000_000, Key::DOWN, ""),
    (12_000_000_000, Key::CENTRE, "paired-devices"),
    (13_200_000_000, Key::CENTRE, ""),
    (16_400_000_000, Key::digit(1), ""),
    (16_800_000_000, Key::CENTRE, "devices-found"),
    (18_000_000_000, Key::digit(1), "passcode"),
    (18_200_000_000, Key::digit(2), ""),
    (18_400_000_000, Key::digit(3), ""),
    (18_600_000_000, Key::digit(4), ""),
    (19_000_000_000, Key::CENTRE, ""),
];
const PAIR: Game =
    Game { before: BLUETOOTH_ON, host: PAIR_HOST, guest: PAIR_GUEST, meet: 12_400_000_000, end: 23_500_000_000 };
const FILE_HOST: &Keys = &[
    (1_500_000_000, Key::CENTRE, ""),
    (4_800_000_000, Key::CENTRE, ""),
    (6_000_000_000, Key::CENTRE, ""),
    (6_300_000_000, Key::DOWN, ""),
    (6_450_000_000, Key::LEFT, ""),
    (6_600_000_000, Key::CENTRE, ""),
    (7_000_000_000, Key::DOWN, ""),
    (7_150_000_000, Key::DOWN, ""),
    (7_300_000_000, Key::DOWN, ""),
    (7_450_000_000, Key::DOWN, ""),
    (7_600_000_000, Key::DOWN, ""),
    (7_750_000_000, Key::DOWN, ""),
    (7_900_000_000, Key::DOWN, ""),
    (8_050_000_000, Key::DOWN, ""),
    (8_250_000_000, Key::CENTRE, ""),
    (8_600_000_000, Key::CENTRE, ""),
    (9_000_000_000, Key::CENTRE, ""),
    (9_400_000_000, Key::UP, ""),
    (9_600_000_000, Key::CENTRE, ""),
    (10_500_000_000, Key::CENTRE, ""),
    (11_600_000_000, END, ""),
    (18_000_000_000, Key::CENTRE, "receive-from"),
    (23_000_000_000, Key::CENTRE, "received"),
    (24_500_000_000, Key::CENTRE, "received-files"),
];
/// Gallery > Tones > Alert tones, the first one, Send > Via Bluetooth.
const FILE_GUEST: &Keys = &[
    (1_500_000_000, Key::CENTRE, ""),
    (4_800_000_000, Key::CENTRE, ""),
    (5_600_000_000, Key::CENTRE, ""),
    (6_000_000_000, Key::RIGHT, ""),
    (6_200_000_000, Key::CENTRE, ""),
    (6_700_000_000, Key::DOWN, ""),
    (6_850_000_000, Key::DOWN, ""),
    (7_000_000_000, Key::DOWN, ""),
    (7_150_000_000, Key::DOWN, ""),
    (7_500_000_000, Key::DOWN, ""),
    (7_800_000_000, Key::CENTRE, ""),
    (8_300_000_000, Key::DOWN, ""),
    (8_450_000_000, Key::DOWN, ""),
    (8_700_000_000, Key::CENTRE, ""),
    (9_300_000_000, Key::SOFT_LEFT, "tones"),
    (9_800_000_000, Key::DOWN, ""),
    (9_950_000_000, Key::DOWN, ""),
    (10_100_000_000, Key::DOWN, ""),
    (10_300_000_000, Key::CENTRE, "options"),
    (10_900_000_000, Key::UP, ""),
    (11_800_000_000, Key::CENTRE, "send"),
    (15_200_000_000, Key::CENTRE, "devices-found"),
    (20_500_000_000, Key::digit(1), "sent"),
];
const FILE: Game =
    Game { before: &[], host: FILE_HOST, guest: FILE_GUEST, meet: 12_400_000_000, end: 26_000_000_000 };

struct Game {
    /// What both do first.
    before: &'static Keys,
    host: &'static Keys,
    guest: &'static Keys,
    /// By then both phones have switched Bluetooth on. The guest has just begun to search.
    meet: u64,
    end: u64,
}

impl Game {
    fn keys(&self, name: &str) -> Vec<(u64, Key, &'static str)> {
        [self.before, if name == "host" { self.host } else { self.guest }].concat()
    }
}

struct Phone {
    name: String,
    machine: RapMachine,
    /// Last one first.
    keys: Vec<(u64, Key, Option<&'static str>)>,
}

/// A new phone. The other files of the firmware lie beside the first one.
fn start(firmware: &Path) -> Result<RapMachine, String> {
    let load = |extension: &str| {
        let path = firmware.with_extension(extension);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        load_fpsx(&bytes).map_err(|e| format!("{}: {e}", path.display()))
    };
    let files = [load("mcusw")?, load("ppm_mh")?, load("image_mh_blac")?];
    let mut machine = RapMachine::rm561(nor_from_fpsx(&files).map_err(|e| e.to_string())?);
    // The boot needs a DRM key; this is nemu's own (docs/architecture.md, decision 5).
    machine.synthetic_drm_key = true;
    machine.cpu.idle_skip = true;
    Ok(machine)
}

fn save_frame(m: &RapMachine, name: &str) {
    let header = format!("P6\n# synthetic DRM key\n{} {}\n255\n", lcd::WIDTH, lcd::HEIGHT);
    let path = format!("{TARGET}/rm561-{name}.ppm");
    if let Err(e) = std::fs::write(&path, [header.as_bytes(), &m.lcd.lock().unwrap().frame].concat()) {
        eprintln!("warning: cannot write {path}: {e}");
    }
}

/// Display, flash, memory and time in one number.
fn state_hash(m: &mut RapMachine) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    (m.pc(), m.cpu.icount, m.irq_count).hash(&mut h);
    m.lcd.lock().unwrap().frame.hash(&mut h);
    m.flash().hash(&mut h);
    for (base, size) in RM561_RAM {
        let mut bytes = vec![0; size as usize];
        m.cpu.bus_mut().read_block(base, &mut bytes).expect("RAM is mapped");
        bytes.hash(&mut h);
    }
    h.finish()
}

impl Phone {
    fn new(name: &str, firmware: &Path, keys: &Keys) -> Result<Self, String> {
        let identity = format!("nemu {name:>5} phones").into_bytes().try_into().expect("17 bytes");
        let mut machine = start(firmware)?;
        machine.set_identity(Identity::from_random(identity));
        machine.set_random_seed(*b"two nemu phones, never random!!!");
        let press = |&(at, key, screen): &_| [(at, key, Some(screen)), (at + KEY_HOLD, key, None)];
        let mut keys: Vec<_> = keys.iter().flat_map(press).collect();
        keys.reverse();
        Ok(Phone { name: name.into(), machine, keys })
    }

    /// Run until `end`, and call `exchange` after each slice.
    fn run(&mut self, end: u64, mut exchange: impl FnMut(&RapMachine) -> Result<(), String>) -> Result<(), String> {
        for until in (0..=end).step_by(SLICE) {
            while let Some((_, key, screen)) = self.keys.pop_if(|k| k.0 <= self.machine.cpu.icount) {
                if let Some(screen) = screen.filter(|s| !s.is_empty()) {
                    save_frame(&self.machine, &format!("{}-{screen}", self.name));
                }
                match key {
                    END => self.machine.set_power_key(screen.is_some()),
                    _ => self.machine.set_key(key, screen.is_some()),
                }
            }
            // a slice ends a bit late, at a different point for each phone
            let left = until.saturating_sub(self.machine.cpu.icount);
            self.machine.run(left as usize).map_err(|e| format!("{}: {e:?}", self.name))?;
            exchange(&self.machine)?;
        }
        save_frame(&self.machine, &format!("{}-frame", self.name));
        println!("{}: state hash {:016x}", self.name, state_hash(&mut self.machine));
        Ok(())
    }
}

/// Exchange messages with the phone at the other ends of the channels.
fn exchange(machine: &RapMachine, to: &Sender<Messages>, from: &Receiver<Messages>) -> Option<()> {
    machine.with_bluetooth(|c, now| {
        let messages = std::iter::from_fn(|| c.to_air()).map(|(_, m)| m).collect();
        // an error means that the other phone has stopped with one
        to.send((c.state(), messages)).ok()?;
        let (state, messages) = from.recv().ok()?;
        let peer = state.address;
        // the chip has no address until the firmware has started it
        if peer != [0; 6] {
            c.in_range(state);
        }
        messages.into_iter().for_each(|m| c.from_air(now, peer, m));
        Some(())
    })
}

/// Run both phones in this process.
fn both(firmware: &Path, game: &Game, end: u64) -> Result<(), String> {
    let keys = ["host", "guest"].map(|name| (name, game.keys(name)));
    let (to_guest, from_host) = channel();
    let (to_host, from_guest) = channel();
    let ends = [(to_guest, from_guest), (to_host, from_host)];
    std::thread::scope(|scope| {
        let threads: Vec<_> = keys
            .into_iter()
            .zip(ends)
            .map(|((name, keys), (to, from))| {
                scope.spawn(move || {
                    let stopped = || format!("{name}: the other phone has stopped");
                    Phone::new(name, firmware, &keys)?.run(end, |m| exchange(m, &to, &from).ok_or_else(stopped))
                })
            })
            .collect();
        threads.into_iter().try_for_each(|t| t.join().expect("no panic"))
    })
}

/// Run one phone, with the other one in another process.
fn one(firmware: &Path, game: &Game, end: u64, name: &str) -> Result<(), String> {
    let path = Path::new(TARGET).join("group.key");
    let key = GroupKey::load_or_create(&path);
    let mut group = Participant::new(
        key.map_err(|e| format!("{}: {e}", path.display()))?,
        Names { phone: name.into(), ..Default::default() },
    );
    let mut phone = Phone::new(name, firmware, &game.keys(name))?;
    phone.machine.record_bluetooth();
    let (mut met, mut paced) = (false, None);
    phone.run(end, |m| {
        let mut step = || m.with_bluetooth(|c, now| group.step(c, now));
        step();
        if m.cpu.icount < game.meet {
            return Ok(());
        }
        if !met {
            println!("{name}: waiting for the other phone");
            while m.with_bluetooth(|c, _| group.members(c).next().is_none()) {
                std::thread::sleep(PATIENCE);
                m.with_bluetooth(|c, now| group.step(c, now));
            }
            println!("{name}: found the other phone");
            met = true;
        }
        while let Some(waiting) = m.with_bluetooth(|c, _| group.waiting_for(c).map(|w| format!("{w:?}"))) {
            if paced.take().is_some() {
                println!("{name}: {waiting}");
            }
            std::thread::sleep(PATIENCE);
            m.with_bluetooth(|c, now| group.step(c, now));
        }
        let due = |(begin, time)| begin + Duration::from_secs_f64((m.guest_time() - time) as f64 / CPU_HZ as f64);
        let now = Instant::now();
        // after a pause the lost time is not made up for
        if paced.is_none_or(|p| now > due(p) + Duration::from_millis(100)) {
            paced = Some((now, m.guest_time()));
        }
        std::thread::sleep(due(paced.unwrap()).saturating_duration_since(now));
        Ok(())
    })?;
    let recording = phone.machine.take_bluetooth_recording();
    let lines: String = recording
        .iter()
        .map(|i| format!("{} {}\n", i.time, i.packet.iter().map(|b| format!("{b:02x}")).collect::<String>()))
        .collect();
    std::fs::write(recording_path(name), lines).map_err(|e| e.to_string())
}

fn recording_path(name: &str) -> PathBuf {
    Path::new(TARGET).join(format!("rm561-{name}.bluetooth"))
}

/// Run one phone alone, with what its controller said in [`one`].
fn replay(firmware: &Path, game: &Game, end: u64, name: &str) -> Result<(), String> {
    let path = recording_path(name);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let read = |line: &str| {
        let (time, hex) = line.split_once(' ')?;
        let digits = |i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
        let packet = (0..hex.len()).step_by(2).map(digits).collect::<Option<_>>()?;
        Some(Input { time: time.parse().ok()?, packet })
    };
    let inputs = text.lines().map(read).collect::<Option<_>>().ok_or("the recording is damaged")?;
    let mut phone = Phone::new(name, firmware, &game.keys(name))?;
    phone.machine.replay_bluetooth(inputs);
    phone.run(end, |_| Ok(()))
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let game = args.next().unwrap_or("snake".into());
    let firmware = PathBuf::from(args.next().unwrap_or_else(|| FIRMWARE.into()));
    let limit = args.next().map(|n| n.parse().expect("the limit is a number"));
    let game = match &game[..] {
        "snake" => SNAKE,
        "rally" => RALLY,
        "pair" => PAIR,
        "file" => FILE,
        _ => {
            eprintln!("error: it can be \"snake\", \"rally\", \"pair\" or \"file\", not {game:?}");
            return ExitCode::FAILURE;
        }
    };
    let end = limit.unwrap_or(game.end);
    let result = match args.next().as_deref() {
        None => both(&firmware, &game, end),
        Some(name @ ("host" | "guest")) => one(&firmware, &game, end, name),
        Some("replay-host") => replay(&firmware, &game, end, "host"),
        Some("replay-guest") => replay(&firmware, &game, end, "guest"),
        Some(other) => Err(format!("a process can be \"host\", \"guest\" or a replay of one, not {other:?}")),
    };
    if let Err(e) = result {
        eprintln!("error: {e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
