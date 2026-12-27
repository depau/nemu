//! Which other phones are in Bluetooth range: the running ones of this computer, in this
//! process or another one. All that share a key are in range of each other; what they see of
//! each other is up to their own Bluetooth.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nemu_family_rap::RapMachine;
use nemu_group::{Key, Names, Participant};

/// A shorter wait is not shown.
const NOTICEABLE: Duration = Duration::from_millis(200);
/// Between two looks at who is there, for the user.
const LOOK: Duration = Duration::from_millis(100);

/// In the data folder, for all phones of this user.
pub const FILE: &str = "range.key";

/// The name of this device in it.
// ponytail: one name for all, until other devices can be in range
pub const HERE: &str = "This device";

/// The key in this file, made if it does not exist. `None` if the file cannot be used: the phone
/// also runs without the others.
pub(crate) fn key(file: &Path) -> Option<Key> {
    let made = file.parent().map_or(Ok(()), std::fs::create_dir_all);
    let key = made.and_then(|()| Key::load_or_create(file));
    key.inspect_err(|e| eprintln!("{}: {e}", file.display())).ok()
}

/// Another phone in range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InRange {
    pub phone: String,
    pub model: String,
    /// The device it runs on.
    pub device: String,
    pub paused: bool,
    /// Its Bluetooth is connected with this phone's.
    pub connected: bool,
}

/// This phone stands still because of another one that it is connected with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub phone: String,
    pub device: String,
    /// Its user has paused it. Otherwise nothing is heard from it.
    pub paused: bool,
}

/// What the user sees of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct View {
    pub bluetooth: bool,
    pub in_range: Arc<[InRange]>,
    pub waiting: Option<Waiting>,
}

impl Default for View {
    fn default() -> Self {
        View { bluetooth: false, in_range: Arc::new([]), waiting: None }
    }
}

/// The phone's part in it, while it is on.
pub(crate) struct Range {
    group: Participant,
    view: View,
    looked: Instant,
    /// Since when the phone waits.
    waits: Option<Instant>,
}

impl Range {
    pub fn new(key: Key, names: Names) -> Self {
        Range { group: Participant::new(key, names), view: View::default(), looked: Instant::now(), waits: None }
    }

    /// Exchange messages with the others. Call it after every slice, and about every 10 ms while
    /// the phone stands still and [`Range::must_answer`]. True if the phone has to wait.
    pub fn step(&mut self, machine: &RapMachine, paused: bool) -> bool {
        self.group.set_paused(paused);
        let group = &mut self.group;
        let waiting = machine.with_bluetooth(|bluetooth, now| {
            group.step(bluetooth, now);
            group.waiting_for(bluetooth).map(|w| Waiting {
                phone: w.names.phone.clone(),
                device: w.names.device.clone(),
                paused: w.paused,
            })
        });
        let since = waiting.is_some().then(|| self.waits.unwrap_or_else(Instant::now));
        self.waits = since;
        self.view.waiting = waiting.filter(|_| since.is_some_and(|s| s.elapsed() >= NOTICEABLE));
        if self.looked.elapsed() >= LOOK {
            self.looked = Instant::now();
            self.look(machine);
        }
        since.is_some()
    }

    fn look(&mut self, machine: &RapMachine) {
        let (bluetooth, mut others) = machine.with_bluetooth(|bluetooth, _| {
            let others = self.group.members(bluetooth).map(|m| InRange {
                phone: m.names.phone.clone(),
                model: m.names.model.clone(),
                device: m.names.device.clone(),
                paused: m.paused,
                connected: m.linked,
            });
            (bluetooth.is_on(), others.collect::<Vec<_>>())
        });
        others.sort_by(|a, b| (&a.device, &a.phone).cmp(&(&b.device, &b.phone)));
        self.view.bluetooth = bluetooth;
        if *others != *self.view.in_range {
            self.view.in_range = others.into();
        }
    }

    /// Do others have to hear from this phone even while it stands still?
    pub fn must_answer(&self) -> bool {
        self.view.bluetooth && !self.view.in_range.is_empty()
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    /// End the connection with the phone that this one waits for.
    pub fn continue_alone(&mut self, machine: &RapMachine) {
        machine.with_bluetooth(|bluetooth, now| self.group.stop_waiting(bluetooth, now));
    }
}
