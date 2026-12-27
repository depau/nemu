//! The thread that runs a phone, and the frontend's handle to it.

use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use nemu_family_rap::{clock::ClockAdvance, dsp::samples_at, CPU_HZ};

use crate::cable::{Cable, Plugged};
use crate::rm561::Rm561;
use crate::saver::Saver;
use crate::speed::{time, Governor, STARTING};
use crate::storage::{open_card, Settings, Storage};
use crate::{Key, Mixer, SCREEN};

/// How long the phone runs at a time, in cycles of its clock: 3.3 ms.
const SLICE: u64 = 768_000;
/// So far behind, the lost time is given up instead of caught up with.
const BEHIND: Duration = Duration::from_millis(100);
/// The shortest press, 100 ms of the phone's time. A tap can be over sooner than that.
const KEY_HOLD: u64 = CPU_HZ as u64 / 10;
/// If nothing ran for so long, the computer was asleep.
const ASLEEP: Duration = Duration::from_secs(10);
/// An alarm rings for 60 s.
const RINGING: Duration = Duration::from_secs(70);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Off,
    /// No picture yet.
    Starting,
    Running,
    /// The firmware has switched the display off.
    Sleeping,
    Paused,
    /// During a restart or turning off.
    Saving,
    Crashed,
}

impl State {
    pub fn on(self) -> bool {
        !matches!(self, State::Off | State::Crashed)
    }

    /// Runs at the target speed and takes keys.
    pub fn awake(self) -> bool {
        matches!(self, State::Running | State::Sleeping)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub state: State,
    /// Of the processor, in percent of a real phone, over the last second.
    pub speed: u32,
    /// Of the phone's clock, the same way. Below 100, time runs slow for the phone.
    pub clock: u32,
    /// What the user chose for the processor, [`crate::NO_LIMIT`] = as fast as possible.
    pub target: u32,
    pub vibrating: bool,
    /// The memory card is in the phone, or will be when it is switched on.
    pub card: bool,
    pub cable: Cable,
    /// How often a save has failed since [`Phone::open`]. A frontend that waits for a phone to
    /// turn off sees here that it does not.
    pub failed_saves: u32,
    /// What went wrong last, for the user, until it works or the phone starts again.
    pub error: Option<String>,
    /// Something the user should know once, until [`Phone::dismiss_notice`].
    pub notice: Option<String>,
}

/// The display as rows of RGB, one byte each.
pub struct Frame {
    pub size: [usize; 2],
    pub pixels: Vec<u8>,
    /// Counts the pictures.
    pub serial: u64,
}

struct Shared {
    status: Mutex<Status>,
    frame: Mutex<Frame>,
    mixer: Arc<Mutex<Mixer>>,
    /// Tells the frontend that status or frame have changed.
    changed: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn update(&self, change: impl FnOnce(&mut Status)) {
        let mut status = self.status.lock().unwrap();
        let before = status.clone();
        change(&mut status);
        let same = *status == before;
        drop(status);
        if !same {
            (self.changed)();
        }
    }

    fn set(&self, state: State) {
        self.mixer.lock().unwrap().still = !state.awake() && state != State::Starting;
        self.update(|s| {
            s.state = state;
            s.vibrating &= state.awake();
        });
    }
}

enum Order {
    Start,
    Card(bool),
    Cable(bool),
    Key(Key, bool),
    Pause(bool),
    Restart,
    TurnOff,
}

/// Files outside the folder of the phone.
#[derive(Default)]
pub struct Files {
    /// The folder with the firmware, for a new phone.
    pub firmware: Option<PathBuf>,
    /// The image of the memory card, made if it does not exist. Without it, a phone has the
    /// one in its folder.
    pub card: Option<PathBuf>,
}

/// A saved phone, on or off. Dropping it ends the phone without saving it.
pub struct Phone {
    shared: Arc<Shared>,
    orders: Option<Sender<Order>>,
    thread: Option<JoinHandle<()>>,
}

impl Phone {
    /// Open the phone in `folder`, and make one if there is none. `changed`
    /// is called from another thread when [`Phone::status`] or [`Phone::frame`] have changed.
    pub fn open(
        folder: &Path,
        files: Files,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let storage = Storage::open(folder)?;
        if storage.is_new() && files.firmware.is_none() {
            return Err("found no firmware for a new phone".into());
        }
        let settings = storage.settings()?;
        let status = Status {
            state: State::Off,
            speed: 0,
            clock: 0,
            target: 100,
            vibrating: false,
            card: files.card.is_some() || storage.card().exists(),
            cable: Cable::Unplugged,
            failed_saves: 0,
            error: None,
            notice: None,
        };
        let shared = Arc::new(Shared {
            status: Mutex::new(status),
            frame: Mutex::new(Frame { size: SCREEN, pixels: vec![0; SCREEN[0] * SCREEN[1] * 3], serial: 0 }),
            mixer: Arc::new(Mutex::new(Mixer::new())),
            changed: Box::new(changed),
        });
        let (orders, inbox) = mpsc::channel();
        let runner = Runner { shared: shared.clone(), storage: Arc::new(storage), settings, files, inbox };
        let thread = thread::Builder::new().name("nemu-phone".into()).spawn(move || runner.run());
        let thread = Some(thread.map_err(|e| e.to_string())?);
        Ok(Self { shared, orders: Some(orders), thread })
    }

    fn order(&self, order: Order) {
        // The thread ends only with this handle.
        let _ = self.orders.as_ref().unwrap().send(order);
    }

    /// Switch the phone on. After a crash it goes on from the last save.
    pub fn start(&self) {
        self.order(Order::Start);
    }

    /// Freeze the phone, with its clock and its sound, or let it go on.
    pub fn pause(&self, paused: bool) {
        self.order(Order::Pause(paused));
    }

    /// Save the phone, and boot it again. If it cannot be saved, it stays on.
    pub fn restart(&self) {
        self.order(Order::Restart);
    }

    /// Save the phone and end it. If it cannot be saved, it stays on.
    pub fn turn_off(&self) {
        self.order(Order::TurnOff);
    }

    /// Press or release a key. The phone sees every press for at least 100 ms.
    pub fn key(&self, key: Key, down: bool) {
        self.order(Order::Key(key, down));
    }

    /// Put the memory card in, or take it out. As with a real phone, what it is writing then
    /// is lost.
    pub fn insert_card(&self, inside: bool) {
        self.order(Order::Card(inside));
    }

    /// Plug the USB cable in for programs on this computer, or pull it out. Only while the
    /// phone is on.
    pub fn plug_cable(&self, plugged: bool) {
        self.order(Order::Cable(plugged));
    }

    /// The user has seen [`Status::notice`].
    pub fn dismiss_notice(&self) {
        self.shared.update(|s| s.notice = None);
    }

    /// The speed of the processor in percent, see [`Status::target`].
    pub fn set_target(&self, percent: u32) {
        self.shared.update(|s| s.target = percent.max(1));
    }

    pub fn status(&self) -> Status {
        self.shared.status.lock().unwrap().clone()
    }

    pub fn frame(&self) -> MutexGuard<'_, Frame> {
        self.shared.frame.lock().unwrap()
    }

    /// For the thread that plays the sound.
    pub fn mixer(&self) -> Arc<Mutex<Mixer>> {
        self.shared.mixer.clone()
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        self.orders = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The seconds since `seen`, which becomes now. None if the computer's clock went back.
fn passed(seen: &mut SystemTime) -> u64 {
    let now = SystemTime::now();
    let time = now.duration_since(std::mem::replace(seen, now)).unwrap_or_default();
    time.as_secs_f64().round() as u64
}

/// How a phone ended.
enum End {
    Off,
    Restart,
    Crashed(String),
    /// The frontend has dropped the phone.
    Dropped,
}

/// Everything that lives in the phone's thread. The machine is made there, and never leaves it.
struct Runner {
    shared: Arc<Shared>,
    storage: Arc<Storage>,
    settings: Settings,
    files: Files,
    inbox: Receiver<Order>,
}

impl Runner {
    fn run(self) {
        while let Ok(order) = self.inbox.recv() {
            match order {
                Order::Start => {}
                Order::Card(inside) => {
                    self.shared.update(|s| s.card = inside);
                    continue;
                }
                _ => continue,
            }
            let end = loop {
                match self.boot() {
                    Ok(End::Restart) => {}
                    end => break end,
                }
            };
            let (state, error) = match end {
                Ok(End::Dropped) => return,
                Ok(End::Crashed(e)) => (State::Crashed, Some(e)),
                Ok(_) => (State::Off, None),
                Err(e) => (State::Off, Some(format!("Could not start: {e}"))),
            };
            self.shared.update(|s| (s.error, s.cable) = (error, Cable::Unplugged));
            self.shared.set(state);
        }
    }

    fn boot(&self) -> Result<End, String> {
        self.shared.update(|s| s.error = None);
        *self.shared.mixer.lock().unwrap() = Mixer::new(); // its clock starts again too
        self.shared.set(State::Starting);
        let phone = Rm561::new(self.storage.load()?, self.files.firmware.as_deref(), &self.settings)?;
        Ok(self.drive(phone))
    }

    /// Put the card in or take it out, as [`Status::card`] says.
    fn card(&self, phone: &mut Rm561) {
        phone.machine.remove_card();
        if !self.shared.status.lock().unwrap().card {
            return;
        }
        let own = self.storage.card();
        let inserted = open_card(self.files.card.as_deref().unwrap_or(&own))
            .and_then(|file| phone.machine.insert_card(Box::new(file), false).map_err(|e| e.to_string()));
        if let Err(e) = inserted {
            self.shared.update(|s| (s.card, s.error) = (false, Some(format!("No memory card: {e}"))));
        }
    }

    /// Plug the cable in or pull it out.
    fn cable(&self, phone: &mut Rm561, plugged: bool) -> Option<Plugged> {
        phone.machine.unplug_usb();
        let cable = plugged.then(|| Plugged::new(&mut phone.machine)).transpose();
        let error = cable.as_ref().err().map(|e| format!("Could not plug in the cable: {e}"));
        let mut cable = cable.ok().flatten();
        let state = cable.as_mut().map_or(Cable::Unplugged, Plugged::poll);
        self.shared.update(|s| {
            s.cable = state;
            s.error = error.or(s.error.take());
        });
        cable
    }

    /// Save the phone. If that fails, say so.
    fn save(&self, phone: &Rm561, saver: &mut Saver) -> bool {
        self.shared.set(State::Saving);
        saver.finish();
        let (flash, rtc) = phone.machine.saved();
        let error = self.storage.save(&flash, rtc, SystemTime::now()).err();
        let saved = error.is_none();
        self.shared.update(|s| {
            s.failed_saves += u32::from(!saved);
            s.error = error.map(|e| format!("Could not save: {e}"));
        });
        saved
    }

    /// Go on with a save that does not hold up the phone.
    fn background_save(&self, saver: &mut Saver, phone: &Rm561) {
        const FAILED: &str = "Could not save: ";
        match saver.step(&phone.machine) {
            None => {}
            Some(Ok(())) => self.shared.update(|s| {
                s.error.take_if(|e| e.starts_with(FAILED));
            }),
            Some(Err(e)) => self.shared.update(|s| s.error = Some(format!("{FAILED}{e}"))),
        }
    }

    /// Say what the user should know about a correction of the phone's clock.
    fn tell(&self, advance: ClockAdvance) {
        let notice = match advance {
            ClockAdvance::Done { missed: Some(at), .. } => {
                format!("The alarm at {:02}:{:02} was missed.", at.hour, at.minute)
            }
            ClockAdvance::Refused => "The phone's clock is behind. A restart corrects it.".into(),
            _ => return,
        };
        self.shared.update(|s| s.notice = Some(notice));
    }

    fn drive(&self, mut phone: Rm561) -> End {
        // Presses and releases that the phone has not seen yet. A release waits until the key
        // was down for KEY_HOLD, and what comes after it waits behind it.
        let mut keys = VecDeque::new();
        // The keys that are down, for the frontend; and when they went down, for the phone.
        let mut held: Vec<Key> = Vec::new();
        let mut pressed: Vec<(Key, u64)> = Vec::new();
        let mut governor = Governor::new();
        self.card(&mut phone);
        let plugged = self.shared.status.lock().unwrap().cable != Cable::Unplugged; // before a restart
        let mut cable = if plugged { self.cable(&mut phone, true) } else { None };
        let mut saver = Saver::new(self.storage.clone());
        // The phone ran last at `seen`. Its clock is `behind` by so many seconds, since a pause
        // that ended at `resumed`.
        let (mut seen, mut behind, mut resumed) = (SystemTime::now(), 0, Instant::now());
        let mut advance = phone.machine.clock_advance();
        let mut paused = false;
        // The phone's time at `wall` was `base`. Its clock runs like ours from there.
        let (mut wall, mut base, mut paced) = (Instant::now(), 0, false);
        // The start of the second over which the speeds are measured.
        let (mut second, mut time_then, mut work_then) = (wall, 0, 0);
        loop {
            loop {
                let order = if paused && saver.busy(&phone.machine) {
                    self.background_save(&mut saver, &phone);
                    let wait = Duration::from_millis(20);
                    match self.inbox.recv_timeout(wait) {
                        Err(RecvTimeoutError::Timeout) => continue,
                        order => order.map_err(|_| TryRecvError::Disconnected),
                    }
                } else if paused {
                    self.inbox.recv().map_err(|_| TryRecvError::Disconnected)
                } else {
                    self.inbox.try_recv()
                };
                match order {
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return End::Dropped,
                    Ok(Order::Key(key, true)) => {
                        if !paused && phone.state().awake() && !held.contains(&key) {
                            held.push(key);
                            keys.push_back((key, true));
                        }
                    }
                    Ok(Order::Key(key, false)) => {
                        if let Some(i) = held.iter().position(|&k| k == key) {
                            held.swap_remove(i);
                            keys.push_back((key, false));
                        }
                    }
                    Ok(Order::Pause(true)) => paused = phone.state().awake(),
                    Ok(Order::Pause(false)) => {
                        if paused {
                            behind += passed(&mut seen);
                            resumed = Instant::now();
                        }
                        paused = false;
                        paced = false;
                        (second, time_then, work_then) =
                            (Instant::now(), phone.machine.guest_time(), phone.machine.cpu.icount);
                    }
                    Ok(order @ (Order::Restart | Order::TurnOff)) => {
                        behind += passed(&mut seen);
                        // What the phone cannot do any more is in the save.
                        phone.machine.advance_clock(std::mem::take(&mut behind));
                        if self.save(&phone, &mut saver) {
                            return if matches!(order, Order::Restart) { End::Restart } else { End::Off };
                        }
                        paced = false;
                    }
                    Ok(Order::Card(inside)) => {
                        self.shared.update(|s| s.card = inside);
                        self.card(&mut phone);
                    }
                    Ok(Order::Cable(plugged)) => {
                        if plugged != cable.is_some() {
                            cable = self.cable(&mut phone, plugged);
                        }
                    }
                    Ok(Order::Start) => {}
                }
                self.shared.set(if paused { State::Paused } else { phone.state() });
            }

            let machine = &mut phone.machine;
            let before = machine.guest_time();
            while let Some(&(key, down)) = keys.front() {
                if down {
                    pressed.push((key, before));
                } else {
                    let i = pressed.iter().position(|p| p.0 == key).expect("it was pressed before");
                    if before < pressed[i].1 + KEY_HOLD {
                        break;
                    }
                    pressed.swap_remove(i);
                }
                phone.set_key(key, down);
                keys.pop_front();
            }

            let machine = &mut phone.machine;
            let (icount, skipped) = (machine.cpu.icount, machine.cpu.skipped);
            let count = SLICE * u64::from(governor.percent) / 100;
            let began = Instant::now();
            let ran = catch_unwind(AssertUnwindSafe(|| machine.run(count as usize)));
            let took = began.elapsed();
            match ran {
                Ok(Ok(())) => {}
                Ok(Err(e)) => return End::Crashed(format!("{e} at 0x{:08X}", machine.pc())),
                Err(_) => return End::Crashed("a fault in Nemu itself".into()), // told on stderr
            }
            if machine.powered_off() {
                if self.save(&phone, &mut saver) {
                    return End::Off;
                }
                paused = true; // going on tries again
                self.shared.set(State::Paused);
                continue;
            }
            let work = (machine.cpu.icount - icount) - (machine.cpu.skipped - skipped);
            let guest = machine.guest_time();
            let target = self.shared.status.lock().unwrap().target;
            // With a slower processor the first boot of a new phone hangs before the display
            // lights up.
            let target = if phone.state().awake() { target } else { STARTING };
            if governor.slice(guest - before, work, took, target) {
                phone.machine.set_cpu_speed(governor.percent);
            }

            let outputs = phone.machine.take_outputs();
            let mut mixer = self.shared.mixer.lock().unwrap();
            mixer.push(samples_at(guest), outputs);
            let vibrating = mixer.vibra > 0;
            let quiet = !mixer.sounds() && mixer.vibra == 0;
            drop(mixer);
            let mut frame = self.shared.frame.lock().unwrap();
            let new = phone.new_picture(&mut frame.pixels);
            frame.serial += u64::from(new);
            drop(frame);
            if new {
                (self.shared.changed)();
            }

            if seen.elapsed().is_ok_and(|t| t > ASLEEP) {
                behind += passed(&mut seen);
                resumed = Instant::now();
            }
            seen = SystemTime::now();
            // A new time would stop an alarm that rings.
            if behind > 0 && (quiet || resumed.elapsed() > RINGING) {
                phone.machine.advance_clock(std::mem::take(&mut behind));
            }
            let progress = phone.machine.clock_advance();
            if progress != advance {
                advance = progress;
                self.tell(progress);
            }
            if behind == 0 && phone.state().awake() {
                self.background_save(&mut saver, &phone);
            }

            let now = Instant::now();
            let state = phone.state();
            let cable = cable.as_mut().map_or(Cable::Unplugged, Plugged::poll);
            let measured = now - second;
            self.shared.update(|s| {
                s.state = state;
                s.vibrating = vibrating;
                s.cable = cable;
                if measured >= Duration::from_secs(1) {
                    let icount = phone.machine.cpu.icount;
                    let percent = |cycles| (time(cycles).as_secs_f64() / measured.as_secs_f64() * 100.0).round() as u32;
                    (s.speed, s.clock) = (percent(icount - work_then), percent(guest - time_then));
                    (second, time_then, work_then) = (now, guest, icount);
                }
            });

            // A start does not wait, and the clock counts from its end.
            let due = wall + time(guest - base);
            if !paced || !state.awake() || now > due + BEHIND {
                paced = state.awake();
                (wall, base) = (now, guest);
            } else {
                thread::sleep(due.saturating_duration_since(now));
            }
        }
    }
}
