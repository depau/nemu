//! Saves a phone while it goes on running, without holding it up: the flash is copied in
//! pieces, one for each slice, and another thread hashes and writes the copy.

use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use crate::machine::AnyMachine;
use crate::storage::{Rest, Storage};

/// The flash must not have changed for so long. The firmware writes in bursts.
const STILL: Duration = Duration::from_secs(3);
/// After a failed save, for example on a full disk.
const RETRY: Duration = Duration::from_secs(60);
/// Copied at a time.
const PIECE: usize = 1 << 20;

pub(crate) struct Saver {
    storage: Arc<Storage>,
    /// The count of flash changes that is saved or being saved. `None` after a failure.
    saved: Option<u64>,
    /// The latest count, and not to save before.
    changes: u64,
    wait: Instant,
    copy: Vec<u8>,
    thread: Option<JoinHandle<Result<(), String>>>,
    /// They wait for the next save, and for the one under way.
    asked: Vec<Sender<Result<(), String>>>,
    waiting: Vec<Sender<Result<(), String>>>,
}

impl Saver {
    /// For a machine that has just been made from the storage.
    pub fn new(storage: Arc<Storage>) -> Self {
        Self { storage, saved: Some(0), changes: 0, wait: Instant::now(), copy: Vec::new(), thread: None, asked: Vec::new(), waiting: Vec::new() }
    }

    /// Save as soon as possible, also a phone whose flash changes just now, and answer then.
    pub fn ask(&mut self, done: Sender<Result<(), String>>) {
        self.asked.push(done);
    }

    pub fn asked(&self) -> bool {
        !self.asked.is_empty()
    }

    /// Is something not on the disk yet?
    pub fn busy(&self, machine: &AnyMachine) -> bool {
        self.thread.is_some() || self.asked() || self.saved != Some(machine.changes()) && !machine.settling()
    }

    /// Between two runs of the machine. `at` is what its clock shows, see [`crate::machine::Machine::clock_time`]. Returns
    /// the result of a save that has just ended.
    pub fn step(&mut self, machine: &mut AnyMachine, at: SystemTime) -> Option<Result<(), String>> {
        let now = Instant::now();
        if let Some(thread) = self.thread.take_if(|t| t.is_finished()) {
            let result = thread.join().unwrap_or_else(|_| Err("a fault in Nemu itself".into()));
            if result.is_err() {
                self.saved = None;
                self.wait = now + RETRY;
            }
            self.waiting.drain(..).for_each(|w| drop(w.send(result.clone())));
            return Some(result);
        }
        let changes = machine.changes();
        if changes != self.changes {
            self.changes = changes;
            self.wait = self.wait.max(now + STILL);
            self.copy = Vec::new();
        }
        if self.thread.is_some() {
            return None;
        }
        if self.asked() {
            self.waiting.append(&mut self.asked);
            if self.saved == Some(changes) {
                self.waiting.drain(..).for_each(|w| drop(w.send(Ok(()))));
                return None;
            }
            // In one piece, 64 MB in about 25 ms. With `settling` it is an earlier state.
            let (flash, rest) = machine.saved();
            self.copy = Vec::new();
            let (flash, settled) = (flash.to_vec(), !machine.settling());
            self.write(flash, rest, settled.then_some(changes), machine.learned(), at);
            return None;
        }
        if self.saved == Some(changes) || now < self.wait || machine.settling() {
            return None;
        }
        if machine.copy_flash(&mut self.copy, PIECE) {
            let copy = std::mem::take(&mut self.copy);
            let rest = machine.saved().1;
            self.write(copy, rest, Some(changes), machine.learned(), at);
        }
        None
    }

    fn write(&mut self, copy: Vec<u8>, rest: Rest, changes: Option<u64>, learned: Vec<u8>, at: SystemTime) {
        let storage = self.storage.clone();
        self.saved = changes;
        self.thread = Some(thread::spawn(move || storage.save(&copy, &rest, at, &learned)));
    }

    /// Join the old writer and cancel copies/requests belonging to the discarded timeline.
    pub fn quiesce(&mut self) {
        self.finish();
        self.copy.clear();
        self.saved = None;
        for waiting in self.asked.drain(..) {
            let _ = waiting.send(Err("cancelled by restoring the phone".into()));
        }
    }

    /// The restored generation is already durable, including its guest clock.
    pub fn restored(&mut self, changes: u64) {
        self.saved = Some(changes);
        self.changes = changes;
        self.copy.clear();
        self.wait = Instant::now();
    }

    /// Wait until nothing is being written any more.
    pub fn finish(&mut self) {
        if let Some(thread) = self.thread.take() {
            let result = thread.join().unwrap_or_else(|_| Err("a fault in Nemu itself".into()));
            self.waiting.drain(..).for_each(|w| drop(w.send(result.clone())));
        }
    }
}

impl Drop for Saver {
    fn drop(&mut self) {
        self.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::testing::Temp;
    use nemu_family_dct3::{Board, Dct3Machine};

    #[test]
    fn snapshot_commit_cannot_be_overwritten_by_an_old_writer_or_queued_copy() {
        let temp = Temp::new("snapshot-saver");
        let storage = Arc::new(Storage::open(&temp.0).unwrap());
        let mut saver = Saver::new(storage.clone());
        let (old_done, old_result) = std::sync::mpsc::channel();
        saver.waiting.push(old_done);
        saver.write(vec![1; 2 << 20], Rest { rtc: [1; 4], sim: Some(vec![1; 13]) }, Some(99), vec![], SystemTime::now());
        let (queued, cancelled) = std::sync::mpsc::channel();
        saver.ask(queued);
        saver.copy = vec![1; PIECE];

        let mut machine = AnyMachine::Dct3(Box::new(Dct3Machine::new(Board::nhm5(), &vec![2; 2 << 20])));
        saver.quiesce();
        assert!(old_result.recv().unwrap().is_ok(), "the old writer finishes before the restore");
        assert!(cancelled.recv().unwrap().is_err(), "old queued saves are not acknowledged as restored data");
        let (flash, rest) = machine.saved();
        storage.restore(&flash, &rest, SystemTime::now(), None).unwrap();
        drop(flash);
        saver.restored(machine.changes());
        let (done, saved) = std::sync::mpsc::channel();
        saver.ask(done);
        saver.step(&mut machine, SystemTime::now());
        assert!(saved.recv().unwrap().is_ok());
        saver.finish();
        let actual = storage.load().unwrap().unwrap();
        assert!(actual.flash == vec![2; 2 << 20], "no old queued bytes may overwrite the restored phone");
        assert_eq!(actual.rest, rest);
    }
}
