//! Saves a phone while it goes on running, without holding it up: the flash is copied in
//! pieces, one for each slice, and another thread hashes and writes the copy.

use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use nemu_family_rap::RapMachine;

use crate::storage::Storage;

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
}

impl Saver {
    /// For a machine that has just been made from the storage.
    pub fn new(storage: Arc<Storage>) -> Self {
        Self { storage, saved: Some(0), changes: 0, wait: Instant::now(), copy: Vec::new(), thread: None }
    }

    /// Is something not on the disk yet?
    pub fn busy(&self, machine: &RapMachine) -> bool {
        self.thread.is_some() || self.saved != Some(machine.bus().flash_changes) && !machine.settling()
    }

    /// Between two runs of the machine. Returns the result of a save that has just ended.
    pub fn step(&mut self, machine: &RapMachine) -> Option<Result<(), String>> {
        let now = Instant::now();
        if let Some(thread) = self.thread.take_if(|t| t.is_finished()) {
            let result = thread.join().unwrap_or_else(|_| Err("a fault in Nemu itself".into()));
            if result.is_err() {
                self.saved = None;
                self.wait = now + RETRY;
            }
            return Some(result);
        }
        let changes = machine.bus().flash_changes;
        if changes != self.changes {
            self.changes = changes;
            self.wait = self.wait.max(now + STILL);
            self.copy = Vec::new();
        }
        if self.thread.is_some() || self.saved == Some(changes) || now < self.wait || machine.settling() {
            return None;
        }
        let flash = machine.flash();
        let done = self.copy.len();
        self.copy.reserve_exact(flash.len() - done);
        self.copy.extend_from_slice(&flash[done..flash.len().min(done + PIECE)]);
        if self.copy.len() == flash.len() {
            let (storage, copy, rtc) = (self.storage.clone(), std::mem::take(&mut self.copy), machine.saved().1);
            let at = SystemTime::now();
            self.saved = Some(changes);
            self.thread = Some(thread::spawn(move || storage.save(&copy, rtc, at)));
        }
        None
    }

    /// Wait until nothing is being written any more.
    pub fn finish(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Saver {
    fn drop(&mut self) {
        self.finish();
    }
}
