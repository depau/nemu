//! The telephone exchange: calls between the phones that run in this process. Nothing leaves it.
//!
//! Each running phone has a line, under its number. One that is off, stands still, or runs in
//! another process does not look at its line, and cannot be reached.
//!
//! The sound goes the same way: what the microphone of one phone hears is played by the other. So neither the
//! network nor the phones' DSPs need channels and codecs for speech.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, atomic::{AtomicU64, Ordering}};
use std::time::{Duration, Instant};

use nemu_gsm::{cause, CallEvent, Cell};

/// A line whose phone has not looked at it for so long is dead. It looks after every slice of time.
const DEAD: Duration = Duration::from_secs(2);
/// So long a phone rings at most.
const PATIENCE: Duration = Duration::from_secs(60);

#[derive(Debug, PartialEq, Eq)]
enum Signal {
    Calls,
    Rings,
    Answers,
    /// 8000 samples in a second.
    Sound(Vec<i16>),
    Ends(u8),
}

struct Line {
    seen: Instant,
    generation: u64,
    /// From whom, from which execution, and what.
    inbox: VecDeque<(String, u64, Signal)>,
}

#[derive(Default)]
pub(super) struct Exchange(Mutex<HashMap<String, Line>>);

/// The other phone of a call.
struct Other {
    number: String,
    generation: u64,
    since: Instant,
    /// This one has dialled.
    dials: bool,
    answered: Option<Instant>,
}

impl Other {
    fn past(&self) -> Past {
        Past { number: self.number.clone(), dialled: self.dials, ago: self.since.elapsed(), talked: self.answered.map(|at| at.elapsed()) }
    }
}

/// A call that is over, for the log of the phone.
pub(super) struct Past {
    pub number: String,
    pub dialled: bool,
    /// Since it began, and since somebody answered.
    pub ago: Duration,
    pub talked: Option<Duration>,
}

/// What a running phone has to do with it.
pub(crate) struct Calls {
    exchange: Arc<Exchange>,
    number: String,
    generation: u64,
    other: Option<Other>,
    /// What the other phone has heard and this one has not played yet.
    ear: Vec<i16>,
    past: Vec<Past>,
}

impl Calls {
    pub(super) fn new(exchange: Arc<Exchange>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Calls { exchange, number: String::new(), generation: NEXT.fetch_add(1, Ordering::Relaxed), other: None, ear: Vec::new(), past: Vec::new() }
    }

    /// End the real exchange leg and discard its receive queue. Late signals still name the
    /// old generation, so even another call to the same number cannot accept them.
    pub fn disconnect(&mut self) {
        let past = self.take_past();
        *self = Self::new(self.exchange.clone());
        self.past = past;
    }

    /// The calls that are over, and the one that ends now because the phone does.
    pub(super) fn take_past(&mut self) -> Vec<Past> {
        // It stays in `other`: dropping this tells the other phone.
        self.past.extend(self.other.as_ref().map(Other::past));
        std::mem::take(&mut self.past)
    }

    /// Those that are over, while the phone goes on.
    pub(super) fn ended(&mut self) -> std::vec::Drain<'_, Past> {
        self.past.drain(..)
    }

    fn over(&mut self) {
        self.past.extend(self.other.take().map(|other| other.past()));
    }

    /// Is there a call?
    pub fn any(&self) -> bool {
        self.other.is_some()
    }

    /// Is somebody at both ends?
    pub fn talks(&self) -> bool {
        self.other.as_ref().is_some_and(|other| other.answered.is_some())
    }

    /// The microphone has heard this.
    pub fn say(&self, samples: &[i16]) {
        if self.talks() && !samples.is_empty() {
            self.tell(Signal::Sound(samples.into()));
        }
    }

    /// What the other phone's microphone has heard, at one of the volumes from 0 to 9.
    pub fn listen(&mut self, volume: u8) -> Vec<i16> {
        // 2 dB a step, not measured
        let gain = 10f32.powf(-0.1 * f32::from(9 - volume.min(9)));
        let mut samples = std::mem::take(&mut self.ear);
        samples.iter_mut().for_each(|s| *s = (f32::from(*s) * gain) as i16);
        samples
    }

    fn tell(&self, signal: Signal) {
        let Some(other) = &self.other else { return };
        if let Some(line) = self.exchange.0.lock().unwrap().get_mut(&other.number)
            .filter(|line| line.generation == other.generation)
        {
            line.inbox.push_back((self.number.clone(), self.generation, signal));
        }
    }

    fn begin(&mut self, number: String, dials: bool) {
        let generation = self.exchange.0.lock().unwrap().get(&number).map_or(0, |line| line.generation);
        self.other = Some(Other { number, generation, since: Instant::now(), dials, answered: None });
    }

    fn end(&mut self, cell: &mut Cell, cause: u8) {
        cell.hang_up(cause);
        self.over();
    }

    /// After every run of the phone, which has this number now. `exists`: is there a phone with this one?
    pub fn step(&mut self, cell: &mut Cell, number: &str, exists: impl Fn(&str) -> bool) {
        cell.take_calls();
        let mut lines = self.exchange.0.lock().unwrap();
        if self.number != number {
            lines.remove(&self.number);
            self.number = number.into();
        }
        let line = lines.entry(number.into()).or_insert_with(|| Line {
            seen: Instant::now(), generation: self.generation, inbox: VecDeque::new(),
        });
        line.seen = Instant::now();
        let inbox = std::mem::take(&mut line.inbox);
        let is_there = |lines: &HashMap<String, Line>, number: &str| lines.get(number).is_some_and(|l| l.seen.elapsed() < DEAD);
        let lost = self.other.as_ref().is_some_and(|other| {
            !is_there(&lines, &other.number) || lines.get(&other.number).is_some_and(|line| line.generation != other.generation)
        });
        drop(lines);

        while let Some(event) = cell.take_call() {
            match event {
                CallEvent::Dials(to) if to == number => cell.hang_up(cause::BUSY),
                CallEvent::Dials(to) => {
                    if is_there(&self.exchange.0.lock().unwrap(), &to) {
                        self.begin(to, true);
                        self.tell(Signal::Calls);
                    } else {
                        cell.hang_up(if exists(&to) { cause::AWAY } else { cause::UNKNOWN });
                        self.past.push(Past { number: to, dialled: true, ago: Duration::ZERO, talked: None });
                    }
                }
                CallEvent::Rings => self.tell(Signal::Rings),
                CallEvent::Answers => {
                    self.tell(Signal::Answers);
                    self.other.iter_mut().for_each(|other| other.answered = Some(Instant::now()));
                }
                CallEvent::Ends(cause) => {
                    self.tell(Signal::Ends(cause));
                    self.over();
                }
            }
        }
        for (from, generation, signal) in inbox {
            if !self.exchange.0.lock().unwrap().get(&from).is_some_and(|line| line.generation == generation) {
                continue;
            }
            let ours = self.other.as_ref().is_some_and(|other| other.number == from && other.generation == generation);
            match signal {
                Signal::Calls if self.other.is_none() && cell.can_call() => {
                    cell.call(&from);
                    self.begin(from, false);
                }
                Signal::Calls => {
                    let cause = if cell.registered() { cause::BUSY } else { cause::AWAY };
                    if let Some(line) = self.exchange.0.lock().unwrap().get_mut(&from) {
                        line.inbox.push_back((number.into(), self.generation, Signal::Ends(cause)));
                    }
                }
                _ if !ours => {} // from a call that is over
                Signal::Rings => cell.other_rings(),
                Signal::Answers => {
                    cell.other_answers();
                    self.other.iter_mut().for_each(|other| other.answered = Some(Instant::now()));
                }
                Signal::Sound(samples) => self.ear.extend(samples),
                Signal::Ends(cause) => self.end(cell, cause),
            }
        }
        if lost && self.other.is_some() {
            self.end(cell, cause::AWAY);
        }
        if self.other.as_ref().is_some_and(|other| other.dials && other.answered.is_none() && other.since.elapsed() > PATIENCE) {
            self.tell(Signal::Ends(cause::NORMAL));
            self.end(cell, cause::NO_ANSWER);
        }
    }
}

impl Drop for Calls {
    fn drop(&mut self) {
        self.tell(Signal::Ends(cause::AWAY));
        self.exchange.0.lock().unwrap().remove(&self.number);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nemu_gsm::Network;

    #[test]
    fn snapshot_disconnect_rejects_late_answers_even_when_the_same_number_calls_again() {
        let exchange: Arc<Exchange> = Arc::default();
        let mut cell = Cell::new(Network::default());
        let (mut first, mut second) = (Calls::new(exchange.clone()), Calls::new(exchange.clone()));
        first.step(&mut cell, "222222", |_| true);
        second.step(&mut cell, "333333", |_| true);
        first.begin("333333".into(), true);
        second.begin("222222".into(), false);
        let old = first.generation;
        first.disconnect();
        first.step(&mut cell, "222222", |_| true);
        first.begin("333333".into(), true);
        // A worker still holding the old execution's reply cannot affect the new line.
        exchange.0.lock().unwrap().get_mut("333333").unwrap().inbox.push_back(("222222".into(), old, Signal::Answers));
        second.step(&mut cell, "333333", |_| true);
        assert!(!second.talks(), "an old answer must not revive the discarded call");
        second.begin("222222".into(), false);
        second.tell(Signal::Answers);
        first.step(&mut cell, "222222", |_| true);
        assert!(first.talks(), "a new reply from the new call still works");
    }

    /// The phones themselves are tried in `nemu-gsm`; here, one that never comes.
    #[test]
    fn a_line_is_there_while_its_phone_runs() {
        let exchange: Arc<Exchange> = Arc::default();
        let mut cell = Cell::new(Network::default());
        let mut calls = [0, 1].map(|_| Calls::new(exchange.clone()));
        calls[0].step(&mut cell, "222222", |_| true);
        calls[1].step(&mut cell, "333333", |_| true);
        calls[0].begin("333333".into(), true);
        calls[0].tell(Signal::Calls);
        // it is not in the network yet, and says so
        calls[1].step(&mut cell, "333333", |_| true);
        assert!(!calls[1].any() && calls[0].any());
        calls[0].step(&mut cell, "222222", |_| true);
        assert!(!calls[0].any());
        // the other phone is switched off during a call
        calls[0].begin("333333".into(), true);
        let [first, second] = &mut calls;
        second.begin("222222".into(), false);
        *second = Calls::new(exchange.clone());
        first.step(&mut cell, "222222", |_| true);
        assert!(!first.any());
        assert_eq!(exchange.0.lock().unwrap().len(), 1);
    }

    #[test]
    fn sound_goes_over_only_while_both_talk() {
        let exchange: Arc<Exchange> = Arc::default();
        let mut cell = Cell::new(Network::default());
        let mut calls = ["222222", "333333"].map(|number| {
            let mut calls = Calls::new(exchange.clone());
            calls.step(&mut cell, number, |_| true);
            calls
        });
        let [first, second] = &mut calls;
        first.begin("333333".into(), true);
        second.begin("222222".into(), false);
        first.say(&[1000]);
        for one in [&mut *first, &mut *second] {
            one.other.as_mut().unwrap().answered = Some(Instant::now());
        }
        first.say(&[10_000, -10_000]);
        second.step(&mut cell, "333333", |_| true);
        assert_eq!(second.listen(4), [3162, -3162]);
        assert!(second.listen(9).is_empty());
    }
}
