//! The machine of a phone that is on, with what a frontend needs besides it.

use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use nemu_core::Event;
use nemu_family_dct3::Dct3Machine;
use nemu_family_rap::clock::{ClockAdvance, NextAlarm};
use nemu_family_rap::{nor_from_fpsx, Hz, Network, RapMachine, Restart};
use nemu_firmware::{join_service, load_fpsx};
use nemu_gsm::Cell;

use crate::code;
use crate::internet::Internet;
use crate::certificates::Authority;
use crate::model::{Board, Model};
use crate::serial;
use crate::storage::{Rest, Saved, Settings};
use crate::system::now;
use crate::{Key, State};

/// Seconds since 1970 in the computer's time zone.
pub(crate) fn local_time() -> u64 {
    let now = now();
    (now.timestamp() + i64::from(now.offset().local_minus_utc())).max(0) as u64
}

/// The flash of a first boot.
pub(crate) fn first_flash(board: &nemu_family_rap::Board, files: &[PathBuf]) -> Result<std::sync::Arc<[u8]>, String> {
    let mut images = Vec::new();
    for path in files {
        let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        images.push(load_fpsx(&bytes).map_err(|e| format!("{}: {e}", path.display()))?);
    }
    nor_from_fpsx(board, &images).map_err(|e| e.to_string())
}

/// The same of a DCT3 phone, from the whole image or from the program and a language pack.
fn first_image(board: &nemu_family_dct3::Board, files: &[PathBuf]) -> Result<Vec<u8>, String> {
    let read = |path: &PathBuf| fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
    let mut files = files.iter().map(read).collect::<Result<Vec<_>, _>>()?;
    let mut image = match &files[..] {
        [] => return Err("there is no firmware".into()),
        [_] => files.remove(0),
        files => join_service(&files.iter().map(|f| &f[..]).collect::<Vec<_>>()).ok_or("the firmware is damaged")?,
    };
    // what comes after it are somebody's settings
    image.truncate(board.firmware_size());
    Ok(image)
}

/// How far the phone's clock is from ours. Its time stands still in a pause. While it starts, it takes as long as it
/// takes: longer than a real phone on a slow device, and less on a fast one.
struct Lag {
    hz: Hz,
    /// It was counted until then, and until this time of the phone.
    seen: SystemTime,
    guest: u64,
    /// Behind, or ahead if it is less than 0.
    seconds: f64,
}

impl Lag {
    /// `at`: what the phone's clock shows. `None`: it is right.
    fn new(hz: Hz, at: Option<SystemTime>) -> Self {
        let now = SystemTime::now();
        let seconds = at.map_or(0.0, |at| match now.duration_since(at) {
            Ok(behind) => behind.as_secs_f64(),
            // more than that: our own clock went back
            Err(ahead) => -ahead.duration().as_secs_f64().min(120.0),
        });
        Lag { hz, seen: now, guest: 0, seconds }
    }

    fn count(&mut self, now: SystemTime, guest: u64) {
        // 0 if our own clock went back
        let real = now.duration_since(std::mem::replace(&mut self.seen, now)).unwrap_or_default();
        let ran = self.hz.duration(guest - std::mem::replace(&mut self.guest, guest));
        self.seconds += real.as_secs_f64() - ran.as_secs_f64();
    }

    /// In our time.
    fn shows(&self) -> SystemTime {
        let apart = Duration::from_secs_f64(self.seconds.abs());
        if self.seconds > 0.0 { self.seen - apart } else { self.seen + apart }
    }

    /// Whole seconds that it is behind. They count as given back.
    fn take(&mut self) -> u64 {
        let whole = self.seconds.max(0.0).floor();
        self.seconds -= whole;
        whole as u64
    }
}

/// The machine of one family or the other, and what both can do. Its time is counted in
/// [`Model::hz`], which is also what the CPU executes in a second at its normal speed.
pub(crate) enum AnyMachine {
    Rap(Box<RapMachine>),
    Dct3(Box<Dct3Machine>),
}

use AnyMachine::{Dct3, Rap};

/// Cycles for so many instructions of a DCT3 phone.
fn cycles(instructions: u64) -> u64 {
    let (cycles, per) = nemu_family_dct3::CYCLES;
    instructions * cycles / per
}

impl AnyMachine {
    /// What its own firmware holds for the Net Monitor, when Nemu can know it.
    pub fn net_monitor(&self) -> Option<bool> {
        match self {
            Dct3(m) => nemu_family_dct3::net_monitor(m.board(), &m.flash()),
            Rap(_) => None,
        }
    }

    /// For what only this family has: Bluetooth, the cable, the memory card, a network.
    pub fn rap(&self) -> Option<&RapMachine> {
        if let Rap(m) = self { Some(m) } else { None }
    }

    /// Is its infrared light on?
    pub fn infrared(&self) -> bool {
        matches!(self, Dct3(m) if m.infrared().is_some())
    }

    pub fn rap_mut(&mut self) -> Option<&mut RapMachine> {
        if let Rap(m) = self { Some(m) } else { None }
    }

    /// Bring the phone book of its SIM card up to date, before the first run.
    pub fn update_names(&mut self, names: &[(String, String)]) {
        match self {
            Dct3(m) => m.update_names(names),
            Rap(m) => m.update_names(names),
        }
    }

    pub fn set_number(&mut self, number: &str) {
        match self {
            Dct3(m) => m.set_number(number),
            Rap(m) => m.set_number(number),
        }
    }

    /// Bring the phone its operator's message with the settings for the internet, if it has a network.
    pub fn send_settings(&mut self) {
        const HOME: &str = "http://nemu/";
        match self {
            Rap(m) => m.send_settings(HOME),
            Dct3(m) => drop(m.with_cell(|cell| cell.send_browser_settings(HOME))),
        }
    }

    /// Has the phone not received all of [`AnyMachine::send_settings`] yet?
    pub fn is_sending_settings(&mut self) -> bool {
        self.with_cell(|cell| cell.is_sending()).unwrap_or(false)
    }

    /// Nemu's network comes into its reach. It needs a SIM card.
    fn find_network(&mut self) {
        // The phone takes the time only if its user wants that.
        let (time, zone) = network_time();
        match self {
            Rap(m) => {
                m.start_network(Network::default());
                m.take_texts();
                m.set_network_clock(time, zone);
            }
            Dct3(m) => {
                m.start_network(Network::default());
                m.take_texts();
                m.set_network_clock(time, zone);
            }
        }
    }

    fn leave_network(&mut self) {
        match self {
            Rap(m) => m.leave_network(),
            Dct3(m) => m.leave_network(),
        }
    }

    pub fn has_network(&mut self) -> bool {
        self.with_cell(|_| ()).is_some()
    }

    /// Certificates need the right date, and a new phone does not take it from the network.
    fn correct_date(&mut self) {
        if let Rap(m) = self {
            m.correct_clock(local_time(), 86400);
        }
    }

    /// Its network, for text messages, if it has one.
    pub fn with_cell<T>(&mut self, f: impl FnOnce(&mut Cell) -> T) -> Option<T> {
        match self {
            Rap(m) => m.with_cell(f),
            Dct3(m) => m.with_cell(f),
        }
    }

    /// Has the phone a data connection?
    pub fn is_connected(&self) -> bool {
        match self {
            Rap(m) => m.is_connected(),
            Dct3(m) => m.is_connected(),
        }
    }

    fn take_packet(&mut self) -> Option<Vec<u8>> {
        match self {
            Rap(m) => m.take_packet(),
            Dct3(m) => m.take_packet(),
        }
    }

    /// Has it room for another packet?
    /// A slide phone is open. `None` for the others.
    pub fn slider(&self) -> Option<bool> {
        match self {
            Rap(m) => m.slider(),
            Dct3(_) => None,
        }
    }

    pub fn set_slider(&mut self, open: bool) {
        if let Rap(m) = self {
            m.set_slider(open);
        }
    }

    fn has_packet_room(&self) -> bool {
        match self {
            Rap(m) => m.has_packet_room(),
            Dct3(m) => m.has_packet_room(),
        }
    }

    fn send_packet(&mut self, packet: &[u8]) {
        match self {
            Rap(m) => m.send_packet(packet),
            Dct3(m) => m.send_packet(packet),
        }
    }

    /// The phone's time since its start.
    fn duration(&self) -> Duration {
        match self {
            Rap(m) => m.duration(m.guest_time()),
            Dct3(m) => Duration::from_nanos((u128::from(m.guest_time()) * 1_000_000_000 / u128::from(nemu_family_dct3::mad2::CLOCK)) as u64),
        }
    }

    /// Execute for this long. The error is for the user.
    pub fn run(&mut self, count: u64) -> Result<(), String> {
        let result = match self {
            Rap(m) => m.run(count as usize),
            Dct3(m) => m.run(count * nemu_family_dct3::CYCLES.1 / nemu_family_dct3::CYCLES.0),
        };
        result.map_err(|e| match self {
            Rap(m) => match m.fault() {
                Some(fault) => format!("{fault}, then {e} at 0x{:08X}", m.pc()),
                None => format!("{e} at 0x{:08X}", m.pc()),
            },
            Dct3(m) => format!("{e} at 0x{:08X}", m.pc()),
        })
    }

    pub fn guest_time(&self) -> u64 {
        match self {
            Rap(m) => m.guest_time(),
            Dct3(m) => m.guest_time(),
        }
    }

    /// What the CPU has executed, with what it skipped while it waited.
    pub fn icount(&self) -> u64 {
        match self {
            Rap(m) => m.cpu.icount,
            Dct3(m) => cycles(m.cpu.icount),
        }
    }

    pub fn skipped(&self) -> u64 {
        match self {
            Rap(m) => m.cpu.skipped,
            Dct3(m) => cycles(m.cpu.skipped),
        }
    }

    pub fn powered_off(&self) -> bool {
        match self {
            Rap(m) => m.powered_off(),
            Dct3(m) => m.powered_off(),
        }
    }

    /// The firmware asks for a new start. A DCT3 phone does that by itself.
    pub fn restart(&mut self) -> Option<Restart> {
        self.rap_mut()?.restart()
    }

    pub fn set_battery(&mut self, percent: u8) {
        match self {
            Rap(m) => m.set_battery(percent),
            Dct3(m) => m.set_battery(percent),
        }
    }

    pub fn set_battery_voltage(&mut self, millivolts: u16) {
        match self {
            Rap(m) => m.set_battery_voltage(millivolts),
            Dct3(m) => m.set_battery_voltage(millivolts),
        }
    }

    pub fn set_charger(&mut self, on: bool) {
        match self {
            Rap(m) => m.set_charger(on),
            Dct3(m) => m.set_charger(on),
        }
    }

    pub fn set_cpu_speed(&mut self, percent: u32) {
        match self {
            Rap(m) => m.set_cpu_speed(percent),
            Dct3(m) => m.set_cpu_speed(percent),
        }
    }

    /// In a call: the volume, 0 to 9, and whether the microphone is muted. The 3310 cannot do that.
    pub fn call_sound(&self) -> (u8, bool) {
        match self {
            Rap(m) => m.call_sound(),
            Dct3(m) => (m.call_volume(), false),
        }
    }

    pub fn take_outputs(&mut self) -> VecDeque<Event> {
        match self {
            Rap(m) => m.take_outputs(),
            Dct3(m) => m.take_outputs(),
        }
    }

    pub fn advance_clock(&mut self, seconds: u64) {
        match self {
            Rap(m) => drop(m.advance_clock(seconds)),
            Dct3(m) => m.advance_clock(seconds),
        }
    }

    /// What became of it. The clock of a DCT3 phone is a counter in a chip, so it is done at once.
    pub fn clock_advance(&self) -> ClockAdvance {
        self.rap().map_or(ClockAdvance::Idle, |m| m.clock_advance())
    }

    /// The phone as it is without power. Drop the flash before the next run.
    pub fn saved(&self) -> (std::sync::Arc<[u8]>, Rest) {
        match self {
            Rap(m) => {
                let (flash, rtc) = m.saved();
                (flash, Rest { rtc, sim: m.sim() })
            }
            Dct3(m) => (m.flash().into(), Rest { rtc: registers(m.clock()), sim: m.sim() }),
        }
    }

    /// Append the next `piece` bytes of the flash. True if that was the end.
    pub fn copy_flash(&self, copy: &mut Vec<u8>, piece: usize) -> bool {
        match self {
            Rap(m) => {
                let (flash, done) = (m.flash(), copy.len());
                copy.reserve_exact(flash.len() - done);
                copy.extend_from_slice(&flash[done..flash.len().min(done + piece)]);
                copy.len() == flash.len()
            }
            // 2 MB
            Dct3(m) => {
                *copy = m.flash();
                true
            }
        }
    }

    /// Does [`AnyMachine::saved`] return an earlier state now?
    pub fn settling(&self) -> bool {
        self.rap().is_some_and(|m| m.settling())
    }

    /// Counts the changes that a save has to keep, but for the clock.
    pub fn changes(&self) -> u64 {
        match self {
            Rap(m) => m.bus().flash_changes + m.sim_changes(),
            Dct3(m) => m.changes(),
        }
    }

    /// What the JIT learned. The DCT3 phones are fast enough without one.
    pub fn learned(&mut self) -> Vec<u8> {
        self.rap_mut().map_or_else(Vec::new, |m| m.cpu.learned())
    }

    /// The code that the JIT has compiled, see `code.rs`.
    pub fn compiled_code(&mut self) -> Vec<u8> {
        self.rap_mut().map_or_else(Vec::new, |m| m.cpu.compiled_code())
    }
}

/// The clock of a DCT3 phone in the place of the other family's four registers.
fn registers(clock: u64) -> [u16; 4] {
    [0, 16, 32, 48].map(|bit| (clock >> bit) as u16)
}

fn clock(registers: [u16; 4]) -> u64 {
    registers.iter().rev().fold(0, |all, &part| all << 16 | u64::from(part))
}

/// Only guest-owned state. Host clocks and I/O are rebuilt at installation.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Dct3Snapshot {
    pub(super) core: nemu_family_dct3::Snapshot,
    started: bool,
}

impl Dct3Snapshot {
    pub(super) fn new(core: nemu_family_dct3::Snapshot, started: bool) -> Self {
        Self { core, started }
    }

    pub(super) fn started(&self) -> bool { self.started }
}

/// The running 2700. The flash and RAM leaves the serialized part as sections of a file;
/// in memory they stay in `core`.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct RapSnapshot {
    pub(super) core: nemu_family_rap::Snapshot,
    started: bool,
}

impl RapSnapshot {
    pub(super) fn new(core: nemu_family_rap::Snapshot, started: bool) -> Self {
        Self { core, started }
    }

    pub(super) fn started(&self) -> bool { self.started }
}

/// One family's machine part, named by the family the phone runs. Untagged, so that the older
/// 3310 files keep their bytes: the parts tell themselves apart by their fields.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub(crate) enum MachineSnapshot {
    Dct3(Dct3Snapshot),
    Rap(RapSnapshot),
}

pub(crate) struct Machine {
    pub machine: AnyMachine,
    /// What is behind its data connection.
    internet: Internet,
    /// There has been a picture since the start.
    started: bool,
    /// The count of changes of the display at the last [`Machine::new_picture`].
    received: u64,
    lag: Lag,
}

/// Seconds since 1970 in UTC, and the time zone in quarters of an hour east of it.
fn network_time() -> (u64, i8) {
    let now = now();
    (now.timestamp().max(0) as u64, (now.offset().local_minus_utc() / (15 * 60)) as i8)
}

impl Machine {
    pub fn snapshot(&self) -> Result<MachineSnapshot, String> {
        let Self { machine, started, received: _, lag: _, internet: _ } = self;
        Ok(match machine {
            Dct3(machine) => MachineSnapshot::Dct3(Dct3Snapshot { core: machine.snapshot(), started: *started }),
            Rap(machine) => MachineSnapshot::Rap(RapSnapshot { core: machine.snapshot(), started: *started }),
        })
    }

    /// Build a separate candidate. No live state or connection changes before the disk commit.
    /// A snapshot of another model, or of another flash or RAM size, is refused as at a live
    /// restore; the current profile's corrections apply to an old snapshot of this model.
    pub fn restored(&self, snapshot: &MachineSnapshot) -> Result<Self, String> {
        let (time, zone) = network_time();
        let (machine, started) = match (&self.machine, snapshot) {
            (Dct3(current), MachineSnapshot::Dct3(snapshot)) => {
                let mut machine = Dct3Machine::new(current.board().clone(), &[]);
                drop(machine.restore(&snapshot.core).map_err(|_| "This snapshot needs another phone model.")?);
                machine.set_network_clock(time, zone);
                (Dct3(Box::new(machine)), snapshot.started)
            }
            (Rap(current), MachineSnapshot::Rap(snapshot)) => {
                if !snapshot.core.fits(current.board()) {
                    return Err("This snapshot needs another phone model.".into());
                }
                let machine = snapshot.core.machine().map_err(|_| "This snapshot needs another phone model.")?;
                (Rap(Box::new(machine)), snapshot.started)
            }
            _ => return Err("This snapshot belongs to another kind of phone.".into()),
        };
        let mut lag = Lag::new(self.lag.hz, None);
        lag.guest = machine.guest_time();
        Ok(Self {
            machine,
            internet: Internet::new(false),
            started,
            received: u64::MAX,
            lag,
        })
    }

    /// The connections of this phone are to be for `next`, which takes its place after a snapshot.
    pub fn pass_internet(&mut self, next: &mut Self, settings: &Settings, authority: Option<Arc<Authority>>) {
        next.internet = self.internet.after_snapshot(settings, authority);
    }

    #[cfg(test)]
    pub fn internet(&self) -> &Internet {
        &self.internet
    }

    /// The guest went back, but the host clock and its pacing anchor never do.
    pub fn reanchor(&mut self) {
        self.lag = Lag::new(self.lag.hz, None);
        self.lag.guest = self.machine.guest_time();
    }

    /// The FBUS serial wire of a DCT3 phone on, or off; a RAP phone has none that runs.
    pub fn set_serial(&mut self, on: bool) {
        if let Dct3(machine) = &mut self.machine {
            if on {
                machine.plug_serial();
            } else {
                machine.unplug_serial();
            }
        }
    }

    /// On the FBUS serial wire, both ways, over `port`: what the tool at its other end has
    /// written, and what the phone has put on it by now, at the speed of the wire. Only a
    /// DCT3 phone has one.
    pub fn exchange_serial(&mut self, port: &mut serial::Serial) {
        let Dct3(machine) = &mut self.machine else { return };
        let now = machine.guest_time();
        if let Some(came) = port.read(now) {
            machine.serial_in(&came, now);
        }
        let said = machine.serial_out(now);
        if !said.is_empty() {
            port.write(&said, now);
        }
    }

    /// How many seconds the clock is behind since the last call, for [`AnyMachine::advance_clock`].
    pub fn late(&mut self) -> u64 {
        self.lag.count(SystemTime::now(), self.machine.guest_time());
        self.lag.take()
    }

    /// What the phone's clock shows, to save it with: it may stand still, or be ahead.
    pub fn clock_time(&self) -> SystemTime {
        self.lag.shows()
    }

    /// The seconds until its alarm clock rings, as of the last question; `None` = there is no answer yet, or its
    /// clock is still to be set.
    pub fn next_alarm(&self) -> Option<Option<u64>> {
        if self.machine.clock_advance() == ClockAdvance::Pending {
            return None;
        }
        match self.machine.rap().map(|m| m.next_alarm(false)) {
            None | Some(NextAlarm::None) => Some(None),
            Some(NextAlarm::Unknown) => None,
            Some(NextAlarm::At { seconds, .. }) => Some(Some(seconds)),
        }
    }

    /// From the saved phone, or as a new one from the files that `firmware` returns. Nothing is written if the
    /// model does not fit what is saved.
    pub fn new(
        model: &Model,
        saved: Option<Saved>,
        firmware: impl FnOnce() -> Result<Vec<PathBuf>, String>,
        settings: &Settings,
        jit: bool,
        learned: Option<Vec<u8>>,
        code: Option<&code::Place>,
        authority: Option<Arc<Authority>>,
        authorities: Option<String>,
    ) -> Result<Self, String> {
        let mut lag = Lag::new(model.hz, saved.as_ref().map(|s| s.at));
        let board = match &model.board {
            Board::Rap(board) => board,
            Board::Dct3(board) => {
                let _ = (jit, learned, code); // it is fast enough, see `AnyMachine::learned`
                let (flash, rest) = match saved {
                    Some(saved) if saved.flash.len() != board.flash_size() => return Err("the saved flash has the wrong size".into()),
                    Some(saved) => (saved.flash, Some(saved.rest)),
                    None => (first_image(board, &firmware()?)?, None),
                };
                let mut machine = Dct3Machine::new(board.clone(), &flash);
                if rest.is_none() {
                    machine.set_first_clock(local_time());
                }
                let sim = rest.as_ref().and_then(|rest| rest.sim.clone());
                if settings.fake_sim {
                    machine.insert_fake_sim(sim.as_deref());
                }
                let mut machine = Dct3(Box::new(machine));
                if settings.fake_sim {
                    machine.find_network();
                    if !settings.fake_network {
                        machine.leave_network();
                    }
                }
                if let (Dct3(machine), Some(rest)) = (&mut machine, rest) {
                    machine.set_clock(clock(rest.rtc));
                    machine.advance_clock(lag.take());
                }
                if let Dct3(machine) = &mut machine {
                    machine.set_outputs(true);
                }
                return Ok(Self { machine, internet: Internet::with_secure(settings.internet, false, false, None, model.model.clone()), started: false, received: u64::MAX, lag });
            }
        };
        let (flash, clock, sim) = match saved {
            Some(saved) => (saved.flash.into(), Some(saved.rest.rtc), saved.rest.sim),
            None => {
                let mut flash = first_flash(board, &firmware()?)?;
                if let Some(profile) = authorities {
                    nemu_firmware::add_factory_authorities(&mut flash, &profile);
                }
                (flash, None, None)
            }
        };
        let mut machine = RapMachine::new(board, flash).map_err(|e| e.to_string())?;
        if let Some(rtc) = clock {
            machine.cbus.lock().unwrap().set_rtc(rtc);
            // The phone sets its clock once it has started.
            machine.advance_clock(lag.take());
        }
        // The boot needs a DRM key; this is Nemu's own (docs/architecture.md, decision 5).
        machine.synthetic_drm_key = true;
        machine.cpu.idle_skip = true;
        #[cfg(nemu_jit_host)]
        if jit {
            machine.cpu.jit = nemu_jit::Translator::new().map(|mut translator| {
                // If it is of no use, the phone learns again.
                // The code is only good together with what was learned.
                let knows = learned.is_some_and(|bytes| translator.learn(&bytes));
                let code = code.and_then(code::Place::take).filter(|_| knows);
                code.map(|code| translator.take_code(code));
                Box::new(translator) as _
            });
        }
        #[cfg(not(nemu_jit_host))]
        let _ = (jit, learned, code);
        machine.set_outputs(true);
        machine.set_identity(settings.identity.clone());
        machine.calibrate();
        let mut seed = [0; 32];
        getrandom::fill(&mut seed).map_err(|e| format!("random numbers: {e}"))?;
        machine.set_random_seed(seed);
        if settings.fake_sim {
            machine.insert_sim(sim.as_deref());
        }
        let mut machine = Rap(Box::new(machine));
        if settings.fake_sim {
            machine.find_network();
            if settings.fake_network && settings.internet {
                machine.correct_date();
            } else if !settings.fake_network {
                machine.leave_network();
            }
        }
        Ok(Self { machine, internet: Internet::with_secure(settings.internet, settings.https_proxy, settings.simplify_pages, authority, model.model.clone()), started: false, received: 0, lag })
    }

    pub fn set_message_centre(&mut self, centre: Option<crate::phones::Centre>) {
        self.internet.set_message_centre(centre);
    }

    /// What the user has switched since, see [`Settings::take_live`]. Returns whether the phone is online now and was not.
    pub fn take_over(&mut self, settings: &Settings) -> bool {
        let was = self.internet.is_on() && self.machine.has_network();
        self.internet.switch(settings.internet, settings.simplify_pages && self.machine.rap().is_some());
        match (self.machine.has_network(), settings.fake_sim && settings.fake_network) {
            (false, true) => self.machine.find_network(),
            (true, false) => self.machine.leave_network(),
            _ => {}
        }
        let online = settings.internet && self.machine.has_network() && !was;
        if online {
            self.machine.correct_date();
        }
        online
    }

    /// What its FM radio plays.
    pub fn play_radio(&mut self, radio: &mut crate::radio::Radio, now: u64, outputs: &mut VecDeque<Event>) {
        if let Rap(machine) = &self.machine {
            radio.step(machine.radio(), self.internet.is_on(), now, outputs);
        }
    }

    /// Pass on what the phone sends and gets over its data connection. After every run.
    pub fn exchange_packets(&mut self) {
        let machine = &mut self.machine;
        if !machine.is_connected() {
            return self.internet.reset();
        }
        let now = machine.duration();
        while let Some(packet) = machine.take_packet() {
            self.internet.from_phone(now, packet);
        }
        self.internet.poll(now);
        while machine.has_packet_room() {
            let Some(packet) = self.internet.to_phone() else { break };
            machine.send_packet(&packet);
        }
    }

    pub fn set_key(&mut self, key: Key, down: bool) {
        match &mut self.machine {
            Rap(m) => m.set_key(&key.name(), down),
            Dct3(m) => m.set_key(&key.name(), down),
        };
    }

    /// Copy the picture into `frame` if it is another one.
    pub fn new_picture(&mut self, frame: &mut Vec<u8>) -> bool {
        match &self.machine {
            Rap(m) => {
                let lcd = m.lcd.lock().unwrap();
                if lcd.received == self.received {
                    return false;
                }
                self.received = lcd.received;
                let new = lcd.picture();
                if *frame == *new {
                    return false;
                }
                frame.clear();
                frame.extend_from_slice(&new);
                self.started |= is_picture(frame);
            }
            Dct3(m) => {
                let serial = m.picture_serial();
                if serial == self.received {
                    return false;
                }
                self.received = serial;
                let (lcd, board) = (m.lcd(), m.board());
                let (colours, [width, height], [left, top]) = (board.colours[usize::from(!m.lit())], board.display(), board.border);
                let dots = (0..height + 2 * top).flat_map(|y| (0..width + 2 * left).map(move |x| (x, y)));
                let dark = |(x, y)| (left..left + width).contains(&x) && (top..top + height).contains(&y) && lcd.dark(x - left, y - top);
                let new: Vec<_> = dots.clone().flat_map(|dot| colours[usize::from(dark(dot))]).collect();
                if *frame == new {
                    return false;
                }
                // before the first picture the display is all empty or all dark
                let dark = dots.filter(|&dot| dark(dot)).count();
                self.started |= (1..width * height).contains(&dark);
                *frame = new;
            }
        }
        true
    }

    /// Is the display's backlight on? This does not switch the panel itself off.
    pub fn light(&self) -> bool {
        match &self.machine {
            Rap(m) => m.cbus.lock().unwrap().brightness() != 0,
            Dct3(m) => m.lit(),
        }
    }

    /// Display-light intensity, 0 to 100. DCT3 pictures already contain their unlit colours.
    pub fn brightness(&self) -> u8 {
        match &self.machine {
            Rap(m) => m.cbus.lock().unwrap().brightness(),
            Dct3(_) => 100,
        }
    }

    /// The keypad's backlight, independent of the display on a RAP phone.
    pub fn key_light(&self) -> bool {
        match &self.machine {
            Rap(m) => m.cbus.lock().unwrap().key_light(),
            Dct3(m) => m.lit(),
        }
    }

    /// Does its composer edit a tune? Read from the picture.
    pub fn composer(&self) -> bool {
        matches!(&self.machine, Dct3(m) if m.lcd().composer())
    }

    /// Is the panel on? Both families can show a picture without their backlight.
    pub fn lit(&self) -> bool {
        self.machine.rap().is_none_or(|m| m.lcd.lock().unwrap().on)
    }

    pub fn state(&mut self) -> State {
        if let Rap(m) = &self.machine {
            self.started |= m.guest_time() > m.board().started_after;
        }
        match (self.started, self.light()) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_keeps_what_a_start_a_pause_and_a_slow_device_cost() {
        let hz = Hz(1000);
        let start = SystemTime::now();
        let at = |seconds: f64| start + Duration::from_secs_f64(seconds);
        let lag = |seconds| Lag { hz, seen: start, guest: 0, seconds };
        // A start on a slow device takes 40 s for 15 s of the phone, then it runs 0.5 s in each second.
        let mut slow = lag(0.0);
        slow.count(at(40.0), 15_000);
        assert_eq!(slow.take(), 25);
        let given: u64 = (1..=100).map(|i| { slow.count(at(40.0 + f64::from(i)), 15_000 + i as u64 * 500); slow.take() }).sum();
        assert_eq!(given, 50);
        // A fast one is ahead after the start. That is saved, and the next start waits for it.
        let mut fast = lag(0.0);
        fast.count(at(5.0), 35_000);
        assert_eq!((fast.take(), fast.shows()), (0, at(35.0)));
        fast.count(at(65.0), 65_000);
        assert_eq!((fast.take(), fast.shows()), (0, at(65.0)), "it has caught up");
        // It stands still from 65 s on and is saved then: the pause is not lost.
        fast.count(at(100.0), 65_000);
        assert_eq!(fast.shows(), at(65.0));
        assert_eq!(fast.take(), 35);
        // Our own clock went back.
        fast.count(at(50.0), 65_000);
        assert_eq!(fast.take(), 0);
    }

    #[test]
    fn the_clock_of_a_3310_goes_through_the_registers() {
        assert_eq!(clock(registers(0x1234_5678_9ABC)), 0x1234_5678_9ABC);
    }

    #[test]
    fn a_3310_from_nokias_two_files_is_the_same_as_from_one() {
        let folder = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../firmware/nhm5/files"));
        let pair = ["0", "B"].map(|end| folder.join(format!("Nokia 3310 v6.39 (MCU + all PPM)/NHM5NY06.39{end}")));
        let whole = folder.join("3310 v6.39 Converted MCU+PPM B.fls");
        if !whole.exists() {
            return eprintln!("skipped: no firmware");
        }
        let board = nemu_family_dct3::Board::nhm5();
        assert!(first_image(&board, &pair).unwrap() == first_image(&board, &[whole]).unwrap());
    }
}
