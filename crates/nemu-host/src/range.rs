//! Which other phones are in Bluetooth range: the running ones of this device, in this process
//! or another one, and those of the devices that the user has added, see [`crate::Sharing`]. All that
//! share a key are in range of each other; what they see of each other is up to their own
//! Bluetooth.

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nemu_family_rap::RapMachine;
use nemu_group::{Names, Participant, PhoneEntry, TextEvent, TextPacket};

use crate::sharing::Membership;

/// A shorter wait is not shown.
const NOTICEABLE: Duration = Duration::from_millis(200);
/// Between two looks at who is there, for the user.
const LOOK: Duration = Duration::from_millis(100);
/// Between two looks at whether the user has changed the range.
pub(crate) const FOLLOW: Duration = Duration::from_secs(1);

/// Another phone in range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InRange {
    /// Tells it from another one with the same names. Another one after each start.
    pub id: u64,
    /// It runs on this device.
    pub here: bool,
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

/// Why this phone does not see others that should be there, although its Bluetooth is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RangeProblem {
    /// Eight others run on this device already, so it is out of range.
    Full,
    /// This other phone on this device has the same Bluetooth address and was there first, so
    /// this one is out of range.
    SameAddress { phone: String },
    /// The same on another device. The two cannot see each other, and others see only one.
    SameAddressElsewhere { phone: String, device: String },
}

/// What the user sees of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct View {
    pub bluetooth: bool,
    /// What the phone calls itself, "" while its Bluetooth is off.
    pub name: String,
    pub in_range: Arc<[InRange]>,
    pub waiting: Option<Waiting>,
    pub problem: Option<RangeProblem>,
}

impl Default for View {
    fn default() -> Self {
        View { bluetooth: false, name: String::new(), in_range: Arc::new([]), waiting: None, problem: None }
    }
}

/// The phone's part in it, while it is on.
pub(crate) struct Range {
    group: Participant,
    place: Membership,
    names: Names,
    own: [u8; 16],
    /// Effective numbers of all local and remote phones, for texts and the SIM phone book.
    phones: Vec<PhoneEntry>,
    /// The phone book as it was told to the SIM card last.
    book: Vec<(String, String)>,
    view: View,
    elsewhere: Vec<Ipv4Addr>,
    looked: Instant,
    /// Since when the phone waits.
    waits: Option<Instant>,
}

impl Range {
    /// The phone and its model as others see them.
    pub fn new(place: Membership, phone: String, model: String, own: [u8; 16], local: Vec<PhoneEntry>) -> Self {
        let names = Names { phone, model, device: place.device.clone() };
        let mut group = Participant::new(place.key.clone(), names.clone());
        group.set_reach(place.reach.clone());
        group.set_directory(local.clone());
        Range { group, place, names, own, phones: local, book: Vec::new(), view: View::default(), elsewhere: Vec::new(), looked: Instant::now(), waits: None }
    }

    /// The user may have changed something. With another key the phone loses its connections; with
    /// another name it does not, so the others see that only when there is none.
    pub fn follow(&mut self, machine: Option<&RapMachine>, place: Membership, phone: String, local: Vec<PhoneEntry>, all: Vec<PhoneEntry>) {
        let names = Names { phone, model: self.names.model.clone(), device: place.device.clone() };
        let moves = place.key != self.place.key;
        let linked = || machine.is_some_and(|m| m.with_bluetooth(|bluetooth, _| bluetooth.links().next().is_some()));
        if moves || names != self.names && !linked() {
            machine.map(|m| m.with_bluetooth(|bluetooth, now| self.group.leave(bluetooth, now)));
            *self = Range { view: std::mem::take(&mut self.view), ..Range::new(place, names.phone, names.model, self.own, local) };
            self.phones = all;
        } else {
            if place.reach != self.place.reach {
                self.group.set_reach(place.reach.clone());
                self.place.reach = place.reach;
            }
            self.set_phones(local, all);
        }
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
            self.look(Some(machine));
        }
        since.is_some()
    }

    /// A phone without Bluetooth still takes part in directories and text messages.
    pub fn step_texts(&mut self, paused: bool) {
        self.group.set_paused(paused);
        self.group.step_texts();
        if self.looked.elapsed() >= LOOK {
            self.looked = Instant::now();
            self.look(None);
        }
    }

    fn look(&mut self, machine: Option<&RapMachine>) {
        self.elsewhere.clear();
        self.elsewhere.extend(self.group.addresses());
        let Some(machine) = machine else {
            self.view.bluetooth = false;
            self.view.name.clear();
            self.view.in_range = Arc::new([]);
            self.view.problem = None;
            return;
        };
        let (bluetooth, name, mut others, same) = machine.with_bluetooth(|bluetooth, _| {
            let others = self.group.members(bluetooth).map(|m| InRange {
                id: u64::from_be_bytes(m.id),
                here: m.here,
                phone: m.names.phone.clone(),
                model: m.names.model.clone(),
                device: m.names.device.clone(),
                paused: m.paused,
                connected: m.linked,
            });
            let state = bluetooth.state();
            let own = state.address;
            let here = self.group.same_address(own).map(|n| RangeProblem::SameAddress { phone: n.phone.clone() });
            let same = here.or_else(|| {
                let Names { phone, device, .. } = self.group.same_address_elsewhere(own)?.clone();
                Some(RangeProblem::SameAddressElsewhere { phone, device })
            });
            (bluetooth.is_on(), String::from_utf8_lossy(&state.name).into_owned(), others.collect::<Vec<_>>(), same)
        });
        let full = bluetooth && self.group.port().is_none();
        self.view.problem = if full { Some(RangeProblem::Full) } else { same };
        others.sort_by(|a, b| (!a.here, &a.device, &a.phone, a.id).cmp(&(!b.here, &b.device, &b.phone, b.id)));
        self.view.bluetooth = bluetooth;
        self.view.name = name;
        if *others != *self.view.in_range {
            self.view.in_range = others.into();
        }
    }

    /// Where the phones of other devices say that they are.
    pub fn elsewhere(&self) -> &[Ipv4Addr] {
        &self.elsewhere
    }

    /// Close everything until the next [`Range::step`].
    pub fn leave(&mut self, machine: &RapMachine) {
        machine.with_bluetooth(|bluetooth, now| self.group.leave(bluetooth, now));
    }

    /// Do others have to hear from this phone even while it stands still?
    pub fn must_answer(&self) -> bool {
        !self.phones.is_empty() || self.view.bluetooth && !self.view.in_range.is_empty()
    }

    /// Raw remote entries, before the common number-collision rule.
    pub fn remote_phones(&self) -> Vec<PhoneEntry> {
        self.group.directory()
    }

    pub fn set_phones(&mut self, local: Vec<PhoneEntry>, all: Vec<PhoneEntry>) {
        self.group.set_directory(local);
        self.phones = all;
        self.book.clear();
    }

    pub fn phones(&self) -> &[PhoneEntry] {
        &self.phones
    }

    /// Nemu and every other phone, including saved phones that are off. `None` if nothing changed
    /// since the last call, so the SIM card is not rewritten every second.
    pub fn phone_book(&mut self) -> Option<Vec<(String, String)>> {
        let mut names: Vec<_> = self.phones.iter().filter(|p| p.id != self.own).map(|p| (p.name.clone(), p.number.clone())).collect();
        names.sort();
        let book = [vec![("Nemu".into(), "6368".into())], names].concat();
        (book != self.book).then(|| {
            self.book = book.clone();
            book
        })
    }

    pub fn take_texts(&mut self) -> Vec<TextEvent> {
        self.group.take_texts()
    }

    pub fn send_text(&mut self, packet: TextPacket) -> bool {
        self.group.send_text(packet)
    }

    pub fn accept_text(&mut self, id: [u8; 16], to: [u8; 16]) -> bool {
        self.group.accept_text(id, to)
    }

    pub fn leave_texts(&mut self) {
        self.group.leave_texts();
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    /// End the connection with the phone that this one waits for.
    pub fn continue_alone(&mut self, machine: &RapMachine) {
        machine.with_bluetooth(|bluetooth, now| self.group.stop_waiting(bluetooth, now));
    }
}
