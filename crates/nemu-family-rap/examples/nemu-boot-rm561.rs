//! Lockup-discovery boot of RM-561 v09.98 (docs/architecture.md § Lockup
//! discovery). Runs from reset until something stops the firmware and reports
//! the state there; the next model change comes from that report.
//!
//! `cargo run --release --example nemu-boot-rm561 [path/to/rm561__09.98.mcusw [icount limit [java|end|off|sim|network|bluetooth|card|camera|usb]]]`
//!
//! The other files of the package ([`OTHER_FILES`]) must lie beside it. `NEMU_CONTENT=<file>` takes
//! another content file than the usual one.
//!
//! The phone's flash and clock are saved at the end, in a directory under `target/`
//! ([`state_dir`]), and the next run goes on from them. Delete the directory for a first
//! boot.
//!
//! `NEMU_PROFILE=my-phone.kdl` builds the phone from another profile than ours (`models/`).
//!
//! The guest's idle loop is skipped; `NEMU_NO_IDLE_SKIP=1` runs it instead. The report, with its
//! state hash, must be the same either way, except for the recent blocks.
//!
//! With `java` the keys start the game "Snake III" instead ([`JAVA_KEYS`]). That run has its
//! own state directory and frames, `rm561-java-<name>.ppm`. With `end` ([`END_KEYS`])
//! and `off` ([`OFF_KEYS`]) they press the end/power key, in the same way. `sim`
//! ([`SIM_KEYS`]) starts the phone with the fake SIM, `network` ([`NETWORK_KEYS`]) with a
//! network as well. `sim-card` uses Nemu's card in the reader, with the same subscriber identity,
//! phone book entries for Nemu and another phone, and own number 234567; its writable files stay
//! in `sim.bin` beside the flash. The other scripts have no SIM. `bluetooth`
//! ([`BLUETOOTH_KEYS`]) switches Bluetooth on and searches for devices. `card`
//! ([`CARD_KEYS`]) starts it with a memory card, the image `target/`[`CARD_FILE`]; without
//! one, an empty card of 4 GB is made.
//!
//! `camera` ([`CAMERA_KEYS`]) takes a photo of a test picture.
//!
//! `usb` starts it like `card` and connects the USB cable at the home screen. Another computer
//! can then take the phone, over USB/IP or usbredir, on this computer's own address only. The
//! phone runs at its normal speed; a limit of 300000000000 gives 20 minutes.
//!
//! The IMEI, the Bluetooth address and the serial numbers are always the same ([`IDENTITY`]),
//! and so are the phone's random numbers ([`RANDOM_SEED`]).

use std::fs::File;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use nemu_core::{fat::format_fat32, CameraFrame, Event, Output, SAMPLE_RATE};
use nemu_cpu_arm926::{uc_error, Reg, RegisterARM};
use nemu_family_rap::{
    bootinfo::IRAM,
    identity::Identity,
    mmc::CardError,
    nor_from_fpsx, Board, Network, RapMachine, Region,
};
use nemu_firmware::{load_fpsx, FpsxImage};
use nemu_usb::{net::Server, redir, usbip, Protocol, Remote, State as CableState};

const FIRMWARE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../firmware/rm561/files/Nokia 2700 (RM-561) 9.98/RM-561/rm561__09.98.mcusw"
);
/// Extensions of the texts and fonts, and the content. The package has three content files; this one
/// belongs to product code 0579811 (its .vpl), and the hashes in the documents are of a phone with it.
const OTHER_FILES: [&str; 2] = ["ppm_mh", "image_mh_blac"];
/// Where the frames go, as `rm561-<name>.ppm`; the last one is `rm561-frame.ppm`.
const FRAMES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target");
/// The saved chip: a plain dump, the byte at flash offset n at file offset n.
const NOR_FILE: &str = "nor.bin";
/// The registers of the clock ([`RapMachine::saved`]), 16 bits each,
/// little endian. nemu's own format \[I\].
const RTC_FILE: &str = "rtc.bin";
/// Stands for the random bytes of a real host, so that every run is the same.
const IDENTITY: [u8; nemu_family_rap::identity::RANDOM] = *b"nemu boot example";
/// The same for the random numbers. The report shows it, because it is an input of the run.
const RANDOM_SEED: [u8; 32] = *b"nemu boot example, never random!";
const CHUNK: usize = 100_000;
/// Default limit, 37 s of the phone's time. By then Settings > Date and time is open; the
/// home screen is up at 5500 M.
const CLEAN_ICOUNT: u64 = 8_800_000_000;
/// A whole chunk inside this few distinct blocks, without a store to memory
/// (a memset or memcpy makes progress), may be a stall.
const STALL_BLOCKS: usize = 8;
/// It is one if the registers come back to old values within this many
/// instructions (a delay loop counts down).
const STALL_PERIOD: usize = 1000;
/// So many chunks in a row, 2 s of the phone's time: the firmware also waits for the DSP and others, not only for timers.
const STALL_CHUNKS: usize = 4700;

/// Keys to press, in order: when, which, and the name of the screen each goes to. That
/// screen is saved first, so there is a frame of every step; "" saves none.
///
/// nemu has no SIM card, so the firmware asks "Start up phone without SIM card?" at 1373 M;
/// the first press is "Accept". The second is "Save" in "Date and time settings". That is
/// on the display before 3300 M, but gets its final theme only by 4400 M. The third opens
/// the main menu, on "Messaging" (5). The arrows then go to 6, 9, 8, 5, 4 and 7, which is
/// "Settings", and in there down to the sixth entry, "Date and time".
///
/// The default limit ends there. With 11500000000, the next ones set the phone to 25-12-2010,
/// 12:34, which the next run then shows. The firmware needs 2.3 s after "Save" to finish.
///
/// With 15000000000, the rest goes to Profiles > General > Personalise and turns up the
/// ringing volume, for which the phone vibrates. Nothing there is saved.
///
/// A phone that knows the time from an earlier run goes straight to the home screen; then the
/// key for [`FIRST_DATE_TIME`] is left out.
const KEYS: [(u64, &str, &str); 44] = [
    (1_500_000_000, "centre", "no-sim"),
    (4_800_000_000, "centre", FIRST_DATE_TIME),
    (5_600_000_000, "centre", "home"),
    (6_000_000_000, "right", "menu"),
    (6_200_000_000, "down", "menu-gallery"),
    (6_400_000_000, "left", "menu-media"),
    (6_600_000_000, "up", "menu-life-tools"),
    (6_800_000_000, "left", "menu-messaging"),
    (7_000_000_000, "down", "menu-web"),
    (7_200_000_000, "centre", "menu-settings"),
    (7_500_000_000, "down", "submenu"),
    (7_700_000_000, "down", "submenu-themes"),
    (7_900_000_000, "down", "submenu-tones"),
    (8_100_000_000, "down", "submenu-lights"),
    (8_300_000_000, "down", "submenu-display"),
    (8_500_000_000, "centre", "submenu-date-time"),
    (8_900_000_000, "centre", "date-time"),
    (9_200_000_000, "2", "date-time-form"),
    (9_300_000_000, "5", ""),
    (9_400_000_000, "1", ""),
    (9_500_000_000, "2", ""),
    (9_600_000_000, "2", ""),
    (9_700_000_000, "0", ""),
    (9_800_000_000, "1", ""),
    (9_900_000_000, "0", ""),
    (10_000_000_000, "down", "date-time-date"),
    (10_200_000_000, "1", ""),
    (10_300_000_000, "2", ""),
    (10_400_000_000, "3", ""),
    (10_500_000_000, "4", ""),
    (10_700_000_000, "centre", "date-time-time"),
    (11_700_000_000, "soft_right", ""),
    (11_900_000_000, "up", ""),
    (12_050_000_000, "up", ""),
    (12_200_000_000, "up", ""),
    (12_350_000_000, "up", ""),
    (12_500_000_000, "up", ""),
    (12_650_000_000, "centre", "submenu-profiles"),
    (12_900_000_000, "centre", "profiles"),
    (13_150_000_000, "down", "profile"),
    (13_300_000_000, "centre", ""),
    (13_550_000_000, "down", "personalise"),
    (13_650_000_000, "down", ""),
    (13_800_000_000, "right", "ringing-volume"),
];

/// The keys for `java`. They open "Apps." (10 in the main menu), then "Games", and start
/// "Snake III" there, the third entry. The next key ends its splash screen, which also goes
/// away by itself. The rest starts a new game, "Classic" and "1 player", and turns the snake
/// up and then right. With a limit of 13000000000 it is in the wall at the end.
const JAVA_KEYS: [(u64, &str, &str); 16] = [
    (1_500_000_000, "centre", "no-sim"),
    (4_800_000_000, "centre", FIRST_DATE_TIME),
    (5_600_000_000, "centre", "home"),
    (6_000_000_000, "down", "menu"),
    (6_200_000_000, "down", "menu-life-tools"),
    (6_400_000_000, "centre", "menu-apps"),
    (6_800_000_000, "centre", "applications"),
    (7_300_000_000, "down", "games"),
    (7_500_000_000, "down", "games-rally-3d"),
    (7_700_000_000, "centre", "games-snake"),
    (8_300_000_000, "centre", "snake-splash"),
    (8_800_000_000, "centre", "snake-menu"),
    (9_100_000_000, "centre", "snake-new-game"),
    (9_400_000_000, "centre", "snake-player"),
    (10_300_000_000, "up", "snake-play"),
    (10_600_000_000, "right", "snake-up"),
];

/// The keys for `end`. In the main menu, a short press of the end key goes back to the home
/// screen.
const END_KEYS: [(u64, &str, &str); 4] = [
    (1_500_000_000, "centre", "no-sim"),
    (4_800_000_000, "centre", FIRST_DATE_TIME),
    (5_600_000_000, "centre", "home"),
    (6_000_000_000, END, "menu"),
];
/// The keys for `off`. A long press on the home screen switches the phone off.
const OFF_KEYS: [(u64, &str, &str); 3] = [
    (1_500_000_000, "centre", "no-sim"),
    (4_800_000_000, "centre", FIRST_DATE_TIME),
    (5_600_000_000, END_LONG, "home"),
];
/// The keys for `sim`: the home screen, then `*#06#`, which shows the IMEI. They need a limit of
/// 10500000000. Until the user dismisses it once, "My Nokia" opens by itself at the start; the
/// first two keys close it. Without it they go to the main menu, and the third one back.
const SIM_KEYS: [(u64, &str, &str); 9] = [
    (4_800_000_000, "centre", FIRST_DATE_TIME),
    (7_500_000_000, END, "start"),
    (7_900_000_000, "centre", ""),
    (8_500_000_000, END, ""),
    (9_000_000_000, "star", "home"),
    (9_150_000_000, "hash", ""),
    (9_300_000_000, "0", ""),
    (9_450_000_000, "6", ""),
    (9_600_000_000, "hash", ""),
];

/// The keys for `network`: the home screen with the network's name, then an emergency call and
/// a normal one, which both fail. They need a limit of 12500000000. The first four are those of
/// [`SIM_KEYS`].
const NETWORK_KEYS: [(u64, &str, &str); 14] = [
    (4_800_000_000, "centre", FIRST_DATE_TIME),
    (7_500_000_000, END, "start"),
    (7_900_000_000, "centre", ""),
    (8_500_000_000, END, ""),
    (9_000_000_000, "1", "home"),
    (9_150_000_000, "1", ""),
    (9_300_000_000, "2", ""),
    (9_450_000_000, "call", ""),
    (9_800_000_000, END, "emergency-call"),
    (10_500_000_000, "5", ""),
    (10_650_000_000, "5", ""),
    (10_800_000_000, "5", ""),
    (10_950_000_000, "call", ""),
    (11_550_000_000, END, "call"),
];

/// The keys for `bluetooth`: Settings > Connectivity > Bluetooth > On, visible, then "Paired
/// devices" > "Add new device", which searches. They need a limit of 18000000000. A digit
/// only switches the display's light on again.
const BLUETOOTH_KEYS: [(u64, &str, &str); 24] = [
    (1_500_000_000, "centre", "no-sim"),
    (4_800_000_000, "centre", FIRST_DATE_TIME),
    (5_600_000_000, "centre", "home"),
    (6_300_000_000, "down", "menu"),
    (6_450_000_000, "left", ""),
    (6_600_000_000, "centre", "menu-settings"),
    (7_000_000_000, "down", "submenu"),
    (7_150_000_000, "down", ""),
    (7_300_000_000, "down", ""),
    (7_450_000_000, "down", ""),
    (7_600_000_000, "down", ""),
    (7_750_000_000, "down", ""),
    (7_900_000_000, "down", ""),
    (8_050_000_000, "down", ""),
    (8_250_000_000, "centre", "submenu-connectivity"),
    (8_600_000_000, "centre", "connectivity"),
    (9_000_000_000, "centre", "off"),
    (9_400_000_000, "up", "on-off"),
    (9_600_000_000, "centre", "on"),
    (10_500_000_000, "centre", "visible"),
    (11_600_000_000, "down", "switched-on"),
    (11_800_000_000, "down", ""),
    (12_000_000_000, "centre", "paired-devices"),
    (13_200_000_000, "centre", "add-device"),
];

/// The keys for `card`. They open the Gallery and the card in it, the first entry, and add a
/// folder "A" there. They need a limit of 8800000000, the default.
const CARD_KEYS: [(u64, &str, &str); 9] = [
    (1_500_000_000, "centre", "no-sim"),
    (4_800_000_000, "centre", FIRST_DATE_TIME),
    (5_600_000_000, "centre", "home"),
    (6_000_000_000, "right", "menu"),
    (6_200_000_000, "centre", "menu-gallery"),
    (6_700_000_000, "centre", "gallery"),
    (7_200_000_000, "centre", "card"),
    (7_600_000_000, "2", "folder-name"),
    (7_900_000_000, "centre", ""),
];

/// The keys for `camera`. They open Media > Camera, close the dialog about where the pictures go, and take one.
/// They need a limit of 9800000000.
const CAMERA_KEYS: [(u64, &str, &str); 9] = [
    (1_500_000_000, "centre", "no-sim"),
    (4_800_000_000, "centre", FIRST_DATE_TIME),
    (5_600_000_000, "centre", "home"),
    (6_000_000_000, "right", "menu"),
    (6_200_000_000, "down", "menu-gallery"),
    (6_400_000_000, "centre", "menu-media"),
    (6_900_000_000, "centre", "media"),
    (7_700_000_000, "centre", "storage"),
    (8_500_000_000, "centre", "viewfinder"),
];

/// The end key. It is not in the matrix, so these two are names for [`run`] only.
const END: &str = "end";
/// The same, held for [`LONG_HOLD`].
const END_LONG: &str = "end, held";
/// The keys for `usb`.
const USB_KEYS: [(u64, &str, &str); 2] =
    [(1_500_000_000, "centre", "no-sim"), (4_800_000_000, "centre", FIRST_DATE_TIME)];
/// When the cable goes in for `usb`: at the home screen.
const USB_AT: u64 = 6_000_000_000;
/// The image of the memory card, in [`FRAMES`].
const CARD_FILE: &str = "rm561-card.img";
const CARD_SIZE: u64 = 4 << 30;
const FIRST_DATE_TIME: &str = "first-date-time";
/// The state of the clock in the firmware's time server, a virtual address: 2 = not set,
/// from 0xF016E59A \[M\].
const CLOCK_STATE: u32 = 0xD803_C140;
/// A press of 100 ms.
const KEY_HOLD: u64 = 23_500_000;
/// A press of 3.5 s. The firmware takes the end key as the power key after 2.8 s.
const LONG_HOLD: u64 = 822_500_000;

/// Why a run ended.
enum Stop {
    Clean,
    Stall,
    Off,
    Fault(uc_error),
}

/// Do pc, CPSR and all registers come back to their current values? If finding out would
/// take until `limit`, the answer is no.
fn loops(m: &mut RapMachine, limit: u64) -> bool {
    let state = |m: &RapMachine| {
        let regs = (66..=78).map(Reg).chain([RegisterARM::SP, RegisterARM::LR, RegisterARM::CPSR]);
        (m.pc(), regs.map(|r| m.cpu.reg_read(r).unwrap()).collect::<Vec<_>>())
    };
    let start = state(m);
    // Two counter ticks, so that a wait on the counter does not look stuck. With
    // IRQs on, the loop may wait for the handler of the next timer (0xF01777A2).
    let irqs_on = m.cpu.reg_read(RegisterARM::CPSR).unwrap() & 0x80 == 0;
    let expiry = m.timers.lock().unwrap().next_expiry().filter(|_| irqs_on);
    let wait = expiry.map_or(0, |t| t.saturating_sub(m.guest_time())) + 2 * m.board().hz.counter_tick();
    let left = limit.saturating_sub(m.cpu.icount);
    if wait >= left || m.run(wait as usize).is_err() {
        return false;
    }
    // Twice, because a loop that ends (the check after a flash erase, 0xF01999FA) can be back at
    // the old count by chance when it runs again. An error here comes back in the next chunk.
    let repeats = (0..2).all(|_| (0..STALL_PERIOD).any(|_| m.cpu.icount < limit && m.run(1).is_ok() && state(m) == start));
    // stepping left one block in the trail
    repeats && m.cpu.icount + (STALL_PERIOD as u64) < limit && m.run(STALL_PERIOD).is_ok()
}

/// Does the firmware ask for the date and time?
fn clock_unset(m: &mut RapMachine) -> bool {
    m.cpu.physical(CLOCK_STATE).is_some_and(|pa| m.cpu.bus_mut().read8(pa) == Ok(2))
}

/// The USB cable of `usb`, to another computer.
struct Cable {
    remote: Arc<Mutex<Remote>>,
    server: Server,
    /// When it went in, here and on the phone.
    since: Option<(Instant, u64)>,
    state: CableState,
}

impl Cable {
    fn new() -> std::io::Result<Self> {
        let ports = [(Protocol::UsbIp, usbip::TCP_PORT), (Protocol::Redir, redir::TCP_PORT)];
        let server = Server::bind(ports.map(|(protocol, port)| (protocol, (Ipv4Addr::LOCALHOST, port))))?;
        println!("USB/IP:   sudo modprobe vhci-hcd; sudo usbip attach -r 127.0.0.1 -b {}", usbip::BUS_ID);
        println!(
            "usbredir: qemu-system-x86_64 ... -device piix3-usb-uhci,id=nemu -chardev \
             socket,id=nemu,host=127.0.0.1,port={},reconnect-ms=1000 -device usb-redir,chardev=nemu,bus=nemu.0",
            redir::TCP_PORT
        );
        Ok(Cable { remote: Default::default(), server, since: None, state: CableState::Waiting })
    }

    fn poll(&mut self, m: &mut RapMachine) {
        if m.guest_time() < USB_AT {
            return;
        }
        let &mut (start, from) = self.since.get_or_insert_with(|| {
            m.plug_usb(self.remote.clone());
            println!("USB cable in");
            (Instant::now(), m.guest_time())
        });
        let mut remote = self.remote.lock().unwrap();
        self.server.poll(&mut remote);
        if remote.state() != self.state {
            self.state = remote.state();
            println!("USB: {:?}, {:?}", self.state, self.server.peer());
        }
        drop(remote);
        // the other computer lives in real time
        let due = m.duration(m.guest_time() - from);
        std::thread::sleep(due.saturating_sub(start.elapsed()));
    }
}

/// Press `keys` until `limit`. The names of the frames start with `prefix`.
fn run(m: &mut RapMachine, limit: u64, keys: &[(u64, &str, &str)], prefix: &str, played: &mut Played, mut cable: Option<Cable>) -> Stop {
    let mut keys = keys.iter().flat_map(|&(at, key, screen)| {
        let hold = if key == END_LONG { LONG_HOLD } else { KEY_HOLD };
        [(at, key, Some(screen)), (at + hold, key, None)]
    }).peekable();
    let (mut sees, mut stuck) = (false, 0);
    while m.cpu.icount < limit {
        if m.wants_camera() != sees {
            sees = !sees;
            println!("  icount {:>10}  camera {}", m.cpu.icount, if sees { "on" } else { "off" });
            m.set_camera_frame(&mut CameraFrame::test_picture());
        }
        let before = m.cpu.icount;
        while let Some((_, key, screen)) = keys.next_if(|k| k.0 <= before) {
            if screen == Some(FIRST_DATE_TIME) && !clock_unset(m) {
                keys.next(); // its release
                continue;
            }
            println!("  icount {before:>10}  {key:?} {}", if screen.is_some() { "down" } else { "up" });
            if let Some(screen) = screen.filter(|s| !s.is_empty()) {
                save_frame(m, &format!("{prefix}{screen}"));
            }
            if !m.set_key(if key == END_LONG { END } else { key }, screen.is_some()) {
                eprintln!("warning: this phone has no such key");
            }
        }
        if let Some(cable) = &mut cable {
            cable.poll(m);
        }
        // Keys come at the same moment however the steps before were cut: the check for a stall
        // makes some of its own, and other ones with a JIT.
        let next = keys.peek().map_or(limit, |k| k.0.min(limit));
        m.cpu.stored = false;
        if let Err(e) = m.run(CHUNK.min((next - before) as usize)) {
            return Stop::Fault(e);
        }
        played.add(m.take_outputs());
        if m.powered_off() {
            return Stop::Off;
        }
        if let Some(restart) = m.restart() {
            println!("the phone restarts itself: {restart:X?}");
            return Stop::Off;
        }
        println!("  icount {:>10}  pc 0x{:08X}", m.cpu.icount, m.pc());
        // ponytail: a poll that stores to memory is not detected and runs to the instruction limit
        if m.cpu.icount - before >= CHUNK as u64
            && m.trail().len() <= STALL_BLOCKS
            && !m.cpu.stored
            && cable.is_none()
            && loops(m, next)
        {
            stuck += 1;
            if stuck == STALL_CHUNKS {
                return Stop::Stall;
            }
        } else {
            stuck = 0;
        }
    }
    Stop::Clean
}

/// What the phone played: milliseconds of music and of voice, and the tones and vibrations.
#[derive(Default)]
struct Played {
    music: usize,
    voice: usize,
    others: Vec<Event>,
}

impl Played {
    fn add(&mut self, events: impl IntoIterator<Item = Event>) {
        for event in events {
            match &event.output {
                Output::Samples { voice: false, samples } => self.music += samples.len() / 96,
                Output::Samples { voice: true, samples } => self.voice += samples.len() / 8,
                Output::Cut { .. } | Output::Wave { .. } | Output::Radio { .. } => {}
                Output::Tone { .. } | Output::Vibra { .. } => self.others.push(event),
            }
        }
    }

    fn print(&self) {
        println!("  sound played: {} ms of music, {} ms of voice", self.music, self.voice);
        println!("  tones and vibration: {}", self.others.len());
        for e in &self.others {
            print!("    {:>10.3} ms  ", e.at as f64 * 1000.0 / SAMPLE_RATE as f64);
            match e.output {
                Output::Tone { quarter_hz: [0, 0, 0, 0], .. } => println!("tone off"),
                Output::Tone { level, quarter_hz } => {
                    let hz: Vec<_> = quarter_hz.iter().filter(|&&f| f != 0).map(|&f| f64::from(f) / 4.0).collect();
                    println!("tone {hz:?} Hz, level 0x{level:04X}");
                }
                Output::Vibra { level } => println!("vibra {:.0} %", f64::from(level) / 327.67),
                _ => unreachable!("only tones and vibrations are kept"),
            }
        }
    }
}

/// Write what the panel shows now.
fn save_frame(m: &RapMachine, name: &str) {
    // The DRM key's origin stays with the picture (docs/architecture.md, decision 5).
    let origin = if m.synthetic_drm_key { "# synthetic DRM key\n" } else { "" };
    let [width, height] = m.board().display();
    let header = format!("P6\n{origin}{width} {height}\n255\n");
    let path = format!("{FRAMES}/rm561-{name}.ppm");
    match std::fs::write(&path, [header.as_bytes(), &m.lcd.lock().unwrap().frame].concat()) {
        Ok(()) => println!("  frame: {path}"),
        Err(e) => eprintln!("warning: cannot write {path}: {e}"),
    }
}

/// Print the state at the stop.
fn report(m: &RapMachine, stop: &Stop, played: &Played) {
    let what = match stop {
        Stop::Clean => "clean run, icount limit reached".into(),
        Stop::Stall => "stall: a full chunk in a tight loop".into(),
        Stop::Off => "the firmware switched the phone off".into(),
        Stop::Fault(e) => format!("fault {e}"),
    };
    let bus = m.bus();
    println!("  stop: {what}");
    println!(
        "  pc 0x{:08X} ({}, {:?}), icount {}",
        m.pc(),
        if m.thumb() { "Thumb" } else { "ARM" },
        bus.classify(m.pc()),
        m.cpu.icount
    );
    match stop {
        Stop::Fault(uc_error::READ_UNMAPPED | uc_error::WRITE_UNMAPPED) => {
            let a = bus.last_fault.expect("the bus recorded the failing access");
            let kind = a.stored.map_or("load".into(), |v| format!("store of 0x{v:X}"));
            println!("  access: {}-byte {kind} at 0x{:08X} ({:?})", a.size, a.addr, bus.classify(a.addr));
        }
        Stop::Fault(uc_error::EXCEPTION) => println!(
            "  exception: DFSR 0x{:X} IFSR 0x{:X} FAR 0x{:08X}",
            m.cpu.cp15(5, 0, 0).unwrap(),
            m.cpu.cp15(5, 0, 1).unwrap(),
            m.cpu.cp15(6, 0, 0).unwrap()
        ),
        _ => {}
    }
    let reg = |r: Reg| m.cpu.reg_read(r).unwrap();
    let regs: Vec<String> = (66..=78).map(|i| format!("{:X}", reg(Reg(i)))).collect();
    println!("  r0-r12: {}", regs.join(" "));
    println!(
        "  sp {:08X} lr {:08X} cpsr {:08X} sctlr {:08X}",
        reg(RegisterARM::SP),
        reg(RegisterARM::LR),
        reg(RegisterARM::CPSR),
        m.cpu.cp15(1, 0, 0).unwrap()
    );
    println!(
        "  IRQs delivered {}, INTC pending {:?}, timer-44 load 0x{:X}",
        m.irq_count,
        m.intc.lock().unwrap().pending(),
        m.timers.lock().unwrap().load,
    );
    println!("  flash changes: {}", bus.flash_changes);
    println!("  secure-ROM calls (HLE): {}", m.secure_calls.len());
    for call in &m.secure_calls {
        println!("    {call}");
    }
    let i2c = m.i2c.lock().unwrap();
    println!("  I2C transfers: {}", i2c.transfers.len());
    for t in &i2c.transfers {
        println!("    {t}");
    }
    let bluetooth = m.bluetooth.lock().unwrap();
    println!("  Bluetooth packets: {}", bluetooth.packets.len());
    for p in &bluetooth.packets {
        println!("    {p}");
    }
    let dsp = m.dsp.lock().unwrap();
    println!("  DSP messages: {}", dsp.messages.len());
    for d in &dsp.messages {
        println!("    {d}");
    }
    played.print();
    let cbus = m.cbus.lock().unwrap();
    println!("  CBUS registers used: {}", cbus.log.len());
    for ((device, register, write), (count, last)) in &cbus.log {
        let op = if *write { "write" } else { "read" };
        println!("    device {device} register 0x{register:02X} {op:5} x{count}, last 0x{last:X}");
    }
    let lcd = m.lcd.lock().unwrap();
    println!("  LCD: {} bytes of pixels", lcd.received);
    let trail: Vec<String> = m.trail().iter().map(|p| format!("{p:08X}")).collect();
    println!("  recent blocks: {}", trail.join(" "));
    let mmio = m.mmio.lock().unwrap();
    println!("  registers touched: {}", mmio.len());
    for ((a, write), (count, last)) in mmio.iter() {
        let op = if *write { "write" } else { "read" };
        println!("    0x{a:08X} {op:5} x{count}, last 0x{last:X}");
    }
}

/// Registers, RAM, flash, display, time and interrupts in one number. A faster way to run the
/// CPU must not change it.
fn state_hash(m: &mut RapMachine) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    (66..=78).map(Reg).chain([RegisterARM::SP, RegisterARM::LR, RegisterARM::CPSR]).for_each(|r| m.cpu.reg_read(r).unwrap().hash(&mut h));
    (m.pc(), m.cpu.icount, m.irq_count).hash(&mut h);
    m.lcd.lock().unwrap().frame.hash(&mut h);
    m.flash().hash(&mut h);
    let ram: Vec<_> = m.bus().windows.iter().filter(|w| w.region() == Region::Ram).map(|w| (w.base, w.size as usize)).collect();
    for (base, size) in ram {
        // The IRAM once had 1 MB here, and the hashes in the documents count the rest as 0.
        let mut bytes = vec![0; if base == IRAM.0 { 1 << 20 } else { size }];
        m.cpu.bus_mut().read_block(base, &mut bytes[..size]).expect("RAM is mapped");
        bytes.hash(&mut h);
    }
    h.finish()
}

/// Where the state of this firmware's phone lives. What the firmware stored under the
/// synthetic DRM key is of no use without it, so the name says so (docs/architecture.md,
/// decision 5).
fn state_dir(firmware: &Path, synthetic_drm_key: bool, script: &str) -> PathBuf {
    let name = firmware.file_stem().expect("the firmware was read from it").to_string_lossy();
    let key = if synthetic_drm_key { "-synthetic-drm-key" } else { "" };
    Path::new(FRAMES).join(format!("{name}-state{key}{script}"))
}

/// The saved flash and clock.
type State = (Vec<u8>, [u16; 4]);

/// `None` if there is no saved state yet. The machine checks the size of the flash.
fn load_state(dir: &Path) -> Result<Option<State>, String> {
    if !dir.exists() {
        return Ok(None);
    }
    let read = |name| {
        let path = dir.join(name);
        std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
    };
    let (nor, rtc) = (read(NOR_FILE)?, read(RTC_FILE)?);
    if rtc.len() != 8 {
        return Err(format!("{}: a file has the wrong size", dir.display()));
    }
    Ok(Some((nor, std::array::from_fn(|i| u16::from_le_bytes([rtc[2 * i], rtc[2 * i + 1]])))))
}

/// Save the flash and the clock. The directory is replaced as a whole, so that a run that is
/// killed here leaves no half of it.
fn save_state(m: &RapMachine, dir: &Path) -> std::io::Result<()> {
    let new = PathBuf::from(format!("{}.new", dir.display()));
    std::fs::create_dir_all(&new)?;
    let (nor, rtc) = m.saved();
    std::fs::write(new.join(NOR_FILE), &nor)?;
    std::fs::write(new.join(RTC_FILE), rtc.map(u16::to_le_bytes).concat())?;
    if dir.exists() {
        std::fs::remove_dir_all(dir)?;
    }
    std::fs::rename(new, dir)
}

/// Open the memory card's image; make an empty card first if there is none.
fn open_card() -> std::io::Result<File> {
    let path = Path::new(FRAMES).join(CARD_FILE);
    let new = !path.exists();
    let mut card = File::options().read(true).write(true).create(true).truncate(false).open(&path)?;
    if new {
        card.set_len(CARD_SIZE)?;
        format_fat32(&mut card, 0x4E45_4D55)?;
    }
    println!("memory card: {}", path.display());
    Ok(card)
}

fn load_board() -> Result<Board, String> {
    let Some(path) = std::env::var_os("NEMU_PROFILE").map(PathBuf::from) else { return Ok(Board::rm561()) };
    let source = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    Board::load(&source).map_err(|e| format!("{}: {e}", path.display()))
}

fn load(path: &Path) -> Result<FpsxImage, String> {
    let bytes = std::fs::read(path).map_err(|e| {
        format!(
            "cannot read firmware {}: {e}\nnemu ships no firmware; pass the path to rm561__09.98.mcusw, \
             with the .ppm_mh and .image_mh_blac files beside it",
            path.display()
        )
    })?;
    load_fpsx(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn main() -> ExitCode {
    let path = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| FIRMWARE.into()));
    let limit = match std::env::args().nth(2).map(|n| n.parse()).transpose() {
        Ok(n) => n.unwrap_or(CLEAN_ICOUNT),
        Err(e) => {
            eprintln!("error: icount limit: {e}");
            return ExitCode::FAILURE;
        }
    };
    // the keys, the start of the frames' names and the end of the state directory's
    let (keys, prefix, script) = match std::env::args().nth(3).as_deref() {
        None => (&KEYS[..], "", ""),
        Some("java") => (&JAVA_KEYS[..], "java-", "-java"),
        Some("end") => (&END_KEYS[..], "end-", "-end"),
        Some("off") => (&OFF_KEYS[..], "off-", "-off"),
        Some("sim") => (&SIM_KEYS[..], "sim-", "-sim"),
        Some("sim-card") => (&SIM_KEYS[..], "sim-card-", "-sim-card"),
        Some("network") => (&NETWORK_KEYS[..], "network-", "-network"),
        Some("bluetooth") => (&BLUETOOTH_KEYS[..], "bluetooth-", "-bluetooth"),
        Some("card") => (&CARD_KEYS[..], "card-", "-card"),
        Some("camera") => (&CAMERA_KEYS[..], "camera-", "-camera"),
        Some("usb") => (&USB_KEYS[..], "usb-", "-usb"),
        Some(other) => {
            eprintln!("error: the third argument can only be \"java\", \"end\", \"off\", \"sim\", \"sim-card\", \"network\", \"bluetooth\", \"card\", \"camera\" or \"usb\", not {other:?}");
            return ExitCode::FAILURE;
        }
    };
    let mut board = match load_board() {
        Ok(board) => board,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    // The boot needs a DRM key in group 24. This opts in to nemu's own, which the
    // profile leaves off; everything after that point ran with a synthetic DRM key.
    board.synthetic_drm_key = true;
    let [texts, content] = OTHER_FILES.map(|extension| path.with_extension(extension));
    let content = std::env::var_os("NEMU_CONTENT").map_or(content, PathBuf::from);
    let paths = [path.clone(), texts, content].into_iter();
    let files: Result<Vec<_>, _> = paths.map(|p| load(&p)).collect();
    let nor = match files.and_then(|f| nor_from_fpsx(&board, &f).map_err(|e| e.to_string())) {
        Ok(nor) => nor,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let dir = state_dir(&path, board.synthetic_drm_key, script);
    let state = match load_state(&dir) {
        Ok(state) => state,
        Err(e) => {
            eprintln!("error: {e}\ndelete the directory for a first boot");
            return ExitCode::FAILURE;
        }
    };
    println!("{}: {}", if state.is_some() { "going on from" } else { "first boot, no state in" }, dir.display());
    let began = if state.is_some() { "a saved state" } else { "a first boot" };
    let (nor, rtc) = state.map_or((nor, None), |(nor, rtc)| (nor.into(), Some(rtc)));

    let mut m = match RapMachine::new(&board, nor) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    m.keep_logs();
    m.set_outputs(true);
    if let Some(rtc) = rtc {
        m.cbus.lock().unwrap().set_rtc(rtc);
    }
    let identity = Identity::from_random(IDENTITY);
    let show = |v: Option<String>| v.unwrap_or("none".into());
    println!(
        "identity: IMEI {}, Bluetooth {}, serial {} and {}",
        show(identity.imei.map(|v| v.to_string())),
        show(identity.bluetooth.map(|v| v.to_string())),
        show(identity.serial.map(|v| v.to_string())),
        show(identity.long_serial.map(|v| v.to_string())),
    );
    m.set_identity(identity);
    println!("random seed: {:?}", String::from_utf8_lossy(&RANDOM_SEED));
    m.set_random_seed(RANDOM_SEED);
    if matches!(script, "-sim" | "-network") {
        m.insert_fake_sim();
    }
    if script == "-sim-card" {
        let saved = match std::fs::read(dir.join("sim.bin")) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                eprintln!("error: cannot read SIM: {e}");
                return ExitCode::FAILURE;
            }
        };
        m.insert_sim(saved.as_deref());
        m.set_number("234567");
        m.update_names(&[("Nemu".into(), "6368".into()), ("Other phone".into(), "345678".into())]);
    }
    if matches!(script, "-network" | "-sim-card") {
        m.start_network(Network::default());
    }
    if script == "-card" || script == "-usb" {
        let inserted = open_card().map_err(CardError::from).and_then(|card| m.insert_card(Box::new(card), false));
        if let Err(e) = inserted {
            eprintln!("error: {CARD_FILE}: {e}");
            return ExitCode::FAILURE;
        }
    }
    m.cpu.idle_skip = std::env::var_os("NEMU_NO_IDLE_SKIP").is_none();
    // NEMU_JIT runs the phone's hot code as host code, on the hosts that can (docs/jit.md).
    // The state hash must stay the same as without it.
    match (std::env::var_os("NEMU_JIT"), nemu_jit::Translator::new()) {
        (Some(_), Some(translator)) => {
            m.cpu.jit = Some(Box::new(translator));
            println!("with compiled host code");
        }
        (Some(_), None) => eprintln!("warning: this host runs no generated code; keeping the interpreter"),
        _ => {}
    }
    println!("{}, entry 0x{:08X}", m.board().name, m.pc());

    let mut played = Played::default();
    let cable = match (script == "-usb").then(Cable::new).transpose() {
        Ok(cable) => cable,
        Err(e) => {
            eprintln!("error: cannot wait for another computer: {e}");
            return ExitCode::FAILURE;
        }
    };
    let stop = run(&mut m, limit, keys, prefix, &mut played, cable);
    report(&m, &stop, &played);
    save_frame(&m, &format!("{prefix}frame"));
    // Only runs that agree in this line can be compared.
    let script = script.strip_prefix('-').unwrap_or("no script");
    println!("  state hash: {:016x} ({script}, limit {limit}, from {began})", state_hash(&mut m));
    if let Err(e) = save_state(&m, &dir) {
        eprintln!("error: cannot save {}: {e}", dir.display());
        return ExitCode::FAILURE;
    }
    if let Some(sim) = m.sim() {
        let part = dir.join("sim.bin.part");
        if let Err(e) = std::fs::write(&part, sim).and_then(|()| std::fs::rename(part, dir.join("sim.bin"))) {
            eprintln!("error: cannot save SIM: {e}");
            return ExitCode::FAILURE;
        }
    }
    println!("  state: {}", dir.display());
    ExitCode::SUCCESS
}
