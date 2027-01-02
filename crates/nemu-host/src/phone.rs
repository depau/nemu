//! The thread that runs a phone, and the frontend's handle to it.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs::File;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use nemu_core::{CameraFrame, Event, Output, Plane};
use nemu_family_rap::{clock::ClockAdvance, identity::Oddity, RapMachine, Restart};
use nemu_usb::files::{Error, Outcome, Place, Request};
use nemu_group::PhoneEntry;
use serde_json::Value;

use crate::adapter::{AdapterState, Radio};
use crate::code;
use crate::cable::{Cable, End, Plugged};
use crate::certificates::Authority;
use crate::complain::complain;
use crate::device::{Chosen, Shown};
use crate::files::{answer, Job, Jobs, Part};
use crate::firmware::newest_in;
use crate::machine::{AnyMachine, local_time, Machine};
use crate::phones::{Hub, Mail, Sending};
use crate::model::{self, Board, Model};
use crate::phones::described;
use crate::radio::{self, Station};
use crate::range::{InRange, RangeProblem, Range, View, Waiting, FOLLOW};
use crate::serial;
use crate::saver::Saver;
use crate::sharing::{Membership, Sharing};
use crate::speed::{Governor, STARTING};
use crate::storage::{open_card, reason, Saved, Settings, SnapshotSettings, Storage};
use crate::{Key, Mixer, Recording};

#[path = "snapshot.rs"]
pub(crate) mod snapshot;
#[cfg(test)]
#[path = "shut_down_tests.rs"]
mod shut_down_tests;
pub use snapshot::{RestoreOutcome, Snapshot, SnapshotError, SnapshotInfo};
use snapshot::{Input, Source};

/// How long the phone runs at a time, in microseconds of its time.
const SLICE: u64 = 3_300;
/// So far behind, the lost time is given up instead of caught up with.
const BEHIND: Duration = Duration::from_millis(100);
/// The shortest press, in milliseconds of the phone's time. A tap can be over sooner than that.
const KEY_HOLD: u64 = 100;
/// If nothing ran for so long, the computer was asleep.
const ASLEEP: u64 = 10;
/// So long without a card, or the phone does not notice that another one is in. In milliseconds of its time.
const NO_CARD: u64 = 500;
/// At most so often, say how far copying is.
const PROGRESS: Duration = Duration::from_millis(200);
/// An alarm rings for 60 s.
const RINGING: Duration = Duration::from_secs(70);
/// A phone that restarts itself so soon after it did that before would do it for ever. Of its time.
const AGAIN: Duration = Duration::from_secs(60);
/// While the phone stands still, look so often whether others say something over Bluetooth.
const LISTEN: Duration = Duration::from_millis(10);

/// What switches a phone off, as its user would do it: a key, whether it goes down, and how long to wait then, in milliseconds
/// of the phone's time. All of it again and again until the phone is off.
fn power_steps(model: &Model) -> Vec<(Key, bool, u64)> {
    let Some(power) = model.power_key() else { return vec![] };
    let has = |key: Key| model.keys().any(|name| name == key.name());
    let mut steps = vec![];
    // The 5310 says "End call first".
    if power != Key::End && has(Key::End) {
        steps.extend([(Key::End, true, 200), (Key::End, false, 1000)]);
    }
    // The first time this can go to something else, like a game that the phone leaves.
    steps.extend([(power, true, 5000), (power, false, 1000)]);
    // The key lock can stop the power key, and says "Press Unlock and then *".
    if has(Key::Centre) {
        steps.extend([(Key::Centre, true, 200), (Key::Centre, false, 500), (Key::Star, true, 200), (Key::Star, false, 500)]);
    }
    steps
}

/// The sound of a call may pile up so far, in samples of the phone's clock: 0.2 s.
const EAR: u64 = nemu_core::SAMPLE_RATE / 5;
/// Ask the phone for its next alarm so often, in seconds of its time, for when the user pauses it.
const ASK_ALARM: u64 = 60;
/// Before it rests, the phone runs for so long, in milliseconds of its time: it answers when its next
/// alarm is.
const REST: u64 = 100;
/// It waits so long at most for that answer, and for the clock and the alarm in flash to match, in seconds.
const REST_AT_LAST: u64 = 4;
/// The same while its clock is still to be set.
const CLOCK_AT_LAST: u64 = 70;
/// It does not rest if an alarm is due so soon, in seconds, but only so long after that. An alarm rings for
/// 60 s, and then there may be a snoozed one.
const SOON: u64 = 15 * 60;
const RUNG: u64 = 100;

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

    /// Runs at the target speed.
    pub fn awake(self) -> bool {
        matches!(self, State::Running | State::Sleeping)
    }

    /// The keys reach the phone: while it starts, each one only as a short press.
    pub fn takes_keys(self) -> bool {
        matches!(self, State::Running | State::Sleeping | State::Starting)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub state: State,
    /// The display is on. Already while the phone is [`State::Starting`], for its animation.
    pub lit: bool,
    /// The display's backlight is on. The panel can show a picture without it.
    pub light: bool,
    /// The display's backlight, 0 to 100. DCT3 pictures already contain their unlit colours, so use 100.
    pub brightness: u8,
    /// The keypad's backlight, independent of the display on a RAP phone.
    pub key_light: bool,
    /// A slide phone is open, see [`Phone::slide`]. True for the others.
    pub open: bool,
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
    /// The phone's Bluetooth is on.
    pub bluetooth: bool,
    /// The phone wants to know what the camera of this device sees, see [`Phone::camera_frame`].
    pub wants_camera: bool,
    /// The phone wants to know what the microphone of this device hears, see [`Phone::hear`].
    pub wants_microphone: bool,
    /// The other phones in Bluetooth range.
    pub in_range: Arc<[InRange]>,
    /// What the phone calls itself over Bluetooth, "" while that is off.
    pub bluetooth_name: String,
    /// It is [`State::Paused`] because of this phone, not because the user paused it.
    pub waiting: Option<Waiting>,
    /// Why it does not see others that should be in range.
    pub range_problem: Option<RangeProblem>,
    /// The phone is on and uses a USB adapter for its Bluetooth, so it is not in that range.
    pub adapter: Option<AdapterState>,
    /// The request to the phone that is running, see [`Phone::request`], and how many bytes it has
    /// copied, or contacts read.
    pub progress: Option<(u64, u64)>,
    /// Counts the results of requests.
    pub results: u32,
    /// Million instructions in the last second.
    pub megahertz: u32,
    /// The drive of the vibra motor, 0x7FFF = 100 %, below 0 it brakes.
    pub vibra: i16,
    /// It makes a sound, and that is music or voice.
    pub sounds: bool,
    pub music: bool,
    /// It stands still because of [`Phone::rest`], and all that could be saved is.
    pub rests: bool,
    /// It is [`State::Paused`] because of [`Phone::pause`]; it may rest, too.
    pub paused_by_user: bool,
    /// When its alarm clock rings next, in milliseconds since 1970, as far as Nemu knows.
    pub alarm: Option<u64>,
    /// Its firmware switched it off, and perhaps because it does not accept its IMEI.
    pub off_by_itself: bool,
    pub refuses_imei: bool,
    /// The phone switches itself off because the user wants that, see [`Phone::shut_down`]. True: then it starts again.
    pub shuts_down: Option<bool>,
    /// [`crate::Phones`] has changed something that the phone reads at its start.
    pub needs_restart: bool,
    /// Why the last start or save failed, and why it crashed, each until that works.
    pub start_error: Option<String>,
    pub save_error: Option<String>,
    pub crash: Option<String>,
    /// Why there is no card or no cable, until the user tries again.
    pub card_error: Option<String>,
    pub cable_error: Option<String>,
    /// The phone's serial port is on, and where its cable ends on this computer. Only a DCT3
    /// phone has one; a RAP phone answers with `serialError`.
    pub serial: Option<String>,
    /// Why there is no serial port, until the user tries again.
    pub serial_error: Option<String>,
    /// When it was saved, in milliseconds since 1970; 0 = never by Nemu.
    pub saved_at: u64,
    /// The serial of the frame.
    pub pictures: u64,
    /// Its composer edits a tune.
    pub composer: bool,
    /// What its own firmware holds for the Net Monitor: true, false, or `None` when Nemu cannot
    /// know, because it never started the phone or the phone is of another family.
    pub net_monitor: Option<bool>,
    /// How long the recording of the display and the sound has come, in milliseconds of the
    /// phone's time, see [`Phone::record`]. 0 while there is none.
    pub recording: u64,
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
        let ports = match self.cable {
            Cable::Unplugged | Cable::Nemu(_) => None,
            Cable::Waiting(ports) | Cable::NoNetwork(ports) => Some((ports, None)),
            Cable::Connected(ports, computer) => Some((ports, Some(computer))),
        };
        let errors = (
            &self.start_error,
            &self.save_error,
            &self.crash,
            &self.card_error,
            &self.cable_error,
            &self.serial,
            &self.serial_error,
        );
        let range = (self.bluetooth, &self.bluetooth_name, &self.in_range, &self.waiting, &self.range_problem, &self.adapter);
        (&self.error, &self.notice, errors, self.saved_at, ports, range, self.alarm)
    }
}

/// Who has a phone. Called in the phone's thread, `changed` also for changes that the frontend
/// made itself.
pub(crate) trait Owner: Send + Sync {
    /// The status or the frame has changed.
    fn changed(&self) {}
    /// The phone is about to boot: with what?
    fn boots(&self) -> Result<Settings, String>;
    /// The Net Monitor choice has been taken: applied to the phone, or found already held by it.
    /// `held` is that value. A choice made again meanwhile is not lost: only the previous one
    /// is gone, and only if it is still `held`.
    fn took_monitor(&self, _held: bool) {}
    /// Current host settings without booting, saving or changing the phone's description.
    fn settings(&self) -> Result<Settings, String>;
    /// The matching storage generation and its settings are durable. Refresh cached values
    /// and return current host choices with only the restored guest settings replaced.
    fn restored_settings(&self, restored: SnapshotSettings) -> Result<Settings, String>;
    /// The hardware of the phone, for this start.
    fn model(&self) -> Result<Arc<Model>, String>;
    /// It has no contents: the files of its firmware.
    fn firmware(&self) -> Result<Vec<PathBuf>, String>;
    /// The certificates that its package has for a new phone, see [`nemu_firmware::add_factory_authorities`].
    fn authorities(&self) -> Option<String> {
        None
    }
    /// Translate hot code of the phone, where the computer can?
    fn jit(&self) -> bool;
    /// Start as fast as possible, in silence?
    fn quick_start(&self) -> bool;
    /// Where the compiled code is kept, if it is.
    fn code(&self) -> Option<code::Place> {
        None
    }
    /// Did the start get to a phone that can be used?
    fn started(&self, _well: bool) {}
    /// Has the phone still the date of the factory? Then it gets the right one, see [`Owner::has_date`].
    fn needs_date(&self) -> bool {
        false
    }
    /// It has the right date. From now on, its clock is the user's.
    fn has_date(&self) {}
    /// The names and numbers of the other phones, for the phone book of a SIM card that is Nemu's.
    fn names(&self) -> Vec<(String, String)> {
        vec![]
    }
    /// Its assigned number, for the SIM's own-number file.
    fn number(&self) -> Option<String> { None }
    /// What its FM radio can receive.
    fn stations(&self) -> Vec<Station> {
        radio::stations(Path::new(""))
    }
    /// Its stable id, and all saved phones here with effective local and remote numbers.
    fn phone_id(&self) -> [u8; 16] {
        [0; 16]
    }
    fn directory(&self, _remote: &[PhoneEntry]) -> (Vec<PhoneEntry>, Vec<PhoneEntry>) {
        (vec![], vec![])
    }
    /// Its text messages. `None`: it cannot send any.
    fn mail(&self) -> Option<Mail> {
        None
    }
    /// The device "Nemu" beside it. `None`: there is none.
    fn hub(&self) -> Option<Hub> {
        None
    }
    /// Whose Bluetooth range is it in, and under which name? `None`: nobody's. Asked every second.
    fn range(&self) -> Option<(Membership, String)> {
        None
    }
    /// Phones of other devices in this range are at these addresses.
    fn met(&self, _addresses: &[Ipv4Addr]) {}
}

/// The owner of a phone that is alone.
struct Alone<F> {
    settings: Mutex<Settings>,
    /// The folder with the firmware.
    firmware: Option<PathBuf>,
    model: Arc<Model>,
    jit: bool,
    quick_start: bool,
    /// Its Bluetooth range, and its name there.
    range: Option<(Arc<Sharing>, String)>,
    changed: F,
}

impl<F: Fn() + Send + Sync> Owner for Alone<F> {
    fn changed(&self) {
        (self.changed)();
    }

    fn boots(&self) -> Result<Settings, String> { self.settings() }

    fn took_monitor(&self, held: bool) {
        self.settings.lock().unwrap().net_monitor.take_if(|&mut chosen| chosen == held);
    }

    fn settings(&self) -> Result<Settings, String> {
        Ok(self.settings.lock().unwrap().clone())
    }

    fn restored_settings(&self, restored: SnapshotSettings) -> Result<Settings, String> {
        let mut settings = self.settings.lock().unwrap();
        settings.fake_sim = restored.fake_sim;
        settings.fake_network = restored.fake_network;
        Ok(settings.clone())
    }

    fn model(&self) -> Result<Arc<Model>, String> {
        Ok(self.model.clone())
    }

    fn firmware(&self) -> Result<Vec<PathBuf>, String> {
        newest_in(self.firmware.as_deref().ok_or("there is no firmware")?, &self.model)
    }

    fn jit(&self) -> bool {
        self.jit
    }

    fn quick_start(&self) -> bool {
        self.quick_start
    }

    fn range(&self) -> Option<(Membership, String)> {
        let (sharing, name) = self.range.as_ref()?;
        Some((sharing.place()?, name.clone()))
    }

    fn met(&self, addresses: &[Ipv4Addr]) {
        self.range.iter().for_each(|(sharing, _)| sharing.met(addresses));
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
    /// What is recorded of the phone, while it is, see [`Phone::record`].
    record: Mutex<Recording>,
    /// What the camera sees, if the phone has not taken it yet.
    camera: Mutex<CameraFrame>,
    /// The same for the microphone.
    heard: Mutex<Vec<i16>>,
    /// See [`Phone::choose`].
    chosen: Mutex<Chosen>,
    /// Files for the phone, which its [`Hub`] takes.
    files: Mutex<VecDeque<Sending>>,
    /// Is a card wanted in the phone, and the file that it is in, if not the phone's own.
    card: Mutex<(bool, Option<PathBuf>)>,
    /// The results of requests that nobody has taken yet.
    results: Mutex<Vec<Value>>,
    /// What the phone was booted with last, with what it has taken over since, see [`Phone::compare`].
    booted: Mutex<Option<(Settings, Arc<Model>)>>,
    /// The flash of a first boot of the firmware, made once for the snapshot files.
    flash_base: Mutex<Option<Arc<snapshot::files::FlashBase>>>,
    owner: Box<dyn Owner>,
    /// Counts the changes of status and frame. `None` = closed.
    changes: Mutex<Option<u64>>,
    bell: Condvar,
}

impl Shared {
    /// The banner, if the phone runs with something else than this. One that is on its way out needs no new one.
    fn ask_for_start(&self, settings: &Settings, model: Option<&Model>) {
        let booted = self.booted.lock().unwrap().clone();
        // A choice that was never made leaves the phone's own value in place, which is what it
        // runs with already, so only a choice that differs from the phone needs a start.
        let mut view = settings.clone();
        if view.net_monitor.is_none() {
            view.net_monitor = booted.as_ref().and_then(|b| b.0.net_monitor);
        }
        let other = booted.is_some_and(|b| b.0 != view || Some(&*b.1) != model);
        self.update(|s| s.needs_restart = other && s.state.on() && (s.needs_restart || s.shuts_down.is_none()));
    }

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

    fn answer(&self, results: Vec<Value>) {
        if !results.is_empty() {
            let count = results.len() as u32;
            self.results.lock().unwrap().extend(results);
            self.update(|s| s.results = s.results.wrapping_add(count));
        }
    }

    fn set(&self, state: State) {
        self.mixer.lock().unwrap().still = !state.awake() && state != State::Starting;
        self.update(|s| {
            s.state = state;
            s.lit &= state.awake();
            s.light &= state.awake();
            s.key_light &= state.awake();
            s.vibrating &= state.awake();
            s.wants_camera &= state.awake();
            s.wants_microphone &= state.awake();
            if !state.awake() {
                (s.vibra, s.sounds, s.music) = (0, false, false);
            }
        });
    }
}

enum Order {
    Start,
    /// See [`Shared::card`].
    Card,
    Cable(End),
    /// Switch the serial port on or off, see [`Status::serial`].
    Serial(bool),
    Request(Job),
    Cancel(u64),
    Key(Key, bool),
    /// Take over what is new in [`Shared::booted`]. Without the news itself: one from before a start would be wrong after it.
    Settings,
    /// The user has changed the stations of the FM radio.
    Stations,
    /// Send the settings message again, see [`Phone::send_settings`].
    SendSettings,
    Pause(bool),
    Snapshot(Sender<Result<Snapshot, String>>),
    Restore(Source, Sender<Result<(Snapshot, RestoreOutcome), SnapshotError>>),
    SaveSnapshot(Sender<Result<SnapshotInfo, SnapshotError>>),
    #[cfg(test)]
    Inspect(Box<dyn FnOnce(&mut Machine) + Send>),
    /// Begin or end a recording of the phone, see [`Phone::record`].
    Record(bool),
    /// See [`Phone::rest`].
    Rest(bool),
    ContinueAlone,
    /// See [`Phone::shut_down`].
    ShutDown(bool),
    Restart,
    TurnOff,
    /// Save now and go on.
    /// The second one is dropped when the compiled code is saved as well, if that is wanted.
    Save(Sender<Result<(), String>>, Option<Sender<()>>),
    /// Save, say so, and stand still until the other sender is dropped.
    Hold(Sender<Result<(), String>>, Receiver<()>),
    /// End without saving; the sender is dropped when that is done.
    Discard(Sender<()>),
}

/// What the phone needs besides its folder.
#[derive(Default)]
pub struct Files {
    /// Without it, the phone is of the first model.
    pub model: Option<Arc<Model>>,
    /// A folder with firmware, or one above it, for a new phone. It gets the newest version.
    pub firmware: Option<PathBuf>,
    /// The image of the memory card, made if it does not exist. Without it, a phone has the
    /// one in its folder.
    pub card: Option<PathBuf>,
    /// Never translate code, which is slower and needs nothing special of the computer.
    pub no_jit: bool,
    /// Start as fast as possible, in silence.
    pub quick_start: bool,
    /// The Bluetooth range that it is in with others. Without it, the phone is alone.
    pub range: Option<Arc<Sharing>>,
}

/// A saved phone, on or off. Dropping it ends the phone without saving it.
pub struct Phone {
    shared: Arc<Shared>,
    orders: Mutex<Option<Sender<Order>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
    storage: Mutex<Option<Arc<Storage>>>,
    model: Arc<Model>,
    /// The number of the last request.
    requests: AtomicU64,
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
        let model = files.model.clone().unwrap_or_else(model::first);
        let (settings, jit) = (described(folder).map_or_else(|| storage.settings(), Ok)?, !files.no_jit);
        let quick_start = files.quick_start;
        let name = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let range = files.range.clone().map(|sharing| (sharing, name));
        let firmware = files.firmware.clone();
        Self::of(model.clone(), storage, files, Box::new(Alone { settings: Mutex::new(settings), firmware, model, jit, quick_start, range, changed }))
    }

    pub(crate) fn of(model: Arc<Model>, storage: Storage, files: Files, owner: Box<dyn Owner>) -> Result<Self, String> {
        let card = files.card.is_some() || storage.card().exists();
        let status = Status {
            state: State::Off,
            lit: false,
            light: false,
            brightness: 100,
            key_light: false,
            speed: 0,
            clock: 0,
            target: 100,
            vibrating: false,
            card,
            cable: Cable::Unplugged,
            bluetooth: false,
            wants_camera: false,
            wants_microphone: false,
            in_range: Arc::new([]),
            bluetooth_name: String::new(),
            waiting: None,
            range_problem: None,
            adapter: None,
            progress: None,
            results: 0,
            megahertz: 0,
            vibra: 0,
            sounds: false,
            music: false,
            rests: false,
            paused_by_user: false,
            alarm: None,
            off_by_itself: false,
            refuses_imei: false,
            shuts_down: None,
            needs_restart: false,
            start_error: None,
            save_error: None,
            crash: None,
            card_error: None,
            cable_error: None,
            serial: None,
            serial_error: None,
            saved_at: storage.saved_at(),
            pictures: 0,
            composer: false,
            net_monitor: None,
            open: true,
            texts: 0,
            failed_saves: 0,
            error: None,
            recording: 0,
            notice: None,
        };
        // The key is made on a thread of its own, so opening the phone never waits for it.
        let settings = owner.settings().ok();
        if settings.is_some_and(|s| s.https_proxy) && matches!(model.board, crate::model::Board::Rap(_)) {
            Authority::spawn(storage.folder().to_path_buf());
        }
        let [width, height] = model.display();
        let shared = Arc::new(Shared {
            status: Mutex::new(status),
            frame: Mutex::new(Frame { size: [width, height], pixels: vec![0; width * height * 3], serial: 0 }),
            mixer: Arc::new(Mutex::new(Mixer::new())),
            record: Mutex::default(),
            camera: Mutex::default(),
            heard: Mutex::default(),
            chosen: Mutex::default(),
            files: Mutex::default(),
            card: Mutex::new((card, files.card)),
            results: Mutex::default(),
            booted: Mutex::new(None),
            flash_base: Mutex::new(None),
            owner,
            changes: Mutex::new(Some(1)),
            bell: Condvar::new(),
        });
        let (orders, inbox) = mpsc::channel();
        let storage = Arc::new(storage);
        let runner = Runner {
            model: RefCell::new(model.clone()),
            shared: shared.clone(),
            storage: storage.clone(),
            inbox,
            end: Cell::new(End::Nothing),
            carries: Cell::new(false),
            serial: RefCell::new(None),
            jobs: RefCell::default(),
            restarted: Cell::new(false),
            switched_off: Cell::new(false),
            rest: Cell::new(false),
            radio: RefCell::default(),
        };
        let thread = thread::Builder::new().name("nemu-phone".into()).spawn(move || runner.run());
        let thread = Some(thread.map_err(|e| e.to_string())?);
        let (orders, storage) = (Mutex::new(Some(orders)), Mutex::new(Some(storage)));
        Ok(Self { shared, orders, thread: Mutex::new(thread), storage, model, requests: AtomicU64::new(0) })
    }

    /// The one that it was opened with. [`crate::Phones`] can give it another one for its next start.
    pub fn model(&self) -> &Model {
        &self.model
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

    /// Save the phone now, while it goes on, and wait for it: before the process may be ended. This
    /// also keeps the code that was compiled for it.
    pub fn save(&self) -> Result<(), String> {
        let (code, kept) = mpsc::channel();
        self.save_with(Some(code))?;
        let _ = kept.recv(); // there is only silence at the end
        Ok(())
    }

    /// The same without the code.
    pub(crate) fn save_state(&self) -> Result<(), String> {
        self.save_with(None)
    }

    fn save_with(&self, code: Option<Sender<()>>) -> Result<(), String> {
        if !self.with_status(|s| s.state.on()) {
            return Ok(());
        }
        let (done, result) = mpsc::channel();
        self.order(Order::Save(done, code));
        // No answer: it has ended since, and was saved then, or crashed.
        result.recv().unwrap_or_else(|_| match self.with_status(|s| s.state) {
            State::Crashed => Err("the phone has crashed".into()),
            _ => Ok(()),
        })
    }

    /// Save the phone and let it stand still, on or off, until the result is dropped. Nothing changes
    /// its storage or its card in this time.
    pub(crate) fn hold(&self) -> Result<Sender<()>, String> {
        let ((ready, result), (held, release)) = (mpsc::channel(), mpsc::channel());
        self.order(Order::Hold(ready, release));
        result.recv().unwrap_or_else(|_| Err("the phone has crashed".into()))?;
        Ok(held)
    }

    /// Read the saved phone while nothing can write it.
    pub(crate) fn hold_storage<T>(&self, read: impl FnOnce() -> T) -> T {
        let storage = self.storage.lock().unwrap();
        let _held = storage.as_ref().map(|s| s.hold());
        read()
    }

    /// Change the saved phone while it is off, and save what it returns. Refuses while it is on,
    /// and nothing starts it or writes it meanwhile.
    pub(crate) fn change_saved<T>(&self, work: impl FnOnce(&mut Saved) -> Result<(T, bool), String>) -> Result<T, String> {
        if self.with_status(|s| s.state.on()) {
            return Err("The phone is on. Turn it off first.".into());
        }
        let held = self.hold()?;
        let storage = self.storage.lock().unwrap();
        let storage = storage.as_ref().ok_or("the phone has no storage")?;
        if self.with_status(|s| s.state.on()) {
            return Err("The phone is on. Turn it off first.".into());
        }
        let result = storage.change(work);
        drop(held);
        result
    }

    /// Does it run with these settings and this hardware? What needs no start, it has at once.
    pub(crate) fn compare(&self, settings: &Settings, model: Option<&Model>) {
        let booted = {
            let mut booted = self.shared.booted.lock().unwrap();
            if booted.as_mut().is_some_and(|(has, _)| has.take_live(settings)) {
                self.order(Order::Settings);
            }
            booted.clone()
        };
        let was_on = booted.as_ref().is_some_and(|b| b.0.https_proxy);
        if settings.https_proxy && !was_on && matches!(self.model.board, crate::model::Board::Rap(_)) {
            if let Some(storage) = self.storage.lock().unwrap().as_ref() {
                Authority::spawn(storage.folder().to_path_buf());
            }
        }
        self.shared.ask_for_start(settings, model);
    }

    /// Without a copy.
    pub fn with_status<T>(&self, read: impl FnOnce(&Status) -> T) -> T {
        read(&self.shared.status.lock().unwrap())
    }

    /// Switch the phone on. After a crash it goes on from the last save.
    pub fn start(&self) {
        self.order(Order::Start);
    }

    /// Capture the running 3310, including queued input and local sound. Memory only.
    pub fn take_snapshot(&self) -> Result<Snapshot, String> {
        let (done, result) = mpsc::channel();
        self.order(Order::Snapshot(done));
        result.recv().unwrap_or_else(|_| Err("The phone is not running.".into()))
    }

    /// Restore a snapshot of this phone and return its previous state for undo. The restored
    /// storage is durable before success is reported. Outside connections do not return.
    /// Successful restore stops recording normally. Completed message deliveries are not
    /// replayed, so newer messages disappear with the newer phone data.
    /// SIM and network settings go back too. Other hardware is refused before anything changes.
    pub fn restore_snapshot(&self, snapshot: &Snapshot) -> Result<Snapshot, String> {
        let (done, result) = mpsc::channel();
        self.order(Order::Restore(Source::Memory(snapshot.clone()), done));
        result.recv().unwrap_or(Err(SnapshotError::NotRunning)).map(|(undo, _)| undo).map_err(|e| e.to_string())
    }

    /// Freeze the phone, with its clock and its sound, or let it go on.
    pub fn pause(&self, paused: bool) {
        self.order(Order::Pause(paused));
    }

    /// Record what the phone shows and plays, or end that; the one who saves the video takes the
    /// pictures and the sound through the recordings guard while it runs and after it ends. The
    /// recording ends by itself after ten minutes, and with the phone: turning it off saves it.
    pub fn record(&self, on: bool) {
        self.order(Order::Record(on));
    }

    /// What the phone is recording, behind one lock, see [`Recording`]. The phone's own thread
    /// feeds it and the one who writes the video takes from it; neither holds it for long.
    pub fn recording(&self) -> std::sync::MutexGuard<'_, Recording> {
        self.shared.record.lock().unwrap()
    }

    /// Let the phone stand still while nobody needs it, or let it go on. Apart from [`Phone::pause`], which
    /// is the user's: it stands still for either, also while it starts. It is saved before, see
    /// [`Status::rests`]. As long as an alarm is due in the next 15 minutes, or rings, it goes on.
    pub fn rest(&self, on: bool) {
        self.order(Order::Rest(on));
    }

    /// Hold the phone's power key until it has switched itself off, and then start it again or not. A later call changes
    /// only the latter. It goes on for this if it stood still. A phone that does not react stays on, without an end to the
    /// waiting: [`Phone::turn_off`] and [`Phone::restart`] work meanwhile.
    pub fn shut_down(&self, restart: bool) {
        self.order(Order::ShutDown(restart));
    }

    /// Save the phone in the middle of what it does, and boot it again. If it cannot be saved, it stays on.
    pub fn restart(&self) {
        self.order(Order::Restart);
    }

    /// The user has changed the stations of the FM radio.
    pub(crate) fn change_stations(&self) {
        self.order(Order::Stations);
    }

    /// Send the settings message again: at once if the phone is on, or at its next start.
    pub fn send_settings(&self) {
        if self.with_status(|s| s.state.on()) {
            self.order(Order::SendSettings);
        } else if let Some(storage) = &*self.storage.lock().unwrap() {
            storage.send_settings();
        }
    }

    /// Save the phone in the middle of what it does, and end it. If it cannot be saved, it stays on.
    pub fn turn_off(&self) {
        self.order(Order::TurnOff);
    }

    /// Press or release a key. The phone sees every press for at least 100 ms.
    pub fn key(&self, key: Key, down: bool) {
        self.order(Order::Key(key, down));
    }

    /// What the camera of this device sees now, while [`Status::wants_camera`]: size, by how many degrees to turn it
    /// clockwise so that it stands upright, and the planes Y, U and V. They are copied. The phone looks 15 times a
    /// second; until the first picture it sees only darkness. False if the planes do not fit the size.
    pub fn camera_frame(&self, size: [usize; 2], rotation: u32, planes: [Plane; 3]) -> bool {
        !self.with_status(|s| s.wants_camera) || self.shared.camera.lock().unwrap().fill(size, rotation, planes)
    }

    /// What the microphone of this device has heard since the last call, while [`Status::wants_microphone`]: 8000 samples a
    /// second, one channel, some 20 ms at a time. Where nothing comes, the phone hears silence.
    pub fn hear(&self, samples: &[i16]) {
        if self.with_status(|s| s.wants_microphone) {
            self.shared.heard.lock().unwrap().extend_from_slice(samples);
        }
    }

    /// Let it show another battery, charger or signal than the device has. At once.
    pub(crate) fn choose(&self, chosen: Chosen) {
        *self.shared.chosen.lock().unwrap() = chosen;
    }

    /// Put the memory card in, or take it out. As with a real phone, what it is writing then
    /// is lost.
    pub fn insert_card(&self, inside: bool) {
        let file = self.shared.card.lock().unwrap().1.clone();
        self.set_card(inside, file);
    }

    /// The same with the card in this file, or with the phone's own. Nothing happens if that is
    /// what was wanted last.
    pub(crate) fn set_card(&self, inside: bool, file: Option<PathBuf>) {
        let new = (inside, file);
        let mut card = self.shared.card.lock().unwrap();
        // Another file for a card that is not in the phone changes nothing there.
        let order = card.0 != new.0 || new.0 && card.1 != new.1;
        *card = new;
        drop(card);
        if order {
            self.order(Order::Card);
        }
    }

    /// Plug the USB cable into something else, or pull it out. Only while the phone is on; it
    /// stays there during a restart.
    pub fn plug_cable(&self, end: End) {
        self.order(Order::Cable(end));
    }

    /// Switch the serial port on or off, only when the user asks for it. It stays on during a
    /// restart. [`Status::serial`] says where its cable ends, `serialError` in [`Phone::status`]
    /// if that did not work.
    pub fn switch_serial(&self, on: bool) {
        self.order(Order::Serial(on));
    }

    /// Open a slide phone, or close it, also while it is off or paused. It is open at first.
    pub fn slide(&self, open: bool) {
        self.shared.update(|s| s.open = open);
    }

    fn send(&self, request: Request, part: Option<Part>, id: u64) -> u64 {
        self.order(Order::Request(Job { id, request, part, private: None }));
        id
    }

    /// A request whose answer belongs to work inside Nemu, not to the frontend.
    pub(crate) fn request_private(&self, request: Request) -> (u64, Receiver<Outcome>) {
        let (send, receive) = mpsc::channel();
        let id = self.next_request();
        self.order(Order::Request(Job { id, request, part: None, private: Some(send) }));
        (id, receive)
    }

    fn next_request(&self) -> u64 {
        self.requests.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Ask the phone for something while its cable is in Nemu. [`Phone::results`] has the result
    /// later, under this number. The phone does one thing after the other, and nothing while it is
    /// paused.
    pub fn request(&self, request: Request) -> u64 {
        self.send(request, None, self.next_request())
    }

    /// Copy a file from the phone, or its picture of itself if there is no `place`. A file that is
    /// already in `to` is replaced when the copy is complete.
    pub fn copy_from(&self, place: Option<Place>, to: &Path) -> Result<u64, String> {
        let id = self.next_request();
        let (part, file) = Part::new(to, id).map_err(|e| reason(&e))?;
        let file = Box::new(file);
        let request = match place {
            Some(place) => Request::Get(place, file),
            None => Request::Picture(file),
        };
        Ok(self.send(request, Some(part), id))
    }

    /// Copy a file to the phone, where it must not exist.
    pub fn copy_to(&self, from: &Path, place: Place) -> Result<u64, String> {
        let file = File::open(from).map_err(|e| reason(&e))?;
        Ok(self.request(Request::Put(place, Box::new(file))))
    }

    /// Stop a request, or take it out of the queue. It still has a result.
    pub fn cancel(&self, request: u64) {
        self.order(Order::Cancel(request));
    }

    /// The results since the last call, as `Native.kt` describes them.
    pub fn results(&self) -> Vec<Value> {
        std::mem::take(&mut self.shared.results.lock().unwrap())
    }

    /// Do not wait any more for the phone in [`Status::waiting`]: end the Bluetooth connection.
    pub fn continue_alone(&self) {
        self.order(Order::ContinueAlone);
    }

    /// Give it a file by Bluetooth, once the others before it are through and it runs.
    pub(crate) fn give(&self, file: Sending) {
        self.shared.files.lock().unwrap().push_back(file);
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

pub(crate) fn milliseconds(time: SystemTime) -> u64 {
    time.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

/// The end of a notice that goes when it is no longer true.
const NO_BLUETOOTH: &str = "The phone has no Bluetooth.";
const FAULT: &str = "a fault in Nemu itself";

/// How a phone ended.
enum Ended {
    Off,
    OffByItself,
    Discarded(#[expect(dead_code, reason = "dropping it is the answer")] Sender<()>),
    Restart,
    Crashed(String),
    /// The frontend has dropped the phone.
    Dropped,
}

/// When a phone may rest, see [`Phone::rest`]. In the phone's time.
#[derive(Default)]
struct Resting {
    /// Not before.
    from: u64,
    /// When to ask for the next alarm.
    ask_at: u64,
    /// The alarm that comes next, or that has just rung.
    due: u64,
}

/// Everything that lives in the phone's thread. The machine is made there, and never leaves it.
struct Runner {
    /// As at the last start.
    model: RefCell<Arc<Model>>,
    shared: Arc<Shared>,
    storage: Arc<Storage>,
    inbox: Receiver<Order>,
    /// Where the user has plugged in the cable.
    end: Cell<End>,
    /// Whether the user has switched the serial port on, as at the last start.
    carries: Cell<bool>,
    /// The serial port of the phone, on its cable to this computer.
    serial: RefCell<Option<serial::Serial>>,
    /// What Nemu is doing at the other end.
    jobs: RefCell<Jobs>,
    /// The phone started last because it restarted itself.
    restarted: Cell<bool>,
    /// It switched itself off for the start that comes now.
    switched_off: Cell<bool>,
    /// See [`Phone::rest`].
    rest: Cell<bool>,
    /// It keeps its Bluetooth adapter while it restarts.
    radio: RefCell<Option<Radio>>,
}

impl Runner {
    fn run(self) {
        while let Ok(order) = self.inbox.recv() {
            match order {
                Order::Start => {}
                Order::Card => {
                    let inside = self.shared.card.lock().unwrap().0;
                    self.shared.update(|s| (s.card, s.card_error) = (inside, None));
                    continue;
                }
                Order::Rest(on) => {
                    self.rest.set(on);
                    continue;
                }
                // The serial port stays switched as the user left it; a start takes it again.
                Order::Serial(on) => {
                    self.carries.set(on);
                    if !on {
                        self.shared.update(|s| (s.serial, s.serial_error) = (None, None));
                    }
                    continue;
                }
                Order::Request(Job { id, request, part, private }) => {
                    drop(request);
                    self.shared.answer(answer(id, part, private, Err(Error::Gone)).into_iter().collect());
                    continue;
                }
                Order::Snapshot(done) => {
                    let _ = done.send(Err("The phone is not running.".into()));
                    continue;
                }
                Order::Restore(_, done) => {
                    let _ = done.send(Err(SnapshotError::NotRunning));
                    continue;
                }
                Order::SaveSnapshot(done) => {
                    let _ = done.send(Err(SnapshotError::NotRunning));
                    continue;
                }
                Order::Hold(ready, release) => {
                    let _ = ready.send(Ok(()));
                    let _ = release.recv(); // there is only silence at the end
                    continue;
                }
                Order::Discard(_done) => {
                    self.shared.set(State::Off); // it may have crashed
                    continue;
                }
                _ => continue, // a save that waits for an answer gets none
            }
            let end = loop {
                let end = catch_unwind(AssertUnwindSafe(|| self.boot()));
                self.shared.answer(self.jobs.borrow_mut().give_up());
                match end {
                    Ok(Ok(Ended::Restart)) => {}
                    Ok(end) => break end,
                    Err(_) => break Ok(Ended::Crashed(FAULT.into())),
                }
            };
            // What was recorded ends with the phone, and what there is can still be taken.
            self.shared.record.lock().unwrap().end(None);
            self.end.set(End::Nothing);
            self.radio.take();
            self.restarted.set(false);
            let (state, error) = match &end {
                Ok(Ended::Crashed(e)) => (State::Crashed, Some(e.clone())),
                Ok(_) => (State::Off, None),
                Err(e) => (State::Off, Some(format!("Could not start: {e}"))),
            };
            let locks = |(s, _): &(Settings, Arc<Model>)| s.identity.oddities().contains(&Oddity::ImeiLocks);
            let refuses_imei = matches!(end, Ok(Ended::OffByItself))
                && self.shared.booted.lock().unwrap().as_ref().is_some_and(locks);
            if end.is_err() || refuses_imei {
                self.shared.owner.started(false);
            }
            self.shared.update(|s| {
                (s.error, s.cable, s.progress, s.needs_restart) = (error, Cable::Unplugged, None, false);
                (s.off_by_itself, s.refuses_imei) = (matches!(end, Ok(Ended::OffByItself)), refuses_imei);
                s.shuts_down = None;
                (s.bluetooth, s.in_range, s.waiting, s.range_problem) = (false, Arc::new([]), None, None);
                s.bluetooth_name.clear();
                (s.rests, s.paused_by_user, s.alarm) = (false, false, None);
                s.adapter = None;
                match &end {
                    Ok(Ended::Crashed(e)) => s.crash = Some(e.clone()),
                    Err(e) => s.start_error = Some(e.clone()),
                    _ => {}
                }
            });
            self.shared.set(state);
            if let Ok(Ended::Dropped) = end {
                return;
            }
        }
    }

    /// Switch the phone's serial port on or off, as the user wants at this start. A phone
    /// without one says so; the terminal of one that has it stays, on its path, until the user
    /// switches it off.
    fn take_serial(&self, phone: &mut Machine, on: bool) {
        let change = if !on {
            phone.set_serial(false);
            *self.serial.borrow_mut() = None;
            (None, None)
        } else if phone.machine.rap().is_some() {
            (None, Some(format!("a {} has no serial port", self.model.borrow().name)))
        } else {
            // The terminal stays on its path from one start to the next, like a cable left in.
            let mut carried = self.serial.borrow_mut();
            if carried.is_none() {
                match serial::Serial::new() {
                    Ok(serial) => *carried = Some(serial),
                    Err(e) => {
                        drop(carried);
                        return self.shared.update(|s| {
                            (s.serial, s.serial_error) = (None, Some(format!("no serial port: {e}")))
                        });
                    }
                }
            }
            let serial = carried.as_ref().unwrap();
            phone.set_serial(true);
            (Some(serial.place()), None)
        };
        self.shared.update(|s| (s.serial, s.serial_error) = change);
    }

    fn boot(&self) -> Result<Ended, String> {
        let was_off = self.switched_off.take() || self.shared.status.lock().unwrap().state == State::Off;
        // `boots` changes the description, and it must not be compared with the start before.
        *self.shared.booted.lock().unwrap() = None;
        self.shared.update(|s| {
            (s.error, s.start_error, s.save_error, s.crash) = (None, None, None, None);
            (s.off_by_itself, s.refuses_imei, s.needs_restart) = (false, false, false);
            s.shuts_down = None;
            (s.rests, s.paused_by_user) = (false, false);
        });
        let mut mixer = Mixer::new(); // its clock starts again too
        mixer.quiet = self.shared.owner.quick_start();
        *self.shared.mixer.lock().unwrap() = mixer;
        self.shared.set(State::Starting);
        let mut settings = self.shared.owner.boots()?;
        // The choice, before the phone's own value replaces it below.
        let chosen_monitor = settings.net_monitor;
        let model = self.shared.owner.model()?;
        let mut saved = self.storage.load()?;
        if let Some(has) = saved.as_ref().map(|s| s.flash.len()).filter(|&has| has != model.flash_size()) {
            let [has, says] = [has, model.flash_size()].map(|bytes| bytes >> 20);
            return Err(format!("The model file does not fit this phone: its storage has {has} MB, the file says {says} MB."));
        }
        if let (Board::Dct3(board), Some(saved)) = (&model.board, &mut saved) {
            self.mend_charging(board, saved);
            nemu_family_dct3::mend_unused(board, &mut saved.flash);
            nemu_family_dct3::mend_modem(board, &mut saved.flash);
            // The phone saves Nemu's settings beside those that it uses, without using them.
            // Also with the internet off, as its user can switch that on while it runs.
            if model.takes_settings() && nemu_family_dct3::select_services(board, &mut saved.flash, self.storage.was_asked()) {
                self.storage.set_asked(false);
            }
            // The switch is a view of the phone, not a wish: what the user chose is applied while
            // the phone is off — whatever it was doing before, so a restart or a crashed phone
            // takes the change too — and what the phone holds wins when the choice was never
            // made. A failed write leaves the flash as it is. The choice is gone once the phone
            // holds it: the phone owns the switch, so a value set in its own menu stays.
            if let Some(on) = chosen_monitor {
                match nemu_family_dct3::switch_monitor(board, &saved.flash, Some(on)) {
                    // changes: the flash takes them once its backup and the write come through
                    Some(changes) if !changes.is_empty() => {
                        // the old flash is kept first, and the write stops whole at any error
                        let mut next = saved.flash.clone();
                        for (place, byte) in &changes {
                            next[*place] = *byte;
                        }
                        if self.storage.keep_before_flags().and_then(|()| self.storage.save(&next, &saved.rest, saved.at, &[])).is_ok() {
                            saved.flash = next;
                            eprintln!("the Net Monitor switch changed the flash; the old one is in state.before-flags");
                            self.shared.owner.took_monitor(on);
                        } else {
                            eprintln!("the Net Monitor switch stays as it is: its backup did not come through");
                        }
                    }
                    // empty: the phone holds the choice already. None: it could not be told, and
                    // the choice stays asked for.
                    Some(_) => self.shared.owner.took_monitor(on),
                    None => {}
                }
            }
            settings.net_monitor = nemu_family_dct3::net_monitor(board, &saved.flash).or(chosen_monitor);
        }
        let authorities = if matches!(model.board, Board::Rap(_)) { self.shared.owner.authorities() } else { None };
        if let (true, Some(saved), Some(profile)) = (was_off, &mut saved, &authorities) {
            self.add_to_flash(saved, |flash| nemu_firmware::add_factory_authorities(flash, profile));
        }
        if was_off && settings.https_proxy {
            if let Some(saved) = saved.as_mut() { self.add_root(saved); }
        }
        {
            let mut booted = self.shared.booted.lock().unwrap();
            // What the user has switched since, as [`Phone::compare`] had nothing to compare with.
            if let Ok(now) = self.shared.owner.settings() {
                settings.take_live(&now);
            }
            *booted = Some((settings.clone(), model.clone()));
        }
        *self.model.borrow_mut() = model.clone();
        let [width, height] = model.display();
        let mut frame = self.shared.frame.lock().unwrap();
        if frame.size != [width, height] {
            *frame = Frame { size: [width, height], pixels: vec![0; width * height * 3], serial: frame.serial + 1 };
        }
        drop(frame);
        let authority = self.authority(&settings);
        let mut phone = Machine::new(&model, saved, || self.shared.owner.firmware(), &settings, self.shared.owner.jit(), self.storage.learned(), self.shared.owner.code().as_ref(), authority, authorities)?;
        phone.machine.update_names(&self.shared.owner.names());
        // What the phone holds for the switch, read once here because it walks the whole flash,
        // which must not happen again in the loop below. The record the banner compares against
        // takes it: the phone wins over a choice once both are known — also when it never ran.
        let held_monitor = phone.machine.net_monitor().or(settings.net_monitor);
        if let Some(booted) = self.shared.booted.lock().unwrap().as_mut() {
            booted.0.net_monitor = held_monitor;
        }
        if let (Ok(now), Ok(model)) = (self.shared.owner.settings(), self.shared.owner.model()) {
            self.shared.ask_for_start(&now, Some(&model));
        }
        if let Some(number) = self.shared.owner.number() { phone.machine.set_number(&number); }
        if self.shared.owner.needs_date() {
            if let Some(machine) = phone.machine.rap_mut() {
                machine.correct_clock(local_time(), 60);
            }
        }
        self.offer(&mut phone, &settings, &model);
        let adapter = settings.adapter.filter(|_| model.bluetooth()).zip(phone.machine.rap());
        let mut radio = adapter.map(|(id, machine)| Radio::new(id, self.radio.take(), machine));
        let ended = self.drive(phone, &mut radio, held_monitor);
        if let Ended::Restart = ended {
            self.radio.replace(radio);
        }
        Ok(ended)
    }

    /// Send the phone its operator's settings if it has not got them.
    fn offer(&self, phone: &mut Machine, settings: &Settings, model: &Model) {
        // Switching it off and on again sends the settings again.
        if !settings.internet {
            self.storage.set_offered(false);
        }
        // A phone for WAP does without MMS.
        let offers = !model.wap() && !self.storage.was_mms_offered() || settings.internet && !self.storage.was_offered();
        if offers && model.takes_settings() && !phone.machine.is_sending_settings() {
            phone.machine.send_settings();
        }
    }

    /// What the user has switched since the start or the last time, see [`Phone::compare`]. `stays`: it is not
    /// switching itself off. Then a message would only be in its way, and comes at the next start.
    fn take_over(&self, phone: &mut Machine, mail: &mut Option<Mail>, offering: &mut bool, stays: bool) {
        let Some((settings, model)) = self.shared.booted.lock().unwrap().clone() else { return };
        let had = phone.machine.has_network();
        let online = phone.take_over(&settings);
        let has = phone.machine.has_network();
        if !settings.internet {
            self.storage.set_offered(false);
        }
        if had && !has {
            // Its calls have ended, and the settings that were on their way come when it is back.
            if let Some(mail) = mail {
                mail.disconnect(self.shared.owner.number().as_deref());
            }
            *offering = false;
        }
        if stays && (online || has && !had || !settings.internet) {
            self.offer(phone, &settings, &model);
            *offering = phone.machine.is_sending_settings();
        }
    }

    /// Who answers the phone's secure pages, if the user wants that.
    fn authority(&self, settings: &Settings) -> Option<Arc<Authority>> {
        settings.https_proxy.then(|| Authority::load(self.storage.folder()).ok().flatten().map(Arc::new)).flatten()
    }

    /// What of these settings holds in a phone that goes on from a snapshot with this flash. The rest waits for a
    /// start, the only time when the phone takes another Bluetooth chip or a new root.
    fn holds_without_start(&self, settings: &Settings, model: &Model, flash: &Arc<[u8]>) -> Settings {
        let mut holds = settings.clone();
        holds.adapter = settings.adapter.clone().filter(|_| !model.bluetooth());
        if let Board::Dct3(board) = &model.board {
            holds.net_monitor = nemu_family_dct3::net_monitor(board, flash).or(settings.net_monitor);
        }
        if let Some((authority, record)) = self.authority(settings).and_then(|a| Some((a.clone(), a.record().ok()?))) {
            let lacks = nemu_firmware::add_authority(&mut flash.clone(), crate::certificates::NAME, &authority.certificate(), &record) == Some(true);
            holds.https_proxy = !(lacks && matches!(model.board, Board::Rap(_)));
        }
        holds
    }

    /// Put Nemu's own root into the phone while it is off, in place of an older one of ours.
    fn add_root(&self, saved: &mut Saved) {
        let Ok(Some(authority)) = Authority::load(self.storage.folder()) else { return };
        let Ok(record) = authority.record() else { return };
        let certificate = authority.certificate();
        self.add_to_flash(saved, |flash| nemu_firmware::add_authority(flash, crate::certificates::NAME, &certificate, &record));
    }

    /// Change the phone while it is off, unless there is nothing to do or it cannot be saved.
    fn add_to_flash(&self, saved: &mut Saved, add: impl FnOnce(&mut Arc<[u8]>) -> Option<bool>) {
        let mut flash: Arc<[u8]> = saved.flash.clone().into();
        if add(&mut flash) != Some(true) {
            return;
        }
        if self.storage.save(&flash, &saved.rest, saved.at, &[]).is_ok() {
            saved.flash = flash.to_vec();
        }
    }

    /// Once: an old 3310 of Nemu's learns to charge. It stays as it is if the copy or the new save fails.
    fn mend_charging(&self, board: &nemu_family_dct3::Board, saved: &mut Saved) {
        let mut flash = saved.flash.clone();
        if !nemu_family_dct3::mend_charging(board, &mut flash) {
            return;
        }
        let kept = self.storage.keep_before_charging().and_then(|()| self.storage.save(&flash, &saved.rest, saved.at, &[]));
        match kept {
            Ok(()) => {
                eprintln!("a 3310 from before knows chargers now; the old one is in state.before-charging");
                saved.flash = flash;
                self.shared.update(|s| s.notice = Some("This phone knows chargers now.".into()));
            }
            Err(e) => complain(format_args!("a 3310 from before could not learn to charge: {e}")),
        }
    }

    /// Put the wanted card into the phone, which has none.
    fn card(&self, phone: &mut Machine) {
        let (inside, file) = self.shared.card.lock().unwrap().clone();
        let inside = inside && self.model.borrow().card_slot();
        self.shared.update(|s| (s.card, s.card_error) = (inside, None));
        let Some(machine) = phone.machine.rap_mut().filter(|_| inside) else { return };
        let inserted = open_card(&file.unwrap_or_else(|| self.storage.card()))
            .and_then(|file| machine.insert_card(Box::new(file), false).map_err(|e| e.to_string()));
        if let Err(e) = inserted {
            self.shared.update(|s| {
                (s.card, s.error, s.card_error) = (false, Some(format!("No memory card: {e}")), Some(e));
            });
        }
    }

    /// Plug the cable into something else or pull it out.
    fn cable(&self, phone: &mut Machine, cable: &mut Option<Plugged>, end: End) {
        phone.machine.rap_mut().map(RapMachine::unplug_usb);
        self.collect(cable);
        *cable = None;
        self.shared.answer(self.jobs.borrow_mut().give_up());
        let new = match phone.machine.rap_mut() {
            Some(machine) => Plugged::new(machine, end),
            None if end == End::Nothing => Ok(None),
            None => Err("it has no socket for one".into()),
        };
        self.end.set(if new.is_ok() { end } else { End::Nothing });
        let error = new.as_ref().err().cloned();
        *cable = new.ok().flatten();
        let state = cable.as_mut().map_or(Cable::Unplugged, Plugged::poll);
        self.shared.update(|s| {
            (s.cable, s.progress) = (state, None);
            s.error = error.as_ref().map(|e| format!("Could not plug in the cable: {e}")).or(s.error.take());
            s.cable_error = error;
        });
    }

    /// Hand over what the phone has answered.
    fn collect(&self, cable: &Option<Plugged>) {
        let outcomes = cable.as_ref().map_or_else(Vec::new, Plugged::outcomes);
        if !outcomes.is_empty() {
            self.shared.answer(self.jobs.borrow_mut().finish(outcomes));
        }
    }

    /// Save the phone. If that fails, say so. The monitor is read once more, because the phone
    /// leaves (it switched itself off, or it restarts) and the next start shows what it holds.
    fn save(&self, phone: &mut Machine, saver: &mut Saver, monitor: &mut Option<bool>) -> bool {
        self.shared.set(State::Saving);
        saver.finish();
        let learned = phone.machine.learned();
        if matches!(self.model.borrow().board, crate::model::Board::Dct3(_)) {
            *monitor = phone.machine.net_monitor().or(*monitor);
        }
        if let Some(place) = self.shared.owner.code() {
            // Nobody waits for the phone now.
            place.write(&phone.machine.compiled_code());
        }
        let (flash, rest) = phone.machine.saved();
        let result = self.storage.save(&flash, &rest, phone.clock_time(), &learned);
        let saved = result.is_ok();
        self.shared.update(|s| {
            s.failed_saves += u32::from(!saved);
            s.net_monitor = *monitor;
        });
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
    fn background_save(&self, saver: &mut Saver, phone: &mut Machine) {
        let at = phone.clock_time();
        if let Some(result) = saver.step(&mut phone.machine, at) {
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

    /// Exchange messages with the phones in Bluetooth range. True if this one has to wait for one
    /// of them; the user hears of it only if that takes longer.
    fn range(&self, range: &mut Option<(Range, Instant)>, phone: &mut Machine, paused: bool) -> bool {
        let Some((range, followed)) = range else { return false };
        if followed.elapsed() >= FOLLOW {
            *followed = Instant::now();
            if let Some((place, name)) = self.shared.owner.range() {
                let remote = range.remote_phones();
                let (local, all) = self.shared.owner.directory(&remote);
                range.follow(phone.machine.rap(), place, name, local, all);
                if let Some(book) = range.phone_book() {
                    phone.machine.update_names(&book);
                    if let Some(number) = self.shared.owner.number() { phone.machine.set_number(&number); }
                }
            }
            self.shared.owner.met(range.elsewhere());
        }
        let waits = match &mut phone.machine {
            AnyMachine::Rap(machine) => range.step(machine, paused),
            AnyMachine::Dct3(machine) => {
                range.step_dct3(machine, paused);
                false
            }
        };
        let View { bluetooth, name, in_range, waiting, problem } = range.view();
        // the user's own pause comes first
        let waiting = waiting.as_ref().filter(|_| !paused);
        let shown = self.shared.status.lock().unwrap();
        let same = shown.waiting.as_ref() == waiting && shown.range_problem == *problem;
        if same && shown.bluetooth == *bluetooth && shown.bluetooth_name == *name && shown.in_range == *in_range {
            return waits;
        }
        let before = shown.waiting.is_some();
        drop(shown);
        self.shared.update(|s| {
            (s.bluetooth, s.in_range, s.waiting) = (*bluetooth, in_range.clone(), waiting.cloned());
            s.range_problem = problem.clone();
            s.bluetooth_name.clone_from(name);
        });
        if waiting.is_some() != before && !paused {
            self.shared.set(if waiting.is_some() { State::Paused } else { phone.state() });
        }
        waits
    }

    /// Whether a phone that is to rest can stand still now. Its clock is still `behind` by so many seconds.
    fn may_rest(&self, phone: &mut Machine, times: &mut Resting, behind: u64) -> bool {
        if !phone.state().awake() {
            return true;
        }
        let (now, hz) = (phone.machine.guest_time(), self.model.borrow().hz);
        if now < times.from + hz.millis(REST) {
            return false;
        }
        // One that rings now, or may do so again soon.
        if now >= times.due && now < times.due + hz.seconds(RUNG) {
            (times.from, times.ask_at) = (times.due + hz.seconds(RUNG), times.due + hz.seconds(RUNG));
            return false;
        }
        let alarm = phone.next_alarm();
        if let Some(seconds) = alarm.flatten().filter(|&seconds| seconds < SOON) {
            times.from = now + hz.seconds(seconds + RUNG);
            times.ask_at = times.from;
            return false;
        }
        // The clock is set at most once in 65 s. Until then nobody knows how far away the alarm is.
        let late = behind > 0 || phone.machine.clock_advance() == ClockAdvance::Pending;
        let at_last = if late { CLOCK_AT_LAST } else { REST_AT_LAST };
        !phone.machine.settling() && !late && alarm.is_some() || now > times.from + hz.seconds(at_last)
    }

    /// Exchange packets with the phone's Bluetooth adapter.
    fn exchange(&self, radio: &mut Option<Radio>, phone: &mut Machine, paused: bool) {
        let (Some(radio), Some(machine)) = (radio, phone.machine.rap()) else { return };
        radio.step(machine, paused);
        let on = machine.with_adapter(|a| a.is_on()).unwrap_or_default();
        let state = radio.state();
        let shown = self.shared.status.lock().unwrap();
        if shown.bluetooth == on && shown.adapter.as_ref() == Some(&state) {
            return;
        }
        let news = shown.adapter.as_ref().map(|a| &a.problem) != Some(&state.problem);
        drop(shown);
        self.shared.update(|s| {
            if news {
                s.notice.take_if(|n| n.ends_with(NO_BLUETOOTH));
                let notice = state.problem.as_ref().map(|problem| format!("{problem} {NO_BLUETOOTH}"));
                s.notice = notice.or(s.notice.take());
            }
            (s.bluetooth, s.adapter) = (on, Some(state));
        });
    }

    fn drive(&self, mut phone: Machine, radio: &mut Option<Radio>, monitor: Option<bool>) -> Ended {
        let model = self.model.borrow().clone();
        // What the phone holds for the Net Monitor. Read once at the start and after a restore:
        // the read walks the whole flash, which has no place in the loop below.
        let mut monitor = monitor;
        // A phone that starts over ends what was recorded, and what there is can be taken still.
        self.shared.record.lock().unwrap().end(None);
        // Presses and releases that the phone has not seen yet. A release waits until the key
        // was down for KEY_HOLD, and what comes after it waits behind it.
        let mut input = Input::default();
        let mut governor = Governor::new(model.hz);
        // The battery, the charger and the signal that the phone has been told.
        let mut shown = Shown::NEW;
        // Whether the user has been told that the phone does not know chargers yet.
        let mut told_charger = false;
        self.card(&mut phone);
        // The phone's time when a card goes in after another one.
        let mut card_at = None;
        let mut cable = None;
        self.cable(&mut phone, &mut cable, self.end.get()); // as before a restart
        self.take_serial(&mut phone, self.carries.get()); // as the user left it
        let mut told = Instant::now();
        let mut saver = Saver::new(self.storage.clone());
        // Its clock is `behind` by so many seconds. The last pause ended at `resumed`.
        let (mut behind, mut resumed) = (0, Instant::now());
        let mut advance = phone.machine.clock_advance();
        // It stands still because the user paused it, or because it rests, see [`Phone::rest`].
        let (mut paused, mut user, mut resting) = (false, false, false);
        // A failed commit may have selected a different disk generation. Only a new restore
        // or an explicit restart can leave this pause, never a later queued save.
        let mut restore_blocked = false;
        let mut times = Resting { due: u64::MAX, ..Resting::default() };
        // The save before it rests, and whether the answer about the next alarm is still to come.
        let (mut rest_saved, mut alarm_asked) = (None::<Receiver<Result<(), String>>>, false);
        let mut started = false;
        // One with an adapter meets those that the adapter reaches, and no others.
        let mut range = self.new_range(radio);
        // A phone that this one is connected with stands still, so this one does, too.
        let mut waits = false;
        // The phone's time at `wall` was `base`. Its clock runs like ours from there.
        let (mut wall, mut base, mut paced) = (Instant::now(), 0, false);
        let mut heard = false;
        // How far the sound of a call is there, on the phone's clock.
        let mut ear = 0;
        let mut showed = true;
        let mut mail = self.shared.owner.mail();
        let mut hub = self.shared.owner.hub();
        phone.set_message_centre(mail.as_ref().map(Mail::centre));
        let mut fm = radio::Radio::new(self.shared.owner.stations());
        if let Some(machine) = phone.machine.rap_mut() {
            machine.set_stations(fm.receives());
        }
        let mut looks = false;
        let mut dating = phone.machine.rap().is_some() && self.shared.owner.needs_date();
        let mut offering = phone.machine.is_sending_settings();
        // It shuts down, see [`Phone::shut_down`], and what its keys do for that: the next step, and when.
        let (mut shuts_down, mut step, mut step_at) = (None, 0, 0);
        let steps = power_steps(&model);
        // The start of the second over which the speeds are measured.
        let (mut second, mut time_then, mut work_then) = (wall, 0, 0);
        loop {
            loop {
                let now = phone.machine.guest_time();
                // Not only for a moment, see `range`.
                let still = paused || self.shared.status.lock().unwrap().waiting.is_some();
                let talks = mail.as_ref().is_some_and(Mail::in_call) || hub.as_ref().is_some_and(Hub::is_busy) || phone.machine.infrared();
                if self.rest.get() && !resting && shuts_down.is_none() && (still || !talks && self.may_rest(&mut phone, &mut times, behind)) {
                    (paused, resting) = (true, true);
                    behind += phone.late();
                    phone.machine.advance_clock(std::mem::take(&mut behind));
                    let (done, saved) = mpsc::channel();
                    saver.ask(done);
                    rest_saved = Some(saved);
                    self.range(&mut range, &mut phone, true);
                    self.shared.set(State::Paused);
                }
                // Also if that failed: it is told, and tried again.
                // An adapter first ends its links.
                let busy = radio.as_ref().is_some_and(Radio::is_busy);
                if rest_saved.take_if(|r| !busy && r.try_recv() != Err(TryRecvError::Empty)).is_some() {
                    self.shared.update(|s| s.rests = true);
                }
                let listens = waits || paused && (range.as_ref().is_some_and(|r| r.0.must_answer()) || busy);
                if paused && !listens {
                    // It is out of range, and does not hear when the user closes the network.
                    if let Some((range, _)) = &mut range {
                        match phone.machine.rap() {
                            Some(machine) => range.leave(machine),
                            None => range.leave_texts(),
                        }
                    }
                }
                let order = if listens {
                    if !restore_blocked {
                        self.background_save(&mut saver, &mut phone);
                    }
                    match self.inbox.recv_timeout(LISTEN) {
                        Err(RecvTimeoutError::Timeout) => {
                            let waited = waits;
                            waits = self.range(&mut range, &mut phone, paused);
                            self.exchange(radio, &mut phone, paused);
                            if waited && !waits && !paused {
                                behind += phone.late();
                                resumed = Instant::now();
                                paced = false;
                                (second, time_then, work_then) =
                                    (resumed, phone.machine.guest_time(), phone.machine.icount());
                            }
                            if paused || waits {
                                continue;
                            }
                            Err(TryRecvError::Empty)
                        }
                        order => order.map_err(|_| TryRecvError::Disconnected),
                    }
                } else if paused && !restore_blocked && saver.busy(&phone.machine) {
                    self.background_save(&mut saver, &mut phone);
                    // After a failed save it tries again once in a while.
                    let wait = Duration::from_millis(if resting && rest_saved.is_none() { 1000 } else { 20 });
                    match self.inbox.recv_timeout(wait) {
                        Err(RecvTimeoutError::Timeout) => continue,
                        order => order.map_err(|_| TryRecvError::Disconnected),
                    }
                } else if paused {
                    self.inbox.recv().map_err(|_| TryRecvError::Disconnected)
                } else {
                    self.inbox.try_recv()
                };
                let order = match order {
                    // It cannot go on.
                    Ok(Order::ShutDown(again)) if restore_blocked => Ok(if again { Order::Restart } else { Order::TurnOff }),
                    order => order,
                };
                // A snapshot says what the phone has, and that is what was ordered before it.
                if matches!(order, Ok(Order::Settings | Order::Snapshot(_) | Order::SaveSnapshot(_) | Order::Restore(..))) {
                    let had = phone.machine.has_network();
                    self.take_over(&mut phone, &mut mail, &mut offering, shuts_down.is_none());
                    if !had && phone.machine.has_network() {
                        shown = Shown::NEW; // the signal is a good one again, whatever the user chose
                    }
                }
                match order {
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return Ended::Dropped,
                    Ok(Order::Key(key, true)) => {
                        // While it starts the phone runs at its own pace, so a key the user
                        // holds would become a long press for the firmware: it is let go
                        // after KEY_HOLD instead, whatever the user does.
                        let ours = shuts_down.is_some() && model.power_key() == Some(key);
                        if !paused && !waits && !ours && phone.state().takes_keys() && !input.held.contains(&key) {
                            if matches!(phone.state(), State::Starting) {
                                input.keys.push_back((key, true));
                                input.keys.push_back((key, false));
                            } else {
                                input.held.push(key);
                                input.keys.push_back((key, true));
                            }
                        }
                    }
                    Ok(Order::Key(key, false)) => {
                        if let Some(i) = input.held.iter().position(|&k| k == key) {
                            input.held.swap_remove(i);
                            input.keys.push_back((key, false));
                        }
                    }
                    Ok(Order::ShutDown(again)) => {
                        input.keys.extend(input.held.drain(..).map(|key| (key, false)));
                        (user, resting, rest_saved) = (false, false, None);
                        if let (Some((range, _)), Some(machine)) = (&mut range, phone.machine.rap()) {
                            range.continue_alone(machine);
                        }
                        shuts_down = Some(again);
                        self.shared.update(|s| (s.rests, s.shuts_down) = (false, shuts_down));
                    }
                    Ok(Order::Settings) => {}
                    Ok(Order::Stations) => {
                        fm = radio::Radio::new(self.shared.owner.stations());
                        phone.machine.rap_mut().map(|machine| machine.set_stations(fm.receives()));
                    }
                    Ok(Order::SendSettings) => {
                        if self.model.borrow().takes_settings() {
                            if shuts_down.is_none() {
                                phone.machine.send_settings();
                            }
                            self.storage.set_asked(self.model.borrow().wap());
                            // Until they have arrived: the phone may lose its network, or be switched off.
                            self.storage.set_offered(false);
                            self.storage.set_mms_offered(false);
                            phone.machine.rap_mut().map(RapMachine::take_texts);
                            offering = phone.machine.is_sending_settings();
                        }
                    }
                    Ok(Order::Pause(on)) => user = on && phone.state().awake(),
                    #[cfg(test)]
                    Ok(Order::Inspect(inspect)) => inspect(&mut phone),
                    Ok(Order::Snapshot(done)) => {
                        let _ = done.send(self.snapshot(&phone, &input, governor.percent));
                    }
                    Ok(Order::SaveSnapshot(done)) => {
                        let _ = done.send(self.save_snapshot_file(&phone, &input, governor.percent));
                    }
                    Ok(Order::Restore(source, done)) => {
                        // Decode and validate everything before pausing or changing live storage.
                        let prepared = self.prepare_source(&phone, &input, governor.percent, source);
                        match prepared {
                            Err(error) => { let _ = done.send(Err(error)); }
                            Ok(snapshot::Prepared { snapshot, mut candidate, undo, outcome }) => {
                                saver.quiesce();
                                // The live phone sees its memory card leave before the commit, so
                                // nothing of it is written past this point.
                                phone.machine.rap_mut().map(RapMachine::remove_card);
                                let (flash, rest) = candidate.machine.saved();
                                let snapshot_monitor = if let crate::model::Board::Dct3(board) = &model.board {
                                    nemu_family_dct3::net_monitor(board, &flash)
                                } else { None };
                                let settings = snapshot.settings();
                                let mut waits_for_start = false;
                                let saved = self.storage.restore(&flash, &rest, SystemTime::now(), Some(settings))
                                    .and_then(|()| {
                                        let restored = self.shared.owner.restored_settings(settings)
                                            .map_err(|reason| crate::storage::RestoreError { reason, pause: true })?;
                                        let holds = self.holds_without_start(&restored, &model, &flash);
                                        // The banner waits for a start when the restored choice differs
                                        // from what the user chose now; nothing else in these settings
                                        // waits. The Net Monitor itself is a view of the phone, which
                                        // is what `holds` read from the restored flash.
                                        let mut view = holds.clone();
                                        view.net_monitor = restored.net_monitor;
                                        waits_for_start = view != restored;
                                        phone.pass_internet(&mut candidate, &holds, self.authority(&holds));
                                        *self.shared.booted.lock().unwrap() = Some((holds, model.clone()));
                                        Ok(())
                                    });
                                drop(flash);
                                match saved {
                                    Ok(()) => {
                                        monitor = snapshot_monitor.or(monitor);
                                        self.disconnect(&mut phone, &mut cable, &mut range, radio, &mut mail);
                                        // Exactly the normal Stop path. Keep all queued pictures and
                                        // sound for the encoder, ending before guest time goes back.
                                        self.shared.record.lock().unwrap().end(None);
                                        phone = candidate;
                                        offering = false; // nothing is on its way to this one
                                        // The restored phone watched its card leave while it was
                                        // saved; give it the time now, then put the card back.
                                        if phone.machine.rap().is_some() {
                                            card_at = Some(phone.machine.guest_time() + model.hz.millis(NO_CARD));
                                        }
                                        phone.reanchor();
                                        phone.set_message_centre(mail.as_ref().map(Mail::centre));
                                        if let Some(machine) = phone.machine.rap_mut() {
                                            machine.set_stations(fm.receives());
                                        }
                                        input = snapshot.input();
                                        // The power key of a phone that was shutting down. Nobody else lets go of it.
                                        for (key, _) in &input.pressed {
                                            if !input.held.contains(key) && !input.keys.contains(&(*key, false)) {
                                                input.keys.push_back((*key, false));
                                            }
                                        }
                                        governor = Governor::new(model.hz);
                                        governor.percent = snapshot.percent();
                                        let mut mixer = snapshot.mixer();
                                        mixer.still = user || resting;
                                        *self.shared.mixer.lock().unwrap() = mixer;
                                        saver.restored(phone.machine.changes());
                                        restore_blocked = false;
                                        waits = false;
                                        (shuts_down, step) = (None, 0);
                                        (behind, resumed, paced) = (0, Instant::now(), false);
                                        (wall, base) = (resumed, phone.machine.guest_time());
                                        (second, time_then, work_then) = (wall, base, phone.machine.icount());
                                        (ear, heard, showed) = (model.hz.samples(base), false, phone.lit());
                                        (times, alarm_asked, rest_saved) = (Resting { due: u64::MAX, ..Resting::default() }, false, None);
                                        shown = Shown::NEW;
                                        advance = phone.machine.clock_advance();
                                        started = phone.state().awake();
                                        self.restored_picture(&mut phone);
                                        self.shared.update(|s| {
                                            (s.save_error, s.saved_at) = (None, milliseconds(SystemTime::now()));
                                            s.recording = 0;
                                            s.shuts_down = None;
                                            s.net_monitor = monitor;
                                            s.needs_restart = waits_for_start;
                                            s.error.take_if(|e| e.starts_with("Could not go back:"));
                                        });
                                        self.shared.set(if user || resting { State::Paused } else { phone.state() });
                                        let _ = done.send(Ok((undo, outcome)));
                                    }
                                    Err(error) => {
                                        if error.pause {
                                            self.disconnect(&mut phone, &mut cable, &mut range, radio, &mut mail);
                                            range = None;
                                            restore_blocked = true;
                                        }
                                        // No new state was installed. An unsafe failure stays frozen.
                                        let why = if restore_blocked {
                                            format!("Could not go back: {}. Restart to load the saved phone.", error.reason)
                                        } else {
                                            format!("Could not go back: {}.", error.reason)
                                        };
                                        self.shared.update(|s| {
                                            s.error = Some(why.clone());
                                            s.save_error = Some(error.reason);
                                        });
                                        paced = false;
                                        self.shared.set(if restore_blocked || user || resting { State::Paused } else { phone.state() });
                                        let _ = done.send(Err(SnapshotError::Restore(why)));
                                    }
                                }
                            }
                        }
                    }
                    Ok(Order::Record(on)) => {
                        if on != self.shared.record.lock().unwrap().runs() {
                            let guest = phone.machine.guest_time();
                            let mut record = self.shared.record.lock().unwrap();
                            if on {
                                let pixel = model.pixel_shape();
                                let (size, given) = {
                                    let frame = self.shared.frame.lock().unwrap();
                                    let shows = phone.lit() && frame.pixels.len() == frame.size[0] * frame.size[1] * 3;
                                    (frame.size, if shows { frame.pixels.clone() } else { vec![0; frame.size[0] * frame.size[1] * 3] })
                                };
                                record.begin(model.hz.samples(guest), size, pixel, &given);
                                record.continue_sound(&self.shared.mixer.lock().unwrap());
                            } else {
                                record.end(None);
                            }
                        }
                    }
                    Ok(Order::Rest(on)) => {
                        if on && !self.rest.get() {
                            (times.from, times.ask_at) = (now, now);
                        } else if !on {
                            (resting, rest_saved) = (false, None);
                            self.shared.update(|s| s.rests = false);
                        }
                        self.rest.set(on);
                    }
                    Ok(order @ (Order::Restart | Order::TurnOff)) => {
                        if restore_blocked {
                            return if matches!(order, Order::Restart) { Ended::Restart } else { Ended::Off };
                        }
                        behind += phone.late();
                        // What the phone cannot do any more is in the save.
                        phone.machine.advance_clock(std::mem::take(&mut behind));
                        let mut needed = false;
                        self.shared.update(|s| needed = std::mem::take(&mut s.needs_restart));
                        if self.save(&mut phone, &mut saver, &mut monitor) {
                            return if matches!(order, Order::Restart) { Ended::Restart } else { Ended::Off };
                        }
                        self.shared.update(|s| s.needs_restart = needed);
                        paced = false;
                    }
                    Ok(Order::Card) => {
                        let inside = self.shared.card.lock().unwrap().0;
                        self.shared.update(|s| (s.card, s.card_error) = (inside, None));
                        if phone.machine.rap_mut().and_then(RapMachine::remove_card).is_some() {
                            card_at = Some(phone.machine.guest_time() + model.hz.millis(NO_CARD));
                        } else if card_at.is_none() {
                            card_at = Some(0);
                        }
                    }
                    Ok(Order::Cable(end)) => {
                        if end != self.end.get() || cable.is_none() {
                            self.cable(&mut phone, &mut cable, end);
                        }
                    }
                    Ok(Order::Serial(on)) => {
                        if on != self.carries.get() {
                            self.carries.set(on);
                            self.take_serial(&mut phone, on);
                        }
                    }
                    Ok(Order::Request(Job { id, request, part, private })) => match cable.as_ref().and_then(Plugged::computer) {
                        Some(mut computer) => {
                            let theirs = computer.request(request);
                            self.jobs.borrow_mut().add(theirs, id, part, private);
                        }
                        None => {
                            drop(request);
                            self.shared.answer(answer(id, part, private, Err(Error::Gone)).into_iter().collect());
                        }
                    },
                    Ok(Order::Cancel(id)) => {
                        let theirs = self.jobs.borrow().theirs(id);
                        if let (Some(mut computer), Some(theirs)) = (cable.as_ref().and_then(Plugged::computer), theirs) {
                            computer.cancel(theirs);
                        }
                    }
                    Ok(Order::Discard(done)) => return Ended::Discarded(done),
                    Ok(Order::Save(done, code)) => {
                        if restore_blocked {
                            let _ = done.send(Err("Restart to load the saved phone.".into()));
                            continue;
                        }
                        if let Some((kept, place)) = code.zip(self.shared.owner.code()) {
                            let code = phone.machine.compiled_code();
                            thread::spawn(move || {
                                place.write(&code);
                                drop(kept);
                            });
                        }
                        if !paused {
                            phone.machine.advance_clock(std::mem::take(&mut behind));
                        }
                        saver.ask(done);
                    }
                    Ok(Order::Hold(ready, release)) => {
                        if restore_blocked {
                            let _ = ready.send(Err("Restart to load the saved phone.".into()));
                            continue;
                        }
                        behind += phone.late();
                        if self.save(&mut phone, &mut saver, &mut monitor) {
                            let _ = ready.send(Ok(()));
                            let _ = release.recv(); // there is only silence at the end
                        } else {
                            let _ = ready.send(Err(self.shared.status.lock().unwrap().save_error.clone().unwrap_or_default()));
                        }
                        if !paused {
                            behind += phone.late();
                            (resumed, paced) = (Instant::now(), false);
                            (second, time_then, work_then) = (resumed, phone.machine.guest_time(), phone.machine.icount());
                        }
                    }
                    Ok(Order::ContinueAlone) => {
                        if let (Some((range, _)), Some(machine)) = (&mut range, phone.machine.rap()) {
                            range.continue_alone(machine);
                        }
                    }
                    Ok(Order::Start) => {}
                }
                if paused && !user && !resting {
                    behind += phone.late();
                    (resumed, paced) = (Instant::now(), false);
                    (second, time_then, work_then) = (resumed, phone.machine.guest_time(), phone.machine.icount());
                }
                paused = user || resting || restore_blocked;
                self.collect(&cable); // some need nothing of the phone
                self.range(&mut range, &mut phone, paused);
                self.shared.update(|s| s.paused_by_user = user);
                self.exchange(radio, &mut phone, paused);
                let waiting = self.shared.status.lock().unwrap().waiting.is_some();
                self.shared.set(if paused || waiting { State::Paused } else { phone.state() });
            }

            let before = phone.machine.guest_time();
            if card_at.take_if(|at| *at <= before).is_some() {
                self.card(&mut phone);
            }
            while let Some(&(key, down)) = input.keys.front() {
                if down {
                    input.pressed.push((key, before));
                } else {
                    let i = input.pressed.iter().position(|p| p.0 == key).expect("it was pressed before");
                    if before < input.pressed[i].1 + model.hz.millis(KEY_HOLD) {
                        break;
                    }
                    input.pressed.swap_remove(i);
                }
                phone.set_key(key, down);
                input.keys.pop_front();
            }

            if let Some(&(key, down, wait)) = steps.get(step).filter(|_| shuts_down.is_some() && before >= step_at && input.keys.is_empty()) {
                if phone.state().awake() {
                    input.keys.push_back((key, down));
                    (step, step_at) = ((step + 1) % steps.len(), before + model.hz.millis(wait));
                }
            }

            if before >= times.ask_at && phone.state().awake() {
                times.ask_at = before + model.hz.seconds(ASK_ALARM);
                if let Some(machine) = phone.machine.rap_mut() {
                    machine.ask_next_alarm();
                    alarm_asked = true;
                }
            }
            let machine = &mut phone.machine;
            if let Some(open) = machine.slider() {
                let wanted = self.shared.status.lock().unwrap().open;
                if open != wanted {
                    machine.set_slider(wanted);
                }
            }
            let mut device = Shown::now(&self.shared.chosen.lock().unwrap());
            // With a charger a phone does not go off: it stays on to show how it charges.
            device.charger &= shuts_down.is_none();
            if device != shown {
                shown = device;
                shown.tell(machine);
            }
            if shown.charger && started && !told_charger && machine.rap().is_some_and(|m| !m.can_charge()) {
                told_charger = true;
                self.shared.update(|s| s.notice = Some("The phone knows chargers from its next start on.".into()));
            }
            let (icount, skipped) = (machine.icount(), machine.skipped());
            let count = model.hz.micros(SLICE) * u64::from(governor.percent) / 100;
            let began = Instant::now();
            let ran = catch_unwind(AssertUnwindSafe(|| machine.run(count)));
            let took = began.elapsed();
            match ran {
                Ok(Ok(())) => {}
                failed => {
                    if !started {
                        self.shared.owner.started(false);
                    }
                    return Ended::Crashed(match failed {
                        Ok(Err(e)) => e,
                        _ => FAULT.into(), // told on stderr
                    });
                }
            }
            if machine.powered_off() {
                if self.save(&mut phone, &mut saver, &mut monitor) {
                    self.switched_off.set(shuts_down == Some(true));
                    return match shuts_down {
                        Some(true) => Ended::Restart,
                        Some(false) => Ended::Off,
                        None => Ended::OffByItself,
                    };
                }
                (paused, user) = (true, true); // going on tries again
                self.shared.update(|s| s.paused_by_user = true);
                self.shared.set(State::Paused);
                continue;
            }
            if let Some(Restart { reason, from, fault }) = machine.restart() {
                let why = fault.map_or_else(|| format!("reason 0x{reason:X} from 0x{from:08X}"), |fault| fault.to_string());
                let lived = model.hz.duration(machine.guest_time());
                let after = lived.as_secs_f64();
                complain(format_args!("{}: the phone restarted itself: {why}, {after:.3} s after its start", crate::system::now().format("%F %T")));
                if self.restarted.get() && lived < AGAIN && shuts_down.is_none() {
                    if !started {
                        self.shared.owner.started(false);
                    }
                    self.shared.update(|s| s.notice = None); // it did not help
                    return Ended::Crashed(format!("it restarts itself again and again, {why}"));
                }
                behind += phone.late();
                phone.machine.advance_clock(std::mem::take(&mut behind));
                if self.save(&mut phone, &mut saver, &mut monitor) {
                    // Whatever the reason, it was on its way out.
                    if let Some(again) = shuts_down {
                        return if again { Ended::Restart } else { Ended::Off };
                    }
                    self.shared.update(|s| s.notice = Some("The phone restarted itself.".into()));
                    self.restarted.set(true);
                    return Ended::Restart;
                }
                (paused, user) = (true, true); // going on tries again
                self.shared.update(|s| s.paused_by_user = true);
                self.shared.set(State::Paused);
                continue;
            }
            phone.exchange_packets();
            // What its serial tool has said and what the phone has put on its wire, at the speed
            // of the wire.
            if let Some(serial) = self.serial.borrow_mut().as_mut() {
                phone.exchange_serial(serial);
            }
            phone.machine.with_cell(|cell| match &mut mail {
                Some(mail) => mail.step(cell, range.as_mut().map(|(range, _)| range)),
                None if cell.take_sent().is_some() => cell.answer_sent(false),
                None => {}
            });
            if let Some(message) = mail.as_mut().and_then(|mail| mail.told()) {
                self.shared.update(|s| s.notice = Some(message));
            }
            if let (Some(hub), Some(machine)) = (&mut hub, phone.machine.rap()) {
                hub.step(machine, &self.shared.files);
            }
            let machine = &mut phone.machine;
            if offering && !machine.is_sending_settings() {
                offering = false;
                if let Some(mail) = &mail {
                    mail.settings_came();
                }
                // Those that came for MMS, with the internet off, may be long dismissed when it is switched on.
                let internet = self.shared.booted.lock().unwrap().as_ref().is_some_and(|b| b.0.internet);
                self.storage.set_offered(internet);
                self.storage.set_mms_offered(true);
            }
            if dating && !machine.rap().is_some_and(|m| m.is_correcting()) {
                dating = false;
                self.shared.owner.has_date();
            }
            let work = (machine.icount() - icount) - (machine.skipped() - skipped);
            let guest = machine.guest_time();
            let target = self.shared.status.lock().unwrap().target;
            // With a slower processor the first boot of a new phone hangs before the display
            // lights up.
            let target = if phone.state().awake() { target } else { STARTING };
            // Faster, its Bluetooth would not wait long enough for the other phone.
            let connected = phone.machine.rap().is_some_and(|m| {
                m.with_adapter(|a| a.is_on()).unwrap_or_else(|| m.with_bluetooth(|b, _| b.needs_real_time()))
            });
            let target = if connected || phone.machine.infrared() { target.min(100) } else { target };
            if governor.slice(guest - before, work, took, target) {
                phone.machine.set_cpu_speed(governor.percent);
            }

            let looked = std::mem::replace(&mut looks, phone.machine.rap().is_some_and(RapMachine::wants_camera));
            if looks || looked {
                let mut sees = self.shared.camera.lock().unwrap();
                // Android has a camera. On a computer this stands until the webcam's first frame
                // arrives, and whenever the camera of the computer cannot be used.
                if looks && !looked && cfg!(not(target_os = "android")) {
                    *sees = CameraFrame::test_picture();
                }
                if let Some(machine) = phone.machine.rap_mut().filter(|_| looks && sees.size[0] != 0) {
                    machine.set_camera_frame(&mut sees);
                }
                sees.clear();
            }

            let mut heard_now = self.shared.heard.lock().unwrap();
            if let Some(machine) = phone.machine.rap_mut().filter(|_| !heard_now.is_empty()) {
                machine.hear(&heard_now);
            }
            let mut listens = phone.machine.rap().is_some_and(RapMachine::wants_microphone);

            let mut outputs = phone.machine.take_outputs();
            if let Some(calls) = mail.as_mut().map(Mail::calls).filter(|calls| calls.talks()) {
                let (volume, muted) = phone.machine.call_sound();
                listens |= !muted;
                if !muted {
                    calls.say(&heard_now);
                }
                let (samples, now) = (calls.listen(volume), model.hz.samples(guest));
                // One piece behind the other; one that comes too far behind the phone is left out.
                ear = ear.max(now);
                if !samples.is_empty() && ear < now + EAR {
                    let length = samples.len() as u64 * nemu_core::SAMPLE_RATE / 8000;
                    outputs.push_back(Event { at: ear, output: Output::Samples { voice: true, samples } });
                    ear += length;
                }
            }
            heard_now.clear();
            drop(heard_now);
            phone.play_radio(&mut fm, model.hz.samples(guest), &mut outputs);
            {
                let mut recording = self.shared.record.lock().unwrap();
                if recording.runs() {
                    recording.sound(model.hz.samples(guest), outputs.clone());
                }
            }
            let mut mixer = self.shared.mixer.lock().unwrap();
            mixer.push(model.hz.samples(guest), outputs);
            if mixer.quiet {
                mixer.skip(phone.state().awake());
            }
            let vibra = if mixer.quiet { 0 } else { mixer.vibra };
            let (sounds, music) = mixer.heard();
            drop(mixer);
            let mut frame = self.shared.frame.lock().unwrap();
            let new = phone.new_picture(&mut frame.pixels);
            frame.serial += u64::from(new);
            let pictures = frame.serial;
            // A display that is off has white in its memory.
            let shows = phone.lit();
            if new || shows != showed {
                let mut recording = self.shared.record.lock().unwrap();
                if recording.runs() {
                    let black = if shows { vec![] } else { vec![0; frame.pixels.len()] };
                    recording.picture(model.hz.samples(guest), if shows { &frame.pixels } else { &black });
                }
            }
            showed = shows;
            drop(frame);
            if !started && phone.state().awake() {
                started = true;
                self.shared.owner.started(true);
            }

            let late = phone.late();
            behind += late;
            if late > ASLEEP {
                resumed = Instant::now();
            }
            // A new time would stop an alarm that rings.
            let rings = guest >= times.due && guest - times.due < model.hz.seconds(RUNG);
            if behind > 0 && !rings && (!sounds && vibra == 0 || resumed.elapsed() > RINGING) {
                phone.machine.advance_clock(std::mem::take(&mut behind));
            }
            let progress = phone.machine.clock_advance();
            if progress != advance {
                advance = progress;
                if matches!(advance, ClockAdvance::Done { .. }) {
                    // It knows nothing about its alarms any more.
                    (times.from, times.ask_at) = (times.from.max(guest), guest);
                }
                self.tell(progress);
            }
            if let Some(next) = phone.next_alarm().filter(|_| alarm_asked) {
                alarm_asked = false;
                // One that rings has been followed by the next one already. The seconds are rounded.
                if guest + model.hz.seconds(1) < times.due || guest >= times.due.saturating_add(model.hz.seconds(RUNG)) {
                    times.due = next.map_or(u64::MAX, |seconds| guest + model.hz.seconds(seconds));
                }
                let rings = next.map(|seconds| milliseconds(SystemTime::now()) + seconds * 1000);
                // it is the same one if only the rounding differs
                let same = |before: Option<u64>| before.zip(rings).map_or(before == rings, |(a, b)| a.abs_diff(b) < 2000);
                if !same(self.shared.status.lock().unwrap().alarm) {
                    self.shared.update(|s| s.alarm = rings);
                }
            }
            if saver.asked() || behind == 0 && phone.state().awake() {
                self.background_save(&mut saver, &mut phone);
            }

            waits = self.range(&mut range, &mut phone, false);
            self.exchange(radio, &mut phone, false);
            let now = Instant::now();
            let state = phone.state();
            let end = cable.as_mut().map_or(Cable::Unplugged, Plugged::poll);
            self.collect(&cable);
            let running = cable.as_ref().and_then(Plugged::computer).and_then(|c| c.progress());
            let progress = running.and_then(|(theirs, amount)| Some((self.jobs.borrow().id(theirs)?, amount)));
            let measured = now - second;
            self.shared.update(|s| {
                s.state = state;
                (s.vibra, s.sounds, s.music) = (vibra, sounds, music);
                (s.lit, s.light, s.vibrating, s.pictures) = (phone.lit(), phone.light(), vibra > 0, pictures);
                (s.brightness, s.key_light) = (phone.brightness(), phone.key_light());
                (s.cable, s.wants_camera, s.wants_microphone) = (end, looks, listens);
                if new {
                    s.composer = phone.composer();
                    s.net_monitor = monitor;
                }
                let record = self.shared.record.lock().unwrap();
                s.recording = if record.runs() { record.millis() } else { 0 };
                if progress.map(|p| p.0) != s.progress.map(|p| p.0) || told.elapsed() > PROGRESS {
                    (s.progress, told) = (progress, now);
                }
                if measured >= Duration::from_secs(1) {
                    let icount = phone.machine.icount();
                    let percent = |cycles| (model.hz.duration(cycles).as_secs_f64() / measured.as_secs_f64() * 100.0).round() as u32;
                    (s.speed, s.clock) = (percent(icount - work_then), percent(guest - time_then));
                    s.megahertz = ((icount - work_then) as f64 / measured.as_secs_f64() / 1e6).round() as u32;
                    (second, time_then, work_then) = (now, guest, icount);
                }
            });

            // A start does not wait before the phone can be heard, and the clock counts from there.
            heard |= sounds || vibra != 0;
            let waits = heard || state.awake();
            let due = wall + model.hz.duration(guest - base);
            if !paced || !waits || now > due + BEHIND {
                paced = waits;
                (wall, base) = (now, guest);
            } else {
                thread::sleep(due.saturating_duration_since(now));
            }
        }
    }
}
