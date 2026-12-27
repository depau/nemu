//! The facts about the Nokia 2700 classic with firmware 09.98 that a frontend would
//! otherwise have to know.

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use chrono::Local;
use nemu_cpu_arm926::RegisterARM;
use nemu_family_rap::{keypad, lcd, nor_from_fpsx, Network, RapMachine};
use nemu_firmware::load_fpsx;

use crate::storage::{Saved, Settings};
use crate::{Key, State};

pub(crate) const VERSION: &str = "9.98";
pub const NAME: &str = "Nokia 2700 classic";
pub const MODEL: &str = "RM-561";
/// Width and height of the display.
pub const SCREEN: [usize; 2] = [lcd::WIDTH, lcd::HEIGHT];

/// The program, the texts and fonts, and the content.
pub(crate) const FIRMWARE: [&str; 3] = ["rm561__09.98.mcusw", "rm561__09.98.ppm_mh", "rm561__09.98.image_mh_blac"];

/// Where mcusw 09.98 sends a command (r0) to the panel \[M\].
// ponytail: an address of this one firmware; goes once LcdState keeps whether the display is
// on (audit item A6).
const LCD_COMMAND: u64 = 0xF021_FA9C;
const DISPLAY_OFF: u64 = 0x28;
const DISPLAY_ON: u64 = 0x29;

/// The phone has started by then, 9 s of its time, whatever it shows.
const STARTED_BY: u64 = 2_100_000_000;

/// What the phone can do, and which identifiers it has, by the names of `Native.kt`.
pub(crate) const CAN: [&str; 5] = ["card", "cable", "bluetooth", "fakeSim", "fakeNetwork"];
pub(crate) const IDENTIFIERS: [&str; 4] = ["imei", "bluetooth", "serial", "longSerial"];
/// All that [`Rm561::set_key`] knows.
pub(crate) const KEYS: [Key; 21] = Key::ALL;

/// The folder with the firmware files: `folder` itself or one inside it.
pub fn find_firmware(folder: &Path) -> Option<PathBuf> {
    if FIRMWARE.iter().all(|name| folder.join(name).is_file()) {
        return Some(folder.into());
    }
    let mut inside: Vec<PathBuf> = fs::read_dir(folder).ok()?.flatten()
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir())) // no links, so no loops
        .map(|entry| entry.path())
        .collect();
    inside.sort();
    inside.iter().find_map(|folder| find_firmware(folder))
}

/// The flash of a first boot.
fn first_flash(folder: &Path) -> Result<Rc<[u8]>, String> {
    let mut images = Vec::new();
    for name in FIRMWARE {
        let path = folder.join(name);
        let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        images.push(load_fpsx(&bytes).map_err(|e| format!("{}: {e}", path.display()))?);
    }
    nor_from_fpsx(&images).map_err(|e| e.to_string())
}

pub(crate) struct Rm561 {
    pub machine: RapMachine,
    /// The firmware has not switched the panel off.
    panel_on: Rc<Cell<bool>>,
    /// There has been a picture since the start.
    started: bool,
    /// Bytes that the display had received at the last [`Rm561::new_picture`].
    received: u64,
}

impl Rm561 {
    /// From the saved phone, or as a new one from the firmware files.
    pub fn new(saved: Option<Saved>, firmware: Option<&Path>, settings: &Settings, jit: bool) -> Result<Self, String> {
        let (flash, clock) = match saved {
            Some(saved) => (saved.flash.into(), Some((saved.rtc, saved.at))),
            None => (first_flash(firmware.ok_or("there is no firmware")?)?, None),
        };
        let mut machine = RapMachine::rm561(flash);
        if let Some((rtc, at)) = clock {
            machine.cbus.lock().unwrap().set_rtc(rtc);
            // 0 if the computer's clock went back. The phone sets its clock once it has started.
            machine.advance_clock(SystemTime::now().duration_since(at).unwrap_or_default().as_secs());
        }
        // The boot needs a DRM key; this is Nemu's own (docs/architecture.md, decision 5).
        machine.synthetic_drm_key = true;
        machine.cpu.idle_skip = true;
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        if jit {
            machine.cpu.jit = nemu_jit::Translator::new().map(|t| Box::new(t) as _);
        }
        #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
        let _ = jit;
        machine.set_outputs(true);
        machine.set_identity(settings.identity.clone());
        let mut seed = [0; 32];
        getrandom::fill(&mut seed).map_err(|e| format!("random numbers: {e}"))?;
        machine.set_random_seed(seed);
        if settings.fake_sim {
            machine.insert_fake_sim();
            if settings.fake_network {
                machine.start_network(Network::default());
                // The phone takes the time only if its user wants that.
                let now = Local::now();
                let zone = now.offset().local_minus_utc() / (15 * 60);
                machine.set_network_clock(now.timestamp().max(0) as u64, zone as i8);
            }
        }
        let panel_on = Rc::new(Cell::new(true));
        let panel = panel_on.clone();
        machine
            .cpu
            .add_code_hook(LCD_COMMAND, LCD_COMMAND, move |cpu, _, _| match cpu.reg_read(RegisterARM::R0) {
                Ok(DISPLAY_ON) => panel.set(true),
                Ok(DISPLAY_OFF) => panel.set(false),
                _ => {}
            })
            .map_err(|e| format!("{e:?}"))?;
        Ok(Self { machine, panel_on, started: false, received: 0 })
    }

    pub fn set_key(&mut self, key: Key, down: bool) {
        use keypad::Key as Pad;
        let key = match key {
            Key::End => return self.machine.set_power_key(down),
            Key::Digit(n) => Pad::digit(n.into()),
            Key::Star => Pad::STAR,
            Key::Hash => Pad::HASH,
            Key::Up => Pad::UP,
            Key::Down => Pad::DOWN,
            Key::Left => Pad::LEFT,
            Key::Right => Pad::RIGHT,
            Key::Centre => Pad::CENTRE,
            Key::SoftLeft => Pad::SOFT_LEFT,
            Key::SoftRight => Pad::SOFT_RIGHT,
            Key::Call => Pad::SEND,
        };
        self.machine.set_key(key, down);
    }

    /// Copy the picture into `frame` if it is another one.
    pub fn new_picture(&mut self, frame: &mut Vec<u8>) -> bool {
        let lcd = self.machine.lcd.lock().unwrap();
        if lcd.received == self.received {
            return false;
        }
        self.received = lcd.received;
        if *frame == lcd.frame {
            return false;
        }
        frame.clone_from(&lcd.frame);
        self.started |= is_picture(frame);
        true
    }

    pub fn state(&mut self) -> State {
        self.started |= self.machine.guest_time() > STARTED_BY;
        match (self.started, self.panel_on.get()) {
            (false, _) => State::Starting,
            (true, true) => State::Running,
            (true, false) => State::Sleeping,
        }
    }
}

/// While it starts, the firmware shows a logo for a moment and then white for 4 s. The first
/// screen after that, the question about the SIM card or the time, is mostly grey.
fn is_picture(frame: &[u8]) -> bool {
    frame.iter().filter(|&&b| b != 0 && b != 0xFF).count() > frame.len() / 4
}
