//! The telephone exchange: calls between the phones that run in this process. Nothing leaves it.
//!
//! Each running phone has a line, under its number. One that is off, stands still, or runs in
//! another process does not look at its line, and cannot be reached.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nemu_gsm::{cause, CallEvent, Cell};

/// A line whose phone has not looked at it for so long is dead. It looks after every slice of time.
const DEAD: Duration = Duration::from_secs(2);
/// So long a phone rings at most.
const PATIENCE: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Signal {
    Calls,
    Rings,
    Answers,
    Ends(u8),
}

struct Line {
    seen: Instant,
    /// From whom, and what.
    inbox: VecDeque<(String, Signal)>,
}

#[derive(Default)]
pub(super) struct Exchange(Mutex<HashMap<String, Line>>);

/// The other phone of a call.
struct Other {
    number: String,
    since: Instant,
    /// This one has dialled.
    dials: bool,
    answered: bool,
}

/// What a running phone has to do with it.
pub(super) struct Calls {
    exchange: Arc<Exchange>,
    number: String,
    other: Option<Other>,
}

impl Calls {
    pub fn new(exchange: Arc<Exchange>) -> Self {
        Calls { exchange, number: String::new(), other: None }
    }

    /// Is there a call?
    pub fn any(&self) -> bool {
        self.other.is_some()
    }

    fn tell(&self, signal: Signal) {
        let Some(other) = &self.other else { return };
        if let Some(line) = self.exchange.0.lock().unwrap().get_mut(&other.number) {
            line.inbox.push_back((self.number.clone(), signal));
        }
    }

    fn begin(&mut self, number: String, dials: bool) {
        self.other = Some(Other { number, since: Instant::now(), dials, answered: false });
    }

    fn end(&mut self, cell: &mut Cell, cause: u8) {
        cell.hang_up(cause);
        self.other = None;
    }

    /// After every run of the phone, which has this number now. `exists`: is there a phone with this one?
    pub fn step(&mut self, cell: &mut Cell, number: &str, exists: impl Fn(&str) -> bool) {
        cell.take_calls();
        let mut lines = self.exchange.0.lock().unwrap();
        if self.number != number {
            lines.remove(&self.number);
            self.number = number.into();
        }
        let line = lines.entry(number.into()).or_insert_with(|| Line { seen: Instant::now(), inbox: VecDeque::new() });
        line.seen = Instant::now();
        let inbox = std::mem::take(&mut line.inbox);
        let is_there = |lines: &HashMap<String, Line>, number: &str| lines.get(number).is_some_and(|l| l.seen.elapsed() < DEAD);
        let lost = self.other.as_ref().is_some_and(|other| !is_there(&lines, &other.number));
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
                    }
                }
                CallEvent::Rings => self.tell(Signal::Rings),
                CallEvent::Answers => {
                    self.tell(Signal::Answers);
                    self.other.iter_mut().for_each(|other| other.answered = true);
                }
                CallEvent::Ends(cause) => {
                    self.tell(Signal::Ends(cause));
                    self.other = None;
                }
            }
        }
        for (from, signal) in inbox {
            let ours = self.other.as_ref().is_some_and(|other| other.number == from);
            match signal {
                Signal::Calls if self.other.is_none() && cell.can_call() => {
                    cell.call(&from);
                    self.begin(from, false);
                }
                Signal::Calls => {
                    let cause = if cell.registered() { cause::BUSY } else { cause::AWAY };
                    if let Some(line) = self.exchange.0.lock().unwrap().get_mut(&from) {
                        line.inbox.push_back((number.into(), Signal::Ends(cause)));
                    }
                }
                _ if !ours => {} // from a call that is over
                Signal::Rings => cell.other_rings(),
                Signal::Answers => {
                    cell.other_answers();
                    self.other.iter_mut().for_each(|other| other.answered = true);
                }
                Signal::Ends(cause) => self.end(cell, cause),
            }
        }
        if lost && self.other.is_some() {
            self.end(cell, cause::AWAY);
        }
        if self.other.as_ref().is_some_and(|other| other.dials && !other.answered && other.since.elapsed() > PATIENCE) {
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
}
