//! The thread that runs a phone, and the frontend's handle to it.

use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use nemu_family_rap::{clock::ClockAdvance, dsp::samples_at, identity::Oddity, CPU_HZ};

use crate::cable::{Cable, Plugged};
use crate::phones::described;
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
    /// Million instructions in the last second.
    pub megahertz: u32,
    /// The drive of the vibra motor, 0x7FFF = 100 %, below 0 it brakes.
    pub vibra: i16,
    /// It makes a sound, and that is music or voice.
    pub sounds: bool,
    pub music: bool,
    /// Its firmware switched it off, and perhaps because it does not accept its IMEI.
    pub off_by_itself: bool,
    pub refuses_imei: bool,
    /// [`crate::Phones`] has changed something that the phone reads at its start.
    pub needs_restart: bool,
    /// Why the last start or save failed, and why it crashed, each until that works.
    pub start_error: Option<String>,
    pub save_error: Option<String>,
    pub crash: Option<String>,
    /// When it was saved, in milliseconds since 1970; 0 = never by Nemu.
    pub saved_at: u64,
    /// The serial of the frame.
    pub pictures: u64,
    /// Counts the changes of the texts and of `saved_at`.
    pub texts: u32,
    /// How often a save has failed since [`Phone::open`]. A frontend that waits for a phone to
    /// turn off sees here that it does not.
    pub failed_saves: u32,
    /// What went wrong last, for the user, until it works or the phone starts again.
    pub error: Option<String>,
    /// Something the user should know once, until [`Phone::dismiss_notice`].
    pub notice: Option<String>,
}

impl Status {
    fn texts(&self) -> impl PartialEq + '_ {
        (&self.error, &self.notice, &self.start_error, &self.save_error, &self.crash, self.saved_at)
    }
}

/// Who has a phone. Called in the phone's thread, `changed` also for changes that the frontend
/// made itself.
pub(crate) trait Owner: Send + Sync {
    /// The status or the frame has changed.
    fn changed(&self) {}
    /// The phone is about to boot: with what?
    fn boots(&self) -> Result<Settings, String>;
    /// Translate hot code of the phone, where the computer can?
    fn jit(&self) -> bool;
    /// Did the start get to a phone that can be used?
    fn started(&self, _well: bool) {}
}

/// The owner of a phone that is alone.
struct Alone<F> {
    settings: Settings,
    jit: bool,
    changed: F,
}

impl<F: Fn() + Send + Sync> Owner for Alone<F> {
    fn changed(&self) {
        (self.changed)();
    }

    fn boots(&self) -> Result<Settings, String> {
        Ok(self.settings.clone())
    }

    fn jit(&self) -> bool {
        self.jit
    }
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
    /// What the phone was booted with last.
    booted: Mutex<Option<Settings>>,
    owner: Box<dyn Owner>,
    /// Counts the changes of status and frame. `None` = closed.
    changes: Mutex<Option<u64>>,
    bell: Condvar,
}

impl Shared {
    fn changed(&self) {
        if let Some(count) = &mut *self.changes.lock().unwrap() {
            *count += 1;
        }
        self.bell.notify_all();
        self.owner.changed();
    }

    fn update(&self, change: impl FnOnce(&mut Status)) {
        let mut status = self.status.lock().unwrap();
        let before = status.clone();
        change(&mut status);
        if status.texts() != before.texts() {
            status.texts = status.texts.wrapping_add(1);
        }
        let same = *status == before;
        drop(status);
        if !same {
            self.changed();
        }
    }

    fn set(&self, state: State) {
        self.mixer.lock().unwrap().still = !state.awake() && state != State::Starting;
        self.update(|s| {
            s.state = state;
            s.vibrating &= state.awake();
            if !state.awake() {
                (s.vibra, s.sounds, s.music) = (0, false, false);
            }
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
    /// Save now and go on.
    Save(Sender<Result<(), String>>),
    /// End without saving; the sender is dropped when that is done.
    Discard(Sender<()>),
}

/// What the phone needs besides its folder.
#[derive(Default)]
pub struct Files {
    /// The folder with the firmware, for a new phone.
    pub firmware: Option<PathBuf>,
    /// The image of the memory card, made if it does not exist. Without it, a phone has the
    /// one in its folder.
    pub card: Option<PathBuf>,
    /// Never translate code, which is slower and needs nothing special of the computer.
    pub no_jit: bool,
}

/// A saved phone, on or off. Dropping it ends the phone without saving it.
pub struct Phone {
    shared: Arc<Shared>,
    orders: Mutex<Option<Sender<Order>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
    storage: Mutex<Option<Arc<Storage>>>,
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
        let (settings, jit) = (described(folder).map_or_else(|| storage.settings(), Ok)?, !files.no_jit);
        Self::of(storage, files, Box::new(Alone { settings, jit, changed }))
    }

    pub(crate) fn of(storage: Storage, files: Files, owner: Box<dyn Owner>) -> Result<Self, String> {
        let status = Status {
            state: State::Off,
            speed: 0,
            clock: 0,
            target: 100,
            vibrating: false,
            card: files.card.is_some() || storage.card().exists(),
            cable: Cable::Unplugged,
            megahertz: 0,
            vibra: 0,
            sounds: false,
            music: false,
            off_by_itself: false,
            refuses_imei: false,
            needs_restart: false,
            start_error: None,
            save_error: None,
            crash: None,
            saved_at: storage.saved_at(),
            pictures: 0,
            texts: 0,
            failed_saves: 0,
            error: None,
            notice: None,
        };
        let shared = Arc::new(Shared {
            status: Mutex::new(status),
            frame: Mutex::new(Frame { size: SCREEN, pixels: vec![0; SCREEN[0] * SCREEN[1] * 3], serial: 0 }),
            mixer: Arc::new(Mutex::new(Mixer::new())),
            booted: Mutex::new(None),
            owner,
            changes: Mutex::new(Some(1)),
            bell: Condvar::new(),
        });
        let (orders, inbox) = mpsc::channel();
        let storage = Arc::new(storage);
        let runner = Runner { shared: shared.clone(), storage: storage.clone(), files, inbox };
        let thread = thread::Builder::new().name("nemu-phone".into()).spawn(move || runner.run());
        let thread = Some(thread.map_err(|e| e.to_string())?);
        let (orders, storage) = (Mutex::new(Some(orders)), Mutex::new(Some(storage)));
        Ok(Self { shared, orders, thread: Mutex::new(thread), storage })
    }

    fn order(&self, order: Order) {
        if let Some(orders) = &*self.orders.lock().unwrap() {
            let _ = orders.send(order);
        }
    }

    /// End the phone without saving it, and let go of its folder. Only the last status and
    /// picture stay.
    pub fn close(&self) {
        *self.orders.lock().unwrap() = None;
        if let Some(thread) = self.thread.lock().unwrap().take() {
            let _ = thread.join();
        }
        *self.storage.lock().unwrap() = None;
        *self.shared.changes.lock().unwrap() = None;
        self.shared.bell.notify_all();
    }

    /// Wait until status or frame have changed since `seen`, at most this long. Returns the new
    /// count, or `None` if the phone is closed.
    pub fn wait_for_change(&self, seen: u64, most: Duration) -> Option<u64> {
        let changes = self.shared.changes.lock().unwrap();
        let same = |count: &mut Option<u64>| *count == Some(seen);
        *self.shared.bell.wait_timeout_while(changes, most, same).unwrap().0
    }

    /// Let [`Phone::wait_for_change`] return, for something that the frontend adds.
    pub fn wake(&self) {
        self.shared.changed();
    }

    /// Save the phone and turn it off, if it is on. An error means that it stays on.
    pub(crate) fn turn_off_and_wait(&self) -> Result<(), String> {
        let failed = self.with_status(|s| s.failed_saves);
        self.turn_off();
        let mut seen = 0;
        while self.with_status(|s| s.state.on()) {
            if self.with_status(|s| s.failed_saves) != failed {
                return Err(self.with_status(|s| s.save_error.clone()).unwrap_or_default());
            }
            let Some(count) = self.wait_for_change(seen, Duration::from_secs(1)) else { break };
            seen = count;
        }
        Ok(())
    }

    /// End the phone without saving it, and wait for that.
    pub(crate) fn discard(&self) {
        let (done, ended) = mpsc::channel();
        self.order(Order::Discard(done));
        let _ = ended.recv(); // there is only silence at the end
    }

    /// Its contents are gone.
    pub(crate) fn was_erased(&self) {
        self.shared.update(|s| {
            s.saved_at = 0;
            (s.error, s.start_error, s.save_error, s.crash) = (None, None, None, None);
            (s.off_by_itself, s.refuses_imei) = (false, false);
        });
    }

    /// Save the phone now, while it goes on, and wait for it.
    pub fn save(&self) -> Result<(), String> {
        if !self.with_status(|s| s.state.on()) {
            return Ok(());
        }
        let (done, result) = mpsc::channel();
        self.order(Order::Save(done));
        // No answer: it has ended since, and was saved then, or crashed.
        result.recv().unwrap_or_else(|_| match self.with_status(|s| s.state) {
            State::Crashed => Err("the phone has crashed".into()),
            _ => Ok(()),
        })
    }

    /// Read the saved phone while nothing can write it.
    pub(crate) fn hold_storage<T>(&self, read: impl FnOnce() -> T) -> T {
        let storage = self.storage.lock().unwrap();
        let _held = storage.as_ref().map(|s| s.hold());
        read()
    }

    /// Does it run with these settings?
    pub(crate) fn compare(&self, settings: &Settings) {
        let other = self.shared.booted.lock().unwrap().as_ref().is_some_and(|b| b != settings);
        self.shared.update(|s| s.needs_restart = other && s.state.on());
    }

    /// Without a copy.
    pub fn with_status<T>(&self, read: impl FnOnce(&Status) -> T) -> T {
        read(&self.shared.status.lock().unwrap())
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
        self.close();
    }
}

/// The seconds since `seen`, which becomes now. None if the computer's clock went back.
fn passed(seen: &mut SystemTime) -> u64 {
    let now = SystemTime::now();
    let time = now.duration_since(std::mem::replace(seen, now)).unwrap_or_default();
    time.as_secs_f64().round() as u64
}

pub(crate) fn milliseconds(time: SystemTime) -> u64 {
    time.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

const FAULT: &str = "a fault in Nemu itself";

/// How a phone ended.
enum End {
    Off,
    OffByItself,
    Discarded(#[expect(dead_code, reason = "dropping it is the answer")] Sender<()>),
    Restart,
    Crashed(String),
    /// The frontend has dropped the phone.
    Dropped,
}

/// Everything that lives in the phone's thread. The machine is made there, and never leaves it.
struct Runner {
    shared: Arc<Shared>,
    storage: Arc<Storage>,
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
                Order::Discard(_done) => {
                    self.shared.set(State::Off); // it may have crashed
                    continue;
                }
                _ => continue, // a save that waits for an answer gets none
            }
            let end = loop {
                match catch_unwind(AssertUnwindSafe(|| self.boot())) {
                    Ok(Ok(End::Restart)) => {}
                    Ok(end) => break end,
                    Err(_) => break Ok(End::Crashed(FAULT.into())),
                }
            };
            let (state, error) = match &end {
                Ok(End::Crashed(e)) => (State::Crashed, Some(e.clone())),
                Ok(_) => (State::Off, None),
                Err(e) => (State::Off, Some(format!("Could not start: {e}"))),
            };
            let locks = |s: &Settings| s.identity.oddities().contains(&Oddity::ImeiLocks);
            let refuses_imei = matches!(end, Ok(End::OffByItself))
                && self.shared.booted.lock().unwrap().as_ref().is_some_and(locks);
            if end.is_err() || refuses_imei {
                self.shared.owner.started(false);
            }
            self.shared.update(|s| {
                (s.error, s.cable, s.needs_restart) = (error, Cable::Unplugged, false);
                (s.off_by_itself, s.refuses_imei) = (matches!(end, Ok(End::OffByItself)), refuses_imei);
                match &end {
                    Ok(End::Crashed(e)) => s.crash = Some(e.clone()),
                    Err(e) => s.start_error = Some(e.clone()),
                    _ => {}
                }
            });
            self.shared.set(state);
            if let Ok(End::Dropped) = end {
                return;
            }
        }
    }

    fn boot(&self) -> Result<End, String> {
        self.shared.update(|s| {
            (s.error, s.start_error, s.save_error, s.crash) = (None, None, None, None);
            (s.off_by_itself, s.refuses_imei, s.needs_restart) = (false, false, false);
        });
        *self.shared.mixer.lock().unwrap() = Mixer::new(); // its clock starts again too
        self.shared.set(State::Starting);
        let settings = self.shared.owner.boots()?;
        *self.shared.booted.lock().unwrap() = Some(settings.clone());
        let phone = Rm561::new(self.storage.load()?, self.files.firmware.as_deref(), &settings, self.shared.owner.jit())?;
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
        let result = self.storage.save(&flash, rtc, SystemTime::now());
        let saved = result.is_ok();
        self.shared.update(|s| s.failed_saves += u32::from(!saved));
        self.saved(result);
        saved
    }

    fn saved(&self, result: Result<(), String>) {
        const FAILED: &str = "Could not save: ";
        self.shared.update(|s| match result {
            Ok(()) => {
                s.error.take_if(|e| e.starts_with(FAILED));
                (s.save_error, s.saved_at) = (None, milliseconds(SystemTime::now()));
            }
            Err(e) => (s.error, s.save_error) = (Some(format!("{FAILED}{e}")), Some(e)),
        });
    }

    /// Go on with a save that does not hold up the phone.
    fn background_save(&self, saver: &mut Saver, phone: &Rm561) {
        if let Some(result) = saver.step(&phone.machine) {
            self.saved(result);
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
        let (mut paused, mut started) = (false, false);
        // The phone's time at `wall` was `base`. Its clock runs like ours from there.
        let (mut wall, mut base, mut paced) = (Instant::now(), 0, false);
        let mut heard = false;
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
                    Ok(Order::Discard(done)) => return End::Discarded(done),
                    Ok(Order::Save(done)) => {
                        if !paused {
                            phone.machine.advance_clock(std::mem::take(&mut behind));
                        }
                        saver.ask(done);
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
                failed => {
                    if !started {
                        self.shared.owner.started(false);
                    }
                    return End::Crashed(match failed {
                        Ok(Err(e)) => format!("{e} at 0x{:08X}", machine.pc()),
                        _ => FAULT.into(), // told on stderr
                    });
                }
            }
            if machine.powered_off() {
                if self.save(&phone, &mut saver) {
                    return End::OffByItself;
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
            let (vibra, sounds, music) = (mixer.vibra, mixer.sounds(), mixer.streams());
            drop(mixer);
            let mut frame = self.shared.frame.lock().unwrap();
            let new = phone.new_picture(&mut frame.pixels);
            frame.serial += u64::from(new);
            let pictures = frame.serial;
            drop(frame);
            if !started && phone.state().awake() {
                started = true;
                self.shared.owner.started(true);
            }

            if seen.elapsed().is_ok_and(|t| t > ASLEEP) {
                behind += passed(&mut seen);
                resumed = Instant::now();
            }
            seen = SystemTime::now();
            // A new time would stop an alarm that rings.
            if behind > 0 && (!sounds && vibra == 0 || resumed.elapsed() > RINGING) {
                phone.machine.advance_clock(std::mem::take(&mut behind));
            }
            let progress = phone.machine.clock_advance();
            if progress != advance {
                advance = progress;
                self.tell(progress);
            }
            if saver.asked() || behind == 0 && phone.state().awake() {
                self.background_save(&mut saver, &phone);
            }

            let now = Instant::now();
            let state = phone.state();
            let cable = cable.as_mut().map_or(Cable::Unplugged, Plugged::poll);
            let measured = now - second;
            self.shared.update(|s| {
                s.state = state;
                (s.vibra, s.sounds, s.music) = (vibra, sounds, music);
                (s.vibrating, s.pictures) = (vibra > 0, pictures);
                s.cable = cable;
                if measured >= Duration::from_secs(1) {
                    let icount = phone.machine.cpu.icount;
                    let percent = |cycles| (time(cycles).as_secs_f64() / measured.as_secs_f64() * 100.0).round() as u32;
                    (s.speed, s.clock) = (percent(icount - work_then), percent(guest - time_then));
                    s.megahertz = ((icount - work_then) as f64 / measured.as_secs_f64() / 1e6).round() as u32;
                    (second, time_then, work_then) = (now, guest, icount);
                }
            });

            // A start does not wait before the phone can be heard, and the clock counts from there.
            heard |= sounds || vibra != 0;
            let waits = heard || state.awake();
            let due = wall + time(guest - base);
            if !paced || !waits || now > due + BEHIND {
                paced = waits;
                (wall, base) = (now, guest);
            } else {
                thread::sleep(due.saturating_duration_since(now));
            }
        }
    }
}
